//! O painel da fila de tarefas: o arquivo, o andamento de cada item e a memória da sessão.

use std::path::{Path, PathBuf};

use super::agente::Turno;
use super::paineis::{botao, campo, coluna, lista, nota, opcao, titulo};
use super::escolher::Alvo;
use super::*;
use crate::agente::fila::{self, Fila, Item};
use crate::lingua::{Texto, fixo, t, tf};
use tokio::sync::Notify;

/// Caracteres da descrição de cada item na lista.
const RESUMO_ITEM: usize = 160;

const HISTORICO: [(bool, Texto, Texto); 2] = [
    (false, fixo!("Manter o histórico entre as tarefas"), fixo!("O modelo continua vendo a conversa das tarefas anteriores, até onde couber no contexto da sessão.")),
    (true, fixo!("Reiniciar ctx na fila"), fixo!("A cada novo item da fila, o modelo começa sem a conversa dos itens anteriores. O chat continua completo na tela. Desliga o Ctx fixo deslizante.")),
];

pub(super) fn caminho(texto: &str) -> std::result::Result<PathBuf, String> {
    let texto = texto.trim();
    if texto.is_empty() {
        return Err(t!("Informe o caminho do arquivo JSON antes de iniciar.").into());
    }
    let caminho = match texto.strip_prefix("~/") {
        Some(resto) => dirs::home_dir().unwrap_or_default().join(resto),
        None => texto.into(),
    };
    if caminho.is_absolute() { Ok(caminho) } else { Err(t!("Escreva o caminho completo do arquivo, começando com / ou ~/.").into()) }
}

impl Tela {
    pub(super) fn abrir_fila(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(s) = self.sessoes.get(self.atual) else { return };
        self.form.fila_caminho = s.config.plain_queue_path.clone().unwrap_or_default();
        self.form.fila_limpar = s.config.fixed_context.clear_per_item;
        self.ler_fila();
    }

    /// Relê do disco os itens e a memória que o painel mostra.
    pub(super) fn ler_fila(&mut self) {
        let Some(s) = self.sessoes.get(self.atual) else { return };
        self.form.memoria = self.banco.memoria(&s.id).unwrap_or_default();
        let lida = s.config.plain_queue_path.as_ref().map(|c| Fila::ler(Path::new(c))).transpose();
        (self.form.fila_itens, self.form.fila_erro) = match lida {
            Ok(f) => (f.map(|f| f.itens()).unwrap_or_default(), String::new()),
            Err(e) => (Vec::new(), format!("{e:#}")),
        };
    }

    /// Grava o caminho e a escolha do histórico. `false`: algo impede, e o aviso diz o quê.
    pub(super) fn salvar_fila(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        let Some(s) = self.sessoes.get(self.atual) else { return false };
        let r = caminho(&self.form.fila_caminho).and_then(|c| {
            Fila::ler(&c).map_err(|e| format!("{e:#}"))?;
            let c = c.display().to_string();
            self.banco.mudar_fila(&s.id, &c, self.form.fila_limpar).map_err(|e| tf!("Não consegui salvar: {e:#}"))?;
            Ok(c)
        });
        match r {
            Ok(c) => {
                self.form.fila_caminho = c;
                self.aviso.clear();
                self.recarregar_sessoes();
                self.ler_fila();
                true
            }
            Err(e) => {
                self.aviso = e;
                false
            }
        }
    }

    pub(super) fn iniciar_fila(&mut self, cx: &mut Context<Self>) {
        if self.turno_atual().is_some() {
            self.aviso = t!("Espere o turno terminar para iniciar a fila.").into();
            return cx.notify();
        }
        if !self.salvar_fila(cx) {
            return;
        }
        let Some(s) = self.sessoes.get(self.atual) else { return };
        // sem YOLO a fila pararia em cada permissão
        if s.config.execution_mode != ExecutionMode::Yolo {
            let falta = if s.config.pastas().is_empty() { t!("adicione uma pasta em Pastas e troque na aba Modo") } else { t!("troque na aba Modo") };
            return self.aviso = tf!("A fila exige o modo YOLO nesta sessão: {falta}.");
        }
        if !self.tem_modelo() {
            return self.pedir_modelo(cx);
        }
        let id = s.id.clone();
        self.fechar_painel(cx);
        self.ir_para_o_fim();
        self.continuacoes.remove(&id);
        let parar = Arc::new(Notify::new());
        self.turnos.insert(id.clone(), Turno::novo(parar.clone(), t!("Iniciando a fila…")));
        let avisar = self.avisar(&id, cx);
        self.fios.spawn(fila::rodar(self.amb.clone(), id, avisar, parar));
    }

