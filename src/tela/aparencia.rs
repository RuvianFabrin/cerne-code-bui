//! Fonte, tamanho das letras e zoom, como a seção Aparência do Cerne Code.

use std::ops::RangeInclusive;

use super::paineis::{botao, coluna, nota, titulo};
use super::*;
use crate::aparencia::{FONTES, LETRA, ZOOM};
use crate::lingua::{self, Lingua, t, tf};

type Campo = fn(&mut Aparencia) -> &mut u32;

impl Tela {
    pub(super) fn mudar_aparencia(&mut self, nova: Aparencia, cx: &mut Context<Self>) {
        if nova == self.aparencia {
            return;
        }
        self.aviso.clear();
        if nova.zoom != self.aparencia.zoom {
            self.aviso = t!("O zoom vale na próxima vez que você abrir o app.").into();
        }
        self.aparencia = nova;
        self.aparencia.aplicar();
        if let Err(e) = self.banco.guardar_aparencia(&self.aparencia) {
            self.aviso = tf!("Não consegui guardar a aparência: {e:#}");
        }
        // outra letra muda a altura de tudo, como uma janela de outra largura
        self.tamanho = size(px(0.0), px(0.0));
        cx.notify();
    }

    fn mudar_lingua(&mut self, l: Lingua, cx: &mut Context<Self>) {
        lingua::usar(l);
        self.aviso.clear();
        // o que ficou escrito no idioma de antes
        self.form.mcp.esconder_conectores();
        if let Err(e) = self.banco.guardar_preferencia("idioma", l.chave()) {
            self.aviso = tf!("Não consegui guardar o idioma: {e:#}");
        }
        self.tamanho = size(px(0.0), px(0.0));
        cx.notify();
    }

    pub(super) fn painel_aparencia(&self, cx: &mut Context<Self>) -> Div {
        let mut fontes = div().flex().flex_wrap().gap_3();
        for (id, nome, _) in FONTES {
            let marca = if self.aparencia.fonte == id { "●" } else { "○" };
            fontes = fontes.child(botao().id(format!("fonte-{id}")).style(format!("font-family: {}", familia(id))).child(format!("{marca} {nome}")).on_click(cx.listener(move |t, _, _, cx| {
                let nova = Aparencia { fonte: id.into(), ..t.aparencia.clone() };
                t.mudar_aparencia(nova, cx);
            })));
        }
        let mut linguas = div().flex().flex_wrap().gap_3();
        for l in Lingua::TODAS {
            let marca = if l == lingua::atual() { "●" } else { "○" };
            linguas = linguas.child(botao().id(format!("lingua-{}", l.chave())).child(format!("{marca} {}", l.nome())).on_click(cx.listener(move |t, _, _, cx| t.mudar_lingua(l, cx))));
        }
        let a = &self.aparencia;
        coluna()
            .child(titulo(t!("Idioma do Cerne")))
            .child(linguas)
            .child(nota(t!("Muda as telas na hora. O idioma da conversa por voz fica na aba Voz, e o modelo responde no idioma em que você escrever.")))
            .child(titulo(t!("Fonte")))
            .child(fontes)
            .child(titulo(t!("Tamanho das letras")))
            .child(self.medida("conversa", t!("Conversa"), format!("{} px", a.conversa), LETRA, 1, |a| &mut a.conversa, cx))
            .child(self.medida("caixa", t!("Caixa de texto"), format!("{} px", a.caixa), LETRA, 1, |a| &mut a.caixa, cx))
            .child(
                div().style(format!("background-color: var(--cartao); border: 1px solid var(--borda); border-radius: 10px; padding: 14px 18px; font-size: {}px; line-height: 1.55", a.conversa))
                    .child(t!("Assim fica o texto da conversa: ação, coração, 0123456789.")),
            )
            .child(titulo(t!("Zoom")))
            .child(self.medida("zoom", t!("Tudo na tela"), format!("{}%", a.zoom), ZOOM, 5, |a| &mut a.zoom, cx))
            .child(nota(t!("O zoom vale na próxima vez que você abrir o app.")))
            .child(botao().id("aparencia-padrao").style("margin-top: 8px").child(t!("Voltar ao padrão")).on_click(cx.listener(|t, _, _, cx| t.mudar_aparencia(Aparencia::default(), cx))))
    }

    #[allow(clippy::too_many_arguments)]
    fn medida(&self, id: &str, nome: &str, valor: String, limites: RangeInclusive<u32>, passo: i32, campo: Campo, cx: &mut Context<Self>) -> Div {
        let mut linha = div().flex().items_center().gap_3().child(div().w(px(150.0)).child(nome.to_string()));
        for (sinal, texto) in [(-1, "−"), (1, "+")] {
            let limites = limites.clone();
            let b = botao().id(format!("{id}{}", if sinal < 0 { "-menos" } else { "-mais" })).attr("aria-label", if sinal < 0 { t!("Diminuir") } else { t!("Aumentar") }).style("font-size: 17px").child(texto)
                .on_click(cx.listener(move |t, _, _, cx| {
                    let mut nova = t.aparencia.clone();
                    let v = campo(&mut nova);
                    *v = v.saturating_add_signed(sinal * passo).clamp(*limites.start(), *limites.end());
                    t.mudar_aparencia(nova, cx);
                }));
            linha = linha.child(b);
            if sinal < 0 {
                linha = linha.child(div().w(px(58.0)).style("text-align: center; font-weight: 600").child(valor.clone()));
            }
        }
        linha
    }
}
