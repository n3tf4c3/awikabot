//! O formulário de tarefa como a pessoa o preenche, e o que dele vai para o servidor.
//!
//! A regra é a do esquema `EsquemaTarefaEntrada` do contrato, escrita à mão, como a do formulário
//! de bot (`formulario_bot.rs`). O esquema e este módulo são testados contra a mesma tabela, em
//! `packages/core/casos/tarefa-entrada.json`: mudar a regra é mudar o esquema, a tabela e este lado.
//!
//! O formulário de ambiente tem um campo só, o nome, e a regra dele também mora aqui
//! (`validar_ambiente`). O de template tem o nome e as instruções, com as regras do bot e o limite
//! do template, e a escolha da revisão, que vem de uma lista (`validar_template`).

use crate::api::id_valido;
use crate::contrato::{
    AmbienteEntrada, RevisaoDeTemplate, Tarefa, TarefaEdicao, TarefaEntrada, Template, TemplateEdicao, TemplateEntrada, limites,
};
use crate::formulario_bot::{aparar, mensagem_das_instrucoes, tamanho};

/// A lista de prioridade do formulário: o valor do contrato e o texto da tela, da menor para a
/// maior. A maior roda primeiro.
pub const PRIORIDADES: [(i64, &str); 4] = [(0, "Baixa"), (1, "Normal"), (2, "Alta"), (3, "Urgente")];

/// A prioridade do formulário como abre, e a de uma entrada que não a traz: é o `PRIORIDADE_PADRAO`
/// do contrato, que o contrato gerado em Rust não leva. A tabela de casos amarra os dois valores.
pub const PRIORIDADE_PADRAO: i64 = 1;

const PRIORIDADE_MAXIMA: u64 = limites::PRIORIDADE_MAXIMA as u64;

/// O formulário como a pessoa o preenche. O título e a descrição são texto digitado; o bot, o
/// template e a prioridade vêm de listas. Template `None` é o "Sem template".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamposTarefa {
    pub titulo: String,
    pub descricao: String,
    pub bot_id: String,
    pub template_id: Option<String>,
    pub prioridade: i64,
}

/// O formulário como abre para criar, antes de a tela escolher o bot: sem bot ele não passa na
/// validação, e é assim que quem não tem bot nenhum fica sem salvar.
impl Default for CamposTarefa {
    fn default() -> Self {
        Self { titulo: String::new(), descricao: String::new(), bot_id: String::new(), template_id: None, prioridade: PRIORIDADE_PADRAO }
    }
}

/// A frase de cada campo com problema.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErrosTarefa {
    pub titulo: Option<String>,
    pub descricao: Option<String>,
    pub bot: Option<String>,
    pub template: Option<String>,
    pub prioridade: Option<String>,
}

fn mensagem_do_titulo() -> String {
    format!("Informe um título com até {} caracteres.", limites::TITULO_TAREFA)
}

fn mensagem_da_descricao() -> String {
    format!("A descrição tem no máximo {} caracteres.", limites::DESCRICAO_TAREFA)
}

fn mensagem_do_bot() -> String {
    "Escolha um bot da lista.".to_owned()
}

fn mensagem_do_template() -> String {
    "Escolha um template da lista.".to_owned()
}

fn mensagem_da_prioridade() -> String {
    "Escolha uma prioridade da lista.".to_owned()
}

/// A prioridade do campo como o contrato a leva; `None` para a que está fora da lista.
fn prioridade_do_campo(prioridade: i64) -> Option<u64> {
    u64::try_from(prioridade).ok().filter(|prioridade| *prioridade <= PRIORIDADE_MAXIMA)
}

/// A entrada pronta para o servidor, ou o erro de cada campo. O título perde os espaços das
/// pontas; a descrição vai como foi digitada, e o que vem de lista não é aparado. A descrição e a
/// prioridade sempre vão, mesmo iguais ao padrão do servidor.
pub fn validar_tarefa(campos: &CamposTarefa) -> Result<TarefaEntrada, ErrosTarefa> {
    let titulo = aparar(&campos.titulo);
    let prioridade = prioridade_do_campo(campos.prioridade);
    let erros = ErrosTarefa {
        titulo: (!(1..=limites::TITULO_TAREFA).contains(&tamanho(titulo))).then(mensagem_do_titulo),
        descricao: (tamanho(&campos.descricao) > limites::DESCRICAO_TAREFA).then(mensagem_da_descricao),
        bot: (!id_valido(&campos.bot_id)).then(mensagem_do_bot),
        template: campos.template_id.as_deref().is_some_and(|template_id| !id_valido(template_id)).then(mensagem_do_template),
        prioridade: prioridade.is_none().then(mensagem_da_prioridade),
    };
    let Some(prioridade) = prioridade else {
        return Err(erros);
    };
    if erros != ErrosTarefa::default() {
        return Err(erros);
    }
    Ok(TarefaEntrada {
        bot_id: campos.bot_id.clone(),
        template_id: campos.template_id.clone(),
        titulo: titulo.to_owned(),
        descricao: Some(campos.descricao.clone()),
        prioridade: Some(prioridade),
    })
}

