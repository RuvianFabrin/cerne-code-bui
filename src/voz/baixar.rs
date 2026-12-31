//! O que a voz precisa, baixado de uma vez quando o usuário pede: igual no Linux e no Windows.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};

use super::idioma::Idioma;
use crate::lingua::{Texto, fixo, t, tf};

struct Peca {
    nome: Texto,
    url: &'static str,
    bytes: u64,
    sha: &'static str,
    /// O que ela deixa na pasta da voz.
    destino: &'static str,
}

pub const DETECTOR: &str = "silero_vad.onnx";
/// O tamanho do Whisper: quanto maior, menos erra e mais demora a cada frase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tamanho {
    Baixo,
    #[default]
    Medio,
    Alto,
}

impl Tamanho {
    pub const TODOS: [Self; 3] = [Self::Baixo, Self::Medio, Self::Alto];

    /// Como fica guardado nas preferências.
    pub fn chave(self) -> &'static str {
        match self {
            Self::Baixo => "baixo",
            Self::Medio => "medio",
            Self::Alto => "alto",
        }
    }

    pub fn ler(chave: &str) -> Option<Self> {
        Self::TODOS.into_iter().find(|t| t.chave() == chave)
    }

    fn peca(self) -> &'static Peca {
        &WHISPERS[self as usize]
    }

    pub fn arquivo(self) -> &'static str {
        self.peca().destino
    }

    pub fn bytes(self) -> u64 {
        self.peca().bytes
    }

    pub fn baixado(self, pasta: &Path) -> bool {
        pasta.join(self.arquivo()).exists()
    }
}

// O large-v3-turbo ficou de fora: com a janela encurtada de `Whisper::transcrever` ele repete frases, e ainda é mais lento
// do que o medium num processador. Os tempos e erros saem de `compara_os_whispers`.
const WHISPERS: [Peca; 3] = [
    Peca {
        nome: fixo!("o Whisper"),
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base-q5_1.bin",
        bytes: 59_707_625,
        sha: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898",
        destino: "ggml-base-q5_1.bin",
    },
    Peca {
        nome: fixo!("o Whisper"),
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
        bytes: 190_085_487,
        sha: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
        destino: "ggml-small-q5_1.bin",
    },
    Peca {
        nome: fixo!("o Whisper"),
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium-q5_0.bin",
        bytes: 539_212_467,
        sha: "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f",
        destino: "ggml-medium-q5_0.bin",
    },
];

/// O que serve a qualquer escolha.
const COMUM: Peca = Peca {
    nome: fixo!("o detector de fala"),
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx",
    bytes: 643_854,
    sha: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
    destino: DETECTOR,
};

/// Do pacote do Piper ao que ele deixa na pasta, que tem o mesmo nome.
macro_rules! voz {
    ($nome:literal, $bytes:literal, $sha:literal) => {
        Peca {
            nome: fixo!("a voz (Piper)"),
            url: concat!("https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-", $nome, ".tar.bz2"),
            bytes: $bytes,
            sha: $sha,
            destino: concat!("vits-piper-", $nome),
        }
    };
}

/// Na ordem de `Idioma::TODOS`. Todas de uso livre: há outras melhores no catálogo que proíbem o uso comercial.
const VOZES: [Peca; 7] = [
    voz!("pt_BR-faber-medium", 67_183_065, "7add3f923ad6bc25ca8a192805fd1a64d1b3893e4611c4a9719545a825039a83"),
    voz!("en_US-ljspeech-high", 115_817_679, "00c6408d2409050312193b0d40ae07fde28af7d3d45a56efcc55440db516b935"),
    voz!("zh_CN-chaowen-medium", 60_443_846, "1b69bdcf10bb6331c7f8a7591940febeb175c6bb86caa3802d96531f8e4ad211"),
    voz!("es_ES-davefx-medium", 67_184_952, "a3f6beb54a9cb893279f72978a22f807a4d9fc9c7848157b524d5cc7b7f58b22"),
    voz!("de_DE-thorsten-high", 115_591_546, "dd4ed1b0d42c30a1a4862fc2b243e8044d52b8889c9ff3d1e99e92028888bc4a"),
    voz!("it_IT-paola-medium", 67_221_173, "7541f75778afa164e44e34baaef63befad7698595df26a95ca944b63ef1a16b4"),
    voz!("fr_FR-siwis-medium", 67_207_459, "375909aa30842b3a4efa10b1beb1d761af792960ae6873b4d53889f96c66195b"),
];

/// O que a voz usa: juntos, porque só valem depois de os dois estarem no computador.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Escolha {
    pub whisper: Tamanho,
    pub idioma: Idioma,
}

