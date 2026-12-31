//! Do Markdown da resposta ao que se fala: frase por frase, enquanto o modelo ainda escreve.

use super::idioma::{Frase, Idioma};

/// Uma vírgula já serve de corte quando a frase passa disso (caracteres) e o pedaço não fica curto demais.
const COMPRIDA: usize = 45;
const MENOR_PEDACO: usize = 25;
/// O mesmo em chinês, em que cada caractere é quase uma palavra.
const COMPRIDA_LARGA: usize = 20;
const MENOR_PEDACO_LARGO: usize = 8;
/// Sem pontuação nenhuma, corta num espaço.
const SEM_PAUSA: usize = 140;
/// O ponto delas não termina a frase.
const ABREVIADAS: [&str; 14] = ["dr", "dra", "sr", "sra", "prof", "profa", "ex", "pág", "art", "núm", "av", "vs", "fig", "cap"];

/// Até onde a resposta, que só cresce, já virou fala.
#[derive(Default, Debug)]
pub struct Cortador {
    idioma: Idioma,
    pos: usize,
    no_codigo: bool,
}

impl Cortador {
    pub fn novo(idioma: Idioma) -> Self {
        Self { idioma, ..Default::default() }
    }

    /// As frases novas de `texto`, que é a resposta inteira até aqui. `fim`: não vem mais nada.
    pub fn avancar(&mut self, texto: &str, fim: bool) -> Vec<String> {
        let mut frases = Vec::new();
        while let Some(resto) = texto.get(self.pos..).filter(|r| !r.is_empty()) {
            let comeco = self.pos == 0 || texto.as_bytes()[self.pos - 1] == b'\n';
            let (linha, inteira) = match resto.find('\n') {
                Some(n) => (&resto[..n], true),
                None => (resto, fim),
            };
            let passo = (linha.len() + 1).min(resto.len());
            let nu = linha.trim_start();
            if comeco {
                if !inteira && (nu.is_empty() || self.no_codigo || nu.starts_with(['`', '~', '|'])) {
                    break; // só com a linha toda se sabe o que é
                }
                if nu.starts_with("```") || nu.starts_with("~~~") {
                    if !self.no_codigo {
                        frases.push(self.idioma.dizer(Frase::Codigo));
                    }
                    self.no_codigo = !self.no_codigo;
                    self.pos += passo;
                    continue;
                }
                if self.no_codigo {
                    self.pos += passo;
                    continue;
                }
            }
            let n = match cortar(linha) {
                Some(n) => n,
                None if inteira => linha.len(),
                None => break,
            };
            let mut frase = limpar(&linha[..n], comeco);
            // título e tópico costumam vir sem ponto, e a voz os emendaria no que vem depois
            if n == linha.len() && inteira && frase.ends_with(char::is_alphanumeric) {
                frase.push(self.idioma.ponto());
            }
            if frase.chars().any(char::is_alphanumeric) {
                frases.push(frase);
            }
            self.pos += if n == linha.len() { passo } else { n };
        }
        frases
    }
}

/// As frases de um texto que já está todo escrito.
pub fn frases(texto: &str, idioma: Idioma) -> Vec<String> {
    Cortador::novo(idioma).avancar(texto, true)
}

/// Onde termina a primeira parte de `linha` que já pode ser falada.
fn cortar(linha: &str) -> Option<usize> {
    let (mut virgula, mut comprida) = (None, COMPRIDA);
    let mut chars = linha.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        // a pontuação chinesa não tem espaço depois; as aspas que fecham vão com ela
        if matches!(c, '。' | '！' | '？' | '；' | '：' | '，' | '、') {
            let mut n = i + c.len_utf8();
            while let Some((k, d)) = chars.next_if(|(_, d)| matches!(d, '”' | '’' | '」' | '』' | '）' | '】' | '》')) {
                n = k + d.len_utf8();
            }
            if chars.peek().is_none() || !fechado(&linha[..n]) {
                continue;
            }
            if !matches!(c, '，' | '、') {
                return Some(n);
            }
            if linha[..n].chars().count() >= MENOR_PEDACO_LARGO {
                (virgula, comprida) = (Some(n), COMPRIDA_LARGA);
            }
            continue;
        }
        // no fim do que chegou ainda pode vir mais: "3." de "3.5"
        if !chars.peek().is_some_and(|(_, d)| d.is_whitespace()) {
            continue;
        }
        let n = i + c.len_utf8();
        let antes = &linha[..n];
        match c {
            '.' if abrevia(&linha[..i]) => {}
            '.' | '!' | '?' | '…' | ';' | ':' if fechado(antes) => return Some(n),
            ',' if antes.chars().count() >= MENOR_PEDACO && fechado(antes) => virgula = Some(n),
            _ => {}
        }
    }
    let tamanho = linha.chars().count();
    if tamanho > comprida && virgula.is_some() {
        return virgula;
    }
    if tamanho > SEM_PAUSA { linha.rfind(' ').filter(|&n| n > 0 && fechado(&linha[..n])) } else { None }
}

