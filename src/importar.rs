//! Copia as sessões do Cerne Code (`sessions/<id>/*.json`) para o SQLite. Os originais só são lidos.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::db::Banco;
use crate::lingua::{t, tf};

#[derive(Deserialize)]
struct Mensagem {
    role: String,
    #[serde(default)]
    content: String,
    display_content: Option<String>,
    tool_calls: Option<Value>,
    tool_call_id: Option<String>,
    name: Option<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Deserialize)]
struct Tarefa {
    id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    status: String,
    detail: Option<String>,
    #[serde(default)]
    turn: i64,
    started_at_ms: Option<i64>,
    duration_ms: Option<i64>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Deserialize)]
struct Pasta {
    id: String,
    name: String,
    parent_id: Option<String>,
}

#[derive(Debug)]
struct Excluida;

impl std::fmt::Display for Excluida {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(t!("excluída neste app"))
    }
}

impl std::error::Error for Excluida {}

#[derive(Debug, Default)]
pub struct Resumo {
    pub sessoes: usize,
    pub mensagens: usize,
    pub tarefas: usize,
    /// Sessões mantidas como estão porque já têm conversa feita neste app.
    pub mantidas: usize,
    /// Sessões que foram excluídas neste app e não voltam.
    pub excluidas: usize,
    /// Sessões que não puderam ser lidas, com o motivo.
    pub falhas: Vec<String>,
}

pub fn origem_padrao() -> Result<PathBuf> {
    Ok(dirs::data_dir().context("sem pasta de dados do usuário")?.join("com.cerne.app").join("sessions"))
}

/// Importa cada sessão na sua própria transação. Uma sessão já importada é substituída por inteiro;
/// uma que falha fica como estava no banco e entra em `falhas`. As que já continuaram neste app não são tocadas.
pub fn importar(banco: &mut Banco, origem: &Path) -> Result<Resumo> {
    let mut resumo = Resumo::default();
    // antes das sessões, que apontam para elas
    if let Err(e) = grupos(banco, &origem.with_file_name("folders.json")) {
        resumo.falhas.push(tf!("pastas da lista: {e:#}"));
    }
    let pastas = std::fs::read_dir(origem).with_context(|| format!("lendo {}", origem.display()))?;
    for pasta in pastas {
        let pasta = pasta?.path();
        if !pasta.join("session.json").is_file() {
            continue;
        }
        match sessao(banco, &pasta) {
            Ok(None) => resumo.mantidas += 1,
            Err(e) if e.is::<Excluida>() => resumo.excluidas += 1,
            Ok(Some((m, t))) => {
                resumo.sessoes += 1;
                resumo.mensagens += m;
                resumo.tarefas += t;
            }
            Err(e) => resumo.falhas.push(format!("{}: {e:#}", pasta.display())),
        }
    }
    Ok(resumo)
}

/// As pastas da lista de sessões. As que já vieram ficam como estão aqui.
fn grupos(banco: &mut Banco, arquivo: &Path) -> Result<()> {
    let tx = banco.conexao().transaction()?;
    let mut novas = Vec::new();
    for p in ler_ou_vazio::<Pasta>(arquivo)? {
        if tx.execute("INSERT OR IGNORE INTO grupo (id, nome) VALUES (?, ?)", params![p.id, p.name])? > 0 {
            novas.push(p);
        }
    }
    // depois de todas: a lista pode trazer a subpasta antes da mãe
    for p in novas {
        tx.execute("UPDATE grupo SET mae = (SELECT id FROM grupo WHERE id = ?) WHERE id = ?", params![p.parent_id, p.id])?;
    }
    Ok(tx.commit()?)
}

