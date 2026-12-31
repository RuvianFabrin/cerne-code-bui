//! A lista de sessões: pastas e subpastas, o menu de cada linha e arrastar uma sessão para uma pasta.
//!
//! No código a pasta da lista é um grupo; `pastas` são as que o agente pode usar.

use super::ajustes::desenho;
use super::paineis::{botao, nota};
use super::*;
use crate::lingua::{t, tf};

/// Quanto o ponteiro anda até um clique virar arrasto.
const FOLGA: f32 = 6.0;
/// Faixa, nas pontas da lista, que a faz rolar durante o arrasto.
const BEIRA: f32 = 30.0;
const LARGURA_MENU: f32 = 280.0;

/// O vão entre as linhas da lista.
const VAO: f32 = 4.0;

/// Uma linha da lista: o nível de recuo e o índice em `sessoes` ou em `grupos` (na vazia, o do grupo dela).
enum Item {
    Sessao(usize, usize),
    Grupo(usize, usize),
    Vazio(usize, usize),
}

#[derive(Debug)]
pub(super) struct Menu {
    x: f32,
    y: f32,
    passo: Passo,
    nome: String,
    /// Quantas vezes ainda tentar pôr o cursor no campo do nome.
    focar: u8,
    /// O Enter foi apertado.
    confirmar: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Passo {
    /// O que dá para fazer com um grupo.
    Grupo(String),
    /// O que dá para fazer com uma sessão.
    Sessao(String),
    /// Para onde levar uma sessão.
    Mover(String),
    /// O nome de um grupo novo, com a mãe e a sessão que vai para dentro dele.
    Criar { mae: Option<String>, sessao: Option<String> },
    Renomear(String),
    Excluir(String),
    RenomearSessao(String),
    ExcluirSessao(String),
}

impl Passo {
    fn pede_nome(&self) -> bool {
        matches!(self, Self::Criar { .. } | Self::Renomear(_) | Self::RenomearSessao(_))
    }
}

pub(super) struct Levando {
    sessao: String,
    titulo: String,
    de: (f32, f32),
    em: (f32, f32),
    /// Já andou o bastante para não ser um clique.
    andou: bool,
    /// O botão já foi solto: move no próximo desenho.
    soltou: bool,
    /// Onde cairia agora: `Some(None)` é fora das pastas; `None`, em lugar nenhum.
    alvo: Option<Option<String>>,
}

impl Tela {
    fn grupo(&self, id: &str) -> Option<&Grupo> {
        self.grupos.iter().find(|g| g.id == id)
    }

    fn itens(&self) -> Vec<Item> {
        let mut itens = Vec::new();
        self.itens_de(None, 0, &mut itens);
        itens
    }

    /// Na raiz as pastas vêm antes das sessões; dentro de uma pasta, depois, como no Cerne Code.
    fn itens_de(&self, mae: Option<&str>, nivel: usize, itens: &mut Vec<Item>) {
        let sessoes = self.sessoes.iter().enumerate().filter(|(_, s)| s.grupo.as_deref() == mae).map(|(i, _)| Item::Sessao(nivel, i));
        let inicio = itens.len();
        if mae.is_some() {
            itens.extend(sessoes.clone());
        }
        for (i, g) in self.grupos.iter().enumerate().filter(|(_, g)| g.mae.as_deref() == mae) {
            itens.push(Item::Grupo(nivel, i));
            if g.aberto {
                self.itens_de(Some(&g.id), nivel + 1, itens);
            }
        }
        if mae.is_none() {
            itens.extend(sessoes);
        } else if itens.len() == inicio {
            itens.extend(self.grupos.iter().position(|g| Some(g.id.as_str()) == mae).map(|i| Item::Vazio(nivel, i)));
        }
    }

    /// A sessão está no grupo ou num subgrupo dele.
    fn dentro(&self, s: &Sessao, grupo: &str) -> bool {
        s.grupo.as_deref().is_some_and(|g| g == grupo || self.grupo(g).is_some_and(|g| g.mae.as_deref() == Some(grupo)))
    }

