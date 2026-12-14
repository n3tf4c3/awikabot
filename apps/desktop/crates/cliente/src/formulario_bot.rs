//! O formulário do bot como a pessoa digita, e o que dele vai para o servidor.
//!
//! É a mesma regra de `apps/mobile/src/lib/formulario-bot.ts`, que valida com o esquema
//! `EsquemaBotEntrada` do contrato. Aqui a regra é escrita à mão, e os dois lados são testados
//! contra a mesma tabela, em `packages/core/casos/bot-entrada.json`: mudar a regra num deles sem
//! mudar no outro quebra o teste.

use crate::contrato::{Bot, BotEdicao, BotEntrada, CorDeBot, MOTOR_PADRAO, ModoDeAcesso, limites};
use crate::cor_do_bot::cor_conhecida;

/// O formulário como a pessoa o preenche. O nome, as instruções e o modelo são texto digitado; o
/// modelo também pode vir da lista do catálogo. O motor, o esforço, a cor e o acesso vêm de listas.
/// Modelo vazio é o "Auto", esforço vazio é o "Padrão", sem cor é a automática, e acesso vazio é o
/// "Padrão do motor": o bot roda com o acesso escolhido para o motor dele.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamposBot {
    pub nome: String,
    pub instrucoes: String,
    pub modelo: String,
    pub motor: String,
    pub esforco: String,
    pub cor: Option<CorDeBot>,
    pub acesso: String,
}

/// O formulário como abre para criar: tudo vazio, no motor padrão, com a cor automática.
impl Default for CamposBot {
    fn default() -> Self {
        Self {
            nome: String::new(),
            instrucoes: String::new(),
            modelo: String::new(),
            motor: MOTOR_PADRAO.to_owned(),
            esforco: String::new(),
            cor: None,
            acesso: String::new(),
        }
    }
}

/// A lista de acesso do formulário: o valor do campo e o texto da tela. O valor vazio segue o acesso
/// do motor.
pub const OPCOES_DE_ACESSO: [(&str, &str); 3] = [("", "Padrão do motor"), ("assinatura", "Assinatura"), ("chave", "Chave de API")];

/// A frase de cada campo com problema, igual à do app de celular.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErrosBot {
    pub nome: Option<String>,
    pub instrucoes: Option<String>,
    pub modelo: Option<String>,
    pub motor: Option<String>,
    pub esforco: Option<String>,
    pub acesso: Option<String>,
}

fn mensagem_do_nome() -> String {
    format!("Informe um nome com até {} caracteres.", limites::NOME_BOT)
}

pub(crate) fn mensagem_das_instrucoes() -> String {
    format!("As instruções têm no máximo {} caracteres.", limites::INSTRUCOES)
}

fn mensagem_do_modelo() -> String {
    format!(
        "Use até {} caracteres, começando por letra ou número: letras, números, ponto, hífen, sublinhado, dois-pontos e colchetes.",
        limites::MODELO
    )
}

fn mensagem_do_motor() -> String {
    "Escolha um motor da lista.".to_owned()
}

fn mensagem_do_esforco() -> String {
    "Escolha um esforço da lista.".to_owned()
}

fn mensagem_do_acesso() -> String {
    "Escolha um acesso da lista.".to_owned()
}

