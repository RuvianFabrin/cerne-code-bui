//! O laço inteiro contra um servidor de mentira, que fala o streaming da OpenAI.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;

use serde_json::json;

use super::*;
use crate::models::{FixedContextState, ProviderKind};
use crate::provedor::conexoes::Conexao;

/// Responde cada pedido com a próxima lista de `delta`s e devolve os corpos recebidos. Um `null` no fim
/// deixa a resposta aberta. Os pedaços saem de 7 em 7 bytes, partindo acentos ao meio.
pub fn servidor(respostas: Vec<Vec<Value>>) -> (String, std::sync::mpsc::Receiver<Value>) {
    let escuta = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", escuta.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut abertas = Vec::new();
        let mut respostas = respostas.into_iter();
        loop {
            let (mut s, _) = escuta.accept().unwrap();
            s.set_nodelay(true).unwrap();
            let mut leitor = BufReader::new(s.try_clone().unwrap());
            let mut tamanho = 0;
            let (mut lista, mut mostra) = (false, false);
            loop {
                let mut l = String::new();
                leitor.read_line(&mut l).unwrap();
                if let Some(n) = l.to_lowercase().strip_prefix("content-length:") {
                    tamanho = n.trim().parse().unwrap();
                }
                lista |= l.starts_with("GET ");
                mostra |= l.starts_with("POST /api/show");
                if l.trim().is_empty() {
                    break;
                }
            }
            if lista || mostra {
                leitor.read_exact(&mut vec![0; tamanho]).unwrap();
                let json = if lista { json!({"models": [{"name": "teste-a"}, {"name": "teste-b"}]}) } else { json!({"capabilities": ["completion", "vision"]}) }.to_string();
                write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}", json.len()).unwrap();
                continue;
            }
            let Some(deltas) = respostas.next() else { break };
            let mut corpo = vec![0; tamanho];
            leitor.read_exact(&mut corpo).unwrap();
            tx.send(serde_json::from_slice(&corpo).unwrap()).unwrap();
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
            let aberta = deltas.last().is_some_and(Value::is_null);
            let mut dados = String::new();
            for d in deltas.iter().filter(|d| !d.is_null()) {
                dados += &format!("data: {}\n\n", json!({"choices": [{"delta": d}]}));
            }
            if !aberta {
                dados += &format!("data: {}\n\ndata: [DONE]\n\n", json!({"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 100, "completion_tokens": 5}}));
            }
            for pedaco in dados.as_bytes().chunks(7) {
                s.write_all(pedaco).unwrap();
            }
            if aberta {
                abertas.push(s);
            }
        }
        std::thread::park();
    });
    (url, rx)
}

pub fn chamada(nome: &str, args: Value) -> Value {
    json!({"tool_calls": [{"index": 0, "id": format!("id-{nome}"), "function": {"name": nome, "arguments": args.to_string()}}]})
}

pub fn preparar(pasta: &Path, url: &str) -> (Arc<Ambiente>, Banco, String) {
    let _ = std::fs::remove_dir_all(pasta);
    std::fs::create_dir_all(pasta.join("projeto")).unwrap();
    let banco = Banco::abrir(&pasta.join("t.db")).unwrap();
    // `Ollama` não usa chave: o teste não toca no cofre do sistema
    let c = Conexao { id: "ollama".into(), tipo: ProviderKind::Ollama, nome: "Teste".into(), url: url.into(), contexto: Some(20_000), visao: false };
    banco.guardar_conexao(&c).unwrap();
    let id = banco.criar_sessao(Some(&c), "teste", None, &[FolderEntry { path: pasta.join("projeto").display().to_string(), mode: FolderMode::ReadWrite }]).unwrap();
    (Arc::new(Ambiente { banco: pasta.join("t.db"), pasta: pasta.into(), trabalhos: Trabalhos::default(), servidores: Default::default(), mcp: Default::default(), resumos: Mutex::default() }), banco, id)
}

/// Depois do turno, o resumo do ctx deslizante ainda abre o banco por um instante e recria arquivos na pasta.
pub fn apagar(dir: &Path) {
    for _ in 0..50 {
        if std::fs::remove_dir_all(dir).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // o Windows não apaga um arquivo aberto, e o banco do teste ainda está: fica na pasta temporária
    assert!(cfg!(windows), "não consegui apagar {}", dir.display());
}

fn pasta(nome: &str) -> PathBuf {
    std::env::temp_dir().join(format!("cerne-bui-{nome}-{}", std::process::id()))
}

fn papeis(b: &Banco, id: &str) -> Vec<(String, String)> {
    b.mensagens(id, 0..1_000, 10_000).unwrap().into_iter().map(|l| (l.papel, l.texto)).collect()
}

#[tokio::test]
async fn usa_ferramentas_pede_permissao_e_pergunta() {
    let dir = pasta("laco");
    let (url, pedidos) = servidor(vec![
        vec![json!({"content": "Vou gravar. "}), chamada("write_file", json!({"path": "ola.txt", "content": "coração"}))],
        vec![chamada("run_command", json!({"command": "rm ola.txt"}))],
        vec![chamada("ask", json!({"question": "Qual?", "options": ["um", "dois"]}))],
        vec![chamada("nao_existe", json!({}))],
        vec![json!({"content": "Pron"}), json!({"content": "to: ação ✅"})],
    ]);
    let (amb, banco, id) = preparar(&dir, &url);
    banco.acrescentar(&id, &mensagem("user", "grave")).unwrap();
    let vistos = Arc::new(Mutex::new((Vec::new(), None)));
    let v = vistos.clone();
    let avisar: Avisar = Arc::new(move |e| match e {
        Evento::Permissao { ferramenta, resposta, .. } => {
            let deixa = ferramenta == "write_file";
            v.lock().unwrap().0.push(ferramenta);
            resposta.send(deixa).unwrap();
        }
        Evento::Pergunta { opcoes, resposta, .. } => resposta.send(opcoes[1].clone()).unwrap(),
        Evento::Fim(e) => v.lock().unwrap().1 = Some(e),
        _ => {}
    });
    turno(amb, id.clone(), avisar, Arc::default()).await;

    let (permissoes, fim) = &*vistos.lock().unwrap();
    assert_eq!(*fim, Some(None));
    assert_eq!(*permissoes, ["write_file", "run_command"]); // `ask` e a inexistente não pedem
    assert_eq!(std::fs::read_to_string(dir.join("projeto/ola.txt")).unwrap(), "coração");
    let m = papeis(&banco, &id);
    assert_eq!(m.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), ["user", "assistant", "tool", "assistant", "tool", "assistant", "tool", "assistant", "tool", "assistant"]);
    assert!(m[4].1.contains("negada") && m[6].1 == "dois" && m[8].1.contains("desconhecida") && m[9].1 == "Pronto: ação ✅");

    let primeiro = pedidos.recv().unwrap();
    let sistema = primeiro["messages"][0]["content"].as_str().unwrap();
    assert!(sistema.starts_with(SYSTEM_PROMPT) && sistema.contains("ola") | sistema.contains("projeto"));
    assert_eq!(primeiro["tools"].as_array().unwrap().len(), 21);
    let ultimo = pedidos.iter().take(4).last().unwrap();
    assert_eq!(ultimo["messages"].as_array().unwrap().len(), 10);
    assert_eq!(ultimo["messages"][3]["tool_call_id"], "id-write_file");
    apagar(&dir);
}

