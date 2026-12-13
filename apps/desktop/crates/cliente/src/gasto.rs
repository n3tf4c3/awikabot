//! A conta de uma tarefa, como a tarefa aberta a diz: quantas vezes rodou, a duração que o servidor
//! somou e, só quando o motor informou, o custo e os tokens. Sem GPUI: a janela desenha o que sai
//! daqui, sem fazer conta nenhuma.
//!
//! A conta é uma só por tarefa, e soma as tentativas e os turnos de revisão. Nulo quer
//! dizer que nenhum turno informou, e zero, que o motor disse zero: a tela nunca troca um pelo outro.

use crate::contrato::{GastoDaTarefa, Tarefa};

/// A soma inclui as revisões, sem distinguir o juiz de um bot revisor.
pub const ROTULO_DA_CONTA: &str = "Conta da tarefa, incluindo revisões";

/// A tarefa que já começou a rodar e de que o servidor ainda não mediu nada: a primeira tentativa
/// em andamento, a tentativa que uma queda interrompeu, ou um servidor anterior à conta.
pub const NADA_MEDIDO: &str = "nada medido ainda";

/// O que a tela diz no lugar de um valor que o motor não informou.
pub const NAO_INFORMOU: &str = "o motor não informou";

/// Quantas casas o custo tem depois da vírgula. Um turno custa frações de centavo: com duas casas
/// ele apareceria como zero.
const CASAS_DO_CUSTO: usize = 4;

/// O custo que existe e é menor do que a última casa mostra.
const CUSTO_MINUSCULO: &str = "menos de US$ 0,0001";

/// Um número inteiro com ponto a cada três algarismos, como se escreve em português.
pub fn milhar(numero: u64) -> String {
    agrupar(&numero.to_string())
}

fn agrupar(algarismos: &str) -> String {
    let mut saida = String::with_capacity(algarismos.len() + algarismos.len() / 3);
    for (posicao, algarismo) in algarismos.chars().enumerate() {
        if posicao > 0 && (algarismos.len() - posicao).is_multiple_of(3) {
            saida.push('.');
        }
        saida.push(algarismo);
    }
    saida
}

/// A duração em horas, minutos e segundos inteiros, sem arredondar para cima: até um minuto, só os
/// segundos; até uma hora, os minutos e os segundos; daí em diante, as horas e os minutos. O que
/// durou menos de um segundo não vira "0 s", que é o que a tela diz de quem não durou nada.
pub fn duracao_na_tela(duracao_ms: u64) -> String {
    let segundos = duracao_ms / 1000;
    match (segundos / 3600, segundos % 3600 / 60, segundos % 60) {
        (0, 0, 0) if duracao_ms == 0 => "0 s".to_owned(),
        (0, 0, 0) => "menos de 1 s".to_owned(),
        (0, 0, resto) => format!("{resto} s"),
        (0, minutos, 0) => format!("{minutos} min"),
        (0, minutos, resto) => format!("{minutos} min {resto} s"),
        (horas, 0, _) => format!("{} h", milhar(horas)),
        (horas, minutos, _) => format!("{} h {minutos} min", milhar(horas)),
    }
}

/// O custo em dólares, com quatro casas, vírgula decimal e ponto de milhar. Recebe um valor finito
/// e não negativo (`custo_informado`).
pub fn custo_na_tela(custo_usd: f64) -> String {
    let fixo = format!("{custo_usd:.CASAS_DO_CUSTO$}");
    if custo_usd > 0.0 && fixo.bytes().all(|byte| byte == b'0' || byte == b'.') {
        return CUSTO_MINUSCULO.to_owned();
    }
    let (inteiro, fracao) = fixo.split_once('.').unwrap_or((&fixo, ""));
    format!("US$ {},{fracao}", agrupar(inteiro))
}

/// O custo que a tela pode mostrar: o que o motor informou, se é um número finito e não negativo.
/// O servidor já confere isso; um valor que escape dele é dito como não informado, nunca como zero.
fn custo_informado(gasto: &GastoDaTarefa) -> Option<f64> {
    gasto.custo_usd.filter(|custo| custo.is_finite() && *custo >= 0.0)
}

/// Quantas vezes a tarefa rodou.
pub fn tentativas_na_tela(tentativas: u64) -> String {
    match tentativas {
        0 => "nenhuma tentativa".to_owned(),
        1 => "1 tentativa".to_owned(),
        tentativas => format!("{} tentativas", milhar(tentativas)),
    }
}

