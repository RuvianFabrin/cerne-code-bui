//! As skills, os programas e o perfil (agente ou persona) da sessão: o que entra no prompt e as ferramentas que os
//! usam. Os textos das skills são os do Cerne Code.

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use super::ferramentas::spec;
use super::{Ambiente, programas};
use crate::biblioteca::{Peca, Tipo, itens};
use crate::db::{Banco, Config};
use crate::models::ToolSpec;

/// Descrições maiores são cortadas no catálogo, que vai em todo turno.
const SKILL_CATALOG_DESC_MAX_CHARS: usize = 200;

/// Só leem o que o usuário guardou: não pedem permissão.
const LEEM: [&str; 4] = ["load_skill", "search_skills", "read_skill_details", "read_program"];
const ESCREVEM: [&str; 4] = ["create_skill", "improve_skill", "create_program", "update_program"];
const RODAR: &str = "run_program";

pub fn le(nome: &str) -> bool {
    LEEM.contains(&nome)
}

#[cfg(test)]
pub const NOMES: [&str; 9] = ["load_skill", "search_skills", "read_skill_details", "create_skill", "improve_skill", "create_program", "update_program", "read_program", "run_program"];

/// O que da biblioteca vale para uma sessão.
pub struct Estante {
    skills: Vec<Peca>,
    programas: Vec<Peca>,
    perfil: Option<Peca>,
}

impl Estante {
    pub fn abrir(banco: &Banco, config: &Config) -> Result<Self> {
        let mut e = Self { skills: Vec::new(), programas: Vec::new(), perfil: None };
        for p in banco.pecas()? {
            match p.tipo {
                Tipo::Skill => e.skills.push(p),
                Tipo::Programa => e.programas.push(p),
                _ if config.persona_id.as_ref() == Some(&p.id) => e.perfil = Some(p),
                _ => {}
            }
        }
        let so = e.perfil.as_ref().map(|p| itens(&p.skills)).unwrap_or_default();
        if !so.is_empty() {
            e.skills.retain(|s| so.contains(&s.nome));
        }
        Ok(e)
    }

    fn cortada(&self) -> bool {
        self.skills.iter().any(|s| s.descricao.chars().count() > SKILL_CATALOG_DESC_MAX_CHARS)
    }

    /// Só as que servem para o que existe: cada uma ocupa a janela do modelo em todo turno. As de programa vão sempre:
    /// as ferramentas não mudam no meio do turno, e o modelo cria, roda e corrige num turno só.
    pub fn specs(&self) -> Vec<ToolSpec> {
        specs().into_iter().filter(|s| match s.function.name.as_str() {
            "load_skill" | "search_skills" | "improve_skill" => !self.skills.is_empty(),
            "read_skill_details" => self.cortada(),
            _ => true,
        }).collect()
    }

    /// Deixa só as ferramentas do perfil. `ask` fica sempre, senão o modelo não teria como pedir esclarecimento, e
    /// ler skills também, porque quais delas valem é outra lista.
    pub fn limitar(&self, specs: &mut Vec<ToolSpec>) {
        let so = self.perfil.as_ref().map(|p| itens(&p.ferramentas)).unwrap_or_default();
        if !so.is_empty() {
            specs.retain(|s| s.function.name == "ask" || LEEM[..3].contains(&s.function.name.as_str()) || so.contains(&s.function.name));
        }
    }

