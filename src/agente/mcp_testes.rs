use std::io::{BufRead, BufReader, Read, Write};

use super::super::testes::{apagar, chamada, preparar, servidor};
use super::*;

const INICIO: &str = r#""result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"t","version":"1"}}"#;
const LISTA: &str = r#""result":{"tools":[{"name":"so.mar","description":"Soma dois","inputSchema":{"type":"object"}},{"name":"quebrar","inputSchema":{"type":"object","properties":{}}}]}"#;

/// Um servidor de mentira em shell. Anota em `$DIARIO` cada vez que nasce, e abre um filho, como o `npx`.
pub fn de_shell(pasta: &Path) -> Servidor {
    // no Windows, o `sh` do Git solta o filho da árvore, e o `taskkill` não o alcança; quem confere os filhos lá é o teste do
    // `run_command`, com programas do próprio Windows
    let filho = if cfg!(windows) { "" } else { "sleep 1000 &" };
    let roteiro = format!(r#"
echo "$$ $SEGREDO" >> "$DIARIO"
{filho}
while read -r l; do
  id=$(printf '%s' "$l" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$l" in
    *'"initialize"'*) r='{INICIO}';;
    *'"tools/list"'*) r='{LISTA}';;
    *'"so.mar"'*) r='"result":{{"content":[{{"type":"text","text":"dá 42"}},{{"type":"image","data":"iVBO","mimeType":"image/png"}}]}}';;
    *'"quebrar"'*) r='"result":{{"isError":true,"content":[{{"type":"text","text":"deu ruim"}}]}}';;
    *) continue;;
  esac
  printf '{{"jsonrpc":"2.0","id":%s,%s}}\n' "$id" "$r"
done"#);
    Servidor {
        nome: "conta".into(),
        comando: "sh".into(),
        args: vec!["-c".into(), roteiro],
        env: [("DIARIO".to_string(), pasta.join("diario").display().to_string())].into(),
        ..Default::default()
    }
}

fn nascidos(pasta: &Path) -> Vec<String> {
    std::fs::read_to_string(pasta.join("diario")).unwrap_or_default().lines().map(Into::into).collect()
}

/// O servidor ainda roda? O número é o do `sh` que vem com o Git, e quem o conhece é o `ps` de lá.
#[cfg(windows)]
fn vivos(linha: &str) -> bool {
    let pid = linha.split(' ').next().unwrap();
    let s = std::process::Command::new("ps").output().unwrap();
    String::from_utf8_lossy(&s.stdout).lines().any(|l| l.split_whitespace().take(2).any(|p| p == pid) && l.trim_end().ends_with("sh"))
}

/// O processo e os filhos dele, que têm o mesmo grupo.
#[cfg(not(windows))]
fn vivos(linha: &str) -> bool {
    let pid = linha.split(' ').next().unwrap();
    let s = std::process::Command::new("ps").args(["-eo", "pgid=,stat="]).output().unwrap();
    String::from_utf8_lossy(&s.stdout).lines().any(|l| l.split_whitespace().next() == Some(pid) && !l.contains('Z'))
}

