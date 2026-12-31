//! A pesquisa na internet: os buscadores e a leitura de páginas, copiados de `search.rs` e
//! `agent/websearch.rs` do Cerne Code. As chaves ficam no cofre do sistema, com os mesmos nomes de lá.

use std::collections::HashMap;
use std::net::IpAddr;

use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};

use super::conexoes::{chave_do_cofre, guardar_no_cofre, pasta_do_cerne, tirar_do_cofre};
use crate::lingua::{Texto, fixo, t, tf, igual};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Buscador {
    #[default]
    Auto,
    Brave,
    Tavily,
    Searxng,
    Serper,
    Exa,
    GoogleCse,
    Bing,
}

/// (buscador, id do botão, nome), na ordem da tela.
pub const BUSCADORES: [(Buscador, &str, Texto); 8] = [
    (Buscador::Auto, "busca-auto", fixo!("Automático (sem chave)")),
    (Buscador::Brave, "busca-brave", igual("Brave Search API")),
    (Buscador::Tavily, "busca-tavily", igual("Tavily")),
    (Buscador::Searxng, "busca-searxng", fixo!("SearXNG (instância própria)")),
    (Buscador::Serper, "busca-serper", igual("Serper.dev")),
    (Buscador::Exa, "busca-exa", igual("Exa")),
    (Buscador::GoogleCse, "busca-google", igual("Google Custom Search")),
    (Buscador::Bing, "busca-bing", igual("Bing / Azure AI Search")),
];

#[cfg(test)]
const PRECISAM_DE_CHAVE: [Buscador; 6] = [Buscador::Brave, Buscador::Tavily, Buscador::Serper, Buscador::Exa, Buscador::GoogleCse, Buscador::Bing];

impl Buscador {
    pub fn nome(self) -> &'static str {
        BUSCADORES.iter().find(|b| b.0 == self).map_or("", |b| b.2.t())
    }

    /// A entrada da chave no cofre. `None`: não usa chave.
    pub fn cofre(self) -> Option<&'static str> {
        Some(match self {
            Self::Brave => "search_brave_api_key",
            Self::Tavily => "search_tavily_api_key",
            Self::Serper => "search_serper_api_key",
            Self::Exa => "search_exa_api_key",
            Self::GoogleCse => "search_google_api_key",
            Self::Bing => "search_bing_api_key",
            Self::Auto | Self::Searxng => return None,
        })
    }

    /// Pode esperar o cofre ser destravado: não chamar na thread da tela.
    pub fn chave(self) -> Result<Option<String>> {
        // os testes não tocam no cofre do sistema
        self.cofre().filter(|_| !cfg!(test)).map_or(Ok(None), chave_do_cofre)
    }

    pub fn guardar_chave(self, chave: &str) -> Result<()> {
        self.cofre().map_or(Ok(()), |c| guardar_no_cofre(c, chave))
    }

    pub fn tirar_chave(self) -> Result<()> {
        self.cofre().map_or(Ok(()), tirar_do_cofre)
    }
}

/// O buscador em uso e os endereços, no formato do `search_config.json` do Cerne Code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Busca {
    pub provider: Buscador,
    pub searxng_url: String,
    /// O "cx" do Google: identifica o motor, não é segredo.
    pub google_cse_id: String,
    /// Cada recurso do Azure tem o seu.
    pub bing_endpoint: String,
}

impl Default for Busca {
    fn default() -> Self {
        Self {
            provider: Buscador::Auto,
            searxng_url: "http://127.0.0.1:8888".into(),
            google_cse_id: String::new(),
            bing_endpoint: "https://api.bing.microsoft.com/v7.0/search".into(),
        }
    }
}

impl Busca {
    /// A escolha feita no Cerne Code, para quem ainda não escolheu aqui.
    pub fn do_cerne() -> Self {
        let ler = || Some(serde_json::from_str(&std::fs::read_to_string(pasta_do_cerne().ok()?.join("search_config.json")).ok()?).ok()?);
        if cfg!(test) { Self::default() } else { ler().unwrap_or_default() }
    }

    /// Uma ou mais buscas em paralelo; com mais de uma, cada bloco leva um título.
    pub async fn muitas(&self, chave: Option<&str>, buscas: &[String]) -> Result<String> {
        let buscas = &buscas[..buscas.len().min(MAX_QUERIES_PER_CALL)];
        if let [uma] = buscas {
            return Ok(format_results(&self.buscar(chave, uma).await?));
        }
        let respostas = futures_util::future::join_all(buscas.iter().map(|b| self.buscar(chave, b))).await;
        Ok(buscas.iter().zip(respostas).map(|(q, r)| {
            let corpo = r.map_or_else(|e| format!("(busca falhou: {e})"), |r| format_results(&r));
            format!("### Resultados para \"{q}\"\n\n{corpo}")
        }).collect::<Vec<_>>().join("\n\n---\n\n"))
    }

    /// Quantos resultados uma busca simples traz.
    pub async fn testar(&self, chave: Option<&str>) -> Result<usize> {
        Ok(self.buscar(chave, "rust programming language").await?.len())
    }

    async fn buscar(&self, chave: Option<&str>, busca: &str) -> Result<Vec<SearchResultItem>> {
        let chave = match (self.provider.cofre(), chave) {
            (Some(_), None) => return Err(anyhow!(tf!("a pesquisa pelo {} precisa de uma chave de API: ponha em Configurações, aba Pesquisa", self.provider.nome()))),
            (_, c) => c.unwrap_or_default(),
        };
        match self.provider {
            Buscador::Auto => search_auto(busca).await,
            Buscador::Brave => search_brave(busca, chave).await,
            Buscador::Tavily => search_tavily(busca, chave).await,
            Buscador::Searxng => search_searxng(busca, self.searxng_url.trim_end_matches('/')).await,
            Buscador::Serper => search_serper(busca, chave).await,
            Buscador::Exa => search_exa(busca, chave).await,
            Buscador::GoogleCse => {
                ensure!(!self.google_cse_id.trim().is_empty(), t!("a pesquisa pelo Google precisa do Search Engine ID (cx): ponha em Configurações, aba Pesquisa"));
                search_google_cse(busca, chave, self.google_cse_id.trim()).await
            }
            Buscador::Bing => search_bing(busca, chave, &self.bing_endpoint).await,
        }
    }
}