    pub fn prompt(&self, specs: &[ToolSpec]) -> String {
        let mut prompt = String::new();
        let tem = |n: &str| specs.iter().any(|s| s.function.name == n);
        if !self.skills.is_empty() {
            prompt.push_str("\n\nSkills disponiveis (chame load_skill(name) pra ler o conteudo completo de uma antes de segui-la):\n");
            self.skills.iter().for_each(|s| prompt.push_str(&linha(s)));
            if self.cortada() {
                prompt.push_str("Descricoes cortadas em '...' acima: chame read_skill_details(name) pra ler a descricao inteira antes de decidir se a skill e relevante.\n");
            }
        }
        if !self.programas.is_empty() && tem(RODAR) {
            prompt.push_str("\n\nProgramas disponiveis (rode com run_program(name, args); na duvida sobre os argumentos, leia o codigo com read_program):\n");
            self.programas.iter().for_each(|p| prompt.push_str(&linha(p)));
        }
        if let Some(p) = &self.perfil {
            prompt.push_str("\n\n## Perfil ativo\n");
            prompt.push_str(&p.texto);
        }
        prompt
    }

    fn achar(&self, tipo: Tipo, nome: &str) -> Result<&Peca> {
        let (lista, que) = if tipo == Tipo::Programa { (&self.programas, "programa") } else { (&self.skills, "skill") };
        let nome = nome.trim();
        lista.iter().find(|p| p.nome == nome).or_else(|| lista.iter().find(|p| p.nome.to_lowercase() == nome.to_lowercase())).ok_or_else(|| anyhow!("{que} '{nome}' nao encontrada no catalogo"))
    }

    pub fn ler(&self, nome: &str, args: &Value) -> Result<String> {
        if nome == "search_skills" {
            return Ok(self.procurar(texto(args, "query")?));
        }
        let qual = texto(args, "name")?;
        Ok(match nome {
            // com o cabeçalho, que `improve_skill` precisa devolver
            "load_skill" => self.achar(Tipo::Skill, qual)?.para_md(),
            "read_skill_details" => self.achar(Tipo::Skill, qual)?.descricao.clone(),
            _ => self.achar(Tipo::Programa, qual)?.texto.clone(),
        })
    }

    /// Basta uma palavra casar; quem casa mais vem primeiro.
    fn procurar(&self, busca: &str) -> String {
        let palavras: Vec<String> = busca.split_whitespace().map(str::to_lowercase).collect();
        let mut achadas: Vec<(usize, &Peca)> = self.skills.iter().map(|s| {
            let onde = format!("{} {}", s.nome, s.descricao).to_lowercase();
            (palavras.iter().filter(|p| onde.contains(p.as_str())).count(), s)
        }).filter(|(n, _)| *n > 0 || palavras.is_empty()).collect();
        achadas.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
        if achadas.is_empty() {
            return "Nenhuma skill encontrada.".into();
        }
        achadas.iter().map(|(_, s)| format!("- {}: {}\n", s.nome, s.descricao)).collect()
    }

    /// O que uma ferramenta vai guardar, com o diff a mostrar. `None`: ela não guarda nada.
    pub fn preparar(&self, banco: &Banco, nome: &str, args: &Value) -> Result<Option<(Peca, String)>> {
        if !ESCREVEM.contains(&nome) {
            return Ok(None);
        }
        let qual = texto(args, "name")?;
        let tipo = if nome.ends_with("skill") { Tipo::Skill } else { Tipo::Programa };
        let nova = nome.starts_with("create");
        let antes = if nova { None } else { Some(self.achar(tipo, qual)?.clone()) };
        if nova && banco.pecas()?.iter().any(|p| p.tipo == tipo && p.nome.to_lowercase() == qual.trim().to_lowercase()) {
            bail!("ja existe {} com esse nome - use {} pra editar", if tipo == Tipo::Skill { "uma skill" } else { "um programa" }, if tipo == Tipo::Skill { "improve_skill" } else { "update_program" });
        }
        let peca = if nome == "improve_skill" {
            let lida = Peca::de_md(tipo, texto(args, "new_content")?);
            let a = antes.clone().unwrap_or_default();
            // sem descrição a skill sumiria do catálogo
            Peca { id: a.id, nome: a.nome, descricao: if lida.descricao.is_empty() { a.descricao } else { lida.descricao }, ..lida }
        } else {
            let base = antes.clone().unwrap_or_else(|| Peca { tipo, nome: qual.trim().into(), ..Default::default() });
            Peca { descricao: texto(args, "description")?.into(), texto: texto(args, if tipo == Tipo::Skill { "content" } else { "script" })?.into(), ..base }
        };
        peca.conferir()?;
        let (de, para) = (antes.map(|a| a.para_md()).unwrap_or_default(), peca.para_md());
        let onde = format!("{} {}", if tipo == Tipo::Skill { "Skill" } else { "Programa" }, peca.nome);
        let diff = similar::TextDiff::from_lines(de.as_str(), para.as_str()).unified_diff().context_radius(3).header(&onde, &onde).to_string();
        Ok(Some((peca, diff)))
    }
}

