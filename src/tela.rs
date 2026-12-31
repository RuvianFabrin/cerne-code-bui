//! A janela: sessões à esquerda, conversa à direita.

mod agente;
mod ajustes;
mod anexos;
mod aparencia;
mod arrastar;
mod atualizacao;
mod biblioteca;
mod busca;
mod compactacao;
mod contexto;
mod escolher;
mod fila;
mod gerador;
mod mcp;
mod memoria;
mod organizar;
mod paineis;
mod pastas;
mod revisao;
mod seletor;
mod voz;

#[cfg(test)]
pub(crate) use self::voz::PARA_OUVIR;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use blenderui::prelude::*;

use self::agente::Turno;
use self::anexos::Anexo;
pub(crate) use self::anexos::{Miniatura, imagem};
use self::escolher::Alvo;
use self::paineis::{Formulario, Painel, botao};
use crate::agente::{Ambiente, Concluido};
use crate::aparencia::{Aparencia, familia};
use crate::biblioteca::{Peca, Tipo};
use crate::chat::{BUSCA, BUSCA_EXPANDIDA, Mensagem};
use crate::db::{Banco, Grupo, Sessao};
use crate::janela::Janela;
use crate::lingua::{t, tf};
use crate::models::ExecutionMode;
use crate::passo::tempo;
use crate::provedor::conexoes::Conexao;
use crate::provedor::imagem::{Gerador, Servidor};
use crate::tema::Tema;

const CONVERSA: &str = "conversa";
const BARRA: &str = "barra";
/// Largura máxima da coluna de leitura (mensagens e caixa de texto), centralizada na área da conversa.
const COLUNA: f32 = 782.0;
const LARGURA_BARRA: f32 = 14.0;
const ALTURA_MARCA: f32 = 9.0;
/// Menor altura do marcador da barra: numa sessão de milhares de mensagens a proporção daria poucos px.
const MENOR_MARCADOR: f32 = 40.0;

/// O que fica parado na tela quando o trecho carregado muda.
#[derive(Clone, Copy)]
enum Ancora {
    Fim,
    /// O ponto `f32` px abaixo do topo da mensagem (acima, se negativo) fica no topo da tela.
    Mensagem(usize, f32),
}

pub struct Tela {
    banco: Rc<Banco>,
    sessoes: Vec<Sessao>,
    /// As pastas da lista, o menu aberto numa linha dela e a sessão sendo arrastada.
    grupos: Vec<Grupo>,
    menu: Option<organizar::Menu>,
    levando: Option<organizar::Levando>,
    atual: usize,
    janela: Janela,
    /// As mensagens de `janela.carregadas`; nenhuma outra fica na memória.
    mensagens: BTreeMap<usize, Mensagem>,
    expandidas: HashSet<usize>,
    /// Alturas dos vazios acima e abaixo. Só mudam junto com o trecho carregado.
    vazios: (f32, f32),
    /// Topo da tela dentro da conversa, a altura da tela e a maior rolagem possível.
    rolagem: f32,
    visivel: f32,
    maximo: f32,
    no_fim: bool,
    ancora: Option<Ancora>,
    /// A mensagem a pôr no topo quando as alturas em volta dela forem as reais.
    destino: Option<usize>,
    /// As mensagens do usuário (posição e começo), para os traços à esquerda da conversa.
    marcas: Vec<(usize, String)>,
    /// Conferir, no próximo desenho, as alturas reais e se falta carregar algo.
    conferir: bool,
    /// Barra de rolagem: onde ela começa na janela e, ao arrastar, o ponto do marcador que foi pego.
    topo_barra: f32,
    arrasto: Option<f32>,
    tamanho: Size<Pixels>,
    rascunho: String,
    aviso: String,
    painel: Painel,
    form: Formulario,
    /// Há arquivos arrastados por cima da janela.
    soltar_aqui: bool,
    /// A janela de escolher arquivo do sistema está aberta.
    escolhendo: bool,
    tema: Tema,
    aparencia: Aparencia,
    /// O painel que acabou de abrir começa do topo, e não de onde o anterior parou.
    ao_topo: bool,
    /// Há um redesenho marcado para daqui a um segundo.
    relogio: bool,
    /// As memórias abertas para edição.
    memorias: HashMap<memoria::Qual, memoria::Edicao>,
    /// O prompt da compactação em edição: sobrevive a fechar os ajustes, como as memórias.
    prompt: memoria::Edicao,
    /// O que vai junto com o rascunho, e o número do último, para achar cada um.
    anexos: Vec<Anexo>,
    ultimo_anexo: u32,
    /// Enviar quando os anexos ficarem prontos.
    enviar_depois: bool,
    /// Por conexão e modelo: aceita imagem? `None` enquanto o servidor não responde.
    visao: HashMap<(String, String), Option<bool>>,
    /// Os agentes, skills, personas e programas; o menu do `/`; e quantos quadros ainda tentar pôr o cursor na
    /// caixa de texto.
    pecas: Vec<Peca>,
    /// O tipo e o nome do agente ou da persona da sessão aberta.
    perfil: Option<(Tipo, String)>,
    /// Uma janela foi aberta e o que ela carregou ainda está na memória.
    a_soltar: bool,
    barra: Option<biblioteca::Barra>,
    focar_texto: u8,
    conexoes: Vec<Conexao>,
    /// A lista aberta no topo: tipo, conexão ou modelo.
    seletor: Option<seletor::Seletor>,
    /// O que cada servidor listou desde que o app abriu, por conexão.
    listas: HashMap<String, Vec<String>>,
    /// O gerador de imagem em uso, os servidores locais e se o próximo envio vai direto a ele.
    gerador: Gerador,
    servidores: Vec<Servidor>,
    imagem_direta: bool,
    amb: Arc<Ambiente>,
    /// Onde os turnos rodam, fora da thread da tela.
    fios: tokio::runtime::Handle,
    /// Por sessão: o turno em andamento, os tokens (usados, janela), os comandos que terminaram durante o
    /// turno e as retomadas automáticas desde a última mensagem do usuário.
    turnos: HashMap<String, Turno>,
    uso: HashMap<String, (u32, u32)>,
    notas: HashMap<String, Vec<Concluido>>,
    continuacoes: HashMap<String, u32>,
    /// As edições da sessão aberta à espera de aceite.
    revisao: revisao::Revisao,
    voz: voz::Voz,
    atualizacao: atualizacao::Atualizacao,
}

impl Tela {
    pub fn nova(banco: Rc<Banco>, amb: Arc<Ambiente>, fios: tokio::runtime::Handle, aviso: String, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let (tela, envio) = (cx.entity(), cx.ui_sender());
            amb.trabalhos.ao_concluir(move |c| {
                envio.send(move |cx| tela.update(cx, |t: &mut Self, cx| t.concluiu(c, cx)));
            });
            Self::ligar_arrastar(cx);
            let tema = Tema::ler(&banco.preferencia("tema").ok().flatten().unwrap_or_default());
            tema.aplicar();
            let mut t = Self {
                conexoes: banco.conexoes().unwrap_or_default(),
                pecas: Vec::new(),
                perfil: None,
                a_soltar: false,
                barra: None,
                focar_texto: 0,
                seletor: None,
                listas: HashMap::new(),
                gerador: banco.gerador().unwrap_or_default(),
                servidores: banco.servidores_de_imagem().unwrap_or_default(),
                imagem_direta: false,
                sessoes: Vec::new(),
                grupos: Vec::new(),
                menu: None,
                levando: None,
                atual: 0,
                janela: Janela::nova(0, 0.0),
                mensagens: BTreeMap::new(),
                expandidas: HashSet::new(),
                vazios: (0.0, 0.0),
                rolagem: 0.0,
                visivel: 700.0,
                maximo: 0.0,
                no_fim: true,
                ancora: None,
                destino: None,
                marcas: Vec::new(),
                conferir: false,
                topo_barra: 0.0,
                arrasto: None,
                tamanho: size(px(0.0), px(0.0)),
                rascunho: String::new(),
                aviso: String::new(),
                painel: Painel::Conversa,
                form: Formulario::default(),
                soltar_aqui: false,
                escolhendo: false,
                tema,
                aparencia: banco.aparencia().unwrap_or_default(),
                relogio: false,
                ao_topo: false,
                memorias: HashMap::new(),
                prompt: Default::default(),
                anexos: Vec::new(),
                ultimo_anexo: 0,
                enviar_depois: false,
                visao: HashMap::new(),
                voz: voz::Voz::nova(&amb, &banco),
                amb,
                fios,
                turnos: HashMap::new(),
                uso: HashMap::new(),
                notas: HashMap::new(),
                continuacoes: HashMap::new(),
                revisao: Default::default(),
                atualizacao: Default::default(),
                banco,
            };
            t.aparencia.aplicar();
            t.recarregar_sessoes();
            t.abrir(0, cx);
            if !aviso.is_empty() {
                t.aviso = aviso;
            }
            t
        })
    }

    fn abrir(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(s) = self.sessoes.get(i) else { return };
        self.janela = Janela::nova(s.mensagens as usize, self.visivel);
        self.atual = i;
        self.painel = Painel::Conversa;
        self.enviar_depois = false;
        self.imagem_direta = false;
        self.barra = None;
        self.voz_em_outra_sessao();
        self.ler_perfil();
        self.aviso.clear();
        self.mensagens.clear();
        self.expandidas.clear();
        self.marcas.clear();
        self.revisao = Default::default();
        self.ler_edicoes();
        self.ler_marcas();
        self.ir_para_o_fim();
        cx.notify();
    }

    /// Relê a lista de sessões, mantendo aberta a mesma.
    fn recarregar_sessoes(&mut self) {
        let aberta = self.sessoes.get(self.atual).map(|s| s.id.clone());
        match self.banco.sessoes() {
            Ok(s) => self.sessoes = s,
            Err(e) => self.aviso = tf!("Não consegui ler as sessões: {e:#}"),
        }
        match self.banco.grupos() {
            Ok(g) => self.grupos = g,
            Err(e) => self.aviso = tf!("Não consegui ler as pastas da lista: {e:#}"),
        }
        self.atual = self.sessoes.iter().position(|s| Some(&s.id) == aberta.as_ref()).unwrap_or(0);
        self.ler_perfil();
    }

    fn mudar_tema(&mut self, cx: &mut Context<Self>) {
        self.tema = self.tema.outro();
        self.tema.aplicar();
        if let Err(e) = self.banco.guardar_preferencia("tema", self.tema.nome()) {
            self.aviso = tf!("Não consegui guardar o tema: {e:#}");
        }
        cx.notify();
    }

    /// Acrescenta as mensagens do usuário que ainda não estão em `marcas`.
    fn ler_marcas(&mut self) {
        let Some(s) = self.sessoes.get(self.atual) else { return };
        let depois = self.marcas.last().map_or(-1, |m| m.0 as i64);
        match self.banco.do_usuario(&s.id, depois) {
            Ok(novas) => self.marcas.extend(novas),
            Err(e) => self.aviso = tf!("Não consegui ler as mensagens: {e:#}"),
        }
    }

    /// Leva a mensagem `i` ao topo da tela.
    fn ir_para(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.no_fim = false;
        self.ancora = None;
        // a posição é um palpite até carregar o que há em volta; `destino` acerta depois
        window.set_scroll_offset(CONVERSA, 0.0, self.janela.altura(0..i).min(self.maximo));
        self.destino = Some(i);
        cx.notify();
    }

    fn ir_para_o_fim(&mut self) {
        self.destino = None;
        let y = self.janela.altura(0..self.janela.total()) - self.visivel;
        self.janela.carregadas = self.janela.perto_de(y, self.visivel);
        self.carregar();
        self.no_fim = true;
        self.ancora = Some(Ancora::Fim);
        self.conferir = true;
    }

    /// Deixa em `mensagens` exatamente `janela.carregadas`: busca o que falta e solta o resto.
    fn carregar(&mut self) {
        let faixa = self.janela.carregadas.clone();
        self.mensagens.retain(|i, _| faixa.contains(i));
        if let Err(e) = self.buscar(faixa.clone()) {
            self.aviso = tf!("Não consegui ler as mensagens: {e:#}");
        }
        self.vazios = (self.janela.altura(0..faixa.start), self.janela.altura(faixa.end..self.janela.total()));
    }

    fn buscar(&mut self, faixa: std::ops::Range<usize>) -> Result<()> {
        let Some(s) = self.sessoes.get(self.atual) else { return Ok(()) };
        let mut i = faixa.start;
        while i < faixa.end {
            if self.mensagens.contains_key(&i) {
                i += 1;
                continue;
            }
            let fim = (i..faixa.end).find(|k| self.mensagens.contains_key(k)).unwrap_or(faixa.end);
            for l in self.banco.mensagens(&s.id, i..fim, BUSCA)? {
                let mut m = Mensagem::nova(&l, false);
                m.imagens = anexos::miniaturas(&self.amb, &l.imagens);
                self.mensagens.insert(l.seq as usize, m);
            }
            i = fim;
        }
        // expandidas que voltaram para perto da tela
        for i in faixa.filter(|i| self.expandidas.contains(i)) {
            if self.mensagens.get(&i).is_some_and(|m| !m.expandida) {
                for l in self.banco.mensagens(&s.id, i..i + 1, BUSCA_EXPANDIDA)? {
                    let mut m = Mensagem::nova(&l, true);
                    m.imagens = anexos::miniaturas(&self.amb, &l.imagens);
                    self.mensagens.insert(i, m);
                }
            }
        }
        Ok(())
    }

    fn alternar(&mut self, i: usize, cx: &mut Context<Self>) {
        if !self.expandidas.remove(&i) {
            self.expandidas.insert(i);
        }
        self.mensagens.remove(&i);
        self.carregar();
        self.fixar_leitura();
        cx.notify();
    }

    /// Mantém no lugar o que está no topo da tela, qualquer que seja a mudança a seguir.
    fn fixar_leitura(&mut self) {
        let (i, dentro) = self.janela.ancora(self.rolagem, self.visivel);
        self.no_fim = false;
        self.ancora = Some(Ancora::Mensagem(i, dentro));
        self.conferir = true;
    }

    /// A posição mudou depois do `render` (a âncora só é resolvida após o layout): a barra precisa segui-la.
    fn rolou(&mut self, y: f32, cx: &mut Context<Self>) {
        if (y - self.rolagem).abs() > 0.5 {
            cx.notify();
        }
    }

    /// Acompanha a rolagem a cada desenho.
    fn seguir_rolagem(&mut self, window: &mut Window) {
        self.rolagem = window.scroll_offset(CONVERSA).1;
        // um aviso ou um pedido acima da caixa de texto muda a altura da conversa
        if window.bounds_of(CONVERSA).is_some_and(|b| (b.size.height - self.visivel).abs() > 0.5) {
            self.conferir = true;
            if self.no_fim {
                self.ancora = Some(Ancora::Fim);
            }
        }
        // enquanto há conferência pendente, `maximo` ainda é o do desenho anterior
        if !self.conferir {
            self.no_fim = self.rolagem >= self.maximo - 2.0;
            self.conferir = !self.janela.cobre(self.rolagem, self.visivel);
        }
        if self.conferir {
            self.conferir_desenho(window);
        }
    }

    /// Topo e altura do marcador dentro da barra; `None` quando tudo cabe na tela.
    fn marcador(&self) -> Option<(f32, f32)> {
        if self.maximo <= 0.0 {
            return None;
        }
        let altura = (self.visivel * self.visivel / (self.visivel + self.maximo)).max(MENOR_MARCADOR).min(self.visivel);
        Some(((self.visivel - altura) * (self.rolagem / self.maximo).clamp(0.0, 1.0), altura))
    }

    fn pegar_barra(&mut self, y: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some((topo, altura)) = self.marcador() else { return };
        let dentro = y - self.topo_barra - topo;
        // fora do marcador, ele pula para o ponteiro
        self.arrasto = Some(if (0.0..altura).contains(&dentro) { dentro } else { altura / 2.0 });
        self.arrastar(y, window, cx);
    }

    fn arrastar(&mut self, y: f32, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(pego), Some((_, altura))) = (self.arrasto, self.marcador()) else { return };
        let parte = (y - self.topo_barra - pego) / (self.visivel - altura).max(1.0);
        if parte >= 1.0 {
            self.ir_para_o_fim();
        } else {
            self.no_fim = false;
            window.set_scroll_offset(CONVERSA, 0.0, parte.max(0.0) * self.maximo);
        }
        cx.notify();
    }

    /// Lê do último desenho as alturas reais e troca o trecho carregado se a tela chegou perto da borda.
    fn conferir_desenho(&mut self, window: &mut Window) {
        let Some(area) = window.bounds_of(CONVERSA) else {
            return window.request_animation_frame(); // ainda não houve desenho
        };
        self.visivel = area.size.height;
        self.topo_barra = area.origin.y;
        for &i in self.mensagens.keys() {
            if let Some(b) = window.bounds_of(&id_mensagem(i)) {
                self.janela.medir(i, b.size.height);
            }
        }
        if let Some(lista) = window.bounds_of("lista") {
            self.maximo = (lista.size.height - self.visivel).max(0.0);
        }
        // a conversa ficou menor que o palpite: o BUI desenha no fim, mas guarda a posição antiga, e a roda
        // só voltaria a responder depois de gastar a diferença
        if self.rolagem > self.maximo {
            self.rolagem = self.maximo;
            window.set_scroll_offset(CONVERSA, 0.0, self.maximo);
        }
        if self.janela.cobre(self.rolagem, self.visivel) {
            self.conferir = false;
            return;
        }
        if self.no_fim {
            self.ancora = Some(Ancora::Fim);
        } else {
            let (i, dentro) = self.janela.ancora(self.rolagem, self.visivel);
            self.ancora = Some(Ancora::Mensagem(i, dentro));
        }
        self.janela.carregadas = self.janela.perto_de(self.rolagem, self.visivel);
        self.carregar();
        window.request_animation_frame(); // o que entrou agora só tem altura depois de desenhado
    }

    fn conversa(&self, ancora: Option<Ancora>, cx: &mut Context<Self>) -> Div {
        let mut lista = div().id("lista").w_full().child(div().h(px(self.vazios.0)));
        let sobre = rgb(self.tema.cor("ativo"));
        let ha = self.sessoes.get(self.atual).and_then(|s| self.turnos.get(&s.id)).map(|t| t.desde.elapsed().as_millis() as u64).filter(|ms| *ms >= 1000).map(tempo);
        for (&i, m) in &self.mensagens {
            let botao = m.alterna().then(|| {
                let texto = m.rotulo_do_botao();
                // não é um `button`: os controles do BUI seguram a roda do mouse, e a conversa parava de rolar
                div().id(format!("alternar{i}")).mt_1().cursor_pointer().style("width: fit-content; color: var(--acento); font-size: 13px; font-weight: 600; user-select: none").child(texto).on_click(cx.listener(move |t, _, _, cx| t.alternar(i, cx))).into_any_element()
            });
            let mut linha = div().id(id_mensagem(i)).relative().w_full().max_w(px(COLUNA)).mx_auto().px(px(20.0)).child(m.desenhar(
                botao,
                &|titulo| titulo.id(format!("passo{i}")).hover(move |s| s.bg(sobre)).on_click(cx.listener(move |t, _, _, cx| t.alternar(i, cx))),
                ha.as_deref(),
            ));
            if let Some(Ancora::Mensagem(a, dentro)) = ancora
                && a == i
            {
                linha = linha.child(div().id("ancora").absolute().left(px(0.0)).top(px(dentro)).w(px(1.0)).h(px(1.0)));
            }
            lista = lista.child(linha);
        }
        if let Some(m) = self.parcial() {
            lista = lista.child(div().id("parcial").w_full().max_w(px(COLUNA)).mx_auto().px(px(20.0)).child(m.desenhar(None, &|d| d, None)));
        }
        lista = lista.child(div().h(px(self.vazios.1))).child(div().id("fim").h(px(0.0)));
        let rolavel = div().id(CONVERSA).flex_1().min_w(px(0.0)).h_full().overflow_y_scroll().style(format!("font-size: {}px; line-height: 1.55", self.aparencia.conversa))
            // durante uma resposta a tela segue o fim; a roda para cima solta na hora
            .on_scroll_wheel(cx.listener(|t, e: &ScrollWheelEvent, _, _| {
                if e.delta > 0.0 && t.maximo > 0.0 {
                    t.no_fim = false;
                    t.ancora = None;
                }
            }))
            .on_scroll(cx.listener(|t, e: &ScrollEvent, _, cx| t.rolou(f32::from(e.offset.y), cx)))
            .child(lista);

        let mut barra = div().id(BARRA).relative().w(px(LARGURA_BARRA)).h_full().style("user-select: none")
            .on_mouse_down(MouseButton::Left, cx.listener(|t, e: &MouseDownEvent, w, cx| t.pegar_barra(f32::from(e.position.y), w, cx)));
        if let Some((topo, altura)) = self.marcador() {
            let cor = if self.arrasto.is_some() { "var(--barra-pega)" } else { "var(--barra)" };
            barra = barra.child(
                div().absolute().left(px(3.0)).top(px(topo)).w(px(LARGURA_BARRA - 6.0)).h(px(altura))
                    .style(format!("background-color: {cor}; border-radius: 4px")),
            );
        }

        let mut area = div().relative().size_full().flex().child(rolavel).child(barra);
        // um traço por mensagem do usuário, como no Cerne Code; se não couberem todos, os mais recentes
        if self.marcas.len() > 1 {
            let cabem = ((self.visivel - 24.0) / ALTURA_MARCA).max(1.0) as usize;
            let mut marcas = div().id("marcas").absolute().left(px(0.0)).top(px(12.0));
            for (i, texto) in &self.marcas[self.marcas.len().saturating_sub(cabem)..] {
                let i = *i;
                let nome = texto.split_whitespace().collect::<Vec<_>>().join(" ");
                marcas = marcas.child(
                    div().id(format!("marca{i}")).attr("title", nome).cursor_pointer().w(px(14.0)).h(px(ALTURA_MARCA)).flex().items_center().pl(px(3.0))
                        .child(div().w(px(9.0)).h(px(3.0)).style("background-color: var(--barra); border-radius: 2px"))
                        .on_click(cx.listener(move |t, _, w, cx| t.ir_para(i, w, cx))),
                );
            }
            area = area.child(marcas);
        }
        if !self.no_fim {
            // centralizada sobre a caixa de texto, como no Cerne Code; sem o `z-index`, o BUI desenha o texto dos balões por cima
            area = area.child(
                div().absolute().bottom(px(12.0)).left(px(0.0)).right(px(LARGURA_BARRA)).h(px(36.0)).flex().justify_center().style("pointer-events: none; z-index: 1").child(
                div().id("ir-para-o-fim").style("pointer-events: auto").w(px(36.0)).h(px(36.0))
                    .flex().items_center().justify_center().cursor_pointer()
                    .style("background-color: var(--fundo); color: var(--texto); border: 1px solid var(--botao-borda); border-radius: 18px; font-size: 19px; user-select: none")
                    .on_click(cx.listener(|t, _, _, cx| {
                        t.ir_para_o_fim();
                        cx.notify();
                    }))
                    .child("↓"),
                ),
            );
        }
        area
    }
}

