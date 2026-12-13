//! O arquivo selecionado é texto UTF-8. Importar uma skill não muda o conjunto de permissões.
use crate::contrato::{PerfilProfissional, TrechoMemoria, limites};
use std::{fs::File, io::Read, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DestinoSugerido {
    pub funcao: &'static str,
    pub titulo: &'static str,
}

/// Sugestão local e conservadora. A frase continua no campo da pessoa e não autoriza um repasse.
pub fn sugerir_destino(atual: &str, texto: &str) -> Option<DestinoSugerido> {
    let mut palavras = texto.split_whitespace();
    let mut verbo = palavras.next()?;
    if verbo.eq_ignore_ascii_case("por") {
        if !palavras.next()?.trim_end_matches(',').eq_ignore_ascii_case("favor") {
            return None;
        }
        verbo = palavras.next()?;
    }
    palavras.next()?;
    let (funcao, titulo) = match verbo.trim_end_matches(':').to_lowercase().as_str() {
        "revise" => ("revisao", "Revisor"),
        "escreva" | "redija" | "reescreva" => ("redacao", "Redator"),
        "pesquise" => ("pesquisa", "Pesquisador"),
        "analise" | "calcule" => ("analise", "Analista"),
        "implemente" | "refatore" => ("programacao", "Programador"),
        _ => return None,
    };
    (atual != funcao).then_some(DestinoSugerido { funcao, titulo })
}

pub fn ler_markdown(caminho: &Path, limite: usize) -> Result<String, &'static str> {
    if !caminho.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) || !caminho.is_file() {
        return Err("Escolha um arquivo Markdown (.md).");
    }
    let mut texto = String::new();
    File::open(caminho)
        .and_then(|f| f.take((limite * 4 + 4) as u64).read_to_string(&mut texto))
        .map_err(|_| "Confira o arquivo e a codificação UTF-8.")?;
    validar_markdown(&texto, limite)
}

fn validar_markdown(texto: &str, limite: usize) -> Result<String, &'static str> {
    let texto = texto.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    if texto.trim().is_empty() || texto.contains('\0') || texto.encode_utf16().count() > limite {
        return Err("O Markdown está vazio, é inválido ou ultrapassa o limite do campo.");
    }
    Ok(texto)
}

pub fn linhas_para_revisao(perfil: &PerfilProfissional, origem: &str, destino: &str) -> Vec<(TrechoMemoria, String)> {
    perfil
        .memoria
        .split('\n')
        .enumerate()
        .filter_map(|(linha, texto)| {
            let texto = texto.trim();
            (!texto.is_empty() && texto.encode_utf16().count() <= limites::TRECHO_MEMORIA).then(|| {
                (
                    TrechoMemoria { origem: origem.to_owned(), destino: destino.to_owned(), versao: perfil.versao, linha: linha as u64 },
                    texto.to_owned(),
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn sugere_somente_para_pedido_direto_de_outra_funcao() {
        for (pedido, funcao) in [
            ("Por favor, REVISE a nota", "revisao"),
            ("Redija o texto", "redacao"),
            ("Pesquise os preços", "pesquisa"),
            ("Calcule: 1 + 2", "analise"),
            ("  Implemente a tela", "programacao"),
        ] {
            assert_eq!(sugerir_destino("agenda", pedido).unwrap().funcao, funcao);
            assert_eq!(sugerir_destino(funcao, pedido), None);
        }
        for texto in
            ["", "Revise", "Revisemos juntos", "Não revise a nota", "Ele disse: revise a nota", "Agende para sexta", "[expo:status]"]
        {
            assert_eq!(sugerir_destino("redacao", texto), None, "{texto}");
        }
    }

    #[test]
    fn markdown_preserva_quebras_e_respeita_o_limite_do_servidor() {
        assert_eq!(validar_markdown("\u{feff}a\r\nb", 3).unwrap(), "a\nb");
        assert!(validar_markdown("😀", 1).is_err());
        assert!(validar_markdown("\0", 1).is_err());
        assert!(validar_markdown("  ", 2).is_err());
    }

    #[test]
    fn a_selecao_mantem_a_linha_original_sem_levar_o_texto_no_contrato() {
        let p = PerfilProfissional {
            funcao: "redacao".into(),
            titulo: "Autor".into(),
            proxima: "revisao".into(),
            versao: 4,
            skill: "Escreva.".into(),
            memoria: format!("\n{}\nTrecho autorizado\n", "a".repeat(limites::TRECHO_MEMORIA + 1)),
        };
        let linhas = linhas_para_revisao(&p, "a", "b");
        assert_eq!(linhas.len(), 1);
        assert_eq!(linhas[0].0.linha, 2);
        assert_eq!(linhas[0].0.versao, 4);
        assert!(!format!("{p:?}").contains("autorizado"));
    }
}
