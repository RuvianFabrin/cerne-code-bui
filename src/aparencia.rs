//! Fonte, tamanhos e zoom, com as opções e os limites do Cerne Code (`src/fontSettings.ts`).

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

pub const LETRA: RangeInclusive<u32> = 12..=20;
pub const ZOOM: RangeInclusive<u32> = 80..=140;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Aparencia {
    /// O `id` de uma das `FONTES`.
    pub fonte: String,
    /// Em px.
    pub conversa: u32,
    pub caixa: u32,
    /// Em %. Vale ao abrir o app.
    pub zoom: u32,
}

impl Default for Aparencia {
    fn default() -> Self {
        Self { fonte: "inter".into(), conversa: 16, caixa: 16, zoom: 100 }
    }
}

/// (id, nome, arquivo). A Inter é a do próprio BUI.
pub const FONTES: [(&str, &str, Option<&[u8]>); 5] = [
    ("inter", "Inter", None),
    ("outfit", "Outfit", Some(include_bytes!("../fontes/outfit.ttf"))),
    ("literata", "Literata", Some(include_bytes!("../fontes/literata.ttf"))),
    ("source-serif-4", "Source Serif 4", Some(include_bytes!("../fontes/source-serif-4.ttf"))),
    ("jetbrains-mono", "JetBrains Mono", Some(include_bytes!("../fontes/jetbrains-mono.ttf"))),
];

/// Nome próprio, para não cair numa fonte parecida instalada no sistema.
pub fn familia(id: &str) -> String {
    match FONTES.iter().find(|f| f.0 == id) {
        Some((id, _, Some(_))) => format!("cerne-{id}"),
        _ => "system-ui".into(),
    }
}

unsafe extern "C" {
    /// De `vendor/blenderui-sys`: sem ela o BUI só tem um tamanho de letra nos campos de várias linhas.
    fn BK_textarea_set_scale(escala: f32);
}

impl Aparencia {
    /// Leva o tamanho da letra aos campos de várias linhas.
    pub fn aplicar(&self) {
        // SAFETY: só guarda um número, na thread da tela
        unsafe { BK_textarea_set_scale(self.caixa as f32 * 3.0 / 40.0) };
    }
}

pub fn carregar_fontes() {
    for (id, nome, dados) in FONTES {
        // os arquivos têm todos os pesos
        if let Some(d) = dados
            && !(blenderui::add_font(&familia(id), false, false, d) && blenderui::add_font(&familia(id), true, false, d))
        {
            eprintln!("não consegui carregar a fonte {nome}");
        }
    }
}
