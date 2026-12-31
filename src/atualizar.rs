//! Versões novas do app: procurar na página de versões do GitHub, baixar o pacote do mesmo tipo do instalado, conferir
//! e pôr no lugar. A tela pergunta antes de cada coisa; aqui nada acontece sozinho.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use crate::lingua::{t, tf};

const REPOSITORIO: &str = "RuvianFabrin/cerne-code-bui";
pub const VERSAO: &str = env!("CARGO_PKG_VERSION");
/// Um pacote maior do que isto não é nosso.
const MAIOR: u64 = 1_000_000_000;

/// Como esta cópia foi instalada: a atualização vem no mesmo formato.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Instalacao {
    AppImage(PathBuf),
    /// Pacote do Arch: quem instala é o sistema, com a senha do usuário.
    Pacman(PathBuf),
    /// Pacote do Debian, idem.
    Deb(PathBuf),
    /// Pacote do Fedora ou do openSUSE, idem.
    Rpm(PathBuf),
    /// A pasta `.app` do macOS.
    Mac(PathBuf),
    /// O programa solto, como no Windows.
    Solto(PathBuf),
    /// Compilado pelo usuário, ou de um jeito que o app não sabe trocar: só mostra a página.
    Outra,
}

impl Instalacao {
    fn serve(&self, nome: &str) -> bool {
        let n = nome.to_lowercase();
        n.starts_with("cerne") && match self {
            Self::AppImage(_) => n.ends_with("x86_64.appimage"),
            Self::Pacman(_) => n.ends_with("x86_64.pkg.tar.zst"),
            Self::Deb(_) => n.ends_with("amd64.deb"),
            Self::Rpm(_) => n.ends_with("x86_64.rpm"),
            Self::Mac(_) => n.ends_with(if cfg!(target_arch = "aarch64") { "macos-arm64.dmg" } else { "macos-x64.dmg" }),
            Self::Solto(_) => cfg!(windows) && n.ends_with("windows-x64.exe"),
            Self::Outra => false,
        }
    }

    /// O sistema vai abrir a janela dele de senha.
    pub fn pede_senha(&self) -> bool {
        matches!(self, Self::Pacman(_) | Self::Deb(_) | Self::Rpm(_))
    }