#[tokio::test(flavor = "multi_thread")]
async fn o_agente_usa_o_servidor_e_ele_sai_da_memoria() {
    let dir = std::env::temp_dir().join(format!("cerne-bui-mcp-{}", std::process::id()));
    let (url, pedidos) = servidor(vec![
        vec![json!({"content": "oi"})],
        vec![chamada("mcp__conta__so_mar", json!({"a": 1}))],
        vec![chamada("mcp__conta__quebrar", json!({}))],
        vec![json!({"content": "42"})],
        vec![json!({"content": "de novo"})],
    ]);
    let (amb, banco, id) = preparar(&dir, &url);
    let certo = de_shell(&dir);
    let quebrado = Servidor { nome: "some".into(), comando: "comando-que-nao-existe".into(), ..Default::default() };
    banco.guardar_servidores_mcp(&[certo.clone(), quebrado]).unwrap();
    let avisos: Arc<Mutex<Vec<String>>> = Default::default();
    let turno = async |texto: &str| {
        banco.acrescentar(&id, &mensagem("user", texto)).unwrap();
        let a = avisos.clone();
        let avisar: Avisar = Arc::new(move |e| match e {
            Evento::Aviso(t) => a.lock().unwrap().push(t),
            Evento::Permissao { ferramenta, resposta, .. } => {
                a.lock().unwrap().push(format!("pede {ferramenta}"));
                resposta.send(true).unwrap();
            }
            Evento::Fim(e) => assert_eq!(e, None),
            _ => {}
        });
        super::super::turno(amb.clone(), id.clone(), avisar, Arc::new(Notify::new())).await;
        pedidos.try_iter().last().unwrap()
    };
    let nomes = |p: &Value| p["tools"].as_array().unwrap().iter().filter_map(|t| t["function"]["name"].as_str()).filter(|n| n.starts_with("mcp__")).map(String::from).collect::<Vec<_>>();

    // a sessão não escolheu nenhum: nada sobe
    let p = turno("oi").await;
    assert!(nomes(&p).is_empty() && nascidos(&dir).is_empty());

    banco.mudar_mcp(&id, &["conta".into(), "some".into()]).unwrap();
    let p = turno("some").await;
    assert_eq!(nomes(&p), ["mcp__conta__so_mar", "mcp__conta__quebrar"]);
    let m: Vec<_> = p["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").map(|m| m["content"].as_str().unwrap().to_string()).collect();
    assert_eq!(m, ["dá 42\n[imagem]", "erro: deu ruim"]);
    {
        let a = avisos.lock().unwrap();
        assert!(a[0].contains("some ficou de fora") && a[0].contains("não achei o comando"), "{a:?}");
        assert_eq!(a[1..], ["pede mcp__conta__so_mar", "pede mcp__conta__quebrar"]);
    }
    // o turno seguinte aproveita o mesmo processo
    turno("de novo").await;
    let n = nascidos(&dir);
    assert!(n.len() == 1 && amb.mcp.no_ar("conta") && vivos(&n[0]), "{n:?}");
    assert!(!amb.mcp.tirar_ociosos(OCIOSO) && amb.mcp.no_ar("conta"));
    // em uso num turno, não sai nem parado há muito tempo
    let em_uso = amb.mcp.ja_ligados(std::slice::from_ref(&certo));
    assert_eq!(em_uso.specs().len(), 2);
    assert!(!amb.mcp.tirar_ociosos(Duration::ZERO));
    drop(em_uso);
    assert!(amb.mcp.tirar_ociosos(Duration::ZERO) && !amb.mcp.no_ar("conta"));
    let limite = Instant::now() + Duration::from_secs(9);
    while vivos(&n[0]) {
        assert!(Instant::now() < limite, "o servidor continua na memória");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // ao fechar o app, na hora
    assert_eq!(amb.mcp.para_o_turno(vec![certo], &(Arc::new(|_| {}) as Avisar)).await.specs().len(), 2);
    let n = nascidos(&dir);
    assert!(n.len() == 2 && vivos(&n[1]));
    amb.mcp.encerrar_todos();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!vivos(&n[1]));
    apagar(&dir);
}

