use std::path::PathBuf;

use super::ouvido::{Fato, Ouvido, Whisper};
use super::texto::{Cortador, frases, transcrito};
use super::*;

#[test]
fn fala_sem_os_sinais_do_markdown() {
    assert_eq!(frases("## Resultado\n\n**Pronto**: `a.rs` com _ênfase_ e [site](https://x.com/a).\n- item *um* ✅\n- [x] feito\n"), ["Resultado.", "Pronto:", "a.rs com ênfase e site.", "item um.", "feito."]);
    assert_eq!(frases("- **Keynesianismo**: defende o Estado\n- **Liberalismo:** defende o mercado\n"), ["Keynesianismo:", "defende o Estado.", "Liberalismo: defende o mercado."]);
    assert_eq!(frases("| Campo | Valor |\n|---|---|\n| nome_do_campo | 3 |\n"), ["Campo, Valor.", "nome do campo, 3."]);
    assert_eq!(frases("Veja:\n```rust\nfn main() {}\n// a. b\n```\nFim."), ["Veja:", "O código está na tela.", "Fim."]);
    assert_eq!(frases("O Dr. Silva pagou 3.5 mil.\n1. primeiro"), ["O Dr. Silva pagou 3.5 mil.", "1. primeiro."]);
    assert_eq!(frases("Leia https://www.exemplo.com.br/a/b?c=1 hoje"), ["Leia exemplo.com.br hoje."]);
    assert_eq!(frases("![foto](/tmp/a.png)\n---\n"), Vec::<String>::new());
}

#[test]
fn corta_igual_chegando_aos_pedacos() {
    let t = "Olá! Tudo bem?\n\nO valor é 3.5, e **isto aqui** é uma frase comprida, com vírgulas suficientes para cortar antes do ponto. Veja [o site](https://a.b/c).\n\n```\nx. y. z.\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\nFim";
    let (mut c, mut ditas) = (Cortador::default(), Vec::new());
    for (i, l) in t.char_indices() {
        ditas.extend(c.avancar(&t[..i + l.len_utf8()], false));
    }
    ditas.extend(c.avancar(t, true));
    assert_eq!(ditas[..2], ["Olá!", "Tudo bem?"]);
    assert_eq!(ditas.join(" "), "Olá! Tudo bem? O valor é 3.5, e isto aqui é uma frase comprida, com vírgulas suficientes para cortar antes do ponto. Veja o site. O código está na tela. a, b. 1, 2. Fim.");
    assert!(c.avancar(t, true).is_empty());
}

#[test]
fn ignora_o_que_o_whisper_inventa() {
    assert_eq!(transcrito(" [Música] (risos) "), "");
    assert_eq!(transcrito("Legendas pela comunidade Amara.org"), "");
    assert_eq!(transcrito(" Que horas são? [BLANK_AUDIO]"), "Que horas são?");
}

/// `CERNE_BUI_VOZ`: a pasta com os modelos baixados. Sem ela os testes com som não rodam.
fn modelos() -> Option<PathBuf> {
    let p = std::env::var_os("CERNE_BUI_VOZ").map(PathBuf::from);
    if p.is_none() {
        eprintln!("sem CERNE_BUI_VOZ: pulado");
    }
    p
}

/// Passa `fala` (48 kHz) pelo ouvido em blocos de 10 ms. O que toca nas `caixas` vaza para o microfone 60 ms depois, a
/// um quarto do volume, até alguém interromper. Devolve o que ele avisou.
fn conversar(pasta: &std::path::Path, fala: &[f32], caixas: &[f32]) -> Vec<Aviso> {
    conversar_com(pasta, fala, caixas, Arc::default())
}