    pub(super) fn titulo_da_lista(&self, cx: &mut Context<Self>) -> Div {
        let sobre = rgb(self.tema.cor("ativo"));
        div().id("sessoes-titulo").flex().items_center().style("padding: 10px 2px 4px 8px; color: var(--suave); font-size: 12px; font-weight: 600")
            .child(div().flex_1().child(tf!("SESSÕES ({})", self.sessoes.len())))
            .child(div().id("nova-pasta").attr("role", "button").attr("title", t!("Criar uma pasta para organizar as sessões")).cursor_pointer().hover(move |s| s.bg(sobre))
                .style("border-radius: 6px; padding: 4px 8px; font-size: 13px; user-select: none").child(t!("+ Pasta"))
                .on_click(cx.listener(|t, e: &ClickEvent, _, cx| t.abrir_menu(&e.up.position, Passo::Criar { mae: None, sessao: None }, cx))))
    }

    pub(super) fn lista_de_sessoes(&self, cx: &mut Context<Self>) -> Div {
        let (ativo, cartao, suave) = (rgb(self.tema.cor("ativo")), rgb(self.tema.cor("cartao")), rgb(self.tema.cor("suave")));
        let alvo = self.levando.as_ref().filter(|l| l.andou).and_then(|l| l.alvo.clone());
        let ponto = || div().style("color: var(--verde)").child("●");
        // os três pontos herdam a cor da linha: só aparecem com o ponteiro nela
        let linha = |id: String, nivel: usize, acesa: bool| {
            div().id(id).cursor_pointer().flex().flex_shrink_0().items_center().gap_2().when(!acesa, |d| d.hover(move |s| s.bg(cartao).text_color(suave))).when(acesa, |d| d.bg(ativo))
                .style(format!("border-radius: 6px; padding: 5px 4px 5px {}px; font-size: 14px; font-weight: 500; user-select: none; color: {}", 8 + nivel * 16, if acesa { "var(--suave)" } else { "transparent" }))
        };
        let nome = |texto: &str| div().flex_1().min_w(px(0.0)).style("color: var(--texto); text-align: left; white-space: nowrap; overflow: hidden; text-overflow: ellipsis").child(texto.to_string());
        let mais = |id: String, dica: &'static str| div().id(id).attr("role", "button").attr("aria-label", dica).attr("title", dica).flex_shrink_0().hover(move |s| s.bg(ativo))
            .style("border-radius: 5px; padding: 0 7px; font-size: 16px; font-weight: 700; line-height: 20px").child("···");

        let mut lista = div().id("sessoes").flex_1().min_h(px(0.0)).flex().flex_col().gap(px(VAO)).overflow_y_scroll()
            .style(format!("scrollbar-width: thin; border: 1px solid {}; border-radius: 8px", if alvo == Some(None) { "var(--acento)" } else { "transparent" }));
        for item in self.itens() {
            lista = lista.child(match item {
                Item::Vazio(nivel, i) => div().id(format!("vazia{i}")).flex_shrink_0().style(format!("padding: 3px 8px 5px {}px; font-size: 13px; color: var(--suave)", 8 + nivel * 16)).child(t!("Vazia")),
                Item::Sessao(nivel, i) => {
                    let s = &self.sessoes[i];
                    let (id, no_menu, na_mao) = (s.id.clone(), s.id.clone(), (s.id.clone(), s.titulo.clone()));
                    linha(format!("sessao{i}"), nivel, i == self.atual)
                        .child(nome(&s.titulo))
                        .children(self.turnos.contains_key(&s.id).then(ponto))
                        .child(mais(format!("sessao-mais{i}"), t!("Opções da sessão")).on_click(cx.listener(move |t, e: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            t.abrir_menu(&e.up.position, Passo::Sessao(id.clone()), cx);
                        })))
                        .on_mouse_down(MouseButton::Right, cx.listener(move |t, e: &MouseDownEvent, _, cx| t.abrir_menu(&e.position, Passo::Sessao(no_menu.clone()), cx)))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |t, e: &MouseDownEvent, _, _| {
                            let de = (f32::from(e.position.x), f32::from(e.position.y));
                            t.levando = Some(Levando { sessao: na_mao.0.clone(), titulo: na_mao.1.clone(), de, em: de, andou: false, soltou: false, alvo: None });
                        }))
                        .on_click(cx.listener(move |t, e: &ClickEvent, _, cx| {
                            // soltar na própria linha depois de arrastar também chega como clique
                            let (a, b) = (&e.down.position, &e.up.position);
                            if !longe((f32::from(a.x), f32::from(a.y)), (f32::from(b.x), f32::from(b.y))) {
                                t.abrir(i, cx);
                            }
                        }))
                }
                Item::Grupo(nivel, i) => {
                    let g = &self.grupos[i];
                    let (id, no_menu, no_direito) = (g.id.clone(), g.id.clone(), g.id.clone());
                    let (aberto, cor) = (g.aberto, self.tema.cor("suave"));
                    let seta = if aberto { ("seta-aberta", "M6 9.5l6 6 6-6") } else { ("seta-fechada", "M9.5 6l6 6-6 6") };
                    let quantas = self.sessoes.iter().filter(|s| self.dentro(s, &g.id)).count();
                    let trabalhando = !aberto && self.sessoes.iter().any(|s| self.dentro(s, &g.id) && self.turnos.contains_key(&s.id));
                    linha(format!("grupo{i}"), nivel, false)
                        .when(alvo.as_ref() == Some(&Some(g.id.clone())), |d| d.style("background-color: var(--escolhido); outline: 2px solid var(--acento); outline-offset: -2px"))
                        .child(div().flex().flex_shrink_0().items_center().gap_1()
                            .child(desenho(&self.amb, seta.0, cor, 14.0, || format!(r#"<path stroke-width="2.4" d="{}"/>"#, seta.1)))
                            .child(desenho(&self.amb, "pasta", cor, 17.0, || r#"<path d="M3 7.5a2 2 0 0 1 2-2h4.2l2.2 2.4H19a2 2 0 0 1 2 2v7.6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#.into())))
                        .child(nome(&g.nome))
                        .children(trabalhando.then(ponto))
                        .child(div().flex_shrink_0().style("color: var(--suave); font-size: 12px").child(quantas.to_string()))
                        .child(mais(format!("grupo-mais{i}"), t!("Opções da pasta")).on_click(cx.listener(move |t, e: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            t.abrir_menu(&e.up.position, Passo::Grupo(no_menu.clone()), cx);
                        })))
                        .on_mouse_down(MouseButton::Right, cx.listener(move |t, e: &MouseDownEvent, _, cx| t.abrir_menu(&e.position, Passo::Grupo(no_direito.clone()), cx)))
                        .on_click(cx.listener(move |t, _, _, cx| {
                            let r = t.banco.abrir_grupo(&id, !aberto);
                            t.organizou(r, cx);
                        }))
                }
            });
        }
        lista
    }

    /// Depois de cada mudança: relê a lista ou conta o que falhou.
    fn organizou(&mut self, r: Result<()>, cx: &mut Context<Self>) {
        match r {
            Ok(()) => self.recarregar_sessoes(),
            Err(e) => self.aviso = tf!("Não consegui mudar a lista: {e:#}"),
        }
        cx.notify();
    }

    fn mover(&mut self, sessao: &str, grupo: Option<&str>, cx: &mut Context<Self>) {
        let r = self.banco.mover_sessao(sessao, grupo);
        self.organizou(r, cx);
    }

    fn excluir_sessao(&mut self, id: &str, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
        // um turno pode ter começado com a pergunta aberta
        if self.turnos.contains_key(id) {
            return self.aviso = t!("Não excluí: o agente começou a trabalhar nessa sessão.").into();
        }
        let Some(i) = self.sessoes.iter().position(|s| s.id == id) else { return };
        if let Err(e) = self.banco.excluir_sessao(id) {
            return self.aviso = tf!("Não consegui excluir a sessão: {e:#}");
        }
        let (amb, dela) = (self.amb.clone(), id.to_string());
        self.fios.spawn_blocking(move || {
            amb.trabalhos.encerrar_da(&dela);
            if let Err(e) = crate::anexos::apagar_da(&amb.pasta, &dela) {
                eprintln!("sobraram anexos da sessão excluída: {e:#}");
            }
        });
        self.uso.remove(id);
        self.notas.remove(id);
        self.continuacoes.remove(id);
        self.memorias.remove(&memoria::Qual::Sessao(id.into()));
        let aberta = i == self.atual;
        self.recarregar_sessoes();
        if self.sessoes.is_empty() {
            // `abrir` não tem o que mostrar: esvazia a conversa
            self.janela = Janela::nova(0, self.visivel);
            self.mensagens.clear();
            self.marcas.clear();
            self.vazios = (0.0, 0.0);
            self.revisao = Default::default();
            self.painel = Painel::Conversa;
        } else if aberta {
            // a que tomou o lugar dela na lista
            self.abrir(i.min(self.sessoes.len() - 1), cx);
        }
    }

    // -- arrastar --

    pub(super) fn levar(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(l) = self.levando.as_mut().filter(|l| !l.soltou) else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            self.levando = None; // soltou fora da janela
            return cx.notify();
        }
        l.em = (f32::from(e.position.x), f32::from(e.position.y));
        l.andou |= longe(l.de, l.em);
        if l.andou {
            cx.notify();
        }
    }

    pub(super) fn largar(&mut self, cx: &mut Context<Self>) {
        self.levando = self.levando.take().filter(|l| l.andou).map(|l| Levando { soltou: true, ..l });
        if self.levando.is_some() {
            cx.notify();
        }
    }

    /// No começo de cada desenho, porque só nele o BUI diz onde está cada linha.
    pub(super) fn cuidar_do_arrasto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.levando.as_ref().is_none_or(|l| !l.andou) {
            return;
        }
        self.achar_alvo(window);
        if self.levando.as_ref().is_some_and(|l| !l.soltou) {
            return self.rolar_no_arrasto(window);
        }
        if let Some(Levando { sessao, alvo: Some(alvo), .. }) = self.levando.take() {
            self.mover(&sessao, alvo.as_deref(), cx);
        }
    }

