//! Os servidores MCP: a aba das configurações, em que se cadastram, e a da sessão, em que se escolhem.

use std::sync::atomic::{AtomicU64, Ordering};

use super::ajustes::desenho;
use super::paineis::{botao, campo, campo_de_chave, cartao, coluna, lista, marcavel, nota, opcao, principal, titulo};
use super::*;
use crate::agente::mcp::{Conector, PLAYWRIGHT, Playwright, Segredos, Servidor, TOKEN, conectores, e_segredo, juntar, separar};
use crate::lingua::{t, tf};

/// Aparece no lugar de um segredo que já está no cofre.
const GUARDADO: &str = "••••••";

#[derive(Default)]
pub(super) struct Cadastro {
    servidores: Vec<Servidor>,
    /// Lidos só com a lista deles aberta.
    conectores: Vec<Conector>,
    aberto: Aberto,
    pub(super) ficha: Ficha,
    navegador: Playwright,
    /// O nome à espera de confirmação para excluir.
    excluir: Option<String>,
    /// O trabalho em andamento. Fechar a janela o esquece, e a resposta dele não mexe em outra coisa.
    vez: u64,
    pub(super) situacao: String,
    /// De qual servidor da lista é a situação.
    de: String,
}

impl Cadastro {
    pub(super) fn esconder_conectores(&mut self) {
        self.conectores.clear();
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Aberto {
    #[default]
    Nada,
    Ficha,
    Navegador,
}

#[derive(Default)]
pub(super) struct Ficha {
    /// O que está gravado, ao editar.
    antes: Option<Servidor>,
    /// O que explica o conector pronto que se escolheu.
    ajuda: String,
    pub(super) nome: String,
    remoto: bool,
    pub(super) comando: String,
    pub(super) args: String,
    /// Uma `NOME=valor` por linha.
    pub(super) variaveis: String,
    pub(super) url: String,
    pub(super) token: String,
}

impl Ficha {
    fn de_servidor(s: &Servidor) -> Self {
        let mut linhas: Vec<String> = s.env.iter().map(|(n, v)| format!("{n}={v}")).collect();
        linhas.extend(s.segredos.iter().filter(|n| *n != TOKEN).map(|n| format!("{n}={GUARDADO}")));
        Self {
            antes: Some(s.clone()),
            nome: s.nome.clone(),
            remoto: s.remoto(),
            comando: s.comando.clone(),
            args: juntar(&s.args),
            variaveis: linhas.join("\n"),
            url: s.url.clone(),
            ..Default::default()
        }
    }

    fn de_conector(c: &Conector) -> Self {
        Self {
            ajuda: c.descricao.clone(),
            nome: c.id.clone(),
            remoto: !c.url.is_empty(),
            comando: c.comando.clone(),
            args: juntar(&c.args),
            variaveis: c.variaveis.iter().map(|v| format!("{v}=")).collect::<Vec<_>>().join("\n"),
            url: c.url.clone(),
            ..Default::default()
        }
    }

    /// O servidor, os segredos escritos agora e os nomes dos que continuam os do cofre.
    fn ler(&self) -> Result<(Servidor, Segredos, Vec<String>), String> {
        let mut s = Servidor { nome: self.nome.trim().into(), desligado: self.antes.as_ref().is_some_and(|a| a.desligado), ..Default::default() };
        let (mut novos, mut mantidos) = (Segredos::new(), Vec::new());
        if self.remoto {
            s.url = self.url.trim().into();
            if !self.token.trim().is_empty() {
                novos.insert(TOKEN.into(), self.token.trim().into());
            } else if self.tem_token() {
                mantidos.push(TOKEN.to_string());
            }
        } else {
            s.comando = self.comando.trim().into();
            s.args = separar(&self.args);
            for l in self.variaveis.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                let (n, v) = l.split_once('=').ok_or_else(|| tf!("a linha “{l}” não está como NOME=valor"))?;
                let (n, v) = (n.trim().to_string(), v.trim().trim_matches('"').to_string());
                if v.is_empty() {
                    return Err(tf!("falta o valor de {n}"));
                }
                if v == GUARDADO {
                    mantidos.push(n);
                } else if e_segredo(&n) {
                    novos.insert(n, v);
                } else {
                    s.env.insert(n, v);
                }
            }
        }
        s.segredos = novos.keys().cloned().chain(mantidos.iter().cloned()).collect();
        s.segredos.sort();
        s.conferir().map_err(|e| e.to_string())?;
        Ok((s, novos, mantidos))
    }

    fn tem_token(&self) -> bool {
        self.antes.as_ref().is_some_and(|a| a.segredos.iter().any(|n| n == TOKEN))
    }
}

/// Junta aos segredos novos os que continuam. Espera o cofre: não chamar na thread da tela.
fn completar(antes: Option<&Servidor>, mut novos: Segredos, mantidos: &[String]) -> Result<Segredos> {
    if let Some(a) = antes.filter(|_| !mantidos.is_empty()) {
        novos.extend(a.ler_segredos()?.into_iter().filter(|(n, _)| mantidos.contains(n)));
    }
    Ok(novos)
}

fn resumo(ferramentas: &[crate::models::ToolSpec]) -> String {
    let tokens = crate::context::estimate_tokens_for("", &serde_json::to_string(ferramentas).unwrap_or_default());
    let nomes: Vec<_> = ferramentas.iter().filter_map(|f| f.function.name.splitn(3, "__").nth(2)).collect();
    tf!("✓ Conectou: {} ferramentas, que ocupam cerca de {tokens} tokens do contexto em cada mensagem. {}.", nomes.len(), nomes.join(", "))
}

impl Tela {
    pub(super) fn abrir_mcp(&mut self) {
        self.form.mcp = Cadastro::default();
        self.ler_mcp();
    }

