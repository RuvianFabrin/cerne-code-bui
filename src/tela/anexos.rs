//! Os anexos da caixa de texto: ler fora da thread da tela, mostrar e montar a mensagem.

use std::path::{Path, PathBuf};

use super::*;
use crate::agente::mensagem;
use crate::anexos::{self, Conteudo};
use crate::models::ChatMessage;
use crate::provedor;
use crate::lingua::{t, tf};

pub(super) struct Anexo {
    id: u32,
    nome: String,
    estado: Estado,
}

#[cfg(test)]
impl Anexo {
    pub(super) fn id(&self) -> u32 {
        self.id
    }

    pub(super) fn terminou(&self) -> bool {
        !matches!(self.estado, Estado::Lendo)
    }
}

enum Estado {
    Lendo,
    Pronto(Conteudo, Option<Miniatura>),
    Erro(String),
}

/// Arquivo, largura e altura de uma imagem pronta para desenhar.
pub(crate) type Miniatura = (String, u32, u32);

/// O que falta para a mensagem com anexos sair.
pub(super) enum Envio {
    Pronto(Box<ChatMessage>, String),
    /// Ainda lendo, ou conferindo se o modelo aceita imagem: sai sozinha quando terminar.
    Depois,
    Recusado(String),
}

/// Onde as imagens viram arquivo para a tela desenhar. Pode ser apagada: é refeita do banco.
pub(super) fn cache(amb: &Ambiente) -> PathBuf {
    amb.pasta.join("cache")
}

pub(super) fn miniaturas(amb: &Ambiente, uris: &[String]) -> Vec<Miniatura> {
    uris.iter().filter_map(|u| anexos::em_arquivo(u, &cache(amb))).map(|(c, l, a)| (c.display().to_string(), l, a)).collect()
}

impl Tela {
    pub(super) fn anexar(&mut self, caminhos: Vec<PathBuf>, cx: &mut Context<Self>) {
        for c in caminhos {
            let nome = c.file_name().map_or_else(|| c.display().to_string(), |n| n.to_string_lossy().into_owned());
            self.ler_anexo(nome, move || anexos::ler(&c), cx);
        }
    }

    /// Ctrl+V: se há uma imagem copiada, ela vira anexo. O texto a própria caixa cola.
    pub(super) fn colar_imagem(&mut self, cx: &mut Context<Self>) {
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        self.fios.spawn_blocking(move || {
            if let Ok(i) = arboard::Clipboard::new().and_then(|mut c| c.get_image()) {
                envio.send(move |cx| tela.update(cx, |t, cx| t.ler_anexo(t!("imagem colada").into(), move || anexos::colada(i.width, i.height, i.bytes.into_owned()), cx)));
            }
        });
    }

    fn ler_anexo(&mut self, nome: String, ler: impl FnOnce() -> Result<Conteudo> + Send + 'static, cx: &mut Context<Self>) {
        self.ultimo_anexo += 1;
        let id = self.ultimo_anexo;
        self.anexos.push(Anexo { id, nome, estado: Estado::Lendo });
        let (tela, envio, amb) = (cx.entity(), cx.ui_sender(), self.amb.clone());
        self.fios.spawn_blocking(move || {
            let estado = match ler() {
                Ok(c) => {
                    let m = c.e_imagem.then(|| miniaturas(&amb, &c.imagens).pop()).flatten();
                    Estado::Pronto(c, m)
                }
                Err(e) => Estado::Erro(format!("{e:#}")),
            };
            envio.send(move |cx| {
                tela.update(cx, |t, cx| {
                    // pode ter sido tirado enquanto era lido
                    if let Some(a) = t.anexos.iter_mut().find(|a| a.id == id) {
                        a.estado = estado;
                        // o gerador não depende do modelo da conversa
                        if t.tem_figuras() && !t.imagem_direta {
                            t.conferir_visao(cx);
                        }
                        t.retomar_envio(cx);
                        cx.notify();
                    }
                });
            });
        });
        cx.notify();
    }

    fn tirar_anexo(&mut self, id: u32, cx: &mut Context<Self>) {
        self.anexos.retain(|a| a.id != id);
        self.retomar_envio(cx);
        cx.notify();
    }

    fn tem_figuras(&self) -> bool {
        self.anexos.iter().any(|a| matches!(&a.estado, Estado::Pronto(c, _) if !c.imagens.is_empty()))
    }

    /// A conexão e o modelo da sessão aberta.
    fn alvo_da_visao(&self) -> Option<(&Conexao, &str)> {
        let s = self.sessoes.get(self.atual).filter(|s| !s.modelo.is_empty())?;
        Some((self.conexoes.iter().find(|c| c.id == s.config.conexao())?, &s.modelo))
    }

