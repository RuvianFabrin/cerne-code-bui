//! O que os painéis que ocupam o lugar da conversa têm em comum, e o do modelo.

use super::*;
use crate::biblioteca::{Peca, Tipo};
use crate::agente::fila::Item;
use crate::models::{FolderEntry, ProviderKind};
use crate::tema::Tema;
use crate::provedor::{self, Modelo, conexoes::Conexao};
use crate::lingua::{Texto, fixo, t, tf, igual};

/// Acima disso, a aba mostra só os que o usuário pôs: a OpenRouter lista centenas.
const MUITOS: usize = 30;

/// Na ordem da tela. As conexões criadas pelo usuário são todas do último tipo.
pub(super) const TIPOS: [(ProviderKind, Texto); 5] = [
    (ProviderKind::Openrouter, igual("OpenRouter")),
    (ProviderKind::LlamaCpp, igual("llama.cpp")),
    (ProviderKind::Ollama, igual("Ollama")),
    (ProviderKind::LmStudio, igual("LM Studio")),
    (ProviderKind::Custom, fixo!("API da OpenAI")),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Painel {
    Conversa,
    Conexoes,
    NovaSessao,
    Contexto,
    Fila,
    Pastas,
    Memoria,
    Busca,
    Compactacao,
    Gerador,
    Servidores,
    Biblioteca,
    Mcp,
    McpDaSessao,
    Aparencia,
    Voz,
    Atualizacoes,
    Modo,
}

/// De onde vem um modelo da lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Origem {
    Servidor,
    /// O servidor lista, e o usuário deu um contexto próprio.
    Ajustado,
    Usuario,
    Sessao,
}

/// O que está aberto no lugar dos dados da conexão escolhida.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Acao {
    #[default]
    Nenhuma,
    Nova,
    Editar,
    Excluir,
}

#[derive(Default)]
pub(super) struct Formulario {
    pub(super) conexao: usize,
    pub(super) modelo: String,
    contexto: String,
    /// Os que o usuário pôs na conexão escolhida.
    salvos: Vec<Modelo>,
    chave: String,
    pub(super) lista: Vec<Modelo>,
    situacao: String,
    /// O que o servidor respondeu, quando a lista não veio.
    detalhe: String,
    /// Há chave guardada para a conexão? Vazio enquanto não se sabe.
    tem_chave: Option<bool>,
    trocar_chave: bool,
    acao: Acao,
    /// A conexão que vai ser excluída também é do Cerne Code.
    e_do_cerne: bool,
    nome: String,
    url: String,
    chave_nova: String,
    /// Os modelos da conexão nova, separados por vírgula.
    modelos_novos: String,
    pub(super) pastas: Vec<FolderEntry>,
    pub(super) pasta_nova: String,
    /// A pasta da lista que vai receber a sessão nova.
    pub(super) grupo: Option<String>,
    pub(super) ctx_modo: super::contexto::Modo,
    pub(super) ctx_tokens: String,
    pub(super) resumo: String,
    pub(super) fila_caminho: String,
    pub(super) fila_limpar: bool,
    pub(super) fila_itens: Vec<Item>,
    pub(super) fila_erro: String,
    pub(super) memoria: String,
    pub(super) qual_memoria: super::memoria::Qual,
    pub(super) gerador: super::gerador::Ajuste,
    pub(super) busca: super::busca::Pesquisa,
    pub(super) mcp: super::mcp::Cadastro,
    /// A aba da biblioteca, o que está no formulário dela e o id à espera de confirmação para excluir.
    pub(super) peca_tipo: Tipo,
    pub(super) peca: Peca,
    pub(super) peca_aberta: bool,
    pub(super) peca_excluir: Option<String>,
    /// Abas dos ajustes já abertas.
    pub(super) vistas: Vec<Painel>,
}

impl Formulario {
    /// Tudo do começo, menos o que estava sendo escrito na biblioteca: fechar a janela sem salvar não o perde.
    pub(super) fn reabrir(self) -> Self {
        let mut novo = Self { peca_tipo: self.peca_tipo, ..Default::default() };
        if self.peca_aberta {
            (novo.peca, novo.peca_aberta) = (self.peca, true);
        }
        novo
    }

    pub(super) fn situacao(&self) -> &str {
        &self.situacao
    }

    /// A lista de modelos não veio.
    pub(super) fn falhou(&self) -> bool {
        !self.detalhe.is_empty()
    }
}

impl Tela {
    /// A aba das conexões, na que a sessão usa.
    pub(super) fn abrir_conexoes(&mut self, cx: &mut Context<Self>) {
        let da_sessao = self.sessoes.get(self.atual).and_then(|s| self.conexoes.iter().position(|c| c.id == s.config.conexao()));
        self.escolher_conexao(da_sessao.unwrap_or(0), cx);
    }

    /// Do seletor do topo para a aba, na conexão que estava sendo escolhida.
    pub(super) fn configurar_conexoes(&mut self, acao: Acao, cx: &mut Context<Self>) {
        let i = self.form.conexao;
        self.seletor = None;
        self.abrir_configuracoes(cx);
        self.escolher_conexao(i, cx);
        if acao != Acao::Nenhuma {
            self.abrir_acao(acao, cx);
        }
    }