    pub(super) fn ler_mcp(&mut self) {
        match self.banco.servidores_mcp() {
            Ok(s) => self.form.mcp.servidores = s,
            Err(e) => self.aviso = tf!("Não consegui ler os servidores MCP: {e:#}"),
        }
    }

    /// Roda `trabalho` fora da thread da tela. `pronto` só mexe no que está aberto se a janela ainda é a mesma.
    fn no_mcp<T: Send + 'static>(
        &mut self,
        situacao: &str,
        trabalho: impl Future<Output = Result<T>> + Send + 'static,
        pronto: impl FnOnce(&mut Self, bool, Result<T>) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        static VEZ: AtomicU64 = AtomicU64::new(1);
        let vez = VEZ.fetch_add(1, Ordering::Relaxed);
        (self.form.mcp.vez, self.form.mcp.situacao) = (vez, situacao.into());
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        self.fios.spawn(async move {
            let r = trabalho.await;
            envio.send(move |cx| {
                tela.update(cx, |t, cx| {
                    let mesma = t.form.mcp.vez == vez;
                    if mesma {
                        t.form.mcp.vez = 0;
                    }
                    pronto(t, mesma, r);
                    cx.notify();
                });
            });
        });
        cx.notify();
    }

    fn largar_mcp(&mut self, cx: &mut Context<Self>) {
        let m = &mut self.form.mcp;
        (m.aberto, m.ficha, m.vez) = (Aberto::Nada, Ficha::default(), 0);
        m.situacao.clear();
        self.aviso.clear();
        self.ao_topo = true;
        cx.notify();
    }

    fn abrir_ficha_mcp(&mut self, ficha: Ficha, cx: &mut Context<Self>) {
        self.largar_mcp(cx);
        (self.form.mcp.ficha, self.form.mcp.aberto) = (ficha, Aberto::Ficha);
    }

    fn abrir_navegador(&mut self, cx: &mut Context<Self>) {
        self.largar_mcp(cx);
        let m = &mut self.form.mcp;
        m.navegador = m.servidores.iter().find(|s| s.nome == PLAYWRIGHT).map(Servidor::playwright).unwrap_or_default();
        m.aberto = Aberto::Navegador;
    }

    fn gravar_mcp(&mut self, s: Servidor) -> Result<()> {
        let mut todos = self.banco.servidores_mcp()?;
        todos.retain(|t| t.nome != s.nome);
        self.amb.mcp.desligar(&s.nome);
        todos.push(s);
        todos.sort_by(|a, b| a.nome.cmp(&b.nome));
        self.banco.guardar_servidores_mcp(&todos)?;
        self.form.mcp.servidores = todos;
        Ok(())
    }

