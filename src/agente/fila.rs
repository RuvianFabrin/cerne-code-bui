//! A fila de tarefas do Cerne Code (`agent/plain_queue.rs`), sem as partes dos modos Long Horizon e Anything.
//!
//! Cada item `fazer` do arquivo vira um turno; depois o modelo confirma que está feito, o item passa a
//! `testar`, o que importa vai para a memória da sessão e a fila segue. Um item não confirmado para a fila.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow};
use serde_json::Value;
use tokio::sync::Notify;

use super::memoria_sessao::MEMORY_TOOL;
use super::{Ambiente, Avisar, Evento, conduzir, contexto, laco, mensagem};
use crate::db::Banco;
use crate::lingua::{t, tf};

/// Igual ao do Cerne Code: não alterar.
/// Instruções da fila (só entram quando a fila está ligada na sessão).
const QUEUE_PROMPT: &str = "## Fila de tarefas (sem Long Horizon)\n\
Você está executando uma lista de tarefas, uma por vez. Cada tarefa chega como uma mensagem do usuário. \
Quando perguntarem se a tarefa foi feita, responda somente 'feito' se ela foi realmente executada e verificada; \
caso contrário, diga o que falta.";

/// Versão da fila para sessões com o Ctx fixo ativo: o modelo local pode perder o fio do que
/// já fez, então as instruções cortam as conferências repetidas.
const QUEUE_PROMPT_CTX_FIXO: &str = "## Fila de tarefas (sem Long Horizon)\n\
Você está executando uma lista de tarefas, uma por vez. Cada tarefa chega como uma mensagem do usuário. \
Faça só o que a tarefa pede.\n\
- Se o que a tarefa pede já existe e está correto, não refaça: confira o arquivo uma vez e siga.\n\
- Não use o histórico do git (log, show) para provar que a tarefa foi feita; olhe o arquivo e o resultado da verificação.\n\
- Rode a verificação da tarefa uma vez depois da última alteração; só repita se mudar algo.\n\
- Não grave a memória durante a tarefa: a fila pede isso depois, e só com o que for novo.\n\
- Quando perguntarem se a tarefa foi feita, responda somente 'feito' se ela foi realmente executada e verificada; \
caso contrário, diga o que falta.";

/// Pergunta de confirmação mandada como se fosse o usuário, depois que o
/// modelo termina de trabalhar num item — o texto exato é parte do contrato
/// com os prompts da fila.
const CONFIRM_QUESTION: &str =
    "Esse item foi feito, posso colocar para testar? Responda: 'feito' se foi feito.";

/// Quantas vezes repete a pergunta de confirmação antes de desistir e parar
/// a fila inteira (pedido do usuário: nunca pular um item sozinho — melhor
/// parar e avisar qual travou do que avançar errado).
const CONFIRM_RETRIES: u32 = 3;

/// Mandado depois que um item foi confirmado: pede o registro na memória.
fn memory_save_prompt(item_id: &str, ctx_fixo: bool) -> String {
    if ctx_fixo {
        return format!(
            "A tarefa {item_id} foi concluída e marcada como testar. Se você aprendeu algo NOVO e útil para as próximas \
tarefas (decisão, comando que funcionou, erro a não repetir), registre com `{MEMORY_TOOL}` no modo \"acrescentar\", \
em 1 linha curta. Se um arquivo ou uma assinatura do mapa do projeto mudou, atualize só a seção correspondente com \
o modo \"trocar_secao\". Não registre o que o código ou o git já mostram, nem o que a tarefa fez. \
Se nada for novo, não chame a ferramenta e responda 'nada a salvar'."
        );
    }
    format!(
        "A tarefa {item_id} foi concluída e marcada como testar. Agora registre na memória da sessão, \
com `{MEMORY_TOOL}`, somente o que for relevante para as próximas tarefas desta sessão (decisões, \
caminhos de arquivos, comandos que funcionaram, erros a não repetir). Reescreva o conteúdo COMPLETO, \
mantendo o que já estava na memória. Se nada for relevante, não chame a ferramenta e responda 'nada a salvar'."
    )
}