#[derive(Debug, Clone)]
struct SearchResultItem {
    title: String,
    url: String,
    snippet: String,
}

const MIN_RESULTS: usize = 8;
const MAX_PAGES: u32 = 2;
const MAX_REDIRECTS: usize = 5;
const MAX_PAGE_BYTES: usize = 2_000_000;
const MERGE_TOP_N: usize = 12;
/// Cap num numero razoavel de queries por chamada — o modelo decide quantas
/// buscas fazer (ver `execute_tool` em `tools.rs`), mas sem limite isso vira
/// vetor de carga/abuso.
const MAX_QUERIES_PER_CALL: usize = 5;

/// `reqwest::Client::new()` sozinho NÃO tem timeout nenhum — se o provider
/// (scraping de DuckDuckGo/Brave/Mojeek, ou qualquer API) travar a conexão
/// sem responder, a chamada fica pendurada PRA SEMPRE, o turno nunca
/// termina e a bolinha de "processando" pisca sem parar. Bug real
/// encontrado testando ao vivo, 2026-08-20: duas sessões diferentes
/// travaram juntas em "Buscou na web" por minutos, sem timeout nenhum pra
/// desistir. Todo `reqwest::Client` deste arquivo usa este helper agora.
fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .unwrap_or_default()
}

/// Limite de chamadas concorrentes a `search_auto` no app inteiro — as 3
/// fontes que ele usa (DuckDuckGo, pagina publica do Brave, Mojeek) sao
/// scraping sem API oficial, entao rajadas de requisicoes simultaneas
/// aumentam muito a chance de bloqueio anti-bot. Antes só existia uma
/// chamada de busca por vez; com `task` em paralelo (Fase A4) e sub-agente
/// tendo acesso a `web_search` (Fase A6/T45), um turno agora pode disparar
/// o `web_search` do agente principal AO MESMO TEMPO que 2+ sub-agentes
/// também chamam `web_search` — cada chamada já dispara 3 requisições em
/// paralelo (uma por fonte) e pode ter várias queries na mesma chamada
/// (`search_many`, mais 3x cada), multiplicando rápido a carga simultânea
/// nas mesmas 3 fontes gratuitas. O semáforo enfileira o excesso em vez de
/// disparar tudo de uma vez — não impede a concorrência real de `task`,
/// só a parte de busca na web despachada por eles.
fn search_auto_semaphore() -> &'static tokio::sync::Semaphore {
    static SEM: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    SEM.get_or_init(|| tokio::sync::Semaphore::new(2))
}

/// Atraso antes da 2a tentativa de uma fonte que falhou — só pra dar um
/// respiro numa falha transiente de rede/rate-limit momentâneo, não uma
/// espera longa.
const RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(400);

/// Roda `f` uma vez; se falhar (erro de rede/HTTP, não "0 resultados" — isso
/// já é um resultado válido, só fraco), espera `RETRY_DELAY` e tenta mais
/// uma vez antes de desistir. Devolve o erro da 1a tentativa se as duas
/// falharem (geralmente mais informativo que o da 2a, que costuma ser o
/// mesmo bloqueio batendo de novo).
async fn with_retry<F, Fut>(f: F) -> Result<Vec<SearchResultItem>>
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<Vec<SearchResultItem>>>,
{
    match f().await {
        Ok(items) => Ok(items),
        Err(first_err) => {
            tokio::time::sleep(RETRY_DELAY).await;
            f().await.map_err(|_| first_err)
        }
    }
}

