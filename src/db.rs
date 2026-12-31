//! Sessões em SQLite: uma linha por mensagem e uma por ferramenta executada.
//!
//! A tela só pede as mensagens próximas (`mensagens`), e gravar uma mensagem é um `INSERT`: nenhum dos
//! dois depende do tamanho da sessão.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agente::mcp;
use crate::biblioteca::{Peca, Tipo};
use crate::models::{ChatMessage, ExecutionMode, FixedContextState, FolderEntry, FolderMode, ReasoningEffort};
use crate::provedor::busca::Busca;
use crate::provedor::imagem::{Gerador, Servidor};
use crate::aparencia::Aparencia;
use crate::provedor::Modelo;
use crate::provedor::conexoes::Conexao;
use crate::lingua::{Texto, fixo, t, tf};

const VERSAO: i64 = 9;

const ESQUEMA: &str = "
CREATE TABLE session (
    id           TEXT PRIMARY KEY,
    title        TEXT NOT NULL,
    provider     TEXT NOT NULL,
    model        TEXT NOT NULL,
    project_root TEXT,
    created_at   TEXT NOT NULL,
    meta         TEXT NOT NULL              -- session.json inteiro
);
CREATE INDEX session_recentes ON session(created_at DESC);

CREATE TABLE message (
    id              INTEGER PRIMARY KEY,
    session_id      TEXT NOT NULL REFERENCES session(id) ON DELETE CASCADE,
    seq             INTEGER NOT NULL,       -- posição na sessão, a partir de 0
    role            TEXT NOT NULL,
    content         TEXT NOT NULL,
    display_content TEXT,                   -- o que a tela mostra, quando difere de content
    tool_calls      TEXT,                   -- JSON
    tool_call_id    TEXT,
    name            TEXT,
    extra           TEXT,                   -- JSON com os demais campos (ex.: images)
    UNIQUE (session_id, seq)
);

CREATE TABLE task (
    id            INTEGER PRIMARY KEY,
    session_id    TEXT NOT NULL REFERENCES session(id) ON DELETE CASCADE,
    seq           INTEGER NOT NULL,
    task_id       TEXT NOT NULL,
    turn          INTEGER NOT NULL,
    label         TEXT NOT NULL,
    status        TEXT NOT NULL,
    detail        TEXT,
    started_at_ms INTEGER,
    duration_ms   INTEGER,
    extra         TEXT,                     -- JSON com os demais campos
    UNIQUE (session_id, seq)
);
";

/// Da versão 1 para a 2: o que o agente precisa guardar.
const VERSAO_2: &str = "
ALTER TABLE session ADD COLUMN alterada INTEGER NOT NULL DEFAULT 0;   -- tem conversa feita neste app
ALTER TABLE session ADD COLUMN inicio_janela INTEGER;                 -- 1ª mensagem que o modelo ainda recebe
CREATE TABLE connection (
    id             TEXT PRIMARY KEY,
    kind           TEXT NOT NULL,
    label          TEXT NOT NULL,
    base_url       TEXT NOT NULL,
    context_length INTEGER,
    vision         INTEGER NOT NULL DEFAULT 0
);
";

/// Da versão 2 para a 3: a compactação. O modelo recebe o resumo no lugar das mensagens antes de `resumo_ate`.
const VERSAO_3: &str = "
ALTER TABLE session ADD COLUMN resumo TEXT NOT NULL DEFAULT '';
ALTER TABLE session ADD COLUMN resumo_ate INTEGER;
";

/// Da versão 3 para a 4: a memória da sessão. Nula: nunca teve, e pode vir da do Cerne Code.
const VERSAO_4: &str = "ALTER TABLE session ADD COLUMN memoria TEXT;";

/// Da versão 4 para a 5: as preferências do app.
const VERSAO_5: &str = "CREATE TABLE preferencia (chave TEXT PRIMARY KEY, valor TEXT NOT NULL) WITHOUT ROWID;";

/// Da versão 5 para a 6: a tela busca, para cada ferramenta das sessões copiadas, quanto ela demorou.
const VERSAO_6: &str = "CREATE INDEX task_chamada ON task(session_id, task_id);";

/// Da versão 6 para a 7: as edições feitas sem pedir permissão, à espera de revisão. As aceitas são apagadas;
/// as rejeitadas ficam, sem o conteúdo, até o modelo ser avisado.
const VERSAO_7: &str = "
CREATE TABLE edicao (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES session(id) ON DELETE CASCADE,
    caminho    TEXT NOT NULL,
    antes      BLOB,                        -- nulo: o arquivo não existia
    depois     BLOB NOT NULL,
    mais       INTEGER NOT NULL,
    menos      INTEGER NOT NULL,
    rejeitada  INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX edicao_sessao ON edicao(session_id);
";

/// Da versão 7 para a 8: os grupos, que na tela são as pastas da lista de sessões (as do agente são outra coisa).
/// Excluir um solta as sessões e os subgrupos dele.
const VERSAO_8: &str = "
CREATE TABLE grupo (
    id     TEXT PRIMARY KEY,
    nome   TEXT NOT NULL,
    mae    TEXT REFERENCES grupo(id) ON DELETE SET NULL,
    aberto INTEGER NOT NULL DEFAULT 1
);
ALTER TABLE session ADD COLUMN grupo TEXT REFERENCES grupo(id) ON DELETE SET NULL;
";

/// Da versão 8 para a 9: os agentes, skills, personas e programas, cada um um `.md` inteiro.
const VERSAO_9: &str = "
CREATE TABLE peca (
    id   TEXT PRIMARY KEY,
    tipo TEXT NOT NULL,
    nome TEXT NOT NULL,
    md   TEXT NOT NULL
);
";

/// Edições à espera de revisão por sessão. Cada uma guarda o arquivo inteiro duas vezes: passando disto, as
/// mais antigas saem da lista, como se aceitas.
pub const MAX_EDICOES: i64 = 200;

/// A primeira mensagem que ainda vai literal ao modelo.
const INICIO: &str = "nullif(max(coalesce(inicio_janela, -1), coalesce(resumo_ate, -1)), -1)";

pub struct Banco {
    conn: Connection,
}

#[derive(Clone, Debug)]
pub struct Sessao {
    pub id: String,
    pub titulo: String,
    pub modelo: String,
    pub mensagens: i64,
    pub config: Config,
    pub grupo: Option<String>,
}

/// Uma pasta da lista de sessões.
#[derive(Clone, Debug, PartialEq)]
pub struct Grupo {
    pub id: String,
    pub nome: String,
    pub mae: Option<String>,
    pub aberto: bool,
}

/// Para a ordem alfabética: sem maiúsculas e sem os acentos do português.
fn ordem(nome: &str) -> String {
    nome.to_lowercase().chars().map(|c| match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        c => c,
    }).collect()
}