    /// A conexão que a sessão usa, ou a primeira desse tipo. Sem nenhuma, abre o formulário para criar.
    pub(super) fn escolher_tipo(&mut self, tipo: ProviderKind, cx: &mut Context<Self>) {
        let da_sessao = self.sessoes.get(self.atual).map(|s| s.config.conexao().to_string());
        let mut dele = self.conexoes.iter().enumerate().filter(|(_, c)| c.tipo == tipo);
        let i = dele.clone().find(|(_, c)| Some(&c.id) == da_sessao.as_ref()).or_else(|| dele.next()).map(|(i, _)| i);
        match i {
            Some(i) => self.escolher_conexao(i, cx),
            None => {
                self.abrir_acao(Acao::Nova, cx);
            }
        }
    }

    pub(super) fn escolher_conexao(&mut self, i: usize, cx: &mut Context<Self>) {
        self.form.conexao = i;
        self.form.acao = Acao::Nenhuma;
        self.form.chave.clear();
        (self.form.tem_chave, self.form.trocar_chave) = (None, false);
        self.form.modelo.clear();
        self.form.contexto.clear();
        self.form.salvos = self.conexoes.get(i).map(|c| self.banco.modelos(&c.id)).transpose().unwrap_or_else(|e| {
            self.aviso = tf!("Não consegui ler os modelos da conexão: {e:#}");
            None
        }).unwrap_or_default();
        self.listar(cx);
    }

    pub(super) fn listar(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        self.form.lista.clear();
        self.form.detalhe.clear();
        let Some(c) = self.conexoes.get(self.form.conexao).cloned() else { return };
        self.form.situacao = t!("Buscando os modelos…").into();
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        self.fios.spawn(async move {
            let id = c.id.clone();
            let (destino, com_chave) = (c.destino(), tokio::task::spawn_blocking(move || c.chave()).await);
            let tem_chave = matches!(&com_chave, Ok(Ok(Some(_))));
            let r = match com_chave {
                Ok(Ok(chave)) => provedor::listar_modelos(&destino, chave).await,
                Ok(Err(e)) => Err(e),
                Err(e) => Err(e.into()),
            };
            envio.send(move |cx| {
                tela.update(cx, |t, cx| {
                    // outra conexão foi escolhida enquanto esta respondia
                    if t.conexoes.get(t.form.conexao).is_none_or(|c| c.id != id) {
                        return;
                    }
                    t.form.tem_chave = Some(tem_chave);
                    match r {
                        Ok(lista) => {
                            t.form.situacao = match lista.len() {
                                0 => t!("O servidor não listou nenhum modelo.").into(),
                                1 => t!("1 modelo disponível").into(),
                                n => tf!("{n} modelos disponíveis"),
                            };
                            t.listas.insert(id, lista.iter().map(|m| m.id.clone()).collect());
                            t.form.lista = lista;
                        }
                        Err(e) => (t.form.situacao, t.form.detalhe) = (explicar(&e, &destino), format!("{e:#}")),
                    }
                    cx.notify();
                });
            });
        });
    }

    /// O que se pode escolher na conexão: a lista do servidor e os do usuário, que mandam no contexto. Com o servidor
    /// parado, também os que as sessões já usaram.
    pub(super) fn modelos_da_conexao(&self) -> Vec<(Modelo, Origem)> {
        let f = &self.form;
        let mut todos: Vec<(Modelo, Origem)> = f.lista.iter()
            .map(|m| f.salvos.iter().find(|s| s.id == m.id).map_or((m.clone(), Origem::Servidor), |s| (Modelo { contexto: s.contexto.or(m.contexto), ..s.clone() }, Origem::Ajustado)))
            .collect();
        todos.extend(f.salvos.iter().filter(|s| !f.lista.iter().any(|m| m.id == s.id)).map(|s| (s.clone(), Origem::Usuario)));
        if let Some(c) = self.conexoes.get(f.conexao).filter(|_| f.lista.is_empty()) {
            for s in self.sessoes.iter().filter(|s| s.config.conexao() == c.id && !s.modelo.is_empty()) {
                if !todos.iter().any(|(m, _)| m.id == s.modelo) {
                    todos.push((Modelo { id: s.modelo.clone(), contexto: s.config.context_length }, Origem::Sessao));
                }
            }
        }
        todos
    }

    fn salvar_modelo(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let modelo = self.form.modelo.trim().to_string();
        let contexto = self.form.contexto.trim().replace(['.', ' '], "");
        let contexto = match contexto.parse::<u32>() {
            _ if contexto.is_empty() => None,
            Ok(n) if n >= 1024 => Some(n),
            _ => return self.aviso = t!("O contexto precisa ser um número de tokens (ex.: 64000).").into(),
        };
        if modelo.is_empty() {
            return self.aviso = t!("Escreva o nome do modelo.").into();
        }
        let mut salvos = self.form.salvos.clone();
        let novo = Modelo { id: modelo, contexto };
        match salvos.iter_mut().find(|m| m.id == novo.id) {
            Some(m) => *m = novo.clone(),
            None => salvos.push(novo.clone()),
        }
        if !self.guardar_modelos(salvos) {
            return;
        }
        self.form.modelo.clear();
        self.form.contexto.clear();
        self.aviso = tf!("Modelo {} salvo na conexão.", novo.id);
        // a sessão aberta já o usa: o contexto novo vale para ela na hora
        let (c, s) = (&self.conexoes[self.form.conexao], self.sessoes.get(self.atual));
        if let Some(s) = s.filter(|s| s.config.conexao() == c.id && s.modelo == novo.id && s.config.context_length != novo.contexto) {
            match self.banco.mudar_modelo(&s.id, c, &novo.id, novo.contexto) {
                Ok(()) => {
                    self.uso.remove(&s.id);
                    self.aviso.push_str(t!(" A sessão aberta já usa o novo contexto."));
                    self.recarregar_sessoes();
                }
                Err(e) => self.aviso = tf!("Não consegui mudar o contexto da sessão: {e:#}"),
            }
        }
    }