/// Pergunta de confirmação do item. Com o Ctx fixo ativo ela também proíbe verificar de novo e
/// consultar o git, que era onde o modelo local se perdia em conferências repetidas.
fn confirm_message(item_id: &str, prompt_text: &str, ctx_fixo: bool) -> String {
    let regra = if ctx_fixo {
        "Confirme somente o resultado deste item, com base no que foi realmente executado e verificado. Não refaça o trabalho, não rode a verificação de novo, não consulte o git e não regrave a memória só para confirmar: use o resultado que você já tem desta tarefa."
    } else {
        "Confirme somente o resultado deste item, com base no que foi realmente executado e verificado. Não refaça o trabalho nem regrave a memória só para confirmar."
    };
    format!("Item da fila: {item_id}\nDescrição: {prompt_text}\n\n{CONFIRM_QUESTION}\n{regra}")
}

/// Texto mandado pro modelo como se fosse a mensagem do usuário pra este
/// item — junta `titulo` (se existir) e `descricao`/`descrição` de forma
/// tolerante a qual chave o usuário usou (o cofre usa "descricao" sem
/// acento na maioria dos arquivos vistos nesta sessão, mas aceita os dois).
fn item_prompt_text(item: &Value) -> Result<String> {
    let titulo = item.get("titulo").and_then(|v| v.as_str());
    let descricao = item
        .get("descricao")
        .or_else(|| item.get("descrição"))
        .and_then(|v| v.as_str());
    match (titulo, descricao) {
        (Some(t), Some(d)) => Ok(format!("{t}\n\n{d}")),
        (None, Some(d)) => Ok(d.to_string()),
        (Some(t), None) => Ok(t.to_string()),
        (None, None) => Err(anyhow!(
            tf!("item {} sem \"titulo\" nem \"descricao\" — nada pra mandar pro modelo",
            id(item)
        ))),
    }
}

/// Abaixo disso a fila não começa outro item: o servidor do modelo ou o sistema podem cair sem aviso.
const MIN_AVAILABLE_MEMORY_GB: f64 = 2.0;

/// Quanto a fila espera a memória voltar antes de parar (verificações de 30 s).
const MEMORY_WAIT_CHECKS: u32 = 20;

pub fn prompt(ctx_fixo: bool) -> String {
    format!("\n\n{}", if ctx_fixo { QUEUE_PROMPT_CTX_FIXO } else { QUEUE_PROMPT })
}

/// O arquivo de tarefas: `{"tarefas": [...]}` ou a lista direto na raiz. Tudo que não é o `status` de um
/// item volta para o arquivo como estava.
pub struct Fila {
    caminho: PathBuf,
    raiz: Value,
}

pub struct Item {
    pub id: String,
    pub texto: String,
    pub status: String,
}

impl Fila {
    pub fn ler(caminho: &Path) -> Result<Self> {
        let texto = std::fs::read_to_string(caminho).map_err(|e| anyhow!(tf!("Não foi possível ler {}: {e}", caminho.display())))?;
        let raiz: Value = serde_json::from_str(texto.trim_start_matches('\u{feff}')).map_err(|e| anyhow!(tf!("JSON inválido em {}: {e}", caminho.display())))?;
        if raiz.as_array().or(raiz["tarefas"].as_array()).is_none() {
            return Err(anyhow!(tf!("{} não tem a lista \"tarefas\" (esperado {{\"tarefas\": [...]}} ou uma lista na raiz)", caminho.display())));
        }
        Ok(Self { caminho: caminho.into(), raiz })
    }

    fn tarefas(&self) -> &[Value] {
        self.raiz.as_array().or(self.raiz["tarefas"].as_array()).map_or(&[], Vec::as_slice)
    }

    pub fn itens(&self) -> Vec<Item> {
        self.tarefas()
            .iter()
            .map(|t| Item { id: id(t), texto: item_prompt_text(t).unwrap_or_default(), status: t["status"].as_str().unwrap_or("?").into() })
            .collect()
    }