    /// `None`: ainda não se sabe.
    fn ve_imagens(&self) -> Option<bool> {
        let (c, m) = self.alvo_da_visao()?;
        if self.banco.ve_imagens(c, m).unwrap_or(false) {
            return Some(true);
        }
        self.visao.get(&(c.id.clone(), m.to_string())).copied().flatten()
    }

    /// Pergunta ao servidor se o modelo aceita imagem. Só o "sim" fica gravado: o "não" pode mudar.
    fn conferir_visao(&mut self, cx: &mut Context<Self>) {
        let Some((conexao, modelo)) = self.alvo_da_visao().map(|(c, m)| (c.clone(), m.to_string())) else { return };
        let chave = (conexao.id.clone(), modelo.clone());
        if self.ve_imagens() == Some(true) || self.visao.get(&chave) == Some(&None) {
            return;
        }
        self.visao.insert(chave.clone(), None);
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        self.fios.spawn(async move {
            let c = conexao.clone();
            let r = match tokio::task::spawn_blocking(move || c.chave()).await {
                Ok(Ok(k)) => provedor::ve_imagens(&conexao.destino(), k, &modelo).await,
                Ok(Err(e)) => Err(e),
                Err(e) => Err(e.into()),
            };
            envio.send(move |cx| {
                tela.update(cx, |t, cx| {
                    match r {
                        Ok(ve) => {
                            if ve && let Err(e) = t.banco.guardar_que_ve(&conexao, &modelo) {
                                t.aviso = tf!("Não consegui gravar: {e:#}");
                            }
                            t.visao.insert(chave, Some(ve));
                        }
                        Err(e) => {
                            t.visao.remove(&chave);
                            t.enviar_depois = false;
                            t.aviso = tf!("Não consegui saber se o modelo aceita imagens: {e:#}");
                        }
                    }
                    t.retomar_envio(cx);
                    cx.notify();
                });
            });
        });
    }