    fn programa(&self) -> Option<&Path> {
        match self {
            Self::AppImage(p) | Self::Pacman(p) | Self::Deb(p) | Self::Rpm(p) | Self::Mac(p) | Self::Solto(p) => Some(p),
            Self::Outra => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pacote {
    pub nome: String,
    pub url: String,
    pub bytes: u64,
    pub sha: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nova {
    pub versao: String,
    /// O que mudou, em markdown, como escrito no GitHub.
    pub notas: String,
    pub pagina: String,
    pub instalacao: Instalacao,
    /// `None`: esta versão não tem o pacote desta instalação.
    pub pacote: Option<Pacote>,
}

/// O que se sabe só no começo do programa: depois de uma troca, o sistema já não diz o caminho dele.
struct Partida {
    programa: Option<PathBuf>,
    appimage: Option<PathBuf>,
}

static PARTIDA: OnceLock<Partida> = OnceLock::new();
static REABRIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Antes de `main` limpar as variáveis do AppImage.
pub fn lembrar_de_onde_abriu() {
    let programa = std::env::current_exe().ok();
    let var = |v| std::env::var_os(v).map(PathBuf::from);
    // um terminal que é AppImage deixa as variáveis dele para o que se abre nele: só valem se o programa está lá dentro
    let nosso = matches!((&programa, var("APPDIR")), (Some(p), Some(d)) if p.starts_with(&d));
    let appimage = var("APPIMAGE").filter(|a| nosso && a.is_file());
    let _ = PARTIDA.set(Partida { programa, appimage });
}

fn instalacao() -> Instalacao {
    let Some(p) = PARTIDA.get() else { return Instalacao::Outra };
    if let Some(a) = &p.appimage {
        return Instalacao::AppImage(a.clone());
    }
    let Some(programa) = p.programa.clone() else { return Instalacao::Outra };
    if cfg!(windows) {
        let compilado = programa.components().any(|c| c.as_os_str() == "target");
        return if compilado { Instalacao::Outra } else { Instalacao::Solto(programa) };
    }
    if cfg!(target_os = "macos") {
        return pacote_do_mac(&programa).map_or(Instalacao::Outra, Instalacao::Mac);
    }
    if !programa.starts_with("/usr/bin") {
        return Instalacao::Outra;
    }
    let dono = |comando: &str, opcao: &str| Command::new(comando).arg(opcao).arg(&programa).output().is_ok_and(|s| s.status.success());
    if dono("/usr/bin/pacman", "-Qo") {
        Instalacao::Pacman(programa)
    } else if dono("/usr/bin/dpkg", "-S") {
        Instalacao::Deb(programa)
    } else if dono("/usr/bin/rpm", "-qf") {
        Instalacao::Rpm(programa)
    } else {
        Instalacao::Outra
    }
}

/// `X.app` de `X.app/Contents/MacOS/programa`. Aberto direto do `.dmg`, ou da cópia temporária que o macOS faz de um app
/// recém-baixado, não há o que trocar.
fn pacote_do_mac(programa: &Path) -> Option<PathBuf> {
    let app = programa.ancestors().nth(3).filter(|a| a.extension().is_some_and(|e| e == "app"))?;
    (!app.starts_with("/Volumes") && !app.components().any(|c| c.as_os_str() == "AppTranslocation")).then(|| app.into())
}

/// Onde procurar: a API e o começo que o endereço de todo pacote precisa ter.
pub struct Origem {
    api: String,
    pacotes: String,
    paginas: String,
}

impl Origem {
    /// `CERNE_BUI_ATUALIZACOES=http://127.0.0.1:porta` experimenta uma atualização sem publicar nada.
    pub fn padrao() -> Self {
        match std::env::var("CERNE_BUI_ATUALIZACOES") {
            Ok(u) if u.starts_with("http://127.0.0.1:") => Self::em(&u),
            _ => Self {
                api: format!("https://api.github.com/repos/{REPOSITORIO}/releases/latest"),
                pacotes: format!("https://github.com/{REPOSITORIO}/releases/download/"),
                paginas: format!("https://github.com/{REPOSITORIO}/releases"),
            },
        }
    }

    fn em(base: &str) -> Self {
        let base = base.trim_end_matches('/');
        Self { api: format!("{base}/latest"), pacotes: format!("{base}/download/"), paginas: format!("{base}/releases") }
    }
}

fn cliente() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent("cerne-code-bui").connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(60)).build()?)
}

/// A versão publicada mais nova, se for mais nova do que esta. Rascunhos e prévias não contam: o GitHub não os manda aqui.
pub async fn procurar(origem: &Origem) -> Result<Option<Nova>> {
    let r = cliente()?.get(&origem.api).header("Accept", "application/vnd.github+json").timeout(Duration::from_secs(20)).send().await
        .map_err(|_| anyhow!(t!("sem resposta do GitHub; confira a internet")))?;
    match r.status().as_u16() {
        404 => return Ok(None), // nenhuma versão publicada ainda
        403 | 429 => bail!(t!("o GitHub pediu para esperar: muitas consultas deste endereço de internet. Tente daqui a uma hora")),
        _ => {}
    }
    let r: Value = r.error_for_status()?.json().await.context(t!("o GitHub respondeu algo que não entendi"))?;
    let onde = tokio::task::spawn_blocking(instalacao).await?;
    Ok(escolher(&r, origem, onde, VERSAO))
}

/// O que veio da internet só é aceito no formato esperado, e do repositório do app.
fn escolher(r: &Value, origem: &Origem, instalacao: Instalacao, atual: &str) -> Option<Nova> {
    let etiqueta = r["tag_name"].as_str()?;
    let versao = Version::parse(etiqueta.trim_start_matches('v')).ok()?;
    if versao <= Version::parse(atual).ok()? || r["draft"] == true || r["prerelease"] == true {
        return None;
    }
    let pacote = r["assets"].as_array().into_iter().flatten().find_map(|a| {
        let nome = a["name"].as_str().filter(|n| instalacao.serve(n) && !n.contains(['/', '\\']))?;
        let url = a["browser_download_url"].as_str()?;
        if url != format!("{}{etiqueta}/{nome}", origem.pacotes) {
            return None;
        }
        let sha = a["digest"].as_str()?.strip_prefix("sha256:").filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let bytes = a["size"].as_u64().filter(|b| (1..MAIOR).contains(b))?;
        Some(Pacote { nome: nome.into(), url: url.into(), bytes, sha: sha.to_lowercase() })
    });
    Some(Nova {
        versao: versao.to_string(),
        notas: r["body"].as_str().unwrap_or_default().trim().chars().take(8_000).collect(),
        pagina: format!("{}/tag/{etiqueta}", origem.paginas),
        instalacao,
        pacote,
    })
}

/// Deixa o pacote conferido em `pasta`. Um que já esteja lá inteiro, de uma tentativa anterior, serve.
pub async fn baixar(p: Pacote, pasta: PathBuf, avisar: impl Fn(u64)) -> Result<PathBuf> {
    let arquivo = pasta.join(&p.nome);
    let (a, sha) = (arquivo.clone(), p.sha.clone());
    if tokio::task::spawn_blocking(move || conferir(&a, &sha)).await?.is_ok() {
        return Ok(arquivo);
    }
    limpar(&pasta);
    std::fs::create_dir_all(&pasta).with_context(|| tf!("criando {}", pasta.display()))?;
    let parte = pasta.join(format!("{}.parte", p.nome));
    crate::voz::baixar::trazer(&cliente()?, &p.url, p.bytes, &p.sha, &parte, avisar).await?;
    std::fs::rename(&parte, &arquivo)?;
    Ok(arquivo)
}

/// Apaga o que foi baixado.
pub fn limpar(pasta: &Path) {
    let _ = std::fs::remove_dir_all(pasta);
}

fn copiar_somando(de: &Path, mut para: impl Write) -> Result<String> {
    let mut arquivo = std::fs::File::open(de)?;
    let (mut soma, mut trecho) = (Sha256::new(), vec![0; 1 << 16]);
    loop {
        let n = arquivo.read(&mut trecho)?;
        if n == 0 {
            return Ok(format!("{:x}", soma.finalize()));
        }
        soma.update(&trecho[..n]);
        para.write_all(&trecho[..n])?;
    }
}

fn conferir(arquivo: &Path, sha: &str) -> Result<()> {
    if copiar_somando(arquivo, std::io::sink())? != sha {
        bail!(t!("o pacote mudou depois de baixado; tente de novo"));
    }
    Ok(())
}

/// Põe a versão nova no lugar desta, que segue rodando até reabrir. Pode demorar: espera a senha do usuário.
pub fn instalar(nova: &Nova, arquivo: &Path) -> Result<()> {
    let sha = &nova.pacote.as_ref().context(t!("sem pacote para esta instalação"))?.sha;
    match &nova.instalacao {
        Instalacao::AppImage(atual) => trocar(arquivo, sha, atual, false),
        Instalacao::Solto(atual) => trocar(arquivo, sha, atual, true),
        Instalacao::Pacman(_) => pelo_sistema(arquivo, sha, &["/usr/bin/pacman", "-U", "--noconfirm"]),
        Instalacao::Deb(_) => pelo_sistema(arquivo, sha, &["/usr/bin/apt-get", "install", "-y"]),
        Instalacao::Rpm(_) if Path::new("/usr/bin/zypper").exists() => pelo_sistema(arquivo, sha, &["/usr/bin/zypper", "--non-interactive", "install", "--allow-unsigned-rpm"]),
        Instalacao::Rpm(_) => pelo_sistema(arquivo, sha, &["/usr/bin/dnf", "install", "-y"]),
        Instalacao::Mac(app) => trocar_app(arquivo, sha, app),
        Instalacao::Outra => bail!(t!("esta cópia não se atualiza sozinha")),
    }
}

/// A cópia é conferida ao lado do programa e só então toma o nome dele: uma queda no meio não deixa um pela metade.
/// `afastar`: o Windows não deixa escrever por cima de um programa aberto, mas deixa mudar o nome dele.
fn trocar(novo: &Path, sha: &str, atual: &Path, afastar: bool) -> Result<()> {
    let (copia, velho) = (ao_lado(atual, ".novo"), ao_lado(atual, ".velho"));
    let feito = (|| {
        let saida = std::fs::File::create(&copia).with_context(|| tf!("não posso escrever em {}", atual.parent().unwrap_or(atual).display()))?;
        if copiar_somando(novo, &saida)? != sha {
            bail!(t!("o pacote mudou depois de baixado; tente de novo"));
        }
        saida.sync_all()?;
        drop(saida);
        std::fs::set_permissions(&copia, std::fs::metadata(atual)?.permissions())?;
        if afastar {
            let _ = std::fs::remove_file(&velho);
            std::fs::rename(atual, &velho)?;
        }
        std::fs::rename(&copia, atual).inspect_err(|_| {
            if afastar {
                let _ = std::fs::rename(&velho, atual);
            }
        })?;
        Ok(())
    })();
    if feito.is_err() {
        let _ = std::fs::remove_file(&copia);
    }
    feito
}

fn ao_lado(caminho: &Path, fim: &str) -> PathBuf {
    let mut nome = caminho.file_name().unwrap_or_default().to_os_string();
    nome.push(fim);
    caminho.with_file_name(nome)
}

/// Abre o `.dmg` sem mostrar no Finder, copia o app dele para o lado do atual e troca os nomes.
fn trocar_app(dmg: &Path, sha: &str, app: &Path) -> Result<()> {
    conferir(dmg, sha)?;
    let rodar = |programa: &str, args: &[&std::ffi::OsStr]| -> Result<()> {
        let s = Command::new(programa).args(args).stdin(std::process::Stdio::null()).output()?;
        anyhow::ensure!(s.status.success(), "{programa}: {}", String::from_utf8_lossy(&s.stderr).trim());
        Ok(())
    };
    let ponto = dmg.with_extension("aberto");
    std::fs::create_dir_all(&ponto)?;
    let (copia, velho) = (ao_lado(app, ".novo"), ao_lado(app, ".velho"));
    rodar("/usr/bin/hdiutil", &["attach".as_ref(), "-nobrowse".as_ref(), "-readonly".as_ref(), "-noautoopen".as_ref(), "-mountpoint".as_ref(), ponto.as_os_str(), dmg.as_os_str()])?;
    let feito = (|| {
        let novo = std::fs::read_dir(&ponto)?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "app")).context(t!("o pacote veio sem o app"))?;
        for resto in [&copia, &velho] {
            let _ = std::fs::remove_dir_all(resto);
        }
        rodar("/usr/bin/ditto", &[novo.as_os_str(), copia.as_os_str()])?;
        std::fs::rename(app, &velho)?;
        std::fs::rename(&copia, app).inspect_err(|_| {
            let _ = std::fs::rename(&velho, app);
        })?;
        // o programa aberto segue rodando: o macOS só solta os arquivos dele no fim
        let _ = std::fs::remove_dir_all(&velho);
        Ok(())
    })();
    if feito.is_err() {
        let _ = std::fs::remove_dir_all(&copia);
    }
    let _ = rodar("/usr/bin/hdiutil", &["detach".as_ref(), "-force".as_ref(), ponto.as_os_str()]);
    feito
}

