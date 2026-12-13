//! As rotinas na tela: o formulário de rotina como a pessoa o preenche, o que dele vai para o
//! servidor, e os textos da lista e do histórico. Regra de tela sem tela.
//!
//! A regra do formulário é a do esquema `EsquemaRotinaEntrada` do contrato, escrita à mão, como a
//! do formulário de tarefa (`formulario_tarefa.rs`). O esquema e este módulo são testados contra a
//! mesma tabela, em `packages/core/casos/rotina-entrada.json`: mudar a regra é mudar o esquema, a
//! tabela e este lado. Se o fuso existe, quem diz é o servidor, com o `Intl` dele; aqui ele é
//! conferido só no formato.

use crate::api::id_valido;
use crate::contrato::{ExecucaoDeRotina, FrequenciaDeRotina, Rotina, RotinaEdicao, RotinaEntrada, limites};
use crate::formulario_bot::{aparar, tamanho};
use crate::formulario_tarefa::{PRIORIDADE_PADRAO, PRIORIDADES};

/// A lista de frequência do formulário: o valor do contrato e o texto da tela.
pub const FREQUENCIAS: [(FrequenciaDeRotina, &str); 4] = [
    (FrequenciaDeRotina::DeHoraEmHora, "De hora em hora"),
    (FrequenciaDeRotina::TodoDia, "Todo dia"),
    (FrequenciaDeRotina::DiasUteis, "Dias úteis"),
    (FrequenciaDeRotina::TodaSemana, "Toda semana"),
];

/// Os dias da semana, de 0, domingo, a 6, sábado, como o contrato os conta.
pub const DIAS_DA_SEMANA: [&str; 7] = ["Domingo", "Segunda", "Terça", "Quarta", "Quinta", "Sexta", "Sábado"];

/// O fuso do formulário quando o do sistema não pode ser lido. É o da tabela de casos.
pub const FUSO_PADRAO: &str = "America/Sao_Paulo";

/// O horário do formulário como abre: todo dia, às 9:00.
const HORA_PADRAO: i64 = 9;

/// O que o formulário diz sobre o acesso do bot: a rotina roda sem ninguém digitar.
pub const AVISO_DO_ACESSO: &str = "A rotina roda o bot sem ninguém digitar, e cada disparo gasta uso da conta do motor. \
     Num bot que segue a assinatura do motor, isso fica mais longe do uso comum dela: \
     a saída segura é uma chave de API no bot.";

/// O que o formulário diz de como a rotina anda.
pub const AJUDA_DA_ROTINA: &str = "A rotina nasce desligada: ligue-a na lista, ou no alto deste formulário depois de salvar. No horário, ela cria a tarefa em Pronta, e a fila faz o resto. \
     Se a tarefa anterior dela ainda estiver na fila, rodando ou em Revisão, aquele disparo pula. \
     O horário que passar com o servidor fora do ar não roda depois.";

/// O que o campo do horário diz na frequência de hora em hora, em que só o minuto conta.
pub const AJUDA_DO_MINUTO: &str = "De hora em hora, só os minutos contam: 00:15 roda às 0:15, 1:15, 2:15…";

/// O formulário como a pessoa o preenche. O título, a descrição, o horário e o fuso são texto
/// digitado; o resto vem de listas. A frequência fica no valor do contrato: a de um servidor mais
/// novo pode ser uma que este app não conhece. O horário chega aqui já lido (`horario_do_texto`):
/// o que não se lê como horário vem como hora -1, e a validação o recusa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamposRotina {
    pub titulo: String,
    pub descricao: String,
    pub ambiente_id: String,
    pub bot_id: String,
    pub template_id: Option<String>,
    pub prioridade: i64,
    pub frequencia: String,
    pub hora: i64,
    pub minuto: i64,
    pub dia_da_semana: Option<i64>,
    pub fuso: String,
}

/// O formulário como abre para criar, antes de a tela escolher o ambiente, o bot e o fuso do
/// sistema: sem ambiente nem bot ele não passa na validação.
impl Default for CamposRotina {
    fn default() -> Self {
        Self {
            titulo: String::new(),
            descricao: String::new(),
            ambiente_id: String::new(),
            bot_id: String::new(),
            template_id: None,
            prioridade: PRIORIDADE_PADRAO,
            frequencia: valor_da_frequencia(FrequenciaDeRotina::TodoDia),
            hora: HORA_PADRAO,
            minuto: 0,
            dia_da_semana: None,
            fuso: FUSO_PADRAO.to_owned(),
        }
    }
}

