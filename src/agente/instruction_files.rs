//! Arquivos de instrução do projeto (AGENTS.md, CLAUDE.md e parecidos).
//!
//! O usuário organiza o projeto como quiser: o arquivo pode estar na raiz, numa subpasta ou em
//! `.claude/`, `.cerne/`, `.github/`. Por isso a busca desce algumas pastas em cada pasta da
//! sessão, aceita maiúsculas e minúsculas, e junta o que achar ao prompt de sistema. Os
//! `SKILL.md` entram só como índice (caminho + descrição): o conteúdo inteiro de várias skills
//! estouraria a janela dos modelos locais, e o modelo lê o arquivo quando precisar.
//!
//! O prompt é refeito a cada turno, então o arquivo editado vale já na mensagem seguinte.

use ignore::WalkBuilder;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Nomes de arquivo de instrução, sempre em minúsculas (a comparação ignora maiúsculas).
const INSTRUCTION_NAMES: &[&str] = &[
    "agents.md",
    "agents.override.md",
    "claude.md",
    "claude.local.md",
    "cerne.md",
    "gemini.md",
    "qwen.md",
    "copilot-instructions.md",
    ".cursorrules",
    ".clinerules",
];
const SKILL_NAME: &str = "skill.md";

/// Profundidade da busca a partir de cada pasta da sessão (0 = a própria pasta).
const MAX_DEPTH: usize = 4;
/// Entradas de disco olhadas por pasta da sessão: protege projetos enormes.
const MAX_VISITED: usize = 20_000;
const MAX_INSTRUCTION_FILES: usize = 12;
const MAX_CHARS_PER_FILE: usize = 8_000;
const MAX_CHARS_TOTAL: usize = 24_000;
const MAX_SKILL_INDEX: usize = 30;
const SKILL_DESC_CHARS: usize = 160;

/// Pastas pesadas que nunca têm instruções do usuário.
const SKIP_DIRS: &[&str] = &[
    "node_modules", "target", ".git", "dist", "build", "out", ".next", ".nuxt", ".venv", "venv",
    "__pycache__", "vendor", "Pods", ".gradle", ".idea", ".dart_tool", "bin", "obj", "coverage",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub depth: usize,
    pub is_skill: bool,
}

fn is_instruction_name(lower: &str) -> bool {
    INSTRUCTION_NAMES.contains(&lower)
}

fn is_skip_dir(name: &str) -> bool {
    SKIP_DIRS.iter().any(|d| d.eq_ignore_ascii_case(name))
}

/// Procura os arquivos nas pastas dadas. Ordem do resultado: mais perto da raiz primeiro.
pub fn find_files(folders: &[String]) -> Vec<Found> {
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();
    let mut found: Vec<Found> = Vec::new();
    for folder in folders {
        let root = Path::new(folder);
        if !root.is_dir() {
            continue;
        }
        let mut visited = 0usize;
        let walker = WalkBuilder::new(root)
            .hidden(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .parents(false)
            .follow_links(false)
            .max_depth(Some(MAX_DEPTH + 1))
            .filter_entry(|e| {
                let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                !(is_dir && e.depth() > 0 && is_skip_dir(&e.file_name().to_string_lossy()))
            })
            .build();
        for entry in walker.flatten() {
            visited += 1;
            if visited > MAX_VISITED {
                break;
            }
            if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let lower = entry.file_name().to_string_lossy().to_lowercase();
            let is_skill = lower == SKILL_NAME;
            if !is_skill && !is_instruction_name(&lower) {
                continue;
            }
            // Os arquivos ficam a `depth - 1` pastas da raiz da sessão.
            let depth = entry.depth().saturating_sub(1);
            let path = entry.path().to_path_buf();
            if seen_paths.insert(path.clone()) {
                found.push(Found { path, depth, is_skill });
            }
        }
    }
    found.sort_by(|a, b| a.depth.cmp(&b.depth).then_with(|| a.path.cmp(&b.path)));
    found
}

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let head: String = text.chars().take(max).collect();
        format!("{head}\n[... cortado: arquivo maior que {max} caracteres, leia o restante com read_file ...]")
    }
}

