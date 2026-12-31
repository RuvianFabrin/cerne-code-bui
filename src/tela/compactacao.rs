//! A aba do prompt da compactação: o texto que ensina o modelo a resumir o começo da conversa.

use super::memoria::Edicao;
use super::paineis::{botao, coluna, nota, titulo};
use super::*;
use crate::agente::{guardar_prompt, prompt, prompt_padrao};
use crate::lingua::{t, tf};

impl Tela {
    /// Lê o que está gravado, menos por cima do que o usuário está escrevendo.
    pub(super) fn abrir_compactacao(&mut self) {
        if self.prompt.mudou() {
            return;
        }
        self.prompt = match prompt(&self.banco) {
            Ok(texto) => Edicao { base: texto.clone(), texto, erro: None },
            Err(e) => Edicao { erro: Some(tf!("Não consegui ler o prompt: {e:#}")), ..Default::default() },
        };
    }

    pub(super) fn salvar_prompt(&mut self, cx: &mut Context<Self>) {
        match guardar_prompt(&self.banco, &self.prompt.texto) {
            Ok(texto) => {
                self.aviso = if texto == prompt_padrao() { t!("Salvo: vale o prompt do Cerne Code.") } else { t!("Prompt salvo. Vale a partir da próxima compactação.") }.into();
                self.prompt = Edicao { base: texto.clone(), texto, erro: None };
            }
            Err(e) => self.aviso = tf!("Não consegui salvar: {e:#}"),
        }
        cx.notify();
    }

    /// Só troca o texto do campo: nada é gravado até salvar.
    fn trocar_prompt(&mut self, texto: String, cx: &mut Context<Self>) {
        self.prompt.texto = texto;
        self.aviso.clear();
        cx.notify();
    }

    pub(super) fn painel_compactacao(&self, cx: &mut Context<Self>) -> Div {
        let corpo = coluna().h_full().child(titulo(t!("Prompt da compactação")))
            .child(nota(t!("As instruções que o modelo segue para resumir o começo da conversa, em todas as sessões. O trecho a resumir vai depois delas, entre <conversa> e </conversa>. O ctx fixo deslizante tem um prompt próprio, que não muda aqui.")));
        let e = &self.prompt;
        if let Some(erro) = &e.erro {
            return corpo.child(div().style("color: var(--vermelho); overflow-wrap: anywhere").child(erro.clone()));
        }
        let campo = div().flex().flex_col().flex_1().min_h(px(240.0)).style("border: 1px solid var(--botao-borda); border-radius: 8px; background-color: var(--campo); padding: 6px").child(
            // como o campo da memória
            textarea().id("prompt-texto").attr("styled", "false").w_full().flex_1().min_h(px(0.0))
                .style("field-sizing: content; border-style: none; background-color: var(--campo); color: var(--texto); font-family: system-ui")
                .value(e.texto.clone())
                .on_input(cx.listener(|t, e: &ChangeEvent, _, cx| {
                    t.prompt.texto.clone_from(&e.value);
                    cx.notify();
                })),
        );
        let (mudou, padrao) = (e.mudou(), e.texto.trim() == prompt_padrao());
        let estado = match () {
            () if mudou => t!("Alterado, ainda não salvo"),
            () if padrao => t!("Em uso: o do Cerne Code"),
            () => "Em uso: o seu",
        };
        corpo.child(campo).child(
            div().flex().flex_wrap().items_center().gap_3()
                .child(botao().id("prompt-salvar").child(t!("Salvar")).on_click(cx.listener(|t, _, _, cx| t.salvar_prompt(cx))))
                .children(mudou.then(|| botao().id("prompt-descartar").child(t!("Descartar")).on_click(cx.listener(|t, _, _, cx| t.trocar_prompt(t.prompt.base.clone(), cx)))))
                .children((!padrao).then(|| botao().id("prompt-padrao").child(t!("Voltar ao do Cerne Code")).on_click(cx.listener(|t, _, _, cx| t.trocar_prompt(prompt_padrao().into(), cx)))))
                .child(div().flex_1().style("color: var(--suave); font-size: 13px; text-align: right; white-space: nowrap").child(estado)),
        )
    }
}
