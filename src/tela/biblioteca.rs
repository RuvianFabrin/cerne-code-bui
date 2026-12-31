//! Agentes, skills, personas e programas: o menu que se abre com `/` na caixa de texto, como no Cerne Code, e a aba
//! janela em que se criam e editam.

use super::paineis::{botao, campo, cartao, coluna, lista, marcavel, nota, principal};
use super::*;
use crate::agente::biblioteca::todas;
use crate::biblioteca::{Peca, Tipo, itens};
use crate::lingua::{Texto, fixo, t, tf};

/// (tipo, nome da aba, no singular, para que serve)
const TIPOS: [(Tipo, Texto, Texto, Texto); 4] = [
    (Tipo::Agente, fixo!("Agentes"), fixo!("Agente"), fixo!("Um agente segue passos: use a ferramenta X, depois a Y, leia tal pasta. Vale para a sessão em que você o põe.")),
    (Tipo::Skill, fixo!("Skills"), fixo!("Skill"), fixo!("Uma skill ensina a fazer uma tarefa. O modelo vê só o nome e o “quando usar” de cada uma, e lê o resto quando precisa.")),
    (Tipo::Persona, fixo!("Personas"), fixo!("Persona"), fixo!("Uma persona é um especialista ou professor: o tom e o conhecimento. Vale para a sessão em que você a põe.")),
    (Tipo::Programa, fixo!("Programas"), fixo!("Programa"), fixo!("Programas em JavaScript que o modelo cria e reusa, sem precisar de nada instalado. Você também pode escrever os seus.")),
];

/// Por quantos quadros tentar pôr o cursor na caixa de texto.
const FOCAR: u8 = 20;
/// Do texto de uma peça, o que a lista mostra quando não há descrição.
const MAX_COMECO: usize = 160;

fn do_tipo(tipo: Tipo) -> (Tipo, &'static str, &'static str, &'static str) {
    let (tipo, plural, singular, ajuda) = TIPOS[tipo as usize];
    (tipo, plural.t(), singular.t(), ajuda.t())
}

/// O menu do `/`.
#[derive(Debug, Default)]
pub(super) struct Barra {
    pub(super) marcada: usize,
    /// Esquerda, topo e largura da caixa de texto, sobre a qual o menu fica.
    lugar: (f32, f32, f32),
    rolar: bool,
}

impl Tela {
    /// A lista, sem os textos: cada um só vem do banco quando se abre para editar.
    pub(super) fn ler_pecas(&mut self) {
        match self.banco.pecas() {
            Ok(mut pecas) => {
                for p in &mut pecas {
                    let comeco: String = p.texto.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().chars().take(MAX_COMECO).collect();
                    p.texto = comeco;
                    p.outros = String::new();
                }
                self.pecas = pecas;
            }
            Err(e) => self.aviso = tf!("Não consegui ler os agentes e skills: {e:#}"),
        }
    }

    /// O texto da caixa mudou: abre, filtra ou fecha o menu.
    pub(super) fn olhar_barra(&mut self, cx: &mut Context<Self>) {
        let abre = self.painel == Painel::Conversa && !self.imagem_direta && self.rascunho.starts_with('/') && !self.rascunho.contains(char::is_whitespace);
        if !abre {
            if self.barra.take().is_some() {
                cx.notify();
            }
            return;
        }
        if self.barra.is_none() {
            self.ler_pecas();
        }
        self.barra = Some(Barra { rolar: true, ..self.barra.take().unwrap_or_default() });
        if let Some(b) = &mut self.barra {
            b.marcada = 0;
        }
        cx.notify();
    }

    /// As que casam com o que vem depois da barra; primeiro as achadas pelo nome.
    fn da_barra(&self) -> Vec<&Peca> {
        let busca = self.rascunho.trim_start_matches('/').to_lowercase();
        let mut achadas: Vec<(bool, &Peca)> = self.pecas.iter().filter_map(|p| {
            let no_nome = p.nome.to_lowercase().contains(&busca);
            (no_nome || p.descricao.to_lowercase().contains(&busca) || do_tipo(p.tipo).2.to_lowercase().starts_with(&busca)).then_some((!no_nome, p))
        }).collect();
        achadas.sort_by_key(|a| a.0);
        achadas.into_iter().map(|a| a.1).collect()
    }

