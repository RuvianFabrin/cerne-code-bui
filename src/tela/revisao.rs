//! As edições que o agente fez sem pedir (modo YOLO), para aceitar ou desfazer uma a uma.

use super::paineis::botao;
use super::*;
use crate::agente::revisao;
use crate::db::Edicao;
use crate::encoding::decode;
use crate::passo::desenhar_diff;
use crate::lingua::{t, tf};

/// A lista da sessão aberta.
#[derive(Default)]
pub(super) struct Revisao {
    pub(super) edicoes: Vec<Edicao>,
    /// A lista está à mostra, e não só a contagem.
    pub(super) aberta: bool,
    /// A edição com o diff à mostra.
    pub(super) vendo: Option<(i64, String)>,
}

impl Tela {
    pub(super) fn ler_edicoes(&mut self) {
        let Some(s) = self.sessoes.get(self.atual) else { return };
        match self.banco.edicoes(&s.id) {
            Ok(e) => self.revisao.edicoes = e,
            Err(e) => self.aviso = tf!("Não consegui ler as edições: {e:#}"),
        }
        let r = &mut self.revisao;
        r.aberta &= !r.edicoes.is_empty();
        if r.vendo.as_ref().is_some_and(|v| r.edicoes.iter().all(|e| e.id != v.0)) {
            r.vendo = None;
        }
    }

    fn ver_edicao(&mut self, id: i64) {
        self.revisao.vendo = None;
        match self.banco.conteudo_da_edicao(id) {
            Ok((_, antes, depois)) => {
                let texto = |b: &[u8]| decode(b).0;
                let (antes, depois) = (antes.as_deref().map(texto).unwrap_or_default(), texto(&depois));
                self.revisao.vendo = Some((id, similar::TextDiff::from_lines(&antes, &depois).unified_diff().context_radius(3).to_string()));
            }
            Err(e) => self.aviso = format!("{e:#}"),
        }
    }

    fn abrir_revisao(&mut self, cx: &mut Context<Self>) {
        self.revisao.aberta = !self.revisao.aberta;
        self.revisao.vendo = None;
        if let Some(e) = self.revisao.edicoes.first().filter(|_| self.revisao.aberta) {
            self.ver_edicao(e.id);
        }
        cx.notify();
    }

    /// Aceita ou rejeita as edições `ids`, nesta ordem, e para na primeira que não dá para desfazer.
    fn decidir(&mut self, ids: &[i64], aceitar: bool, cx: &mut Context<Self>) {
        self.aviso.clear();
        // depois de decidir uma, aparece o diff da seguinte
        let seguinte = self.revisao.vendo.as_ref().filter(|v| ids == [v.0]).and_then(|v| {
            let i = self.revisao.edicoes.iter().position(|e| e.id == v.0)?;
            self.revisao.edicoes.get(i + 1).or(self.revisao.edicoes.first()).map(|e| e.id)
        });
        let feito = if aceitar { self.banco.esquecer_edicoes(ids) } else { ids.iter().try_for_each(|&id| revisao::rejeitar(&self.banco, id)) };
        self.ler_edicoes();
        match feito {
            Ok(()) => {
                if let Some(id) = seguinte.filter(|id| self.revisao.edicoes.iter().any(|e| e.id == *id)) {
                    self.ver_edicao(id);
                }
            }
            Err(e) => self.aviso = tf!("Não consegui {}: {e:#}", if aceitar { t!("aceitar") } else { t!("desfazer") }),
        }
        cx.notify();
    }