/// Agregador multi-engine keyless (DuckDuckGo, a página pública do Brave,
/// Mojeek) — cadeia de fallback com retry (estudei como o projeto Odysseus
/// estrutura busca: tenta 1 provider por vez com retry, só escala pro
/// próximo em falha/vazio, em vez de disparar tudo de uma vez) em vez do
/// fan-out sempre-3-em-paralelo de antes. **DuckDuckGo primeiro, sozinho**:
/// na maioria das buscas ele já traz resultado suficiente sozinho, e um só
/// request reduz MUITO a chance de bloqueio anti-bot comparado a martelar
/// as 3 fontes toda hora — só escala pra Brave+Mojeek em paralelo (e faz o
/// merge multi-engine com pontuação por posição, mesma ideia do SearXNG de
/// antes) quando o DuckDuckGo vier fraco/vazio/com erro mesmo após retry.
async fn search_auto(query: &str) -> Result<Vec<SearchResultItem>> {
    let _permit = search_auto_semaphore()
        .acquire()
        .await
        .expect("search_auto_semaphore nunca é fechado");

    let ddg = with_retry(|| search_duckduckgo(query)).await;
    if let Ok(items) = &ddg {
        if items.len() >= MIN_RESULTS {
            return Ok(merge_engine_results(vec![("duckduckgo", items.clone())]));
        }
    }

    // DuckDuckGo sozinho não bastou (fraco, vazio ou falhou mesmo com
    // retry) — escala pras outras 2 fontes em paralelo. O resultado do DDG
    // (mesmo que fraco) ainda entra no merge se tiver trazido algo.
    let (brave, mojeek) = tokio::join!(
        with_retry(|| search_brave_html(query)),
        with_retry(|| search_mojeek(query)),
    );

    let mut engine_results: Vec<(&'static str, Vec<SearchResultItem>)> = Vec::new();
    for (name, result) in [("duckduckgo", ddg), ("brave", brave), ("mojeek", mojeek)] {
        match result {
            Ok(items) if !items.is_empty() => engine_results.push((name, items)),
            Ok(_) => {}
            Err(_e) => {} // uma fonte falhando nao derruba a busca inteira - so contribui menos
        }
    }

    if engine_results.is_empty() {
        return Err(anyhow!(
            t!("todas as fontes de busca falharam (DuckDuckGo, Brave, Mojeek) — tente de novo em instantes")
        ));
    }

    Ok(merge_engine_results(engine_results))
}

/// Combina resultados de varios engines por URL normalizada, somando
/// `1/(posicao+1)` de cada engine que trouxe aquela URL (mesma ideia do
/// `weight / position` do SearXNG) — resultado que aparece em mais de uma
/// fonte, ou bem rankeado numa so, sobe pro topo.
fn merge_engine_results(engine_results: Vec<(&'static str, Vec<SearchResultItem>)>) -> Vec<SearchResultItem> {
    struct Merged {
        item: SearchResultItem,
        score: f64,
    }

    let mut map: HashMap<String, Merged> = HashMap::new();
    for (_engine, items) in engine_results {
        for (i, item) in items.into_iter().enumerate() {
            let key = normalize_url(&item.url);
            let contribution = 1.0 / (i as f64 + 1.0);
            match map.get_mut(&key) {
                Some(existing) => {
                    existing.score += contribution;
                    if item.snippet.len() > existing.item.snippet.len() {
                        existing.item.snippet = item.snippet;
                    }
                    if item.title.len() > existing.item.title.len() {
                        existing.item.title = item.title;
                    }
                }
                None => {
                    map.insert(key, Merged { item, score: contribution });
                }
            }
        }
    }

    let mut merged: Vec<Merged> = map.into_values().collect();
    merged.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    merged.into_iter().take(MERGE_TOP_N).map(|m| m.item).collect()
}

/// Normaliza uma URL pra dedup entre engines: host sem `www.`, sem
/// barra final, sem fragmento, sem parametros de tracking comuns (o mesmo
/// artigo aparece com querystrings diferentes em cada engine).
fn normalize_url(u: &str) -> String {
    const TRACKING_PARAMS: &[&str] = &[
        "utm_source",
        "utm_medium",
        "utm_campaign",
        "utm_term",
        "utm_content",
        "ref",
        "fbclid",
        "gclid",
        "msclkid",
    ];
    let Ok(mut parsed) = url::Url::parse(u) else {
        return u.trim_end_matches('/').to_lowercase();
    };
    parsed.set_fragment(None);
    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| !TRACKING_PARAMS.contains(&k.as_ref()))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        parsed.query_pairs_mut().clear().extend_pairs(&kept);
    }
    let host = parsed
        .host_str()
        .unwrap_or("")
        .strip_prefix("www.")
        .unwrap_or(parsed.host_str().unwrap_or(""))
        .to_lowercase();
    let path = parsed.path().trim_end_matches('/');
    format!("{host}{path}?{}", parsed.query().unwrap_or(""))
}

fn format_results(results: &[SearchResultItem]) -> String {
    if results.is_empty() {
        return "Nenhum resultado encontrado.".to_string();
    }
    results
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let snippet = if r.snippet.chars().count() > 300 {
                format!("{}...", r.snippet.chars().take(300).collect::<String>())
            } else {
                r.snippet.clone()
            };
            format!("{}. {} — {}\n   {}", i + 1, r.title, r.url, snippet)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Busca sem chave nem servidor local: HTML server-side do DuckDuckGo, sem
/// JS — não é uma API oficial, mas é o mesmo caminho keyless que outras
/// ferramentas de agente (ex. plugin `opencode-websearch_duckduckgo`) usam
/// como padrão sem exigir nenhuma conta.
async fn search_duckduckgo(query: &str) -> Result<Vec<SearchResultItem>> {
    let client = http_client();
    let resp = client
        .get("https://html.duckduckgo.com/html/")
        .query(&[("q", query)])
        .header("User-Agent", "Mozilla/5.0 (compatible; Cerne/0.1)")
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| anyhow!(tf!("falha ao buscar no DuckDuckGo: {e}")))?;

    if !resp.status().is_success() {
        return Err(anyhow!(tf!("DuckDuckGo respondeu {}", resp.status())));
    }
    let html = resp
        .text()
        .await
        .map_err(|e| anyhow!(tf!("resposta invalida do DuckDuckGo: {e}")))?;
    Ok(parse_duckduckgo_html(&html))
}

fn parse_duckduckgo_html(html: &str) -> Vec<SearchResultItem> {
    use scraper::{Html, Selector};

    let doc = Html::parse_document(html);
    let result_sel = Selector::parse("div.result").unwrap();
    let title_sel = Selector::parse("a.result__a").unwrap();
    let snippet_sel = Selector::parse(".result__snippet").unwrap();

    let mut out = Vec::new();
    for el in doc.select(&result_sel) {
        // Anuncios patrocinados carregam a classe `result--ad` e apontam pra
        // um redirect de clique (`y.js`) em vez de um `uddg` de verdade —
        // pulados aqui porque a URL final nao e diretamente util pro agente.
        if el
            .value()
            .attr("class")
            .unwrap_or("")
            .split_whitespace()
            .any(|c| c == "result--ad")
        {
            continue;
        }
        let Some(title_el) = el.select(&title_sel).next() else {
            continue;
        };
        let title = title_el.text().collect::<String>().trim().to_string();
        let href = title_el.value().attr("href").unwrap_or_default();
        let url = extract_ddg_target(href).unwrap_or_else(|| href.to_string());
        if url.contains("y.js?") {
            continue;
        }
        let snippet = el
            .select(&snippet_sel)
            .next()
            .map(|s| s.text().collect::<String>())
            .unwrap_or_default()
            .trim()
            .to_string();
        if title.is_empty() || url.is_empty() {
            continue;
        }
        out.push(SearchResultItem { title, url, snippet });
        if out.len() >= MIN_RESULTS.max(10) {
            break;
        }
    }
    out
}

