//! As ferramentas do agente: nomes, descrições e comportamento copiados de `agent/tools.rs` do Cerne Code.
//!
//! Diferença: aqui não há sandbox. No modo manual cada chamada já foi aprovada na tela, então a escrita
//! vai direto ao arquivo nos dois modos.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Result, anyhow};
use grep::regex::RegexMatcher;
use grep::searcher::{BinaryDetection, SearcherBuilder, sinks::UTF8};
use serde_json::{Value, json};

use super::segundo_plano::Trabalhos;
use crate::models::{ExecutionMode, FolderEntry, FolderMode, ToolFunctionSpec, ToolSpec};

/// Disponíveis em toda sessão.
pub fn sempre() -> Vec<ToolSpec> {
    vec![
        spec(
            "web_search",
            "Busca na web e retorna titulo/URL/trecho dos resultados mais relevantes, agregando varias fontes independentes em paralelo (sem depender de nenhuma conta ou instalacao) e removendo duplicatas. Aceita uma ou mais queries por chamada - voce decide quantas: uma so basta na maioria dos casos, mas se o pedido tiver varios angulos, ou a primeira busca claramente nao trouxe o que precisa, mande queries adicionais (frases diferentes, sinonimos, termos mais especificos) na MESMA chamada em vez de repetir chamadas uma de cada vez.",
            json!({
                "type": "object",
                "properties": {
                    "queries": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Uma ou mais queries de busca."
                    }
                },
                "required": ["queries"]
            }),
        ),
        spec(
            "web_fetch",
            "Busca uma URL especifica e retorna o texto visivel da pagina (sem HTML/scripts). Use depois de web_search para ler uma fonte inteira.",
            json!({
                "type": "object",
                "properties": { "url": { "type": "string" } },
                "required": ["url"]
            }),
        ),
        spec(
            "ask",
            "Pausa o turno e pergunta algo especifico ao usuario, com opcoes de multipla escolha e/ou texto livre, antes de continuar - use quando precisar de uma decisao que so o usuario pode tomar (escolher entre abordagens, confirmar uma acao arriscada, desambiguar algo) em vez de assumir e seguir. Espera a resposta antes de prosseguir, entao use com moderacao - so quando realmente travar sem essa decisao.",
            json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string" },
                    "options": { "type": "array", "items": { "type": "string" }, "description": "Opcoes de multipla escolha (opcional). Sem isso, o usuario so responde com texto livre." }
                },
                "required": ["question"]
            }),
        ),
        spec(
            "remember",
            "Registra um fato DURÁVEL em MEMORY.md, que vai aparecer no system prompt de TODA sessão futura (não só esta) - use pra preferências do usuário ('sempre responde em portugues'), convenções do projeto que vão continuar valendo, ou decisões já tomadas que valem a pena lembrar sem precisar reexplicar depois. NÃO use pra informação temporária/específica desta conversa - só o que genuinamente vale lembrar pra sempre. Só acrescenta (nunca edita nem apaga o que já tinha) - o usuário pode editar o arquivo direto se quiser corrigir algo.",
            json!({
                "type": "object",
                "properties": {
                    "fact": { "type": "string", "description": "O fato em uma frase curta e autocontida" }
                },
                "required": ["fact"]
            }),
        ),
        spec(
            "todo_list",
            "Cria ou atualiza uma lista de tarefas visivel no chat do usuario. Use pra planejar trabalho complexo (3+ passos), mostrar progresso, e manter o usuario informado. Cada chamada SUBSTITUI a lista inteira — mande todos os itens (nao so os mudados). Status: pending (a fazer), in_progress (fazendo agora, no maximo 1), completed (concluido). Nao use pra tarefas simples de 1 passo.",
            json!({
                "type": "object",
                "properties": {
                    "todos": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "content": { "type": "string", "description": "Descricao da tarefa" },
                                "status": { "type": "string", "enum": ["pending", "in_progress", "completed"] }
                            },
                            "required": ["content", "status"]
                        }
                    }
                },
                "required": ["todos"]
            }),
        ),
    ]
}

/// Para ler os anexos longos numa sessão sem pasta.
pub fn de_anexos() -> Vec<ToolSpec> {
    de_projeto().into_iter().filter(|s| LEEM_ANEXOS.contains(&s.function.name.as_str())).collect()
}

/// As que devolvem um diff, e a que desenha a lista de tarefas na conversa.
pub const ESCREVEM: [&str; 2] = ["write_file", "edit_file"];
pub const LISTA: &str = "todo_list";

pub const LEEM_ANEXOS: [&str; 2] = ["read_file", "grep"];

