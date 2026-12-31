//! Cores dos blocos de código. Um analisador só para todas as linguagens: basta para ler, não para compilar.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cor {
    Normal,
    Palavra,
    Texto,
    Comentario,
    Numero,
    Funcao,
    Atributo,
    Mais,
    Menos,
}

impl Cor {
    pub fn estilo(self) -> Option<&'static str> {
        Some(match self {
            Self::Normal => return None,
            Self::Palavra => "color: var(--roxo)",
            Self::Texto | Self::Mais => "color: var(--verde)",
            Self::Comentario => "color: var(--suave); font-style: italic",
            Self::Numero => "color: var(--ambar)",
            Self::Funcao => "color: var(--azul)",
            Self::Atributo => "color: var(--ciano)",
            Self::Menos => "color: var(--vermelho)",
        })
    }
}

const PALAVRAS: &str = " abstract and as assert async await begin bool boolean break byte case catch char class const constructor \
continue crate declare def default defer del delete do done double dyn elif else elseif elsif end enum esac except export extends \
extern false fi final finally float fn for foreach from func function global go goto if impl implements import in inout instanceof int \
interface internal is lambda let local long loop map match mod module move mut namespace new nil None nonlocal not null nullptr object \
of operator or override package pass priv private protected protocol pub public raise range readonly ref require return select self Self \
short signed sizeof static str string struct super suspend switch template then this throw throws trait true True False try type typedef \
typeof typename undefined union unsafe unsigned until use using val var virtual void volatile when where while with yield echo export \
source sudo cd set unset ";
const SQL: &str = " add all alter and as asc begin between by case check column commit constraint create cross database default delete desc \
distinct drop else end exists foreign from full group having if in index inner insert into is join key left like limit not null offset on \
or order outer primary references replace returning right rollback select set table then transaction trigger union unique update using \
values view when where with integer text varchar int boolean real blob ";

/// Como a linguagem marca um comentário até o fim da linha. `None`: não a conheço.
fn comentario(linguagem: &str) -> Option<&'static str> {
    Some(match linguagem {
        "bash" | "sh" | "shell" | "zsh" | "fish" | "console" | "python" | "py" | "ruby" | "rb" | "yaml" | "yml" | "toml" | "ini" | "dockerfile" | "makefile" | "perl" | "r" => "#",
        "rust" | "rs" | "js" | "javascript" | "jsx" | "ts" | "typescript" | "tsx" | "java" | "c" | "h" | "cpp" | "c++" | "cs" | "csharp" | "go" | "kotlin" | "kt" | "swift"
        | "scala" | "php" | "css" | "scss" | "json" | "jsonc" | "dart" | "zig" => "//",
        "sql" | "sqlite" | "postgresql" | "lua" | "haskell" => "--",
        "html" | "xml" | "svg" | "vue" => "",
        _ => return None,
    })
}