    /// `true`: a tecla era do menu, e não da caixa de texto.
    pub(super) fn tecla_da_barra(&mut self, tecla: &str, cx: &mut Context<Self>) -> bool {
        let Some(marcada) = self.barra.as_ref().filter(|_| self.painel == Painel::Conversa).map(|b| b.marcada) else { return false };
        let n = self.da_barra().len();
        if tecla == "Escape" {
            self.barra = None;
        } else if n == 0 {
            // `/home/…` é só um texto: o Enter envia
            return false;
        } else {
            let nova = match tecla {
                "Up" => (marcada + n - 1) % n,
                "Down" => (marcada + 1) % n,
                "Return" | "KP_Enter" | "Tab" => {
                    let p = self.da_barra()[marcada.min(n - 1)].clone();
                    cx.prevent_default();
                    self.usar(&p, cx);
                    return true;
                }
                _ => return false,
            };
            if let Some(b) = &mut self.barra {
                (b.marcada, b.rolar) = (nova, true);
            }
        }
        cx.prevent_default();
        cx.notify();
        true
    }

    /// Um agente ou persona entra na sessão, ou sai se já estava; uma skill ou programa vira o começo da mensagem.
    pub(super) fn usar(&mut self, p: &Peca, cx: &mut Context<Self>) {
        cx.notify();
        let do_menu = self.barra.take().is_some();
        if p.tipo.perfil() {
            if do_menu {
                self.rascunho.clear();
            }
            self.mudar_perfil((!self.no_perfil(p)).then_some(p.id.as_str()), cx);
        } else {
            let resto = if do_menu { String::new() } else { self.rascunho.trim().to_string() };
            self.rascunho = if p.tipo == Tipo::Skill { tf!("Use a skill \"{}\". {resto}", p.nome) } else { tf!("Use o programa \"{}\". {resto}", p.nome) };
            if self.painel != Painel::Conversa {
                self.fechar_painel(cx);
            }
        }
        if self.painel == Painel::Conversa {
            self.focar_texto = FOCAR;
        }
    }

    pub(super) fn mudar_perfil(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        cx.notify();
        let Some(s) = self.sessoes.get(self.atual) else { return self.aviso = t!("Crie uma sessão primeiro.").into() };
        match self.banco.mudar_perfil(&s.id, id) {
            Ok(()) => {
                self.aviso = if self.turnos.contains_key(&s.id) { t!("Vale a partir da próxima mensagem.").into() } else { String::new() };
                self.recarregar_sessoes();
            }
            Err(e) => self.aviso = tf!("Não consegui mudar o agente da sessão: {e:#}"),
        }
    }

    /// Só o nome do agente ou da persona da sessão, que a etiqueta mostra.
    pub(super) fn ler_perfil(&mut self) {
        let id = self.sessoes.get(self.atual).and_then(|s| s.config.persona_id.clone());
        self.perfil = id.and_then(|id| self.banco.peca(&id).ok()?).filter(|p| p.tipo.perfil()).map(|p| (p.tipo, p.nome));
    }

    fn no_perfil(&self, p: &Peca) -> bool {
        self.sessoes.get(self.atual).is_some_and(|s| s.config.persona_id.as_ref() == Some(&p.id))
    }

    /// O agente ou a persona da sessão, ao lado da engrenagem: muda todas as respostas, então não fica escondido.
    pub(super) fn etiqueta_do_perfil(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (tipo, nome) = self.perfil.as_ref()?;
        Some(
            div().id("perfil").flex().items_center().gap_1().min_w(px(0.0)).max_w(px(240.0)).attr("title", tf!("{} desta sessão", do_tipo(*tipo).2))
                .style("border: 1px solid var(--acento); color: var(--acento); border-radius: 14px; padding: 2px 4px 2px 12px; font-size: 13px; font-weight: 500; line-height: 20px; user-select: none")
                .child(div().min_w(px(0.0)).style("overflow: hidden; text-overflow: ellipsis; white-space: nowrap").child(nome.clone()))
                .child(div().id("perfil-tirar").attr("role", "button").attr("aria-label", t!("Tirar da sessão")).flex_shrink_0().cursor_pointer().style("padding: 0 7px; font-size: 16px").child("×").on_click(cx.listener(|t, _, _, cx| t.mudar_perfil(None, cx)))),
        )
    }