/// Disponíveis quando a sessão tem pasta.
pub fn de_projeto() -> Vec<ToolSpec> {
    vec![
        spec(
            "read_file",
            // Exemplo neutro de SO (Tarefa 4.2 do port): mostra os dois
            // formatos em vez de ensinar so o Windows.
            "Le o conteudo de um arquivo. Caminho relativo e resolvido dentro do projeto; caminho absoluto funciona para QUALQUER pasta do sistema (ex: /pasta/outro-repo/src/main.rs no Unix, C:\\pasta\\outro-repo\\src\\main.rs no Windows) — use para consultar codigo de outros repositorios ou documentacao externa. Use offset+limit pra ler so um trecho de arquivos grandes (economiza tokens e memoria) — o retorno inclui o total de linhas pra voce saber se precisa continuar lendo.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Caminho ABSOLUTO (preferido) de qualquer pasta do sistema; caminho relativo resolve na raiz do projeto" },
                    "offset": { "type": "integer", "description": "Linha inicial (0-based). Omita pra comecar do inicio." },
                    "limit": { "type": "integer", "description": "Maximo de linhas a retornar. Omita pra ler ate o fim (ou ate o teto de seguranca)." }
                },
                "required": ["path"]
            }),
        ),
        spec(
            "list_dir",
            "Lista arquivos e subpastas de um diretorio. Caminho relativo e resolvido dentro do projeto; caminho absoluto funciona para qualquer pasta do sistema.",
            json!({
                "type": "object",
                "properties": { "path": { "type": "string", "description": "Caminho ABSOLUTO (preferido) de qualquer pasta; vazio = raiz do projeto" } },
                "required": []
            }),
        ),
        spec(
            "grep",
            "Busca um padrao (regex) no conteudo dos arquivos. Caminho relativo busca dentro do projeto; caminho absoluto busca em qualquer pasta do sistema.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string", "description": "Caminho ABSOLUTO (preferido) ou subpasta relativa ao projeto (opcional)" }
                },
                "required": ["pattern"]
            }),
        ),
        spec(
            "glob",
            "Lista arquivos cujo caminho casa um padrao glob (ex: **/*.rs, src/**/*.ts, *.md). Use para achar arquivos por nome ou extensao; para buscar conteudo dentro dos arquivos use grep. Caminho relativo busca dentro do projeto; caminho absoluto busca em qualquer pasta. Respeita .gitignore. Retorna ate 200 arquivos, mais recentes primeiro.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Padrao relativo a pasta de busca: * (qualquer coisa exceto /), ** (qualquer pasta, inclusive nenhuma), ? (um caractere)" },
                    "path": { "type": "string", "description": "Pasta onde buscar (opcional; vazio = raiz do projeto)" }
                },
                "required": ["pattern"]
            }),
        ),
        spec(
            "run_command",
            "Roda um comando de shell no diretorio do projeto. Por padrao e sincrono e retorna stdout/stderr so quando o comando termina - NUNCA use isso pra dev server, watch mode, ou qualquer processo que fica rodando de proposito (o comando trava ate alguem matar o processo, e a chamada nunca retorna). Pra esses casos, passe background=true: retorna na hora com um id, sem esperar terminar; use check_background_output(id) pra ver o progresso depois e stop_background(id) pra encerrar. SEMPRE use background=true pra comandos que podem demorar mais de 5 segundos. Ao usar background=true, verifique o output a cada 10 segundos ou mais (o modelo LLM pode decidir o intervalo). Ao fechar o Cerne Code, todos os processos em background sao automaticamente encerrados.",
            json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string" },
                    "background": { "type": "boolean", "description": "true pra nao esperar o comando terminar (dev server, watch mode, build longo). Default false (sincrono)." }
                },
                "required": ["command"]
            }),
        ),
        spec(
            "check_background_output",
            "Le o output acumulado (stdout+stderr) e o status atual (rodando ou encerrado com que codigo) de um comando iniciado com run_command(background=true), sem para-lo.",
            json!({
                "type": "object",
                "properties": { "id": { "type": "string", "description": "id devolvido por run_command(background=true)" } },
                "required": ["id"]
            }),
        ),
        spec(
            "stop_background",
            "Encerra um comando em segundo plano iniciado com run_command(background=true) (mata o processo). Use quando nao precisar mais dele - por exemplo, depois de confirmar que um dev server subiu certo, ou antes de subir uma versao nova no lugar da antiga.",
            json!({
                "type": "object",
                "properties": { "id": { "type": "string", "description": "id devolvido por run_command(background=true)" } },
                "required": ["id"]
            }),
        ),
        spec(
            "list_background",
            "Lista todo comando em segundo plano conhecido (rodando ou ja encerrado), com id, status e o comando original. Use antes de iniciar um novo dev server pra checar se ja nao tem um rodando de uma sessao anterior.",
            json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
        ),
        spec(
            "write_file",
            "Cria ou sobrescreve um arquivo. Conforme o modo de execucao da sessao, aplica direto no arquivo real ou fica pendente numa sandbox esperando o usuario aceitar na interface - o texto devolvido por CADA chamada informa qual dos dois aconteceu.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Caminho ABSOLUTO (preferido) do arquivo; caminho relativo resolve na raiz do projeto" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"]
            }),
        ),
        spec(
            "edit_file",
            "Edita um arquivo existente substituindo uma ocorrencia exata de old_str por new_str. old_str deve aparecer exatamente uma vez no arquivo. Conforme o modo de execucao da sessao, aplica direto no arquivo real ou fica pendente numa sandbox esperando o usuario aceitar na interface - o texto devolvido por CADA chamada informa qual dos dois aconteceu.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Caminho ABSOLUTO (preferido) do arquivo; caminho relativo resolve na raiz do projeto" },
                    "old_str": { "type": "string" },
                    "new_str": { "type": "string" }
                },
                "required": ["path", "old_str", "new_str"]
            }),
        ),
    ]
}

/// Mata o comando e os filhos dele quando sai de cena: no tempo esgotado ou quando o turno é parado.
struct Grupo(Option<u32>);

impl Drop for Grupo {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            super::shell::kill_pid_tree_blocking(pid);
        }
    }
}

fn texto(t: impl Into<String>) -> String {
    t.into()
}

/// Uma pasta marcada "somente leitura" vale em qualquer modo. A mais específica decide.
fn recusar_somente_leitura(alvo: &Path, pastas: &[FolderEntry]) -> Result<()> {
    let alvo = real(alvo);
    let dona = pastas.iter().map(|p| (real(Path::new(&p.path)), p.mode)).filter(|(p, _)| alvo.starts_with(p)).max_by_key(|(p, _)| p.components().count());
    match dona {
        Some((p, FolderMode::Read)) => Err(anyhow!("a pasta {} esta como somente leitura nesta sessao", p.display())),
        _ => Ok(()),
    }
}

/// O caminho sem links nem `..`, mesmo que o fim dele ainda não exista.
fn real(caminho: &Path) -> PathBuf {
    let mut base = caminho;
    let mut resto = Vec::new();
    loop {
        if let Ok(c) = base.canonicalize() {
            return resto.iter().rev().fold(c, |c, p| c.join(p));
        }
        let (Some(pai), Some(nome)) = (base.parent(), base.file_name()) else { return caminho.to_path_buf() };
        resto.push(nome);
        base = pai;
    }
}

/// O que uma ferramenta vai fazer num arquivo, ainda sem gravar.
pub struct Edicao {
    pub alvo: PathBuf,
    /// `None`: o arquivo ainda não existe.
    pub antes: Option<Vec<u8>>,
    pub depois: Vec<u8>,
    pub diff: String,
    resposta: &'static str,
}