    /// Sobre uma linha, a pasta dela; no resto da lista e no título, fora das pastas.
    fn achar_alvo(&mut self, window: &Window) {
        let Some((x, y)) = self.levando.as_ref().map(|l| l.em) else { return };
        let em = |id: &str| window.bounds_of(id).is_some_and(|b| (b.origin.x..b.origin.x + b.size.width).contains(&x) && (b.origin.y..b.origin.y + b.size.height).contains(&y));
        let alvo = if em("sessoes") {
            // o vão depois de uma linha conta como ela
            Some(self.itens().into_iter().find_map(|item| {
                let (id, grupo) = match item {
                    Item::Sessao(_, i) => (format!("sessao{i}"), self.sessoes[i].grupo.clone()),
                    Item::Grupo(_, i) => (format!("grupo{i}"), Some(self.grupos[i].id.clone())),
                    Item::Vazio(_, i) => (format!("vazia{i}"), Some(self.grupos[i].id.clone())),
                };
                window.bounds_of(&id).filter(|b| (b.origin.y..b.origin.y + b.size.height + VAO).contains(&y)).map(|_| grupo)
            }).flatten())
        } else {
            em("sessoes-titulo").then_some(None)
        };
        if let Some(l) = &mut self.levando {
            l.alvo = alvo;
        }
    }