    /// O usuário mandou enviar enquanto um anexo ainda não estava pronto.
    fn retomar_envio(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.enviar_depois) {
            self.aviso.clear();
            self.enviar(cx);
        }
    }

    /// As imagens anexadas para o gerador editar. `None`: ainda não dá para enviar, e o aviso diz por quê.
    pub(super) fn referencias(&mut self) -> Option<Vec<String>> {
        let mut imagens = Vec::new();
        for a in &self.anexos {
            match &a.estado {
                Estado::Pronto(c, _) if c.e_imagem => imagens.extend(c.imagens.iter().cloned()),
                Estado::Lendo => {
                    self.aviso = t!("Envio assim que terminar de ler os anexos.").into();
                    self.enviar_depois = true;
                    return None;
                }
                _ => {
                    self.aviso = tf!("O gerador só recebe imagens: tire o anexo {}.", a.nome);
                    return None;
                }
            }
        }
        Some(imagens)
    }

    /// A mensagem do usuário com os anexos, no formato do Cerne Code, e um aviso se algo ficou de fora.
    pub(super) fn montar(&mut self, sessao: &str, texto: &str, cx: &mut Context<Self>) -> Envio {
        if self.anexos.iter().any(|a| matches!(a.estado, Estado::Erro(_))) {
            return Envio::Recusado(t!("Tire o anexo que não consegui ler e envie de novo.").into());
        }
        if self.anexos.iter().any(|a| matches!(a.estado, Estado::Lendo)) {
            self.aviso = t!("Envio assim que terminar de ler os anexos.").into();
            return Envio::Depois;
        }
        let ve = !self.tem_figuras() || match self.ve_imagens() {
            Some(v) => v,
            None => {
                self.conferir_visao(cx);
                self.aviso = t!("Envio assim que souber se o modelo aceita imagens.").into();
                return Envio::Depois;
            }
        };
        let (mut blocos, mut nomes, mut m, mut fora) = (Vec::new(), Vec::new(), mensagem("user", ""), 0);
        let pasta = anexos::pasta(&self.amb.pasta, sessao);
        for a in &self.anexos {
            let Estado::Pronto(c, _) = &a.estado else { continue };
            if c.e_imagem && !ve {
                return Envio::Recusado(t!("Este modelo não aceita imagens: tire a imagem ou escolha outro modelo.").into());
            }
            if ve {
                m.images.extend(c.imagens.iter().cloned());
            } else {
                fora += c.imagens.len();
            }
            if c.e_imagem {
                continue;
            }
            nomes.push(a.nome.clone());
            // um PDF digitalizado só tem imagens
            let texto = if c.texto.trim().is_empty() { "(documento sem texto, só imagens)" } else { &c.texto };
            match anexos::bloco(&pasta, &a.nome, texto) {
                Ok(b) => blocos.push(b),
                Err(e) => return Envio::Recusado(format!("{}: {e:#}", a.nome)),
            }
        }
        let junto = |partes: Vec<String>| partes.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n");
        if !blocos.is_empty() {
            // sem o clipe do Cerne Code, que a fonte do BUI não tem
            m.display_content = Some(junto(vec![texto.into(), tf!("Anexos: {}", nomes.join("  ·  "))]));
        }
        blocos.push(texto.into());
        m.content = junto(blocos);
        let aviso = if fora > 0 { tf!("Enviado sem as {fora} figuras dos documentos: este modelo não aceita imagens.") } else { String::new() };
        Envio::Pronto(Box::new(m), aviso)
    }

    /// Um nome para a sessão que começa só com anexos.
    pub(super) fn nome_dos_anexos(&self) -> String {
        self.anexos.iter().map(|a| a.nome.as_str()).collect::<Vec<_>>().join(", ")
    }

    /// Acima do texto, dentro da caixa.
    pub(super) fn fileira_de_anexos(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.anexos.is_empty() {
            return None;
        }
        let mut fila = div().id("anexos").flex().flex_wrap().gap_2().when(self.anexos.len() > 6, |d| d.max_h(px(150.0)).overflow_y_scroll().style("scrollbar-width: thin"));
        for a in &self.anexos {
            let (detalhe, cor, borda) = match &a.estado {
                Estado::Lendo => (t!("lendo…").into(), "suave", "borda"),
                Estado::Erro(e) => (e.clone(), "vermelho", "vermelho"),
                Estado::Pronto(c, _) if c.e_imagem => (t!("imagem").into(), "suave", "borda"),
                Estado::Pronto(c, _) => (resumo(c), "suave", "borda"),
            };
            let miniatura = match &a.estado {
                Estado::Pronto(_, Some(m)) => Some(imagem(m, 56.0, 36.0)),
                _ => None,
            };
            let id = a.id;
            fila = fila.child(
                div().id(format!("anexo{id}")).flex().items_center().gap_2().max_w(px(340.0))
                    .style(format!("background-color: var(--cartao); border: 1px solid var(--{borda}); border-radius: 8px; padding: 4px 6px 4px 10px; font-size: 13px"))
                    .children(miniatura)
                    .child(
                        div().flex_shrink_0().max_w(px(220.0))
                            .child(div().style("font-weight: 500; padding-right: 6px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis").child(a.nome.clone()))
                            .child(div().style(format!("color: var(--{cor}); font-size: 12px; overflow-wrap: anywhere")).child(detalhe)),
                    )
                    .child(
                        div().id(format!("tirar-anexo{id}")).attr("role", "button").attr("aria-label", t!("Tirar anexo")).flex_shrink_0().cursor_pointer()
                            .style("color: var(--suave); border-radius: 6px; padding: 2px 7px; font-size: 16px; user-select: none").child("×")
                            .on_click(cx.listener(move |t, _, _, cx| t.tirar_anexo(id, cx))),
                    ),
            );
        }
        let nao_ve = !self.imagem_direta && self.ve_imagens() == Some(false) && self.tem_figuras();
        Some(div().pb_2().child(fila).children(nao_ve.then(|| {
            div().style("color: var(--vermelho); font-size: 13px; padding-top: 6px").child(t!("Este modelo não aceita imagens. Dos documentos, vai só o texto."))
        })))
    }
}

fn resumo(c: &Conteudo) -> String {
    let n = c.texto.trim().chars().count();
    let texto = match n {
        0 => t!("sem texto").to_string(),
        1..1000 => tf!("{n} caracteres"),
        _ => tf!("{} mil caracteres", n / 1000),
    };
    match c.imagens.len() {
        0 => texto,
        1 => texto + t!(", 1 figura"),
        f => tf!("{texto}, {f} figuras"),
    }
}

/// A imagem inteira dentro de `l` por `a`, sem aumentar. O tamanho vem pronto: a conversa não pula ao carregar.
pub(crate) fn imagem((arq, l, a): &Miniatura, max_l: f32, max_a: f32) -> Div {
    let (l, a) = (*l as f32, *a as f32);
    let f = (max_l / l).min(max_a / a).min(1.0);
    img().src(arq.clone()).alt(t!("imagem anexada")).flex_shrink_0().w(px((l * f).max(1.0))).h(px((a * f).max(1.0))).style("border-radius: 6px")
}

/// A pasta de onde partir ao escolher anexos: a do último, se ainda existe.
pub(super) fn pasta_do_ultimo(banco: &Banco) -> Option<PathBuf> {
    banco.preferencia("pasta_dos_anexos").ok().flatten().map(PathBuf::from)
}

pub(super) fn lembrar_pasta(banco: &Banco, arquivo: &Path) {
    if let Some(p) = arquivo.parent() {
        // só conveniência: não vale um aviso
        let _ = banco.guardar_preferencia("pasta_dos_anexos", &p.display().to_string());
    }
}