fn sessao(banco: &mut Banco, pasta: &Path) -> Result<Option<(usize, usize)>> {
    let meta: Value = ler(&pasta.join("session.json"))?;
    if banco.excluida(meta["id"].as_str().unwrap_or_default())? {
        return Err(Excluida.into());
    }
    if banco.alterada(meta["id"].as_str().unwrap_or_default())? {
        return Ok(None);
    }
    let mensagens: Vec<Mensagem> = ler_ou_vazio(&pasta.join("chat_log.json"))?;
    let tarefas: Vec<Tarefa> = ler_ou_vazio(&pasta.join("tasks.json"))?;
    let campo = |nome: &str| meta[nome].as_str().unwrap_or_default();
    let id = meta["id"].as_str().context("session.json sem id")?;

    let tx = banco.conexao().transaction()?;
    let grupo: Option<String> = tx.query_row("SELECT grupo FROM session WHERE id = ?", [id], |r| r.get(0)).optional()?.flatten();
    tx.execute("DELETE FROM session WHERE id = ?", [id])?;
    tx.execute(
        "INSERT INTO session (id, title, provider, model, project_root, created_at, meta) VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![id, campo("title"), campo("provider"), campo("model"), meta["project_root"].as_str(), campo("created_at"), meta.to_string()],
    )?;
    // a pasta escolhida aqui vale mais que a do Cerne Code
    tx.execute("UPDATE session SET grupo = (SELECT id FROM grupo WHERE id = coalesce(?, ?)) WHERE id = ?", params![grupo, meta["folder_id"].as_str(), id])?;
    {
        let mut st = tx.prepare(
            "INSERT INTO message (session_id, seq, role, content, display_content, tool_calls, tool_call_id, name, extra)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?;
        for (i, m) in mensagens.iter().enumerate() {
            let chamadas = m.tool_calls.as_ref().map(Value::to_string);
            st.execute(params![id, i as i64, m.role, m.content, m.display_content, chamadas, m.tool_call_id, m.name, json(&m.extra)?])?;
        }
        let mut st = tx.prepare(
            "INSERT INTO task (session_id, seq, task_id, turn, label, status, detail, started_at_ms, duration_ms, extra)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?;
        for (i, t) in tarefas.iter().enumerate() {
            st.execute(params![id, i as i64, t.id, t.turn, t.label, t.status, t.detail, t.started_at_ms, t.duration_ms, json(&t.extra)?])?;
        }
    }
    tx.commit()?;
    trazer_janela(banco, pasta, id)?;
    Ok(Some((mensagens.len(), tarefas.len())))
}

/// O que o modelo já não recebia no Cerne Code continua fora aqui, com o resumo se havia, e a memória da
/// sessão vem junto. Só para sessão
/// que ainda não tem isso gravado e se os arquivos ainda valem para o histórico do banco.
fn trazer_janela(banco: &mut Banco, pasta: &Path, id: &str) -> Result<()> {
    let n = |v: &Value| v.as_u64().map(|n| n as i64);
    let arquivo = |nome: &str| ler::<Value>(&pasta.join(nome)).unwrap_or_default();
    let (janela, resumo) = (arquivo("model_window.json"), arquivo("fixed_context_summary.json"));
    let conn = banco.conexao();
    let total: i64 = conn.query_row("SELECT count(*) FROM message WHERE session_id = ?", [id], |r| r.get(0))?;
    if let (Some(inicio), Some(tamanho)) = (n(&janela["start"]), n(&janela["log_len"]))
        && inicio <= total && tamanho <= total
    {
        conn.execute("UPDATE session SET inicio_janela = ? WHERE id = ? AND inicio_janela IS NULL", params![inicio, id])?;
    }
    if let (Some(texto), Some(ate)) = (resumo["text"].as_str().filter(|t| !t.trim().is_empty()), n(&resumo["covered"]))
        && ate <= total
    {
        conn.execute("UPDATE session SET resumo = ?, resumo_ate = ? WHERE id = ? AND resumo_ate IS NULL", params![texto, ate, id])?;
    }
    if let Ok(memoria) = std::fs::read_to_string(pasta.join("memoria_sessao.md")) {
        conn.execute("UPDATE session SET memoria = ? WHERE id = ? AND memoria IS NULL", params![memoria, id])?;
    }
    Ok(())
}

/// Para as sessões importadas por uma versão que ainda não trazia a janela.
pub fn trazer_janelas(banco: &mut Banco, origem: &Path) -> Result<()> {
    for s in banco.sessoes()? {
        let pasta = origem.join(&s.id);
        if pasta.is_dir() {
            trazer_janela(banco, &pasta, &s.id)?;
        }
    }
    Ok(())
}

fn json(extra: &Map<String, Value>) -> Result<Option<String>> {
    Ok(if extra.is_empty() { None } else { Some(serde_json::to_string(extra)?) })
}

fn ler<T: DeserializeOwned>(arquivo: &Path) -> Result<T> {
    let bytes = std::fs::read(arquivo).with_context(|| format!("lendo {}", arquivo.display()))?;
    serde_json::from_slice(&bytes).with_context(|| tf!("JSON inválido em {}", arquivo.display()))
}

fn ler_ou_vazio<T: DeserializeOwned>(arquivo: &Path) -> Result<Vec<T>> {
    if arquivo.exists() { ler(arquivo) } else { Ok(Vec::new()) }
}

#[cfg(test)]
mod testes {
    use super::*;

    struct Raiz(PathBuf);
    impl Drop for Raiz {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn preparar(nome: &str, chat: &str) -> (Raiz, Banco) {
        let raiz = std::env::temp_dir().join(format!("cerne-bui-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(raiz.join("sessions/a")).unwrap();
        let banco = Banco::abrir(&raiz.join("t.db")).unwrap();
        std::fs::write(raiz.join("sessions/a/session.json"), r#"{"id":"a","title":"Ação","provider":"custom","model":"m","created_at":"2026-12-24T00:00:00Z"}"#).unwrap();
        std::fs::write(raiz.join("sessions/a/chat_log.json"), chat).unwrap();
        (Raiz(raiz), banco)
    }

    const CHAT: &str = r#"[
        {"role":"user","content":"texto enorme","display_content":"olá, coração"},
        {"role":"assistant","content":"","tool_calls":[{"id":"1","function":{"name":"grep","arguments":"{}"}}]},
        {"role":"tool","content":"résultado","tool_call_id":"1","name":"grep","images":["x"]},
        {"role":"assistant","content":"pronto"}]"#;

    #[test]
    fn importa_pagina_e_acrescenta() {
        let (p, mut b) = preparar("pagina", CHAT);
        for _ in 0..2 {
            // reimportar substitui, não duplica
            let r = importar(&mut b, &p.0.join("sessions")).unwrap();
            assert_eq!((r.sessoes, r.mensagens, r.falhas.len()), (1, 4, 0));
        }
        assert_eq!(b.sessoes().unwrap()[0].mensagens, 4);

        let meio = b.mensagens("a", 1..3, 100).unwrap();
        assert_eq!(meio.iter().map(|l| l.seq).collect::<Vec<_>>(), [1, 2]);
        let inicio = b.mensagens("a", 0..1, 5).unwrap();
        assert_eq!((inicio[0].texto.as_str(), inicio[0].tamanho), ("olá, ", 12));

        // o agente recebe a conversa com as chamadas e as imagens
        let envio = b.para_o_modelo("a", None).unwrap();
        assert_eq!(envio.len(), 4);
        assert!(envio[1].1.tool_calls.as_ref().unwrap()[0].function.name == "grep" && envio[2].1.images == ["x"]);
        assert_eq!(b.para_o_modelo("a", Some(0)).unwrap().len(), 1);

        let nova = crate::agente::mensagem("user", "ç ã é");
        assert_eq!(b.acrescentar("a", &nova).unwrap(), 4);
        assert_eq!(b.mensagens("a", 4..9, 100).unwrap()[0].texto, "ç ã é");
        let extra: String = b.conexao().query_row("SELECT extra FROM message WHERE seq = 2", [], |r| r.get(0)).unwrap();
        assert_eq!(extra, r#"{"images":["x"]}"#);

        // continuou aqui: importar de novo não apaga a conversa
        let r = importar(&mut b, &p.0.join("sessions")).unwrap();
        assert_eq!((r.sessoes, r.mantidas), (0, 1));
        assert_eq!(b.sessoes().unwrap()[0].mensagens, 5);

        // a janela do Cerne Code vale aqui, mas só a que corresponde ao histórico, e nunca recua
        let gravar = |nome: &str, t: &str| std::fs::write(p.0.join("sessions/a").join(nome), t).unwrap();
        gravar("model_window.json", r#"{"start":2,"log_len":99}"#);
        trazer_janelas(&mut b, &p.0.join("sessions")).unwrap();
        assert_eq!(b.para_o_modelo("a", None).unwrap()[0].0, 0);
        gravar("model_window.json", r#"{"start":2,"log_len":4}"#);
        gravar("fixed_context_summary.json", r#"{"text":"antes","covered":3}"#);
        trazer_janelas(&mut b, &p.0.join("sessions")).unwrap();
        assert_eq!((b.para_o_modelo("a", None).unwrap()[0].0, b.resumo("a").unwrap().as_str()), (3, "antes"));
        // a memória vem uma vez; depois vale a daqui
        assert_eq!(b.memoria("a").unwrap(), "");
        gravar("memoria_sessao.md", "## Mapa");
        trazer_janelas(&mut b, &p.0.join("sessions")).unwrap();
        assert_eq!(b.memoria("a").unwrap(), "## Mapa");
        b.guardar_memoria("a", "").unwrap();
        trazer_janelas(&mut b, &p.0.join("sessions")).unwrap();
        assert_eq!(b.memoria("a").unwrap(), "");
        b.guardar_resumo("a", "velho", 1).unwrap();
        assert_eq!(b.resumo("a").unwrap(), "antes");
    }

    #[test]
    fn traz_as_pastas_da_lista() {
        let (p, mut b) = preparar("grupos", CHAT);
        let origem = p.0.join("sessions");
        std::fs::write(p.0.join("folders.json"), r#"[{"id":"s","name":"Sub","parent_id":"m"},{"id":"m","name":"Mãe","parent_id":null}]"#).unwrap();
        std::fs::write(origem.join("a/session.json"), r#"{"id":"a","title":"Ação","provider":"custom","model":"m","created_at":"2026-12-24T00:00:00Z","folder_id":"s"}"#).unwrap();
        let de = |b: &Banco| b.sessao("a").unwrap().grupo;
        assert!(importar(&mut b, &origem).unwrap().falhas.is_empty());
        assert_eq!((b.grupos().unwrap()[1].mae.as_deref(), de(&b).as_deref()), (Some("m"), Some("s")));
        // o que se mudou aqui não volta atrás
        b.renomear_grupo("m", "Outra").unwrap();
        b.mover_sessao("a", Some("m")).unwrap();
        assert_eq!(importar(&mut b, &origem).unwrap().sessoes, 1);
        assert_eq!((b.grupos().unwrap()[0].nome.as_str(), de(&b).as_deref()), ("Outra", Some("m")));
        // sem poder ler as pastas, as sessões vêm do mesmo jeito
        std::fs::write(p.0.join("folders.json"), "[{").unwrap();
        let r = importar(&mut b, &origem).unwrap();
        assert_eq!((r.sessoes, r.falhas.len()), (1, 1));
    }

    #[test]
    fn renomear_e_excluir_valem_mais_que_a_origem() {
        let (p, mut b) = preparar("excluir", CHAT);
        let origem = p.0.join("sessions");
        importar(&mut b, &origem).unwrap();
        assert!(b.renomear_sessao("a", "  ").is_err());
        b.renomear_sessao("a", " Nome \n novo ").unwrap();
        assert_eq!(importar(&mut b, &origem).unwrap().mantidas, 1);
        assert_eq!(b.sessao("a").unwrap().titulo, "Nome novo");
        b.guardar_edicao("a", "/x", None, b"x", (1, 0)).unwrap();
        b.excluir_sessao("a").unwrap();
        for tabela in ["session", "message", "task", "edicao"] {
            let n: i64 = b.conexao().query_row(&format!("SELECT count(*) FROM {tabela}"), [], |r| r.get(0)).unwrap();
            assert_eq!(n, 0, "sobrou em {tabela}");
        }
        let r = importar(&mut b, &origem).unwrap();
        assert_eq!((r.sessoes, r.excluidas, r.falhas.len()), (0, 1, 0));
        assert!(origem.join("a/chat_log.json").exists());
    }

    #[test]
    fn arquivo_quebrado_preserva_a_copia_anterior() {
        let (p, mut b) = preparar("quebrado", CHAT);
        importar(&mut b, &p.0.join("sessions")).unwrap();
        std::fs::write(p.0.join("sessions/a/chat_log.json"), "[{").unwrap();
        let r = importar(&mut b, &p.0.join("sessions")).unwrap();
        assert_eq!((r.sessoes, r.falhas.len()), (0, 1));
        assert_eq!(b.sessoes().unwrap()[0].mensagens, 4);
    }
}