/// Pega `description:` do frontmatter de um SKILL.md (uma linha só; basta pro índice).
fn skill_description(content: &str) -> String {
    let mut lines = content.lines();
    if lines.next().map(str::trim) != Some("---") {
        return String::new();
    }
    for line in lines {
        let t = line.trim();
        if t == "---" {
            break;
        }
        if let Some(rest) = t.strip_prefix("description:") {
            let desc = rest.trim().trim_matches(|c| c == '"' || c == '\'' || c == '>' || c == '|').trim();
            return desc.chars().take(SKILL_DESC_CHARS).collect();
        }
    }
    String::new()
}

fn is_cerne_catalog_skill(path: &Path) -> bool {
    // Skills de `.cerne/skills` já aparecem no catálogo normal com `load_skill`.
    let parts: Vec<String> = path.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    parts.windows(2).any(|w| w[0] == ".cerne" && w[1] == "skills")
}

/// Bloco pronto pra anexar ao prompt de sistema. Vazio se não achou nada.
pub fn prompt_block(folders: &[String]) -> String {
    let found = find_files(folders);
    if found.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut hashes: HashSet<Vec<u8>> = HashSet::new();
    let mut total = 0usize;
    let mut count = 0usize;
    let mut duplicates: Vec<String> = Vec::new();
    let mut skipped = 0usize;
    for f in found.iter().filter(|f| !f.is_skill) {
        let Ok(raw) = std::fs::read_to_string(&f.path) else { continue };
        let text = raw.trim();
        if text.is_empty() {
            continue;
        }
        let digest = Sha256::digest(text.as_bytes()).to_vec();
        if !hashes.insert(digest) {
            // AGENTS.md e CLAUDE.md costumam ser iguais: não paga o prompt duas vezes.
            duplicates.push(f.path.display().to_string());
            continue;
        }
        if count >= MAX_INSTRUCTION_FILES || total >= MAX_CHARS_TOTAL {
            skipped += 1;
            continue;
        }
        let room = MAX_CHARS_TOTAL - total;
        let body = cut(text, MAX_CHARS_PER_FILE.min(room));
        total += body.chars().count();
        count += 1;
        out.push_str(&format!("\n### {}\n{}\n", f.path.display(), body));
    }

    let mut skills = String::new();
    let mut skill_count = 0usize;
    for f in found.iter().filter(|f| f.is_skill && !is_cerne_catalog_skill(&f.path)) {
        if skill_count >= MAX_SKILL_INDEX {
            break;
        }
        let content = std::fs::read_to_string(&f.path).unwrap_or_default();
        let desc = skill_description(&content);
        skill_count += 1;
        if desc.is_empty() {
            skills.push_str(&format!("- {}\n", f.path.display()));
        } else {
            skills.push_str(&format!("- {}: {}\n", f.path.display(), desc));
        }
    }

    if out.is_empty() && skills.is_empty() {
        return String::new();
    }
    let mut block = String::new();
    if !out.is_empty() {
        block.push_str(
            "\n\n## Instrucoes do projeto\n\
             Os arquivos abaixo foram escritos pelo usuario nas pastas da sessao (AGENTS.md, CLAUDE.md e \
             similares). Siga-os ao trabalhar na pasta onde cada um esta e nas subpastas dela. Se um \
             pedido direto do usuario na conversa contradisser um arquivo, vale o pedido do usuario.\n",
        );
        block.push_str(&out);
        if !duplicates.is_empty() {
            block.push_str(&format!("\n(Mesmo conteudo, nao repetido: {})\n", duplicates.join(", ")));
        }
        if skipped > 0 {
            block.push_str(&format!(
                "\n({skipped} arquivo(s) de instrucao nao couberam no limite; procure-os com list_dir se precisar.)\n"
            ));
        }
    }
    if !skills.is_empty() {
        block.push_str(
            "\n\n## SKILL.md encontrados nas pastas do projeto\n\
             Indice so com caminho e descricao. Se algum for relevante pra tarefa, leia o arquivo com read_file antes de agir.\n",
        );
        block.push_str(&skills);
    }
    block
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cerne-instr-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn finds_names_in_any_case_and_in_subfolders() {
        let root = tmp("case");
        fs::write(root.join("agents.md"), "regra raiz").unwrap();
        fs::create_dir_all(root.join(".claude")).unwrap();
        fs::write(root.join(".claude").join("CLAUDE.md"), "regra claude").unwrap();
        fs::create_dir_all(root.join("docs").join("equipe")).unwrap();
        fs::write(root.join("docs").join("equipe").join("Agents.MD"), "regra equipe").unwrap();
        let block = prompt_block(&[root.to_string_lossy().to_string()]);
        assert!(block.contains("regra raiz"));
        assert!(block.contains("regra claude"));
        assert!(block.contains("regra equipe"));
        assert!(block.contains("## Instrucoes do projeto"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn skips_heavy_dirs_and_deep_files() {
        let root = tmp("skip");
        fs::create_dir_all(root.join("node_modules").join("x")).unwrap();
        fs::write(root.join("node_modules").join("x").join("AGENTS.md"), "lixo").unwrap();
        let fundo = root.join("a").join("b").join("c").join("d").join("e");
        fs::create_dir_all(&fundo).unwrap();
        fs::write(fundo.join("AGENTS.md"), "fundo demais").unwrap();
        let block = prompt_block(&[root.to_string_lossy().to_string()]);
        assert!(!block.contains("lixo"));
        assert!(!block.contains("fundo demais"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn identical_files_are_included_once() {
        let root = tmp("dup");
        fs::write(root.join("AGENTS.md"), "mesma regra").unwrap();
        fs::write(root.join("CLAUDE.md"), "mesma regra").unwrap();
        let block = prompt_block(&[root.to_string_lossy().to_string()]);
        assert_eq!(block.matches("mesma regra").count(), 1);
        assert!(block.contains("nao repetido"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn long_file_is_cut_and_empty_is_ignored() {
        let root = tmp("long");
        fs::write(root.join("AGENTS.md"), "x".repeat(MAX_CHARS_PER_FILE + 500)).unwrap();
        fs::write(root.join("GEMINI.md"), "   \n").unwrap();
        let block = prompt_block(&[root.to_string_lossy().to_string()]);
        assert!(block.contains("cortado"));
        assert!(!block.contains("gemini"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn skill_md_is_indexed_not_inlined_and_cerne_skills_are_left_to_the_catalog() {
        let root = tmp("skill");
        fs::create_dir_all(root.join("minhas-skills").join("gpui")).unwrap();
        fs::write(
            root.join("minhas-skills").join("gpui").join("SKILL.md"),
            "---\nname: gpui\ndescription: Como escrever telas GPUI\n---\nCORPO SECRETO DA SKILL\n",
        )
        .unwrap();
        fs::create_dir_all(root.join(".cerne").join("skills").join("outra")).unwrap();
        fs::write(root.join(".cerne").join("skills").join("outra").join("SKILL.md"), "---\nname: outra\n---\n").unwrap();
        let block = prompt_block(&[root.to_string_lossy().to_string()]);
        assert!(block.contains("Como escrever telas GPUI"));
        assert!(!block.contains("CORPO SECRETO"));
        assert!(!block.contains("outra"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn no_files_means_empty_block() {
        let root = tmp("none");
        assert!(prompt_block(&[root.to_string_lossy().to_string()]).is_empty());
        assert!(prompt_block(&["Z:\\nao\\existe".to_string()]).is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
