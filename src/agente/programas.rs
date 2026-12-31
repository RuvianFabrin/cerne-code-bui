//! Os programas que o agente cria para reusar. No Cerne Code são scripts Python rodados com `uv`; aqui são
//! JavaScript num motor embutido (QuickJS), para não depender de nada instalado.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use rquickjs::{CatchResultExt, Context, Function, Object, Promise, Runtime, Value as Js};
use serde_json::{Value, json};

use super::ferramentas;
use crate::models::{ExecutionMode, FolderEntry};
use crate::provedor::busca;

const TEMPO: Duration = Duration::from_secs(120);
const MEMORIA: usize = 256 * 1024 * 1024;
/// Teto do que volta ao modelo, em bytes.
const SAIDA: usize = 30_000;

/// As funções do programa. Todas passam por uma só do Rust, que responde em JSON.
const PRELUDIO: &str = r#"{
const pedir = __pedir; delete globalThis.__pedir;
const h = (nome, ...a) => { const r = JSON.parse(pedir(nome, JSON.stringify(a))); if ("erro" in r) throw new Error(r.erro); return r.ok; };
const texto = x => { if (typeof x === "string") return x; if (x instanceof Error) return String(x); try { return JSON.stringify(x) ?? String(x); } catch { return String(x); } };
const print = (...a) => { h("print", a.map(texto).join(" ")); };
Object.assign(globalThis, {
  print, console: { log: print, info: print, warn: print, error: print, debug: print },
  readFile: p => h("readFile", String(p)), writeFile: (p, t) => { h("writeFile", String(p), texto(t)); },
  moveFile: (de, para) => { h("moveFile", String(de), String(para)); }, listDir: p => h("listDir", String(p ?? ".")),
  fetch: (url, o = {}) => {
    const c = Object.fromEntries(Object.entries(o.headers ?? {}).map(([k, v]) => [k, String(v)]));
    const [status, corpo] = h("fetch", String(url), String(o.method ?? "GET"), c, o.body == null ? null : texto(o.body));
    return { status, ok: status >= 200 && status < 300, text: () => corpo, json: () => JSON.parse(corpo) };
  },
});
}"#;

struct Mundo {
    args: Vec<String>,
    pastas: Vec<FolderEntry>,
    modo: ExecutionMode,
    saida: Arc<Mutex<String>>,
    fios: tokio::runtime::Handle,
}

impl Mundo {
    fn raiz(&self) -> Result<&Path> {
        self.pastas.first().map(|p| Path::new(&p.path)).context("esta sessao nao tem pasta: o programa nao pode usar arquivos")
    }

    fn gravavel(&self, caminho: &str) -> Result<PathBuf> {
        ferramentas::onde_gravar(self.raiz()?, caminho, &self.modo, &self.pastas)
    }

    fn pedir(&self, nome: &str, a: &Value) -> Result<Value> {
        let t = |i: usize| a[i].as_str().unwrap_or_default();
        Ok(match nome {
            "print" => {
                let mut s = self.saida.lock().unwrap();
                if s.len() <= SAIDA {
                    let _ = writeln!(s, "{}", t(0));
                }
                Value::Null
            }
            "readFile" => json!(ferramentas::ler_do_projeto(self.raiz()?, t(0))?),
            "writeFile" => {
                let alvo = self.gravavel(t(0))?;
                if let Some(p) = alvo.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::write(&alvo, t(1)).with_context(|| format!("gravando {}", alvo.display()))?;
                super::walk_cache::invalidate(&alvo);
                Value::Null
            }
            "moveFile" => {
                let (de, para) = (self.gravavel(t(0))?, self.gravavel(t(1))?);
                if para.exists() {
                    bail!("{} ja existe", para.display());
                }
                if let Some(p) = para.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::rename(&de, &para).with_context(|| format!("movendo {}", de.display()))?;
                super::walk_cache::invalidate(&de);
                super::walk_cache::invalidate(&para);
                Value::Null
            }
            "listDir" => {
                let pasta = self.raiz()?.join(t(0));
                let mut nomes = Vec::new();
                for e in std::fs::read_dir(&pasta).with_context(|| format!("listando {}", pasta.display()))? {
                    let e = e?;
                    let m = e.metadata()?;
                    nomes.push((e.file_name().to_string_lossy().into_owned(), m.is_dir(), m.len()));
                }
                nomes.sort();
                nomes.into_iter().map(|(name, dir, size)| json!({"name": name, "dir": dir, "size": size})).collect()
            }
            "fetch" => {
                let cabecalhos = a[2].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect::<Vec<_>>();
                let (status, corpo) = self.fios.block_on(busca::pedir(t(0), t(1), &cabecalhos, a[3].as_str()))?;
                json!([status, corpo])
            }
            _ => bail!("funcao desconhecida: {nome}"),
        })
    }
}