fn id_mensagem(i: usize) -> String {
    format!("m{i}")
}

impl Render for Tela {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.soltar_o_que_fechou();
        self.cuidar_do_menu(window, cx);
        self.cuidar_do_seletor(window);
        self.cuidar_da_barra(window, cx);
        self.cuidar_do_arrasto(window, cx);
        self.cuidar_da_selecao(window, cx);
        // outra largura muda a altura de tudo: guarda o ponto de leitura antes
        let tamanho = window.viewport_size();
        if tamanho != self.tamanho {
            self.tamanho = tamanho;
            if self.no_fim {
                self.ir_para_o_fim();
            } else {
                self.fixar_leitura();
            }
            window.request_animation_frame();
        } else if self.painel == Painel::Conversa || self.painel.ajuste() {
            self.seguir_rolagem(window);
        }
        if let Some(i) = self.destino.filter(|_| !self.conferir) {
            self.destino = None;
            // a soma de milhares de alturas pode errar o lugar por mais do que o trecho carregado
            if !self.mensagens.contains_key(&i) {
                self.janela.carregadas = self.janela.perto_de(self.janela.altura(0..i), self.visivel);
                self.carregar();
            }
            self.ancora = Some(Ancora::Mensagem(i, 0.0));
            self.conferir = true;
            window.request_animation_frame();
        }
        if std::mem::take(&mut self.ao_topo) {
            window.set_scroll_offset("painel", 0.0, 0.0);
        }
        let ancora = self.ancora.take();
        match ancora {
            Some(Ancora::Fim) => window.scroll_into_view("fim", 1.0, None),
            Some(Ancora::Mensagem(..)) => window.scroll_into_view("ancora", 0.0, None),
            None => {}
        }

        let cartao = rgb(self.tema.cor("cartao"));
        let sobre = rgb(self.tema.cor("destaque-sobre"));
        let lateral = div().w(px(272.0)).flex_shrink_0().h_full().flex().flex_col().style("border-right: 1px solid var(--borda); padding: 10px 8px")
            .child(div().style("padding: 4px 8px 10px; font-size: 15px; font-weight: 600").child("Cerne Code"))
            // cheio e solto da lista, para não parecer mais uma sessão
            .child(div().id("nova-sessao").cursor_pointer().hover(move |s| s.bg(sobre))
                .style("background-color: var(--destaque); color: var(--no-destaque); border-radius: 8px; padding: 8px 10px; text-align: left; font-size: 14px; font-weight: 600; user-select: none")
                .child(t!("+  Nova sessão")).on_click(cx.listener(|t, _, _, cx| t.abrir_nova_sessao(cx))))
            .child(self.titulo_da_lista(cx))
            .child(self.lista_de_sessoes(cx))
            .child(div().style("border-top: 1px solid var(--borda); padding-top: 6px; margin-top: 6px")
                .children(self.etiqueta_da_atualizacao(cx))
                .child(div().id("biblioteca").attr("role", "button").flex().items_center().gap_2().cursor_pointer().hover(move |s| s.bg(cartao))
                    .style("border-radius: 6px; padding: 7px 8px; font-size: 14px; font-weight: 500; user-select: none")
                    .child(ajustes::desenho(&self.amb, "agentes", self.tema.cor("suave"), 18.0, || r#"<circle cx="12" cy="8" r="3.8"/><path d="M4.8 20c.7-4.4 3.6-6.2 7.2-6.2s6.5 1.8 7.2 6.2"/>"#.into())).child(t!("Agentes e skills"))
                    .on_click(cx.listener(|t, _, _, cx| t.abrir_biblioteca(cx))))
                .child(div().id("configuracoes").attr("role", "button").flex().items_center().gap_2().cursor_pointer().hover(move |s| s.bg(cartao))
                    .style("border-radius: 6px; padding: 7px 8px; font-size: 14px; font-weight: 500; user-select: none")
                    .child(ajustes::engrenagem(&self.amb, self.tema.cor("suave"), 18.0)).child(t!("Configurações"))
                    .on_click(cx.listener(|t, _, _, cx| t.abrir_configuracoes(cx))))
                .child(div().id("tema").cursor_pointer().hover(move |s| s.bg(cartao))
                .style("border-radius: 6px; padding: 7px 8px; color: var(--suave); font-size: 14px; font-weight: 500; user-select: none")
                .child(if self.tema == Tema::Claro { t!("Usar tema escuro") } else { t!("Usar tema claro") })
                .on_click(cx.listener(|t, _, _, cx| t.mudar_tema(cx)))));

        // posições do Cerne Code: em cima o modelo e as pastas; na caixa de texto, à esquerda o que muda o
        // próximo envio e à direita o contexto e o botão
        let mut cabecalho = div().w_full().max_w(px(COLUNA)).mx_auto().flex().items_center().gap_2().px(px(20.0)).py_2();
        let mut acoes = div().flex().min_w(px(0.0)).items_center().gap_1();
        let mut medidor = None;
        match self.sessoes.get(self.atual) {
            None => cabecalho = cabecalho.child(t!("Nenhuma sessão ainda: crie uma em “+ Nova sessão”.")),
            Some(s) => {
                let uso = self.uso.get(&s.id).map_or(t!("Contexto").to_string(), |(u, j)| format!("ctx {:.1}k / {}k ({}%)", *u as f32 / 1000.0, j / 1000, u * 100 / (*j).max(1)));
                let uso = uso + &contexto::rotulo(&s.config.fixed_context);
                cabecalho = cabecalho
                    .child(self.seletores(cx))
                    .child(botao().id("abrir-pastas").child(t!("Pastas")).on_click(cx.listener(|t, _, _, cx| if t.painel == Painel::Pastas { t.fechar_painel(cx) } else { t.abrir_pastas(cx) })));
                let redondo = |id: &'static str, nome: &'static str| botao().id(id.to_string()).attr("aria-label", nome).attr("title", nome).w(px(32.0)).h(px(32.0)).flex().items_center().justify_center()
                    .style("padding: 0; border-color: transparent; background-color: transparent; color: var(--suave)");
                acoes = acoes
                    .child(redondo("anexar", t!("Anexar arquivos")).style("font-size: 22px").child("+").on_click(cx.listener(|t, _, _, cx| t.escolher(Alvo::Anexos, cx))))
                    .child(redondo("ajustes", t!("Modo, tarefas, memória e MCP desta sessão")).child(ajustes::engrenagem(&self.amb, self.tema.cor("suave"), 20.0)).on_click(cx.listener(|t, _, _, cx| t.abrir_ajustes(cx))))
                    .child(self.botao_do_microfone(cx))
                    .children(self.etiqueta_do_perfil(cx));
                medidor = Some(
                    botao().id("abrir-contexto").style("color: var(--suave); border-color: transparent; background-color: transparent; flex-shrink: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis").child(uso)
                        .on_click(cx.listener(|t, _, _, cx| if t.painel == Painel::Contexto { t.fechar_painel(cx) } else { t.abrir_contexto(cx) })),
                );
            }
        }
        let (estado, pensamento) = self.turno_atual().map_or((None, String::new()), |t| {
            let ms = t.desde.elapsed().as_millis() as u64;
            (Some(if ms < 1000 { t.estado.clone() } else { format!("{} {}", t.estado, tempo(ms)) }), t.pensamento.clone())
        });
        // acima da caixa: assim um aviso comprido não tira os botões do lugar
        let situacao = match &estado {
            Some(e) if !self.aviso.is_empty() => format!("{e}  ·  {}", self.aviso),
            Some(e) => e.clone(),
            None => self.aviso.clone(),
        };
        let janela = self.janela_de_ajustes(&situacao, cx);
        let yolo = self.sessoes.get(self.atual).is_some_and(|s| s.config.execution_mode == ExecutionMode::Yolo);
        let area = match self.painel {
            painel if painel == Painel::Conversa || painel.ajuste() => self.conversa(ancora, cx).into_any_element(),
            painel => {
                let corpo = match painel {
                    Painel::Contexto => self.painel_contexto(cx),
                    Painel::Pastas => self.painel_pastas(cx),
                    _ => self.painel_nova_sessao(cx),
                };
                // os 8 px compensam a barra fina, para alinhar com a caixa de texto
                div().id("painel").size_full().pr(px(8.0)).overflow_y_scroll().style("scrollbar-width: thin; font-size: 15px; line-height: 1.5").child(corpo).into_any_element()
            }
        };
        // o que o agente está esperando vem antes do que já foi feito
        let conversando = self.painel == Painel::Conversa || self.painel.ajuste();
        let pedido = match self.cartao_do_pedido(cx) {
            None if conversando => self.cartao_da_revisao(cx),
            p => p,
        };
        let pedido = pedido.map(|c| div().w_full().pr(px(LARGURA_BARRA)).child(div().w_full().max_w(px(COLUNA)).mx_auto().px(px(20.0)).pt_2().child(c)));
        let enviar = if estado.is_some() {
            botao().id("parar").child(t!("Parar")).on_click(cx.listener(|t, _, _, cx| t.parar(cx)))
        } else {
            botao().id("enviar").style("background-color: var(--destaque); color: var(--no-destaque); border-color: transparent").hover(move |s| s.bg(sobre)).child(t!("Enviar")).on_click(cx.listener(|t, _, _, cx| t.enviar(cx)))
        };

        html().styled()
            // aqui e não no textarea: um controle do BUI não recebe os próprios `keydown`
            .on_key_down_capture(cx.listener(|t, e: &KeyDownEvent, _, cx| {
                let k = &e.keystroke;
                if t.tecla_da_atualizacao(&k.key, cx) {
                    // era do aviso de versão nova
                } else if t.tecla_do_seletor(k, cx) {
                    // era da lista aberta no topo
                } else if t.tecla_do_menu(&k.key, cx) {
                    // era do menu da lista
                } else if t.tecla_da_barra(&k.key, cx) {
                    // era do menu do `/`
                } else if t.painel.ajuste() && k.key == "Escape" {
                    t.fechar_painel(cx);
                } else if t.painel == Painel::Conversa && matches!(k.key.as_str(), "Return" | "KP_Enter") && !k.modifiers.shift {
                    cx.prevent_default(); // sem isto a caixa ganharia uma linha
                    t.enviar(cx);
                } else if t.painel == Painel::Conversa && k.key.eq_ignore_ascii_case("v") && k.modifiers.control {
                    t.colar_imagem(cx);
                }
            })).size_full().child(
            body().m_0().size_full().relative().style(self.tema.variaveis()).style(format!("background-color: var(--fundo); color: var(--texto); font-family: {}", familia(&self.aparencia.fonte))).child(
                div().flex().size_full()
                    // na janela toda: o ponteiro sai da barra durante o arrasto
                    .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, w, cx| {
                        if t.arrasto.is_some() {
                            if e.pressed_button == Some(MouseButton::Left) {
                                t.arrastar(f32::from(e.position.y), w, cx);
                            } else {
                                t.arrasto = None; // soltou fora da janela
                                cx.notify();
                            }
                        }
                        t.levar(e, cx);
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|t, e: &MouseUpEvent, _, cx| {
                        t.largar(cx);
                        t.soltou_a_selecao(e.position, cx);
                        if t.arrasto.take().is_some() {
                            cx.notify();
                        }
                    }))
                    .child(lateral).child(
                    div().flex_1().min_w(px(0.0)).h_full().flex().flex_col()
                        .child(div().w_full().pr(px(LARGURA_BARRA)).style("border-bottom: 1px solid var(--borda)").child(cabecalho))
                        .child(div().flex_1().min_h(px(0.0)).child(area))
                        // cada um no seu lugar fixo: se entrassem e saíssem da lista, o BUI refaria a caixa de texto,
                        // e um clique dado nela nesse instante se perderia
                        .child(div().flex_shrink_0().children(pedido))
                        .child(div().flex_shrink_0().children((!pensamento.is_empty()).then(|| div().w_full().pr(px(LARGURA_BARRA)).child(div().id("pensamento").w_full().max_w(px(COLUNA)).mx_auto().px(px(20.0)).pt_1()
                            .style("font-size: 13px; line-height: 18px; color: var(--suave); font-style: italic; white-space: nowrap; overflow: hidden; text-overflow: ellipsis").child(pensamento)))))
                        .child(div().flex_shrink_0().children(self.faixa_da_voz(cx).map(|f| div().w_full().pr(px(LARGURA_BARRA)).child(div().w_full().max_w(px(COLUNA)).mx_auto().px(px(20.0)).pt_2().child(f)))))
                        .child(div().w_full().pr(px(LARGURA_BARRA)).child(div().w_full().max_w(px(COLUNA)).mx_auto().px(px(20.0)).pt_1().style("min-height: 20px; font-size: 13px; line-height: 18px; color: var(--suave)").child(situacao)))
                        .child(
                            // a barra de rolagem não conta na largura da conversa: desconta aqui para alinhar
                            div().w_full().pr(px(LARGURA_BARRA)).child(div().w_full().max_w(px(COLUNA)).mx_auto().px(px(20.0)).py_2().child(
                                div().id("compositor").style("border: 1px solid var(--botao-borda); border-radius: 14px; background-color: var(--campo); padding: 8px 10px")
                                    .children(self.faixa_da_imagem(cx))
                                    .children(self.fileira_de_anexos(cx))
                                    .child(div().relative()
                                    // o textarea do BUI não desenha `placeholder`
                                    .children(self.rascunho.is_empty().then(|| div().absolute().top(px(3.0)).left(px(3.0)).style(format!("pointer-events: none; z-index: 1; color: var(--suave); font-size: {}px; line-height: 1.5", self.aparencia.caixa)).child(if self.imagem_direta { t!("Descreva o que deseja gerar ou editar…") } else { t!("Escreva sua mensagem…  Digite / para agentes, skills e programas.") })))
                                    .child(
                                        textarea().id("rascunho").attr("styled", "false").w_full().h(px(self.aparencia.caixa as f32 * 4.5 + 6.0)) // 3 linhas
                                            .style("border-style: none; background-color: var(--campo); color: var(--texto); font-family: system-ui").value(self.rascunho.clone())
                                            .on_input(cx.listener(|t, e: &ChangeEvent, _, cx| {
                                                // a dica some na primeira letra e volta ao apagar tudo
                                                if t.rascunho.is_empty() != e.value.is_empty() {
                                                    cx.notify();
                                                }
                                                t.rascunho.clone_from(&e.value);
                                                t.olhar_barra(cx);
                                            })),
                                    ))
                                    .child(div().flex().items_center().gap_2().pt_1().child(acoes)
                                        // numa janela estreita o medidor encurta, e os botões não saem do lugar quando ele cresce
                                        .child(div().flex_1().min_w(px(0.0)).flex().justify_end().items_center().gap_2().children(medidor).child(enviar))),
                            )),
                        )
                        .child(div().w_full().pr(px(LARGURA_BARRA)).child(div().w_full().max_w(px(COLUNA)).mx_auto().px(px(20.0)).pb_2().style("font-size: 12px; color: var(--suave); text-align: center")
                            // o modo que age sem perguntar não pode ficar escondido nos ajustes
                            .children(yolo.then(|| span().id("modo-atual").style("color: var(--ambar); font-weight: 600").child("YOLO  ·  ")))
                            .child(t!("Enter envia  ·  Shift+Enter quebra a linha")))),
                ),
            ).children(janela).children(self.aviso_de_soltar()).children(self.etiqueta_do_arrasto()).children(self.menu_da_lista(cx)).children(self.lista_do_seletor(cx)).children(self.menu_da_barra(cx)).children(self.alto_falante_da_selecao(cx)).children(self.janela_da_atualizacao(cx)),
        )
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use super::arrastar::Arrasto;
    use crate::agente::Trabalhos;
    use crate::agente::testes::{chamada, servidor};
    use crate::models::ProviderKind;
    use rusqlite::params;
    use serde_json::{Value, json};

    fn foto(nome: &str, (w, h, px): (usize, usize, Vec<u32>)) {
        // CERNE_BUI_FOTOS=pasta guarda o que o teste desenhou (PPM)
        let Some(pasta) = std::env::var_os("CERNE_BUI_FOTOS") else { return };
        let mut d = format!("P6 {w} {h} 255\n").into_bytes();
        d.extend(px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
        std::fs::write(std::path::Path::new(&pasta).join(format!("{nome}.ppm")), d).unwrap();
    }

    const RESPOSTA: &str = "## Resultado\n\n**Pronto**: `a.rs` com _ênfase_ e [site](https://exemplo.com).\n\n- item um\n- item dois\n\n1. primeiro\n2. segundo\n\n```rust\nfn main() {\n    println!(\"olá\");\n}\n```\n\n| Campo | Valor |\n|---|---|\n| nome | ação |\n\n> citação";

    /// Um teste só: o BUI aceita uma `Application` por processo.
    #[test]
    fn abre_rola_solta_expande_e_grava() {
        let arq = std::env::temp_dir().join(format!("cerne-bui-tela-{}.db", std::process::id()));
        // CERNE_BUI_DB: usa uma cópia desse banco em vez de dados inventados
        let real = std::env::var_os("CERNE_BUI_DB");
        if let Some(db) = &real {
            std::fs::copy(db, &arq).unwrap();
        }
        let mut b = Banco::abrir(&arq).unwrap();
        // o teste nunca fala com os servidores do usuário
        b.conexao().execute_batch("DELETE FROM connection; DELETE FROM preferencia").unwrap();
        if real.is_none() {
            for (id, n) in [("a", 350), ("b", 5)] {
                b.conexao().execute("INSERT INTO session (id, title, provider, model, created_at, meta) VALUES (?1, 'Sessão ' || ?1, 'custom', 'modelo', '2026-12-24', '{\"fixed_context\":{\"enabled\":true,\"blocks\":true,\"tokens\":15000}}')", [id]).unwrap();
                for i in 0..n {
                    let (papel, texto) = match i % 3 {
                        0 => ("user", format!("Pergunta {i}: **função**, `coração`\nsegunda linha\n\n- item")),
                        1 => ("tool", "saída longa ".repeat(100)),
                        _ => ("assistant", format!("Resposta {i}\n\n{RESPOSTA}")),
                    };
                    b.conexao().execute("INSERT INTO message (session_id, seq, role, content) VALUES (?, ?, ?, ?)", params![id, i, papel, texto]).unwrap();
                }
            }
        }
        crate::aparencia::carregar_fontes();
        // CERNE_BUI_LARGURA: largura da janela do teste
        let largura: f32 = std::env::var("CERNE_BUI_LARGURA").map_or(1100.0, |l| l.parse().unwrap());
        let sessoes = b.sessoes().unwrap();
        let maior = (0..sessoes.len()).max_by_key(|&i| sessoes[i].mensagens).unwrap();
        let total = sessoes[maior].mensagens as usize;
        let projeto = std::env::temp_dir().join(format!("cerne-bui-tela-{}", std::process::id()));
        std::fs::create_dir_all(&projeto).unwrap();
        let fora = projeto.join("fora");
        let gravar = |nome: &str| chamada("write_file", json!({"path": nome, "content": "ação"}));
        let (url, _pedidos) = servidor(vec![
            vec![json!({"content": format!("Recebido.\n\n{RESPOSTA}")})],
            vec![json!({"content": "Vou gravar o arquivo."}), gravar("um.txt")],
            vec![chamada("ask", json!({"question": "Qual formato?", "options": ["Curto", "Longo"]}))],
            vec![json!({"content": format!("Feito.\n\n{}", "palavra ".repeat(4000))})],
            vec![gravar("dois.txt")],
            vec![json!({"content": "Uma resposta que não termina"}), Value::Null],
            vec![json!({"content": "## Objetivo\n\nGravar **arquivos** de teste."})],
            vec![gravar("tres.txt")],
            vec![json!({"content": "Gravei."})],
            vec![json!({"content": "feito"})],
            vec![chamada("update_session_memory", json!({"modo": "acrescentar", "conteudo": "- `tres.txt` guarda a **ação**"}))],
            vec![json!({"content": "Salvei."})],
            vec![json!({"content": "Uma tarefa que não termina"}), Value::Null],
            vec![json!({"content": "Vi a imagem e li os documentos."})],
        ]);
        b.guardar_conexao(&Conexao { id: "ollama".into(), tipo: ProviderKind::Ollama, nome: "Servidor de teste".into(), url, contexto: Some(20_000), visao: false }).unwrap();
        let amb = Arc::new(Ambiente { banco: arq.clone(), pasta: projeto.clone(), trabalhos: Trabalhos::default(), servidores: Default::default(), mcp: Default::default(), resumos: Default::default() });
        let fios = tokio::runtime::Runtime::new().unwrap();
        let handle = fios.handle().clone();
        let pasta = projeto.clone();
        let banco = Rc::new(b);
        let conferir = banco.clone();
        let id = sessoes[maior].id.clone();

        Application::headless().run(move |cx| {
            let tela = std::cell::OnceCell::new();
            let opcoes = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(0.0), px(0.0)), size: size(px(largura), px(720.0)) })),
                ..Default::default()
            };
            let win = cx.open_window(opcoes, |_, cx| tela.get_or_init(|| Tela::nova(banco, amb, handle, String::new(), cx)).clone()).unwrap();
            let tela = *tela.get().unwrap();
            let assentar = |cx: &mut App| {
                for _ in 0..12 {
                    cx.draw(win.id);
                    if !tela.read(cx).conferir {
                        return;
                    }
                }
                panic!("a janela não assentou");
            };
            tela.update(cx, |t, cx| t.abrir(maior, cx));
            assentar(cx);
            // abre no fim
            let area = cx.element_bounds(win.id, CONVERSA).unwrap();
            let base = area.origin.y + area.size.height;
            let ultima = cx.element_bounds(win.id, &id_mensagem(total - 1)).unwrap();
            assert!((ultima.origin.y + ultima.size.height - base).abs() < 1.5, "{ultima:?} {base}");
            // coluna centralizada, alinhada com a caixa de texto, e sem passar da área em janela estreita
            let util = area.size.width;
            assert!((ultima.size.width - util.min(COLUNA)).abs() < 1.0, "coluna de {}", ultima.size.width);
            let sobra = (ultima.origin.x - area.origin.x, area.origin.x + util - ultima.origin.x - ultima.size.width);
            assert!((sobra.0 - sobra.1).abs() < 1.5, "margens {sobra:?}");
            let caixa = cx.element_bounds(win.id, "compositor").unwrap();
            // a margem dos dois lados, que deixa os marcadores fora do texto
            assert!((caixa.origin.x - ultima.origin.x - 20.0).abs() < 1.5, "caixa em {}", caixa.origin.x);
            foto("fim", cx.draw(win.id));