impl Edicao {
    /// Mantém a codificação do arquivo.
    fn nova(alvo: PathBuf, novo: &str, resposta: &'static str) -> Result<Self> {
        let antes = match std::fs::read(&alvo) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(anyhow!("nao foi possivel ler {}: {e}", alvo.display())),
        };
        let (original, codificacao) = antes.as_deref().map_or((String::new(), crate::encoding::FileEncoding::UTF8_NO_BOM), crate::encoding::decode);
        let nome = alvo.to_string_lossy();
        let diff = similar::TextDiff::from_lines(original.as_str(), novo).unified_diff().context_radius(3).header(&nome, &nome).to_string();
        Ok(Self { antes, depois: crate::encoding::encode(novo, codificacao), diff, resposta, alvo })
    }

    /// Devolve o que o modelo recebe.
    pub fn gravar(&self) -> Result<String> {
        if let Some(pasta) = self.alvo.parent() {
            std::fs::create_dir_all(pasta)?;
        }
        std::fs::write(&self.alvo, &self.depois)?;
        super::walk_cache::invalidate(&self.alvo);
        Ok(format!("{} Diff:\n{}", self.resposta, self.diff))
    }
}

/// O arquivo que um programa pode gravar, com as mesmas regras de `write_file`.
pub(super) fn onde_gravar(raiz: &Path, caminho: &str, modo: &ExecutionMode, pastas: &[FolderEntry]) -> Result<PathBuf> {
    let alvo = resolve_path(raiz, caminho, modo, &FolderEntry::writable_paths(pastas))?;
    recusar_somente_leitura(&alvo, pastas)?;
    Ok(alvo)
}

pub(super) fn ler_do_projeto(raiz: &Path, caminho: &str) -> Result<String> {
    read_project_file(&resolve_read_path(raiz, &[], caminho)?, caminho)
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() > max { format!("{}...[truncado]", &s[..s.floor_char_boundary(max)]) } else { s.to_string() }
}

/// Calcula o que `write_file` ou `edit_file` faria. O `Err` de dentro é a resposta ao modelo quando não há
/// o que gravar, como um `old_str` que não foi encontrado.
pub fn preparar_edicao(name: &str, args: &Value, pastas: &[FolderEntry], execution_mode: &ExecutionMode) -> Result<Result<Edicao, String>> {
    let project_root = pastas.first().map(|p| Path::new(&p.path)).ok_or_else(|| anyhow!("esta ferramenta precisa de uma pasta de projeto associada a sessao"))?;
    let writable_extra_roots = &FolderEntry::writable_paths(pastas)[..];
    match name {
        "write_file" => {
            let rel = args["path"]
                .as_str()
                .ok_or_else(|| anyhow!("path obrigatorio"))?;
            let content = args["content"]
                .as_str()
                .ok_or_else(|| anyhow!("content obrigatorio"))?;
            let target = resolve_path(project_root, rel, execution_mode, writable_extra_roots)?;
            recusar_somente_leitura(&target, pastas)?;
            Edicao::nova(target, content, "Arquivo escrito diretamente.").map(Ok)
        }
        "edit_file" => {
            let rel = args["path"]
                .as_str()
                .ok_or_else(|| anyhow!("path obrigatorio"))?;
            let old_str = args["old_str"]
                .as_str()
                .ok_or_else(|| anyhow!("old_str obrigatorio"))?;
            let new_str = args["new_str"]
                .as_str()
                .ok_or_else(|| anyhow!("new_str obrigatorio"))?;
            let target = resolve_path(project_root, rel, execution_mode, writable_extra_roots)?;
            recusar_somente_leitura(&target, pastas)?;
            let original = read_project_file(&target, rel)?;
            let occurrences = original.matches(old_str).count();
            let new_content = match occurrences {
                1 => original.replacen(old_str, new_str, 1),
                0 => match find_edit_window(&original, old_str) {
                    FuzzyEditOutcome::Unique(start) => {
                        replace_line_window(&original, old_str, new_str, start)
                    }
                    FuzzyEditOutcome::Ambiguous(reason, n) => {
                        return Ok(Err(format!(
                            "old_str bate em {n} trechos diferentes de {rel} (ignorando {reason}). Ajuste o trecho para ser unico."
                        )));
                    }
                    FuzzyEditOutcome::NotFound(best_score) => {
                        let hint = match best_score {
                            Some(score) if score > 0.0 => format!(
                                " O trecho mais parecido encontrado tem {:.0}% de similaridade — confira se o old_str esta certo.",
                                score * 100.0
                            ),
                            _ => String::new(),
                        };
                        return Ok(Err(format!(
                            "old_str nao encontrado em {rel}, mesmo com fallback fuzzy (espaco/indentacao, aspas tipograficas/travessao, similaridade de texto).{hint}"
                        )));
                    }
                },
                n => {
                    return Ok(Err(format!(
                        "old_str encontrado {n} vezes em {rel} (precisa ser exatamente 1). Ajuste o trecho para ser unico."
                    )));
                }
            };
            Edicao::nova(target, &new_content, "Arquivo editado diretamente.").map(Ok)
        }
        other => Err(anyhow!("ferramenta desconhecida: {other}")),
    }
}

