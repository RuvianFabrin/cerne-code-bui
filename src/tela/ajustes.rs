//! Os ajustes da sessão (a engrenagem) e as configurações do app (na lateral), numa janela por cima da conversa.

use super::paineis::{botao, coluna, opcao, titulo};
use super::*;
use crate::lingua::{Texto, fixo, t, igual};

/// (painel, id do botão, nome)
type Aba = (Painel, &'static str, Texto);

/// Na engrenagem da caixa de texto: o que é da sessão aberta.
const DA_SESSAO: [Aba; 4] = [
    (Painel::Modo, "abrir-modo", fixo!("Modo")),
    (Painel::Fila, "abrir-fila", fixo!("Tarefas")),
    (Painel::Memoria, "abrir-memoria", fixo!("Memória")),
    (Painel::McpDaSessao, "abrir-mcp-da-sessao", igual("MCP")),
];

/// Em Configurações, no pé da lateral como no Cerne Code: o que vale para todas as sessões.
const GERAIS: [Aba; 9] = [
    (Painel::Conexoes, "abrir-conexoes", fixo!("Conexões")),
    (Painel::Mcp, "abrir-mcp", igual("MCP")),
    (Painel::Compactacao, "abrir-compactacao", fixo!("Compactação")),
    (Painel::Busca, "abrir-busca", fixo!("Pesquisa")),
    (Painel::Gerador, "abrir-gerador", fixo!("Imagem")),
    (Painel::Servidores, "abrir-servidores", fixo!("Servidores")),
    (Painel::Voz, "abrir-voz", fixo!("Voz")),
    (Painel::Aparencia, "abrir-aparencia", fixo!("Aparência")),
    (Painel::Atualizacoes, "abrir-atualizacoes", fixo!("Versão")),
];

const MODOS: [(ExecutionMode, &str, Texto, Texto); 2] = [
    (ExecutionMode::Manual, "modo-manual", fixo!("Manual"), fixo!("O agente pede sua permissão antes de usar cada ferramenta.")),
    (ExecutionMode::Yolo, "modo-yolo", igual("YOLO"), fixo!("O agente faz tudo sem perguntar, inclusive fora das pastas da sessão. A fila de tarefas exige este modo.")),
];

impl Painel {
    /// Os que abrem por cima, com a conversa ainda atrás.
    pub(super) fn ajuste(self) -> bool {
        self == Self::Biblioteca || DA_SESSAO.iter().chain(&GERAIS).any(|a| a.0 == self)
    }
}

impl Tela {
    pub(super) fn abrir_ajustes(&mut self, cx: &mut Context<Self>) {
        if self.sessoes.is_empty() {
            return;
        }
        self.abrir_janela(Painel::Modo, cx);
    }

    pub(super) fn abrir_configuracoes(&mut self, cx: &mut Context<Self>) {
        self.abrir_janela(Painel::Conexoes, cx);
    }

    pub(super) fn abrir_voz(&mut self, cx: &mut Context<Self>) {
        self.abrir_janela(Painel::Voz, cx);
    }

    /// Agentes, skills, personas e programas: uma janela só deles, aberta pela lateral.
    pub(super) fn abrir_biblioteca(&mut self, cx: &mut Context<Self>) {
        self.abrir_janela(Painel::Biblioteca, cx);
    }

    /// Só fica na memória o que a tela mostra: cada janela lê o que usa ao abrir, e aqui, com todas fechadas, tudo
    /// isso sai. O que o usuário escreveu e não salvou é a exceção.
    pub(super) fn soltar_o_que_fechou(&mut self) {
        let aberto = self.painel != Painel::Conversa || self.seletor.is_some() || self.barra.is_some();
        if aberto || !std::mem::replace(&mut self.a_soltar, aberto) {
            self.a_soltar |= aberto;
            return;
        }
        self.form = std::mem::take(&mut self.form).reabrir();
        self.memorias.retain(|_, m| m.mudou());
        self.memorias.shrink_to_fit();
        if !self.prompt.mudou() {
            self.prompt = Default::default();
        }
        self.pecas = Vec::new();
        self.devolver_memoria();
    }

    /// O alocador do Linux guarda para si o que o app solta. Espera os próximos desenhos, que ainda soltam a janela.
    pub(super) fn devolver_memoria(&self) {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        self.fios.spawn(async {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            // SAFETY: `malloc_trim` pode ser chamada de qualquer thread
            let _ = tokio::task::spawn_blocking(|| unsafe { libc::malloc_trim(0) }).await;
        });
    }

    fn abrir_janela(&mut self, aba: Painel, cx: &mut Context<Self>) {
        self.seletor = None;
        // vindo de um painel que toma o lugar da conversa, ela volta a aparecer atrás
        if self.painel != Painel::Conversa {
            self.ir_para_o_fim();
        }
        self.form = std::mem::take(&mut self.form).reabrir();
        self.mostrar_aba(aba, cx);
    }

    /// Cada aba lê o que está gravado só na primeira vez: voltar a ela não perde o que foi digitado.
    pub(super) fn mostrar_aba(&mut self, aba: Painel, cx: &mut Context<Self>) {
        self.aviso.clear();
        let nova = !self.form.vistas.contains(&aba);
        if nova {
            self.form.vistas.push(aba);
        }
        match aba {
            Painel::Fila if nova => self.abrir_fila(cx),
            Painel::Fila => self.ler_fila(),
            Painel::Conexoes if nova => self.abrir_conexoes(cx),
            Painel::Memoria if nova => self.abrir_memoria(cx),
            Painel::Memoria => self.ler_memorias(),
            Painel::Compactacao => self.abrir_compactacao(),
            Painel::Biblioteca => self.ler_pecas(),
            Painel::Mcp if nova => self.abrir_mcp(),
            Painel::McpDaSessao => self.ler_mcp(),
            Painel::Busca if nova => self.abrir_busca(cx),
            // as duas abas editam o mesmo formulário: quem abre primeiro o prepara
            Painel::Gerador | Painel::Servidores if nova && !(self.form.vistas.contains(&Painel::Gerador) && self.form.vistas.contains(&Painel::Servidores)) => self.abrir_gerador(cx),
            _ => {}
        }
        self.ao_topo = self.painel != aba;
        self.painel = aba;
        cx.notify();
    }

    pub(super) fn painel_modo(&self, cx: &mut Context<Self>) -> Div {
        let atual = self.sessoes.get(self.atual).map(|s| s.config.execution_mode.clone());
        let chat = self.sessoes.get(self.atual).is_some_and(|s| s.config.pastas().is_empty());
        let mut corpo = coluna().child(titulo(t!("Modo desta sessão")));
        for (modo, id, nome, ajuda) in MODOS {
            let preso = chat && modo == ExecutionMode::Yolo;
            let ajuda = if preso { t!("Só nas sessões de código: esta é um chat. Adicione uma pasta no botão Pastas, no topo, para liberar.") } else { ajuda.t() };
            corpo = corpo.child(
                opcao(id, atual.as_ref() == Some(&modo), nome.t(), ajuda).style(if preso { "color: var(--suave); cursor: default" } else { "" })
                    .on_click(cx.listener(move |t, _, _, cx| t.mudar_modo(modo.clone(), cx))),
            );
        }
        corpo
    }

    pub(super) fn janela_de_ajustes(&self, situacao: &str, cx: &mut Context<Self>) -> Option<Div> {
        if !self.painel.ajuste() {
            return None;
        }
        let corpo = match self.painel {
            Painel::Fila => self.painel_fila(cx),
            Painel::Conexoes => self.painel_conexoes(cx),
            Painel::Memoria => self.painel_memoria(cx),
            Painel::Modo => self.painel_modo(cx),
            Painel::Compactacao => self.painel_compactacao(cx),
            Painel::Busca => self.painel_busca(cx),
            Painel::Mcp => self.painel_mcp(cx),
            Painel::McpDaSessao => self.painel_mcp_da_sessao(cx),
            Painel::Servidores => self.painel_servidores(cx),
            Painel::Biblioteca => self.painel_biblioteca(cx),
            Painel::Aparencia => self.painel_aparencia(cx),
            Painel::Voz => self.painel_voz(cx),
            Painel::Atualizacoes => self.painel_atualizacoes(cx),
            _ => self.painel_gerador(cx),
        };
        let mut abas = div().flex().flex_wrap().items_center().gap_1();
        let so_dela = self.painel == Painel::Biblioteca;
        let gerais = GERAIS.iter().any(|a| a.0 == self.painel);
        for &(aba, id, nome) in if so_dela { &[] } else if gerais { &GERAIS[..] } else { &DA_SESSAO[..] } {
            let estilo = if aba == self.painel { "background-color: var(--ativo); border-color: transparent" } else { "background-color: transparent; border-color: transparent; color: var(--suave)" };
            abas = abas.child(botao().id(id).style(estilo).style("padding: 8px 11px").child(nome.t()).on_click(cx.listener(move |t, _, _, cx| t.mostrar_aba(aba, cx))));
        }
        let fechar = botao().id("fechar-ajustes").attr("aria-label", t!("Fechar")).style("background-color: transparent; border-color: transparent; font-size: 18px; padding: 4px 10px").child("×")
            .on_click(cx.listener(|t, _, _, cx| t.fechar_painel(cx)));
        let caixa = div().id("ajustes-janela").attr("role", "dialog").flex().flex_col().w_full().max_w(px(COLUNA + 56.0)).h_full().max_h(px(820.0))
            .style("background-color: var(--fundo); border: 1px solid var(--botao-borda); border-radius: 14px; overflow: hidden")
            .child(
                div().flex().flex_col().gap_1().style("border-bottom: 1px solid var(--borda); padding: 12px 18px")
                    .child(div().flex().items_center().child(div().flex_1().style("padding-left: 9px; font-size: 17px; font-weight: 600").child(if so_dela { t!("Agentes e skills") } else if gerais { t!("Configurações") } else { t!("Ajustes desta sessão") })).child(fechar))
                    .children((!so_dela).then_some(abas)),
            )
            .child(div().id("painel").flex_1().min_h(px(0.0)).overflow_y_scroll().style("scrollbar-width: thin; font-size: 15px; line-height: 1.5; padding: 0 14px").child(corpo))
            // os avisos da caixa de texto ficam atrás desta janela
            .children((!situacao.is_empty()).then(|| div().id("ajustes-aviso").style("border-top: 1px solid var(--borda); padding: 12px 27px; font-size: 14px; line-height: 1.5; color: var(--suave); overflow-wrap: anywhere").child(situacao.to_string())));
        Some(
            div().id("ajustes-fundo").absolute().top(px(0.0)).left(px(0.0)).size_full().flex().items_center().justify_center()
                .style("z-index: 10; background-color: rgba(0, 0, 0, 0.45); padding: 24px").child(caixa),
        )
    }
}

pub(super) fn engrenagem(amb: &Ambiente, cor: u32, lado: f32) -> Div {
    desenho(amb, "engrenagem", cor, lado, || {
        let dentes: String = (0..8)
            .map(|i| {
                let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                format!("M{:.2} {:.2}L{:.2} {:.2}", 12.0 + 7.0 * c, 12.0 + 7.0 * s, 12.0 + 9.8 * c, 12.0 + 9.8 * s)
            })
            .collect();
        format!(r#"<circle cx="12" cy="12" r="6.4"/><circle cx="12" cy="12" r="2.4"/><path stroke-width="2.6" d="{dentes}"/>"#)
    })
}

/// Desenhado, porque a fonte do BUI não tem o caractere, e num arquivo, porque ele encolhe um `<svg>` embutido.
/// `tracos` é o miolo do SVG, num quadro de 24 × 24.
pub(super) fn desenho(amb: &Ambiente, nome: &str, cor: u32, lado: f32, tracos: impl FnOnce() -> String) -> Div {
    let pasta = anexos::cache(amb);
    let arquivo = pasta.join(format!("{nome}-{cor:06x}.svg"));
    if !arquivo.exists() {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="#{cor:06x}" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8">{}</svg>"##, tracos()
        );
        // sem o arquivo o botão fica sem desenho, mas continua funcionando
        let _ = std::fs::create_dir_all(&pasta).and_then(|()| std::fs::write(&arquivo, svg));
    }
    img().src(arquivo.display().to_string()).alt("").w(px(lado)).h(px(lado)).flex_shrink_0().style("pointer-events: none")
}