/// O DuckDuckGo envolve todo link de resultado num redirect
/// (`//duckduckgo.com/l/?uddg=<url-encoded>`) — a URL de verdade fica no
/// parametro `uddg`.
fn extract_ddg_target(href: &str) -> Option<String> {
    let full = if let Some(stripped) = href.strip_prefix("//") {
        format!("https://{stripped}")
    } else {
        href.to_string()
    };
    let parsed = url::Url::parse(&full).ok()?;
    parsed
        .query_pairs()
        .find(|(k, _)| k == "uddg")
        .map(|(_, v)| v.to_string())
}

const DESKTOP_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

/// Segunda fonte keyless: a página pública de busca do Brave (não a API
/// paga — essa é `search_brave` mais abaixo). Seletores baseados no engine
/// `brave.py` do SearXNG (XPath `div[contains(@class,'snippet ')]`,
/// título em `.title`, corpo em `.content`) — aqui convertidos pro
/// equivalente em CSS que o `scraper` entende.
async fn search_brave_html(query: &str) -> Result<Vec<SearchResultItem>> {
    let client = http_client();
    let resp = client
        .get("https://search.brave.com/search")
        .query(&[("q", query), ("source", "web")])
        .header("User-Agent", DESKTOP_USER_AGENT)
        .header("Accept-Language", "en-US,en;q=0.9")
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| anyhow!(tf!("falha ao buscar na pagina do Brave: {e}")))?;

    if !resp.status().is_success() {
        return Err(anyhow!(tf!("Brave (pagina publica) respondeu {}", resp.status())));
    }
    let html = resp
        .text()
        .await
        .map_err(|e| anyhow!(tf!("resposta invalida da pagina do Brave: {e}")))?;
    Ok(parse_brave_html(&html))
}

fn parse_brave_html(html: &str) -> Vec<SearchResultItem> {
    use scraper::{Html, Selector};

    let doc = Html::parse_document(html);
    let snippet_sel = Selector::parse("div.snippet").unwrap();
    let link_sel = Selector::parse("a").unwrap();
    let title_sel = Selector::parse(".title").unwrap();
    let content_sel = Selector::parse(".snippet-description, .content").unwrap();

    let mut out = Vec::new();
    for el in doc.select(&snippet_sel) {
        let Some(link) = el.select(&link_sel).next() else {
            continue;
        };
        let url = link.value().attr("href").unwrap_or_default().to_string();
        if !url.starts_with("http") {
            continue;
        }
        let title = el
            .select(&title_sel)
            .next()
            .map(|t| t.text().collect::<String>())
            .unwrap_or_default()
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }
        let snippet = el
            .select(&content_sel)
            .next()
            .map(|s| s.text().collect::<String>())
            .unwrap_or_default()
            .trim()
            .to_string();
        out.push(SearchResultItem { title, url, snippet });
        if out.len() >= 10 {
            break;
        }
    }
    out
}

/// Terceira fonte keyless: Mojeek, um dos poucos motores com índice
/// próprio que ainda tolera bem scraping simples (usado pelo SearXNG via
/// `mojeek.py`) — bom desempate quando DuckDuckGo e Brave concordam menos.
async fn search_mojeek(query: &str) -> Result<Vec<SearchResultItem>> {
    let client = http_client();
    let resp = client
        .get("https://www.mojeek.com/search")
        .query(&[("q", query)])
        .header("User-Agent", DESKTOP_USER_AGENT)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| anyhow!(tf!("falha ao buscar no Mojeek: {e}")))?;

    if !resp.status().is_success() {
        return Err(anyhow!(tf!("Mojeek respondeu {}", resp.status())));
    }
    let html = resp
        .text()
        .await
        .map_err(|e| anyhow!(tf!("resposta invalida do Mojeek: {e}")))?;
    Ok(parse_mojeek_html(&html))
}

fn parse_mojeek_html(html: &str) -> Vec<SearchResultItem> {
    use scraper::{Html, Selector};

    let doc = Html::parse_document(html);
    let li_sel = Selector::parse("ul.results-standard > li").unwrap();
    let link_sel = Selector::parse("a.ob").unwrap();
    let title_sel = Selector::parse("h2 a").unwrap();
    let snippet_sel = Selector::parse("p.s").unwrap();

    let mut out = Vec::new();
    for li in doc.select(&li_sel) {
        let Some(link) = li.select(&link_sel).next() else {
            continue;
        };
        let url = link.value().attr("href").unwrap_or_default().to_string();
        let title = li
            .select(&title_sel)
            .next()
            .map(|t| t.text().collect::<String>())
            .unwrap_or_default()
            .trim()
            .to_string();
        if url.is_empty() || title.is_empty() {
            continue;
        }
        let snippet = li
            .select(&snippet_sel)
            .next()
            .map(|s| s.text().collect::<String>())
            .unwrap_or_default()
            .trim()
            .to_string();
        out.push(SearchResultItem { title, url, snippet });
        if out.len() >= 10 {
            break;
        }
    }
    out
}

#[derive(Debug, Deserialize)]
struct BraveResponse {
    #[serde(default)]
    web: BraveWeb,
}

#[derive(Debug, Deserialize, Default)]
struct BraveWeb {
    #[serde(default)]
    results: Vec<BraveResult>,
}

#[derive(Debug, Deserialize)]
struct BraveResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    description: String,
}

async fn search_brave(query: &str, api_key: &str) -> Result<Vec<SearchResultItem>> {
    let client = http_client();
    let resp = client
        .get("https://api.search.brave.com/res/v1/web/search")
        .query(&[("q", query), ("count", "10")])
        .header("X-Subscription-Token", api_key)
        .header("Accept", "application/json")
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| anyhow!(tf!("falha ao buscar na Brave Search API: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!(tf!("Brave Search API respondeu {status}: {body}")));
    }
    let parsed: BraveResponse = resp
        .json()
        .await
        .map_err(|e| anyhow!(tf!("resposta invalida da Brave Search API: {e}")))?;

    Ok(parsed
        .web
        .results
        .into_iter()
        .map(|r| SearchResultItem {
            title: r.title,
            url: r.url,
            snippet: r.description,
        })
        .collect())
}

#[derive(Debug, serde::Serialize)]
struct TavilyRequest<'a> {
    query: &'a str,
    max_results: u32,
}

