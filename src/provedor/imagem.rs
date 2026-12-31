//! Os geradores de imagem: servidores compatíveis com a OpenAI e as APIs do OpenRouter, OpenAI, Google, xAI
//! e fal.ai. Copiado do Cerne Code (`media_providers.rs`, `media.rs` e `agent/image_gen.rs`), sem o vídeo.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::conexoes::{Conexao, chave_do_cofre, guardar_no_cofre};
use crate::lingua::{Texto, fixo, t, tf, igual};

/// (id, nome, endereço padrão). O vazio é qualquer servidor compatível com a OpenAI.
pub const PROVEDORES: [(&str, Texto, &str); 6] = [
    ("", fixo!("Local / compatível com OpenAI"), ""),
    ("openrouter", igual("OpenRouter"), "https://openrouter.ai/api/v1"),
    ("openai", igual("OpenAI"), "https://api.openai.com/v1"),
    ("gemini", igual("Google (Gemini, Imagen)"), "https://generativelanguage.googleapis.com/v1beta"),
    ("xai", igual("xAI (Grok Imagine)"), "https://api.x.ai/v1"),
    ("fal", igual("fal.ai"), "https://queue.fal.run"),
];

/// O gerador escolhido, com os mesmos campos da configuração do Cerne Code.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gerador {
    pub provider: String,
    /// `openrouter` ou `custom:<id>`: usa a chave dessa conexão. Vazio: uma chave só do gerador.
    pub connection_id: String,
    pub parameters: Value,
    pub base_url: String,
    pub model: String,
    /// O servidor que o app liga antes de gerar, se é um deles.
    pub servidor: String,
}

/// Um projeto Python do usuário que o app sobe com `uv run uvicorn server:app`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Servidor {
    pub id: String,
    pub label: String,
    pub working_dir: String,
    /// `MODEL_PIPELINE` do `server.py`.
    pub model_pipeline: String,
    /// `MODEL_PATH`; vazio usa o padrão do `server.py`.
    #[serde(default)]
    pub model_path: String,
    pub port: u16,
}

/// O que o Cerne Code tinha configurado. Os arquivos dele só são lidos.
pub fn do_cerne(pasta: &Path) -> (Gerador, Vec<Servidor>) {
    fn ler<T: DeserializeOwned + Default>(arq: &Path, campo: &str) -> T {
        let v: Option<Value> = std::fs::read(arq).ok().and_then(|b| serde_json::from_slice(&b).ok());
        v.and_then(|mut v| serde_json::from_value(v[campo].take()).ok()).unwrap_or_default()
    }
    let mut g: Gerador = ler(&pasta.join("config.json"), "image_gen");
    if g.provider == "compatible" {
        g.provider.clear();
    }
    (g, ler(&pasta.join("image_gen_presets.json"), "presets"))
}

impl Gerador {
    pub fn configurado(&self) -> bool {
        !self.base_url.trim().is_empty()
    }

    pub fn nome(&self, servidores: &[Servidor]) -> String {
        if let Some(s) = servidores.iter().find(|s| s.id == self.servidor) {
            return s.label.clone();
        }
        let provedor = match PROVEDORES.iter().find(|p| p.0 == self.provider) {
            Some(p) if !p.0.is_empty() => p.1.t(),
            _ => self.base_url.as_str(),
        };
        if self.model.is_empty() { provedor.into() } else { format!("{}  ·  {provedor}", self.model) }
    }

    fn entrada_do_cofre(&self) -> Result<String> {
        Ok(match self.provider.as_str() {
            "" => "image_gen_api_key".into(),
            p @ ("openai" | "gemini" | "xai" | "fal") => format!("media_api_key_{p}"),
            _ => bail!(t!("a chave deste provedor fica na conexão dele, em Configurações, aba Conexões")),
        })
    }

    pub fn guardar_chave(&self, chave: &str) -> Result<()> {
        guardar_no_cofre(&self.entrada_do_cofre()?, chave)
    }

    /// Há uma chave só para imagens deste provedor? Pode esperar o cofre: não chamar na thread da tela.
    pub fn tem_chave(&self) -> Result<bool> {
        // o OpenRouter usa a da conexão; os testes não leem as chaves de quem os roda
        if self.provider == "openrouter" || cfg!(test) {
            return Ok(false);
        }
        Ok(chave_do_cofre(&self.entrada_do_cofre()?)?.is_some())
    }

