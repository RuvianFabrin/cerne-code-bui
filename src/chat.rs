//! Uma mensagem do banco pronta para a tela.

use blenderui::prelude::*;

use crate::db::{Gasto, Linha, Medida};
use crate::markdown::{self, No};
use crate::passo::{Passo, TETO, limpar, tempo};
use crate::tela::{Miniatura, imagem};
use crate::lingua::{t, tf};

/// O que aparece de uma mensagem do usuário sem expandir (as linhas, como no Cerne Code). A resposta do
/// modelo aparece sempre inteira.
const LINHAS_USUARIO: usize = 3;
const CORTE_USUARIO: usize = 2_000;
/// O que se busca do banco por mensagem.
pub const BUSCA: i64 = 6_000;
/// Teto de uma mensagem expandida.
pub const BUSCA_EXPANDIDA: i64 = TETO as i64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Papel {
    Usuario,
    Assistente,
    Ferramenta,
    /// Um aviso do app no meio da conversa, como um comando em segundo plano que terminou.
    Nota,
    /// O prompt de sistema das sessões antigas: não aparece.
    Oculto,
}

enum Corpo {
    Markdown(Vec<No>),
    Passo(Box<Passo>),
}

pub struct Mensagem {
    papel: Papel,
    corpo: Corpo,
    /// As chamadas que esta mensagem fez e que ainda não têm resultado.
    pendentes: Vec<Passo>,
    pub imagens: Vec<Miniatura>,
    turno: Option<Gasto>,
    /// Caracteres que ficaram de fora e, quando dá para saber, quantas linhas são.
    pub faltam: i64,
    linhas: Option<usize>,
    pub expandida: bool,
}

impl Mensagem {
    pub fn nova(l: &Linha, expandida: bool) -> Self {
        let papel = match l.papel.as_str() {
            "user" | "midia-pedido" => Papel::Usuario,
            "assistant" | "midia" => Papel::Assistente,
            "tool" => Papel::Ferramenta,
            "system" if l.nome.is_none() => Papel::Oculto,
            _ => Papel::Nota,
        };
        let (corpo, faltam, linhas) = if papel == Papel::Ferramenta {
            let pedido = chamadas(l.par.as_deref()).into_iter().find(|c| c.id == l.tool_call_id);
            let argumentos = pedido.as_ref().map_or("", |c| &c.argumentos);
            let nome = l.nome.as_deref().or(pedido.as_ref().map(|c| c.nome.as_str())).unwrap_or("ferramenta");
            let mut medida = l.medida.clone();
            medida.falhou |= l.texto.starts_with("erro: ");
            let p = Passo::novo(nome, argumentos, Some((&l.texto, l.tamanho)), medida, expandida);
            let (f, n) = (p.faltam, p.linhas);
            (Corpo::Passo(Box::new(p)), f, n)
        } else {
            let mostrado = match papel {
                Papel::Usuario if !expandida => {
                    let fim = l.texto.match_indices('\n').nth(LINHAS_USUARIO - 1).map_or(l.texto.len(), |(i, _)| i);
                    l.texto[..fim].chars().take(CORTE_USUARIO).collect()
                }
                Papel::Oculto => String::new(),
                _ => l.texto.chars().take(TETO).collect::<String>(),
            };
            let inteiro = l.texto.chars().count() as i64 == l.tamanho;
            // uma quebra de linha no fim não vale um "mostrar mais"
            let resto = &l.texto[mostrado.len()..];
            let faltam = if papel == Papel::Oculto || inteiro && resto.trim().is_empty() { 0 } else { l.tamanho - mostrado.chars().count() as i64 };
            (Corpo::Markdown(markdown::ler(&limpar(&mostrado))), faltam, inteiro.then(|| resto.trim_end().matches('\n').count()))
        };
        let mut pendentes = Vec::new();
        if l.papel == "assistant" {
            let prontas: Vec<Option<String>> = l.par.as_deref().and_then(|p| serde_json::from_str(p).ok()).unwrap_or_default();
            pendentes = chamadas(l.tool_calls.as_deref()).into_iter().filter(|c| !prontas.contains(&c.id)).map(|c| Passo::novo(&c.nome, &c.argumentos, None, Medida::default(), false)).collect();
        }
        Self { papel, corpo, pendentes, imagens: Vec::new(), turno: l.turno.clone(), faltam, linhas, expandida }
    }

