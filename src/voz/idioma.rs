//! O idioma da conversa por voz: o que o Whisper espera ouvir, a voz do Piper que responde e o que o próprio app fala.

use crate::lingua::{self, Lingua};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Idioma {
    #[default]
    Portugues,
    Ingles,
    Chines,
    Espanhol,
    Alemao,
    Italiano,
    Frances,
}

/// O que o app fala sem ser a resposta do modelo.
pub enum Frase<'a> {
    Codigo,
    Opcoes(&'a [String]),
    Edicao,
    Permissao,
    Erro,
    Teste,
}

impl Idioma {
    pub const TODOS: [Self; 7] = [Self::Portugues, Self::Ingles, Self::Chines, Self::Espanhol, Self::Alemao, Self::Italiano, Self::Frances];

    /// Como o Whisper o chama, e como fica guardado nas preferências.
    pub fn chave(self) -> &'static str {
        match self {
            Self::Portugues => "pt",
            Self::Ingles => "en",
            Self::Chines => "zh",
            Self::Espanhol => "es",
            Self::Alemao => "de",
            Self::Italiano => "it",
            Self::Frances => "fr",
        }
    }

    pub fn ler(chave: &str) -> Option<Self> {
        Self::TODOS.into_iter().find(|i| i.chave() == chave)
    }

    /// O das telas, para quem ainda não escolheu.
    pub fn da_tela() -> Self {
        match lingua::atual() {
            Lingua::Portugues => Self::Portugues,
            Lingua::Ingles => Self::Ingles,
            Lingua::Espanhol => Self::Espanhol,
            Lingua::Chines => Self::Chines,
        }
    }

    /// No próprio idioma, para quem o fala se achar.
    pub fn nome(self) -> &'static str {
        match self {
            Self::Portugues => "Português (Brasil)",
            Self::Ingles => "English (US)",
            Self::Chines => "中文",
            Self::Espanhol => "Español",
            Self::Alemao => "Deutsch",
            Self::Italiano => "Italiano",
            Self::Frances => "Français",
        }
    }

    /// Quem gravou a voz. A do francês pede o crédito; as outras são de domínio público ou CC0.
    pub fn voz(self) -> &'static str {
        match self {
            Self::Portugues => "Faber",
            Self::Ingles => "LJSpeech",
            Self::Chines => "Chaowen",
            Self::Espanhol => "DaveFX",
            Self::Alemao => "Thorsten",
            Self::Italiano => "Paola",
            Self::Frances => "SIWIS (Universidade de Edimburgo, CC BY 4.0)",
        }
    }

    /// Vai no fim do pedido por voz, que é em português e puxaria a resposta para ele.
    pub fn pedido(self) -> &'static str {
        match self {
            Self::Portugues => "",
            Self::Ingles => "\n[Always answer in English.]",
            Self::Chines => "\n[请始终用简体中文回答。]",
            Self::Espanhol => "\n[Responde siempre en español.]",
            Self::Alemao => "\n[Antworte immer auf Deutsch.]",
            Self::Italiano => "\n[Rispondi sempre in italiano.]",
            Self::Frances => "\n[Réponds toujours en français.]",
        }
    }

    /// O que o Whisper lê antes de ouvir. Sem isto, o chinês vem ora simplificado, ora tradicional, e sem pontuação.
    pub fn antes(self) -> Option<&'static str> {
        (self == Self::Chines).then_some("以下是普通话的句子，使用简体中文和标点符号。")
    }

    pub fn ponto(self) -> char {
        if self == Self::Chines { '。' } else { '.' }
    }

    pub fn dizer(self, f: Frase) -> String {
        let t = match (self, f) {
            (_, Frase::Opcoes(o)) => {
                let (antes, entre) = match self {
                    Self::Portugues => ("As opções são: ", "; "),
                    Self::Ingles => ("The options are: ", "; "),
                    Self::Chines => ("选项有：", "；"),
                    Self::Espanhol => ("Las opciones son: ", "; "),
                    Self::Alemao => ("Die Optionen sind: ", "; "),
                    Self::Italiano => ("Le opzioni sono: ", "; "),
                    Self::Frances => ("Les options sont : ", "; "),
                };
                return format!("{antes}{}{}", o.join(entre), self.ponto());
            }
            (Self::Portugues, Frase::Codigo) => "O código está na tela.",
            (Self::Portugues, Frase::Edicao) => "Quero gravar uma edição. Veja na tela se posso.",
            (Self::Portugues, Frase::Permissao) => "Preciso da sua permissão. Veja na tela.",
            (Self::Portugues, Frase::Erro) => "Não consegui terminar. O erro está na tela.",
            (Self::Portugues, Frase::Teste) => "Olá! A voz está funcionando. Agora é só clicar no microfone e falar.",
            (Self::Ingles, Frase::Codigo) => "The code is on the screen.",
            (Self::Ingles, Frase::Edicao) => "I want to save an edit. Please check the screen.",
            (Self::Ingles, Frase::Permissao) => "I need your permission. Please check the screen.",
            (Self::Ingles, Frase::Erro) => "I couldn't finish. The error is on the screen.",
            (Self::Ingles, Frase::Teste) => "Hello! The voice is working. Now just click the microphone and speak.",
            (Self::Chines, Frase::Codigo) => "代码在屏幕上。",
            (Self::Chines, Frase::Edicao) => "我想保存一处修改。请看屏幕确认。",
            (Self::Chines, Frase::Permissao) => "我需要你的许可。请看屏幕。",
            (Self::Chines, Frase::Erro) => "我没能完成。错误信息在屏幕上。",
            (Self::Chines, Frase::Teste) => "你好！语音已经可以使用了。现在点击麦克风，就可以说话。",
            (Self::Espanhol, Frase::Codigo) => "El código está en la pantalla.",
            (Self::Espanhol, Frase::Edicao) => "Quiero guardar una edición. Mira la pantalla para confirmarla.",
            (Self::Espanhol, Frase::Permissao) => "Necesito tu permiso. Mira la pantalla.",
            (Self::Espanhol, Frase::Erro) => "No pude terminar. El error está en la pantalla.",
            (Self::Espanhol, Frase::Teste) => "¡Hola! La voz está funcionando. Ahora solo haz clic en el micrófono y habla.",
            (Self::Alemao, Frase::Codigo) => "Der Code steht auf dem Bildschirm.",
            (Self::Alemao, Frase::Edicao) => "Ich möchte eine Änderung speichern. Bitte sieh auf den Bildschirm.",
            (Self::Alemao, Frase::Permissao) => "Ich brauche deine Erlaubnis. Bitte sieh auf den Bildschirm.",
            (Self::Alemao, Frase::Erro) => "Ich konnte es nicht abschließen. Der Fehler steht auf dem Bildschirm.",
            (Self::Alemao, Frase::Teste) => "Hallo! Die Stimme funktioniert. Klicke jetzt einfach auf das Mikrofon und sprich.",
            (Self::Italiano, Frase::Codigo) => "Il codice è sullo schermo.",
            (Self::Italiano, Frase::Edicao) => "Voglio salvare una modifica. Guarda lo schermo per confermare.",
            (Self::Italiano, Frase::Permissao) => "Ho bisogno del tuo permesso. Guarda lo schermo.",
            (Self::Italiano, Frase::Erro) => "Non sono riuscito a finire. L'errore è sullo schermo.",
            (Self::Italiano, Frase::Teste) => "Ciao! La voce funziona. Ora fai clic sul microfono e parla.",
            (Self::Frances, Frase::Codigo) => "Le code est à l'écran.",
            (Self::Frances, Frase::Edicao) => "Je veux enregistrer une modification. Regarde l'écran pour confirmer.",
            (Self::Frances, Frase::Permissao) => "J'ai besoin de ta permission. Regarde l'écran.",
            (Self::Frances, Frase::Erro) => "Je n'ai pas pu terminer. L'erreur est à l'écran.",
            (Self::Frances, Frase::Teste) => "Bonjour ! La voix fonctionne. Clique maintenant sur le micro et parle.",
        };
        t.into()
    }
}