fn conversar_com(pasta: &std::path::Path, fala: &[f32], caixas: &[f32], captacao: Arc<Captacao>) -> Vec<Aviso> {
    const VAI: usize = 6;
    let (mut o, mut w) = (Ouvido::novo(pasta, 48_000, captacao).unwrap(), Whisper::abrir(&pasta.join(baixar::Tamanho::Medio.arquivo())).unwrap());
    let mut avisos = Vec::new();
    let mut interrompeu = false;
    let mut calou = usize::MAX;
    for (i, m) in fala.chunks(480).enumerate() {
        if interrompeu && calou == usize::MAX {
            calou = i;
        }
        let vazou = i.checked_sub(VAI).filter(|&k| k < calou).and_then(|k| caixas.get(k * 480..(k + 1) * 480));
        let m: Vec<f32> = m.iter().enumerate().map(|(j, v)| v + vazou.map_or(0.0, |x| x[j] * 0.25)).collect();
        let c = caixas.get(i * 480..(i + 1) * 480).filter(|_| !interrompeu);
        if let Some(c) = c {
            o.tocou(c, 48_000);
        }
        for f in o.ouviu(&m, c.is_some(), false) {
            match f {
                Fato::Transcrever(n, x) => {
                    let t = w.transcrever(x).unwrap();
                    if let Some(Fato::Avisar(a)) = o.chegou(n, t) {
                        avisos.push(a);
                    }
                }
                Fato::Avisar(a) => {
                    interrompeu |= a == Aviso::Interrompeu;
                    avisos.push(a);
                }
            }
        }
    }
    avisos
}

fn ouvidas(a: &[Aviso]) -> Vec<&str> {
    a.iter().filter_map(|a| if let Aviso::Ouviu(t) = a { Some(t.as_str()) } else { None }).collect()
}

#[test]
fn entende_a_propria_voz_e_nao_responde_ao_eco() {
    let Some(pasta) = modelos() else { return };
    let voz = boca::Voz::abrir(&pasta).unwrap();
    let silencio = |s: f32| vec![0.0; (s * 48_000.0) as usize];
    let t = std::time::Instant::now();
    let pergunta = voz.falar("Qual é a capital do Paraná?", 48_000).unwrap();
    println!("sintetizou {:.1} s em {:?}", pergunta.len() as f32 / 48_000.0, t.elapsed());

    // uma pergunta no silêncio
    let a = conversar(&pasta, &[silencio(1.0), pergunta.clone(), silencio(1.5)].concat(), &[]);
    println!("{a:?}");
    assert_eq!(ouvidas(&a).len(), 1);
    // a voz sintética varia, e o Whisper às vezes troca o começo mesmo no som limpo
    assert!(ouvidas(&a)[0].contains("do Paran"), "{a:?}");

    // só a voz do app no microfone: ninguém falou
    let resposta = voz.falar("A capital do Paraná é Curitiba. Ela fica no sul do Brasil, tem quase dois milhões de habitantes, e é conhecida pelos parques.", 48_000).unwrap();
    let calado = vec![0.0; resposta.len() + 72_000];
    let a = conversar(&pasta, &calado, &resposta);
    println!("eco: {a:?}");
    assert_eq!(ouvidas(&a), Vec::<&str>::new());

    // e alguém que fala por cima dela é ouvido
    let mut fala = calado;
    fala[3 * 48_000..][..pergunta.len()].copy_from_slice(&pergunta);
    let a = conversar(&pasta, &fala, &resposta);
    println!("por cima: {a:?}");
    assert!(a.contains(&Aviso::Interrompeu));
    assert!(ouvidas(&a).len() == 1 && !ouvidas(&a)[0].is_empty(), "{a:?}");
}