    /// As conexões do usuário que servem a este provedor.
    pub fn conexoes<'a>(&self, todas: &'a [Conexao]) -> Vec<&'a Conexao> {
        todas.iter().filter(|c| !self.provider.is_empty() && provedor_de(&c.url) == Some(self.provider.as_str())).collect()
    }

    /// Junta endereço e chave. Pode esperar o cofre: não chamar na thread da tela.
    pub fn ligar(&self, conexoes: &[Conexao]) -> Result<Ligacao> {
        ensure!(PROVEDORES.iter().any(|p| p.0 == self.provider), tf!("gerador de imagem desconhecido: {}", self.provider));
        let ligacao = |base: &str, chave| Ligacao { provedor: self.provider.clone(), base: base.trim_end_matches('/').into(), chave };
        if !self.connection_id.is_empty() {
            let id = self.connection_id.strip_prefix("custom:").unwrap_or(&self.connection_id);
            let c = self.conexoes(conexoes).into_iter().find(|c| c.id == id).context(t!("a conexão escolhida para o gerador não existe mais ou é de outro provedor"))?;
            let chave = c.chave()?.with_context(|| tf!("guarde a chave da conexão {} em Configurações, aba Conexões", c.nome))?;
            // as conexões de conversa do Google e da fal usam outro caminho
            let base = if matches!(self.provider.as_str(), "gemini" | "fal") { endereco_padrao(&self.provider) } else { &c.url };
            return Ok(ligacao(base, Some(chave)));
        }
        ensure!(self.configurado(), t!("configure o gerador de imagem"));
        // o servidor que o próprio app liga não pede chave
        if !self.servidor.is_empty() {
            return Ok(ligacao(&self.base_url, None));
        }
        let chave = match chave_do_cofre(&self.entrada_do_cofre()?) {
            Ok(c) => c,
            // um servidor local sem chave não pode parar porque o cofre está indisponível
            Err(_) if self.provider.is_empty() => None,
            Err(e) => return Err(e),
        };
        ensure!(self.provider.is_empty() || chave.is_some(), t!("guarde a chave do gerador ou escolha uma conexão que já tenha"));
        Ok(ligacao(&self.base_url, chave))
    }
}

pub fn endereco_padrao(provedor: &str) -> &'static str {
    PROVEDORES.iter().find(|p| p.0 == provedor).map_or("", |p| p.2)
}

fn provedor_de(url: &str) -> Option<&'static str> {
    match reqwest::Url::parse(url).ok()?.host_str()? {
        "openrouter.ai" => Some("openrouter"),
        "api.openai.com" => Some("openai"),
        "generativelanguage.googleapis.com" => Some("gemini"),
        "api.x.ai" => Some("xai"),
        "queue.fal.run" | "fal.run" => Some("fal"),
        _ => None,
    }
}

/// Endereço e chave prontos para usar.
pub struct Ligacao {
    pub provedor: String,
    pub base: String,
    pub chave: Option<String>,
}

impl Ligacao {
    fn com_chave(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match self.chave.as_deref() {
            Some(k) if self.provedor == "gemini" => req.header("x-goog-api-key", k),
            Some(k) if self.provedor == "fal" => req.header("Authorization", format!("Key {k}")),
            Some(k) if !k.is_empty() => req.bearer_auth(k),
            _ => req,
        }
    }

    async fn json(&self, req: reqwest::RequestBuilder) -> Result<Value> {
        let r = self.com_chave(req).send().await.with_context(|| tf!("não consegui conectar em {}", self.base))?;
        let situacao = r.status();
        if !situacao.is_success() {
            let texto: String = r.text().await.unwrap_or_default().chars().take(600).collect();
            bail!(tf!("a API de imagem respondeu {situacao}: {texto}"));
        }
        r.json().await.context(t!("a resposta não é JSON válido"))
    }
}

/// Uma geração local pode levar minutos. Sem redirecionamento: a chave não vai para outro endereço.
fn cliente() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(1800)).redirect(reqwest::redirect::Policy::none()).build()?)
}

/// Os parâmetros do usuário entram no pedido, menos os que a caixa de texto controla.
pub fn juntar_parametros(corpo: &mut Value, parametros: &Value) -> Result<()> {
    if parametros.is_null() {
        return Ok(());
    }
    for (k, v) in parametros.as_object().context(t!("os parâmetros adicionais precisam ser um objeto JSON"))? {
        if matches!(k.as_str(), "prompt" | "model" | "messages" | "contents" | "instances" | "image" | "images" | "image_url" | "image_urls" | "input_references") {
            bail!(tf!("o parâmetro {k} é controlado pela caixa de texto"));
        }
        corpo[k] = v.clone();
    }
    Ok(())
}

