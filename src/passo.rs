//! Um passo do agente na conversa: rótulo, tempo, arquivo e o que entrou e saiu da ferramenta.

use blenderui::prelude::*;
use serde_json::Value;

use crate::agente::ferramentas::{ESCREVEM, LISTA};
use crate::db::Medida;
use crate::markdown::MONO;
use crate::lingua::{Texto, fixo, t, tf};

/// Quantas linhas de um comando e da saída dele aparecem sem expandir.
const LINHAS: usize = 4;
const CORTE: usize = 400;
/// Teto do texto de um passo aberto: uma saída pode passar de 300 mil caracteres.
pub const TETO: usize = 50_000;

/// Um elemento por linha: um diff enorme travaria a tela.
const LINHAS_DO_DIFF: usize = 600;

/// Os nomes amigáveis do Cerne Code (`toolLabels`).
const ROTULOS: [(&str, Texto); 55] = [
    ("web_search", fixo!("Buscou na web")),
    ("web_fetch", fixo!("Leu uma página da web")),
    ("load_skill", fixo!("Carregou uma skill")),
    ("read_skill_details", fixo!("Leu a descrição completa de uma skill")),
    ("search_skills", fixo!("Procurou skills")),
    ("create_skill", fixo!("Criou uma skill")),
    ("improve_skill", fixo!("Melhorou uma skill")),
    ("create_program", fixo!("Criou um programa")),
    ("update_program", fixo!("Atualizou um programa")),
    ("read_program", fixo!("Leu um programa")),
    ("run_program", fixo!("Rodou um programa")),
    ("ask", fixo!("Perguntou algo pra você")),
    ("read_file", fixo!("Leu um arquivo")),
    ("list_dir", fixo!("Listou uma pasta")),
    ("grep", fixo!("Buscou um padrão nos arquivos")),
    ("glob", fixo!("Procurou arquivos pelo nome")),
    ("ast_grep", fixo!("Buscou na estrutura do código")),
    ("run_command", fixo!("Executou um comando")),
    ("check_background_output", fixo!("Conferiu um processo em segundo plano")),
    ("stop_background", fixo!("Encerrou um processo em segundo plano")),
    ("list_background", fixo!("Listou processos em segundo plano")),
    ("write_file", fixo!("Criou/sobrescreveu um arquivo")),
    ("edit_file", fixo!("Editou um arquivo")),
    ("ast_edit", fixo!("Reescreveu estrutura de código")),
    ("task", fixo!("Delegou a um sub-agente")),
    ("verify_completion", fixo!("Verificou a conclusão da tarefa")),
    (LISTA, fixo!("Atualizou a lista de tarefas")),
    ("remember", fixo!("Guardou algo na memória geral")),
    ("update_session_memory", fixo!("Atualizou a memória da sessão")),
    ("generate_image", fixo!("Gerou uma imagem")),
    ("computer_use_screenshot", fixo!("Capturou a tela")),
    ("computer_use_click", fixo!("Clicou na tela")),
    ("computer_use_grid_screenshot", fixo!("Capturou a tela com grade numerada")),
    ("computer_use_grid_click", fixo!("Clicou numa célula da grade")),
    ("computer_use_grid_move", fixo!("Moveu o mouse para uma célula da grade")),
    ("computer_use_type_text", fixo!("Digitou texto na tela")),
    ("computer_use_press_key", fixo!("Pressionou tecla")),
    ("computer_use_list_windows", fixo!("Listou janelas abertas")),
    ("computer_use_focus_window", fixo!("Trouxe uma janela pro primeiro plano")),
    ("computer_use_scroll", fixo!("Rolou a tela")),
    ("computer_use_authorize", fixo!("Autorizou aplicação")),
    ("computer_use_snapshot", fixo!("Leu árvore de acessibilidade")),
    ("computer_use_find", fixo!("Buscou elemento (AX)")),
    ("computer_use_get", fixo!("Leu propriedades do elemento")),
    ("computer_use_element_action", fixo!("Agiu em elemento (AX)")),
    ("computer_use_wait", fixo!("Esperou elemento")),
    ("computer_use_window", fixo!("Operou janela")),
    ("computer_use_list_apps", fixo!("Listou aplicativos")),
    ("computer_use_list_displays", fixo!("Listou monitores")),
    ("computer_use_launch", fixo!("Abriu aplicativo")),
    ("computer_use_close_app", fixo!("Fechou aplicativo")),
    ("create_excel", fixo!("Criou planilha Excel")),
    ("create_word", fixo!("Criou documento Word")),
    ("create_pdf", fixo!("Criou documento PDF")),
    ("create_pptx", fixo!("Criou apresentação PowerPoint")),
];