    /// Só pediu ferramentas, que aparecem nas mensagens delas, ou é o prompt de sistema: não ocupa lugar.
    pub fn vazia(&self) -> bool {
        self.papel == Papel::Oculto || self.papel == Papel::Assistente && self.pendentes.is_empty() && self.imagens.is_empty() && matches!(&self.corpo, Corpo::Markdown(n) if n.is_empty())
    }

    pub fn espera_resultado(&self) -> bool {
        !self.pendentes.is_empty()
    }

    /// Ganha o botão de mostrar mais. Os passos que não são comandos abrem pelo título.
    pub fn alterna(&self) -> bool {
        (self.faltam > 0 || self.expandida) && !matches!(&self.corpo, Corpo::Passo(p) if !p.comando())
    }

    pub fn rotulo_do_botao(&self) -> String {
        match self.linhas {
            _ if self.expandida => t!("Mostrar menos").into(),
            Some(1) => t!("Mostrar mais 1 linha").into(),
            Some(n) if n > 0 => tf!("Mostrar mais {n} linhas"),
            _ => t!("Mostrar tudo").into(),
        }
    }

    /// `botao`: o de alternar. `ligar`: faz o título de um passo abrir e fechar. `ha`: há quanto tempo a
    /// ferramenta sem resultado está rodando.
    pub fn desenhar(&self, botao: Option<AnyElement>, ligar: &dyn Fn(Div) -> Div, ha: Option<&str>) -> Div {
        if self.vazia() {
            return div();
        }
        // a distância até a mensagem vizinha vem do próprio cartão, e por isso não muda quando ela carrega
        let mut cartao = match self.papel {
            // balão à direita, da largura do texto
            Papel::Usuario => div().style("background-color: var(--balao); border-radius: 12px; padding: 10px 14px; max-width: 85%; min-width: 0"),
            Papel::Nota => div().style("margin: 6px 0; background-color: var(--cartao); border: 1px dashed var(--botao-borda); border-radius: 10px; padding: 8px 12px; font-size: 14px"),
            Papel::Ferramenta => div().style("padding: 2px 0"),
            _ => div().style("padding: 8px 0"),
        };
        cartao = match &self.corpo {
            Corpo::Markdown(nos) => cartao.children(markdown::desenhar(nos)),
            Corpo::Passo(p) => cartao.child(p.desenhar(ligar, None)),
        };
        if !self.imagens.is_empty() {
            cartao = cartao.child(div().flex().flex_wrap().gap_2().py_2().children(self.imagens.iter().map(|i| {
                // as geradas são o resultado: maiores que as anexadas
                let lado = if self.papel == Papel::Usuario { (280.0, 240.0) } else { (360.0, 360.0) };
                let arquivo = i.0.clone();
                // o programa de imagens do sistema amplia
                imagem(i, lado.0, lado.1).cursor_pointer().on_click(move |_, _, _| markdown::abrir_fora(arquivo.as_ref()))
            })));
        }
        if !self.pendentes.is_empty() {
            let texto = !matches!(&self.corpo, Corpo::Markdown(n) if n.is_empty());
            // rodam uma por vez: o tempo é da primeira
            cartao = cartao.child(div().style(if texto { "margin-top: 11px" } else { "margin: -6px 0" }).children(self.pendentes.iter().enumerate().map(|(i, p)| p.desenhar(|d| d, ha.filter(|_| i == 0)).style("padding: 2px 0"))));
        }
        if self.faltam > 0 && self.expandida {
            cartao = cartao.child(div().style("color: var(--suave); font-size: 13px; margin-top: 4px").child(tf!("… mais {} caracteres", self.faltam)));
        }
        if let Some(b) = botao {
            // sob o cartão do comando, que é recuado
            cartao = cartao.child(div().style(if self.papel == Papel::Ferramenta { "margin: 0 0 4px 25px" } else { "" }).child(b));
        }
        if let Some(g) = &self.turno {
            let tokens = (g.tokens > 0).then(|| format!(" · {} tokens", resumir(g.tokens))).unwrap_or_default();
            cartao = cartao.child(div().style("margin-top: 10px; color: var(--suave); font-family: monospace; font-size: 12px").child(tempo(g.ms) + &tokens));
        }
        if self.papel == Papel::Usuario { div().w_full().flex().justify_end().style("padding: 8px 0").child(cartao) } else { cartao }
    }
}