/// O que o `trim()` do JavaScript tira das pontas, que é o que o esquema do contrato usa. Não é
/// o mesmo conjunto do `str::trim` do Rust: no JavaScript, U+FEFF sai e U+0085 fica; com o
/// `str::trim`, seria o contrário.
fn espaco_do_javascript(caractere: char) -> bool {
    matches!(
        caractere,
        '\u{0009}'..='\u{000D}'
            | '\u{0020}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

/// Tira das pontas o que o `trim()` do JavaScript tira, como os esquemas do contrato fazem.
pub(crate) fn aparar(texto: &str) -> &str {
    texto.trim_matches(espaco_do_javascript)
}

/// O tamanho como o esquema do contrato conta: em caracteres Unicode (pontos de código). Um emoji
/// vale um, embora ocupe duas unidades UTF-16 e quatro bytes; uma letra com acento separado vale dois.
pub(crate) fn tamanho(texto: &str) -> usize {
    texto.chars().count()
}

/// Nome de modelo do motor, já sem espaços nas pontas: começa por letra ou número e segue com
/// letras, números, ponto, sublinhado, dois-pontos, colchetes e hífen. O formato restrito impede
/// que vire uma opção de linha de comando.
fn modelo_valido(modelo: &str) -> bool {
    let bytes = modelo.as_bytes();
    (1..=limites::MODELO).contains(&tamanho(modelo))
        && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || b"._:[]-".contains(byte))
}

/// Um identificador de lista do catálogo: começa por letra minúscula e segue com minúsculas, dígitos
/// e hífen, até `maximo` caracteres. Vem de uma lista, então não há aparo.
fn identificador_valido(texto: &str, maximo: usize) -> bool {
    let bytes = texto.as_bytes();
    (1..=maximo).contains(&bytes.len())
        && bytes.first().is_some_and(u8::is_ascii_lowercase)
        && bytes.iter().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
}

/// Até 40 caracteres, como o esquema `IdMotor` do contrato.
pub(crate) fn motor_valido(motor: &str) -> bool {
    identificador_valido(motor, 40)
}

/// Até 20 caracteres, como o esquema `Esforco` do contrato.
fn esforco_valido(esforco: &str) -> bool {
    identificador_valido(esforco, 20)
}

/// O acesso como o formulário o guarda: o valor da lista, sem aparo. `None` para o que não está nela.
fn acesso_do_campo(acesso: &str) -> Option<Option<ModoDeAcesso>> {
    match acesso {
        "" => Some(None),
        "assinatura" => Some(Some(ModoDeAcesso::Assinatura)),
        "chave" => Some(Some(ModoDeAcesso::Chave)),
        _ => None,
    }
}

fn campo_do_acesso(acesso: Option<ModoDeAcesso>) -> &'static str {
    match acesso {
        None => "",
        Some(ModoDeAcesso::Assinatura) => "assinatura",
        Some(ModoDeAcesso::Chave) => "chave",
    }
}

pub fn campos_do_bot(bot: &Bot) -> CamposBot {
    CamposBot {
        nome: bot.nome.clone(),
        instrucoes: bot.instrucoes.clone(),
        modelo: bot.modelo.clone().unwrap_or_default(),
        motor: bot.motor.clone(),
        esforco: bot.esforco.clone().unwrap_or_default(),
        cor: cor_conhecida(bot.cor.as_deref()),
        acesso: campo_do_acesso(bot.acesso).to_owned(),
    }
}

/// A entrada pronta para o servidor, ou o erro de cada campo (mesmas mensagens do celular).
/// O nome e o modelo perdem os espaços das pontas; as instruções vão como foram digitadas.
// O erro é a frase de cada campo, e sai uma vez por tentativa de salvar: o tamanho dele não pesa.
#[allow(clippy::result_large_err)]
pub fn validar_bot(campos: &CamposBot) -> Result<BotEntrada, ErrosBot> {
    let nome = aparar(&campos.nome);
    let modelo = aparar(&campos.modelo);
    let acesso = acesso_do_campo(&campos.acesso);
    let erros = ErrosBot {
        nome: (!(1..=limites::NOME_BOT).contains(&tamanho(nome))).then(mensagem_do_nome),
        instrucoes: (tamanho(&campos.instrucoes) > limites::INSTRUCOES).then(mensagem_das_instrucoes),
        modelo: (!modelo.is_empty() && !modelo_valido(modelo)).then(mensagem_do_modelo),
        motor: (!motor_valido(&campos.motor)).then(mensagem_do_motor),
        esforco: (!campos.esforco.is_empty() && !esforco_valido(&campos.esforco)).then(mensagem_do_esforco),
        acesso: acesso.is_none().then(mensagem_do_acesso),
    };
    let Some(acesso) = acesso else {
        return Err(erros);
    };
    if erros != ErrosBot::default() {
        return Err(erros);
    }
    Ok(BotEntrada {
        perfil: None,
        nome: nome.to_owned(),
        instrucoes: Some(campos.instrucoes.clone()),
        modelo: (!modelo.is_empty()).then(|| modelo.to_owned()),
        motor: Some(campos.motor.clone()),
        esforco: (!campos.esforco.is_empty()).then(|| campos.esforco.clone()),
        cor: campos.cor,
        acesso,
    })
}

