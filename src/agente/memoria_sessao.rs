//! A memória da sessão: vale só para ela, vai inteira no prompt de todo turno e a compactação não a toca.
//! Copiada do Cerne Code (`sessions.rs` e `agent/plain_queue.rs`); aqui fica na coluna `session.memoria`.

use anyhow::Result;
use serde_json::json;

use crate::models::{ToolFunctionSpec, ToolSpec};

/// Teto da memória da sessão quando é o AGENTE quem grava (`update_session_memory`).
/// Ela vai inteira no prompt de todo turno e, a cada reescrita completa, o modelo gera o
/// arquivo todo de novo: uma memória de 30 KB custa uns 4 minutos por gravação num modelo
/// local. A edição manual pelo usuário não tem esse limite.
pub const SESSION_MEMORY_MAX_BYTES: usize = 12_000;

/// Seção onde o modo "acrescentar" grava. Quando o arquivo passa do limite, as linhas mais
/// antigas DESTA seção são apagadas sozinhas; as demais seções (o mapa do projeto) só mudam
/// quando o modelo manda.
const SESSION_MEMORY_LOG_SECTION: &str = "Estado recente";

/// Como o agente quer alterar a memória.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryMode {
    /// Reescreve o arquivo inteiro (padrão).
    Replace,
    /// Acrescenta linhas na seção "Estado recente".
    Append,
    /// Troca só o corpo de uma seção `## título`.
    ReplaceSection,
}

impl MemoryMode {
    /// Aceita "acrescentar", "trocar_secao" (também "trocar seção"); qualquer outra coisa,
    /// ou ausente, é "substituir".
    pub fn parse(modo: Option<&str>) -> Self {
        let normal = modo
            .unwrap_or("")
            .trim()
            .to_lowercase()
            .replace('ç', "c")
            .replace('ã', "a")
            .replace(' ', "_");
        match normal.as_str() {
            "acrescentar" => Self::Append,
            "trocar_secao" => Self::ReplaceSection,
            _ => Self::Replace,
        }
    }
}

/// Título de uma linha `## título` (só nível 2); `None` para qualquer outra linha.
fn memory_heading(line: &str) -> Option<&str> {
    line.trim_end().strip_prefix("## ").map(str::trim)
}

/// Título limpo, sem `#` nem espaços nas pontas.
fn memory_title(secao: &str) -> &str {
    secao.trim().trim_start_matches('#').trim()
}

/// Faixa `[início, fim)` de linhas da seção `titulo` (o início é a linha do título).
fn memory_section(lines: &[&str], titulo: &str) -> Option<(usize, usize)> {
    let start = lines
        .iter()
        .position(|l| memory_heading(l).is_some_and(|t| t.eq_ignore_ascii_case(titulo)))?;
    let end = lines[start + 1..]
        .iter()
        .position(|l| memory_heading(l).is_some())
        .map_or(lines.len(), |p| start + 1 + p);
    Some((start, end))
}

/// Troca o corpo da seção `secao`; se ela não existir, cria no fim do arquivo.
fn memory_replace_section(texto: &str, secao: &str, corpo: &str) -> String {
    let titulo = memory_title(secao);
    let mut corpo_linhas: Vec<&str> = corpo.trim().lines().collect();
    // Se o modelo repetiu o título da seção na primeira linha do corpo, ignora.
    if corpo_linhas
        .first()
        .and_then(|l| memory_heading(l))
        .is_some_and(|t| t.eq_ignore_ascii_case(titulo))
    {
        corpo_linhas.remove(0);
    }
    let lines: Vec<&str> = texto.lines().collect();
    let mut out: Vec<String> = Vec::new();
    match memory_section(&lines, titulo) {
        Some((start, end)) => {
            out.extend(lines[..start].iter().map(|l| l.to_string()));
            out.push(lines[start].to_string());
            out.extend(corpo_linhas.iter().map(|l| l.to_string()));
            if end < lines.len() {
                out.push(String::new());
                out.extend(lines[end..].iter().map(|l| l.to_string()));
            }
        }
        None => {
            out.extend(lines.iter().map(|l| l.to_string()));
            if !texto.trim().is_empty() {
                out.push(String::new());
            }
            out.push(format!("## {titulo}"));
            out.extend(corpo_linhas.iter().map(|l| l.to_string()));
        }
    }
    out.join("\n").trim_end().to_string()
}

