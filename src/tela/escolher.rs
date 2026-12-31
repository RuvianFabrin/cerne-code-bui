//! A janela do sistema para escolher arquivo ou pasta.

use std::path::PathBuf;

use rfd::AsyncFileDialog;

use super::*;
use crate::lingua::t;

/// O campo que recebe a escolha.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Alvo {
    Fila,
    Pastas,
    Anexos,
    Servidor,
    Peca,
}

/// Abre a janela e espera. Vazio: cancelou, ou o sistema não tem como abri-la.
async fn perguntar(alvo: Alvo, inicio: Option<PathBuf>) -> Vec<PathBuf> {
    let mut janela = AsyncFileDialog::new();
    if let Some(p) = inicio {
        janela = janela.set_directory(p);
    }
    let escolha = match alvo {
        Alvo::Fila => janela.set_title(t!("Arquivo de tarefas")).add_filter("JSON", &["json"]).add_filter(t!("Todos os arquivos"), &["*"]).pick_file().await.map(|a| vec![a]),
        // sem filtro: o que dá para ler se decide pelo conteúdo
        Alvo::Anexos => janela.set_title(t!("Anexar arquivos")).pick_files().await,
        Alvo::Peca => janela.set_title(t!("Importar")).add_filter(t!("Texto"), &["md", "js", "txt"]).add_filter(t!("Todos os arquivos"), &["*"]).pick_file().await.map(|a| vec![a]),
        Alvo::Servidor => janela.set_title(t!("Pasta do servidor de imagem")).pick_folder().await.map(|p| vec![p]),
        Alvo::Pastas => janela.set_title(t!("Pastas do agente")).pick_folders().await,
    };
    escolha.unwrap_or_default().iter().map(|a| a.path().to_path_buf()).collect()
}

impl Tela {
    pub(super) fn escolher(&mut self, alvo: Alvo, cx: &mut Context<Self>) {
        // os testes clicam na tela inteira: um clique que caísse no botão abriria a janela para o usuário
        if cfg!(test) {
            return;
        }
        // uma janela por vez
        if std::mem::replace(&mut self.escolhendo, true) {
            return;
        }
        let sessao = self.sessoes.get(self.atual);
        let id = sessao.map(|s| s.id.clone()).unwrap_or_default();
        let primeira = sessao.and_then(|s| s.config.pastas().into_iter().next()).map(|p| PathBuf::from(p.path));
        let inicio = match alvo {
            Alvo::Fila => fila::caminho(&self.form.fila_caminho).ok().and_then(|c| c.parent().map(Into::into)).or(primeira),
            Alvo::Anexos => anexos::pasta_do_ultimo(&self.banco).filter(|p| p.is_dir()).or(primeira),
            Alvo::Servidor => fila::caminho(&self.form.gerador.pasta).ok(),
            Alvo::Peca => primeira,
            // ao lado da pasta atual, onde costumam estar os outros projetos
            Alvo::Pastas => primeira.and_then(|p| p.parent().map(Into::into)),
        };
        let inicio = inicio.filter(|p: &PathBuf| p.is_dir()).or_else(dirs::home_dir);
        let (tela, envio) = (cx.entity(), cx.ui_sender());
        self.fios.spawn(async move {
            let caminhos = perguntar(alvo, inicio).await;
            envio.send(move |cx| {
                tela.update(cx, |t, cx| {
                    t.escolhendo = false;
                    t.escolheu(alvo, &id, caminhos, cx);
                });
            });
        });
    }

    /// Leva a escolha ao campo, se o painel de onde ela saiu ainda está aberto na mesma sessão.
    pub(super) fn escolheu(&mut self, alvo: Alvo, sessao: &str, caminhos: Vec<PathBuf>, cx: &mut Context<Self>) {
        let atual = self.sessoes.get(self.atual).map_or("", |s| &s.id);
        let aberto = match alvo {
            Alvo::Fila => self.painel == Painel::Fila,
            Alvo::Anexos => true, // a caixa de texto está em todas as telas
            Alvo::Servidor => self.painel == Painel::Servidores,
            Alvo::Peca => self.painel == Painel::Biblioteca,
            Alvo::Pastas => matches!(self.painel, Painel::NovaSessao | Painel::Pastas),
        };
        if !aberto || atual != sessao || caminhos.is_empty() {
            return;
        }
        match alvo {
            Alvo::Fila => {
                self.form.fila_caminho = caminhos[0].display().to_string();
                self.salvar_fila(cx);
            }
            Alvo::Anexos => {
                anexos::lembrar_pasta(&self.banco, &caminhos[0]);
                self.anexar(caminhos, cx);
            }
            Alvo::Peca => self.importar_peca(&caminhos[0], cx),
            Alvo::Servidor => self.escolheu_servidor(&caminhos[0]),
            Alvo::Pastas => caminhos.iter().for_each(|c| self.juntar_pasta(c)),
        }
        cx.notify();
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    /// Abre as duas janelas de verdade por alguns segundos: `cargo test -- --ignored seletor`.
    #[tokio::test]
    #[ignore = "abre janelas na tela"]
    async fn seletor_do_sistema_abre() {
        for alvo in [Alvo::Fila, Alvo::Pastas] {
            let r = tokio::time::timeout(std::time::Duration::from_secs(4), perguntar(alvo, dirs::home_dir())).await;
            // sem portal a resposta vazia vem na hora
            assert!(r.as_ref().map_or(true, |c| !c.is_empty()), "a janela não abriu ou foi cancelada");
        }
    }
}
