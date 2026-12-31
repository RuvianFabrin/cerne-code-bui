//! Gerar imagem: pela ferramenta `generate_image`, que o modelo chama, ou direto da caixa de texto. Também
//! liga os servidores locais do usuário. Copiado do Cerne Code (`agent/image_gen.rs`).

use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::{Child, Command};

use super::*;
use crate::provedor::imagem::{self, Servidor};
use crate::lingua::{t, tf};

/// Papéis das mensagens da geração direta. O modelo nunca as recebe (ver `Banco::para_o_modelo`).
pub const PEDIDO: &str = "midia-pedido";
pub const RESULTADO: &str = "midia";
pub const FERRAMENTA: &str = "generate_image";

/// Igual à do Cerne Code: não alterar.
pub fn specs() -> Vec<ToolSpec> {
    vec![ferramentas::spec(
        FERRAMENTA,
        "Gera uma ou mais imagens a partir de um prompt de texto, usando a conexao de geracao de imagem configurada em Configuracoes. As imagens aparecem na resposta E sao salvas em disco (pasta 'generated_images' na raiz do projeto, se a sessao tiver uma). Use pra pedidos explicitos de gerar/criar imagem - nao serve pra editar uma imagem existente.",
        serde_json::json!({
            "type": "object",
            "properties": {
                "prompt": { "type": "string", "description": "Descricao da imagem a gerar, em detalhe" },
                "n": { "type": "integer", "description": "Quantas variacoes gerar de uma vez (padrao 1)" }
            },
            "required": ["prompt"]
        }),
    )]
}

/// Ao sair de cena, leva junto o `python` que o `uv` abriu.
struct Filho(Child);