/// A frase de cada campo com problema. A hora e o minuto são um campo só na tela, o horário.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErrosRotina {
    pub titulo: Option<String>,
    pub descricao: Option<String>,
    pub ambiente: Option<String>,
    pub bot: Option<String>,
    pub template: Option<String>,
    pub prioridade: Option<String>,
    pub frequencia: Option<String>,
    pub hora: Option<String>,
    pub minuto: Option<String>,
    pub dia_da_semana: Option<String>,
    pub fuso: Option<String>,
}

impl ErrosRotina {
    /// A frase do campo do horário: a da hora ou a do minuto, que são a mesma.
    pub fn horario(&self) -> Option<String> {
        self.hora.clone().or_else(|| self.minuto.clone())
    }
}

/// A frase do horário, para a hora e para o minuto.
pub fn mensagem_do_horario() -> String {
    "Informe o horário como HH:MM, de 00:00 a 23:59.".to_owned()
}

/// O valor da frequência no contrato, como ele vai pela rede.
pub fn valor_da_frequencia(frequencia: FrequenciaDeRotina) -> String {
    serde_json::to_value(frequencia).ok().and_then(|valor| valor.as_str().map(str::to_owned)).unwrap_or_default()
}

/// A frequência de um valor do contrato; `None` para a que este app não conhece.
pub fn frequencia_do_valor(valor: &str) -> Option<FrequenciaDeRotina> {
    serde_json::from_value(serde_json::Value::String(valor.to_owned())).ok()
}

/// O texto da frequência na tela, o mesmo da lista do formulário; a desconhecida sai como veio.
pub fn rotulo_da_frequencia(valor: &str) -> &str {
    let da_lista = frequencia_do_valor(valor).and_then(|frequencia| FREQUENCIAS.iter().find(|(da_lista, _)| *da_lista == frequencia));
    da_lista.map_or(valor, |(_, rotulo)| rotulo)
}

/// O fuso no formato do contrato (\`Fuso\`, no core): letras, números, \`_\`, \`+\` e \`-\`, em partes
/// separadas por barra, começando por uma letra, com até \`limites::FUSO\` caracteres.
pub fn fuso_no_formato(fuso: &str) -> bool {
    let permitido = |letra: char| letra.is_ascii_alphanumeric() || matches!(letra, '_' | '+' | '-');
    fuso.chars().next().is_some_and(|primeira| primeira.is_ascii_alphabetic())
        && fuso.chars().count() <= limites::FUSO
        && fuso.split('/').all(|parte| !parte.is_empty() && parte.chars().all(permitido))
}

/// A hora e o minuto de um texto "HH:MM" (ou "H:MM"); `None` para o que não se lê assim. O número
/// fora do relógio, como 24:00, é lido, e a validação o recusa com a frase do campo.
pub fn horario_do_texto(texto: &str) -> Option<(i64, i64)> {
    let (hora, minuto) = texto.trim().split_once(':')?;
    let numero = |parte: &str, maximo: usize| -> Option<i64> {
        (!parte.is_empty() && parte.len() <= maximo && parte.chars().all(|letra| letra.is_ascii_digit()))
            .then(|| parte.parse().ok())
            .flatten()
    };
    Some((numero(hora, 2)?, numero(minuto, 2).filter(|_| minuto.len() == 2)?))
}

/// O texto do campo do horário: "09:00".
pub fn texto_do_horario(hora: u64, minuto: u64) -> String {
    format!("{hora:02}:{minuto:02}")
}

