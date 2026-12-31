//! O modo de voz na tela: o microfone da caixa de texto, a faixa com o que está acontecendo, o alto-falante do texto
//! selecionado e a aba onde se baixa a voz. O que se fala vira mensagem comum, na sessão aberta.

use super::ajustes::desenho;
use super::paineis::{coluna, nota, opcao, principal, titulo};
use super::*;
use crate::agente::Evento;
use crate::voz::texto::{Cortador, frases};
use crate::voz::baixar::{Escolha, Tamanho};
use crate::voz::idioma::{Frase, Idioma};
use crate::voz::{Aviso, CAPTA_TUDO, Motor, baixar};
use crate::lingua::{decimal, Texto, fixo, t, tf};
use super::agente::Pedido;

/// Vai com a mensagem ao modelo, e não aparece na conversa. No fim dela, e não no prompt de sistema, para o servidor
/// não ter de reler a conversa toda.
pub(crate) const PARA_OUVIR: &str = "\n\n[Conversa por voz: sua resposta aparece na tela e também é lida em voz alta. A partir de agora escreva em markdown, bem separado: \
parágrafos curtos, com uma linha em branco entre eles, e, quando houver vários pontos, uma lista de tópicos com \"- \", cada um começando pelo nome em **negrito** \
seguido de dois-pontos e de uma frase completa. Num papo rápido, responda só com uma ou duas frases, sem tópicos. Não use tabelas nem emojis. \
Quando eu pedir para explicar, explique por completo. Use as ferramentas normalmente.]";

const MICROFONE: &str = r#"<rect x="9" y="3" width="6" height="11.5" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3"/>"#;
const ALTO_FALANTE: &str = r#"<path d="M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z"/><path d="M15.5 9a4.2 4.2 0 0 1 0 6M18 6.5a8 8 0 0 1 0 11"/>"#;
const WHISPERS: [(Tamanho, &str, Texto, Texto); 3] = [
    (Tamanho::Baixo, "whisper-baixo", fixo!("Baixo: o mais rápido"), fixo!("Cerca de 0,1 s por frase. Troca mais palavras: bom para computador fraco ou frases simples.")),
    (Tamanho::Medio, "whisper-medio", fixo!("Médio: o recomendado"), fixo!("Cerca de 0,4 s por frase. Equilibra a rapidez e o acerto.")),
    (Tamanho::Alto, "whisper-alto", fixo!("Alto: o que menos erra"), fixo!("Cerca de 1,3 s por frase, e mais nas compridas. A conversa fica mais lenta.")),
];
/// Os degraus do corte de volume, em dB.
const CORTES: [i32; 12] = [CAPTA_TUDO, -60, -56, -52, -48, -44, -40, -36, -32, -28, -24, -20];
/// Os degraus da espera, em milésimos de segundo. Menos do que o primeiro cortaria a frase entre duas palavras.
const ESPERAS: [i32; 9] = [400, 600, 800, 1_000, 1_200, 1_500, 2_000, 2_500, 3_000];
/// O que o medidor mostra, em dB: de um quarto silencioso a uma voz colada no microfone.
const MEDIDOR: (f32, f32) = (-70.0, -10.0);
const LADO_DO_ALTO_FALANTE: f32 = 34.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Modo {
    /// Mãos livres: a resposta é falada, e falar por cima interrompe.
    Conversa,
    /// O que se fala é executado, e a resposta só é lida quando o usuário pede.
    Executar,
}

const MODOS: [(Modo, &str, Texto, Texto); 2] = [
    (Modo::Conversa, "voz-conversa", fixo!("Conversa"), fixo!("Você fala, ele responde falando")),
    (Modo::Executar, "voz-executar", fixo!("Falar e executar"), fixo!("Você fala, ele executa; a resposta só é lida se você pedir")),
];

impl Modo {
    /// Quanto silêncio encerra a frase, em milésimos, se o usuário não mudar: quem dita uma tarefa para para pensar.
    fn espera_padrao(self) -> i32 {
        if self == Self::Conversa { 600 } else { 1_200 }
    }

    fn preferencia_da_espera(self) -> &'static str {
        if self == Self::Conversa { "voz_espera_conversa" } else { "voz_espera_executar" }
    }
}