    /// O cartão acima da caixa de texto.
    pub(super) fn cartao_da_revisao(&self, cx: &mut Context<Self>) -> Option<Div> {
        let r = &self.revisao;
        if r.edicoes.is_empty() {
            return None;
        }
        let todas: Vec<i64> = r.edicoes.iter().map(|e| e.id).collect();
        let quantas = if todas.len() == 1 { t!("1 edição para revisar").into() } else { tf!("{} edições para revisar", todas.len()) };
        let mut topo = div().flex().flex_wrap().items_center().gap_2()
            .child(div().flex_1().style("font-weight: 600; white-space: nowrap").child(quantas))
            .child(botao().id("revisar").child(if r.aberta { t!("Esconder") } else { t!("Revisar") }).on_click(cx.listener(|t, _, _, cx| t.abrir_revisao(cx))));
        if r.aberta && todas.len() > 1 {
            // da mais nova para a mais antiga: cada arquivo volta passo a passo ao que era
            let ids: Vec<i64> = todas.iter().rev().copied().collect();
            topo = topo.child(botao().id("rejeitar-todas").child(t!("Rejeitar todas")).on_click(cx.listener(move |t, _, _, cx| t.decidir(&ids, false, cx))));
        }
        if !r.aberta || todas.len() > 1 {
            topo = topo.child(botao().id("aceitar-todas").child(if todas.len() > 1 { t!("Aceitar todas") } else { t!("Aceitar") }).on_click(cx.listener(move |t, _, _, cx| t.decidir(&todas, true, cx))));
        }
        let mut cartao = div().id("revisao").style("background-color: var(--cartao); border: 1px solid var(--borda); border-radius: 10px; padding: 8px 12px; font-size: 14px").child(topo);
        if r.aberta {
            let mut lista = div().id("edicoes").mt_2().max_h(px(320.0)).overflow_y_scroll().flex().flex_col().gap_2().style("scrollbar-width: thin");
            for e in &r.edicoes {
                let id = e.id;
                let vendo = r.vendo.as_ref().filter(|v| v.0 == id);
                let mut item = div().flex_shrink_0().style("border-top: 1px solid var(--borda); padding: 8px 8px 0 0").child(
                    div().flex().items_center().gap_2()
                        .child(cabecalho_da_edicao(&e.caminho, e.nova, e.mais, e.menos).id(format!("ver-edicao{id}")).cursor_pointer().on_click(cx.listener(move |t, _, _, cx| {
                            if t.revisao.vendo.take().is_none_or(|v| v.0 != id) {
                                t.ver_edicao(id);
                            }
                            cx.notify();
                        })))
                        .child(botao().id(format!("rejeitar{id}")).child(t!("Rejeitar")).on_click(cx.listener(move |t, _, _, cx| t.decidir(&[id], false, cx))))
                        .child(botao().id(format!("aceitar{id}")).style("border-color: var(--acento)").child(t!("Aceitar")).on_click(cx.listener(move |t, _, _, cx| t.decidir(&[id], true, cx)))),
                );
                if let Some((_, diff)) = vendo {
                    item = item.child(div().mt_2().child(desenhar_diff(sem_cabecalho(diff))));
                }
                lista = lista.child(item);
            }
            cartao = cartao.child(lista);
        }
        Some(cartao)
    }
}

/// O diff sem as linhas `---` e `+++`: o caminho já está no título.
pub(super) fn sem_cabecalho(diff: &str) -> &str {
    diff.find("@@").map_or(diff, |i| &diff[i..])
}

/// A pasta apagada, o nome forte e as linhas que mudaram.
pub(super) fn cabecalho_da_edicao(caminho: &str, nova: bool, mais: u32, menos: u32) -> Div {
    let (pasta, nome) = caminho.rfind(['/', '\\']).map_or(("", caminho), |i| caminho.split_at(i + 1));
    let conta = |t: String, cor: &str| div().flex_shrink_0().style(format!("color: var(--{cor}); font-family: monospace; font-size: 12px; font-weight: 600")).child(t);
    div().flex_1().min_w(px(0.0)).attr("title", caminho.to_string()).style("line-height: 18px; user-select: none")
        .child(div().flex().items_center().gap_2()
            .child(div().min_w(px(0.0)).style("font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis").child(nome.to_string()))
            .children(nova.then(|| div().flex_shrink_0().style("color: var(--suave); font-size: 12px").child(t!("arquivo novo"))))
            .children((mais > 0).then(|| conta(format!("+{mais}"), "verde")))
            .children((menos > 0).then(|| conta(format!("-{menos}"), "vermelho"))))
        .child(div().style("color: var(--suave); font-size: 12px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis").child(pasta.to_string()))
}