impl Filho {
    fn vivo(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Filho {
    fn drop(&mut self) {
        if self.vivo()
            && let Some(pid) = self.0.id()
        {
            shell::kill_pid_tree_blocking(pid);
        }
    }
}

/// Os servidores que este app ligou.
#[derive(Default)]
pub struct Servidores {
    filhos: Mutex<HashMap<String, Filho>>,
    /// Uma partida por vez: duas sessões gerando juntas não sobem o mesmo servidor duas vezes.
    partida: tokio::sync::Mutex<()>,
}

impl Servidores {
    pub fn rodando(&self, id: &str) -> bool {
        self.filhos.lock().unwrap().get_mut(id).is_some_and(Filho::vivo)
    }

    pub fn parar(&self, id: &str) {
        let filho = self.filhos.lock().unwrap().remove(id);
        drop(filho);
    }

    pub fn parar_todos(&self) {
        let todos = std::mem::take(&mut *self.filhos.lock().unwrap());
        drop(todos);
    }

    /// Sobe o servidor e espera ele responder em `/health`. O modelo só carrega na primeira geração.
    pub async fn iniciar(&self, s: &Servidor, registro: &Path) -> Result<()> {
        let _uma = self.partida.lock().await;
        if self.rodando(&s.id) {
            return Ok(());
        }
        let pasta = Path::new(&s.working_dir);
        if !pasta.is_dir() {
            bail!(tf!("a pasta do servidor de imagem não existe: {}", s.working_dir));
        }
        if let Some(p) = registro.parent() {
            std::fs::create_dir_all(p)?;
        }
        let saida = std::fs::File::create(registro)?;
        let mut cmd = Command::new("uv");
        cmd.args(["run", "uvicorn", "server:app", "--host", "127.0.0.1", "--port"])
            .arg(s.port.to_string())
            .current_dir(pasta)
            .env("MODEL_PIPELINE", &s.model_pipeline)
            .env("MODEL_PATH", &s.model_path)
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::null())
            .stdout(saida.try_clone()?)
            .stderr(saida);
        shell::apply_process_group(&mut cmd);
        let mut filho = Filho(cmd.spawn().context(t!("não consegui iniciar o `uv`: confira se está instalado e no PATH"))?);
        let http = reqwest::Client::new();
        let limite = Instant::now() + Duration::from_secs(30);
        loop {
            let responde = http.get(format!("http://127.0.0.1:{}/health", s.port)).timeout(Duration::from_secs(2)).send().await.is_ok_and(|r| r.status().is_success());
            // conferido depois da resposta: ela pode ser de outro programa na mesma porta
            if !filho.vivo() {
                bail!(tf!("o servidor de imagem fechou logo ao iniciar. Veja se a porta {} já está em uso e se `uv sync` já rodou na pasta. Registro: {}\n{}", s.port, registro.display(), fim_do_registro(registro)));
            }
            if responde {
                self.filhos.lock().unwrap().insert(s.id.clone(), filho);
                return Ok(());
            }
            if Instant::now() >= limite {
                bail!(tf!("o servidor de imagem não respondeu em 30 s na porta {}. Registro: {}\n{}", s.port, registro.display(), fim_do_registro(registro)));
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }
}

fn fim_do_registro(arq: &Path) -> String {
    let texto = String::from_utf8_lossy(&std::fs::read(arq).unwrap_or_default()).into_owned();
    let linhas: Vec<&str> = texto.lines().collect();
    linhas[linhas.len().saturating_sub(4)..].join("\n")
}

pub fn registro(dados: &Path, id: &str) -> PathBuf {
    dados.join("cache").join(format!("servidor-{}.log", nome_de_arquivo(id)))
}

/// Gera com o gerador configurado, ligando antes o servidor dele se preciso. Devolve PNGs.
pub async fn gerar(amb: &Ambiente, prompt: &str, imagens: &[String], n: u32, avisar: &(dyn Fn(Evento) + Send + Sync)) -> Result<Vec<Vec<u8>>> {
    let (g, servidores, conexoes) = {
        let b = Banco::abrir(&amb.banco)?;
        (b.gerador()?, b.servidores_de_imagem()?, b.conexoes()?)
    };
    if let Some(s) = servidores.iter().find(|s| s.id == g.servidor)
        && !amb.servidores.rodando(&s.id)
    {
        avisar(Evento::Estado(tf!("Iniciando {}…", s.label)));
        amb.servidores.iniciar(s, &registro(&amb.pasta, &s.id)).await?;
    }
    avisar(Evento::Estado(t!("Gerando imagem…").into()));
    let g2 = g.clone();
    let l = tokio::task::spawn_blocking(move || g2.ligar(&conexoes)).await??;
    imagem::gerar(&l, &g.model, prompt, imagens, n, &g.parameters).await
}

/// `generated_images` na primeira pasta com escrita da sessão; sem uma, uma pasta ao lado do banco.
fn destino(amb: &Ambiente, sessao: &Sessao) -> PathBuf {
    match sessao.config.pastas().iter().find(|p| p.mode == FolderMode::ReadWrite && Path::new(&p.path).is_dir()) {
        Some(p) => Path::new(&p.path).join("generated_images"),
        None => amb.pasta.join("imagens").join(&sessao.id),
    }
}

/// Um arquivo por imagem, sem nunca escrever por cima.
fn salvar(pasta: &Path, prompt: &str, imagens: &[Vec<u8>]) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(pasta)?;
    let nome = nome_de_arquivo(prompt);
    imagens
        .iter()
        .map(|b| {
            let c = pasta.join(format!("{nome}-{}.png", &uuid::Uuid::new_v4().simple().to_string()[..12]));
            std::io::Write::write_all(&mut std::fs::File::create_new(&c)?, b)?;
            Ok(c)
        })
        .collect()
}

/// O prompt nunca vira caminho: só letras, números e hífen.
fn nome_de_arquivo(prompt: &str) -> String {
    let limpo: String = prompt.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let nome: String = limpo.split_whitespace().collect::<Vec<_>>().join("-").chars().take(40).collect();
    let nome = nome.trim_matches('-');
    if nome.is_empty() { "imagem".into() } else { nome.into() }
}

/// O que vai para a conversa: o texto com os caminhos e as imagens reduzidas. As inteiras ficam no disco.
async fn guardar(amb: &Ambiente, sessao: &Sessao, prompt: &str, imagens: Vec<Vec<u8>>) -> Result<(Result<Vec<PathBuf>>, Vec<String>)> {
    let (pasta, prompt) = (destino(amb, sessao), prompt.to_string());
    tokio::task::spawn_blocking(move || {
        let salvas = salvar(&pasta, &prompt, &imagens);
        Ok((salvas, imagens.iter().map(|b| anexos::reduzida(b)).collect::<Result<_>>()?))
    })
    .await?
}

/// A ferramenta do modelo.
pub async fn ferramenta(amb: &Ambiente, sessao: &Sessao, args: &Value, avisar: &Avisar) -> Result<(String, Vec<String>)> {
    let prompt = args["prompt"].as_str().context("prompt obrigatorio")?;
    let n = args["n"].as_u64().unwrap_or(1).clamp(1, 8) as u32;
    let imagens = gerar(amb, prompt, &[], n, avisar.as_ref()).await.context("geracao de imagem falhou")?;
    let total = imagens.len();
    let (salvas, imagens) = guardar(amb, sessao, prompt, imagens).await?;
    let nota = match salvas {
        Ok(c) => format!(" Salvo em: {}.", c.iter().map(|c| c.display().to_string()).collect::<Vec<_>>().join(", ")),
        Err(e) => format!(" (nao foi possivel salvar em disco: {e:#})"),
    };
    Ok((format!("{total} imagem(ns) gerada(s).{nota}"), imagens))
}

/// Direto da caixa de texto, sem passar pelo modelo da conversa. O pedido já está gravado na sessão.
pub async fn direto(amb: Arc<Ambiente>, sessao: String, prompt: String, imagens: Vec<String>, avisar: Avisar, parar: Arc<Notify>) {
    let trabalho = async {
        let s = Banco::abrir(&amb.banco)?.sessao(&sessao)?;
        let feito = async {
            let novas = gerar(&amb, &prompt, &imagens, 1, avisar.as_ref()).await?;
            let (salvas, novas) = guardar(&amb, &s, &prompt, novas).await?;
            let texto = match salvas {
                Ok(c) => c.iter().map(|c| tf!("Salva em `{}`", c.display())).collect::<Vec<_>>().join("\n\n"),
                Err(e) => tf!("Não consegui salvar em disco: {e:#}"),
            };
            anyhow::Ok(ChatMessage { images: novas, ..mensagem(RESULTADO, texto) })
        };
        // o erro fica na conversa, junto do pedido
        let m = feito.await.unwrap_or_else(|e| mensagem(RESULTADO, tf!("Não consegui gerar a imagem.\n\n```\n{e:#}\n```")));
        Banco::abrir(&amb.banco)?.acrescentar(&sessao, &m)?;
        avisar(Evento::Gravou);
        Ok(())
    };
    conduzir(&amb, &sessao, &avisar, &parar, &Mutex::default(), trabalho).await;
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn nomes_de_arquivo_seguros_e_unicos() {
        assert_eq!(nome_de_arquivo("Um Gato, à noite!"), "um-gato-à-noite");
        assert_eq!(nome_de_arquivo("../../etc/passwd"), "etc-passwd");
        assert_eq!(nome_de_arquivo("!!!"), "imagem");
        assert_eq!(nome_de_arquivo(&"a".repeat(200)).len(), 40);
    }

    /// Sobe um servidor de mentira com o `uv` do PATH trocado: `cargo test -- --ignored servidor_local`.
    #[tokio::test]
    #[ignore = "usa o uv e o python do sistema"]
    async fn servidor_local_sobe_e_morre_com_os_filhos() {
        let dir = std::env::temp_dir().join(format!("cerne-bui-uv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // um módulo `uvicorn` próprio dispensa instalar pacotes
        std::fs::write(dir.join("uvicorn.py"), "import sys\nfrom http.server import *\nclass H(BaseHTTPRequestHandler):\n    def do_GET(s):\n        s.send_response(200); s.end_headers()\nHTTPServer(('127.0.0.1', int(sys.argv[-1])), H).serve_forever()\n").unwrap();
        std::fs::write(dir.join("pyproject.toml"), "[project]\nname='t'\nversion='0'\nrequires-python='>=3.9'\n").unwrap();
        let porta = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let s = Servidor { id: "t".into(), label: "T".into(), working_dir: dir.display().to_string(), model_pipeline: "x".into(), model_path: String::new(), port: porta };
        let todos = Servidores::default();
        // sem o pacote uvicorn o `uv run uvicorn` falha: tem de dizer por quê, sem esperar os 30 s
        let inicio = Instant::now();
        let e = todos.iniciar(&s, &dir.join("r.log")).await.unwrap_err().to_string();
        assert!(e.contains("fechou logo ao iniciar") && inicio.elapsed() < Duration::from_secs(25), "{e}");
        // com o executável no ambiente do projeto, sobe
        let bin = dir.join(".venv/bin/uvicorn");
        std::fs::write(&bin, format!("#!/bin/sh\npython3 {}/uvicorn.py \"$@\"\n", dir.display())).unwrap();
        std::process::Command::new("chmod").arg("+x").arg(&bin).status().unwrap();
        todos.iniciar(&s, &dir.join("r.log")).await.unwrap();
        assert!(todos.rodando("t") && std::net::TcpStream::connect(("127.0.0.1", porta)).is_ok());
        todos.parar("t");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!todos.rodando("t") && std::net::TcpStream::connect(("127.0.0.1", porta)).is_err(), "o python ficou vivo");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
