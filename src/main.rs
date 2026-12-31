//! Cerne Code com interface BUI e sessões em SQLite.
//!
//! `cerne-code-bui`            abre a janela (importa as sessões se o banco estiver vazio)
//! `cerne-code-bui importar`   copia de novo as sessões do Cerne Code
//!
//! `CERNE_BUI_DB` troca o arquivo do banco; `CERNE_BUI_ORIGEM`, a pasta de sessões.

// no Windows, sem a janela preta do console atrás
#![cfg_attr(all(windows, not(debug_assertions), not(test)), windows_subsystem = "windows")]

mod agente;
mod anexos;
mod aparencia;
mod atualizar;
mod biblioteca;
mod chat;
mod colorir;
// inteiro como no Cerne Code: a compactação, próxima etapa, usa o que falta
#[allow(dead_code)]
mod context;
mod db;
mod encoding;
mod history;
mod importar;
mod janela;
mod lingua;
mod markdown;
mod models;
mod passo;
mod provedor;
mod tela;
mod tema;
mod voz;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::{Result, bail};
use blenderui::prelude::*;

use provedor::conexoes;
use crate::lingua::tf;

/// O nome do arquivo `.desktop`: é por ele que o sistema dá o ícone à janela.
const ID: &str = "cerne-code-bui";

fn main() -> Result<()> {
    atualizar::lembrar_de_onde_abriu();
    // o AppImage deixa variáveis dele para os comandos do agente, e um `ARGV0` muda o nome com que o zsh os chama
    // SAFETY: ainda não há outra thread
    unsafe {
        for v in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
            std::env::remove_var(v);
        }
        std::env::set_var("BUI_APP_ID", ID);
    }
    let caminho = std::env::var_os("CERNE_BUI_DB").map_or_else(db::caminho_padrao, |c| Ok(PathBuf::from(c)))?;
    let origem = std::env::var_os("CERNE_BUI_ORIGEM").map_or_else(importar::origem_padrao, |c| Ok(PathBuf::from(c)))?;
    let mut banco = db::Banco::abrir(&caminho)?;

    lingua::usar(idioma_da_tela(&banco)?);

    let comando = std::env::args().nth(1);
    match comando.as_deref() {
        None => {}
        Some("importar") => {
            println!("{}", copiar(&mut banco, &origem)?);
            println!("banco: {}", caminho.display());
            return Ok(());
        }
        Some(outro) => bail!("comando desconhecido: {outro} (use `importar` ou nenhum)"),
    }

    let aparencia = banco.aparencia().unwrap_or_default();
    aparencia::carregar_fontes();
    // o BUI só lê a escala ao criar a janela
    // SAFETY: ainda não há outra thread
    unsafe { std::env::set_var("CERNE_ZOOM", (aparencia.zoom as f32 / 100.0).to_string()) };
    let zoom = aparencia.zoom as f32 / 100.0;

    let mut aviso = String::new();
    // quem nunca usou o Cerne Code não tem o que importar
    if banco.sessoes()?.is_empty() && origem.exists() {
        aviso = copiar(&mut banco, &origem).unwrap_or_else(|e| tf!("Importação falhou: {e:#}"));
    }
    // o que o modelo já não recebia no Cerne Code; sem isto a sessão só abre com mais contexto
    if let Err(e) = importar::trazer_janelas(&mut banco, &origem) {
        eprintln!("não consegui trazer a janela de contexto do Cerne Code: {e:#}");
    }
    let pasta = caminho.parent().unwrap_or(&caminho).to_path_buf();
    let cerne = conexoes::pasta_do_cerne()?;
    if banco.conexoes()?.is_empty() {
        for c in conexoes::do_cerne(&cerne) {
            banco.guardar_conexao(&c)?;
        }
    }
    if banco.preferencia("gerador_de_imagem")?.is_none() {
        let (g, s) = provedor::imagem::do_cerne(&cerne);
        banco.guardar_gerador(&g)?;
        banco.guardar_servidores_de_imagem(&s)?;
    }
    if let Err(e) = biblioteca::semear(&banco, &cerne) {
        eprintln!("não consegui trazer as skills e personas: {e:#}");
    }
    if banco.preferencia("servidores_mcp")?.is_none() {
        let mut servidores = Vec::new();
        for (mut s, segredos) in agente::mcp::do_cerne(&cerne, &pasta) {
            if let Some(e) = (!segredos.is_empty()).then(|| s.guardar_segredos(&segredos)).and_then(Result::err) {
                eprintln!("não guardei os segredos do MCP {}: {e:#}", s.nome);
                s.segredos.clear();
            }
            servidores.push(s);
        }
        banco.guardar_servidores_mcp(&servidores)?;
    }
    // a memória entre sessões começa com a do Cerne Code; depois cada app tem a sua
    let memoria = pasta.join("MEMORY.md");
    if !memoria.exists() && cerne.join("MEMORY.md").exists() {
        std::fs::copy(cerne.join("MEMORY.md"), &memoria)?;
    }
    let fios = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let ambiente = Arc::new(agente::Ambiente { banco: caminho, pasta, trabalhos: agente::Trabalhos::default(), servidores: Default::default(), mcp: Default::default(), resumos: Default::default() });
    let (handle, amb) = (fios.handle().clone(), ambiente.clone());
    let banco = Rc::new(banco);
    Application::new().run(move |cx| {
        let opcoes = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(0.0), px(0.0)), size: size(px(1100.0 / zoom), px(720.0 / zoom)) })),
            titlebar: Some(TitlebarOptions { title: Some(concat!("Cerne Code BUI ", env!("CARGO_PKG_VERSION")).into()) }),
            ..Default::default()
        };
        cx.open_window(opcoes, move |_, cx| {
            let tela = tela::Tela::nova(banco, amb, handle, aviso, cx);
            tela.update(cx, |t, cx| t.atualizacao_ao_abrir(cx));
            tela
        }).expect("abrir a janela");
    });
    ambiente.trabalhos.encerrar_todos();
    ambiente.servidores.parar_todos();
    ambiente.mcp.encerrar_todos();
    // derruba os turnos em andamento, e com eles os comandos que estiverem rodando
    fios.shutdown_timeout(std::time::Duration::from_secs(2));
    atualizar::reabrir()
}