/// A entrada pronta para o servidor, ou o erro de cada campo. A regra de que o dia da semana vale
/// só, e sempre, em toda semana é conferida só com os outros campos certos, como no esquema. O
/// título perde os espaços das pontas; a descrição vai como foi digitada. Tudo vai, mesmo igual ao
/// padrão do servidor.
// O erro é a frase de cada campo, e sai uma vez por tentativa de salvar: o tamanho dele não pesa.
#[allow(clippy::result_large_err)]
pub fn validar_rotina(campos: &CamposRotina) -> Result<RotinaEntrada, ErrosRotina> {
    let titulo = aparar(&campos.titulo);
    let prioridade = u64::try_from(campos.prioridade).ok().filter(|prioridade| *prioridade <= limites::PRIORIDADE_MAXIMA as u64);
    let frequencia = frequencia_do_valor(&campos.frequencia);
    let hora = u64::try_from(campos.hora).ok().filter(|hora| *hora <= 23);
    let minuto = u64::try_from(campos.minuto).ok().filter(|minuto| *minuto <= 59);
    let dia_da_semana = campos.dia_da_semana.map(|dia| u64::try_from(dia).ok().filter(|dia| *dia <= 6));
    let mut erros = ErrosRotina {
        titulo: (!(1..=limites::TITULO_TAREFA).contains(&tamanho(titulo)))
            .then(|| format!("Informe um título com até {} caracteres.", limites::TITULO_TAREFA)),
        descricao: (tamanho(&campos.descricao) > limites::DESCRICAO_TAREFA)
            .then(|| format!("A descrição tem no máximo {} caracteres.", limites::DESCRICAO_TAREFA)),
        ambiente: (!id_valido(&campos.ambiente_id)).then(|| "Escolha um ambiente da lista.".to_owned()),
        bot: (!id_valido(&campos.bot_id)).then(|| "Escolha um bot da lista.".to_owned()),
        template: campos
            .template_id
            .as_deref()
            .is_some_and(|template_id| !id_valido(template_id))
            .then(|| "Escolha um template da lista.".to_owned()),
        prioridade: prioridade.is_none().then(|| "Escolha uma prioridade da lista.".to_owned()),
        frequencia: frequencia.is_none().then(|| "Escolha uma frequência da lista.".to_owned()),
        hora: hora.is_none().then(mensagem_do_horario),
        minuto: minuto.is_none().then(mensagem_do_horario),
        dia_da_semana: dia_da_semana.is_some_and(|dia| dia.is_none()).then(|| "Escolha um dia da semana da lista.".to_owned()),
        fuso: (!fuso_no_formato(&campos.fuso))
            .then(|| format!("Informe o fuso como na base de fusos, como America/Sao_Paulo, com até {} caracteres.", limites::FUSO)),
    };
    let (Some(prioridade), Some(frequencia), Some(hora), Some(minuto)) = (prioridade, frequencia, hora, minuto) else {
        return Err(erros);
    };
    if erros != ErrosRotina::default() {
        return Err(erros);
    }
    let dia_da_semana = dia_da_semana.flatten();
    if (frequencia == FrequenciaDeRotina::TodaSemana) != dia_da_semana.is_some() {
        erros.dia_da_semana = Some(if dia_da_semana.is_some() {
            "Só a frequência de toda semana tem dia da semana.".to_owned()
        } else {
            "Escolha o dia da semana.".to_owned()
        });
        return Err(erros);
    }
    Ok(RotinaEntrada {
        ambiente_id: campos.ambiente_id.clone(),
        bot_id: campos.bot_id.clone(),
        template_id: campos.template_id.clone(),
        titulo: titulo.to_owned(),
        descricao: Some(campos.descricao.clone()),
        prioridade: Some(prioridade),
        frequencia,
        hora: Some(hora),
        minuto: Some(minuto),
        dia_da_semana,
        fuso: campos.fuso.clone(),
    })
}

/// O formulário preenchido com a rotina, para editar.
pub fn campos_da_rotina(rotina: &Rotina) -> CamposRotina {
    let inteiro = |valor: u64| i64::try_from(valor).unwrap_or(i64::MAX);
    CamposRotina {
        titulo: rotina.titulo.clone(),
        descricao: rotina.descricao.clone(),
        ambiente_id: rotina.ambiente_id.clone(),
        bot_id: rotina.bot_id.clone(),
        template_id: rotina.template_id.clone(),
        prioridade: inteiro(rotina.prioridade),
        frequencia: rotina.frequencia.clone(),
        hora: inteiro(rotina.hora),
        minuto: inteiro(rotina.minuto),
        dia_da_semana: rotina.dia_da_semana.map(inteiro),
        fuso: rotina.fuso.clone(),
    }
}

/// Só o que mudou em relação à rotina, para o `PATCH`. `None` quando nada mudou: o formulário
/// fecha sem pedido. Ligar e desligar não passam por aqui (`edicao_de_ligar`). O template e o dia
/// da semana saem como `Some(None)` quando a rotina tinha um e deixou de ter.
pub fn edicao_da_rotina(original: &Rotina, nova: &RotinaEntrada) -> Option<RotinaEdicao> {
    let descricao = nova.descricao.as_deref().unwrap_or_default();
    let prioridade = nova.prioridade.unwrap_or(PRIORIDADE_PADRAO as u64);
    let (hora, minuto) = (nova.hora.unwrap_or(0), nova.minuto.unwrap_or(0));
    let edicao = RotinaEdicao {
        ambiente_id: (nova.ambiente_id != original.ambiente_id).then(|| nova.ambiente_id.clone()),
        bot_id: (nova.bot_id != original.bot_id).then(|| nova.bot_id.clone()),
        template_id: (nova.template_id != original.template_id).then(|| nova.template_id.clone()),
        titulo: (nova.titulo != original.titulo).then(|| nova.titulo.clone()),
        descricao: (descricao != original.descricao).then(|| descricao.to_owned()),
        prioridade: (prioridade != original.prioridade).then_some(prioridade),
        frequencia: (valor_da_frequencia(nova.frequencia) != original.frequencia).then_some(nova.frequencia),
        hora: (hora != original.hora).then_some(hora),
        minuto: (minuto != original.minuto).then_some(minuto),
        dia_da_semana: (nova.dia_da_semana != original.dia_da_semana).then_some(nova.dia_da_semana),
        fuso: (nova.fuso != original.fuso).then(|| nova.fuso.clone()),
        ligada: None,
    };
    (edicao != edicao_vazia()).then_some(edicao)
}