    fn remover_modelo(&mut self, id: &str, cx: &mut Context<Self>) {
        cx.notify();
        let salvos = self.form.salvos.iter().filter(|m| m.id != id).cloned().collect();
        if self.guardar_modelos(salvos) {
            self.aviso.clear();
        }
    }

    fn guardar_modelos(&mut self, salvos: Vec<Modelo>) -> bool {
        let Some(c) = self.conexoes.get(self.form.conexao) else { return false };
        match self.banco.guardar_modelos(&c.id, &salvos) {
            Ok(()) => {
                self.form.salvos = salvos;
                true
            }
            Err(e) => {
                self.aviso = tf!("Não consegui salvar os modelos: {e:#}");
                false
            }
        }
    }

    /// Põe o modelo da conexão escolhida na sessão aberta.
    pub(super) fn aplicar_modelo(&mut self, modelo: &str, contexto: Option<u32>, cx: &mut Context<Self>) {
        cx.notify();
        let (Some(c), Some(s)) = (self.conexoes.get(self.form.conexao), self.sessoes.get(self.atual)) else { return };
        match self.banco.mudar_modelo(&s.id, c, modelo, contexto) {
            Ok(()) => {
                self.uso.remove(&s.id);
                self.aviso.clear();
                self.recarregar_sessoes();
                if self.painel != Painel::Conversa {
                    self.fechar_painel(cx);
                }
            }
            Err(e) => self.aviso = tf!("Não consegui mudar o modelo: {e:#}"),
        }
    }

    fn guardar_chave(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.conexoes.get(self.form.conexao) else { return };
        if self.form.chave.trim().is_empty() {
            self.aviso = t!("Cole a chave antes de guardar.").into();
            return cx.notify();
        }
        match c.guardar_chave(self.form.chave.trim()) {
            Ok(()) => {
                self.form.chave.clear();
                self.form.trocar_chave = false;
                self.aviso = t!("Chave guardada no cofre do sistema.").into();
                self.listar(cx);
            }
            Err(e) => self.aviso = format!("{e:#}"),
        }
        cx.notify();
    }

    fn abrir_acao(&mut self, acao: Acao, cx: &mut Context<Self>) {
        self.aviso.clear();
        self.form.acao = acao;
        self.form.chave_nova.clear();
        self.form.modelos_novos.clear();
        (self.form.nome, self.form.url) = match self.conexoes.get(self.form.conexao) {
            Some(c) if acao == Acao::Editar => (c.nome.clone(), c.url.clone()),
            _ => Default::default(),
        };
        self.form.e_do_cerne = acao == Acao::Excluir && self.conexoes.get(self.form.conexao).is_some_and(Conexao::e_do_cerne);
        cx.notify();
    }

    fn nome_e_endereco(&mut self) -> Option<(String, String)> {
        let (nome, url) = (self.form.nome.trim(), self.form.url.trim().trim_end_matches('/'));
        if nome.is_empty() || !["http://", "https://"].iter().any(|p| url.strip_prefix(p).is_some_and(|r| !r.is_empty())) {
            self.aviso = t!("Preencha o nome e um endereço que comece com http:// ou https://.").into();
            return None;
        }
        Some((nome.into(), url.into()))
    }

    /// As sessões que usam a conexão, e se o agente trabalha em alguma delas.
    fn uso_da_conexao(&self, id: &str) -> (usize, bool) {
        let dela = || self.sessoes.iter().filter(|s| s.config.conexao() == id);
        (dela().count(), dela().any(|s| self.turnos.contains_key(&s.id)))
    }

    fn salvar_conexao(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let i = self.form.conexao;
        let Some((nome, url)) = self.nome_e_endereco() else { return };
        let Some(antes) = self.conexoes.get(i).filter(|c| c.tipo == ProviderKind::Custom).cloned() else { return };
        let c = Conexao { nome, url, ..antes.clone() };
        let mudou = c.url != antes.url;
        let r = self.banco.guardar_conexao(&c).and_then(|()| if mudou { self.banco.esquecer_visao(&c.id) } else { Ok(()) });
        if let Err(e) = r {
            return self.aviso = tf!("Não consegui salvar a conexão: {e:#}");
        }
        if mudou {
            self.visao.retain(|(id, _), _| *id != c.id);
        }
        self.conexoes[i] = c;
        self.aviso.clear();
        self.escolher_conexao(i, cx);
    }

    fn excluir_conexao(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let i = self.form.conexao;
        let Some(c) = self.conexoes.get(i).filter(|c| c.tipo == ProviderKind::Custom).cloned() else { return };
        // um turno pode ter começado com a pergunta aberta
        if self.uso_da_conexao(&c.id).1 {
            return self.aviso = t!("Não excluí: o agente está usando esta conexão.").into();
        }
        if let Err(e) = self.banco.excluir_conexao(&c.id) {
            return self.aviso = tf!("Não consegui excluir a conexão: {e:#}");
        }
        self.conexoes.remove(i);
        self.visao.retain(|(id, _), _| *id != c.id);
        self.aviso.clear();
        // o cofre pode demorar a responder
        self.fios.spawn_blocking(move || {
            if let Err(e) = c.esquecer_chave() {
                eprintln!("a chave da conexão excluída ficou no cofre: {e:#}");
            }
        });
        self.escolher_conexao(self.conexoes.iter().position(|c| c.tipo == ProviderKind::Custom).unwrap_or(0), cx);
    }