    fn proxima(&self) -> Option<usize> {
        self.tarefas().iter().position(|t| t["status"] == "fazer")
    }

    /// Passa um item a `testar`. O arquivo é relido antes: o que mudou nele durante o item continua valendo.
    fn concluir(caminho: &Path, tarefa: &Value) -> Result<()> {
        let mut fila = Self::ler(caminho)?;
        let igual = |t: &Value| if tarefa["id"].is_null() { t == tarefa } else { t["id"] == tarefa["id"] };
        let lista = if fila.raiz.is_array() { fila.raiz.as_array_mut() } else { fila.raiz["tarefas"].as_array_mut() };
        // some da lista ou mudou de status no meio do caminho: vale a decisão de quem mexeu
        if let Some(t) = lista.into_iter().flatten().find(|t| t["status"] == "fazer" && igual(t)) {
            t["status"] = "testar".into();
            fila.gravar()?;
        }
        Ok(())
    }

    /// Escreve ao lado e troca: uma queda no meio não deixa o arquivo pela metade.
    fn gravar(&self) -> Result<()> {
        let alvo = self.caminho.canonicalize()?;
        let nome = alvo.file_name().context(t!("caminho da fila sem nome de arquivo"))?.to_string_lossy();
        let novo = alvo.with_file_name(format!(".{nome}.{}.tmp", std::process::id()));
        std::fs::write(&novo, serde_json::to_string_pretty(&self.raiz)? + "\n")?;
        std::fs::set_permissions(&novo, std::fs::metadata(&alvo)?.permissions())?;
        std::fs::rename(&novo, &alvo).with_context(|| tf!("gravando {}", alvo.display()))
    }
}

fn id(tarefa: &Value) -> String {
    match &tarefa["id"] {
        Value::String(s) => s.clone(),
        Value::Null => "?".into(),
        v => v.to_string(),
    }
}

/// A resposta confirma o item? Basta a palavra `feito`, porque modelos pequenos acrescentam pontuação ou
/// texto. Diferente do Cerne Code, um "ainda não foi feito" não conta.
fn confirms_done(reply: &str) -> bool {
    reply.to_lowercase().split(['.', ';', ':', '!', '?', ',', '\n']).any(|frase| {
        let palavras: Vec<&str> = frase.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).collect();
        palavras.iter().enumerate().any(|(i, p)| *p == "feito" && !palavras[i.saturating_sub(4)..i].iter().any(|p| matches!(*p, "não" | "nao" | "nem" | "nada" | "falta" | "sem")))
    })
}

/// Roda a fila da sessão até acabar, travar num item ou ser parada.
pub async fn rodar(amb: Arc<Ambiente>, sessao: String, avisar: Avisar, parar: Arc<Notify>) {
    let parcial = Mutex::new(String::new());
    conduzir(&amb, &sessao, &avisar, &parar, &parcial, percorrer(&amb, &sessao, &avisar, &parcial)).await;
}