#[derive(Default)]
pub(super) struct Voz {
    pub(super) motor: Option<Motor>,
    pub(super) instalada: bool,
    pub(super) modo: Option<Modo>,
    pub(super) pronta: bool,
    pub(super) usuario_fala: bool,
    pub(super) entendendo: bool,
    pub(super) falando: bool,
    /// A sessão cuja resposta está sendo falada, até onde, e o que já chegou dela.
    pub(super) lendo: Option<(String, Cortador, String)>,
    /// O que foi dito enquanto o turno anterior terminava.
    pub(super) a_enviar: String,
    /// A última resposta, para ouvir de novo ou pela primeira vez.
    pub(super) resposta: String,
    pub(super) ligada_a_selecao: bool,
    pub(super) selecao: String,
    /// Onde está o alto-falante do texto selecionado.
    pub(super) lugar: Option<(f32, f32)>,
    /// O tamanho do Whisper e o idioma que estão valendo.
    pub(super) em_uso: Escolha,
    /// Vozes abaixo deste volume (dB) são ignoradas.
    pub(super) minimo: i32,
    /// O silêncio que encerra a frase em cada um dos `MODOS`, em milésimos de segundo.
    pub(super) esperas: [i32; 2],
    /// O microfone está aberto só para a aba mostrar o que ele capta: nada vai para a conversa.
    pub(super) testando: bool,
    nivel: Option<(f32, bool)>,
    pub(super) testado: String,
    /// O marcado na aba, que só passa a valer depois de baixado.
    pub(super) escolhido: Escolha,
    /// Quantos bytes o download tem ao todo.
    a_baixar: u64,
    /// O download em andamento: o que está vindo e quantos bytes já vieram.
    pub(super) baixando: Option<(tokio::task::AbortHandle, &'static str, u64)>,
    pub(super) situacao: String,
}

fn pasta(amb: &Ambiente) -> std::path::PathBuf {
    amb.pasta.join("voz")
}

fn mega(b: u64) -> u64 {
    b.div_ceil(1_000_000)
}

impl Voz {
    pub(super) fn nova(amb: &Ambiente, banco: &Banco) -> Self {
        let guardado = |chave: &str| banco.preferencia(chave).ok().flatten();
        let em_uso = Escolha {
            whisper: guardado("voz_whisper").and_then(|t| Tamanho::ler(&t)).unwrap_or_default(),
            idioma: guardado("voz_idioma").and_then(|t| Idioma::ler(&t)).unwrap_or(Idioma::da_tela()),
        };
        let minimo = banco.preferencia("voz_minimo").ok().flatten().and_then(|t| t.parse().ok()).filter(|m| CORTES.contains(m)).unwrap_or(CAPTA_TUDO);
        let esperas = MODOS.map(|(m, ..)| banco.preferencia(m.preferencia_da_espera()).ok().flatten().and_then(|t| t.parse().ok()).filter(|e| ESPERAS.contains(e)).unwrap_or(m.espera_padrao()));
        Self { instalada: baixar::instalada(&pasta(amb), em_uso), em_uso, escolhido: em_uso, minimo, esperas, ..Default::default() }
    }
}

impl Tela {
    fn motor(&mut self, cx: &mut Context<Self>) -> &mut Motor {
        let (tela, envio, pasta) = (cx.entity(), cx.ui_sender(), pasta(&self.amb));
        let (minimo, idioma) = (self.voz.minimo, self.voz.em_uso.idioma);
        let motor = self.voz.motor.get_or_insert_with(|| {
            Motor::novo(pasta, Arc::new(move |a| {
                let tela = tela.clone();
                envio.send(move |cx| tela.update(cx, |t, cx| t.aviso_da_voz(a, cx)));
            }))
        });
        motor.captar(minimo);
        motor.falar_em(idioma);
        motor
    }

    /// O botão do microfone: liga no último modo usado, desliga, ou leva a baixar a voz.
    fn clicar_no_microfone(&mut self, cx: &mut Context<Self>) {
        if self.voz.modo.is_some() {
            self.desligar_voz(cx);
        } else if self.voz.instalada {
            let executar = self.banco.preferencia("voz_modo").ok().flatten().is_some_and(|m| m == "executar");
            self.ligar_voz(if executar { Modo::Executar } else { Modo::Conversa }, cx);
        } else {
            self.abrir_voz(cx);
        }
    }

    fn ligar_voz(&mut self, modo: Modo, cx: &mut Context<Self>) {
        if self.voz.modo == Some(modo) {
            return;
        }
        self.parar_de_ler();
        self.aviso.clear();
        if let Err(e) = self.banco.guardar_preferencia("voz_modo", if modo == Modo::Executar { "executar" } else { "conversa" }) {
            self.aviso = tf!("Não consegui guardar o modo da voz: {e:#}");
        }
        (self.voz.modo, self.voz.pronta, self.voz.usuario_fala, self.voz.entendendo) = (Some(modo), false, false, false);
        (self.voz.testando, self.voz.nivel) = (false, None);
        let escolha = self.voz.em_uso;
        let espera = self.voz.esperas[modo as usize];
        let motor = self.motor(cx);
        motor.medir(false);
        motor.esperar(espera);
        motor.escutar(escolha);
        self.pausar_se_executa();
        cx.notify();
    }

    pub(super) fn desligar_voz(&mut self, cx: &mut Context<Self>) {
        (self.voz.modo, self.voz.lendo) = (None, None);
        (self.voz.testando, self.voz.nivel) = (false, None);
        self.voz.a_enviar.clear();
        self.voz.resposta.clear();
        if let Some(m) = &mut self.voz.motor {
            m.parar();
        }
        cx.notify();
    }