    fn adicionar_conexao(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some((nome, url)) = self.nome_e_endereco() else { return };
        let c = Conexao { id: uuid::Uuid::new_v4().to_string(), tipo: ProviderKind::Custom, nome, url, contexto: None, visao: false };
        let chave = self.form.chave_nova.trim();
        let r = if chave.is_empty() { Ok(()) } else { c.guardar_chave(chave) };
        match r.and_then(|()| self.banco.guardar_conexao(&c)) {
            Ok(()) => {
                let mut modelos: Vec<Modelo> = Vec::new();
                for id in self.form.modelos_novos.split([',', '\n']).map(str::trim).filter(|m| !m.is_empty()) {
                    if !modelos.iter().any(|m| m.id == id) {
                        modelos.push(Modelo { id: id.into(), contexto: None });
                    }
                }
                if !modelos.is_empty() && let Err(e) = self.banco.guardar_modelos(&c.id, &modelos) {
                    self.aviso = tf!("A conexão foi criada, mas não consegui salvar os modelos: {e:#}");
                }
                self.conexoes.push(c);
                self.escolher_conexao(self.conexoes.len() - 1, cx);
            }
            Err(e) => self.aviso = tf!("Não consegui adicionar: {e:#}"),
        }
    }

    #[cfg(test)]
    pub(super) fn modelo_com_erro(&self) -> bool {
        self.form.situacao.starts_with("Nenhum servidor respondeu") && !self.form.detalhe.is_empty()
    }

