//! Rolagem infinita: só as mensagens perto da tela ficam carregadas.
//!
//! As demais são dois espaços vazios, acima e abaixo, com a altura que elas têm (ou um palpite, para
//! as que nunca apareceram). Assim a barra de rolagem representa a sessão inteira.

use std::ops::Range;

/// Altura suposta de uma mensagem que ainda não foi desenhada.
const PALPITE: f32 = 90.0;
/// Quanto carregar para cada lado, em alturas de tela, e a menor sobra aceita antes de carregar de novo.
const CARREGAR: f32 = 1.5;
const SOBRA: f32 = 0.5;

pub struct Janela {
    alturas: Vec<f32>,
    pub carregadas: Range<usize>,
}

impl Janela {
    /// Começa no fim da conversa.
    pub fn nova(total: usize, visivel: f32) -> Self {
        let mut j = Self { alturas: vec![PALPITE; total], carregadas: 0..0 };
        j.carregadas = j.perto_de(j.altura(0..total) - visivel, visivel);
        j
    }

    pub fn total(&self) -> usize {
        self.alturas.len()
    }

    pub fn acrescentar(&mut self) {
        self.alturas.push(PALPITE);
    }

    pub fn medir(&mut self, i: usize, altura: f32) {
        self.alturas[i] = altura;
    }

    pub fn altura(&self, r: Range<usize>) -> f32 {
        self.alturas[r].iter().sum()
    }

    /// A mensagem na posição `y` da conversa, e quanto dela fica acima de `y`.
    pub fn em(&self, y: f32) -> (usize, f32) {
        let mut topo = 0.0;
        for (i, h) in self.alturas.iter().enumerate() {
            if topo + h > y {
                return (i, (y - topo).max(0.0));
            }
            topo += h;
        }
        (self.total().saturating_sub(1), 0.0)
    }

    /// Como `em`, mas prefere uma mensagem carregada que esteja na tela: a altura dela é real, e a das
    /// outras pode ser palpite. A distância é negativa quando ela começa abaixo de `y`.
    pub fn ancora(&self, y: f32, visivel: f32) -> (usize, f32) {
        let inicio = self.altura(0..self.carregadas.start);
        if !self.carregadas.is_empty() && y < inicio && inicio < y + visivel {
            return (self.carregadas.start, y - inicio);
        }
        self.em(y)
    }

    /// O carregado ainda cobre a tela (que começa em `y`) com folga?
    pub fn cobre(&self, y: f32, visivel: f32) -> bool {
        let Range { start, end } = self.carregadas;
        let inicio = self.altura(0..start);
        let fim = inicio + self.altura(start..end);
        (start == 0 || inicio <= y - SOBRA * visivel) && (end == self.total() || fim >= y + (1.0 + SOBRA) * visivel)
    }

    pub fn perto_de(&self, y: f32, visivel: f32) -> Range<usize> {
        if self.total() == 0 {
            return 0..0;
        }
        self.em(y - CARREGAR * visivel).0..self.em(y + (1.0 + CARREGAR) * visivel).0 + 1
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn carrega_so_o_que_esta_perto() {
        let mut j = Janela::nova(1000, 900.0);
        assert_eq!(j.carregadas.end, 1000);
        assert!(j.carregadas.len() < 40, "{:?}", j.carregadas);
        assert!(j.cobre(90_000.0 - 900.0, 900.0));
        assert!(!j.cobre(45_000.0, 900.0));
        j.carregadas = j.perto_de(45_000.0, 900.0);
        assert_eq!(j.carregadas, 485..526);
        assert!(j.cobre(45_000.0, 900.0));

        // a 485 começa em 43.650: dentro da tela ela é a âncora, longe dela não
        assert_eq!(j.ancora(43_000.0, 900.0), (485, -650.0));
        assert_eq!(j.ancora(9_000.0, 900.0), (100, 0.0));
    }

    #[test]
    fn alturas_medidas_mudam_as_posicoes() {
        let mut j = Janela::nova(3, 100.0);
        j.medir(0, 200.0);
        assert_eq!(j.em(210.0), (1, 10.0));
        assert_eq!(j.em(1e9), (2, 0.0));
        let vazia = Janela::nova(0, 100.0);
        assert!(vazia.carregadas.is_empty() && vazia.cobre(0.0, 100.0));
    }
}