/// Uma pausa de 1 s separa duas frases ou não, conforme a espera escolhida.
#[test]
fn a_espera_decide_se_a_pausa_encerra_a_frase() {
    let Some(pasta) = modelos() else { return };
    let voz = boca::Voz::abrir(&pasta).unwrap();
    let uma = voz.falar("Rode os testes e me diga quais falharam.", 48_000).unwrap();
    let som = [vec![0.0; 48_000], uma.clone(), vec![0.0; 48_000], uma, vec![0.0; 120_000]].concat();
    for (silencio, frases) in [(600, 2), (2_000, 1)] {
        let a = conversar_com(&pasta, &som, &[], Arc::new(Captacao { silencio: silencio.into(), ..Default::default() }));
        assert_eq!(ouvidas(&a).len(), frases, "{silencio} ms: {a:?}");
    }
}

/// Uma peixaria ao fundo: alguém fala baixo o tempo todo, e o usuário, perto do microfone, uma vez só.
#[test]
fn com_o_corte_so_ouve_quem_esta_perto() {
    let Some(pasta) = modelos() else { return };
    let voz = boca::Voz::abrir(&pasta).unwrap();
    let longe = voz.falar("Hoje tem tilápia fresca, camarão rosa e sardinha na promoção. Pode chegar, freguesa, que o peixe acabou de sair do barco. Quem vai querer levar dois quilos?", 48_000).unwrap();
    let perto = voz.falar("Rode os testes e me diga quais falharam.", 48_000).unwrap();
    // 18 dB abaixo
    let mut som: Vec<f32> = longe.iter().map(|v| v * 0.125).collect();
    let entra = 3 * 48_000;
    for (s, p) in som[entra..].iter_mut().zip(&perto) {
        *s += p;
    }
    som.extend(vec![0.0; 72_000]);
    let ouvir = |minimo: i32| {
        let c = Captacao { minimo: minimo.into(), medir: true.into(), ..Default::default() };
        let a = conversar_com(&pasta, &som, &[], Arc::new(c));
        let picos = a.iter().filter_map(|a| if let Aviso::Nivel(n, _) = a { Some(*n) } else { None }).fold(f32::MIN, f32::max);
        println!("{minimo} dB: pico {picos:.0}, {:?}", ouvidas(&a));
        (picos, ouvidas(&a).join(" "))
    };
    let (pico, tudo) = ouvir(CAPTA_TUDO);
    let (_, so_perto) = ouvir(pico as i32 - 11);
    let peixe = ["tilápia", "camarão", "sardinha", "barco", "quilos", "freguesa"];
    assert!(peixe.iter().any(|p| tudo.to_lowercase().contains(p)), "{tudo}");
    assert!(so_perto.contains("testes") && !peixe.iter().any(|p| so_perto.to_lowercase().contains(p)), "{so_perto}");
}

/// Usa a internet: `cargo test --release baixa_a_voz -- --ignored`.
#[tokio::test]
#[ignore]
async fn baixa_a_voz() {
    let pasta = std::env::temp_dir().join(format!("cerne-voz-{}", std::process::id()));
    use baixar::Tamanho;
    // o segundo tamanho só traz o Whisper dele
    for (t, resto) in [(Tamanho::Baixo, 67_826_919), (Tamanho::Medio, 0)] {
        let falta = baixar::falta(&pasta, t);
        assert_eq!(falta, t.bytes() + resto);
        let visto = std::sync::Mutex::new(0);
        baixar::baixar(pasta.clone(), t, |_, n| *visto.lock().unwrap() = n).await.unwrap();
        assert!(*visto.lock().unwrap() == falta && baixar::instalada(&pasta, t) && !baixar::instalada(&pasta, Tamanho::Alto));
    }
    boca::Voz::abrir(&pasta).unwrap().falar("Pronto.", 48_000).unwrap();
    Whisper::abrir(&pasta.join(baixar::Tamanho::Medio.arquivo())).unwrap();
    baixar::remover(&pasta).unwrap();
    assert_eq!(std::fs::read_dir(&pasta).unwrap().count(), 0);
    std::fs::remove_dir(&pasta).unwrap();
}