fn modelo_valido(modelo: &str) -> Result<&str> {
    let certo = !modelo.is_empty()
        && modelo.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
        && modelo.chars().all(|c| c.is_ascii_alphanumeric() || "-_/.:".contains(c));
    ensure!(certo, t!("escolha um modelo válido para o gerador de imagem"));
    Ok(modelo.strip_prefix("models/").unwrap_or(modelo))
}

fn partes_da_uri(uri: &str) -> Result<(&str, &str)> {
    let (tipo, dados) = uri.strip_prefix("data:").and_then(|u| u.split_once(";base64,")).context(t!("imagem inválida"))?;
    ensure!(tipo.starts_with("image/"), t!("imagem inválida"));
    Ok((tipo, dados))
}

fn parte_do_formulario(uri: &str) -> Result<Part> {
    let (tipo, dados) = partes_da_uri(uri)?;
    let ext = match tipo {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => bail!(t!("use imagem PNG, JPEG ou WebP")),
    };
    Ok(Part::bytes(BASE64.decode(dados)?).file_name(format!("reference.{ext}")).mime_str(tipo)?)
}

/// Gera, ou edita se há `imagens` de referência (data URIs). Devolve PNGs.
pub async fn gerar(l: &Ligacao, modelo: &str, prompt: &str, imagens: &[String], n: u32, parametros: &Value) -> Result<Vec<Vec<u8>>> {
    let http = cliente()?;
    let n = n.max(1);
    let formulario = |campo: &'static str| -> Result<Form> {
        let mut f = Form::new().text("prompt", prompt.to_owned());
        for i in imagens {
            f = f.part(campo, parte_do_formulario(i)?);
        }
        Ok(f)
    };
    let valor = if l.provedor.is_empty() {
        if imagens.is_empty() {
            let mut corpo = json!({"prompt": prompt, "n": n, "response_format": "b64_json"});
            if !modelo.trim().is_empty() {
                corpo["model"] = json!(modelo);
            }
            l.json(http.post(format!("{}/images/generations", l.base)).json(&corpo)).await?
        } else {
            let mut f = formulario(if imagens.len() == 1 { "image" } else { "image[]" })?.text("response_format", "b64_json");
            if !modelo.trim().is_empty() {
                f = f.text("model", modelo.to_owned());
            }
            l.json(http.post(format!("{}/images/edits", l.base)).multipart(f)).await?
        }
    } else {
        let modelo = modelo_valido(modelo)?;
        match l.provedor.as_str() {
            "openai" if !imagens.is_empty() => {
                let mut f = formulario("image[]")?.text("model", modelo.to_owned()).text("n", n.to_string());
                juntar_parametros(&mut json!({}), parametros)?;
                for (k, v) in parametros.as_object().into_iter().flatten() {
                    f = f.text(k.clone(), v.as_str().map_or_else(|| v.to_string(), str::to_owned));
                }
                l.json(http.post(format!("{}/images/edits", l.base)).multipart(f)).await?
            }
            "gemini" if modelo.starts_with("imagen-") => {
                ensure!(imagens.is_empty(), t!("para editar imagens no Google, escolha um modelo Gemini de imagem"));
                let mut p = json!({"sampleCount": n});
                juntar_parametros(&mut p, parametros)?;
                let v = l.json(http.post(format!("{}/models/{modelo}:predict", l.base)).json(&json!({"instances": [{"prompt": prompt}], "parameters": p}))).await?;
                let dados: Vec<Value> = v["predictions"].as_array().into_iter().flatten().map(|p| json!({"b64_json": p["bytesBase64Encoded"]})).collect();
                json!({"data": dados})
            }
            "gemini" => {
                let mut partes = vec![json!({"text": prompt})];
                for i in imagens {
                    let (tipo, dados) = partes_da_uri(i)?;
                    partes.push(json!({"inlineData": {"mimeType": tipo, "data": dados}}));
                }
                let mut config = json!({"responseModalities": ["TEXT", "IMAGE"]});
                juntar_parametros(&mut config, parametros)?;
                let v = l.json(http.post(format!("{}/models/{modelo}:generateContent", l.base)).json(&json!({"contents": [{"role": "user", "parts": partes}], "generationConfig": config}))).await?;
                let dados: Vec<Value> = v["candidates"].as_array().into_iter().flatten()
                    .flat_map(|c| c["content"]["parts"].as_array().into_iter().flatten())
                    .filter(|p| p["thought"] != true)
                    .filter_map(|p| p.get("inlineData").or_else(|| p.get("inline_data"))?["data"].as_str())
                    .map(|d| json!({"b64_json": d}))
                    .collect();
                json!({"data": dados})
            }
            "fal" => {
                ensure!(imagens.is_empty(), t!("a edição na fal.ai usa campos próprios de cada modelo. Use OpenRouter, Google, OpenAI ou xAI para editar"));
                let mut corpo = json!({"prompt": prompt});
                juntar_parametros(&mut corpo, parametros)?;
                let v = fila_da_fal(&http, l, modelo, &corpo).await?;
                let dados: Vec<Value> = v["images"].as_array().into_iter().flatten().map(|i| json!({"url": i["url"]})).collect();
                json!({"data": dados})
            }
            provedor => {
                let mut corpo = json!({"model": modelo, "prompt": prompt, "n": n});
                let mut rota = "images/generations";
                if provedor == "openrouter" {
                    rota = "images";
                    if !imagens.is_empty() {
                        corpo["input_references"] = imagens.iter().map(|u| json!({"type": "image_url", "image_url": {"url": u}})).collect();
                    }
                } else if provedor == "xai" {
                    corpo["response_format"] = json!("b64_json");
                    ensure!(imagens.len() < 2, t!("a xAI aceita uma imagem de referência por vez"));
                    if let Some(u) = imagens.first() {
                        corpo["image"] = json!({"url": u, "type": "image_url"});
                        rota = "images/edits";
                    }
                }
                juntar_parametros(&mut corpo, parametros)?;
                l.json(http.post(format!("{}/{rota}", l.base)).json(&corpo)).await?
            }
        }
    };
    decodificar(&valor).await
}