pub fn guardar(amb: &Ambiente, peca: &Peca) -> Result<String> {
    Banco::abrir(&amb.banco)?.guardar_peca(peca)?;
    Ok(match peca.tipo {
        Tipo::Programa => format!("Programa '{0}' guardado, disponivel em qualquer sessao. Pra rodar: run_program(name: \"{0}\", args: [...]).", peca.nome),
        _ => format!("Skill '{}' guardada, disponivel em qualquer sessao.", peca.nome),
    })
}

pub async fn rodar(amb: &Ambiente, sessao: &str, args: &Value) -> Result<String> {
    let (codigo, config) = {
        let banco = Banco::abrir(&amb.banco)?;
        let config = banco.sessao(sessao)?.config;
        (Estante::abrir(&banco, &config)?.achar(Tipo::Programa, texto(args, "name")?)?.texto.clone(), config)
    };
    let args = args["args"].as_array().into_iter().flatten().map(|a| a.as_str().map_or_else(|| a.to_string(), Into::into)).collect();
    programas::rodar(&codigo, args, config.pastas(), config.execution_mode).await
}

pub fn roda(nome: &str) -> bool {
    nome == RODAR
}

fn texto<'a>(args: &'a Value, campo: &str) -> Result<&'a str> {
    args[campo].as_str().with_context(|| format!("{campo} obrigatorio"))
}

fn linha(p: &Peca) -> String {
    let mut d: String = p.descricao.chars().take(SKILL_CATALOG_DESC_MAX_CHARS).collect();
    if d.len() < p.descricao.len() {
        d.push_str("...");
    }
    format!("- {}: {d}\n", p.nome)
}