/// Só o que mudou em relação ao bot, para o `PATCH`. `None` quando nada mudou. Instruções
/// ausentes na entrada valem o mesmo que no servidor: texto vazio. Modelo ausente quer dizer
/// "padrão do motor", e sai como `Some(None)` quando o bot tinha um; o esforço, a cor e o acesso,
/// igual. A cor é comparada com a que o formulário abriu: uma cor gravada que este app não conhece
/// abre como a automática e só é trocada se a pessoa escolher outra. O motor nunca vai: é da criação.
pub fn edicao_do_bot(bot: &Bot, entrada: &BotEntrada) -> Option<BotEdicao> {
    let instrucoes = entrada.instrucoes.as_deref().unwrap_or_default();
    let edicao = BotEdicao {
        perfil: entrada.perfil.clone(),
        nome: (entrada.nome != bot.nome).then(|| entrada.nome.clone()),
        instrucoes: (instrucoes != bot.instrucoes).then(|| instrucoes.to_owned()),
        modelo: (entrada.modelo != bot.modelo).then(|| entrada.modelo.clone()),
        esforco: (entrada.esforco != bot.esforco).then(|| entrada.esforco.clone()),
        cor: (entrada.cor != cor_conhecida(bot.cor.as_deref())).then_some(entrada.cor),
        acesso: (entrada.acesso != bot.acesso).then_some(entrada.acesso),
    };
    (edicao != BotEdicao { perfil: None, nome: None, instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None })
        .then_some(edicao)
}

#[cfg(test)]
mod testes {
    use serde::Deserialize;

    use super::*;

    fn bot() -> Bot {
        Bot {
            id: "bot0000000000001".into(),
            nome: "Ajudante".into(),
            instrucoes: "Responda curto.".into(),
            modelo: Some("modelo-x".into()),
            motor: "claude-code".into(),
            esforco: Some("high".into()),
            cor: None,
            acesso: None,
            criado_em: 1,
            atualizado_em: 2,
            especialidade: None,
            turno_ativo: false,
            tarefa_ativa: None,
            servicos_google: None,
        }
    }

    fn campos(nome: &str, instrucoes: &str, modelo: &str) -> CamposBot {
        CamposBot { nome: nome.into(), instrucoes: instrucoes.into(), modelo: modelo.into(), ..CamposBot::default() }
    }

    fn entrada(nome: &str, instrucoes: &str, modelo: Option<&str>) -> BotEntrada {
        BotEntrada {
            perfil: None,
            nome: nome.into(),
            instrucoes: Some(instrucoes.into()),
            modelo: modelo.map(str::to_owned),
            motor: Some(MOTOR_PADRAO.into()),
            esforco: None,
            cor: None,
            acesso: None,
        }
    }