    fn rolar_no_arrasto(&mut self, window: &mut Window) {
        let Some(y) = self.levando.as_ref().filter(|l| l.alvo.is_some()).map(|l| l.em.1) else { return };
        let Some(b) = window.bounds_of("sessoes") else { return };
        let passo = if y < b.origin.y + BEIRA { -6.0 } else if y > b.origin.y + b.size.height - BEIRA { 6.0 } else { return };
        let (x, antes) = window.scroll_offset("sessoes");
        window.set_scroll_offset("sessoes", x, (antes + passo).max(0.0));
        window.request_animation_frame();
    }

    /// O nome da sessão junto do ponteiro, e onde ela cairia.
    pub(super) fn etiqueta_do_arrasto(&self) -> Option<Div> {
        let l = self.levando.as_ref().filter(|l| l.andou)?;
        let destino = match &l.alvo {
            None => t!("Solte sobre uma pasta").to_string(),
            Some(None) => t!("Fora das pastas").to_string(),
            Some(Some(g)) => tf!("Para {}", self.grupo(g).map_or(t!("a pasta"), |g| &g.nome)),
        };
        let corta = "white-space: nowrap; overflow: hidden; text-overflow: ellipsis";
        Some(div().id("arrasto-sessao").absolute().left(px(l.em.0 + 14.0)).top(px(l.em.1 + 12.0)).max_w(px(240.0))
            .style("z-index: 30; pointer-events: none; background-color: var(--fundo); border: 1px solid var(--acento); border-radius: 8px; padding: 6px 12px; font-size: 14px; line-height: 20px")
            .child(div().style(format!("font-weight: 600; {corta}")).child(l.titulo.clone()))
            .child(div().style(format!("color: var(--suave); font-size: 13px; {corta}")).child(destino)))
    }

