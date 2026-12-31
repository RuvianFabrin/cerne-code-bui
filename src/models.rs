//! Tipos do agente, copiados do Cerne Code (`models.rs`), só o que este app usa.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String, // "system" | "user" | "assistant" | "tool"
    #[serde(default)]
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Imagens anexadas pelo usuário, como data URIs
    /// (`data:image/png;base64,...`). Só faz sentido em mensagens `user` — o
    /// provider precisa suportar vision de verdade (ver
    /// `providers::supports_vision`) pra isso funcionar, então a UI só deixa
    /// anexar depois de confirmar isso, não assume que qualquer modelo aceita.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// O que aparece no balão do usuário na UI, quando difere de `content` —
    /// existe pra mensagens com anexo de documento: `content` carrega o texto
    /// extraído inteiro (é o que precisa ir pro modelo), mas mostrar isso cru
    /// na tela faz um scroll enorme pra um anexo grande. Quando presente, a UI
    /// mostra `display_content` (só o texto digitado + nome do anexo);
    /// `content` continua sendo o que de fato é enviado ao provider. Nunca
    /// serializado pro provider (`providers::to_wire_messages` remove antes
    /// de montar a requisição).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_content: Option<String>,
}

/// Uma página do histórico de uma sessão, do mais antigo pro mais recente
/// dentro da página — `sessions::load_messages_page` pagina de trás pra
/// frente (a página mais recente primeiro, "carregar mais" busca as
/// anteriores). Existe pra sessões que ficam MUITO longas (ex.: modo Long
/// Horizon, onde o histórico nunca é podado — ver `agent/long_horizon.rs`)
/// não precisarem carregar/renderizar tudo de uma vez no chat.
/// Configuração do "Ctx fixo" de uma sessão. `tokens` é o orçamento total
/// enviado ao modelo a cada envio (instruções + trecho final do histórico).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FixedContextState {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_fixed_context_tokens")]
    pub tokens: u32,
    /// "Ctx fixo rolante": em vez de só cortar o começo, mantém um resumo
    /// do que saiu da janela, atualizado em segundo plano depois de cada turno.
    #[serde(default)]
    pub rolling: bool,
    /// "Ctx fixo em blocos": o começo do trecho recente só anda quando o histórico
    /// estoura o orçamento, e anda em bloco (sobra uma fração do espaço). Entre dois
    /// cortes o começo do prompt não muda, então o servidor reaproveita o cache.
    /// Não vale junto com `rolling`.
    #[serde(default)]
    pub blocks: bool,
    /// "Limpar o contexto a cada item da fila" (fila simples, fora do Long Horizon): ao começar
    /// um item, o modelo deixa de receber a conversa dos itens anteriores. O chat visível não muda.
    /// O orçamento de `tokens` continua valendo. Não vale junto com `rolling`.
    #[serde(default)]
    pub clear_per_item: bool,
}

pub const DEFAULT_FIXED_CONTEXT_TOKENS: u32 = 10_000;

fn default_fixed_context_tokens() -> u32 {
    DEFAULT_FIXED_CONTEXT_TOKENS
}

impl Default for FixedContextState {
    fn default() -> Self {
        Self { enabled: false, tokens: DEFAULT_FIXED_CONTEXT_TOKENS, rolling: false, blocks: false, clear_per_item: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "default_fn_type")]
    pub kind: String,
    pub function: ToolCallFunction,
}

fn default_fn_type() -> String {
    "function".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ToolCallFunction {
    pub name: String,
    #[serde(default)]
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    #[serde(rename = "type")]
    pub kind: String,
    pub function: ToolFunctionSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolFunctionSpec {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Openrouter,
    LlamaCpp,
    Ollama,
    LmStudio,
    /// Qualquer endpoint compatível com a API de chat completions da OpenAI
    /// que o usuário mesmo configurou (ver `providers::custom`) — em vez de
    /// hardcodar um provider por nome (Claude, Grok, ChatGPT, Qwen, Kimi...),
    /// um único kind genérico cobre qualquer um desses (e qualquer outro que
    /// apareça), já que todos falam esse mesmo formato de wire. Distribuição
    /// open source não pode assumir chave/endpoint de nenhum provider de
    /// terceiro.
    Custom,
    /// CLI de agente externo (Claude Code, Codex, Gemini CLI, Qwen Code)
    /// rodado como subprocesso — ver `agent::external_cli`. Não fala HTTP:
    /// `base_url`/`has_api_key` de `ProviderConfig` ficam vazios/irrelevantes
    /// pra este kind, e `Session.external_cli_backend` diz qual dos quatro.
    Cli,
}

/// Modo de acesso de uma pasta extra: só leitura ou leitura+escrita.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderMode {
    Read,
    ReadWrite,
}

impl Default for FolderMode {
    fn default() -> Self {
        FolderMode::Read
    }
}

/// Uma pasta extra com seu modo de acesso.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderEntry {
    pub path: String,
    #[serde(default)]
    pub mode: FolderMode,
}

