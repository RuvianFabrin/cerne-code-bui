//! Conversa com os modelos (API de chat da OpenAI): copiado de `providers/mod.rs` do Cerne Code, sem o
//! Tauri. Vale para llama.cpp, Ollama, LM Studio, OpenRouter e qualquer endpoint compatível.

pub mod busca;
pub mod conexoes;
pub mod imagem;
#[allow(dead_code)]
pub mod nvidia;

use anyhow::{Result, anyhow};
use futures_util::StreamExt;
use serde_json::json;

use crate::models::{ChatMessage, ProviderKind, ReasoningEffort, ToolCall, ToolCallFunction, ToolSpec};
use crate::lingua::{t, tf};

/// Para onde mandar o pedido.
#[derive(Clone, Debug)]
pub struct Destino {
    pub kind: ProviderKind,
    pub base_url: String,
}

/// O que chega durante a resposta.
pub enum Pedaco<'a> {
    Texto(&'a str),
    Pensando(&'a str),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Modelo {
    pub id: String,
    pub contexto: Option<u32>,
}

/// Modelos oferecidos pela conexão.
pub async fn listar_modelos(cfg: &Destino, api_key: Option<String>) -> Result<Vec<Modelo>> {
    let base = cfg.base_url.trim_end_matches('/');
    let url = match cfg.kind {
        ProviderKind::Ollama => format!("{}/api/tags", base.trim_end_matches("/v1").trim_end_matches('/')),
        _ => format!("{base}/models"),
    };
    let mut req = reqwest::Client::new().get(&url).timeout(std::time::Duration::from_secs(20));
    req = apply_openrouter_attribution(req, cfg.kind);
    if let Some(key) = api_key {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!(tf!("o servidor respondeu {}", resp.status())));
    }
    Ok(ler_modelos(&resp.json().await?))
}

/// O modelo aceita imagem? Pergunta ao servidor quando ele sabe dizer; nos outros, manda uma imagem mínima,
/// como o teste de visão do Cerne Code. Erro: não deu para saber.
pub async fn ve_imagens(cfg: &Destino, api_key: Option<String>, model: &str) -> Result<bool> {
    let base = cfg.base_url.trim_end_matches('/');
    let raiz = base.trim_end_matches("/v1").trim_end_matches('/');
    let cliente = reqwest::Client::builder().timeout(std::time::Duration::from_secs(60)).build()?;
    let pedido = match cfg.kind {
        ProviderKind::Ollama => cliente.post(format!("{raiz}/api/show")).json(&json!({ "model": model })),
        ProviderKind::Openrouter => apply_openrouter_attribution(cliente.get(format!("{base}/models")), cfg.kind),
        ProviderKind::LmStudio => cliente.get(format!("{raiz}/api/v0/models")),
        _ => {
            if nvidia::is_endpoint(&cfg.base_url)
                && let Some(m) = nvidia::model_metadata(model)
            {
                return Ok(m.supports_vision);
            }
            // gerada aqui: a do Cerne Code tem os dados corrompidos, e o Basalt a recusa mesmo vendo imagens
            let png = crate::anexos::imagem_de_teste();
            cliente.post(format!("{base}/chat/completions")).json(&json!({
                "model": model,
                "messages": [{ "role": "user", "content": [
                    { "type": "text", "text": "Reply YES" },
                    { "type": "image_url", "image_url": { "url": png } }
                ]}],
                // em pedaços, para largar no primeiro; `max_tokens` é recusado pelos modelos novos da OpenAI
                "stream": true
            }))
        }
    };
    let pedido = if let Some(k) = api_key { pedido.bearer_auth(k) } else { pedido };
    let mut resposta = pedido.send().await?;
    let status = resposta.status();
    let consulta = matches!(cfg.kind, ProviderKind::Ollama | ProviderKind::Openrouter | ProviderKind::LmStudio);
    let texto = if status.is_success() && !consulta {
        // o começo da resposta basta: largar a conexão interrompe a geração
        String::from_utf8_lossy(&resposta.chunk().await?.unwrap_or_default()).into_owned()
    } else {
        resposta.text().await?
    };
    let j: serde_json::Value = serde_json::from_str(&texto).unwrap_or_default();
    let do_modelo = || j["data"].as_array().and_then(|l| l.iter().find(|m| m["id"].as_str() == Some(model)));
    let tem = |lista: &serde_json::Value, o_que: &str| lista.as_array().is_some_and(|l| l.iter().any(|v| v.as_str() == Some(o_que)));
    match cfg.kind {
        ProviderKind::Ollama if status.is_success() => return Ok(tem(&j["capabilities"], "vision")),
        ProviderKind::Openrouter if status.is_success() => return Ok(do_modelo().is_some_and(|m| tem(&m["architecture"]["input_modalities"], "image"))),
        ProviderKind::LmStudio if status.is_success() => return Ok(do_modelo().is_some_and(|m| m["type"].as_str() == Some("vlm"))),
        _ => {}
    }
    if status.is_success() && !texto.contains("\"error\"") {
        return Ok(true);
    }
    let baixo = texto.to_lowercase();
    if ["image", "vision", "multimodal", "mmproj"].iter().any(|p| baixo.contains(p)) {
        return Ok(false);
    }
    Err(anyhow!(tf!("o servidor respondeu {status}")))
}

