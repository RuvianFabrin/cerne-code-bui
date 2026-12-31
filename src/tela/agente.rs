//! A parte da tela que conduz o agente: enviar, parar, acompanhar a resposta e responder aos pedidos dele.

use super::anexos::Envio;
use super::paineis::botao;
use super::*;
use super::revisao::{cabecalho_da_edicao, sem_cabecalho};
use crate::agente::revisao;
use crate::agente::{self, Avisar, CONTINUAR, Concluido, Evento, MAX_CONTINUACOES, mensagem};
use crate::db::Linha;
use crate::markdown::MONO;
use crate::models::{ChatMessage, ExecutionMode};
use crate::passo::{contar, desenhar_diff};
use crate::lingua::{t, tf};
use std::time::Instant;
use tokio::sync::{Notify, oneshot};

/// Um turno em andamento.
pub(super) struct Turno {
    parar: Arc<Notify>,
    parado: bool,
    pub(super) estado: String,
    /// Desde quando está nesse estado, e o que o modelo está raciocinando.
    pub(super) desde: Instant,
    pub(super) pensamento: String,
    /// A resposta que ainda está chegando.
    pub(super) parcial: Option<Mensagem>,
    pub(super) pedido: Option<Pedido>,
}

impl Turno {
    pub(super) fn novo(parar: Arc<Notify>, estado: &str) -> Self {
        Self { parar, parado: false, estado: estado.into(), desde: Instant::now(), pensamento: String::new(), parcial: None, pedido: None }
    }
}

/// O turno está esperando o usuário.
pub(super) enum Pedido {
    Permissao { ferramenta: String, args: String, edicao: Option<(String, String)>, resposta: oneshot::Sender<bool> },
    Pergunta { texto: String, opcoes: Vec<String>, resposta: oneshot::Sender<String> },
}

impl Tela {
    pub(super) fn enviar(&mut self, cx: &mut Context<Self>) {
        if self.imagem_direta {
            return self.enviar_imagem(cx);
        }
        let texto = self.rascunho.trim().to_string();
        let Some(s) = self.sessoes.get(self.atual) else { return };
        let id = s.id.clone();
        if texto.is_empty() && self.anexos.is_empty() {
            return;
        }
        if let Some(t) = self.turnos.get(&id) {
            if matches!(t.pedido, Some(Pedido::Pergunta { .. })) && !texto.is_empty() {
                self.rascunho.clear();
                self.responder(texto, cx);
            } else {
                self.aviso = t!("Espere o turno terminar ou clique em Parar.").into();
                cx.notify();
            }
            return;
        }
        if !self.tem_modelo() {
            return self.pedir_modelo(cx);
        }
        let (mut m, aviso) = match self.montar(&id, &texto, cx) {
            Envio::Pronto(m, aviso) => (m, aviso),
            Envio::Depois => {
                self.enviar_depois = true;
                return cx.notify();
            }
            Envio::Recusado(porque) => {
                self.aviso = porque;
                return cx.notify();
            }
        };
        let nome = if texto.is_empty() { self.nome_dos_anexos() } else { texto };
        // o modelo fica sabendo do que foi rejeitado; na conversa aparece só o que se escreveu
        let (rejeitadas, caminhos) = self.banco.rejeitadas(&id).unwrap_or_default();
        if let Some(a) = revisao::aviso(&caminhos) {
            m.display_content.get_or_insert_with(|| m.content.clone());
            m.content.insert_str(0, &a);
        }
        if self.conversando() {
            m.display_content.get_or_insert_with(|| m.content.clone());
            m.content.push_str(super::voz::PARA_OUVIR);
            m.content.push_str(self.voz.em_uso.idioma.pedido());
        }
        match self.banco.acrescentar(&id, &m).and_then(|_| self.banco.esquecer_edicoes(&rejeitadas)).and_then(|()| self.banco.nomear(&id, &nome)) {
            Ok(()) => {
                self.rascunho.clear();
                self.anexos.clear();
                self.recarregar_sessoes();
                self.painel = Painel::Conversa;
                self.no_fim = true;
                self.entrou(&id);
                self.continuacoes.remove(&id);
                self.iniciar(id, cx);
                self.aviso = aviso;
            }
            Err(e) => self.aviso = tf!("Não consegui gravar: {e:#}"),
        }
        cx.notify();
    }

