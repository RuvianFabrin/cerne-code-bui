//! O painel do contexto: o que acontece quando a conversa não cabe mais na janela do modelo.

use super::*;
use super::agente::Turno;
use super::paineis::{botao, campo, coluna, nota, opcao, titulo};
use crate::models::FixedContextState;
use crate::lingua::{Texto, fixo, t, tf};
use tokio::sync::Notify;

/// Abaixo disto mal cabem as instruções e as ferramentas.
const MINIMO: u32 = 6_000;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Modo {
    #[default]
    Compactar,
    Simples,
    Blocos,
    Deslizante,
}

const MODOS: [(Modo, Texto, Texto); 4] = [
    (Modo::Compactar, fixo!("Compactar quando encher"), fixo!("Perto do limite do modelo, o começo da conversa vira um resumo.")),
    (Modo::Blocos, fixo!("Ctx fixo em blocos"), fixo!("Ao passar do limite, corta um bloco do começo. O servidor reaproveita o que já processou. O que sai não é resumido.")),
    (Modo::Deslizante, fixo!("Ctx fixo deslizante"), fixo!("O modelo resume, depois de cada resposta, o que saiu da janela.")),
    (Modo::Simples, fixo!("Ctx fixo simples"), fixo!("Corta o mais antigo a cada envio.")),
];

impl Modo {
    fn de(c: &FixedContextState) -> Self {
        match c {
            c if !c.enabled => Self::Compactar,
            c if c.rolling => Self::Deslizante,
            c if c.blocks => Self::Blocos,
            _ => Self::Simples,
        }
    }
}

/// Para o medidor. Com um espaço só: o BUI mede sem os repetidos, desenha com eles e cortaria o fim.
pub(super) fn rotulo(c: &FixedContextState) -> String {
    let k = c.tokens / 1000;
    match Modo::de(c) {
        Modo::Compactar => String::new(),
        Modo::Simples => tf!(" · fixo {k}k"),
        Modo::Blocos => tf!(" · {k}k em blocos"),
        Modo::Deslizante => tf!(" · {k}k deslizante"),
    }
}

/// Para o painel da fila.
pub(super) fn descricao(c: &FixedContextState) -> String {
    let modo = Modo::de(c);
    let nome = MODOS.iter().find(|m| m.0 == modo).map_or("", |m| m.1.t());
    if modo == Modo::Compactar { nome.into() } else { format!("{nome}, {} tokens", c.tokens) }
}

impl Tela {
    pub(super) fn abrir_contexto(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(s) = self.sessoes.get(self.atual) else { return };
        let ctx = &s.config.fixed_context;
        self.form = Formulario::default();
        self.form.ctx_modo = Modo::de(ctx);
        self.form.ctx_tokens = ctx.tokens.to_string();
        self.form.resumo = self.banco.resumo(&s.id).unwrap_or_default();
        self.painel = Painel::Contexto;
        self.aviso.clear();
    }

    pub(super) fn salvar_contexto(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(s) = self.sessoes.get(self.atual) else { return };
        let modo = self.form.ctx_modo;
        let mut ctx = s.config.fixed_context.clone();
        if modo != Modo::Compactar {
            match self.form.ctx_tokens.trim().replace(['.', ' '], "").parse::<u32>() {
                Ok(n) if n >= MINIMO => ctx.tokens = n,
                _ => return self.aviso = t!("O limite precisa ser um número de tokens a partir de 6000.").into(),
            }
        }
        (ctx.enabled, ctx.blocks, ctx.rolling) = (modo != Modo::Compactar, modo == Modo::Blocos, modo == Modo::Deslizante);
        // o resumo do deslizante traria de volta o que a fila tirou
        ctx.clear_per_item &= !ctx.rolling;
        match self.banco.mudar_ctx(&s.id, &ctx) {
            Ok(()) => {
                self.recarregar_sessoes();
                self.fechar_painel(cx);
                if self.turno_atual().is_some() {
                    self.aviso = t!("O ajuste do contexto vale a partir da próxima mensagem.").into();
                }
            }
            Err(e) => self.aviso = tf!("Não consegui salvar: {e:#}"),
        }
    }

    pub(super) fn compactar(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(s) = self.sessoes.get(self.atual) else { return };
        let id = s.id.clone();
        if self.turnos.contains_key(&id) {
            return self.aviso = t!("Espere o turno terminar para compactar.").into();
        }
        self.fechar_painel(cx);
        let parar = Arc::new(Notify::new());
        self.turnos.insert(id.clone(), Turno::novo(parar.clone(), t!("Compactando o contexto…")));
        let avisar = self.avisar(&id, cx);
        self.fios.spawn(crate::agente::compactar(self.amb.clone(), id, avisar, parar));
    }

    pub(super) fn painel_contexto(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.form;
        let mut corpo = coluna()
            .child(titulo(t!("Quando a conversa não cabe na janela do modelo")))
            .child(nota(t!("O chat continua inteiro na tela em todos os modos. O que muda é o que o modelo recebe, e o que já saiu não volta.")));
        for (i, (modo, nome, ajuda)) in MODOS.into_iter().enumerate() {
            corpo = corpo.child(
                opcao(format!("ctx-modo{i}"), modo == f.ctx_modo, nome.t(), ajuda.t())
                    .on_click(cx.listener(move |t, _, _, cx| {
                        t.form.ctx_modo = modo;
                        cx.notify();
                    })),
            );
        }
        if f.ctx_modo != Modo::Compactar {
            corpo = corpo.child(div().flex().child(campo("ctx-tokens", t!("Tokens por envio (instruções e memórias sempre entram)"), &f.ctx_tokens, false, cx, |f| &mut f.ctx_tokens)));
        }
        corpo = corpo.child(
            div().flex().flex_wrap().gap_3()
                .child(botao().id("ctx-salvar").child(t!("Salvar")).on_click(cx.listener(|t, _, _, cx| t.salvar_contexto(cx))))
                .child(botao().id("ctx-cancelar").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| t.fechar_painel(cx))))
                .child(botao().id("ctx-compactar").child(t!("Compactar agora")).on_click(cx.listener(|t, _, _, cx| t.compactar(cx))))
                .child(botao().id("ctx-prompt").child(t!("Editar o prompt…")).on_click(cx.listener(|t, _, _, cx| {
                    t.abrir_configuracoes(cx);
                    t.mostrar_aba(Painel::Compactacao, cx);
                }))),
        );
        if !f.resumo.is_empty() {
            corpo = corpo
                .child(titulo(t!("Resumo que o modelo recebe do que ficou para trás")))
                .child(div().style("background-color: var(--cartao); border: 1px solid var(--borda); border-radius: 8px; padding: 8px 18px").children(crate::markdown::desenhar(&crate::markdown::ler(&f.resumo))));
        }
        corpo
    }
}
