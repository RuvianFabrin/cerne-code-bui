//! Markdown das mensagens: vira uma árvore uma vez, ao carregar a mensagem, e elementos do BUI a cada desenho.

use blenderui::prelude::*;
use crate::colorir::{self, Cor};
use crate::lingua::t;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marca {
    Paragrafo,
    Titulo(u8),
    Citacao,
    Lista,
    Item,
    Forte,
    Enfase,
    Riscado,
    Tabela,
    Linha,
    Cabeca,
    Celula,
    /// HTML solto: aparece como foi escrito.
    Html,
    /// Agrupa os filhos sem mudar o visual (o que não tem tratamento próprio).
    Grupo,
}

#[derive(Clone, Debug, PartialEq)]
pub enum No {
    Texto(String),
    Codigo(String),
    /// `partes`: o código dividido por cor.
    Bloco { linguagem: String, codigo: String, partes: Vec<(Cor, String)> },
    ListaNumerada(u64, Vec<No>),
    Link(String, Vec<No>),
    Quebra,
    Regua,
    El(Marca, Vec<No>),
}

pub fn ler(texto: &str) -> Vec<No> {
    let opcoes = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut pilha: Vec<(Option<Tag<'_>>, Vec<No>)> = vec![(None, Vec::new())];
    let mut na_cabeca = false;
    for evento in Parser::new_ext(texto, opcoes) {
        let no = match evento {
            Event::Start(tag) => {
                na_cabeca |= matches!(tag, Tag::TableHead);
                pilha.push((Some(tag), Vec::new()));
                continue;
            }
            Event::End(_) => {
                let Some((Some(tag), filhos)) = pilha.pop() else { continue };
                if matches!(tag, Tag::TableHead) {
                    na_cabeca = false;
                }
                fechar(tag, filhos, na_cabeca)
            }
            // HTML da mensagem aparece como texto: nada dela é interpretado
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => No::Texto(t.into_string()),
            Event::Code(t) => No::Codigo(t.into_string()),
            // como no Cerne Code: uma quebra simples também quebra a linha
            Event::SoftBreak | Event::HardBreak => No::Quebra,
            Event::Rule => No::Regua,
            Event::TaskListMarker(feito) => No::Texto(if feito { "[x] " } else { "[ ] " }.into()),
            _ => continue,
        };
        if let Some((_, irmaos)) = pilha.last_mut() {
            match (irmaos.last_mut(), no) {
                (Some(No::Texto(a)), No::Texto(b)) => a.push_str(&b),
                (_, no) => irmaos.push(no),
            }
        }
    }
    let mut nos = pilha.swap_remove(0).1;
    ligar(&mut nos);
    nos
}

/// Endereços soltos no texto viram links, como no Cerne Code.
fn ligar(nos: &mut Vec<No>) {
    let mut novos = Vec::with_capacity(nos.len());
    for mut n in nos.drain(..) {
        match &mut n {
            No::Texto(t) if t.contains("http") => {
                let mut resto = t.as_str();
                while let Some(i) = ["https://", "http://"].iter().filter_map(|p| resto.find(p)).min() {
                    let fim = resto[i..].find(|c: char| c.is_whitespace() || "<>\"`|".contains(c)).map_or(resto.len(), |f| i + f);
                    let url = &resto[i..fim];
                    let abre = url.contains('(');
                    // a pontuação do fim é da frase
                    let url = url.trim_end_matches(|c: char| ".,;:!?'*]".contains(c) || (c == ')' && !abre));
                    if i > 0 {
                        novos.push(No::Texto(resto[..i].into()));
                    }
                    novos.push(No::Link(url.into(), vec![No::Texto(url.into())]));
                    resto = &resto[i + url.len()..];
                }
                if !resto.is_empty() {
                    novos.push(No::Texto(resto.into()));
                }
                continue;
            }
            No::ListaNumerada(_, f) => ligar(f),
            // o HTML solto fica como foi escrito
            No::El(m, f) if *m != Marca::Html => ligar(f),
            _ => {}
        }
        novos.push(n);
    }
    *nos = novos;
}

fn bloco(linguagem: String, codigo: String) -> No {
    No::Bloco { partes: colorir::partes(&linguagem, &codigo), linguagem, codigo }
}

fn fechar(tag: Tag<'_>, filhos: Vec<No>, na_cabeca: bool) -> No {
    let marca = match tag {
        Tag::CodeBlock(tipo) => {
            let linguagem = match tipo {
                CodeBlockKind::Fenced(l) => l.split_whitespace().next().unwrap_or_default().to_string(),
                CodeBlockKind::Indented => String::new(),
            };
            let codigo: String = filhos.iter().map(|n| if let No::Texto(t) = n { t.as_str() } else { "" }).collect();
            return bloco(linguagem, codigo.trim_end().replace('\t', "    "));
        }
        Tag::List(Some(inicio)) => return No::ListaNumerada(inicio, filhos),
        Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => return No::Link(dest_url.into_string(), filhos),
        Tag::Paragraph => Marca::Paragrafo,
        Tag::Heading { level, .. } => Marca::Titulo(match level {
            HeadingLevel::H1 => 1,
            HeadingLevel::H2 => 2,
            HeadingLevel::H3 => 3,
            _ => 4,
        }),
        Tag::BlockQuote(_) => Marca::Citacao,
        Tag::HtmlBlock => Marca::Html,
        Tag::List(None) => Marca::Lista,
        Tag::Item => Marca::Item,
        Tag::Strong => Marca::Forte,
        Tag::Emphasis => Marca::Enfase,
        Tag::Strikethrough => Marca::Riscado,
        Tag::Table(_) => Marca::Tabela,
        Tag::TableHead | Tag::TableRow => Marca::Linha,
        Tag::TableCell if na_cabeca => Marca::Cabeca,
        Tag::TableCell => Marca::Celula,
        _ => Marca::Grupo,
    };
    No::El(marca, filhos)
}

thread_local! {
    /// O último código copiado: o botão dele mostra que deu certo.
    static COPIADO: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// As distâncias são as do Cerne Code (`MarkdownContent.vue`), em `em`: acompanham o tamanho da letra.
/// Cada bloco só tem margem em cima, então o primeiro e o último encostam na borda da mensagem.
pub fn desenhar(nos: &[No]) -> Vec<AnyElement> {
    blocos(nos, false)
}

fn blocos(nos: &[No], no_item: bool) -> Vec<AnyElement> {
    let mut antes = None;
    nos.iter()
        .map(|n| {
            let topo = antes.map_or(0.0, |a| distancia(a, n, no_item));
            antes = Some(n);
            no(n, topo)
        })
        .collect()
}

/// O tamanho de um título, em relação ao texto.
fn tamanho(nivel: u8) -> f32 {
    match nivel {
        1 => 2.0,
        2 => 1.5,
        3 => 1.25,
        _ => 1.125,
    }
}

fn distancia(antes: &No, n: &No, no_item: bool) -> f32 {
    let lista = |n: &No| matches!(n, No::ListaNumerada(..) | No::El(Marca::Lista, _));
    match (antes, n) {
        // em relação à letra do próprio título
        (_, No::El(Marca::Titulo(_), _)) => 1.25,
        (No::El(Marca::Titulo(t), _), _) => 0.5 * tamanho(*t),
        (_, No::El(Marca::Item, _)) => 0.25,
        (No::Regua, _) | (_, No::Regua) => 1.0,
        (_, n) if no_item && lista(n) => 0.25,
        (_, No::El(Marca::Paragrafo, _)) if no_item => 0.5,
        _ => 0.75,
    }
}

fn no(n: &No, topo: f32) -> AnyElement {
    let margem = format!("margin: {topo}em 0 0");
    match n {
        No::Texto(t) => t.clone().into_any_element(),
        No::Codigo(t) => code().style("background-color: var(--codigo); border: 1px solid var(--borda); border-radius: 4px; padding: 0 5px; font-size: 0.9em").child(t.clone()).into_any_element(),
        No::Bloco { linguagem, codigo, partes } => {
            let copiado = COPIADO.with_borrow(|c| c == codigo);
            let texto = codigo.clone();
            let copiar = div().cursor_pointer().attr("role", "button").style("font-weight: 600; user-select: none").style(if copiado { "color: var(--verde)" } else { "color: var(--suave)" })
                .child(if copiado { t!("Copiado") } else { t!("Copiar") })
                .on_click(move |_, w, _| {
                    w.write_clipboard(&texto);
                    COPIADO.set(texto.clone());
                    w.refresh();
                });
            div().style(margem).style("background-color: var(--codigo); border: 1px solid var(--borda); border-radius: 8px; padding: 8px 16px 14px")
                .child(div().flex().items_center().style("color: var(--suave); font-size: 12px; line-height: 18px; margin-bottom: 6px").child(div().flex_1().child(linguagem.clone())).child(copiar))
                .child(div().style(MONO).style("font-size: 0.9em; line-height: 1.6").children(partes.iter().map(|(cor, t)| match cor.estilo() {
                    Some(e) => span().style(e).child(t.clone()).into_any_element(),
                    None => t.clone().into_any_element(),
                })))
                .into_any_element()
        }
        No::ListaNumerada(inicio, f) => ol().attr("start", inicio.to_string()).style(margem).style("padding-left: 1.5em").children(blocos(f, true)).into_any_element(),
        No::Link(url, f) => {
            let destino = url.clone();
            a().style("color: var(--acento)").href(url.clone()).on_click(move |_, _, _| abrir_link(&destino)).children(blocos(f, false)).into_any_element()
        }
        No::Quebra => br().into_any_element(),
        No::Regua => hr().style(margem).style("border-top: 1px solid var(--borda)").into_any_element(),
        No::El(marca, f) => {
            let base = match marca {
                Marca::Paragrafo => p().style(margem),
                Marca::Titulo(t) => match t {
                    1 => h1(),
                    2 => h2(),
                    3 => h3(),
                    _ => h4(),
                }
                .style(margem).style(format!("font-size: {}em; line-height: 1.25; font-weight: 700", tamanho(*t))),
                Marca::Citacao => blockquote().style(margem).style("border-left: 3px solid var(--borda); padding: 0.25em 0.75em; color: var(--suave)"),
                Marca::Lista => ul().style(margem).style("padding-left: 1.5em"),
                Marca::Item => li().style(margem).style("padding-left: 0.125em"),
                Marca::Forte => b(),
                Marca::Enfase => i(),
                Marca::Riscado => s().style("color: var(--suave)"),
                Marca::Tabela => table().style(margem).style("border-collapse: collapse; font-size: 0.93em; line-height: 1.5"),
                Marca::Linha => tr(),
                Marca::Cabeca => th().style("text-align: left; padding: 8px 12px; background-color: var(--cartao); border: 1px solid var(--borda)"),
                Marca::Celula => td().style("padding: 8px 12px; border: 1px solid var(--borda)"),
                Marca::Html => div().style(margem).style("white-space: pre-wrap; overflow-wrap: anywhere"),
                Marca::Grupo => span(),
            };
            base.children(blocos(f, *marca == Marca::Item)).into_any_element()
        }
    }
}

/// Texto que mantém espaços e quebras, sem passar da largura.
pub const MONO: &str = "font-family: monospace; white-space: pre-wrap; overflow-wrap: anywhere";

/// Abre no navegador do sistema. Só http(s): o endereço vem do modelo.
fn abrir_link(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        abrir_fora(url.as_ref());
    }
}

/// Abre no programa padrão do sistema. Nos testes não: o clique de um teste não pode mexer na tela do usuário.
pub fn abrir_fora(o_que: &std::path::Path) {
    if cfg!(test) {
        return;
    }
    if let Err(e) = open::that_detached(o_que) {
        eprintln!("abrindo {}: {e}", o_que.display());
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn texto(s: &str) -> No {
        No::Texto(s.into())
    }

    #[test]
    fn le_os_elementos_que_o_modelo_usa() {
        let nos = ler("## Título\n\n- **ok** e `go test`\n\n```rust\nfn a() {\n\tb();\n}\n```\n\n| A |\n|---|\n| ç |\n");
        assert_eq!(nos[0], No::El(Marca::Titulo(2), vec![texto("Título")]));
        let No::El(Marca::Lista, itens) = &nos[1] else { panic!("{nos:?}") };
        assert_eq!(itens[0], No::El(Marca::Item, vec![No::El(Marca::Forte, vec![texto("ok")]), texto(" e "), No::Codigo("go test".into())]));
        assert_eq!(nos[2], bloco("rust".into(), "fn a() {\n    b();\n}".into()));
        let No::El(Marca::Tabela, linhas) = &nos[3] else { panic!("{nos:?}") };
        assert_eq!(linhas[0], No::El(Marca::Linha, vec![No::El(Marca::Cabeca, vec![texto("A")])]));
        assert_eq!(linhas[1], No::El(Marca::Linha, vec![No::El(Marca::Celula, vec![texto("ç")])]));
    }

    #[test]
    fn html_vira_texto_e_bloco_aberto_nao_perde_conteudo() {
        assert_eq!(ler("a <b>x"), [No::El(Marca::Paragrafo, vec![texto("a <b>x")])]);
        assert_eq!(ler("<a>\n  <b/>\n</a>"), [No::El(Marca::Html, vec![texto("<a>\n  <b/>\n</a>")])]);
        assert_eq!(ler("um\ndois"), [No::El(Marca::Paragrafo, vec![texto("um"), No::Quebra, texto("dois")])]);
        assert_eq!(ler("```\nmeio"), [bloco(String::new(), "meio".into())]);
    }

    #[test]
    fn endereco_solto_vira_link_sem_a_pontuacao() {
        let link = |u: &str| No::Link(u.into(), vec![texto(u)]);
        assert_eq!(ler("veja (https://a.com/x_y). Ou http://b.org/c_(d)!"), [No::El(Marca::Paragrafo, vec![texto("veja ("), link("https://a.com/x_y"), texto("). Ou "), link("http://b.org/c_(d)"), texto("!")])]);
        assert_eq!(ler("[a](https://a.com) `https://b.com`"), [No::El(Marca::Paragrafo, vec![No::Link("https://a.com".into(), vec![texto("a")]), texto(" "), No::Codigo("https://b.com".into())])]);
    }
}