    /// A sessão aberta tem um modelo numa conexão que existe aqui.
    pub(super) fn tem_modelo(&self) -> bool {
        self.sessoes.get(self.atual).is_some_and(|s| !s.modelo.is_empty() && self.conexoes.iter().any(|c| c.id == s.config.conexao()))
    }

    fn iniciar(&mut self, id: String, cx: &mut Context<Self>) {
        self.aviso.clear();
        let parar = Arc::new(Notify::new());
        self.turnos.insert(id.clone(), Turno::novo(parar.clone(), t!("Preparando…")));
        let avisar = self.avisar(&id, cx);
        let falado = self.voz_no_turno(&id);
        let amb = self.amb.clone();
        if falado {
            self.fios.spawn(agente::turno_falado(amb, id, avisar, parar));
        } else {
            self.fios.spawn(agente::turno(amb, id, avisar, parar));
        }
    }

    /// Leva à tela o que acontece com a sessão `id` nas outras threads.
    pub(super) fn avisar(&self, id: &str, cx: &mut Context<Self>) -> Avisar {
        let (tela, envio, sessao) = (cx.entity(), cx.ui_sender(), id.to_string());
        Arc::new(move |e| {
            let sessao = sessao.clone();
            envio.send(move |cx| tela.update(cx, |t, cx| t.evento(&sessao, e, cx)));
        })
    }

    pub(super) fn parar(&mut self, cx: &mut Context<Self>) {
        self.parar_de_ler();
        if let Some(t) = self.turno_atual() {
            t.parado = true;
            t.pedido = None;
            t.estado = t!("Parando…").into();
            t.parar.notify_one();
        }
        cx.notify();
    }

    pub(super) fn turno_atual(&mut self) -> Option<&mut Turno> {
        self.turnos.get_mut(&self.sessoes.get(self.atual)?.id)
    }

    /// A resposta em andamento da sessão aberta, se o fim dela está carregado.
    pub(super) fn parcial(&self) -> Option<&Mensagem> {
        let t = self.turnos.get(&self.sessoes.get(self.atual)?.id)?;
        t.parcial.as_ref().filter(|_| self.janela.carregadas.end == self.janela.total())
    }

    fn evento(&mut self, id: &str, evento: Evento, cx: &mut Context<Self>) {
        let aberta = self.sessoes.get(self.atual).is_some_and(|s| s.id == id);
        self.voz_no_evento(id, &evento);
        let turno = self.turnos.get_mut(id);
        match (evento, turno) {
            (Evento::Estado(e), Some(t)) if !t.parado => {
                // "Executando ferramenta…" repetido é outra ferramenta
                if t.estado != e || e == t!("Executando ferramenta…") {
                    t.desde = Instant::now();
                }
                t.estado = e;
            }
            (Evento::Pensando(p), Some(t)) => t.pensamento = p,
            (Evento::Parcial(texto), Some(t)) => {
                let l = Linha { seq: 0, papel: "assistant".into(), nome: None, tamanho: texto.chars().count() as i64, texto, ..Default::default() };
                t.pensamento.clear();
                t.parcial = Some(Mensagem::nova(&l, true));
                if aberta {
                    self.cresceu();
                }
            }
            (Evento::Gravou, t) => {
                if let Some(t) = t {
                    t.parcial = None;
                    t.pensamento.clear();
                }
                self.entrou(id);
                if aberta {
                    self.ler_edicoes();
                }
                if aberta && self.painel == Painel::Fila {
                    self.ler_fila();
                }
                // a geral pode mudar por outra sessão
                if self.painel == Painel::Memoria {
                    self.ler_memorias();
                }
            }
            (Evento::Aviso(texto), _) => {
                let onde = self.sessoes.iter().find(|s| s.id == id).filter(|_| !aberta).map(|s| format!("{}: ", s.titulo)).unwrap_or_default();
                self.aviso = onde + &texto;
            }
            (Evento::Permissao { ferramenta, args, edicao, resposta }, Some(t)) if !t.parado => {
                t.estado = t!("Esperando sua permissão").into();
                t.pedido = Some(Pedido::Permissao { ferramenta, args, edicao, resposta });
            }
            (Evento::Pergunta { texto, opcoes, resposta }, Some(t)) if !t.parado => {
                t.estado = t!("Esperando sua resposta").into();
                t.pedido = Some(Pedido::Pergunta { texto, opcoes, resposta });
            }
            (Evento::Uso { usados, janela }, _) => drop(self.uso.insert(id.into(), (usados, janela))),
            (Evento::Compactou(0), _) if aberta => self.aviso = t!("Ainda não há o que compactar.").into(),
            (Evento::Compactou(n), _) => {
                self.uso.remove(id);
                if aberta {
                    self.aviso = tf!("Contexto compactado: {n} mensagens viraram um resumo para o modelo.");
                }
            }
            (Evento::ResumoFalhou(e), _) if aberta => self.aviso = tf!("Não consegui atualizar o resumo da conversa: {e}"),
            (Evento::Fim(erro), _) => {
                let parado = self.turnos.remove(id).is_some_and(|t| t.parado);
                if aberta {
                    self.cresceu();
                }
                if let Some(e) = &erro {
                    self.aviso = tf!("O turno parou: {e}");
                }
                let notas = self.notas.remove(id).unwrap_or_default();
                if !notas.is_empty() {
                    self.anotar(id, notas, !parado && erro.is_none(), cx);
                }
                if aberta {
                    self.enviar_o_que_esperava(cx);
                }
            }
            _ => {}
        }
        self.pausar_se_executa();
        self.contar_tempo(cx);
        cx.notify();
    }

