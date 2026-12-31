//! Conexões com servidores de modelos. Na primeira vez vêm das configurações do Cerne Code, que só são
//! lidas. As chaves ficam no cofre do sistema, com os mesmos nomes que o Cerne Code usa.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;

use super::Destino;
use crate::models::ProviderKind;
use crate::lingua::t;

const COFRE: &str = "cerne";

#[derive(Clone, Debug, PartialEq)]
pub struct Conexao {
    /// O da conexão no Cerne Code, ou o nome do provedor para as que já vêm prontas.
    pub id: String,
    pub tipo: ProviderKind,
    pub nome: String,
    pub url: String,
    pub contexto: Option<u32>,
    pub visao: bool,
}

impl Conexao {
    pub fn destino(&self) -> Destino {
        Destino { kind: self.tipo, base_url: self.url.clone() }
    }

    /// Conexões locais prontas não usam chave.
    pub fn aceita_chave(&self) -> bool {
        matches!(self.tipo, ProviderKind::Openrouter | ProviderKind::Custom)
    }

    fn cofre(&self) -> String {
        if self.tipo == ProviderKind::Openrouter { "openrouter_api_key".into() } else { format!("custom_provider_{}", self.id) }
    }

    /// Pode esperar o cofre ser destravado: não chamar na thread da tela.
    pub fn chave(&self) -> Result<Option<String>> {
        if !self.aceita_chave() {
            return Ok(None);
        }
        match chave_do_cofre(&self.cofre()) {
            // um servidor local sem chave não pode parar porque o cofre está indisponível
            Err(_) if self.local() => Ok(None),
            r => r,
        }
    }

    pub fn guardar_chave(&self, chave: &str) -> Result<()> {
        guardar_no_cofre(&self.cofre(), chave)
    }

    /// O Cerne Code tem esta mesma conexão, e usa a mesma chave.
    pub fn e_do_cerne(&self) -> bool {
        pasta_do_cerne().is_ok_and(|p| do_cerne(&p).iter().any(|c| c.id == self.id))
    }

    /// Ao excluir a conexão. Só tira a chave das criadas neste app, que têm um UUID por id: as outras são do Cerne Code.
    pub fn esquecer_chave(&self) -> Result<()> {
        if uuid::Uuid::parse_str(&self.id).is_err() || self.e_do_cerne() {
            return Ok(());
        }
        tirar_do_cofre(&self.cofre())
    }

    pub fn local(&self) -> bool {
        let host = self.url.split_once("://").map_or(self.url.as_str(), |(_, r)| r);
        ["127.0.0.1", "localhost", "[::1]"].iter().any(|h| host.starts_with(h))
    }
}

pub fn chave_do_cofre(nome: &str) -> Result<Option<String>> {
    match keyring::Entry::new(COFRE, nome)?.get_password() {
        Ok(c) => Ok(Some(c)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e).context(t!("lendo a chave no cofre do sistema")),
    }
}

pub fn guardar_no_cofre(nome: &str, chave: &str) -> Result<()> {
    keyring::Entry::new(COFRE, nome)?.set_password(chave).context(t!("gravando a chave no cofre do sistema"))
}

pub fn tirar_do_cofre(nome: &str) -> Result<()> {
    match keyring::Entry::new(COFRE, nome)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e).context(t!("tirando a chave do cofre do sistema")),
    }
}

pub fn pasta_do_cerne() -> Result<PathBuf> {
    Ok(dirs::data_dir().context("sem pasta de dados do usuário")?.join("com.cerne.app"))
}

/// As conexões do Cerne Code: as criadas pelo usuário primeiro, depois as prontas.
pub fn do_cerne(pasta: &Path) -> Vec<Conexao> {
    let ler = |nome: &str| -> Value { std::fs::read(pasta.join(nome)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null) };
    let config = ler("config.json");
    let mut todas: Vec<Conexao> = ler("custom_providers.json")["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let id = p["id"].as_str()?;
            Some(Conexao {
                id: id.into(),
                tipo: ProviderKind::Custom,
                nome: p["label"].as_str().unwrap_or(id).into(),
                url: p["base_url"].as_str()?.into(),
                contexto: p["context_length"].as_u64().map(|n| n as u32),
                visao: p["supports_vision"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    for (id, tipo, nome, campo, padrao) in [
        ("openrouter", ProviderKind::Openrouter, "OpenRouter", "openrouter_base_url", "https://openrouter.ai/api/v1"),
        ("llama_cpp", ProviderKind::LlamaCpp, "llama.cpp", "llama_cpp_base_url", "http://127.0.0.1:8082/v1"),
        ("ollama", ProviderKind::Ollama, "Ollama", "ollama_base_url", "http://127.0.0.1:11434/v1"),
        ("lm_studio", ProviderKind::LmStudio, "LM Studio", "lmstudio_base_url", "http://127.0.0.1:1234/v1"),
    ] {
        let url = config[campo].as_str().unwrap_or(padrao).to_string();
        todas.push(Conexao { id: id.into(), tipo, nome: nome.into(), url, contexto: None, visao: false });
    }
    todas
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn traz_as_conexoes_do_cerne_ou_as_prontas() {
        let pasta = std::env::temp_dir().join(format!("cerne-bui-con-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        assert_eq!(do_cerne(&pasta).len(), 4);
        std::fs::write(pasta.join("custom_providers.json"), r#"{"providers":[{"id":"q","label":"Q","base_url":"http://127.0.0.1:8090/v1","context_length":64000}]}"#).unwrap();
        std::fs::write(pasta.join("config.json"), r#"{"ollama_base_url":"http://10.0.0.2:11434/v1"}"#).unwrap();
        let c = do_cerne(&pasta);
        assert!(c[0].id == "q" && c[0].contexto == Some(64000) && c[0].local());
        assert!(c.iter().any(|c| c.id == "ollama" && c.url.contains("10.0.0.2") && !c.local()));
        std::fs::remove_dir_all(&pasta).unwrap();
    }

    /// Só lê, uma chave que não existe: `cargo test -- --ignored cofre`.
    #[test]
    #[ignore = "usa o cofre de chaves do sistema"]
    fn cofre_do_sistema_responde() {
        let c = Conexao { id: "teste-que-nao-existe".into(), tipo: ProviderKind::Custom, nome: String::new(), url: "https://exemplo.com".into(), contexto: None, visao: false };
        assert!(c.chave().unwrap().is_none());
    }
}
