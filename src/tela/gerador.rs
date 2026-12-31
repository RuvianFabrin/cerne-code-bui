//! O gerador de imagem na tela: o envio direto pela caixa de texto e o painel que o configura.

use std::path::PathBuf;

use super::agente::Turno;
use super::anexos::Miniatura;
use super::escolher::Alvo;
use super::paineis::{botao, campo, campo_de_chave, coluna, nota, principal, titulo};
use super::*;
use crate::agente::{gerador, mensagem};
use crate::models::ChatMessage;
use crate::provedor::imagem::{self, Gerador, PROVEDORES, Servidor, endereco_padrao};
use crate::lingua::{t, tf};
use tokio::sync::Notify;

/// Alguns provedores listam muitos modelos.
const MAX_LISTADOS: usize = 60;

/// O que se edita no painel, até salvar.
#[derive(Default)]
pub(super) struct Ajuste {
    pub(super) g: Gerador,
    pub(super) chave: String,
    /// Há uma chave só para imagens no cofre? `None` enquanto não se sabe.
    pub(super) guardada: Option<bool>,
    parametros: String,
    pub(super) modelos: Vec<(String, String)>,
    pub(super) situacao: String,
    /// Buscando, testando ou iniciando.
    ocupado: bool,
    pub(super) teste: Option<Miniatura>,
    pub(super) nome: String,
    pub(super) pasta: String,
    pub(super) pipeline: String,
    pub(super) caminho: String,
    pub(super) porta: String,
}

impl Tela {
    /// Liga ou desliga o envio direto. Ao ligar, os ajustes saem da frente para escrever.
    pub(super) fn alternar_imagem(&mut self, cx: &mut Context<Self>) {
        self.imagem_direta = !self.imagem_direta;
        self.enviar_depois = false;
        self.aviso.clear();
        if self.imagem_direta && self.painel.ajuste() {
            self.fechar_painel(cx);
        }
        cx.notify();
    }

    /// Envia o texto e as imagens anexadas direto ao gerador, sem passar pelo modelo da conversa.
    pub(super) fn enviar_imagem(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(s) = self.sessoes.get(self.atual) else { return };
        let (id, prompt) = (s.id.clone(), self.rascunho.trim().to_string());
        if self.turnos.contains_key(&id) {
            return self.aviso = t!("Espere o turno terminar ou clique em Parar.").into();
        }
        if prompt.is_empty() {
            return self.aviso = t!("Descreva a imagem que quer gerar ou editar.").into();
        }
        let Some(imagens) = self.referencias() else { return };
        let pedido = ChatMessage { images: imagens.clone(), ..mensagem(gerador::PEDIDO, prompt.clone()) };
        if let Err(e) = self.banco.acrescentar(&id, &pedido).and_then(|_| self.banco.nomear(&id, &prompt)) {
            return self.aviso = tf!("Não consegui gravar: {e:#}");
        }
        self.rascunho.clear();
        self.anexos.clear();
        self.aviso.clear();
        self.recarregar_sessoes();
        self.painel = Painel::Conversa;
        self.no_fim = true;
        self.entrou(&id);
        let parar = Arc::new(Notify::new());
        self.turnos.insert(id.clone(), Turno::novo(parar.clone(), t!("Gerando imagem…")));
        let avisar = self.avisar(&id, cx);
        self.fios.spawn(gerador::direto(self.amb.clone(), id, prompt, imagens, avisar, parar));
    }

    pub(super) fn abrir_gerador(&mut self, cx: &mut Context<Self>) {
        let g = self.gerador.clone();
        let parametros = if g.parameters.is_null() { String::new() } else { serde_json::to_string_pretty(&g.parameters).unwrap_or_default() };
        self.form.gerador = Ajuste { g, parametros, pipeline: "zimage".into(), porta: "8000".into(), ..Default::default() };
        self.conferir_chave_do_gerador(cx);
        cx.notify();
    }

    /// Pergunta ao cofre fora da thread da tela, porque ele pode demorar.
    fn conferir_chave_do_gerador(&mut self, cx: &mut Context<Self>) {
        let g = self.form.gerador.g.clone();
        self.form.gerador.guardada = None;
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        self.fios.spawn_blocking(move || {
            let tem = g.tem_chave().unwrap_or_else(|e| {
                eprintln!("a chave do gerador: {e:#}");
                false
            });
            envio.send(move |cx| {
                tela.update(cx, |t, cx| {
                    // outro provedor pode ter sido escolhido enquanto o cofre respondia
                    if t.form.gerador.g.provider == g.provider {
                        t.form.gerador.guardada = Some(tem);
                        cx.notify();
                    }
                });
            });
        });
    }

