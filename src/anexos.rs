//! Anexos: tira o texto e as imagens de um arquivo. O formato vem do conteúdo, não da extensão.
//!
//! Os limites, o JPEG das imagens e os textos que vão ao modelo são os do Cerne Code (`attachments.rs`,
//! `image_util.rs`, `office.rs` e `ComposerBar.vue`).

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage};
use quick_xml::events::{BytesStart, Event};
use crate::lingua::{t, tf};

const MAIOR_ARQUIVO: u64 = 200 * 1024 * 1024;
/// Teto de uma parte descompactada: um zip pequeno pode crescer sem limite.
const MAIOR_PARTE: u64 = 300 * 1024 * 1024;
const MAIOR_TEXTO: usize = 5_000_000;
/// Até aqui o texto vai na própria mensagem; acima, vira um arquivo que o modelo lê por partes.
const CABE_NA_MENSAGEM: usize = 8_000;

const MAX_IMAGE_EDGE: u32 = 1280;
const JPEG_QUALITY: u8 = 80;
const MAX_EMBEDDED_IMAGES: usize = 12;
/// Abaixo disso é ícone ou marcador de lista, não figura que ajude o modelo.
const MIN_IMAGE_BYTES: usize = 2 * 1024;

#[derive(Debug, Default, PartialEq)]
pub struct Conteudo {
    pub texto: String,
    /// As imagens do documento, ou a própria imagem, como data URIs.
    pub imagens: Vec<String>,
    /// O arquivo é uma imagem, e não um documento.
    pub e_imagem: bool,
}

/// Pode demorar (PDF grande): não chamar na thread da tela.
pub fn ler(caminho: &Path) -> Result<Conteudo> {
    let tamanho = std::fs::metadata(caminho).with_context(|| tf!("não consegui abrir {}", caminho.display()))?;
    if !tamanho.is_file() {
        bail!(t!("não é um arquivo"));
    }
    if tamanho.len() > MAIOR_ARQUIVO {
        bail!(tf!("o arquivo passa de {} MB", MAIOR_ARQUIVO >> 20));
    }
    let bytes = std::fs::read(caminho).context(t!("não consegui ler o arquivo"))?;
    // as bibliotecas de formato entram em pânico com alguns arquivos estragados
    let mut c = std::panic::catch_unwind(|| extrair(&bytes)).unwrap_or_else(|_| bail!(t!("o arquivo está estragado ou usa algo que não sei ler")))?;
    if let Some((corte, _)) = c.texto.char_indices().nth(MAIOR_TEXTO) {
        let total = c.texto.chars().count();
        c.texto.truncate(corte);
        c.texto.push_str(&format!("\n... [truncado, {total} caracteres no total]"));
    }
    Ok(c)
}