/// Executa uma ferramenta de projeto. A primeira pasta é a raiz dos caminhos relativos e dos comandos.
pub async fn executar(
    name: &str,
    args: &Value,
    pastas: &[FolderEntry],
    background_jobs: &Trabalhos,
    session_id: &str,
) -> Result<String> {
    let project_root = pastas.first().map(|p| Path::new(&p.path)).ok_or_else(|| anyhow!("esta ferramenta precisa de uma pasta de projeto associada a sessao"))?;
    let extra_read_paths = &FolderEntry::paths(pastas)[..];
    match name {
        "read_file" => {
            let rel = args["path"]
                .as_str()
                .ok_or_else(|| anyhow!("path obrigatorio"))?;
            let path = resolve_read_path(project_root, extra_read_paths, rel)?;
            let extensao = path.extension().and_then(|e| e.to_str()).map(str::to_lowercase);
            let content = if matches!(extensao.as_deref(), Some("docx" | "odt" | "doc" | "pdf" | "ods" | "xlsx" | "xlsm" | "xlsb" | "xls" | "pptx" | "odp" | "rtf" | "epub")) {
                let arq = path.clone();
                tokio::task::spawn_blocking(move || crate::anexos::ler(&arq)).await?.map_err(|e| anyhow!("nao foi possivel ler {rel}: {e:#}"))?.texto
            } else {
                read_project_file(&path, rel)?
            };
            let offset = args["offset"].as_u64().map(|n| n as usize);
            let limit = args["limit"].as_u64().map(|n| n as usize);
            let all_lines: Vec<&str> = content.lines().collect();
            let total_lines = all_lines.len();
            let start = offset.unwrap_or(0).min(total_lines);
            let default_limit = 2000;
            let end = (start + limit.unwrap_or(default_limit)).min(total_lines);
            let slice = all_lines[start..end].join("\n");
            let header = if offset.is_some() || limit.is_some() {
                format!("[linhas {}-{} de {total_lines}]\n", start + 1, end)
            } else if total_lines > default_limit {
                format!("[mostrando linhas 1-{end} de {total_lines} — use offset+limit pra ler o resto]\n")
            } else {
                String::new()
            };
            Ok(texto(format!("{header}{slice}")))
        }
        "list_dir" => {
            let rel = args["path"].as_str().unwrap_or("");
            let path = resolve_read_path(project_root, extra_read_paths, rel)?;
            let mut entries = Vec::new();
            for entry in std::fs::read_dir(&path)? {
                let entry = entry?;
                let ty = if entry.file_type()?.is_dir() {
                    "dir"
                } else {
                    "file"
                };
                entries.push(format!("{ty}\t{}", entry.file_name().to_string_lossy()));
            }
            entries.sort();
            let listing = if entries.is_empty() {
                "Pasta vazia (0 itens).".to_string()
            } else {
                format!("{} itens:\n{}", entries.len(), entries.join("\n"))
            };
            Ok(texto(format!("Pasta consultada: {}\n{listing}", path.display())))
        }
        "grep" => {
            let pattern = args["pattern"]
                .as_str()
                .ok_or_else(|| anyhow!("pattern obrigatorio"))?;
            let rel = args["path"].as_str().unwrap_or("");
            let search_root = resolve_read_path(project_root, extra_read_paths, rel)?;
            let matches = grep_search(pattern, &search_root, project_root)?;
            if matches.is_empty() {
                Ok(texto("nenhuma ocorrencia encontrada"))
            } else {
                Ok(texto(matches.join("\n")))
            }
        }
        "glob" => {
            let pattern = args["pattern"]
                .as_str()
                .ok_or_else(|| anyhow!("pattern obrigatorio"))?;
            let rel = args["path"].as_str().unwrap_or("");
            let search_root = resolve_read_path(project_root, extra_read_paths, rel)?;
            let found = glob_search(pattern, &search_root, project_root)?;
            if found.is_empty() {
                Ok(texto("nenhum arquivo encontrado"))
            } else {
                Ok(texto(format!(
                    "{} arquivo(s), mais recentes primeiro:\n{}",
                    found.len(),
                    found.join("\n")
                )))
            }
        }
        "run_command" => {
            let command = args["command"]
                .as_str()
                .ok_or_else(|| anyhow!("command obrigatorio"))?;
            if args["background"].as_bool().unwrap_or(false) {
                let id = background_jobs.start(project_root, command, session_id)?;
                return Ok(texto(format!(
                    "Comando iniciado em segundo plano com id {id} (nao esperou terminar). Use \
                     check_background_output({{\"id\": \"{id}\"}}) pra ver o progresso, e \
                     stop_background({{\"id\": \"{id}\"}}) quando nao precisar mais dele."
                )));
            }
            const RUN_COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
            let mut cmd = super::shell::build_shell_command(command);
            // Unix: grupo de processo proprio — no timeout, `kill_on_drop`
            // so mata o shell; sem o grupo, os filhos dele ficariam orfaos
            // (mesma classe do bug do background.rs::stop). Com o grupo,
            // kill_pid_tree_blocking alcanca todos.
            super::shell::apply_process_group(&mut cmd);
            cmd.current_dir(project_root)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            let child = cmd.spawn()?;
            let mut grupo = Grupo(child.id());
            let result =
                match tokio::time::timeout(RUN_COMMAND_TIMEOUT, child.wait_with_output()).await {
                    Ok(output) => {
                        grupo.0 = None; // terminou sozinho: o que ele deixou rodando de proposito fica
                        let output = output?;
                        // `decode_output` em vez de `from_utf8_lossy` direto:
                        // o prologue do shell (ver `shell.rs`) já faz a saída
                        // vir em UTF-8, mas se algo escapar o decodificador
                        // tenta o estrito primeiro. `strip_ansi` tira os
                        // códigos de cor que vite/cargo/npm emitem — eles
                        // apareciam crus no bloco "OUT" do chat.
                        let stdout =
                            super::shell::strip_ansi(&super::shell::decode_output(&output.stdout));
                        let stderr =
                            super::shell::strip_ansi(&super::shell::decode_output(&output.stderr));
                        format!(
                            "exit_code: {}\nstdout:\n{}\nstderr:\n{}",
                            output.status.code().unwrap_or(-1),
                            truncate(&stdout, 8000),
                            truncate(&stderr, 4000)
                        )
                    }
                    // `grupo` mata a árvore ao sair daqui
                    Err(_) => {
                        format!(
                            "comando expirou apos {}s e foi encerrado (nao terminou sozinho). Se for um \
                             servidor ou processo de longa duracao que deveria continuar rodando, use \
                             {{\"background\": true}} em vez de esperar ele terminar.",
                            RUN_COMMAND_TIMEOUT.as_secs()
                        )
                    }
                };
            // Comando arbitrario pode ter criado/apagado arquivos reais;
            // descarta o cache de travessia pra proxima busca ver o estado atual.
            super::walk_cache::invalidate(project_root);
            drop(grupo);
            Ok(texto(result))
        }
        "check_background_output" => {
            let id = args["id"]
                .as_str()
                .ok_or_else(|| anyhow!("id obrigatorio"))?;
            let output = background_jobs.read_output(id)?;
            // So invalida se o processo ja encerrou - enquanto ainda esta
            // rodando, o TTL de 1s do walk_cache ja da conta sozinho, e
            // invalidar a cada poll seria trabalho a toa pro modelo checar
            // progresso repetidamente.
            if output.contains("status: encerrado") {
                super::walk_cache::invalidate(project_root);
            }
            Ok(texto(output))
        }
        "stop_background" => {
            let id = args["id"]
                .as_str()
                .ok_or_else(|| anyhow!("id obrigatorio"))?;
            let result = background_jobs.stop(id).await?;
            super::walk_cache::invalidate(project_root);
            Ok(texto(result))
        }
        "list_background" => Ok(texto(background_jobs.list())),
        other => Err(anyhow!("ferramenta desconhecida: {other}")),
    }
}

