//! O aviso de versão nova: pergunta, mostra o download andando e reabre o app já atualizado.

use super::paineis::{coluna, nota, opcao, principal, titulo};
use super::*;
use crate::atualizar::{self, Nova, Origem, VERSAO};
use crate::lingua::{t, tf};

#[derive(Default)]
pub(super) enum Fase {
    #[default]
    Nada,
    Procurando,
    Ha(Nova),
    /// Quantos bytes já vieram.
    Baixando(Nova, u64, tokio::task::AbortHandle),
    Instalando(Nova),
    Pronta(Nova),
}

#[derive(Default)]
pub(super) struct Atualizacao {
    pub(super) fase: Fase,
    /// A janela do aviso está na tela.
    pub(super) aberta: bool,
    pub(super) erro: String,
    /// O resultado da última procura, para a aba.
    pub(super) situacao: String,
}

fn mega(b: u64) -> String {
    crate::lingua::decimal(format!("{:.1}", b as f64 / 1e6))
}

fn parte(nova: &Nova, veio: u64) -> f32 {
    veio as f32 / nova.pacote.as_ref().map_or(1, |p| p.bytes).max(1) as f32 * 100.0
}

impl Tela {
    fn pasta_da_atualizacao(&self) -> std::path::PathBuf {
        self.amb.pasta.join("atualizacao")
    }

    fn procura_ao_abrir(&self) -> bool {
        self.banco.preferencia("procurar_atualizacao").ok().flatten().is_none_or(|p| p != "nao")
    }

    /// Uma vez, quando o app abre. Sem internet, não incomoda.
    pub fn atualizacao_ao_abrir(&mut self, cx: &mut Context<Self>) {
        atualizar::apagar_o_velho();
        if self.banco.preferencia("atualizado_para").ok().flatten().is_some_and(|v| v == VERSAO) {
            self.aviso = tf!("✓ O Cerne foi atualizado para a versão {VERSAO}.");
            let _ = self.banco.guardar_preferencia("atualizado_para", "");
            atualizar::limpar(&self.pasta_da_atualizacao());
        }
        if self.procura_ao_abrir() {
            self.procurar_atualizacao(Origem::padrao(), false, cx);
        }
    }

    /// `pedida`: o usuário clicou, e quer saber também quando não há nada ou deu errado.
    pub(super) fn procurar_atualizacao(&mut self, origem: Origem, pedida: bool, cx: &mut Context<Self>) {
        if !matches!(self.atualizacao.fase, Fase::Nada | Fase::Ha(_)) {
            return;
        }
        self.atualizacao.fase = Fase::Procurando;
        self.atualizacao.situacao.clear();
        self.atualizacao.erro.clear();
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        self.fios.spawn(async move {
            let r = atualizar::procurar(&origem).await;
            envio.send(move |cx| tela.update(cx, |t, cx| {
                let a = &mut t.atualizacao;
                a.fase = Fase::Nada;
                match r {
                    Ok(Some(nova)) => (a.fase, a.aberta) = (Fase::Ha(nova), true),
                    Ok(None) if pedida => a.situacao = t!("✓ Você já está na versão mais nova.").into(),
                    Err(e) if pedida => a.situacao = tf!("Não consegui procurar: {e:#}."),
                    _ => {}
                }
                cx.notify();
            }));
        });
        cx.notify();
    }

    fn baixar_atualizacao(&mut self, cx: &mut Context<Self>) {
        let Fase::Ha(nova) = &self.atualizacao.fase else { return };
        let (nova, Some(pacote)) = (nova.clone(), nova.pacote.clone()) else { return };
        self.atualizacao.erro.clear();
        let (tela, envio, pasta) = (cx.entity(), cx.ui_sender(), self.pasta_da_atualizacao());
        let (t2, e2, n2) = (tela.clone(), envio.clone(), nova.clone());
        let tarefa = self.fios.spawn(async move {
            let andou = |n| {
                let tela = t2.clone();
                e2.send(move |cx| tela.update(cx, |t, cx| {
                    if let Fase::Baixando(_, veio, _) = &mut t.atualizacao.fase {
                        *veio = n;
                    }
                    cx.notify();
                }));
            };
            let r = atualizar::baixar(pacote, pasta, andou).await;
            envio.send(move |cx| tela.update(cx, |t, cx| t.baixou_atualizacao(n2, r, cx)));
        });
        self.atualizacao.fase = Fase::Baixando(nova, 0, tarefa.abort_handle());
        cx.notify();
    }