/// Acrescenta `linhas` no fim da seção "Estado recente" (cria a seção se faltar).
fn memory_append(texto: &str, linhas: &str) -> String {
    let novas: Vec<&str> = linhas.trim().lines().collect();
    let lines: Vec<&str> = texto.lines().collect();
    let mut out: Vec<String> = Vec::new();
    match memory_section(&lines, SESSION_MEMORY_LOG_SECTION) {
        Some((_, end)) => {
            // Entra antes das linhas em branco que separam esta seção da próxima.
            let mut ponto = end;
            while ponto > 0 && lines[ponto - 1].trim().is_empty() {
                ponto -= 1;
            }
            out.extend(lines[..ponto].iter().map(|l| l.to_string()));
            out.extend(novas.iter().map(|l| l.to_string()));
            out.extend(lines[ponto..].iter().map(|l| l.to_string()));
        }
        None => {
            out.extend(lines.iter().map(|l| l.to_string()));
            if !texto.trim().is_empty() {
                out.push(String::new());
            }
            out.push(format!("## {SESSION_MEMORY_LOG_SECTION}"));
            out.extend(novas.iter().map(|l| l.to_string()));
        }
    }
    out.join("\n").trim_end().to_string()
}

/// Apaga as linhas mais antigas de "Estado recente" até o texto caber em `max` bytes, sem
/// tocar nas `protegidas` últimas linhas não vazias da seção (as que acabaram de ser
/// acrescentadas). `None` se não der para caber só apagando linhas antigas. Devolve o texto
/// e quantas linhas foram apagadas.
fn memory_trim_log(texto: &str, max: usize, protegidas: usize) -> Option<(String, usize)> {
    let mut lines: Vec<String> = texto.lines().map(|l| l.to_string()).collect();
    let mut removidas = 0;
    loop {
        let atual = lines.join("\n");
        if atual.len() <= max {
            return Some((atual, removidas));
        }
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let (start, end) = memory_section(&refs, SESSION_MEMORY_LOG_SECTION)?;
        let nao_vazias: Vec<usize> = (start + 1..end).filter(|&i| !lines[i].trim().is_empty()).collect();
        if nao_vazias.len() <= protegidas {
            return None;
        }
        lines.remove(nao_vazias[0]);
        removidas += 1;
    }
}

/// Cabe no limite? Se não, tenta apagar linhas antigas de "Estado recente".
fn memory_fit(novo: String, protegidas: usize) -> Result<(String, usize)> {
    if novo.len() <= SESSION_MEMORY_MAX_BYTES {
        return Ok((novo, 0));
    }
    let tamanho = novo.len();
    memory_trim_log(&novo, SESSION_MEMORY_MAX_BYTES, protegidas).ok_or_else(|| {
        anyhow::anyhow!(
            "a memória ficaria com {tamanho} bytes e o limite é {SESSION_MEMORY_MAX_BYTES}, mesmo apagando as linhas antigas de \"{SESSION_MEMORY_LOG_SECTION}\". Nada foi gravado. Enxugue o que está grande: use modo \"trocar_secao\" (campo `secao`) para resumir uma seção, ou \"substituir\" com a memória COMPLETA mais curta. Mantenha o mapa do projeto compacto e não registre o que o código ou o git já mostram."
        )
    })
}

/// Igual ao do Cerne Code: não alterar.
/// Instruções da memória da sessão. Entra em TODAS as sessões que têm memória
/// ou a ferramenta, independente da fila.
const MEMORY_PROMPT: &str = "## Memória da sessão\n\
Abaixo está a memória desta sessão, inteira. Ela vale só para esta sessão e nunca é compactada. \
Para alterá-la use `update_session_memory` com o conteúdo COMPLETO (substitui o arquivo inteiro), \
mantendo o que já estava lá. Registre só o que ajuda as próximas vezes nesta sessão: decisões, \
caminhos de arquivos, comandos que funcionaram e erros a não repetir.";

/// Igual ao do Cerne Code: não alterar.
/// Memória com o Ctx fixo ativo: tem limite de tamanho, seções e gravação barata.
const MEMORY_PROMPT_CTX_FIXO: &str = "## Memória da sessão\n\
Abaixo está a memória desta sessão, inteira. Ela vale só para esta sessão e nunca é compactada. \
Ela é enviada em todo turno e tem limite de tamanho, então mantenha-a curta e organizada em seções `## Título`.\n\
Para alterá-la use `update_session_memory`:\n\
- modo \"trocar_secao\" (campo `secao`): atualiza só uma seção do mapa do projeto (arquivos, assinaturas, decisões), sem reescrever o resto. Use quando algo do mapa mudou.\n\
- modo \"acrescentar\": adiciona 1 linha curta ao fim da seção \"Estado recente\". Quando o limite enche, as linhas mais antigas dessa seção são apagadas sozinhas.\n\
- modo \"substituir\": reescreve o arquivo inteiro. Use só para reorganizar ou enxugar.\n\
Registre só o que ajuda as próximas vezes nesta sessão. Não registre o que o código ou o git já mostram. \
Se uma regra da memória contradiz as instruções da fila, siga as da fila e remova essa regra na próxima gravação.";