fn specs() -> Vec<ToolSpec> {
    let so_nome = || json!({ "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"] });
    let programa = json!({
        "type": "object",
        "properties": {
            "name": { "type": "string", "description": "Nome curto, ex: 'validador-de-cpf'" },
            "description": { "type": "string", "description": "Quando usar - e o que outras sessoes vao ler pra decidir se ele serve, com os argumentos que recebe" },
            "script": { "type": "string", "description": "Codigo JavaScript completo" }
        },
        "required": ["name", "description", "script"]
    });
    vec![
        spec("load_skill", "Carrega o conteudo completo de uma skill pelo nome exato, a partir do catalogo de skills disponiveis listado no inicio desta conversa.", so_nome()),
        spec(
            "search_skills",
            "Procura skills do catalogo por palavras-chave no nome e na descricao. Use quando a skill certa nao estiver no catalogo do system prompt ou quando houver muitas. Retorna nome, escopo e descricao completa de cada uma; depois chame load_skill com o nome exato.",
            json!({ "type": "object", "properties": { "query": { "type": "string", "description": "Palavras-chave separadas por espaco; basta uma casar" } }, "required": ["query"] }),
        ),
        spec(
            "read_skill_details",
            "Le a descricao COMPLETA (sem corte) de uma skill do catalogo pelo nome exato - use quando a descricao curta listada no catalogo terminar cortada ('...') e nao for suficiente pra decidir se a skill e relevante. Diferente de load_skill: isso NAO carrega as instrucoes da skill pra voce seguir, so mostra a descricao inteira pra ajudar a decidir SE vale chamar load_skill.",
            so_nome(),
        ),
        spec(
            "create_skill",
            "Cria uma skill: instrucoes em markdown que ficam no catalogo de TODA sessao futura. Use quando o usuario pedir uma skill ou quiser que algo passe a ser feito sempre do mesmo jeito. Falha se ja existir uma com esse nome (use improve_skill).",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Nome curto em kebab-case" },
                    "description": { "type": "string", "description": "Uma linha dizendo QUANDO usar" },
                    "content": { "type": "string", "description": "As instrucoes em markdown, sem cabecalho" }
                },
                "required": ["name", "description", "content"]
            }),
        ),
        spec(
            "improve_skill",
            "Reescreve o SKILL.md de uma skill existente do catálogo (frontmatter + corpo inteiros - SUBSTITUI tudo, não é um patch). Use quando perceber, USANDO a skill numa tarefa real, que as instruções dela estão desatualizadas, incompletas, ou levaram a um erro que valeria documentar pra da próxima vez sair certo de primeira - não use pra reescrever uma skill que nunca chegou a carregar/seguir nesta conversa. SEMPRE chame load_skill(name) primeiro pra ter o conteúdo completo atual (frontmatter incluso) antes de decidir o que mudar, senão o campo 'description' ou outro metadado pode se perder na reescrita.",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Nome exato da skill no catálogo" },
                    "new_content": { "type": "string", "description": "Conteúdo COMPLETO do novo SKILL.md (frontmatter '---\\nname: ...\\ndescription: ...\\n---' + corpo)" }
                },
                "required": ["name", "new_content"]
            }),
        ),
        spec(
            "create_program",
            "Cria um programa JavaScript reutilizavel que fica disponivel em QUALQUER sessao futura (nao so esta) - use quando um pedido precisar de uma capacidade que provavelmente vale reusar depois (ex: 'converta X pra Y', 'valide um CPF'). Roda num motor embutido no app: NAO ha Node, npm, import nem require. O codigo tem args (array de strings), print(...), readFile(caminho), writeFile(caminho, texto), moveFile(de, para), listDir(caminho) -> [{name, dir, size}] e fetch(url, {method, headers, body}) -> {status, ok, text(), json()}; todas respondem na hora, com ou sem await. O que ele imprimir ou der em return e o resultado. Falha se ja existir um com esse nome (use update_program).",
            programa.clone(),
        ),
        spec("update_program", "Substitui um programa ja criado, nesta sessao ou em outra - use pra corrigir um bug ou mudar o comportamento em vez de criar outro. Mesmos parametros e funcoes de create_program.", programa),
        spec("read_program", "Le o codigo de um programa do catalogo pelo nome exato.", so_nome()),
        spec(
            RODAR,
            "Roda um programa do catalogo e devolve o que ele imprimiu.",
            json!({
                "type": "object",
                "properties": { "name": { "type": "string" }, "args": { "type": "array", "items": { "type": "string" }, "description": "Argumentos, na ordem (opcional)" } },
                "required": ["name"]
            }),
        ),
    ]
}