/// Na abertura seguinte o programa antigo já pode ser apagado.
pub fn apagar_o_velho() {
    if let Some(p) = PARTIDA.get().and_then(|p| p.programa.as_ref()).filter(|_| cfg!(windows)) {
        let _ = std::fs::remove_file(ao_lado(p, ".velho"));
    }
}

fn pelo_sistema(arquivo: &Path, sha: &str, comando: &[&str]) -> Result<()> {
    conferir(arquivo, sha)?;
    let a_mao = || tf!("Para instalar à mão, num terminal: sudo {} '{}'", comando.join(" ").replace(" --noconfirm", ""), arquivo.display());
    let s = Command::new("pkexec").args(comando).arg(arquivo).stdin(std::process::Stdio::null()).output().map_err(|e| anyhow!(tf!("não consegui pedir a senha ({e}). {}", a_mao())))?;
    match s.status.code() {
        Some(0) => Ok(()),
        // os dois códigos do próprio pkexec: recusado, ou nenhuma janela de senha no sistema
        Some(126 | 127) => bail!(tf!("a senha não foi confirmada, e nada mudou. {}", a_mao())),
        _ => {
            let erro = String::from_utf8_lossy(&s.stderr);
            let fim: Vec<_> = erro.lines().filter(|l| !l.trim().is_empty()).collect();
            bail!(tf!("o sistema recusou o pacote: {}. {}", fim[fim.len().saturating_sub(3)..].join(" "), a_mao()))
        }
    }
}