pub(super) fn spec(name: &str, description: &str, parameters: Value) -> ToolSpec {
    ToolSpec {
        kind: "function".to_string(),
        function: ToolFunctionSpec {
            name: name.to_string(),
            description: description.to_string(),
            parameters,
        },
    }
}

/// Resolve um caminho (relativo ou absoluto) pras ferramentas de ESCRITA
/// (`write_file`/`edit_file`/`ast_edit`/`create_excel`/`create_word`/
/// `create_pdf`). Caminho relativo sempre resolve dentro do `project_root`.
/// Caminho absoluto fora do projeto so e aceito em modo Auto ou YOLO — em
/// Manual, cada tool call ja pausa pedindo aprovacao explicita, mas ainda
/// assim mantemos a mesma restricao de sempre por consistencia, ja que
/// ninguem pediu pra mudar esse modo.
///
/// Diferente do Cerne Code, onde ter uma pasta extra gravavel liberava qualquer caminho no Manual.
fn resolve_path(
    project_root: &Path,
    rel: &str,
    execution_mode: &crate::models::ExecutionMode,
    writable_extra_roots: &[String],
) -> Result<PathBuf> {
    let allow_external = *execution_mode != crate::models::ExecutionMode::Manual;
    // Pastas extras com modo ReadWrite também são permitidas para escrita,
    // mesmo em modo Manual (o usuário já autorizou explicitamente ao adicionar).
    if !writable_extra_roots.is_empty() {
        if let Ok(result) = resolve_within(project_root, writable_extra_roots, rel, allow_external) {
            return Ok(result);
        }
    }
    resolve_within(project_root, &[], rel, allow_external)
}

/// Como `resolve_path`, mas para LEITURA aceita QUALQUER caminho absoluto no
/// sistema (o usuario pode pedir pra ler `F:\outro-repo\src\main.rs` sem
/// configurar pasta extra). Caminho relativo continua resolvendo dentro do
/// projeto. Restricao de escrita continua em `resolve_path` (so project_root).
fn resolve_read_path(project_root: &Path, _extra_roots: &[String], rel: &str) -> Result<PathBuf> {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return Ok(project_root.to_path_buf());
    }
    let candidate = PathBuf::from(trimmed);
    if candidate.is_absolute() {
        return Ok(candidate);
    }
    Ok(project_root.join(trimmed.trim_start_matches(['/', '\\'])))
}

fn resolve_within(
    project_root: &Path,
    extra_roots: &[String],
    rel: &str,
    allow_external: bool,
) -> Result<PathBuf> {
    let trimmed = rel.trim();
    // Caminho absoluto deve ser preservado COMO ESTA. Nao remover os
    // separadores iniciais: em POSIX, tirar a `/` inicial transforma um
    // caminho absoluto em RELATIVO e o `project_root.join()` o colocaria
    // DENTRO do projeto — o write sairia dentro da raiz quando deveria ir
    // pra pasta externa (bug que so aparecia fora do Windows, onde absolutos
    // tem drive e o join() os substitui de qualquer forma).
    let candidate = if Path::new(trimmed).is_absolute() {
        PathBuf::from(trimmed)
    } else {
        project_root.join(trimmed)
    };
    if allow_external && Path::new(trimmed).is_absolute() {
        return Ok(candidate);
    }
    let root = project_root
        .canonicalize()
        .map_err(|e| anyhow!("raiz do projeto invalida: {e}"))?;
    let mut allowed_roots = vec![root];
    for extra in extra_roots {
        if let Ok(canon) = Path::new(extra).canonicalize() {
            allowed_roots.push(canon);
        }
    }
    // Path may not exist yet (e.g. new file) — canonicalize the deepest existing ancestor.
    let mut check = candidate.clone();
    while !check.exists() {
        match check.parent() {
            Some(p) => check = p.to_path_buf(),
            None => break,
        }
    }
    let canon_check = check.canonicalize().unwrap_or(check);
    if !allowed_roots
        .iter()
        .any(|allowed| canon_check.starts_with(allowed))
    {
        let extra_note = if extra_roots.is_empty() {
            String::new()
        } else {
            format!(
                " nem das pastas extras de leitura configuradas ({})",
                extra_roots.join(", ")
            )
        };
        return Err(anyhow!(
            "caminho fora da raiz do projeto{extra_note}: {rel}"
        ));
    }
    Ok(candidate)
}

/// Le um arquivo do projeto detectando a codificacao real dos bytes (ver
/// `crate::encoding`) em vez de assumir UTF-8 e falhar em arquivo legado
/// (Windows-1252/ISO) ou UTF-16 — cobre `read_file`/`edit_file`/`ast_edit`.
fn read_project_file(path: &Path, rel: &str) -> Result<String> {
    let bytes = std::fs::read(path).map_err(|e| anyhow!("nao foi possivel ler {rel}: {e}"))?;
    Ok(crate::encoding::decode(&bytes).0)
}

/// Converte um padrao glob (`**`, `*`, `?`) numa regex ancorada. O caminho
/// casado usa `/` como separador, entao o padrao tambem usa `/`.
fn glob_to_regex(glob: &str) -> Result<regex::Regex> {
    let chars: Vec<char> = glob.replace('\\', "/").chars().collect();
    let mut re = String::from("^");
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' if chars.get(i + 1) == Some(&'*') => {
                // `**/` casa zero ou mais pastas; `**` sozinho casa qualquer coisa.
                if chars.get(i + 2) == Some(&'/') {
                    re.push_str("(?:.*/)?");
                    i += 3;
                } else {
                    re.push_str(".*");
                    i += 2;
                }
                continue;
            }
            '*' => re.push_str("[^/]*"),
            '?' => re.push_str("[^/]"),
            c => re.push_str(&regex::escape(&c.to_string())),
        }
        i += 1;
    }
    re.push('$');
    regex::Regex::new(&re).map_err(|e| anyhow!("padrao glob invalido: {e}"))
}

