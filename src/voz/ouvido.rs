//! Quem escuta: tira do microfone o eco e o ruído, acha onde a fala começa e termina e a transcreve.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::{Relaxed, SeqCst}};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};
use sonora::config::{EchoCanceller, HighPassFilter, NoiseSuppression};
use sonora::{AudioProcessing, Config, StreamConfig};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use super::baixar::{DETECTOR, Escolha};
use super::boca::Boca;
use super::idioma::Idioma;
use super::som::{self, Som};
use super::{Aviso, Avisar, CAPTA_TUDO, Captacao, texto};
use crate::lingua::{t, tf};

const TAXA: usize = 16_000;
/// O detector decide a cada 32 ms.
const JANELA: usize = 512;
const SEGUNDO: f32 = TAXA as f32 / JANELA as f32;
/// Silêncio que o detector espera antes de dizer que a voz parou.
const ATRASO: f32 = 0.1;
/// Com esse silêncio a transcrição já começa: se a pessoa continuar, ela é refeita.
const CEDO: f32 = 0.25;
/// Menos voz do que isso é estalo ou ruído.
const MENOR_FALA: usize = 6;
/// Enquanto o app fala, só interrompe quem fala por este tempo.
const POR_CIMA: usize = 7;
/// Guardado de antes de o detector notar a voz, para não perder a primeira sílaba.
const ANTES: usize = 16;
/// O volume que conta é o maior destas últimas janelas: uma sílaba fraca no meio da frase não é uma pausa.
const FOLEGO: usize = 6;
/// Já falando, a voz pode baixar um pouco (dB) sem ser cortada.
const FOLGA: f32 = 4.0;
/// Com corte, guarda menos de antes da fala, para não levar junto a voz de quem está longe.
const ANTES_COM_CORTE: usize = 8;
/// Ninguém dita sem respirar por mais do que isso: é um som contínuo.
const MAIOR_FALA: f32 = 180.0;
/// Do som sair do programa até voltar pelo microfone. O cancelador ajusta o resto.
const ATRASO_DO_ECO: i32 = 80;

/// Escuta até ser solta.
pub struct Escuta {
    fim: Arc<AtomicBool>,
    pausa: Arc<AtomicBool>,
    boca: Arc<Boca>,
}

impl Escuta {
    pub fn nova(pasta: PathBuf, escolha: Escolha, captacao: Arc<Captacao>, boca: Arc<Boca>, avisar: Avisar) -> Self {
        let (fim, pausa) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (f, p, b) = (fim.clone(), pausa.clone(), boca.clone());
        let (envio, chegada) = channel();
        *boca.fila.eco.lock().unwrap() = Some(envio.clone());
        std::thread::spawn(move || {
            if let Err(e) = escutar(&pasta, escolha, captacao, &b, &avisar, &f, &p, envio, &chegada)
                && !f.load(SeqCst)
            {
                avisar(Aviso::SemMicrofone(format!("{e:#}")));
            }
        });
        Self { fim, pausa, boca }
    }

    pub fn pausar(&self, sim: bool) {
        self.pausa.store(sim, SeqCst);
    }
}