    fn escolher_provedor(&mut self, provedor: &str, cx: &mut Context<Self>) {
        cx.notify();
        self.aviso.clear();
        let a = &mut self.form.gerador;
        if a.g.provider == provedor && a.g.servidor.is_empty() {
            return;
        }
        a.g = Gerador { provider: provedor.into(), base_url: endereco_padrao(provedor).into(), ..Default::default() };
        // reaproveita a conexão que já existe para este provedor
        let conexao = a.g.conexoes(&self.conexoes).first().map(|c| endereco_da_conexao(c)).unwrap_or_default();
        a.g.connection_id = conexao;
        (a.modelos, a.teste) = (Vec::new(), None);
        a.situacao.clear();
        a.parametros.clear();
        a.chave.clear();
        self.conferir_chave_do_gerador(cx);
    }

    /// Confere e grava o que está no painel. `false`: algo impede, e o aviso diz o quê.
    pub(super) fn salvar_gerador(&mut self, exige_modelo: bool, cx: &mut Context<Self>) -> bool {
        cx.notify();
        let a = &mut self.form.gerador;
        a.g.base_url = a.g.base_url.trim().trim_end_matches('/').into();
        a.g.model = a.g.model.trim().into();
        let r = (|| -> Result<()> {
            use anyhow::{Context, ensure};
            a.g.parameters = match a.parametros.trim() {
                "" => serde_json::Value::Null,
                t => serde_json::from_str(t).context(t!("os parâmetros adicionais precisam ser um objeto JSON"))?,
            };
            imagem::juntar_parametros(&mut serde_json::json!({}), &a.g.parameters)?;
            if a.g.provider.is_empty() {
                ensure!(a.g.base_url.starts_with("http://") || a.g.base_url.starts_with("https://"), t!("escreva o endereço do gerador, começando com http:// ou https://"));
            } else {
                ensure!(!exige_modelo || !a.g.model.is_empty(), t!("escolha ou escreva o modelo de imagem"));
                ensure!(a.g.provider != "openrouter" || !a.g.connection_id.is_empty(), t!("adicione o OpenRouter na aba Conexões antes de usá-lo aqui"));
            }
            if a.g.connection_id.is_empty() && !a.chave.trim().is_empty() {
                a.g.guardar_chave(a.chave.trim())?;
                a.chave.clear();
                a.guardada = Some(true);
            }
            Ok(())
        })();
        if let Err(e) = r {
            self.aviso = tf!("Não salvei: {e:#}.");
            return false;
        }
        // só para listar os modelos: ainda não é uma escolha
        if !exige_modelo && a.g.model.is_empty() && !a.g.provider.is_empty() {
            return true;
        }
        let g = a.g.clone();
        self.usar_gerador(g)
    }

    fn usar_gerador(&mut self, g: Gerador) -> bool {
        match self.banco.guardar_gerador(&g) {
            Ok(()) => {
                self.gerador = g;
                self.aviso = t!("Gerador salvo.").into();
                true
            }
            Err(e) => {
                self.aviso = tf!("Não consegui salvar: {e:#}");
                false
            }
        }
    }

    fn desligar_gerador(&mut self, cx: &mut Context<Self>) {
        if self.usar_gerador(Gerador::default()) {
            self.imagem_direta = false;
            self.abrir_gerador(cx);
            self.aviso = t!("Gerador desligado. As chaves continuam no cofre do sistema.").into();
        }
        cx.notify();
    }

