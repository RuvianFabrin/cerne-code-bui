//! O idioma das telas. Os textos ficam no código em português, dentro de `t!`, `tf!` ou `fixo!`, e as traduções em `idiomas/`.

pub use cerne_idiomas::{fixo, t, tf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lingua {
    Portugues,
    Ingles,
    Espanhol,
    Chines,
}

impl Lingua {
    pub const TODAS: [Self; 4] = [Self::Ingles, Self::Portugues, Self::Espanhol, Self::Chines];

    /// Como fica guardada nas preferências; as mesmas do Cerne Code.
    pub fn chave(self) -> &'static str {
        match self {
            Self::Portugues => "pt-BR",
            Self::Ingles => "en",
            Self::Espanhol => "es",
            Self::Chines => "zh",
        }
    }

    pub fn ler(chave: &str) -> Option<Self> {
        Self::TODAS.into_iter().find(|l| l.chave() == chave)
    }

    /// No próprio idioma, para quem o fala se achar.
    pub fn nome(self) -> &'static str {
        match self {
            Self::Portugues => "Português (Brasil)",
            Self::Ingles => "English",
            Self::Espanhol => "Español",
            Self::Chines => "中文",
        }
    }
}

/// Um texto de tabela, nos quatro idiomas.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Texto(pub [&'static str; 4]);

/// O mesmo em todos os idiomas: um nome próprio numa tabela que tem textos.
pub const fn igual(nome: &'static str) -> Texto {
    Texto([nome; 4])
}

impl Texto {
    pub fn t(self) -> &'static str {
        self.0[atual() as usize]
    }
}

#[cfg(not(test))]
mod agora {
    use super::Lingua;
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

    static ATUAL: AtomicU8 = AtomicU8::new(Lingua::Ingles as u8);

    pub fn atual() -> Lingua {
        match ATUAL.load(Relaxed) {
            0 => Lingua::Portugues,
            2 => Lingua::Espanhol,
            3 => Lingua::Chines,
            _ => Lingua::Ingles,
        }
    }

    pub fn usar(l: Lingua) {
        ATUAL.store(l as u8, Relaxed);
    }
}

/// Um por thread: os testes rodam juntos, e quase todos conferem os textos em português.
#[cfg(test)]
mod agora {
    use super::Lingua;
    use std::cell::Cell;

    thread_local!(static ATUAL: Cell<Lingua> = const { Cell::new(Lingua::Portugues) });

    pub fn atual() -> Lingua {
        ATUAL.get()
    }

    pub fn usar(l: Lingua) {
        ATUAL.set(l);
    }
}

pub use agora::{atual, usar};

/// `1.5` ou `1,5`, conforme o idioma.
pub fn decimal(numero: String) -> String {
    if matches!(atual(), Lingua::Portugues | Lingua::Espanhol) { numero.replace('.', ",") } else { numero }
}

// a macro lê os arquivos por conta própria: isto só faz o cargo compilar de novo quando um deles muda
const _: [&str; 3] = [include_str!("../idiomas/en.json"), include_str!("../idiomas/es.json"), include_str!("../idiomas/zh.json")];