/// A edição que só liga ou desliga a rotina.
pub fn edicao_de_ligar(ligada: bool) -> RotinaEdicao {
    RotinaEdicao { ligada: Some(ligada), ..edicao_vazia() }
}

fn edicao_vazia() -> RotinaEdicao {
    RotinaEdicao {
        ambiente_id: None,
        bot_id: None,
        template_id: None,
        titulo: None,
        descricao: None,
        prioridade: None,
        frequencia: None,
        hora: None,
        minuto: None,
        dia_da_semana: None,
        fuso: None,
        ligada: None,
    }
}

// --- O que a tela diz ------------------------------------------------------------------------

/// O horário da rotina numa frase: "Todo dia às 09:00", "De hora em hora, aos 15 minutos",
/// "Toda semana, segunda às 08:30". A frequência que o app não conhece sai como veio.
pub fn frase_do_horario(rotina: &Rotina) -> String {
    let horario = texto_do_horario(rotina.hora, rotina.minuto);
    match frequencia_do_valor(&rotina.frequencia) {
        Some(FrequenciaDeRotina::DeHoraEmHora) => match rotina.minuto {
            0 => "De hora em hora, na hora cheia".to_owned(),
            1 => "De hora em hora, a 1 minuto".to_owned(),
            minuto => format!("De hora em hora, aos {minuto} minutos"),
        },
        Some(FrequenciaDeRotina::TodoDia) => format!("Todo dia às {horario}"),
        Some(FrequenciaDeRotina::DiasUteis) => format!("Dias úteis às {horario}"),
        Some(FrequenciaDeRotina::TodaSemana) => {
            let dia = rotina.dia_da_semana.and_then(|dia| DIAS_DA_SEMANA.get(usize::try_from(dia).ok()?)).copied().unwrap_or("?");
            format!("Toda semana, {} às {horario}", dia.to_lowercase())
        }
        None => format!("{} às {horario}", rotina.frequencia),
    }
}

/// O estado da rotina na lista: desligada, ou ligada com quanto falta para o próximo disparo.
pub fn estado_da_rotina(rotina: &Rotina, agora: u64) -> String {
    match (rotina.ligada, rotina.proximo_disparo) {
        (false, _) => "desligada".to_owned(),
        (true, Some(proximo)) => format!("ligada · próxima {}", daqui_a(proximo, agora)),
        (true, None) => "ligada".to_owned(),
    }
}

/// Quanto falta até um instante, em dias, horas e minutos inteiros: "em 3 h 20 min". O que já
/// chegou é "agora": a agenda do servidor está para disparar.
pub fn daqui_a(instante: u64, agora: u64) -> String {
    let Some(falta) = instante.checked_sub(agora).filter(|falta| *falta > 0) else {
        return "agora".to_owned();
    };
    format!("em {}", intervalo(falta))
}

/// Quanto tempo passou desde um instante: "há 2 h". O que ainda não chegou, de um relógio
/// adiantado, é "agora".
pub fn ha_quanto(instante: u64, agora: u64) -> String {
    match agora.checked_sub(instante).filter(|passou| *passou >= 60_000) {
        Some(passou) => format!("há {}", intervalo(passou)),
        None => "agora".to_owned(),
    }
}

/// Um intervalo em milissegundos, nas duas maiores unidades: "2 dias e 3 h", "3 h 20 min", "5 min";
/// menos de um minuto é "menos de 1 min".
fn intervalo(ms: u64) -> String {
    let minutos = ms / 60_000;
    let (dias, horas, minutos) = (minutos / 1440, minutos / 60 % 24, minutos % 60);
    match (dias, horas, minutos) {
        (0, 0, 0) => "menos de 1 min".to_owned(),
        (0, 0, minutos) => format!("{minutos} min"),
        (0, horas, 0) => format!("{horas} h"),
        (0, horas, minutos) => format!("{horas} h {minutos} min"),
        (1, 0, _) => "1 dia".to_owned(),
        (1, horas, _) => format!("1 dia e {horas} h"),
        (dias, 0, _) => format!("{dias} dias"),
        (dias, horas, _) => format!("{dias} dias e {horas} h"),
    }
}