    /// No começo de cada desenho: o lugar do menu e o cursor de volta à caixa de texto.
    pub(super) fn cuidar_da_barra(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(b) = &mut self.barra {
            if let Some(c) = window.bounds_of("compositor") {
                let lugar = (c.origin.x, c.origin.y, c.size.width);
                if lugar != b.lugar {
                    b.lugar = lugar;
                    window.request_animation_frame();
                }
            }
            if std::mem::take(&mut b.rolar) {
                window.scroll_into_view(&format!("barra{}", b.marcada), 0.5, None);
            }
        }
        if self.focar_texto == 0 {
            return;
        }
        window.request_animation_frame();
        self.focar_texto -= 1;
        // o texto novo precisa chegar à tela antes do clique
        if self.focar_texto > FOCAR - 2 {
            return;
        }
        // o primeiro clique vai sempre: trocar o texto deixa o cursor onde ele estava, no meio
        let primeiro = self.focar_texto == FOCAR - 2;
        if !primeiro && window.text_field_focused() {
            self.focar_texto = 0;
            return;
        }
        // como no campo do nome da sessão: só um clique põe o cursor, e cada tentativa vai numa altura
        let Some(b) = window.bounds_of("rascunho") else { return };
        let y = b.origin.y + b.size.height - if self.focar_texto % 2 == 0 { 6.0 } else { 14.0 };
        let janela = window.window_handle();
        cx.ui_sender().send(move |cx| {
            if cx.window(janela).is_some_and(|w| primeiro || !w.text_field_focused()) {
                cx.simulate_click(janela, b.origin.x + b.size.width - 24.0, y);
            }
        });
    }

    pub(super) fn menu_da_barra(&self, cx: &mut Context<Self>) -> Option<Div> {
        let b = self.barra.as_ref().filter(|_| self.painel == Painel::Conversa)?;
        let achadas = self.da_barra();
        let vazia = self.pecas.is_empty();
        if (achadas.is_empty() && !vazia) || b.lugar.2 == 0.0 {
            return None;
        }
        let sobre = rgb(self.tema.cor("ativo"));
        let altura = (b.lugar.1 - 90.0).clamp(80.0, 330.0);
        let mut opcoes = div().id("barra-opcoes").flex().flex_col().max_h(px(altura)).overflow_y_scroll().style("scrollbar-width: thin");
        for (i, p) in achadas.into_iter().enumerate() {
            let em_uso = if self.no_perfil(p) { t!("em uso  ·  ") } else { "" };
            let clicada = p.clone();
            opcoes = opcoes.child(
                div().id(format!("barra{i}")).attr("role", "option").flex_shrink_0().flex().items_center().gap_3().cursor_pointer().hover(move |s| s.bg(sobre))
                    .style(format!("border-radius: 8px; padding: 8px 12px; user-select: none{}", if i == b.marcada { "; background-color: var(--escolhido)" } else { "" }))
                    .child(div().flex_1().min_w(px(0.0))
                        .child(div().style("font-size: 15px; font-weight: 500; line-height: 21px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap").child(p.nome.clone()))
                        .children((!p.descricao.is_empty()).then(|| div().style("color: var(--suave); font-size: 13px; line-height: 19px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap").child(p.descricao.clone()))))
                    .child(div().flex_shrink_0().style("color: var(--suave); font-size: 13px").child(format!("{em_uso}{}", do_tipo(p.tipo).2)))
                    .on_click(cx.listener(move |t, _, _, cx| t.usar(&clicada, cx))),
            );
        }
        let gerir = div().id("barra-gerir").cursor_pointer().hover(move |s| s.bg(sobre)).style("border-radius: 8px; padding: 8px 12px; color: var(--acento); font-size: 14px; user-select: none").child(t!("Criar e editar…"))
            .on_click(cx.listener(|t, _, _, cx| {
                t.barra = None;
                t.rascunho.clear();
                t.abrir_biblioteca(cx);
            }));
        let h = f32::from(self.tamanho.height);
        Some(
            div().id("barra-menu").attr("role", "listbox").absolute().left(px(b.lugar.0)).bottom(px(h - b.lugar.1 + 6.0)).w(px(b.lugar.2)).flex().flex_col()
                .style("z-index: 14; background-color: var(--fundo); color: var(--texto); border: 1px solid var(--botao-borda); border-radius: 12px; padding: 6px")
                .children(vazia.then(|| div().style("padding: 8px 12px; color: var(--suave); font-size: 14px; line-height: 1.5").child(t!("Nada criado ainda."))))
                .child(opcoes)
                .child(div().h(px(1.0)).flex_shrink_0().style("background-color: var(--borda); margin: 6px 8px"))
                .child(gerir),
        )
    }