    fn salvar_ficha_mcp(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.form.mcp.vez != 0 {
            return;
        }
        let antes = self.form.mcp.ficha.antes.clone();
        let (s, novos, mantidos) = match self.form.mcp.ficha.ler() {
            Ok(l) => l,
            Err(e) => return self.aviso = tf!("Não salvei: {e}."),
        };
        if antes.is_none() && self.form.mcp.servidores.iter().any(|t| t.nome == s.nome) {
            return self.aviso = tf!("Não salvei: já existe um servidor chamado “{}”.", s.nome);
        }
        self.aviso.clear();
        // sem segredo novo nem tirado, o cofre fica como está
        let iguais = novos.is_empty() && antes.as_ref().map_or(0, |a| a.segredos.len()) == mantidos.len();
        let a_gravar = s.clone();
        let gravar = async move {
            if iguais {
                return Ok(());
            }
            tokio::task::spawn_blocking(move || match completar(antes.as_ref(), novos, &mantidos)? {
                t if t.is_empty() => antes.map_or(Ok(()), |a| a.esquecer_segredos()),
                t => a_gravar.guardar_segredos(&t),
            }).await?
        };
        self.no_mcp(t!("Salvando…"), gravar, move |t, mesma, r| {
            let nome = s.nome.clone();
            match r.and_then(|()| t.gravar_mcp(s)) {
                Ok(()) if mesma => {
                    t.form.mcp = Cadastro { servidores: std::mem::take(&mut t.form.mcp.servidores), ..Default::default() };
                    t.ao_topo = true;
                    t.aviso = tf!("“{nome}” salvo. Para usar, ligue-o na engrenagem da sessão, aba MCP.");
                }
                Ok(()) => {}
                Err(e) => {
                    t.form.mcp.situacao.clear();
                    t.aviso = tf!("Não consegui salvar “{nome}”: {e:#}");
                }
            }
        }, cx);
    }

    fn testar_mcp(&mut self, s: Servidor, segredos: impl Future<Output = Result<Option<Segredos>>> + Send + 'static, cx: &mut Context<Self>) {
        if self.form.mcp.vez != 0 {
            return;
        }
        self.aviso.clear();
        self.form.mcp.de = s.nome.clone();
        let amb = self.amb.clone();
        let espera = if s.nome == PLAYWRIGHT { t!("Conectando… se usa a extensão, confira o pedido dela no navegador.") } else { t!("Conectando… na primeira vez o servidor ainda é baixado.") };
        let testar = async move { Ok(resumo(&amb.mcp.testar(&s, segredos.await?).await?)) };
        self.no_mcp(espera, testar, |t, mesma, r| if mesma {
            t.form.mcp.situacao = r.unwrap_or_else(|e| tf!("Não conectou: {e:#}"));
        }, cx);
    }

    fn testar_ficha_mcp(&mut self, cx: &mut Context<Self>) {
        match self.form.mcp.ficha.ler() {
            Ok((s, novos, mantidos)) => {
                let antes = self.form.mcp.ficha.antes.clone();
                self.testar_mcp(s, async move { Ok(Some(tokio::task::spawn_blocking(move || completar(antes.as_ref(), novos, &mantidos)).await??)) }, cx);
            }
            Err(e) => self.aviso = tf!("Não testei: {e}."),
        }
        cx.notify();
    }

    /// Como no Cerne Code, testar também salva a escolha.
    fn salvar_navegador(&mut self, testar: bool, cx: &mut Context<Self>) {
        cx.notify();
        if self.form.mcp.vez != 0 {
            return;
        }
        let desligado = self.form.mcp.servidores.iter().any(|s| s.nome == PLAYWRIGHT && s.desligado);
        let salvo = self.form.mcp.navegador.servidor(&self.amb.pasta).and_then(|s| {
            let s = Servidor { desligado, ..s };
            self.gravar_mcp(s.clone())?;
            Ok(s)
        });
        match salvo {
            Ok(s) if testar => self.testar_mcp(s, async { Ok(None) }, cx),
            Ok(_) => {
                self.largar_mcp(cx);
                self.aviso = t!("Navegador salvo. Para usar, ligue o playwright na engrenagem da sessão, aba MCP.").into();
            }
            Err(e) => self.aviso = tf!("Não salvei: {e:#}."),
        }
    }