    /// Como o botão Adicionar, sem perguntar ao servidor nem ao cofre do sistema.
    #[cfg(test)]
    pub(super) fn preencher_conexao(&mut self, nome: &str, modelos: &str, cx: &mut Context<Self>) {
        (self.form.nome, self.form.url, self.form.modelos_novos) = (nome.into(), "http://127.0.0.1:9/v1".into(), modelos.into());
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn preencher_modelo(&mut self, nome: &str, contexto: &str, cx: &mut Context<Self>) {
        (self.form.modelo, self.form.contexto) = (nome.into(), contexto.into());
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn parar_de_responder(&mut self, cx: &mut Context<Self>) {
        self.form.lista.clear();
        (self.form.situacao, self.form.detalhe) = ("Nenhum servidor respondeu em http://127.0.0.1:9/v1. Ele está ligado?".into(), "erro".into());
        cx.notify();
    }

    /// Mostra uma conexão do usuário sem perguntar ao servidor nem ao cofre do sistema.
    #[cfg(test)]
    pub(super) fn mostrar_conexao(&mut self, c: Conexao, tem_chave: bool) {
        self.conexoes.insert(0, c);
        self.form = Formulario { tem_chave: Some(tem_chave), situacao: "1 modelo disponível".into(), ..Default::default() };
        self.form.lista = vec![Modelo { id: "qwen4-35b".into(), contexto: Some(64_000) }];
    }

    pub(super) fn painel_conexoes(&self, cx: &mut Context<Self>) -> Div {
        let corpo = coluna().style("gap: 20px; padding-top: 4px; padding-bottom: 28px").child(titulo(t!("Conexões"))).child(self.escolha_da_conexao(cx));
        match self.conexoes.get(self.form.conexao) {
            Some(c) if self.form.acao != Acao::Nova => corpo.child(self.cartao_da_conexao(c, cx)),
            _ => corpo,
        }
    }

    /// Os nomes dos modelos de uma conexão: os postos nela, os que o servidor listou desde que o app abriu e os usados.
    fn nomes_dos_modelos(&self, i: usize, c: &Conexao) -> Vec<String> {
        if i == self.form.conexao {
            return self.modelos_da_conexao().into_iter().map(|(m, _)| m.id).collect();
        }
        let mut nomes = self.listas.get(&c.id).cloned().unwrap_or_default();
        let postos = self.banco.modelos(&c.id).unwrap_or_default().into_iter().map(|m| m.id);
        let usados = self.sessoes.iter().filter(|s| s.config.conexao() == c.id && !s.modelo.is_empty()).map(|s| s.modelo.clone());
        for n in postos.chain(usados) {
            if !nomes.contains(&n) {
                nomes.push(n);
            }
        }
        nomes
    }

    /// Onde roda o servidor de cada tipo.
    pub(super) fn onde_fica(&self, tipo: ProviderKind) -> String {
        let dele: Vec<&Conexao> = self.conexoes.iter().filter(|c| c.tipo == tipo).collect();
        match (tipo, dele.len()) {
            (ProviderKind::Custom, 0) => t!("Nenhuma conexão").into(),
            (ProviderKind::Custom, 1) => t!("1 conexão").into(),
            (ProviderKind::Custom, n) => tf!("{n} conexões"),
            (ProviderKind::Openrouter, _) => t!("Na internet").into(),
            _ if dele.iter().all(|c| c.local()) => t!("Local").into(),
            _ => t!("Na rede").into(),
        }
    }

    fn escolha_da_conexao(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.form;
        let atual = self.conexoes.get(f.conexao);
        let tipo = if f.acao == Acao::Nova { Some(ProviderKind::Custom) } else { atual.map(|c| c.tipo) };
        let mut tipos = div().flex().flex_wrap().gap_2();
        for (i, (t, nome)) in TIPOS.into_iter().enumerate() {
            tipos = tipos.child(
                marcavel(format!("tipo{i}"), tipo == Some(t)).style("flex: 1 1 116px; padding: 10px 12px")
                    .child(div().style("font-size: 15px; font-weight: 600; line-height: 1.4; white-space: nowrap").child(nome.t()))
                    .child(div().style("color: var(--suave); font-size: 13px; line-height: 1.4; white-space: nowrap").child(self.onde_fica(t)))
                    .on_click(cx.listener(move |tela, _, _, cx| tela.escolher_tipo(t, cx))),
            );
        }
        let caixa = cartao().child(tipos);
        if tipo != Some(ProviderKind::Custom) {
            return caixa;
        }
        let mut minhas = lista();
        for (i, c) in self.conexoes.iter().enumerate().filter(|(_, c)| c.tipo == ProviderKind::Custom) {
            let escolhida = f.acao != Acao::Nova && i == f.conexao;
            let nomes = self.nomes_dos_modelos(i, c);
            let modelos = match nomes.len() {
                0 => t!("Nenhum modelo ainda").to_string(),
                1..=3 => nomes.join(", "),
                n => tf!("{} e mais {}", nomes[..3].join(", "), n - 3),
            };
            minhas = minhas.child(marcavel(format!("conexao{i}"), escolhida).child(rotulo_marcado(escolhida, &c.nome, &modelos)).on_click(cx.listener(move |t, _, _, cx| t.escolher_conexao(i, cx))));
        }
        let dados = div().flex().flex_col().gap(px(14.0)).style("border-top: 1px solid var(--borda); padding-top: 16px")
            .child(nota(t!("Para qualquer servidor que use o formato de API da OpenAI: ChatGPT, Claude, Kimi, Qwen, vLLM ou um servidor seu. Cada conexão tem o seu nome e os seus modelos.")))
            .child(minhas);
        caixa.child(dados.child(if f.acao == Acao::Nova {
            self.dados_da_conexao(cx)
        } else {
            botao().id("nova-conexao").child(t!("+ Nova conexão")).on_click(cx.listener(|t, _, _, cx| t.abrir_acao(Acao::Nova, cx)))
        }))
    }

    /// Tudo o que é da conexão escolhida: endereço, chave, servidor e modelos.
    fn cartao_da_conexao(&self, c: &Conexao, cx: &mut Context<Self>) -> Div {
        let mut topo = div().flex().items_center().gap_2()
            .child(div().flex_1().min_w(px(0.0)).child(div().style("font-size: 17px; font-weight: 600; line-height: 1.4; overflow-wrap: anywhere").child(c.nome.clone()))
                .child(div().style("color: var(--suave); font-size: 13px; line-height: 1.5; overflow-wrap: anywhere").child(c.url.clone())));
        if c.tipo == ProviderKind::Custom && self.form.acao == Acao::Nenhuma {
            topo = topo.child(botao().id("editar-conexao").child(t!("Editar")).on_click(cx.listener(|t, _, _, cx| t.abrir_acao(Acao::Editar, cx))))
                .child(botao().id("excluir-conexao").style("color: var(--vermelho)").child(t!("Excluir")).on_click(cx.listener(|t, _, _, cx| t.abrir_acao(Acao::Excluir, cx))));
        }
        let caixa = cartao().child(topo);
        match self.form.acao {
            Acao::Excluir => caixa.child(self.confirmar_exclusao(c, cx)),
            Acao::Editar | Acao::Nova => caixa.child(self.dados_da_conexao(cx)),
            Acao::Nenhuma => caixa
                .children(c.aceita_chave().then(|| self.chave_da_conexao(c, cx)))
                .child(self.resposta_do_servidor(cx))
                .child(self.modelos_no_cartao(c, cx)),
        }
    }

    fn chave_da_conexao(&self, c: &Conexao, cx: &mut Context<Self>) -> Div {
        let f = &self.form;
        // sem chave a OpenRouter não responde: o campo já vem aberto
        let falta = f.tem_chave == Some(false) && !c.local();
        if f.trocar_chave || falta {
            let mut linha = div().flex().gap_3().items_end()
                .child(campo_de_chave("chave", if f.tem_chave == Some(true) { t!("Nova chave de API") } else { t!("Chave de API") }, &f.chave, f.tem_chave, cx, |f| &mut f.chave))
                .child(botao().id("guardar-chave").child(t!("Guardar chave")).on_click(cx.listener(|t, _, _, cx| t.guardar_chave(cx))));
            if f.trocar_chave {
                linha = linha.child(botao().id("cancelar-chave").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| {
                    t.form.trocar_chave = false;
                    t.form.chave.clear();
                    cx.notify();
                })));
            }
            return linha;
        }
        let (estado, acao) = match f.tem_chave {
            None => (t!("Conferindo…"), None),
            Some(true) => (t!("No cofre do sistema"), Some(t!("Trocar"))),
            Some(false) => (t!("Sem chave. Um servidor local costuma não precisar"), Some(t!("Pôr uma chave"))),
        };
        div().flex().items_center().gap_3().child(div().flex_1().min_w(px(0.0)).child(par(t!("Chave de API"), estado)))
            .children((f.tem_chave == Some(true)).then(|| selo_de_guardada(t!("Chave guardada")).id("chave-guardada")))
            .children(acao.map(|a| botao().id("trocar-chave").child(a).on_click(cx.listener(|t, _, _, cx| {
                t.form.trocar_chave = true;
                cx.notify();
            }))))
    }