    fn abrir_peca(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.banco.peca(id) {
            Ok(Some(p)) => self.editar_peca(p, cx),
            Ok(None) => {
                self.ler_pecas();
                self.aviso = t!("Esse item não existe mais.").into();
                cx.notify();
            }
            Err(e) => {
                self.aviso = tf!("Não consegui abrir: {e:#}");
                cx.notify();
            }
        }
    }

    fn editar_peca(&mut self, p: Peca, cx: &mut Context<Self>) {
        self.form.peca_tipo = p.tipo;
        self.form.peca = p;
        self.form.peca_aberta = true;
        self.form.peca_excluir = None;
        self.aviso.clear();
        self.ao_topo = true;
        cx.notify();
    }

    pub(super) fn largar_peca(&mut self, cx: &mut Context<Self>) {
        self.form.peca_aberta = false;
        self.form.peca = Peca::default();
        self.aviso.clear();
        self.ao_topo = true;
        cx.notify();
    }

    fn salvar_peca(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let p = &self.form.peca;
        let existem = todas();
        let falta = |lista: &str, tem: &dyn Fn(&str) -> bool| itens(lista).into_iter().find(|n| !tem(n));
        // um nome errado deixaria o agente sem a ferramenta, sem ninguém saber por quê
        if let Some(n) = falta(&p.ferramentas, &|n| n.starts_with("mcp__") || existem.iter().any(|e| e == n)) {
            return self.aviso = tf!("Não salvei: a ferramenta “{n}” não existe. As que existem: {}.", existem.join(", "));
        }
        if let Some(n) = falta(&p.skills, &|n| self.pecas.iter().any(|s| s.tipo == Tipo::Skill && s.nome == n)) {
            return self.aviso = tf!("Não salvei: a skill “{n}” não existe.");
        }
        match self.banco.guardar_peca(p) {
            Ok(_) => {
                let nome = p.nome.trim().to_string();
                self.largar_peca(cx);
                self.ler_pecas();
                self.ler_perfil();
                self.aviso = tf!("“{nome}” salvo. Vale a partir da próxima mensagem.");
            }
            Err(e) => self.aviso = tf!("Não salvei: {e:#}."),
        }
    }

    fn excluir_peca(&mut self, id: &str, cx: &mut Context<Self>) {
        cx.notify();
        self.form.peca_excluir = None;
        match self.banco.excluir_peca(id) {
            Ok(()) => {
                self.ler_pecas();
                self.ler_perfil();
            }
            Err(e) => self.aviso = tf!("Não consegui excluir: {e:#}"),
        }
    }

    /// Um `.md` escolhido no computador abre no formulário: vem de fora, então o usuário lê antes de salvar.
    pub(super) fn importar_peca(&mut self, arquivo: &std::path::Path, cx: &mut Context<Self>) {
        let texto = match std::fs::read(arquivo) {
            Ok(b) => crate::encoding::decode(&b).0,
            Err(e) => return self.aviso = tf!("Não consegui ler o arquivo: {e}"),
        };
        let mut p = Peca::de_md(self.form.peca_tipo, &texto);
        if p.nome.is_empty() {
            // `SKILL.md` leva o nome da pasta
            let nome = arquivo.file_stem().filter(|n| !n.eq_ignore_ascii_case("skill")).or_else(|| arquivo.parent()?.file_name());
            p.nome = nome.unwrap_or_default().to_string_lossy().into_owned();
        }
        // os de outros programas citam ferramentas com outros nomes
        let existem = todas();
        let (ficam, fora): (Vec<_>, Vec<_>) = itens(&p.ferramentas).into_iter().partition(|n| n.starts_with("mcp__") || existem.contains(n));
        p.ferramentas = ficam.join(", ");
        self.editar_peca(p, cx);
        self.aviso = t!("Confira o texto antes de salvar: ele vai para o modelo.").into();
        if !fora.is_empty() {
            self.aviso.push_str(&tf!(" Tirei as ferramentas que não existem aqui: {}.", fora.join(", ")));
            if ficam.is_empty() {
                self.aviso.push_str(t!(" Sem nenhuma na lista, ele pode usar todas."));
            }
        }
    }

