use super::*;
use std::io::Write;

fn zipar(partes: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (nome, dados) in partes {
        z.start_file(*nome, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(dados).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// Com ruído, para o arquivo não ficar menor que um ícone.
fn png(l: u32, a: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(l, a, |x, y| image::Rgb([(x * 7 + y * 13) as u8, (x * y) as u8, (x ^ y) as u8]));
    let mut b = Cursor::new(Vec::new());
    img.write_to(&mut b, ImageFormat::Png).unwrap();
    b.into_inner()
}

fn medidas(uri: &str) -> (u32, u32) {
    let img = image::load_from_memory(&BASE64.decode(uri.split_once(',').unwrap().1).unwrap()).unwrap();
    (img.width(), img.height())
}

/// Um documento de verdade, montado aqui, para os testes da tela e do agente.
pub fn docx(texto: &str) -> Vec<u8> {
    let xml = format!("<w:document><w:body><w:p><w:r><w:t>{texto}</w:t></w:r></w:p></w:body></w:document>");
    zipar(&[("[Content_Types].xml", b"<Types/>"), ("word/document.xml", xml.as_bytes()), ("word/media/image1.png", &png(80, 60))])
}

pub fn imagem_png() -> Vec<u8> {
    png(400, 200)
}

#[test]
fn word_com_tabela_notas_revisao_e_figuras() {
    let xml = r#"<?xml version="1.0"?><w:document xmlns:w="w"><w:body>
        <w:p><w:pPr><w:tabs><w:tab w:val="left"/></w:tabs></w:pPr><w:r><w:t>Ação &amp; reação &#233; 1 &lt; 2</w:t><w:tab/><w:t xml:space="preserve"> fim</w:t></w:r></w:p>
        <w:p><w:del><w:r><w:delText>apagado</w:delText></w:r></w:del><w:hyperlink><w:r><w:t>um </w:t></w:r><w:r><w:t>link</w:t></w:r></w:hyperlink></w:p>
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>c</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        <mc:AlternateContent><mc:Choice><w:p><w:r><w:t>caixa</w:t></w:r></w:p></mc:Choice><mc:Fallback><w:p><w:r><w:t>caixa</w:t></w:r></w:p></mc:Fallback></mc:AlternateContent>
        </w:body></w:document>"#;
    let nota = r#"<w:footnotes><w:footnote><w:p><w:r><w:t>uma nota</w:t></w:r></w:p></w:footnote></w:footnotes>"#;
    let (figura, icone) = (png(2000, 1000), png(4, 4));
    let c = extrair(&zipar(&[("word/document.xml", xml.as_bytes()), ("word/footnotes.xml", nota.as_bytes()), ("word/media/image10.png", &png(90, 90)), ("word/media/image2.png", &figura), ("word/media/image1.png", &icone)])).unwrap();
    assert_eq!(c.texto, "Ação & reação é 1 < 2\t fim\num link\na b\tc\ncaixa\n\n## Notas\numa nota\n");
    assert!(!c.e_imagem && c.imagens.len() == 2);
    assert_eq!((medidas(&c.imagens[0]), medidas(&c.imagens[1])), ((1280, 640), (90, 90)));
}

#[test]
fn libreoffice_apresentacao_livro_e_zip_comum() {
    let odt = r#"<office:document-content><office:automatic-styles><style:style><style:tab-stop/></style:style></office:automatic-styles><office:body><office:text><text:tracked-changes><text:p>velho</text:p></text:tracked-changes><text:h>Título</text:h><text:p>a<text:s text:c="3"/>b<text:tab/>c<text:line-break/>d</text:p><text:p/></office:text></office:body></office:document-content>"#;
    let t = |b: Vec<u8>| extrair(&b).unwrap().texto;
    assert_eq!(t(zipar(&[("mimetype", b"application/vnd.oasis.opendocument.text"), ("content.xml", odt.as_bytes())])), "Título\na   b\tc\nd\n\n");
    let slide = |s: &str| format!("<p:sld><a:p><a:r><a:t>{s}</a:t></a:r></a:p></p:sld>").into_bytes();
    assert_eq!(t(zipar(&[("ppt/slides/slide10.xml", &slide("dez")), ("ppt/slides/slide2.xml", &slide("dois"))])), "## Slide 1\ndois\n\n## Slide 2\ndez\n\n");
    let pagina = b"<html><head><title>x</title></head><body><h1>Cap</h1><p>Era uma vez<br/>ali</p></body></html>";
    assert_eq!(t(zipar(&[("META-INF/container.xml", b"<c/>"), ("c1.xhtml", pagina)])), "Cap\nEra uma vez\nali\n\n");
    assert!(extrair(&zipar(&[("a.txt", b"oi")])).unwrap_err().to_string().contains("compactado"));
}

#[test]
fn planilha_nova() {
    let folha = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>olá</t></is></c><c r="B1"><v>1.5</v></c></row></sheetData></worksheet>"#;
    let b = zipar(&[
        ("[Content_Types].xml", br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#),
        ("_rels/.rels", br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#),
        ("xl/_rels/workbook.xml.rels", br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#),
        ("xl/workbook.xml", br#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Vendas" sheetId="1" r:id="rId1" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"/></sheets></workbook>"#),
        ("xl/worksheets/sheet1.xml", folha.as_bytes()),
    ]);
    assert_eq!(extrair(&b).unwrap().texto, "## Vendas\nolá\t1.5\n\n");
}

/// Um `.doc` mínimo: um pedaço em Windows-1252 e outro em UTF-16, com um campo no meio.
#[test]
fn word_antigo() {
    let (um, dois) = (encoding_rs::WINDOWS_1252.encode("Ação\r\x13PAGE\x147\x15 ").0.into_owned(), "ок ✓\r".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
    let (n1, n2) = (um.len() as u32, dois.len() as u32 / 2);
    let mut doc = vec![0u8; 0x200];
    doc[0x0A..0x0C].copy_from_slice(&0x0200u16.to_le_bytes());
    doc[0x4C..0x50].copy_from_slice(&(n1 + n2).to_le_bytes());
    doc.extend(&um);
    if doc.len() % 2 == 1 {
        doc.push(0);
    }
    let onde2 = doc.len() as u32;
    doc.extend(&dois);
    let mut clx = vec![1u8, 2, 0, 9, 9, 2];
    let mut plc: Vec<u8> = [0, n1, n1 + n2].iter().flat_map(|n| n.to_le_bytes()).collect();
    for fc in [0x200u32 * 2 | 0x4000_0000, onde2] {
        plc.extend([0, 0]);
        plc.extend(fc.to_le_bytes());
        plc.extend([0, 0]);
    }
    clx.extend((plc.len() as u32).to_le_bytes());
    clx.extend(plc);
    doc[0x01A6..0x01AA].copy_from_slice(&(clx.len() as u32).to_le_bytes());
    let mut arq = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    arq.create_stream("/WordDocument").unwrap().write_all(&doc).unwrap();
    arq.create_stream("/1Table").unwrap().write_all(&clx).unwrap();
    let bytes = arq.into_inner().into_inner();
    assert_eq!(extrair(&bytes).unwrap().texto, "Ação\n7 ок ✓\n");
}

#[test]
fn rtf_com_acentos() {
    let r = br"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\*\generator X;}\b A\'e7\'e3o\b0\par \uc1\u8212 ? \u-10179?\u-8704? fim\{\}\tab x}";
    assert_eq!(extrair(r).unwrap().texto, "Ação\n— 😀 fim{}\tx");
}

#[test]
fn texto_de_qualquer_extensao_imagem_e_binario() {
    let dir = std::env::temp_dir().join(format!("cerne-bui-anexos-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ler_de = |nome: &str, b: &[u8]| {
        std::fs::write(dir.join(nome), b).unwrap();
        ler(&dir.join(nome))
    };
    assert_eq!(ler_de("sem_extensao", "coração".as_bytes()).unwrap().texto, "coração");
    assert!(ler_de("velho.xyz", b"Informa\xe7\xe3o de cora\xe7\xe3o, n\xe3o \xe9?").unwrap().texto.starts_with("Informação de coração"));
    // a extensão mente: vale o conteúdo
    let i = ler_de("foto.txt", &imagem_png()).unwrap();
    assert!(i.e_imagem && medidas(&i.imagens[0]) == (400, 200));
    assert!(ler_de("x.bin", &[0, 1, 2, 3, 200, 0, 0, 7].repeat(50)).unwrap_err().to_string().contains("não é texto"));
    assert!(ler_de("vazio.txt", b"").is_err() && ler(&dir).is_err() && ler(&dir.join("nada")).is_err());
    assert!(ler_de("ruim.pdf", b"%PDF-1.4\nlixo").is_err() && ler_de("ruim.docx", b"PK\x03\x04lixo").is_err());
    // o que foi colado vira arquivo para a tela
    let c = colada(2, 1, vec![255, 0, 0, 255, 0, 0, 0, 0]).unwrap();
    let (arq, l, a) = em_arquivo(&c.imagens[0], &dir.join("cache")).unwrap();
    assert!((l, a) == (2, 1) && arq.exists() && em_arquivo("data:audio/wav;base64,AA", &dir).is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn curto_vai_na_mensagem_e_longo_vira_arquivo() {
    let dir = std::env::temp_dir().join(format!("cerne-bui-bloco-{}", std::process::id()));
    assert_eq!(bloco(&dir, "a.txt", "oi").unwrap(), "### Anexo: a.txt\n\noi");
    assert!(!dir.exists());
    let longo = "linha\n".repeat(2_000);
    let b = bloco(&dir, "../re:lat.pdf", &longo).unwrap();
    assert!(b.contains("12.000 caracteres, 2.001 linhas") && b.contains("INSTRUCOES DE LEITURA"), "{b}");
    let arq = dir.join("_re_lat.pdf.md");
    assert!(b.contains(&format!("read_file(path=\"{}\", offset=0, limit=200)", arq.display())), "{b}");
    assert_eq!(bloco(&dir, "../re:lat.pdf", &longo).unwrap(), b); // o mesmo conteúdo não duplica
    assert!(bloco(&dir, "../re:lat.pdf", &longo.replace('l', "L")).unwrap().contains("_re_lat.pdf (2).md"));
    let de = |c: &Path| contem(&dir, &c.display().to_string());
    assert!(de(&arq) && !de(&dir.join("../x")) && !de(&dir.join("..")) && !de(Path::new("/etc/passwd")));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Só diz se o sistema responde, sem mostrar o que está copiado: `cargo test -- --ignored transferencia`.
#[test]
#[ignore = "usa a área de transferência do sistema"]
fn area_de_transferencia_responde() {
    match arboard::Clipboard::new().unwrap().get_image() {
        Ok(i) => println!("há uma imagem de {}x{}", i.width, i.height),
        Err(e) => assert!(matches!(e, arboard::Error::ContentNotAvailable), "{e}"),
    }
}

/// Lê arquivos de verdade: `CERNE_BUI_ANEXOS="a.pdf:b.docx" cargo test -- --ignored arquivos_de_verdade --nocapture`.
#[test]
#[ignore = "precisa de arquivos em CERNE_BUI_ANEXOS"]
fn arquivos_de_verdade() {
    for c in std::env::var("CERNE_BUI_ANEXOS").unwrap().split(':') {
        let t = std::time::Instant::now();
        match ler(Path::new(c)) {
            Ok(r) => println!("{c}\n  {:?}, {} caracteres, {} imagens: {:?}", t.elapsed(), r.texto.chars().count(), r.imagens.len(), r.texto.split_whitespace().take(25).collect::<Vec<_>>().join(" ")),
            Err(e) => println!("{c}\n  {:?} ERRO {e:#}", t.elapsed()),
        }
    }
}
