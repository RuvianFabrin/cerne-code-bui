//! Comandos em segundo plano (`run_command` com `background: true`), como em `agent/background.rs` do
//! Cerne Code: a saída fica na memória, limitada, e o fim do comando vira uma nota na conversa.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Result, anyhow};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Child;

use super::shell;
use crate::lingua::tf;

const MAX_OUTPUT_LINES: usize = 2_000;
/// Comandos já encerrados que continuam consultáveis.
const MAX_ENCERRADOS: usize = 50;

type Saida = Arc<Mutex<VecDeque<String>>>;

/// Um comando que terminou sozinho.
pub struct Concluido {
    pub sessao: String,
    /// O que o modelo lê.
    pub nota: String,
    /// O que a tela mostra.
    pub resumo: String,
}

struct Trabalho {
    child: Child,
    pid: Option<u32>,
    command: String,
    sessao: String,
    saida: Saida,
    ordem: usize,
}

#[derive(Default)]
pub struct Trabalhos {
    todos: Mutex<HashMap<String, Trabalho>>,
    ao_concluir: OnceLock<Arc<dyn Fn(Concluido) + Send + Sync>>,
}

impl Trabalhos {
    /// Quem recebe o aviso de cada comando que termina sozinho. Vale o primeiro chamado.
    pub fn ao_concluir(&self, f: impl Fn(Concluido) + Send + Sync + 'static) {
        let _ = self.ao_concluir.set(Arc::new(f));
    }

    pub fn start(&self, pasta: &Path, command: &str, sessao: &str) -> Result<String> {
        let mut cmd = shell::build_shell_command(command);
        shell::apply_process_group(&mut cmd);
        cmd.current_dir(pasta).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| anyhow!("nao foi possivel iniciar o comando em segundo plano: {e}"))?;
        let id = uuid::Uuid::new_v4().to_string();
        let saida = Saida::default();
        let leitores = [
            child.stdout.take().map(|s| tokio::spawn(ler(s, saida.clone(), ""))),
            child.stderr.take().map(|s| tokio::spawn(ler(s, saida.clone(), "[stderr] "))),
        ];

        let mut todos = self.todos.lock().unwrap();
        let ordem = todos.values().map(|t| t.ordem + 1).max().unwrap_or(0);
        let mut encerrados: Vec<_> = todos.iter_mut().filter_map(|(id, t)| t.child.try_wait().ok().flatten().map(|_| (t.ordem, id.clone()))).collect();
        encerrados.sort();
        for (_, id) in encerrados.iter().take(encerrados.len().saturating_sub(MAX_ENCERRADOS)) {
            todos.remove(id);
        }
        todos.insert(id.clone(), Trabalho { pid: child.id(), child, command: command.into(), sessao: sessao.into(), saida: saida.clone(), ordem });
        drop(todos);