    fn baixou_atualizacao(&mut self, nova: Nova, r: Result<std::path::PathBuf>, cx: &mut Context<Self>) {
        // cancelado no último instante
        if !matches!(self.atualizacao.fase, Fase::Baixando(..)) {
            return;
        }
        cx.notify();
        let arquivo = match r {
            Ok(a) => a,
            Err(e) => return self.falhou_atualizacao(nova, tf!("Não consegui baixar: {e:#}")),
        };
        self.atualizacao.fase = Fase::Instalando(nova.clone());
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        self.fios.spawn_blocking(move || {
            let r = atualizar::instalar(&nova, &arquivo);
            envio.send(move |cx| tela.update(cx, |t, cx| {
                match r {
                    Ok(()) => {
                        // só para a versão nova dar a notícia: se não gravar, ela abre calada
                        let _ = t.banco.guardar_preferencia("atualizado_para", &nova.versao);
                        atualizar::limpar(&t.pasta_da_atualizacao());
                        t.atualizacao.fase = Fase::Pronta(nova);
                        t.atualizacao.aberta = true;
                    }
                    Err(e) => t.falhou_atualizacao(nova, tf!("Não consegui instalar: {e:#}")),
                }
                cx.notify();
            }));
        });
    }

    fn falhou_atualizacao(&mut self, nova: Nova, erro: String) {
        self.atualizacao = Atualizacao { fase: Fase::Ha(nova), aberta: true, erro, ..Default::default() };
    }

    fn cancelar_atualizacao(&mut self, cx: &mut Context<Self>) {
        if let Fase::Baixando(nova, _, tarefa) = &self.atualizacao.fase {
            tarefa.abort();
            self.atualizacao.fase = Fase::Ha(nova.clone());
        }
        cx.notify();
    }

    fn mostrar_atualizacao(&mut self, sim: bool, cx: &mut Context<Self>) {
        self.atualizacao.aberta = sim;
        cx.notify();
    }

    /// Esc fecha o aviso, e o que estiver baixando continua.
    pub(super) fn tecla_da_atualizacao(&mut self, tecla: &str, cx: &mut Context<Self>) -> bool {
        if !self.atualizacao.aberta {
            return false;
        }
        if tecla == "Escape" {
            self.mostrar_atualizacao(false, cx);
        }
        true
    }

    fn reiniciar_atualizado(&mut self, cx: &mut Context<Self>) {
        if let Fase::Pronta(nova) = &self.atualizacao.fase {
            atualizar::reabrir_ao_sair(nova);
            cx.quit();
        }
    }

    // ---- desenho ----

    /// No pé da lateral, enquanto há algo a fazer.
    pub(super) fn etiqueta_da_atualizacao(&self, cx: &mut Context<Self>) -> Option<Div> {
        let texto = match &self.atualizacao.fase {
            Fase::Nada | Fase::Procurando => return None,
            Fase::Ha(n) => tf!("Atualizar para {}", n.versao),
            Fase::Baixando(n, veio, _) => tf!("Baixando {} · {:.0}%", n.versao, parte(n, *veio)),
            Fase::Instalando(n) => tf!("Instalando {}…", n.versao),
            Fase::Pronta(n) => tf!("Reiniciar na {}", n.versao),
        };
        Some(div().id("atualizacao").attr("role", "button").cursor_pointer()
            .style("background-color: var(--ativo); border: 1px solid var(--acento); border-radius: 8px; padding: 7px 10px; margin-bottom: 6px; font-size: 14px; font-weight: 600; user-select: none")
            .child(texto).on_click(cx.listener(|t, _, _, cx| t.mostrar_atualizacao(true, cx))))
    }