    fn confirmar_exclusao(&self, c: &Conexao, cx: &mut Context<Self>) -> Div {
        let (sessoes, ocupada) = self.uso_da_conexao(&c.id);
        let mut texto = match sessoes {
            0 => t!("Nenhuma sessão usa esta conexão.").to_string(),
            1 => t!("1 sessão usa esta conexão. A conversa continua, e você escolhe outro modelo para ela.").to_string(),
            n => tf!("{n} sessões usam esta conexão. As conversas continuam, e você escolhe outro modelo para elas."),
        };
        let das_imagens = self.banco.gerador().is_ok_and(|g| g.connection_id.strip_prefix("custom:").unwrap_or(&g.connection_id) == c.id);
        if das_imagens {
            texto.push_str(t!(" O gerador de imagem usa a chave dela e vai precisar de outra."));
        }
        texto.push_str(if self.form.e_do_cerne { t!(" No Cerne Code ela continua, com a chave.") } else { t!(" A chave dela sai do cofre do sistema.") });
        let mut botoes = div().flex().gap_2();
        if ocupada {
            texto = t!("O agente está usando esta conexão agora. Espere terminar ou aperte Parar antes de excluir.").into();
        } else {
            botoes = botoes.child(botao().id("conexao-apagar").style("color: var(--vermelho)").child(t!("Excluir a conexão")).on_click(cx.listener(|t, _, _, cx| t.excluir_conexao(cx))));
        }
        div().flex().flex_col().gap(px(12.0)).style("border: 1px solid var(--vermelho); border-radius: 8px; padding: 14px 16px")
            .child(div().style("font-size: 15px; font-weight: 600; line-height: 1.5; overflow-wrap: anywhere").child(tf!("Excluir a conexão “{}”?", c.nome)))
            .child(nota(&texto))
            .child(botoes.child(self.cancelar_acao(cx)))
    }