    /// Roda `trabalho` fora da thread da tela e entrega o resultado ao painel, se ele ainda está aberto.
    fn no_painel<T: Send + 'static>(
        &mut self,
        situacao: String,
        trabalho: impl Future<Output = Result<T>> + Send + 'static,
        pronto: impl FnOnce(&mut Self, T) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        (self.form.gerador.ocupado, self.form.gerador.situacao) = (true, situacao);
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        self.fios.spawn(async move {
            let r = trabalho.await;
            envio.send(move |cx| {
                tela.update(cx, |t, cx| {
                    t.form.gerador.ocupado = false;
                    t.form.gerador.situacao.clear();
                    match r {
                        Ok(v) => pronto(t, v),
                        Err(e) if matches!(t.painel, Painel::Gerador | Painel::Servidores) => t.form.gerador.situacao = format!("{e:#}"),
                        Err(e) => t.aviso = format!("{e:#}"),
                    }
                    cx.notify();
                });
            });
        });
        cx.notify();
    }

    fn listar_modelos_de_imagem(&mut self, cx: &mut Context<Self>) {
        if self.form.gerador.ocupado || !self.salvar_gerador(false, cx) {
            return;
        }
        self.aviso.clear();
        let (g, conexoes) = (self.form.gerador.g.clone(), self.conexoes.clone());
        let trabalho = async move {
            let l = tokio::task::spawn_blocking(move || g.ligar(&conexoes)).await??;
            imagem::listar(&l).await
        };
        self.no_painel(t!("Buscando os modelos…").into(), trabalho, |t, lista| {
            t.form.gerador.situacao = if lista.is_empty() { t!("Nenhum modelo de imagem encontrado: escreva o nome.").into() } else { tf!("{} modelos", lista.len()) };
            t.form.gerador.modelos = lista;
        }, cx);
    }

    /// Gera uma imagem de verdade: servidores locais não têm outro jeito padrão de conferir.
    fn testar_gerador(&mut self, cx: &mut Context<Self>) {
        if self.form.gerador.ocupado || !self.salvar_gerador(true, cx) {
            return;
        }
        self.aviso.clear();
        let amb = self.amb.clone();
        let trabalho = async move {
            let imagens = gerador::gerar(&amb, "teste", &[], 1, &|_| {}).await?;
            let uri = crate::anexos::reduzida(&imagens[0])?;
            Ok(anexos::miniaturas(&amb, &[uri]).pop())
        };
        self.no_painel(t!("Gerando uma imagem de teste…").into(), trabalho, |t, m| {
            t.form.gerador.teste = m;
            t.form.gerador.situacao = t!("Funcionou. Imagem de teste:").into();
        }, cx);
    }

    pub(super) fn adicionar_servidor(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let a = &self.form.gerador;
        let nome = a.nome.trim();
        let porta = a.porta.trim().parse::<u16>().ok().filter(|p| *p > 0);
        let pasta = match fila::caminho(&a.pasta) {
            Ok(p) if p.is_dir() => p,
            _ => return self.aviso = t!("Escolha a pasta do servidor, onde fica o server.py.").into(),
        };
        let (false, false, Some(port)) = (nome.is_empty(), a.pipeline.trim().is_empty(), porta) else {
            return self.aviso = t!("Preencha o nome, o modelo e a porta (de 1 a 65535).").into();
        };
        let s = Servidor {
            id: uuid::Uuid::new_v4().to_string(),
            label: nome.into(),
            working_dir: pasta.display().to_string(),
            model_pipeline: a.pipeline.trim().into(),
            model_path: a.caminho.trim().into(),
            port,
        };
        let mut todos = self.servidores.clone();
        todos.push(s);
        if self.guardar_servidores(todos) {
            let a = &mut self.form.gerador;
            (a.nome, a.pasta, a.caminho) = Default::default();
            self.aviso = t!("Servidor adicionado. Use Iniciar para gerar com ele.").into();
        }
    }

    fn guardar_servidores(&mut self, todos: Vec<Servidor>) -> bool {
        match self.banco.guardar_servidores_de_imagem(&todos) {
            Ok(()) => {
                self.servidores = todos;
                true
            }
            Err(e) => {
                self.aviso = tf!("Não consegui salvar: {e:#}");
                false
            }
        }
    }

    /// Liga o servidor e passa a gerar com ele.
    fn iniciar_servidor(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(s) = self.servidores.get(i).cloned().filter(|_| !self.form.gerador.ocupado) else { return };
        self.aviso.clear();
        self.form.gerador.teste = None;
        let (amb, servidor) = (self.amb.clone(), s.clone());
        let trabalho = async move { amb.servidores.iniciar(&servidor, &gerador::registro(&amb.pasta, &servidor.id)).await };
        self.no_painel(tf!("Iniciando {}…", s.label), trabalho, move |t, ()| {
            let g = Gerador { base_url: format!("http://127.0.0.1:{}/v1", s.port), servidor: s.id, ..Default::default() };
            if t.usar_gerador(g.clone()) {
                t.aviso = tf!("{} está rodando e é o gerador em uso.", s.label);
                t.form.gerador.g = g;
                t.form.gerador.parametros.clear();
            }
        }, cx);
    }

    fn parar_servidor(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(s) = self.servidores.get(i) {
            self.amb.servidores.parar(&s.id);
        }
        cx.notify();
    }

    fn remover_servidor(&mut self, i: usize, cx: &mut Context<Self>) {
        self.parar_servidor(i, cx);
        let mut todos = self.servidores.clone();
        let s = todos.remove(i);
        if self.guardar_servidores(todos) && self.gerador.servidor == s.id && self.usar_gerador(Gerador::default()) {
            self.imagem_direta = false;
            self.form.gerador.g = Gerador::default();
            self.aviso = t!("Servidor removido. Ele era o gerador em uso: escolha outro.").into();
        }
    }

    /// Acima do texto, quando o próximo envio vai direto ao gerador.
    pub(super) fn faixa_da_imagem(&self, cx: &mut Context<Self>) -> Option<Div> {
        self.imagem_direta.then(|| {
            div().id("imagem-direta").flex().items_center().gap_2().pb_1().style("font-size: 13px; color: var(--suave)")
                .child(div().flex_1().min_w(px(0.0)).style("white-space: nowrap; overflow: hidden; text-overflow: ellipsis").child(tf!("Imagem direta  ·  {}", self.gerador.nome(&self.servidores))))
                .child(div().id("imagem-sair").attr("role", "button").attr("aria-label", t!("Voltar a enviar ao modelo")).cursor_pointer().style("border-radius: 6px; padding: 2px 7px; font-size: 16px; user-select: none").child("×").on_click(cx.listener(|t, _, _, cx| t.alternar_imagem(cx))))
        })
    }

    pub(super) fn painel_gerador(&self, cx: &mut Context<Self>) -> Div {
        let a = &self.form.gerador;
        let local = a.g.provider.is_empty();
        let mut provedores = div().flex().flex_wrap().gap_3();
        for (id, nome, _) in PROVEDORES {
            provedores = provedores.child(escolha(format!("gerador-{id}"), nome.t(), id == a.g.provider).on_click(cx.listener(move |t, _, _, cx| t.escolher_provedor(id, cx))));
        }
        let mut corpo = coluna().child(titulo(t!("Gerador de imagem")))
            .child(nota(t!("Com um gerador configurado, o modelo pode criar imagens quando você pedir. Você também pode enviar o texto direto ao gerador, com imagens anexadas para editar.")))
            .children(self.gerador.configurado().then(|| {
                let nome = if self.imagem_direta { t!("Voltar a enviar ao modelo") } else { t!("Enviar direto ao gerador") };
                botao().id(t!("imagem")).style("border-color: var(--acento); color: var(--acento)").child(nome).on_click(cx.listener(|t, _, _, cx| t.alternar_imagem(cx)))
            }))
            .child(rotulado(t!("Onde gerar"), provedores));
        let chave = |cx: &mut Context<Self>, rotulo: &str| campo_de_chave("gerador-chave", rotulo, &a.chave, a.guardada, cx, |f| &mut f.gerador.chave);
        if local {
            corpo = corpo
                .child(div().flex().items_center().gap_3()
                    .child(div().flex_1().min_w(px(0.0)).child(nota(t!("Um servidor que responda em /images/generations, no formato da OpenAI. Para o app ligar um seu, use a aba Servidores."))))
                    .child(botao().id("gerador-servidores").child(t!("Abrir Servidores")).on_click(cx.listener(|t, _, _, cx| t.mostrar_aba(Painel::Servidores, cx)))))
                .child(div().flex().gap_3()
                    .child(campo("gerador-url", t!("Endereço (ex.: http://127.0.0.1:8000/v1)"), &a.g.base_url, false, cx, |f| {
                        // outro endereço não é mais o servidor que o app liga
                        f.gerador.g.servidor.clear();
                        &mut f.gerador.g.base_url
                    }))
                    .child(campo("gerador-modelo", t!("Modelo (só se o servidor exigir)"), &a.g.model, false, cx, |f| &mut f.gerador.g.model)))
                .child(div().flex().child(chave(cx, t!("Chave de API (opcional)"))));
        } else {
            let mut conexoes = div().flex().flex_wrap().gap_3();
            if a.g.provider != "openrouter" {
                conexoes = conexoes.child(escolha("gerador-chave-propria".into(), t!("Chave só para imagens"), a.g.connection_id.is_empty()).on_click(cx.listener(|t, _, _, cx| {
                    t.form.gerador.g.connection_id.clear();
                    cx.notify();
                })));
            }
            let existentes = a.g.conexoes(&self.conexoes);
            let ha_escolha = !existentes.is_empty();
            for (i, c) in existentes.into_iter().enumerate() {
                let id = endereco_da_conexao(c);
                conexoes = conexoes.child(escolha(format!("gerador-conexao{i}"), &tf!("Chave da conexão {}", c.nome), id == a.g.connection_id).on_click(cx.listener(move |t, _, _, cx| {
                    t.form.gerador.g.connection_id.clone_from(&id);
                    cx.notify();
                })));
            }
            // com uma opção só não há o que escolher
            if ha_escolha {
                corpo = corpo.child(rotulado(t!("Qual chave usar"), conexoes));
            }
            if a.g.connection_id.is_empty() && a.g.provider != "openrouter" {
                corpo = corpo.child(div().flex().child(chave(cx, t!("Chave de API"))));
            }
            let mut linha = div().flex().gap_3().items_end().child(campo("gerador-modelo", t!("Modelo"), &a.g.model, false, cx, |f| &mut f.gerador.g.model));
            if a.g.provider != "fal" {
                linha = linha.child(botao().id("gerador-listar").child(t!("Buscar modelos")).on_click(cx.listener(|t, _, _, cx| t.listar_modelos_de_imagem(cx))));
            }
            corpo = corpo.child(linha);
            for (i, (id, nome)) in a.modelos.iter().filter(|m| a.g.model.is_empty() || a.modelos.iter().any(|x| x.0 == a.g.model) || m.0.contains(&a.g.model)).take(MAX_LISTADOS).enumerate() {
                let fundo = if *id == a.g.model { "background-color: var(--escolhido); border: 1px solid var(--acento)" } else { "background-color: var(--cartao); border: 1px solid transparent" };
                let texto = if nome == id { id.clone() } else { format!("{nome}  ·  {id}") };
                let id = id.clone();
                corpo = corpo.child(div().id(format!("gerador-modelo{i}")).cursor_pointer().style(format!("{fundo}; border-radius: 8px; padding: 10px 16px; user-select: none")).child(texto).on_click(cx.listener(move |t, _, _, cx| {
                    t.form.gerador.g.model.clone_from(&id);
                    cx.notify();
                })));
            }
            corpo = corpo.child(nota(t!("Parâmetros adicionais, em JSON, conforme a documentação do modelo (opcional). Ex.: {\"quality\": \"high\"}")))
                .child(div().h(px(84.0)).flex().flex_col().style("border: 1px solid var(--botao-borda); border-radius: 8px; background-color: var(--campo); padding: 4px").child(
                    textarea().id("gerador-parametros").attr("styled", "false").w_full().flex_1().min_h(px(0.0))
                        .style("field-sizing: content; border-style: none; background-color: var(--campo); color: var(--texto); font-family: system-ui").value(a.parametros.clone())
                        .on_input(cx.listener(|t, e: &ChangeEvent, _, _| t.form.gerador.parametros.clone_from(&e.value))),
                ));
        }
        let mut acoes = div().flex().flex_wrap().gap_3()
            .child(principal().id("gerador-salvar").child(t!("Salvar")).on_click(cx.listener(|t, _, _, cx| {
                t.salvar_gerador(true, cx);
            })))
            .child(botao().id("gerador-testar").child(if local { t!("Testar") } else { t!("Testar (gera uma imagem paga)") }).on_click(cx.listener(|t, _, _, cx| t.testar_gerador(cx))));
        if self.gerador.configurado() {
            acoes = acoes.child(botao().id("gerador-desligar").child(t!("Desligar")).on_click(cx.listener(|t, _, _, cx| t.desligar_gerador(cx))));
        }
        corpo = corpo.child(acoes);
        if !a.situacao.is_empty() {
            corpo = corpo.child(div().id("gerador-situacao").style("white-space: pre-wrap; overflow-wrap: anywhere").child(a.situacao.clone()));
        }
        corpo.children(a.teste.as_ref().map(|m| imagem(m, 240.0, 240.0)))
    }

    pub(super) fn painel_servidores(&self, cx: &mut Context<Self>) -> Div {
        let a = &self.form.gerador;
        let mut corpo = coluna().child(titulo(t!("Servidores de imagem nesta máquina")))
            .child(nota(t!("Um projeto Python seu, com um server.py. O app o liga quando precisa, com o comando uv, e o desliga ao fechar. O que você iniciar passa a ser o gerador em uso.")));
        if self.servidores.is_empty() {
            corpo = corpo.child(nota(t!("Nenhum servidor ainda.")));
        }
        for (i, s) in self.servidores.iter().enumerate() {
            let rodando = self.amb.servidores.rodando(&s.id);
            let em_uso = self.gerador.servidor == s.id;
            let estado = match (rodando, em_uso) {
                (true, true) => t!("rodando, em uso"),
                (true, false) => t!("rodando"),
                (false, true) => t!("parado, em uso: liga ao gerar"),
                _ => t!("parado"),
            };
            let mut botoes = div().flex().flex_shrink_0().gap_3();
            if !rodando || !em_uso {
                botoes = botoes.child(botao().id(format!("servidor-iniciar{i}")).child(if rodando { t!("Usar") } else { t!("Iniciar") }).on_click(cx.listener(move |t, _, _, cx| t.iniciar_servidor(i, cx))));
            }
            if rodando {
                botoes = botoes.child(botao().id(format!("servidor-parar{i}")).child(t!("Parar")).on_click(cx.listener(move |t, _, _, cx| t.parar_servidor(i, cx))));
            }
            botoes = botoes.child(botao().id(format!("servidor-remover{i}")).child(t!("Remover")).on_click(cx.listener(move |t, _, _, cx| t.remover_servidor(i, cx))));
            corpo = corpo.child(
                div().flex().items_center().gap_3().style("background-color: var(--cartao); border: 1px solid var(--borda); border-radius: 8px; padding: 12px 16px")
                    .child(div().flex_1().min_w(px(0.0)).child(format!("{}  ·  {estado}", s.label)).child(nota(&tf!("{} · {} · porta {}", s.model_pipeline, s.working_dir, s.port))))
                    .child(botoes),
            );
        }
        // a da imagem de teste é da outra aba
        if !a.situacao.is_empty() && a.teste.is_none() {
            corpo = corpo.child(div().id("servidor-situacao").style("white-space: pre-wrap; overflow-wrap: anywhere").child(a.situacao.clone()));
        }
        corpo
            .child(titulo(t!("Adicionar servidor")))
            .child(div().flex().gap_3()
                .child(campo("servidor-nome", t!("Nome"), &a.nome, false, cx, |f| &mut f.gerador.nome))
                .child(campo("servidor-pipeline", t!("Modelo (ex.: qwen-image)"), &a.pipeline, false, cx, |f| &mut f.gerador.pipeline))
                .child(campo("servidor-porta", t!("Porta"), &a.porta, false, cx, |f| &mut f.gerador.porta)))
            .child(div().flex().gap_3().items_end()
                .child(campo("servidor-pasta", t!("Pasta do server.py"), &a.pasta, false, cx, |f| &mut f.gerador.pasta))
                .child(botao().id("servidor-escolher").child(t!("Escolher pasta…")).on_click(cx.listener(|t, _, _, cx| t.escolher(Alvo::Servidor, cx)))))
            .child(div().flex().gap_3().items_end()
                .child(campo("servidor-caminho", t!("Caminho ou repositório do modelo (vazio = padrão do servidor)"), &a.caminho, false, cx, |f| &mut f.gerador.caminho))
                .child(principal().id("servidor-adicionar").child(t!("Adicionar servidor")).on_click(cx.listener(|t, _, _, cx| t.adicionar_servidor(cx)))))
    }

    pub(super) fn escolheu_servidor(&mut self, pasta: &PathBuf) {
        self.form.gerador.pasta = pasta.display().to_string();
    }
}

/// Como o Cerne Code grava a conexão na configuração do gerador.
fn endereco_da_conexao(c: &Conexao) -> String {
    if c.id == "openrouter" { c.id.clone() } else { format!("custom:{}", c.id) }
}

fn escolha(id: String, nome: &str, escolhida: bool) -> Div {
    botao().id(id).when(escolhida, |d| d.style("border-color: var(--acento); background-color: var(--escolhido)")).child(nome.to_string())
}

fn rotulado(rotulo: &str, opcoes: Div) -> Div {
    div().flex().flex_col().gap_2().child(nota(rotulo)).child(opcoes)
}