/// O que a sessão guarda no `session.json` e interessa ao agente.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    provider: String,
    custom_provider_id: Option<String>,
    project_root: Option<String>,
    #[serde(deserialize_with = "pastas")]
    extra_read_paths: Vec<FolderEntry>,
    pub execution_mode: ExecutionMode,
    pub reasoning_effort: Option<ReasoningEffort>,
    pub context_length: Option<u32>,
    pub fixed_context: FixedContextState,
    /// O arquivo da fila de tarefas.
    pub plain_queue_path: Option<String>,
    /// O agente ou a persona da sessão.
    pub persona_id: Option<String>,
    /// Os nomes dos servidores MCP que ela usa.
    pub enabled_mcp_servers: Option<Vec<String>>,
}

impl Config {
    pub fn conexao(&self) -> &str {
        if self.provider == "custom" { self.custom_provider_id.as_deref().unwrap_or_default() } else { &self.provider }
    }

    pub fn pastas(&self) -> Vec<FolderEntry> {
        match &self.project_root {
            Some(raiz) if self.extra_read_paths.is_empty() => vec![FolderEntry { path: raiz.clone(), mode: FolderMode::ReadWrite }],
            _ => self.extra_read_paths.clone(),
        }
    }
}

/// O formato antigo era uma lista de caminhos; o atual, de `{path, mode}`.
fn pastas<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<FolderEntry>, D::Error> {
    let lista: Vec<Value> = Option::deserialize(d)?.unwrap_or_default();
    Ok(lista
        .into_iter()
        .filter_map(|v| match v {
            Value::String(path) => Some(FolderEntry { path, mode: FolderMode::Read }),
            v => serde_json::from_value(v).ok(),
        })
        .collect())
}

/// Mensagem como a tela precisa dela: texto cortado no limite pedido.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Linha {
    pub seq: i64,
    pub papel: String,
    pub nome: Option<String>,
    pub texto: String,
    /// Tamanho do texto original, em caracteres.
    pub tamanho: i64,
    pub tool_calls: Option<String>,
    pub tool_call_id: Option<String>,
    /// JSON. No resultado de uma ferramenta, as chamadas da mensagem que a pediu; na mensagem que pede, os ids
    /// das que já têm resultado.
    pub par: Option<String>,
    /// Data URIs.
    pub imagens: Vec<String>,
    /// Do resultado de uma ferramenta.
    pub medida: Medida,
    /// Da última mensagem de um turno.
    pub turno: Option<Gasto>,
}

/// Como foi a execução de uma ferramenta.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Medida {
    pub ms: Option<u64>,
    pub falhou: bool,
    /// Linhas acrescentadas e removidas de um arquivo.
    pub mais: u32,
    pub menos: u32,
}

/// Uma edição à espera de revisão.
#[derive(Clone, Debug, PartialEq)]
pub struct Edicao {
    pub id: i64,
    pub caminho: String,
    pub nova: bool,
    pub mais: u32,
    pub menos: u32,
}

/// O que um turno custou.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gasto {
    pub ms: u64,
    pub tokens: u32,
}

/// O que se grava junto de uma mensagem e só a tela usa.
pub enum Nota {
    Passo(Medida),
    Turno(Gasto),
}

pub fn caminho_padrao() -> Result<PathBuf> {
    Ok(dirs::data_dir().context("sem pasta de dados do usuário")?.join("cerne-code-bui").join("cerne.db"))
}

impl Banco {
    pub fn abrir(caminho: &Path) -> Result<Self> {
        if let Some(pasta) = caminho.parent() {
            std::fs::create_dir_all(pasta)?;
        }
        Self::preparar(Connection::open(caminho).with_context(|| format!("abrindo {}", caminho.display()))?)
    }