/// Arquivos sob `search_root` cujo caminho relativo casa `pattern`, mais
/// recentes primeiro, limitado a 200. Caminhos saem relativos ao projeto
/// quando possivel (mesmo formato do grep).
fn glob_search(pattern: &str, search_root: &Path, project_root: &Path) -> Result<Vec<String>> {
    let re = glob_to_regex(pattern)?;
    let mut found: Vec<(std::time::SystemTime, String)> = Vec::new();
    for path in super::walk_cache::files_under(search_root) {
        let rel = path
            .strip_prefix(search_root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if !re.is_match(&rel) {
            continue;
        }
        let mtime = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        let shown = path
            .strip_prefix(project_root)
            .unwrap_or(&path)
            .display()
            .to_string();
        found.push((mtime, shown));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(found.into_iter().take(200).map(|(_, p)| p).collect())
}

/// Grep real sobre as crates do ripgrep (grep-regex/grep-searcher), nao regex
/// linha-a-linha manual: suporta a sintaxe completa da crate `regex`
/// (lookaround-free mas com classes Unicode, `\b`, etc.) e detecta/pula
/// arquivos binarios automaticamente via a mesma heuristica do ripgrep.
///
/// Le e decodifica cada arquivo via `crate::encoding` (em vez de deixar o
/// `search_path` ler os bytes crus do disco direto) antes de buscar — sem
/// isso, um arquivo em Windows-1252/ISO/UTF-16 nunca batia com um padrao
/// acentuado (o modelo manda o padrao em UTF-8, e o byte 0xE9 cru de um "e"
/// acentuado em Windows-1252 nunca é igual aos 2 bytes UTF-8 de "é").
/// Decodificar primeiro e buscar no texto ja em UTF-8 (`search_slice`, nao
/// `search_path`) resolve isso pelo mesmo motivo que resolveu no
/// `edit_file`/`read_file`.
fn grep_search(pattern: &str, search_root: &Path, project_root: &Path) -> Result<Vec<String>> {
    let matcher = RegexMatcher::new(pattern).map_err(|e| anyhow!("regex invalida: {e}"))?;
    let mut searcher = SearcherBuilder::new()
        .binary_detection(BinaryDetection::quit(b'\x00'))
        .line_number(true)
        .build();
    let mut matches = Vec::new();
    'walk: for path in super::walk_cache::files_under(search_root) {
        let rel_path = path
            .strip_prefix(project_root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let (content, _) = crate::encoding::decode(&bytes);
        let result = searcher.search_slice(
            &matcher,
            content.as_bytes(),
            UTF8(|line_number, line| {
                matches.push(format!("{rel_path}:{line_number}: {}", line.trim()));
                Ok(matches.len() < 200)
            }),
        );
        if result.is_err() {
            // Binario (NUL detectado pelo binary_detection): ja tratado, so pula.
            continue;
        }
        if matches.len() >= 200 {
            break 'walk;
        }
    }
    Ok(matches)
}

/// Cascata de fallback do `edit_file` quando `old_str` nao bate byte-a-byte,
/// do mais estrito pro mais especulativo — inspirada na cascata de 8 passos
/// do modo `replace` do oh-my-pi (`packages/coding-agent/src/edit/modes/
/// replace.ts::seekSequence`, lido em `C:\Users\ru\oh-my-pi-src`), mas com 3
/// niveis em vez de 8 (trim/comentario/unicode/prefixo/substring/fuzzy por
/// similaridade/character-level): (1) espaco/indentacao nas pontas de cada
/// linha, (2) tambem normaliza aspas tipograficas/travessao/reticencias
/// unicode, (3) similaridade de texto (Levenshtein) como ultimo recurso. Cada
/// nivel so roda se o anterior nao achou nada (0 janelas); se um nivel achar
/// mais de uma janela, para ali e reporta ambiguidade em vez de tentar o
/// proximo nivel (mais ambiguidade, nao menos, ao afrouxar o criterio). O diff vai
/// na resposta da ferramenta.
enum FuzzyEditOutcome {
    /// Uma unica janela bateu — indice de linha (0-based) onde ela comeca.
    Unique(usize),
    /// Mais de uma janela bateu neste nivel — motivo (pra mensagem de erro) e quantas.
    Ambiguous(&'static str, usize),
    /// Nenhuma janela bateu em nivel nenhum — similaridade da mais proxima, se houver.
    NotFound(Option<f64>),
}

fn find_edit_window(original: &str, old_str: &str) -> FuzzyEditOutcome {
    match find_trimmed_line_windows(original, old_str).as_slice() {
        [] => {}
        &[start] => return FuzzyEditOutcome::Unique(start),
        matches => {
            return FuzzyEditOutcome::Ambiguous(
                "espacos/indentacao no inicio e fim de cada linha",
                matches.len(),
            )
        }
    }
    match find_unicode_normalized_windows(original, old_str).as_slice() {
        [] => {}
        &[start] => return FuzzyEditOutcome::Unique(start),
        matches => {
            return FuzzyEditOutcome::Ambiguous(
                "aspas tipograficas/travessao/reticencias diferentes",
                matches.len(),
            )
        }
    }
    let scores = fuzzy_window_scores(original, old_str);
    match scores.above_threshold {
        0 => FuzzyEditOutcome::NotFound(scores.best_score),
        1 => FuzzyEditOutcome::Unique(
            scores
                .best_index
                .expect("above_threshold=1 implica best_index preenchido"),
        ),
        n => FuzzyEditOutcome::Ambiguous("similaridade de texto (fuzzy)", n),
    }
}

/// Nivel 1: janelas de linhas cujo conteudo, ignorando espaco em branco nas
/// pontas de cada linha, e identico ao padrao — cobre o caso comum de
/// indentacao/trailing-whitespace diferente do que o modelo "lembra" do
/// arquivo. Retorna os indices de linha (0-based) onde cada janela comeca.
fn find_trimmed_line_windows(content: &str, pattern: &str) -> Vec<usize> {
    find_windows_by(content, pattern, |l| l.trim().to_string())
}

/// Nivel 2: como o nivel 1, mas tambem normaliza pontuacao tipografica
/// unicode (aspas curvas, travessao/meia-risca, reticencias) pro equivalente
/// ASCII — cobre o caso de um modelo "embelezar" texto ao citar de volta um
/// trecho lido antes (comum quando o texto passou por renderizacao
/// markdown).
fn find_unicode_normalized_windows(content: &str, pattern: &str) -> Vec<usize> {
    find_windows_by(content, pattern, |l| normalize_unicode(l.trim()))
}

fn find_windows_by(content: &str, pattern: &str, normalize: impl Fn(&str) -> String) -> Vec<usize> {
    let content_lines: Vec<&str> = content.lines().collect();
    let pattern_lines: Vec<&str> = pattern.lines().collect();
    if pattern_lines.is_empty() || pattern_lines.len() > content_lines.len() {
        return Vec::new();
    }
    let pattern_norm: Vec<String> = pattern_lines.iter().map(|l| normalize(l)).collect();
    (0..=content_lines.len() - pattern_lines.len())
        .filter(|&start| {
            (0..pattern_lines.len()).all(|i| normalize(content_lines[start + i]) == pattern_norm[i])
        })
        .collect()
}

/// Substitui pontuacao tipografica unicode comum pelo equivalente ASCII:
/// aspas curvas simples/duplas, travessao/meia-risca, espaco sem quebra,
/// reticencias.
fn normalize_unicode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{2018}' | '\u{2019}' | '\u{201B}' => out.push('\''),
            '\u{201C}' | '\u{201D}' | '\u{201F}' => out.push('"'),
            '\u{2013}' | '\u{2014}' | '\u{2015}' => out.push('-'),
            '\u{00A0}' => out.push(' '),
            '\u{2026}' => out.push_str("..."),
            other => out.push(other),
        }
    }
    out
}

