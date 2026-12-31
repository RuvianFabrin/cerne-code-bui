//! Arquivos arrastados do explorador para a janela. O BUI não os recebe: a parte em C está em
//! `vendor/blenderui-sys.patch` (só Wayland).

use std::path::PathBuf;

use super::*;
use crate::lingua::t;

#[cfg(target_os = "linux")]
mod sistema {
    use std::ffi::{CStr, c_char, c_int};
    use std::sync::Mutex;

    use super::Arrasto;

    type Receber = Box<dyn Fn(Arrasto) + Send>;
    static RECEBER: Mutex<Option<Receber>> = Mutex::new(None);

    unsafe extern "C" {
        fn BK_window_set_file_drop(cb: Option<unsafe extern "C" fn(c_int, *const c_char)>);
    }

    unsafe extern "C" fn avisar(tipo: c_int, uris: *const c_char) {
        let a = match tipo {
            1 => Arrasto::Entrou,
            // SAFETY: ao soltar, o C passa um texto terminado em zero, válido durante a chamada
            2 if !uris.is_null() => Arrasto::Soltou(unsafe { CStr::from_ptr(uris) }.to_string_lossy().into_owned()),
            _ => Arrasto::Saiu,
        };
        if let Ok(r) = RECEBER.lock()
            && let Some(r) = r.as_ref()
        {
            r(a);
        }
    }

    pub fn ligar(receber: Receber) {
        *RECEBER.lock().unwrap() = Some(receber);
        // SAFETY: só guarda o ponteiro da função, que vale até o fim do programa
        unsafe { BK_window_set_file_drop(Some(avisar)) };
    }
}

pub(super) enum Arrasto {
    Entrou,
    Saiu,
    /// Uma lista `text/uri-list`.
    Soltou(String),
}

/// Os arquivos da lista. Endereços de outros lugares (http, pasta de rede sem montar) ficam de fora.
fn caminhos(uris: &str) -> Vec<PathBuf> {
    uris.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).filter_map(|l| reqwest::Url::parse(l).ok()?.to_file_path().ok()).collect()
}

impl Tela {
    pub(super) fn ligar_arrastar(cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        {
            let (tela, envio) = (cx.entity(), cx.ui_sender());
            sistema::ligar(Box::new(move |a| {
                envio.send(move |cx| tela.update(cx, |t: &mut Self, cx| t.arrastou(a, cx)));
            }));
        }
        #[cfg(not(target_os = "linux"))]
        let _ = cx;
    }

    pub(super) fn arrastou(&mut self, a: Arrasto, cx: &mut Context<Self>) {
        cx.notify();
        self.soltar_aqui = matches!(a, Arrasto::Entrou);
        let Arrasto::Soltou(uris) = a else { return };
        if self.sessoes.is_empty() {
            return self.aviso = t!("Crie uma sessão antes de anexar.").into();
        }
        let (pastas, arquivos): (Vec<_>, Vec<_>) = caminhos(&uris).into_iter().partition(|c| c.is_dir());
        self.aviso = if !pastas.is_empty() {
            t!("Pasta não vira anexo: para o agente usá-la, adicione em Pastas.").into()
        } else if arquivos.is_empty() {
            t!("Não consegui receber o que foi solto: arraste arquivos deste computador.").into()
        } else {
            String::new()
        };
        self.anexar(arquivos, cx);
    }

    /// Cobre a janela enquanto há arquivos por cima dela.
    pub(super) fn aviso_de_soltar(&self) -> Option<Div> {
        self.soltar_aqui.then(|| {
            div().id("soltar-aqui").absolute().top(px(0.0)).left(px(0.0)).size_full().flex().style("z-index: 20; pointer-events: none; padding: 12px; background-color: rgba(0, 0, 0, 0.35)").child(
                div().size_full().flex().items_center().justify_center().style("border: 2px dashed var(--acento); border-radius: 14px").child(
                    div().style("background-color: var(--fundo); color: var(--texto); border: 1px solid var(--botao-borda); border-radius: 10px; padding: 10px 18px; font-size: 16px; font-weight: 600").child(t!("Solte para anexar")),
                ),
            )
        })
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn le_a_lista_do_explorador() {
        let lista = "# comentário\r\nfile:///tmp/a%C3%A7%C3%A3o%20%231.txt\r\nhttps://exemplo.com/x.png\r\nfile:///tmp/b.pdf\r\n\r\n";
        assert_eq!(caminhos(lista), [PathBuf::from("/tmp/ação #1.txt"), "/tmp/b.pdf".into()]);
        assert!(caminhos("").is_empty());
    }
}