/// `{"models": [...]}` do Ollama, `{"data": [...]}` da OpenAI ou a lista direto na raiz (Together AI).
fn ler_modelos(json: &serde_json::Value) -> Vec<Modelo> {
    let lista = ["data", "models"].iter().find_map(|c| json[c].as_array()).or_else(|| json.as_array());
    lista
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["id"].as_str().or_else(|| m["name"].as_str())?.to_string();
            // OpenRouter, vLLM e llama-server, nessa ordem
            let contexto = [&m["context_length"], &m["top_provider"]["context_length"], &m["max_model_len"], &m["meta"]["n_ctx"]]
                .into_iter()
                .find_map(serde_json::Value::as_u64)
                .map(|n| n as u32)
                .or_else(|| known_context_length(&id));
            Some(Modelo { id, contexto })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct StreamUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
}

pub struct StreamResult {
    pub message: ChatMessage,
    pub usage: StreamUsage,
}

/// Quanto tempo um servidor que não é a NVIDIA pode ficar mudo (sem cabeçalho HTTP nem
/// dado novo no stream) antes de o turno desistir. É folgado de propósito: um modelo local
/// pode levar minutos carregando ou lendo um prompt enorme sem mandar nada. Sem esse teto,
/// um llama-server cujo processo do modelo caiu deixava o turno em "Aguardando resposta"
/// para sempre (visto em 2026-11-10: 34 minutos parado até o usuário perceber).
const IDLE_TIMEOUT_SECS: u64 = 900;

fn idle_timeout_error(model: &str) -> anyhow::Error {
    anyhow!(
        tf!("O servidor do modelo ficou {} minutos sem responder (modelo {model}). Ele pode ter caído: confira se o servidor está no ar e mande de novo.",
        IDLE_TIMEOUT_SECS / 60
    ))
}

/// `Some(motivo)` quando o stream acabou sem o servidor avisar que terminou (`finish_reason`
/// ou `[DONE]`) e o que chegou não dá para usar: nada, ou uma chamada de ferramenta com os
/// argumentos cortados no meio do JSON. É o que sobra quando o servidor cai durante a
/// geração; executar essa chamada pela metade só gera um erro de ferramenta enganoso.
/// Texto puro sem aviso de fim continua aceito: há servidor que simplesmente fecha a conexão.
fn stream_cut_short(finished: bool, content: &str, tool_calls: &[(String, String, String)]) -> Option<&'static str> {
    if finished {
        return None;
    }
    let args_cortados = tool_calls.iter().any(|(_, _, args)| {
        !args.trim().is_empty() && serde_json::from_str::<serde_json::Value>(args).is_err()
    });
    if args_cortados {
        return Some(t!("no meio de uma chamada de ferramenta"));
    }
    if content.is_empty() && tool_calls.is_empty() {
        return Some(t!("sem mandar nada"));
    }
    None
}

async fn response_error_body(resp: reqwest::Response, is_nvidia: bool) -> String {
    if !is_nvidia {
        return resp.text().await.unwrap_or_default();
    }
    match tokio::time::timeout(std::time::Duration::from_secs(30), resp.text()).await {
        Ok(Ok(text)) => text,
        Ok(Err(error)) => tf!("[não foi possível ler o corpo da resposta: {error}]"),
        Err(_) => t!("[a NVIDIA não terminou de enviar o corpo do erro em 30 segundos]").into(),
    }
}