/// Inglês para quem chega agora. Quem já usava o app antes de haver a escolha continua em português.
fn idioma_da_tela(banco: &db::Banco) -> Result<lingua::Lingua> {
    if let Some(l) = banco.preferencia("idioma")?.and_then(|c| lingua::Lingua::ler(&c)) {
        return Ok(l);
    }
    // a primeira abertura sempre deixa os servidores MCP guardados
    let l = if banco.preferencia("servidores_mcp")?.is_some() { lingua::Lingua::Portugues } else { lingua::Lingua::Ingles };
    banco.guardar_preferencia("idioma", l.chave())?;
    Ok(l)
}

fn copiar(banco: &mut db::Banco, origem: &std::path::Path) -> Result<String> {
    let r = importar::importar(banco, origem)?;
    let mut texto = tf!("Importadas {} sessões, {} mensagens e {} ferramentas.", r.sessoes, r.mensagens, r.tarefas);
    if r.excluidas > 0 {
        texto.push_str(&tf!("\n{} não vieram: foram excluídas neste app.", r.excluidas));
    }
    if r.mantidas > 0 {
        texto.push_str(&tf!("\n{} mantidas como estão: já continuaram neste app.", r.mantidas));
    }
    for f in &r.falhas {
        texto.push_str(&tf!("\nFalhou: {f}"));
    }
    Ok(texto)
}

#[cfg(test)]
mod testes {
    use super::*;
    use lingua::Lingua;

    #[test]
    fn quem_chega_agora_abre_em_ingles() {
        let arq = std::env::temp_dir().join(format!("cerne-bui-lingua-{}.db", std::process::id()));
        let abrir = || db::Banco::abrir(&arq).unwrap();
        // novo: inglês, e assim continua depois de o app guardar o resto
        assert_eq!(idioma_da_tela(&abrir()).unwrap(), Lingua::Ingles);
        abrir().guardar_preferencia("servidores_mcp", "[]").unwrap();
        assert_eq!(idioma_da_tela(&abrir()).unwrap(), Lingua::Ingles);
        // o que a pessoa escolheu volta ao reabrir
        abrir().guardar_preferencia("idioma", "zh").unwrap();
        assert_eq!(idioma_da_tela(&abrir()).unwrap(), Lingua::Chines);
        // de antes de haver a escolha: português
        for fim in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{fim}", arq.display()));
        }
        abrir().guardar_preferencia("servidores_mcp", "[]").unwrap();
        assert_eq!(idioma_da_tela(&abrir()).unwrap(), Lingua::Portugues);
        // a sessão criada num idioma ainda ganha o nome da primeira mensagem em outro
        lingua::usar(Lingua::Ingles);
        let banco = abrir();
        let id = banco.criar_sessao(None, "", None, &[]).unwrap();
        assert_eq!(banco.sessao(&id).unwrap().titulo, "New session");
        lingua::usar(Lingua::Portugues);
        banco.nomear(&id, "Arrume o cupom").unwrap();
        assert_eq!(banco.sessao(&id).unwrap().titulo, "Arrume o cupom");
        assert_eq!(voz::idioma::Idioma::da_tela(), voz::idioma::Idioma::Portugues);
        for fim in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{fim}", arq.display()));
        }
    }
}