fn extrair(bytes: &[u8]) -> Result<Conteudo> {
    if bytes.is_empty() {
        bail!(t!("o arquivo está vazio"));
    }
    let documento = |texto: String, imagens: Vec<Vec<u8>>| {
        // uma figura que não abre não impede de ler o resto
        let imagens: Vec<String> = imagens.iter().filter_map(|b| imagem(b).ok()).collect();
        if texto.trim().is_empty() && imagens.is_empty() {
            bail!(t!("não achei texto nem imagens que eu saiba ler neste arquivo"));
        }
        Ok(Conteudo { texto, imagens, e_imagem: false })
    };
    // o cabeçalho do PDF pode vir depois de algum lixo
    if bytes[..bytes.len().min(1024)].windows(5).any(|j| j == b"%PDF-") {
        return documento(pdf(bytes)?, imagens_do_pdf(bytes));
    }
    if bytes.starts_with(b"PK\x03\x04") {
        let (texto, imagens) = compactado(bytes)?;
        return documento(texto, imagens);
    }
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return documento(ole(bytes)?, Vec::new());
    }
    if bytes.starts_with(b"{\\rtf") {
        return documento(rtf(bytes), Vec::new());
    }
    if image::guess_format(bytes).is_ok() {
        return Ok(Conteudo { imagens: vec![imagem(bytes)?], e_imagem: true, ..Default::default() });
    }
    let (texto, _) = crate::encoding::decode(bytes);
    let (total, estranhos) = texto.chars().take(100_000).fold((0, 0), |(t, e), c| {
        (t + 1, e + usize::from(c == '\u{fffd}' || c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\x0c' | '\x1b')))
    });
    if estranhos * 100 > total {
        bail!(t!("não é texto nem um formato que eu saiba ler"));
    }
    documento(texto, Vec::new())
}

// ---------- Imagens ----------

/// A imagem como o modelo a recebe: maior lado de 1280 px, em JPEG, já na posição certa.
fn imagem(bytes: &[u8]) -> Result<String> {
    let formato = image::guess_format(bytes)?;
    let mut leitor = ImageReader::with_format(Cursor::new(bytes), formato).into_decoder().context(t!("imagem inválida"))?;
    let girada = leitor.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(leitor).context(t!("imagem inválida"))?;
    img.apply_orientation(girada);
    let pequena = img.width().max(img.height()) <= MAX_IMAGE_EDGE && girada == image::metadata::Orientation::NoTransforms;
    let jpeg = encode_jpeg(img)?;
    // captura de tela em PNG às vezes já é menor que o JPEG
    if pequena && bytes.len() <= jpeg.len() && matches!(formato, ImageFormat::Png | ImageFormat::Jpeg) {
        return Ok(format!("data:{};base64,{}", formato.to_mime_type(), BASE64.encode(bytes)));
    }
    Ok(format!("data:image/jpeg;base64,{}", BASE64.encode(jpeg)))
}

fn encode_jpeg(img: DynamicImage) -> Result<Vec<u8>> {
    // JPEG não tem transparência: sobre branco, senão ela vira preto
    let img = if img.color().has_alpha() {
        let mut base = RgbaImage::from_pixel(img.width(), img.height(), image::Rgba([255; 4]));
        image::imageops::overlay(&mut base, &img.to_rgba8(), 0, 0);
        DynamicImage::ImageRgba8(base)
    } else {
        img
    };
    let img = if img.width().max(img.height()) > MAX_IMAGE_EDGE {
        img.resize(MAX_IMAGE_EDGE, MAX_IMAGE_EDGE, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let mut saida = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut saida, JPEG_QUALITY).encode_image(&img.to_rgb8())?;
    Ok(saida)
}

/// Um quadrado vermelho, para saber se um modelo aceita imagem.
pub fn imagem_de_teste() -> String {
    let mut png = Cursor::new(Vec::new());
    let img = image::RgbImage::from_pixel(64, 64, image::Rgb([220, 20, 20]));
    img.write_to(&mut png, ImageFormat::Png).expect("PNG na memória");
    format!("data:image/png;base64,{}", BASE64.encode(png.into_inner()))
}

/// Uma imagem gerada no tamanho que a conversa guarda e o modelo recebe.
pub fn reduzida(bytes: &[u8]) -> Result<String> {
    Ok(format!("data:image/jpeg;base64,{}", BASE64.encode(encode_jpeg(image::load_from_memory(bytes)?)?)))
}

/// Pixels RGBA, como vêm da área de transferência.
pub fn colada(largura: usize, altura: usize, rgba: Vec<u8>) -> Result<Conteudo> {
    let img = RgbaImage::from_raw(largura as u32, altura as u32, rgba).context(t!("imagem inválida"))?;
    let jpeg = encode_jpeg(img.into())?;
    Ok(Conteudo { imagens: vec![format!("data:image/jpeg;base64,{}", BASE64.encode(jpeg))], e_imagem: true, ..Default::default() })
}

/// Uma imagem da conversa em arquivo, que é o que o BUI desenha, com largura e altura.
pub fn em_arquivo(uri: &str, pasta: &Path) -> Option<(PathBuf, u32, u32)> {
    use sha2::Digest;
    let dados = uri.strip_prefix("data:image/")?;
    let nome: String = sha2::Sha256::digest(uri).iter().take(12).map(|b| format!("{b:02x}")).collect();
    let caminho = pasta.join(format!("{nome}.{}", if dados.starts_with("png") { "png" } else { "jpg" }));
    if !caminho.exists() {
        let bytes = BASE64.decode(dados.split_once(',')?.1).ok()?;
        // o desenho só conhece alguns formatos, e uma sessão importada pode ter outro
        let bytes = if matches!(image::guess_format(&bytes).ok()?, ImageFormat::Png | ImageFormat::Jpeg) { bytes } else { encode_jpeg(image::load_from_memory(&bytes).ok()?).ok()? };
        std::fs::create_dir_all(pasta).ok()?;
        std::fs::write(&caminho, bytes).ok()?;
    }
    let (l, a) = ImageReader::open(&caminho).ok()?.with_guessed_format().ok()?.into_dimensions().ok()?;
    Some((caminho, l, a))
}

// ---------- PDF ----------

fn pdf(bytes: &[u8]) -> Result<String> {
    // um PDF que o leitor de texto não entende ainda pode valer pelas imagens (digitalizado)
    let lido = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes));
    match lido {
        Ok(Ok(t)) => Ok(t),
        falhou => {
            if lopdf::Document::load_mem(bytes).is_ok_and(|d| d.is_encrypted()) {
                bail!(t!("o PDF tem senha"));
            }
            if imagens_do_pdf(bytes).is_empty() {
                bail!(tf!("não consegui ler o texto do PDF{}", falhou.ok().and_then(Result::err).map(|e| format!(": {e}")).unwrap_or_default()));
            }
            Ok(String::new())
        }
    }
}