    /// Cala a voz e não fala o resto da resposta.
    pub(super) fn parar_de_ler(&mut self) {
        self.voz.lendo = None;
        if let Some(m) = &self.voz.motor {
            m.calar();
        }
    }

    /// Outra sessão foi aberta: o microfone segue ligado, agora nela.
    pub(super) fn voz_em_outra_sessao(&mut self) {
        self.parar_de_ler();
        self.voz.a_enviar.clear();
        self.voz.resposta.clear();
        self.voz.lugar = None;
        self.pausar_se_executa();
    }

    pub(super) fn conversando(&self) -> bool {
        self.voz.modo == Some(Modo::Conversa)
    }

    fn da_sessao_aberta(&self, id: &str) -> bool {
        self.sessoes.get(self.atual).is_some_and(|s| s.id == id)
    }

    /// Um turno vai começar. Diz se a resposta dele vai ser falada.
    pub(super) fn voz_no_turno(&mut self, id: &str) -> bool {
        if self.voz.modo.is_none() || !self.da_sessao_aberta(id) {
            return false;
        }
        self.parar_de_ler();
        self.voz.resposta.clear();
        if self.conversando() {
            self.voz.lendo = Some((id.into(), Cortador::novo(self.voz.em_uso.idioma), String::new()));
        }
        self.pausar_se_executa();
        self.conversando()
    }

    pub(super) fn voz_no_evento(&mut self, id: &str, e: &Evento) {
        if self.voz.modo.is_none() || !self.da_sessao_aberta(id) {
            return;
        }
        if let Evento::Parcial(t) = e {
            self.voz.resposta.clone_from(t);
        }
        let idioma = self.voz.em_uso.idioma;
        let (Some((sessao, cortador, texto)), Some(motor)) = (&mut self.voz.lendo, &mut self.voz.motor) else { return };
        if sessao != id {
            return;
        }
        let ditas = match e {
            Evento::Parcial(t) => {
                texto.clone_from(t);
                cortador.avancar(texto, false)
            }
            // a próxima mensagem do turno começa outro texto
            Evento::Gravou => std::mem::replace(cortador, Cortador::novo(idioma)).avancar(&std::mem::take(texto), true),
            Evento::Pergunta { texto, opcoes, .. } => {
                let mut f = frases(texto, idioma);
                if !opcoes.is_empty() {
                    f.push(idioma.dizer(Frase::Opcoes(opcoes)));
                }
                f
            }
            Evento::Permissao { edicao: Some(_), .. } => vec![idioma.dizer(Frase::Edicao)],
            Evento::Permissao { .. } => vec![idioma.dizer(Frase::Permissao)],
            Evento::Fim(Some(_)) => vec![idioma.dizer(Frase::Erro)],
            _ => return,
        };
        for f in ditas {
            motor.dizer(f);
        }
    }

    /// No modo de executar, o que se fala perto do computador não vira tarefa enquanto o agente trabalha.
    pub(super) fn pausar_se_executa(&mut self) {
        let executando = self.voz.modo == Some(Modo::Executar) && self.turno_atual().is_some_and(|t| !matches!(t.pedido, Some(Pedido::Pergunta { .. })));
        if let Some(m) = &self.voz.motor {
            m.pausar(executando);
        }
    }

    pub(super) fn aviso_da_voz(&mut self, a: Aviso, cx: &mut Context<Self>) {
        cx.notify();
        match a {
            Aviso::Falando(sim) => return self.voz.falando = sim,
            Aviso::SemVoz(e) => {
                self.voz.lendo = None;
                self.voz.falando = false;
                return self.aviso = tf!("Não consegui falar: {e}");
            }
            _ if self.voz.modo.is_none() && !self.voz.testando => return, // chegou depois de desligar
            // saiu da aba no meio do teste
            _ if self.voz.testando && self.painel != Painel::Voz => return self.desligar_voz(cx),
            Aviso::Nivel(n, passa) => self.voz.nivel = Some((n, passa)),
            Aviso::Ouviu(texto) if self.voz.testando => {
                self.voz.entendendo = false;
                if !texto.is_empty() {
                    self.voz.testado = texto;
                }
            }
            Aviso::Pronto => self.voz.pronta = true,
            Aviso::Fala(sim) => self.voz.usuario_fala = sim,
            Aviso::Entendendo => self.voz.entendendo = true,
            Aviso::Interrompeu => self.parar_de_ler(),
            Aviso::Ouviu(texto) => {
                self.voz.entendendo = false;
                if !texto.is_empty() {
                    self.ouviu(&texto, cx);
                }
            }
            Aviso::SemMicrofone(e) => {
                self.desligar_voz(cx);
                self.aviso = tf!("A voz foi desligada: {e}");
            }
        }
    }