/// O formulário preenchido com a tarefa, para editar.
pub fn campos_da_tarefa(tarefa: &Tarefa) -> CamposTarefa {
    CamposTarefa {
        titulo: tarefa.titulo.clone(),
        descricao: tarefa.descricao.clone(),
        bot_id: tarefa.bot_id.clone(),
        template_id: tarefa.template_id.clone(),
        // Uma prioridade que não cabe no campo não existe no contrato: fica fora da lista, e a
        // validação pede outra.
        prioridade: i64::try_from(tarefa.prioridade).unwrap_or(i64::MAX),
    }
}

/// Só o que mudou em relação à tarefa, para o `PATCH`. `None` quando nada mudou: o formulário
/// fecha sem pedido, e o servidor recusaria uma edição vazia. Descrição e prioridade ausentes na
/// entrada valem o mesmo que no servidor: texto vazio e a prioridade padrão. O template sai como
/// `Some(None)` quando a tarefa tinha um e deixou de ter. O bot só vai antes da primeira
/// tentativa: depois dela a conversa da tarefa é dele, e o servidor recusa a troca.
pub fn edicao_da_tarefa(original: &Tarefa, nova: &TarefaEntrada) -> Option<TarefaEdicao> {
    let descricao = nova.descricao.as_deref().unwrap_or_default();
    let prioridade = nova.prioridade.unwrap_or(PRIORIDADE_PADRAO as u64);
    let edicao = TarefaEdicao {
        titulo: (nova.titulo != original.titulo).then(|| nova.titulo.clone()),
        descricao: (descricao != original.descricao).then(|| descricao.to_owned()),
        prioridade: (prioridade != original.prioridade).then_some(prioridade),
        bot_id: (original.tentativas == 0 && nova.bot_id != original.bot_id).then(|| nova.bot_id.clone()),
        template_id: (nova.template_id != original.template_id).then(|| nova.template_id.clone()),
    };
    (edicao != TarefaEdicao { titulo: None, descricao: None, prioridade: None, bot_id: None, template_id: None }).then_some(edicao)
}

/// O nome de um ambiente, do formulário dele, pronto para o servidor; ou a frase do campo. A regra
/// é a do nome de bot, com o limite do ambiente (`NomeAmbiente`, no contrato): sem os espaços das
/// pontas, de 1 a `NOME_AMBIENTE` caracteres.
pub fn validar_ambiente(nome: &str) -> Result<AmbienteEntrada, String> {
    let nome = aparar(nome);
    if (1..=limites::NOME_AMBIENTE).contains(&tamanho(nome)) {
        Ok(AmbienteEntrada { nome: nome.to_owned() })
    } else {
        Err(format!("Informe um nome com até {} caracteres.", limites::NOME_AMBIENTE))
    }
}

/// A lista de revisão do formulário de template: o valor do contrato e o texto da tela. A primeira
/// é a de um template novo.
pub const REVISOES: [(RevisaoDeTemplate, &str); 2] = [(RevisaoDeTemplate::Nenhuma, "Sem revisão"), (RevisaoDeTemplate::Juiz, "Pelo juiz")];

/// O que o formulário diz embaixo da lista de revisão: o que o juiz faz e o que isso custa.
pub const AJUDA_DA_REVISAO: &str = "O juiz lê a entrega de cada tarefa deste template: aprova, ou manda rodar de novo com um comentário. \
     Na segunda reprovação seguida, ou sem decisão dele, a tarefa espera você em Revisão. \
     Cada revisão gasta uso da conta do motor do juiz.";

/// O valor da revisão no contrato, como ele vai pela rede: `nenhuma` ou `juiz`.
pub fn valor_da_revisao(revisao: RevisaoDeTemplate) -> String {
    serde_json::to_value(revisao).ok().and_then(|valor| valor.as_str().map(str::to_owned)).unwrap_or_default()
}

/// A revisão de um valor do contrato; `None` para o que este app não conhece, que só um servidor
/// mais novo mandaria.
pub fn revisao_do_valor(valor: &str) -> Option<RevisaoDeTemplate> {
    serde_json::from_value(serde_json::Value::String(valor.to_owned())).ok()
}

/// O texto da revisão na tela, o mesmo da lista do formulário. A revisão é texto livre na resposta
/// do servidor: a que o app não conhece sai como veio.
pub fn rotulo_da_revisao(valor: &str) -> &str {
    let da_lista = revisao_do_valor(valor).and_then(|revisao| REVISOES.iter().find(|(da_lista, _)| *da_lista == revisao));
    da_lista.map_or(valor, |(_, rotulo)| rotulo)
}

/// O que a lista de templates diz da revisão de um deles; nada do que não pede revisão, que é o
/// caso de quase todo template.
pub fn revisao_na_lista(template: &Template) -> Option<String> {
    match revisao_do_valor(&template.revisao) {
        Some(RevisaoDeTemplate::Nenhuma) => None,
        Some(RevisaoDeTemplate::Juiz) => Some("revisão pelo juiz".to_owned()),
        None => Some(format!("revisão: {}", template.revisao)),
    }
}

/// O formulário de template como a pessoa o preenche: dois campos de texto e a revisão, que vem de
/// uma lista e fica guardada no valor do contrato. Num template que veio de um servidor mais novo,
/// a revisão pode ser uma que este app não conhece: ela fica como veio até a pessoa escolher outra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamposTemplate {
    pub nome: String,
    pub instrucoes: String,
    pub revisao: String,
}