    pub(super) fn painel_fila(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.form;
        let sessao = self.sessoes.get(self.atual);
        let rodando = sessao.is_some_and(|s| self.turnos.contains_key(&s.id));
        let mut corpo = coluna()
            .child(titulo(t!("Fila de tarefas")))
            .child(nota(t!("Cada item \"fazer\" do arquivo é executado, confirmado e marcado como \"testar\" nesse mesmo arquivo. O que importa vai para a memória da sessão antes do próximo item. Se um item não for confirmado, a fila para nele.")))
            .child(
                div().flex().gap_3().items_end()
                    .child(campo("fila-caminho", t!("Caminho do arquivo JSON"), &f.fila_caminho, false, cx, |f| &mut f.fila_caminho))
                    .child(botao().id("fila-escolher").child(t!("Escolher arquivo…")).on_click(cx.listener(|t, _, _, cx| t.escolher(Alvo::Fila, cx)))),
            )
            .child(nota(t!("Formato: {\"tarefas\": [{\"id\": 1, \"descricao\": \"...\", \"status\": \"fazer\"}]}")));
        for (limpar, nome, ajuda) in HISTORICO {
            corpo = corpo.child(
                opcao(if limpar { "fila-reiniciar" } else { "fila-manter" }, limpar == f.fila_limpar, nome.t(), ajuda.t())
                    .on_click(cx.listener(move |t, _, _, cx| {
                        t.form.fila_limpar = limpar;
                        cx.notify();
                    })),
            );
        }
        if let Some(s) = sessao {
            corpo = corpo.child(nota(&tf!("Contexto desta sessão: {}. Para mudar, use o botão do ctx, na caixa de texto.", contexto::descricao(&s.config.fixed_context))));
        }
        let acao = if rodando {
            botao().id("fila-parar").child(t!("Parar")).on_click(cx.listener(|t, _, _, cx| t.parar(cx)))
        } else {
            botao().id("fila-iniciar").child(t!("Iniciar fila")).on_click(cx.listener(|t, _, _, cx| t.iniciar_fila(cx)))
        };
        corpo = corpo.child(
            div().flex().gap_3()
                .child(acao)
                .child(botao().id("fila-salvar").child(t!("Salvar")).on_click(cx.listener(|t, _, _, cx| {
                    t.salvar_fila(cx);
                }))),
        );
        if !f.fila_erro.is_empty() {
            corpo = corpo.child(div().style("color: var(--vermelho); overflow-wrap: anywhere").child(f.fila_erro.clone()));
        }
        if !f.fila_itens.is_empty() {
            let faltam = f.fila_itens.iter().filter(|i| i.status == "fazer").count();
            corpo = corpo.child(titulo(&tf!("Tarefas ({faltam} por fazer de {})", f.fila_itens.len()))).child(lista().children(f.fila_itens.iter().map(linha)));
        }
        corpo = corpo.child(titulo(t!("Memória da sessão"))).child(nota(t!("Só desta sessão. Vai inteira para o modelo em todo turno e nunca é compactada. Para editar, use a aba Memória.")));
        if f.memoria.trim().is_empty() {
            return corpo.child(nota(t!("Vazia ainda. O modelo registra aqui o que importa.")));
        }
        corpo.child(div().style("background-color: var(--cartao); border: 1px solid var(--borda); border-radius: 8px; padding: 8px 18px").children(crate::markdown::desenhar(&crate::markdown::ler(&f.memoria))))
    }
}

fn linha(item: &Item) -> Div {
    let cor = match item.status.as_str() {
        "fazer" => "var(--acento)",
        "testar" => "var(--ambar)",
        "pronto" => "var(--verde)",
        "bloqueada" => "var(--vermelho)",
        _ => "var(--suave)",
    };
    let mut texto: String = item.texto.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((corte, _)) = texto.char_indices().nth(RESUMO_ITEM) {
        texto.truncate(corte);
        texto.push('…');
    }
    div().flex().gap_3().style("background-color: var(--cartao); border-radius: 8px; padding: 12px 16px")
        .child(div().w(px(64.0)).flex_shrink_0().style(format!("color: {cor}")).child(item.status.clone()))
        .child(div().flex_1().min_w(px(0.0)).style("overflow-wrap: anywhere; padding-right: 12px").child(format!("{}. {texto}", item.id)))
}