/// O que a linha de uma execução do histórico diz: quando, de onde veio e o que deu. O resultado,
/// a origem e a causa são texto na resposta: os que o app não conhece saem como vieram.
pub fn linha_da_execucao(execucao: &ExecucaoDeRotina, agora: u64) -> String {
    let origem = match execucao.origem.as_str() {
        "horario" => "no horário",
        "agora" => "rodar agora",
        outra => outra,
    };
    let resultado = match (execucao.resultado.as_str(), execucao.causa.as_deref()) {
        ("criada", _) => "a tarefa foi criada".to_owned(),
        ("pulada", Some("anterior_viva")) => "pulou: a tarefa anterior ainda não tinha terminado".to_owned(),
        ("pulada", Some("limite_de_tarefas")) => "pulou: o ambiente estava no limite de tarefas".to_owned(),
        ("pulada", Some("delegacao_indisponivel")) => {
            "pulou porque a equipe mudou ou falta um responsável. Confira o canal e religue a rotina.".to_owned()
        }
        ("pulada", Some("limite_de_pedidos")) => "pulou porque o canal estava cheio".to_owned(),
        ("pulada", Some(causa)) => format!("pulou: {causa}"),
        ("pulada", None) => "pulou".to_owned(),
        ("perdida", _) => "perdida: o horário passou com o servidor fora do ar".to_owned(),
        (outro, _) => outro.to_owned(),
    };
    format!("{} · {origem} · {resultado}", ha_quanto(execucao.momento, agora))
}

/// O texto da prioridade na lista do formulário; a que está fora da lista sai como número.
pub fn rotulo_da_prioridade_da_rotina(prioridade: u64) -> String {
    PRIORIDADES
        .iter()
        .find(|(valor, _)| u64::try_from(*valor).ok() == Some(prioridade))
        .map_or_else(|| prioridade.to_string(), |(_, rotulo)| (*rotulo).to_owned())
}

#[cfg(test)]
mod testes {
    use serde::Deserialize;

    use super::*;

    const AMBIENTE: &str = "amb0000000000001";
    const BOT: &str = "bot0000000000001";
    const TEMPLATE: &str = "tpl0000000000001";

    fn rotina() -> Rotina {
        Rotina {
            id: "rotina0000000001".into(),
            ambiente_id: AMBIENTE.into(),
            bot_id: BOT.into(),
            template_id: Some(TEMPLATE.into()),
            titulo: "Conferir o site".into(),
            descricao: "Abra a página.".into(),
            prioridade: 1,
            frequencia: "todo_dia".into(),
            hora: 9,
            minuto: 0,
            dia_da_semana: None,
            fuso: FUSO_PADRAO.into(),
            ligada: false,
            proximo_disparo: None,
            criada_em: 1,
            atualizada_em: 2,
        }
    }

    // --- A tabela de casos, a mesma do esquema ---------------------------------------------

    /// Um texto da tabela: inteiro, ou em partes, com repetições para os longos.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Texto {
        Inteiro(String),
        Partes(Vec<Parte>),
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Parte {
        Texto(String),
        Repeticao { repete: String, vezes: usize },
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

    /// Os campos de um caso ou de uma entrada esperada; o que falta é o do formulário como abre.
    /// Um campo nulo na tabela é diferente de um ausente só no template e no dia da semana, e lá
    /// os dois valem o mesmo: sem template, sem dia.
    #[derive(Deserialize, Default)]
    #[serde(deny_unknown_fields, rename_all = "camelCase")]
    struct Campos {
        ambiente_id: Option<String>,
        bot_id: Option<String>,
        template_id: Option<String>,
        titulo: Option<Texto>,
        descricao: Option<Texto>,
        prioridade: Option<i64>,
        frequencia: Option<String>,
        hora: Option<i64>,
        minuto: Option<i64>,
        dia_da_semana: Option<i64>,
        fuso: Option<Texto>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields, rename_all = "camelCase")]
    struct Padroes {
        ambiente_id: String,
        bot_id: String,
        template_id: Option<String>,
        titulo: String,
        descricao: String,
        prioridade: i64,
        frequencia: String,
        hora: i64,
        minuto: i64,
        dia_da_semana: Option<i64>,
        fuso: String,
    }

    impl Padroes {
        fn com(&self, campos: &Campos) -> CamposRotina {
            CamposRotina {
                titulo: campos.titulo.as_ref().map_or_else(|| self.titulo.clone(), Texto::montar),
                descricao: campos.descricao.as_ref().map_or_else(|| self.descricao.clone(), Texto::montar),
                ambiente_id: campos.ambiente_id.clone().unwrap_or_else(|| self.ambiente_id.clone()),
                bot_id: campos.bot_id.clone().unwrap_or_else(|| self.bot_id.clone()),
                template_id: campos.template_id.clone().or_else(|| self.template_id.clone()),
                prioridade: campos.prioridade.unwrap_or(self.prioridade),
                frequencia: campos.frequencia.clone().unwrap_or_else(|| self.frequencia.clone()),
                hora: campos.hora.unwrap_or(self.hora),
                minuto: campos.minuto.unwrap_or(self.minuto),
                dia_da_semana: campos.dia_da_semana.or(self.dia_da_semana),
                fuso: campos.fuso.as_ref().map_or_else(|| self.fuso.clone(), Texto::montar),
            }
        }
    }