pub const MEMORY_TOOL: &str = "update_session_memory";

/// Ferramenta que altera a memória da sessão. Sem o Ctx fixo ela é a de sempre (reescreve o
/// arquivo inteiro, sem limite); com o Ctx fixo ativo ganha os modos "acrescentar" e
/// "trocar_secao", e o tamanho passa a ser limitado (ver [`SESSION_MEMORY_MAX_BYTES`]).
pub fn tool_specs(ctx_fixo: bool) -> Vec<ToolSpec> {
    let (description, parameters) = if ctx_fixo {
        (
            "Altera a memória desta sessão, que tem limite de tamanho e é organizada em seções \
`## Título`. Modo \"trocar_secao\" (com `secao`): troca só o corpo de uma seção, para atualizar o mapa do \
projeto. Modo \"acrescentar\": adiciona 1 linha curta à seção \"Estado recente\" (as mais antigas somem \
sozinhas quando enche). Modo \"substituir\" (padrão): reescreve o arquivo inteiro, então `conteudo` deve ser \
a memória COMPLETA e resumida; use só para reorganizar ou enxugar.",
            json!({
                "type": "object",
                "properties": {
                    "conteudo": { "type": "string", "description": "A linha a acrescentar, o novo corpo da seção, ou a memória COMPLETA, conforme o modo" },
                    "modo": { "type": "string", "enum": ["acrescentar", "trocar_secao", "substituir"], "description": "acrescentar = linha em 'Estado recente'; trocar_secao = troca o corpo de uma seção; substituir = reescreve tudo (padrão)" },
                    "secao": { "type": "string", "description": "Título da seção (sem ##). Obrigatório no modo trocar_secao" }
                },
                "required": ["conteudo"]
            }),
        )
    } else {
        (
            "SUBSTITUI o conteúdo inteiro da memória desta sessão. Use só para registrar \
fatos úteis para as próximas tarefas desta mesma sessão. Inclua o conteúdo antigo que ainda vale, \
porque o arquivo é reescrito por completo.",
            json!({
                "type": "object",
                "properties": {
                    "conteudo": { "type": "string", "description": "Conteúdo COMPLETO da memória da sessão" }
                },
                "required": ["conteudo"]
            }),
        )
    };
    vec![ToolSpec {
        kind: "function".to_string(),
        function: ToolFunctionSpec {
            name: MEMORY_TOOL.to_string(),
            description: description.to_string(),
            parameters,
        },
    }]
}

/// O bloco do prompt de sistema. Com o Ctx fixo ele descreve o limite, as seções e os modos.
pub fn prompt(memoria: &str, ctx_fixo: bool) -> String {
    let conteudo = if memoria.trim().is_empty() { "(vazia)" } else { memoria };
    if !ctx_fixo {
        return format!("\n\n{MEMORY_PROMPT}\n\n<memoria_da_sessao>\n{conteudo}\n</memoria_da_sessao>");
    }
    format!(
        "\n\n{MEMORY_PROMPT_CTX_FIXO}\nTamanho atual: {} de {} bytes.\n\n<memoria_da_sessao>\n{conteudo}\n</memoria_da_sessao>",
        memoria.len(),
        SESSION_MEMORY_MAX_BYTES
    )
}

/// Executa a ferramenta: devolve a memória nova e o que dizer ao modelo.
pub fn executar(atual: &str, args: &serde_json::Value, ctx_fixo: bool) -> Result<(String, String)> {
    let conteudo = args["conteudo"].as_str().ok_or_else(|| anyhow::anyhow!("conteudo obrigatorio"))?;
    if !ctx_fixo {
        return Ok((conteudo.into(), "memória da sessão atualizada; ela vai aparecer inteira no próximo turno.".into()));
    }
    let (nova, apagadas) = alterar(atual, conteudo, MemoryMode::parse(args["modo"].as_str()), args["secao"].as_str())?;
    let apagadas = if apagadas > 0 { format!("; {apagadas} linha(s) antiga(s) de \"{SESSION_MEMORY_LOG_SECTION}\" foram apagadas para caber") } else { String::new() };
    let aviso = format!("memória da sessão atualizada ({} de {SESSION_MEMORY_MAX_BYTES} bytes){apagadas}; ela vai aparecer inteira no próximo turno.", nova.len());
    Ok((nova, aviso))
}