/// O custo e os tokens da conta. O custo sai com o rótulo de quem o disse: é a conta do próprio
/// motor, e não uma fatura. O que o motor não informou é dito assim, e não aparece como zero.
fn custo_e_tokens(gasto: &GastoDaTarefa) -> Vec<String> {
    let custo = custo_informado(gasto);
    let tokens = match (gasto.tokens_entrada, gasto.tokens_saida) {
        (None, None) => None,
        (Some(entrada), Some(saida)) => Some(format!("tokens: {} de entrada, {} de saída", milhar(entrada), milhar(saida))),
        (Some(entrada), None) => Some(format!("tokens: {} de entrada, saída não informada", milhar(entrada))),
        (None, Some(saida)) => Some(format!("tokens: entrada não informada, {} de saída", milhar(saida))),
    };
    match (custo, tokens) {
        (None, None) => vec![format!("custo e tokens: {NAO_INFORMOU}")],
        (custo, tokens) => vec![
            match custo {
                Some(custo) => format!("custo informado pelo motor: {}", custo_na_tela(custo)),
                None => format!("custo: {NAO_INFORMOU}"),
            },
            tokens.unwrap_or_else(|| format!("tokens: {NAO_INFORMOU}")),
        ],
    }
}

/// A conta da tarefa aberta, em partes que a tela junta numa linha depois de `ROTULO_DA_CONTA`: as
/// tentativas, a duração somada, o custo e os tokens. A tarefa que ainda não rodou não tem conta.
pub fn conta_da_tarefa(tarefa: &Tarefa) -> Option<Vec<String>> {
    let nada_medido = tarefa.gasto == GastoDaTarefa::default();
    if tarefa.tentativas == 0 && nada_medido {
        return None;
    }
    let mut partes = vec![tentativas_na_tela(tarefa.tentativas)];
    if nada_medido {
        partes.push(NADA_MEDIDO.to_owned());
    } else {
        partes.push(duracao_na_tela(tarefa.gasto.duracao_ms));
        partes.extend(custo_e_tokens(&tarefa.gasto));
    }
    Some(partes)
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::contrato::ColunaDaTarefa;

    #[test]
    fn o_rotulo_da_conta_inclui_revisoes_sem_atribuir_autoria() {
        assert_eq!(ROTULO_DA_CONTA, "Conta da tarefa, incluindo revisões");
    }

    #[test]
    fn a_duracao_sai_em_horas_minutos_e_segundos_sem_arredondar_para_cima() {
        let casos: [(u64, &str); 16] = [
            (0, "0 s"),
            (1, "menos de 1 s"),
            (999, "menos de 1 s"),
            (1000, "1 s"),
            (1999, "1 s"),
            (59_999, "59 s"),
            (60_000, "1 min"),
            (61_000, "1 min 1 s"),
            (93_000, "1 min 33 s"),
            (3_599_999, "59 min 59 s"),
            (3_600_000, "1 h"),
            (3_659_999, "1 h"),
            (3_660_000, "1 h 1 min"),
            (86_400_000, "24 h"),
            (3_600_000_000 + 59 * 60_000, "1.000 h 59 min"),
            (u64::MAX, "5.124.095.576.030 h 25 min"),
        ];
        for (duracao_ms, esperado) in casos {
            assert_eq!(duracao_na_tela(duracao_ms), esperado, "{duracao_ms} ms");
        }
    }

    #[test]
    fn os_inteiros_ganham_ponto_a_cada_tres_algarismos() {
        let casos: [(u64, &str); 9] = [
            (0, "0"),
            (7, "7"),
            (999, "999"),
            (1000, "1.000"),
            (12_345, "12.345"),
            (123_456, "123.456"),
            (1_000_000, "1.000.000"),
            (1_234_567_890, "1.234.567.890"),
            (u64::MAX, "18.446.744.073.709.551.615"),
        ];
        for (numero, esperado) in casos {
            assert_eq!(milhar(numero), esperado);
        }
    }

    #[test]
    fn o_custo_sai_com_quatro_casas_virgula_decimal_e_ponto_de_milhar() {
        let casos: [(f64, &str); 12] = [
            (0.0, "US$ 0,0000"),
            (0.00004, CUSTO_MINUSCULO),
            (f64::MIN_POSITIVE, CUSTO_MINUSCULO),
            (0.0001, "US$ 0,0001"),
            (0.015625, "US$ 0,0156"),
            (0.4275, "US$ 0,4275"),
            (0.99996, "US$ 1,0000"),
            (1.0, "US$ 1,0000"),
            (999.9999, "US$ 999,9999"),
            (1234.5, "US$ 1.234,5000"),
            (1_234_567.891, "US$ 1.234.567,8910"),
            (1e15, "US$ 1.000.000.000.000.000,0000"),
        ];
        for (custo, esperado) in casos {
            assert_eq!(custo_na_tela(custo), esperado, "{custo}");
        }
    }

    fn tarefa(tentativas: u64, gasto: GastoDaTarefa) -> Tarefa {
        Tarefa {
            id: "tarefatarefatar1".into(),
            ambiente_id: "ambienteambient1".into(),
            bot_id: "botbotbotbotbot1".into(),
            template_id: None,
            titulo: "Conferir".into(),
            descricao: String::new(),
            prioridade: 1,
            coluna: ColunaDaTarefa::Concluida,
            desfecho: None,
            tentativas,
            gasto,
            pronta_em: None,
            arquivada_em: None,
            criada_em: 1,
            atualizada_em: 1,
            canal: None,
            rotina_id: None,
        }
    }

    fn gasto(duracao_ms: u64, custo_usd: Option<f64>, tokens_entrada: Option<u64>, tokens_saida: Option<u64>) -> GastoDaTarefa {
        GastoDaTarefa { duracao_ms, custo_usd, tokens_entrada, tokens_saida }
    }

    #[test]
    fn a_conta_diz_as_tentativas_a_duracao_e_so_o_que_o_motor_informou() {
        let casos: [(u64, GastoDaTarefa, Option<&[&str]>); 12] = [
            // Ainda não rodou: não há conta.
            (0, GastoDaTarefa::default(), None),
            // A primeira tentativa em andamento, ou um servidor anterior à conta.
            (1, GastoDaTarefa::default(), Some(&["1 tentativa", NADA_MEDIDO])),
            (3, GastoDaTarefa::default(), Some(&["3 tentativas", NADA_MEDIDO])),
            // Um motor que não informa gasto: só a duração, que é do servidor.
            (2, gasto(72_000, None, None, None), Some(&["2 tentativas", "1 min 12 s", "custo e tokens: o motor não informou"])),
            (1, gasto(400, None, None, None), Some(&["1 tentativa", "menos de 1 s", "custo e tokens: o motor não informou"])),
            // Tudo informado.
            (
                1,
                gasto(93_000, Some(0.4275), Some(18_400), Some(2100)),
                Some(&["1 tentativa", "1 min 33 s", "custo informado pelo motor: US$ 0,4275", "tokens: 18.400 de entrada, 2.100 de saída"]),
            ),
            // Zero que o motor disse é zero na tela, e não "não informou".
            (
                1,
                gasto(5000, Some(0.0), Some(0), Some(0)),
                Some(&["1 tentativa", "5 s", "custo informado pelo motor: US$ 0,0000", "tokens: 0 de entrada, 0 de saída"]),
            ),
            // Só uma parte informada: a outra é dita como não informada.
            (
                1,
                gasto(5000, Some(0.015625), None, None),
                Some(&["1 tentativa", "5 s", "custo informado pelo motor: US$ 0,0156", "tokens: o motor não informou"]),
            ),
            (
                1,
                gasto(5000, None, Some(12), Some(8)),
                Some(&["1 tentativa", "5 s", "custo: o motor não informou", "tokens: 12 de entrada, 8 de saída"]),
            ),
            (
                1,
                gasto(5000, None, Some(12), None),
                Some(&["1 tentativa", "5 s", "custo: o motor não informou", "tokens: 12 de entrada, saída não informada"]),
            ),
            (
                1,
                gasto(5000, None, None, Some(8)),
                Some(&["1 tentativa", "5 s", "custo: o motor não informou", "tokens: entrada não informada, 8 de saída"]),
            ),
            // Valores grandes.
            (
                1234,
                gasto(u64::MAX, Some(1_234_567.891), Some(u64::MAX), Some(1_000_000)),
                Some(&[
                    "1.234 tentativas",
                    "5.124.095.576.030 h 25 min",
                    "custo informado pelo motor: US$ 1.234.567,8910",
                    "tokens: 18.446.744.073.709.551.615 de entrada, 1.000.000 de saída",
                ]),
            ),
        ];
        for (tentativas, gasto, esperado) in casos {
            let conta = conta_da_tarefa(&tarefa(tentativas, gasto.clone()));
            let esperado = esperado.map(|partes| partes.iter().map(|parte| (*parte).to_owned()).collect::<Vec<_>>());
            assert_eq!(conta, esperado, "{tentativas} tentativas, {gasto:?}");
        }
    }

    #[test]
    fn o_custo_que_nao_e_um_valor_possivel_e_dito_como_nao_informado() {
        for invalido in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.01] {
            assert_eq!(
                conta_da_tarefa(&tarefa(1, gasto(5000, Some(invalido), None, None))),
                Some(vec!["1 tentativa".to_owned(), "5 s".to_owned(), "custo e tokens: o motor não informou".to_owned()]),
                "{invalido}"
            );
        }
    }

    #[test]
    fn a_duracao_zero_com_o_resto_informado_nao_vira_nada_medido() {
        // Não acontece com o servidor de hoje, que mede todo turno; a tela diz o que veio.
        assert_eq!(
            conta_da_tarefa(&tarefa(0, gasto(0, Some(0.015625), Some(12), Some(8)))),
            Some(vec![
                "nenhuma tentativa".to_owned(),
                "0 s".to_owned(),
                "custo informado pelo motor: US$ 0,0156".to_owned(),
                "tokens: 12 de entrada, 8 de saída".to_owned(),
            ])
        );
    }
}