/// "1." de uma lista ou "Dr.": o que vem antes do ponto não termina uma frase.
fn abrevia(antes: &str) -> bool {
    let palavra = antes.rsplit(|c: char| c.is_whitespace() || c == '(').next().unwrap_or_default().to_lowercase();
    ABREVIADAS.contains(&palavra.as_str()) || (antes.trim() == palavra && !palavra.is_empty() && palavra.chars().all(|c| c.is_ascii_digit()))
}

/// Cortar no meio de um `código` ou de um [link](…) deixaria os sinais soltos.
fn fechado(t: &str) -> bool {
    t.matches('`').count() % 2 == 0 && t.matches('[').count() <= t.matches(']').count() && t.rfind("](").is_none_or(|i| t[i..].contains(')'))
}

/// Tira de um pedaço de linha o que é só visual.
fn limpar(linha: &str, comeco: bool) -> String {
    let mut t = linha.trim();
    if comeco {
        t = t.trim_start_matches(['#', '>', ' ']);
        for m in ["- ", "* ", "+ "] {
            t = t.strip_prefix(m).unwrap_or(t);
        }
        for m in ["[ ] ", "[x] ", "[X] "] {
            t = t.strip_prefix(m).unwrap_or(t);
        }
        if t.starts_with('|') {
            if t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
                return String::new();
            }
            return sem_enfase(&t.split('|').map(str::trim).filter(|c| !c.is_empty()).collect::<Vec<_>>().join(", "));
        }
    }
    sem_enfase(&sem_links(t))
}

/// Do link fica o nome; da imagem, nada; do endereço solto, só o site.
fn sem_links(t: &str) -> String {
    let mut s = String::with_capacity(t.len());
    let mut resto = t;
    while let Some(i) = resto.find('[') {
        let achado = resto[i..].find("](").and_then(|m| Some((i + m, i + m + 2 + resto[i + m + 2..].find(')')?)));
        let Some((meio, fim)) = achado else { break };
        let imagem = resto[..i].ends_with('!');
        s.push_str(if imagem { &resto[..i - 1] } else { &resto[..i] });
        if !imagem {
            s.push_str(&resto[i + 1..meio]);
        }
        resto = &resto[fim + 1..];
    }
    s.push_str(resto);
    s.split(' ').map(|p| match p.trim_start_matches(['(', '<']).split_once("://") {
        Some(("http" | "https", r)) => r.split(['/', '?', ')', '>']).next().unwrap_or_default().trim_start_matches("www."),
        _ => p,
    }).collect::<Vec<_>>().join(" ")
}

fn sem_enfase(t: &str) -> String {
    let letras: Vec<char> = t.replace("**", "").replace("__", "").replace("~~", "").chars().collect();
    let mut s = String::with_capacity(t.len());
    for (i, &c) in letras.iter().enumerate() {
        let vizinhas = i > 0 && letras[i - 1].is_alphanumeric() && letras.get(i + 1).is_some_and(|c| c.is_alphanumeric());
        match c {
            '`' => {}
            // `nome_de_variavel` fica, _ênfase_ não
            '*' | '_' if !vizinhas => {}
            '_' => s.push(' '),
            '→' | '←' | '·' | '•' => s.push(','),
            _ if emoji(c) => {}
            _ => s.push(c),
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE00..=0xFE0F | 0x200D | 0x20E3)
}

/// O que o Whisper escreve quando não há fala: marcas de som e créditos de legenda, que ele decorou.
pub fn transcrito(t: &str) -> String {
    let mut s = String::with_capacity(t.len());
    let mut dentro: Option<char> = None;
    for c in t.chars() {
        match (dentro, c) {
            (Some(f), _) if c == f => dentro = None,
            (Some(_), _) => {}
            (None, '[') => dentro = Some(']'),
            (None, '(') => dentro = Some(')'),
            (None, '（') => dentro = Some('）'),
            (None, '【') => dentro = Some('】'),
            (None, '*') => dentro = Some('*'),
            (None, '♪') => {}
            _ => s.push(c),
        }
    }
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let m = s.to_lowercase();
    let inventado = [
        "amara.org", "legendas pela", "legendado por", "legenda adriana", "transcrição e legendas", "inscreva-se no canal",
        "thanks for watching", "thank you for watching", "subtitles by",
        "字幕由", "字幕志愿者", "字幕志願者", "谢谢观看", "謝謝觀看", "请不吝点赞", "請不吝點贊", "以下是普通话的句子",
        "subtítulos realizados", "subtítulos por la", "gracias por ver el video",
        "untertitel im auftrag", "untertitelung des zdf", "untertitel von",
        "sottotitoli creati", "sottotitoli e revisione",
        "sous-titres réalisés", "sous-titrage st", "sous-titrage société",
    ].iter().any(|i| m.contains(i));
    if inventado || !s.chars().any(char::is_alphanumeric) { String::new() } else { s }
}