    fn ouviu(&mut self, texto: &str, cx: &mut Context<Self>) {
        match self.turno_atual().map(|t| t.pedido.as_ref().map(|p| matches!(p, Pedido::Pergunta { .. }))) {
            None | Some(Some(true)) => self.mandar(texto, cx),
            // uma palavra mal entendida não pode autorizar nada
            Some(Some(false)) => self.aviso = t!("O agente está esperando sua permissão: responda no cartão acima da caixa de texto.").into(),
            Some(None) => {
                if self.conversando() {
                    self.parar(cx);
                }
                if !self.voz.a_enviar.is_empty() {
                    self.voz.a_enviar.push(' ');
                }
                self.voz.a_enviar.push_str(texto);
            }
        }
    }

    pub(super) fn enviar_o_que_esperava(&mut self, cx: &mut Context<Self>) {
        let texto = std::mem::take(&mut self.voz.a_enviar);
        if !texto.is_empty() {
            self.ouviu(&texto, cx);
        }
    }

    /// Envia o que foi falado sem perder o que estava sendo escrito.
    fn mandar(&mut self, texto: &str, cx: &mut Context<Self>) {
        let escrito = std::mem::replace(&mut self.rascunho, texto.into());
        self.enviar(cx);
        if self.rascunho.is_empty() {
            self.rascunho = escrito;
        } else if !escrito.trim().is_empty() {
            self.rascunho = format!("{}\n{}", escrito.trim_end(), self.rascunho); // não foi: fica tudo na caixa
        }
    }

    fn ler(&mut self, texto: &str, cx: &mut Context<Self>) {
        self.parar_de_ler();
        let idioma = self.voz.em_uso.idioma;
        let motor = self.motor(cx);
        for f in frases(texto, idioma) {
            motor.dizer(f);
        }
        cx.notify();
    }

    // ---- desenho ----

    pub(super) fn botao_do_microfone(&self, cx: &mut Context<Self>) -> Div {
        let ligada = self.voz.modo.is_some();
        let nome = if ligada { t!("Desligar a voz") } else { t!("Falar em vez de escrever") };
        botao().id("voz").attr("aria-label", nome).attr("title", nome).w(px(32.0)).h(px(32.0)).flex().items_center().justify_center()
            .style(if ligada { "padding: 0; border-color: var(--acento); background-color: var(--ativo)" } else { "padding: 0; border-color: transparent; background-color: transparent" })
            .child(desenho(&self.amb, "microfone", self.tema.cor(if ligada { "acento" } else { "suave" }), 20.0, || MICROFONE.into()))
            .on_click(cx.listener(|t, _, _, cx| t.clicar_no_microfone(cx)))
    }

    /// Acima da caixa de texto, enquanto a voz está ligada ou lendo algo.
    pub(super) fn faixa_da_voz(&self, cx: &mut Context<Self>) -> Option<Div> {
        let v = &self.voz;
        if v.modo.is_none() && !v.falando {
            return None;
        }
        let trabalha = self.sessoes.get(self.atual).is_some_and(|s| self.turnos.contains_key(&s.id));
        let (cor, estado) = match v.modo {
            _ if v.falando && !v.usuario_fala => ("var(--acento)", t!("Falando")),
            Some(_) if !v.pronta => ("var(--suave)", t!("Carregando a voz…")),
            _ if v.usuario_fala => ("var(--verde)", t!("Ouvindo você…")),
            _ if v.entendendo => ("var(--acento)", t!("Entendendo…")),
            Some(Modo::Executar) if trabalha => ("var(--ambar)", t!("Executando")),
            _ if trabalha => ("var(--ambar)", t!("Pensando")),
            _ => ("var(--verde)", t!("Pode falar")),
        };
        let miudo = |id: &'static str| botao().id(id).style("padding: 3px 11px; font-size: 13px; line-height: 18px");
        let mut modos = div().flex().gap_1();
        if let Some(atual) = v.modo {
            for (m, id, nome, ajuda) in MODOS {
                modos = modos.child(miudo(id).attr("title", ajuda.t()).style(if m == atual { "background-color: var(--ativo); border-color: var(--acento)" } else { "background-color: transparent; border-color: transparent; color: var(--suave)" })
                    .child(nome.t()).on_click(cx.listener(move |t, _, _, cx| t.ligar_voz(m, cx))));
            }
        }
        let ouvir = if v.falando {
            Some(miudo("voz-calar").child(t!("Parar de falar")).on_click(cx.listener(|t, _, _, cx| {
                t.parar_de_ler();
                cx.notify();
            })))
        } else {
            (!v.resposta.trim().is_empty() && !trabalha).then(|| miudo("voz-ouvir").flex().items_center().gap_1()
                .child(desenho(&self.amb, "alto-falante", self.tema.cor("texto"), 16.0, || ALTO_FALANTE.into())).child(t!("Ouvir resposta"))
                .on_click(cx.listener(|t, _, _, cx| {
                    let r = t.voz.resposta.clone();
                    t.ler(&r, cx);
                })))
        };
        let parar = v.modo.is_some().then(|| miudo("voz-parar").child(t!("Desligar voz")).on_click(cx.listener(|t, _, _, cx| t.desligar_voz(cx))));
        Some(
            div().id("faixa-da-voz").flex().flex_wrap().items_center().gap_2()
                .style("background-color: var(--cartao); border: 1px solid var(--borda); border-radius: 10px; padding: 6px 10px; font-size: 14px")
                .child(div().w(px(9.0)).h(px(9.0)).flex_shrink_0().style(format!("border-radius: 5px; background-color: {cor}")))
                .child(div().id("voz-estado").w(px(142.0)).style("font-weight: 500; white-space: nowrap; user-select: none").child(estado))
                .child(modos)
                .child(div().flex_1())
                .children(ouvir)
                .children(parar),
        )
    }