async fn decodificar(valor: &Value) -> Result<Vec<Vec<u8>>> {
    let dados = valor["data"].as_array().filter(|d| !d.is_empty()).context(t!("a API respondeu sem nenhuma imagem"))?;
    let mut saida = Vec::new();
    for item in dados {
        let bytes = if let Some(b) = item["b64_json"].as_str() {
            BASE64.decode(b)?
        } else if let Some(u) = item["url"].as_str() {
            let url = reqwest::Url::parse(u)?;
            ensure!(matches!(url.scheme(), "http" | "https"), t!("endereço de imagem inválido"));
            // outro cliente e sem a chave: o endereço pode ser de outro site
            reqwest::Client::builder().timeout(Duration::from_secs(300)).build()?.get(url).send().await?.error_for_status()?.bytes().await?.to_vec()
        } else {
            bail!(t!("a API devolveu uma imagem sem dados nem endereço"));
        };
        let png = tokio::task::spawn_blocking(move || -> Result<_> {
            let mut png = std::io::Cursor::new(Vec::new());
            image::load_from_memory(&bytes).context(t!("o que a API devolveu não é uma imagem"))?.write_to(&mut png, image::ImageFormat::Png)?;
            Ok(png.into_inner())
        });
        saida.push(png.await??);
    }
    Ok(saida)
}

fn mesma_origem(base: &str, alvo: &str) -> Result<reqwest::Url> {
    let origem = reqwest::Url::parse(base)?;
    let url = origem.join(alvo)?;
    ensure!(origem.origin() == url.origin(), t!("a API devolveu um endereço de acompanhamento fora do seu domínio"));
    Ok(url)
}

async fn fila_da_fal(http: &reqwest::Client, l: &Ligacao, modelo: &str, corpo: &Value) -> Result<Value> {
    let pedido = l.json(http.post(format!("{}/{modelo}", l.base)).json(corpo)).await?;
    let endereco = |campo: &str| mesma_origem(&l.base, pedido[campo].as_str().ok_or_else(|| anyhow!(tf!("fal.ai sem {campo}")))?);
    let (situacao, resposta) = (endereco("status_url")?, endereco("response_url")?);
    let limite = tokio::time::Instant::now() + Duration::from_secs(1800);
    loop {
        ensure!(tokio::time::Instant::now() < limite, t!("a geração demorou demais"));
        tokio::time::sleep(Duration::from_secs(if cfg!(test) { 0 } else { 3 })).await;
        let s = l.json(http.get(situacao.clone())).await?;
        if let Some(e) = s.get("error").filter(|e| !e.is_null()) {
            bail!("fal.ai: {e}");
        }
        match s["status"].as_str() {
            Some("COMPLETED") => return l.json(http.get(resposta)).await,
            Some("IN_QUEUE" | "IN_PROGRESS") => {}
            _ => bail!(tf!("situação desconhecida na fal.ai: {}", s["status"])),
        }
    }
}