/// Tabela hardcoded de context lengths conhecidos por modelo.
/// A API da Qwen Cloud (e a maioria dos providers OpenAI-compatible)
/// não retorna context_length no /v1/models, então usamos isso como fallback.
const KNOWN_CONTEXT_LENGTHS: &[(&str, u32)] = &[
    ("qwen3.8-max-preview", 1_000_000),
    ("qwen3.7-max", 1_000_000),
    ("qwen3.7-plus", 1_000_000),
    ("qwen3.6-flash", 1_000_000),
    ("qwen3-max", 262_144),
    ("qwen3-plus", 131_072),
    ("qwen3-flash", 131_072),
    ("qwen3-235b-a22b", 131_072),
    ("qwen3-30b-a3b", 131_072),
    ("qwen3-32b", 131_072),
    ("qwen3-14b", 131_072),
    ("qwen3-8b", 131_072),
    ("qwen3-4b", 131_072),
    ("qwen3-1.7b", 32_768),
    ("qwen3-0.6b", 32_768),
    ("qwen-max", 32_768),
    ("qwen-plus", 131_072),
    ("qwen-turbo", 131_072),
    ("qwen-long", 10_000_000),
    ("qwen2.5-max", 32_768),
    ("qwen2.5-plus", 131_072),
    ("qwen2.5-72b-instruct", 131_072),
    ("qwen2.5-32b-instruct", 131_072),
    ("qwen2.5-14b-instruct", 131_072),
    ("qwen2.5-7b-instruct", 131_072),
    ("deepseek-v3", 65_536),
    ("deepseek-r1", 65_536),
    ("deepseek-v4-pro", 131_072),
    ("deepseek-v4-flash", 131_072),
];

pub fn known_context_length(model_id: &str) -> Option<u32> {
    let lower = model_id.to_lowercase();
    KNOWN_CONTEXT_LENGTHS
        .iter()
        .find(|(id, _)| lower.contains(id))
        .map(|(_, len)| *len)
}

/// Converts `ChatMessage`s to the wire format the OpenAI-compatible
/// `/chat/completions` endpoint expects. Plain messages serialize exactly as
/// before; messages carrying `images` get their `content` rewritten into the
/// standard OpenAI multi-part array (`{"type":"text",...}` +
/// `{"type":"image_url",...}` per image) — vision-capable models across all
/// 4 providers understand this shape once the message reaches them (see
/// README "Pesquisa: suporte real a imagem/áudio/vídeo por provider").
fn to_wire_messages(messages: &[ChatMessage]) -> Vec<serde_json::Value> {
    messages
        .iter()
        .map(|m| {
            let mut value = serde_json::to_value(m).unwrap_or_else(|_| json!({}));
            if let Some(obj) = value.as_object_mut() {
                // `display_content` e so pra UI (ver campo em models.rs) — nunca
                // deveria chegar no provider, mesmo quando presente.
                obj.remove("display_content");
                repair_tool_call_arguments(obj);
                if !m.images.is_empty() {
                    obj.remove("images");
                    // só imagem: alguns servidores recusam um bloco de texto vazio
                    let mut blocks = Vec::new();
                    if !m.content.is_empty() {
                        blocks.push(json!({ "type": "text", "text": m.content }));
                    }
                    blocks.extend(m.images.iter().map(attachment_block));
                    obj.insert("content".to_string(), serde_json::Value::Array(blocks));
                }
            }
            value
        })
        .collect()
}

/// Troca por `{}` os argumentos de chamada de ferramenta que não são JSON válido, só no
/// que vai para o provider (o histórico salvo não muda). Uma chamada cortada no meio
/// (servidor caiu durante a geração) ficava gravada no histórico e o llama-server passava
/// a recusar TODO pedido seguinte com "Failed to parse tool call arguments as JSON" (500),
/// travando a sessão para sempre (visto em 2026-11-10).
fn repair_tool_call_arguments(message: &mut serde_json::Map<String, serde_json::Value>) {
    let Some(calls) = message.get_mut("tool_calls").and_then(|c| c.as_array_mut()) else {
        return;
    };
    for call in calls {
        let arguments = &mut call["function"]["arguments"];
        let valido = arguments
            .as_str()
            .map_or(true, |a| serde_json::from_str::<serde_json::Value>(a).is_ok());
        if !valido {
            *arguments = json!("{}");
        }
    }
}