const COM_ARQUIVO: [&str; 7] = ["read_file", "write_file", "edit_file", "ast_edit", "ast_grep", "list_dir", "grep"];

fn rotulo(ferramenta: &str) -> String {
    if let Some((_, r)) = ROTULOS.iter().find(|r| r.0 == ferramenta) {
        return r.t().into();
    }
    match ferramenta.strip_prefix("mcp__").and_then(|r| r.split_once("__")) {
        Some((_, nome)) => tf!("Chamou ferramenta MCP: {nome}"),
        None => tf!("Executou {ferramenta}"),
    }
}

/// `1m 5s`, como no Cerne Code.
pub fn tempo(ms: u64) -> String {
    let s = ms / 1000;
    let (d, h, m, s) = (s / 86_400, s % 86_400 / 3_600, s % 3_600 / 60, s % 60);
    match (d, h, m) {
        (0, 0, 0) => format!("{s}s"),
        (0, 0, _) => format!("{m}m {s}s"),
        (0, ..) => format!("{h}h {m}m {s}s"),
        _ => format!("{d}d {h}h {m}m {s}s"),
    }
}

/// Linhas acrescentadas e removidas de um diff unificado.
pub fn contar(diff: &str) -> (u32, u32) {
    let n = |sinal: char, cabecalho: &str| diff.lines().filter(|l| l.starts_with(sinal) && !l.starts_with(cabecalho)).count() as u32;
    (n('+', "+++"), n('-', "---"))
}

pub struct Passo {
    ferramenta: String,
    arquivo: Option<String>,
    /// Os itens de `todo_list`: (estado, texto).
    tarefas: Vec<(String, String)>,
    pub medida: Medida,
    entrada: String,
    /// `None`: ainda não respondeu.
    saida: Option<String>,
    pub aberto: bool,
    /// Caracteres de fora e, quando dá para saber, quantas linhas são.
    pub faltam: i64,
    pub linhas: Option<usize>,
}

impl Passo {
    /// `saida`: o texto que veio do banco e o tamanho dele inteiro.
    pub fn novo(ferramenta: &str, argumentos: &str, saida: Option<(&str, i64)>, medida: Medida, aberto: bool) -> Self {
        let args: Value = serde_json::from_str(argumentos).unwrap_or_default();
        let arquivo = args["path"].as_str().filter(|p| COM_ARQUIVO.contains(&ferramenta) && !p.is_empty()).map(Into::into);
        let tarefas = if ferramenta == LISTA {
            let item = |t: &Value| Some((t["status"].as_str()?.to_string(), t["content"].as_str()?.to_string()));
            args["todos"].as_array().into_iter().flatten().filter_map(item).collect()
        } else {
            Vec::new()
        };
        let inteiro = aberto || ferramenta != "run_command";
        let a = cortar(&entrada(argumentos), None, inteiro);
        let b = saida.map(|(t, total)| cortar(t, Some(total), inteiro));
        let (faltam, linhas) = b.as_ref().map_or((0, Some(0)), |b| (b.1, b.2));
        Self {
            ferramenta: ferramenta.into(),
            arquivo,
            tarefas,
            medida,
            entrada: a.0,
            saida: b.map(|b| b.0),
            aberto,
            faltam: a.1 + faltam,
            linhas: a.2.zip(linhas).map(|(a, b)| a + b),
        }
    }

    /// Os comandos já aparecem com o IN e o OUT; os outros passos abrem ao clicar.
    pub fn comando(&self) -> bool {
        self.ferramenta == "run_command"
    }