/// A memória alterada e quantas linhas antigas saíram para ela caber. Recusa o que não couber.
fn alterar(atual: &str, conteudo: &str, modo: MemoryMode, secao: Option<&str>) -> Result<(String, usize)> {
    if conteudo.trim().is_empty() {
        return Err(anyhow::anyhow!("conteudo vazio: nada foi gravado"));
    }
    match modo {
        MemoryMode::Replace => {
            if conteudo.len() > SESSION_MEMORY_MAX_BYTES {
                return Err(anyhow::anyhow!(
                    "a memória ficaria com {} bytes e o limite é {SESSION_MEMORY_MAX_BYTES}. Nada foi gravado. Chame de novo com modo \"substituir\" e a memória COMPLETA mais curta: mantenha só o mapa do projeto, decisões, comandos que funcionaram e erros a não repetir; apague o histórico de tarefas e o que o código ou o git já mostram.",
                    conteudo.len()
                ));
            }
            Ok((conteudo.to_string(), 0))
        }
        MemoryMode::ReplaceSection => {
            let titulo = secao.map(memory_title).filter(|s| !s.is_empty()).ok_or_else(|| {
                anyhow::anyhow!("o modo \"trocar_secao\" precisa do campo `secao` (o título, sem os ##). Nada foi gravado.")
            })?;
            memory_fit(memory_replace_section(atual, titulo, conteudo), 0)
        }
        MemoryMode::Append => {
            let novas = conteudo.trim().lines().filter(|l| !l.trim().is_empty()).count();
            memory_fit(memory_append(atual, conteudo), novas)
        }
    }
}

#[cfg(test)]
mod testes {
    use std::cell::RefCell;

    use super::MemoryMode::{Append, Replace, ReplaceSection};
    use super::*;

    type Mem = RefCell<String>;

    fn grava(m: &Mem, conteudo: &str, modo: MemoryMode, secao: Option<&str>) -> Result<(usize, usize)> {
        let (nova, apagadas) = alterar(&m.borrow(), conteudo, modo, secao)?;
        m.replace(nova);
        Ok((m.borrow().len(), apagadas))
    }

    fn le(m: &Mem) -> String {
        m.borrow().clone()
    }

    #[test]
    fn o_modo_e_lido_do_texto_do_modelo() {
        assert_eq!(MemoryMode::parse(Some("acrescentar")), Append);
        assert_eq!(MemoryMode::parse(Some(" Acrescentar ")), Append);
        assert_eq!(MemoryMode::parse(Some("trocar_secao")), ReplaceSection);
        assert_eq!(MemoryMode::parse(Some("trocar seção")), ReplaceSection);
        assert_eq!(MemoryMode::parse(Some("substituir")), Replace);
        assert_eq!(MemoryMode::parse(None), Replace);
        assert_eq!(MemoryMode::parse(Some("qualquer coisa")), Replace);
    }

    #[test]
    fn acrescentar_cria_a_secao_estado_recente_e_adiciona_no_fim() {
        let dir = Mem::default();
        grava(&dir, "primeira linha", Append, None).unwrap();
        grava(&dir, "  segunda linha  ", Append, None).unwrap();
        assert_eq!(le(&dir), "## Estado recente\nprimeira linha\nsegunda linha");
    }

    #[test]
    fn acrescentar_nao_mexe_nas_outras_secoes_e_entra_antes_da_proxima() {
        let dir = Mem::default();
        dir.replace("## Mapa\nA\n\n## Estado recente\nvelha\n\n## Outra\nB".to_string());
        grava(&dir, "nova", Append, None).unwrap();
        assert_eq!(le(&dir), "## Mapa\nA\n\n## Estado recente\nvelha\nnova\n\n## Outra\nB");
    }

    #[test]
    fn trocar_secao_so_troca_o_trecho_pedido() {
        let dir = Mem::default();
        dir.replace("## Mapa\nantigo 1\nantigo 2\n\n## Estado recente\nlinha\n\n## Regras\nR".to_string());
        // O título casa sem diferenciar maiúsculas.
        grava(&dir, "novo corpo", ReplaceSection, Some("mapa")).unwrap();
        assert_eq!(le(&dir), "## Mapa\nnovo corpo\n\n## Estado recente\nlinha\n\n## Regras\nR");
    }