/// Sem pasta e no modo manual: o anexo longo é lido sem pedir permissão, e só ele.
#[tokio::test]
async fn le_os_anexos_da_sessao_e_manda_as_imagens() {
    let dir = pasta("anexos-do-turno");
    let segredo = dir.join("segredo.txt");
    let (amb, banco, _) = preparar(&dir, "http://127.0.0.1:1/v1");
    std::fs::write(&segredo, "não era para ler").unwrap();
    let conexao = banco.conexoes().unwrap().remove(0);
    let id = banco.criar_sessao(Some(&conexao), "teste", None, &[]).unwrap();
    let guardados = anexos::pasta(&dir, &id);
    let bloco = anexos::bloco(&guardados, "rel.pdf", &format!("{}a senha é jacaré\n", "linha\n".repeat(3_000))).unwrap();
    let arq = guardados.join("rel.pdf.md").display().to_string();
    let (url, pedidos) = servidor(vec![
        vec![chamada("grep", json!({"pattern": "senha", "path": arq}))],
        vec![chamada("read_file", json!({"path": arq, "offset": 3000, "limit": 20}))],
        vec![chamada("read_file", json!({"path": format!("{}/../../segredo.txt", guardados.display())}))],
        vec![json!({"content": "jacaré"})],
        vec![json!({"content": "vejo"})],
    ]);
    banco.guardar_conexao(&Conexao { url, ..conexao.clone() }).unwrap();
    let mut m = mensagem("user", bloco);
    m.images = vec!["data:image/png;base64,AAAA".into()];
    banco.acrescentar(&id, &m).unwrap();
    assert_eq!(banco.mensagens(&id, 0..1, 10).unwrap()[0].imagens, m.images);
    let pediu = Arc::new(Mutex::new(Vec::new()));
    let p = pediu.clone();
    let avisar: Avisar = Arc::new(move |e| {
        if let Evento::Permissao { args, resposta, .. } = e {
            p.lock().unwrap().push(args);
            resposta.send(false).unwrap();
        }
    });
    turno(amb.clone(), id.clone(), avisar.clone(), Arc::default()).await;
    assert!(pediu.lock().unwrap().len() == 1 && pediu.lock().unwrap()[0].contains("segredo"), "{pediu:?}");
    let t = papeis(&banco, &id);
    assert!(t[2].1.contains("jacaré") && t[4].1.contains("jacaré") && t[6].1.contains("negada") && t[7].1 == "jacaré", "{t:?}");
    let primeiro = pedidos.recv().unwrap();
    let nomes: Vec<_> = primeiro["tools"].as_array().unwrap().iter().map(|f| f["function"]["name"].as_str().unwrap()).collect();
    assert!(nomes.contains(&"read_file") && nomes.contains(&"grep") && !nomes.contains(&"write_file") && !nomes.contains(&"run_command"), "{nomes:?}");
    // sem visão a imagem fica de fora; depois que o modelo mostra que vê, ela vai
    assert!(primeiro["messages"][1]["content"].is_string());
    banco.guardar_que_ve(&conexao, "teste").unwrap();
    turno(amb, id, avisar, Arc::default()).await;
    let ultimo = pedidos.iter().take(4).last().unwrap();
    assert_eq!(ultimo["messages"][1]["content"][1]["image_url"]["url"], "data:image/png;base64,AAAA");
    apagar(&dir);
}

/// O modelo de verdade lê um documento longo por partes e descreve uma imagem.
#[tokio::test]
#[ignore = "precisa de um servidor de modelo com visão rodando"]
async fn modelo_de_verdade_le_anexos() {
    let dir = pasta("real-anexos");
    let (url, modelo) = (std::env::var("CERNE_BUI_URL").unwrap(), std::env::var("CERNE_BUI_MODELO").unwrap());
    let (amb, banco, _) = preparar(&dir, &url);
    let c = Conexao { id: "teste-real".into(), tipo: ProviderKind::Custom, nome: "Real".into(), url, contexto: None, visao: false };
    banco.guardar_conexao(&c).unwrap();
    let t = Instant::now();
    assert!(crate::provedor::ve_imagens(&c.destino(), None, &modelo).await.unwrap());
    println!("aceita imagens, visto em {:.1?}", t.elapsed());
    banco.guardar_que_ve(&c, &modelo).unwrap();
    // metade vermelha, metade azul
    let img = image::RgbImage::from_fn(600, 300, |x, _| image::Rgb(if x < 300 { [220, 20, 20] } else { [20, 40, 220] }));
    img.save(dir.join("cores.png")).unwrap();
    let mut texto: String = (0..4_000).map(|i| format!("Linha {i}: nada de especial aqui.\n")).collect();
    texto.insert_str(texto.len() / 2, "O codigo do cofre e 88-JACA-31.\n");
    std::fs::write(dir.join("relatorio.xyz"), texto).unwrap();
    for (nome, pergunta, certo) in [("cores.png", "Quais são as duas cores desta imagem, da esquerda para a direita?", ["vermelh", "azul"]), ("relatorio.xyz", "Qual é o código do cofre?", ["88-JACA-31", ""])] {
        let id = banco.criar_sessao(Some(&c), &modelo, Some(30_000), &[]).unwrap();
        let lido = anexos::ler(&dir.join(nome)).unwrap();
        let mut m = mensagem("user", pergunta);
        if !lido.e_imagem {
            m.content = format!("{}\n\n{pergunta}", anexos::bloco(&anexos::pasta(&dir, &id), nome, &lido.texto).unwrap());
        }
        m.images = lido.imagens;
        banco.acrescentar(&id, &m).unwrap();
        let t = Instant::now();
        tokio::time::timeout(Duration::from_secs(120), turno(amb.clone(), id.clone(), Arc::new(|_| {}), Arc::default())).await.unwrap();
        println!("== {nome} em {:.1?}", t.elapsed());
        for (papel, texto) in papeis(&banco, &id).into_iter().skip(1) {
            println!("[{papel}] {}", texto.chars().take(300).collect::<String>().replace('\n', " | "));
        }
        let r = papeis(&banco, &id).pop().unwrap().1;
        assert!(certo.iter().all(|c| r.to_lowercase().contains(&c.to_lowercase())), "{r}");
    }
    apagar(&dir);
}

#[tokio::test]
async fn parar_guarda_o_que_ja_apareceu() {
    let dir = pasta("parar");
    let (url, _pedidos) = servidor(vec![vec![json!({"content": "começo da resposta"}), Value::Null]]);
    let (amb, banco, id) = preparar(&dir, &url);
    banco.acrescentar(&id, &mensagem("user", "oi")).unwrap();
    let parar = Arc::new(Notify::new());
    let p = parar.clone();
    let avisar: Avisar = Arc::new(move |e| {
        if matches!(e, Evento::Parcial(_)) {
            p.notify_one();
        }
    });
    tokio::time::timeout(Duration::from_secs(5), turno(amb, id.clone(), avisar, parar)).await.unwrap();
    assert_eq!(papeis(&banco, &id)[1], ("assistant".into(), "começo da resposta".into()));
    apagar(&dir);
}

#[tokio::test]
async fn conversa_longa_vai_so_ate_o_orcamento_e_o_corte_nao_recua() {
    let dir = pasta("longa");
    let (url, pedidos) = servidor(vec![vec![json!({"content": "a"})], vec![json!({"content": "b"})]]);
    let (amb, banco, id) = preparar(&dir, &url);
    banco.mudar_ctx(&id, &FixedContextState { enabled: true, blocks: true, tokens: 16_000, ..Default::default() }).unwrap();
    for i in 0..400 {
        banco.acrescentar(&id, &mensagem(if i % 2 == 0 { "user" } else { "assistant" }, format!("{i}: {}", "palavra ".repeat(100)))).unwrap();
    }
    let mut inicios = Vec::new();
    for _ in 0..2 {
        banco.acrescentar(&id, &mensagem("user", "e agora?")).unwrap();
        turno(amb.clone(), id.clone(), Arc::new(|_| {}), Arc::default()).await;
        let m = pedidos.recv().unwrap()["messages"].as_array().unwrap().clone();
        assert!(m.len() > 20 && m.len() < 200, "{} mensagens", m.len());
        assert_eq!(m.last().unwrap()["content"], "e agora?");
        inicios.push(m[1]["content"].as_str().unwrap().to_string());
    }
    // em blocos: o segundo envio começa no mesmo ponto, e o servidor aproveita o que já processou
    assert_eq!(inicios[0], inicios[1]);
    apagar(&dir);
}

fn ajustar_ctx(b: &Banco, id: &str, enabled: bool, rolling: bool, tokens: u32) {
    b.mudar_ctx(id, &FixedContextState { enabled, rolling, blocks: !rolling, tokens, ..Default::default() }).unwrap();
}

fn encher(b: &Banco, id: &str, n: usize) {
    for i in 0..n {
        b.acrescentar(id, &mensagem(if i % 2 == 0 { "user" } else { "assistant" }, format!("m{i}: {}", "palavra ".repeat(100)))).unwrap();
    }
}