async fn percorrer(amb: &Ambiente, sessao: &str, avisar: &Avisar, parcial: &Mutex<String>) -> Result<()> {
    let mut feitas = 0;
    loop {
        let s = Banco::abrir(&amb.banco)?.sessao(sessao)?;
        let caminho = PathBuf::from(s.config.plain_queue_path.as_deref().context(t!("Informe o caminho do arquivo JSON da fila."))?);
        let fila = Fila::ler(&caminho)?;
        let Some(i) = fila.proxima() else {
            avisar(Evento::Aviso(tf!("Fila concluída: {feitas} {} para testar.", if feitas == 1 { t!("item foi") } else { t!("itens foram") })));
            return Ok(());
        };
        let tarefa = fila.tarefas()[i].clone();
        let (item, texto) = (id(&tarefa), item_prompt_text(&tarefa)?);
        let prefixo = tf!("Fila {}/{}, item {item}", i + 1, fila.tarefas().len());
        let fora = avisar.clone();
        let avisar: Avisar = Arc::new(move |e| match e {
            Evento::Estado(estado) => fora(Evento::Estado(format!("{prefixo}: {estado}"))),
            e => fora(e),
        });
        if !memoria_do_pc(&avisar).await {
            avisar(Evento::Aviso(tf!("Fila parada: memória disponível abaixo de {MIN_AVAILABLE_MEMORY_GB} GB por {} minutos. Libere memória ou reinicie o servidor do modelo e retome; o item {item} continua \"fazer\".",
                MEMORY_WAIT_CHECKS / 2
            )));
            return Ok(());
        }
        if s.config.fixed_context.clear_per_item {
            Banco::abrir(&amb.banco)?.esquecer_conversa(sessao)?;
        }
        let ctx_fixo = s.config.fixed_context.enabled;
        volta(amb, sessao, &avisar, parcial, &texto).await?;

        let mut confirmado = false;
        for _ in 0..CONFIRM_RETRIES {
            let resposta = volta(amb, sessao, &avisar, parcial, &confirm_message(&item, &texto, ctx_fixo)).await?;
            confirmado = confirms_done(&resposta);
            if confirmado {
                break;
            }
        }
        if !confirmado {
            avisar(Evento::Aviso(tf!("Fila parada: o item {item} não foi confirmado como concluído depois de {CONFIRM_RETRIES} tentativas e continua \"fazer\".")));
            return Ok(());
        }
        Fila::concluir(&caminho, &tarefa)?;
        feitas += 1;
        avisar(Evento::Estado(t!("salvando a memória da sessão…").into()));
        volta(amb, sessao, &avisar, parcial, &memory_save_prompt(&item, ctx_fixo)).await?;
        // com o Ctx fixo o envio já é limitado: vai direto ao próximo item
        if !ctx_fixo {
            super::compactar_ja(amb, sessao, &avisar).await?;
        }
    }
}

/// Um turno inteiro com `texto` no lugar do usuário. Devolve a resposta final.
async fn volta(amb: &Ambiente, sessao: &str, avisar: &Avisar, parcial: &Mutex<String>, texto: &str) -> Result<String> {
    let banco = Banco::abrir(&amb.banco)?;
    banco.acrescentar(sessao, &mensagem("user", texto))?;
    banco.nomear(sessao, texto)?;
    drop(banco);
    avisar(Evento::Gravou);
    let resposta = laco(amb, sessao, avisar, parcial, true, false).await?;
    // no meio da fila o resumo do ctx deslizante não pode ficar para depois: não há pausa entre os turnos
    if let Err(e) = contexto::rolar(amb, sessao).await {
        avisar(Evento::ResumoFalhou(format!("{e:#}")));
    }
    Ok(resposta)
}

/// Com pouca memória no PC a fila espera antes de começar outro item. `false`: continuou baixa.
async fn memoria_do_pc(avisar: &Avisar) -> bool {
    let baixa = || memoria_disponivel_gb().is_some_and(|g| g < MIN_AVAILABLE_MEMORY_GB);
    for _ in 0..MEMORY_WAIT_CHECKS {
        if !baixa() {
            return true;
        }
        avisar(Evento::Estado(tf!("esperando memória livre ({:.1} GB)…", memoria_disponivel_gb().unwrap_or(0.0))));
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    }
    !baixa()
}

/// `None` onde não dá para medir: aí a fila não espera.
fn memoria_disponivel_gb() -> Option<f64> {
    let texto = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: f64 = texto.lines().find(|l| l.starts_with("MemAvailable:"))?.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1_048_576.0)
}

#[cfg(test)]
mod testes {
    use serde_json::json;

    use super::*;

    #[test]
    fn item_prompt_text_junta_titulo_e_descricao() {
        let item = json!({"id": 1, "titulo": "Fazer X", "descricao": "Detalhes de X", "status": "fazer"});
        let text = item_prompt_text(&item).unwrap();
        assert!(text.contains("Fazer X"));
        assert!(text.contains("Detalhes de X"));
    }

