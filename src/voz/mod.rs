//! O modo de voz: o Whisper transcreve o microfone e o Piper fala as respostas. Tudo roda no processador deste
//! computador, sem mexer no servidor do modelo, com os arquivos que o usuário baixa em Configurações › Voz.

pub mod baixar;
mod boca;
pub mod idioma;
mod ouvido;
mod som;
pub mod texto;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};

/// O que a voz conta para a tela.
#[derive(Clone, Debug, PartialEq)]
pub enum Aviso {
    /// O microfone está aberto e os modelos, carregados.
    Pronto,
    /// O usuário começou (ou parou) de falar.
    Fala(bool),
    /// O usuário terminou: falta a transcrição.
    Entendendo,
    /// Vazio quando não era fala.
    Ouviu(String),
    /// O usuário falou por cima da voz, que já se calou.
    Interrompeu,
    Falando(bool),
    /// O volume do microfone, em dB, e se ele passa pelo corte. Só vem durante o teste.
    Nivel(f32, bool),
    /// Não deu para continuar escutando.
    SemMicrofone(String),
    SemVoz(String),
}

pub type Avisar = Arc<dyn Fn(Aviso) + Send + Sync>;

/// Sem corte de volume: tudo o que for voz vale.
pub const CAPTA_TUDO: i32 = -100;

/// O ajuste do microfone, que pode mudar enquanto ele está aberto.
pub struct Captacao {
    /// Vozes abaixo deste volume (dB) são de quem está longe.
    minimo: AtomicI32,
    medir: AtomicBool,
    /// Quanto silêncio encerra a frase, em milésimos de segundo.
    silencio: AtomicI32,
}

impl Default for Captacao {
    fn default() -> Self {
        Self { minimo: AtomicI32::new(CAPTA_TUDO), medir: AtomicBool::new(false), silencio: AtomicI32::new(600) }
    }
}

/// Quem fala e quem escuta. Cada um só ocupa memória enquanto é usado.
pub struct Motor {
    pasta: PathBuf,
    avisar: Avisar,
    boca: Arc<boca::Boca>,
    escuta: Option<ouvido::Escuta>,
    captacao: Arc<Captacao>,
    /// Nos testes da tela nada toca nem grava: só anota.
    #[cfg(test)]
    pub ditas: Option<Vec<String>>,
}

impl Motor {
    pub fn novo(pasta: PathBuf, avisar: Avisar) -> Self {
        let boca = Arc::new(boca::Boca::nova(pasta.clone(), avisar.clone()));
        Self { pasta, avisar, boca, escuta: None, captacao: Arc::default(), #[cfg(test)] ditas: None }
    }

    /// Só vale a voz acima de `minimo` dB.
    pub fn captar(&self, minimo: i32) {
        self.captacao.minimo.store(minimo, Relaxed);
    }

    /// Passa a contar o volume do microfone (`Aviso::Nivel`).
    pub fn medir(&self, sim: bool) {
        self.captacao.medir.store(sim, Relaxed);
    }

    /// Quantos milésimos de segundo calado encerram a frase.
    pub fn esperar(&self, silencio: i32) {
        self.captacao.silencio.store(silencio, Relaxed);
    }

    /// O idioma do que vier a ser dito.
    pub fn falar_em(&self, idioma: idioma::Idioma) {
        self.boca.falar_em(idioma);
    }

    pub fn escutar(&mut self, escolha: baixar::Escolha) {
        #[cfg(test)]
        if self.ditas.is_some() {
            return;
        }
        self.escuta = None; // solta o microfone antes de abrir de novo
        self.boca.aquecer();
        self.escuta = Some(ouvido::Escuta::nova(self.pasta.clone(), escolha, self.captacao.clone(), self.boca.clone(), self.avisar.clone()));
    }

    pub fn parar(&mut self) {
        self.escuta = None;
        self.calar();
    }

    /// Pausado, o microfone continua aberto e o que chega é ignorado.
    pub fn pausar(&self, sim: bool) {
        if let Some(e) = &self.escuta {
            e.pausar(sim);
        }
    }

    pub fn dizer(&mut self, frase: String) {
        #[cfg(test)]
        if let Some(d) = &mut self.ditas {
            return d.push(frase);
        }
        self.boca.dizer(frase);
    }

    pub fn calar(&self) {
        self.boca.calar();
    }
}

#[cfg(test)]
mod testes;