/// Similaridade minima (0-1) pra uma janela ser aceita no nivel 3 (fuzzy).
const FUZZY_MATCH_THRESHOLD: f64 = 0.95;

struct FuzzyWindowScores {
    best_index: Option<usize>,
    best_score: Option<f64>,
    above_threshold: usize,
}

/// Nivel 3 (ultimo recurso): pontua toda janela de linhas por similaridade
/// media (Levenshtein por linha, jah normalizada como o nivel 2) contra o
/// padrao, e conta quantas passam de [`FUZZY_MATCH_THRESHOLD`]. So e seguro
/// aceitar quando exatamente 1 janela passa do limiar — 0 quer dizer "nao
/// achei nada parecido o bastante" e mais de 1 quer dizer "ambiguo,
/// pode acertar o trecho errado".
fn fuzzy_window_scores(content: &str, pattern: &str) -> FuzzyWindowScores {
    let content_lines: Vec<&str> = content.lines().collect();
    let pattern_lines: Vec<&str> = pattern.lines().collect();
    if pattern_lines.is_empty() || pattern_lines.len() > content_lines.len() {
        return FuzzyWindowScores {
            best_index: None,
            best_score: None,
            above_threshold: 0,
        };
    }
    let pattern_norm: Vec<String> = pattern_lines
        .iter()
        .map(|l| normalize_unicode(l.trim()))
        .collect();
    let mut best_index = None;
    let mut best_score = None;
    let mut above_threshold = 0;
    for start in 0..=(content_lines.len() - pattern_lines.len()) {
        let score = (0..pattern_lines.len())
            .map(|i| {
                text_similarity(
                    &normalize_unicode(content_lines[start + i].trim()),
                    &pattern_norm[i],
                )
            })
            .sum::<f64>()
            / pattern_lines.len() as f64;
        if score >= FUZZY_MATCH_THRESHOLD {
            above_threshold += 1;
        }
        if best_score.is_none_or(|best| score > best) {
            best_score = Some(score);
            best_index = Some(start);
        }
    }
    FuzzyWindowScores {
        best_index,
        best_score,
        above_threshold,
    }
}