    /// Enquanto há um turno, redesenha a cada segundo o tempo que ele leva.
    fn contar_tempo(&mut self, cx: &mut Context<Self>) {
        if self.turnos.is_empty() || std::mem::replace(&mut self.relogio, true) {
            return;
        }
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        self.fios.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            envio.send(move |cx| {
                tela.update(cx, |t, cx| {
                    t.relogio = false;
                    t.contar_tempo(cx);
                    cx.notify();
                });
            });
        });
    }

    /// O conteúdo do fim da conversa mudou de altura.
    fn cresceu(&mut self) {
        if self.no_fim {
            self.ancora = Some(Ancora::Fim);
        }
        self.conferir = true;
    }

    /// Uma mensagem entrou no fim da sessão `id`.
    pub(super) fn entrou(&mut self, id: &str) {
        let Some(i) = self.sessoes.iter().position(|s| s.id == id) else { return };
        if i != self.atual {
            self.recarregar_sessoes();
            return;
        }
        // a chamada que esperava resultado passa a aparecer junto dele
        self.mensagens.retain(|_, m| !m.espera_resultado());
        self.janela.acrescentar();
        self.ler_marcas();
        self.sessoes[i].mensagens = self.janela.total() as i64;
        if self.no_fim {
            self.ir_para_o_fim();
        } else {
            self.carregar();
            self.conferir = true;
        }
    }

    /// Um comando em segundo plano terminou. No meio de um turno a nota espera: entre a chamada de uma
    /// ferramenta e a resposta dela, quebraria o histórico.
    pub(super) fn concluiu(&mut self, c: Concluido, cx: &mut Context<Self>) {
        let id = c.sessao.clone();
        if !self.sessoes.iter().any(|s| s.id == id) {
            return; // foi excluída com o comando ainda rodando
        }
        if self.turnos.contains_key(&id) {
            self.notas.entry(id).or_default().push(c);
        } else {
            self.anotar(&id, vec![c], true, cx);
        }
        cx.notify();
    }

    fn anotar(&mut self, id: &str, notas: Vec<Concluido>, retomar: bool, cx: &mut Context<Self>) {
        let mut novas: Vec<ChatMessage> = notas
            .into_iter()
            .map(|c| ChatMessage { name: Some("background_job_done".into()), display_content: Some(c.resumo), ..mensagem("system", c.nota) })
            .collect();
        let vezes = self.continuacoes.entry(id.into()).or_default();
        let retomar = retomar && *vezes < MAX_CONTINUACOES;
        if retomar {
            *vezes += 1;
            novas.push(ChatMessage { display_content: Some(t!("*Continuação automática: o comando em segundo plano terminou.*").into()), ..mensagem("user", CONTINUAR) });
        }
        for m in &novas {
            if let Err(e) = self.banco.acrescentar(id, m) {
                self.aviso = tf!("Não consegui gravar: {e:#}");
                return;
            }
            self.entrou(id);
        }
        if retomar {
            self.iniciar(id.into(), cx);
        }
    }

    pub(super) fn permitir(&mut self, sim: bool, cx: &mut Context<Self>) {
        if let Some(t) = self.turno_atual()
            && let Some(Pedido::Permissao { resposta, .. }) = t.pedido.take()
        {
            let _ = resposta.send(sim);
        }
        cx.notify();
    }

    fn responder(&mut self, texto: String, cx: &mut Context<Self>) {
        if let Some(t) = self.turno_atual()
            && let Some(Pedido::Pergunta { resposta, .. }) = t.pedido.take()
        {
            let _ = resposta.send(texto);
        }
        self.pausar_se_executa();
        cx.notify();
    }

    pub(super) fn mudar_modo(&mut self, modo: ExecutionMode, cx: &mut Context<Self>) {
        let Some(s) = self.sessoes.get_mut(self.atual) else { return };
        self.aviso.clear();
        match self.banco.mudar_modo(&s.id, modo.clone()) {
            Ok(()) => s.config.execution_mode = modo,
            Err(e) => self.aviso = tf!("Não consegui mudar o modo: {e:#}"),
        }
        cx.notify();
    }

    /// O cartão acima da caixa de texto, quando o agente espera uma decisão.
    pub(super) fn cartao_do_pedido(&self, cx: &mut Context<Self>) -> Option<Div> {
        let pedido = self.turnos.get(&self.sessoes.get(self.atual)?.id)?.pedido.as_ref()?;
        let cartao = div().style("background-color: var(--cartao); border: 1px solid var(--acento); border-radius: 10px; padding: 10px 12px; font-size: 14px");
        Some(match pedido {
            Pedido::Permissao { edicao: Some((caminho, diff)), .. } => {
                let (mais, menos) = contar(diff);
                cartao
                    .child(div().style("margin-bottom: 8px").child(t!("O agente quer gravar esta edição:")))
                    .child(cabecalho_da_edicao(caminho, false, mais, menos))
                    .child(div().id("diff-do-pedido").my_2().max_h(px(300.0)).overflow_y_scroll().style("scrollbar-width: thin").child(desenhar_diff(sem_cabecalho(diff))))
                    .child(
                        div().flex().gap_2()
                            .child(botao().id("permitir").style("border-color: var(--acento)").child(t!("Aceitar")).on_click(cx.listener(|t, _, _, cx| t.permitir(true, cx))))
                            .child(botao().id("negar").child(t!("Rejeitar")).on_click(cx.listener(|t, _, _, cx| t.permitir(false, cx)))),
                    )
            }
            Pedido::Permissao { ferramenta, args, .. } => cartao
                .child(div().child(t!("O agente quer usar ")).child(strong().child(ferramenta.clone())))
                .child(
                    div().id("args").my_2().max_h(px(180.0)).overflow_y_scroll().style(MONO).style("font-size: 14px")
                        .style("scrollbar-width: thin; background-color: var(--codigo); border: 1px solid var(--borda); padding: 6px 8px; border-radius: 6px").child(args.clone()),
                )
                .child(
                    div().flex().gap_2()
                        .child(botao().id("permitir").child(t!("Permitir")).on_click(cx.listener(|t, _, _, cx| t.permitir(true, cx))))
                        .child(botao().id("negar").child(t!("Negar")).on_click(cx.listener(|t, _, _, cx| t.permitir(false, cx)))),
                ),
            Pedido::Pergunta { texto, opcoes, .. } => {
                let mut botoes = div().flex().flex_wrap().gap_2().mt_2();
                for (i, o) in opcoes.iter().enumerate() {
                    let valor = o.clone();
                    botoes = botoes.child(botao().id(format!("opcao{i}")).child(o.clone()).on_click(cx.listener(move |t, _, _, cx| t.responder(valor.clone(), cx))));
                }
                cartao.child(div().style("white-space: pre-wrap; overflow-wrap: anywhere").child(texto.clone())).child(botoes)
                    .child(div().mt_1().style("color: var(--suave); font-size: 12px").child(t!("Ou escreva a resposta abaixo e envie.")))
            }
        })
    }
}