/// `12.3k`, como no Cerne Code.
fn resumir(n: u32) -> String {
    match n {
        1_000_000.. => format!("{:.1}M", f64::from(n) / 1e6),
        1_000.. => format!("{:.1}k", f64::from(n) / 1e3),
        _ => n.to_string(),
    }
}

struct Chamada {
    id: Option<String>,
    nome: String,
    argumentos: String,
}

fn chamadas(json: Option<&str>) -> Vec<Chamada> {
    let Some(serde_json::Value::Array(lista)) = json.and_then(|j| serde_json::from_str(j).ok()) else { return Vec::new() };
    lista
        .iter()
        .map(|c| Chamada {
            id: c["id"].as_str().map(Into::into),
            nome: c["function"]["name"].as_str().unwrap_or("?").into(),
            argumentos: c["function"]["arguments"].as_str().unwrap_or_default().into(),
        })
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    fn linha(papel: &str, texto: &str) -> Linha {
        Linha { papel: papel.into(), texto: texto.into(), tamanho: texto.chars().count() as i64, ..Default::default() }
    }

    #[test]
    fn so_a_mensagem_do_usuario_e_cortada() {
        let curta = Mensagem::nova(&linha("user", "um\ndois\ntrês\n"), false);
        assert!(!curta.alterna() && curta.faltam == 0);
        let l = linha("user", "ação\n2\n3\n4\n5");
        let m = Mensagem::nova(&l, false);
        assert!(m.alterna() && m.faltam == 4);
        assert_eq!(m.rotulo_do_botao(), "Mostrar mais 2 linhas");
        let m = Mensagem::nova(&l, true);
        assert!(m.alterna() && m.faltam == 0 && m.rotulo_do_botao() == "Mostrar menos");
        assert_eq!(Mensagem::nova(&linha("user", &"ç".repeat(3_000)), false).rotulo_do_botao(), "Mostrar tudo");
        assert!(!Mensagem::nova(&linha("assistant", &"linha\n".repeat(5_000)), false).alterna());
    }

    #[test]
    fn o_passo_junta_pedido_e_resultado() {
        let pedidos = r#"[{"id":"a","function":{"name":"grep","arguments":"{}"}},{"id":"b","function":{"name":"run_command","arguments":"{\"command\":\"ls\"}"}}]"#;
        let mut l = Linha { tool_call_id: Some("b".into()), par: Some(pedidos.into()), ..linha("tool", "erro: não achei\n2\n3\n4\n5") };
        let m = Mensagem::nova(&l, false);
        assert!(m.alterna() && matches!(&m.corpo, Corpo::Passo(p) if p.comando() && p.medida.falhou));
        // os outros passos abrem pelo título, sem botão
        l.tool_call_id = Some("a".into());
        assert!(!Mensagem::nova(&l, true).alterna());

        // quem pediu só mostra o que ainda não tem resultado, e some quando não sobra nada
        let mut l = Linha { tool_calls: Some(pedidos.into()), par: Some(r#"["a"]"#.into()), ..linha("assistant", "") };
        let m = Mensagem::nova(&l, false);
        assert!(m.pendentes.len() == 1 && m.pendentes[0].comando() && m.espera_resultado() && !m.vazia());
        l.par = Some(r#"["a","b"]"#.into());
        assert!(Mensagem::nova(&l, false).vazia());
        // o prompt de sistema não aparece; um aviso do app, sim
        assert!(Mensagem::nova(&linha("system", "Você é…"), false).vazia());
        assert!(!Mensagem::nova(&Linha { nome: Some("background_job_done".into()), ..linha("system", "Terminou") }, false).vazia());
        assert_eq!([999, 1_234, 2_500_000].map(resumir), ["999", "1.2k", "2.5M"]);
    }
}