#[derive(Debug, Deserialize)]
struct TavilyResponse {
    #[serde(default)]
    results: Vec<TavilyResult>,
}

#[derive(Debug, Deserialize)]
struct TavilyResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    content: String,
}

async fn search_tavily(query: &str, api_key: &str) -> Result<Vec<SearchResultItem>> {
    let client = http_client();
    let resp = client
        .post("https://api.tavily.com/search")
        .bearer_auth(api_key)
        .json(&TavilyRequest {
            query,
            max_results: 10,
        })
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| anyhow!(tf!("falha ao buscar na Tavily: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!(tf!("Tavily respondeu {status}: {body}")));
    }
    let parsed: TavilyResponse = resp
        .json()
        .await
        .map_err(|e| anyhow!(tf!("resposta invalida da Tavily: {e}")))?;

    Ok(parsed
        .results
        .into_iter()
        .map(|r| SearchResultItem {
            title: r.title,
            url: r.url,
            snippet: r.content,
        })
        .collect())
}

#[derive(Debug, Deserialize)]
struct SearxResponse {
    #[serde(default)]
    results: Vec<SearxResult>,
}

#[derive(Debug, Deserialize)]
struct SearxResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    content: String,
}

/// Instância própria de SearXNG — comportamento de antes desta tela
/// existir, preservado pra quem já roda uma (ex: setup com
/// `docker run ... -p 8888:8080`, JSON API habilitada em settings.yml).
async fn search_searxng(query: &str, base_url: &str) -> Result<Vec<SearchResultItem>> {
    let client = http_client();
    let mut results: Vec<SearxResult> = Vec::new();
    let mut page = 1u32;

    while results.len() < MIN_RESULTS && page <= MAX_PAGES {
        let resp = client
            .get(format!("{base_url}/search"))
            .query(&[("q", query), ("format", "json"), ("pageno", &page.to_string())])
            .timeout(std::time::Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| anyhow!(tf!("nao foi possivel contactar o SearXNG em {base_url} (esta rodando?): {e}")))?;

        if !resp.status().is_success() {
            return Err(anyhow!(tf!("SearXNG respondeu {}", resp.status())));
        }
        let parsed: SearxResponse = resp
            .json()
            .await
            .map_err(|e| anyhow!(tf!("resposta do SearXNG invalida: {e}")))?;
        if parsed.results.is_empty() {
            break;
        }
        results.extend(parsed.results);
        page += 1;
    }

    Ok(results
        .into_iter()
        .map(|r| SearchResultItem {
            title: r.title,
            url: r.url,
            snippet: r.content,
        })
        .collect())
}

#[derive(Debug, serde::Serialize)]
struct SerperRequest<'a> {
    q: &'a str,
}

#[derive(Debug, Deserialize)]
struct SerperResponse {
    #[serde(default)]
    organic: Vec<SerperResult>,
}

#[derive(Debug, Deserialize)]
struct SerperResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    link: String,
    #[serde(default)]
    snippet: String,
}

/// Resultados do Google via API (google.serper.dev) — nao e a API oficial do
/// Google, mas retorna o mesmo indice, com um plano gratuito generoso e
/// integracao bem mais simples que o Custom Search oficial (sem precisar
/// configurar um "motor de busca programavel" separado).
async fn search_serper(query: &str, api_key: &str) -> Result<Vec<SearchResultItem>> {
    let client = http_client();
    let resp = client
        .post("https://google.serper.dev/search")
        .header("X-API-KEY", api_key)
        .header("Content-Type", "application/json")
        .json(&SerperRequest { q: query })
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| anyhow!(tf!("falha ao buscar na Serper: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!(tf!("Serper respondeu {status}: {body}")));
    }
    let parsed: SerperResponse = resp
        .json()
        .await
        .map_err(|e| anyhow!(tf!("resposta invalida da Serper: {e}")))?;

    Ok(parsed
        .organic
        .into_iter()
        .map(|r| SearchResultItem {
            title: r.title,
            url: r.link,
            snippet: r.snippet,
        })
        .collect())
}

#[derive(Debug, serde::Serialize)]
struct ExaRequest<'a> {
    query: &'a str,
    #[serde(rename = "numResults")]
    num_results: u32,
    contents: ExaContents,
}

#[derive(Debug, serde::Serialize)]
struct ExaContents {
    text: ExaTextOpts,
}

#[derive(Debug, serde::Serialize)]
struct ExaTextOpts {
    #[serde(rename = "maxCharacters")]
    max_characters: u32,
}

#[derive(Debug, Deserialize)]
struct ExaResponse {
    #[serde(default)]
    results: Vec<ExaResult>,
}

#[derive(Debug, Deserialize)]
struct ExaResult {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    url: String,
    #[serde(default)]
    text: Option<String>,
}