/// Ao terminar, `main` abre a versão nova, já com tudo desta fechado.
pub fn reabrir_ao_sair(nova: &Nova) {
    *REABRIR.lock().unwrap() = nova.instalacao.programa().map(Path::to_path_buf);
}

pub fn reabrir() -> Result<()> {
    let Some(programa) = REABRIR.lock().unwrap().take() else { return Ok(()) };
    // um `.app` é uma pasta: quem abre é o sistema
    let mac = programa.extension().is_some_and(|e| e == "app");
    let mut c = Command::new(if mac { Path::new("/usr/bin/open") } else { &programa });
    if mac {
        c.arg("-n").arg(&programa);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut c, 0); // fechar o terminal de onde este abriu não a derruba
    c.stdin(std::process::Stdio::null()).spawn().with_context(|| tf!("abrindo {}", programa.display()))?;
    Ok(())
}

#[cfg(test)]
pub mod testes {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader};

    fn sha(b: &[u8]) -> String {
        format!("{:x}", Sha256::digest(b))
    }

    /// Uma página de versões de mentira, com um AppImage da 99.0.0 dentro.
    pub fn publicar(conteudo: &'static [u8]) -> Origem {
        let escuta = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", escuta.local_addr().unwrap());
        let nome = "Cerne_Code_BUI-99.0.0-x86_64.AppImage";
        let versao = json!({"tag_name": "v99.0.0", "body": "- **Voz** melhor\n- Correções", "draft": false, "prerelease": false, "assets": [
            {"name": nome, "size": conteudo.len(), "digest": format!("sha256:{}", sha(conteudo)), "browser_download_url": format!("{base}/download/v99.0.0/{nome}")}
        ]}).to_string();
        std::thread::spawn(move || {
            while let Ok((mut s, _)) = escuta.accept() {
                let mut pedido = String::new();
                let mut leitor = BufReader::new(s.try_clone().unwrap());
                leitor.read_line(&mut pedido).unwrap();
                while { let mut l = String::new(); leitor.read_line(&mut l).unwrap() > 2 } {}
                let corpo: &[u8] = if pedido.starts_with("GET /latest") { versao.as_bytes() } else { conteudo };
                write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", corpo.len()).unwrap();
                let _ = s.write_all(corpo);
            }
        });
        Origem::em(&base)
    }

    fn pasta(nome: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("cerne-atualizar-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn versao(etiqueta: &str) -> Value {
        let o = Origem::padrao();
        let a = |nome: &str| json!({"name": nome, "size": 10, "digest": format!("sha256:{}", "a".repeat(64)), "browser_download_url": format!("{}{etiqueta}/{nome}", o.pacotes)});
        json!({"tag_name": etiqueta, "body": "notas", "assets": [
            a("Cerne_Code_BUI-0.2.0-x86_64.AppImage"), a("cerne-code-bui-0.2.0-1-x86_64.pkg.tar.zst"), a("cerne-code-bui_0.2.0_amd64.deb"), a("cerne-code-bui-0.2.0-1.x86_64.rpm"),
            a("cerne-code-bui-0.2.0-macos-arm64.dmg"), a("cerne-code-bui-0.2.0-macos-x64.dmg"), a("cerne-code-bui-0.2.0-windows-x64-instalador.exe"), a("cerne-code-bui-0.2.0-windows-x64.exe"),
        ]})
    }

    #[test]
    fn so_oferece_o_que_e_mais_novo_e_do_mesmo_formato() {
        let o = Origem::padrao();
        let ver = |v: &Value, i: Instalacao| escolher(v, &o, i, "0.1.10");
        for (i, fim) in [(Instalacao::AppImage("a".into()), ".AppImage"), (Instalacao::Pacman("a".into()), ".pkg.tar.zst"), (Instalacao::Deb("a".into()), ".deb"), (Instalacao::Rpm("a".into()), ".rpm"), (Instalacao::Mac("a".into()), if cfg!(target_arch = "aarch64") { "arm64.dmg" } else { "x64.dmg" })] {
            assert!(ver(&versao("v0.2.0"), i).unwrap().pacote.unwrap().nome.ends_with(fim));
        }
        let solto = ver(&versao("v0.2.0"), Instalacao::Solto("a".into())).unwrap().pacote;
        assert_eq!(solto.map(|p| p.nome), cfg!(windows).then(|| "cerne-code-bui-0.2.0-windows-x64.exe".into()));
        // 0.1.9 é mais velha que 0.1.10, embora venha depois na ordem alfabética
        for velha in ["v0.1.9", "v0.1.10", "v0.0.9", "qualquer"] {
            assert_eq!(ver(&versao(velha), Instalacao::Outra), None, "{velha}");
        }
        assert_eq!(ver(&versao("v0.2.0"), Instalacao::Outra).unwrap().pacote, None);
        let mut previa = versao("v0.2.0");
        previa["prerelease"] = json!(true);
        assert_eq!(ver(&previa, Instalacao::Outra), None);
        // de outro lugar, sem a soma ou com nome que sai da pasta: não se instala
        for (campo, valor) in [("browser_download_url", json!("https://exemplo.com/x.AppImage")), ("digest", Value::Null), ("digest", json!("sha256:zz")), ("name", json!("cerne/../x86_64.AppImage"))] {
            let mut v = versao("v0.2.0");
            v["assets"][0][campo] = valor;
            assert_eq!(ver(&v, Instalacao::AppImage("a".into())).unwrap().pacote, None, "{campo}");
        }
    }

    #[test]
    fn acha_o_app_do_mac() {
        assert_eq!(pacote_do_mac("/Applications/Cerne Code BUI.app/Contents/MacOS/cerne-code-bui".as_ref()), Some("/Applications/Cerne Code BUI.app".into()));
        for fora in ["/Volumes/Cerne/C.app/Contents/MacOS/c", "/private/var/folders/x/AppTranslocation/1/d/C.app/Contents/MacOS/c", "/Users/a/cerne/target/release/c"] {
            assert_eq!(pacote_do_mac(fora.as_ref()), None, "{fora}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn troca_o_app_pelo_do_dmg() {
        let d = pasta("mac");
        for (onde, texto) in [("Aplicativos", "velho"), ("dmg", "novo")] {
            std::fs::create_dir_all(d.join(onde).join("C.app/Contents")).unwrap();
            std::fs::write(d.join(onde).join("C.app/Contents/a"), texto).unwrap();
        }
        let (dmg, app) = (d.join("c.dmg"), d.join("Aplicativos/C.app"));
        assert!(Command::new("hdiutil").args(["create", "-fs", "HFS+", "-srcfolder"]).arg(d.join("dmg")).arg(&dmg).status().unwrap().success());
        assert!(trocar_app(&dmg, &"0".repeat(64), &app).is_err());
        assert_eq!(std::fs::read(app.join("Contents/a")).unwrap(), b"velho");
        trocar_app(&dmg, &sha(&std::fs::read(&dmg).unwrap()), &app).unwrap();
        assert_eq!(std::fs::read(app.join("Contents/a")).unwrap(), b"novo");
        assert_eq!(std::fs::read_dir(d.join("Aplicativos")).unwrap().count(), 1, "sobrou cópia");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn procura_baixa_e_troca_o_programa() {
        const NOVO: &[u8] = b"programa novo";
        let d = pasta("troca");
        let programa = d.join("Cerne.AppImage");
        std::fs::write(&programa, "programa velho").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&programa, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let fios = tokio::runtime::Runtime::new().unwrap();
        let origem = publicar(NOVO);
        let mut nova = fios.block_on(procurar(&origem)).unwrap().unwrap();
        assert_eq!((nova.versao.as_str(), &nova.pacote), ("99.0.0", &None), "um teste não é uma instalação");
        let r = fios.block_on(async { cliente().unwrap().get(&origem.api).send().await.unwrap().json::<Value>().await.unwrap() });
        nova = escolher(&r, &origem, Instalacao::AppImage(programa.clone()), VERSAO).unwrap();

        let baixados = d.join("baixados");
        let p = nova.pacote.clone().unwrap();
        // a soma não bate: nada fica
        let ruim = Pacote { sha: "0".repeat(64), ..p.clone() };
        assert!(fios.block_on(baixar(ruim, baixados.clone(), |_| {})).is_err());
        assert_eq!(std::fs::read_dir(&baixados).unwrap().count(), 0);
        let arquivo = fios.block_on(baixar(p.clone(), baixados.clone(), |_| {})).unwrap();
        // já baixado: não baixa de novo
        fios.block_on(baixar(Pacote { url: "http://127.0.0.1:1/".into(), ..p }, baixados.clone(), |_| {})).unwrap();

        // mexido depois de baixado: o programa fica como estava
        std::fs::write(&arquivo, "outra coisa").unwrap();
        assert!(instalar(&nova, &arquivo).is_err());
        assert_eq!(std::fs::read(&programa).unwrap(), b"programa velho");
        std::fs::write(&arquivo, NOVO).unwrap();
        instalar(&nova, &arquivo).unwrap();
        assert_eq!(std::fs::read(&programa).unwrap(), NOVO);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&programa).unwrap().permissions()) & 0o777, 0o755);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2, "sobrou cópia");

        // do jeito do Windows, duas vezes seguidas: o antigo muda de nome
        for _ in 0..2 {
            trocar(&arquivo, &sha(NOVO), &programa, true).unwrap();
        }
        assert!(d.join("Cerne.AppImage.velho").exists() && std::fs::read(&programa).unwrap() == NOVO);
        limpar(&baixados);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