    /// `ligar` recebe a linha do título, que abre e fecha o passo. `ha`: há quanto tempo ele está rodando.
    pub fn desenhar(&self, ligar: impl FnOnce(Div) -> Div, ha: Option<&str>) -> Div {
        let (marca, cor) = match &self.saida {
            None => ("●", "ambar"),
            Some(_) if self.medida.falhou => ("✕", "vermelho"),
            Some(_) => ("✓", "verde"),
        };
        let pequeno = |t: String| div().flex_shrink_0().style("font-family: monospace; font-size: 12px").child(t);
        let mut titulo = div().flex().items_center().gap(px(7.0)).style("border-radius: 6px; padding: 3px 4px; color: var(--suave); font-size: 14px; line-height: 20px; user-select: none")
            .child(div().w(px(14.0)).flex_shrink_0().style(format!("color: var(--{cor}); font-size: 13px; text-align: center")).child(marca));
        // menos de um segundo não diz nada
        let demorou = self.medida.ms.filter(|ms| *ms >= 1000).map(tempo).or(ha.map(Into::into));
        titulo = titulo.children(demorou.map(|t| pequeno(format!("({t})")))).child(div().style("white-space: nowrap; overflow: hidden; text-overflow: ellipsis; min-width: 0").child(rotulo(&self.ferramenta)));
        if let Some(a) = &self.arquivo {
            let nome = a.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(a).to_string();
            titulo = titulo.child(
                div().attr("title", a.clone()).min_w(px(0.0)).max_w(px(260.0))
                    .style("background-color: var(--cartao); border: 1px solid var(--borda); border-radius: 4px; padding: 0 12px 0 6px; color: var(--texto); font-family: monospace; font-size: 12px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis")
                    .child(nome),
            );
        }
        if self.medida.mais > 0 {
            titulo = titulo.child(pequeno(format!("+{}", self.medida.mais)).style("color: var(--verde); font-weight: 600"));
        }
        if self.medida.menos > 0 {
            titulo = titulo.child(pequeno(format!("-{}", self.medida.menos)).style("color: var(--vermelho); font-weight: 600"));
        }
        if !self.comando() {
            titulo = ligar(titulo.cursor_pointer().child(div().flex_1()).child(div().flex_shrink_0().style("font-size: 15px").child(if self.aberto { "−" } else { "+" })));
        }
        let mut corpo = div().child(titulo);
        if self.comando() || self.aberto {
            corpo = corpo.child(self.detalhe());
        }
        if !self.tarefas.is_empty() {
            corpo = corpo.child(self.lista());
        }
        corpo
    }

    fn detalhe(&self) -> Div {
        let cartao = div().style("margin: 4px 0 4px 25px; background-color: var(--cartao); border: 1px solid var(--borda); border-radius: 8px; padding: 8px 12px; font-size: 13px");
        if let Some((nota, diff)) = self.saida.as_deref().filter(|_| ESCREVEM.contains(&self.ferramenta.as_str())).and_then(|s| s.split_once("Diff:\n")) {
            return cartao.child(div().style("color: var(--suave); margin-bottom: 6px").child(nota.trim_end().to_string())).child(desenhar_diff(diff));
        }
        let bloco = |nome: &str, texto: &str, dica: &str, primeiro: bool| {
            let vazio = texto.is_empty();
            div().style(if primeiro { "" } else { "margin-top: 8px" })
                .child(div().style("color: var(--suave); font-size: 11px; font-weight: 700; line-height: 16px; margin-bottom: 2px; user-select: none").child(nome.to_string()))
                .child(div().style(MONO).style(format!("font-size: 13px; line-height: 1.5; background-color: var(--codigo); border: 1px solid var(--borda); border-radius: 6px; padding: 6px 20px 6px 9px; color: var(--{})", if vazio { "suave" } else { "texto" }))
                    .child(if vazio { dica.to_string() } else { texto.to_string() }))
        };
        cartao
            .child(bloco("IN", &self.entrada, t!("sem argumentos"), true))
            .child(bloco("OUT", self.saida.as_deref().unwrap_or_default(), if self.saida.is_some() { t!("sem saída") } else { t!("Processando…") }, false))
    }

    fn lista(&self) -> Div {
        let mut cartao = div().style("margin: 6px 0; background-color: var(--cartao); border: 1px solid var(--borda); border-radius: 10px; padding: 10px 14px; font-size: 14px; line-height: 1.5")
            .child(div().style("font-weight: 600; margin-bottom: 4px").child(t!("Lista de tarefas")));
        for (estado, texto) in &self.tarefas {
            let (marca, cor, estilo) = match estado.as_str() {
                "completed" => ("✓", "verde", "color: var(--suave); text-decoration: line-through"),
                "in_progress" => ("●", "acento", "font-weight: 500"),
                _ => ("○", "suave", "color: var(--suave)"),
            };
            cartao = cartao.child(
                div().flex().gap(px(8.0)).style("padding: 3px 0")
                    .child(div().w(px(16.0)).flex_shrink_0().style(format!("color: var(--{cor}); text-align: center")).child(marca))
                    .child(div().flex_1().min_w(px(0.0)).style(estilo).child(texto.clone())),
            );
        }
        cartao
    }
}