/// Um anexo multimodal vira um bloco do formato OpenAI. Áudio entra como
/// `data:audio/<formato>;base64,...` (ver `lfm3::wav_data_uri`) e vai como
/// `input_audio`; qualquer outra coisa segue como `image_url`. Só modelos de
/// áudio do llama.cpp (LFM3 Audio/Omni) entendem `input_audio`.
fn attachment_block(url: &String) -> serde_json::Value {
    if let Some(rest) = url.strip_prefix("data:audio/") {
        let format = rest.split(';').next().unwrap_or("wav");
        let data = url.split_once("base64,").map(|(_, d)| d).unwrap_or("");
        return json!({
            "type": "input_audio",
            "input_audio": { "data": data, "format": format },
        });
    }
    json!({ "type": "image_url", "image_url": { "url": url } })
}

/// Local Jinja templates (including Bonsai/Qwen) require exactly one system
/// message at the beginning. Keep compaction summaries and internal notices,
/// but join them into that first message without changing the saved history.
fn to_provider_wire_messages(messages: &[ChatMessage], kind: ProviderKind) -> Vec<serde_json::Value> {
    let mut wire = to_wire_messages(messages);
    if kind != ProviderKind::LlamaCpp {
        return wire;
    }
    let mut system = None;
    let mut parts = Vec::new();
    wire.retain(|message| {
        if message["role"] != "system" {
            return true;
        }
        if system.is_none() {
            system = Some(message.clone());
        }
        if let Some(content) = message.get("content") {
            parts.push(content.clone());
        }
        false
    });
    if let Some(mut first) = system {
        first["content"] = if parts.iter().all(|part| part.is_string()) {
            json!(parts.iter().filter_map(|part| part.as_str()).collect::<Vec<_>>().join("\n\n"))
        } else {
            // Preserve structured content instead of dropping any blocks.
            let mut blocks = Vec::new();
            for part in parts {
                match part {
                    serde_json::Value::Array(items) => blocks.extend(items),
                    serde_json::Value::String(text) => blocks.push(json!({"type":"text","text":text})),
                    other => blocks.push(other),
                }
            }
            json!(blocks)
        };
        wire.insert(0, first);
    }
    wire
}

/// Custom endpoints conhecidos que falam o dialeto "OpenAI real" de
/// reasoning (`reasoning_effort` string solta no topo do body, incluindo
/// `"none"` pra desligar) em vez do dialeto "self-hosted" (`chat_template_kwargs
/// .enable_thinking` boolean). Confirmado via docs oficiais: OpenAI
/// (developers.openai.com/api/docs/guides/reasoning) e o endpoint de
/// compatibilidade do Gemini (ai.google.dev/gemini-api/docs/openai) mapeiam
/// `reasoning_effort` pro controle nativo deles (effort real / thinkingBudget
/// ou thinkingLevel conforme a geração do modelo). Endpoints self-hosted
/// arbitrários (vLLM, sglang, llama.cpp de terceiros etc.) não têm essa
/// garantia, por isso ficam no fallback `enable_thinking`.
fn is_reasoning_effort_native(base_url: &str) -> bool {
    base_url.contains("api.openai.com") || base_url.contains("generativelanguage.googleapis.com")
}