fn imagens_do_pdf(bytes: &[u8]) -> Vec<Vec<u8>> {
    let Ok(doc) = lopdf::Document::load_mem(bytes) else { return Vec::new() };
    let mut vistas = std::collections::HashSet::new();
    let mut saida = Vec::new();
    for pagina in doc.get_pages().values() {
        for img in doc.get_page_images(*pagina).unwrap_or_default() {
            if saida.len() >= MAX_EMBEDDED_IMAGES {
                return saida;
            }
            if !vistas.insert(img.id) {
                continue;
            }
            let filtros = img.filters.clone().unwrap_or_default();
            let bytes = if filtros == ["DCTDecode"] {
                Some(img.content.to_vec()) // o JPEG vem pronto
            } else if filtros.iter().all(|f| f == "FlateDecode") && img.bits_per_component == Some(8) {
                doc.get_object(img.id).ok().and_then(|o| o.as_stream().ok()).and_then(|s| s.decompressed_content().ok()).and_then(|cru| png_dos_pixels(img.width as u32, img.height as u32, cru))
            } else {
                None
            };
            saida.extend(bytes.filter(|b| b.len() >= MIN_IMAGE_BYTES));
        }
    }
    saida
}

/// Pixels crus de 8 bits, em cores ou em cinza, viram PNG.
fn png_dos_pixels(l: u32, a: u32, cru: Vec<u8>) -> Option<Vec<u8>> {
    let pontos = l as usize * a as usize;
    let img: DynamicImage = if cru.len() == pontos * 3 {
        image::RgbImage::from_raw(l, a, cru)?.into()
    } else if cru.len() == pontos {
        image::GrayImage::from_raw(l, a, cru)?.into()
    } else {
        return None;
    };
    let mut saida = Cursor::new(Vec::new());
    img.write_to(&mut saida, ImageFormat::Png).ok()?;
    Some(saida.into_inner())
}

// ---------- Word, LibreOffice, planilha, apresentação e livro ----------

type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