    pub(super) fn painel_biblioteca(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.form;
        let (tipo, plural, singular, ajuda) = do_tipo(f.peca_tipo);
        let mut abas = div().flex().flex_wrap().gap_2();
        for (t, nome, ..) in TIPOS {
            let quantas = match self.pecas.iter().filter(|p| p.tipo == t).count() {
                0 => t!("nenhum ainda").to_string(),
                1 => t!("1 item").into(),
                n => tf!("{n} itens"),
            };
            abas = abas.child(
                marcavel(format!("peca-tipo-{}", t.chave()), t == tipo).style("flex: 1 1 130px; padding: 10px 12px")
                    .child(div().style("font-size: 15px; font-weight: 600; line-height: 1.4").child(nome.t()))
                    .child(div().style("color: var(--suave); font-size: 13px; line-height: 1.4").child(quantas))
                    .on_click(cx.listener(move |f, _, _, cx| {
                        // com algo aberto no formulário, trocar de aba o perderia
                        if f.form.peca_aberta {
                            f.aviso = t!("Salve ou cancele o que está aberto antes de trocar.").into();
                        } else {
                            f.form.peca_tipo = t;
                            f.form.peca_excluir = None;
                            f.aviso.clear();
                        }
                        cx.notify();
                    })),
            );
        }
        let corpo = coluna().pt_4().child(abas).child(nota(ajuda));
        if f.peca_aberta {
            return corpo.child(self.ficha_da_peca(singular, cx));
        }
        let novo = if matches!(tipo, Tipo::Skill | Tipo::Persona) { t!("Nova") } else { t!("Novo") };
        let corpo = corpo.child(
            div().flex().flex_wrap().gap_2()
                .child(principal().id("peca-nova").child(format!("+ {novo} {}", singular.to_lowercase())).on_click(cx.listener(move |t, _, _, cx| t.editar_peca(Peca { tipo, ..Default::default() }, cx))))
                .child(botao().id("peca-importar").child(if tipo == Tipo::Programa { t!("Importar arquivo") } else { t!("Importar .md") }).on_click(cx.listener(|t, _, _, cx| t.escolher(Alvo::Peca, cx)))),
        );
        let mut linhas = lista();
        let mut vazia = true;
        for (i, p) in self.pecas.iter().filter(|p| p.tipo == tipo).enumerate() {
            vazia = false;
            linhas = linhas.child(self.linha_da_peca(i, p, cx));
        }
        if vazia {
            return corpo.child(nota(&tf!("Nenhum item em {plural} ainda.")));
        }
        corpo.child(linhas)
    }

