//! Desfaz uma edição do agente que o usuário rejeitou, sem perder o que mudou no arquivo depois dela.

use std::io::ErrorKind;
use std::ops::Range;
use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use similar::{DiffTag, TextDiff};

use crate::db::Banco;
use crate::encoding::{decode, encode};
use crate::lingua::{t, tf};

/// Uma escrita por vez: o agente pode estar editando o arquivo em que se desfaz algo.
pub(super) static ESCRITA: Mutex<()> = Mutex::new(());

/// Desfaz a edição `id` no arquivo e a tira da lista. No erro, nada muda.
pub fn rejeitar(banco: &Banco, id: i64) -> Result<()> {
    let _vez = ESCRITA.lock().unwrap_or_else(|e| e.into_inner());
    let (caminho, antes, depois) = banco.conteudo_da_edicao(id)?;
    let caminho = Path::new(&caminho);
    let atual = match std::fs::read(caminho) {
        Ok(a) => Some(a),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| tf!("lendo {}", caminho.display())),
    };
    if atual != antes {
        match (atual, antes) {
            (Some(atual), antes) if atual == depois => match antes {
                Some(antes) => std::fs::write(caminho, antes)?,
                None => std::fs::remove_file(caminho)?,
            },
            (Some(atual), Some(antes)) => {
                let (texto, codificacao) = decode(&atual);
                let Some(novo) = desfazer(&decode(&antes).0, &decode(&depois).0, &texto) else {
                    bail!(t!("o mesmo trecho mudou de novo depois desta edição. Rejeite antes a mais nova, ou desfaça à mão"));
                };
                std::fs::write(caminho, encode(&novo, codificacao))?;
            }
            (Some(_), None) => bail!(t!("o arquivo mudou depois de criado. Rejeite antes as edições mais novas dele, ou apague-o à mão")),
            (None, _) => bail!(t!("o arquivo não existe mais. Aceite para tirar a edição da lista")),
        }
    }
    super::walk_cache::invalidate(caminho);
    banco.marcar_rejeitada(id)
}

/// `atual` sem a mudança que levou de `antes` a `depois`. `None`: algo mais mudou no mesmo trecho.
fn desfazer(antes: &str, depois: &str, atual: &str) -> Option<String> {
    let (volta, resto) = (TextDiff::from_lines(depois, antes), TextDiff::from_lines(depois, atual));
    let mut trocas = trocas(&volta);
    let outras = self::trocas(&resto);
    // encostar já conta: não dá para saber em que ordem as linhas ficariam
    if trocas.iter().any(|a| outras.iter().any(|b| a.0.start <= b.0.end && b.0.start <= a.0.end)) {
        return None;
    }
    trocas.extend(outras);
    trocas.sort_by_key(|t| t.0.start);
    let linhas = volta.old_slices();
    let (mut saida, mut i) = (String::new(), 0);
    for (onde, novo) in trocas {
        saida.push_str(&linhas[i..onde.start].concat());
        saida.push_str(&novo);
        i = onde.end;
    }
    saida.push_str(&linhas[i..].concat());
    Some(saida)
}

/// Cada trecho trocado: as linhas de antes e o texto que entrou no lugar.
fn trocas(diff: &TextDiff<'_, '_, '_, str>) -> Vec<(Range<usize>, String)> {
    diff.ops().iter().filter(|o| o.tag() != DiffTag::Equal).map(|o| (o.old_range(), diff.new_slices()[o.new_range()].concat())).collect()
}

/// O que o modelo precisa saber antes de seguir: sem isto ele contaria com a edição no arquivo.
pub fn aviso(caminhos: &[String]) -> Option<String> {
    let mut unicos: Vec<&str> = caminhos.iter().map(String::as_str).collect();
    unicos.sort_unstable();
    unicos.dedup();
    (!unicos.is_empty()).then(|| format!(
        "[Aviso do app: o usuario rejeitou edicoes suas, e elas foram desfeitas em: {}. Leia o arquivo de novo antes de editar e nao refaca a mudanca rejeitada sem perguntar.]\n\n",
        unicos.join(", ")
    ))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn desfaz_so_a_edicao_rejeitada() {
        let linhas = |t: &str| t.split(' ').map(|l| format!("{l}\n")).collect::<String>();
        let caso = |a: &str, d: &str, atual: &str| desfazer(&linhas(a), &linhas(d), &linhas(atual)).map(|t| t.lines().collect::<Vec<_>>().join(" "));
        // outra mudança longe, antes ou depois, fica
        assert_eq!(caso("a b c d e", "a B c d e", "a B c d E x").as_deref(), Some("a b c d E x"));
        assert_eq!(caso("a b c d e", "a b c d", "z b c d").as_deref(), Some("z b c d e"));
        assert_eq!(caso("a b c", "a b c x", "A b c x").as_deref(), Some("A b c"));
        // no mesmo trecho, ou encostada nele, não dá
        assert_eq!(caso("a b c", "a B c", "a BB c"), None);
        assert_eq!(caso("a b c", "a B c", "a B C"), None);
        assert_eq!(desfazer("ação", "ação\nfim", "ação\nfim").as_deref(), Some("ação"));
    }
}