            // digitar com acentos e gravar
            cx.simulate_click(win.id, caixa.origin.x + 50.0, caixa.origin.y + 20.0);
            for letra in ["ç", "ã", "é", "ô"] {
                cx.simulate_key(win.id, letra, "");
                cx.draw(win.id);
            }
            assert_eq!(tela.read(cx).rascunho, "çãéô");
            // trabalha até `pronto`, como o laço de eventos da janela
            let esperar = |cx: &mut App, o_que: &str, pronto: &dyn Fn(&Tela) -> bool| {
                let limite = std::time::Instant::now() + std::time::Duration::from_secs(20);
                loop {
                    cx.run_pending();
                    cx.draw(win.id);
                    let t = tela.read(cx);
                    if pronto(t) {
                        return;
                    }
                    assert!(std::time::Instant::now() < limite, "esperando {o_que}: {}", t.aviso);
                    std::thread::sleep(std::time::Duration::from_millis(3));
                }
            };
            let clicar = |cx: &mut App, id: &str| {
                // o que está fora da parte visível do painel só se clica depois de rolar
                if let (Some(p), Some(b)) = (cx.element_bounds(win.id, "painel"), cx.element_bounds(win.id, id))
                    && (b.origin.y < p.origin.y || b.origin.y + b.size.height > p.origin.y + p.size.height)
                {
                    win.update(cx, |_, w, cx| {
                        w.scroll_into_view(id, 0.5, None);
                        cx.notify();
                    });
                    cx.draw(win.id);
                    cx.draw(win.id);
                }
                let b = cx.element_bounds(win.id, id).unwrap_or_else(|| {
                    foto("falha", cx.draw(win.id));
                    panic!("{id} não está na tela: {:?}, {}", tela.read(cx).painel, tela.read(cx).aviso)
                });
                cx.simulate_click(win.id, b.origin.x + b.size.width / 2.0, b.origin.y + b.size.height / 2.0);
                cx.draw(win.id);
            };
            let enviar = |cx: &mut App| {
                let b = cx.element_bounds(win.id, "rascunho").unwrap();
                cx.simulate_click(win.id, b.origin.x + 50.0, b.origin.y + 20.0);
                cx.simulate_key(win.id, "\r", "Return");
                cx.draw(win.id);
            };
            cx.simulate_key_with(win.id, "\r", "Return", false, true);
            cx.draw(win.id);
            assert_eq!(tela.read(cx).rascunho, "çãéô\n"); // Shift+Enter
            cx.simulate_key(win.id, "", "BackSpace");
            cx.draw(win.id);
            // sem modelo que exista aqui, o Enter abre a escolha e o texto não se perde
            enviar(cx);
            assert!(tela.read(cx).seletor.is_some() && tela.read(cx).rascunho == "çãéô");
            // a sessão não tinha conexão: a lista começa pelo tipo
            if tela.read(cx).seletor.as_ref().unwrap().qual == seletor::Qual::Tipo {
                foto("seletor-tipo", cx.draw(win.id));
                clicar(cx, "tipo-topo2");
                esperar(cx, "a lista de modelos", &|t| t.form.lista.len() == 2);
            }
            for _ in 0..4 {
                cx.draw(win.id);
            }
            foto("seletor-modelo", cx.draw(win.id));
            // digitar filtra a lista, sem ir para a caixa de texto; apagar traz tudo de volta
            cx.simulate_key(win.id, "b", "b");
            cx.draw(win.id);
            assert!(tela.read(cx).seletor.as_ref().unwrap().filtro == "b" && cx.element_bounds(win.id, "modelo1").is_none());
            assert_eq!(tela.read(cx).rascunho, "çãéô");
            cx.simulate_key(win.id, "", "BackSpace");
            cx.draw(win.id);
            // Esc não muda a sessão
            cx.simulate_key(win.id, "", "Escape");
            cx.draw(win.id);
            assert!(tela.read(cx).seletor.is_none() && !tela.read(cx).tem_modelo());
            clicar(cx, "seletor-tipo");
            clicar(cx, "tipo-topo2");
            esperar(cx, "a lista de modelos", &|t| t.form.lista.len() == 2);
            for _ in 0..4 {
                cx.draw(win.id);
            }
            clicar(cx, "modelo1");
            assert!(tela.read(cx).seletor.is_none() && tela.read(cx).tem_modelo());
            assentar(cx);
            enviar(cx);
            assert_eq!(tela.read(cx).rascunho, "");
            esperar(cx, "a resposta", &|t| t.turnos.is_empty());
            assert_eq!(tela.read(cx).aviso, "");
            assentar(cx);
            assert_eq!(conferir.mensagens(&id, total..total + 1, 100).unwrap()[0].texto, "çãéô");
            assert!(tela.read(cx).mensagens.contains_key(&total));
            assert!(conferir.mensagens(&id, total + 1..total + 2, 100).unwrap()[0].texto.starts_with("Recebido."));
            let total = total + 1;
            foto("gravada", cx.draw(win.id));
            // o `/` abre o menu, as setas andam nele e o que se escolhe vai para a sessão ou para a mensagem
            {
                let peca = |tipo, nome: &str, descricao: &str| Peca { tipo, nome: nome.into(), descricao: descricao.into(), texto: format!("Instruções de {nome}."), ..Default::default() };
                for p in conferir.pecas().unwrap() {
                    conferir.excluir_peca(&p.id).unwrap();
                }
                for p in [peca(Tipo::Agente, "Organizador", "Arruma os arquivos de uma pasta"), peca(Tipo::Skill, "resumir", "Use quando o usuário pedir o resumo de um texto comprido, de uma página da web ou de um arquivo"), peca(Tipo::Skill, "clima", "Previsão do tempo de uma cidade"), peca(Tipo::Persona, "Professor de inglês", "Ensina profissionais de TI"), peca(Tipo::Programa, "validador-de-cpf", "Confere os dígitos de um CPF")] {
                    conferir.guardar_peca(&p).unwrap();
                }
                let tecla = |cx: &mut App, texto: &str, nome: &str| {
                    cx.simulate_key(win.id, texto, nome);
                    for _ in 0..8 {
                        cx.run_pending();
                        cx.draw(win.id);
                    }
                };
                let b = cx.element_bounds(win.id, "rascunho").unwrap();
                cx.simulate_click(win.id, b.origin.x + 50.0, b.origin.y + 20.0);
                tecla(cx, "/", "slash");
                assert!(cx.element_bounds(win.id, "barra4").is_some() && cx.element_bounds(win.id, "barra5").is_none());
                foto("barra", cx.draw(win.id));
                // pelo nome vem antes de pela descrição
                for l in ["r", "e", "s"] {
                    tecla(cx, l, l);
                }
                assert!(tela.read(cx).rascunho == "/res" && cx.element_bounds(win.id, "barra1").is_none());
                tecla(cx, "\r", "Return");
                assert_eq!(tela.read(cx).rascunho, "Use a skill \"resumir\". ");
                // o cursor continua no fim da caixa
                tecla(cx, "é", "é");
                assert_eq!(tela.read(cx).rascunho, "Use a skill \"resumir\". é");
                let limpar = |cx: &mut App| {
                    tela.update(cx, |t, cx| {
                        t.rascunho.clear();
                        cx.notify();
                    });
                    cx.draw(win.id);
                };
                limpar(cx);
                tecla(cx, "/", "slash");
                tecla(cx, "", "Up"); // dá a volta
                tecla(cx, "", "Up");
                assert_eq!(tela.read(cx).barra.as_ref().unwrap().marcada, 3);
                tecla(cx, "\r", "Return");
                assert!(tela.read(cx).rascunho.is_empty() && tela.read(cx).barra.is_none());
                let perfil = |cx: &mut App| tela.read(cx).sessoes[tela.read(cx).atual].config.persona_id.clone();
                assert!(perfil(cx).is_some() && cx.element_bounds(win.id, "perfil").is_some());
                foto("barra-perfil", cx.draw(win.id));
                // com o mouse o cursor também volta para a caixa
                tecla(cx, "/", "slash");
                clicar(cx, "barra4");
                for _ in 0..8 {
                    cx.run_pending();
                    cx.draw(win.id);
                }
                tecla(cx, "o", "o");
                assert_eq!(tela.read(cx).rascunho, "Use o programa \"validador-de-cpf\". o");
                limpar(cx);
                clicar(cx, "perfil-tirar");
                assert!(perfil(cx).is_none() && cx.element_bounds(win.id, "perfil").is_none());
                // um caminho não é um comando, e o Esc fecha sem apagar
                cx.simulate_click(win.id, b.origin.x + 50.0, b.origin.y + 20.0);
                tecla(cx, "/", "slash");
                tecla(cx, "", "Escape");
                assert!(tela.read(cx).barra.is_none() && tela.read(cx).rascunho == "/");
                tecla(cx, "k", "k");
                assert!(cx.element_bounds(win.id, "barra-menu").is_none());
                // abrir as configurações com o menu aberto não o deixa por cima delas
                tecla(cx, "", "BackSpace");
                assert!(cx.element_bounds(win.id, "barra-menu").is_some());
                clicar(cx, "configuracoes");
                assert!(cx.element_bounds(win.id, "barra-menu").is_none());
                clicar(cx, "fechar-ajustes");
                limpar(cx);
                tela.update(cx, |t, cx| t.olhar_barra(cx));

                // a aba: criar, conferir os nomes das ferramentas, editar, usar e excluir
                clicar(cx, "biblioteca");
                foto("biblioteca", cx.draw(win.id));
                clicar(cx, "peca-nova");
                clicar(cx, "peca-salvar");
                assert!(tela.read(cx).aviso.contains("falta o nome"));
                tela.update(cx, |t, cx| {
                    t.form.peca.nome = "Revisor".into();
                    t.form.peca.texto = "1. Leia o arquivo.\n2. Aponte os erros.".into();
                    t.form.peca.ferramentas = "read_file, voar".into();
                    cx.notify();
                });
                clicar(cx, "peca-salvar");
                assert!(tela.read(cx).aviso.contains("voar"), "{}", tela.read(cx).aviso);
                // fechar sem salvar não perde o texto
                clicar(cx, "fechar-ajustes");
                clicar(cx, "biblioteca");
                foto("biblioteca-ficha", cx.draw(win.id));
                tela.update(cx, |t, _| t.form.peca.ferramentas = "read_file, grep".into());
                clicar(cx, "peca-salvar");
                let revisor = conferir.pecas().unwrap().into_iter().find(|p| p.nome == "Revisor").unwrap();
                assert!(revisor.tipo == Tipo::Agente && revisor.ferramentas == "read_file, grep" && !tela.read(cx).form.peca_aberta);
                clicar(cx, "peca-usar1");
                assert_eq!(perfil(cx), Some(revisor.id.clone()));
                foto("biblioteca-em-uso", cx.draw(win.id));
                clicar(cx, "peca-excluir1");
                foto("biblioteca-excluir", cx.draw(win.id));
                clicar(cx, "peca-apagar");
                assert!(conferir.peca(&revisor.id).unwrap().is_none() && cx.element_bounds(win.id, "perfil").is_none());
                // um `.md` de fora abre para conferir
                clicar(cx, "peca-tipo-skill");
                let md = fora.join("SKILL.md");
                std::fs::create_dir_all(md.parent().unwrap()).unwrap();
                std::fs::write(&md, "---\ndescription: de fora\n---\npassos").unwrap();
                tela.update(cx, |t, cx| t.importar_peca(&md, cx));
                cx.draw(win.id);
                assert!(tela.read(cx).form.peca.nome == "fora" && conferir.pecas().unwrap().len() == 5);
                clicar(cx, "peca-cancelar");
                clicar(cx, "peca-tipo-programa");
                clicar(cx, "peca-editar0");
                foto("biblioteca-programa", cx.draw(win.id));
                clicar(cx, "peca-cancelar");
                clicar(cx, "fechar-ajustes");
                // cada janela carrega o que usa e solta ao fechar
                let kb = || std::fs::read_to_string("/proc/self/status").ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("VmRSS:")?.trim().split(' ').next()?.parse::<u64>().ok())).unwrap_or(0);
                let descansar = |cx: &mut App| {
                    for _ in 0..20 {
                        cx.run_pending();
                        cx.draw(win.id);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                };
                for volta in 0..2 {
                    descansar(cx);
                    let antes = kb();
                    clicar(cx, "biblioteca");
                    assert!(tela.read(cx).pecas.len() == 5);
                    clicar(cx, "peca-tipo-programa");
                    clicar(cx, "peca-editar0");
                    clicar(cx, "peca-cancelar");
                    clicar(cx, "fechar-ajustes");
                    clicar(cx, "configuracoes");
                    for id in ["abrir-compactacao", "abrir-busca", "abrir-gerador", "abrir-servidores", "abrir-aparencia"] {
                        clicar(cx, id);
                    }
                    let aberto = kb();
                    clicar(cx, "fechar-ajustes");
                    cx.draw(win.id);
                    let t = tela.read(cx);
                    assert!(t.pecas.is_empty() && t.memorias.is_empty() && t.prompt.texto.is_empty() && t.form.lista.is_empty() && !t.a_soltar);
                    let fechado = kb();
                    descansar(cx);
                    eprintln!("MEMORIA volta {volta}: antes {antes}, aberto {aberto}, fechado {fechado}, devolvido {} kB", kb());
                }
                // MCP: o cadastro, nas configurações, e a escolha da conversa, na engrenagem
                let de_shell = crate::agente::mcp::testes::de_shell(&pasta);
                clicar(cx, "configuracoes");
                clicar(cx, "abrir-mcp");
                clicar(cx, "mcp-conectores");
                foto("mcp-conectores", cx.draw(win.id));
                assert!(cx.element_bounds(win.id, "mcp-usar-playwright").is_some());
                clicar(cx, "mcp-usar-slack");
                foto("mcp-slack", cx.draw(win.id));
                clicar(cx, "mcp-salvar");
                assert!(tela.read(cx).aviso.contains("SLACK_BOT_TOKEN"), "{}", tela.read(cx).aviso);
                clicar(cx, "mcp-cancelar");
                clicar(cx, "mcp-novo");
                tela.update(cx, |t, cx| {
                    let f = &mut t.form.mcp.ficha;
                    (f.nome, f.comando, f.args) = ("conta".into(), "sh".into(), "-c 'exit 1'".into());
                    f.variaveis = format!("DIARIO={}", de_shell.env["DIARIO"]);
                    cx.notify();
                });
                clicar(cx, "mcp-testar");
                esperar(cx, "a falha do MCP", &|t| t.form.mcp.situacao.starts_with("Não conectou"));
                clicar(cx, "mcp-salvar");
                esperar(cx, "salvar o MCP", &|t| t.aviso.contains("salvo"));
                // o roteiro tem as duas aspas, que o campo não junta: vai direto para o banco
                let mut salvos = conferir.servidores_mcp().unwrap();
                assert!(salvos.len() == 1 && salvos[0].env == de_shell.env && salvos[0].segredos.is_empty());
                salvos[0].args = de_shell.args.clone();
                conferir.guardar_servidores_mcp(&salvos).unwrap();
                clicar(cx, "fechar-ajustes");
                clicar(cx, "configuracoes");
                clicar(cx, "abrir-mcp");
                clicar(cx, "mcp-testar0");
                esperar(cx, "o teste do MCP", &|t| t.form.mcp.situacao.contains("Conectou: 2 ferramentas"));
                clicar(cx, "mcp-conectores");
                clicar(cx, "mcp-usar-playwright");
                clicar(cx, "mcp-extensao");
                foto("mcp-navegador", cx.draw(win.id));
                clicar(cx, "mcp-salvar");
                assert!(conferir.servidores_mcp().unwrap()[1].playwright().extensao);
                clicar(cx, "mcp-testar0");
                esperar(cx, "o teste do MCP", &|t| t.form.mcp.situacao.contains("Conectou"));
                foto("mcp-lista", cx.draw(win.id));
                clicar(cx, "mcp-excluir1");
                clicar(cx, "mcp-apagar");
                assert_eq!(conferir.servidores_mcp().unwrap().len(), 1);
                clicar(cx, "fechar-ajustes");
                clicar(cx, "ajustes");
                clicar(cx, "abrir-mcp-da-sessao");
                clicar(cx, "mcp-da-sessao0");
                foto("mcp-da-sessao", cx.draw(win.id));
                let escolhidos = |cx: &App| conferir.sessao(&tela.read(cx).sessoes[tela.read(cx).atual].id).unwrap().config.enabled_mcp_servers;
                assert_eq!(escolhidos(cx), Some(vec!["conta".to_string()]));
                clicar(cx, "mcp-da-sessao0");
                assert_eq!(escolhidos(cx), Some(Vec::new()));
                clicar(cx, "mcp-gerir");
                clicar(cx, "mcp-excluir0");
                clicar(cx, "mcp-apagar");
                clicar(cx, "fechar-ajustes");
                crate::agente::mcp::Clientes::default().encerrar_todos();
                conferir.mudar_perfil(&tela.read(cx).sessoes[tela.read(cx).atual].id, None).unwrap();
                tela.update(cx, |t, cx| {
                    t.recarregar_sessoes();
                    cx.notify();
                });
                assentar(cx);
            }
            let t = tela.read(cx);
            assert!(t.no_fim, "gravou e não ficou no fim: {} de {}", t.rolagem, t.maximo);
            assert!(cx.element_bounds(win.id, "ir-para-o-fim").is_none(), "seta visível no fim");

            // subir até o começo: todas passam pela tela, poucas ficam na memória e nada pula
            let visiveis = |cx: &mut App| -> Vec<usize> {
                let carregadas: Vec<_> = tela.read(cx).mensagens.keys().copied().collect();
                carregadas.into_iter().filter(|&i| {
                    let b = cx.element_bounds(win.id, &id_mensagem(i)).unwrap();
                    b.size.height == 0.0 || b.origin.y < base && b.origin.y + b.size.height > area.origin.y
                }).collect()
            };
            let mut vistas: HashSet<usize> = visiveis(cx).into_iter().collect();
            let (mut pico, mut quadros, mut pior) = (0, 0, std::time::Duration::ZERO);
            let passo = 300.0;
            let mut miolo: Option<Vec<u32>> = None;
            while tela.read(cx).rolagem > 0.0 {
                quadros += 1;
                assert!(quadros < 40_000, "não chegou ao começo");
                let antes: Vec<_> = tela.read(cx).mensagens.keys().copied().collect();
                let pos: BTreeMap<_, _> = antes.iter().filter_map(|&i| Some((i, cx.element_bounds(win.id, &id_mensagem(i))?.origin.y))).collect();
                let rol = tela.read(cx).rolagem;
                cx.simulate_scroll_px(win.id, area.origin.x + 100.0, 300.0, passo);
                let t = std::time::Instant::now();
                assentar(cx);
                pior = pior.max(t.elapsed());
                let depois = tela.read(cx).mensagens.keys().copied().collect::<Vec<_>>();
                pico = pico.max(depois.len());
                let mut andou: Option<f32> = None;
                for i in depois {
                    let b = cx.element_bounds(win.id, &id_mensagem(i)).unwrap();
                    if let Some(y) = pos.get(&i) {
                        andou = Some(b.origin.y - y);
                    }
                }
                vistas.extend(visiveis(cx));
                // o miolo da seta é igual em qualquer posição: nenhum texto da conversa passa por cima dela
                if quadros <= 60 && let Some(b) = cx.element_bounds(win.id, "ir-para-o-fim") {
                    let (w, _, px) = cx.draw(win.id);
                    let (x, y) = (b.origin.x as usize + 8, b.origin.y as usize + 8);
                    let agora: Vec<u32> = (y..y + 20).flat_map(|l| px[l * w + x..l * w + x + 20].to_vec()).collect();
                    assert!(*miolo.get_or_insert_with(|| agora.clone()) == agora, "texto sobre a seta no quadro {quadros}");
                }
                let andou = andou.expect("nenhuma mensagem continuou na tela");
                if rol > passo + 1.0 && tela.read(cx).rolagem > 0.0 {
                    assert!((andou - passo).abs() < 1.5, "pulou: andou {andou} no quadro {quadros}");
                }
            }
            assert_eq!(vistas.len(), total + 1, "alguma mensagem nunca apareceu");
            println!("{} mensagens, {quadros} passos, no máximo {pico} carregadas, pior passo {pior:?}", total + 1);
            assert!(pico < 120, "{pico} mensagens carregadas");
            foto("comeco", cx.draw(win.id));

            // arrastar o marcador até o meio, e a seta volta para a última
            assert!(!tela.read(cx).no_fim);
            let barra = cx.element_bounds(win.id, BARRA).unwrap();
            let x = barra.origin.x + barra.size.width / 2.0;
            let meio = barra.origin.y + barra.size.height / 2.0;
            cx.simulate_drag(win.id, (x, barra.origin.y + 10.0), (x - 80.0, meio));
            assentar(cx);
            let t = tela.read(cx);
            let parte = t.rolagem / t.maximo;
            assert!(t.arrasto.is_none() && (0.35..0.65).contains(&parte), "parou em {parte}");
            assert!(t.mensagens.len() < 120 && !t.no_fim);
            foto("meio", cx.draw(win.id));
            let seta = cx.element_bounds(win.id, "ir-para-o-fim").unwrap();
            cx.simulate_click(win.id, seta.origin.x + 18.0, seta.origin.y + 18.0);
            assentar(cx);
            cx.draw(win.id);
            let ultima = cx.element_bounds(win.id, &id_mensagem(total)).unwrap();
            // medida agora: em janela estreita o medidor do ctx dá mais uma linha à caixa de texto
            let area = cx.element_bounds(win.id, CONVERSA).unwrap();
            assert!((ultima.origin.y + ultima.size.height - area.origin.y - area.size.height).abs() < 1.5, "a seta não foi até o fim");
            assert!(cx.element_bounds(win.id, "ir-para-o-fim").is_none());
            // clicar no topo da barra vai para o começo
            cx.simulate_click(win.id, x, barra.origin.y + 1.0);
            assentar(cx);
            assert!(tela.read(cx).rolagem < 1.0);

            // expandir e recolher uma mensagem cortada, sem sair do lugar
            let cortada = tela.read(cx).mensagens.iter().find(|(_, m)| m.faltam > 0).map(|(&i, _)| i);
            if let Some(i) = cortada {
                let topo = |cx: &mut App| cx.element_bounds(win.id, &id_mensagem(i)).unwrap();
                let antes = topo(cx);
                tela.update(cx, |t, cx| t.alternar(i, cx));
                assentar(cx);
                let depois = topo(cx);
                assert!(depois.size.height > antes.size.height && (depois.origin.y - antes.origin.y).abs() < 1.5);
                foto("expandida", cx.draw(win.id));
                tela.update(cx, |t, cx| t.alternar(i, cx));
                assentar(cx);
                assert!((topo(cx).size.height - antes.size.height).abs() < 1.0);
            }

            // os traços levam a uma mensagem do usuário, mesmo longe
            let marcas = tela.read(cx).marcas.clone();
            assert!(marcas.len() > 1 && marcas.last().unwrap().0 == total - 1);
            for alvo in [marcas[marcas.len() - 20.min(marcas.len())].0, marcas[marcas.len() - 5.min(marcas.len())].0] {
                clicar(cx, &format!("marca{alvo}"));
                assentar(cx);
                cx.draw(win.id);
                assentar(cx);
                let b = cx.element_bounds(win.id, &id_mensagem(alvo)).unwrap();
                let t = tela.read(cx);
                assert!((b.origin.y - area.origin.y).abs() < 1.5 || t.no_fim, "a marca levou a {b:?}");
            }
            foto("marcas", cx.draw(win.id));

            // sessão nova com pasta, no modo manual: permissão, pergunta, YOLO e parar
            clicar(cx, "nova-sessao");
            foto("nova", cx.draw(win.id));
            tela.update(cx, |t, cx| {
                t.form.pasta_nova = "/pasta/que/nao/existe".into();
                t.criar_sessao(cx);
                assert!(t.painel == Painel::NovaSessao && t.aviso.contains("Não achei"));
                t.form.pastas.clear();
                t.form.pasta_nova = format!("{}/", pasta.display());
                cx.notify();
            });
            cx.draw(win.id);
            // o seletor acrescenta sem repetir; o que volta depois de sair do painel é ignorado
            tela.update(cx, |t, cx| {
                let sessao = t.sessoes[t.atual].id.clone();
                let outra = std::env::temp_dir();
                t.escolheu(Alvo::Pastas, &sessao, vec![pasta.clone(), outra.clone()], cx);
                assert!(t.juntar_digitada(cx));
                assert_eq!(t.form.pastas.iter().map(|p| std::path::Path::new(&p.path)).collect::<Vec<_>>(), [pasta.as_path(), outra.as_path()]);
                t.escolheu(Alvo::Fila, &sessao, vec![outra], cx);
                assert_eq!(t.form.fila_caminho, "");
            });
            cx.draw(win.id);
            assert!(cx.element_bounds(win.id, "escolher-pastas").is_some());
            clicar(cx, "pasta-tirar1");
            clicar(cx, "criar");
            assentar(cx);
            let aba = |cx: &mut App, id: &str| {
                // as do app abrem pela lateral, as da sessão pela engrenagem
                if cx.element_bounds(win.id, id).is_none() {
                    if tela.read(cx).painel.ajuste() {
                        clicar(cx, "fechar-ajustes");
                    }
                    let da_sessao = ["abrir-fila", "abrir-memoria", "abrir-modo"].contains(&id);
                    clicar(cx, if da_sessao { "ajustes" } else { "configuracoes" });
                    assert!(tela.read(cx).painel == if da_sessao { Painel::Modo } else { Painel::Conexoes });
                    if da_sessao {
                        foto("ajustes-modo", cx.draw(win.id));
                    }
                }
                clicar(cx, id);
            };
            let mudar_modo = |cx: &mut App, id: &str| {
                aba(cx, "abrir-modo");
                clicar(cx, id);
            };
            let escrever = |cx: &mut App, texto: &str| {
                tela.update(cx, |t, _| t.rascunho = texto.into());
                enviar(cx);
            };
            escrever(cx, "Grave um arquivo");
            esperar(cx, "a permissão", &|t| t.turnos.values().any(|t| t.pedido.is_some()));
            foto("permissao", cx.draw(win.id));
            assert!(!pasta.join("um.txt").exists());
            clicar(cx, "permitir");
            esperar(cx, "a pergunta", &|t| t.turnos.values().any(|t| t.pedido.is_some()));
            foto("pergunta", cx.draw(win.id));
            assert_eq!(std::fs::read_to_string(pasta.join("um.txt")).unwrap(), "ação");
            clicar(cx, "opcao1");
            esperar(cx, "o fim", &|t| t.turnos.is_empty());
            // o passo guarda tempo e linhas, abre pelo título com o diff, e a última mensagem tem o custo do turno
            let id_nova = tela.read(cx).sessoes[tela.read(cx).atual].id.clone();
            let l = conferir.mensagens(&id_nova, 0..6, 1_000).unwrap();
            let gravou = l.iter().position(|l| l.nome.as_deref() == Some("write_file")).unwrap();
            assert!(l[gravou].medida.ms.is_some() && !l[gravou].medida.falhou && l[gravou].medida.mais == 1, "{:?}", l[gravou].medida);
            assert!(l[5].turno.is_some() && l[..5].iter().all(|l| l.turno.is_none()));
            assentar(cx);
            tela.update(cx, |t, cx| {
                t.no_fim = false;
                t.janela.carregadas = 0..t.janela.total();
                t.carregar();
                t.ancora = Some(Ancora::Mensagem(0, 0.0));
                t.conferir = true;
                cx.notify();
            });
            assentar(cx);
            foto("passo-fechado", cx.draw(win.id));
            let antes = cx.element_bounds(win.id, &id_mensagem(gravou)).unwrap().size.height;
            clicar(cx, &format!("passo{gravou}"));
            assentar(cx);
            assert!(cx.element_bounds(win.id, &id_mensagem(gravou)).unwrap().size.height > antes + 40.0, "o passo não abriu");
            foto("passo-aberto", cx.draw(win.id));
            clicar(cx, &format!("passo{gravou}"));
            assentar(cx);
            let t = tela.read(cx);
            assert_eq!((t.sessoes[t.atual].titulo.as_str(), t.sessoes[t.atual].mensagens, t.aviso.as_str()), ("Grave um arquivo", 6, ""));
            let nova = t.sessoes[t.atual].id.clone();
            assert_eq!(conferir.mensagens(&nova, 4..5, 100).unwrap()[0].texto, "Longo");

            assert!(cx.element_bounds(win.id, "modo-atual").is_none());
            mudar_modo(cx, "modo-yolo");
            foto("modo", cx.draw(win.id));
            // o Esc fecha os ajustes
            cx.simulate_key(win.id, "", "Escape");
            cx.draw(win.id);
            assert!(tela.read(cx).painel == Painel::Conversa && cx.element_bounds(win.id, "modo-atual").is_some());
            escrever(cx, "Mais um");
            esperar(cx, "a resposta parcial", &|t| t.parcial().is_some());
            foto("yolo", cx.draw(win.id));
            assert!(pasta.join("dois.txt").exists());
            clicar(cx, "parar");
            esperar(cx, "parar", &|t| t.turnos.is_empty());
            let n = conferir.sessao(&nova).unwrap().mensagens as usize;
            assert_eq!(conferir.mensagens(&nova, n - 1..n, 100).unwrap()[0].texto, "Uma resposta que não termina");

            // revisão: o que o YOLO gravou, aceito ou desfeito um a um
            let codigo = pasta.join("codigo.rs");
            let antes: String = (0..12).map(|i| format!("let valor_{i} = {i};\n")).collect();
            let depois = antes.replace("valor_5 = 5", "valor_5 = 50").replace("let valor_9 = 9;\n", "");
            std::fs::write(&codigo, &depois).unwrap();
            conferir.guardar_edicao(&nova, &codigo.display().to_string(), Some(antes.as_bytes()), depois.as_bytes(), (1, 2)).unwrap();
            tela.update(cx, |t, cx| {
                t.ler_edicoes();
                cx.notify();
            });
            let ids: Vec<i64> = tela.read(cx).revisao.edicoes.iter().map(|e| e.id).collect();
            assert_eq!(ids.len(), 2);
            foto("revisao-fechada", cx.draw(win.id));
            // o cartão entra e sai sem tirar o cursor de quem está escrevendo, nem perder um clique no meio
            let b = cx.element_bounds(win.id, "rascunho").unwrap();
            cx.simulate_click(win.id, b.origin.x + 50.0, b.origin.y + 20.0);
            for letra in ["a", "b", "c"] {
                let guardadas = tela.update(cx, |t, cx| {
                    cx.notify();
                    std::mem::take(&mut t.revisao.edicoes)
                });
                cx.simulate_key(win.id, letra, "");
                cx.draw(win.id);
                tela.update(cx, |t, cx| {
                    t.revisao.edicoes = guardadas;
                    cx.notify();
                });
                cx.draw(win.id);
            }
            assert_eq!(tela.read(cx).rascunho, "abc", "o cartão tirou o cursor da caixa");
            tela.update(cx, |t, _| t.rascunho.clear());
            cx.draw(win.id);
            // e o clique vale mesmo que o cartão apareça ou suma entre apertar e soltar
            for some in [true, false] {
                let b = cx.element_bounds(win.id, "ajustes").unwrap();
                let (x, y) = (b.origin.x + 10.0, b.origin.y + 10.0);
                let mut guardadas = tela.read(cx).revisao.edicoes.clone();
                if !some {
                    tela.update(cx, |t, _| t.revisao.edicoes.clear());
                    tela.update(cx, |_, cx| cx.notify());
                    cx.draw(win.id);
                }
                cx.simulate_press(win.id, x, y);
                tela.update(cx, |t, cx| {
                    std::mem::swap(&mut t.revisao.edicoes, &mut guardadas);
                    if some {
                        t.revisao.edicoes.clear();
                    }
                    cx.notify();
                });
                cx.draw(win.id);
                cx.simulate_release(win.id, x, y);
                cx.draw(win.id);
                assert!(tela.read(cx).painel.ajuste(), "o clique se perdeu quando o cartão {}", if some { "sumiu" } else { "apareceu" });
                clicar(cx, "fechar-ajustes");
                tela.update(cx, |t, cx| {
                    t.ler_edicoes();
                    cx.notify();
                });
                cx.draw(win.id);
            }
            clicar(cx, "revisar");
            assert_eq!(tela.read(cx).revisao.vendo.as_ref().unwrap().0, ids[0]);
            foto("revisao-aberta", cx.draw(win.id));
            clicar(cx, &format!("rejeitar{}", ids[0]));
            assert!(!pasta.join("dois.txt").exists() && tela.read(cx).revisao.vendo.as_ref().unwrap().0 == ids[1], "{}", tela.read(cx).aviso);
            // só na tela: o tema gravado é conferido adiante
            for (tema, nome) in [(Tema::Claro, "claro-revisao-diff"), (Tema::Escuro, "revisao-diff")] {
                tela.update(cx, |t, cx| {
                    t.tema = tema;
                    tema.aplicar();
                    cx.notify();
                });
                foto(nome, cx.draw(win.id));
            }
            cx.draw(win.id);
            clicar(cx, &format!("aceitar{}", ids[1]));
            assert_eq!(std::fs::read_to_string(&codigo).unwrap(), depois);
            assert!(tela.read(cx).revisao.edicoes.is_empty() && cx.element_bounds(win.id, "revisao").is_none());

            // pastas: trocar a permissão e a ordem, e cancelar não grava
            clicar(cx, "abrir-pastas");
            tela.update(cx, |t, _| t.form.pasta_nova = std::env::temp_dir().display().to_string());
            clicar(cx, "pasta-adicionar");
            clicar(cx, "pasta-modo1");
            clicar(cx, "pasta-subir1");
            tela.update(cx, |t, cx| {
                t.form.pastas.push(crate::models::FolderEntry { path: "/pasta/que/sumiu".into(), mode: Default::default() });
                cx.notify();
            });
            foto("pastas", cx.draw(win.id));
            clicar(cx, "pasta-tirar2");
            let gravadas = || conferir.sessao(&nova).unwrap().config.pastas().into_iter().map(|p| (std::path::PathBuf::from(p.path), p.mode == crate::models::FolderMode::ReadWrite)).collect::<Vec<_>>();
            assert_eq!(gravadas(), [(pasta.clone(), true)]);
            clicar(cx, "pastas-salvar");
            assert_eq!(gravadas(), [(std::env::temp_dir(), false), (pasta.clone(), true)]);
            clicar(cx, "abrir-pastas");
            clicar(cx, "pasta-tirar0");
            // com pastas na sessão aberta, a nova começa sem nenhuma
            assert!(!tela.read(cx).form.pastas.is_empty());
            clicar(cx, "pastas-cancelar");
            clicar(cx, "nova-sessao");
            assert!(tela.read(cx).painel == Painel::NovaSessao && tela.read(cx).form.pastas.is_empty(), "a sessão nova veio com pasta");
            foto("nova-vazia", cx.draw(win.id));
            clicar(cx, "cancelar");
            tela.update(cx, |t, cx| {
                let yolo = t.sessoes[t.atual].config.execution_mode == ExecutionMode::Yolo;
                assert!(yolo);
                t.sessoes[t.atual].config = Default::default(); // como um chat, só na tela
                cx.notify();
            });
            aba(cx, "abrir-modo");
            foto("modo-chat", cx.draw(win.id));
            clicar(cx, "fechar-ajustes");
            tela.update(cx, |t, _| t.recarregar_sessoes());
            assert_eq!(gravadas().len(), 2);
            clicar(cx, "abrir-pastas");
            clicar(cx, "pasta-tirar0");
            clicar(cx, "pastas-salvar");
            assert_eq!(gravadas(), [(pasta.clone(), true)]);

            // contexto: recusa um limite pequeno, grava o modo e compacta sem mexer no chat
            clicar(cx, "abrir-contexto");
            clicar(cx, "ctx-modo1");
            tela.update(cx, |t, cx| {
                t.form.ctx_tokens = "500".into();
                t.salvar_contexto(cx);
                assert!(t.painel == Painel::Contexto && t.aviso.contains("6000"));
                t.form.ctx_tokens = "10.000".into();
                cx.notify();
            });
            foto("contexto", cx.draw(win.id));
            clicar(cx, "ctx-salvar");
            let ctx = conferir.sessao(&nova).unwrap().config.fixed_context;
            assert!(ctx.enabled && ctx.blocks && !ctx.rolling && ctx.tokens == 10_000);
            clicar(cx, "abrir-contexto");
            clicar(cx, "ctx-compactar");
            esperar(cx, "compactar", &|t| t.turnos.is_empty());
            assert!(tela.read(cx).aviso.contains("6 mensagens"), "{}", tela.read(cx).aviso);
            assert!(conferir.resumo(&nova).unwrap().contains("Gravar"));
            assert_eq!(conferir.sessao(&nova).unwrap().mensagens as usize, n);
            clicar(cx, "abrir-contexto");
            foto("resumo", cx.draw(win.id));

            // o prompt da compactação começa com o padrão, guarda o que se escreve e volta
            use crate::agente::{prompt, prompt_padrao};
            clicar(cx, "ctx-prompt");
            assert!(tela.read(cx).painel == Painel::Compactacao && tela.read(cx).prompt.texto == prompt_padrao());
            foto("compactacao", cx.draw(win.id));
            tela.update(cx, |t, cx| {
                t.prompt.texto = "Resuma em tópicos.".into();
                cx.notify();
            });
            cx.draw(win.id);
            // fechar sem salvar não grava nem perde
            clicar(cx, "fechar-ajustes");
            assert_eq!(prompt(&conferir).unwrap(), prompt_padrao());
            aba(cx, "abrir-compactacao");
            clicar(cx, "prompt-salvar");
            assert_eq!(prompt(&conferir).unwrap(), "Resuma em tópicos.");
            foto("compactacao-minha", cx.draw(win.id));
            clicar(cx, "prompt-padrao");
            assert_eq!(prompt(&conferir).unwrap(), "Resuma em tópicos.");
            clicar(cx, "prompt-descartar");
            assert_eq!(tela.read(cx).prompt.texto, "Resuma em tópicos.");
            clicar(cx, "prompt-padrao");
            clicar(cx, "prompt-salvar");
            assert_eq!(prompt(&conferir).unwrap(), prompt_padrao());
            foto("compactacao-padrao", cx.draw(win.id));
            clicar(cx, "fechar-ajustes");

            // tema: muda na hora, fica gravado e outra janela já abre com ele
            assert_eq!(conferir.preferencia("tema").unwrap(), None);
            let escura = cx.draw(win.id);
            clicar(cx, "tema");
            assert_eq!(conferir.preferencia("tema").unwrap().as_deref(), Some("claro"));
            let clara = cx.draw(win.id);
            let canto = |f: &(usize, usize, Vec<u32>)| f.2[0] & 0xff_ff_ff;
            assert_eq!((canto(&escura), canto(&clara)), (0x18181b, 0xffffff));
            foto("claro-resumo", clara);

            // fila: recusa o que não dá para rodar, mostra o andamento e para no meio de um item
            let arquivo = pasta.join("tarefas.json");
            std::fs::write(&arquivo, json!({"tarefas": [
                {"id": 1, "descricao": "Antiga", "status": "pronto"},
                {"id": 2, "descricao": "Grave tres.txt com a palavra ação", "status": "fazer"},
                {"id": 3, "titulo": "Revisar", "descricao": "Uma descrição comprida. ".repeat(20), "status": "fazer"},
            ]}).to_string()).unwrap();
            aba(cx, "abrir-fila");
            clicar(cx, "fila-iniciar");
            assert!(tela.read(cx).aviso.contains("Informe o caminho"));
            tela.update(cx, |t, _| t.form.fila_caminho = "tarefas.json".into());
            clicar(cx, "fila-salvar");
            assert!(tela.read(cx).aviso.contains("caminho completo"));
            assert!(cx.element_bounds(win.id, "fila-escolher").is_some());
            tela.update(cx, |t, cx| t.escolheu(Alvo::Fila, "outra sessão", vec!["/x.json".into()], cx));
            assert_eq!(tela.read(cx).form.fila_caminho, "tarefas.json");
            tela.update(cx, |t, cx| t.escolheu(Alvo::Fila, &nova, vec![arquivo.clone()], cx));
            assert_eq!(tela.read(cx).form.fila_itens.len(), 3); // escolher já mostra as tarefas
            mudar_modo(cx, "modo-manual");
            clicar(cx, "abrir-fila");
            clicar(cx, "fila-iniciar");
            assert!(tela.read(cx).aviso.contains("YOLO") && tela.read(cx).turnos.is_empty());
            mudar_modo(cx, "modo-yolo");
            clicar(cx, "abrir-fila");
            let lugar = cx.element_bounds(win.id, "abrir-fila").unwrap().origin;
            clicar(cx, "fila-iniciar");
            assert!(tela.read(cx).painel == Painel::Conversa);
            aba(cx, "abrir-fila");
            assert!(tela.read(cx).painel == Painel::Fila, "o clique em Tarefas se perdeu");
            esperar(cx, "o segundo item", &|t| t.parcial().is_some_and(|_| t.turnos.values().any(|t| t.estado.starts_with("Fila 3/3, item 3"))));
            let t = tela.read(cx);
            assert_eq!(t.form.fila_itens.iter().map(|i| i.status.as_str()).collect::<Vec<_>>(), ["pronto", "testar", "fazer"]);
            assert!(t.form.memoria.contains("tres.txt") && pasta.join("tres.txt").exists());
            foto("fila", cx.draw(win.id));
            let depois = cx.element_bounds(win.id, "abrir-fila").unwrap().origin;
            assert!((depois.x - lugar.x).abs() < 1.0 && (depois.y - lugar.y).abs() < 1.0, "o botão andou: {lugar:?} {depois:?}");
            clicar(cx, "fila-parar");
            esperar(cx, "parar a fila", &|t| t.turnos.is_empty());
            clicar(cx, "fila-reiniciar");
            clicar(cx, "fila-salvar");
            let ctx = conferir.sessao(&nova).unwrap().config.fixed_context;
            assert!(ctx.clear_per_item && ctx.blocks && ctx.enabled && ctx.tokens == 10_000);
            clicar(cx, "fechar-ajustes");
            assentar(cx);
            foto("fila-chat", cx.draw(win.id));
            tela.update(cx, |t, cx| t.abrir(t.sessoes.iter().position(|s| s.id == id).unwrap(), cx));
            assentar(cx);
            foto("claro-conversa", cx.draw(win.id));
            aba(cx, "abrir-conexoes");
            foto("claro-modelo", cx.draw(win.id));
            // cada tipo mostra o que é dele; a conexão nova abre no lugar do modelo e cancelar volta
            esperar(cx, "a lista de modelos", &|t| t.form.lista.len() == 2);
            foto("modelo-lista", cx.draw(win.id));
            let antes = conferir.sessao(&id).unwrap().modelo;
            assert!(!antes.is_empty());
            clicar(cx, "tipo4");
            foto("modelo-nova", cx.draw(win.id));
            assert!(cx.element_bounds(win.id, "salvar-modelo").is_none());
            clicar(cx, "cancelar-conexao");
            assert!(cx.element_bounds(win.id, "salvar-modelo").is_some());
            tela.update(cx, |t, cx| {
                // porta em que ninguém atende
                t.conexoes.retain(|c| c.id != "llama_cpp");
                t.conexoes.push(Conexao { id: "llama_cpp".into(), tipo: crate::models::ProviderKind::LlamaCpp, nome: "llama.cpp".into(), url: "http://127.0.0.1:9/v1".into(), contexto: None, visao: false });
                cx.notify();
            });
            clicar(cx, "tipo1");
            esperar(cx, "o erro da conexão", &|t| t.modelo_com_erro());
            foto("modelo-erro", cx.draw(win.id));
            assert!(tela.read(cx).form.modelo.is_empty());
            clicar(cx, "tipo2");
            esperar(cx, "a lista de modelos", &|t| t.form.lista.len() == 2);
            // vários modelos na mesma conexão: um que o servidor não lista, e o contexto de um que ele lista
            let rolar = |cx: &mut App, quanto: f32| {
                let b = cx.element_bounds(win.id, "painel").unwrap();
                cx.simulate_scroll_px(win.id, b.origin.x + 5.0, b.origin.y + 100.0, quanto);
                cx.draw(win.id);
            };
            for (nome, contexto) in [("meu-modelo", ""), ("teste-b", "32000")] {
                tela.update(cx, |t, cx| t.preencher_modelo(nome, contexto, cx));
                cx.draw(win.id);
                rolar(cx, -3000.0);
                clicar(cx, "salvar-modelo");
            }
            foto("conexao-modelos", cx.draw(win.id));
            let salvos = |b: &Banco| b.modelos("ollama").unwrap().into_iter().map(|m| (m.id, m.contexto)).collect::<Vec<_>>();
            assert_eq!(salvos(&conferir), [("meu-modelo".to_string(), None), ("teste-b".to_string(), Some(32_000))]);
            assert_eq!(conferir.sessao(&id).unwrap().config.context_length, Some(32_000), "a sessão aberta usa o teste-b");
            clicar(cx, "modelo-editar2");
            assert_eq!(tela.read(cx).form.modelo, "meu-modelo");
            clicar(cx, "modelo-remover1"); // o contexto do teste-b
            assert_eq!(salvos(&conferir), [("meu-modelo".to_string(), None)]);
            // no topo, os três; com o servidor parado, os postos aqui e os já usados
            clicar(cx, "fechar-ajustes");
            clicar(cx, "seletor-modelo");
            esperar(cx, "a lista de modelos", &|t| t.form.lista.len() == 2);
            assert!(cx.element_bounds(win.id, "modelo2").is_some());
            tela.update(cx, |t, cx| t.parar_de_responder(cx));
            for _ in 0..4 {
                cx.draw(win.id);
            }
            foto("topo-parado", cx.draw(win.id));
            assert!(cx.element_bounds(win.id, "modelo1").is_some() && cx.element_bounds(win.id, "seletor-tentar").is_some());
            cx.simulate_key(win.id, "", "Escape");
            cx.draw(win.id);
            conferir.guardar_modelos("ollama", &[]).unwrap();
            aba(cx, "abrir-conexoes");
            tela.update(cx, |t, cx| {
                t.mostrar_conexao(Conexao { id: "q".into(), tipo: crate::models::ProviderKind::Custom, nome: "qwen4".into(), url: "http://127.0.0.1:9/v1".into(), contexto: None, visao: false }, false);
                cx.notify();
            });
            // cada conexão com os seus modelos
            conferir.guardar_modelos("g", &["sol", "terra"].map(|m| crate::provedor::Modelo { id: m.into(), contexto: None })).unwrap();
            tela.update(cx, |t, cx| {
                t.conexoes.push(Conexao { id: "g".into(), tipo: crate::models::ProviderKind::Custom, nome: "ChatGPT".into(), url: "https://api.openai.com/v1".into(), contexto: None, visao: false });
                cx.notify();
            });
            foto("modelo-minha", cx.draw(win.id));
            tela.update(cx, |t, cx| {
                t.conexoes.pop();
                cx.notify();
            });
            cx.draw(win.id);
            clicar(cx, "nova-conexao");
            tela.update(cx, |t, cx| t.preencher_conexao("ChatGPT", "sol, terra", cx));
            foto("conexao-nova-modelos", cx.draw(win.id));
            clicar(cx, "cancelar-conexao");
            clicar(cx, "trocar-chave");
            assert!(cx.element_bounds(win.id, "guardar-chave").is_some());
            clicar(cx, "cancelar-chave");
            // com a chave guardada, o painel e o campo de troca dizem isso
            assert!(cx.element_bounds(win.id, "chave-guardada").is_none());
            tela.update(cx, |t, cx| {
                let c = t.conexoes.remove(t.form.conexao);
                t.mostrar_conexao(c, true);
                cx.notify();
            });
            foto("chave-conexao", cx.draw(win.id));
            assert!(cx.element_bounds(win.id, "chave-guardada").is_some());
            clicar(cx, "trocar-chave");
            foto("chave-conexao-trocar", cx.draw(win.id));
            assert!(cx.element_bounds(win.id, "chave-guardada").is_some());
            clicar(cx, "cancelar-chave");
            let b = cx.element_bounds(win.id, "painel").unwrap();
            cx.simulate_scroll_px(win.id, b.origin.x + 5.0, b.origin.y + 100.0, -3000.0);
            cx.draw(win.id);
            foto("modelo-minha-fim", cx.draw(win.id));
            // no topo, uma conexão do usuário ganha o seletor dela
            clicar(cx, "fechar-ajustes");
            for (qual, nome) in [(seletor::Qual::Conexao, "topo-conexao"), (seletor::Qual::Modelo, "topo-modelo")] {
                tela.update(cx, |t, cx| {
                    t.ir_ao_seletor(qual);
                    cx.notify();
                });
                for _ in 0..4 {
                    cx.draw(win.id);
                }
                foto(nome, cx.draw(win.id));
            }
            assert!(cx.element_bounds(win.id, "seletor-conexao").is_some());
            cx.simulate_key(win.id, "", "Escape");
            cx.draw(win.id);
            assert!(cx.element_bounds(win.id, "seletor-conexao").is_none(), "o topo não voltou ao que a sessão usa");
            tela.update(cx, |t, _| drop(t.conexoes.remove(0)));
            aba(cx, "abrir-conexoes");
            tela.update(cx, |t, cx| {
                t.mostrar_conexao(Conexao { id: "q".into(), tipo: crate::models::ProviderKind::Custom, nome: "qwen4".into(), url: "http://127.0.0.1:9/v1".into(), contexto: None, visao: false }, false);
                cx.notify();
            });
            cx.draw(win.id);
            // editar e excluir, sem deixar a tela perguntar ao cofre do sistema: a do teste tem outro id
            let minha = Conexao { id: "q".into(), tipo: crate::models::ProviderKind::Custom, nome: "qwen4".into(), url: "http://127.0.0.1:9/v1".into(), contexto: None, visao: true };
            conferir.guardar_conexao(&minha).unwrap();
            conferir.guardar_que_ve(&minha, "m").unwrap();
            cx.simulate_scroll_px(win.id, b.origin.x + 5.0, b.origin.y + 100.0, 3000.0);
            cx.draw(win.id);
            clicar(cx, "editar-conexao");
            foto("conexao-editar", cx.draw(win.id));
            assert!(cx.element_bounds(win.id, "salvar-modelo").is_none() && cx.element_bounds(win.id, "salvar-conexao").is_some());
            clicar(cx, "cancelar-conexao");
            clicar(cx, "excluir-conexao");
            foto("conexao-excluir", cx.draw(win.id));
            clicar(cx, "cancelar-conexao");
            assert!(conferir.conexoes().unwrap().iter().any(|c| c.id == "q"));
            clicar(cx, "excluir-conexao");
            clicar(cx, "conexao-apagar");
            assert!(!conferir.conexoes().unwrap().iter().any(|c| c.id == "q") && !tela.read(cx).conexoes.iter().any(|c| c.id == "q"));
            assert!(conferir.preferencia("visao:q:m").unwrap().is_none());
            assert_eq!(conferir.sessao(&id).unwrap().modelo, antes);
            clicar(cx, "fechar-ajustes");
            assert!(tela.read(cx).painel == Painel::Conversa);
            clicar(cx, "abrir-pastas");
            foto("claro-pastas", cx.draw(win.id));

            // anexos: o ilegível impede o envio, a imagem espera saber se o modelo a aceita
            tela.update(cx, |t, cx| t.abrir(t.sessoes.iter().position(|s| s.id == nova).unwrap(), cx));
            assentar(cx);
            for (nome, dados) in [("relatório final.docx", crate::anexos::testes::docx("Vendas de março")), ("foto.dat", crate::anexos::testes::imagem_png()), ("ruim.bin", vec![0, 1, 2, 3])] {
                std::fs::write(pasta.join(nome), dados).unwrap();
            }
            std::fs::write(pasta.join("longo.txt"), "uma linha\n".repeat(3_000)).unwrap();
            assert!(cx.element_bounds(win.id, "anexar").is_some());
            let caminhos = ["relatório final.docx", "foto.dat", "ruim.bin", "longo.txt"].map(|n| pasta.join(n)).to_vec();
            tela.update(cx, |t, cx| t.escolheu(Alvo::Anexos, &nova, caminhos, cx));
            esperar(cx, "ler os anexos", &|t| t.anexos.iter().all(Anexo::terminou) && t.visao.values().all(Option::is_some));
            assert_eq!(conferir.preferencia("pasta_dos_anexos").unwrap().unwrap(), pasta.display().to_string());
            foto("claro-anexos", cx.draw(win.id));
            let antes = conferir.sessao(&nova).unwrap().mensagens as usize;
            escrever(cx, "Resuma tudo");
            assert!(tela.read(cx).aviso.contains("Tire o anexo") && tela.read(cx).rascunho == "Resuma tudo");
            clicar(cx, "tirar-anexo3");
            assert_eq!(tela.read(cx).anexos.len(), 3);
            // um modelo sem visão recusa a imagem
            let chave = ("ollama".to_string(), "teste-b".to_string());
            conferir.conexao_ref().execute("DELETE FROM preferencia WHERE chave LIKE 'visao:%'", []).unwrap();
            tela.update(cx, |t, cx| {
                t.visao.insert(chave.clone(), Some(false));
                cx.notify();
            });
            foto("claro-sem-visao", cx.draw(win.id));
            enviar(cx);
            assert!(tela.read(cx).aviso.contains("não aceita imagens") && tela.read(cx).turnos.is_empty());
            // sem saber ainda: confere e envia sozinho
            tela.update(cx, |t, _| assert_eq!(t.visao.remove(&chave), Some(Some(false))));
            enviar(cx);
            esperar(cx, "enviar depois de conferir", &|t| t.anexos.is_empty() && t.turnos.is_empty());
            assentar(cx);
            assert_eq!(tela.read(cx).aviso, "");
            let m = &conferir.mensagens(&nova, antes..antes + 1, 1_000).unwrap()[0];
            assert_eq!(m.texto, "Resuma tudo\n\nAnexos: relatório final.docx  ·  longo.txt");
            assert_eq!(m.imagens.len(), 2); // a foto e a figura do documento
            let ida = conferir.para_o_modelo(&nova, None).unwrap().into_iter().find(|(i, _)| *i == antes as i64).unwrap().1.content;
            assert!(ida.starts_with("### Anexo: relatório final.docx\n\nVendas de março") && ida.contains("longo.txt.md") && ida.ends_with("Resuma tudo"), "{ida}");
            assert!(tela.read(cx).mensagens[&antes].imagens.len() == 2);
            foto("claro-enviados", cx.draw(win.id));

            // memórias: várias linhas, sem apagar o que o modelo gravou no meio nem perder o que não foi salvo
            let na_sessao = memoria::Qual::Sessao(nova.clone());
            let digitar = |cx: &mut App, texto: &str| {
                let b = cx.element_bounds(win.id, "memoria-campo").unwrap();
                cx.simulate_click(win.id, b.origin.x + 60.0, b.origin.y + b.size.height - 20.0);
                cx.simulate_key_with(win.id, "", "End", true, false);
                for l in texto.chars() {
                    if l == '\n' { cx.simulate_key(win.id, "\r", "Return") } else { cx.simulate_key(win.id, &l.to_string(), "") }
                    cx.draw(win.id);
                }
            };
            aba(cx, "abrir-memoria");
            let antes = conferir.memoria(&nova).unwrap();
            assert!(antes.contains("tres.txt") && tela.read(cx).memorias[&na_sessao].texto == antes);
            digitar(cx, "\n\n## Ação\n- é");
            assert_eq!(tela.read(cx).memorias[&na_sessao].texto, format!("{antes}\n\n## Ação\n- é"));
            assert!(tela.read(cx).turnos.is_empty(), "o Enter enviou a mensagem");
            foto("claro-memoria", cx.draw(win.id));
            conferir.guardar_memoria(&nova, "do modelo").unwrap();
            clicar(cx, "memoria-salvar");
            assert!(tela.read(cx).aviso.contains("Não salvei") && conferir.memoria(&nova).unwrap() == "do modelo");
            foto("claro-memoria-conflito", cx.draw(win.id));
            clicar(cx, "fechar-ajustes");
            aba(cx, "abrir-fila");
            clicar(cx, "abrir-memoria");
            clicar(cx, "memoria-salvar");
            assert_eq!(conferir.memoria(&nova).unwrap(), format!("{antes}\n\n## Ação\n- é"));
            assert!(tela.read(cx).aviso.contains("salva"));
            assert!(cx.element_bounds(win.id, "memoria-descartar").is_none());
            clicar(cx, "memoria-geral");
            foto("claro-memoria-vazia", cx.draw(win.id));
            digitar(cx, "um\ndois");
            clicar(cx, "memoria-salvar");
            assert_eq!(std::fs::read_to_string(pasta.join("MEMORY.md")).unwrap(), "um\ndois");
            digitar(cx, "x");
            clicar(cx, "memoria-descartar");
            assert_eq!(tela.read(cx).memorias[&memoria::Qual::Geral].texto, "um\ndois");
            // o que o modelo grava aparece sozinho; linhas compridas quebram e o campo rola
            std::fs::write(pasta.join("MEMORY.md"), "- uma linha comprida que precisa quebrar dentro do campo de texto. ".repeat(4).trim_end().to_string() + &"\n- outra".repeat(1_000)).unwrap();
            tela.update(cx, |t, cx| {
                t.ler_memorias();
                cx.notify();
            });
            tela.update(cx, |t, cx| t.mudar_tema(cx)); // o botão está atrás dos ajustes
            cx.draw(win.id);
            assert_eq!(conferir.preferencia("tema").unwrap().as_deref(), Some("escuro"));
            foto("escuro-memoria", cx.draw(win.id));

            // aparência: muda na hora e fica gravada, dentro dos limites
            aba(cx, "abrir-aparencia");
            foto("escuro-aparencia", cx.draw(win.id));
            for _ in 0..6 {
                clicar(cx, "conversa-mais");
            }
            clicar(cx, "caixa-menos");
            clicar(cx, "zoom-mais");
            assert!(tela.read(cx).aviso.contains("próxima vez"));
            clicar(cx, "fonte-literata");
            let a = conferir.aparencia().unwrap();
            assert_eq!((a.fonte.as_str(), a.conversa, a.caixa, a.zoom), ("literata", 20, 15, 105));
            clicar(cx, "fechar-ajustes");
            assentar(cx);
            tela.update(cx, |t, cx| {
                t.rascunho = "Uma ação\nduas linhas".into();
                cx.notify();
            });
            foto("escuro-literata", cx.draw(win.id));
            tela.update(cx, |t, _| t.rascunho.clear());
            aba(cx, "abrir-aparencia");
            clicar(cx, "aparencia-padrao");
            assert_eq!(conferir.aparencia().unwrap(), Aparencia::default());

            // o idioma: muda na hora, fica gravado, e todas as abas se desenham nele
            for (l, titulo) in [("en", "Settings"), ("es", "Configuración"), ("zh", "设置"), ("pt-BR", "Configurações")] {
                aba(cx, "abrir-aparencia");
                clicar(cx, &format!("lingua-{l}"));
                assert_eq!(conferir.preferencia("idioma").unwrap().as_deref(), Some(l));
                assert!(t!("Configurações") == titulo && crate::idioma_da_tela(&conferir).unwrap() == crate::lingua::atual());
                if l != "pt-BR" {
                    for id in ["abrir-aparencia", "abrir-voz", "abrir-conexoes", "abrir-mcp", "abrir-compactacao", "abrir-busca", "abrir-gerador", "abrir-servidores", "abrir-atualizacoes", "abrir-modo", "abrir-fila", "abrir-memoria"] {
                        aba(cx, id);
                        foto(&format!("lingua-{l}-{}", &id[6..]), cx.draw(win.id));
                    }
                }
                clicar(cx, "fechar-ajustes");
                foto(&format!("lingua-{l}"), cx.draw(win.id));
            }

            // gerador de imagem: o envio direto só aparece depois de configurar um
            aba(cx, "abrir-gerador");
            assert!(cx.element_bounds(win.id, "imagem").is_none());
            foto("escuro-gerador", cx.draw(win.id));
            tela.update(cx, |t, cx| {
                t.mudar_tema(cx);
                assert!(!t.salvar_gerador(true, cx));
            });
            assert!(tela.read(cx).aviso.contains("endereço do gerador"));
            cx.draw(win.id);
            // pesquisa: valida, testa com um servidor de mentira e grava a escolha
            aba(cx, "abrir-busca");
            foto("claro-busca", cx.draw(win.id));
            clicar(cx, "busca-exa");
            esperar(cx, "o cofre", &|t| t.painel == Painel::Busca);
            clicar(cx, "busca-testar");
            esperar(cx, "a recusa", &|t| !t.form.busca.ocupado);
            assert!(tela.read(cx).form.busca.situacao.contains("precisa de uma chave"), "{}", tela.read(cx).form.busca.situacao);
            foto("claro-busca-exa", cx.draw(win.id));
            assert!(cx.element_bounds(win.id, "busca-chave-guardada").is_none());
            tela.update(cx, |t, cx| {
                t.form.busca.guardada = Some(true);
                cx.notify();
            });
            foto("claro-busca-guardada", cx.draw(win.id));
            assert!(cx.element_bounds(win.id, "busca-chave-guardada").is_some() && tela.read(cx).form.busca.chave.is_empty());
            clicar(cx, "busca-searxng");
            tela.update(cx, |t, cx| {
                t.form.busca.b.searxng_url = "sem endereço".into();
                t.salvar_busca(cx);
                assert!(t.aviso.contains("SearXNG"));
            });
            let achado = json!({"title": "a", "url": "https://a.b", "content": "c"});
            let (busca, fio_da_busca) = crate::provedor::imagem::testes::api(vec![(200, json!({"results": vec![achado; 9]}))]);
            tela.update(cx, |t, _| t.form.busca.b.searxng_url = busca.clone());
            clicar(cx, "busca-testar");
            esperar(cx, "a pesquisa", &|t| !t.form.busca.ocupado);
            assert!(tela.read(cx).form.busca.situacao.contains("9 resultados"), "{}", tela.read(cx).form.busca.situacao);
            fio_da_busca.join().unwrap();
            clicar(cx, "busca-salvar");
            assert_eq!(conferir.busca().unwrap().searxng_url, busca);
            foto("claro-busca-searxng", cx.draw(win.id));
            aba(cx, "abrir-gerador");
            clicar(cx, "gerador-openai");
            foto("claro-gerador-openai", cx.draw(win.id));
            esperar(cx, "a chave do gerador", &|t| t.form.gerador.guardada == Some(false));
            tela.update(cx, |t, cx| {
                t.form.gerador.guardada = Some(true);
                cx.notify();
            });
            foto("claro-gerador-guardada", cx.draw(win.id));
            assert!(cx.element_bounds(win.id, "gerador-chave-guardada").is_some());
            // numa janela estreita o botão só aparece rolando
            tela.update(cx, |t, cx| assert!(!t.salvar_gerador(true, cx)));
            assert!(tela.read(cx).aviso.contains("modelo de imagem") && conferir.gerador().unwrap() == Gerador::default(), "{} {:?}", tela.read(cx).aviso, tela.read(cx).form.gerador.g);
            let foto_nova = || json!({"data": [{"b64_json": crate::provedor::imagem::testes::png()}]});
            let (base, fio) = crate::provedor::imagem::testes::api(vec![(200, foto_nova()), (200, foto_nova())]);
            clicar(cx, "gerador-");
            // `servidor`: como se o app o tivesse ligado, para não consultar o cofre do sistema
            tela.update(cx, |t, _| t.form.gerador.g = Gerador { base_url: base, servidor: "teste".into(), ..Default::default() });
            clicar(cx, "gerador-testar");
            esperar(cx, "a imagem de teste", &|t| t.form.gerador.teste.is_some());
            foto("claro-gerador", cx.draw(win.id));
            aba(cx, "abrir-servidores");
            tela.update(cx, |t, cx| {
                t.escolheu(Alvo::Servidor, &nova, vec![pasta.clone()], cx);
                t.form.gerador.nome = "Z-Image".into();
                t.adicionar_servidor(cx);
            });
            assert_eq!(conferir.servidores_de_imagem().unwrap()[0].working_dir, pasta.display().to_string());
            foto("claro-servidores", cx.draw(win.id));
            // trocar de aba não perde o que foi digitado
            tela.update(cx, |t, _| t.form.gerador.nome = "Outro".into());
            aba(cx, "abrir-gerador");
            aba(cx, "abrir-servidores");
            assert_eq!(tela.read(cx).form.gerador.nome, "Outro");
            aba(cx, "abrir-gerador");
            clicar(cx, "imagem");
            assert!(tela.read(cx).imagem_direta && tela.read(cx).painel == Painel::Conversa);
            // arrastados do explorador; a pasta não entra
            tela.update(cx, |t, cx| t.arrastou(Arrasto::Entrou, cx));
            foto("claro-soltar", cx.draw(win.id));
            let uri = |c: &std::path::Path| reqwest::Url::from_file_path(c).unwrap().to_string();
            let lista = [uri(&pasta), uri(&pasta.join("longo.txt")), uri(&pasta.join("foto.dat"))].join("\r\n");
            tela.update(cx, |t, cx| t.arrastou(Arrasto::Soltou(lista), cx));
            assert!(!tela.read(cx).soltar_aqui && tela.read(cx).anexos.len() == 2 && tela.read(cx).aviso.contains("Pasta não vira anexo"));
            tela.update(cx, |t, _| t.aviso.clear());
            esperar(cx, "ler os anexos", &|t| t.anexos.iter().all(Anexo::terminou));
            assentar(cx);
            foto("claro-imagem-direta", cx.draw(win.id));
            escrever(cx, "Deixe a foto **vermelha**");
            assert!(tela.read(cx).aviso.contains("só recebe imagens") && tela.read(cx).turnos.is_empty());
            let texto = tela.read(cx).anexos[0].id();
            clicar(cx, &format!("tirar-anexo{texto}"));
            let antes = conferir.sessao(&nova).unwrap().mensagens as usize;
            enviar(cx);
            esperar(cx, "a imagem gerada", &|t| t.turnos.is_empty());
            assentar(cx);
            let l = conferir.mensagens(&nova, antes..antes + 2, 1_000).unwrap();
            assert!(l[0].papel == "midia-pedido" && l[0].imagens.len() == 1 && l[1].imagens.len() == 1, "{}", l[1].texto);
            assert!(tela.read(cx).anexos.is_empty() && tela.read(cx).rascunho.is_empty() && tela.read(cx).imagem_direta);
            assert!(fio.join().unwrap()[1].starts_with("POST /v1/images/edits "));
            foto("claro-imagem-gerada", cx.draw(win.id));
            clicar(cx, "imagem-sair");
            assert!(!tela.read(cx).imagem_direta);
            tela.update(cx, |t, cx| t.alternar_imagem(cx));
            // trocar de sessão volta ao texto
            tela.update(cx, |t, cx| t.abrir(t.sessoes.iter().position(|s| s.id == id).unwrap(), cx));
            assentar(cx);
            assert!(!tela.read(cx).imagem_direta);

            // pastas da lista: criar pelo título, com o Enter indo para o nome e não para a conversa
            let nomear = |cx: &mut App, nome: &str| {
                // o cursor entra no campo sozinho
                for _ in 0..3 {
                    cx.draw(win.id);
                    cx.run_pending();
                }
                for l in nome.chars() {
                    cx.simulate_key(win.id, &l.to_string(), "");
                    cx.draw(win.id);
                }
                cx.simulate_key(win.id, "\r", "Return");
                cx.run_pending();
                cx.draw(win.id);
                assert!(tela.read(cx).menu.is_none() && tela.read(cx).turnos.is_empty(), "{nome}: {:?} {}", tela.read(cx).menu, tela.read(cx).aviso);
            };
            let grupo = |cx: &App, nome: &str| tela.read(cx).grupos.iter().position(|g| g.nome == nome).unwrap_or_else(|| panic!("sem a pasta {nome}"));
            let linha = |cx: &App, id: &str| tela.read(cx).sessoes.iter().position(|s| s.id == id).unwrap();
            let onde = |id: &str| {
                let g = conferir.sessao(id).unwrap().grupo?;
                conferir.grupos().unwrap().into_iter().find(|x| x.id == g).map(|g| g.nome)
            };
            // a cópia de um banco real pode já ter pastas
            conferir.conexao_ref().execute("DELETE FROM grupo", []).unwrap();
            tela.update(cx, |t, cx| {
                t.recarregar_sessoes();
                cx.notify();
            });
            cx.draw(win.id);
            clicar(cx, "nova-pasta");
            foto("pastas-nova", cx.draw(win.id));
            nomear(cx, "Ação");
            clicar(cx, "nova-pasta");
            cx.simulate_key(win.id, "", "Escape");
            cx.draw(win.id);
            assert!(tela.read(cx).menu.is_none() && tela.read(cx).grupos.len() == 1);
            // uma pasta nova já com a sessão dentro, e uma subpasta
            let i = linha(cx, &nova);
            clicar(cx, &format!("sessao-mais{i}"));
            foto("sessao-opcoes", cx.draw(win.id));
            clicar(cx, "sessao-mover");
            clicar(cx, "mover-nova");
            nomear(cx, "Testes");
            assert_eq!(onde(&nova).as_deref(), Some("Testes"));
            let i = grupo(cx, "Ação");
            clicar(cx, &format!("grupo-mais{i}"));
            foto("pastas-opcoes", cx.draw(win.id));
            clicar(cx, "grupo-sub");
            nomear(cx, "Dentro");
            let i = grupo(cx, "Dentro");
            clicar(cx, &format!("grupo-mais{i}"));
            assert!(cx.element_bounds(win.id, "grupo-sub").is_none(), "subpasta de subpasta");
            // clicar fora fecha, sem abrir o que está embaixo
            cx.simulate_click(win.id, largura - 60.0, 300.0);
            cx.draw(win.id);
            assert!(tela.read(cx).menu.is_none());
            let i = linha(cx, &nova);
            clicar(cx, &format!("sessao-mais{i}"));
            clicar(cx, "sessao-mover");
            foto("pastas-mover", cx.draw(win.id));
            let i = grupo(cx, "Dentro");
            clicar(cx, &format!("mover{i}"));
            assert_eq!(onde(&nova).as_deref(), Some("Dentro"));

            // arrastar: a etiqueta acompanha, soltar move e não abre a sessão
            let meio = |cx: &mut App, id: &str| {
                let b = cx.element_bounds(win.id, id).unwrap_or_else(|| panic!("{id} não está na tela"));
                (b.origin.x + 60.0, b.origin.y + b.size.height / 2.0)
            };
            let aberta = tela.read(cx).sessoes[tela.read(cx).atual].id.clone();
            let i = linha(cx, &nova);
            let (de, i) = (meio(cx, &format!("sessao{i}")), grupo(cx, "Testes"));
            let para = meio(cx, &format!("grupo{i}"));
            cx.simulate_mouse_move(win.id, de.0, de.1);
            cx.simulate_press(win.id, de.0, de.1);
            cx.simulate_mouse_move(win.id, de.0 + 2.0, de.1 + 2.0);
            cx.draw(win.id);
            assert!(cx.element_bounds(win.id, "arrasto-sessao").is_none(), "um tremor do ponteiro virou arrasto");
            cx.simulate_mouse_move(win.id, para.0, para.1);
            cx.draw(win.id);
            foto("pastas-arrasto", cx.draw(win.id));
            assert!(cx.element_bounds(win.id, "arrasto-sessao").is_some());
            cx.simulate_release(win.id, para.0, para.1);
            cx.draw(win.id);
            assert_eq!(onde(&nova).as_deref(), Some("Testes"));
            assert!(tela.read(cx).levando.is_none() && tela.read(cx).sessoes[tela.read(cx).atual].id == aberta);
            // sobre "Vazia" e no vão depois dela, é a pasta que está ali
            for abaixo in [0.5, 1.0] {
                conferir.mover_sessao(&nova, None).unwrap();
                tela.update(cx, |t, cx| {
                    t.recarregar_sessoes();
                    cx.notify();
                });
                cx.draw(win.id);
                let (i, g) = (linha(cx, &nova), grupo(cx, "Testes"));
                let (de, b) = (meio(cx, &format!("sessao{i}")), cx.element_bounds(win.id, &format!("vazia{g}")).unwrap());
                cx.simulate_drag(win.id, de, (b.origin.x + 60.0, b.origin.y + b.size.height * abaixo + abaixo));
                cx.draw(win.id);
                assert_eq!(onde(&nova).as_deref(), Some("Testes"));
            }
            // para fora, soltando no título; longe da lista não muda nada
            let titulo = meio(cx, "sessoes-titulo");
            let i = linha(cx, &nova);
            let de = meio(cx, &format!("sessao{i}"));
            cx.simulate_drag(win.id, de, (largura - 100.0, 300.0));
            cx.draw(win.id);
            assert_eq!(onde(&nova).as_deref(), Some("Testes"));
            cx.simulate_drag(win.id, de, titulo);
            cx.draw(win.id);
            assert_eq!(onde(&nova), None);
            // um clique simples continua abrindo a sessão
            let i = linha(cx, &nova);
            clicar(cx, &format!("sessao{i}"));
            assert_eq!(tela.read(cx).sessoes[tela.read(cx).atual].id, nova);
            assentar(cx);

            // sessão criada dentro da pasta, recolher, renomear e excluir
            let i = grupo(cx, "Testes");
            clicar(cx, &format!("grupo-mais{i}"));
            clicar(cx, "grupo-sessao");
            assert!(cx.element_bounds(win.id, "grupo-da-nova").is_some());
            foto("pastas-sessao-nova", cx.draw(win.id));
            clicar(cx, "criar");
            let criada = tela.read(cx).sessoes[tela.read(cx).atual].id.clone();
            assert_eq!(onde(&criada).as_deref(), Some("Testes"));
            foto("pastas-lista", cx.draw(win.id));
            clicar(cx, &format!("grupo{i}"));
            let n = linha(cx, &criada);
            assert!(cx.element_bounds(win.id, &format!("sessao{n}")).is_none() && conferir.grupos().unwrap().iter().any(|g| g.nome == "Testes" && !g.aberto));
            clicar(cx, &format!("grupo-mais{i}"));
            clicar(cx, "grupo-renomear");
            nomear(cx, " novos");
            assert_eq!(onde(&criada).as_deref(), Some("Testes novos"));
            let i = grupo(cx, "Testes novos");
            clicar(cx, &format!("grupo-mais{i}"));
            clicar(cx, "grupo-excluir");
            foto("pastas-excluir", cx.draw(win.id));
            clicar(cx, "grupo-apagar");
            assert!(onde(&criada).is_none() && tela.read(cx).grupos.len() == 2);
            assert!(cx.element_bounds(win.id, &format!("sessao{n}")).is_some());

            // a versão nova: pergunta, baixa mostrando o andamento, instala e oferece reiniciar
            use super::atualizacao::Fase;
            use crate::atualizar::{Instalacao, testes::publicar};
            clicar(cx, "configuracoes");
            clicar(cx, "abrir-atualizacoes");
            clicar(cx, "atualizacao-ao-abrir");
            assert_eq!(conferir.preferencia("procurar_atualizacao").unwrap().as_deref(), Some("nao"));
            clicar(cx, "atualizacao-ao-abrir");
            foto("atualizacao-aba", cx.draw(win.id));
            let origem = publicar(b"programa novo");
            tela.update(cx, |t, cx| t.procurar_atualizacao(origem, true, cx));
            esperar(cx, "achar a versão nova", &|t| matches!(t.atualizacao.fase, Fase::Ha(_)));
            cx.draw(win.id);
            assert!(tela.read(cx).atualizacao.aberta && cx.element_bounds(win.id, "atualizacao-pagina").is_some());
            foto("atualizacao-pagina", cx.draw(win.id));
            let programa = pasta.join("Cerne.AppImage");
            std::fs::write(&programa, "programa velho").unwrap();
            let sha = "0".repeat(64);
            tela.update(cx, |t, cx| {
                let Fase::Ha(n) = &mut t.atualizacao.fase else { panic!() };
                n.instalacao = Instalacao::AppImage(programa.clone());
                n.pacote = Some(crate::atualizar::Pacote { nome: "a.AppImage".into(), url: n.pagina.clone(), bytes: 13, sha });
                cx.notify();
            });
            cx.draw(win.id);
            foto("atualizacao-pergunta", cx.draw(win.id));
            // "agora não" deixa o lembrete na lateral
            clicar(cx, "atualizacao-depois");
            assert!(cx.element_bounds(win.id, "atualizacao-janela").is_none());
            clicar(cx, "fechar-ajustes");
            foto("atualizacao-lembrete", cx.draw(win.id));
            clicar(cx, "atualizacao");
            clicar(cx, "atualizacao-baixar");
            esperar(cx, "recusar o pacote errado", &|t| !t.atualizacao.erro.is_empty());
            cx.draw(win.id);
            foto("atualizacao-erro", cx.draw(win.id));
            assert_eq!(std::fs::read(&programa).unwrap(), b"programa velho");
            tela.update(cx, |t, _| {
                let Fase::Ha(n) = &mut t.atualizacao.fase else { panic!() };
                use sha2::Digest;
                n.pacote.as_mut().unwrap().sha = format!("{:x}", sha2::Sha256::digest(b"programa novo"));
            });
            // no meio do download, e o cancelar
            tela.update(cx, |t, cx| {
                let Fase::Ha(n) = std::mem::take(&mut t.atualizacao.fase) else { panic!() };
                let mut grande = n.clone();
                grande.pacote.as_mut().unwrap().bytes = 30_000_000;
                t.atualizacao.erro.clear();
                t.atualizacao.fase = Fase::Baixando(grande, 12_900_000, t.fios.spawn(async {}).abort_handle());
                cx.notify();
            });
            cx.draw(win.id);
            foto("atualizacao-baixando", cx.draw(win.id));
            clicar(cx, "atualizacao-cancelar");
            clicar(cx, "atualizacao-baixar");
            esperar(cx, "instalar", &|t| matches!(t.atualizacao.fase, Fase::Pronta(_)));
            assert_eq!(std::fs::read(&programa).unwrap(), b"programa novo");
            assert_eq!(conferir.preferencia("atualizado_para").unwrap().as_deref(), Some("99.0.0"));
            tela.update(cx, |t, cx| {
                t.rascunho = "meio escrito".into();
                cx.notify();
            });
            cx.draw(win.id);
            assert!(cx.element_bounds(win.id, "atualizacao-reiniciar").is_some() && cx.element_bounds(win.id, "atualizacao-rascunho").is_some());
            foto("atualizacao-pronta", cx.draw(win.id));
            clicar(cx, "atualizacao-depois");
            tela.update(cx, |t, cx| {
                t.rascunho.clear();
                t.atualizacao = Default::default();
                cx.notify();
            });
            std::fs::remove_file(&programa).unwrap();
            cx.draw(win.id);

            use crate::voz::{baixar::{Escolha, Tamanho}, idioma::Idioma};
            // a voz: sem os arquivos, o microfone leva a baixá-los
            let (url, pedidos) = servidor(vec![
                vec![json!({"content": "Curitiba. "}), json!({"content": "Fica no **Sul**."})],
                vec![json!({"content": "Uma resposta comprida. Que ainda não acabou"}), Value::Null],
                vec![chamada("ask", json!({"question": "Qual formato?", "options": ["Curto", "Longo"]}))],
                vec![json!({"content": "Feito."})],
                vec![json!({"content": "Rodei os testes."})],
            ]);
            conferir.guardar_conexao(&Conexao { id: "voz".into(), tipo: ProviderKind::Custom, nome: "Voz".into(), url, contexto: Some(100_000), visao: false }).unwrap();
            let falada = conferir.criar_sessao(conferir.conexoes().unwrap().iter().find(|c| c.id == "voz"), "m", None, &[]).unwrap();
            tela.update(cx, |t, cx| {
                t.conexoes = conferir.conexoes().unwrap();
                t.recarregar_sessoes();
                t.abrir(t.sessoes.iter().position(|s| s.id == falada).unwrap(), cx);
            });
            assentar(cx);
            clicar(cx, "voz");
            assert!(tela.read(cx).painel == Painel::Voz && tela.read(cx).voz.modo.is_none());
            foto("voz-baixar", cx.draw(win.id));
            tela.update(cx, |t, cx| {
                t.voz.baixando = Some((t.fios.spawn(async {}).abort_handle(), "a voz (Piper)", 60_000_000));
                cx.notify();
            });
            cx.draw(win.id);
            foto("voz-baixando", cx.draw(win.id));
            clicar(cx, "voz-cancelar");
            tela.update(cx, |t, cx| {
                t.voz.instalada = true;
                let mut m = crate::voz::Motor::novo(Default::default(), Arc::new(|_| {}));
                m.ditas = Some(Vec::new());
                t.voz.motor = Some(m);
                cx.notify();
            });
            cx.draw(win.id);
            foto("voz-instalada", cx.draw(win.id));
            // o corte do microfone e o teste dele, que não manda nada para a conversa
            for _ in 0..6 {
                clicar(cx, "corte-mais");
            }
            assert_eq!((tela.read(cx).voz.minimo, conferir.preferencia("voz_minimo").unwrap().as_deref()), (-40, Some("-40")));
            clicar(cx, "mic-testar");
            for a in [crate::voz::Aviso::Pronto, crate::voz::Aviso::Nivel(-31.0, true), crate::voz::Aviso::Ouviu("Rode os testes.".into())] {
                tela.update(cx, |t, cx| t.aviso_da_voz(a, cx));
            }
            cx.draw(win.id);
            foto("voz-microfone", cx.draw(win.id));
            assert!(tela.read(cx).voz.testado == "Rode os testes." && tela.read(cx).turnos.is_empty() && tela.read(cx).voz.modo.is_none());
            clicar(cx, "mic-parar");
            assert!(!tela.read(cx).voz.testando);
            clicar(cx, "mic-testar");
            tela.update(cx, |t, cx| {
                let aba = std::mem::replace(&mut t.painel, Painel::Conversa);
                t.aviso_da_voz(crate::voz::Aviso::Nivel(-31.0, true), cx);
                assert!(!t.voz.testando);
                t.painel = aba;
            });
            cx.draw(win.id);
            // a espera de cada modo é guardada à parte e para no menor degrau
            for _ in 0..3 {
                clicar(cx, "espera-conversa-menos");
            }
            clicar(cx, "espera-executar-mais");
            assert_eq!(tela.read(cx).voz.esperas, [400, 1_500]);
            assert_eq!(conferir.preferencia("voz_espera_executar").unwrap().as_deref(), Some("1500"));
            foto("voz-espera", cx.draw(win.id));
            // outro tamanho do Whisper só vale depois de baixado, e a escolha fica guardada
            clicar(cx, "whisper-alto");
            assert!(tela.read(cx).voz.em_uso.whisper == Tamanho::Medio && cx.element_bounds(win.id, "voz-baixar").is_some());
            foto("voz-outro-whisper", cx.draw(win.id));
            tela.update(cx, |t, cx| t.usar_a_voz(Escolha { whisper: Tamanho::Alto, ..Default::default() }, cx));
            cx.draw(win.id);
            assert!(cx.element_bounds(win.id, "voz-baixar").is_none() && conferir.preferencia("voz_whisper").unwrap().as_deref() == Some("alto"));
            clicar(cx, "whisper-medio");
            clicar(cx, "whisper-alto");
            // o idioma, igual; e o teste já fala nele
            clicar(cx, "idioma-zh");
            assert!(tela.read(cx).voz.em_uso.idioma == Idioma::Portugues && cx.element_bounds(win.id, "voz-baixar").is_some());
            foto("voz-idioma", cx.draw(win.id));
            tela.update(cx, |t, cx| t.usar_a_voz(Escolha { idioma: Idioma::Chines, whisper: Tamanho::Alto }, cx));
            cx.draw(win.id);
            assert_eq!(conferir.preferencia("voz_idioma").unwrap().as_deref(), Some("zh"));
            clicar(cx, "voz-testar");
            assert_eq!(tela.update(cx, |t, _| std::mem::take(t.voz.motor.as_mut().unwrap().ditas.as_mut().unwrap()))[0], "你好！");
            tela.update(cx, |t, cx| t.usar_a_voz(Escolha { whisper: Tamanho::Alto, ..Default::default() }, cx));
            cx.draw(win.id);
            clicar(cx, "fechar-ajustes");
            use crate::voz::Aviso;
            let ditas = |cx: &mut App| tela.update(cx, |t, _| std::mem::take(t.voz.motor.as_mut().unwrap().ditas.as_mut().unwrap()));
            let ouvir = |cx: &mut App, a: Aviso| {
                tela.update(cx, |t, cx| t.aviso_da_voz(a, cx));
                cx.draw(win.id);
            };
            let livre = |t: &Tela| t.turnos.is_empty();

            // conversa: o que se fala vai para a sessão, a resposta é falada, e o que estava escrito continua na caixa
            clicar(cx, "voz");
            assert_eq!(tela.read(cx).voz.modo, Some(voz::Modo::Conversa));
            foto("voz-carregando", cx.draw(win.id));
            ouvir(cx, Aviso::Pronto);
            foto("voz-pronta", cx.draw(win.id));
            tela.update(cx, |t, _| t.rascunho = "meio escrito".into());
            ouvir(cx, Aviso::Ouviu(String::new()));
            assert!(livre(tela.read(cx)), "ruído não é mensagem");
            ouvir(cx, Aviso::Ouviu("Qual é a capital do Paraná?".into()));
            esperar(cx, "a primeira resposta falada", &livre);
            assert_eq!(ditas(cx), ["Curitiba.", "Fica no Sul."]);
            assert_eq!(tela.read(cx).rascunho, "meio escrito");
            let p = pedidos.recv().unwrap();
            assert_eq!(p["enable_thinking"], json!(false));
            let enviada = p["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
            assert!(enviada.starts_with("Qual é a capital do Paraná?") && enviada.contains("lida em voz alta"), "{enviada}");
            assert_eq!(conferir.mensagens(&falada, 0..1, 1000).unwrap()[0].texto, "Qual é a capital do Paraná?");
            assentar(cx);
            foto("voz-respondida", cx.draw(win.id));

            // falar por cima: cala, para o turno e responde ao que foi dito
            ouvir(cx, Aviso::Ouviu("Explique melhor".into()));
            esperar(cx, "a resposta longa", &|t| t.voz.motor.as_ref().unwrap().ditas.as_ref().unwrap().len() == 1);
            assert_eq!(ditas(cx), ["Uma resposta comprida."]);
            ouvir(cx, Aviso::Falando(true));
            foto("voz-falando", cx.draw(win.id));
            ouvir(cx, Aviso::Interrompeu);
            ouvir(cx, Aviso::Falando(false));
            ouvir(cx, Aviso::Ouviu("Pare e pergunte o formato".into()));
            // a pergunta do agente é falada, e se responde falando
            esperar(cx, "a pergunta", &|t| t.turnos.get(&falada).is_some_and(|t| t.pedido.is_some()));
            assert_eq!(ditas(cx), ["Qual formato?", "As opções são: Curto; Longo."]);
            ouvir(cx, Aviso::Ouviu("Longo".into()));
            esperar(cx, "a resposta depois da pergunta", &livre);
            assert_eq!(ditas(cx), ["Feito."]);
            let ultimo = pedidos.try_iter().last().unwrap();
            assert_eq!(ultimo["messages"].as_array().unwrap().last().unwrap()["content"], "Longo");

            // falar e executar: a resposta espera o botão
            clicar(cx, "voz-executar");
            assert_eq!(conferir.preferencia("voz_modo").unwrap().as_deref(), Some("executar"));
            ouvir(cx, Aviso::Pronto);
            ouvir(cx, Aviso::Ouviu("Rode os testes".into()));
            // o turno pode começar logo depois de um desenho, ou já ter acabado: só vale a tela desenhada com ele em andamento
            let ocupado = !livre(tela.read(cx));
            cx.draw(win.id);
            assert!(!ocupado || livre(tela.read(cx)) || cx.element_bounds(win.id, "voz-ouvir").is_none());
            esperar(cx, "a execução", &livre);
            assert!(ditas(cx).is_empty());
            assert!(!pedidos.recv().unwrap().to_string().contains("lida em voz alta") || conferir.mensagens(&falada, 0..99, 1000).unwrap().len() > 2);
            assentar(cx);
            foto("voz-executada", cx.draw(win.id));
            clicar(cx, "voz-ouvir");
            assert_eq!(ditas(cx), ["Rodei os testes."]);

            // uma permissão não se dá falando
            tela.update(cx, |t, _| {
                let mut turno = Turno::novo(Default::default(), "Esperando");
                turno.pedido = Some(agente::Pedido::Permissao { ferramenta: "run_command".into(), args: "{}".into(), edicao: None, resposta: tokio::sync::oneshot::channel().0 });
                t.turnos.insert(falada.clone(), turno);
            });
            ouvir(cx, Aviso::Ouviu("Pode".into()));
            assert!(tela.read(cx).turnos[&falada].pedido.is_some() && tela.read(cx).aviso.contains("permissão"));
            tela.update(cx, |t, _| t.turnos.clear());
            clicar(cx, "voz-parar");
            assert!(tela.read(cx).voz.modo.is_none() && cx.element_bounds(win.id, "faixa-da-voz").is_none());
            ouvir(cx, Aviso::Ouviu("atrasado".into()));
            assert!(livre(tela.read(cx)));

            // o texto selecionado ganha um alto-falante, que some quando a seleção se desfaz
            let n = tela.read(cx).janela.total() - 1;
            let m = cx.element_bounds(win.id, &id_mensagem(n)).unwrap();
            let (x, y) = (m.origin.x, m.origin.y);
            let arrastar = |cx: &mut App| {
                cx.simulate_press(win.id, x + 22.0, y + m.size.height * 0.35);
                for passo in 1..=6 {
                    cx.simulate_mouse_move(win.id, x + 22.0 + 40.0 * passo as f32, y + m.size.height * 0.35);
                    cx.draw(win.id);
                }
                cx.simulate_release(win.id, x + 262.0, y + m.size.height * 0.35);
                cx.draw(win.id);
            };
            arrastar(cx);
            println!("selecionado: {m:?} {:?} em {:?}", tela.read(cx).voz.selecao, tela.read(cx).voz.lugar);
            foto("voz-selecao", cx.draw(win.id));
            let antes = tela.read(cx).tema;
            for tema in [antes.outro(), antes] {
                tema.aplicar();
                tela.update(cx, |t, cx| {
                    t.tema = tema;
                    cx.notify();
                });
                foto(&format!("voz-selecao-{}", tema.nome()), cx.draw(win.id));
            }
            clicar(cx, "ler-selecao");
            assert!(ditas(cx).join(" ").contains("Rodei os testes."));
            assert!(cx.element_bounds(win.id, "ler-selecao").is_none());
            cx.simulate_click(win.id, x + 500.0, y - 3.0);
            cx.draw(win.id);
            arrastar(cx);
            assert!(cx.element_bounds(win.id, "ler-selecao").is_some());
            cx.simulate_click(win.id, x + 500.0, y - 3.0);
            cx.draw(win.id);
            assert!(cx.element_bounds(win.id, "ler-selecao").is_none());
            conferir.conexao_ref().execute("DELETE FROM connection WHERE id = 'voz'", []).unwrap();
            conferir.excluir_sessao(&falada).unwrap();
            tela.update(cx, |t, cx| {
                t.rascunho.clear();
                t.recarregar_sessoes();
                t.abrir(t.sessoes.iter().position(|s| s.id == criada).unwrap(), cx);
            });
            assentar(cx);

            // lista comprida: segurar perto da ponta faz ela rolar até a pasta
            for k in 0..40 {
                conferir.criar_grupo(&format!("Zz {k:02}"), None).unwrap();
            }
            let acao = conferir.grupos().unwrap().into_iter().find(|g| g.nome == "Ação").unwrap().id;
            conferir.mover_sessao(&criada, Some(&acao)).unwrap();
            tela.update(cx, |t, cx| {
                t.recarregar_sessoes();
                cx.notify();
            });
            cx.draw(win.id);
            let n = linha(cx, &criada);
            let de = meio(cx, &format!("sessao{n}"));
            let lista = cx.element_bounds(win.id, "sessoes").unwrap();
            let fundo = (lista.origin.x + 60.0, lista.origin.y + lista.size.height - 10.0);
            let rolou = |cx: &mut App| win.update(cx, |_, w, _| w.scroll_offset("sessoes").1).unwrap();
            cx.simulate_press(win.id, de.0, de.1);
            cx.simulate_mouse_move(win.id, fundo.0, fundo.1);
            for _ in 0..30 {
                cx.draw(win.id);
            }
            let desceu = rolou(cx);
            assert!(desceu > 100.0, "a lista não rolou: {desceu}");
            foto("pastas-rolando", cx.draw(win.id));
            cx.simulate_release(win.id, fundo.0, fundo.1);
            cx.draw(win.id);
            assert!(onde(&criada).is_some_and(|g| g.starts_with("Zz")), "{:?}", onde(&criada));

            // renomear e excluir uma sessão; com o agente nela, não exclui
            conferir.conexao_ref().execute("DELETE FROM grupo", []).unwrap();
            tela.update(cx, |t, cx| {
                t.recarregar_sessoes();
                cx.notify();
            });
            cx.draw(win.id);
            let n = linha(cx, &criada);
            clicar(cx, &format!("sessao-mais{n}"));
            clicar(cx, "sessao-renomear");
            nomear(cx, " é boa");
            assert_eq!(conferir.sessao(&criada).unwrap().titulo, "Nova sessão é boa");
            let anexos = pasta.join("anexos").join(&criada);
            std::fs::create_dir_all(&anexos).unwrap();
            std::fs::write(anexos.join("a.md"), "x").unwrap();
            tela.update(cx, |t, _| t.turnos.insert(criada.clone(), Turno::novo(Default::default(), "Trabalhando")));
            clicar(cx, &format!("sessao-mais{n}"));
            clicar(cx, "sessao-excluir");
            assert!(cx.element_bounds(win.id, "sessao-apagar").is_none());
            foto("sessao-ocupada", cx.draw(win.id));
            clicar(cx, "menu-cancelar");
            tela.update(cx, |t, _| t.turnos.clear());
            let aberta = tela.read(cx).sessoes[tela.read(cx).atual].id.clone();
            assert_eq!(aberta, criada);
            clicar(cx, &format!("sessao-mais{n}"));
            clicar(cx, "sessao-excluir");
            foto("sessao-excluir", cx.draw(win.id));
            clicar(cx, "sessao-apagar");
            assentar(cx);
            assert!(conferir.sessao(&criada).is_err() && !tela.read(cx).sessoes.iter().any(|s| s.id == criada));
            esperar(cx, "apagar os anexos", &|_| !anexos.exists());
            assert!(!tela.read(cx).mensagens.is_empty(), "a conversa seguinte não abriu");
            // excluir outra não troca a que está aberta; sem nenhuma, a tela esvazia
            let aberta = tela.read(cx).sessoes[tela.read(cx).atual].id.clone();
            let outra = tela.read(cx).sessoes.iter().find(|s| s.id != aberta).unwrap().id.clone();
            for fica in [true, false] {
                let ids: Vec<_> = if fica { vec![outra.clone()] } else { tela.read(cx).sessoes.iter().map(|s| s.id.clone()).collect() };
                for id in ids {
                    let n = linha(cx, &id);
                    clicar(cx, &format!("sessao-mais{n}"));
                    clicar(cx, "sessao-excluir");
                    clicar(cx, "sessao-apagar");
                    assentar(cx);
                }
                assert!(!fica || tela.read(cx).sessoes[tela.read(cx).atual].id == aberta);
            }
            assert!(tela.read(cx).sessoes.is_empty() && tela.read(cx).mensagens.is_empty() && tela.read(cx).aviso.is_empty());
            foto("sessao-nenhuma", cx.draw(win.id));
        });
        std::fs::remove_dir_all(&projeto).unwrap();
        for fim in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{fim}", arq.display()));
        }
    }
}