    /// Os nomes dos campos com erro, em ordem alfabética, como a tabela de casos os lista.
    fn campos_com_erro(erros: &ErrosBot) -> Vec<&'static str> {
        [
            ("acesso", &erros.acesso),
            ("esforco", &erros.esforco),
            ("instrucoes", &erros.instrucoes),
            ("modelo", &erros.modelo),
            ("motor", &erros.motor),
            ("nome", &erros.nome),
        ]
        .into_iter()
        .filter_map(|(campo, erro)| erro.is_some().then_some(campo))
        .collect()
    }

    // --- A tabela que o app de celular também testa -----------------------------------------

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
    struct EntradaEsperada {
        nome: Texto,
        instrucoes: Texto,
        modelo: Option<Texto>,
        /// Ausente: o motor padrão.
        motor: Option<Texto>,
        /// Ausente ou nulo: o esforço padrão.
        esforco: Option<Texto>,
        /// Ausente ou nulo: o acesso do motor.
        acesso: Option<Texto>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Caso {
        caso: String,
        nome: Texto,
        instrucoes: Texto,
        modelo: Texto,
        /// Ausente: o formulário como abre, no motor padrão.
        motor: Option<Texto>,
        /// Ausente: o "Padrão", texto vazio.
        esforco: Option<Texto>,
        /// Ausente: o "Padrão do motor", texto vazio.
        acesso: Option<Texto>,
        entrada: Option<EntradaEsperada>,
        erros: Option<Vec<String>>,
    }

    #[derive(Deserialize)]
    struct Tabela {
        casos: Vec<Caso>,
    }

    /// Quem diverge da tabela, diverge do outro app e do servidor.
    #[test]
    fn segue_a_mesma_tabela_do_app_de_celular() {
        let texto = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/core/casos/bot-entrada.json"));
        let tabela: Tabela = serde_json::from_str(texto).expect("tabela de casos");
        assert!(tabela.casos.len() >= 150, "a tabela encolheu: {} casos", tabela.casos.len());
        for caso in tabela.casos {
            let digitado = CamposBot {
                nome: caso.nome.montar(),
                instrucoes: caso.instrucoes.montar(),
                modelo: caso.modelo.montar(),
                motor: caso.motor.as_ref().map_or_else(|| MOTOR_PADRAO.to_owned(), Texto::montar),
                esforco: caso.esforco.as_ref().map(Texto::montar).unwrap_or_default(),
                cor: None,
                acesso: caso.acesso.as_ref().map(Texto::montar).unwrap_or_default(),
            };
            let obtido = validar_bot(&digitado);
            match (&caso.entrada, &caso.erros) {
                (Some(esperada), None) => {
                    let esperada = BotEntrada {
                        perfil: None,
                        nome: esperada.nome.montar(),
                        instrucoes: Some(esperada.instrucoes.montar()),
                        modelo: esperada.modelo.as_ref().map(Texto::montar),
                        motor: Some(esperada.motor.as_ref().map_or_else(|| MOTOR_PADRAO.to_owned(), Texto::montar)),
                        esforco: esperada.esforco.as_ref().map(Texto::montar),
                        cor: None,
                        acesso: esperada.acesso.as_ref().map(|acesso| {
                            acesso_do_campo(&acesso.montar())
                                .flatten()
                                .unwrap_or_else(|| panic!("acesso esperado fora da lista: {:?}", caso.caso))
                        }),
                    };
                    assert_eq!(obtido, Ok(esperada), "caso {:?}", caso.caso);
                }
                (None, Some(erros)) => {
                    assert!(!erros.is_empty(), "caso {:?} sem campo com erro", caso.caso);
                    let obtidos = obtido.as_ref().map_err(campos_com_erro);
                    assert_eq!(obtidos.map_err(|campos| campos.join(",")), Err(erros.join(",")), "caso {:?}", caso.caso);
                }
                _ => panic!("caso sem entrada nem erros, ou com os dois: {:?}", caso.caso),
            }
        }
    }

    // --- validar_bot ------------------------------------------------------------------------

    #[test]
    fn aceita_so_o_nome_e_manda_modelo_nulo_e_instrucoes_vazias() {
        assert_eq!(validar_bot(&campos("Ajudante", "", "")), Ok(entrada("Ajudante", "", None)));
    }

    #[test]
    fn tira_espacos_das_pontas_do_nome_e_do_modelo_e_preserva_as_instrucoes() {
        assert_eq!(
            validar_bot(&campos("  Ajudante ", "  linha 1\n", " modelo-x ")),
            Ok(entrada("Ajudante", "  linha 1\n", Some("modelo-x")))
        );
    }

    #[test]
    fn trata_modelo_so_com_espacos_como_vazio() {
        assert_eq!(validar_bot(&campos("Ajudante", "", "   ")).map(|entrada| entrada.modelo), Ok(None));
    }

    #[test]
    fn exige_nome() {
        for nome in ["", "   "] {
            assert_eq!(validar_bot(&campos(nome, "", "")).as_ref().map_err(campos_com_erro), Err(vec!["nome"]), "{nome:?}");
        }
    }

    #[test]
    fn respeita_os_limites_do_contrato_em_cada_campo() {
        let erros = |campos: CamposBot| validar_bot(&campos).as_ref().map_err(campos_com_erro).err().unwrap_or_default();
        assert_eq!(erros(campos(&"n".repeat(limites::NOME_BOT), "", "")), Vec::<&str>::new());
        assert_eq!(erros(campos(&"n".repeat(limites::NOME_BOT + 1), "", "")), ["nome"]);
        assert_eq!(erros(campos("Ajudante", &"i".repeat(limites::INSTRUCOES), "")), Vec::<&str>::new());
        assert_eq!(erros(campos("Ajudante", &"i".repeat(limites::INSTRUCOES + 1), "")), ["instrucoes"]);
        assert_eq!(erros(campos("Ajudante", "", &"m".repeat(limites::MODELO))), Vec::<&str>::new());
        assert_eq!(erros(campos("Ajudante", "", &"m".repeat(limites::MODELO + 1))), ["modelo"]);
    }

    #[test]
    fn o_tamanho_conta_caracteres_e_nao_bytes_nem_unidades_utf16() {
        // Um emoji: um caractere, duas unidades UTF-16, quatro bytes.
        assert!(validar_bot(&campos(&"😀".repeat(limites::NOME_BOT), "", "")).is_ok());
        assert!(validar_bot(&campos(&"😀".repeat(limites::NOME_BOT + 1), "", "")).is_err());
        assert!(validar_bot(&campos("Ajudante", &"ã".repeat(limites::INSTRUCOES), "")).is_ok());
    }

    #[test]
    fn recusa_modelo_fora_do_formato() {
        for modelo in ["--flag", "modelo x", "modelo/x", "-x", "modelo;rm"] {
            assert_eq!(validar_bot(&campos("Ajudante", "", modelo)).as_ref().map_err(campos_com_erro), Err(vec!["modelo"]), "{modelo}");
        }
    }

    #[test]
    fn aceita_modelo_no_formato() {
        for modelo in ["modelo-x", "familia.modelo:4.5", "modelo[1m]", "m_1"] {
            assert_eq!(validar_bot(&campos("Ajudante", "", modelo)).map(|entrada| entrada.modelo), Ok(Some(modelo.to_owned())), "{modelo}");
        }
    }

    #[test]
    fn aponta_todos_os_campos_com_problema_com_frase_em_portugues() {
        let erros = validar_bot(&campos("", &"i".repeat(limites::INSTRUCOES + 1), "--x")).expect_err("três campos com erro");
        assert_eq!(erros.nome.as_deref(), Some("Informe um nome com até 60 caracteres."));
        assert_eq!(erros.instrucoes.as_deref(), Some("As instruções têm no máximo 8000 caracteres."));
        assert_eq!(
            erros.modelo.as_deref(),
            Some(
                "Use até 80 caracteres, começando por letra ou número: letras, números, ponto, hífen, sublinhado, dois-pontos e colchetes."
            )
        );
    }

    #[test]
    fn so_o_campo_com_problema_ganha_frase() {
        let erros = validar_bot(&campos("Ajudante", "", "--x")).expect_err("modelo com erro");
        assert_eq!(erros, ErrosBot { modelo: Some(mensagem_do_modelo()), ..ErrosBot::default() });
    }

    // --- campos_do_bot ----------------------------------------------------------------------

    #[test]
    fn preenche_o_formulario_com_o_bot() {
        assert_eq!(campos_do_bot(&bot()), CamposBot { esforco: "high".into(), ..campos("Ajudante", "Responda curto.", "modelo-x") });
    }

    #[test]
    fn mostra_modelo_nulo_como_campo_vazio() {
        assert_eq!(campos_do_bot(&Bot { modelo: None, ..bot() }).modelo, "");
    }

    // --- edicao_do_bot ----------------------------------------------------------------------

    fn igual() -> BotEntrada {
        BotEntrada { esforco: Some("high".into()), ..entrada("Ajudante", "Responda curto.", Some("modelo-x")) }
    }

    fn edicao(nome: Option<&str>, instrucoes: Option<&str>, modelo: Option<Option<&str>>) -> BotEdicao {
        BotEdicao {
            perfil: None,
            nome: nome.map(str::to_owned),
            instrucoes: instrucoes.map(str::to_owned),
            modelo: modelo.map(|modelo| modelo.map(str::to_owned)),
            esforco: None,
            cor: None,
            acesso: None,
        }
    }

    #[test]
    fn devolve_none_quando_nada_mudou() {
        assert_eq!(edicao_do_bot(&bot(), &igual()), None);
    }

    #[test]
    fn manda_so_o_que_mudou() {
        assert_eq!(edicao_do_bot(&bot(), &BotEntrada { nome: "Outro".into(), ..igual() }), Some(edicao(Some("Outro"), None, None)));
        assert_eq!(edicao_do_bot(&bot(), &BotEntrada { instrucoes: Some(String::new()), ..igual() }), Some(edicao(None, Some(""), None)));
        assert_eq!(
            edicao_do_bot(&bot(), &BotEntrada { esforco: Some("high".into()), ..entrada("Outro", "x", Some("y")) }),
            Some(edicao(Some("Outro"), Some("x"), Some(Some("y"))))
        );
    }

    #[test]
    fn manda_modelo_nulo_para_tirar_o_modelo() {
        let sem_modelo = edicao_do_bot(&bot(), &BotEntrada { modelo: None, ..igual() });
        assert_eq!(sem_modelo, Some(edicao(None, None, Some(None))));
        // No fio, é o `null` que o servidor lê como "voltar ao padrão do motor".
        assert_eq!(serde_json::to_string(&sem_modelo).expect("json"), r#"{"modelo":null}"#);
    }

    #[test]
    fn bot_sem_modelo_e_entrada_sem_modelo_nao_geram_edicao() {
        let sem_modelo = Bot { modelo: None, ..bot() };
        assert_eq!(edicao_do_bot(&sem_modelo, &BotEntrada { modelo: None, ..igual() }), None);
        assert_eq!(edicao_do_bot(&sem_modelo, &igual()), Some(edicao(None, None, Some(Some("modelo-x")))));
    }

    #[test]
    fn instrucoes_ausentes_valem_texto_vazio() {
        let sem_instrucoes = BotEntrada { instrucoes: None, ..igual() };
        assert_eq!(edicao_do_bot(&bot(), &sem_instrucoes), Some(edicao(None, Some(""), None)));
        assert_eq!(edicao_do_bot(&Bot { instrucoes: String::new(), ..bot() }, &sem_instrucoes), None);
    }

    #[test]
    fn formulario_aberto_e_salvo_sem_mexer_nao_gera_edicao() {
        let lido = validar_bot(&campos_do_bot(&bot())).expect("o bot do servidor é válido");
        assert_eq!(edicao_do_bot(&bot(), &lido), None);
        let sem_modelo = Bot { modelo: None, ..bot() };
        let lido = validar_bot(&campos_do_bot(&sem_modelo)).expect("o bot do servidor é válido");
        assert_eq!(edicao_do_bot(&sem_modelo, &lido), None);
    }

    // --- motor e esforço ----------------------------------------------------------------

    #[test]
    fn o_formulario_abre_no_motor_padrao_e_manda_o_esforco_padrao_como_ausente() {
        let lido = validar_bot(&campos("Ajudante", "", "")).expect("válido");
        assert_eq!((lido.motor.as_deref(), lido.esforco.as_deref()), (Some(MOTOR_PADRAO), None));
        // No fio, o esforço padrão não vai: o servidor o lê como nulo.
        assert_eq!(serde_json::to_value(&lido).expect("json")["esforco"], serde_json::Value::Null);
    }

    #[test]
    fn leva_o_motor_e_o_esforco_escolhidos_nas_listas() {
        let escolhido = CamposBot { motor: "outro-motor".into(), esforco: "max".into(), ..campos("Ajudante", "", "") };
        let lido = validar_bot(&escolhido).expect("válido");
        assert_eq!((lido.motor.as_deref(), lido.esforco.as_deref()), (Some("outro-motor"), Some("max")));
    }

    #[test]
    fn recusa_motor_e_esforco_fora_do_formato_com_frase_em_portugues() {
        let errado = CamposBot { motor: "Claude Code".into(), esforco: "--effort".into(), ..campos("Ajudante", "", "") };
        let erros = validar_bot(&errado).expect_err("dois campos com erro");
        assert_eq!(erros.motor.as_deref(), Some("Escolha um motor da lista."));
        assert_eq!(erros.esforco.as_deref(), Some("Escolha um esforço da lista."));
        assert_eq!(campos_com_erro(&erros), ["esforco", "motor"]);
    }

    #[test]
    fn preenche_o_motor_e_o_esforco_do_bot() {
        assert_eq!((campos_do_bot(&bot()).motor.as_str(), campos_do_bot(&bot()).esforco.as_str()), ("claude-code", "high"));
        assert_eq!(campos_do_bot(&Bot { esforco: None, ..bot() }).esforco, "");
    }

    #[test]
    fn a_edicao_manda_o_esforco_que_mudou_e_nulo_para_voltar_ao_padrao() {
        let baixo = edicao_do_bot(&bot(), &BotEntrada { esforco: Some("low".into()), ..igual() });
        assert_eq!(baixo, Some(BotEdicao { esforco: Some(Some("low".into())), ..edicao(None, None, None) }));
        let padrao = edicao_do_bot(&bot(), &BotEntrada { esforco: None, ..igual() });
        assert_eq!(serde_json::to_string(&padrao).expect("json"), r#"{"esforco":null}"#);
    }

    // --- acesso -------------------------------------------------------------------------

    #[test]
    fn o_formulario_abre_seguindo_o_acesso_do_motor_e_o_manda_como_ausente() {
        let lido = validar_bot(&campos("Ajudante", "", "")).expect("válido");
        assert_eq!(lido.acesso, None);
        assert_eq!(serde_json::to_value(&lido).expect("json")["acesso"], serde_json::Value::Null);
    }

    #[test]
    fn leva_o_acesso_escolhido_na_lista_e_recusa_o_que_nao_esta_nela() {
        for (valor, esperado) in [("assinatura", ModoDeAcesso::Assinatura), ("chave", ModoDeAcesso::Chave)] {
            let lido = validar_bot(&CamposBot { acesso: valor.into(), ..campos("Ajudante", "", "") }).expect("válido");
            assert_eq!(lido.acesso, Some(esperado));
            assert_eq!(serde_json::to_value(&lido).expect("json")["acesso"], valor);
        }
        let erros = validar_bot(&CamposBot { acesso: "Chave".into(), ..campos("Ajudante", "", "") }).expect_err("fora da lista");
        assert_eq!(erros, ErrosBot { acesso: Some("Escolha um acesso da lista.".into()), ..ErrosBot::default() });
    }

    #[test]
    fn todo_valor_da_lista_de_acesso_passa_na_validacao() {
        for (valor, rotulo) in OPCOES_DE_ACESSO {
            assert!(!rotulo.is_empty());
            assert!(validar_bot(&CamposBot { acesso: valor.into(), ..campos("Ajudante", "", "") }).is_ok(), "{valor:?}");
        }
    }

    #[test]
    fn preenche_o_acesso_do_bot_e_o_formulario_salvo_sem_mexer_nao_gera_edicao() {
        assert_eq!(campos_do_bot(&bot()).acesso, "");
        for acesso in [ModoDeAcesso::Assinatura, ModoDeAcesso::Chave] {
            let com_acesso = Bot { acesso: Some(acesso), ..bot() };
            let lido = validar_bot(&campos_do_bot(&com_acesso)).expect("o bot do servidor é válido");
            assert_eq!(lido.acesso, Some(acesso));
            assert_eq!(edicao_do_bot(&com_acesso, &lido), None);
        }
    }

    #[test]
    fn a_edicao_manda_o_acesso_que_mudou_e_nulo_para_voltar_a_seguir_o_motor() {
        let pela_chave = edicao_do_bot(&bot(), &BotEntrada { acesso: Some(ModoDeAcesso::Chave), ..igual() });
        assert_eq!(serde_json::to_string(&pela_chave).expect("json"), r#"{"acesso":"chave"}"#);
        let com_chave = Bot { acesso: Some(ModoDeAcesso::Chave), ..bot() };
        let de_volta = edicao_do_bot(&com_chave, &igual());
        assert_eq!(de_volta, Some(BotEdicao { acesso: Some(None), ..edicao(None, None, None) }));
        assert_eq!(serde_json::to_string(&de_volta).expect("json"), r#"{"acesso":null}"#);
    }

    #[test]
    fn a_edicao_nunca_manda_o_motor() {
        assert_eq!(edicao_do_bot(&bot(), &BotEntrada { motor: Some("outro-motor".into()), ..igual() }), None);
    }

    // --- cor ----------------------------------------------------------------------------------

    #[test]
    fn a_cor_escolhida_vai_na_criacao_e_a_automatica_nao_vai() {
        let coral = validar_bot(&CamposBot { cor: Some(CorDeBot::Coral), ..campos("Ajudante", "", "") }).expect("válido");
        assert_eq!(coral.cor, Some(CorDeBot::Coral));
        assert!(serde_json::to_string(&coral).expect("json").contains(r#""cor":"coral""#));
        // Sem escolha, o campo não vai: o servidor grava a automática.
        let automatica = validar_bot(&campos("Ajudante", "", "")).expect("válido");
        assert!(!serde_json::to_string(&automatica).expect("json").contains("cor"));
    }

    #[test]
    fn o_formulario_abre_com_a_cor_do_bot() {
        assert_eq!(campos_do_bot(&Bot { cor: Some("lavanda".into()), ..bot() }).cor, Some(CorDeBot::Lavanda));
        assert_eq!(campos_do_bot(&bot()).cor, None);
    }

    #[test]
    fn a_edicao_manda_a_cor_que_mudou_e_nulo_para_voltar_a_automatica() {
        let lavanda = Bot { cor: Some("lavanda".into()), ..bot() };
        let ceu = edicao_do_bot(&lavanda, &BotEntrada { cor: Some(CorDeBot::Ceu), ..igual() });
        assert_eq!(serde_json::to_string(&ceu).expect("json"), r#"{"cor":"ceu"}"#);
        let automatica = edicao_do_bot(&lavanda, &igual());
        assert_eq!(serde_json::to_string(&automatica).expect("json"), r#"{"cor":null}"#);
        assert_eq!(edicao_do_bot(&lavanda, &BotEntrada { cor: Some(CorDeBot::Lavanda), ..igual() }), None);
    }

    #[test]
    fn a_cor_que_este_app_nao_conhece_so_muda_se_a_pessoa_escolher_outra() {
        // Um servidor mais novo pode gravar uma cor que este app não tem. O formulário abre com a
        // automática, e salvar outra mudança não apaga a cor gravada.
        let de_outra_versao = Bot { cor: Some("turquesa".into()), ..bot() };
        let campos_abertos = campos_do_bot(&de_outra_versao);
        assert_eq!(campos_abertos.cor, None);
        let lido = validar_bot(&CamposBot { nome: "Outro".into(), ..campos_abertos.clone() }).expect("válido");
        assert_eq!(serde_json::to_string(&edicao_do_bot(&de_outra_versao, &lido)).expect("json"), r#"{"nome":"Outro"}"#);
        let rosa = validar_bot(&CamposBot { cor: Some(CorDeBot::Rosa), ..campos_abertos }).expect("válido");
        assert_eq!(serde_json::to_string(&edicao_do_bot(&de_outra_versao, &rosa)).expect("json"), r#"{"cor":"rosa"}"#);
    }
}