impl Idioma {
    fn peca(self) -> &'static Peca {
        &VOZES[self as usize]
    }

    /// A pasta da voz dele.
    pub fn arquivo(self) -> &'static str {
        self.peca().destino
    }

    pub fn bytes(self) -> u64 {
        self.peca().bytes
    }

    pub fn baixado(self, pasta: &Path) -> bool {
        pasta.join(self.arquivo()).exists()
    }
}

fn faltam(pasta: &Path, e: Escolha) -> Vec<&'static Peca> {
    [&COMUM, e.idioma.peca(), e.whisper.peca()].into_iter().filter(|p| !pasta.join(p.destino).exists()).collect()
}

/// Quantos bytes ainda é preciso baixar para usar esta escolha.
pub fn falta(pasta: &Path, e: Escolha) -> u64 {
    faltam(pasta, e).iter().map(|p| p.bytes).sum()
}

/// Cada peça só ganha o nome certo depois de conferida: existir basta.
pub fn instalada(pasta: &Path, e: Escolha) -> bool {
    faltam(pasta, e).is_empty()
}

/// `avisar` recebe o nome da peça e quantos bytes já vieram, dos que `falta` dizia.
pub async fn baixar(pasta: PathBuf, e: Escolha, avisar: impl Fn(&'static str, u64) + Send) -> Result<()> {
    std::fs::create_dir_all(&pasta).with_context(|| tf!("criando {}", pasta.display()))?;
    let cliente = reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(20)).read_timeout(std::time::Duration::from_secs(60)).build()?;
    let mut feito = 0;
    for p in faltam(&pasta, e) {
        avisar(p.nome.t(), feito);
        let parte = pasta.join(format!("{}.parte", p.destino));
        trazer(&cliente, p.url, p.bytes, p.sha, &parte, |n| avisar(p.nome.t(), feito + n)).await.with_context(|| tf!("baixando {}", p.nome.t()))?;
        if p.url.ends_with(".tar.bz2") {
            let (de, em) = (parte.clone(), pasta.clone());
            tokio::task::spawn_blocking(move || extrair(&de, &em, p.destino)).await??;
        } else {
            std::fs::rename(&parte, pasta.join(p.destino))?;
        }
        feito += p.bytes;
    }
    avisar("", feito);
    Ok(())
}

/// Baixa um arquivo e só o deixa em `parte` se ele for o esperado.
pub async fn trazer(cliente: &reqwest::Client, url: &str, bytes: u64, sha: &str, parte: &Path, avisar: impl Fn(u64)) -> Result<()> {
    let resposta = cliente.get(url).send().await?.error_for_status()?;
    let mut arquivo = std::fs::File::create(parte)?;
    let (mut soma, mut veio, mut avisado) = (Sha256::new(), 0, 0);
    let mut pedacos = resposta.bytes_stream();
    while let Some(b) = pedacos.next().await {
        let b = b?;
        arquivo.write_all(&b)?;
        soma.update(&b);
        veio += b.len() as u64;
        if veio > bytes {
            break; // não é o arquivo esperado
        }
        if veio - avisado > 1_000_000 {
            avisado = veio;
            avisar(veio);
        }
    }
    drop(arquivo);
    if format!("{:x}", soma.finalize()) != sha {
        let _ = std::fs::remove_file(parte);
        bail!(tf!("o arquivo não chegou como devia (vieram {veio} de {bytes} bytes); tente de novo"));
    }
    Ok(())
}

/// Numa pasta à parte, para uma extração interrompida não passar por voz instalada.
fn extrair(parte: &Path, pasta: &Path, nome: &str) -> Result<()> {
    let obra = pasta.join("extraindo");
    if obra.exists() {
        std::fs::remove_dir_all(&obra)?;
    }
    let dados = std::io::BufReader::new(std::fs::File::open(parte)?);
    tar::Archive::new(bzip2::read::BzDecoder::new(dados)).unpack(&obra).context(t!("descompactando a voz"))?;
    std::fs::rename(obra.join(nome), pasta.join(nome))?;
    std::fs::remove_dir_all(&obra)?;
    std::fs::remove_file(parte)?;
    Ok(())
}

/// Apaga o que `baixar` pôs na pasta, com todos os tamanhos do Whisper e todos os idiomas.
pub fn remover(pasta: &Path) -> Result<()> {
    for p in [COMUM].iter().chain(&VOZES).chain(&WHISPERS) {
        let _ = std::fs::remove_file(pasta.join(format!("{}.parte", p.destino)));
        let d = pasta.join(p.destino);
        if d.is_dir() {
            std::fs::remove_dir_all(d)?;
        } else if d.exists() {
            std::fs::remove_file(d)?;
        }
    }
    Ok(())
}