#[tokio::test]
async fn janela_cheia_compacta_em_partes_e_o_chat_fica_inteiro() {
    let dir = pasta("compacta");
    // ~40 mil tokens numa janela de 20 mil: não cabe num pedido de resumo só
    let fala = |t: &str| vec![json!({"content": t})];
    let (url, pedidos) = servidor(vec![fala("RESUMO-1"), fala("RESUMO-2"), fala("RESUMO-3"), fala("RESUMO-4"), fala("fim"), fala("de novo")]);
    let (amb, banco, id) = preparar(&dir, &url);
    encher(&banco, &id, 200);
    banco.acrescentar(&id, &mensagem("user", "e agora?")).unwrap();
    let compactou = Arc::new(Mutex::new(0));
    let c = compactou.clone();
    let avisar: Avisar = Arc::new(move |e| match e {
        Evento::Compactou(n) => *c.lock().unwrap() = n,
        Evento::Fim(e) => assert_eq!(e, None),
        _ => {}
    });
    turno(amb.clone(), id.clone(), avisar.clone(), Arc::default()).await;
    let vistos: Vec<Value> = pedidos.try_iter().collect();
    let resumos = vistos.iter().filter(|p| p["messages"][0]["content"] == json!(include_str!("compaction_prompt.md").trim())).count();
    assert!(resumos > 1 && resumos == vistos.len() - 1, "{resumos} resumos em {} pedidos", vistos.len());
    // cada parte leva o resumo da anterior, e nada fica sem ser resumido
    let texto: String = vistos[..resumos].iter().map(|p| p["messages"][1]["content"].as_str().unwrap()).collect();
    assert!(vistos[1]["messages"][1]["content"].as_str().unwrap().contains("RESUMO-1"));
    let n = *compactou.lock().unwrap();
    assert!((100..200).contains(&n) && (0..n).all(|i| texto.contains(&format!("m{i}:"))));
    // a resposta veio com o último resumo e o fim literal
    let envio = vistos[resumos]["messages"].as_array().unwrap();
    assert!(serde_json::to_string(&envio[..2]).unwrap().contains(&format!("RESUMO-{resumos}")));
    assert!(envio.iter().any(|m| m["content"].as_str().unwrap().starts_with(&format!("m{n}:"))) && !json!(envio).to_string().contains(&format!("m{}:", n - 1)));
    assert_eq!(banco.sessao(&id).unwrap().mensagens, 202);

    // o turno seguinte aproveita o resumo gravado
    banco.acrescentar(&id, &mensagem("user", "mais")).unwrap();
    turno(amb, id.clone(), avisar, Arc::default()).await;
    let p: Vec<Value> = pedidos.try_iter().collect();
    assert!(p.len() == 1 && p[0].to_string().contains(&format!("RESUMO-{resumos}")));
    apagar(&dir);
}

#[tokio::test]
async fn deslizante_resume_depois_do_turno_so_o_que_saiu() {
    let dir = pasta("desliza");
    let fala = |t: &str| vec![json!({"content": t})];
    let (url, pedidos) = servidor(vec![fala("resposta"), fala("RESUMO"), fala("outra")]);
    let (amb, banco, id) = preparar(&dir, &url);
    ajustar_ctx(&banco, &id, true, true, 11_000);
    encher(&banco, &id, 160);
    banco.acrescentar(&id, &mensagem("user", "e agora?")).unwrap();
    let avisar: Avisar = Arc::new(|e| {
        if let Evento::ResumoFalhou(e) = e {
            eprintln!("resumo falhou: {e}");
        }
    });
    turno(amb.clone(), id.clone(), avisar, Arc::default()).await;
    for _ in 0..500 {
        if !banco.resumo(&id).unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(banco.resumo(&id).unwrap(), "RESUMO");
    let (envio, resumo) = (pedidos.recv().unwrap(), pedidos.recv().unwrap());
    let pedido = resumo["messages"][1]["content"].as_str().unwrap();
    assert!(pedido.starts_with("Resumo anterior:\n(nenhum)") && pedido.contains("m0:"));
    // o resumo termina onde o envio seguinte começa
    ajustar_ctx(&banco, &id, true, false, 11_000);
    let primeira = banco.para_o_modelo(&id, None).unwrap()[0].1.content.clone();
    let marca = primeira.split(' ').next().unwrap();
    assert!(!pedido.contains(marca) && envio.to_string().contains(marca), "{marca}");
    banco.acrescentar(&id, &mensagem("user", "mais")).unwrap();
    turno(amb, id.clone(), Arc::new(|_| {}), Arc::default()).await;
    assert!(pedidos.recv().unwrap().to_string().contains("RESUMO"));
    apagar(&dir);
}

#[tokio::test]
async fn resumo_vazio_nao_apaga_nada() {
    let dir = pasta("vazio");
    let (url, _p) = servidor(vec![vec![json!({"content": " "})]]);
    let (amb, banco, id) = preparar(&dir, &url);
    encher(&banco, &id, 60);
    let erro = Arc::new(Mutex::new(None));
    let e2 = erro.clone();
    compactar(amb, id.clone(), Arc::new(move |e| if let Evento::Fim(e) = e { *e2.lock().unwrap() = e }), Arc::default()).await;
    assert!(erro.lock().unwrap().as_ref().unwrap().contains("vazio"));
    assert_eq!(banco.para_o_modelo(&id, None).unwrap().len(), 60);
    apagar(&dir);
}

#[test]
fn memoria_acrescenta_sem_reescrever_e_loop_e_detectado() {
    let dir = pasta("memoria");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("MEMORY.md"), "- escrito à mão").unwrap();
    memoria_geral::lembrar(&dir, "gosta de\nRust").unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("MEMORY.md")).unwrap(), "- escrito à mão\n- gosta de Rust\n");
    apagar(&dir);

    let igual = vec![("grep".to_string(), "{}".to_string()); 20];
    assert!(travou(&igual) && !travou(&igual[1..]));
    let mut outra = igual;
    outra[19].1 = "{\"a\":1}".into();
    assert!(!travou(&outra));
}

#[tokio::test]
async fn mudar_as_pastas_vale_no_meio_do_turno() {
    let dir = pasta("pastas");
    let gravar = |n: &str| vec![chamada("write_file", json!({"path": n, "content": "x"}))];
    let (url, pedidos) = servidor(vec![gravar("a.txt"), gravar("b.txt"), gravar("c.txt"), vec![chamada("run_command", json!({"command": "touch d.txt"}))], vec![json!({"content": "fim"})], vec![json!({"content": "ok"})]]);
    let (amb, banco, id) = preparar(&dir, &url);
    banco.acrescentar(&id, &mensagem("user", "grave")).unwrap();
    // com o cartão de permissão na tela, a pasta vira só leitura (2º) e depois sai (3º, o do
    // comando: numa pasta só de leitura a edição é recusada sem perguntar)
    let (vez, arq, sessao) = (Mutex::new(0), dir.join("t.db"), id.clone());
    let projeto = dir.join("projeto").display().to_string();
    let avisar: Avisar = Arc::new(move |e| {
        if let Evento::Permissao { resposta, .. } = e {
            let mut vez = vez.lock().unwrap();
            *vez += 1;
            let b = Banco::abrir(&arq).unwrap();
            match *vez {
                2 => b.mudar_pastas(&sessao, &[FolderEntry { path: projeto.clone(), mode: FolderMode::Read }]).unwrap(),
                3 => b.mudar_pastas(&sessao, &[]).unwrap(),
                _ => {}
            }
            resposta.send(true).unwrap();
        }
    });
    turno(amb.clone(), id.clone(), avisar, Arc::default()).await;
    let existe = |n: &str| dir.join("projeto").join(n).exists();
    assert!(existe("a.txt") && !existe("b.txt") && !existe("c.txt") && !existe("d.txt"));
    let m = papeis(&banco, &id);
    assert!([4, 6, 8].iter().all(|&i| m[i].1.starts_with("erro")) && m[6].1.contains("somente leitura"), "{m:?}");
    // no turno seguinte o modelo já não recebe as ferramentas de arquivo
    banco.acrescentar(&id, &mensagem("user", "e agora?")).unwrap();
    turno(amb, id.clone(), Arc::new(|_| {}), Arc::default()).await;
    let ultimo = pedidos.try_iter().last().unwrap();
    assert!(ultimo["tools"].as_array().unwrap().iter().all(|t| t["function"]["name"] != "write_file"));
    assert!(ultimo["messages"][0]["content"].as_str().unwrap().contains("NAO tem pasta de projeto"));
    apagar(&dir);
}

fn por_na_fila(b: &Banco, id: &str, arq: &Path, limpar: bool, tarefas: Value) {
    std::fs::write(arq, json!({ "tarefas": tarefas }).to_string()).unwrap();
    b.mudar_fila(id, &arq.display().to_string(), limpar).unwrap();
    b.mudar_modo(id, ExecutionMode::Yolo).unwrap();
}

fn estados(arq: &Path) -> Vec<String> {
    fila::Fila::ler(arq).unwrap().itens().into_iter().map(|i| i.status).collect()
}

/// Roda a fila e devolve os avisos e o erro do fim.
async fn rodar_fila(amb: &Arc<Ambiente>, id: &str) -> (Vec<String>, Option<String>) {
    let visto = Arc::new(Mutex::new((Vec::new(), None)));
    let v = visto.clone();
    let avisar: Avisar = Arc::new(move |e| match e {
        Evento::Aviso(t) => v.lock().unwrap().0.push(t),
        Evento::Fim(e) => v.lock().unwrap().1 = e,
        _ => {}
    });
    fila::rodar(amb.clone(), id.into(), avisar, Arc::default()).await;
    std::mem::take(&mut *visto.lock().unwrap())
}