fn compactado(bytes: &[u8]) -> Result<(String, Vec<Vec<u8>>)> {
    let mut zip = Zip::new(Cursor::new(bytes)).context(t!("arquivo compactado estragado"))?;
    let mut nomes: Vec<String> = zip.file_names().map(Into::into).collect();
    // image2 antes de image10
    nomes.sort_by(|a, b| (a.len(), a).cmp(&(b.len(), b)));
    let tem = |n: &str| nomes.iter().any(|x| x == n);
    let com = |inicio: &str, fim: &str| -> Vec<String> { nomes.iter().filter(|n| n.starts_with(inicio) && n.ends_with(fim)).cloned().collect() };

    let (texto, midia) = if let Some(principal) = com("word/document", ".xml").first() {
        let mut t = texto_do_xml(&parte(&mut zip, principal)?)?;
        for notas in ["word/footnotes.xml", "word/endnotes.xml"].into_iter().filter(|n| tem(n)) {
            let n = texto_do_xml(&parte(&mut zip, notas)?)?;
            if !n.trim().is_empty() {
                t.push_str(&format!("\n## Notas\n{n}"));
            }
        }
        (t, "word/media/")
    } else if nomes.iter().any(|n| n.starts_with("xl/")) {
        (if tem("xl/workbook.bin") { planilha::<calamine::Xlsb<_>>(bytes)? } else { planilha::<calamine::Xlsx<_>>(bytes)? }, "xl/media/")
    } else if nomes.iter().any(|n| n.starts_with("ppt/slides/")) {
        let mut t = String::new();
        for (i, slide) in com("ppt/slides/slide", ".xml").iter().enumerate() {
            t.push_str(&format!("## Slide {}\n{}\n", i + 1, texto_do_xml(&parte(&mut zip, slide)?)?));
        }
        (t, "ppt/media/")
    } else if tem("content.xml") {
        let tipo = if tem("mimetype") { parte(&mut zip, "mimetype")? } else { String::new() };
        let t = if tipo.contains("spreadsheet") { planilha::<calamine::Ods<_>>(bytes)? } else { texto_do_xml(&parte(&mut zip, "content.xml")?)? };
        (t, "Pictures/")
    } else if tem("META-INF/container.xml") {
        let mut t = String::new();
        let paginas: Vec<String> = zip.file_names().filter(|n| [".xhtml", ".html", ".htm"].iter().any(|f| n.ends_with(f))).map(Into::into).collect();
        for pagina in paginas {
            // uma página com HTML torto não derruba o livro
            t.push_str(&texto_do_xml(&parte(&mut zip, &pagina)?).unwrap_or_default());
            t.push('\n');
        }
        (t, "\0")
    } else {
        bail!(t!("é um arquivo compactado: extraia e anexe o que está dentro"));
    };

    let mut imagens = Vec::new();
    for nome in nomes.iter().filter(|n| n.starts_with(midia)) {
        if imagens.len() >= MAX_EMBEDDED_IMAGES {
            break;
        }
        let mut b = Vec::new();
        if zip.by_name(nome)?.take(MAIOR_PARTE).read_to_end(&mut b).is_ok() && b.len() >= MIN_IMAGE_BYTES && image::guess_format(&b).is_ok() {
            imagens.push(b);
        }
    }
    Ok((texto, imagens))
}

