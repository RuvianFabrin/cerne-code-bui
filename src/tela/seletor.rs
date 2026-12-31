//! Os seletores do topo, como no Cerne Code: o tipo, a conexão (só nas criadas pelo usuário) e o modelo. Escolher o
//! modelo já o põe na sessão; fechar antes disso não muda nada.

use super::paineis::{Acao, Origem, TIPOS, botao};
use super::*;
use crate::models::ProviderKind;
use crate::provedor::Modelo;
use crate::lingua::{t, tf};

/// A OpenRouter lista centenas de modelos.
const MAX_LISTADOS: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Qual {
    Tipo,
    Conexao,
    Modelo,
}

impl Qual {
    fn id(self) -> &'static str {
        match self {
            Self::Tipo => "seletor-tipo",
            Self::Conexao => "seletor-conexao",
            Self::Modelo => "seletor-modelo",
        }
    }
}

#[derive(Debug)]
pub(super) struct Seletor {
    pub(super) qual: Qual,
    pub(super) filtro: String,
    /// Esquerda e pé do botão, de onde a lista desce.
    lugar: (f32, f32),
    /// Trocar o tipo muda a posição dos botões: confere de novo por alguns quadros.
    conferir: u8,
}

impl Tela {
    fn abrir_seletor(&mut self, qual: Qual, cx: &mut Context<Self>) {
        cx.notify();
        if self.seletor.as_ref().is_some_and(|s| s.qual == qual) {
            self.seletor = None;
            return;
        }
        let da_sessao = self.sessoes.get(self.atual).and_then(|s| self.conexoes.iter().position(|c| c.id == s.config.conexao()));
        // sem conexão ainda não há modelo para listar
        let qual = if da_sessao.is_none() { Qual::Tipo } else { qual };
        if let Some(i) = da_sessao {
            self.escolher_conexao(i, cx);
        }
        self.ir_ao_seletor(qual);
    }

    pub(super) fn ir_ao_seletor(&mut self, qual: Qual) {
        let lugar = self.seletor.as_ref().map_or((0.0, 0.0), |s| s.lugar);
        self.seletor = Some(Seletor { qual, filtro: String::new(), lugar, conferir: 3 });
    }

    /// Falta o modelo para enviar: abre a lista em vez de só avisar.
    pub(super) fn pedir_modelo(&mut self, cx: &mut Context<Self>) {
        if self.painel != Painel::Conversa {
            self.fechar_painel(cx);
        }
        self.seletor = None;
        self.abrir_seletor(Qual::Modelo, cx);
        self.aviso = t!("Escolha um modelo para esta sessão.").into();
    }

    pub(super) fn cuidar_do_seletor(&mut self, window: &mut Window) {
        let Some(s) = self.seletor.as_mut().filter(|s| s.conferir > 0) else { return };
        s.conferir -= 1;
        window.request_animation_frame();
        if let Some(b) = window.bounds_of(s.qual.id()) {
            s.lugar = (b.origin.x, b.origin.y + b.size.height);
        }
    }

    fn escolheu_tipo(&mut self, tipo: ProviderKind, cx: &mut Context<Self>) {
        match self.conexoes.iter().filter(|c| c.tipo == tipo).count() {
            0 => self.configurar_conexoes(Acao::Nova, cx),
            n => {
                self.escolher_tipo(tipo, cx);
                self.ir_ao_seletor(if n > 1 { Qual::Conexao } else { Qual::Modelo });
            }
        }
    }

    fn escolheu_modelo(&mut self, m: &Modelo, cx: &mut Context<Self>) {
        self.seletor = None;
        cx.notify();
        // o mesmo de antes: só muda algo se o usuário deu um contexto a ele
        let ajustado = self.modelos_da_conexao().iter().any(|(x, o)| x.id == m.id && matches!(o, Origem::Ajustado | Origem::Usuario));
        if !ajustado && self.em_uso().is_some_and(|(i, modelo)| i == self.form.conexao && modelo == m.id) {
            return;
        }
        self.aplicar_modelo(&m.id, m.contexto, cx);
    }

    fn em_uso(&self) -> Option<(usize, &str)> {
        let s = self.sessoes.get(self.atual)?;
        Some((self.conexoes.iter().position(|c| c.id == s.config.conexao())?, &s.modelo))
    }

    fn filtrados(&self) -> Vec<Modelo> {
        let filtro = self.seletor.as_ref().map(|s| s.filtro.trim().to_lowercase()).unwrap_or_default();
        self.modelos_da_conexao().into_iter().map(|(m, _)| m).filter(|m| m.id.to_lowercase().contains(&filtro)).collect()
    }