/// Os argumentos chegam ao programa como foram escritos, também quando ele é um `.cmd`.
#[cfg(windows)]
#[tokio::test]
async fn no_windows_acha_o_programa_e_nao_estraga_os_argumentos() {
    let dir = std::env::temp_dir().join(format!("cerne-bui-mcp-args {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("eco"), "#!/bin/sh").unwrap();
    std::fs::write(dir.join("eco.cmd"), "@echo off\r\necho [%1][%2]\r\n").unwrap();
    assert_eq!(executavel("eco", dir.as_os_str()), Some(dir.join("eco.cmd")));
    assert_eq!(executavel("eco.cmd", dir.as_os_str()), Some(dir.join("eco.cmd")));
    assert_eq!(executavel("nada", dir.as_os_str()), None);
    let s = comando(&dir.join("eco").display().to_string()).await.unwrap().args(["C:\\Meus Arquivos\\a", "$x; 'y' & z"]).output().await.unwrap();
    assert_eq!(String::from_utf8_lossy(&s.stdout).trim(), r#"["C:\Meus Arquivos\a"]["$x; 'y' & z"]"#);
    assert!(comando("comando-que-nao-existe").await.unwrap_err().to_string().contains("não achei"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn testa_o_que_esta_na_tela_e_explica_a_falha() {
    let dir = std::env::temp_dir().join(format!("cerne-bui-mcp-teste-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let c = Clientes::default();
    let s = de_shell(&dir);
    let r = c.testar(&s, Some([("SEGREDO".to_string(), "abc".to_string())].into())).await.unwrap();
    assert_eq!(r[0].function.parameters["properties"], json!({}));
    assert!(nascidos(&dir)[0].ends_with(" abc"));
    let ruim = Servidor { args: vec!["-c".into(), "echo falta a chave >&2; exit 1".into()], ..s };
    let e = format!("{:#}", c.testar(&ruim, None).await.unwrap_err());
    assert!(e.contains("falta a chave"), "{e}");
    // fechar o app logo depois não deixa nada para trás
    let n = nascidos(&dir);
    assert!(cfg!(windows) || vivos(&n[0])); // sem o filho, lá ele já saiu sozinho
    c.encerrar_todos();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!vivos(&n[0]));
    apagar(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn servidor_remoto_recebe_o_token() {
    let escuta = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", escuta.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in escuta.incoming() {
            std::thread::spawn(move || {
                let mut s = s.unwrap();
                let mut leitor = BufReader::new(s.try_clone().unwrap());
                let (mut tamanho, mut certo, mut post) = (0, false, false);
                loop {
                    let mut l = String::new();
                    if leitor.read_line(&mut l).unwrap() == 0 || l.trim().is_empty() {
                        break;
                    }
                    let l = l.trim().to_lowercase();
                    tamanho = l.strip_prefix("content-length: ").map_or(tamanho, |n| n.parse().unwrap());
                    certo |= l == "authorization: bearer abc";
                    post |= l.starts_with("post ");
                }
                let mut corpo = vec![0; tamanho];
                leitor.read_exact(&mut corpo).unwrap();
                let pedido: Value = serde_json::from_slice(&corpo).unwrap_or_default();
                let r = match pedido["method"].as_str() {
                    Some("initialize") => INICIO,
                    Some("tools/list") => LISTA,
                    _ => "",
                };
                let (situacao, json) = if !post { ("405 Method Not Allowed", String::new()) } else if !certo { ("401 Unauthorized", String::new()) } else if r.is_empty() { ("202 Accepted", String::new()) } else { ("200 OK", format!(r#"{{"jsonrpc":"2.0","id":{},{r}}}"#, pedido["id"])) };
                write!(s, "HTTP/1.1 {situacao}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}", json.len()).unwrap();
            });
        }
    });
    let c = Clientes::default();
    let s = Servidor { nome: "remoto".into(), url, ..Default::default() };
    assert_eq!(c.testar(&s, Some([(TOKEN.to_string(), "Bearer abc".to_string())].into())).await.unwrap().len(), 2);
    assert!(c.testar(&s, None).await.is_err());
}

#[test]
fn traz_os_do_cerne_e_o_playwright_sem_por_segredo_no_banco() {
    let dir = std::env::temp_dir().join(format!("cerne-bui-mcp-cerne-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let nosso = Path::new("/nosso");
    // sem nada configurado, vem o que o Cerne Code põe
    let t = do_cerne(&dir, nosso);
    assert!(t.len() == 1 && t[0].0.nome == PLAYWRIGHT && Path::new(&t[0].0.env[PERFIL]) == nosso.join("browser-profiles/chrome"));
    let perfil = dir.join("browser-profiles/chrome").display().to_string();
    std::fs::write(dir.join("mcp_servers.json"), json!({"mcpServers": {
        "slack": {"command": "npx", "args": ["x"], "env": {"SLACK_BOT_TOKEN": "xoxb", "SLACK_TEAM_ID": "T1"}, "enabled": false},
        "linear": {"url": "https://l/mcp", "bearer_token": "lin"},
        "playwright": {"command": "npx", "args": ["--browser", "msedge", "--extension"], "env": {PERFIL: perfil}},
        "context_economy_1": {"command": "node"}
    }}).to_string()).unwrap();
    let t = do_cerne(&dir, nosso);
    assert_eq!(t.iter().map(|t| t.0.nome.as_str()).collect::<Vec<_>>(), ["linear", "playwright", "slack"]);
    assert!(t[0].0.remoto() && t[0].1[TOKEN] == "lin" && t[0].0.segredos == [TOKEN]);
    assert!(Path::new(&t[1].0.env[PERFIL]) == nosso.join("browser-profiles/chrome") && t[1].0.playwright() == Playwright { edge: true, extensao: true, perfil: String::new() });
    assert!(t[2].0.desligado && t[2].1["SLACK_BOT_TOKEN"] == "xoxb");
    assert!(!serde_json::to_string(&t.iter().map(|t| &t.0).collect::<Vec<_>>()).unwrap().contains("xoxb"));
    apagar(&dir);

    let p = Playwright { edge: true, extensao: true, perfil: "Profile 1".into() };
    assert_eq!(p.servidor(nosso).unwrap().playwright(), p);
    assert!(Playwright { perfil: "../x".into(), ..p }.servidor(nosso).is_err());
}

#[test]
fn argumentos_nomes_e_conectores() {
    let a = separar(r#"-y "@a/b"  '/com espaço/x' "" fim"#);
    assert_eq!(a, ["-y", "@a/b", "/com espaço/x", "", "fim"]);
    assert_eq!(separar(&juntar(&a)), a);
    let c = conectores();
    assert_eq!(c.len(), 12);
    for c in c {
        let s = Servidor { nome: c.id, comando: c.comando, args: c.args, url: c.url, ..Default::default() };
        s.conferir().unwrap();
        assert!(!c.descricao.is_empty() && c.docs.starts_with("https://"));
    }
    for ruim in ["", "com espaço", "a__b", "ação"] {
        assert!(Servidor { nome: ruim.into(), comando: "x".into(), ..Default::default() }.conferir().is_err());
    }
    assert!(e_segredo("NOTION_TOKEN") && e_segredo("BRAVE_API_KEY") && !e_segredo("SLACK_TEAM_ID"));
    assert!(cortar("ã".repeat(MAX_SAIDA + 1)).contains("50001"));
}

/// Com o `PATH` de quem abre o app pelo menu: `cargo test -- --ignored servidor_mcp_de_verdade`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "precisa do Node e do server-everything já baixado pelo npx"]
async fn servidor_mcp_de_verdade() {
    let s = Servidor { nome: "tudo".into(), comando: "npx".into(), args: separar("--offline -y @modelcontextprotocol/server-everything"), ..Default::default() };
    let t = Instant::now();
    let c = Clientes::default();
    let turno = c.para_o_turno(vec![s], &(Arc::new(|e| if let Evento::Aviso(a) = e { panic!("{a}") }) as Avisar)).await;
    eprintln!("ligou em {:?}: {:?}", t.elapsed(), turno.specs().iter().map(|s| s.function.name.clone()).collect::<Vec<_>>());
    eprintln!("{:?}", turno.chamar("mcp__tudo__echo", &json!({"message": "olá"})).await.unwrap().unwrap());
    let (texto, imagens) = turno.chamar("mcp__tudo__get-tiny-image", &json!({})).await.unwrap().unwrap();
    assert!(imagens[0].starts_with("data:image/png;base64,"), "{texto}");
    c.encerrar_todos();
}

/// Abre, sem janela, o Chrome em Flatpak com um perfil descartável.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "abre o Chrome do Flatpak"]
async fn navegador_em_flatpak_abre_e_fecha() {
    let Some(Instalado::Flatpak { programa, id }) = instalado("chrome") else { panic!("sem Chrome em Flatpak") };
    let porta = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let perfil = dirs::home_dir().unwrap().join(".var/app").join(id).join(format!("data/cerne-teste-{porta}"));
    let n = Navegador { programa, perfil: perfil.clone(), porta, aberto: Default::default() };
    n.abrir().await.unwrap();
    n.abrir().await.unwrap();
    let v: Value = reqwest::get(format!("http://127.0.0.1:{porta}/json/version")).await.unwrap().json().await.unwrap();
    eprintln!("{v}");
    assert!(v["webSocketDebuggerUrl"].is_string() && perfil.is_dir());
    drop(n);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", porta)).await.is_err(), "o navegador continua aberto");
    std::fs::remove_dir_all(&perfil).unwrap();
}

/// O Playwright controlando o Chrome em Flatpak, sem janela: `CERNE_BUI_NPM=<pasta do cache do npm>`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "baixa o @playwright/mcp e abre o Chrome do Flatpak"]
async fn playwright_controla_o_navegador() {
    let mut s = Playwright::default().servidor(Path::new("/nao-usado")).unwrap();
    s.env.insert("npm_config_cache".into(), std::env::var("CERNE_BUI_NPM").unwrap());
    let escuta = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let pagina = format!("http://{}/", escuta.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in escuta.incoming() {
            let mut s = s.unwrap();
            let _ = s.read(&mut [0; 4096]);
            let html = "<title>Teste</title><label>Nome <input id=n></label><button onclick=\"document.title='Oi '+n.value\">Enviar</button>";
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
        }
    });
    let c = Clientes::default();
    let t = Instant::now();
    let turno = c.para_o_turno(vec![s.clone()], &(Arc::new(|e| if let Evento::Aviso(a) = e { panic!("{a}") }) as Avisar)).await;
    let specs = turno.specs();
    eprintln!("ligou em {:?}, {} ferramentas, {} tokens", t.elapsed(), specs.len(), crate::context::estimate_tokens_for("", &serde_json::to_string(&specs).unwrap()));
    let porta = turno.0[0].navegador.as_ref().unwrap().porta;
    let perfil = turno.0[0].navegador.as_ref().unwrap().perfil.clone();
    assert!(!perfil.exists(), "o navegador abriu antes de ser usado");
    let usar = async |nome: &str, args: Value| {
        let r = turno.chamar(&format!("mcp__playwright__{nome}"), &args).await.unwrap();
        eprintln!("--- {nome} {args}\n{r:.1200?}");
        r.unwrap()
    };
    usar("browser_navigate", json!({"url": pagina})).await;
    let (foto, _) = usar("browser_snapshot", json!({})).await;
    let onde = |que: &str| foto.lines().find(|l| l.contains(que)).unwrap().split("[ref=").nth(1).unwrap().split(']').next().unwrap().to_string();
    assert_eq!(usar("browser_type", json!({"element": "Nome", "ref": onde("textbox"), "target": onde("textbox"), "text": "Ação"})).await.0, "(sem saida)");
    usar("browser_click", json!({"element": "Enviar", "ref": onde("button"), "target": onde("button")})).await;
    assert!(usar("browser_tabs", json!({"action": "list"})).await.0.contains("Oi Ação"));
    assert!(!usar("browser_take_screenshot", json!({})).await.1.is_empty());
    assert!(!c.testar(&s, None).await.unwrap().is_empty());
    drop(turno);
    c.desligar(PLAYWRIGHT);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", porta)).await.is_err(), "o navegador continua aberto");
    std::fs::remove_dir_all(&perfil).unwrap();
}