    #[test]
    fn item_prompt_text_so_descricao() {
        let item = json!({"id": 1, "descricao": "Detalhes de X", "status": "fazer"});
        assert_eq!(item_prompt_text(&item).unwrap(), "Detalhes de X");
    }

    #[test]
    fn item_prompt_text_aceita_descricao_com_acento() {
        let item = json!({"id": 1, "descrição": "Com acento", "status": "fazer"});
        assert_eq!(item_prompt_text(&item).unwrap(), "Com acento");
    }

    #[test]
    fn item_prompt_text_erro_sem_titulo_nem_descricao() {
        let item = json!({"id": 1, "status": "fazer"});
        assert!(item_prompt_text(&item).is_err());
    }

    #[test]
    fn confirms_done_reconhece_resposta_exata() {
        assert!(confirms_done("feito"));
    }

    #[test]
    fn confirms_done_reconhece_com_pontuacao_extra() {
        assert!(confirms_done("Feito."));
        assert!(confirms_done("Sim, feito!"));
    }

    #[test]
    fn confirms_done_nao_confunde_substring() {
        // "malfeito"/"desfeito" nao deveriam contar como confirmacao
        assert!(!confirms_done("Ficou malfeito, preciso refazer"));
        assert!(!confirms_done("desfeito"));
    }

    #[test]
    fn confirms_done_falso_quando_explica_pendencia() {
        assert!(!confirms_done("Não consegui terminar, falta configurar a API."));
    }

    #[test]
    fn negar_ou_dizer_o_que_falta_nao_confirma() {
        for r in ["Ainda não foi feito.", "Não está feito: falta o teste", "nada feito", "Falta isso para ficar feito"] {
            assert!(!confirms_done(r), "{r}");
        }
        for r in ["Feito, não há pendências.", "Não encontrei erros. Feito", "**feito**", "Está tudo feito e verificado"] {
            assert!(confirms_done(r), "{r}");
        }
    }

    #[test]
    fn concluir_so_troca_o_status_e_respeita_o_que_mudou_no_arquivo() {
        let arq = std::env::temp_dir().join(format!("cerne-bui-fila-{}.json", std::process::id()));
        std::fs::write(&arq, r#"{"projeto":"X","tarefas":[{"status":"fazer","id":2,"descricao":"ação","nota":[1]},{"id":3,"status":"fazer","descricao":"b"}],"fim":true}"#).unwrap();
        let antiga = Fila::ler(&arq).unwrap();
        // alguém acrescenta um item enquanto o primeiro roda
        let texto = std::fs::read_to_string(&arq).unwrap().replace("}],", "},{\"id\":4,\"status\":\"fazer\",\"descricao\":\"c\"}],");
        std::fs::write(&arq, texto).unwrap();
        Fila::concluir(&arq, &antiga.tarefas()[0]).unwrap();
        let texto = std::fs::read_to_string(&arq).unwrap();
        let v: Value = serde_json::from_str(&texto).unwrap();
        assert_eq!(v, json!({"projeto":"X","tarefas":[{"status":"testar","id":2,"descricao":"ação","nota":[1]},{"id":3,"status":"fazer","descricao":"b"},{"id":4,"status":"fazer","descricao":"c"}],"fim":true}));
        assert!(texto.find("projeto") < texto.find("tarefas") && texto.find("\"status\"") < texto.find("\"id\"")); // a ordem dos campos fica
        assert_eq!(Fila::ler(&arq).unwrap().proxima(), Some(1));
        std::fs::write(&arq, r#"[{"id":"a","status":"fazer","titulo":"t"}]"#).unwrap();
        Fila::concluir(&arq, &json!({"id":"a","status":"fazer","titulo":"t"})).unwrap();
        assert!(std::fs::read_to_string(&arq).unwrap().starts_with('['));
        std::fs::write(&arq, r#"{"itens":[]}"#).unwrap();
        assert!(Fila::ler(&arq).is_err());
        std::fs::remove_file(&arq).unwrap();
    }
}
