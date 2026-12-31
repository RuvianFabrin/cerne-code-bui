//! O painel das memórias: a desta sessão e a geral, num campo de várias linhas.

use super::paineis::{botao, coluna, nota, titulo};
use super::*;
use crate::agente::{MEMORY_PROMPT_MAX_CHARS, SESSION_MEMORY_MAX_BYTES, memoria_geral};
use crate::lingua::{t, tf};

#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub(super) enum Qual {
    #[default]
    Geral,
    Sessao(String),
}

/// Fica guardada enquanto o app está aberto: fechar o painel ou trocar de sessão não perde o que foi escrito.
#[derive(Default)]
pub(super) struct Edicao {
    /// O que estava gravado quando a edição começou.
    pub(super) base: String,
    pub(super) texto: String,
    /// Sem conseguir ler, não deixa gravar por cima.
    pub(super) erro: Option<String>,
}

impl Edicao {
    pub(super) fn mudou(&self) -> bool {
        self.texto != self.base
    }
}

impl Tela {
    pub(super) fn abrir_memoria(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.sessoes.get(self.atual) else { return };
        self.form.qual_memoria = Qual::Sessao(s.id.clone());
        self.ler_memorias();
        cx.notify();
    }

    fn memoria_gravada(&self, qual: &Qual) -> Result<String> {
        match qual {
            Qual::Geral => memoria_geral::ler(&self.amb.pasta),
            Qual::Sessao(id) => self.banco.memoria(id),
        }
    }

    /// Traz o que está gravado, menos por cima do que o usuário está escrevendo.
    pub(super) fn ler_memorias(&mut self) {
        let Some(s) = self.sessoes.get(self.atual) else { return };
        for qual in [Qual::Geral, Qual::Sessao(s.id.clone())] {
            if self.memorias.get(&qual).is_some_and(Edicao::mudou) {
                continue;
            }
            let e = match self.memoria_gravada(&qual) {
                Ok(texto) => Edicao { base: texto.clone(), texto, erro: None },
                Err(e) => Edicao { erro: Some(tf!("Não consegui ler a memória: {e:#}")), ..Default::default() },
            };
            self.memorias.insert(qual, e);
        }
    }

    fn salvar_memoria(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let qual = self.form.qual_memoria.clone();
        let Some(e) = self.memorias.get(&qual).filter(|e| e.erro.is_none()) else { return };
        let (base, texto) = (e.base.clone(), e.texto.clone());
        let r = match &qual {
            Qual::Geral => memoria_geral::trocar(&self.amb.pasta, &base, &texto),
            Qual::Sessao(id) => self.banco.trocar_memoria(id, &base, &texto),
        };
        let gravou = match r {
            Ok(gravou) => gravou,
            Err(e) => return self.aviso = tf!("Não consegui salvar: {e:#}"),
        };
        if gravou {
            self.memorias.insert(qual, Edicao { base: texto.clone(), texto, erro: None });
            self.aviso = t!("Memória salva. Vale a partir da próxima mensagem.").into();
            return;
        }
        match self.memoria_gravada(&qual) {
            Ok(atual) => {
                self.memorias.insert(qual, Edicao { base: atual, texto, erro: None });
                self.aviso = t!("Não salvei: esta memória mudou enquanto você editava. Salvar de novo fica com o seu texto; Descartar traz o que está gravado.").into();
            }
            Err(e) => self.aviso = tf!("Não consegui salvar: {e:#}"),
        }
    }

    fn descartar_memoria(&mut self, cx: &mut Context<Self>) {
        self.memorias.remove(&self.form.qual_memoria);
        self.ler_memorias();
        self.aviso.clear();
        cx.notify();
    }