    fn preparar(mut conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let ler = |c: &Connection| c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0));
        let versao = ler(&conn)?;
        if !(0..=VERSAO).contains(&versao) {
            bail!("banco na versão {versao}; este programa conhece a {VERSAO}");
        }
        if versao < VERSAO {
            // lida de novo já com a trava de escrita: duas janelas abertas juntas não migram duas vezes
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let versao = ler(&tx)?;
            if versao == 0 {
                tx.execute_batch(ESQUEMA)?;
            }
            if versao < 2 {
                tx.execute_batch(VERSAO_2)?;
            }
            if versao < 3 {
                tx.execute_batch(VERSAO_3)?;
            }
            if versao < 4 {
                tx.execute_batch(VERSAO_4)?;
            }
            if versao < 5 {
                tx.execute_batch(VERSAO_5)?;
            }
            if versao < 6 {
                tx.execute_batch(VERSAO_6)?;
            }
            if versao < 7 {
                tx.execute_batch(VERSAO_7)?;
            }
            if versao < 8 {
                tx.execute_batch(VERSAO_8)?;
            }
            if versao < 9 {
                tx.execute_batch(VERSAO_9)?;
            }
            tx.pragma_update(None, "user_version", VERSAO)?;
            tx.commit()?;
        }
        Ok(Self { conn })
    }

    #[cfg(test)]
    pub fn conexao_ref(&self) -> &Connection {
        &self.conn
    }

    pub fn conexao(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn sessoes(&self) -> Result<Vec<Sessao>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, title, model, (SELECT count(*) FROM message m WHERE m.session_id = s.id), meta, grupo
             FROM session s ORDER BY created_at DESC",
        )?;
        let linhas = st.query_map([], |r| {
            let meta: String = r.get(4)?;
            // um campo num formato desconhecido não esconde a sessão: ela abre com os padrões (modo manual)
            let mut config: Config = serde_json::from_str(&meta).unwrap_or_default();
            // sem pasta é um chat, e o YOLO é só das sessões de código (as do Cerne Code podem vir assim)
            if config.execution_mode == ExecutionMode::Yolo && config.pastas().is_empty() {
                config.execution_mode = ExecutionMode::Manual;
            }
            Ok(Sessao { id: r.get(0)?, titulo: r.get(1)?, modelo: r.get(2)?, mensagens: r.get(3)?, config, grupo: r.get(5)? })
        })?;
        Ok(linhas.collect::<rusqlite::Result<_>>()?)
    }

    /// As mensagens das posições `faixa`, em ordem, com o texto cortado em `max_texto` caracteres.
    pub fn mensagens(&self, sessao: &str, faixa: std::ops::Range<usize>, max_texto: i64) -> Result<Vec<Linha>> {
        let mut st = self.conn.prepare_cached(
            "SELECT seq, role, name, substr(coalesce(display_content, content), 1, iif(role = 'assistant', max(?4, 50000), ?4)),
                    length(coalesce(display_content, content)), tool_calls, extra ->> '$.images', tool_call_id,
                    CASE WHEN role = 'tool' THEN
                        (SELECT a.tool_calls FROM message a WHERE a.session_id = ?1 AND a.seq < m.seq AND a.tool_calls IS NOT NULL ORDER BY a.seq DESC LIMIT 1)
                    WHEN tool_calls IS NOT NULL THEN
                        (SELECT json_group_array(r.tool_call_id) FROM message r
                         WHERE r.session_id = ?1 AND r.seq > m.seq AND r.seq <= m.seq + json_array_length(m.tool_calls) AND r.role = 'tool')
                    END,
                    CASE WHEN role = 'tool' THEN coalesce(extra -> '$.passo',
                        (SELECT json_object('ms', t.duration_ms, 'falhou', json(iif(t.status = 'failed', 'true', 'false')),
                                            'mais', coalesce(t.extra ->> '$.additions', 0), 'menos', coalesce(t.extra ->> '$.deletions', 0))
                         FROM task t WHERE t.session_id = ?1 AND t.task_id = m.tool_call_id LIMIT 1)) END,
                    extra -> '$.turno'
             FROM message m WHERE session_id = ?1 AND seq >= ?2 AND seq < ?3 ORDER BY seq",
        )?;
        let linhas = st.query_map(params![sessao, faixa.start as i64, faixa.end as i64, max_texto], linha)?;
        Ok(linhas.collect::<rusqlite::Result<_>>()?)
    }

    /// Posição e começo de cada mensagem do usuário depois da posição `depois`.
    pub fn do_usuario(&self, sessao: &str, depois: i64) -> Result<Vec<(usize, String)>> {
        let mut st = self.conn.prepare_cached(
            "SELECT seq, substr(coalesce(display_content, content), 1, 80) FROM message WHERE session_id = ? AND seq > ? AND role IN ('user', 'midia-pedido') ORDER BY seq",
        )?;
        let linhas = st.query_map(params![sessao, depois], |r| Ok((r.get::<_, i64>(0)? as usize, r.get(1)?)))?;
        Ok(linhas.collect::<rusqlite::Result<_>>()?)
    }

    /// Acrescenta uma mensagem ao fim da sessão e devolve a posição dela.
    pub fn acrescentar(&self, sessao: &str, m: &ChatMessage) -> Result<i64> {
        self.acrescentar_com(sessao, m, None)
    }

    pub fn acrescentar_com(&self, sessao: &str, m: &ChatMessage, nota: Option<&Nota>) -> Result<i64> {
        self.conn.prepare_cached("UPDATE session SET alterada = 1 WHERE id = ? AND alterada = 0")?.execute([sessao])?;
        let mut st = self.conn.prepare_cached(
            "INSERT INTO message (session_id, seq, role, content, display_content, tool_calls, tool_call_id, name, extra)
             VALUES (?1, (SELECT coalesce(max(seq) + 1, 0) FROM message WHERE session_id = ?1), ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             RETURNING seq",
        )?;
        let mut extra = serde_json::Map::new();
        if !m.images.is_empty() {
            extra.insert("images".into(), json!(m.images));
        }
        match nota {
            Some(Nota::Passo(p)) => drop(extra.insert("passo".into(), json!(p))),
            Some(Nota::Turno(g)) => drop(extra.insert("turno".into(), json!(g))),
            None => {}
        }
        let extra = (!extra.is_empty()).then(|| Value::Object(extra).to_string());
        let chamadas = m.tool_calls.as_ref().map(serde_json::to_string).transpose()?;
        Ok(st.query_row(params![sessao, m.role, m.content, m.display_content, chamadas, m.tool_call_id, m.name, extra], |r| r.get(0))?)
    }

    pub fn guardar_edicao(&self, sessao: &str, caminho: &str, antes: Option<&[u8]>, depois: &[u8], (mais, menos): (u32, u32)) -> Result<i64> {
        self.conn.execute("INSERT INTO edicao (session_id, caminho, antes, depois, mais, menos) VALUES (?, ?, ?, ?, ?, ?)", params![sessao, caminho, antes, depois, mais, menos])?;
        let id = self.conn.last_insert_rowid();
        self.conn.execute(
            "DELETE FROM edicao WHERE session_id = ?1 AND NOT rejeitada
             AND id NOT IN (SELECT id FROM edicao WHERE session_id = ?1 AND NOT rejeitada ORDER BY id DESC LIMIT ?2)",
            params![sessao, MAX_EDICOES],
        )?;
        Ok(id)
    }

    /// As edições à espera de revisão, na ordem em que foram feitas.
    pub fn edicoes(&self, sessao: &str) -> Result<Vec<Edicao>> {
        let mut st = self.conn.prepare_cached("SELECT id, caminho, antes IS NULL, mais, menos FROM edicao WHERE session_id = ? AND NOT rejeitada ORDER BY id")?;
        let linhas = st.query_map([sessao], |r| Ok(Edicao { id: r.get(0)?, caminho: r.get(1)?, nova: r.get(2)?, mais: r.get(3)?, menos: r.get(4)? }))?;
        Ok(linhas.collect::<rusqlite::Result<_>>()?)
    }

    /// O caminho e o arquivo antes e depois da edição.
    pub fn conteudo_da_edicao(&self, id: i64) -> Result<(String, Option<Vec<u8>>, Vec<u8>)> {
        self.conn.query_row("SELECT caminho, antes, depois FROM edicao WHERE id = ? AND NOT rejeitada", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?.context(t!("esta edição já foi revista"))
    }

    /// Aceita, ou avisada ao modelo: não precisa mais dela.
    pub fn esquecer_edicoes(&self, ids: &[i64]) -> Result<()> {
        self.conn.execute("DELETE FROM edicao WHERE id IN (SELECT value FROM json_each(?))", [json!(ids).to_string()])?;
        Ok(())
    }

    pub fn marcar_rejeitada(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE edicao SET rejeitada = 1, antes = NULL, depois = x'' WHERE id = ?", [id])?;
        Ok(())
    }

    /// As rejeitadas que o modelo ainda não sabe.
    pub fn rejeitadas(&self, sessao: &str) -> Result<(Vec<i64>, Vec<String>)> {
        let mut st = self.conn.prepare_cached("SELECT id, caminho FROM edicao WHERE session_id = ? AND rejeitada ORDER BY id")?;
        let linhas = st.query_map([sessao], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(linhas.collect::<rusqlite::Result<Vec<(i64, String)>>>()?.into_iter().unzip())
    }

    pub fn sessao(&self, id: &str) -> Result<Sessao> {
        self.sessoes()?.into_iter().find(|s| s.id == id).context(t!("sessão não encontrada"))
    }

    /// Cria uma sessão vazia, no modo manual, com as pastas em leitura e escrita.
    pub fn criar_sessao(&self, conexao: Option<&Conexao>, modelo: &str, contexto: Option<u32>, pastas: &[FolderEntry]) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let agora: String = self.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ')", [], |r| r.get(0))?;
        let mut meta = json!({"id": id, "title": NOVA.t(), "created_at": agora, "extra_read_paths": pastas, "execution_mode": "manual"});
        apontar(&mut meta, conexao, modelo, contexto);
        self.conn.execute(
            "INSERT INTO session (id, title, provider, model, created_at, meta, alterada) VALUES (?, ?, ?, ?, ?, ?, 1)",
            params![id, NOVA.t(), meta["provider"].as_str(), modelo, agora, meta.to_string()],
        )?;
        Ok(id)
    }

    /// Dá nome à sessão a partir da primeira mensagem, se ela ainda não tem um.
    pub fn nomear(&self, sessao: &str, texto: &str) -> Result<()> {
        let titulo: String = texto.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(48).collect();
        self.conn.execute("UPDATE session SET title = ? WHERE id = ? AND title IN (?, ?, ?, ?)", params![titulo, sessao, NOVA.0[0], NOVA.0[1], NOVA.0[2], NOVA.0[3]])?;
        Ok(())
    }

    /// As pastas da lista, em ordem alfabética.
    pub fn grupos(&self) -> Result<Vec<Grupo>> {
        let mut st = self.conn.prepare_cached("SELECT id, nome, mae, aberto FROM grupo")?;
        let mut g = st.query_map([], |r| Ok(Grupo { id: r.get(0)?, nome: r.get(1)?, mae: r.get(2)?, aberto: r.get(3)? }))?.collect::<rusqlite::Result<Vec<_>>>()?;
        g.sort_by_cached_key(|g| (ordem(&g.nome), g.id.clone()));
        Ok(g)
    }

    /// Dois níveis, como no Cerne Code: uma subpasta só tem sessões.
    pub fn criar_grupo(&self, nome: &str, mae: Option<&str>) -> Result<String> {
        if let Some(mae) = mae {
            let avo: Option<String> = self.conn.query_row("SELECT mae FROM grupo WHERE id = ?", [mae], |r| r.get(0)).optional()?.context(t!("a pasta não existe mais"))?;
            anyhow::ensure!(avo.is_none(), t!("uma subpasta não pode ter outra dentro"));
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.conn.execute("INSERT INTO grupo (id, nome, mae) VALUES (?, ?, ?)", params![id, nome_do_grupo(nome)?, mae])?;
        Ok(id)
    }

    pub fn renomear_grupo(&self, id: &str, nome: &str) -> Result<()> {
        self.conn.execute("UPDATE grupo SET nome = ? WHERE id = ?", params![nome_do_grupo(nome)?, id])?;
        Ok(())
    }

    /// As sessões e subpastas de dentro voltam para a raiz.
    pub fn excluir_grupo(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM grupo WHERE id = ?", [id])?;
        Ok(())
    }

    pub fn abrir_grupo(&self, id: &str, aberto: bool) -> Result<()> {
        self.conn.execute("UPDATE grupo SET aberto = ? WHERE id = ?", params![aberto, id])?;
        Ok(())
    }

    /// `None`: fora de qualquer pasta. Não conta como mexer na conversa: importar de novo ainda a atualiza.
    pub fn mover_sessao(&self, sessao: &str, grupo: Option<&str>) -> Result<()> {
        self.conn.execute("UPDATE session SET grupo = ? WHERE id = ?", params![grupo, sessao])?;
        Ok(())
    }

    pub fn renomear_sessao(&self, sessao: &str, titulo: &str) -> Result<()> {
        let titulo: String = titulo.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
        anyhow::ensure!(!titulo.is_empty(), t!("a sessão precisa de um nome"));
        self.mudar_meta(sessao, |m| m["title"] = json!(titulo))?;
        self.conn.execute("UPDATE session SET title = ? WHERE id = ?", params![titulo, sessao])?;
        Ok(())
    }

    /// Apaga a sessão com tudo o que é dela no banco, e lembra que ela foi excluída, para a importação não a trazer de volta.
    pub fn excluir_sessao(&self, sessao: &str) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM session WHERE id = ?", [sessao])?;
        tx.execute("INSERT OR IGNORE INTO preferencia VALUES (?, '')", [chave_da_excluida(sessao)])?;
        Ok(tx.commit()?)
    }

    pub fn excluida(&self, sessao: &str) -> Result<bool> {
        Ok(self.preferencia(&chave_da_excluida(sessao))?.is_some())
    }

    fn mudar_meta(&self, sessao: &str, mudar: impl FnOnce(&mut Value)) -> Result<()> {
        let meta: String = self.conn.query_row("SELECT meta FROM session WHERE id = ?", [sessao], |r| r.get(0))?;
        let mut meta = serde_json::from_str(&meta)?;
        mudar(&mut meta);
        self.conn.execute(
            "UPDATE session SET meta = ?, provider = ?, model = ?, alterada = 1 WHERE id = ?",
            params![meta.to_string(), meta["provider"].as_str().unwrap_or_default(), meta["model"].as_str().unwrap_or_default(), sessao],
        )?;
        Ok(())
    }

    /// Na ordem dos tipos e, em cada um, alfabética.
    pub fn pecas(&self) -> Result<Vec<Peca>> {
        let mut busca = self.conn.prepare("SELECT id, tipo, nome, md FROM peca")?;
        let linhas = busca.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?;
        let mut pecas = Vec::new();
        for l in linhas {
            let (id, tipo, nome, md) = l?;
            if let Some(tipo) = Tipo::ler(&tipo) {
                pecas.push(Peca { id, nome, ..Peca::de_md(tipo, &md) });
            }
        }
        pecas.sort_by_cached_key(|p| (p.tipo, ordem(&p.nome)));
        Ok(pecas)
    }

    pub fn peca(&self, id: &str) -> Result<Option<Peca>> {
        let linha = self.conn.query_row("SELECT tipo, nome, md FROM peca WHERE id = ?", [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).optional()?;
        Ok(linha.and_then(|(tipo, nome, md)| Some(Peca { id: id.into(), nome, ..Peca::de_md(Tipo::ler(&tipo)?, &md) })))
    }

    /// Cria ou substitui, e devolve o id. O nome é único entre as do mesmo tipo: é por ele que o modelo chama.
    pub fn guardar_peca(&self, p: &Peca) -> Result<String> {
        p.conferir()?;
        let nome = p.nome.split_whitespace().collect::<Vec<_>>().join(" ");
        if self.pecas()?.iter().any(|o| o.tipo == p.tipo && o.id != p.id && ordem(&o.nome) == ordem(&nome)) {
            bail!(tf!("já existe outro com o nome “{nome}”"));
        }
        let id = if p.id.is_empty() { uuid::Uuid::new_v4().to_string() } else { p.id.clone() };
        self.conn.execute(
            "INSERT INTO peca VALUES (?1, ?2, ?3, ?4) ON CONFLICT (id) DO UPDATE SET nome = ?3, md = ?4",
            params![id, p.tipo.chave(), nome, p.para_md()],
        )?;
        Ok(id)
    }

    pub fn excluir_peca(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM peca WHERE id = ?", [id])?;
        Ok(())
    }

    /// Põe o agente ou a persona na sessão, ou tira.
    pub fn mudar_perfil(&self, sessao: &str, id: Option<&str>) -> Result<()> {
        self.mudar_meta(sessao, |m| m["persona_id"] = json!(id))
    }

    pub fn servidores_mcp(&self) -> Result<Vec<mcp::Servidor>> {
        self.preferencia_json("servidores_mcp")
    }

    pub fn guardar_servidores_mcp(&self, s: &[mcp::Servidor]) -> Result<()> {
        self.guardar_preferencia("servidores_mcp", &serde_json::to_string(s)?)
    }

    /// Os que a sessão escolheu e estão ativos. Sem escolha, nenhum: cada um ocupa memória e a janela do modelo.
    pub fn mcp_da_sessao(&self, config: &Config) -> Result<Vec<mcp::Servidor>> {
        let Some(nomes) = config.enabled_mcp_servers.as_ref().filter(|n| !n.is_empty()) else { return Ok(Vec::new()) };
        Ok(self.servidores_mcp()?.into_iter().filter(|s| !s.desligado && nomes.contains(&s.nome)).collect())
    }

    pub fn mudar_mcp(&self, sessao: &str, nomes: &[String]) -> Result<()> {
        self.mudar_meta(sessao, |m| m["enabled_mcp_servers"] = json!(nomes))
    }

    pub fn preferencia(&self, chave: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT valor FROM preferencia WHERE chave = ?", [chave], |r| r.get(0)).optional()?)
    }

    pub fn guardar_preferencia(&self, chave: &str, valor: &str) -> Result<()> {
        self.conn.execute("INSERT INTO preferencia VALUES (?1, ?2) ON CONFLICT (chave) DO UPDATE SET valor = ?2", params![chave, valor])?;
        Ok(())
    }

    /// Uma preferência guardada como JSON.
    fn preferencia_json<T: serde::de::DeserializeOwned + Default>(&self, chave: &str) -> Result<T> {
        Ok(self.preferencia(chave)?.map(|t| serde_json::from_str(&t)).transpose().with_context(|| format!("preferência {chave}"))?.unwrap_or_default())
    }

    pub fn gerador(&self) -> Result<Gerador> {
        self.preferencia_json("gerador_de_imagem")
    }

    pub fn guardar_gerador(&self, g: &Gerador) -> Result<()> {
        self.guardar_preferencia("gerador_de_imagem", &serde_json::to_string(g)?)
    }

    /// O buscador da web. Enquanto não se escolhe um aqui, vale o do Cerne Code.
    pub fn busca(&self) -> Result<Busca> {
        Ok(if self.preferencia("busca")?.is_some() { self.preferencia_json("busca")? } else { Busca::do_cerne() })
    }

    pub fn guardar_busca(&self, b: &Busca) -> Result<()> {
        self.guardar_preferencia("busca", &serde_json::to_string(b)?)
    }

    pub fn aparencia(&self) -> Result<Aparencia> {
        self.preferencia_json("aparencia")
    }

    pub fn guardar_aparencia(&self, a: &Aparencia) -> Result<()> {
        self.guardar_preferencia("aparencia", &serde_json::to_string(a)?)
    }

    pub fn servidores_de_imagem(&self) -> Result<Vec<Servidor>> {
        self.preferencia_json("servidores_de_imagem")
    }

    pub fn guardar_servidores_de_imagem(&self, s: &[Servidor]) -> Result<()> {
        self.guardar_preferencia("servidores_de_imagem", &serde_json::to_string(s)?)
    }

    /// O modelo já mostrou que aceita imagem, ou a conexão veio do Cerne Code marcada assim.
    pub fn ve_imagens(&self, conexao: &Conexao, modelo: &str) -> Result<bool> {
        Ok(conexao.visao || self.preferencia(&chave_da_visao(conexao, modelo))?.is_some())
    }

    pub fn guardar_que_ve(&self, conexao: &Conexao, modelo: &str) -> Result<()> {
        self.guardar_preferencia(&chave_da_visao(conexao, modelo), "sim")
    }

    pub fn mudar_pastas(&self, sessao: &str, pastas: &[FolderEntry]) -> Result<()> {
        // tirar todas as pastas, ou pôr a primeira, não pode deixar um YOLO antigo voltar sozinho
        let era_chat = self.sessao(sessao)?.config.pastas().is_empty();
        self.mudar_meta(sessao, |m| {
            if era_chat || pastas.is_empty() {
                m["execution_mode"] = json!(ExecutionMode::Manual);
            }
            m["extra_read_paths"] = json!(pastas);
            // das sessões antigas: sem isto, tirar todas as pastas traria esta de volta
            m["project_root"] = Value::Null;
        })
    }

    pub fn mudar_modo(&self, sessao: &str, modo: ExecutionMode) -> Result<()> {
        anyhow::ensure!(modo != ExecutionMode::Yolo || !self.sessao(sessao)?.config.pastas().is_empty(), t!("o YOLO precisa de uma pasta: adicione uma em Pastas"));
        self.mudar_meta(sessao, |m| m["execution_mode"] = json!(modo))
    }

    pub fn mudar_modelo(&self, sessao: &str, conexao: &Conexao, modelo: &str, contexto: Option<u32>) -> Result<()> {
        self.mudar_meta(sessao, |m| apontar(m, Some(conexao), modelo, contexto))
    }

    /// O que o modelo pode receber: do começo da janela em diante, sem o prompt de sistema antigo.
    /// Com `max_bytes`, uma sessão sem começo gravado vem só pelo fim, até cerca desse tamanho.
    pub fn para_o_modelo(&self, sessao: &str, max_bytes: Option<i64>) -> Result<Vec<(i64, ChatMessage)>> {
        let gravado: Option<i64> = self.conn.query_row(&format!("SELECT {INICIO} FROM session WHERE id = ?"), [sessao], |r| r.get(0))?;
        let inicio = match (gravado, max_bytes) {
            (Some(i), _) => i,
            (None, None) => 0,
            (None, Some(max_bytes)) => {
                let mut st = self.conn.prepare_cached(
                    "SELECT seq, octet_length(content) + coalesce(octet_length(tool_calls), 0) FROM message WHERE session_id = ? ORDER BY seq DESC",
                )?;
                let mut linhas = st.query([sessao])?;
                let (mut inicio, mut soma) = (0, 0);
                while let Some(r) = linhas.next()? {
                    soma += r.get::<_, i64>(1)?;
                    inicio = r.get(0)?;
                    if soma > max_bytes {
                        break;
                    }
                }
                inicio
            }
        };
        let mut st = self.conn.prepare_cached(
            "SELECT seq, role, content, tool_calls, tool_call_id, name, extra FROM message
             WHERE session_id = ? AND seq >= ? AND NOT (seq = 0 AND role = 'system') AND role NOT IN ('midia-pedido', 'midia') ORDER BY seq",
        )?;
        let linhas = st.query_map(params![sessao, inicio], |r| {
            let json = |i: usize| -> rusqlite::Result<Value> {
                Ok(r.get::<_, Option<String>>(i)?.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
            };
            Ok((r.get(0)?, ChatMessage {
                role: r.get(1)?,
                content: r.get(2)?,
                tool_calls: serde_json::from_value(json(3)?).unwrap_or_default(),
                tool_call_id: r.get(4)?,
                name: r.get(5)?,
                images: serde_json::from_value(json(6)?["images"].take()).unwrap_or_default(),
                display_content: None,
            }))
        })?;
        Ok(linhas.collect::<rusqlite::Result<_>>()?)
    }

    /// Avança o começo da janela do modelo. Nunca recua: o que já saiu do envio não volta.
    pub fn avancar_janela(&self, sessao: &str, inicio: i64) -> Result<()> {
        self.conn.prepare_cached("UPDATE session SET inicio_janela = ?1 WHERE id = ?2 AND coalesce(inicio_janela, -1) < ?1")?.execute(params![inicio, sessao])?;
        Ok(())
    }

    /// O resumo do que o modelo não recebe mais, vazio se não há.
    pub fn resumo(&self, sessao: &str) -> Result<String> {
        Ok(self.conn.query_row("SELECT resumo FROM session WHERE id = ?", [sessao], |r| r.get(0))?)
    }

    /// `ate`: a primeira mensagem que o resumo não cobre.
    pub fn guardar_resumo(&self, sessao: &str, texto: &str, ate: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE session SET resumo = ?1, resumo_ate = ?2, alterada = 1 WHERE id = ?3 AND coalesce(resumo_ate, -1) < ?2",
            params![texto, ate, sessao],
        )?;
        Ok(())
    }

    /// O modelo passa a receber só o que vier daqui em diante. O chat não muda.
    pub fn esquecer_conversa(&self, sessao: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE session SET resumo = '', alterada = 1,
                inicio_janela = (SELECT coalesce(max(seq) + 1, 0) FROM message WHERE session_id = ?1) WHERE id = ?1",
            [sessao],
        )?;
        Ok(())
    }

    pub fn memoria(&self, sessao: &str) -> Result<String> {
        Ok(self.conn.query_row("SELECT coalesce(memoria, '') FROM session WHERE id = ?", [sessao], |r| r.get(0))?)
    }

    pub fn guardar_memoria(&self, sessao: &str, texto: &str) -> Result<()> {
        self.conn.execute("UPDATE session SET memoria = ?, alterada = 1 WHERE id = ?", params![texto, sessao])?;
        Ok(())
    }

    /// Grava a edição do usuário. `false`, sem gravar, se a memória não é mais a que ele começou a editar.
    pub fn trocar_memoria(&self, sessao: &str, antes: &str, texto: &str) -> Result<bool> {
        let n = self.conn.execute("UPDATE session SET memoria = ?, alterada = 1 WHERE id = ? AND coalesce(memoria, '') = ?", params![texto, sessao, antes])?;
        Ok(n == 1)
    }

    /// `limpar`: cada item da fila começa sem a conversa dos anteriores.
    pub fn mudar_fila(&self, sessao: &str, caminho: &str, limpar: bool) -> Result<()> {
        self.mudar_meta(sessao, |m| {
            m["plain_queue_path"] = json!((!caminho.is_empty()).then_some(caminho));
            let mut ctx: FixedContextState = serde_json::from_value(m["fixed_context"].clone()).unwrap_or_default();
            ctx.clear_per_item = limpar;
            // o resumo do deslizante traria de volta os itens anteriores
            ctx.rolling &= !limpar;
            m["fixed_context"] = json!(ctx);
        })
    }

    pub fn mudar_ctx(&self, sessao: &str, ctx: &FixedContextState) -> Result<()> {
        self.mudar_meta(sessao, |m| m["fixed_context"] = json!(ctx))
    }

    pub fn conexoes(&self) -> Result<Vec<Conexao>> {
        let mut st = self.conn.prepare_cached("SELECT id, kind, label, base_url, context_length, vision FROM connection ORDER BY rowid")?;
        let linhas = st.query_map([], |r| {
            Ok((r.get::<_, String>(1)?, r.get(0)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
        })?;
        linhas
            .map(|l| {
                let (tipo, id, nome, url, contexto, visao) = l?;
                Ok(Conexao { id, tipo: serde_json::from_value(json!(tipo)).with_context(|| format!("tipo de conexão {tipo}"))?, nome, url, contexto, visao })
            })
            .collect()
    }

    pub fn guardar_conexao(&self, c: &Conexao) -> Result<()> {
        self.conn.execute(
            "INSERT INTO connection (id, kind, label, base_url, context_length, vision) VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET label = excluded.label, base_url = excluded.base_url,
                                            context_length = excluded.context_length, vision = excluded.vision",
            params![c.id, json!(c.tipo).as_str(), c.nome, c.url, c.contexto, c.visao],
        )?;
        Ok(())
    }

    /// Os modelos que o usuário pôs na conexão: os que o servidor não lista, ou com um contexto próprio.
    pub fn modelos(&self, conexao: &str) -> Result<Vec<Modelo>> {
        self.preferencia_json(&chave_dos_modelos(conexao))
    }

    pub fn guardar_modelos(&self, conexao: &str, modelos: &[Modelo]) -> Result<()> {
        self.guardar_preferencia(&chave_dos_modelos(conexao), &serde_json::to_string(modelos)?)
    }

    /// As sessões que a usam ficam, e pedem outro modelo no próximo envio.
    pub fn excluir_conexao(&self, id: &str) -> Result<()> {
        self.esquecer_visao(id)?;
        self.conn.execute("DELETE FROM preferencia WHERE chave = ?", [chave_dos_modelos(id)])?;
        self.conn.execute("DELETE FROM connection WHERE id = ?", [id])?;
        Ok(())
    }

    /// Quais modelos da conexão aceitam imagem: com outro endereço, é preciso perguntar de novo.
    pub fn esquecer_visao(&self, id: &str) -> Result<()> {
        let comeco = format!("visao:{id}:");
        self.conn.execute("DELETE FROM preferencia WHERE substr(chave, 1, length(?1)) = ?1", [comeco])?;
        Ok(())
    }

    /// A sessão tem conversa ou ajuste feito neste app?
    pub fn alterada(&self, sessao: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT alterada FROM session WHERE id = ?", [sessao], |r| r.get(0)).optional()?.unwrap_or(false))
    }
}

/// Título de uma sessão que ainda não tem mensagem.
const NOVA: Texto = fixo!("Nova sessão");

fn apontar(meta: &mut Value, conexao: Option<&Conexao>, modelo: &str, contexto: Option<u32>) {
    meta["provider"] = conexao.map_or(json!(""), |c| json!(c.tipo));
    meta["custom_provider_id"] = json!(conexao.map(|c| &c.id));
    meta["model"] = json!(modelo);
    meta["context_length"] = json!(contexto);
}

fn chave_dos_modelos(conexao: &str) -> String {
    format!("modelos:{conexao}")
}

fn chave_da_excluida(sessao: &str) -> String {
    format!("excluida:{sessao}")
}

fn nome_do_grupo(nome: &str) -> Result<String> {
    let nome: String = nome.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
    anyhow::ensure!(!nome.is_empty(), t!("a pasta precisa de um nome"));
    Ok(nome)
}

fn chave_da_visao(c: &Conexao, modelo: &str) -> String {
    format!("visao:{}:{modelo}", c.id)
}

fn linha(r: &Row<'_>) -> rusqlite::Result<Linha> {
    fn json<T: serde::de::DeserializeOwned>(r: &Row<'_>, i: usize) -> rusqlite::Result<Option<T>> {
        Ok(r.get::<_, Option<String>>(i)?.and_then(|j| serde_json::from_str(&j).ok()))
    }
    Ok(Linha {
        seq: r.get(0)?,
        papel: r.get(1)?,
        nome: r.get(2)?,
        texto: r.get(3)?,
        tamanho: r.get(4)?,
        tool_calls: r.get(5)?,
        imagens: json(r, 6)?.unwrap_or_default(),
        tool_call_id: r.get(7)?,
        par: r.get(8)?,
        medida: json(r, 9)?.unwrap_or_default(),
        turno: json(r, 10)?,
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn varias_janelas_migram_uma_vez_so() {
        let arq = std::env::temp_dir().join(format!("cerne-bui-migra-{}.db", std::process::id()));
        for rodada in 0..50 {
            let conn = Connection::open(&arq).unwrap();
            conn.pragma_update(None, "journal_mode", "WAL").unwrap();
            conn.execute_batch(ESQUEMA).unwrap(); // um banco da versão 1
            conn.pragma_update(None, "user_version", 1).unwrap();
            drop(conn);
            let abrir: Vec<_> = (0..6).map(|_| std::thread::spawn({ let a = arq.clone(); move || Banco::abrir(&a).map(|_| ()) })).collect();
            for a in abrir {
                a.join().unwrap().unwrap_or_else(|e| panic!("rodada {rodada}: {e:#}"));
            }
            for fim in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{fim}", arq.display()));
            }
        }
    }

    #[test]
    fn grupos_tem_dois_niveis_e_excluir_solta() {
        let arq = std::env::temp_dir().join(format!("cerne-bui-grupo-{}.db", std::process::id()));
        let b = Banco::abrir(&arq).unwrap();
        let s = b.criar_sessao(None, "", None, &[]).unwrap();
        let z = b.criar_grupo("  Zebra  azul ", None).unwrap();
        let a = b.criar_grupo("Água", None).unwrap();
        let sub = b.criar_grupo("dentro", Some(&a)).unwrap();
        assert!(b.criar_grupo("fundo", Some(&sub)).is_err() && b.criar_grupo(" ", None).is_err() && b.criar_grupo("x", Some("sumiu")).is_err());
        assert_eq!(b.grupos().unwrap().iter().map(|g| g.nome.as_str()).collect::<Vec<_>>(), ["Água", "dentro", "Zebra azul"]);
        b.mover_sessao(&s, Some(&sub)).unwrap();
        assert!(b.mover_sessao(&s, Some("sumiu")).is_err());
        b.abrir_grupo(&z, false).unwrap();
        b.excluir_grupo(&a).unwrap();
        let g = b.grupos().unwrap();
        assert!(g.len() == 2 && g[0].mae.is_none() && !g[1].aberto);
        assert_eq!(b.sessao(&s).unwrap().grupo, Some(sub.clone()));
        b.excluir_grupo(&sub).unwrap();
        assert_eq!(b.sessao(&s).unwrap().grupo, None);
        drop(b);
        for fim in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{fim}", arq.display()));
        }
    }

    #[test]
    fn yolo_so_com_pasta() {
        let arq = std::env::temp_dir().join(format!("cerne-bui-yolo-{}.db", std::process::id()));
        let b = Banco::abrir(&arq).unwrap();
        let pasta = [FolderEntry { path: "/tmp".into(), mode: FolderMode::ReadWrite }];
        let modo = |id: &str| b.sessao(id).unwrap().config.execution_mode;
        let id = b.criar_sessao(None, "", None, &[]).unwrap();
        assert!(modo(&id) == ExecutionMode::Manual && b.mudar_modo(&id, ExecutionMode::Yolo).is_err());
        b.mudar_pastas(&id, &pasta).unwrap();
        assert!(modo(&id) == ExecutionMode::Manual);
        b.mudar_modo(&id, ExecutionMode::Yolo).unwrap();
        b.mudar_pastas(&id, &pasta).unwrap();
        assert!(modo(&id) == ExecutionMode::Yolo, "mudar as pastas de uma sessão de código não mexe no modo");
        // virar chat e voltar não devolve o YOLO
        b.mudar_pastas(&id, &[]).unwrap();
        b.mudar_pastas(&id, &pasta).unwrap();
        assert!(modo(&id) == ExecutionMode::Manual);
        // importada do Cerne Code: YOLO sem pasta
        b.mudar_pastas(&id, &[]).unwrap();
        b.mudar_meta(&id, |m| m["execution_mode"] = json!("yolo")).unwrap();
        assert!(modo(&id) == ExecutionMode::Manual);
        b.mudar_pastas(&id, &pasta).unwrap();
        assert!(modo(&id) == ExecutionMode::Manual);
        drop(b);
        for fim in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{fim}", arq.display()));
        }
    }
}
