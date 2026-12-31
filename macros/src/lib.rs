//! Os textos da tela nos quatro idiomas, escolhidos na compilação: a chave é o texto em português, que fica no código, e as
//! traduções estão em `idiomas/*.json`. Faltou uma, ou ela perdeu um `{campo}`, o app não compila.

use std::collections::HashMap;
use std::sync::OnceLock;

use proc_macro::{Delimiter, Group, Literal, TokenStream, TokenTree};

/// Na ordem de `Lingua`, depois do português.
const ARQUIVOS: [&str; 3] = ["en", "es", "zh"];

fn traducoes() -> &'static [HashMap<String, String>; 3] {
    static T: OnceLock<[HashMap<String, String>; 3]> = OnceLock::new();
    T.get_or_init(|| {
        let pasta = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("idiomas");
        ARQUIVOS.map(|a| {
            let arquivo = pasta.join(format!("{a}.json"));
            let texto = std::fs::read_to_string(&arquivo).unwrap_or_else(|e| panic!("{}: {e}", arquivo.display()));
            serde_json::from_str(&texto).unwrap_or_else(|e| panic!("{}: {e}", arquivo.display()))
        })
    })
}

/// `t!("texto")`: um `&'static str` no idioma da tela.
#[proc_macro]
pub fn t(entrada: TokenStream) -> TokenStream {
    let (_, todos, _) = ler(entrada);
    escolher(todos.map(|t| TokenTree::from(Literal::string(&t)).into()))
}

/// `tf!("texto {campo}", ...)`: como `format!`, no idioma da tela.
#[proc_macro]
pub fn tf(entrada: TokenStream) -> TokenStream {
    let onde = entrada.clone().into_iter().next().map(|t| t.span());
    let (chave, todos, resto) = ler(entrada);
    let certos = campos(&todos[0]);
    for (t, arquivo) in todos[1..].iter().zip(ARQUIVOS) {
        if campos(t) != certos {
            return erro(&format!("{arquivo}.json: os campos de “{chave}” não batem com os da tradução"));
        }
    }
    escolher(todos.map(|t| {
        // no lugar do texto original, para o `{campo}` achar a variável de lá
        let mut molde = Literal::string(&t);
        molde.set_span(onde.unwrap());
        let dentro = [TokenStream::from(TokenTree::from(molde)), resto.clone()].into_iter().collect();
        let mut f: TokenStream = "::std::format!".parse().unwrap();
        f.extend([TokenTree::from(Group::new(Delimiter::Parenthesis, dentro))]);
        f
    }))
}

/// `fixo!("texto")`: os quatro juntos, para uma tabela `const`. O `.t()` escolhe.
#[proc_macro]
pub fn fixo(entrada: TokenStream) -> TokenStream {
    let (_, todos, _) = ler(entrada);
    let [a, b, c, d] = todos.map(|t| Literal::string(&t));
    format!("crate::lingua::Texto([{a}, {b}, {c}, {d}])").parse().unwrap()
}

fn escolher(todos: [TokenStream; 4]) -> TokenStream {
    let mut bracos = TokenStream::new();
    for (qual, t) in ["Portugues", "Ingles", "Espanhol", "Chines"].into_iter().zip(todos) {
        bracos.extend(format!("crate::lingua::Lingua::{qual} =>").parse::<TokenStream>().unwrap());
        bracos.extend(t);
        bracos.extend(",".parse::<TokenStream>().unwrap());
    }
    let mut m: TokenStream = "match crate::lingua::atual()".parse().unwrap();
    m.extend([TokenTree::from(Group::new(Delimiter::Brace, bracos))]);
    TokenTree::from(Group::new(Delimiter::Parenthesis, m)).into()
}

fn erro(porque: &str) -> TokenStream {
    format!("::std::compile_error!({})", Literal::string(porque)).parse().unwrap()
}

/// O texto em português, os quatro textos e o que vem depois dele.
fn ler(entrada: TokenStream) -> (String, [String; 4], TokenStream) {
    let mut partes = entrada.into_iter();
    let chave = match partes.next() {
        Some(TokenTree::Literal(l)) => valor(&l.to_string()),
        outro => panic!("esperava um texto entre aspas, e veio {outro:?}"),
    };
    let [en, es, zh] = [0, 1, 2].map(|i| traducoes()[i].get(&chave).cloned().unwrap_or_else(|| panic!("falta em idiomas/{}.json: “{chave}”", ARQUIVOS[i])));
    (chave.clone(), [chave, en, es, zh], partes.collect())
}

/// Os `{campos}` do molde, em ordem alfabética: a tradução pode trocá-los de lugar.
fn campos(molde: &str) -> Vec<String> {
    let t = molde.replace("{{", "").replace("}}", "");
    let mut v: Vec<String> = t.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(c, _)| c.to_string()).collect();
    // `{1} {0}` vale por `{} {}`
    for c in &mut v {
        let numero = c.chars().take_while(char::is_ascii_digit).count();
        c.drain(..numero);
    }
    v.sort();
    v
}

/// O que o texto entre aspas quer dizer.
fn valor(literal: &str) -> String {
    let dentro = literal.strip_prefix('"').and_then(|l| l.strip_suffix('"')).expect("esperava um texto entre aspas comuns");
    let (mut saida, mut letras) = (String::new(), dentro.chars().peekable());
    while let Some(c) = letras.next() {
        if c != '\\' {
            saida.push(c);
            continue;
        }
        match letras.next() {
            Some('n') => saida.push('\n'),
            Some('t') => saida.push('\t'),
            Some('\n') => while letras.next_if(|c| c.is_whitespace()).is_some() {},
            Some(c @ ('"' | '\\' | '\'')) => saida.push(c),
            outro => panic!("não sei ler \\{outro:?} em {literal}"),
        }
    }
    saida
}