/// Os modelos de imagem do provedor, como (id, nome).
pub async fn listar(l: &Ligacao) -> Result<Vec<(String, String)>> {
    ensure!(!matches!(l.provedor.as_str(), "" | "fal"), t!("escreva o nome do modelo conforme a documentação do servidor"));
    let rota = if l.provedor == "openrouter" { "images/models" } else { "models" };
    let http = cliente()?;
    let (mut saida, mut pagina) = (Vec::new(), None::<String>);
    for _ in 0..10 {
        let mut req = http.get(format!("{}/{rota}", l.base));
        if let Some(p) = &pagina {
            req = req.query(&[("pageToken", p)]);
        }
        let v = l.json(req).await?;
        for m in v.get("data").or_else(|| v.get("models")).and_then(Value::as_array).context(t!("lista de modelos inválida"))? {
            let id = m["id"].as_str().or(m["name"].as_str()).unwrap_or("").trim_start_matches("models/");
            let serve = match l.provedor.as_str() {
                "openrouter" => true,
                "openai" => id.contains("gpt-image") || id == "chatgpt-image-latest",
                "gemini" => ["image", "imagen", "nano-banana"].iter().any(|p| id.contains(p)),
                _ => id.contains("imagine-image"),
            };
            if serve && !id.is_empty() {
                saida.push((id.into(), m["displayName"].as_str().or(m["name"].as_str()).unwrap_or(id).into()));
            }
        }
        pagina = v["nextPageToken"].as_str().map(Into::into);
        if pagina.is_none() {
            break;
        }
    }
    Ok(saida)
}

#[cfg(test)]
pub mod testes {
    use super::*;
    use std::io::{Read, Write};

    pub fn png() -> String {
        crate::anexos::imagem_de_teste().split_once(',').unwrap().1.into()
    }