/// Busca "neural"/semantica da Exa (api.exa.ai) — indice voltado pra achar
/// paginas por significado em vez de so por palavra-chave, costuma trazer
/// fontes tecnicas/de nicho melhor que um motor generico. `contents.text`
/// pedido explicitamente porque a resposta padrao da Exa nao inclui trecho
/// nenhum, so titulo/URL/metadados.
async fn search_exa(query: &str, api_key: &str) -> Result<Vec<SearchResultItem>> {
    let client = http_client();
    let resp = client
        .post("https://api.exa.ai/search")
        .header("x-api-key", api_key)
        .json(&ExaRequest {
            query,
            num_results: 10,
            contents: ExaContents {
                text: ExaTextOpts { max_characters: 300 },
            },
        })
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| anyhow!(tf!("falha ao buscar na Exa: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!(tf!("Exa respondeu {status}: {body}")));
    }
    let parsed: ExaResponse = resp
        .json()
        .await
        .map_err(|e| anyhow!(tf!("resposta invalida da Exa: {e}")))?;

    Ok(parsed
        .results
        .into_iter()
        .map(|r| SearchResultItem {
            title: r.title.unwrap_or_default(),
            url: r.url,
            snippet: r.text.unwrap_or_default(),
        })
        .collect())
}

#[derive(Debug, Deserialize)]
struct GoogleCseResponse {
    #[serde(default)]
    items: Vec<GoogleCseResult>,
}

#[derive(Debug, Deserialize)]
struct GoogleCseResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    link: String,
    #[serde(default)]
    snippet: String,
}

/// API oficial do Google (Programmable Search Engine / Custom Search JSON
/// API) — exige uma chave de API E um Search Engine ID ("cx") criado no
/// console do Google (console.cloud.google.com + programmablesearchengine.google.com),
/// mais burocratico de configurar que Serper/Brave/Tavily mas e a fonte
/// oficial pra quem ja tem isso montado.
async fn search_google_cse(query: &str, api_key: &str, cx: &str) -> Result<Vec<SearchResultItem>> {
    let client = http_client();
    let resp = client
        .get("https://www.googleapis.com/customsearch/v1")
        .query(&[("key", api_key), ("cx", cx), ("q", query)])
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| anyhow!(tf!("falha ao buscar no Google Custom Search: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!(tf!("Google Custom Search respondeu {status}: {body}")));
    }
    let parsed: GoogleCseResponse = resp
        .json()
        .await
        .map_err(|e| anyhow!(tf!("resposta invalida do Google Custom Search: {e}")))?;

    Ok(parsed
        .items
        .into_iter()
        .map(|r| SearchResultItem {
            title: r.title,
            url: r.link,
            snippet: r.snippet,
        })
        .collect())
}

#[derive(Debug, Deserialize)]
struct BingResponse {
    #[serde(default)]
    #[serde(rename = "webPages")]
    web_pages: Option<BingWebPages>,
}

#[derive(Debug, Deserialize)]
struct BingWebPages {
    #[serde(default)]
    value: Vec<BingResult>,
}

#[derive(Debug, Deserialize)]
struct BingResult {
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    snippet: String,
}

/// Bing Web Search via Azure AI Search (`Ocp-Apim-Subscription-Key`) —
/// `endpoint` e configuravel porque recursos do Azure ganham um endpoint
/// proprio por regiao/recurso, diferente do dominio fixo da API classica.
async fn search_bing(query: &str, api_key: &str, endpoint: &str) -> Result<Vec<SearchResultItem>> {
    let client = http_client();
    let resp = client
        .get(endpoint)
        .header("Ocp-Apim-Subscription-Key", api_key)
        .query(&[("q", query), ("count", "10")])
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| anyhow!(tf!("falha ao buscar na Bing/Azure Search: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!(tf!("Bing/Azure Search respondeu {status}: {body}")));
    }
    let parsed: BingResponse = resp
        .json()
        .await
        .map_err(|e| anyhow!(tf!("resposta invalida da Bing/Azure Search: {e}")))?;

    Ok(parsed
        .web_pages
        .map(|wp| wp.value)
        .unwrap_or_default()
        .into_iter()
        .map(|r| SearchResultItem {
            title: r.name,
            url: r.url,
            snippet: r.snippet,
        })
        .collect())
}

/// Um pedido HTTP feito por um programa do agente: só à internet pública, como [`fetch`]. Num redirecionamento só o
/// endereço segue adiante, para uma chave no cabeçalho não ir a outro servidor.
pub async fn pedir(url_str: &str, metodo: &str, cabecalhos: &[(String, String)], corpo: Option<&str>) -> Result<(u16, String)> {
    const TETO: usize = 5 * 1024 * 1024;
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(30)).redirect(reqwest::redirect::Policy::none()).build()?;
    let mut url = validate_public_url(url_str).await?;
    let mut pedido = client.request(metodo.to_uppercase().parse()?, url.clone());
    if !cabecalhos.iter().any(|(k, _)| k.eq_ignore_ascii_case("user-agent")) {
        pedido = pedido.header("User-Agent", "Mozilla/5.0 (compatible; Cerne/0.1)");
    }
    for (k, v) in cabecalhos {
        pedido = pedido.header(k, v);
    }
    if let Some(c) = corpo {
        pedido = pedido.body(c.to_string());
    }
    for _ in 0..=MAX_REDIRECTS {
        let mut r = pedido.send().await.map_err(|e| anyhow!(tf!("falha ao buscar {url}: {e}")))?;
        let destino = r.headers().get("location").and_then(|l| l.to_str().ok()).filter(|_| r.status().is_redirection());
        if let Some(destino) = destino {
            url = validate_public_url(url.join(destino)?.as_str()).await?;
            pedido = client.get(url.clone()).header("User-Agent", "Mozilla/5.0 (compatible; Cerne/0.1)");
            continue;
        }
        let mut bytes = Vec::new();
        while let Some(parte) = r.chunk().await? {
            bytes.extend_from_slice(&parte);
            if bytes.len() > TETO {
                return Err(anyhow!(tf!("{url} respondeu mais de 5 MB")));
            }
        }
        return Ok((r.status().as_u16(), crate::encoding::decode(&bytes).0));
    }
    Err(anyhow!(tf!("{url_str} redireciona demais")))
}

/// O texto visível de uma página, sem scripts, menus e rodapé. A URL vem de resultados de busca ou do
/// modelo, então só vale a internet pública. Diferente do Cerne Code: cada redirecionamento passa pela mesma
/// conferência, o que passa do teto nem é baixado, e a página pode não ser UTF-8.
pub async fn fetch(url_str: &str) -> Result<String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut url = validate_public_url(url_str).await?;
    let mut resp = None;
    for _ in 0..=MAX_REDIRECTS {
        let r = client
            .get(url.clone())
            .header("User-Agent", "Mozilla/5.0 (compatible; Cerne/0.1)")
            .send()
            .await
            .map_err(|e| anyhow!(tf!("falha ao buscar {url}: {e}")))?;
        let destino = r.headers().get("location").and_then(|l| l.to_str().ok()).filter(|_| r.status().is_redirection());
        let Some(destino) = destino else {
            resp = Some(r);
            break;
        };
        url = validate_public_url(url.join(destino)?.as_str()).await?;
    }
    let mut resp = resp.ok_or_else(|| anyhow!(tf!("{url_str} redireciona demais")))?;
    if !resp.status().is_success() {
        return Err(anyhow!(tf!("{url_str} respondeu {}", resp.status())));
    }

    let mut bytes = Vec::new();
    while let Some(parte) = resp.chunk().await.map_err(|e| anyhow!(tf!("falha lendo resposta de {url_str}: {e}")))? {
        bytes.extend_from_slice(&parte);
        if bytes.len() >= MAX_PAGE_BYTES {
            bytes.truncate(MAX_PAGE_BYTES);
            break;
        }
    }
    let text = extract_text(&crate::encoding::decode(&bytes).0);
    Ok(if text.chars().count() > 8000 {
        format!("{}\n... [truncado]", text.chars().take(8000).collect::<String>())
    } else {
        text
    })
}