/// O formulário como abre para criar: vazio e sem revisão.
impl Default for CamposTemplate {
    fn default() -> Self {
        Self { nome: String::new(), instrucoes: String::new(), revisao: valor_da_revisao(REVISOES[0].0) }
    }
}

/// A frase de cada campo do template com problema.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErrosTemplate {
    pub nome: Option<String>,
    pub instrucoes: Option<String>,
}

/// A entrada de um template pronta para o servidor, ou a frase de cada campo. As regras são as do
/// bot, com o limite do template: o nome perde os espaços das pontas e tem de 1 a `NOME_TEMPLATE`
/// caracteres (`NomeTemplate`, no contrato); as instruções vão como foram digitadas, com até
/// `INSTRUCOES` caracteres, e sempre vão, mesmo vazias. A revisão da lista também sempre vai; a que
/// o app não conhece não vai, e o servidor fica com a que tem.
pub fn validar_template(campos: &CamposTemplate) -> Result<TemplateEntrada, ErrosTemplate> {
    let nome = aparar(&campos.nome);
    let erros = ErrosTemplate {
        nome: (!(1..=limites::NOME_TEMPLATE).contains(&tamanho(nome)))
            .then(|| format!("Informe um nome com até {} caracteres.", limites::NOME_TEMPLATE)),
        instrucoes: (tamanho(&campos.instrucoes) > limites::INSTRUCOES).then(mensagem_das_instrucoes),
    };
    if erros != ErrosTemplate::default() {
        return Err(erros);
    }
    Ok(TemplateEntrada { nome: nome.to_owned(), instrucoes: Some(campos.instrucoes.clone()), revisao: revisao_do_valor(&campos.revisao) })
}

/// O formulário preenchido com o template, para editar.
pub fn campos_do_template(template: &Template) -> CamposTemplate {
    CamposTemplate { nome: template.nome.clone(), instrucoes: template.instrucoes.clone(), revisao: template.revisao.clone() }
}

/// Só o que mudou em relação ao template, para o `PATCH`. `None` quando nada mudou: o formulário
/// fecha sem pedido, e o servidor recusaria uma edição vazia. Instruções ausentes na entrada valem
/// o mesmo que no servidor: texto vazio. A revisão só vai quando a escolhida não é a que o template
/// tem: a que o app não conhece, se a pessoa não a trocou, chega aqui ausente e fica como está.
pub fn edicao_do_template(original: &Template, nova: &TemplateEntrada) -> Option<TemplateEdicao> {
    let instrucoes = nova.instrucoes.as_deref().unwrap_or_default();
    let edicao = TemplateEdicao {
        nome: (nova.nome != original.nome).then(|| nova.nome.clone()),
        instrucoes: (instrucoes != original.instrucoes).then(|| instrucoes.to_owned()),
        revisao: nova.revisao.filter(|revisao| valor_da_revisao(*revisao) != original.revisao),
    };
    (edicao != TemplateEdicao { nome: None, instrucoes: None, revisao: None }).then_some(edicao)
}

#[cfg(test)]
mod testes {
    use serde::Deserialize;

    use super::*;
    use crate::contrato::ColunaDaTarefa;

    const BOT: &str = "bot0000000000001";
    const OUTRO_BOT: &str = "bot0000000000002";
    const TEMPLATE: &str = "tpl0000000000001";

    fn tarefa() -> Tarefa {
        Tarefa {
            id: "tarefa0000000001".into(),
            ambiente_id: "amb0000000000001".into(),
            bot_id: BOT.into(),
            template_id: Some(TEMPLATE.into()),
            titulo: "Fazer o site".into(),
            descricao: "Com a página de contato.".into(),
            prioridade: 2,
            coluna: ColunaDaTarefa::Backlog,
            desfecho: None,
            tentativas: 0,
            gasto: crate::contrato::GastoDaTarefa::default(),
            pronta_em: None,
            arquivada_em: None,
            criada_em: 1,
            atualizada_em: 2,
            rotina_id: None,
        }
    }

    fn campos(titulo: &str, descricao: &str) -> CamposTarefa {
        CamposTarefa { titulo: titulo.into(), descricao: descricao.into(), bot_id: BOT.into(), ..CamposTarefa::default() }
    }

    fn entrada(titulo: &str, descricao: &str) -> TarefaEntrada {
        TarefaEntrada {
            bot_id: BOT.into(),
            template_id: None,
            titulo: titulo.into(),
            descricao: Some(descricao.into()),
            prioridade: Some(1),
        }
    }

