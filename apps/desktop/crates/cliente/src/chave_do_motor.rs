//! A chave de API de um motor, como a pessoa a cola no campo, e o que dela vai para o servidor.
//!
//! É a regra do esquema `EsquemaChaveDoMotor` do contrato: sem os espaços das pontas, de 8 a
//! `limites::CHAVE_DE_API` caracteres, só os visíveis do ASCII, sem espaço. Aqui ela é escrita à mão,
//! e os dois lados são testados contra a mesma tabela, em `packages/core/casos/chave-do-motor.json`:
//! mudar a regra num deles sem mudar no outro quebra o teste.

use crate::contrato::limites;
use crate::formulario_bot::aparar;

/// O mínimo de caracteres de uma chave, como no esquema do contrato.
pub const MINIMO: usize = 8;

/// Por que o texto do campo não vai para o servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChaveRecusada {
    /// O campo está vazio, ou só tem espaços.
    Vazia,
    /// Curta ou longa demais, ou com um caractere que nenhuma chave tem.
    ForaDoFormato,
}

impl ChaveRecusada {
    pub fn mensagem(self) -> String {
        match self {
            Self::Vazia => "Cole a chave de API no campo.".to_owned(),
            Self::ForaDoFormato => format!(
                "A chave de API tem de {MINIMO} a {} caracteres, sem espaços nem acentos. Confira se ela foi colada inteira.",
                limites::CHAVE_DE_API
            ),
        }
    }
}

/// A chave pronta para o servidor, sem os espaços das pontas. Ela não aparece numa mensagem de
/// erro: a recusa diz só o motivo.
pub fn validar_chave(digitada: &str) -> Result<String, ChaveRecusada> {
    let chave = aparar(digitada);
    if chave.is_empty() {
        return Err(ChaveRecusada::Vazia);
    }
    // Só o ASCII visível vale: com ele, cada caractere é um byte, e o tamanho em bytes é o do contrato.
    let visivel = chave.bytes().all(|byte| (0x21..=0x7E).contains(&byte));
    if !visivel || !(MINIMO..=limites::CHAVE_DE_API).contains(&chave.len()) {
        return Err(ChaveRecusada::ForaDoFormato);
    }
    Ok(chave.to_owned())
}

#[cfg(test)]
mod testes {
    use serde::Deserialize;

    use super::*;

    /// Um pedaço de texto da tabela: o próprio texto, ou um trecho repetido, para os casos de limite.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Parte {
        Texto(String),
        Repeticao { repete: String, vezes: usize },
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Texto {
        Inteiro(String),
        Partes(Vec<Parte>),
    }

    impl Texto {
        fn montar(&self) -> String {
            match self {
                Self::Inteiro(texto) => texto.clone(),
                Self::Partes(partes) => partes
                    .iter()
                    .map(|parte| match parte {
                        Parte::Texto(texto) => texto.clone(),
                        Parte::Repeticao { repete, vezes } => repete.repeat(*vezes),
                    })
                    .collect(),
            }
        }
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Caso {
        caso: String,
        entrada: Texto,
        chave: Option<Texto>,
        recusada: Option<bool>,
    }

    #[derive(Deserialize)]
    struct Tabela {
        casos: Vec<Caso>,
    }

    /// O corpo do pedido que leva a chave ao servidor nunca a mostra num texto de depuração: um
    /// `{:?}` num log, num `assert` ou num `dbg!` de quem o guarda não pode levar a chave para um
    /// arquivo ou para o terminal. O tipo é gerado; a regra mora em `packages/core/src/contrato-rust.ts`.
    #[test]
    fn o_corpo_que_leva_a_chave_nao_a_mostra_num_texto_de_depuracao() {
        let corpo = crate::contrato::ChaveDoMotor { chave: "sk-chave-de-mentira-0123456789".to_owned() };
        for texto in [format!("{corpo:?}"), format!("{corpo:#?}"), format!("{:?}", Some(&corpo)), format!("{:?}", vec![corpo.clone()])] {
            assert!(!texto.contains("sk-chave") && !texto.contains("0123456789"), "a chave apareceu: {texto}");
            assert!(texto.contains("ChaveDoMotor"), "o texto ainda diz de que tipo é: {texto}");
        }
        // O que vai ao servidor continua sendo a chave inteira.
        assert_eq!(serde_json::to_string(&corpo).expect("corpo em JSON"), r#"{"chave":"sk-chave-de-mentira-0123456789"}"#);
    }

    /// Quem diverge da tabela, diverge do esquema do contrato, que é o que o servidor aplica.
    #[test]
    fn segue_a_mesma_tabela_do_esquema_do_contrato() {
        let texto = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/core/casos/chave-do-motor.json"));
        let tabela: Tabela = serde_json::from_str(texto).expect("tabela de casos");
        assert!(tabela.casos.len() >= 30, "a tabela encolheu: {} casos", tabela.casos.len());
        for caso in tabela.casos {
            let obtido = validar_chave(&caso.entrada.montar());
            match (&caso.chave, caso.recusada) {
                (Some(esperada), None) => assert_eq!(obtido, Ok(esperada.montar()), "caso {:?}", caso.caso),
                (None, Some(true)) => assert!(obtido.is_err(), "caso {:?}: devia ser recusada", caso.caso),
                _ => panic!("caso sem chave nem recusa, ou com as duas: {:?}", caso.caso),
            }
        }
    }

    #[test]
    fn vazia_e_fora_do_formato_tem_motivos_diferentes() {
        for vazia in ["", "   ", "\r\n", "\u{feff}"] {
            assert_eq!(validar_chave(vazia), Err(ChaveRecusada::Vazia), "{vazia:?}");
        }
        for fora in ["abcdefg", "abcd efgh", "abcdéfgh", &"a".repeat(limites::CHAVE_DE_API + 1)] {
            assert_eq!(validar_chave(fora), Err(ChaveRecusada::ForaDoFormato), "{fora:?}");
        }
    }

    #[test]
    fn os_limites_sao_os_do_contrato() {
        assert_eq!(validar_chave(&"k".repeat(MINIMO)), Ok("k".repeat(MINIMO)));
        assert_eq!(validar_chave(&"k".repeat(MINIMO - 1)), Err(ChaveRecusada::ForaDoFormato));
        assert_eq!(validar_chave(&"k".repeat(limites::CHAVE_DE_API)), Ok("k".repeat(limites::CHAVE_DE_API)));
        // O aparo vem antes da conta: espaços em volta não fazem a chave passar do limite.
        assert_eq!(validar_chave(&format!(" {}\n", "k".repeat(limites::CHAVE_DE_API))), Ok("k".repeat(limites::CHAVE_DE_API)));
    }

    #[test]
    fn a_mensagem_nao_leva_a_chave() {
        let chave = "sk-ant-segredo com espaço";
        let recusa = validar_chave(chave).expect_err("fora do formato");
        assert!(!recusa.mensagem().contains("segredo"));
        assert!(!format!("{recusa:?}").contains("segredo"));
        assert_eq!(
            recusa.mensagem(),
            "A chave de API tem de 8 a 512 caracteres, sem espaços nem acentos. Confira se ela foi colada inteira."
        );
    }
}