    struct Caso {
        caso: String,
        campos: Campos,
        entrada: Option<Campos>,
        erros: Option<Vec<String>>,
    }

    #[derive(Deserialize)]
    struct Tabela {
        padroes: Padroes,
        casos: Vec<serde_json::Map<String, serde_json::Value>>,
    }

    fn tirar<T: serde::de::DeserializeOwned>(caso: &mut serde_json::Map<String, serde_json::Value>, chave: &str, nome: &str) -> Option<T> {
        caso.remove(chave).map(serde_json::from_value).transpose().unwrap_or_else(|erro| panic!("{nome}: {erro}"))
    }

    /// Cada caso tem o nome, a entrada esperada ou os erros, e os campos do formulário soltos ao lado
    /// deles: os três saem antes, e o resto é lido como campos, que recusam um nome que não conhecem.
    fn tabela() -> (Padroes, Vec<Caso>) {
        let texto = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/core/casos/rotina-entrada.json"));
        let Tabela { padroes, casos } = serde_json::from_str(texto).expect("tabela de casos");
        let casos = casos
            .into_iter()
            .map(|mut caso| {
                let nome: String = serde_json::from_value(caso.remove("caso").expect("nome do caso")).expect("nome do caso");
                let entrada = tirar(&mut caso, "entrada", &nome);
                let erros = tirar(&mut caso, "erros", &nome);
                let campos = serde_json::from_value(serde_json::Value::Object(caso)).unwrap_or_else(|erro| panic!("{nome}: {erro}"));
                Caso { caso: nome, campos, entrada, erros }
            })
            .collect();
        (padroes, casos)
    }