    // -- menu --

    fn abrir_menu(&mut self, em: &Point<Pixels>, passo: Passo, cx: &mut Context<Self>) {
        self.levando = None;
        self.menu = Some(Menu { x: f32::from(em.x), y: f32::from(em.y), passo: passo.clone(), nome: String::new(), focar: 0, confirmar: false });
        self.passo(passo, cx);
    }

    fn passo(&mut self, passo: Passo, cx: &mut Context<Self>) {
        let nome = match &passo {
            Passo::Renomear(id) => self.grupo(id).map(|g| g.nome.clone()).unwrap_or_default(),
            Passo::RenomearSessao(id) => self.sessoes.iter().find(|s| s.id == *id).map(|s| s.titulo.clone()).unwrap_or_default(),
            _ => String::new(),
        };
        if let Some(m) = &mut self.menu {
            m.focar = if passo.pede_nome() { 20 } else { 0 };
            (m.passo, m.nome) = (passo, nome);
        }
        cx.notify();
    }

    /// No começo de cada desenho: o que precisa esperar o campo do nome.
    pub(super) fn cuidar_do_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.as_mut().is_some_and(|m| std::mem::take(&mut m.confirmar)) {
            return self.confirmar_nome(cx);
        }
        // o BUI só põe o cursor num campo com um clique (`focus_id` não chega ao teclado): clica no fim dele. O
        // clique só pega depois que o campo chegou à tela, alguns quadros adiante
        let Some(m) = self.menu.as_mut().filter(|m| m.focar > 0) else { return };
        window.request_animation_frame();
        let Some(b) = window.bounds_of("grupo-nome") else { return };
        if window.text_field_focused() {
            m.focar = 0;
            return;
        }
        m.focar -= 1;
        // cada tentativa numa altura: duas no mesmo ponto seriam um clique duplo, que seleciona a palavra
        let y = b.origin.y + b.size.height / 2.0 + if m.focar % 2 == 0 { 6.0 } else { -6.0 };
        let janela = window.window_handle();
        cx.ui_sender().send(move |cx| {
            if cx.window(janela).is_some_and(|w| !w.text_field_focused()) {
                cx.simulate_click(janela, b.origin.x + b.size.width - 8.0, y);
            }
        });
    }

