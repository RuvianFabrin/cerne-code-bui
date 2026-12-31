//! Os temas claro e escuro, com os cinzas do Cerne Code (`src/theme.ts`).
//!
//! As telas usam `var(--nome)`; os controles do BUI (botões e campos) seguem o tema registrado nele.

/// Nome da cor, no escuro e no claro. O claro usa textos mais fortes que os do Cerne Code: o cinza
/// `#a1a1aa` sobre branco tem pouco contraste para quem tem astigmatismo.
const CORES: [(&str, u32, u32); 26] = [
    ("fundo", 0x18181b, 0xffffff),
    ("cartao", 0x27272a, 0xf4f4f5),
    ("campo", 0x111113, 0xffffff),
    ("codigo", 0x111113, 0xf4f4f5),
    ("balao", 0x34343a, 0xe4e4e7),
    ("ativo", 0x3a3a41, 0xe4e4e7),
    ("borda", 0x3f3f46, 0xd4d4d8),
    ("texto", 0xe8e8ec, 0x18181b),
    ("suave", 0xb8b8c0, 0x52525b),
    ("acento", 0xa5b4fc, 0x4338ca),
    ("destaque", 0x4f46e5, 0x4f46e5),
    ("destaque-sobre", 0x5b53ea, 0x4338ca),
    ("no-destaque", 0xffffff, 0xffffff),
    ("escolhido", 0x2b2b4a, 0xeef2ff),
    ("verde", 0x86d39a, 0x166534),
    ("ambar", 0xe8b060, 0x92400e),
    ("vermelho", 0xf59a9a, 0xb91c1c),
    ("roxo", 0xc4b5fd, 0x6d28d9),
    ("azul", 0x93c5fd, 0x1d4ed8),
    ("ciano", 0x7dd3e0, 0x0e6b80),
    // fundo das linhas de um diff
    ("mais", 0x173023, 0xe3f6e8),
    ("menos", 0x3a1c1f, 0xfde8e8),
    ("barra", 0x71717a, 0xa1a1aa),
    ("barra-pega", 0xb8b8c0, 0x52525b),
    ("botao", 0x2e2e33, 0xffffff),
    ("botao-borda", 0x52525b, 0xa1a1aa),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tema {
    #[default]
    Escuro,
    Claro,
}

impl Tema {
    /// O nome gravado no banco. Qualquer outro texto é o escuro, o padrão.
    pub fn nome(self) -> &'static str {
        match self {
            Self::Escuro => "escuro",
            Self::Claro => "claro",
        }
    }

    pub fn ler(nome: &str) -> Self {
        if nome == "claro" { Self::Claro } else { Self::Escuro }
    }

    pub fn outro(self) -> Self {
        match self {
            Self::Escuro => Self::Claro,
            Self::Claro => Self::Escuro,
        }
    }

    /// O que está valendo nos controles.
    pub fn atual() -> Self {
        if blenderui::theme_name() == "light" { Self::Claro } else { Self::Escuro }
    }

    pub fn cor(self, nome: &str) -> u32 {
        let &(_, escuro, claro) = CORES.iter().find(|c| c.0 == nome).expect("cor do tema");
        if self == Self::Escuro { escuro } else { claro }
    }

    /// O fundo do texto selecionado (RRGGBBAA). Translúcido: o BUI desenha a linha junto com a primeira
    /// palavra, e o fundo das outras palavras cai por cima do texto.
    fn selecao(self) -> u32 {
        if self == Self::Claro { 0x4f46_e54d } else { 0x818c_f859 }
    }

    /// As variáveis de CSS, para o elemento que contém a janela.
    pub fn variaveis(self) -> String {
        CORES.iter().map(|c| format!("--{}: #{:06x}; ", c.0, self.cor(c.0))).collect()
    }

    /// Leva o tema aos controles do BUI. As janelas abertas são redesenhadas.
    pub fn aplicar(self) {
        let cor = |nome| format!("#{:06x}", self.cor(nome));
        let nome = format!("cerne-{}", self.nome());
        if !blenderui::themes().contains(&nome) {
            let mut cores = serde_json::json!({
                "region.background": cor("fundo"),
                "text": cor("texto"),
                "text.highlight": cor("texto"),
                "selection.background": format!("#{:08x}", self.selecao()),
                "button.background.selected": cor("destaque"),
                "button.text.selected": cor("no-destaque"),
            });
            for w in ["button", "tool_button", "text_field"] {
                let fundo = if w == "text_field" { "campo" } else { "botao" };
                for (chave, valor) in [("background", cor(fundo)), ("border", cor("botao-borda")), ("text", cor("texto"))] {
                    cores[format!("{w}.{chave}")] = valor.into();
                }
                cores[format!("{w}.gradient.enabled")] = false.into();
                cores[format!("{w}.emboss.enabled")] = false.into();
                cores[format!("{w}.roundness")] = 0.5.into();
            }
            cores["text_field.background.selected"] = cor("campo").into();
            cores["text_field.text.selected"] = cor("texto").into();
            cores["text_field.border.selected"] = cor("acento").into();
            let modo = if self == Self::Claro { "light" } else { "dark" };
            let arquivo = serde_json::json!({"name": nome, "themes": [{"name": nome, "mode": modo, "colors": cores}]});
            if let Err(e) = blenderui::load_theme(&arquivo.to_string()) {
                eprintln!("tema {nome}: {e}");
            }
        }
        blenderui::set_theme(&nome);
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    /// Contraste da WCAG entre duas cores.
    fn contraste(a: u32, b: u32) -> f64 {
        let luz = |c: u32| {
            let canal = |d: u32| {
                let v = f64::from(c >> d & 255) / 255.0;
                if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * canal(16) + 0.7152 * canal(8) + 0.0722 * canal(0)
        };
        let (a, b) = (luz(a), luz(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn todo_texto_e_legivel_nos_dois_temas() {
        for tema in [Tema::Escuro, Tema::Claro] {
            let c = |a, b| contraste(tema.cor(a), tema.cor(b));
            for fundo in ["fundo", "cartao", "campo", "codigo", "balao", "ativo", "escolhido", "botao"] {
                assert!(c("texto", fundo) >= 7.0, "{tema:?}: texto em {fundo}");
                assert!(c("suave", fundo) >= 4.5, "{tema:?}: suave em {fundo}: {}", c("suave", fundo));
            }
            for texto in ["acento", "verde", "ambar", "vermelho"] {
                for fundo in ["fundo", "cartao", "balao"] {
                    assert!(c(texto, fundo) >= 4.5, "{tema:?}: {texto} em {fundo}: {}", c(texto, fundo));
                }
            }
            for texto in ["roxo", "azul", "ciano", "verde", "ambar", "vermelho", "suave"] {
                assert!(c(texto, "codigo") >= 4.5, "{tema:?}: {texto} no código: {}", c(texto, "codigo"));
            }
            assert!(c("verde", "mais") >= 4.5 && c("vermelho", "menos") >= 4.5, "{tema:?}: diff");
            assert!(c("no-destaque", "destaque") >= 4.5 && c("no-destaque", "destaque-sobre") >= 4.5);
        }
    }

    /// O fundo da seleção cobre o texto (veja `Tema::selecao`): os dois misturados com ele ainda se distinguem.
    #[test]
    fn o_texto_selecionado_continua_legivel() {
        for tema in [Tema::Escuro, Tema::Claro] {
            let s = tema.selecao();
            let coberta = |c: u32| {
                [16, 8, 0].iter().fold(0, |soma, d| {
                    let (de, por, a) = (c >> d & 255, s >> (d + 8) & 255, s & 255);
                    soma | ((por * a + de * (255 - a)) / 255) << d
                })
            };
            for fundo in ["fundo", "balao", "codigo"] {
                let c = contraste(coberta(tema.cor("texto")), coberta(tema.cor(fundo)));
                assert!(c >= 4.5, "{tema:?}: texto selecionado em {fundo}: {c}");
            }
        }
    }

    #[test]
    fn as_telas_so_usam_cores_que_existem() {
        for arq in ["tela.rs", "chat.rs", "markdown.rs", "passo.rs", "colorir.rs", "tela/aparencia.rs", "tela/agente.rs", "tela/anexos.rs", "tela/compactacao.rs", "tela/contexto.rs", "tela/ajustes.rs", "tela/arrastar.rs", "tela/busca.rs", "tela/fila.rs", "tela/gerador.rs", "tela/memoria.rs", "tela/organizar.rs", "tela/paineis.rs", "tela/pastas.rs", "tela/revisao.rs", "tela/seletor.rs"] {
            let texto = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(arq)).unwrap();
            for v in texto.split("var(--").skip(1).filter_map(|t| t.split_once(')')).map(|t| t.0).filter(|v| !v.contains('{')) {
                assert!(CORES.iter().any(|c| c.0 == v), "{arq}: --{v}");
            }
        }
    }
}