/// Escreve no `body` do `/chat/completions` o controle de raciocínio pedido,
/// traduzindo o esforço genérico pro campo que cada provider entende.
///
/// - `None` ("Auto"): não escreve nada — o modelo usa o default dele.
/// - `Some(On)`: liga o reasoning de forma explícita. Só usado por providers
///   locais (a UI não oferece essa opção pra Openrouter/Custom, que têm
///   Low/Medium/High de verdade). llama.cpp/LM Studio: `chat_template_kwargs
///   .enable_thinking=true` (confirmado funcionando nos 3 forks/engines
///   locais testados — TurboQuant, ik_llama.cpp e mainline, já que todos
///   compartilham esse mecanismo do llama.cpp upstream). Ollama: manda
///   `reasoning_effort:"high"` (o /v1 dele só entende essa string, não
///   `chat_template_kwargs`; ver mapeamento do `Off` abaixo).
/// - `Some(Off)`: desliga o reasoning de forma explícita. Cada provider
///   desliga de um jeito (pesquisa de APIs verificada, ver testes abaixo):
///   Ollama /v1 mapeia `reasoning_effort:"none"` → `Think=false`; llama.cpp e
///   LM Studio aceitam `reasoning_effort:"none"` e ainda honram
///   `chat_template_kwargs.enable_thinking=false` no template do Qwen3;
///   OpenRouter usa `reasoning.effort:"none"` (também usado pro Low/Medium/
///   High dele — é sempre o objeto aninhado, nunca `reasoning_effort` solto);
///   em Custom, se o endpoint for um dos "nativos" conhecidos (ver
///   `is_reasoning_effort_native`) mandamos `reasoning_effort:"none"` puro
///   (formato real da OpenAI/Gemini); senão mandamos `enable_thinking:false`
///   + `chat_template_kwargs` (cobre vLLM/sglang/Qwen/DeepSeek/GLM
///   self-hosted). Não mandamos os dois formatos ao mesmo tempo pra Custom —
///   um endpoint estrito pode rejeitar campo desconhecido com 400.
/// - `Some(Low/Medium/High)`: `reasoning_effort` (padrão OpenAI-compat) pra
///   quase todo mundo; OpenRouter é exceção e sempre quer o objeto aninhado
///   `reasoning:{effort:...}`, em qualquer nível (bug corrigido — antes só o
///   `Off` usava o objeto aninhado, Low/Medium/High vazavam pro formato
///   solto errado).
/// App attribution da OpenRouter (https://openrouter.ai/docs/app-attribution).
/// Alguns modelos "agentic-only" (ex: thinkingmachines/inkling:free) exigem
/// um app identificado/categorizado e retornam 403 sem esses headers. Só
/// aplica quando `kind == ProviderKind::Openrouter` - outros providers
/// (Custom/llama.cpp/etc) não devem receber esses headers.
fn apply_openrouter_attribution(
    req: reqwest::RequestBuilder,
    kind: ProviderKind,
) -> reqwest::RequestBuilder {
    if kind == ProviderKind::Openrouter {
        req.header("HTTP-Referer", "https://github.com/RuvianFabrin/cerne-code")
            .header("X-OpenRouter-Title", "Cerne Code")
            .header("X-OpenRouter-Categories", "cli-agent")
    } else {
        req
    }
}

/// Troca esquemas booleanos (`"evidence": true`) dos parâmetros das ferramentas pelo objeto equivalente
/// (`{}` e `{"not": {}}`). São JSON Schema válido, mas o `llama-server` recusa a requisição inteira com
/// HTTP 500 ("schema must be an object") ao montar a gramática das chamadas de ferramenta. É o caso das
/// ferramentas do motor Anything. Trocar não muda o significado do esquema.
fn normalize_tool_schemas(tools: &mut serde_json::Value) {
    let Some(lista) = tools.as_array_mut() else { return };
    for t in lista {
        if let Some(p) = t.pointer_mut("/function/parameters") {
            normalize_schema(p);
        }
    }
}

fn normalize_schema(schema: &mut serde_json::Value) {
    use serde_json::Value;
    let Value::Object(map) = schema else { return };
    for key in ["properties", "$defs", "definitions", "patternProperties"] {
        if let Some(Value::Object(filhos)) = map.get_mut(key) {
            for v in filhos.values_mut() {
                normalize_subschema(v);
            }
        }
    }
    for key in ["items", "not", "additionalItems", "contains", "if", "then", "else", "propertyNames"] {
        if let Some(v) = map.get_mut(key) {
            normalize_subschema(v);
        }
    }
    for key in ["oneOf", "anyOf", "allOf", "prefixItems"] {
        if let Some(Value::Array(lista)) = map.get_mut(key) {
            for v in lista {
                normalize_subschema(v);
            }
        }
    }
    // `additionalProperties: true/false` é aceito como está; só entra quando é um esquema de verdade.
    if let Some(v @ Value::Object(_)) = map.get_mut("additionalProperties") {
        normalize_schema(v);
    }
}

fn normalize_subschema(v: &mut serde_json::Value) {
    use serde_json::Value;
    match v {
        Value::Bool(true) => *v = json!({}),
        Value::Bool(false) => *v = json!({ "not": {} }),
        Value::Object(_) => normalize_schema(v),
        Value::Array(lista) => {
            for item in lista {
                normalize_subschema(item);
            }
        }
        _ => {}
    }
}

