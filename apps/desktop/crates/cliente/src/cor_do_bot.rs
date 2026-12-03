//! A cor do fantasminha de cada bot. O servidor não guarda cor nenhuma: ela sai do id do bot, que
//! não muda, e assim o mesmo bot tem a mesma cor em toda abertura do app e em todo computador. Dois
//! bots podem cair na mesma cor; o nome continua ao lado.

/// Quantas cores de bot o tema tem.
pub const CORES: usize = 6;

/// A posição da cor do bot, de 0 a `CORES - 1`. FNV-1a sobre os bytes do id: barato, estável entre
/// versões e plataformas, sem depender do `Hasher` da biblioteca padrão, que pode mudar.
pub fn cor_do_bot(id: &str) -> usize {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash % CORES as u64) as usize
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn o_mesmo_id_da_sempre_a_mesma_cor() {
        // Valores fixos: mudar a conta trocaria a cor de todos os bots de quem já usa o app.
        assert_eq!(cor_do_bot(""), 0xcbf2_9ce4_8422_2325_u64 as usize % CORES);
        let id = "0f6c2b8e-6a1d-4f7e-9a51-3d2c8b7e4a10";
        assert_eq!(cor_do_bot(id), cor_do_bot(id));
    }

    #[test]
    fn ids_diferentes_usam_todas_as_cores() {
        let mut vistas = [0usize; CORES];
        for n in 0..600 {
            let cor = cor_do_bot(&format!("bot-{n:04}"));
            assert!(cor < CORES);
            vistas[cor] += 1;
        }
        for (cor, quantas) in vistas.iter().enumerate() {
            assert!(*quantas > 50, "a cor {cor} quase não aparece: {quantas} de 600");
        }
    }
}