fn parte(zip: &mut Zip, nome: &str) -> Result<String> {
    let mut b = Vec::new();
    zip.by_name(nome).map_err(|e| anyhow!("{nome}: {e}"))?.take(MAIOR_PARTE).read_to_end(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

fn planilha<'a, P: calamine::Reader<Cursor<&'a [u8]>>>(bytes: &'a [u8]) -> Result<String>
where
    P::Error: std::fmt::Display,
{
    let mut pasta = P::new(Cursor::new(bytes)).map_err(|e| anyhow!(tf!("não consegui abrir a planilha: {e}")))?;
    let mut saida = String::new();
    for aba in pasta.sheet_names() {
        let faixa = pasta.worksheet_range(&aba).map_err(|e| anyhow!("aba '{aba}': {e}"))?;
        saida.push_str(&format!("## {aba}\n"));
        for linha in faixa.rows() {
            let celulas: Vec<String> = linha.iter().map(ToString::to_string).collect();
            saida.push_str(celulas.join("\t").trim_end());
            saida.push('\n');
        }
        saida.push('\n');
    }
    Ok(saida)
}

/// O texto de um documento em XML: `w:t` e `a:t` (Word, PowerPoint), `text:p` e `text:h` (LibreOffice) ou
/// `body` (livro). Uma linha por parágrafo; numa tabela, uma por linha dela, com tabulação entre as células.
fn texto_do_xml(xml: &str) -> Result<String> {
    // definições (paradas de tabulação), a cópia antiga de uma caixa de texto e o que foi excluído na revisão
    const PULAR: [&str; 7] = ["pPr", "Fallback", "tracked-changes", "annotation", "head", "script", "style"];
    let mut leitor = quick_xml::Reader::from_str(xml);
    leitor.config_mut().check_end_names = false;
    let mut t = String::new();
    let (mut dentro, mut celulas) = (0u32, 0u32);
    let vazio = |t: &mut String, e: &BytesStart, dentro: u32| match e.local_name().as_ref() {
        "tab" => t.push('\t'),
        "br" | "cr" | "line-break" => t.push('\n'),
        "s" if dentro > 0 => {
            let n = e.attributes().flatten().find(|a| a.key.local_name().as_ref() == "c").and_then(|a| a.value.parse().ok());
            t.extend(std::iter::repeat_n(' ', n.unwrap_or(1).min(200)));
        }
        _ => {}
    };
    let de_texto = |n: &str| matches!(n, "t" | "text:p" | "text:h" | "w:t" | "a:t" | "body");
    loop {
        match leitor.read_event().map_err(|e| anyhow!(tf!("documento estragado: {e}")))? {
            Event::Start(e) => {
                if PULAR.contains(&e.local_name().as_ref()) {
                    leitor.read_to_end(e.name()).map_err(|e| anyhow!(tf!("documento estragado: {e}")))?;
                    continue;
                }
                dentro += u32::from(de_texto(e.name().as_ref()));
                celulas += u32::from(matches!(e.local_name().as_ref(), "tc" | "table-cell" | "td" | "th"));
                vazio(&mut t, &e, dentro);
            }
            Event::Empty(e) => {
                vazio(&mut t, &e, dentro);
                if matches!(e.name().as_ref(), "text:p" | "text:h" | "w:p") && celulas == 0 {
                    t.push('\n');
                }
            }
            Event::End(e) => {
                dentro = dentro.saturating_sub(u32::from(de_texto(e.name().as_ref())));
                match e.local_name().as_ref() {
                    "p" | "h" | "h1" | "h2" | "h3" | "h4" | "li" | "div" => t.push(if celulas > 0 { ' ' } else { '\n' }),
                    "tc" | "table-cell" | "td" | "th" => {
                        celulas = celulas.saturating_sub(1);
                        t.truncate(t.trim_end_matches(' ').len());
                        t.push('\t');
                    }
                    "tr" | "table-row" => {
                        t.truncate(t.trim_end_matches('\t').len());
                        t.push('\n');
                    }
                    _ => {}
                }
            }
            Event::Text(e) if dentro > 0 => t.push_str(&e),
            Event::CData(e) if dentro > 0 => t.push_str(&e),
            Event::GeneralRef(e) if dentro > 0 => {
                let nome = e.to_string();
                match e.resolve_char_ref() {
                    Ok(Some(c)) => t.push(c),
                    _ if nome == "nbsp" => t.push(' '),
                    _ => t.push_str(quick_xml::escape::resolve_predefined_entity(&nome).unwrap_or_default()),
                }
            }
            Event::Eof => return Ok(t),
            _ => {}
        }
    }
}

// ---------- Office antigo e RTF ----------

fn ole(bytes: &[u8]) -> Result<String> {
    let mut arq = cfb::CompoundFile::open(Cursor::new(bytes)).context(t!("documento antigo do Office estragado"))?;
    let mut fluxo = |nome: &str| -> Option<Vec<u8>> {
        let mut b = Vec::new();
        arq.open_stream(nome).ok()?.read_to_end(&mut b).ok()?;
        Some(b)
    };
    if fluxo("/Workbook").or_else(|| fluxo("/Book")).is_some() {
        return planilha::<calamine::Xls<_>>(bytes);
    }
    if fluxo("/EncryptedPackage").is_some() {
        bail!(t!("o documento tem senha"));
    }
    let doc = fluxo("/WordDocument").context(t!("é um arquivo antigo do Office que não sei ler: salve no formato novo (.docx, .xlsx, .pptx)"))?;
    let marcas = curto(&doc, 0x0A).context(t!("documento do Word estragado"))?;
    if marcas & 0x0100 != 0 {
        bail!(t!("o documento tem senha"));
    }
    let tabela = fluxo(if marcas & 0x0200 != 0 { "/1Table" } else { "/0Table" });
    tabela.and_then(|t| doc_antigo(&doc, &t)).context(t!("não consegui ler este .doc: salve como .docx e anexe de novo"))
}

fn curto(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn longo(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}

/// O texto principal de um `.doc` (Word 97 a 2003), pela tabela de pedaços ([MS-DOC] 2.4.1).
fn doc_antigo(doc: &[u8], tabela: &[u8]) -> Option<String> {
    let total = longo(doc, 0x4C)?;
    let (inicio, tamanho) = (longo(doc, 0x01A2)?, longo(doc, 0x01A6)?);
    let mut clx = tabela.get(inicio..inicio.checked_add(tamanho)?)?;
    // antes da tabela podem vir blocos de formatação
    while clx.first() == Some(&1) {
        clx = clx.get(3 + usize::from(curto(clx, 1)?)..)?;
    }
    if clx.first() != Some(&2) {
        return None;
    }
    let plc = clx.get(5..5usize.checked_add(longo(clx, 1)?)?)?;
    let n = plc.len().checked_sub(4)? / 12;
    let mut cru = String::new();
    for i in 0..n {
        let (de, ate) = (longo(plc, i * 4)?, longo(plc, i * 4 + 4)?.min(total));
        if de >= ate {
            break;
        }
        let fc = longo(plc, (n + 1) * 4 + i * 8 + 2)?;
        let onde = fc & 0x3FFF_FFFF;
        if fc & 0x4000_0000 != 0 {
            cru.push_str(&encoding_rs::WINDOWS_1252.decode(doc.get(onde / 2..onde / 2 + (ate - de))?).0);
        } else {
            cru.push_str(&encoding_rs::UTF_16LE.decode_without_bom_handling(doc.get(onde..onde + (ate - de) * 2)?).0);
        }
    }
    // marcas do Word no meio do texto; entre 0x13 e 0x14 fica o código de um campo, não o que se lê
    let (mut t, mut campo) = (String::new(), 0u32);
    for c in cru.chars() {
        match c {
            '\x13' => campo += 1,
            '\x14' | '\x15' if campo > 0 => campo -= 1,
            _ if campo > 0 => {}
            '\r' | '\x0b' | '\x0c' => t.push('\n'),
            '\x07' => t.push('\t'),
            '\x1e' => t.push('-'),
            c if c.is_control() && c != '\t' && c != '\n' => {}
            c => t.push(c),
        }
    }
    Some(t)
}

fn rtf(bytes: &[u8]) -> String {
    const PULAR: [&str; 11] = ["fonttbl", "colortbl", "stylesheet", "info", "pict", "object", "header", "footer", "listtable", "listoverridetable", "themedata"];
    let mut t = String::new();
    // por grupo: pular tudo, e quantos caracteres de reserva seguem um \u
    let mut grupos = vec![(false, 1usize)];
    let (mut i, mut reserva) = (0, 0usize);
    let mut altos: Vec<u16> = Vec::new();
    while i < bytes.len() {
        let c = bytes[i];
        i += 1;
        let (pular, uc) = *grupos.last().unwrap_or(&(false, 1));
        let mut escrever = |t: &mut String, s: &str| {
            if reserva > 0 {
                reserva -= 1;
            } else if !pular {
                t.push_str(s);
            }
        };
        match c {
            b'{' => grupos.push((pular, uc)),
            b'}' => drop(grupos.pop()),
            b'\r' | b'\n' => {}
            b'\\' => {
                let Some(&c) = bytes.get(i) else { break };
                if !c.is_ascii_alphabetic() {
                    i += 1;
                    match c {
                        b'\'' => {
                            let hex = bytes.get(i..i + 2).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
                            i += 2;
                            if let Some(b) = hex {
                                escrever(&mut t, &encoding_rs::WINDOWS_1252.decode(&[b]).0);
                            }
                        }
                        b'*' => {
                            if let Some(g) = grupos.last_mut() {
                                g.0 = true;
                            }
                        }
                        b'~' => escrever(&mut t, " "),
                        b'_' => escrever(&mut t, "-"),
                        b'\\' | b'{' | b'}' => escrever(&mut t, &char::from(c).to_string()),
                        _ => {}
                    }
                    continue;
                }
                let de = i;
                while bytes.get(i).is_some_and(u8::is_ascii_alphabetic) {
                    i += 1;
                }
                let palavra = std::str::from_utf8(&bytes[de..i]).unwrap_or_default();
                let de = i;
                while bytes.get(i).is_some_and(|b| b.is_ascii_digit() || *b == b'-' && i == de) {
                    i += 1;
                }
                let numero: Option<i32> = std::str::from_utf8(&bytes[de..i]).ok().and_then(|n| n.parse().ok());
                i += usize::from(bytes.get(i) == Some(&b' '));
                match (palavra, numero) {
                    ("par" | "line" | "sect" | "page" | "row", _) if !pular => t.push('\n'),
                    ("tab" | "cell", _) if !pular => t.push('\t'),
                    ("uc", Some(n)) => {
                        if let Some(g) = grupos.last_mut() {
                            g.1 = n.max(0) as usize;
                        }
                    }
                    ("u", Some(n)) => {
                        // um emoji vem em dois \u seguidos
                        altos.push(n as u16);
                        let junto = String::from_utf16(&altos);
                        if junto.is_ok() || altos.len() > 1 {
                            if !pular {
                                t.push_str(&junto.unwrap_or_default());
                            }
                            altos.clear();
                        }
                        reserva = uc;
                    }
                    ("bin", Some(n)) => i += n.max(0) as usize,
                    ("emdash", _) => escrever(&mut t, "—"),
                    ("endash", _) => escrever(&mut t, "–"),
                    ("bullet", _) => escrever(&mut t, "•"),
                    ("lquote" | "rquote", _) => escrever(&mut t, "'"),
                    ("ldblquote" | "rdblquote", _) => escrever(&mut t, "\""),
                    (p, _) if PULAR.contains(&p) => {
                        if let Some(g) = grupos.last_mut() {
                            g.0 = true;
                        }
                    }
                    _ => {}
                }
            }
            c => escrever(&mut t, &encoding_rs::WINDOWS_1252.decode(&[c]).0),
        }
    }
    t
}

// ---------- O que vai ao modelo ----------

/// Onde ficam os anexos longos de uma sessão.
pub fn pasta(dados: &Path, sessao: &str) -> PathBuf {
    dados.join("anexos").join(sessao)
}

/// As cópias em texto dos documentos de uma sessão excluída. Os arquivos originais não são tocados.
pub fn apagar_da(dados: &Path, sessao: &str) -> Result<()> {
    // o id pode ter vindo de um arquivo importado: só o que é nome simples vira caminho a apagar
    if sessao.is_empty() || !sessao.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        bail!("id fora do comum: {sessao}");
    }
    match std::fs::remove_dir_all(dados.join("anexos").join(sessao)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// O bloco de um documento na mensagem. Os textos são os do Cerne Code: não alterar.
pub fn bloco(pasta: &Path, nome: &str, texto: &str) -> Result<String> {
    let total = texto.chars().count();
    if total <= CABE_NA_MENSAGEM {
        return Ok(format!("### Anexo: {nome}\n\n{texto}"));
    }
    let salvo = salvar(pasta, nome, texto)?;
    let salvo = salvo.display();
    Ok([
        format!("### Anexo: {nome}"),
        format!("O arquivo do usuario foi convertido para .md e salvo em: {salvo}"),
        format!("Tamanho: {} caracteres, {} linhas.", milhar(total), milhar(texto.split('\n').count())),
        String::new(),
        "INSTRUCOES DE LEITURA (obrigatorio seguir):".into(),
        "- NAO tente ler o arquivo inteiro de uma vez — ele e grande e vai desperdicar tokens.".into(),
        format!("- Use read_file(path=\"{salvo}\", offset=0, limit=200) para ler as primeiras 200 linhas."),
        "- Use offset+limit para navegar pelo conteudo aos poucos (ex: offset=200, limit=200 para as proximas 200 linhas).".into(),
        format!("- Use grep(pattern=\"...\", path=\"{salvo}\") para buscar termos especificos sem ler tudo."),
        "- Combine grep + read_file com offset/limit para encontrar e ler so as partes relevantes.".into(),
    ]
    .join("\n"))
}

/// 1234567 vira 1.234.567.
fn milhar(n: usize) -> String {
    let d = n.to_string();
    d.bytes().enumerate().fold(String::new(), |mut s, (i, b)| {
        if i > 0 && (d.len() - i) % 3 == 0 {
            s.push('.');
        }
        s.push(char::from(b));
        s
    })
}

fn salvar(pasta: &Path, nome: &str, texto: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(pasta).context(t!("não consegui criar a pasta de anexos"))?;
    let limpo: String = nome.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).take(120).collect();
    let limpo = limpo.trim_matches(['.', ' ']);
    let conteudo = format!("---\nsource: \"{nome}\"\nextracted_chars: {}\n---\n\n# Conteúdo extraído de {nome}\n\n{texto}", texto.chars().count());
    // outra versão do mesmo arquivo não troca o que uma mensagem antiga aponta
    for i in 1.. {
        let caminho = pasta.join(if i == 1 { format!("{limpo}.md") } else { format!("{limpo} ({i}).md") });
        match std::fs::read(&caminho) {
            Ok(b) if b == conteudo.as_bytes() => return Ok(caminho),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::write(&caminho, conteudo).context(t!("não consegui salvar o anexo"))?;
                return Ok(caminho);
            }
            Err(e) => return Err(e).context(t!("não consegui salvar o anexo")),
        }
    }
    unreachable!()
}

/// O caminho está dentro da pasta de anexos da sessão, resolvidos `..` e atalhos.
pub fn contem(pasta: &Path, caminho: &str) -> bool {
    matches!((pasta.canonicalize(), Path::new(caminho).canonicalize()), (Ok(p), Ok(c)) if c.starts_with(&p))
}

#[cfg(test)]
pub mod testes;