    /// Os campos com erro, em ordem alfabética e com os nomes do contrato, como a tabela os lista.
    fn campos_com_erro(erros: &ErrosRotina) -> Vec<&'static str> {
        [
            ("ambienteId", &erros.ambiente),
            ("botId", &erros.bot),
            ("descricao", &erros.descricao),
            ("diaDaSemana", &erros.dia_da_semana),
            ("frequencia", &erros.frequencia),
            ("fuso", &erros.fuso),
            ("hora", &erros.hora),
            ("minuto", &erros.minuto),
            ("prioridade", &erros.prioridade),
            ("templateId", &erros.template),
            ("titulo", &erros.titulo),
        ]
        .into_iter()
        .filter_map(|(nome, erro)| erro.as_ref().map(|_| nome))
        .collect()
    }

    /// Quem diverge da tabela, diverge do esquema do contrato e do servidor.
    #[test]
    fn segue_a_mesma_tabela_do_esquema_do_contrato() {
        let (padroes, casos) = tabela();
        // O formulário como abre, fora o que a tela escolhe: o ambiente, o bot e o título.
        let como_abre = CamposRotina::default();
        assert_eq!(
            (padroes.template_id.clone(), padroes.prioridade, padroes.frequencia.clone(), padroes.hora, padroes.minuto),
            (como_abre.template_id, como_abre.prioridade, como_abre.frequencia, como_abre.hora, como_abre.minuto)
        );
        assert_eq!((padroes.dia_da_semana, padroes.fuso.as_str(), padroes.descricao.as_str()), (como_abre.dia_da_semana, FUSO_PADRAO, ""));
        assert!(casos.len() >= 50, "a tabela encolheu: {} casos", casos.len());
        for caso in casos {
            let obtido = validar_rotina(&padroes.com(&caso.campos));
            match (&caso.entrada, &caso.erros) {
                (Some(esperada), None) => {
                    let esperada = padroes.com(esperada);
                    let inteiro = |valor: i64| u64::try_from(valor).unwrap_or_else(|_| panic!("número negativo esperado: {:?}", caso.caso));
                    let esperada = RotinaEntrada {
                        ambiente_id: esperada.ambiente_id,
                        bot_id: esperada.bot_id,
                        template_id: esperada.template_id,
                        titulo: esperada.titulo,
                        descricao: Some(esperada.descricao),
                        prioridade: Some(inteiro(esperada.prioridade)),
                        frequencia: frequencia_do_valor(&esperada.frequencia).expect("frequência esperada"),
                        hora: Some(inteiro(esperada.hora)),
                        minuto: Some(inteiro(esperada.minuto)),
                        dia_da_semana: esperada.dia_da_semana.map(inteiro),
                        fuso: esperada.fuso,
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

    // --- O horário digitado ----------------------------------------------------------------

    #[test]
    fn le_o_horario_como_hh_mm_e_deixa_o_fora_do_relogio_para_a_validacao() {
        assert_eq!(horario_do_texto("09:00"), Some((9, 0)));
        assert_eq!(horario_do_texto(" 9:05 "), Some((9, 5)));
        assert_eq!(horario_do_texto("23:59"), Some((23, 59)));
        assert_eq!(horario_do_texto("24:00"), Some((24, 0)));
        for errado in ["", "9", "9:5", "09:000", "123:00", "a9:00", "09h00", "-1:00", "09:-1", ":30", "09:"] {
            assert_eq!(horario_do_texto(errado), None, "{errado:?}");
        }
        assert_eq!(texto_do_horario(9, 5), "09:05");
        // O que a tela lê e devolve é o mesmo texto.
        assert_eq!(horario_do_texto(&texto_do_horario(7, 30)), Some((7, 30)));
    }

    #[test]
    fn o_horario_que_nao_se_le_recusa_com_a_frase_do_campo() {
        let campos = CamposRotina {
            titulo: "Conferir".into(),
            ambiente_id: AMBIENTE.into(),
            bot_id: BOT.into(),
            hora: -1,
            ..CamposRotina::default()
        };
        let erros = validar_rotina(&campos).expect_err("hora -1");
        assert_eq!(erros.horario(), Some(mensagem_do_horario()));
        let minuto = validar_rotina(&CamposRotina { hora: 9, minuto: 60, ..campos }).expect_err("minuto 60");
        assert_eq!(minuto.horario(), Some(mensagem_do_horario()));
    }

    // --- A edição ---------------------------------------------------------------------------

    #[test]
    fn a_edicao_manda_so_o_que_mudou_e_tira_o_template_e_o_dia_com_nulo() {
        let original = Rotina { frequencia: "toda_semana".into(), dia_da_semana: Some(1), ..rotina() };
        let sem_mudar = validar_rotina(&campos_da_rotina(&original)).expect("válida");
        assert_eq!(edicao_da_rotina(&original, &sem_mudar), None);

        let mut campos = campos_da_rotina(&original);
        campos.frequencia = valor_da_frequencia(FrequenciaDeRotina::TodoDia);
        campos.dia_da_semana = None;
        campos.template_id = None;
        campos.minuto = 30;
        let edicao = edicao_da_rotina(&original, &validar_rotina(&campos).expect("válida")).expect("mudou");
        assert_eq!(
            edicao,
            RotinaEdicao {
                frequencia: Some(FrequenciaDeRotina::TodoDia),
                dia_da_semana: Some(None),
                template_id: Some(None),
                minuto: Some(30),
                ..edicao_vazia()
            }
        );
        // No fio, o nulo vai escrito, e o que não mudou não vai.
        let json = serde_json::to_value(&edicao).expect("json");
        assert_eq!(json, serde_json::json!({ "frequencia": "todo_dia", "diaDaSemana": null, "templateId": null, "minuto": 30 }));
        assert_eq!(serde_json::to_value(edicao_de_ligar(true)).expect("json"), serde_json::json!({ "ligada": true }));
    }

    #[test]
    fn a_rotina_de_frequencia_desconhecida_abre_e_so_salva_com_uma_da_lista() {
        let original = Rotina { frequencia: "cada_quinze_dias".into(), ..rotina() };
        let campos = campos_da_rotina(&original);
        assert!(validar_rotina(&campos).expect_err("desconhecida").frequencia.is_some());
        assert_eq!(rotulo_da_frequencia("cada_quinze_dias"), "cada_quinze_dias");
        assert_eq!(rotulo_da_frequencia("dias_uteis"), "Dias úteis");
        let trocada = CamposRotina { frequencia: valor_da_frequencia(FrequenciaDeRotina::DiasUteis), ..campos };
        let edicao = edicao_da_rotina(&original, &validar_rotina(&trocada).expect("válida")).expect("mudou");
        assert_eq!(edicao.frequencia, Some(FrequenciaDeRotina::DiasUteis));
    }

    // --- O que a tela diz -------------------------------------------------------------------

    #[test]
    fn a_frase_do_horario_de_cada_frequencia() {
        let com =
            |frequencia: &str, hora, minuto, dia| Rotina { frequencia: frequencia.into(), hora, minuto, dia_da_semana: dia, ..rotina() };
        assert_eq!(frase_do_horario(&com("todo_dia", 9, 0, None)), "Todo dia às 09:00");
        assert_eq!(frase_do_horario(&com("dias_uteis", 8, 30, None)), "Dias úteis às 08:30");
        assert_eq!(frase_do_horario(&com("toda_semana", 23, 45, Some(0))), "Toda semana, domingo às 23:45");
        assert_eq!(frase_do_horario(&com("de_hora_em_hora", 5, 15, None)), "De hora em hora, aos 15 minutos");
        assert_eq!(frase_do_horario(&com("de_hora_em_hora", 5, 0, None)), "De hora em hora, na hora cheia");
        assert_eq!(frase_do_horario(&com("de_hora_em_hora", 5, 1, None)), "De hora em hora, a 1 minuto");
        assert_eq!(frase_do_horario(&com("cron", 7, 5, None)), "cron às 07:05");
    }

    #[test]
    fn o_estado_e_o_tempo_que_falta_e_que_passou() {
        let agora = 1_000_000_000_000;
        let minuto = 60_000;
        assert_eq!(estado_da_rotina(&rotina(), agora), "desligada");
        let ligada = Rotina { ligada: true, proximo_disparo: Some(agora + 200 * minuto), ..rotina() };
        assert_eq!(estado_da_rotina(&ligada, agora), "ligada · próxima em 3 h 20 min");
        assert_eq!(daqui_a(agora + 59_999, agora), "em menos de 1 min");
        assert_eq!(daqui_a(agora + 5 * minuto, agora), "em 5 min");
        assert_eq!(daqui_a(agora + 120 * minuto, agora), "em 2 h");
        assert_eq!(daqui_a(agora + (24 * 60 + 30) * minuto, agora), "em 1 dia");
        assert_eq!(daqui_a(agora + (6 * 24 * 60 + 3 * 60) * minuto, agora), "em 6 dias e 3 h");
        assert_eq!(daqui_a(agora, agora), "agora");
        assert_eq!(daqui_a(agora - minuto, agora), "agora");
        assert_eq!(ha_quanto(agora - 30_000, agora), "agora");
        assert_eq!(ha_quanto(agora - 125 * minuto, agora), "há 2 h 5 min");
        assert_eq!(ha_quanto(agora + minuto, agora), "agora");
    }

    #[test]
    fn a_linha_da_execucao_diz_quando_de_onde_e_o_que_deu() {
        let agora = 1_000_000_000_000;
        let execucao = |origem: &str, resultado: &str, causa: Option<&str>| ExecucaoDeRotina {
            id: "exec000000000001".into(),
            rotina_id: "rotina0000000001".into(),
            momento: agora - 3 * 3_600_000,
            origem: origem.into(),
            resultado: resultado.into(),
            causa: causa.map(str::to_owned),
            tarefa_id: None,
            criada_em: agora,
        };
        assert_eq!(linha_da_execucao(&execucao("horario", "criada", None), agora), "há 3 h · no horário · a tarefa foi criada");
        assert_eq!(
            linha_da_execucao(&execucao("agora", "pulada", Some("anterior_viva")), agora),
            "há 3 h · rodar agora · pulou: a tarefa anterior ainda não tinha terminado"
        );
        assert_eq!(
            linha_da_execucao(&execucao("horario", "pulada", Some("limite_de_tarefas")), agora),
            "há 3 h · no horário · pulou: o ambiente estava no limite de tarefas"
        );
        assert_eq!(
            linha_da_execucao(&execucao("horario", "perdida", None), agora),
            "há 3 h · no horário · perdida: o horário passou com o servidor fora do ar"
        );
        // O que o app não conhece sai como veio.
        assert_eq!(linha_da_execucao(&execucao("gatilho", "adiada", Some("fila_cheia")), agora), "há 3 h · gatilho · adiada");
        assert_eq!(
            linha_da_execucao(&execucao("horario", "pulada", Some("outra_causa")), agora),
            "há 3 h · no horário · pulou: outra_causa"
        );
    }

    #[test]
    fn o_fuso_no_formato_do_contrato() {
        for certo in ["UTC", "America/Sao_Paulo", "Etc/GMT+3", "America/Argentina/Buenos_Aires", "America/Port-au-Prince"] {
            assert!(fuso_no_formato(certo), "{certo}");
        }
        for errado in ["", "/America", "America/", "America//Sao_Paulo", "America/Sao Paulo", "../etc", "1America", "América/São_Paulo"] {
            assert!(!fuso_no_formato(errado), "{errado}");
        }
        assert!(fuso_no_formato(&format!("{}/{}", "A".repeat(32), "B".repeat(31))));
        assert!(!fuso_no_formato(&format!("{}/{}", "A".repeat(32), "B".repeat(32))));
    }

    #[test]
    fn a_prioridade_na_tela() {
        assert_eq!(rotulo_da_prioridade_da_rotina(1), "Normal");
        assert_eq!(rotulo_da_prioridade_da_rotina(3), "Urgente");
        assert_eq!(rotulo_da_prioridade_da_rotina(9), "9");
    }
}
