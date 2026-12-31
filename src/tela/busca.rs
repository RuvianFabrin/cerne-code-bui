//! A aba Pesquisa: qual buscador o modelo usa na internet.

use super::paineis::{botao, campo, campo_de_chave, coluna, nota, titulo};
use super::*;
use crate::provedor::busca::{BUSCADORES, Busca, Buscador};
use crate::lingua::{t, tf};

/// O que se edita na aba, até salvar.
#[derive(Default)]
pub(super) struct Pesquisa {
    pub(super) b: Busca,
    pub(super) chave: String,
    /// Há uma chave no cofre? `None` enquanto não se sabe.
    pub(super) guardada: Option<bool>,
    pub(super) ocupado: bool,
    pub(super) situacao: String,
}

impl Tela {
    pub(super) fn abrir_busca(&mut self, cx: &mut Context<Self>) {
        self.form.busca = Pesquisa::default();
        match self.banco.busca() {
            Ok(b) => self.form.busca.b = b,
            Err(e) => self.aviso = tf!("Não consegui ler a pesquisa: {e:#}"),
        }
        self.conferir_chave(cx);
    }

    fn escolher_buscador(&mut self, buscador: Buscador, cx: &mut Context<Self>) {
        if self.form.busca.ocupado {
            return;
        }
        self.aviso.clear();
        self.form.busca = Pesquisa { b: Busca { provider: buscador, ..self.form.busca.b.clone() }, ..Default::default() };
        self.conferir_chave(cx);
    }