    #[test]
    fn trocar_secao_ignora_o_titulo_repetido_no_corpo_e_cria_a_secao_se_nao_existir() {
        let dir = Mem::default();
        dir.replace("## Mapa\nA".to_string());
        grava(&dir, "## Mapa\nB", ReplaceSection, Some("## Mapa")).unwrap();
        assert_eq!(le(&dir), "## Mapa\nB");
        grava(&dir, "conteudo novo", ReplaceSection, Some("AppEstado")).unwrap();
        assert_eq!(le(&dir), "## Mapa\nB\n\n## AppEstado\nconteudo novo");
    }

    #[test]
    fn trocar_secao_sem_o_campo_secao_e_recusado() {
        let dir = Mem::default();
        assert!(grava(&dir, "x", ReplaceSection, None).is_err());
        assert!(grava(&dir, "x", ReplaceSection, Some("  ## ")).is_err());
        assert_eq!(le(&dir), "");
    }

    #[test]
    fn estado_recente_apaga_as_linhas_mais_antigas_quando_enche() {
        let dir = Mem::default();
        let max = SESSION_MEMORY_MAX_BYTES;
        let mapa = "m".repeat(max - 900);
        let mut inicial = format!("## Mapa\n{mapa}\n\n## Estado recente\n");
        for i in 0..20 {
            inicial.push_str(&format!("linha antiga {i:02} {}\n", "a".repeat(40)));
        }
        dir.replace(inicial.trim_end().to_string());

        let novas = format!("NOVA-1 {}\nNOVA-2 {}", "n".repeat(300), "n".repeat(300));
        let resultado = grava(&dir, &novas, Append, None).unwrap();

        let texto = le(&dir);
        assert!(texto.len() <= max, "cabe no limite: {} > {max}", texto.len());
        assert_eq!(resultado.0, texto.len());
        assert!(resultado.1 > 0, "apagou linhas antigas");
        assert!(texto.contains(&mapa), "o mapa não é tocado");
        assert!(texto.contains("NOVA-1") && texto.contains("NOVA-2"), "as linhas novas ficam");
        assert!(!texto.contains("linha antiga 00"), "a mais antiga saiu primeiro");
    }

    #[test]
    fn acrescentar_recusa_se_o_mapa_sozinho_ja_estoura_o_limite() {
        let dir = Mem::default();
        let grande = "z".repeat(SESSION_MEMORY_MAX_BYTES + 500);
        dir.replace(format!("## Mapa\n{grande}").to_string());
        let antes = le(&dir);

        let erro = grava(&dir, "linha nova", Append, None).unwrap_err().to_string();
        assert!(erro.contains("trocar_secao") && erro.contains("substituir"), "diz como resolver: {erro}");
        assert_eq!(le(&dir), antes, "nada foi gravado");
    }

    #[test]
    fn substituir_troca_tudo_e_recusa_o_que_passa_do_limite() {
        let dir = Mem::default();
        grava(&dir, "antigo", Replace, None).unwrap();
        grava(&dir, "novo e completo", Replace, None).unwrap();
        assert_eq!(le(&dir), "novo e completo");

        let grande = "x".repeat(SESSION_MEMORY_MAX_BYTES + 1);
        let erro = grava(&dir, &grande, Replace, None).unwrap_err().to_string();
        assert!(erro.contains("substituir"), "a mensagem diz como resolver: {erro}");
        assert_eq!(le(&dir), "novo e completo");
    }

    #[test]
    fn conteudo_vazio_nao_grava_nada() {
        let dir = Mem::default();
        for modo in [Append, Replace, ReplaceSection] {
            assert!(grava(&dir, "   \n ", modo, Some("Mapa")).is_err());
        }
        assert_eq!(le(&dir), "");
    }

    #[test]
    fn edicao_manual_do_usuario_nao_tem_o_limite_do_agente() {
        let dir = Mem::default();
        let grande = "z".repeat(SESSION_MEMORY_MAX_BYTES * 4);
        dir.replace(grande.to_string());
        assert_eq!(le(&dir).len(), grande.len());
        // O agente, em cima de uma memória já grande, não consegue acrescentar: tem que resumir.
        assert!(grava(&dir, "linha", Append, None).is_err());
    }

    #[test]
    fn o_prompt_mostra_o_tamanho_atual_o_limite_e_os_tres_modos() {
        let dir = Mem::default();
        dir.replace("abc".to_string());
        let block = prompt(&le(&dir), true);
        assert!(block.contains(&format!("Tamanho atual: 3 de {} bytes", SESSION_MEMORY_MAX_BYTES)));
        for trecho in ["trocar_secao", "acrescentar", "substituir", "Estado recente", "contradiz"] {
            assert!(block.contains(trecho), "o prompt da memória cita {trecho}");
        }
    }
}