fn apply_reasoning(
    body: &mut serde_json::Value,
    kind: ProviderKind,
    base_url: &str,
    effort: Option<ReasoningEffort>,
) {
    match effort {
        None => {}
        Some(ReasoningEffort::On) => match kind {
            ProviderKind::Ollama => {
                body["reasoning_effort"] = json!("high");
            }
            ProviderKind::LlamaCpp | ProviderKind::LmStudio => {
                body["chat_template_kwargs"] = json!({ "enable_thinking": true });
            }
            // On só é oferecido pela UI pra providers locais; se chegar aqui
            // por algum outro caminho, não faz nada (Auto de fato). `Cli`
            // nunca passa por aqui (não é HTTP, ver `external_cli::dispatch`).
            // Custom: servidor local atrás de um endereço próprio (Strata, vLLM, sglang…). "Ligado" manda o
            // mesmo `enable_thinking` que o "Desligado" manda como falso; endpoints de API nativos (OpenAI,
            // Gemini) usam `reasoning_effort`.
            ProviderKind::Custom => {
                if is_reasoning_effort_native(base_url) {
                    body["reasoning_effort"] = json!("medium");
                } else {
                    body["enable_thinking"] = json!(true);
                    body["chat_template_kwargs"] = json!({ "enable_thinking": true });
                }
            }
            ProviderKind::Openrouter | ProviderKind::Cli => {}
        },
        Some(ReasoningEffort::Off) => match kind {
            ProviderKind::Ollama => {
                body["reasoning_effort"] = json!("none");
            }
            ProviderKind::LlamaCpp | ProviderKind::LmStudio => {
                body["reasoning_effort"] = json!("none");
                body["chat_template_kwargs"] = json!({ "enable_thinking": false });
            }
            ProviderKind::Openrouter => {
                body["reasoning"] = json!({ "effort": "none" });
            }
            ProviderKind::Custom => {
                if is_reasoning_effort_native(base_url) {
                    body["reasoning_effort"] = json!("none");
                } else {
                    body["enable_thinking"] = json!(false);
                    body["chat_template_kwargs"] = json!({ "enable_thinking": false });
                }
            }
            // `Cli` nunca chega aqui (não é HTTP).
            ProviderKind::Cli => {}
        },
        Some(effort) => {
            let level = match effort {
                ReasoningEffort::Low => "low",
                ReasoningEffort::Medium => "medium",
                ReasoningEffort::High => "high",
                ReasoningEffort::Off | ReasoningEffort::On => unreachable!(),
            };
            match kind {
                ProviderKind::Openrouter => {
                    body["reasoning"] = json!({ "effort": level });
                }
                _ => {
                    body["reasoning_effort"] = json!(level);
                }
            }
        }
    }
}