    pub(super) fn painel_memoria(&self, cx: &mut Context<Self>) -> Div {
        let qual = &self.form.qual_memoria;
        let geral = *qual == Qual::Geral;
        let mut abas = div().flex().gap_3();
        let sessao = self.sessoes.get(self.atual).map(|s| Qual::Sessao(s.id.clone())).unwrap_or_default();
        for (id, nome, alvo) in [("memoria-sessao", t!("Desta sessão"), sessao), ("memoria-geral", t!("Geral"), Qual::Geral)] {
            // o ponto avisa que há texto não salvo na outra aba
            let nome = if self.memorias.get(&alvo).is_some_and(Edicao::mudou) { format!("{nome} •") } else { nome.into() };
            let borda = if alvo == *qual { "var(--acento)" } else { "var(--botao-borda)" };
            abas = abas.child(botao().id(id).style(format!("border-color: {borda}")).child(nome).on_click(cx.listener(move |t, _, _, cx| {
                t.form.qual_memoria = alvo.clone();
                t.aviso.clear();
                cx.notify();
            })));
        }
        let (ajuda, dica) = if geral {
            (t!("Vale para todas as sessões: preferências suas, convenções, decisões já tomadas. O modelo acrescenta fatos aqui. Edite ou apague livremente."), t!("Vazia ainda. O modelo registra aqui o que vale lembrar sempre, ou você escreve."))
        } else {
            (t!("Só desta sessão. Vai inteira para o modelo em todo turno e nunca é compactada."), t!("Vazia ainda. O modelo registra aqui o que importa, ou você escreve."))
        };
        let corpo = coluna().h_full().child(titulo(t!("Memória"))).child(abas).child(nota(ajuda));
        let Some(e) = self.memorias.get(qual) else { return corpo };
        if let Some(erro) = &e.erro {
            return corpo.child(div().style("color: var(--vermelho); overflow-wrap: anywhere").child(erro.clone()));
        }
        // o id muda com a memória: cada uma tem o seu cursor e o seu desfazer
        let id = match qual {
            Qual::Geral => "memoria-texto-geral".to_string(),
            Qual::Sessao(s) => format!("memoria-texto-{s}"),
        };
        let alvo = qual.clone();
        let campo = div().id("memoria-campo").relative().flex().flex_col().flex_1().min_h(px(200.0)).style("border: 1px solid var(--botao-borda); border-radius: 8px; background-color: var(--campo); padding: 6px")
            .children(e.texto.is_empty().then(|| div().absolute().top(px(9.0)).left(px(9.0)).style("pointer-events: none; z-index: 1; color: var(--suave)").style(format!("font-size: {}px; line-height: 1.5", self.aparencia.caixa)).child(dica)))
            .child(
                // `flex_1` e não 100% de altura, que vira zero com o campo vazio; `field-sizing` é o que faz o BUI quebrar as linhas compridas
                textarea().id(id).attr("styled", "false").w_full().flex_1().min_h(px(0.0))
                    .style("field-sizing: content; border-style: none; background-color: var(--campo); color: var(--texto); font-family: system-ui")
                    .value(e.texto.clone())
                    .on_input(cx.listener(move |t, e: &ChangeEvent, _, cx| {
                        if let Some(m) = t.memorias.get_mut(&alvo) {
                            m.texto.clone_from(&e.value);
                        }
                        cx.notify();
                    })),
            );
        let (letras, bytes) = (e.texto.trim().chars().count(), e.texto.len());
        let ctx_fixo = self.sessoes.get(self.atual).is_some_and(|s| s.config.fixed_context.enabled);
        let (tamanho, cor) = if geral && letras > MEMORY_PROMPT_MAX_CHARS {
            (tf!("{letras} caracteres: só os {MEMORY_PROMPT_MAX_CHARS} do fim vão para o modelo."), "ambar")
        } else if !geral && ctx_fixo && bytes > SESSION_MEMORY_MAX_BYTES {
            (tf!("{bytes} bytes. Vai inteira, mas com ctx fixo o modelo só grava até {SESSION_MEMORY_MAX_BYTES}: ao acrescentar, pode apagar linhas antigas."), "ambar")
        } else {
            (tf!("{letras} caracteres"), "suave")
        };
        let descartar = e.mudou().then(|| botao().id("memoria-descartar").child(t!("Descartar")).on_click(cx.listener(|t, _, _, cx| t.descartar_memoria(cx))));
        corpo.child(campo).child(
            div().flex().items_center().gap_3()
                .child(botao().id("memoria-salvar").child(t!("Salvar")).on_click(cx.listener(|t, _, _, cx| t.salvar_memoria(cx))))
                .children(descartar)
                .child(div().flex_1().min_w(px(0.0)).style(format!("color: var(--{cor}); font-size: 13px; text-align: right")).child(tamanho)),
        )
    }
}