    /// `true`: a tecla era da lista aberta, e não da caixa de texto.
    pub(super) fn tecla_do_seletor(&mut self, k: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(s) = &mut self.seletor else { return false };
        cx.prevent_default();
        cx.notify();
        match k.key.as_str() {
            "Escape" => self.seletor = None,
            "BackSpace" => drop(s.filtro.pop()),
            "Return" | "KP_Enter" => {
                if s.qual == Qual::Modelo && !s.filtro.trim().is_empty() && let Some(m) = self.filtrados().into_iter().next() {
                    self.escolheu_modelo(&m, cx);
                }
            }
            _ if s.qual == Qual::Modelo && !k.modifiers.control && !k.modifiers.alt => {
                s.filtro.extend(k.key_char.iter().flat_map(|c| c.chars()).filter(|c| !c.is_control()));
            }
            _ => {}
        }
        true
    }

    /// Os botões do topo. Com uma lista aberta mostram o que está sendo escolhido; sem ela, o que a sessão usa.
    pub(super) fn seletores(&self, cx: &mut Context<Self>) -> Div {
        let em_uso = self.em_uso();
        let i = if self.seletor.as_ref().is_some_and(|s| s.qual != Qual::Tipo) && self.form.conexao < self.conexoes.len() { Some(self.form.conexao) } else { em_uso.map(|u| u.0) };
        let conexao = i.and_then(|i| self.conexoes.get(i));
        let modelo = em_uso.filter(|u| Some(u.0) == i && !u.1.is_empty()).map_or(t!("Escolher modelo"), |u| u.1);
        let tipo = conexao.map_or(t!("Escolher tipo"), |c| TIPOS.iter().find(|t| t.0 == c.tipo).map_or(c.nome.as_str(), |t| t.1.t()));
        let cor = self.tema.cor("suave");
        let um = |qual: Qual, nome: &'static str, texto: &str, cx: &mut Context<Self>| {
            let aberto = self.seletor.as_ref().is_some_and(|s| s.qual == qual);
            botao().id(qual.id()).attr("aria-label", nome).attr("title", nome).flex().items_center().gap_2()
                .style(format!("min-width: 0; padding: 8px 10px 8px 13px; border-color: var({})", if aberto { "--acento" } else { "--botao-borda" }))
                .child(div().flex_1().min_w(px(0.0)).style("overflow: hidden; text-overflow: ellipsis; white-space: nowrap").child(texto.to_string()))
                .child(ajustes::desenho(&self.amb, "abre-lista", cor, 14.0, || r#"<path stroke-width="2.4" d="M6 9l6 6 6-6"/>"#.into()))
                .on_click(cx.listener(move |t, _, _, cx| t.abrir_seletor(qual, cx)))
        };
        let mut linha = div().flex_1().min_w(px(0.0)).flex().flex_wrap().items_center().gap_2().child(um(Qual::Tipo, t!("Tipo de conexão"), tipo, cx).w(px(148.0)));
        if let Some(c) = conexao.filter(|c| c.tipo == ProviderKind::Custom) {
            linha = linha.child(um(Qual::Conexao, t!("Conexão"), &c.nome, cx).style("flex: 0 1 130px; min-width: 100px"));
        }
        linha.child(um(Qual::Modelo, t!("Modelo"), modelo, cx).style("flex: 1 1 180px; max-width: 320px"))
    }

    /// A lista do seletor aberto, por cima de tudo.
    pub(super) fn lista_do_seletor(&self, cx: &mut Context<Self>) -> Option<Div> {
        let s = self.seletor.as_ref()?;
        let sobre = rgb(self.tema.cor("ativo"));
        let em_uso = self.em_uso();
        let item = |id: String, marcado: bool, nome: &str, ao_lado: &str| {
            div().id(id).attr("role", "option").flex_shrink_0().flex().items_center().gap_3().cursor_pointer().hover(move |s| s.bg(sobre))
                .style(format!("border-radius: 6px; padding: 8px 12px; line-height: 20px; user-select: none{}", if marcado { "; background-color: var(--escolhido); font-weight: 600" } else { "" }))
                .child(div().flex_1().min_w(px(0.0)).style("overflow-wrap: anywhere").child(nome.to_string()))
                .child(div().flex_shrink_0().style("color: var(--suave); font-size: 13px; font-weight: 400").child(ao_lado.to_string()))
        };
        let risco = || div().flex_shrink_0().h(px(1.0)).style("background-color: var(--borda); margin: 6px 8px");
        let configurar = |texto: &str, acao: Acao, cx: &mut Context<Self>| item("seletor-configurar".into(), false, texto, "").style("color: var(--acento)").on_click(cx.listener(move |t, _, _, cx| t.configurar_conexoes(acao, cx)));
        let (w, h) = (f32::from(self.tamanho.width), f32::from(self.tamanho.height));
        let largura: f32 = if s.qual == Qual::Modelo { 400.0 } else { 270.0 };
        let topo = s.lugar.1 + 6.0;
        let mut opcoes = div().id("seletor-opcoes").flex().flex_col().max_h(px((h - topo - 150.0).clamp(80.0, 380.0))).overflow_y_scroll().style("scrollbar-width: thin");
        let mut caixa = div().flex().flex_col();
        match s.qual {
            Qual::Tipo => {
                for (i, (tipo, nome)) in TIPOS.into_iter().enumerate() {
                    let marcado = self.conexoes.get(self.form.conexao).is_some_and(|c| c.tipo == tipo) && em_uso.is_some();
                    opcoes = opcoes.child(item(format!("tipo-topo{i}"), marcado, nome.t(), &self.onde_fica(tipo)).on_click(cx.listener(move |t, _, _, cx| t.escolheu_tipo(tipo, cx))));
                }
                caixa = caixa.child(opcoes).child(risco()).child(configurar(t!("Conexões e chaves…"), Acao::Nenhuma, cx));
            }
            Qual::Conexao => {
                for (i, c) in self.conexoes.iter().enumerate().filter(|(_, c)| c.tipo == ProviderKind::Custom) {
                    opcoes = opcoes.child(item(format!("conexao-topo{i}"), i == self.form.conexao, &c.nome, "").on_click(cx.listener(move |t, _, _, cx| {
                        t.escolher_conexao(i, cx);
                        t.ir_ao_seletor(Qual::Modelo);
                    })));
                }
                caixa = caixa.child(opcoes).child(risco()).child(configurar(t!("+ Nova conexão…"), Acao::Nova, cx));
            }
            Qual::Modelo => {
                let achados = self.filtrados();
                let nenhum = achados.is_empty() && s.filtro.is_empty();
                if achados.len() > 6 || !s.filtro.is_empty() {
                    let (texto, cor) = if s.filtro.is_empty() { (t!("Digite para filtrar"), "--suave") } else { (s.filtro.as_str(), "--texto") };
                    caixa = caixa.child(div().id("seletor-filtro").flex_shrink_0().style(format!("border: 1px solid var(--botao-borda); border-radius: 6px; padding: 7px 12px; margin-bottom: 6px; line-height: 20px; color: var({cor}); overflow: hidden; white-space: nowrap")).child(texto.to_string()));
                }
                if !nenhum {
                    for (i, m) in achados.iter().take(MAX_LISTADOS).enumerate() {
                        let marcado = em_uso == Some((self.form.conexao, m.id.as_str()));
                        let ctx = m.contexto.map(|n| format!("{}k", n / 1000)).unwrap_or_default();
                        let m = m.clone();
                        opcoes = opcoes.child(item(format!("modelo{i}"), marcado, &m.id, &ctx).on_click(cx.listener(move |t, _, _, cx| t.escolheu_modelo(&m, cx))));
                    }
                    caixa = caixa.child(opcoes);
                    let resto = achados.len().saturating_sub(MAX_LISTADOS);
                    let nota = if achados.is_empty() { t!("Nenhum modelo com esse nome.").to_string() } else if resto > 0 { tf!("Mais {resto}: digite para filtrar.") } else { String::new() };
                    caixa = caixa.children((!nota.is_empty()).then(|| div().style("padding: 6px 12px; color: var(--suave); font-size: 13px").child(nota)));
                }
                // buscando, vazio ou com erro; com o servidor parado ainda dá para escolher os que já se conhece
                if nenhum || self.form.falhou() {
                    let erro = self.form.falhou();
                    caixa = caixa.child(
                        div().id("seletor-situacao").flex().flex_col().gap_2().style("padding: 8px 12px; line-height: 1.5")
                            .child(div().style("overflow-wrap: anywhere").child(self.form.situacao().to_string()))
                            .children(erro.then(|| botao().id("seletor-tentar").child(t!("Tentar de novo")).on_click(cx.listener(|t, _, _, cx| t.listar(cx))))),
                    );
                }
                caixa = caixa.child(risco()).child(configurar(t!("Adicionar modelo ou chave…"), Acao::Nenhuma, cx));
            }
        }
        let caixa = caixa.id("seletor-lista").attr("role", "listbox").absolute().w(px(largura.min(w - 16.0)))
            .left(px(s.lugar.0.min(w - largura - 8.0).max(8.0))).top(px(topo))
            .style("background-color: var(--fundo); color: var(--texto); border: 1px solid var(--botao-borda); border-radius: 10px; padding: 6px; font-size: 14px")
            .on_click(|_, _, cx| cx.stop_propagation());
        Some(div().id("seletor-fundo").absolute().top(px(0.0)).left(px(0.0)).size_full().style("z-index: 15").on_click(cx.listener(|t, _, _, cx| {
            t.seletor = None;
            cx.notify();
        })).child(caixa))
    }
}