    /// A janela do aviso, por cima de tudo.
    pub(super) fn janela_da_atualizacao(&self, cx: &mut Context<Self>) -> Option<Div> {
        let a = &self.atualizacao;
        if !a.aberta {
            return None;
        }
        let depois = |nome: &'static str, cx: &mut Context<Self>| botao().id("atualizacao-depois").child(nome).on_click(cx.listener(|t, _, _, cx| t.mostrar_atualizacao(false, cx)));
        let mut botoes = div().flex().flex_wrap().justify_end().gap_2();
        let (nova, cabeca, corpo) = match &a.fase {
            Fase::Nada | Fase::Procurando => return None,
            Fase::Ha(n) => {
                botoes = botoes.child(depois(t!("Agora não"), cx));
                let corpo = if let Some(p) = &n.pacote {
                    botoes = botoes.child(principal().id("atualizacao-baixar").child(if a.erro.is_empty() { t!("Baixar e atualizar") } else { t!("Tentar de novo") }).on_click(cx.listener(|t, _, _, cx| t.baixar_atualizacao(cx))));
                    let senha = if n.instalacao.pede_senha() { t!(" Depois de baixar, o sistema pede sua senha para instalar.") } else { "" };
                    nota(&tf!("Você está na {VERSAO}. São {} MB, e suas sessões e configurações continuam como estão.{senha}", mega(p.bytes)))
                } else {
                    let pagina = n.pagina.clone();
                    botoes = botoes.child(principal().id("atualizacao-pagina").child(t!("Abrir a página")).on_click(move |_, _, _| crate::markdown::abrir_fora(pagina.as_ref())));
                    nota(&tf!("Você está na {VERSAO}. Esta cópia não se atualiza sozinha: baixe a nova pela página de versões."))
                };
                (n, tf!("O Cerne {} está disponível", n.versao), corpo)
            }
            Fase::Baixando(n, veio, _) => {
                botoes = botoes.child(botao().id("atualizacao-cancelar").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| t.cancelar_atualizacao(cx)))).child(depois(t!("Continuar usando"), cx));
                let total = n.pacote.as_ref().map_or(0, |p| p.bytes);
                let corpo = div().flex().flex_col().gap_2()
                    .child(div().id("atualizacao-progresso").flex().child(div().flex_1().child(tf!("{} de {} MB", mega(*veio), mega(total)))).child(div().style("font-weight: 600").child(format!("{:.0}%", parte(n, *veio)))))
                    .child(div().w_full().h(px(8.0)).style("background-color: var(--ativo); border-radius: 4px; overflow: hidden").child(div().h_full().style(format!("width: {:.1}%; background-color: var(--acento)", parte(n, *veio)))));
                (n, tf!("Baixando o Cerne {}", n.versao), corpo)
            }
            Fase::Instalando(n) => {
                botoes = botoes.child(depois(t!("Continuar usando"), cx));
                let que = if n.instalacao.pede_senha() { t!("Digite sua senha na janela que o sistema abriu.") } else { t!("Só um instante.") };
                (n, tf!("Instalando o Cerne {}", n.versao), nota(que))
            }
            Fase::Pronta(n) => {
                botoes = botoes.child(depois(t!("Mais tarde"), cx)).child(principal().id("atualizacao-reiniciar").child(t!("Reiniciar agora")).on_click(cx.listener(|t, _, _, cx| t.reiniciar_atualizado(cx))));
                let mut corpo = div().flex().flex_col().gap_2().child(nota(t!("Está instalado. O Cerne fecha e abre de novo já na versão nova; se preferir depois, ela vale na próxima vez que você abrir.")));
                if !self.turnos.is_empty() {
                    corpo = corpo.child(div().id("atualizacao-ocupado").style("color: var(--ambar); font-size: 14px; font-weight: 600").child(t!("O agente está trabalhando: reiniciar agora interrompe.")));
                } else if !self.rascunho.trim().is_empty() || !self.anexos.is_empty() {
                    corpo = corpo.child(div().id("atualizacao-rascunho").style("color: var(--ambar); font-size: 14px; font-weight: 600").child(t!("O que está na caixa de texto ainda não foi enviado e se perde ao reiniciar.")));
                }
                (n, tf!("O Cerne {} está pronto", n.versao), corpo)
            }
        };
        let mostra_notas = matches!(a.fase, Fase::Ha(_) | Fase::Baixando(..)) && !nova.notas.is_empty();
        let caixa = div().id("atualizacao-janela").attr("role", "dialog").flex().flex_col().gap(px(14.0)).w_full().max_w(px(520.0)).max_h(px(600.0))
            .style("background-color: var(--fundo); border: 1px solid var(--botao-borda); border-radius: 14px; padding: 22px 24px; font-size: 15px; line-height: 1.5")
            .child(div().style("font-size: 18px; font-weight: 600").child(cabeca))
            .child(corpo)
            .children(mostra_notas.then(|| div().flex().flex_col().gap_1().min_h(px(0.0)).child(div().style("font-size: 14px; font-weight: 600").child(t!("O que mudou")))
                .child(div().id("atualizacao-notas").max_h(px(260.0)).overflow_y_scroll().style("scrollbar-width: thin; background-color: var(--cartao); border: 1px solid var(--borda); border-radius: 8px; padding: 4px 16px; font-size: 14px; overflow-wrap: anywhere")
                    .children(crate::markdown::desenhar(&crate::markdown::ler(&nova.notas))))))
            .children((!a.erro.is_empty()).then(|| div().id("atualizacao-erro").style("color: var(--vermelho); font-size: 14px; overflow-wrap: anywhere").child(a.erro.clone())))
            .child(botoes);
        Some(div().id("atualizacao-fundo").absolute().top(px(0.0)).left(px(0.0)).size_full().flex().items_center().justify_center()
            .style("z-index: 20; background-color: rgba(0, 0, 0, 0.45); padding: 24px").child(caixa))
    }

    pub(super) fn painel_atualizacoes(&self, cx: &mut Context<Self>) -> Div {
        let a = &self.atualizacao;
        let sim = self.procura_ao_abrir();
        let acao = match &a.fase {
            Fase::Nada => principal().id("atualizacao-procurar").child(t!("Procurar agora")).on_click(cx.listener(|t, _, _, cx| t.procurar_atualizacao(Origem::padrao(), true, cx))),
            Fase::Procurando => nota(t!("Procurando…")),
            _ => principal().id("atualizacao-ver").child(t!("Ver a versão nova")).on_click(cx.listener(|t, _, _, cx| t.mostrar_atualizacao(true, cx))),
        };
        coluna()
            .child(titulo(t!("Atualizações")))
            .child(div().id("atualizacao-versao").child(tf!("Versão instalada: {VERSAO}")))
            .child(div().flex().child(acao))
            .children((!a.situacao.is_empty()).then(|| div().id("atualizacao-situacao").style("overflow-wrap: anywhere").child(a.situacao.clone())))
            .child(opcao("atualizacao-ao-abrir", sim, t!("Procurar quando o Cerne abre"), t!("Consulta a página de versões do Cerne no GitHub. Nada é baixado sem você confirmar, e nada sobre você ou suas conversas é enviado."))
                .on_click(cx.listener(move |t, _, _, cx| {
                    if let Err(e) = t.banco.guardar_preferencia("procurar_atualizacao", if sim { "nao" } else { "sim" }) {
                        t.aviso = tf!("Não consegui guardar a escolha: {e:#}");
                    }
                    cx.notify();
                })))
    }
}
