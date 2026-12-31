//! O que o usuário e o agente guardam para reusar: agentes, skills, personas e programas. Cada um é um `.md` com
//! cabeçalho (`name`, `description`…), como no Cerne Code, só que no SQLite em vez de em pastas.

use std::path::Path;

use anyhow::{Result, bail};
use serde::Deserialize;

use crate::db::Banco;
use crate::lingua::t;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tipo {
    #[default]
    Agente,
    Skill,
    Persona,
    Programa,
}

impl Tipo {
    pub const TODOS: [Self; 4] = [Self::Agente, Self::Skill, Self::Persona, Self::Programa];

    /// Como fica no banco.
    pub fn chave(self) -> &'static str {
        match self {
            Self::Agente => "agente",
            Self::Skill => "skill",
            Self::Persona => "persona",
            Self::Programa => "programa",
        }
    }

    pub fn ler(chave: &str) -> Option<Self> {
        Self::TODOS.into_iter().find(|t| t.chave() == chave)
    }

    /// Vale para a sessão inteira, um por vez.
    pub fn perfil(self) -> bool {
        matches!(self, Self::Agente | Self::Persona)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peca {
    /// Vazio: ainda não foi guardada.
    pub id: String,
    pub tipo: Tipo,
    pub nome: String,
    pub descricao: String,
    /// As únicas ferramentas e skills que o agente ou a persona usa, separadas por vírgula. Vazio: todas.
    pub ferramentas: String,
    pub skills: String,
    /// As instruções; num programa, o código.
    pub texto: String,
    /// Linhas do cabeçalho que este app não usa, para não se perderem.
    pub outros: String,
}

pub fn itens(lista: &str) -> Vec<String> {
    lista.trim().trim_start_matches('[').trim_end_matches(']').split(',').map(|i| i.trim().trim_matches(['"', '\'']).to_string()).filter(|i| !i.is_empty()).collect()
}

impl Peca {
    pub fn de_md(tipo: Tipo, md: &str) -> Self {
        let md = md.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        let mut p = Self { tipo, ..Default::default() };
        let partes = md.strip_prefix("---\n").and_then(|r| r.split_once("\n---\n").or_else(|| Some((r.strip_suffix("\n---")?, ""))));
        let Some((cabecalho, corpo)) = partes else {
            p.texto = md.trim().into();
            return p;
        };
        p.texto = corpo.trim().into();
        let mut linhas = cabecalho.lines().peekable();
        while let Some(linha) = linhas.next() {
            let Some((chave, valor)) = linha.split_once(':').filter(|_| !linha.starts_with([' ', '\t', '-'])) else {
                p.outros.push_str(&format!("{linha}\n"));
                continue;
            };
            let campo = match chave.trim() {
                "name" => &mut p.nome,
                "description" => &mut p.descricao,
                "tools" => &mut p.ferramentas,
                "skills" => &mut p.skills,
                _ => {
                    p.outros.push_str(&format!("{linha}\n"));
                    continue;
                }
            };
            let valor = valor.trim();
            // o valor pode continuar nas linhas recuadas: texto dobrado ou uma lista com hífens
            let mut pedacos = Vec::new();
            if !valor.is_empty() && !valor.starts_with(['>', '|']) {
                pedacos.push(valor);
            }
            let mut lista = false;
            while let Some(l) = linhas.next_if(|l| l.starts_with([' ', '\t']) || l.trim_start().starts_with("- ")) {
                let l = l.trim();
                lista |= l.starts_with("- ");
                pedacos.push(l.strip_prefix("- ").unwrap_or(l));
            }
            let junto = pedacos.join(if lista { ", " } else { " " });
            let sem_aspas = ['"', '\''].into_iter().find_map(|a| junto.strip_prefix(a)?.strip_suffix(a));
            *campo = sem_aspas.map_or_else(|| junto.clone(), |s| s.replace("\\\"", "\""));
        }
        p
    }

    pub fn para_md(&self) -> String {
        let mut md = format!("---\nname: {}\n", uma_linha(&self.nome));
        for (chave, valor) in [("description", &self.descricao), ("tools", &self.ferramentas), ("skills", &self.skills)] {
            if !valor.trim().is_empty() {
                md.push_str(&format!("{chave}: {}\n", uma_linha(valor)));
            }
        }
        for l in self.outros.lines().filter(|l| !l.trim().is_empty()) {
            md.push_str(&format!("{l}\n"));
        }
        md + "---\n\n" + self.texto.trim() + "\n"
    }

    pub fn conferir(&self) -> Result<()> {
        if self.nome.trim().is_empty() {
            bail!(t!("falta o nome"));
        }
        if self.texto.trim().is_empty() {
            bail!("{}", if self.tipo == Tipo::Programa { t!("falta o código") } else { t!("faltam as instruções") });
        }
        if matches!(self.tipo, Tipo::Skill | Tipo::Programa) && self.descricao.trim().is_empty() {
            bail!(t!("falta dizer quando usar: é por aí que o modelo escolhe"));
        }
        Ok(())
    }
}

fn uma_linha(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Os exemplos do Cerne Code que funcionam aqui: `email-triage` pede MCP e `project-manager`, subagentes.
const EXEMPLOS: [&str; 4] = [include_str!("weather.md"), include_str!("summarize.md"), include_str!("skill-creator.md"), include_str!("file-organizer.md")];
const DO_CERNE: [&str; 6] = ["weather", "summarize", "skill-creator", "file-organizer", "email-triage", "project-manager"];

/// Uma vez só, para um exemplo excluído não voltar: os exemplos e o que o usuário criou no Cerne Code.
pub fn semear(banco: &Banco, cerne: &Path) -> Result<()> {
    const FEITO: &str = "biblioteca_semeada";
    if banco.preferencia(FEITO)?.is_some() {
        return Ok(());
    }
    let mut pecas: Vec<Peca> = EXEMPLOS.iter().map(|md| Peca::de_md(Tipo::Skill, md)).collect();
    pecas.extend(skills_do_cerne(cerne));
    pecas.extend(personas_do_cerne(cerne));
    for p in pecas {
        // um nome repetido ou um arquivo incompleto não impede os outros
        if let Err(e) = banco.guardar_peca(&p) {
            eprintln!("não trouxe {}: {e:#}", p.nome);
        }
    }
    banco.guardar_preferencia(FEITO, "1")
}

fn skills_do_cerne(cerne: &Path) -> Vec<Peca> {
    let Ok(pastas) = std::fs::read_dir(cerne.join("skills")) else { return Vec::new() };
    pastas
        .flatten()
        .filter_map(|p| {
            let pasta = p.file_name().to_string_lossy().into_owned();
            // os scripts Python não vêm, então a skill que ensina a chamá-los também não
            if DO_CERNE.contains(&pasta.as_str()) || pasta.starts_with("python-tool-") {
                return None;
            }
            let mut peca = Peca::de_md(Tipo::Skill, &std::fs::read_to_string(p.path().join("SKILL.md")).ok()?);
            if peca.nome.is_empty() {
                peca.nome = pasta;
            }
            Some(peca)
        })
        .collect()
}

fn personas_do_cerne(cerne: &Path) -> Vec<Peca> {
    #[derive(Deserialize)]
    struct Persona {
        id: String,
        name: String,
        content: String,
        #[serde(default)]
        kind: String,
        #[serde(default)]
        tools: Vec<String>,
        #[serde(default)]
        skills: Vec<String>,
    }
    let lidas: Vec<Persona> = std::fs::read_to_string(cerne.join("personas.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    lidas
        .into_iter()
        .map(|p| Peca {
            // o mesmo id: as sessões importadas apontam para ele
            id: p.id,
            tipo: if p.kind == "agent" { Tipo::Agente } else { Tipo::Persona },
            nome: p.name,
            ferramentas: p.tools.join(", "),
            skills: p.skills.join(", "),
            texto: p.content,
            ..Default::default()
        })
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn md_vai_e_volta() {
        let p = Peca::de_md(Tipo::Skill, "---\r\nname: revisar\r\ndescription: >-\r\n  Use para: revisar\r\n  código\r\nlicense: MIT\r\ntools:\r\n  - read_file\r\n  - grep\r\n---\r\n\r\n# Passos\r\n---\r\nfim\r\n");
        assert_eq!((p.nome.as_str(), p.descricao.as_str(), p.ferramentas.as_str(), p.outros.as_str()), ("revisar", "Use para: revisar código", "read_file, grep", "license: MIT\n"));
        assert_eq!(p.texto, "# Passos\n---\nfim");
        assert_eq!(Peca::de_md(Tipo::Skill, &p.para_md()), p);
        assert_eq!(Peca::de_md(Tipo::Skill, "só texto").texto, "só texto");
        assert_eq!(Peca::de_md(Tipo::Skill, "---\nname: \"a: b\"\n---").nome, "a: b");
        assert_eq!(itens("[\"a\", b ,]"), ["a", "b"]);
    }

    #[test]
    fn semeia_uma_vez_e_traz_as_do_cerne() {
        let pasta = std::env::temp_dir().join(format!("cerne-bui-semear-{}", std::process::id()));
        for (nome, md) in [("minha", "---\ndescription: faz algo\n---\npassos"), ("weather", "---\nname: weather\n---\noutro"), ("python-tool-x", "x")] {
            std::fs::create_dir_all(pasta.join("skills").join(nome)).unwrap();
            std::fs::write(pasta.join("skills").join(nome).join("SKILL.md"), md).unwrap();
        }
        std::fs::write(pasta.join("personas.json"), r#"[{"id":"p1","name":"Professor","content":"Ensine."},{"id":"a1","name":"Organizador","content":"Mova.","kind":"agent","tools":["list_dir"]}]"#).unwrap();
        let banco = Banco::abrir(&pasta.join("b.db")).unwrap();
        semear(&banco, &pasta).unwrap();
        let nomes = |t| banco.pecas().unwrap().into_iter().filter(|p| p.tipo == t).map(|p| p.nome).collect::<Vec<_>>();
        assert_eq!(nomes(Tipo::Skill), ["file-organizer", "minha", "skill-creator", "summarize", "weather"]);
        assert_eq!((nomes(Tipo::Persona), nomes(Tipo::Agente)), (vec!["Professor".into()], vec!["Organizador".into()]));
        assert_eq!(banco.peca("a1").unwrap().unwrap().ferramentas, "list_dir");
        for p in banco.pecas().unwrap() {
            banco.excluir_peca(&p.id).unwrap();
        }
        semear(&banco, &pasta).unwrap();
        assert!(banco.pecas().unwrap().is_empty());
        drop(banco); // o Windows não apaga arquivo aberto
        std::fs::remove_dir_all(&pasta).unwrap();
    }
}