impl Drop for Escuta {
    fn drop(&mut self) {
        self.fim.store(true, SeqCst);
        *self.boca.fila.eco.lock().unwrap() = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn escutar(pasta: &Path, escolha: Escolha, captacao: Arc<Captacao>, boca: &Boca, avisar: &Avisar, fim: &AtomicBool, pausa: &AtomicBool, envio: Sender<Som>, chegada: &Receiver<Som>) -> Result<()> {
    let (trabalhos, fila) = channel();
    let (p, e) = (pasta.join(escolha.whisper.arquivo()), envio.clone());
    std::thread::spawn(move || transcrever(&p, escolha.idioma, &fila, &e));
    let (mut _mic, taxa) = som::microfone(envio.clone())?;
    let mut o = Ouvido::novo(pasta, taxa, captacao)?;
    let mut tentativas = 0;
    loop {
        let som = match chegada.recv_timeout(Duration::from_secs(4)) {
            _ if fim.load(SeqCst) => return Ok(()),
            Ok(s) => s,
            Err(RecvTimeoutError::Timeout) => bail!(t!("o microfone parou de mandar som")),
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        let mut fatos = Vec::new();
        match som {
            Som::WhisperPronto => avisar(Aviso::Pronto),
            Som::Tocou(x, taxa) => o.tocou(&x, taxa),
            Som::Ouviu(x) => {
                tentativas = 0;
                fatos = o.ouviu(&x, boca.falando(), pausa.load(SeqCst));
            }
            Som::Texto(n, t) => fatos.extend(o.chegou(n, t?)),
            Som::Quebrou(porque) => {
                // trocou de fone: tenta o que for o padrão agora
                tentativas += 1;
                if tentativas > 5 {
                    bail!(tf!("o microfone parou: {porque}"));
                }
                std::thread::sleep(Duration::from_millis(400));
                let (m, taxa) = som::microfone(envio.clone())?;
                _mic = m;
                o.trocar_taxa(taxa)?;
            }
        }
        for f in fatos {
            match f {
                Fato::Transcrever(n, x) => drop(trabalhos.send((n, x))),
                Fato::Avisar(a) => {
                    if a == Aviso::Interrompeu {
                        boca.calar();
                    }
                    avisar(a);
                }
            }
        }
    }
}

#[derive(Debug)]
pub enum Fato {
    Transcrever(u32, Vec<f32>),
    Avisar(Aviso),
}

struct Fala {
    som: Vec<f32>,
    /// Janelas com voz e, no fim, seguidas sem voz.
    voz: usize,
    quieto: usize,
    /// A transcrição adiantada.
    cedo: Option<u32>,
}

/// A parte sem aparelhos nem threads, que os testes alimentam com gravações.
pub struct Ouvido {
    apm: AudioProcessing,
    taxa: u32,
    /// O que ainda não encheu um quadro de 10 ms: do microfone, das caixas, e já limpo.
    cru: Vec<f32>,
    tocado: Vec<f32>,
    limpo: Vec<f32>,
    vad: VoiceActivityDetector,
    captacao: Arc<Captacao>,
    /// O volume das últimas janelas, em dB, e quantas já passaram desde a última medida contada.
    volumes: VecDeque<f32>,
    sem_contar: usize,
    antes: VecDeque<Vec<f32>>,
    fala: Option<Fala>,
    /// Janelas seguidas com voz.
    seguidas: usize,
    ultima: u32,
    /// Transcrições que valem (a frase terminou) e a adiantada que já ficou pronta.
    valem: HashSet<u32>,
    pronta: Option<(u32, String)>,
}

fn cancelador(taxa: u32) -> AudioProcessing {
    AudioProcessing::builder()
        .config(Config { echo_canceller: Some(EchoCanceller::default()), noise_suppression: Some(NoiseSuppression::default()), high_pass_filter: Some(HighPassFilter::default()), ..Default::default() })
        .capture_config(StreamConfig::new(taxa, 1))
        .render_config(StreamConfig::new(48_000, 1))
        .build()
}

impl Ouvido {
    pub fn novo(pasta: &Path, taxa: u32, captacao: Arc<Captacao>) -> Result<Self> {
        let c = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(pasta.join(DETECTOR).display().to_string()),
                threshold: 0.5, min_silence_duration: ATRASO, min_speech_duration: 0.1, window_size: JANELA as i32, max_speech_duration: MAIOR_FALA,
            },
            sample_rate: TAXA as i32,
            num_threads: 1,
            ..Default::default()
        };
        let vad = VoiceActivityDetector::create(&c, MAIOR_FALA + 20.0).context(t!("não consegui carregar o detector de fala; baixe de novo em Configurações, aba Voz"))?;
        Ok(Self {
            apm: cancelador(taxa), taxa, cru: Vec::new(), tocado: Vec::new(), limpo: Vec::new(), vad, captacao, volumes: VecDeque::new(), sem_contar: 0, antes: VecDeque::new(),
            fala: None, seguidas: 0, ultima: 0, valem: HashSet::new(), pronta: None,
        })
    }

    fn trocar_taxa(&mut self, taxa: u32) -> Result<()> {
        if taxa < 8_000 {
            bail!(tf!("o microfone grava numa taxa baixa demais ({taxa} Hz)"));
        }
        (self.apm, self.taxa) = (cancelador(taxa), taxa);
        self.cru.clear();
        Ok(())
    }

    pub fn tocou(&mut self, x: &[f32], taxa: u32) {
        self.tocado.extend_from_slice(x);
        let (c, n) = (StreamConfig::new(taxa, 1), taxa as usize / 100);
        let mut fora = vec![0.0; n];
        let inteiros = self.tocado.len() / n * n;
        for q in self.tocado[..inteiros].chunks_exact(n) {
            let _ = self.apm.process_render_f32_with_config(&[q], &c, &c, &mut [&mut fora]);
        }
        self.tocado.drain(..inteiros);
    }

    /// `ocupado`: o app está falando. `pausa`: ignora o que ouvir.
    pub fn ouviu(&mut self, x: &[f32], ocupado: bool, pausa: bool) -> Vec<Fato> {
        self.cru.extend_from_slice(x);
        let (de, para, n) = (StreamConfig::new(self.taxa, 1), StreamConfig::new(TAXA as u32, 1), self.taxa as usize / 100);
        let inteiros = self.cru.len() / n * n;
        for q in self.cru[..inteiros].chunks_exact(n) {
            let mut sai = [0.0; TAXA / 100];
            let _ = self.apm.set_stream_delay_ms(ATRASO_DO_ECO);
            if self.apm.process_capture_f32_with_config(&[q], &de, &para, &mut [&mut sai]).is_ok() {
                self.limpo.extend_from_slice(&sai);
            }
        }
        self.cru.drain(..inteiros);
        let mut fatos = Vec::new();
        while self.limpo.len() >= JANELA {
            let j: Vec<f32> = self.limpo.drain(..JANELA).collect();
            self.janela(j, ocupado, pausa, &mut fatos);
        }
        fatos
    }

    /// Se a janela tem volume de quem está perto. No começo da fala é mais exigente do que no meio.
    fn perto(&mut self, j: &[f32], fatos: &mut Vec<Fato>) -> bool {
        let energia = j.iter().map(|v| v * v).sum::<f32>() / j.len() as f32;
        self.volumes.push_back(10.0 * energia.max(1e-10).log10());
        if self.volumes.len() > FOLEGO {
            self.volumes.pop_front();
        }
        let volume = self.volumes.iter().copied().fold(f32::MIN, f32::max);
        let minimo = self.captacao.minimo.load(Relaxed) as f32;
        self.sem_contar += 1;
        if self.sem_contar >= 3 && self.captacao.medir.load(Relaxed) {
            self.sem_contar = 0;
            fatos.push(Fato::Avisar(Aviso::Nivel(volume, volume >= minimo)));
        }
        volume >= if self.fala.is_some() { minimo - FOLGA } else { minimo }
    }

    fn janela(&mut self, mut j: Vec<f32>, ocupado: bool, pausa: bool, fatos: &mut Vec<Fato>) {
        self.vad.accept_waveform(&j);
        self.vad.clear(); // os trechos que ele separa não são usados
        let perto = self.perto(&j, fatos);
        let voz = self.vad.detected() && perto;
        let com_corte = self.captacao.minimo.load(Relaxed) > CAPTA_TUDO;
        self.seguidas = if voz { self.seguidas + 1 } else { 0 };
        if pausa {
            if self.fala.take().is_some() {
                fatos.push(Fato::Avisar(Aviso::Fala(false)));
            }
            self.antes.clear();
            self.seguidas = 0;
            return;
        }
        let Some(f) = &mut self.fala else {
            self.antes.push_back(j);
            if self.seguidas >= if ocupado { POR_CIMA } else { 1 } {
                if ocupado {
                    fatos.push(Fato::Avisar(Aviso::Interrompeu));
                }
                fatos.push(Fato::Avisar(Aviso::Fala(true)));
                self.fala = Some(Fala { som: self.antes.drain(..).flatten().collect(), voz: self.seguidas, quieto: 0, cedo: None });
            } else {
                let cabem = if com_corte { ANTES_COM_CORTE } else { ANTES };
                self.antes.drain(..self.antes.len().saturating_sub(cabem));
            }
            return;
        };
        if !perto {
            // quem está longe não entra na pausa de quem está perto
            j.iter_mut().for_each(|v| *v *= 0.03);
        }
        f.som.extend_from_slice(&j);
        let demais = f.som.len() as f32 > MAIOR_FALA * TAXA as f32;
        if voz && !demais {
            f.voz += 1;
            f.quieto = 0;
            f.cedo = None;
            return;
        }
        f.quieto += 1;
        let calado = ATRASO + f.quieto as f32 / SEGUNDO;
        let vale = f.voz >= MENOR_FALA;
        if f.cedo.is_none() && vale && (calado >= CEDO || demais) {
            self.ultima += 1;
            f.cedo = Some(self.ultima);
            fatos.push(Fato::Transcrever(self.ultima, f.som.clone()));
        }
        if calado < self.captacao.silencio.load(Relaxed) as f32 / 1000.0 && !demais {
            return;
        }
        let cedo = f.cedo;
        self.fala = None;
        fatos.push(Fato::Avisar(Aviso::Fala(false)));
        if let Some(n) = cedo {
            match self.pronta.take() {
                Some((p, t)) if p == n => fatos.push(Fato::Avisar(Aviso::Ouviu(t))),
                _ => {
                    self.valem.insert(n);
                    fatos.push(Fato::Avisar(Aviso::Entendendo));
                }
            }
        }
    }

    /// Uma transcrição ficou pronta: vale se a frase terminou; se ainda pode continuar, espera.
    pub fn chegou(&mut self, n: u32, t: String) -> Option<Fato> {
        if self.valem.remove(&n) {
            return Some(Fato::Avisar(Aviso::Ouviu(t)));
        }
        if self.fala.as_ref().is_some_and(|f| f.cedo == Some(n)) {
            self.pronta = Some((n, t));
        }
        None
    }
}

fn transcrever(modelo: &Path, idioma: Idioma, fila: &Receiver<(u32, Vec<f32>)>, envio: &Sender<Som>) {
    let mut w = match Whisper::abrir(modelo, idioma) {
        Ok(w) => w,
        Err(e) => return drop(envio.send(Som::Texto(0, Err(e)))),
    };
    let _ = envio.send(Som::WhisperPronto);
    while let Ok((n, x)) = fila.recv() {
        if envio.send(Som::Texto(n, w.transcrever(x))).is_err() {
            return;
        }
    }
}

pub struct Whisper(whisper_rs::WhisperState, Idioma);

impl Whisper {
    pub fn abrir(modelo: &Path, idioma: Idioma) -> Result<Self> {
        #[cfg(target_arch = "x86_64")]
        if !(is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c")) {
            bail!(t!("a transcrição precisa de um processador com AVX2 (de 2013 em diante)"));
        }
        whisper_rs::install_logging_hooks(); // sem isto ele escreve tudo no terminal
        let c = WhisperContext::new_with_params(modelo, WhisperContextParameters::default()).context(t!("não consegui carregar o Whisper; baixe de novo em Configurações, aba Voz"))?;
        Ok(Self(c.create_state()?, idioma))
    }

    pub fn transcrever(&mut self, mut x: Vec<f32>) -> Result<String> {
        // a janela acompanha o tamanho da fala (50 posições por segundo), e não os 30 s fixos: até cinco vezes mais rápido
        let janela = ((x.len() as f32 / TAXA as f32 + 1.5) * 50.0) as i32;
        x.resize(x.len().max(TAXA * 11 / 10), 0.0);
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_audio_ctx(janela.clamp(256, 1500));
        p.set_language(Some(self.1.chave()));
        if let Some(t) = self.1.antes() {
            p.set_initial_prompt(t);
        }
        p.set_no_context(true);
        p.set_suppress_nst(true);
        p.set_n_threads(std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).clamp(2, 8)) as i32);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);
        self.0.full(p, &x)?;
        let t = self.0.as_iter().map(|s| Ok(s.to_str_lossy()?.into_owned())).collect::<Result<String>>()?;
        Ok(texto::transcrito(&t))
    }
}
