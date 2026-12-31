//! O microfone e a saída de som do sistema (ALSA/PipeWire no Linux, WASAPI no Windows).

use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, Stream};
use crate::lingua::{t, tf};

/// O que chega a quem escuta, na ordem em que aconteceu: o cancelador de eco depende dela.
pub enum Som {
    Ouviu(Vec<f32>),
    /// O que acabou de sair nas caixas, e a taxa.
    Tocou(Vec<f32>, u32),
    /// O aparelho sumiu ou mudou.
    Quebrou(String),
    Texto(u32, Result<String>),
    WhisperPronto,
}

/// O que falta tocar.
#[derive(Default)]
pub struct Fila {
    pub amostras: Mutex<VecDeque<f32>>,
    /// Quem escuta precisa saber o que foi tocado.
    pub eco: Mutex<Option<Sender<Som>>>,
}

macro_rules! no_formato {
    ($formato:expr, $f:ident($($a:expr),*)) => {
        match $formato {
            SampleFormat::F32 => $f::<f32>($($a),*),
            SampleFormat::I16 => $f::<i16>($($a),*),
            SampleFormat::I32 => $f::<i32>($($a),*),
            SampleFormat::U16 => $f::<u16>($($a),*),
            SampleFormat::U8 => $f::<u8>($($a),*),
            SampleFormat::F64 => $f::<f64>($($a),*),
            f => bail!(tf!("o aparelho usa um formato de som que não conheço ({f})")),
        }
    };
}

/// Perdeu um pedaço ou não ganhou prioridade: o som continua.
fn passageiro(e: &cpal::Error) -> bool {
    matches!(e.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged)
}

/// Devolve também a taxa em que ele grava.
pub fn microfone(envio: Sender<Som>) -> Result<(Stream, u32)> {
    let d = cpal::default_host().default_input_device().context(t!("nenhum microfone encontrado"))?;
    let c = d.default_input_config().context(t!("o microfone não respondeu"))?;
    let taxa = c.sample_rate();
    let s = no_formato!(c.sample_format(), gravar(&d, c.config(), envio)).context(t!("não consegui abrir o microfone"))?;
    s.play()?;
    Ok((s, taxa))
}

fn gravar<T: SizedSample>(d: &cpal::Device, c: cpal::StreamConfig, envio: Sender<Som>) -> Result<Stream>
where
    f32: FromSample<T>,
{
    let canais = c.channels.max(1) as usize;
    let quebra = envio.clone();
    Ok(d.build_input_stream(
        c,
        move |x: &[T], _: &_| {
            let mono = x.chunks_exact(canais).map(|q| q.iter().map(|&a| f32::from_sample_(a)).sum::<f32>() / canais as f32).collect();
            let _ = envio.send(Som::Ouviu(mono));
        },
        move |e| {
            if !passageiro(&e) {
                let _ = quebra.send(Som::Quebrou(e.to_string()));
            }
        },
        None,
    )?)
}

/// `quebrou` é chamado se o aparelho sumir.
pub fn caixas(fila: Arc<Fila>, quebrou: impl Fn() + Send + 'static) -> Result<(Stream, u32)> {
    let d = cpal::default_host().default_output_device().context(t!("nenhuma saída de som encontrada"))?;
    let c = d.default_output_config().context(t!("a saída de som não respondeu"))?;
    let taxa = c.sample_rate();
    let s = no_formato!(c.sample_format(), tocar(&d, c.config(), fila, quebrou)).context(t!("não consegui abrir a saída de som"))?;
    s.play()?;
    Ok((s, taxa))
}

fn tocar<T: SizedSample + FromSample<f32>>(d: &cpal::Device, c: cpal::StreamConfig, fila: Arc<Fila>, quebrou: impl Fn() + Send + 'static) -> Result<Stream> {
    let (canais, taxa) = (c.channels.max(1) as usize, c.sample_rate);
    Ok(d.build_output_stream(
        c,
        move |saida: &mut [T], _: &_| {
            let n = saida.len() / canais;
            let mut mono = vec![0.0; n];
            {
                let mut a = fila.amostras.lock().unwrap();
                let k = n.min(a.len());
                for (m, x) in mono.iter_mut().zip(a.drain(..k)) {
                    *m = x;
                }
            }
            for (q, &m) in saida.chunks_exact_mut(canais).zip(&mono) {
                q.fill(T::from_sample(m));
            }
            if let Some(e) = &*fila.eco.lock().unwrap() {
                let _ = e.send(Som::Tocou(mono, taxa));
            }
        },
        move |e| {
            if !passageiro(&e) {
                quebrou();
            }
        },
        None,
    )?)
}