pub fn desenhar_diff(diff: &str) -> Div {
    let mut caixa = div().style(MONO).style("font-size: 13px; line-height: 1.5; background-color: var(--codigo); border: 1px solid var(--borda); border-radius: 6px; padding: 4px 0; overflow: hidden");
    let total = diff.trim_end().lines().count();
    for l in diff.trim_end().lines().take(LINHAS_DO_DIFF) {
        let estilo = match l.as_bytes() {
            [b'+', b'+', b'+', ..] | [b'-', b'-', b'-', ..] => "color: var(--suave)",
            [b'\\', ..] => "color: var(--suave)",
            [b'@', b'@', ..] => "color: var(--roxo)",
            [b'+', ..] => "color: var(--verde); background-color: var(--mais)",
            [b'-', ..] => "color: var(--vermelho); background-color: var(--menos)",
            _ => "color: var(--texto)",
        };
        // sem texto a linha não teria altura
        caixa = caixa.child(div().style("padding: 0 20px 0 9px").style(estilo).child(if l.is_empty() { "\u{a0}".to_string() } else { l.to_string() }));
    }
    if total > LINHAS_DO_DIFF {
        caixa = caixa.child(div().style("padding: 4px 9px; color: var(--suave)").child(tf!("… mais {} linhas", total - LINHAS_DO_DIFF)));
    }
    caixa
}

pub fn limpar(t: &str) -> String {
    t.replace('\r', "").replace('\t', "    ").trim_end().to_string()
}

/// O começo de `texto`, quantos caracteres ficaram de fora e quantas linhas são (`None` se o banco não
/// mandou tudo). `total`: o tamanho no banco.
fn cortar(texto: &str, total: Option<i64>, inteiro: bool) -> (String, i64, Option<usize>) {
    let tem = texto.chars().count() as i64;
    let fora = total.map_or(0, |t| (t - tem).max(0));
    // uma quebra de linha no fim não vale um "mostrar mais"
    let texto = if fora == 0 { texto.trim_end() } else { texto };
    let mostrado: String = if inteiro {
        texto.chars().take(TETO).collect()
    } else {
        let fim = texto.match_indices('\n').nth(LINHAS - 1).map_or(texto.len(), |(i, _)| i);
        texto[..fim].chars().take(CORTE).collect()
    };
    let faltam = fora + texto.chars().count() as i64 - mostrado.chars().count() as i64;
    let linhas = (fora == 0).then(|| texto.lines().count().saturating_sub(mostrado.lines().count()));
    (limpar(&mostrado), faltam, linhas)
}

/// Os argumentos para ler: o comando primeiro e puro, o resto como `nome: valor`.
fn entrada(argumentos: &str) -> String {
    let Ok(Value::Object(campos)) = serde_json::from_str(argumentos) else { return argumentos.trim().into() };
    let valor = |v: &Value| v.as_str().map_or_else(|| v.to_string(), Into::into);
    let comando = campos.get("command").map(valor);
    comando.into_iter().chain(campos.iter().filter(|c| c.0 != "command").map(|(k, v)| format!("{k}: {}", valor(v)))).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn comando_mostra_quatro_linhas_e_conta_o_resto() {
        let args = r#"{"cwd":"/x","command":"ls\npwd"}"#;
        let p = |saida: &str, aberto| Passo::novo("run_command", args, Some((saida, saida.chars().count() as i64)), Medida::default(), aberto);
        let curto = p("1\n2\n3\n4\n", false);
        assert_eq!((curto.entrada.as_str(), curto.saida.as_deref(), curto.faltam), ("ls\npwd\ncwd: /x", Some("1\n2\n3\n4"), 0));
        let longo = p("1\n2\n3\n4\n5\n6", false);
        assert_eq!((longo.saida.as_deref(), longo.faltam, longo.linhas), (Some("1\n2\n3\n4"), 4, Some(2)));
        assert_eq!(p("1\n2\n3\n4\n5\n6", true).faltam, 0);
        // só parte veio do banco: não dá para saber quantas linhas faltam
        assert_eq!(Passo::novo("run_command", args, Some(("çç", 10)), Medida::default(), false).linhas, None);
        assert_eq!(entrada("não é json"), "não é json");
    }

    #[test]
    fn rotulos_tempos_diff_e_tarefas_como_no_cerne() {
        assert_eq!(rotulo("read_file"), "Leu um arquivo");
        assert_eq!(rotulo("mcp__github__criar__issue"), "Chamou ferramenta MCP: criar__issue");
        assert_eq!(rotulo("outra"), "Executou outra");
        assert_eq!([999, 65_000, 3_600_000, 90_061_000].map(tempo), ["0s", "1m 5s", "1h 0m 0s", "1d 1h 1m 1s"]);
        assert_eq!(contar("--- a\n+++ b\n@@ -1 +1,2 @@\n-x\n+y\n+z\n"), (2, 1));
        let p = Passo::novo(LISTA, r#"{"todos":[{"content":"Ação","status":"completed"},{"content":"sem estado"}]}"#, None, Medida::default(), false);
        assert_eq!(p.tarefas, [("completed".to_string(), "Ação".to_string())]);
    }
}