fn extract_text(html: &str) -> String {
    use scraper::{Html, Selector};

    let mut doc = Html::parse_document(html);
    // Detach non-content subtrees first so the later `.text()` walk never
    // sees them, instead of trying to filter text nodes by ancestor after
    // the fact.
    let skip = Selector::parse("script, style, nav, footer, noscript, svg, head").unwrap();
    let skip_ids: Vec<_> = doc.select(&skip).map(|el| el.id()).collect();
    for id in skip_ids {
        if let Some(mut node) = doc.tree.get_mut(id) {
            node.detach();
        }
    }

    let body_sel = Selector::parse("body").unwrap();
    let text = doc
        .select(&body_sel)
        .next()
        .map(|el| el.text().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();

    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

async fn validate_public_url(url_str: &str) -> Result<url::Url> {
    let parsed = url::Url::parse(url_str).map_err(|e| anyhow!(tf!("URL invalida: {e}")))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(anyhow!(t!("apenas URLs http/https sao permitidas")));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow!(t!("URL sem host")))?
        .to_string();
    if host.eq_ignore_ascii_case("localhost") {
        return Err(anyhow!(t!("acesso a localhost bloqueado")));
    }
    let port = parsed.port_or_known_default().unwrap_or(80);

    let addrs = tokio::net::lookup_host((host.trim_matches(['[', ']']), port))
        .await
        .map_err(|e| anyhow!(tf!("nao foi possivel resolver {host}: {e}")))?;

    let mut any = false;
    for addr in addrs {
        any = true;
        if is_blocked_ip(addr.ip()) {
            return Err(anyhow!(
                tf!("{host} resolve para um endereco de rede interno/privado — bloqueado por seguranca"
            )));
        }
    }
    if !any {
        return Err(anyhow!(tf!("{host} nao resolveu para nenhum endereco")));
    }

    Ok(parsed)
}

fn is_blocked_ip(ip: IpAddr) -> bool {
    // `::ffff:127.0.0.1` é o próprio 127.0.0.1
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_unspecified()
                || v4.is_documentation()
        }
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.is_unspecified() || v6.is_unicast_link_local() || (v6.segments()[0] & 0xfe00) == 0xfc00
            // fc00::/7 unique-local
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn with_retry_succeeds_on_second_attempt_after_first_error() {
        let attempts = AtomicUsize::new(0);
        let result = with_retry(|| {
            let n = attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                if n == 0 {
                    Err(anyhow!("falha transiente simulada"))
                } else {
                    Ok(vec![SearchResultItem {
                        title: "ok".to_string(),
                        url: "https://example.com".to_string(),
                        snippet: "s".to_string(),
                    }])
                }
            }
        })
        .await;
        assert!(result.is_ok());
        assert_eq!(attempts.load(Ordering::SeqCst), 2, "deveria ter tentado 2 vezes");
    }

    #[tokio::test]
    async fn with_retry_gives_up_after_two_failures_returning_first_error() {
        let attempts = AtomicUsize::new(0);
        let result = with_retry(|| {
            attempts.fetch_add(1, Ordering::SeqCst);
            async move { Err::<Vec<SearchResultItem>, _>(anyhow!("falha permanente")) }
        })
        .await;
        assert!(result.is_err());
        assert_eq!(attempts.load(Ordering::SeqCst), 2, "deveria ter tentado exatamente 2 vezes, sem 3a tentativa");
    }

    #[tokio::test]
    async fn with_retry_does_not_retry_on_ok_even_if_empty() {
        // Resultado vazio (Ok(vec![])) e um resultado valido, so fraco - nao
        // e a mesma coisa que falha de rede, entao nao deveria disparar retry.
        let attempts = AtomicUsize::new(0);
        let result = with_retry(|| {
            attempts.fetch_add(1, Ordering::SeqCst);
            async move { Ok::<Vec<SearchResultItem>, anyhow::Error>(vec![]) }
        })
        .await;
        assert!(result.unwrap().is_empty());
        assert_eq!(attempts.load(Ordering::SeqCst), 1, "Ok vazio nao deveria disparar retry");
    }

    /// Pela internet: `cargo test -- --ignored busca_de_verdade`.
    #[tokio::test]
    #[ignore = "usa a internet"]
    async fn busca_de_verdade() {
        let b = Busca::default();
        let duas = ["rust programming language".to_string(), "python programming language".to_string()];
        let out = b.muitas(None, &duas).await.unwrap();
        println!("{out}");
        assert!(out.contains("Resultados para \"rust programming language\"") && out.contains("http"));
        assert!(fetch("https://example.com").await.unwrap().to_lowercase().contains("example"));
        fetch("http://www.rust-lang.org").await.expect("não seguiu o redirecionamento");
    }

    #[tokio::test]
    async fn searxng_formata_e_junta_as_buscas() {
        let r = |t: &str| (200, json!({"results": (0..8).map(|i| json!({"title": format!("{t}{i}"), "url": format!("https://a.b/{t}{i}"), "content": "ação"})).collect::<Vec<_>>()}));
        let (base, fio) = crate::provedor::imagem::testes::api(vec![r("x"), r("y"), (500, json!({}))]);
        let b = Busca { provider: Buscador::Searxng, searxng_url: base, ..Default::default() };
        let uma = b.muitas(None, &["a b".into()]).await.unwrap();
        assert!(uma.starts_with("1. x0 — https://a.b/x0\n   ação") && uma.contains("8. x7"), "{uma}");
        // uma busca que falha não derruba a outra
        let duas = b.muitas(None, &["c".into(), "d".into()]).await.unwrap();
        assert!(duas.contains("### Resultados para \"c\"") && duas.contains("busca falhou") && duas.contains("y0"), "{duas}");
        assert!(fio.join().unwrap()[0].contains("q=a+b&format=json"));
    }

    #[tokio::test]
    async fn sem_chave_diz_onde_por() {
        for provider in PRECISAM_DE_CHAVE {
            let b = Busca { provider, google_cse_id: "x".into(), ..Default::default() };
            assert!(b.muitas(None, &["a".into()]).await.unwrap_err().to_string().contains("em Configurações, aba Pesquisa"));
        }
    }

    #[test]
    fn le_a_escolha_do_cerne_code() {
        let b: Busca = serde_json::from_str(r#"{"provider":"exa"}"#).unwrap();
        assert!(b.provider == Buscador::Exa && b.searxng_url == "http://127.0.0.1:8888" && b.bing_endpoint.starts_with("https://"));
        assert_eq!(b.provider.cofre(), Some("search_exa_api_key"));
        assert_eq!(serde_json::to_value(Buscador::GoogleCse).unwrap(), "google_cse");
    }

    #[test]
    fn parse_duckduckgo_html_extracts_title_url_and_unwraps_redirect() {
        let html = r#"<div class="result results_links results_links_deep web-result">
  <div class="result__body">
    <a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.rust%2Dlang.org%2F&amp;rut=abc">Rust Programming Language</a>
    <a class="result__snippet">A language empowering everyone to build reliable software.</a>
  </div>
</div>"#;
        let results = parse_duckduckgo_html(html);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Rust Programming Language");
        assert_eq!(results[0].url, "https://www.rust-lang.org/");
        assert!(results[0].snippet.contains("empowering"));
    }

    #[test]
    fn parse_duckduckgo_html_handles_no_results() {
        assert!(parse_duckduckgo_html("<html><body>sem resultados</body></html>").is_empty());
    }

    #[test]
    fn parse_brave_html_extracts_title_url_and_snippet() {
        let html = r#"<div class="snippet fdb" data-type="web">
    <a href="https://www.rust-lang.org/">
        <div class="title">Rust Programming Language</div>
    </a>
    <div class="content">A language empowering everyone to build reliable software.</div>
</div>"#;
        let results = parse_brave_html(html);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Rust Programming Language");
        assert_eq!(results[0].url, "https://www.rust-lang.org/");
        assert!(results[0].snippet.contains("empowering"));
    }

    #[test]
    fn parse_mojeek_html_extracts_title_url_and_snippet() {
        let html = r#"<ul class="results-standard">
  <li>
    <a class="ob" href="https://www.rust-lang.org/"></a>
    <h2><a href="https://www.rust-lang.org/">Rust Programming Language</a></h2>
    <p class="s">A language empowering everyone to build reliable software.</p>
  </li>
</ul>"#;
        let results = parse_mojeek_html(html);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Rust Programming Language");
        assert_eq!(results[0].url, "https://www.rust-lang.org/");
        assert!(results[0].snippet.contains("empowering"));
    }

    #[test]
    fn normalize_url_strips_www_trailing_slash_and_tracking_params() {
        assert_eq!(
            normalize_url("https://www.example.com/page/?utm_source=x&id=42"),
            normalize_url("http://example.com/page?id=42"),
        );
    }

    #[test]
    fn merge_engine_results_deduplicates_and_ranks_by_combined_score() {
        let item = |title: &str, url: &str| SearchResultItem {
            title: title.to_string(),
            url: url.to_string(),
            snippet: "s".to_string(),
        };
        // "rust-lang.org" aparece em 1o lugar no DDG e 2o no Brave - deve
        // ficar acima de algo que so uma fonte trouxe.
        let engine_results = vec![
            ("duckduckgo", vec![item("Rust", "https://www.rust-lang.org/"), item("Other", "https://example.com/other")]),
            ("brave", vec![item("Other2", "https://example.com/other2"), item("Rust lang", "https://rust-lang.org/")]),
        ];
        let merged = merge_engine_results(engine_results);
        assert_eq!(merged[0].url, "https://www.rust-lang.org/");
        assert_eq!(merged.len(), 3, "rust-lang.org duplicado deveria virar 1 resultado so");
    }

    #[tokio::test]
    async fn fetch_blocks_private_targets() {
        for url in [
            "http://127.0.0.1:8888/",
            "http://localhost/",
            "http://192.168.1.1/",
            "http://[::ffff:127.0.0.1]/",
            "http://[fe80::1]/",
        ] {
            let err = fetch(url).await.unwrap_err();
            assert!(err.to_string().contains("bloqueado") || err.to_string().contains("localhost"));
        }
    }
}