/// Os nomes de todas as ferramentas do app, para conferir a lista de um agente ou persona.
pub fn todas() -> Vec<String> {
    let mut t = super::ferramentas::sempre();
    t.extend(super::ferramentas::de_projeto());
    t.extend(super::memoria_sessao::tool_specs(false));
    t.extend(super::gerador::specs());
    t.extend(specs());
    t.into_iter().map(|s| s.function.name).collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn perfil_limita_e_o_catalogo_so_mostra_o_que_ha() {
        let banco = Banco::abrir(std::path::Path::new(":memory:")).unwrap();
        let nomes = |e: &Estante| e.specs().into_iter().map(|s| s.function.name).collect::<Vec<_>>();
        let vazia = Estante::abrir(&banco, &Config::default()).unwrap();
        assert_eq!(nomes(&vazia), ["create_skill", "create_program", "update_program", "read_program", "run_program"]);
        assert_eq!(vazia.prompt(&vazia.specs()), "");

        let peca = |tipo, nome: &str, descricao: &str| Peca { tipo, nome: nome.into(), descricao: descricao.into(), texto: format!("texto de {nome}"), ..Default::default() };
        banco.guardar_peca(&peca(Tipo::Skill, "resumir", "Resume textos")).unwrap();
        banco.guardar_peca(&peca(Tipo::Skill, "clima", &"ã".repeat(300))).unwrap();
        banco.guardar_peca(&peca(Tipo::Programa, "dobro", "Dobra")).unwrap();
        let id = banco.guardar_peca(&Peca { ferramentas: "web_search".into(), skills: "resumir".into(), ..peca(Tipo::Agente, "Pesquisador", "") }).unwrap();
        let solta = Estante::abrir(&banco, &Config::default()).unwrap();
        assert_eq!(nomes(&solta), NOMES);
        let p = solta.prompt(&solta.specs());
        assert!(p.contains("- resumir: Resume textos\n") && p.contains(&format!("- clima: {}...\n", "ã".repeat(200))) && p.contains("read_skill_details(name)") && p.contains("- dobro: Dobra") && !p.contains("Perfil"));
        assert_eq!(solta.ler("read_skill_details", &json!({"name": "clima"})).unwrap(), "ã".repeat(300));
        assert!(solta.ler("load_skill", &json!({"name": "Resumir"})).unwrap().contains("texto de resumir"));
        assert!(solta.ler("search_skills", &json!({"query": "TEXTOS xyz"})).unwrap().starts_with("- resumir"));

        let config: Config = serde_json::from_value(json!({"persona_id": id})).unwrap();
        let e = Estante::abrir(&banco, &config).unwrap();
        let mut specs = super::super::ferramentas::sempre();
        specs.extend(e.specs());
        e.limitar(&mut specs);
        let mut n: Vec<_> = specs.iter().map(|s| s.function.name.as_str()).collect();
        n.sort();
        assert_eq!(n, ["ask", "load_skill", "search_skills", "web_search"]);
        let p = e.prompt(&specs);
        assert!(p.ends_with("## Perfil ativo\ntexto de Pesquisador") && !p.contains("clima") && !p.contains("dobro"));
        assert!(e.ler("load_skill", &json!({"name": "clima"})).is_err());
    }

    #[test]
    fn criar_e_melhorar() {
        let banco = Banco::abrir(std::path::Path::new(":memory:")).unwrap();
        let abrir = || Estante::abrir(&banco, &Config::default()).unwrap();
        let args = json!({"name": "oi", "description": "Use sempre", "content": "diga oi"});
        let (p, diff) = abrir().preparar(&banco, "create_skill", &args).unwrap().unwrap();
        assert!(diff.contains("+diga oi"));
        banco.guardar_peca(&p).unwrap();
        assert!(abrir().preparar(&banco, "create_skill", &args).is_err());
        let (p, diff) = abrir().preparar(&banco, "improve_skill", &json!({"name": "oi", "new_content": "---\nname: outro\n---\ndiga olá"})).unwrap().unwrap();
        assert!(diff.contains("-diga oi") && diff.contains("+diga olá"));
        assert_eq!((p.nome.as_str(), p.descricao.as_str(), p.texto.as_str()), ("oi", "Use sempre", "diga olá"));
        banco.guardar_peca(&p).unwrap();
        assert_eq!(banco.pecas().unwrap().len(), 1);
        assert!(abrir().preparar(&banco, "update_program", &json!({"name": "x", "description": "d", "script": "1"})).is_err());
        assert!(abrir().preparar(&banco, "run_command", &json!({})).unwrap().is_none());
    }
}
