//! As pastas do agente: ao criar uma sessão e numa que já existe.

use std::path::{Path, PathBuf};

use super::escolher::Alvo;
use super::paineis::{botao, campo, coluna, nota, titulo};
use super::*;
use crate::models::{FolderEntry, FolderMode};
use crate::lingua::{t, tf};

impl Tela {
    pub(super) fn abrir_nova_sessao(&mut self, cx: &mut Context<Self>) {
        self.abrir_form_pastas(Painel::NovaSessao, cx);
    }

    pub(super) fn abrir_pastas(&mut self, cx: &mut Context<Self>) {
        self.abrir_form_pastas(Painel::Pastas, cx);
    }

    /// Uma sessão nova começa sem pasta, para ninguém a criar no projeto errado sem perceber.
    fn abrir_form_pastas(&mut self, painel: Painel, cx: &mut Context<Self>) {
        self.form = Formulario::default();
        if painel == Painel::Pastas {
            self.form.pastas = self.sessoes.get(self.atual).map(|s| s.config.pastas()).unwrap_or_default();
        }
        self.painel = painel;
        self.aviso.clear();
        cx.notify();
    }

    /// Acrescenta no fim, com leitura e escrita, sem repetir.
    pub(super) fn juntar_pasta(&mut self, caminho: &Path) {
        let caminho: PathBuf = caminho.components().collect(); // tira a barra do fim
        if !self.form.pastas.iter().any(|p| Path::new(&p.path) == caminho) {
            self.form.pastas.push(FolderEntry { path: caminho.display().to_string(), mode: FolderMode::ReadWrite });
        }
    }

    /// Leva à lista o caminho digitado, se há um. `false`: ele não serve, e o aviso diz por quê.
    pub(super) fn juntar_digitada(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        let texto = self.form.pasta_nova.trim().to_string();
        if texto.is_empty() {
            return true;
        }
        let caminho = match texto.strip_prefix('~') {
            Some(resto) => dirs::home_dir().unwrap_or_default().join(resto.trim_start_matches('/')),
            None => PathBuf::from(&texto),
        };
        if !caminho.is_absolute() || !caminho.is_dir() {
            self.aviso = tf!("Não achei a pasta {texto}");
            return false;
        }
        self.juntar_pasta(&caminho);
        self.form.pasta_nova.clear();
        self.aviso.clear();
        true
    }

    pub(super) fn criar_sessao(&mut self, cx: &mut Context<Self>) {
        if !self.juntar_digitada(cx) {
            return;
        }
        // a sessão nova começa com o modelo da que está aberta
        let base = self.sessoes.get(self.atual);
        let conexao = base.and_then(|s| self.conexoes.iter().find(|c| c.id == s.config.conexao()));
        let (modelo, contexto) = base.filter(|_| conexao.is_some()).map_or(("", None), |s| (s.modelo.as_str(), s.config.context_length));
        match self.banco.criar_sessao(conexao, modelo, contexto, &self.form.pastas) {
            Ok(id) => {
                if let Some(g) = &self.form.grupo
                    && let Err(e) = self.banco.mover_sessao(&id, Some(g)).and_then(|()| self.banco.abrir_grupo(g, true))
                {
                    eprintln!("a sessão ficou fora da pasta: {e:#}"); // ela foi excluída enquanto o painel estava aberto
                }
                self.recarregar_sessoes();
                let i = self.sessoes.iter().position(|s| s.id == id).unwrap_or(0);
                self.abrir(i, cx);
            }
            Err(e) => self.aviso = tf!("Não consegui criar a sessão: {e:#}"),
        }
    }

    fn salvar_pastas(&mut self, cx: &mut Context<Self>) {
        if !self.juntar_digitada(cx) {
            return;
        }
        let Some(s) = self.sessoes.get(self.atual) else { return };
        match self.banco.mudar_pastas(&s.id, &self.form.pastas) {
            Ok(()) => {
                self.recarregar_sessoes();
                self.fechar_painel(cx);
                if self.turno_atual().is_some() {
                    self.aviso = t!("As permissões novas já valem. O modelo só fica sabendo da mudança na próxima mensagem.").into();
                }
            }
            Err(e) => self.aviso = tf!("Não consegui salvar: {e:#}"),
        }
    }