    fn cancelar_acao(&self, cx: &mut Context<Self>) -> Div {
        botao().id("cancelar-conexao").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| t.abrir_acao(Acao::Nenhuma, cx)))
    }

    /// Os campos de uma conexão nova ou da que está sendo editada.
    fn dados_da_conexao(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.form;
        let nova = f.acao == Acao::Nova;
        let confirmar = if nova {
            principal().id("adicionar").child(t!("Adicionar conexão")).on_click(cx.listener(|t, _, _, cx| t.adicionar_conexao(cx)))
        } else {
            principal().id("salvar-conexao").child(t!("Salvar")).on_click(cx.listener(|t, _, _, cx| t.salvar_conexao(cx)))
        };
        div().flex().flex_col().gap(px(14.0)).style("border-top: 1px solid var(--borda); padding-top: 16px")
            .child(div().style("font-weight: 600").child(if nova { t!("Nova conexão") } else { t!("Editar conexão") }))
            .child(
                div().flex().gap_3()
                    .child(campo("nova-nome", t!("Nome (ex.: ChatGPT)"), &f.nome, false, cx, |f| &mut f.nome))
                    .child(campo("nova-url", t!("Endereço (ex.: https://api.openai.com/v1)"), &f.url, false, cx, |f| &mut f.url)),
            )
            .children(nova.then(|| campo("nova-chave", t!("Chave de API (se o servidor pedir)"), &f.chave_nova, true, cx, |f| &mut f.chave_nova).style("flex: none")))
            .children(nova.then(|| campo("nova-modelos", t!("Modelos, separados por vírgula (vazio: os que o servidor listar)"), &f.modelos_novos, false, cx, |f| &mut f.modelos_novos).style("flex: none")))
            .child(
                div().flex().gap_2().child(confirmar).child(self.cancelar_acao(cx)),
            )
    }

    /// O servidor está no ar? É o que decide se há modelos para escolher.
    fn resposta_do_servidor(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.form;
        let atualizar = botao().id("listar").child(if f.falhou() { t!("Tentar de novo") } else { t!("Conferir") }).on_click(cx.listener(|t, _, _, cx| t.listar(cx)));
        let texto = div().flex_1().min_w(px(0.0));
        if f.falhou() {
            let texto = texto.child(div().style("font-size: 15px; font-weight: 600; line-height: 1.5; overflow-wrap: anywhere").child(f.situacao.clone()))
                .child(div().style("color: var(--suave); font-size: 13px; line-height: 1.5; overflow-wrap: anywhere").child(f.detalhe.clone()));
            return div().id("modelo-erro").flex().gap_3().items_center().style("border: 1px solid var(--vermelho); border-radius: 8px; padding: 12px 14px").child(texto).child(atualizar);
        }
        div().flex().gap_3().items_center().child(texto.child(par(t!("Servidor"), &f.situacao))).child(atualizar)
    }

    fn modelos_no_cartao(&self, c: &Conexao, cx: &mut Context<Self>) -> Div {
        let f = &self.form;
        let mut todos = self.modelos_da_conexao();
        let muitos = todos.len() > MUITOS;
        if muitos {
            todos.retain(|(_, o)| matches!(o, Origem::Ajustado | Origem::Usuario));
        }
        let mut linhas = lista();
        for (i, (m, origem)) in todos.into_iter().enumerate() {
            let de = match origem {
                Origem::Servidor => t!("do servidor"),
                Origem::Ajustado => t!("do servidor, com o seu contexto"),
                Origem::Usuario => t!("posto por você"),
                Origem::Sessao => t!("usado em uma sessão"),
            };
            let embaixo = m.contexto.map_or(tf!("Contexto automático  ·  {de}"), |n| tf!("Contexto de {n} tokens  ·  {de}"));
            let (id, contexto) = (m.id.clone(), m.contexto);
            let mut linha = div().flex().items_center().gap_2().style("border: 1px solid var(--borda); border-radius: 8px; padding: 10px 14px")
                .child(
                    div().flex_1().min_w(px(0.0)).child(div().style("font-size: 15px; font-weight: 500; line-height: 1.45; overflow-wrap: anywhere").child(m.id.clone()))
                        .child(div().style("color: var(--suave); font-size: 13px; line-height: 1.45").child(embaixo)),
                )
                .child(botao().id(format!("modelo-editar{i}")).child(t!("Editar")).on_click(cx.listener(move |t, _, _, cx| {
                    t.form.modelo.clone_from(&id);
                    t.form.contexto = contexto.map(|n| n.to_string()).unwrap_or_default();
                    cx.notify();
                })));
            if matches!(origem, Origem::Ajustado | Origem::Usuario) {
                let nome = if origem == Origem::Usuario { t!("Remover") } else { t!("Desfazer") };
                linha = linha.child(botao().id(format!("modelo-remover{i}")).child(nome).on_click(cx.listener(move |t, _, _, cx| t.remover_modelo(&m.id, cx))));
            }
            linhas = linhas.child(linha);
        }
        let mut ajuda = t!("São os que aparecem no seletor do topo. Os que o servidor lista já entram sozinhos; ponha aqui os que faltarem, ou edite um para mudar o contexto (vazio: automático).").to_string();
        if muitos {
            ajuda = tf!("O servidor lista {} modelos: escolha no seletor do topo. Aqui ficam só os que você puser ou mudar.", f.lista.len());
        }
        let editando = self.modelos_da_conexao().iter().any(|(m, _)| m.id == f.modelo.trim());
        div().flex().flex_col().gap(px(14.0)).style("border-top: 1px solid var(--borda); padding-top: 16px")
            .child(div().child(div().style("font-size: 16px; font-weight: 600; line-height: 1.4; margin-bottom: 4px; overflow-wrap: anywhere").child(tf!("Modelos de {}", c.nome))).child(nota(&ajuda)))
            .child(linhas)
            .child(
                div().flex().flex_col().gap(px(14.0)).style("border-top: 1px solid var(--borda); padding-top: 16px")
                    .child(div().style("font-weight: 600").child(if editando { t!("Editar modelo") } else { t!("Adicionar modelo") }))
                    .child(
                        div().flex().gap_3().items_end()
                            .child(campo("modelo", t!("Nome do modelo"), &f.modelo, false, cx, |f| &mut f.modelo).style("flex: 2 1 0"))
                            .child(campo("contexto", t!("Contexto em tokens"), &f.contexto, false, cx, |f| &mut f.contexto))
                            .child(principal().id("salvar-modelo").child(if editando { t!("Salvar") } else { t!("Adicionar") }).on_click(cx.listener(|t, _, _, cx| t.salvar_modelo(cx)))),
                    ),
            )
    }

    pub(super) fn fechar_painel(&mut self, cx: &mut Context<Self>) {
        // atrás dos ajustes a conversa continuou no lugar
        let continua = self.painel.ajuste();
        self.painel = Painel::Conversa;
        self.aviso.clear();
        if !continua {
            self.ir_para_o_fim();
        }
        cx.notify();
    }
}

/// Um `div` e não um `button`: o do BUI tem letra de 11 px, ignora as cores da página e segura a roda do mouse.
pub(super) fn botao() -> Div {
    let sobre = rgb(Tema::atual().cor("ativo"));
    div().attr("role", "button").flex_shrink_0().cursor_pointer().hover(move |s| s.bg(sobre)).style(
        "background-color: var(--botao); color: var(--texto); border: 1px solid var(--botao-borda); border-radius: 8px; padding: 8px 15px; \
         width: fit-content; font-size: 14px; font-weight: 500; line-height: 20px; white-space: nowrap; user-select: none",
    )
}

/// A ação de um cartão.
pub(super) fn principal() -> Div {
    let sobre = rgb(Tema::atual().cor("destaque-sobre"));
    botao().hover(move |s| s.bg(sobre)).style("background-color: var(--destaque); color: var(--no-destaque); border-color: transparent")
}

/// Um assunto do painel, separado dos outros por uma moldura.
pub(super) fn cartao() -> Div {
    div().flex().flex_col().gap(px(16.0)).style("border: 1px solid var(--botao-borda); border-radius: 12px; padding: 18px 20px 20px")
}

pub(super) fn marcavel(id: String, escolhido: bool) -> Div {
    let cores = if escolhido { "border: 1px solid var(--acento); background-color: var(--escolhido)" } else { "border: 1px solid var(--borda)" };
    let sobre = rgb(Tema::atual().cor(if escolhido { "escolhido" } else { "cartao" }));
    div().id(id).cursor_pointer().hover(move |s| s.bg(sobre)).style(format!("{cores}; border-radius: 8px; padding: 10px 14px; user-select: none"))
}