    /// Roda `trabalho` fora da thread da tela, porque o cofre e a internet podem demorar. O resultado só vale
    /// se o buscador na aba ainda é o mesmo.
    fn na_busca<T: Send + 'static>(
        &mut self,
        trabalho: impl Future<Output = Result<T>> + Send + 'static,
        pronto: impl FnOnce(&mut Self, Result<T>) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let buscador = self.form.busca.b.provider;
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        self.fios.spawn(async move {
            let r = trabalho.await;
            envio.send(move |cx| {
                tela.update(cx, |t, cx| {
                    if t.form.busca.b.provider == buscador {
                        pronto(t, r);
                        cx.notify();
                    }
                });
            });
        });
        cx.notify();
    }

    fn conferir_chave(&mut self, cx: &mut Context<Self>) {
        let buscador = self.form.busca.b.provider;
        if buscador.cofre().is_none() {
            return cx.notify();
        }
        let ler = async move { tokio::task::spawn_blocking(move || buscador.chave()).await? };
        self.na_busca(ler, |t, r| match r {
            Ok(c) => t.form.busca.guardada = Some(c.is_some()),
            Err(e) => t.form.busca.situacao = format!("{e:#}"),
        }, cx);
    }

    /// Confere os campos. `false`: algo impede, e o aviso diz o quê.
    fn busca_valida(&mut self) -> bool {
        let b = &mut self.form.busca.b;
        for t in [&mut b.searxng_url, &mut b.google_cse_id, &mut b.bing_endpoint] {
            *t = t.trim().trim_end_matches('/').into();
        }
        let endereco = |u: &str| u.starts_with("http://") || u.starts_with("https://");
        let falta = match b.provider {
            Buscador::Searxng if !endereco(&b.searxng_url) => t!("Escreva o endereço do SearXNG, começando com http:// ou https://."),
            Buscador::Bing if !endereco(&b.bing_endpoint) => t!("Escreva o endereço do Bing, começando com http:// ou https://."),
            Buscador::GoogleCse if b.google_cse_id.is_empty() => t!("Escreva o Search Engine ID (cx) do Google."),
            _ => "",
        };
        self.aviso = falta.into();
        falta.is_empty()
    }

    pub(super) fn salvar_busca(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.form.busca.ocupado || !self.busca_valida() {
            return;
        }
        let (b, chave) = (self.form.busca.b.clone(), self.form.busca.chave.trim().to_string());
        if b.provider.cofre().is_some() && chave.is_empty() && self.form.busca.guardada == Some(false) {
            return self.aviso = tf!("Escreva a chave de API do {}.", b.provider.nome());
        }
        if let Err(e) = self.banco.guardar_busca(&b) {
            return self.aviso = tf!("Não consegui salvar: {e:#}");
        }
        self.aviso = tf!("Pesquisa salva: {}.", b.provider.nome());
        if chave.is_empty() {
            return;
        }
        self.form.busca.ocupado = true;
        let gravar = async move { tokio::task::spawn_blocking(move || b.provider.guardar_chave(&chave)).await? };
        self.na_busca(gravar, |t, r| {
            t.form.busca.ocupado = false;
            match r {
                Ok(()) => {
                    t.form.busca.chave.clear();
                    t.form.busca.guardada = Some(true);
                }
                Err(e) => t.aviso = tf!("Não consegui guardar a chave: {e:#}"),
            }
        }, cx);
    }

    fn tirar_chave_da_busca(&mut self, cx: &mut Context<Self>) {
        if self.form.busca.ocupado {
            return;
        }
        self.form.busca.ocupado = true;
        let buscador = self.form.busca.b.provider;
        let tirar = async move { tokio::task::spawn_blocking(move || buscador.tirar_chave()).await? };
        self.na_busca(tirar, |t, r| {
            t.form.busca.ocupado = false;
            match r {
                Ok(()) => t.form.busca.guardada = Some(false),
                Err(e) => t.aviso = tf!("Não consegui tirar a chave: {e:#}"),
            }
        }, cx);
    }

    /// Uma busca de verdade com o que está na aba, salvo ou não.
    fn testar_busca(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.form.busca.ocupado || !self.busca_valida() {
            return;
        }
        let (b, digitada) = (self.form.busca.b.clone(), self.form.busca.chave.trim().to_string());
        (self.form.busca.ocupado, self.form.busca.situacao) = (true, t!("Pesquisando…").into());
        let testar = async move {
            let buscador = b.provider;
            let chave = if digitada.is_empty() { tokio::task::spawn_blocking(move || buscador.chave()).await?? } else { Some(digitada) };
            b.testar(chave.as_deref()).await
        };
        self.na_busca(testar, |t, r| {
            t.form.busca.ocupado = false;
            t.form.busca.situacao = match r {
                Ok(0) => t!("Conectou, mas não veio nenhum resultado.").into(),
                Ok(n) => tf!("✓ Funcionou: {n} resultados."),
                Err(e) => tf!("Não funcionou: {e:#}"),
            };
        }, cx);
    }

    pub(super) fn painel_busca(&self, cx: &mut Context<Self>) -> Div {
        let p = &self.form.busca;
        let mut opcoes = div().flex().flex_wrap().gap_3();
        for (buscador, id, nome) in BUSCADORES {
            opcoes = opcoes.child(botao().id(id).when(buscador == p.b.provider, |d| d.style("border-color: var(--acento)")).child(nome.t()).on_click(cx.listener(move |t, _, _, cx| t.escolher_buscador(buscador, cx))));
        }
        let explica = match p.b.provider {
            Buscador::Auto => t!("Usa o DuckDuckGo e, se vier pouco, o Brave e o Mojeek. Não precisa de conta nem de instalar nada."),
            Buscador::Searxng => t!("Um SearXNG seu, com a saída JSON ligada no settings.yml."),
            _ => t!("Precisa de uma chave de API deste serviço. Ela fica no cofre do sistema, a mesma do Cerne Code."),
        };
        let mut corpo = coluna().child(titulo(t!("Pesquisa na internet")))
            .child(nota(t!("O modelo pesquisa e lê páginas quando precisa, ou quando você pede no chat. Vale para todas as sessões, com ou sem pasta.")))
            .child(opcoes)
            .child(nota(explica));
        match p.b.provider {
            Buscador::Searxng => corpo = corpo.child(div().flex().child(campo("busca-endereco", t!("Endereço do SearXNG"), &p.b.searxng_url, false, cx, |f| &mut f.busca.b.searxng_url))),
            Buscador::GoogleCse => corpo = corpo.child(div().flex().child(campo("busca-cx", t!("Search Engine ID (cx)"), &p.b.google_cse_id, false, cx, |f| &mut f.busca.b.google_cse_id))),
            Buscador::Bing => corpo = corpo.child(div().flex().child(campo("busca-bing-endereco", t!("Endereço"), &p.b.bing_endpoint, false, cx, |f| &mut f.busca.b.bing_endpoint))),
            _ => {}
        }
        if p.b.provider.cofre().is_some() {
            let rotulo = if p.guardada.is_none() { t!("Chave de API (consultando o cofre…)") } else { t!("Chave de API") };
            let mut linha = div().flex().gap_3().items_end().child(campo_de_chave("busca-chave", rotulo, &p.chave, p.guardada, cx, |f| &mut f.busca.chave));
            if p.guardada == Some(true) {
                linha = linha.child(botao().id("busca-tirar-chave").child(t!("Remover chave")).on_click(cx.listener(|t, _, _, cx| t.tirar_chave_da_busca(cx))));
            }
            corpo = corpo.child(linha);
        }
        corpo
            .child(div().flex().gap_3()
                .child(botao().id("busca-salvar").child(t!("Salvar")).on_click(cx.listener(|t, _, _, cx| t.salvar_busca(cx))))
                .child(botao().id("busca-testar").child(t!("Testar")).on_click(cx.listener(|t, _, _, cx| t.testar_busca(cx)))))
            .children((!p.situacao.is_empty()).then(|| div().id("busca-situacao").style("overflow-wrap: anywhere").child(p.situacao.clone())))
    }
}