        if let Some(avisar) = self.ao_concluir.get().cloned() {
            let (id, command, sessao) = (id.clone(), command.to_string(), sessao.to_string());
            tokio::spawn(async move {
                // os dois fluxos fecharam: o comando acabou
                for l in leitores.into_iter().flatten() {
                    let _ = l.await;
                }
                let linhas: Vec<String> = saida.lock().unwrap().iter().cloned().collect();
                let fim = linhas[linhas.len().saturating_sub(12)..].join("\n");
                avisar(Concluido {
                    sessao,
                    nota: format!("[Comando em segundo plano concluido]\ncomando: {command}\nid: {id}\noutput (ultimas {MAX_OUTPUT_LINES} linhas):\n{}", linhas.join("\n")),
                    resumo: tf!("Comando em segundo plano concluído: {command}\n\n{fim}"),
                });
            });
        }
        Ok(id)
    }

    pub fn read_output(&self, id: &str) -> Result<String> {
        let mut todos = self.todos.lock().unwrap();
        let t = todos.get_mut(id).ok_or_else(|| nao_achei(id))?;
        let status = status(&mut t.child);
        let saida = t.saida.lock().unwrap().iter().cloned().collect::<Vec<_>>().join("\n");
        Ok(format!("comando: {}\nstatus: {status}\noutput (ultimas {MAX_OUTPUT_LINES} linhas):\n{saida}", t.command))
    }

    pub async fn stop(&self, id: &str) -> Result<String> {
        let mut t = self.todos.lock().unwrap().remove(id).ok_or_else(|| nao_achei(id))?;
        if let (Some(pid), Ok(None)) = (t.pid, t.child.try_wait()) {
            let _ = tokio::task::spawn_blocking(move || shell::kill_pid_tree_blocking(pid)).await;
        }
        Ok(format!("comando '{}' (id {id}) encerrado", t.command))
    }

    pub fn list(&self) -> String {
        let mut todos = self.todos.lock().unwrap();
        if todos.is_empty() {
            return "nenhum comando em segundo plano".to_string();
        }
        let mut linhas: Vec<_> = todos.iter_mut().map(|(id, t)| (t.ordem, format!("{id}\t{}\t{}", status(&mut t.child), t.command))).collect();
        linhas.sort();
        linhas.into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n")
    }

    /// Há comandos desta sessão ainda rodando.
    pub fn rodando(&self, sessao: &str) -> bool {
        self.todos.lock().unwrap().values_mut().any(|t| t.sessao == sessao && matches!(t.child.try_wait(), Ok(None)))
    }

    /// Ao excluir a sessão. Espera os processos: não chamar na thread da tela.
    pub fn encerrar_da(&self, sessao: &str) {
        let dela: Vec<_> = self.todos.lock().unwrap().extract_if(|_, t| t.sessao == sessao).collect();
        for (_, mut t) in dela {
            if let (Some(pid), Ok(None)) = (t.pid, t.child.try_wait()) {
                shell::kill_pid_tree_blocking(pid);
            }
        }
    }

    /// Ao fechar o app.
    pub fn encerrar_todos(&self) {
        for (_, mut t) in self.todos.lock().unwrap().drain() {
            if let (Some(pid), Ok(None)) = (t.pid, t.child.try_wait()) {
                shell::kill_pid_tree_blocking(pid);
            }
        }
    }
}

fn nao_achei(id: &str) -> anyhow::Error {
    anyhow!("job em segundo plano '{id}' nao encontrado (id errado, ou ja foi parado)")
}

fn status(child: &mut Child) -> String {
    match child.try_wait() {
        Ok(Some(s)) => format!("encerrado (codigo {})", s.code().map_or("desconhecido".into(), |c| c.to_string())),
        Ok(None) => "rodando".into(),
        Err(e) => format!("erro ao verificar status: {e}"),
    }
}

async fn ler(fluxo: impl AsyncRead + Unpin, saida: Saida, prefixo: &str) {
    let mut fluxo = BufReader::new(fluxo);
    let mut linha = Vec::new();
    // bytes, não `lines()`: uma saída que não é UTF-8 interromperia a leitura
    while matches!(fluxo.read_until(b'\n', &mut linha).await, Ok(n) if n > 0) {
        let texto = shell::strip_ansi(&shell::decode_output(&linha));
        let mut s = saida.lock().unwrap();
        s.push_back(format!("{prefixo}{}", texto.trim_end_matches(['\n', '\r'])));
        if s.len() > MAX_OUTPUT_LINES {
            s.pop_front();
        }
        linha.clear();
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[tokio::test]
    async fn encerra_so_os_da_sessao() {
        let t = std::sync::Arc::new(Trabalhos::default());
        for s in ["a", "b"] {
            t.start(&std::env::temp_dir(), "sleep 30", s).unwrap();
        }
        assert!(t.rodando("a") && t.rodando("b"));
        let outro = t.clone();
        tokio::task::spawn_blocking(move || outro.encerrar_da("a")).await.unwrap();
        assert!(!t.rodando("a") && t.rodando("b"));
        t.encerrar_todos();
    }

    #[tokio::test]
    async fn avisa_no_fim_e_para_um_que_ainda_roda() {
        let t = Trabalhos::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        t.ao_concluir(move |c| drop(tx.send(c)));
        let pasta = std::env::temp_dir();
        t.start(&pasta, "echo olá", "s1").unwrap();
        let c = rx.recv().await.unwrap();
        assert!(c.sessao == "s1" && c.nota.ends_with("olá") && c.resumo.contains("echo olá"));

        let id = t.start(&pasta, "echo a; sleep 60", "s1").unwrap();
        assert!(t.list().contains("rodando") && t.read_output(&id).unwrap().contains("status: rodando"));
        t.stop(&id).await.unwrap();
        assert!(t.read_output(&id).is_err());
    }
}