    fn ativar_mcp(&mut self, nome: &str, cx: &mut Context<Self>) {
        cx.notify();
        let Some(mut s) = self.form.mcp.servidores.iter().find(|s| s.nome == nome).cloned() else { return };
        s.desligado = !s.desligado;
        if let Err(e) = self.gravar_mcp(s) {
            self.aviso = tf!("Não consegui mudar: {e:#}");
        }
    }

    fn excluir_mcp(&mut self, nome: &str, cx: &mut Context<Self>) {
        cx.notify();
        self.form.mcp.excluir = None;
        let Some(s) = self.form.mcp.servidores.iter().find(|s| s.nome == nome).cloned() else { return };
        let restam: Vec<_> = self.form.mcp.servidores.iter().filter(|t| t.nome != nome).cloned().collect();
        if let Err(e) = self.banco.guardar_servidores_mcp(&restam) {
            return self.aviso = tf!("Não consegui excluir: {e:#}");
        }
        self.form.mcp.servidores = restam;
        self.amb.mcp.desligar(nome);
        if !s.segredos.is_empty() {
            self.no_mcp("", async move { tokio::task::spawn_blocking(move || s.esquecer_segredos()).await? }, |t, _, r| {
                if let Err(e) = r {
                    t.aviso = tf!("O servidor saiu, mas o segredo dele continua no cofre: {e:#}");
                }
            }, cx);
        }
    }