/// Result of a full (non-streaming-to-caller) assistant turn: the final
/// assembled message (content + any tool_calls the model requested).
pub async fn chat_stream(
    avisar: &(dyn Fn(Pedaco<'_>) + Send + Sync),
    cfg: &Destino,
    api_key: Option<String>,
    model: &str,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
    reasoning_effort: Option<ReasoningEffort>,
    tool_choice: Option<&str>,
) -> Result<StreamResult> {
    let client = reqwest::Client::new();
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));

    let mut body = json!({
        "model": model,
        "messages": to_provider_wire_messages(messages, cfg.kind),
        "stream": true,
        // Sem isso, servidores compativeis com OpenAI (incl. llama.cpp) nao
        // mandam o chunk final de "usage" no modo streaming - por isso os
        // stats de turno (agent:turn_stats) ficavam sempre em 0 tokens.
        "stream_options": {"include_usage": true},
    });
    if !tools.is_empty() {
        body["tools"] = serde_json::to_value(tools)?;
        normalize_tool_schemas(&mut body["tools"]);
        if let Some(tc) = tool_choice {
            body["tool_choice"] = json!(tc);
        }
    }
    // Controle de raciocínio — ver `apply_reasoning` pra o que cada provider
    // recebe no wire (e por quê).
    let is_nvidia = nvidia::is_endpoint(&cfg.base_url);
    if is_nvidia {
        nvidia::apply_reasoning(&mut body, model, reasoning_effort);
    } else {
        apply_reasoning(&mut body, cfg.kind, &cfg.base_url, reasoning_effort);
    }

    let mut req = client.post(&url).json(&body);
    req = apply_openrouter_attribution(req, cfg.kind);
    if let Some(ref key) = api_key {
        req = req.bearer_auth(key);
    }

    let request_started = std::time::Instant::now();
    let mut resp = if is_nvidia {
        tokio::time::timeout(
            std::time::Duration::from_secs(nvidia::RESPONSE_TIMEOUT_SECS),
            req.send(),
        )
        .await
        .map_err(|_| anyhow!(tf!("NVIDIA não respondeu ao pedido HTTP em 180 segundos (modelo {model}).")))??
    } else {
        tokio::time::timeout(std::time::Duration::from_secs(IDLE_TIMEOUT_SECS), req.send())
            .await
            .map_err(|_| idle_timeout_error(model))??
    };
    if !resp.status().is_success() {
        let status = resp.status();
        let text = response_error_body(resp, is_nvidia).await;
        // Achado ao vivo (2026-08-21): alguns modelos "stealth"/beta na
        // OpenRouter (ex: stealth/ox-alpha) rejeitam reasoning desligado —
        // "Reasoning is mandatory for this endpoint and cannot be disabled."
        // Sem isso a sessao inteira travava toda vez que o usuario tentava
        // usar um desses modelos com Raciocinio "Desligado" (default do
        // Cerne). Detecta esse erro especifico e tenta de novo sem forcar
        // `reasoning:{effort:"none"}` — deixa o provider usar o default dele
        // em vez de nunca conseguir responder.
        let forced_reasoning_off =
            reasoning_effort == Some(ReasoningEffort::Off) && body.get("reasoning").is_some();
        let mandates_reasoning = status == reqwest::StatusCode::BAD_REQUEST
            && text.to_lowercase().contains("reasoning")
            && text.to_lowercase().contains("mandatory");
        let nvidia_rejected_reasoning = is_nvidia
            && (body.get("reasoning_effort").is_some() || body.get("thinking").is_some())
            && nvidia::rejected_reasoning_parameter(status, &text);
        if (forced_reasoning_off && mandates_reasoning) || nvidia_rejected_reasoning {
            if let Some(obj) = body.as_object_mut() {
                obj.remove("reasoning");
                obj.remove("reasoning_effort");
                obj.remove("thinking");
            }
            let mut retry_req = client.post(&url).json(&body);
            retry_req = apply_openrouter_attribution(retry_req, cfg.kind);
            if let Some(key) = api_key {
                retry_req = retry_req.bearer_auth(key);
            }
            resp = if is_nvidia {
                tokio::time::timeout(
                    std::time::Duration::from_secs(nvidia::RESPONSE_TIMEOUT_SECS),
                    retry_req.send(),
                )
                .await
                .map_err(|_| anyhow!(tf!("NVIDIA não respondeu ao repetir o pedido sem reasoning_effort (modelo {model}).")))??
            } else {
                tokio::time::timeout(std::time::Duration::from_secs(IDLE_TIMEOUT_SECS), retry_req.send())
                    .await
                    .map_err(|_| idle_timeout_error(model))??
            };
            if !resp.status().is_success() {
                let status = resp.status();
                let text = response_error_body(resp, is_nvidia).await;
                if is_nvidia {
                    return Err(anyhow!(
                        tf!("NVIDIA respondeu HTTP {status} para {model} após {:.1}s: {text}",
                        request_started.elapsed().as_secs_f64()
                    )));
                }
                return Err(anyhow!("provider request failed ({status}): {text}"));
            }
        } else {
            if is_nvidia {
                return Err(anyhow!(
                    tf!("NVIDIA respondeu HTTP {status} para {model} após {:.1}s: {text}",
                    request_started.elapsed().as_secs_f64()
                )));
            }
            return Err(anyhow!("provider request failed ({status}): {text}"));
        }
    }

    let mut stream = resp.bytes_stream();
    // bytes, não texto: um acento pode vir partido entre dois pedaços da resposta
    let mut buf: Vec<u8> = Vec::new();
    let mut content = String::new();
    // index -> (id, name, arguments) accumulator for streamed tool calls
    let mut tool_calls: Vec<(String, String, String)> = Vec::new();
    let mut usage = StreamUsage::default();
    // O servidor avisou que terminou (`[DONE]` ou `finish_reason`)?
    let mut finished = false;

    loop {
        let next_chunk = if is_nvidia {
            tokio::time::timeout(
                std::time::Duration::from_secs(nvidia::RESPONSE_TIMEOUT_SECS),
                stream.next(),
            )
            .await
            .map_err(|_| anyhow!(tf!("NVIDIA parou de enviar dados por 180 segundos (modelo {model}).")))?
        } else {
            tokio::time::timeout(std::time::Duration::from_secs(IDLE_TIMEOUT_SECS), stream.next())
                .await
                .map_err(|_| idle_timeout_error(model))?
        };
        let Some(chunk) = next_chunk else { break };
        let chunk = chunk?;
        buf.extend_from_slice(&chunk);

        while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let line = String::from_utf8_lossy(&buf[..pos]).into_owned();
            buf.drain(..=pos);
            let line = line.trim();
            if line.is_empty() || !line.starts_with("data:") {
                continue;
            }
            let payload = line["data:".len()..].trim();
            if payload == "[DONE]" {
                finished = true;
                continue;
            }
            let parsed: serde_json::Value = match serde_json::from_str(payload) {
                Ok(v) => v,
                Err(_) => continue,
            };
            if !parsed["choices"][0]["finish_reason"].is_null() {
                finished = true;
            }
            let delta = &parsed["choices"][0]["delta"];

            if let Some(text) = delta["content"].as_str() {
                if !text.is_empty() {
                    content.push_str(text);
                    avisar(Pedaco::Texto(text));
                }
            }

            if let Some(thinking) = delta["reasoning_content"].as_str() {
                if !thinking.is_empty() {
                    avisar(Pedaco::Pensando(thinking));
                }
            }

            if let Some(calls) = delta["tool_calls"].as_array() {
                for call in calls {
                    let idx = call["index"].as_u64().unwrap_or(0) as usize;
                    while tool_calls.len() <= idx {
                        tool_calls.push((String::new(), String::new(), String::new()));
                    }
                    if let Some(id) = call["id"].as_str() {
                        tool_calls[idx].0 = id.to_string();
                    }
                    if let Some(name) = call["function"]["name"].as_str() {
                        tool_calls[idx].1.push_str(name);
                    }
                    if let Some(args) = call["function"]["arguments"].as_str() {
                        tool_calls[idx].2.push_str(args);
                    }
                }
            }

            // Usage vem num chunk separado (choices vazio ou ausente) ou no
            // último chunk antes de [DONE] — providers OpenAI-compatible
            // variam onde colocam, então checamos em todo chunk.
            if let Some(u) = parsed["usage"].as_object() {
                if let Some(pt) = u["prompt_tokens"].as_u64() {
                    usage.prompt_tokens = pt as u32;
                }
                if let Some(ct) = u["completion_tokens"].as_u64() {
                    usage.completion_tokens = ct as u32;
                }
            }
        }
    }

    if let Some(motivo) = stream_cut_short(finished, &content, &tool_calls) {
        return Err(anyhow!(
            tf!("O servidor do modelo encerrou a resposta {motivo} (modelo {model}). Ele pode ter caído: confira se o servidor está no ar e mande de novo."
        )));
    }

    let final_tool_calls: Option<Vec<ToolCall>> = if tool_calls.is_empty() {
        None
    } else {
        Some(
            tool_calls
                .into_iter()
                .enumerate()
                .map(|(i, (id, name, arguments))| ToolCall {
                    id: if id.is_empty() {
                        format!("call_{i}")
                    } else {
                        id
                    },
                    kind: "function".to_string(),
                    function: ToolCallFunction { name, arguments },
                })
                .collect(),
        )
    };

    Ok(StreamResult {
        message: ChatMessage {
            role: "assistant".to_string(),
            content,
            tool_calls: final_tool_calls,
            tool_call_id: None,
            name: None,
            images: Vec::new(),
            display_content: None,
        },
        usage,
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn le_listas_de_modelos_dos_tres_formatos() {
        let openai = ler_modelos(&json!({"data": [{"id": "a", "context_length": 9000}, {"id": "b", "meta": {"n_ctx": 64000}}]}));
        assert_eq!(openai, [Modelo { id: "a".into(), contexto: Some(9000) }, Modelo { id: "b".into(), contexto: Some(64000) }]);
        assert_eq!(ler_modelos(&json!({"models": [{"name": "x"}]})), [Modelo { id: "x".into(), contexto: None }]);
        assert_eq!(ler_modelos(&json!([{"id": "y"}])).len(), 1);
    }

    #[test]
    fn chamada_cortada_vira_erro_e_argumento_quebrado_vai_vazio() {
        let cortada = [("1".to_string(), "grep".to_string(), "{\"pat".to_string())];
        assert!(stream_cut_short(false, "", &cortada).is_some());
        assert!(stream_cut_short(true, "", &cortada).is_none());
        assert!(stream_cut_short(false, "texto", &[]).is_none());
        let mut m = json!({"tool_calls": [{"function": {"name": "grep", "arguments": "{\"pat"}}]});
        repair_tool_call_arguments(m.as_object_mut().unwrap());
        assert_eq!(m["tool_calls"][0]["function"]["arguments"], "{}");
    }
}