    /// Os campos com erro, em ordem alfabética e com os nomes do contrato, como a tabela os lista.
    fn campos_com_erro(erros: &ErrosTarefa) -> Vec<&'static str> {
        [
            ("botId", &erros.bot),
            ("descricao", &erros.descricao),
            ("prioridade", &erros.prioridade),
            ("templateId", &erros.template),
            ("titulo", &erros.titulo),
        ]
        .into_iter()
        .filter_map(|(campo, erro)| erro.is_some().then_some(campo))
        .collect()
    }

    #[test]
    fn o_nome_do_ambiente_perde_os_espacos_das_pontas_e_conta_em_caracteres() {
        let nome_de = |texto: &str| validar_ambiente(texto).map(|entrada| entrada.nome);
        assert_eq!(nome_de("  Loja \u{a0}\n"), Ok("Loja".to_owned()));
        // Um emoji vale um caractere, como no esquema do contrato.
        let no_limite = "🚀".repeat(limites::NOME_AMBIENTE);
        assert_eq!(nome_de(&no_limite), Ok(no_limite.clone()));
        let frase = format!("Informe um nome com até {} caracteres.", limites::NOME_AMBIENTE);
        for recusado in [String::new(), " \t ".to_owned(), format!("{no_limite}a"), "a".repeat(limites::NOME_AMBIENTE + 1)] {
            assert_eq!(nome_de(&recusado), Err(frase.clone()), "{recusado:?}");
        }
        // Os espaços das pontas não contam para o limite.
        assert_eq!(nome_de(&format!(" {} ", "a".repeat(limites::NOME_AMBIENTE))), Ok("a".repeat(limites::NOME_AMBIENTE)));
    }

    // --- O template ---------------------------------------------------------------------------

    fn campos_do_template_de(nome: &str, instrucoes: &str) -> CamposTemplate {
        CamposTemplate { nome: nome.into(), instrucoes: instrucoes.into(), ..CamposTemplate::default() }
    }

    fn com_revisao(revisao: &str, campos: CamposTemplate) -> CamposTemplate {
        CamposTemplate { revisao: revisao.into(), ..campos }
    }

    fn template() -> Template {
        Template {
            id: TEMPLATE.into(),
            nome: "Revisor".into(),
            instrucoes: "Leia com cuidado.".into(),
            revisao: "nenhuma".into(),
            criado_em: 1,
            atualizado_em: 2,
        }
    }

    #[test]
    fn o_template_perde_os_espacos_do_nome_e_leva_as_instrucoes_como_foram_digitadas() {
        assert_eq!(
            validar_template(&campos_do_template_de("  Revisor \u{a0}\n", "  linha 1\n")),
            Ok(TemplateEntrada {
                nome: "Revisor".into(),
                instrucoes: Some("  linha 1\n".into()),
                revisao: Some(RevisaoDeTemplate::Nenhuma)
            })
        );
        // Instruções vazias também vão: o servidor guarda o texto vazio.
        assert_eq!(
            validar_template(&campos_do_template_de("Revisor", "")),
            Ok(TemplateEntrada { nome: "Revisor".into(), instrucoes: Some(String::new()), revisao: Some(RevisaoDeTemplate::Nenhuma) })
        );
    }

    #[test]
    fn a_revisao_do_template_vem_da_lista_e_sempre_vai_na_criacao() {
        // O formulário abre sem revisão, e a lista é a do contrato, na ordem da tela.
        assert_eq!(CamposTemplate::default(), CamposTemplate { nome: String::new(), instrucoes: String::new(), revisao: "nenhuma".into() });
        assert_eq!(REVISOES.map(|(revisao, _)| valor_da_revisao(revisao)), ["nenhuma", "juiz"]);
        assert_eq!(REVISOES.map(|(_, rotulo)| rotulo), ["Sem revisão", "Pelo juiz"]);
        for (revisao, rotulo) in REVISOES {
            let valor = valor_da_revisao(revisao);
            assert_eq!(revisao_do_valor(&valor), Some(revisao));
            assert_eq!(rotulo_da_revisao(&valor), rotulo);
            let entrada = validar_template(&com_revisao(&valor, campos_do_template_de("Revisor", ""))).expect("válido");
            assert_eq!(entrada.revisao, Some(revisao), "{valor}");
        }
        // A que o app não conhece sai como veio na tela e não vai para o servidor.
        assert_eq!(revisao_do_valor("bot_revisor"), None);
        assert_eq!(rotulo_da_revisao("bot_revisor"), "bot_revisor");
        let entrada = validar_template(&com_revisao("bot_revisor", campos_do_template_de("Revisor", ""))).expect("válido");
        assert_eq!(entrada.revisao, None);
    }

    #[test]
    fn a_lista_de_templates_so_fala_da_revisao_de_quem_pede_uma() {
        let com = |revisao: &str| revisao_na_lista(&Template { revisao: revisao.into(), ..template() });
        assert_eq!(com("nenhuma"), None);
        assert_eq!(com("juiz").as_deref(), Some("revisão pelo juiz"));
        assert_eq!(com("bot_revisor").as_deref(), Some("revisão: bot_revisor"));
    }

    #[test]
    fn a_ajuda_da_revisao_diz_o_que_o_juiz_faz_e_que_ele_gasta_uso_da_conta() {
        assert!(AJUDA_DA_REVISAO.starts_with("O juiz lê a entrega"));
        assert!(AJUDA_DA_REVISAO.ends_with("Cada revisão gasta uso da conta do motor do juiz."));
        assert!(!AJUDA_DA_REVISAO.contains("  "), "a quebra do texto no código não vira espaço dobrado na tela");
    }

    #[test]
    fn o_template_recusa_nome_e_instrucoes_fora_do_limite_contando_caracteres() {
        let frase_do_nome = format!("Informe um nome com até {} caracteres.", limites::NOME_TEMPLATE);
        let frase_das_instrucoes = format!("As instruções têm no máximo {} caracteres.", limites::INSTRUCOES);
        let no_limite = "🚀".repeat(limites::NOME_TEMPLATE);
        // Um emoji vale um caractere, como no esquema do contrato.
        assert!(validar_template(&campos_do_template_de(&no_limite, &"ã".repeat(limites::INSTRUCOES))).is_ok());
        for recusado in [String::new(), " \t ".to_owned(), format!("{no_limite}a")] {
            let erros = validar_template(&campos_do_template_de(&recusado, "")).expect_err("nome recusado");
            assert_eq!(erros, ErrosTemplate { nome: Some(frase_do_nome.clone()), instrucoes: None }, "{recusado:?}");
        }
        let erros = validar_template(&campos_do_template_de("Revisor", &"i".repeat(limites::INSTRUCOES + 1))).expect_err("instruções");
        assert_eq!(erros, ErrosTemplate { nome: None, instrucoes: Some(frase_das_instrucoes.clone()) });
        // Os dois campos com problema vêm juntos.
        let erros = validar_template(&campos_do_template_de("", &"i".repeat(limites::INSTRUCOES + 1))).expect_err("os dois");
        assert_eq!(erros, ErrosTemplate { nome: Some(frase_do_nome), instrucoes: Some(frase_das_instrucoes) });
    }

    #[test]
    fn a_edicao_do_template_leva_so_o_que_mudou() {
        let original = template();
        let entrada = |nome: &str, instrucoes: &str| validar_template(&campos_do_template_de(nome, instrucoes)).expect("válido");
        assert_eq!(campos_do_template(&original), campos_do_template_de("Revisor", "Leia com cuidado."));
        assert_eq!(edicao_do_template(&original, &entrada("Revisor", "Leia com cuidado.")), None);
        assert_eq!(
            edicao_do_template(&original, &entrada("Revisor chefe", "Leia com cuidado.")),
            Some(TemplateEdicao { nome: Some("Revisor chefe".into()), instrucoes: None, revisao: None })
        );
        assert_eq!(
            edicao_do_template(&original, &entrada("Revisor", "")),
            Some(TemplateEdicao { nome: None, instrucoes: Some(String::new()), revisao: None })
        );
        // Os espaços das pontas do nome não são mudança.
        assert_eq!(edicao_do_template(&original, &entrada("  Revisor ", "Leia com cuidado.")), None);
    }

    #[test]
    fn a_edicao_do_template_so_leva_a_revisao_que_a_pessoa_trocou() {
        let com = |revisao: &str| Template { revisao: revisao.into(), ..template() };
        let escolhendo = |original: &Template, revisao: &str| {
            let nova = validar_template(&com_revisao(revisao, campos_do_template(original))).expect("válido");
            edicao_do_template(original, &nova)
        };
        let so_a_revisao = |revisao| Some(TemplateEdicao { nome: None, instrucoes: None, revisao: Some(revisao) });
        // O formulário abre com a revisão que o template tem, e a mesma escolha não é mudança.
        assert_eq!(campos_do_template(&com("juiz")).revisao, "juiz");
        assert_eq!(escolhendo(&com("nenhuma"), "nenhuma"), None);
        assert_eq!(escolhendo(&com("juiz"), "juiz"), None);
        assert_eq!(escolhendo(&com("nenhuma"), "juiz"), so_a_revisao(RevisaoDeTemplate::Juiz));
        assert_eq!(escolhendo(&com("juiz"), "nenhuma"), so_a_revisao(RevisaoDeTemplate::Nenhuma));

        // A revisão de um servidor mais novo: sem a pessoa mexer nela, a edição de outro campo não
        // a leva, e a que não muda nada continua sem pedido.
        let do_futuro = com("bot_revisor");
        assert_eq!(campos_do_template(&do_futuro).revisao, "bot_revisor");
        assert_eq!(escolhendo(&do_futuro, "bot_revisor"), None);
        let outro_nome =
            validar_template(&CamposTemplate { nome: "Revisor chefe".into(), ..campos_do_template(&do_futuro) }).expect("válido");
        assert_eq!(
            edicao_do_template(&do_futuro, &outro_nome),
            Some(TemplateEdicao { nome: Some("Revisor chefe".into()), instrucoes: None, revisao: None })
        );
        // Trocada por uma da lista, ela vai.
        assert_eq!(escolhendo(&do_futuro, "nenhuma"), so_a_revisao(RevisaoDeTemplate::Nenhuma));
        assert_eq!(escolhendo(&do_futuro, "juiz"), so_a_revisao(RevisaoDeTemplate::Juiz));
    }

    // --- A tabela que o esquema do contrato também testa ------------------------------------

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

    /// O formulário como abre. O que falta num caso, ou na entrada esperada dele, é o daqui.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields, rename_all = "camelCase")]
    struct Padroes {
        bot_id: String,
        template_id: Option<String>,
        prioridade: i64,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields, rename_all = "camelCase")]
    struct EntradaEsperada {
        titulo: Texto,
        descricao: Option<Texto>,
        bot_id: Option<String>,
        /// Ausente ou nulo: sem template, que é também o padrão.
        template_id: Option<String>,
        prioridade: Option<i64>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields, rename_all = "camelCase")]
    struct Caso {
        caso: String,
        titulo: Texto,
        descricao: Option<Texto>,
        bot_id: Option<String>,
        template_id: Option<String>,
        prioridade: Option<i64>,
        entrada: Option<EntradaEsperada>,
        erros: Option<Vec<String>>,
    }

    #[derive(Deserialize)]
    struct Tabela {
        padroes: Padroes,
        casos: Vec<Caso>,
    }

    fn tabela() -> Tabela {
        let texto = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/core/casos/tarefa-entrada.json"));
        serde_json::from_str(texto).expect("tabela de casos")
    }

    /// Quem diverge da tabela, diverge do esquema do contrato e do servidor.
    #[test]
    fn segue_a_mesma_tabela_do_esquema_do_contrato() {
        let Tabela { padroes, casos } = tabela();
        // O teste do `core` confere estes padrões contra o esquema; aqui, contra o formulário.
        assert_eq!(padroes.prioridade, PRIORIDADE_PADRAO);
        assert_eq!(padroes.prioridade, CamposTarefa::default().prioridade);
        assert_eq!(padroes.template_id, CamposTarefa::default().template_id, "ausente e nulo são o mesmo \"Sem template\"");
        assert!(casos.len() >= 80, "a tabela encolheu: {} casos", casos.len());
        for caso in casos {
            let digitado = CamposTarefa {
                titulo: caso.titulo.montar(),
                descricao: caso.descricao.as_ref().map(Texto::montar).unwrap_or_default(),
                bot_id: caso.bot_id.clone().unwrap_or_else(|| padroes.bot_id.clone()),
                template_id: caso.template_id.clone(),
                prioridade: caso.prioridade.unwrap_or(padroes.prioridade),
            };
            let obtido = validar_tarefa(&digitado);
            match (&caso.entrada, &caso.erros) {
                (Some(esperada), None) => {
                    let prioridade = esperada.prioridade.unwrap_or(padroes.prioridade);
                    let esperada = TarefaEntrada {
                        bot_id: esperada.bot_id.clone().unwrap_or_else(|| padroes.bot_id.clone()),
                        template_id: esperada.template_id.clone(),
                        titulo: esperada.titulo.montar(),
                        descricao: Some(esperada.descricao.as_ref().map(Texto::montar).unwrap_or_default()),
                        prioridade: Some(
                            u64::try_from(prioridade).unwrap_or_else(|_| panic!("prioridade esperada negativa: {:?}", caso.caso)),
                        ),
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

    // --- validar_tarefa ---------------------------------------------------------------------

    #[test]
    fn aceita_so_o_titulo_e_o_bot_e_manda_a_descricao_vazia_e_a_prioridade_normal() {
        let lida = validar_tarefa(&campos("Fazer o site", "")).expect("válida");
        assert_eq!(lida, entrada("Fazer o site", ""));
        // No fio, com os nomes do contrato; sem template, o campo não vai, e o servidor o lê como nulo.
        assert_eq!(
            serde_json::to_string(&lida).expect("json"),
            r#"{"botId":"bot0000000000001","titulo":"Fazer o site","descricao":"","prioridade":1}"#
        );
    }

    #[test]
    fn tira_espacos_das_pontas_do_titulo_e_preserva_a_descricao() {
        assert_eq!(validar_tarefa(&campos("  Fazer o site \n", "  passo 1\n")), Ok(entrada("Fazer o site", "  passo 1\n")));
    }

    #[test]
    fn exige_titulo() {
        for titulo in ["", "   ", "\t\n", "\u{feff}"] {
            assert_eq!(validar_tarefa(&campos(titulo, "")).as_ref().map_err(campos_com_erro), Err(vec!["titulo"]), "{titulo:?}");
        }
    }

    #[test]
    fn respeita_os_limites_do_contrato_e_conta_caracteres() {
        let erros = |campos: CamposTarefa| validar_tarefa(&campos).as_ref().map_err(campos_com_erro).err().unwrap_or_default();
        assert_eq!(erros(campos(&"t".repeat(limites::TITULO_TAREFA), "")), Vec::<&str>::new());
        assert_eq!(erros(campos(&"t".repeat(limites::TITULO_TAREFA + 1), "")), ["titulo"]);
        assert_eq!(erros(campos("Fazer o site", &"d".repeat(limites::DESCRICAO_TAREFA))), Vec::<&str>::new());
        assert_eq!(erros(campos("Fazer o site", &"d".repeat(limites::DESCRICAO_TAREFA + 1))), ["descricao"]);
        // Um emoji: um caractere, duas unidades UTF-16, quatro bytes.
        assert_eq!(erros(campos(&"😀".repeat(limites::TITULO_TAREFA), &"😀".repeat(limites::DESCRICAO_TAREFA))), Vec::<&str>::new());
        assert_eq!(
            erros(campos(&"😀".repeat(limites::TITULO_TAREFA + 1), &"😀".repeat(limites::DESCRICAO_TAREFA + 1))),
            ["descricao", "titulo"]
        );
    }

    #[test]
    fn sem_bot_escolhido_o_formulario_como_abre_nao_passa() {
        let erros = validar_tarefa(&CamposTarefa { titulo: "Fazer o site".into(), ..CamposTarefa::default() }).expect_err("sem bot");
        assert_eq!(erros, ErrosTarefa { bot: Some("Escolha um bot da lista.".into()), ..ErrosTarefa::default() });
    }

    #[test]
    fn so_ids_do_servidor_valem_como_bot_e_como_template() {
        for ruim in ["", "bot", "Bot0000000000001", "bot0000000000001 ", "../../dispositiv", "bot00000000000001"] {
            let com_bot = CamposTarefa { bot_id: ruim.into(), ..campos("Fazer o site", "") };
            assert_eq!(validar_tarefa(&com_bot).as_ref().map_err(campos_com_erro), Err(vec!["botId"]), "{ruim:?}");
            let com_template = CamposTarefa { template_id: Some(ruim.into()), ..campos("Fazer o site", "") };
            assert_eq!(validar_tarefa(&com_template).as_ref().map_err(campos_com_erro), Err(vec!["templateId"]), "{ruim:?}");
        }
        let com_os_dois = CamposTarefa { bot_id: OUTRO_BOT.into(), template_id: Some(TEMPLATE.into()), ..campos("Fazer o site", "") };
        let lida = validar_tarefa(&com_os_dois).expect("válida");
        assert_eq!((lida.bot_id.as_str(), lida.template_id.as_deref()), (OUTRO_BOT, Some(TEMPLATE)));
        assert_eq!(serde_json::to_value(&lida).expect("json")["templateId"], TEMPLATE);
    }

    #[test]
    fn a_lista_de_prioridade_cobre_o_contrato_e_so_ela_passa() {
        // De zero à maior do contrato, em ordem, cada uma com o seu nome.
        let valores: Vec<i64> = PRIORIDADES.iter().map(|(valor, _)| *valor).collect();
        assert_eq!(valores, (0..=limites::PRIORIDADE_MAXIMA as i64).collect::<Vec<_>>());
        assert_eq!(PRIORIDADES.map(|(_, rotulo)| rotulo), ["Baixa", "Normal", "Alta", "Urgente"]);
        assert_eq!(PRIORIDADES.iter().find(|(valor, _)| *valor == PRIORIDADE_PADRAO).map(|(_, rotulo)| *rotulo), Some("Normal"));
        for (valor, _) in PRIORIDADES {
            let lida = validar_tarefa(&CamposTarefa { prioridade: valor, ..campos("Fazer o site", "") }).expect("da lista");
            assert_eq!(lida.prioridade, u64::try_from(valor).ok());
        }
        for fora in [-1, limites::PRIORIDADE_MAXIMA as i64 + 1, i64::MIN, i64::MAX] {
            let erros = validar_tarefa(&CamposTarefa { prioridade: fora, ..campos("Fazer o site", "") }).expect_err("fora da lista");
            assert_eq!(
                erros,
                ErrosTarefa { prioridade: Some("Escolha uma prioridade da lista.".into()), ..ErrosTarefa::default() },
                "{fora}"
            );
        }
    }

    #[test]
    fn aponta_todos_os_campos_com_problema_com_frase_em_portugues() {
        let tudo_errado = CamposTarefa {
            titulo: " ".into(),
            descricao: "d".repeat(limites::DESCRICAO_TAREFA + 1),
            bot_id: "Bot".into(),
            template_id: Some(String::new()),
            prioridade: 9,
        };
        let erros = validar_tarefa(&tudo_errado).expect_err("cinco campos com erro");
        assert_eq!(
            erros,
            ErrosTarefa {
                titulo: Some("Informe um título com até 120 caracteres.".into()),
                descricao: Some("A descrição tem no máximo 16000 caracteres.".into()),
                bot: Some("Escolha um bot da lista.".into()),
                template: Some("Escolha um template da lista.".into()),
                prioridade: Some("Escolha uma prioridade da lista.".into()),
            }
        );
        assert_eq!(campos_com_erro(&erros), ["botId", "descricao", "prioridade", "templateId", "titulo"]);
    }

    #[test]
    fn so_o_campo_com_problema_ganha_frase() {
        let erros = validar_tarefa(&campos("", "")).expect_err("título com erro");
        assert_eq!(erros, ErrosTarefa { titulo: Some(mensagem_do_titulo()), ..ErrosTarefa::default() });
    }

    // --- campos_da_tarefa -------------------------------------------------------------------

    #[test]
    fn preenche_o_formulario_com_a_tarefa() {
        assert_eq!(
            campos_da_tarefa(&tarefa()),
            CamposTarefa {
                titulo: "Fazer o site".into(),
                descricao: "Com a página de contato.".into(),
                bot_id: BOT.into(),
                template_id: Some(TEMPLATE.into()),
                prioridade: 2,
            }
        );
        assert_eq!(campos_da_tarefa(&Tarefa { template_id: None, ..tarefa() }).template_id, None);
    }

    #[test]
    fn prioridade_que_o_contrato_nao_tem_abre_fora_da_lista_e_pede_outra() {
        for estranha in [4, u64::MAX] {
            let abertos = campos_da_tarefa(&Tarefa { prioridade: estranha, ..tarefa() });
            assert_eq!(validar_tarefa(&abertos).as_ref().map_err(campos_com_erro), Err(vec!["prioridade"]), "{estranha}");
        }
    }

    // --- edicao_da_tarefa -------------------------------------------------------------------

    /// A entrada de quem abriu o formulário da tarefa e não mexeu em nada.
    fn igual() -> TarefaEntrada {
        validar_tarefa(&campos_da_tarefa(&tarefa())).expect("a tarefa do servidor é válida")
    }

    fn sem_mudanca() -> TarefaEdicao {
        TarefaEdicao { titulo: None, descricao: None, prioridade: None, bot_id: None, template_id: None }
    }

    #[test]
    fn formulario_aberto_e_salvo_sem_mexer_nao_gera_edicao() {
        assert_eq!(edicao_da_tarefa(&tarefa(), &igual()), None);
        let sem_template = Tarefa { template_id: None, descricao: String::new(), prioridade: 1, ..tarefa() };
        let lida = validar_tarefa(&campos_da_tarefa(&sem_template)).expect("a tarefa do servidor é válida");
        assert_eq!(edicao_da_tarefa(&sem_template, &lida), None);
    }

    #[test]
    fn manda_so_o_que_mudou() {
        let outro_titulo = edicao_da_tarefa(&tarefa(), &TarefaEntrada { titulo: "Refazer o site".into(), ..igual() });
        assert_eq!(outro_titulo, Some(TarefaEdicao { titulo: Some("Refazer o site".into()), ..sem_mudanca() }));
        assert_eq!(serde_json::to_string(&outro_titulo).expect("json"), r#"{"titulo":"Refazer o site"}"#);

        let outra_descricao = edicao_da_tarefa(&tarefa(), &TarefaEntrada { descricao: Some(String::new()), ..igual() });
        assert_eq!(outra_descricao, Some(TarefaEdicao { descricao: Some(String::new()), ..sem_mudanca() }));

        let urgente = edicao_da_tarefa(&tarefa(), &TarefaEntrada { prioridade: Some(3), ..igual() });
        assert_eq!(serde_json::to_string(&urgente).expect("json"), r#"{"prioridade":3}"#);

        let tudo = TarefaEntrada {
            bot_id: OUTRO_BOT.into(),
            template_id: Some("tpl0000000000002".into()),
            titulo: "Outro".into(),
            descricao: Some("x".into()),
            prioridade: Some(0),
        };
        assert_eq!(
            edicao_da_tarefa(&tarefa(), &tudo),
            Some(TarefaEdicao {
                titulo: Some("Outro".into()),
                descricao: Some("x".into()),
                prioridade: Some(0),
                bot_id: Some(OUTRO_BOT.into()),
                template_id: Some(Some("tpl0000000000002".into())),
            })
        );
    }

    #[test]
    fn manda_template_nulo_para_tirar_o_template_e_o_id_para_por_um() {
        let sem_template = edicao_da_tarefa(&tarefa(), &TarefaEntrada { template_id: None, ..igual() });
        assert_eq!(sem_template, Some(TarefaEdicao { template_id: Some(None), ..sem_mudanca() }));
        // No fio, é o `null` que o servidor lê como "sem template"; o campo ausente não mexeria nele.
        assert_eq!(serde_json::to_string(&sem_template).expect("json"), r#"{"templateId":null}"#);

        let original = Tarefa { template_id: None, ..tarefa() };
        assert_eq!(edicao_da_tarefa(&original, &TarefaEntrada { template_id: None, ..igual() }), None);
        let com_template = edicao_da_tarefa(&original, &igual());
        assert_eq!(serde_json::to_string(&com_template).expect("json"), r#"{"templateId":"tpl0000000000001"}"#);
    }

    #[test]
    fn o_bot_so_vai_antes_da_primeira_tentativa() {
        let outro_bot = TarefaEntrada { bot_id: OUTRO_BOT.into(), ..igual() };
        let antes = edicao_da_tarefa(&tarefa(), &outro_bot);
        assert_eq!(serde_json::to_string(&antes).expect("json"), r#"{"botId":"bot0000000000002"}"#);
        // Depois de rodar, a troca de bot não vai, sozinha ou junto de outra mudança.
        let que_ja_rodou = Tarefa { tentativas: 1, coluna: ColunaDaTarefa::Falhou, ..tarefa() };
        assert_eq!(edicao_da_tarefa(&que_ja_rodou, &outro_bot), None);
        let com_titulo = edicao_da_tarefa(&que_ja_rodou, &TarefaEntrada { titulo: "Outro".into(), ..outro_bot });
        assert_eq!(com_titulo, Some(TarefaEdicao { titulo: Some("Outro".into()), ..sem_mudanca() }));
    }

    #[test]
    fn descricao_e_prioridade_ausentes_valem_o_padrao_do_servidor() {
        let sem_os_dois = TarefaEntrada { descricao: None, prioridade: None, ..igual() };
        assert_eq!(
            edicao_da_tarefa(&tarefa(), &sem_os_dois),
            Some(TarefaEdicao { descricao: Some(String::new()), prioridade: Some(1), ..sem_mudanca() })
        );
        let no_padrao = Tarefa { descricao: String::new(), prioridade: 1, ..tarefa() };
        assert_eq!(edicao_da_tarefa(&no_padrao, &sem_os_dois), None);
    }
}