fn textos(pedido: &Value) -> String {
    pedido["messages"].as_array().unwrap()[1..].iter().filter_map(|m| m["content"].as_str()).collect::<Vec<_>>().join("\n")
}

#[tokio::test]
async fn fila_em_blocos_mantem_o_historico_ou_reinicia_a_cada_item() {
    for limpar in [false, true] {
        let dir = pasta(if limpar { "fila-limpa" } else { "fila-mantem" });
        let diz = |t: &str| vec![json!({"content": t})];
        let (url, pedidos) = servidor(vec![
            vec![chamada("write_file", json!({"path": "a.txt", "content": "A"}))],
            diz("Gravei a.txt."),
            diz("Ainda não foi feito."),
            diz("feito"),
            vec![chamada("update_session_memory", json!({"modo": "acrescentar", "conteudo": "- a.txt existe"}))],
            diz("Memória salva."),
            diz("Conferi o b."),
            diz("Feito."),
            diz("nada a salvar"),
        ]);
        let (amb, banco, id) = preparar(&dir, &url);
        ajustar_ctx(&banco, &id, true, false, 15_000);
        banco.acrescentar(&id, &mensagem("user", "conversa antiga")).unwrap();
        banco.acrescentar(&id, &mensagem("assistant", "certo")).unwrap();
        let arq = dir.join("tarefas.json");
        por_na_fila(&banco, &id, &arq, limpar, json!([{"id": 1, "descricao": "Crie a.txt", "status": "fazer"}, {"id": 2, "descricao": "x", "status": "pronto"}, {"id": 3, "titulo": "Confira o b", "status": "fazer"}]));
        let (avisos, erro) = rodar_fila(&amb, &id).await;
        assert_eq!(erro, None);
        assert_eq!(avisos, ["Fila concluída: 2 itens foram para testar."]);
        assert_eq!(estados(&arq), ["testar", "pronto", "testar"]);
        assert_eq!(banco.memoria(&id).unwrap(), "## Estado recente\n- a.txt existe");

        let p: Vec<Value> = pedidos.try_iter().collect();
        assert_eq!(p.len(), 9); // com o ctx fixo nada é compactado entre os itens
        let sistema = |i: usize| p[i]["messages"][0]["content"].as_str().unwrap();
        assert!(sistema(0).contains("(vazia)") && sistema(0).contains(fila::prompt(true).trim()));
        assert!(sistema(6).contains("- a.txt existe"));
        assert!(textos(&p[2]).contains("posso colocar para testar?"));
        // o segundo item vê ou não a conversa do primeiro; o chat fica inteiro nos dois casos
        assert!(textos(&p[6]).ends_with("Confira o b"));
        assert_eq!(textos(&p[6]).contains("conversa antiga") && textos(&p[6]).contains("Crie a.txt"), !limpar);
        assert!(textos(&p[7]).contains("Conferi o b."));
        assert_eq!(papeis(&banco, &id).len(), 20);
        apagar(&dir);
    }
}

#[tokio::test]
async fn fila_longa_corta_em_blocos_sem_perder_o_item() {
    let dir = pasta("fila-longa");
    let (url, pedidos) = servidor([["Pronto.", "feito", "nada a salvar"]; 3].concat().into_iter().map(|t| vec![json!({"content": t})]).collect());
    let (amb, banco, id) = preparar(&dir, &url);
    ajustar_ctx(&banco, &id, true, false, 9_000);
    encher(&banco, &id, 60);
    let arq = dir.join("tarefas.json");
    por_na_fila(&banco, &id, &arq, false, (1..=3).map(|i| json!({"id": i, "descricao": format!("Tarefa {i}"), "status": "fazer"})).collect());
    assert_eq!(rodar_fila(&amb, &id).await.1, None);
    assert_eq!(estados(&arq), ["testar"; 3]);
    let p: Vec<Value> = pedidos.try_iter().collect();
    assert_eq!(p.len(), 9);
    // o começo do envio é o mesmo de um pedido para o outro: o servidor reaproveita o que já leu
    let inicio = |v: &Value| v["messages"][1]["content"].clone();
    assert!(p.iter().all(|v| inicio(v) == inicio(&p[0])), "o corte andou sem precisar");
    assert!(p[0]["messages"].as_array().unwrap().len() < 60, "nada foi cortado");
    assert!(textos(&p[8]).contains("Tarefa 1") && textos(&p[8]).contains("Tarefa 3"));
    apagar(&dir);
}

#[tokio::test]
async fn fila_para_no_item_nao_confirmado_e_compacta_sem_ctx_fixo() {
    let dir = pasta("fila-para");
    let mut respostas = vec!["Feito o primeiro.", "feito", "salvei", "## Objetivo\n\nFazer a fila.", "Tentei."];
    respostas.extend(["Falta o teste, não está feito."; 3]);
    let (url, pedidos) = servidor(respostas.into_iter().map(|t| vec![json!({"content": t})]).collect());
    let (amb, banco, id) = preparar(&dir, &url);
    let arq = dir.join("tarefas.json");
    por_na_fila(&banco, &id, &arq, false, json!([{"id": "a", "descricao": "Um", "status": "fazer"}, {"id": "b", "descricao": "Dois", "status": "fazer"}, {"id": "c", "descricao": "Três", "status": "fazer"}]));
    encher(&banco, &id, 20);
    let (avisos, erro) = rodar_fila(&amb, &id).await;
    assert_eq!(erro, None);
    assert!(avisos.len() == 1 && avisos[0].contains("item b") && avisos[0].contains("3 tentativas"), "{avisos:?}");
    assert_eq!(estados(&arq), ["testar", "fazer", "fazer"]);
    assert_eq!(pedidos.try_iter().count(), 8);
    assert!(banco.resumo(&id).unwrap().contains("Fazer a fila"));

    // sem arquivo a fila diz o que falta em vez de rodar
    std::fs::remove_file(&arq).unwrap();
    assert!(rodar_fila(&amb, &id).await.1.unwrap().contains("Não foi possível ler"));
    apagar(&dir);
}

#[tokio::test]
async fn compacta_com_o_prompt_do_usuario() {
    let dir = pasta("prompt");
    let fala = |t: &str| vec![json!({"content": t})];
    let (url, pedidos) = servidor(vec![fala("R1"), fala("R2")]);
    let (amb, banco, id) = preparar(&dir, &url);
    let sistema = || pedidos.recv().unwrap()["messages"][0]["content"].as_str().unwrap().to_string();
    assert_eq!(guardar_prompt(&banco, "  Resuma em tópicos.\n").unwrap(), "Resuma em tópicos.");
    encher(&banco, &id, 20);
    compactar(amb.clone(), id.clone(), Arc::new(|_| {}), Arc::default()).await;
    assert_eq!(sistema(), "Resuma em tópicos.");
    // vazio é o padrão, que não fica copiado no banco
    assert_eq!(guardar_prompt(&banco, " \n").unwrap(), prompt_padrao());
    guardar_prompt(&banco, prompt_padrao()).unwrap();
    assert_eq!(banco.preferencia("prompt_da_compactacao").unwrap().as_deref(), Some(""));
    encher(&banco, &id, 20);
    compactar(amb, id, Arc::new(|_| {}), Arc::default()).await;
    assert_eq!(sistema(), include_str!("compaction_prompt.md").trim());
    apagar(&dir);
}

/// Com um modelo de verdade: `CERNE_BUI_MODELO=nome CERNE_BUI_URL=http://…/v1 cargo test -- --ignored`.
#[tokio::test]
#[ignore = "precisa de um servidor de modelo rodando"]
async fn modelo_de_verdade_corrige_um_programa() {
    let dir = pasta("real");
    let (url, modelo) = (std::env::var("CERNE_BUI_URL").unwrap(), std::env::var("CERNE_BUI_MODELO").unwrap());
    let (amb, banco, id) = preparar(&dir, &url);
    let c = banco.conexoes().unwrap().remove(0);
    banco.mudar_modelo(&id, &c, &modelo, Some(64_000)).unwrap();
    banco.mudar_modo(&id, ExecutionMode::Yolo).unwrap();
    std::fs::write(dir.join("projeto/media.sh"), "#!/bin/sh\n# média de dois números\necho $(( $1 + $2 / 2 ))\n").unwrap();
    let inicio = Instant::now();
    let fim = Arc::new(Mutex::new(None));
    for texto in ["O script media.sh calcula a média errada. Corrija e rode `sh media.sh 4 8` para confirmar que dá 6.", "Em uma frase curta e com acentos: o que estava errado?"] {
        banco.acrescentar(&id, &mensagem("user", texto)).unwrap();
        let f = fim.clone();
        let avisar: Avisar = Arc::new(move |e| match e {
            Evento::Fim(e) => *f.lock().unwrap() = Some(e),
            Evento::Uso { usados, janela } => println!("  ctx {usados}/{janela}"),
            _ => {}
        });
        tokio::time::timeout(Duration::from_secs(100), turno(amb.clone(), id.clone(), avisar, Arc::default())).await.unwrap();
        assert_eq!(*fim.lock().unwrap(), Some(None));
        println!("-- {:.1?}", inicio.elapsed());
    }
    for (papel, texto) in papeis(&banco, &id) {
        println!("[{papel}] {}", texto.chars().take(300).collect::<String>());
    }
    let r = std::process::Command::new("sh").arg(dir.join("projeto/media.sh")).args(["4", "8"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&r.stdout).trim(), "6");
    apagar(&dir);
}