    /// O BUI só aceita quem o avisa da seleção depois que a janela existe.
    pub(super) fn cuidar_da_selecao(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.voz.ligada_a_selecao, true) {
            return;
        }
        let tela = cx.entity();
        window.on_selection_change(move |texto, w, cx| {
            let p = w.mouse_position();
            let texto = texto.unwrap_or_default().trim().to_string();
            tela.update(cx, |t, cx| t.selecionou(texto, (f32::from(p.x), f32::from(p.y)), cx));
        });
    }

    fn selecionou(&mut self, texto: String, (x, y): (f32, f32), cx: &mut Context<Self>) {
        // apertar o próprio alto-falante também desfaz a seleção
        let nele = self.voz.lugar.is_some_and(|(a, b)| (a..a + LADO_DO_ALTO_FALANTE).contains(&x) && (b..b + LADO_DO_ALTO_FALANTE).contains(&y));
        if texto.is_empty() && nele {
            return;
        }
        self.voz.selecao = texto;
        if self.voz.lugar.take().is_some() {
            cx.notify();
        }
    }

    /// O botão do mouse subiu: se há texto selecionado, o alto-falante aparece ao lado.
    pub(super) fn soltou_a_selecao(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        if self.voz.lugar.is_some() || !self.voz.instalada || !self.voz.selecao.chars().any(char::is_alphanumeric) {
            return;
        }
        let cabe = |v: f32, max: f32| v.clamp(4.0, (max - LADO_DO_ALTO_FALANTE - 4.0).max(4.0));
        self.voz.lugar = Some((cabe(f32::from(p.x) + 8.0, f32::from(self.tamanho.width)), cabe(f32::from(p.y) + 10.0, f32::from(self.tamanho.height))));
        cx.notify();
    }

    pub(super) fn alto_falante_da_selecao(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (x, y) = self.voz.lugar?;
        let l = px(LADO_DO_ALTO_FALANTE);
        Some(
            botao().id("ler-selecao").attr("aria-label", t!("Ouvir o texto selecionado")).attr("title", t!("Ouvir o texto selecionado")).absolute().left(px(x)).top(px(y)).w(l).h(l).flex().items_center().justify_center()
                .style("z-index: 15; padding: 0; background-color: var(--fundo); border: 1px solid var(--acento); border-radius: 17px")
                .child(desenho(&self.amb, "alto-falante", self.tema.cor("acento"), 20.0, || ALTO_FALANTE.into()))
                .on_click(cx.listener(|t, _, _, cx| {
                    let s = std::mem::take(&mut t.voz.selecao);
                    t.voz.lugar = None;
                    t.ler(&s, cx);
                })),
        )
    }

    // ---- a aba ----

    /// Marca um tamanho do Whisper ou um idioma. Se tudo já está no computador, passa a valer na hora.
    fn escolher_a_voz(&mut self, e: Escolha, cx: &mut Context<Self>) {
        cx.notify();
        if self.voz.baixando.is_some() {
            return;
        }
        self.voz.escolhido = e;
        self.voz.situacao.clear();
        if e != self.voz.em_uso && baixar::instalada(&pasta(&self.amb), e) {
            self.usar_a_voz(e, cx);
        }
    }

    pub(super) fn usar_a_voz(&mut self, e: Escolha, cx: &mut Context<Self>) {
        cx.notify();
        self.parar_de_ler(); // o que falta dizer é no idioma de antes
        (self.voz.em_uso, self.voz.instalada) = (e, true);
        if let Err(e) = self.banco.guardar_preferencia("voz_whisper", e.whisper.chave()).and_then(|_| self.banco.guardar_preferencia("voz_idioma", e.idioma.chave())) {
            self.aviso = tf!("Não consegui guardar a escolha da voz: {e:#}");
        }
        // o microfone ligado passa a usar o novo
        if let Some(modo) = self.voz.modo.take() {
            self.ligar_voz(modo, cx);
        } else if self.voz.testando {
            self.testar_microfone(cx);
        }
    }

    /// Abre o microfone só para mostrar o volume e o que se entende. A conversa por voz, se estava ligada, para.
    pub(super) fn testar_microfone(&mut self, cx: &mut Context<Self>) {
        self.desligar_voz(cx);
        self.voz.testado.clear();
        (self.voz.testando, self.voz.pronta, self.voz.usuario_fala) = (true, false, false);
        let escolha = self.voz.em_uso;
        let espera = self.voz.esperas[Modo::Conversa as usize];
        let motor = self.motor(cx);
        motor.medir(true);
        motor.esperar(espera);
        motor.escutar(escolha);
    }