    /// Responde um pedido por vez, na ordem, e devolve os pedidos inteiros. `__BASE__` vira o endereço.
    pub fn api(respostas: Vec<(u16, Value)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let escuta = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", escuta.local_addr().unwrap());
        let b = base.clone();
        let fio = std::thread::spawn(move || {
            respostas.into_iter().map(|(codigo, corpo)| {
                let (mut s, _) = escuta.accept().unwrap();
                let (mut pedido, mut parte) = (Vec::new(), [0; 4096]);
                let fim = loop {
                    let n = s.read(&mut parte).unwrap();
                    pedido.extend_from_slice(&parte[..n]);
                    if let Some(i) = pedido.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                };
                let cabeca = String::from_utf8_lossy(&pedido[..fim]).to_lowercase();
                let tamanho: usize = cabeca.lines().find_map(|l| l.strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
                while pedido.len() < fim + tamanho {
                    let n = s.read(&mut parte).unwrap();
                    pedido.extend_from_slice(&parte[..n]);
                }
                let dados = match &corpo {
                    Value::String(b64) => BASE64.decode(b64).unwrap(),
                    v => v.to_string().replace("__BASE__", &b).into_bytes(),
                };
                write!(s, "HTTP/1.1 {codigo} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", dados.len()).unwrap();
                s.write_all(&dados).unwrap();
                String::from_utf8_lossy(&pedido).into_owned()
            }).collect()
        });
        (base, fio)
    }

    fn ligacao(provedor: &str, base: String) -> Ligacao {
        Ligacao { provedor: provedor.into(), base, chave: Some("segredo".into()) }
    }

    fn corpo(pedido: &str) -> Value {
        serde_json::from_str(pedido.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    #[tokio::test]
    async fn cada_provedor_recebe_o_seu_formato() {
        for provedor in ["", "openrouter", "openai", "gemini", "xai"] {
            for editar in [false, true] {
                let certo = if provedor == "gemini" { json!({"candidates": [{"content": {"parts": [{"text": "aqui"}, {"inlineData": {"data": png()}}]}}]}) } else { json!({"data": [{"b64_json": png()}]}) };
                let (base, fio) = api(vec![(200, certo)]);
                let imagens = if editar { vec![format!("data:image/png;base64,{}", png())] } else { vec![] };
                assert_eq!(gerar(&ligacao(provedor, base), "modelo", "um gato", &imagens, 1, &Value::Null).await.unwrap().len(), 1);
                let p = fio.join().unwrap().remove(0);
                assert!(p.contains("um gato") && !p.contains("messages"));
                let rota = match (provedor, editar) {
                    ("openrouter", _) => "images ",
                    ("gemini", _) => "models/modelo:generateContent ",
                    (_, true) => "images/edits ",
                    _ => "images/generations ",
                };
                assert!(p.starts_with(&format!("POST /v1/{rota}")), "{provedor}: {}", &p[..60]);
                let chave = if provedor == "gemini" { "x-goog-api-key: segredo" } else { "authorization: bearer segredo" };
                assert!(p.to_lowercase().contains(chave));
                match (provedor, editar) {
                    ("gemini", _) => assert_eq!(corpo(&p)["contents"][0]["parts"].as_array().unwrap().len(), 1 + usize::from(editar)),
                    ("openrouter", true) => assert!(corpo(&p)["input_references"].is_array()),
                    ("xai", true) => assert_eq!(corpo(&p)["image"]["type"], "image_url"),
                    ("openai", true) => assert!(p.contains("name=\"image[]\"") && !p.contains("response_format")),
                    ("", true) => assert!(p.contains("name=\"image\"")),
                    ("", false) => assert_eq!(corpo(&p), json!({"prompt": "um gato", "n": 1, "response_format": "b64_json", "model": "modelo"})),
                    _ => {}
                }
            }
        }
    }

    #[tokio::test]
    async fn fila_da_fal_e_imagem_por_endereco_sem_vazar_a_chave() {
        let (base, fio) = api(vec![
            (200, json!({"status_url": "__BASE__/status", "response_url": "__BASE__/result"})),
            (200, json!({"status": "IN_PROGRESS"})),
            (200, json!({"status": "COMPLETED"})),
            (200, json!({"images": [{"url": "__BASE__/imagem"}]})),
            (200, json!(png())),
        ]);
        let r = gerar(&ligacao("fal", base), "fal-ai/m", "um gato", &[], 1, &json!({"num_images": 1})).await.unwrap();
        assert!(r[0].starts_with(b"\x89PNG"));
        let p = fio.join().unwrap();
        assert_eq!(corpo(&p[0]), json!({"prompt": "um gato", "num_images": 1}));
        assert!(p[3].contains("Key segredo") && !p[4].contains("segredo"));
    }

    #[tokio::test]
    async fn erros_claros_e_limites() {
        let (base, fio) = api(vec![(400, json!({"error": "sem crédito"}))]);
        let e = gerar(&ligacao("", base), "", "x", &[], 1, &Value::Null).await.unwrap_err().to_string();
        assert!(e.contains("400") && e.contains("sem crédito"), "{e}");
        fio.join().unwrap();
        for k in ["prompt", "messages", "input_references"] {
            assert!(juntar_parametros(&mut json!({}), &json!({k: 1})).is_err());
        }
        assert!(modelo_valido("../x").is_err() && modelo_valido("").is_err() && modelo_valido("google/gemini-image:free").is_ok());
        assert!(mesma_origem("https://queue.fal.run", "https://outro.com/x").is_err());
        assert_eq!(provedor_de("https://api.openai.com.outro.com/v1"), None);
        let (base, fio) = api(vec![(200, json!({"data": [{"id": "gpt-image-2"}, {"id": "gpt-texto"}]}))]);
        assert_eq!(listar(&ligacao("openai", base)).await.unwrap(), [("gpt-image-2".to_string(), "gpt-image-2".to_string())]);
        fio.join().unwrap();
    }

    #[test]
    fn traz_a_configuracao_do_cerne() {
        let dir = std::env::temp_dir().join(format!("cerne-bui-ger-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(do_cerne(&dir) == (Gerador::default(), vec![]) && !Gerador::default().configurado());
        std::fs::write(dir.join("config.json"), r#"{"image_gen":{"provider":"openrouter","connection_id":"openrouter","parameters":null,"base_url":"https://openrouter.ai/api/v1","model":"m"}}"#).unwrap();
        std::fs::write(dir.join("image_gen_presets.json"), r#"{"presets":[{"id":"z","label":"Z","working_dir":"/x","model_pipeline":"zimage","port":8000}]}"#).unwrap();
        let (g, s) = do_cerne(&dir);
        assert!(g.configurado() && g.nome(&s).starts_with("m  ·  OpenRouter") && s[0].port == 8000);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