/// Os fatos do começo da conversa sobrevivem ao resumo.
#[tokio::test]
#[ignore = "precisa de um servidor de modelo rodando"]
async fn modelo_de_verdade_lembra_depois_de_compactar() {
    let (url, modelo) = (std::env::var("CERNE_BUI_URL").unwrap(), std::env::var("CERNE_BUI_MODELO").unwrap());
    for deslizante in [false, true] {
        let dir = pasta(if deslizante { "real-desliza" } else { "real-compacta" });
        let (amb, banco, id) = preparar(&dir, &url);
        // como a conexão do usuário: personalizada, sem desligar o raciocínio
        let c = Conexao { id: "teste-real".into(), tipo: ProviderKind::Custom, nome: "Real".into(), url: url.clone(), contexto: None, visao: false };
        banco.guardar_conexao(&c).unwrap();
        banco.mudar_modelo(&id, &c, &modelo, Some(20_000)).unwrap();
        ajustar_ctx(&banco, &id, deslizante, deslizante, 9_000);
        for (u, a) in [
            ("O projeto se chama Jacarandá e a porta do serviço é 47213. Nunca use tabs no código.", "Anotado: Jacarandá, porta 47213, sem tabs."),
            ("Corrigimos o erro E0502 em src/fila.rs clonando o id antes do laço.", "Certo, src/fila.rs está corrigido."),
        ] {
            banco.acrescentar(&id, &mensagem("user", u)).unwrap();
            banco.acrescentar(&id, &mensagem("assistant", a)).unwrap();
        }
        for i in 0..90 {
            banco.acrescentar(&id, &mensagem("user", format!("Item {i}: explique rapidamente a etapa {i} do relatório de vendas."))).unwrap();
            banco.acrescentar(&id, &mensagem("assistant", format!("A etapa {i} soma as vendas do dia {i}, compara com a meta e grava a linha {i} da planilha. {}", "Os valores são conferidos com o caixa antes de seguir. ".repeat(9)))).unwrap();
        }
        let inicio = Instant::now();
        let falhas = Arc::new(Mutex::new(Vec::new()));
        for pergunta in ["Responda só OK.", "Sem usar ferramentas: qual o nome do projeto, a porta do serviço e o arquivo em que corrigimos o E0502?"] {
            banco.acrescentar(&id, &mensagem("user", pergunta)).unwrap();
            let f = falhas.clone();
            let avisar: Avisar = Arc::new(move |e| match e {
                Evento::Fim(Some(e)) | Evento::ResumoFalhou(e) => f.lock().unwrap().push(e),
                Evento::Compactou(n) => println!("  {n} mensagens compactadas"),
                _ => {}
            });
            tokio::time::timeout(Duration::from_secs(170), turno(amb.clone(), id.clone(), avisar, Arc::default())).await.unwrap();
            println!("  turno em {:.1?}", inicio.elapsed());
            let resumo = amb.resumos.lock().unwrap().get(&id).cloned();
            while resumo.as_ref().is_some_and(|r| !r.is_finished()) {
                assert!(inicio.elapsed() < Duration::from_secs(170));
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            println!("  resumo em dia em {:.1?}", inicio.elapsed());
        }
        assert!(falhas.lock().unwrap().is_empty(), "{:?}", falhas.lock().unwrap());
        println!("== deslizante: {deslizante}\n{}\n-- resposta: {}", banco.resumo(&id).unwrap(), papeis(&banco, &id).last().unwrap().1);
        let r = papeis(&banco, &id).last().unwrap().1.clone();
        assert!(r.contains("Jacarandá") && r.contains("47213") && r.contains("fila.rs"));
        apagar(&dir);
    }
}

/// Três tarefas encadeadas, com o ctx fixo em blocos e o histórico mantido.
#[tokio::test]
#[ignore = "precisa de um servidor de modelo rodando"]
async fn modelo_de_verdade_faz_a_fila() {
    let dir = pasta("real-fila");
    let (url, modelo) = (std::env::var("CERNE_BUI_URL").unwrap(), std::env::var("CERNE_BUI_MODELO").unwrap());
    let (amb, mut banco, id) = preparar(&dir, &url);
    let c = Conexao { id: "teste-real".into(), tipo: ProviderKind::Custom, nome: "Real".into(), url, contexto: None, visao: false };
    banco.guardar_conexao(&c).unwrap();
    banco.mudar_modelo(&id, &c, &modelo, Some(64_000)).unwrap();
    // apertado, para a janela cortar no meio da fila
    ajustar_ctx(&banco, &id, true, false, 5_000);
    let arq = dir.join("tarefas.json");
    por_na_fila(&banco, &id, &arq, false, json!([
        {"id": 1, "descricao": "Crie o script soma.sh, que imprime a soma dos dois argumentos. Teste com 2 e 3.", "status": "fazer"},
        {"id": 2, "descricao": "Crie dobro.sh, que imprime o dobro do argumento chamando o script da tarefa anterior. Teste com 7.", "status": "fazer"},
        {"id": 3, "descricao": "Crie LEIAME.md em português explicando em poucas linhas os scripts que você criou nesta sessão.", "status": "fazer"}
    ]));
    let inicio = Instant::now();
    let (avisos, erro) = tokio::time::timeout(Duration::from_secs(280), rodar_fila(&amb, &id)).await.unwrap();
    println!("{avisos:?} {erro:?} em {:.1?}", inicio.elapsed());
    for (papel, texto) in papeis(&banco, &id) {
        println!("[{papel}] {}", texto.chars().take(220).collect::<String>().replace('\n', " | "));
    }
    println!("== memória\n{}", banco.memoria(&id).unwrap());
    let corte: Option<i64> = banco.conexao().query_row("SELECT inicio_janela FROM session WHERE id = ?", [&id], |r| r.get(0)).unwrap();
    println!("== a janela começa na mensagem {corte:?}");
    assert!(corte > Some(0), "nada foi cortado: o limite do teste está folgado");
    assert_eq!(erro, None);
    assert_eq!(estados(&arq), ["testar"; 3]);
    let roda = |s: &str, a: &[&str]| String::from_utf8(std::process::Command::new("bash").current_dir(dir.join("projeto")).arg(s).args(a).output().unwrap().stdout).unwrap();
    assert_eq!((roda("soma.sh", &["2", "3"]).trim(), roda("dobro.sh", &["7"]).trim()), ("5", "14"));
    let leia = std::fs::read_to_string(dir.join("projeto/LEIAME.md")).unwrap();
    assert!(leia.contains("soma.sh") && leia.contains("dobro.sh"), "{leia}");
    apagar(&dir);
}

/// No YOLO as edições entram na lista; rejeitar desfaz só a escolhida, e o modelo fica sabendo.
#[tokio::test]
async fn edicoes_do_yolo_podem_ser_rejeitadas() {
    let dir = pasta("revisao");
    let arq = dir.join("projeto/a.txt");
    let edita = |de: &str, para: &str| chamada("edit_file", json!({"path": "a.txt", "old_str": de, "new_str": para}));
    let (url, _pedidos) = servidor(vec![
        vec![edita("um", "UM")],
        vec![edita("cinco", "CINCO")],
        vec![edita("CINCO", "5")],
        vec![chamada("write_file", json!({"path": "novo/b.txt", "content": "b"}))],
        vec![chamada("write_file", json!({"path": "novo/b.txt", "content": "b"}))],
        vec![json!({"content": "Pronto"})],
        vec![edita("dois", "DOIS")],
        vec![json!({"content": "Pronto"})],
    ]);
    let (amb, banco, id) = preparar(&dir, &url);
    // Windows-1252: a volta é exata
    let original = b"um\ndois\ntr\xeas\nquatro\ncinco\n";
    std::fs::write(&arq, original).unwrap();
    banco.mudar_modo(&id, ExecutionMode::Yolo).unwrap();
    banco.acrescentar(&id, &mensagem("user", "edite")).unwrap();
    turno(amb.clone(), id.clone(), Arc::new(|e| assert!(!matches!(e, Evento::Permissao { .. }))), Arc::default()).await;
    let e = banco.edicoes(&id).unwrap();
    // gravar o mesmo conteúdo não é uma edição
    assert_eq!(e.iter().map(|e| (e.nova, e.mais, e.menos)).collect::<Vec<_>>(), [(false, 1, 1), (false, 1, 1), (false, 1, 1), (true, 1, 0)]);

    // a do meio foi refeita pela seguinte: recusa e não muda nada
    assert!(revisao::rejeitar(&banco, e[1].id).unwrap_err().to_string().contains("mais nova"));
    assert_eq!(std::fs::read(&arq).unwrap(), b"UM\ndois\ntr\xeas\nquatro\n5\n");
    revisao::rejeitar(&banco, e[0].id).unwrap();
    assert_eq!(std::fs::read(&arq).unwrap(), b"um\ndois\ntr\xeas\nquatro\n5\n");
    revisao::rejeitar(&banco, e[2].id).unwrap();
    revisao::rejeitar(&banco, e[1].id).unwrap();
    assert_eq!(std::fs::read(&arq).unwrap(), original);
    revisao::rejeitar(&banco, e[3].id).unwrap();
    assert!(!dir.join("projeto/novo/b.txt").exists() && banco.edicoes(&id).unwrap().is_empty());
    assert!(revisao::rejeitar(&banco, e[3].id).is_err());

    banco.acrescentar(&id, &mensagem("user", "mais")).unwrap();
    turno(amb, id.clone(), Arc::new(|_| {}), Arc::default()).await;
    let m = papeis(&banco, &id);
    let resultado = &m[m.len() - 2].1;
    assert!(resultado.starts_with("[Aviso do app: o usuario rejeitou") && resultado.matches("a.txt.").count() == 0 && resultado.contains("Diff:\n"), "{resultado}");
    assert!(banco.rejeitadas(&id).unwrap().0.is_empty());
    // aceitar só tira da lista
    let ids: Vec<i64> = banco.edicoes(&id).unwrap().iter().map(|e| e.id).collect();
    banco.esquecer_edicoes(&ids).unwrap();
    assert!(ids.len() == 1 && banco.edicoes(&id).unwrap().is_empty() && std::fs::read_to_string(&arq).is_err());
    // o que não se revê não cresce sem fim
    for i in 0..crate::db::MAX_EDICOES + 5 {
        banco.guardar_edicao(&id, &format!("/{i}"), None, b"x", (1, 0)).unwrap();
    }
    let e = banco.edicoes(&id).unwrap();
    assert!(e.len() == crate::db::MAX_EDICOES as usize && e[0].caminho == "/5");
    apagar(&dir);
}

/// No Manual o pedido leva o diff, e só se grava o que foi visto.
#[tokio::test]
async fn no_manual_o_diff_vem_antes_de_gravar() {
    let dir = pasta("diff-antes");
    let arq = dir.join("projeto/a.txt");
    let edita = |de: &str, para: &str| vec![chamada("edit_file", json!({"path": "a.txt", "old_str": de, "new_str": para}))];
    let (url, _pedidos) = servidor(vec![edita("não tem", "x"), edita("um", "UM"), edita("dois", "DOIS"), edita("dois", "2"), vec![json!({"content": "Fim"})]]);
    let (amb, banco, id) = preparar(&dir, &url);
    std::fs::write(&arq, "um\ndois\n").unwrap();
    banco.acrescentar(&id, &mensagem("user", "edite")).unwrap();
    let (vistos, a) = (Arc::new(Mutex::new(Vec::new())), arq.clone());
    let v = vistos.clone();
    let avisar: Avisar = Arc::new(move |e| {
        if let Evento::Permissao { edicao, resposta, .. } = e {
            let mut v = v.lock().unwrap();
            v.push(edicao.unwrap().1);
            // a 1ª é aceita; na 2ª o arquivo muda enquanto se olha; a 3ª é rejeitada
            if v.len() == 2 {
                std::fs::write(&a, "UM\ndois\ntrês\n").unwrap();
            }
            resposta.send(v.len() < 3).unwrap();
        }
    });
    turno(amb, id.clone(), avisar, Arc::default()).await;
    let v = vistos.lock().unwrap();
    // o trecho que não existe volta ao modelo sem incomodar ninguém
    assert!(v.len() == 3 && v[0].contains("-um\n+UM") && v[1].contains("+DOIS"), "{v:?}");
    assert_eq!(std::fs::read_to_string(&arq).unwrap(), "UM\ndois\ntrês\n");
    let m = papeis(&banco, &id);
    assert!(m[2].1.contains("nao encontrado") && m[4].1.contains("Diff:") && m[6].1.contains("mudou enquanto") && m[8].1.contains("negada"), "{m:?}");
    assert!(banco.edicoes(&id).unwrap().is_empty(), "o que já foi aprovado não volta para revisão");
    apagar(&dir);
}

#[tokio::test]
async fn pesquisa_na_internet_num_chat() {
    use crate::provedor::busca::{Busca, Buscador};
    let (url, pedidos) = servidor(vec![
        vec![chamada("web_search", json!({"queries": ["ação hoje", " "]}))],
        vec![chamada("web_fetch", json!({"url": "http://127.0.0.1:1/"}))],
        vec![json!({"content": "Achei."})],
    ]);
    let dir = pasta("pesquisa");
    let (amb, banco, id) = preparar(&dir, &url);
    banco.mudar_pastas(&id, &[]).unwrap();
    let (base, fio) = crate::provedor::imagem::testes::api(vec![(200, json!({"results": vec![json!({"title": "Notícia", "url": "https://a.b/c", "content": "trecho"}); 8]}))]);
    banco.guardar_busca(&Busca { provider: Buscador::Searxng, searxng_url: base, ..Default::default() }).unwrap();
    banco.acrescentar(&id, &mensagem("user", "pesquise")).unwrap();
    // no Manual cada pesquisa pede permissão, como no Cerne Code
    let pediu = Arc::new(Mutex::new(Vec::new()));
    let p = pediu.clone();
    let avisar: Avisar = Arc::new(move |e| {
        if let Evento::Permissao { ferramenta, resposta, .. } = e {
            p.lock().unwrap().push(ferramenta);
            resposta.send(true).unwrap();
        }
    });
    turno(amb, id.clone(), avisar, Arc::default()).await;
    assert_eq!(*pediu.lock().unwrap(), ["web_search", "web_fetch"]);
    assert!(fio.join().unwrap()[0].contains("q=a%C3%A7%C3%A3o+hoje"));
    let m = papeis(&banco, &id);
    assert!(m[2].1.starts_with("1. Notícia — https://a.b/c") && m[4].1.contains("bloqueado"), "{m:?}");
    assert!(pedidos.recv().unwrap()["tools"].to_string().contains("web_fetch"));
    apagar(&dir);
}

/// Uma conversa em que a pesquisa falhou por falta de chave, com um pedido novo no fim.
fn depois_da_falha(banco: &Banco, id: &str, voz: &str) {
    let mut pediu = mensagem("assistant", "");
    pediu.tool_calls = serde_json::from_value(json!([{"id": "c1", "type": "function", "function": {"name": "web_search", "arguments": "{\"queries\":[\"notícias socialismo hoje\",\"notícias neoliberalismo hoje\"]}"}}])).unwrap();
    let falha = "(busca falhou: a pesquisa pelo Exa precisa de uma chave de API: ponha em Configurações, aba Pesquisa)";
    let mut veio = mensagem("tool", format!("### Resultados para \"notícias socialismo hoje\"\n\n{falha}\n\n---\n\n### Resultados para \"notícias neoliberalismo hoje\"\n\n{falha}"));
    (veio.tool_call_id, veio.name) = (Some("c1".into()), Some("web_search".into()));
    for m in [
        mensagem("user", format!("Agora pesquisa na internet as notícias de hoje sobre socialismo e neoliberalismo.{voz}")),
        pediu,
        veio,
        mensagem("assistant", "A busca na web não funcionou porque falta uma chave de API nas configurações. Se quiser ativar isso, precisa configurar a chave na aba Pesquisa."),
        mensagem("user", format!("Vou configurar.{voz}")),
        mensagem("assistant", "Beleza, vai lá configurar e depois me avisa que eu tento pesquisar de novo."),
        mensagem("user", format!("Pesquisa para mim as notícias sobre esses.{voz}")),
    ] {
        banco.acrescentar(id, &m).unwrap();
    }
}

#[tokio::test]
async fn depois_de_uma_pesquisa_que_falhou_o_modelo_e_avisado_de_que_pode_tentar() {
    use crate::provedor::busca::{Busca, Buscador};
    let (url, pedidos) = servidor(vec![
        vec![chamada("web_search", json!({"queries": ["notícias"]}))],
        vec![json!({"content": "Achei."})],
        vec![json!({"content": "De nada."})],
    ]);
    let dir = pasta("pesquisa-de-novo");
    let (amb, banco, id) = preparar(&dir, &url);
    banco.mudar_modo(&id, ExecutionMode::Yolo).unwrap();
    let (base, fio) = crate::provedor::imagem::testes::api(vec![(200, json!({"results": vec![json!({"title": "Notícia", "url": "https://a.b/c", "content": "trecho"}); 8]}))]);
    banco.guardar_busca(&Busca { provider: Buscador::Searxng, searxng_url: base, ..Default::default() }).unwrap();
    depois_da_falha(&banco, &id, "");
    let avisar: Avisar = Arc::new(|_| {});
    turno(amb.clone(), id.clone(), avisar.clone(), Arc::default()).await;
    fio.join().unwrap();
    banco.acrescentar(&id, &mensagem("user", "obrigado")).unwrap();
    turno(amb, id.clone(), avisar, Arc::default()).await;
    let aviso = "[Aviso do aplicativo: a última pesquisa";
    let enviados: Vec<String> = pedidos.try_iter().map(|p| p["messages"].to_string()).collect();
    assert!(enviados.len() == 3 && enviados[0].matches(aviso).count() == 1, "{enviados:?}");
    // a que deu certo tira o aviso, que nunca é gravado
    assert!(!enviados[2].contains(aviso) && !papeis(&banco, &id).iter().any(|m| m.1.contains(aviso)));
    apagar(&dir);
}

#[tokio::test]
#[ignore = "precisa de um servidor de modelo rodando"]
async fn modelo_de_verdade_pesquisa_de_novo_depois_da_falha() {
    use crate::provedor::busca::{Busca, Buscador};
    let (url, modelo) = (std::env::var("CERNE_BUI_URL").unwrap(), std::env::var("CERNE_BUI_MODELO").unwrap());
    let mut tentou = 0;
    for i in 0..12 {
        let dir = pasta(&format!("real-pesquisa{i}"));
        let (amb, banco, _) = preparar(&dir, &url);
        let c = Conexao { id: "teste-real".into(), tipo: ProviderKind::Custom, nome: "Real".into(), url: url.clone(), contexto: None, visao: false };
        banco.guardar_conexao(&c).unwrap();
        let id = banco.criar_sessao(Some(&c), &modelo, Some(30_000), &[FolderEntry { path: dir.join("projeto").display().to_string(), mode: FolderMode::ReadWrite }]).unwrap();
        banco.mudar_modo(&id, ExecutionMode::Yolo).unwrap();
        // sem servidor de pesquisa: só interessa se o modelo tenta
        banco.guardar_busca(&Busca { provider: Buscador::Searxng, searxng_url: "http://127.0.0.1:1".into(), ..Default::default() }).unwrap();
        depois_da_falha(&banco, &id, crate::tela::PARA_OUVIR);
        let antes = papeis(&banco, &id).len();
        tokio::time::timeout(Duration::from_secs(30), turno_falado(amb, id.clone(), Arc::new(|_| {}), Arc::default())).await.unwrap();
        let novas = papeis(&banco, &id).split_off(antes);
        let sim = novas.iter().any(|m| m.0 == "tool");
        println!("{i}: pesquisou={sim} {}", novas.last().map_or("", |m| m.1.as_str()));
        tentou += usize::from(sim);
        apagar(&dir);
    }
    assert_eq!(tentou, 12);
}

#[tokio::test]
async fn gera_imagem_pela_ferramenta_e_direto() {
    use crate::provedor::imagem::{Gerador, testes as api};
    let (url, pedidos) = servidor(vec![
        vec![chamada("generate_image", json!({"prompt": "Um gato / laranja", "n": 2}))],
        vec![json!({"content": "Pronto."})],
        vec![json!({"content": "Oi."})],
    ]);
    let dir = pasta("gerador");
    let (amb, banco, id) = preparar(&dir, &url);
    banco.mudar_modo(&id, ExecutionMode::Yolo).unwrap();
    let certo = json!({"data": [{"b64_json": api::png()}, {"b64_json": api::png()}]});
    let (base, fio) = api::api(vec![(200, certo), (200, json!({"data": [{"b64_json": api::png()}]})), (500, json!({"error": "sem memória"}))]);
    banco.guardar_gerador(&Gerador { base_url: base, servidor: "do app".into(), ..Default::default() }).unwrap();
    let avisar: Avisar = Arc::new(|_| {});
    banco.acrescentar(&id, &mensagem("user", "crie um gato")).unwrap();
    turno(amb.clone(), id.clone(), avisar.clone(), Arc::default()).await;

    let l = banco.mensagens(&id, 0..10, 10_000).unwrap();
    assert!(l[2].texto.starts_with("2 imagem(ns) gerada(s). Salvo em: ") && l[2].imagens.len() == 2, "{}", l[2].texto);
    let salvas = dir.join("projeto/generated_images");
    assert_eq!(std::fs::read_dir(&salvas).unwrap().count(), 2);
    assert!(std::fs::read_dir(&salvas).unwrap().all(|a| a.unwrap().file_name().to_string_lossy().starts_with("um-gato-laranja-")));
    let p = pedidos.recv().unwrap();
    assert!(p["tools"].to_string().contains("generate_image"));
    // este modelo não vê imagens: recebe só o texto do resultado
    assert!(!pedidos.recv().unwrap()["messages"].to_string().contains("data:image"));

    // direto, sem pasta com escrita: guarda ao lado do banco, e o erro fica na conversa
    banco.mudar_pastas(&id, &[]).unwrap();
    for prompt in ["segredo do pedido", "outro"] {
        banco.acrescentar(&id, &mensagem(gerador::PEDIDO, prompt)).unwrap();
        gerador::direto(amb.clone(), id.clone(), prompt.into(), vec![], avisar.clone(), Arc::default()).await;
    }
    let l = banco.mensagens(&id, 4..10, 10_000).unwrap();
    assert_eq!(l.iter().map(|l| l.papel.as_str()).collect::<Vec<_>>(), ["midia-pedido", "midia", "midia-pedido", "midia"]);
    assert!(l[1].imagens.len() == 1 && l[1].texto.contains("Salva em") && l[3].texto.contains("sem memória"));
    assert_eq!(std::fs::read_dir(dir.join("imagens").join(&id)).unwrap().count(), 1);
    fio.join().unwrap();

    // a geração direta não entra no que o modelo recebe
    banco.acrescentar(&id, &mensagem("user", "oi")).unwrap();
    turno(amb, id.clone(), avisar, Arc::default()).await;
    let p = pedidos.recv().unwrap()["messages"].to_string();
    assert!(p.contains("crie um gato") && !p.contains("segredo do pedido") && !p.contains("midia"));
    apagar(&dir);
}

/// Cria um programa e o roda no mesmo turno, lê uma skill sem pedir permissão e segue o perfil da sessão.
#[tokio::test]
async fn cria_e_roda_programa_le_skill_e_segue_o_perfil() {
    use crate::biblioteca::{Peca, Tipo};
    let dir = pasta("biblioteca");
    let programa = json!({"name": "dobro", "description": "Dobra um número", "script": "writeFile('saida.txt', args[0]);\nreturn args[0] * 2"});
    let (url, pedidos) = servidor(vec![
        vec![chamada("load_skill", json!({"name": "contas"}))],
        vec![chamada("create_program", programa.clone())],
        vec![chamada("run_program", json!({"name": "dobro", "args": ["1"]}))],
        vec![json!({"content": "Criei."})],
        vec![chamada("run_program", json!({"name": "dobro", "args": [21]}))],
        vec![chamada("create_program", programa)],
        vec![json!({"content": "42"})],
    ]);
    let (amb, banco, id) = preparar(&dir, &url);
    banco.guardar_peca(&Peca { tipo: Tipo::Skill, nome: "contas".into(), descricao: "Use para contas".into(), texto: "Confira duas vezes.".into(), ..Default::default() }).unwrap();
    let perfil = banco.guardar_peca(&Peca { tipo: Tipo::Persona, nome: "Contador".into(), texto: "Fale como contador.".into(), ..Default::default() }).unwrap();
    banco.mudar_perfil(&id, Some(&perfil)).unwrap();
    let pediu = Arc::new(Mutex::new(Vec::new()));
    let p = pediu.clone();
    let avisar: Avisar = Arc::new(move |e| {
        if let Evento::Permissao { ferramenta, edicao, resposta, .. } = e {
            p.lock().unwrap().push((ferramenta, edicao.map(|e| e.1).unwrap_or_default()));
            resposta.send(true).unwrap();
        }
    });
    for texto in ["faça um programa", "quanto é o dobro de 21?"] {
        banco.acrescentar(&id, &mensagem("user", texto)).unwrap();
        turno(amb.clone(), id.clone(), avisar.clone(), Arc::default()).await;
    }
    let pediu = pediu.lock().unwrap();
    // o segundo `create_program` já é recusado antes de perguntar
    assert_eq!(pediu.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["create_program", "run_program", "run_program"]);
    assert!(pediu[0].1.contains("+return args[0] * 2"), "{}", pediu[0].1);
    let m = papeis(&banco, &id);
    assert!(m[2].1.contains("Confira duas vezes.") && m[4].1.contains("guardado") && m[6].1 == "2\n" && m[10].1 == "42\n" && m[12].1.contains("ja existe"), "{m:?}");
    assert_eq!(std::fs::read_to_string(dir.join("projeto/saida.txt")).unwrap(), "21");
    let vistos: Vec<Value> = pedidos.try_iter().collect();
    let sistema = |i: usize| vistos[i]["messages"][0]["content"].as_str().unwrap().to_string();
    assert!(sistema(0).starts_with(SYSTEM_PROMPT) && sistema(0).contains("## Perfil ativo\nFale como contador.") && sistema(0).contains("- contas: Use para contas") && !sistema(0).contains("Programas disponiveis"));
    assert!(sistema(4).contains("- dobro: Dobra um número"));
    apagar(&dir);
}

/// O modelo de verdade cria um programa que funciona e o reusa em outra sessão.
#[tokio::test]
#[ignore = "precisa de um servidor de modelo rodando"]
async fn modelo_de_verdade_cria_e_reusa_programa() {
    use crate::biblioteca::Tipo;
    let dir = pasta("real-programa");
    let (url, modelo) = (std::env::var("CERNE_BUI_URL").unwrap(), std::env::var("CERNE_BUI_MODELO").unwrap());
    let (amb, banco, _) = preparar(&dir, &url);
    let c = Conexao { id: "teste-real".into(), tipo: ProviderKind::Custom, nome: "Real".into(), url, contexto: None, visao: false };
    banco.guardar_conexao(&c).unwrap();
    let pasta = [FolderEntry { path: dir.join("projeto").display().to_string(), mode: FolderMode::ReadWrite }];
    let avisar: Avisar = Arc::new(|e| match e {
        Evento::Permissao { ferramenta, resposta, .. } => {
            println!("pediu {ferramenta}");
            resposta.send(true).unwrap();
        }
        Evento::Fim(Some(e)) => println!("erro: {e}"),
        _ => {}
    });
    for pergunta in ["Crie um programa reutilizável que valida um CPF pelos dígitos verificadores e teste com 529.982.247-25.", "O CPF 529.982.247-26 é válido? Use o programa que já existe."] {
        let id = banco.criar_sessao(Some(&c), &modelo, Some(30_000), &pasta).unwrap();
        banco.acrescentar(&id, &mensagem("user", pergunta)).unwrap();
        let t = Instant::now();
        tokio::time::timeout(Duration::from_secs(170), turno(amb.clone(), id.clone(), avisar.clone(), Arc::default())).await.unwrap();
        println!("{:.1?}", t.elapsed());
        for (papel, texto) in papeis(&banco, &id).into_iter().skip(1) {
            println!("[{papel}] {}", texto.chars().take(700).collect::<String>());
        }
    }
    assert!(banco.pecas().unwrap().iter().any(|p| p.tipo == Tipo::Programa));
    apagar(&dir);
}

/// Quanto se espera, numa conversa por voz, até a primeira frase poder ser falada.
#[tokio::test]
#[ignore = "precisa de um servidor de modelo rodando"]
async fn modelo_de_verdade_conversa_por_voz() {
    use crate::voz::texto::Cortador;
    let dir = pasta("real-voz");
    let (url, modelo) = (std::env::var("CERNE_BUI_URL").unwrap(), std::env::var("CERNE_BUI_MODELO").unwrap());
    let (amb, banco, _) = preparar(&dir, &url);
    let c = Conexao { id: "teste-real".into(), tipo: ProviderKind::Custom, nome: "Real".into(), url, contexto: None, visao: false };
    banco.guardar_conexao(&c).unwrap();
    let id = banco.criar_sessao(Some(&c), &modelo, Some(30_000), &[]).unwrap();
    // as conversas de antes levavam uma instrução que proibia o markdown
    let antiga = "\n\n[Conversa por voz: sua resposta vai ser lida em voz alta. Responda em frases corridas, como quem conversa, sem markdown, listas, tabelas nem emojis.]";
    banco.acrescentar(&id, &mensagem("user", format!("O que é inflação?{antiga}"))).unwrap();
    banco.acrescentar(&id, &mensagem("assistant", "Inflação é o aumento geral dos preços ao longo do tempo, e com ela o dinheiro compra menos.")).unwrap();
    for pergunta in ["Oi, tudo bem?", "Qual é a capital do Paraná?", "Eu tinha 23 laranjas, dei 7 para minha irmã e depois comprei o dobro do que sobrou. Com quantas fiquei?", "Me explique o que é o socialismo.", "Quais são as outras correntes econômicas que existem?"] {
        banco.acrescentar(&id, &mensagem("user", format!("{pergunta}{}", crate::tela::PARA_OUVIR))).unwrap();
        let t = Instant::now();
        let visto = Arc::new(Mutex::new((Cortador::default(), Vec::<(Duration, String)>::new(), String::new())));
        let v = visto.clone();
        let avisar: Avisar = Arc::new(move |e| {
            let mut v = v.lock().unwrap();
            let (c, ditas, texto) = &mut *v;
            let novas = match e {
                Evento::Parcial(p) => {
                    *texto = p;
                    c.avancar(texto, false)
                }
                Evento::Gravou => std::mem::take(c).avancar(&std::mem::take(texto), true),
                Evento::Fim(Some(e)) => panic!("{e}"),
                _ => return,
            };
            ditas.extend(novas.into_iter().map(|f| (t.elapsed(), f)));
        });
        tokio::time::timeout(Duration::from_secs(40), turno_falado(amb.clone(), id.clone(), avisar, Arc::default())).await.unwrap();
        let v = visto.lock().unwrap();
        println!("{}\n", papeis(&banco, &id).last().unwrap().1);
        println!("## {pergunta}\n   1ª frase em {:.2?}, tudo em {:.2?}: {}", v.1[0].0, t.elapsed(), v.1.iter().map(|f| f.1.as_str()).collect::<Vec<_>>().join(" | "));
    }
    apagar(&dir);
}

/// Uma conversa copiada (`CERNE_BUI_COPIA`, `CERNE_BUI_SESSAO`) que termina num pedido de pesquisa. Nenhuma ferramenta roda.
#[tokio::test]
#[ignore = "precisa de um servidor de modelo e da cópia de um banco"]
async fn modelo_de_verdade_pesquisa_numa_conversa_copiada() {
    let (copia, id) = (std::env::var("CERNE_BUI_COPIA").unwrap(), std::env::var("CERNE_BUI_SESSAO").unwrap());
    let mut tentou = 0;
    for i in 0..8 {
        let dir = pasta(&format!("copia{i}"));
        let (amb, _, _) = preparar(&dir, "http://127.0.0.1:1/v1");
        for s in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(dir.join(format!("t.db{s}")));
        }
        std::fs::copy(&copia, dir.join("t.db")).unwrap();
        let banco = Banco::abrir(&dir.join("t.db")).unwrap();
        banco.mudar_modo(&id, ExecutionMode::Manual).unwrap();
        let pediu = Arc::new(Mutex::new(false));
        let (p, parar) = (pediu.clone(), Arc::new(Notify::new()));
        let q = parar.clone();
        let avisar: Avisar = Arc::new(move |e| {
            if let Evento::Permissao { ferramenta, resposta, .. } = e {
                *p.lock().unwrap() |= ferramenta == "web_search";
                let _ = resposta.send(false);
                q.notify_one();
            }
        });
        let _ = tokio::time::timeout(Duration::from_secs(20), turno_falado(amb, id.clone(), avisar, parar)).await;
        let sim = *pediu.lock().unwrap();
        println!("{i}: pesquisou={sim} {}", papeis(&banco, &id).last().map_or("", |m| m.1.as_str()).chars().take(160).collect::<String>().replace('\n', " "));
        tentou += usize::from(sim);
        apagar(&dir);
    }
    println!("pesquisou em {tentou} de 8");
}