    fn fechar_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
    }

    /// `true`: a tecla era do menu ou do arrasto, e não da conversa.
    pub(super) fn tecla_do_menu(&mut self, tecla: &str, cx: &mut Context<Self>) -> bool {
        match tecla {
            "Escape" if self.menu.is_some() || self.levando.as_ref().is_some_and(|l| l.andou) => {
                self.levando = None;
                self.fechar_menu(cx);
                true
            }
            "Return" | "KP_Enter" if self.menu.is_some() => {
                // o campo só entrega o texto ao terminar a edição, e é esta tecla que a termina: confirma no próximo desenho
                self.menu.iter_mut().for_each(|m| m.confirmar = true);
                cx.notify();
                true
            }
            _ => false,
        }
    }

    fn confirmar_nome(&mut self, cx: &mut Context<Self>) {
        let Some(m) = &self.menu else { return };
        if m.nome.trim().is_empty() {
            return;
        }
        let r = match &m.passo {
            Passo::Renomear(id) => self.banco.renomear_grupo(id, &m.nome),
            Passo::RenomearSessao(id) => self.banco.renomear_sessao(id, &m.nome),
            Passo::Criar { mae, sessao } => self.banco.criar_grupo(&m.nome, mae.as_deref()).and_then(|id| {
                if let Some(mae) = mae {
                    self.banco.abrir_grupo(mae, true)?;
                }
                sessao.as_ref().map_or(Ok(()), |s| self.banco.mover_sessao(s, Some(&id)))
            }),
            _ => return,
        };
        self.menu = None;
        self.organizou(r, cx);
    }

    pub(super) fn menu_da_lista(&self, cx: &mut Context<Self>) -> Option<Div> {
        let m = self.menu.as_ref()?;
        let sobre = rgb(self.tema.cor("ativo"));
        let opcao = |id: String, texto: &str, recuo: usize| {
            div().id(id).attr("role", "menuitem").flex_shrink_0().cursor_pointer().hover(move |s| s.bg(sobre))
                .style(format!("border-radius: 6px; padding: 7px 12px 7px {}px; line-height: 20px; user-select: none; white-space: nowrap; overflow: hidden; text-overflow: ellipsis", 12 + recuo * 18)).child(texto.to_string())
        };
        let titulo = |texto: String| div().flex_shrink_0().style("padding: 6px 12px 8px; font-weight: 600; overflow-wrap: anywhere").child(texto);
        let risco = || div().flex_shrink_0().h(px(1.0)).style("background-color: var(--borda); margin: 5px 8px");
        let ir = |texto: &str, id: &str, passo: Passo, cx: &mut Context<Self>| opcao(id.to_string(), texto, 0).on_click(cx.listener(move |t, _, _, cx| t.passo(passo.clone(), cx)));
        let cancelar = |cx: &mut Context<Self>| botao().id("menu-cancelar").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| t.fechar_menu(cx)));

        let mut caixa = div().flex().flex_col();
        let altura; // a que o menu deve ter, para não passar do fim da janela
        match &m.passo {
            Passo::Grupo(id) => {
                let g = self.grupo(id)?;
                let raiz = g.mae.is_none();
                let novo = id.clone();
                altura = 200.0;
                caixa = caixa.child(titulo(g.nome.clone()))
                    .child(opcao("grupo-sessao".into(), t!("Nova sessão aqui"), 0).on_click(cx.listener(move |t, _, _, cx| {
                        t.menu = None;
                        t.abrir_nova_sessao(cx);
                        t.form.grupo = Some(novo.clone());
                    })))
                    .children(raiz.then(|| ir(t!("Nova subpasta…"), "grupo-sub", Passo::Criar { mae: Some(id.clone()), sessao: None }, cx)))
                    .child(ir(t!("Renomear…"), "grupo-renomear", Passo::Renomear(id.clone()), cx))
                    .child(ir(t!("Excluir…"), "grupo-excluir", Passo::Excluir(id.clone()), cx).style("color: var(--vermelho)"));
            }
            Passo::Sessao(id) => {
                let s = self.sessoes.iter().find(|s| s.id == *id)?;
                altura = 170.0;
                caixa = caixa.child(titulo(s.titulo.clone()).style("white-space: nowrap; overflow: hidden; text-overflow: ellipsis"))
                    .child(ir(t!("Mover para…"), "sessao-mover", Passo::Mover(id.clone()), cx))
                    .child(ir(t!("Renomear…"), "sessao-renomear", Passo::RenomearSessao(id.clone()), cx))
                    .child(ir(t!("Excluir…"), "sessao-excluir", Passo::ExcluirSessao(id.clone()), cx).style("color: var(--vermelho)"));
            }
            Passo::ExcluirSessao(id) => {
                let (s, id) = (self.sessoes.iter().find(|s| s.id == *id)?, id.clone());
                altura = 240.0 + 20.0 * (s.titulo.chars().count() / 28) as f32;
                caixa = caixa.child(titulo(tf!("Excluir a sessão “{}”?", s.titulo)));
                let botoes = div().flex().gap_2().style("padding: 0 12px 8px");
                caixa = if self.turnos.contains_key(&id) {
                    caixa.child(div().style("padding: 0 12px 12px").child(nota(t!("O agente está trabalhando nela. Espere terminar ou aperte Parar antes de excluir.")))).child(botoes.child(cancelar(cx)))
                } else {
                    let mut texto = t!("A conversa inteira é apagada, e não dá para desfazer. Os arquivos das suas pastas ficam como estão.").to_string();
                    if self.amb.trabalhos.rodando(&id) {
                        texto.push_str(t!(" Os comandos dela em segundo plano são encerrados."));
                    }
                    caixa.child(div().style("padding: 0 12px 12px").child(nota(&texto))).child(botoes
                        .child(botao().id("sessao-apagar").style("color: var(--vermelho)").child(t!("Excluir a sessão")).on_click(cx.listener(move |t, _, _, cx| t.excluir_sessao(&id, cx))))
                        .child(cancelar(cx)))
                };
            }
            Passo::Mover(id) => {
                let s = self.sessoes.iter().find(|s| s.id == *id)?;
                let destino = |chave: String, nome: &str, recuo, grupo: Option<String>, cx: &mut Context<Self>| {
                    let (aqui, sessao) = (s.grupo == grupo, s.id.clone());
                    opcao(chave, nome, recuo).when(aqui, |d| d.style("background-color: var(--escolhido); font-weight: 600")).on_click(cx.listener(move |t, _, _, cx| {
                        t.menu = None;
                        t.mover(&sessao, grupo.as_deref(), cx);
                    }))
                };
                let mut opcoes = div().id("menu-destinos").flex().flex_col().max_h(px(300.0)).overflow_y_scroll().style("scrollbar-width: thin")
                    .child(destino("mover-raiz".into(), t!("Fora das pastas"), 0, None, cx));
                for (i, g) in self.grupos.iter().enumerate().filter(|(_, g)| g.mae.is_none()) {
                    opcoes = opcoes.child(destino(format!("mover{i}"), &g.nome, 0, Some(g.id.clone()), cx));
                    for (j, sub) in self.grupos.iter().enumerate().filter(|(_, s)| s.mae.as_ref() == Some(&g.id)) {
                        opcoes = opcoes.child(destino(format!("mover{j}"), &sub.nome, 1, Some(sub.id.clone()), cx));
                    }
                }
                altura = 110.0 + (34.0 * (self.grupos.len() + 1) as f32).min(300.0);
                caixa = caixa.child(titulo(t!("Mover para").into())).child(opcoes).child(risco())
                    .child(ir(t!("+ Nova pasta…"), "mover-nova", Passo::Criar { mae: None, sessao: Some(id.clone()) }, cx));
            }
            Passo::Criar { .. } | Passo::Renomear(_) | Passo::RenomearSessao(_) => {
                let (texto, acao) = match &m.passo {
                    Passo::Renomear(_) => (t!("Renomear a pasta").to_string(), t!("Renomear")),
                    Passo::RenomearSessao(_) => (t!("Renomear a sessão").to_string(), t!("Renomear")),
                    Passo::Criar { mae: Some(mae), .. } => (tf!("Nova subpasta em {}", self.grupo(mae)?.nome), t!("Criar")),
                    Passo::Criar { sessao: Some(_), .. } => (t!("Nova pasta para esta sessão").to_string(), t!("Criar e mover")),
                    _ => (t!("Nova pasta").to_string(), t!("Criar")),
                };
                altura = 170.0;
                caixa = caixa.child(titulo(texto)).child(div().style("padding: 0 12px 12px").child(
                    // 15,5 px: o BUI ignora o tamanho do campo quando é igual ao do texto em volta
                    input().id("grupo-nome").attr("styled", "false").attr("aria-label", t!("Nome")).w_full().h(px(38.0))
                        .style("background-color: var(--campo); color: var(--texto); border: 1px solid var(--botao-borda); border-radius: 8px; font-family: system-ui; font-size: 15.5px; display: block").value(m.nome.clone())
                        .on_input(cx.listener(|t, e: &ChangeEvent, _, cx| {
                            if let Some(m) = &mut t.menu {
                                m.nome.clone_from(&e.value);
                            }
                            cx.notify();
                        })),
                )).child(div().flex().gap_2().style("padding: 0 12px 8px")
                    .child(botao().id("grupo-confirmar").child(acao).on_click(cx.listener(|t, _, _, cx| t.confirmar_nome(cx))))
                    .child(cancelar(cx)));
            }
            Passo::Excluir(id) => {
                let (g, id) = (self.grupo(id)?, id.clone());
                altura = 190.0;
                caixa = caixa.child(titulo(tf!("Excluir a pasta {}?", g.nome)))
                    .child(div().style("padding: 0 12px 12px").child(nota(t!("Nenhuma sessão é apagada: o que está dentro dela vai para fora das pastas."))))
                    .child(div().flex().gap_2().style("padding: 0 12px 8px")
                        .child(botao().id("grupo-apagar").style("color: var(--vermelho)").child(t!("Excluir a pasta")).on_click(cx.listener(move |t, _, _, cx| {
                            t.menu = None;
                            let r = t.banco.excluir_grupo(&id);
                            t.organizou(r, cx);
                        })))
                        .child(cancelar(cx)));
            }
        }
        let (w, h) = (f32::from(self.tamanho.width), f32::from(self.tamanho.height));
        // chave por passo: o campo de nome não herda o estado do passo anterior
        let caixa = caixa.id("menu-lista").attr("role", "menu").absolute().w(px(LARGURA_MENU))
            .left(px(m.x.min(w - LARGURA_MENU - 8.0).max(8.0))).top(px((m.y + 8.0).min(h - altura - 8.0).max(8.0)))
            .style("background-color: var(--fundo); color: var(--texto); border: 1px solid var(--botao-borda); border-radius: 10px; padding: 6px; font-size: 14px")
            .on_click(|_, _, cx| cx.stop_propagation());
        // clicar em qualquer outro lugar fecha
        Some(div().id("menu-fundo").absolute().top(px(0.0)).left(px(0.0)).size_full().style("z-index: 15").on_click(cx.listener(|t, _, _, cx| t.fechar_menu(cx))).child(caixa))
    }

    /// No painel da sessão nova, a pasta em que ela vai ficar.
    pub(super) fn nota_do_grupo(&self) -> Option<Div> {
        let g = self.grupo(self.form.grupo.as_deref()?)?;
        Some(div().id("grupo-da-nova").style("font-size: 14px; color: var(--acento)").child(tf!("Vai ficar na pasta {} da lista de sessões.", g.nome)))
    }
}

fn longe(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs().max((a.1 - b.1).abs()) > FOLGA
}