    fn linha_da_peca(&self, i: usize, p: &Peca, cx: &mut Context<Self>) -> Div {
        let caixa = div().flex().flex_col().gap(px(12.0)).style("border: 1px solid var(--borda); border-radius: 10px; padding: 12px 14px 12px 16px");
        let em_uso = self.no_perfil(p);
        let embaixo = if p.descricao.is_empty() { p.texto.lines().find(|l| !l.trim().is_empty()).unwrap_or_default() } else { &p.descricao };
        let curto: String = embaixo.chars().take(MAX_COMECO).collect();
        let curto = if curto.len() < embaixo.len() { curto + "…" } else { curto };
        let nome = div().flex_1().min_w(px(200.0))
            .child(div().style("font-size: 15px; font-weight: 600; line-height: 1.45; overflow-wrap: anywhere").child(p.nome.clone()))
            .child(div().style("color: var(--suave); font-size: 13px; line-height: 1.5; overflow-wrap: anywhere").child(curto));
        if self.form.peca_excluir.as_ref() == Some(&p.id) {
            let id = p.id.clone();
            return caixa.style("border-color: var(--vermelho)").child(nome).child(
                div().flex().flex_wrap().items_center().gap_2()
                    .child(div().flex_1().min_w(px(180.0)).style("font-size: 14px; line-height: 1.5").child(t!("Excluir de vez? Não dá para desfazer.")))
                    .child(botao().id("peca-apagar").style("color: var(--vermelho)").child(t!("Excluir")).on_click(cx.listener(move |t, _, _, cx| t.excluir_peca(&id, cx))))
                    .child(botao().id("peca-manter").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| {
                        t.form.peca_excluir = None;
                        cx.notify();
                    }))),
            );
        }
        let (usada, editada, id) = (p.clone(), p.id.clone(), p.id.clone());
        let usar = if em_uso { t!("Tirar da sessão") } else if p.tipo.perfil() { t!("Usar na sessão") } else { t!("Usar") };
        caixa.when(em_uso, |d| d.style("border-color: var(--acento); background-color: var(--escolhido)")).child(
            div().flex().flex_wrap().items_center().gap_2().child(nome)
                .child(botao().id(format!("peca-usar{i}")).child(usar).on_click(cx.listener(move |t, _, _, cx| t.usar(&usada, cx))))
                .child(botao().id(format!("peca-editar{i}")).child(t!("Editar")).on_click(cx.listener(move |t, _, _, cx| t.abrir_peca(&editada, cx))))
                .child(botao().id(format!("peca-excluir{i}")).style("color: var(--vermelho)").child(t!("Excluir")).on_click(cx.listener(move |t, _, _, cx| {
                    t.form.peca_excluir = Some(id.clone());
                    cx.notify();
                }))),
        )
    }

    fn ficha_da_peca(&self, singular: &str, cx: &mut Context<Self>) -> Div {
        let p = &self.form.peca;
        let programa = p.tipo == Tipo::Programa;
        let titulo = if p.id.is_empty() { format!("{singular}: criar") } else { format!("{singular}: editar") };
        let mut caixa = cartao().child(div().style("font-size: 17px; font-weight: 600; line-height: 1.4").child(titulo))
            .child(campo("peca-nome", t!("Nome"), &p.nome, false, cx, |f| &mut f.peca.nome))
            .child(campo("peca-descricao", if p.tipo.perfil() { t!("Descrição (opcional, só para você achar no menu)") } else { t!("Quando usar (é o que o modelo lê para escolher)") }, &p.descricao, false, cx, |f| &mut f.peca.descricao));
        if programa {
            caixa = caixa.child(nota(t!("O código recebe args (lista de textos) e tem print, readFile, writeFile, moveFile, listDir e fetch. O que ele imprimir ou devolver com return é o resultado.")));
        }
        let fonte = if programa { crate::markdown::MONO } else { "system-ui" };
        let texto = div().child(nota(if programa { t!("Código JavaScript") } else { t!("Instruções, em markdown") })).child(
            div().id("peca-campo").mt_1().flex().flex_col().h(px(260.0)).style("border: 1px solid var(--botao-borda); border-radius: 8px; background-color: var(--campo); padding: 6px").child(
                // o id muda com a peça: cada uma tem o seu cursor e o seu desfazer
                textarea().id(format!("peca-texto-{}", p.id)).attr("styled", "false").w_full().flex_1().min_h(px(0.0))
                    .style(format!("field-sizing: content; border-style: none; background-color: var(--campo); color: var(--texto); font-family: {fonte}"))
                    .value(p.texto.clone())
                    .on_input(cx.listener(|t, e: &ChangeEvent, _, _| t.form.peca.texto.clone_from(&e.value))),
            ),
        );
        caixa = caixa.child(texto);
        if p.tipo.perfil() {
            caixa = caixa.child(campo("peca-ferramentas", t!("Só estas ferramentas, separadas por vírgula (vazio: todas)"), &p.ferramentas, false, cx, |f| &mut f.peca.ferramentas))
                .child(campo("peca-skills", t!("Só estas skills, separadas por vírgula (vazio: todas)"), &p.skills, false, cx, |f| &mut f.peca.skills));
        }
        caixa.child(
            div().flex().gap_2()
                .child(principal().id("peca-salvar").child(t!("Salvar")).on_click(cx.listener(|t, _, _, cx| t.salvar_peca(cx))))
                .child(botao().id("peca-cancelar").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| t.largar_peca(cx)))),
        )
    }
}