/// Com os aparelhos de som de verdade: abre o microfone por 14 s e responde ao que ouvir.
/// `CERNE_BUI_VOZ=pasta cargo test --release escuta_de_verdade -- --ignored --nocapture`
#[test]
#[ignore]
fn escuta_de_verdade() {
    let Some(pasta) = modelos() else { return };
    let (envio, chegada) = std::sync::mpsc::channel();
    let inicio = std::time::Instant::now();
    let mut m = Motor::novo(pasta, Arc::new(move |a| drop(envio.send(a))));
    m.escutar(baixar::Tamanho::Medio);
    while inicio.elapsed().as_secs() < 14 {
        let Ok(a) = chegada.recv_timeout(std::time::Duration::from_millis(200)) else { continue };
        println!("{:6.2} s  {a:?}", inicio.elapsed().as_secs_f32());
        if let Aviso::Ouviu(t) = a {
            for f in texto::frases(&format!("Você disse: {t} Esta é uma resposta de teste, só para medir quanto tempo a voz demora para sair.")) {
                m.dizer(f);
            }
        }
    }
    m.parar();
}

/// Tempo e acerto de cada modelo do Whisper (`CERNE_BUI_WHISPERS`: arquivos separados por vírgula), com frases do Piper.
/// `cargo test --release compara_os_whispers -- --ignored --nocapture`
#[test]
#[ignore]
fn compara_os_whispers() {
    const FRASES: [&str; 6] = [
        "Mude o formato do arquivo para ponto md.",
        "Pesquise para mim as notícias de hoje sobre o socialismo e o neoliberalismo.",
        "Vou configurar a chave nas configurações.",
        "Crie um arquivo HTML bem bonito falando sobre esses dois temas, com um botão no topo para alternar entre o tema claro e o escuro.",
        "Rode os testes e me diga quais falharam.",
        "O que você sabe sobre a taxa de juros nos Estados Unidos?",
    ];
    let voz = boca::Voz::abrir(&modelos().unwrap()).unwrap();
    let sons: Vec<Vec<f32>> = FRASES.iter().map(|f| {
        // 16 kHz, com o silêncio que o ouvido deixa em volta
        let x = voz.falar(f, 48_000).unwrap();
        [vec![0.0; 6_000], x.chunks(3).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect(), vec![0.0; 5_000]].concat()
    }).collect();
    let palavras = |t: &str| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).map(String::from).collect::<Vec<_>>();
    for m in std::env::var("CERNE_BUI_WHISPERS").unwrap().split(',') {
        let t = std::time::Instant::now();
        let mut w = Whisper::abrir(m.as_ref()).unwrap();
        println!("## {m}: abriu em {:.1?}", t.elapsed());
        w.transcrever(sons[0].clone()).unwrap(); // a primeira ainda aquece
        let (mut erros, mut todas, mut tempo) = (0, 0, 0.0);
        for (f, x) in FRASES.iter().zip(&sons) {
            let t = std::time::Instant::now();
            let ouviu = w.transcrever(x.clone()).unwrap();
            let t = t.elapsed().as_secs_f32();
            let (certo, veio) = (palavras(f), palavras(&ouviu));
            // distância de edição entre as palavras
            let mut linha: Vec<usize> = (0..=veio.len()).collect();
            for (i, c) in certo.iter().enumerate() {
                let mut diagonal = std::mem::replace(&mut linha[0], i + 1);
                for (j, v) in veio.iter().enumerate() {
                    let novo = (diagonal + usize::from(c != v)).min(linha[j] + 1).min(linha[j + 1] + 1);
                    diagonal = std::mem::replace(&mut linha[j + 1], novo);
                }
            }
            println!("   {t:.2} s para {:.1} s de fala: {ouviu}", x.len() as f32 / 16_000.0);
            (erros, todas, tempo) = (erros + linha[veio.len()], todas + certo.len(), tempo + t);
        }
        println!("   média {:.2} s, {erros} de {todas} palavras erradas", tempo / FRASES.len() as f32);
    }
}