    pub(super) fn painel_nova_sessao(&self, cx: &mut Context<Self>) -> Div {
        let sobre = rgb(self.tema.cor("destaque-sobre"));
        let (tipo, ajuda) = if self.form.pastas.is_empty() {
            (t!("Chat"), t!("Só conversa, sem pasta e no modo Manual. Para mexer em código, escolha uma pasta."))
        } else {
            (t!("Sessão de código"), t!("Começa no modo Manual. O YOLO fica na engrenagem, em Modo."))
        };
        let vai_ser = div().id("tipo-da-sessao").child(div().style("font-weight: 600").child(tipo)).child(nota(ajuda));
        self.lista_de_pastas(coluna().child(titulo(t!("Nova sessão"))).children(self.nota_do_grupo()), cx).child(vai_ser).child(
            div().flex().gap_3()
                .child(botao().id("criar").style("background-color: var(--destaque); color: var(--no-destaque); border-color: transparent").hover(move |s| s.bg(sobre)).child(t!("Criar sessão")).on_click(cx.listener(|t, _, _, cx| t.criar_sessao(cx))))
                .child(botao().id("cancelar").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| t.fechar_painel(cx)))),
        )
    }

    pub(super) fn painel_pastas(&self, cx: &mut Context<Self>) -> Div {
        self.lista_de_pastas(coluna().child(titulo(t!("Pastas desta sessão"))), cx).child(
            div().flex().gap_3()
                .child(botao().id("pastas-salvar").child(t!("Salvar")).on_click(cx.listener(|t, _, _, cx| t.salvar_pastas(cx))))
                .child(botao().id("pastas-cancelar").child(t!("Cancelar")).on_click(cx.listener(|t, _, _, cx| t.fechar_painel(cx)))),
        )
    }

    fn lista_de_pastas(&self, mut corpo: Div, cx: &mut Context<Self>) -> Div {
        corpo = corpo.child(nota(t!("Onde o agente pode ler e escrever. Os comandos rodam na primeira. Sem pasta, a sessão é um chat, sem YOLO. \"Só leitura\" recusa as ferramentas de escrita, mas não impede um comando de escrever.")));
        for (i, p) in self.form.pastas.iter().enumerate() {
            let escreve = p.mode == FolderMode::ReadWrite;
            let (modo, cor) = if escreve { (t!("Lê e escreve"), "var(--texto)") } else { (t!("Só leitura"), "var(--ambar)") };
            let situacao = match (Path::new(&p.path).is_dir(), i) {
                (false, _) => Some((t!("Não encontrada"), "var(--vermelho)")),
                (true, 0) => Some((t!("Os comandos rodam aqui"), "var(--suave)")),
                _ => None,
            };
            let mut linha = div().flex().flex_wrap().items_center().gap_3().style("background-color: var(--cartao); border-radius: 8px; padding: 12px 16px").child(
                div().flex_1().min_w(px(200.0)).child(div().style("overflow-wrap: anywhere").child(p.path.clone()))
                    .children(situacao.map(|(t, cor)| div().style(format!("color: {cor}; font-size: 12px")).child(t))),
            );
            if i > 0 {
                linha = linha.child(botao().id(format!("pasta-subir{i}")).child(t!("Tornar a primeira")).on_click(cx.listener(move |t, _, _, cx| {
                    t.form.pastas[..=i].rotate_right(1);
                    cx.notify();
                })));
            }
            corpo = corpo.child(
                linha
                    .child(botao().id(format!("pasta-modo{i}")).style(format!("color: {cor}")).child(modo).on_click(cx.listener(move |t, _, _, cx| {
                        t.form.pastas[i].mode = if escreve { FolderMode::Read } else { FolderMode::ReadWrite };
                        cx.notify();
                    })))
                    .child(botao().id(format!("pasta-tirar{i}")).child(t!("Tirar")).on_click(cx.listener(move |t, _, _, cx| {
                        t.form.pastas.remove(i);
                        cx.notify();
                    }))),
            );
        }
        corpo.child(
            div().flex().gap_3().items_end()
                .child(campo("pasta-nova", t!("Adicionar pasta pelo caminho"), &self.form.pasta_nova, false, cx, |f| &mut f.pasta_nova))
                .child(botao().id("pasta-adicionar").child(t!("Adicionar")).on_click(cx.listener(|t, _, _, cx| {
                    t.juntar_digitada(cx);
                })))
                .child(botao().id("escolher-pastas").child(t!("Escolher pasta…")).on_click(cx.listener(|t, _, _, cx| t.escolher(Alvo::Pastas, cx)))),
        )
    }
}