    /// Aumenta ou diminui a espera de um modo. Vale na hora, com o microfone aberto.
    fn mudar_espera(&mut self, modo: Modo, passos: isize, cx: &mut Context<Self>) {
        let atual = &mut self.voz.esperas[modo as usize];
        let i = ESPERAS.iter().position(|e| e == atual).unwrap_or(0);
        *atual = ESPERAS[i.saturating_add_signed(passos).min(ESPERAS.len() - 1)];
        let nova = *atual;
        if let Err(e) = self.banco.guardar_preferencia(modo.preferencia_da_espera(), &nova.to_string()) {
            self.aviso = tf!("Não consegui guardar a espera: {e:#}");
        }
        let em_uso = self.voz.modo.or(self.voz.testando.then_some(Modo::Conversa));
        if let Some(m) = self.voz.motor.as_ref().filter(|_| em_uso == Some(modo)) {
            m.esperar(nova);
        }
        cx.notify();
    }

    /// Sobe ou desce o corte um degrau. Vale na hora, com o microfone aberto.
    fn mudar_corte(&mut self, passos: isize, cx: &mut Context<Self>) {
        let i = CORTES.iter().position(|c| *c == self.voz.minimo).unwrap_or(0);
        self.voz.minimo = CORTES[i.saturating_add_signed(passos).min(CORTES.len() - 1)];
        if let Err(e) = self.banco.guardar_preferencia("voz_minimo", &self.voz.minimo.to_string()) {
            self.aviso = tf!("Não consegui guardar a captação do microfone: {e:#}");
        }
        if let Some(m) = &self.voz.motor {
            m.captar(self.voz.minimo);
        }
        cx.notify();
    }

    fn baixar_voz(&mut self, cx: &mut Context<Self>) {
        if self.voz.baixando.is_some() {
            return;
        }
        self.voz.situacao.clear();
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        let (t2, e2, onde, escolha) = (tela.clone(), envio.clone(), pasta(&self.amb), self.voz.escolhido);
        self.voz.a_baixar = baixar::falta(&onde, escolha);
        let tarefa = self.fios.spawn(async move {
            let andou = move |nome, n| {
                let tela = t2.clone();
                e2.send(move |cx| tela.update(cx, |t, cx| {
                    if let Some(b) = &mut t.voz.baixando {
                        (b.1, b.2) = (nome, n);
                    }
                    cx.notify();
                }));
            };
            let r = baixar::baixar(onde, escolha, andou).await;
            envio.send(move |cx| tela.update(cx, |t, cx| {
                t.voz.baixando = None;
                t.voz.situacao = match r {
                    Ok(()) => {
                        t.usar_a_voz(escolha, cx);
                        t!("✓ Pronto: use o microfone ao lado da caixa de texto.").into()
                    }
                    Err(e) => tf!("Não consegui baixar: {e:#}"),
                };
                cx.notify();
            }));
        });
        self.voz.baixando = Some((tarefa.abort_handle(), "", 0));
        cx.notify();
    }

    fn cancelar_download(&mut self, cx: &mut Context<Self>) {
        if let Some((tarefa, ..)) = self.voz.baixando.take() {
            tarefa.abort();
            self.voz.situacao = t!("Download cancelado. O que já ficou pronto não é baixado de novo.").into();
        }
        cx.notify();
    }

    fn remover_voz(&mut self, cx: &mut Context<Self>) {
        self.desligar_voz(cx);
        self.voz.motor = None;
        self.voz.lugar = None;
        self.voz.situacao = match baixar::remover(&pasta(&self.amb)) {
            Ok(()) => t!("A voz foi removida deste computador.").into(),
            Err(e) => tf!("Não consegui remover tudo: {e:#}"),
        };
        self.voz.instalada = baixar::instalada(&pasta(&self.amb), self.voz.em_uso);
        cx.notify();
    }