fn rotulo_marcado(escolhido: bool, nome: &str, embaixo: &str) -> Div {
    let marca = if escolhido { "color: var(--acento)" } else { "color: var(--suave)" };
    div().flex().items_center().gap_3()
        .child(div().flex_shrink_0().style(marca).child(if escolhido { "●" } else { "○" }))
        .child(
            div().flex_1().min_w(px(0.0)).child(div().style("font-size: 15px; font-weight: 500; line-height: 1.45; overflow-wrap: anywhere").child(nome.to_string()))
                .when(!embaixo.is_empty(), |d| d.child(div().style("color: var(--suave); font-size: 13px; line-height: 1.45; overflow-wrap: anywhere").child(embaixo.to_string()))),
        )
}

fn par(nome: &str, valor: &str) -> Div {
    div().child(div().style("color: var(--suave); font-size: 13px; line-height: 1.5").child(nome.to_string()))
        .child(div().style("font-size: 15px; line-height: 1.5; overflow-wrap: anywhere").child(valor.to_string()))
}

/// Por que a lista não veio, em palavras de quem usa. O erro inteiro aparece embaixo.
fn explicar(e: &anyhow::Error, destino: &provedor::Destino) -> String {
    let texto = format!("{e:#}");
    match e.downcast_ref::<reqwest::Error>() {
        Some(r) if r.is_connect() || r.is_timeout() => tf!("Nenhum servidor respondeu em {}. Ele está ligado?", destino.base_url),
        _ if [401, 403].iter().any(|c| texto.contains(&tf!("o servidor respondeu {}", c))) => t!("O servidor recusou o acesso: confira a chave de API.").into(),
        _ => t!("Não consegui listar os modelos.").into(),
    }
}

pub(super) fn coluna() -> Div {
    div().w_full().max_w(px(COLUNA)).mx_auto().px(px(20.0)).pt_2().pb_4().flex().flex_col().gap(px(14.0))
}

/// Itens de uma lista comprida, mais juntos que os blocos do painel.
pub(super) fn lista() -> Div {
    div().flex().flex_col().gap_2()
}

/// Uma entre várias opções: o nome e o que ela faz.
pub(super) fn opcao(id: impl Into<SharedString>, escolhida: bool, nome: &str, ajuda: &str) -> Div {
    let (borda, marca) = if escolhida { ("var(--acento)", "●") } else { ("var(--borda)", "○") };
    div().id(id).cursor_pointer().style(format!("border: 1px solid {borda}; border-radius: 10px; padding: 14px 18px; user-select: none"))
        .child(div().style("font-weight: 600; margin-bottom: 4px").child(format!("{marca}  {nome}")))
        .child(nota(ajuda))
}

pub(super) fn titulo(texto: &str) -> Div {
    div().mt_4().style("font-size: 18px; font-weight: 600; line-height: 1.4").child(texto.to_string())
}

pub(super) fn nota(texto: &str) -> Div {
    div().style("color: var(--suave); font-size: 14px; line-height: 1.55; padding-right: 12px; overflow-wrap: anywhere").child(texto.to_string())
}

/// O sinal de que já há uma chave no cofre.
pub(super) fn selo_de_guardada(texto: &str) -> Div {
    div().flex_shrink_0().style("color: var(--verde); font-size: 14px; font-weight: 600; line-height: 1.55; white-space: nowrap").child(format!("✓ {texto}"))
}

/// Um campo de chave. Com uma já guardada, diz isso ao lado do nome e mostra bolinhas no lugar dela, que nunca volta à tela.
pub(super) fn campo_de_chave(id: &'static str, rotulo: &str, valor: &str, guardada: Option<bool>, cx: &mut Context<Tela>, onde: fn(&mut Formulario) -> &mut String) -> Div {
    let tem = guardada == Some(true);
    let nome = div().flex().items_center().gap_3().child(nota(rotulo)).children(tem.then(|| selo_de_guardada(t!("Chave guardada")).id(format!("{id}-guardada"))));
    let entrada = entrada(id, valor, cx, onde).input_type("password");
    div().flex_1().min_w(px(0.0)).child(nome).child(if tem { entrada.placeholder(t!("••••••••••••••••  cole outra para trocar")) } else { entrada })
}

pub(super) fn campo(id: &'static str, rotulo: &str, valor: &str, segredo: bool, cx: &mut Context<Tela>, onde: fn(&mut Formulario) -> &mut String) -> Div {
    let entrada = entrada(id, valor, cx, onde);
    div().flex_1().min_w(px(0.0)).child(nota(rotulo)).child(if segredo { entrada.input_type("password") } else { entrada })
}

fn entrada(id: &'static str, valor: &str, cx: &mut Context<Tela>, onde: fn(&mut Formulario) -> &mut String) -> Div {
    // 15,5 px: o BUI ignora o tamanho do campo quando é igual ao do texto em volta
    input().id(id).attr("styled", "false").w_full().h(px(38.0))
        .style("background-color: var(--campo); color: var(--texto); border: 1px solid var(--botao-borda); border-radius: 8px; font-family: system-ui; font-size: 15.5px; display: block").mt_1().value(valor.to_string()).on_input(cx.listener(move |t, e: &ChangeEvent, _, cx| {
        onde(&mut t.form).clone_from(&e.value);
        cx.notify();
    }))
}