pub fn partes(linguagem: &str, codigo: &str) -> Vec<(Cor, String)> {
    let l = linguagem.to_lowercase();
    let mut saida: Vec<(Cor, String)> = Vec::new();
    if l == "diff" || l == "patch" {
        for linha in codigo.split_inclusive('\n') {
            let cor = match linha.as_bytes().first() {
                Some(b'+') => Cor::Mais,
                Some(b'-') => Cor::Menos,
                Some(b'@') => Cor::Palavra,
                _ => Cor::Normal,
            };
            por(&mut saida, cor, linha);
        }
        return saida;
    }
    let Some(comentario) = comentario(&l) else { return vec![(Cor::Normal, codigo.into())] };
    let (marcacao, sql, css) = (comentario.is_empty(), matches!(l.as_str(), "sql" | "sqlite" | "postgresql"), matches!(l.as_str(), "css" | "scss"));
    let dados = matches!(l.as_str(), "json" | "jsonc" | "yaml" | "yml" | "toml" | "ini");
    let mut i = 0;
    while let Some(c) = codigo[i..].chars().next() {
        let resto = &codigo[i..];
        let antes = codigo[..i].chars().next_back();
        let inicio_de_palavra = antes.is_none_or(char::is_whitespace);
        let (cor, n) = if !marcacao && resto.starts_with(comentario) && !css && (comentario != "#" || inicio_de_palavra) {
            (Cor::Comentario, resto.find('\n').unwrap_or(resto.len()))
        } else if comentario == "//" && resto.starts_with("/*") {
            (Cor::Comentario, resto.find("*/").map_or(resto.len(), |f| f + 2))
        } else if marcacao && resto.starts_with("<!--") {
            (Cor::Comentario, resto.find("-->").map_or(resto.len(), |f| f + 3))
        } else if resto.starts_with("\"\"\"") {
            (Cor::Texto, resto[3..].find("\"\"\"").map_or(resto.len(), |f| f + 6))
        } else if let ('"' | '\'' | '`', Some(n)) = (c, aspas(resto, c, matches!(l.as_str(), "rust" | "rs"))) {
            (if dados && resto[n..].trim_start().starts_with(':') { Cor::Atributo } else { Cor::Texto }, n)
        } else if marcacao && c == '<' {
            let nome = resto[1..].trim_start_matches('/');
            let pula = resto.len() - nome.len();
            let fim = nome.find(|c: char| !c.is_alphanumeric() && c != '-').unwrap_or(nome.len());
            (if fim > 0 { Cor::Palavra } else { Cor::Normal }, pula + fim)
        } else if c.is_ascii_digit() {
            (Cor::Numero, resto.find(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '_').unwrap_or(resto.len()))
        } else if c.is_alphabetic() || c == '_' {
            let n = resto.find(|c: char| !c.is_alphanumeric() && c != '_' && !(css && c == '-')).unwrap_or(resto.len());
            let (palavra, depois) = resto.split_at(n);
            let conhecida = if sql { SQL.contains(&format!(" {} ", palavra.to_lowercase())) } else { !marcacao && !css && PALAVRAS.contains(&format!(" {palavra} ")) };
            let cor = if (css || dados) && depois.trim_start().starts_with([':', '=']) || marcacao && depois.starts_with('=') {
                Cor::Atributo
            } else if conhecida {
                Cor::Palavra
            } else if depois.starts_with('(') || depois.starts_with("!(") {
                Cor::Funcao
            } else {
                Cor::Normal
            };
            (cor, n)
        } else {
            (Cor::Normal, c.len_utf8())
        };
        por(&mut saida, cor, &resto[..n]);
        i += n;
    }
    saida
}

/// O tamanho do texto entre aspas que começa em `resto`; `None` se elas não fecham na linha.
fn aspas(resto: &str, aspa: char, rust: bool) -> Option<usize> {
    let mut escape = false;
    for (k, c) in resto.char_indices().skip(1) {
        match c {
            _ if escape => escape = false,
            '\\' => escape = true,
            // em Rust, `'a` sozinho é um tempo de vida
            _ if c == aspa => return (!(rust && aspa == '\'') || resto[1..k].chars().count() == 1 || resto[1..].starts_with('\\')).then_some(k + 1),
            '\n' if aspa != '`' => return None,
            _ => {}
        }
    }
    None
}

/// Junta ao pedaço anterior quando a cor é a mesma: menos elementos na tela.
fn por(saida: &mut Vec<(Cor, String)>, cor: Cor, texto: &str) {
    match saida.last_mut() {
        Some((c, t)) if *c == cor => t.push_str(texto),
        _ => saida.push((cor, texto.into())),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn acha(linguagem: &str, codigo: &str, trecho: &str) -> Cor {
        let p = partes(linguagem, codigo);
        assert_eq!(p.iter().map(|p| p.1.as_str()).collect::<String>(), codigo, "perdeu texto");
        p.iter().find(|p| p.1.contains(trecho)).unwrap().0
    }

    #[test]
    fn colore_sem_perder_texto() {
        let rust = "fn main(x: &'a str) {\n    // ação\n    println!(\"olá \\\" {}\", 'ç', 1_000);\n}";
        for (trecho, cor) in [("fn", Cor::Palavra), ("main", Cor::Funcao), ("'a", Cor::Normal), ("// ação", Cor::Comentario), ("olá", Cor::Texto), ("'ç'", Cor::Texto), ("1_000", Cor::Numero)] {
            assert_eq!(acha("rust", rust, trecho), cor, "{trecho}");
        }
        assert_eq!(acha("json", r#"{"a": "b", "n": 1}"#, "\"a\""), Cor::Atributo);
        assert_eq!(acha("sql", "SELECT x FROM t -- nota", "SELECT"), Cor::Palavra);
        assert_eq!(acha("bash", "echo ${#v} # fim", "# fim"), Cor::Comentario);
        assert_eq!(acha("html", "<div class=\"x\">é</div>", "class"), Cor::Atributo);
        assert_eq!(acha("diff", "+mais\n-menos", "-menos"), Cor::Menos);
        assert_eq!(acha("desconhecida", "fn \"aspa aberta", "fn"), Cor::Normal);
        acha("python", "x = '''\nabc\n''' # é \"não fecha", "abc");
    }
}