/// Distancia de Levenshtein (numero minimo de insercoes/remocoes/trocas de
/// caractere pra transformar `a` em `b`) — implementacao direta, sem crate:
/// a mesma ideia de ~15 linhas que o proprio oh-my-pi usa a mao
/// (`replace.ts::levenshteinDistance`), nao ha crate publicada padrao pra
/// isso que valha a pena trazer so por essa funcao.
fn levenshtein_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        curr[0] = i;
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            curr[j] = (prev[j] + 1).min(curr[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

/// Similaridade normalizada (0 a 1, 1 = identico) derivada da distancia de Levenshtein.
fn text_similarity(a: &str, b: &str) -> f64 {
    let max_len = a.chars().count().max(b.chars().count());
    if max_len == 0 {
        return 1.0;
    }
    1.0 - (levenshtein_distance(a, b) as f64 / max_len as f64)
}

/// Substitui a janela de linhas que comeca em `start` (do tamanho de
/// `old_str`, achada por [`find_trimmed_line_windows`]) pelo `new_str`
/// reindentado ao nivel do bloco real do arquivo.
fn replace_line_window(content: &str, old_str: &str, new_str: &str, start: usize) -> String {
    let content_lines: Vec<&str> = content.lines().collect();
    let pattern_line_count = old_str.lines().count();
    let matched_block = content_lines[start..start + pattern_line_count].join("\n");
    let adjusted_new = reindent_replacement(old_str, &matched_block, new_str);

    let mut new_lines: Vec<&str> = content_lines[..start].to_vec();
    let adjusted_lines: Vec<&str> = adjusted_new.lines().collect();
    new_lines.extend(adjusted_lines);
    new_lines.extend(&content_lines[start + pattern_line_count..]);

    let mut joined = new_lines.join("\n");
    if content.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

/// Reaplica a indentacao do bloco de verdade no texto de troca: calcula a
/// diferenca entre a indentacao da primeira linha do `old_str` que o modelo
/// mandou e a indentacao real do bloco que bateu no arquivo, e desloca cada
/// linha do `new_str` por essa mesma diferenca. Se a indentacao for
/// incompativel (por exemplo tabs de um lado e espacos do outro), devolve
/// `new_str` sem alteracao em vez de arriscar um deslocamento errado.
fn reindent_replacement(old_str: &str, matched_block: &str, new_str: &str) -> String {
    let old_indent = leading_whitespace(old_str.lines().next().unwrap_or(""));
    let matched_indent = leading_whitespace(matched_block.lines().next().unwrap_or(""));
    if old_indent == matched_indent {
        return new_str.to_string();
    }
    if let Some(extra) = matched_indent.strip_prefix(old_indent) {
        return new_str
            .lines()
            .map(|line| {
                if line.trim().is_empty() {
                    line.to_string()
                } else {
                    format!("{extra}{line}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    if old_indent.strip_prefix(matched_indent).is_some() {
        let remove = old_indent.len() - matched_indent.len();
        return new_str
            .lines()
            .map(|line| {
                if line.len() >= remove
                    && line.as_bytes()[..remove]
                        .iter()
                        .all(u8::is_ascii_whitespace)
                {
                    line[remove..].to_string()
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    new_str.to_string()
}

fn leading_whitespace(line: &str) -> &str {
    let trimmed_len = line.len() - line.trim_start().len();
    &line[..trimmed_len]
}

#[cfg(test)]
mod testes {
    use super::*;

    async fn rodar(nome: &str, args: Value, pastas: &[FolderEntry], modo: ExecutionMode) -> Result<String> {
        if ESCREVEM.contains(&nome) {
            return preparar_edicao(nome, &args, pastas, &modo)?.map_or_else(Ok, |e| e.gravar());
        }
        executar(nome, &args, pastas, &Trabalhos::default(), "s").await
    }

    #[tokio::test]
    async fn le_edita_busca_e_roda_comando_respeitando_as_pastas() {
        let raiz = std::env::temp_dir().join(format!("cerne-bui-ferr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        for p in ["a", "b", "fora"] {
            std::fs::create_dir_all(raiz.join(p)).unwrap();
        }
        let pasta = |n: &str, mode| FolderEntry { path: raiz.join(n).display().to_string(), mode };
        let pastas = [pasta("a", FolderMode::ReadWrite), pasta("b", FolderMode::Read)];
        let yolo = ExecutionMode::Yolo;

        let r = rodar("write_file", json!({"path": "x/ola.txt", "content": "função\ncoração\n"}), &pastas, yolo).await.unwrap();
        assert!(r.contains("+coração"), "{r}");
        rodar("edit_file", json!({"path": "x/ola.txt", "old_str": "coração", "new_str": "ação"}), &pastas, yolo).await.unwrap();
        assert_eq!(std::fs::read_to_string(raiz.join("a/x/ola.txt")).unwrap(), "função\nação\n");
        assert!(rodar("grep", json!({"pattern": "aç"}), &pastas, yolo).await.unwrap().contains("ola.txt:2"));
        assert!(rodar("glob", json!({"pattern": "**/*.txt"}), &pastas, yolo).await.unwrap().contains("ola.txt"));
        assert!(rodar("read_file", json!({"path": "x/ola.txt", "offset": 1}), &pastas, yolo).await.unwrap().ends_with("ação"));
        let r = rodar("run_command", json!({"command": "echo é; exit 3"}), &pastas, yolo).await.unwrap();
        assert!(r.starts_with("exit_code: 3") && r.contains("é"), "{r:?}");
        let r = rodar("run_command", json!({"command": "pwd"}), &pastas, yolo).await.unwrap();
        assert!(r.contains(&format!("cerne-bui-ferr-{}", std::process::id())), "{r:?}");

        // somente leitura vale até no YOLO, inclusive por um caminho com `..`
        for alvo in [raiz.join("b/n.txt"), raiz.join("a/../b/n.txt")] {
            assert!(rodar("write_file", json!({"path": alvo, "content": "x"}), &pastas, yolo).await.is_err());
        }
        // fora das pastas: só no YOLO, como no Cerne Code
        let fora = json!({"path": raiz.join("fora/n.txt"), "content": "x"});
        assert!(rodar("write_file", fora.clone(), &pastas, ExecutionMode::Manual).await.is_err());
        assert!(rodar("write_file", fora, &pastas, yolo).await.is_ok());
        std::fs::remove_dir_all(&raiz).unwrap();
    }

    /// O comando abre um filho que escreve sem parar: parado o turno, ele também tem de parar.
    #[cfg(windows)]
    #[tokio::test]
    async fn parar_no_meio_mata_os_filhos_no_windows() {
        let raiz = std::env::temp_dir().join(format!("cerne-bui-parar-filhos-{}", std::process::id()));
        std::fs::create_dir_all(&raiz).unwrap();
        let pastas = [FolderEntry { path: raiz.display().to_string(), mode: FolderMode::ReadWrite }];
        let tamanho = || std::fs::metadata(raiz.join("batidas")).map_or(0, |m| m.len());
        let args = json!({"command": "cmd /c 'for /l %i in (1,0,2) do @(echo x>>batidas & ping -n 2 127.0.0.1 >nul)'"});
        let comando = rodar("run_command", args, &pastas, ExecutionMode::Yolo);
        let esperar = async {
            for _ in 0..200 {
                if tamanho() > 3 {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        };
        tokio::select! {
            r = comando => panic!("terminou sozinho: {r:?}"),
            _ = esperar => {}
        }
        let parou_em = tamanho();
        assert!(parou_em > 3, "o filho não começou");
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let depois = tamanho();
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        assert_eq!(tamanho(), depois, "o filho continua vivo");
        let _ = std::fs::remove_dir_all(&raiz);
    }

    #[cfg(not(windows))]
    #[tokio::test]
    async fn parar_no_meio_mata_o_comando_e_os_filhos() {
        let marca = format!("{}.{}", 300, std::process::id());
        let pastas = [FolderEntry { path: std::env::temp_dir().display().to_string(), mode: FolderMode::ReadWrite }];
        let args = json!({"command": format!("sleep {marca} & sleep {marca}; true")});
        let vivos = || std::process::Command::new("pgrep").args(["-fx", &format!("sleep {marca}")]).output().unwrap().stdout.iter().filter(|b| **b == b'\n').count();
        let r = tokio::time::timeout(std::time::Duration::from_millis(600), rodar("run_command", args, &pastas, ExecutionMode::Yolo));
        let (r, durante) = tokio::join!(r, async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            vivos()
        });
        assert!(r.is_err() && durante == 2, "{durante} vivos");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert_eq!(vivos(), 0);
    }
}