    fn icone_mcp(&self, nome: &str, icone: &str) -> Div {
        let cor = self.tema.cor("texto");
        desenho(&self.amb, &format!("mcp-{nome}"), cor, 22.0, || match icone {
            "folder_open" => r#"<path d="M3 18V6.5C3 5.700 3.700 5 4.500 5h4.700l2 2.500h7.300c.8 0 1.500.7 1.500 1.500v1.500M3 18.500 6 11.500h15.500l-2.700 7z"/>"#.into(),
            "palette" => r#"<path d="M12 3.500a8.500 8.500 0 1 0 0 17c1.600 0 2-1.200 1.500-2.300-.6-1.300.2-2.700 1.700-2.700h2.300c1.900 0 3-1.500 3-3.500 0-4.700-3.800-8.500-8.500-8.500z"/><circle cx="8" cy="10" r=".8"/><circle cx="12" cy="7.500" r=".8"/><circle cx="16" cy="10" r=".8"/>"#.into(),
            "navegador" => r#"<rect x="3" y="4.500" width="18" height="15" rx="2.500"/><path d="M3 9h18M6.300 6.800h.01M9 6.800h.01"/>"#.into(),
            "hub" => r#"<circle cx="12" cy="12" r="2.600"/><circle cx="5" cy="6" r="1.900"/><circle cx="19" cy="6" r="1.900"/><circle cx="12" cy="20.500" r="1.900"/><path d="m6.500 7.300 3.400 3M17.500 7.300l-3.400 3M12 14.600v4"/>"#.into(),
            d => format!(r##"<path fill="#{cor:06x}" stroke="none" d="{d}"/>"##),
        })
    }

    pub(super) fn painel_mcp(&self, cx: &mut Context<Self>) -> Div {
        let m = &self.form.mcp;
        let corpo = coluna();
        match m.aberto {
            Aberto::Ficha => return corpo.pt_4().child(self.ficha_mcp(cx)),
            Aberto::Navegador => return corpo.pt_4().child(self.ficha_do_navegador(cx)),
            Aberto::Nada => {}
        }
        let mut corpo = corpo.child(titulo(t!("Servidores MCP")))
            .child(nota(t!("Programas de fora que dão ferramentas ao agente. Cada sessão escolhe os que usa, na engrenagem, aba MCP. Um servidor só vai para a memória do computador quando uma sessão que o usa manda uma mensagem, e sai dela depois de 10 minutos parado.")));
        let mut linhas = lista();
        for (i, s) in m.servidores.iter().enumerate() {
            linhas = linhas.child(self.linha_mcp(i, s, cx));
        }
        corpo = corpo.child(if m.servidores.is_empty() { nota(t!("Nenhum servidor ainda.")) } else { linhas });
        let abertos = !m.conectores.is_empty();
        corpo = corpo.child(div().flex().flex_wrap().gap_2()
            .child(principal().id("mcp-novo").child(t!("+ Novo servidor")).on_click(cx.listener(|t, _, _, cx| t.abrir_ficha_mcp(Ficha::default(), cx))))
            .child(botao().id("mcp-conectores").child(if abertos { t!("Esconder conectores prontos") } else { t!("Ver conectores prontos") }).on_click(cx.listener(move |t, _, _, cx| {
                t.form.mcp.conectores = if abertos { Vec::new() } else { conectores() };
                cx.notify();
            }))));
        if !abertos {
            return corpo;
        }
        let mut prontos = lista();
        if !m.servidores.iter().any(|s| s.nome == PLAYWRIGHT) {
            prontos = prontos.child(self.conector_pronto(PLAYWRIGHT, t!("Playwright (navegador)"), t!("Lê páginas, preenche campos, clica e consulta o console no Chrome ou no Edge."), "navegador", None, cx)
                .child(botao().id("mcp-usar-playwright").child(t!("Usar")).on_click(cx.listener(|t, _, _, cx| t.abrir_navegador(cx)))));
        }
        for c in &m.conectores {
            let id = c.id.clone();
            prontos = prontos.child(self.conector_pronto(&c.id, &c.nome, &c.descricao, &c.icone, Some(&c.docs), cx)
                .child(botao().id(format!("mcp-usar-{}", c.id)).child(t!("Usar")).on_click(cx.listener(move |t, _, _, cx| {
                    if let Some(f) = t.form.mcp.conectores.iter().find(|c| c.id == id).map(Ficha::de_conector) {
                        t.abrir_ficha_mcp(f, cx);
                    }
                }))));
        }
        corpo.child(nota(t!("Escolher um só preenche o formulário: você completa a chave ou a pasta e salva. Os que usam npx precisam do Node.js."))).child(prontos)
    }

    fn conector_pronto(&self, id: &str, nome: &str, descricao: &str, icone: &str, docs: Option<&str>, cx: &mut Context<Self>) -> Div {
        div().flex().flex_wrap().items_center().gap_2().style("border: 1px solid var(--borda); border-radius: 10px; padding: 12px 14px 12px 16px")
            .child(div().flex_1().min_w(px(240.0)).flex().items_center().gap_3()
                .child(self.icone_mcp(id, icone))
                .child(div().flex_1().min_w(px(0.0)).child(div().style("font-size: 15px; font-weight: 600; line-height: 1.45").child(nome.to_string()))
                    .child(div().style("color: var(--suave); font-size: 13px; line-height: 1.5; overflow-wrap: anywhere").child(descricao.to_string()))))
            .children(docs.map(|d| {
                let d = d.to_string();
                botao().id(format!("mcp-docs-{id}")).child(t!("Ver docs")).on_click(cx.listener(move |t, _, _, cx| {
                    if let Err(e) = open::that_detached(&d) {
                        t.aviso = tf!("Não consegui abrir {d}: {e}");
                        cx.notify();
                    }
                }))
            }))
    }

    fn linha_mcp(&self, i: usize, s: &Servidor, cx: &mut Context<Self>) -> Div {
        let m = &self.form.mcp;
        let caixa = div().flex().flex_col().gap(px(12.0)).style("border: 1px solid var(--borda); border-radius: 10px; padding: 12px 14px 12px 16px");
        let navegador = s.nome == PLAYWRIGHT;
        let embaixo = match s {
            _ if navegador => {
                let p = s.playwright();
                format!("{}  ·  {}", if p.edge { "Microsoft Edge" } else { "Google Chrome" }, if p.extensao { t!("meu navegador, pela extensão") } else { t!("perfil separado") })
            }
            s if s.remoto() => tf!("remoto  ·  {}", s.url),
            s => format!("{} {}", s.comando, juntar(&s.args)),
        };
        let curto: String = embaixo.chars().take(160).collect();
        let embaixo = if curto.len() < embaixo.len() { curto + "…" } else { curto };
        let nome = div().flex_1().min_w(px(200.0))
            .child(div().style("font-size: 15px; font-weight: 600; line-height: 1.45; overflow-wrap: anywhere").child(if s.desligado { tf!("{}  ·  desativado", s.nome) } else { s.nome.clone() }))
            .child(div().style("color: var(--suave); font-size: 13px; line-height: 1.5; overflow-wrap: anywhere").child(embaixo));
        if m.excluir.as_ref() == Some(&s.nome) {
            let qual = s.nome.clone();
            return caixa.style("border-color: var(--vermelho)").child(nome).child(
                div().flex().flex_wrap().items_center().gap_2()
                    .child(div().flex_1().min_w(px(180.0)).style("font-size: 14px; line-height: 1.5").child(t!("Excluir de vez, com as chaves dele?")))
                    .child(botao().id("mcp-apagar").style("color: var(--vermelho)").child(t!("Excluir")).on_click(cx.listener(move |t, _, _, cx| t.excluir_mcp(&qual, cx))))
                    .child(botao().id("mcp-manter").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| {
                        t.form.mcp.excluir = None;
                        cx.notify();
                    }))),
            );
        }
        let (testado, editado, mudado, saindo) = (s.clone(), s.clone(), s.nome.clone(), s.nome.clone());
        let minha = !m.situacao.is_empty() && m.de == s.nome;
        caixa.when(s.desligado, |d| d.style("color: var(--suave)")).child(
            div().flex().flex_wrap().items_center().gap_2().child(nome)
                .child(botao().id(format!("mcp-testar{i}")).child(t!("Testar")).on_click(cx.listener(move |t, _, _, cx| t.testar_mcp(testado.clone(), async { Ok(None) }, cx))))
                .child(botao().id(format!("mcp-editar{i}")).child(if navegador { t!("Configurar") } else { t!("Editar") }).on_click(cx.listener(move |t, _, _, cx| if navegador { t.abrir_navegador(cx) } else { t.abrir_ficha_mcp(Ficha::de_servidor(&editado), cx) })))
                .child(botao().id(format!("mcp-ativar{i}")).child(if s.desligado { t!("Ativar") } else { t!("Desativar") }).on_click(cx.listener(move |t, _, _, cx| t.ativar_mcp(&mudado, cx))))
                .child(botao().id(format!("mcp-excluir{i}")).style("color: var(--vermelho)").child(t!("Excluir")).on_click(cx.listener(move |t, _, _, cx| {
                    t.form.mcp.excluir = Some(saindo.clone());
                    cx.notify();
                }))),
        ).children(minha.then(|| self.situacao_mcp()))
    }

    fn situacao_mcp(&self) -> Div {
        div().id("mcp-situacao").style("font-size: 14px; line-height: 1.5; overflow-wrap: anywhere; white-space: pre-wrap").child(self.form.mcp.situacao.clone())
    }

    fn ficha_mcp(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.form.mcp.ficha;
        let mut caixa = cartao().child(div().style("font-size: 17px; font-weight: 600; line-height: 1.4").child(if f.antes.is_some() { tf!("Editar {}", f.nome) } else { t!("Novo servidor MCP").into() }))
            .children((!f.ajuda.is_empty()).then(|| nota(&f.ajuda)));
        // o nome entra no das ferramentas e na escolha das conversas: não muda depois
        if f.antes.is_none() {
            caixa = caixa.child(campo("mcp-nome", t!("Nome, sem espaços"), &f.nome, false, cx, |f| &mut f.mcp.ficha.nome));
        }
        let mut tipos = div().flex().flex_wrap().gap_2();
        for (remoto, id, nome, ajuda) in [(false, "mcp-local", t!("Neste computador"), "Um comando, como npx ou uvx"), (true, "mcp-remoto", t!("Remoto"), t!("Um endereço na internet ou na rede"))] {
            tipos = tipos.child(marcavel(id.into(), f.remoto == remoto).style("flex: 1 1 200px")
                .child(div().style("font-size: 15px; font-weight: 600; line-height: 1.4").child(nome)).child(div().style("color: var(--suave); font-size: 13px; line-height: 1.4").child(ajuda))
                .on_click(cx.listener(move |t, _, _, cx| {
                    t.form.mcp.ficha.remoto = remoto;
                    cx.notify();
                })));
        }
        caixa = caixa.child(tipos);
        if f.remoto {
            let rotulo = if f.tem_token() { t!("Token de acesso") } else { t!("Token de acesso, se ele pedir") };
            caixa = caixa.child(campo("mcp-url", t!("Endereço, como https://mcp.exemplo.com/mcp"), &f.url, false, cx, |f| &mut f.mcp.ficha.url))
                .child(campo_de_chave("mcp-token", rotulo, &f.token, Some(f.tem_token()), cx, |f| &mut f.mcp.ficha.token));
        } else {
            caixa = caixa.child(campo("mcp-comando", t!("Comando"), &f.comando, false, cx, |f| &mut f.mcp.ficha.comando))
                .child(campo("mcp-args", t!("Argumentos (entre aspas os que têm espaço)"), &f.args, false, cx, |f| &mut f.mcp.ficha.args))
                .child(div().child(nota(t!("Variáveis, uma por linha, como NOME=valor. As chaves e senhas vão para o cofre do sistema."))).child(
                    div().mt_1().flex().flex_col().h(px(96.0)).style("border: 1px solid var(--botao-borda); border-radius: 8px; background-color: var(--campo); padding: 6px").child(
                        textarea().id(format!("mcp-variaveis-{}", f.antes.as_ref().map_or("nova", |a| &a.nome))).attr("styled", "false").w_full().flex_1().min_h(px(0.0))
                            .style("field-sizing: content; border-style: none; background-color: var(--campo); color: var(--texto); font-family: system-ui")
                            .value(f.variaveis.clone())
                            .on_input(cx.listener(|t, e: &ChangeEvent, _, _| t.form.mcp.ficha.variaveis.clone_from(&e.value))),
                    ),
                ));
        }
        caixa.child(
            div().flex().flex_wrap().gap_2()
                .child(principal().id("mcp-salvar").child(t!("Salvar")).on_click(cx.listener(|t, _, _, cx| t.salvar_ficha_mcp(cx))))
                .child(botao().id("mcp-testar").child(t!("Testar")).on_click(cx.listener(|t, _, _, cx| t.testar_ficha_mcp(cx))))
                .child(botao().id("mcp-cancelar").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| t.largar_mcp(cx)))),
        ).children((!self.form.mcp.situacao.is_empty()).then(|| self.situacao_mcp()))
    }

    fn ficha_do_navegador(&self, cx: &mut Context<Self>) -> Div {
        let n = &self.form.mcp.navegador;
        let mut navegadores = div().flex().flex_wrap().gap_2();
        for (edge, id, nome) in [(false, "mcp-chrome", "Google Chrome"), (true, "mcp-edge", "Microsoft Edge")] {
            navegadores = navegadores.child(marcavel(id.into(), n.edge == edge).style("flex: 1 1 200px; font-size: 15px; font-weight: 600").child(nome).on_click(cx.listener(move |t, _, _, cx| {
                t.form.mcp.navegador.edge = edge;
                cx.notify();
            })));
        }
        let mut caixa = cartao().child(div().style("font-size: 17px; font-weight: 600; line-height: 1.4").child(t!("Playwright (navegador)")))
            .child(nota(t!("Deixa o agente ler páginas, preencher campos, clicar e consultar o console. Precisa do Node.js 18 ou mais novo e do navegador instalado. CAPTCHA e bloqueios podem pedir a sua ajuda.")))
            .child(navegadores);
        for (extensao, id, nome, ajuda) in [
            (false, "mcp-separado", t!("Perfil separado"), t!("Não precisa de extensão. Abre outra janela, com um perfil só deste app. Entre nas suas contas nela; os logins ficam salvos.")),
            (true, "mcp-extensao", t!("Meu navegador e meus logins"), t!("Usa o navegador que você já usa, pela Playwright Extension.")),
        ] {
            caixa = caixa.child(opcao(id, n.extensao == extensao, nome, ajuda).on_click(cx.listener(move |t, _, _, cx| {
                t.form.mcp.navegador.extensao = extensao;
                cx.notify();
            })));
        }
        if n.extensao {
            for passo in [
                t!("1. Instale a Playwright Extension no navegador escolhido, no perfil que o agente vai usar."),
                t!("2. Deixe esse navegador aberto nesse perfil, com uma aba comum."),
                t!("3. Clique em Testar. O teste também salva a escolha."),
                t!("4. Quando a extensão pedir, autorize a conexão e escolha a aba."),
            ] {
                caixa = caixa.child(div().style("font-size: 14px; line-height: 1.5").child(passo));
            }
            caixa = caixa.child(div().flex().child(botao().id("mcp-pagina-extensao").child(t!("Abrir a página da extensão")).on_click(cx.listener(|t, _, _, cx| {
                if let Err(e) = t.form.mcp.navegador.abrir_extensao() {
                    t.aviso = tf!("Não consegui abrir a página: {e}");
                    cx.notify();
                }
            })))).child(campo("mcp-perfil", t!("Pasta do perfil (opcional), como Default ou Profile 1. Ela aparece em chrome://version, no fim de “Caminho do perfil”"), &n.perfil, false, cx, |f| &mut f.mcp.navegador.perfil));
        }
        caixa.child(
            div().flex().flex_wrap().gap_2()
                .child(principal().id("mcp-salvar").child(t!("Salvar")).on_click(cx.listener(|t, _, _, cx| t.salvar_navegador(false, cx))))
                .child(botao().id("mcp-testar").child(t!("Testar")).on_click(cx.listener(|t, _, _, cx| t.salvar_navegador(true, cx))))
                .child(botao().id("mcp-cancelar").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| t.largar_mcp(cx)))),
        ).children((!self.form.mcp.situacao.is_empty()).then(|| self.situacao_mcp()))
    }

    /// Liga ou desliga um servidor na conversa aberta.
    fn usar_mcp(&mut self, nome: &str, cx: &mut Context<Self>) {
        cx.notify();
        let Some(s) = self.sessoes.get(self.atual) else { return };
        // os que saíram do cadastro também saem daqui
        let mut nomes = s.config.enabled_mcp_servers.clone().unwrap_or_default();
        nomes.retain(|n| self.form.mcp.servidores.iter().any(|s| s.nome == *n));
        if !nomes.iter().any(|n| n == nome) {
            nomes.push(nome.into());
        } else {
            nomes.retain(|n| n != nome);
        }
        match self.banco.mudar_mcp(&s.id, &nomes) {
            Ok(()) => {
                self.aviso = if self.turnos.contains_key(&s.id) { t!("Vale a partir da próxima mensagem.").into() } else { String::new() };
                self.recarregar_sessoes();
            }
            Err(e) => self.aviso = tf!("Não consegui mudar: {e:#}"),
        }
    }

    pub(super) fn painel_mcp_da_sessao(&self, cx: &mut Context<Self>) -> Div {
        let usados = self.sessoes.get(self.atual).and_then(|s| s.config.enabled_mcp_servers.clone()).unwrap_or_default();
        let mut corpo = coluna().child(titulo(t!("Servidores MCP desta sessão")))
            .child(nota(t!("Marque os que o agente pode usar aqui. As ferramentas de cada um ocupam um pouco do contexto em toda mensagem, então deixe só os necessários.")));
        let mut linhas = lista();
        let mut vazia = true;
        for (i, s) in self.form.mcp.servidores.iter().filter(|s| !s.desligado).enumerate() {
            vazia = false;
            let (nome, usado) = (s.nome.clone(), usados.contains(&s.nome));
            linhas = linhas.child(marcavel(format!("mcp-da-sessao{i}"), usado).attr("role", "checkbox").attr("aria-checked", if usado { "true" } else { "false" }).flex().items_center().gap_3()
                .child(div().flex_shrink_0().style(if usado { "color: var(--acento); font-size: 17px" } else { "color: var(--suave); font-size: 17px" }).child(if usado { "☑" } else { "☐" }))
                .child(div().flex_1().min_w(px(0.0)).style("font-size: 15px; font-weight: 600; overflow-wrap: anywhere").child(s.nome.clone()))
                .children(self.amb.mcp.no_ar(&s.nome).then(|| div().flex_shrink_0().style("color: var(--suave); font-size: 13px").child(t!("ligado agora"))))
                .on_click(cx.listener(move |t, _, _, cx| t.usar_mcp(&nome, cx))));
        }
        corpo = corpo.child(if vazia { nota(t!("Nenhum servidor ativo ainda.")) } else { linhas });
        corpo.child(div().flex().child(botao().id("mcp-gerir").child(t!("Adicionar e configurar…")).on_click(cx.listener(|t, _, _, cx| {
            t.abrir_configuracoes(cx);
            t.mostrar_aba(Painel::Mcp, cx);
        }))))
    }
}