impl FolderEntry {
    /// Extrai só os caminhos como `Vec<String>` — compatível com funções que
    /// ainda esperam `&[String]` (leitura).
    pub fn paths(entries: &[FolderEntry]) -> Vec<String> {
        entries.iter().map(|e| e.path.clone()).collect()
    }

    /// Retorna os caminhos que permitem escrita.
    pub fn writable_paths(entries: &[FolderEntry]) -> Vec<String> {
        entries.iter().filter(|e| e.mode == FolderMode::ReadWrite).map(|e| e.path.clone()).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    /// Padrão: toda chamada de ferramenta para e pede aprovação antes de rodar.
    #[default]
    Manual,
    Auto,
    /// Escreve direto no arquivo real (sem sandbox), sem pedir permissao.
    /// Para usuarios que confiam no agente e querem velocidade maxima.
    Yolo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    /// Desliga o raciocínio de forma explícita (o oposto de `None`/Auto, que
    /// deixa o modelo usar o default dele — e Qwen3/GLM pensam por default,
    /// daí a lentidão). O campo enviado no wire depende do provider, porque
    /// cada um desliga de um jeito (ver `providers::chat_stream`).
    Off,
    /// Liga o raciocínio de forma explícita — só faz sentido pra providers
    /// locais (LlamaCpp/LmStudio/Ollama), que não têm graduação low/medium/
    /// high real (llama.cpp trata `reasoning_effort` como binário: liga ou
    /// desliga via `chat_template_kwargs.enable_thinking`). A UI só oferece
    /// essa opção quando o provider é local; pra providers de API (Openrouter/
    /// Custom) usa-se Low/Medium/High, que têm graduação de verdade.
    On,
    Low,
    Medium,
    High,
}

/// Used when a provider doesn't report the model's context window and we
/// have no better guess. Conservative on purpose (better to compact too
/// early than to silently overflow the model's real window).
pub const DEFAULT_CONTEXT_LENGTH: u32 = 8192;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextUsage {
    pub session_id: String,
    pub used_tokens: u32,
    pub context_length: u32,
    /// `true` quando `context_length` (a janela, denominador) é só o chute
    /// conservador, não um valor que o provider/tabela confirmou.
    pub is_estimated_length: bool,
    /// `true` quando `used_tokens` (o numerador) é **estimativa**, não o
    /// `prompt_tokens` real que o provider devolveu. Só acontece antes da
    /// primeira resposta da sessão. A UI usa isso pra marcar o número com `~`
    /// em vez de apresentá-lo como exato.
    #[serde(default)]
    pub is_estimated_usage: bool,
    pub percent: f32,
    #[serde(default)]
    pub total_prompt_tokens: u32,
    #[serde(default)]
    pub total_completion_tokens: u32,
    #[serde(default)]
    pub total_requests: u32,
}

impl ProviderKind {
    /// Esforço de raciocínio default pra uma sessão/chamada utilitária deste
    /// provider. Locais (llama.cpp/ollama/lmstudio) nascem DESLIGADOS porque
    /// "Auto" deixaria o modelo usar o default dele — e Qwen3/GLM pensam por
    /// default, ficando lentos à toa (vale pra sessão e pras chamadas
    /// utilitárias: verificador, sub-agente, compactação). OpenRouter e Custom
    /// ficam em `None` (Auto): em Custom não existe "off" universal e um
    /// backend OpenAI estrito rejeitaria o payload de desligar com 400 — então
    /// não forçamos nada e deixamos o default do modelo (sem regressão).
    pub fn default_reasoning_effort(self) -> Option<ReasoningEffort> {
        match self {
            ProviderKind::LlamaCpp | ProviderKind::Ollama | ProviderKind::LmStudio => {
                Some(ReasoningEffort::Off)
            }
            _ => None,
        }
    }
}
