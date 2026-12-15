//! A cor do fantasminha de cada bot. A pessoa pode escolher uma das cores do tema, e o servidor a
//! guarda no bot. Sem escolha, a cor é a automática: sai do id do bot, que não muda, e assim o
//! mesmo bot tem a mesma cor em toda abertura do app e em todo computador. Dois bots podem cair na
//! mesma cor; o nome continua ao lado.

use crate::contrato::{Bot, CorDeBot};

/// Quantas cores de bot o tema tem.
pub const CORES: usize = 6;

/// As cores na ordem dos tons do tema e da linha do formulário, que é a de `CORES_DE_BOT` no
/// contrato: menta, coral, âmbar, lavanda, céu e rosa.
pub const ORDEM: [CorDeBot; CORES] = [CorDeBot::Menta, CorDeBot::Coral, CorDeBot::Ambar, CorDeBot::Lavanda, CorDeBot::Ceu, CorDeBot::Rosa];

/// A posição da cor automática, de 0 a `CORES - 1`. FNV-1a sobre os bytes do id: barato, estável
/// entre versões e plataformas, sem depender do `Hasher` da biblioteca padrão, que pode mudar.
pub fn cor_automatica(id: &str) -> usize {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash % CORES as u64) as usize
}

/// A posição de uma cor da lista.
pub fn posicao(cor: CorDeBot) -> usize {
    ORDEM.iter().position(|outra| *outra == cor).unwrap_or_default()
}

/// O nome da cor na tela.
pub fn nome_da_cor(cor: CorDeBot) -> &'static str {
    match cor {
        CorDeBot::Menta => "Menta",
        CorDeBot::Coral => "Coral",
        CorDeBot::Ambar => "Âmbar",
        CorDeBot::Lavanda => "Lavanda",
        CorDeBot::Ceu => "Céu",
        CorDeBot::Rosa => "Rosa",
    }
}

/// O nome da cor no contrato, como o servidor o grava.
pub fn nome_no_contrato(cor: CorDeBot) -> String {
    serde_json::to_value(cor).ok().and_then(|valor| valor.as_str().map(str::to_owned)).unwrap_or_default()
}

/// A cor gravada no bot, se este app a conhece. Uma cor que um servidor mais novo mande, e que
/// este app não tem, vale como nenhuma: o fantasminha fica com a automática.
pub fn cor_conhecida(gravada: Option<&str>) -> Option<CorDeBot> {
    let gravada = gravada?;
    ORDEM.into_iter().find(|cor| nome_no_contrato(*cor) == gravada)
}

/// A posição da cor com que o bot aparece: a escolhida, ou a automática.
pub fn cor_do_bot(bot: &Bot) -> usize {
    cor_conhecida(bot.cor.as_deref()).map_or_else(|| cor_automatica(&bot.id), posicao)
}

#[cfg(test)]
mod testes {
    use super::*;

    fn bot(id: &str, cor: Option<&str>) -> Bot {
        Bot {
            id: id.into(),
            nome: "Scout".into(),
            instrucoes: String::new(),
            modelo: None,
            motor: "claude-code".into(),
            esforco: None,
            cor: cor.map(Into::into),
            acesso: None,
            criado_em: 1,
            atualizado_em: 1,
            especialidade: None,
            turno_ativo: false,
            tarefa_ativa: None,
            servicos_google: None,
        }
    }

    #[test]
    fn o_mesmo_id_da_sempre_a_mesma_cor() {
        // Valores fixos: mudar a conta trocaria a cor de todos os bots de quem já usa o app.
        assert_eq!(cor_automatica(""), 0xcbf2_9ce4_8422_2325_u64 as usize % CORES);
        let id = "0f6c2b8e-6a1d-4f7e-9a51-3d2c8b7e4a10";
        assert_eq!(cor_automatica(id), cor_automatica(id));
    }

    #[test]
    fn ids_diferentes_usam_todas_as_cores() {
        let mut vistas = [0usize; CORES];
        for n in 0..600 {
            let cor = cor_automatica(&format!("bot-{n:04}"));
            assert!(cor < CORES);
            vistas[cor] += 1;
        }
        for (cor, quantas) in vistas.iter().enumerate() {
            assert!(*quantas > 50, "a cor {cor} quase não aparece: {quantas} de 600");
        }
    }

    #[test]
    fn a_ordem_e_a_do_contrato() {
        // A lista do contrato, escrita como o `index.ts` do core a escreve: mudar a ordem lá sem
        // mudar aqui trocaria a cor dos bots que já têm uma escolhida.
        let nomes: Vec<String> = ORDEM.iter().map(|cor| format!("'{}'", nome_no_contrato(*cor))).collect();
        let linha = format!("export const CORES_DE_BOT = [{}] as const;", nomes.join(", "));
        let core = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/core/src/index.ts"));
        assert!(core.contains(&linha), "o contrato não tem a linha {linha}");
    }

    #[test]
    fn a_cor_escolhida_vale_mais_que_a_automatica() {
        let id = "bot0000000000001";
        assert_eq!(cor_do_bot(&bot(id, None)), cor_automatica(id));
        for (esperada, cor) in ORDEM.iter().enumerate() {
            let nome = nome_no_contrato(*cor);
            assert_eq!(cor_do_bot(&bot(id, Some(&nome))), esperada);
            assert_eq!(cor_conhecida(Some(&nome)), Some(*cor));
        }
    }

    #[test]
    fn cor_que_este_app_nao_conhece_fica_a_automatica() {
        let id = "bot0000000000001";
        assert_eq!(cor_conhecida(Some("turquesa")), None);
        assert_eq!(cor_do_bot(&bot(id, Some("turquesa"))), cor_automatica(id));
        assert_eq!(cor_do_bot(&bot(id, Some("Menta"))), cor_automatica(id));
    }
}