    pub(super) fn painel_voz(&self, cx: &mut Context<Self>) -> Div {
        let v = &self.voz;
        let mut corpo = coluna().child(titulo(t!("Voz")))
            .child(nota(t!("Converse falando com qualquer modelo que você já usa no Cerne. O Whisper escreve o que você diz e o Piper lê as respostas, os dois no processador deste computador: o áudio não vai para a internet e a placa de vídeo fica livre para o modelo.")));
        corpo = corpo.child(self.escolha_do_idioma(cx)).child(self.escolha_do_whisper(cx));
        if let Some((_, nome, n)) = &v.baixando {
            let parte = *n as f32 / v.a_baixar.max(1) as f32;
            corpo = corpo
                .child(div().id("voz-progresso").child(tf!("Baixando {nome}: {} de {} MB", mega(*n), mega(v.a_baixar))))
                .child(div().w_full().h(px(8.0)).style("background-color: var(--ativo); border-radius: 4px; overflow: hidden").child(div().h_full().style(format!("width: {:.1}%; background-color: var(--acento)", parte * 100.0))))
                .child(botao().id("voz-cancelar").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| t.cancelar_download(cx))));
        } else if v.instalada && v.escolhido != v.em_uso {
            corpo = corpo
                .child(principal().id("voz-baixar").child(tf!("Baixar e usar ({} MB)", mega(baixar::falta(&pasta(&self.amb), v.escolhido)))).on_click(cx.listener(|t, _, _, cx| t.baixar_voz(cx))))
                .child(nota(t!("Até terminar, a voz continua como está.")));
        } else if v.instalada {
            corpo = corpo
                .child(div().flex().gap_3()
                    .child(principal().id("voz-testar").child(t!("Ouvir um teste")).on_click(cx.listener(|t, _, _, cx| t.ler(&t.voz.em_uso.idioma.dizer(Frase::Teste), cx))))
                    .child(botao().id("voz-remover").child(t!("Remover do computador")).on_click(cx.listener(|t, _, _, cx| t.remover_voz(cx)))))
                .child(self.ajuste_do_microfone(cx))
                .child(self.ajuste_da_espera(cx))
                .child(titulo(t!("Como usar")))
                .child(nota(t!("Clique no microfone, ao lado da caixa de texto. Uma faixa mostra se ele está ouvindo, e nela você escolhe o modo:")))
                .child(nota(t!("Conversa: você fala, ele responde falando. Falar por cima interrompe a resposta.")))
                .child(nota(t!("Falar e executar: você fala, ele executa, e a resposta fica escrita. Clique em “Ouvir resposta” se quiser que ele leia.")))
                .child(nota(t!("Para ouvir um trecho da conversa, selecione-o com o mouse e clique no alto-falante que aparece. O que você fala entra na sessão aberta, junto com o que escreve.")))
                .child(nota(t!("São usados o microfone e a saída de som padrão do sistema. As permissões do agente continuam sendo dadas só na tela.")));
        } else {
            corpo = corpo
                .child(principal().id("voz-baixar").child(tf!("Baixar a voz ({} MB)", mega(baixar::falta(&pasta(&self.amb), v.escolhido)))).on_click(cx.listener(|t, _, _, cx| t.baixar_voz(cx))))
                .child(nota(t!("Baixa uma vez só o Whisper (transcrição), a voz do Piper no idioma escolhido e o detector de fala, e deixa tudo configurado. Não precisa instalar mais nada.")));
        }
        corpo.children((!v.situacao.is_empty()).then(|| div().id("voz-situacao").style("overflow-wrap: anywhere").child(v.situacao.clone())))
    }

    fn escolha_do_idioma(&self, cx: &mut Context<Self>) -> Div {
        let v = &self.voz;
        let marcado = v.escolhido.idioma;
        let mut opcoes = div().flex().flex_wrap().gap_2();
        for i in Idioma::TODOS {
            opcoes = opcoes.child(botao().id(format!("idioma-{}", i.chave()))
                .style(if i == marcado { "background-color: var(--ativo); border-color: var(--acento)" } else { "background-color: transparent" })
                .child(i.nome()).on_click(cx.listener(move |t, _, _, cx| t.escolher_a_voz(Escolha { idioma: i, ..t.voz.escolhido }, cx))));
        }
        let estado = match (marcado == v.em_uso.idioma && v.instalada, marcado.baixado(&pasta(&self.amb))) {
            (true, _) => t!("em uso").into(),
            (_, true) => t!("já baixada").into(),
            _ => format!("{} MB", mega(marcado.bytes())),
        };
        div().flex().flex_col().gap_2()
            .child(titulo(t!("Idioma da conversa")))
            .child(nota(t!("O idioma em que você fala e em que ele responde por voz. O das telas fica na aba Aparência.")))
            .child(opcoes)
            .child(div().id("idioma-voz").child(nota(&tf!("Voz: {} · {estado}", marcado.voz()))))
            .children((marcado == Idioma::Chines).then(|| nota(t!("Esta voz só fala chinês: nomes de arquivos e palavras em letras latinas ficam só na tela."))))
    }

    fn escolha_do_whisper(&self, cx: &mut Context<Self>) -> Div {
        let v = &self.voz;
        let onde = pasta(&self.amb);
        let mut opcoes = div().flex().flex_col().gap_2();
        for (t, id, nome, ajuda) in WHISPERS {
            let estado = match (t == v.em_uso.whisper && v.instalada, t.baixado(&onde)) {
                (true, _) => t!("em uso").into(),
                (_, true) => t!("já baixado").into(),
                _ => format!("{} MB", mega(t.bytes())),
            };
            opcoes = opcoes.child(opcao(id, t == v.escolhido.whisper, &format!("{} · {estado}", nome.t()), ajuda.t()).on_click(cx.listener(move |x, _, _, cx| x.escolher_a_voz(Escolha { whisper: t, ..x.voz.escolhido }, cx))));
        }
        div().flex().flex_col().gap_2()
            .child(titulo(t!("Tamanho do Whisper")))
            .child(nota(t!("Isto muda diretamente a velocidade da resposta: ele transcreve cada frase antes de o modelo começar a responder. Quanto maior, menos palavras trocadas e mais espera.")))
            .child(opcoes)
            .child(nota(t!("Tempos de uma frase curta num Ryzen 5 5600GT. Num processador mais fraco, a espera cresce na mesma proporção.")))
    }

    fn ajuste_do_microfone(&self, cx: &mut Context<Self>) -> Div {
        let v = &self.voz;
        let onde = |db: f32| ((db - MEDIDOR.0) / (MEDIDOR.1 - MEDIDOR.0)).clamp(0.0, 1.0) * 100.0;
        let ligado = v.minimo > CAPTA_TUDO;
        let (nivel, passa) = v.nivel.unwrap_or((MEDIDOR.0, false));
        let estado = match v.nivel {
            _ if !v.testando => "",
            None => t!("Abrindo o microfone…"),
            Some(_) if v.usuario_fala => t!("Captando voz"),
            Some((_, true)) => t!("Volume acima do corte"),
            Some(_) => t!("Ignorado: baixo demais"),
        };
        let barra = div().id("voz-medidor").relative().w_full().h(px(14.0)).style("background-color: var(--ativo); border-radius: 4px; overflow: hidden")
            .child(div().h_full().style(format!("width: {:.1}%; background-color: var(--{})", onde(nivel), if passa { "verde" } else { "suave" })))
            .children(ligado.then(|| div().absolute().top(px(0.0)).h_full().w(px(3.0)).style(format!("left: {:.1}%; background-color: var(--vermelho)", onde(v.minimo as f32)))));
        div().flex().flex_col().gap_3()
            .child(titulo(t!("Captação do microfone")))
            .child(nota(t!("Se ele pega a conversa de outras pessoas, suba o corte: vozes mais baixas do que ele são ignoradas. O ponto certo é acima das vozes do fundo e abaixo da sua.")))
            .child(div().flex().items_center().gap_3()
                .child(botao().id("corte-menos").attr("aria-label", t!("Captar mais")).child("−").on_click(cx.listener(|t, _, _, cx| t.mudar_corte(-1, cx))))
                .child(div().id("corte").w(px(210.0)).style("text-align: center; font-weight: 500").child(if ligado { tf!("Corte em {} dB", v.minimo) } else { t!("Sem corte: capta tudo").into() }))
                .child(botao().id("corte-mais").attr("aria-label", t!("Captar menos")).child("+").on_click(cx.listener(|t, _, _, cx| t.mudar_corte(1, cx))))
                .child(if v.testando {
                    botao().id("mic-parar").child(t!("Parar o teste")).on_click(cx.listener(|t, _, _, cx| t.desligar_voz(cx)))
                } else {
                    botao().id("mic-testar").child(t!("Testar o microfone")).on_click(cx.listener(|t, _, _, cx| t.testar_microfone(cx)))
                }))
            .children(v.testando.then(|| div().flex().flex_col().gap_2().child(barra)
                .child(nota(estado))
                .child(nota(t!("Fique calado e veja até onde o fundo chega; depois fale. Deixe o risco vermelho entre os dois. Nada do teste vai para a conversa.")))
                .children((!v.testado.is_empty()).then(|| div().id("mic-ouvi").style("overflow-wrap: anywhere").child(tf!("Entendi: {}", v.testado))))))
    }

    fn ajuste_da_espera(&self, cx: &mut Context<Self>) -> Div {
        let mut linhas = div().flex().flex_col().gap_3();
        for ((modo, _, nome, _), (menos, mais)) in MODOS.into_iter().zip([("espera-conversa-menos", "espera-conversa-mais"), ("espera-executar-menos", "espera-executar-mais")]) {
            let espera = self.voz.esperas[modo as usize];
            let padrao = if espera == modo.espera_padrao() { t!(" (padrão)") } else { "" };
            linhas = linhas.child(div().flex().items_center().gap_3()
                .child(div().w(px(150.0)).child(nome.t()))
                .child(botao().id(menos).attr("aria-label", t!("Esperar menos")).child("−").on_click(cx.listener(move |t, _, _, cx| t.mudar_espera(modo, -1, cx))))
                .child(div().w(px(120.0)).style("text-align: center; font-weight: 500").child(decimal(format!("{:.1} s{padrao}", espera as f32 / 1000.0))))
                .child(botao().id(mais).attr("aria-label", t!("Esperar mais")).child("+").on_click(cx.listener(move |t, _, _, cx| t.mudar_espera(modo, 1, cx)))));
        }
        div().flex().flex_col().gap_3()
            .child(titulo(t!("Espera depois do silêncio")))
            .child(nota(t!("Quanto tempo você fica calado até ele entender que terminou. Menos: responde mais rápido, mas pode cortar você numa pausa. Mais: dá tempo de pensar, e a resposta demora.")))
            .child(linhas)
    }
}