/// Para o programa quando o turno é parado.
struct Parar(Arc<AtomicBool>);

impl Drop for Parar {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// O que o programa imprimiu e devolveu.
pub async fn rodar(codigo: &str, args: Vec<String>, pastas: Vec<FolderEntry>, modo: ExecutionMode) -> Result<String> {
    rodar_ate(codigo, args, pastas, modo, TEMPO).await
}

async fn rodar_ate(codigo: &str, args: Vec<String>, pastas: Vec<FolderEntry>, modo: ExecutionMode, tempo: Duration) -> Result<String> {
    let parar = Parar(Arc::default());
    let (saida, sinal) = (Arc::new(Mutex::new(String::new())), parar.0.clone());
    let mundo = Mundo { args, pastas, modo, saida: saida.clone(), fios: tokio::runtime::Handle::current() };
    let codigo = codigo.to_string();
    let r = tokio::task::spawn_blocking(move || interpretar(&codigo, mundo, sinal, tempo)).await?;
    let mut texto = std::mem::take(&mut *saida.lock().unwrap());
    if texto.len() > SAIDA {
        texto.truncate(texto.floor_char_boundary(SAIDA));
        texto.push_str("\n...[truncado]");
    }
    match r {
        Ok(()) if texto.trim().is_empty() => Ok("(o programa terminou sem imprimir nada)".into()),
        Ok(()) => Ok(texto),
        Err(e) if texto.trim().is_empty() => Err(e),
        Err(e) => Err(anyhow!("{e:#}\nO que ele imprimiu antes:\n{texto}")),
    }
}

fn interpretar(codigo: &str, mundo: Mundo, sinal: Arc<AtomicBool>, tempo: Duration) -> Result<()> {
    let motor = Runtime::new()?;
    motor.set_memory_limit(MEMORIA);
    motor.set_max_stack_size(1024 * 1024);
    let (fim, estourou) = (Instant::now() + tempo, Arc::new(AtomicBool::new(false)));
    let marcou = estourou.clone();
    motor.set_interrupt_handler(Some(Box::new(move || {
        let passou = Instant::now() > fim;
        marcou.fetch_or(passou, Ordering::Relaxed);
        passou || sinal.load(Ordering::Relaxed)
    })));
    let contexto = Context::full(&motor)?;
    let r = contexto.with(|ctx| -> Result<()> {
        let falha = |e: rquickjs::CaughtError<'_>| anyhow!("o programa falhou: {e}");
        let args = mundo.args.clone();
        let pedir = move |nome: String, a: String| -> String {
            let r = serde_json::from_str(&a).map_err(Into::into).and_then(|a| mundo.pedir(&nome, &a));
            match r {
                Ok(v) => json!({"ok": v}),
                Err(e) => json!({"erro": format!("{e:#}")}),
            }
            .to_string()
        };
        let globais: Object = ctx.globals();
        globais.set("args", args)?;
        globais.set("__pedir", Function::new(ctx.clone(), pedir)?)?;
        ctx.eval::<(), _>(PRELUDIO).catch(&ctx).map_err(falha)?;
        // numa função assíncrona valem `return` e `await`, com que os modelos contam
        let promessa: Promise = ctx.eval(format!("(async () => {{{codigo}\n}})()")).catch(&ctx).map_err(falha)?;
        let valor: Js = promessa.finish().catch(&ctx).map_err(falha)?;
        if !valor.is_undefined() {
            let print: Function = globais.get("print")?;
            print.call::<_, ()>((valor,)).catch(&ctx).map_err(falha)?;
        }
        Ok(())
    });
    if estourou.load(Ordering::Relaxed) {
        bail!("o programa passou de {} segundos e foi parado", tempo.as_secs());
    }
    r
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::models::FolderMode;

    async fn js(codigo: &str, pastas: &[FolderEntry]) -> Result<String> {
        rodar_ate(codigo, vec!["ação".into(), "2".into()], pastas.to_vec(), ExecutionMode::Manual, Duration::from_millis(400)).await
    }

    #[tokio::test]
    async fn imprime_devolve_e_explica_o_erro() {
        assert_eq!(js("print('oi', args[0], {a: 1}); console.log(2)", &[]).await.unwrap(), "oi ação {\"a\":1}\n2\n");
        assert_eq!(js("const x = await Promise.resolve(Number(args[1]));\nreturn [x * 2]; // fim", &[]).await.unwrap(), "[4]\n");
        assert!(js("let a = 1", &[]).await.unwrap().contains("sem imprimir"));
        let e = format!("{:#}", js("print('antes');\nnaoExiste()", &[]).await.unwrap_err());
        assert!(e.contains("naoExiste") && e.contains("antes") && e.contains(":2"), "{e}");
        assert!(format!("{:#}", js("if (", &[]).await.unwrap_err()).contains("falhou"));
        assert!(format!("{:#}", js("while (true) {}", &[]).await.unwrap_err()).contains("foi parado"));
        assert!(js("const a = []; while (true) a.push('x'.repeat(1e6) + a.length)", &[]).await.is_err());
        assert!(js("for (let i = 0; i < 9999; i++) print('ação'.repeat(9))", &[]).await.unwrap().ends_with("[truncado]"));
    }

    #[tokio::test]
    async fn arquivos_so_nas_pastas_da_sessao() {
        let base = std::env::temp_dir().join(format!("cerne-bui-programa-{}", std::process::id()));
        let (livre, presa) = (base.join("livre"), base.join("presa"));
        std::fs::create_dir_all(&livre).unwrap();
        std::fs::create_dir_all(&presa).unwrap();
        let pasta = |p: &Path, mode| FolderEntry { path: p.display().to_string(), mode };
        let pastas = [pasta(&livre, FolderMode::ReadWrite), pasta(&presa, FolderMode::Read)];
        let r = js("writeFile('sub/a.txt', 'olá'); moveFile('sub/a.txt', 'b.txt'); return [readFile('b.txt'), listDir().map(e => e.name + e.dir)]", &pastas).await.unwrap();
        assert_eq!(r, "[\"olá\",[\"b.txtfalse\",\"subtrue\"]]\n");
        for ruim in [format!("writeFile('{}/x', '1')", presa.display()), format!("moveFile('b.txt', '{}/x')", base.display()), "writeFile('../x', '1')".into(), "writeFile('c', '1'); moveFile('c', 'b.txt')".into()] {
            assert!(js(&ruim, &pastas).await.is_err(), "{ruim}");
        }
        assert!(!base.join("x").exists() && !presa.join("x").exists() && std::fs::read_to_string(livre.join("b.txt")).unwrap() == "olá");
        assert!(format!("{:#}", js("readFile('/etc/hostname')", &[]).await.unwrap_err()).contains("nao tem pasta"));
        // a rede interna não, como em web_fetch
        assert!(js("fetch('http://127.0.0.1:9/')", &pastas).await.is_err());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
