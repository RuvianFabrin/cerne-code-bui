//! A memória geral, que vale para todas as sessões: o `MEMORY.md` ao lado do banco.

use std::path::Path;

use anyhow::Result;

const ARQUIVO: &str = "MEMORY.md";

/// Vazia se o arquivo ainda não existe.
pub fn ler(pasta: &Path) -> Result<String> {
    match std::fs::read_to_string(pasta.join(ARQUIVO)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        r => Ok(r?),
    }
}

/// Grava a edição do usuário. `false`, sem gravar, se o arquivo não é mais o que ele começou a editar.
pub fn trocar(pasta: &Path, antes: &str, texto: &str) -> Result<bool> {
    if ler(pasta)? != antes {
        return Ok(false);
    }
    // pode ser um link para outro lugar
    let destino = pasta.join(ARQUIVO);
    let destino = destino.canonicalize().unwrap_or(destino);
    // ao lado e renomeado: uma queda no meio não deixa a memória pela metade
    let novo = destino.with_extension("md.novo");
    std::fs::write(&novo, texto)?;
    std::fs::rename(&novo, &destino)?;
    Ok(true)
}

/// Acrescenta um fato ao `MEMORY.md`; nunca reescreve o que já está lá.
pub fn lembrar(pasta: &Path, fato: &str) -> Result<()> {
    use std::io::{Read, Seek, Write};
    let mut arq = std::fs::OpenOptions::new().read(true).append(true).create(true).open(pasta.join(ARQUIVO))?;
    let fim = arq.seek(std::io::SeekFrom::End(0))?;
    let mut quebra = "";
    if fim == 0 {
        quebra = "# Memória do Cerne Code\n\n";
    } else {
        let mut ultimo = [0];
        arq.seek(std::io::SeekFrom::End(-1))?;
        arq.read_exact(&mut ultimo)?;
        if ultimo != *b"\n" {
            quebra = "\n";
        }
    }
    arq.write_all(format!("{quebra}- {}\n", fato.trim().replace('\n', " ")).as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn edita_sem_perder_o_que_o_modelo_gravou_no_meio() {
        let dir = std::env::temp_dir().join(format!("cerne-bui-geral-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(ler(&dir).unwrap(), "");
        assert!(trocar(&dir, "", "- ação\n\n- duas\nlinhas").unwrap());
        lembrar(&dir, "novo").unwrap();
        assert!(!trocar(&dir, "- ação\n\n- duas\nlinhas", "x").unwrap());
        assert_eq!(ler(&dir).unwrap(), "- ação\n\n- duas\nlinhas\n- novo\n");
        // vazia continua existindo: a do Cerne Code não volta ao reabrir
        assert!(trocar(&dir, &ler(&dir).unwrap(), "").unwrap() && dir.join(ARQUIVO).exists());
        // ilegível é erro, não memória vazia
        std::fs::write(dir.join(ARQUIVO), [0xff, 0xfe]).unwrap();
        assert!(ler(&dir).is_err() && trocar(&dir, "", "x").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
