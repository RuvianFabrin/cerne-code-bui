//! Quem fala: o Piper sintetiza frase por frase, e a seguinte fica pronta enquanto a anterior toca.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use sherpa_onnx::{GenerationConfig, LinearResampler, OfflineTts, OfflineTtsConfig, OfflineTtsModelConfig, OfflineTtsVitsModelConfig};

use super::baixar::FABER;
use super::som::{self, Fila};
use super::{Aviso, Avisar};

/// Sem falar por esse tempo, solta a voz (uns 100 MB) e a saída de som.
const OCIOSA: Duration = Duration::from_secs(60);

enum Pedido {
    Aquecer,
    Dizer(u64, String),
}

pub struct Boca {
    pasta: PathBuf,
    avisar: Avisar,
    pub fila: Arc<Fila>,
    /// Muda a cada `calar`: o que foi pedido antes não vale mais.
    vez: Arc<AtomicU64>,
    falando: Arc<AtomicBool>,
    /// A thread começa no primeiro pedido.
    pedidos: Mutex<Option<Sender<Pedido>>>,
}

impl Boca {
    pub fn nova(pasta: PathBuf, avisar: Avisar) -> Self {
        Self { pasta, avisar, fila: Arc::default(), vez: Arc::default(), falando: Arc::default(), pedidos: Mutex::default() }
    }

    fn pedir(&self, p: Pedido) {
        let mut pedidos = self.pedidos.lock().unwrap();
        let envio = pedidos.get_or_insert_with(|| {
            let (envio, chegada) = channel();
            let t = Trabalho { pasta: self.pasta.clone(), avisar: self.avisar.clone(), fila: self.fila.clone(), vez: self.vez.clone(), falando: self.falando.clone() };
            std::thread::spawn(move || t.rodar(&chegada));
            envio
        });
        let _ = envio.send(p);
    }

    pub fn aquecer(&self) {
        self.pedir(Pedido::Aquecer);
    }

    pub fn dizer(&self, frase: String) {
        self.pedir(Pedido::Dizer(self.vez.load(SeqCst), frase));
    }

    pub fn calar(&self) {
        // com a fila na mão, para uma frase recém-sintetizada não entrar depois da limpeza
        let mut a = self.fila.amostras.lock().unwrap();
        self.vez.fetch_add(1, SeqCst);
        a.clear();
    }

    pub fn falando(&self) -> bool {
        self.falando.load(SeqCst)
    }
}

struct Trabalho {
    pasta: PathBuf,
    avisar: Avisar,
    fila: Arc<Fila>,
    vez: Arc<AtomicU64>,
    falando: Arc<AtomicBool>,
}

impl Trabalho {
    fn rodar(&self, chegada: &Receiver<Pedido>) {
        let (mut voz, mut caixas): (Option<Voz>, Option<(cpal::Stream, u32)>) = (None, None);
        let quebrou = Arc::new(AtomicBool::new(false));
        let mut usada = Instant::now();
        loop {
            let falando = self.falando.load(SeqCst);
            let pedido = if voz.is_none() && caixas.is_none() && !falando {
                chegada.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                chegada.recv_timeout(Duration::from_millis(if falando { 50 } else { 1000 }))
            };
            if quebrou.swap(false, SeqCst) {
                caixas = None; // reabre no aparelho que for o padrão agora
            }
            match pedido {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(p) => {
                    usada = Instant::now();
                    if let Pedido::Dizer(vez, _) = &p {
                        if *vez != self.vez.load(SeqCst) {
                            continue;
                        }
                        self.mudar(true);
                    }
                    if let Err(e) = self.atender(p, &mut voz, &mut caixas, &quebrou) {
                        self.vez.fetch_add(1, SeqCst); // as outras frases dariam o mesmo erro
                        (self.avisar)(Aviso::SemVoz(format!("{e:#}")));
                    }
                    continue; // há outra frase esperando? só depois dela se sabe se acabou
                }
            }
            if !self.fila.amostras.lock().unwrap().is_empty() {
                usada = Instant::now();
            } else {
                self.mudar(false);
                if usada.elapsed() > OCIOSA && self.fila.eco.lock().unwrap().is_none() {
                    (voz, caixas) = (None, None);
                }
            }
        }
    }

    fn mudar(&self, falando: bool) {
        if self.falando.swap(falando, SeqCst) != falando {
            (self.avisar)(Aviso::Falando(falando));
        }
    }

    fn atender(&self, p: Pedido, voz: &mut Option<Voz>, caixas: &mut Option<(cpal::Stream, u32)>, quebrou: &Arc<AtomicBool>) -> Result<()> {
        if voz.is_none() {
            *voz = Some(Voz::abrir(&self.pasta)?);
        }
        if caixas.is_none() {
            let q = quebrou.clone();
            *caixas = Some(som::caixas(self.fila.clone(), move || q.store(true, SeqCst))?);
        }
        let (Some(voz), Some((_, taxa)), Pedido::Dizer(vez, frase)) = (voz, caixas, p) else { return Ok(()) };
        let x = voz.falar(&frase, *taxa)?;
        let mut a = self.fila.amostras.lock().unwrap();
        if vez == self.vez.load(SeqCst) {
            a.extend(x);
        }
        Ok(())
    }
}

pub struct Voz(OfflineTts);

impl Voz {
    pub fn abrir(pasta: &Path) -> Result<Self> {
        let onde = pasta.join(FABER);
        let em = |nome: &str| Some(onde.join(nome).display().to_string());
        let c = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                // a variação que o Piper usa com esta voz
                vits: OfflineTtsVitsModelConfig {
                    model: em("pt_BR-faber-medium.onnx"), tokens: em("tokens.txt"), data_dir: em("espeak-ng-data"),
                    noise_scale: 0.667, noise_scale_w: 0.8, length_scale: 1.0, ..Default::default()
                },
                num_threads: 4,
                ..Default::default()
            },
            ..Default::default()
        };
        Ok(Self(OfflineTts::create(&c).context("não consegui carregar a voz; baixe de novo em Configurações, aba Voz")?))
    }

    /// Mono, na taxa pedida.
    pub fn falar(&self, frase: &str, taxa: u32) -> Result<Vec<f32>> {
        // um zero no meio derrubaria o programa: a biblioteca é em C
        let a = self.0.generate_with_config(&frase.replace('\0', " "), &GenerationConfig::default(), None::<fn(&[f32], f32) -> bool>).context("a voz não respondeu")?;
        if a.sample_rate() as u32 == taxa {
            return Ok(a.samples().to_vec());
        }
        Ok(LinearResampler::create(a.sample_rate(), taxa as i32).context("taxa de som não aceita")?.resample(a.samples(), true))
    }
}
