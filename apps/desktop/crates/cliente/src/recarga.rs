//! A busca que tenta de novo até dar certo, com espera crescente. Serve à lista de pedidos de
//! aprovação pendentes: o pedido que já esperava antes de o app conectar não volta por evento, só
//! por essa lista. Se ela falha e ninguém tenta de novo, o bot fica parado sem cartão na tela até
//! outro evento provocar a busca.
//!
//! É a regra de `apps/mobile/src/lib/recarga.ts`: cada pedido começa uma rodada nova e desliga a
//! anterior, e o resultado de uma rodada antiga não marca tentativa nenhuma. Quem guarda a recarga
//! a descarta quando a sessão acaba.

use std::time::Duration;

/// Quanto esperar antes de cada nova tentativa: cresce a cada falha seguida e para no último valor.
pub const ESPERAS_DA_RECARGA: [Duration; 6] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(16),
    Duration::from_secs(30),
];

/// Em que pé está a busca, para a tela dizer quando ela falhou.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Carga {
    #[default]
    Carregando,
    Pronta,
    Falhou,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recarga {
    rodada: u64,
    falhas_seguidas: usize,
}

impl Recarga {
    /// Começa uma rodada nova e devolve o número dela, que a busca leva consigo.
    pub fn pedir(&mut self) -> u64 {
        self.rodada += 1;
        self.falhas_seguidas = 0;
        self.rodada
    }

    /// A rodada ainda é a atual: o resultado dela vale, e a tentativa marcada para ela pode sair.
    pub fn vale(&self, rodada: u64) -> bool {
        rodada == self.rodada
    }

    /// Uma falha da rodada. Devolve quanto esperar antes da tentativa seguinte, ou `None` se a
    /// rodada já não é a atual.
    pub fn ao_falhar(&mut self, rodada: u64) -> Option<Duration> {
        if !self.vale(rodada) {
            return None;
        }
        let espera = ESPERAS_DA_RECARGA[self.falhas_seguidas.min(ESPERAS_DA_RECARGA.len() - 1)];
        self.falhas_seguidas += 1;
        Some(espera)
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn a_espera_cresce_a_cada_falha_seguida_e_para_no_ultimo_valor() {
        let mut recarga = Recarga::default();
        let rodada = recarga.pedir();
        let esperas: Vec<u64> = (0..8).map(|_| recarga.ao_falhar(rodada).expect("rodada atual").as_secs()).collect();
        assert_eq!(esperas, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn um_pedido_novo_comeca_outra_rodada_e_desliga_a_anterior() {
        let mut recarga = Recarga::default();
        let primeira = recarga.pedir();
        recarga.ao_falhar(primeira);
        recarga.ao_falhar(primeira);
        let segunda = recarga.pedir();
        // A falha que chega atrasada da rodada antiga não marca tentativa nenhuma.
        assert_eq!(recarga.ao_falhar(primeira), None);
        assert!(!recarga.vale(primeira));
        // A rodada nova começa da primeira espera.
        assert_eq!(recarga.ao_falhar(segunda), Some(Duration::from_secs(1)));
    }
}
