//! O quadro de tarefas na memória do app: os ambientes, as tarefas de cada um, os templates e a
//! esteira. Regra de tela sem tela: a interface só desenha o que está aqui.
//!
//! Três fontes mudam o quadro, cada uma chegando quando chega: o fluxo de eventos, a resposta de
//! um pedido do próprio app e a foto, que é a busca de tudo de uma vez. As regras de quem vence:
//!
//! - **R1.** `tarefa_salva` do fluxo sempre vale, menos quando traz `tentativas` menor que a da
//!   cópia guardada: essa é mais velha e é pulada. A resposta de mover para Pronta é lida depois
//!   de a fila andar e pode chegar, já rodando, antes dos eventos do próprio pedido; `tentativas`
//!   só sobe no servidor. A tarefa arquivada sai do quadro.
//! - **R2.** A resposta de um pedido do app sobre uma tarefa só entra se a revisão daquela tarefa
//!   ainda é a guardada antes do pedido (0 na criação). Se um evento mexeu nela no meio, ele é
//!   igual à resposta ou mais novo, e a resposta é descartada.
//! - **R3.** A foto só toma o lugar de tudo se a revisão geral não mudou desde o pedido. Se mudou,
//!   só acrescenta o que o app não conhecia e não foi tirado, não mexe na esteira, e a busca é
//!   refeita.
//! - **R4.** Um pedido por tarefa de cada vez: dois seguidos teriam respostas fora de ordem com a
//!   mesma revisão guardada.
//! - **R5.** `esteira_mudou` sempre vale; a resposta de ler ou de retomar a esteira só vale se a
//!   revisão da esteira não mudou desde o pedido.
//! - **R6.** Ambiente e template seguem R2 e R3 (`lista_viva.rs`).
//!
//! Com `tentativas` igual, vale a ordem do fluxo. A resposta descartada nunca é reaplicada.

use std::cmp::Reverse;
use std::collections::HashSet;

use crate::api::{Api, Credencial, ErroApi};
use crate::aprovacoes::Aprovacoes;
use crate::contrato::{Ambiente, ColunaDaTarefa, Esteira, Evento, MovimentoDaTarefaPara, PassagemDaTarefa, Tarefa, Template, limites};
use crate::formulario_tarefa::{PRIORIDADE_PADRAO, PRIORIDADES};
use crate::lista_viva::ListaViva;

/// Código que o servidor manda para o que não existe: um id, ou uma rota que ele ainda não tem.
const NAO_ENCONTRADO: &str = "nao_encontrado";

/// A frase da seção "Ambientes" num servidor anterior à esteira.
pub const SERVIDOR_ANTERIOR: &str = "Este servidor ainda não tem ambientes nem tarefas. Atualize o servidor para usar o quadro.";

/// Se o servidor tem o quadro. Só a foto responde.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Suporte {
    /// Nenhuma foto chegou ainda.
    #[default]
    Desconhecido,
    Sim,
    /// O servidor não tem as rotas de ambiente: o quadro não existe nele.
    ServidorAnterior,
}

/// Tudo o que o quadro mostra, buscado de uma vez.
#[derive(Debug, Clone, PartialEq)]
pub enum Foto {
    ServidorAnterior,
    Pronta {
        ambientes: Vec<Ambiente>,
        /// As tarefas de todos os ambientes, sem as arquivadas.
        tarefas: Vec<Tarefa>,
        templates: Vec<Template>,
        esteira: Esteira,
    },
}

fn nao_encontrado(erro: &ErroApi) -> bool {
    matches!(erro, ErroApi::Servidor { status: 404, codigo } if codigo == NAO_ENCONTRADO)
}

/// Busca a foto: os ambientes, as tarefas de cada um, os templates e a esteira. Bloqueia a thread
/// de quem chama, um pedido depois do outro; quem chama guarda `Quadro::revisao` antes.
///
/// Só o 404 `nao_encontrado` do servidor na lista de ambientes quer dizer servidor anterior: um
/// 404 sem esse corpo veio de algo no caminho e é falha comum. Qualquer outro erro, em qualquer
/// dos pedidos, falha a foto inteira.
pub fn buscar_foto(api: &Api, credencial: &Credencial) -> Result<Foto, ErroApi> {
    let ambientes = match api.listar_ambientes(credencial) {
        Ok(lista) => lista.ambientes,
        Err(erro) if nao_encontrado(&erro) => return Ok(Foto::ServidorAnterior),
        Err(erro) => return Err(erro),
    };
    let mut presentes = Vec::with_capacity(ambientes.len());
    let mut tarefas = Vec::new();
    for ambiente in ambientes {
        match api.listar_tarefas(credencial, &ambiente.id, false) {
            Ok(lista) => {
                tarefas.extend(lista.tarefas);
                presentes.push(ambiente);
            }
            // Apagado entre a lista de ambientes e este pedido: fica fora da foto. O evento
            // `ambiente_apagado` sobe a revisão, e a foto já chega como velha.
            Err(erro) if nao_encontrado(&erro) => {}
            Err(erro) => return Err(erro),
        }
    }
    let templates = api.listar_templates(credencial)?.templates;
    let esteira = api.esteira(credencial)?;
    Ok(Foto::Pronta { ambientes: presentes, tarefas, templates, esteira })
}

/// O que a interface precisa saber depois de um evento do fluxo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EfeitoNoQuadro {
    /// O evento não é do quadro, ou era mais velho que o que o app tem.
    Nada,
    Mudou,
    /// A tarefa, que o app já tinha, trocou de coluna: quem a tem aberta busca o histórico de novo.
    TarefaMudouDeColuna(String),
    /// O ambiente foi apagado: quem o tem aberto sai dele.
    AmbienteApagado(String),
}

/// O que a pessoa pode fazer com uma tarefa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Acao {
    PorNaFila,
    TirarDaFila,
    Parar,
    MandarDeNovo,
    VoltarAoBacklog,
    Editar,
    Arquivar,
}

impl Acao {
    /// O texto do botão.
    pub fn rotulo(self) -> &'static str {
        match self {
            Self::PorNaFila => "Pôr na fila",
            Self::TirarDaFila => "Tirar da fila",
            Self::Parar => "Parar",
            Self::MandarDeNovo => "Mandar de novo",
            Self::VoltarAoBacklog => "Voltar ao Backlog",
            Self::Editar => "Editar",
            Self::Arquivar => "Arquivar",
        }
    }

    /// Para onde a ação move a tarefa; `None` para a que não é um movimento.
    pub fn movimento(self) -> Option<MovimentoDaTarefaPara> {
        match self {
            Self::PorNaFila | Self::MandarDeNovo => Some(MovimentoDaTarefaPara::Pronta),
            Self::TirarDaFila | Self::VoltarAoBacklog => Some(MovimentoDaTarefaPara::Backlog),
            Self::Parar | Self::Editar | Self::Arquivar => None,
        }
    }
}

/// O que a linha de um ambiente diz dele na lateral.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ResumoDoAmbiente {
    /// Alguma tarefa do ambiente tem pedido de aprovação pendente.
    pub espera_aprovacao: bool,
    pub rodando: usize,
    pub na_fila: usize,
}

impl ResumoDoAmbiente {
    /// O estado curto da linha, o primeiro que valer; `None` para o ambiente parado.
    pub fn rotulo(&self) -> Option<String> {
        if self.espera_aprovacao {
            Some("aguardando aprovação".to_owned())
        } else if self.rodando > 0 {
            Some(format!("{} rodando", self.rodando))
        } else if self.na_fila > 0 {
            Some(format!("{} na fila", self.na_fila))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Quadro {
    ambientes: ListaViva<Ambiente>,
    /// De todos os ambientes, sem as arquivadas.
    tarefas: ListaViva<Tarefa>,
    templates: ListaViva<Template>,
    /// `None` até a foto ou um evento dizer.
    andando: Option<bool>,
    /// Sobe a cada `esteira_mudou` e a cada resposta da esteira aceita.
    revisao_da_esteira: u64,
    /// As tarefas com um pedido do app a caminho.
    em_curso: HashSet<String>,
    /// As tarefas que o app mandou parar e ainda estão em Rodando.
    parando: HashSet<String>,
    suporte: Suporte,
}

impl Quadro {
    // --- Leitura ----------------------------------------------------------------------------

    pub fn suporte(&self) -> Suporte {
        self.suporte
    }

    /// Do mais antigo para o mais novo, como o servidor os lista.
    pub fn ambientes(&self) -> &[Ambiente] {
        self.ambientes.itens()
    }

    pub fn ambiente(&self, ambiente_id: &str) -> Option<&Ambiente> {
        self.ambientes.obter(ambiente_id)
    }

    /// Uma tarefa do quadro, de qualquer ambiente. A arquivada não está aqui.
    pub fn tarefa(&self, tarefa_id: &str) -> Option<&Tarefa> {
        self.tarefas.obter(tarefa_id)
    }

    pub fn templates(&self) -> &[Template] {
        self.templates.itens()
    }

    pub fn template(&self, template_id: &str) -> Option<&Template> {
        self.templates.obter(template_id)
    }

    /// Se a esteira anda; parada, nenhuma tarefa em Pronta começa. `None`: ainda não se sabe.
    pub fn andando(&self) -> Option<bool> {
        self.andando
    }

    // --- A foto (R3) ------------------------------------------------------------------------

    /// A revisão geral, que quem busca a foto guarda antes do pedido: a soma das três listas e da
    /// esteira. Cada parcela só sobe, então a soma só fica igual se nenhuma mudou.
    pub fn revisao(&self) -> u64 {
        self.ambientes.revisao() + self.tarefas.revisao() + self.templates.revisao() + self.revisao_da_esteira
    }

    /// Aplica a foto. `revisao_no_pedido` é a `revisao` de antes do pedido. Devolve `true` se a
    /// foto estava em dia e tomou o lugar de tudo; com `false`, ela só acrescentou o que o app não
    /// conhecia, e quem chamou busca de novo.
    pub fn aplicar_foto(&mut self, foto: Foto, revisao_no_pedido: u64) -> bool {
        let Foto::Pronta { ambientes, tarefas, templates, esteira } = foto else {
            self.suporte = Suporte::ServidorAnterior;
            return true;
        };
        self.suporte = Suporte::Sim;
        let em_dia = self.revisao() == revisao_no_pedido;
        self.ambientes.por_lista(ambientes, em_dia);
        self.tarefas.por_lista(tarefas.into_iter().filter(|tarefa| tarefa.arquivada_em.is_none()).collect(), em_dia);
        self.templates.por_lista(templates, em_dia);
        if em_dia {
            self.andando = Some(esteira.andando);
            let tarefas = &self.tarefas;
            self.parando.retain(|tarefa_id| tarefas.obter(tarefa_id).is_some_and(|tarefa| tarefa.coluna == ColunaDaTarefa::Rodando));
        }
        em_dia
    }

    // --- O fluxo (R1, R5 e R6) --------------------------------------------------------------

    /// Aplica um evento do fluxo. Os que não são do quadro não mexem em nada.
    pub fn aplicar_evento(&mut self, evento: &Evento) -> EfeitoNoQuadro {
        match evento {
            Evento::TarefaSalva { tarefa } => self.tarefa_do_fluxo(tarefa),
            Evento::AmbienteSalvo { ambiente } => {
                self.ambientes.guardar(ambiente.clone());
                EfeitoNoQuadro::Mudou
            }
            Evento::AmbienteApagado { ambiente_id } => {
                self.ambientes.tirar(ambiente_id);
                EfeitoNoQuadro::AmbienteApagado(ambiente_id.clone())
            }
            Evento::TemplateSalvo { template } => {
                self.templates.guardar(template.clone());
                EfeitoNoQuadro::Mudou
            }
            Evento::TemplateApagado { template_id } => {
                self.templates.tirar(template_id);
                EfeitoNoQuadro::Mudou
            }
            Evento::EsteiraMudou { andando } => {
                self.andando = Some(*andando);
                self.revisao_da_esteira += 1;
                EfeitoNoQuadro::Mudou
            }
            _ => EfeitoNoQuadro::Nada,
        }
    }

    fn tarefa_do_fluxo(&mut self, tarefa: &Tarefa) -> EfeitoNoQuadro {
        if tarefa.arquivada_em.is_some() {
            self.tirar_tarefa(&tarefa.id);
            return EfeitoNoQuadro::Mudou;
        }
        let guardada = self.tarefas.obter(&tarefa.id).map(|guardada| (guardada.coluna, guardada.tentativas));
        // R1: a cópia com menos tentativas é de antes da que o app tem.
        if guardada.is_some_and(|(_, tentativas)| tarefa.tentativas < tentativas) {
            return EfeitoNoQuadro::Nada;
        }
        self.tarefas.guardar(tarefa.clone());
        self.ao_guardar(&tarefa.id, tarefa.coluna);
        match guardada {
            Some((coluna, _)) if coluna != tarefa.coluna => EfeitoNoQuadro::TarefaMudouDeColuna(tarefa.id.clone()),
            _ => EfeitoNoQuadro::Mudou,
        }
    }

    /// A tarefa que saiu de Rodando não está mais parando.
    fn ao_guardar(&mut self, tarefa_id: &str, coluna: ColunaDaTarefa) {
        if coluna != ColunaDaTarefa::Rodando {
            self.parando.remove(tarefa_id);
        }
    }

    fn tirar_tarefa(&mut self, tarefa_id: &str) {
        self.tarefas.tirar(tarefa_id);
        self.parando.remove(tarefa_id);
    }

    // --- As respostas dos pedidos do app (R2, R5 e R6) --------------------------------------

    /// A revisão que o app guarda antes de um pedido sobre a tarefa; 0 antes de criar uma.
    pub fn revisao_da_tarefa(&self, tarefa_id: &str) -> u64 {
        self.tarefas.revisao_de(tarefa_id)
    }

    /// A tarefa que o servidor devolveu a criar, editar, mover ou arquivar. Com `false`, a
    /// resposta foi descartada: o fluxo já tinha mexido na tarefa. A arquivada sai do quadro.
    pub fn aplicar_resposta_da_tarefa(&mut self, tarefa: Tarefa, revisao_no_pedido: u64) -> bool {
        if tarefa.arquivada_em.is_some() {
            if self.tarefas.revisao_de(&tarefa.id) != revisao_no_pedido {
                return false;
            }
            self.tirar_tarefa(&tarefa.id);
            return true;
        }
        let (tarefa_id, coluna) = (tarefa.id.clone(), tarefa.coluna);
        let aceita = self.tarefas.guardar_da_resposta(tarefa, revisao_no_pedido);
        if aceita {
            self.ao_guardar(&tarefa_id, coluna);
        }
        aceita
    }

    pub fn revisao_do_ambiente(&self, ambiente_id: &str) -> u64 {
        self.ambientes.revisao_de(ambiente_id)
    }

    /// O ambiente que o servidor devolveu a criar ou renomear.
    pub fn aplicar_resposta_do_ambiente(&mut self, ambiente: Ambiente, revisao_no_pedido: u64) -> bool {
        self.ambientes.guardar_da_resposta(ambiente, revisao_no_pedido)
    }

    /// O servidor aceitou apagar o ambiente. O evento `ambiente_apagado` diz o mesmo; quem chegar
    /// primeiro tira, e o outro não acha o que tirar.
    pub fn tirar_ambiente(&mut self, ambiente_id: &str) {
        self.ambientes.tirar(ambiente_id);
    }

    pub fn revisao_do_template(&self, template_id: &str) -> u64 {
        self.templates.revisao_de(template_id)
    }

    /// O template que o servidor devolveu a criar ou editar.
    pub fn aplicar_resposta_do_template(&mut self, template: Template, revisao_no_pedido: u64) -> bool {
        self.templates.guardar_da_resposta(template, revisao_no_pedido)
    }

    /// O servidor aceitou apagar o template.
    pub fn tirar_template(&mut self, template_id: &str) {
        self.templates.tirar(template_id);
    }

    /// A revisão que o app guarda antes de ler ou de retomar a esteira.
    pub fn revisao_da_esteira(&self) -> u64 {
        self.revisao_da_esteira
    }

    /// A resposta de `GET /v1/esteira` ou de retomar. Com `false`, um `esteira_mudou` chegou no
    /// meio, e é ele que vale.
    pub fn aplicar_resposta_da_esteira(&mut self, esteira: &Esteira, revisao_no_pedido: u64) -> bool {
        if self.revisao_da_esteira != revisao_no_pedido {
            return false;
        }
        self.andando = Some(esteira.andando);
        self.revisao_da_esteira += 1;
        true
    }

    // --- Um pedido por tarefa (R4) ----------------------------------------------------------

    /// Marca o pedido que vai sair sobre a tarefa. Com `false`, já há um a caminho, e este não sai.
    pub fn comecar(&mut self, tarefa_id: &str) -> bool {
        self.em_curso.insert(tarefa_id.to_owned())
    }

    /// O pedido voltou, com resposta ou com erro.
    pub fn terminar(&mut self, tarefa_id: &str) {
        self.em_curso.remove(tarefa_id);
    }

    /// Há um pedido do app a caminho sobre a tarefa: os botões dela esperam.
    pub fn em_curso(&self, tarefa_id: &str) -> bool {
        self.em_curso.contains(tarefa_id)
    }

    /// O servidor aceitou parar a tarefa. Vale enquanto ela está em Rodando: se o fluxo já a
    /// tirou de lá antes de o aceite chegar, não há mais o que esperar.
    pub fn marcar_parando(&mut self, tarefa_id: &str) {
        if self.tarefas.obter(tarefa_id).is_some_and(|tarefa| tarefa.coluna == ColunaDaTarefa::Rodando) {
            self.parando.insert(tarefa_id.to_owned());
        }
    }

    /// A tarefa foi mandada parar e ainda não saiu de Rodando: o botão diz "Parando…".
    pub fn parando(&self, tarefa_id: &str) -> bool {
        self.parando.contains(tarefa_id)
    }

    // --- O que a tela mostra ----------------------------------------------------------------

    /// As colunas do ambiente, na ordem da tela. A Revisão só aparece com tarefa nela: nada no
    /// servidor de hoje põe tarefa ali, e quando puser ela não fica invisível.
    pub fn colunas_na_tela(&self, ambiente_id: &str) -> Vec<ColunaDaTarefa> {
        let tem_revisao =
            self.tarefas.itens().iter().any(|tarefa| tarefa.ambiente_id == ambiente_id && tarefa.coluna == ColunaDaTarefa::Revisao);
        let mut colunas = vec![ColunaDaTarefa::Backlog, ColunaDaTarefa::Pronta, ColunaDaTarefa::Rodando];
        if tem_revisao {
            colunas.push(ColunaDaTarefa::Revisao);
        }
        colunas.extend([ColunaDaTarefa::Falhou, ColunaDaTarefa::Concluida]);
        colunas
    }

    /// As tarefas de uma coluna do ambiente, na ordem da tela:
    ///
    /// - Backlog: prioridade maior, depois a criada antes;
    /// - Pronta: a ordem da fila do servidor (prioridade maior, depois a que entrou antes), para o
    ///   topo da coluna ser a próxima a rodar;
    /// - Rodando: a que mudou há mais tempo;
    /// - Falhou, Concluída e Revisão: a que mudou por último.
    ///
    /// O id desempata.
    pub fn da_coluna(&self, ambiente_id: &str, coluna: ColunaDaTarefa) -> Vec<&Tarefa> {
        let mut da_coluna: Vec<&Tarefa> =
            self.tarefas.itens().iter().filter(|tarefa| tarefa.ambiente_id == ambiente_id && tarefa.coluna == coluna).collect();
        match coluna {
            ColunaDaTarefa::Backlog => da_coluna.sort_by_key(|tarefa| (Reverse(tarefa.prioridade), tarefa.criada_em, &tarefa.id)),
            ColunaDaTarefa::Pronta => da_coluna.sort_by_key(|tarefa| (Reverse(tarefa.prioridade), tarefa.pronta_em, &tarefa.id)),
            ColunaDaTarefa::Rodando => da_coluna.sort_by_key(|tarefa| (tarefa.atualizada_em, &tarefa.id)),
            ColunaDaTarefa::Revisao | ColunaDaTarefa::Falhou | ColunaDaTarefa::Concluida => {
                da_coluna.sort_by_key(|tarefa| (Reverse(tarefa.atualizada_em), &tarefa.id));
            }
        }
        da_coluna
    }

    /// O que a pessoa pode fazer com a tarefa, pela coluna dela. A primeira ação é a do botão do
    /// cartão; todas aparecem na tarefa aberta. A tarefa em Revisão e a arquivada não têm nenhuma.
    pub fn acoes(&self, tarefa: &Tarefa) -> Vec<Acao> {
        if tarefa.arquivada_em.is_some() {
            return Vec::new();
        }
        match tarefa.coluna {
            ColunaDaTarefa::Backlog => vec![Acao::PorNaFila, Acao::Editar, Acao::Arquivar],
            ColunaDaTarefa::Pronta => vec![Acao::TirarDaFila, Acao::Editar],
            ColunaDaTarefa::Rodando => vec![Acao::Parar],
            ColunaDaTarefa::Revisao => Vec::new(),
            ColunaDaTarefa::Falhou => vec![Acao::MandarDeNovo, Acao::VoltarAoBacklog, Acao::Editar, Acao::Arquivar],
            ColunaDaTarefa::Concluida => vec![Acao::Arquivar],
        }
    }

    /// O que a linha do ambiente diz na lateral.
    pub fn resumo_do_ambiente(&self, ambiente_id: &str, aprovacoes: &Aprovacoes) -> ResumoDoAmbiente {
        let mut resumo = ResumoDoAmbiente::default();
        for tarefa in self.tarefas.itens().iter().filter(|tarefa| tarefa.ambiente_id == ambiente_id) {
            resumo.espera_aprovacao |= aprovacoes.tarefa_tem_pendente(&tarefa.id);
            match tarefa.coluna {
                ColunaDaTarefa::Rodando => resumo.rodando += 1,
                ColunaDaTarefa::Pronta => resumo.na_fila += 1,
                _ => {}
            }
        }
        resumo
    }

    /// O que o cartão da tarefa diz. `nome_do_bot` é o do bot dela na lista de bots do app; sem
    /// ele, o cartão diz que o bot é desconhecido. O template que o app não conhece não é escrito.
    pub fn cartao(&self, tarefa: &Tarefa, nome_do_bot: Option<&str>, aprovacoes: &Aprovacoes) -> Cartao {
        let mut de_quem = nome_do_bot.unwrap_or(BOT_DESCONHECIDO).to_owned();
        if let Some(template) = tarefa.template_id.as_deref().and_then(|template_id| self.templates.obter(template_id)) {
            de_quem.push_str(" · ");
            de_quem.push_str(&template.nome);
        }
        let normal = PRIORIDADE_PADRAO as u64;
        let selo = match tarefa.coluna {
            // Parada à espera da pessoa vem antes de "rodando": é o que ela precisa saber.
            ColunaDaTarefa::Rodando if aprovacoes.tarefa_tem_pendente(&tarefa.id) => Some(Selo::EsperaAprovacao),
            ColunaDaTarefa::Rodando => Some(Selo::Rodando),
            ColunaDaTarefa::Falhou => tarefa.desfecho.clone().map(Selo::Desfecho),
            ColunaDaTarefa::Backlog | ColunaDaTarefa::Pronta | ColunaDaTarefa::Revisao | ColunaDaTarefa::Concluida => None,
        };
        Cartao {
            titulo: tarefa.titulo.clone(),
            de_quem,
            prioridade: (tarefa.prioridade != normal).then(|| rotulo_da_prioridade(tarefa.prioridade)),
            prioridade_alta: tarefa.prioridade > normal,
            tentativa: (tarefa.tentativas > 1).then(|| format!("tentativa {}", tarefa.tentativas)),
            selo,
        }
    }
}

/// O que o cartão diz no lugar do nome de um bot que não está na lista de bots do app.
const BOT_DESCONHECIDO: &str = "bot desconhecido";

/// O estado que o cartão de uma tarefa mostra na última linha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selo {
    /// A tarefa roda e parou num pedido de aprovação: é a pessoa que ela espera.
    EsperaAprovacao,
    Rodando,
    /// Como a última tentativa acabou, no valor do contrato. Só a tarefa em Falhou o mostra.
    Desfecho(String),
}

impl Selo {
    pub fn rotulo(&self) -> &str {
        match self {
            Self::EsperaAprovacao => "espera aprovação",
            Self::Rodando => "rodando…",
            Self::Desfecho(desfecho) => rotulo_do_desfecho_da_tarefa(desfecho),
        }
    }
}

/// O que o cartão de uma tarefa diz, de cima para baixo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cartao {
    pub titulo: String,
    /// O bot e, quando a tarefa tem um, o template: "Scout · Revisor".
    pub de_quem: String,
    /// Só a que não é a Normal, que é a de quase toda tarefa.
    pub prioridade: Option<&'static str>,
    /// A prioridade está acima da Normal: a tela a destaca.
    pub prioridade_alta: bool,
    /// "tentativa 2", da segunda em diante.
    pub tentativa: Option<String>,
    pub selo: Option<Selo>,
}

/// O valor da coluna no contrato, como ele vai pela rede: `backlog`, `pronta` e os demais. É o
/// nome de teste das colunas e dos cartões na tela.
pub fn valor_da_coluna(coluna: ColunaDaTarefa) -> String {
    serde_json::to_value(coluna).ok().and_then(|valor| valor.as_str().map(str::to_owned)).unwrap_or_default()
}

/// O nome da coluna no cabeçalho dela.
pub fn rotulo_da_coluna(coluna: ColunaDaTarefa) -> &'static str {
    match coluna {
        ColunaDaTarefa::Backlog => "Backlog",
        ColunaDaTarefa::Pronta => "Pronta",
        ColunaDaTarefa::Rodando => "Rodando",
        ColunaDaTarefa::Revisao => "Revisão",
        ColunaDaTarefa::Falhou => "Falhou",
        ColunaDaTarefa::Concluida => "Concluída",
    }
}

/// O nome da prioridade, o mesmo da lista do formulário. Uma prioridade acima da maior do
/// contrato, que só um servidor mais novo mandaria, leva o nome da maior.
pub fn rotulo_da_prioridade(prioridade: u64) -> &'static str {
    let da_lista = PRIORIDADES.iter().find(|(valor, _)| u64::try_from(*valor).is_ok_and(|valor| valor == prioridade));
    da_lista.unwrap_or(&PRIORIDADES[PRIORIDADES.len() - 1]).1
}

/// Como a tentativa da tarefa acabou. O desfecho é texto livre no contrato: um que o app não
/// conhece sai como veio.
pub fn rotulo_do_desfecho_da_tarefa(desfecho: &str) -> &str {
    match desfecho {
        "completa" => "completa",
        "falhou" => "falhou",
        "parada" => "parada",
        "aprovacao_expirada" => "aprovação vencida",
        "interrompida" => "interrompida",
        outro => outro,
    }
}

/// Por que a tarefa trocou de coluna, para a linha do histórico. Também é texto livre no
/// contrato: a causa que o app não conhece sai como veio.
pub fn rotulo_da_causa(causa: &str) -> &str {
    match causa {
        "criada" => "criada",
        "pessoa" => "movida pela pessoa",
        "fila" => "chamada pela fila",
        "turno_completo" => "o bot terminou",
        "turno_falhou" => "o turno falhou",
        "turno_parado" => "parada pela pessoa",
        "aprovacao_expirada" => "o pedido de aprovação venceu",
        "servidor_encerrando" => "o servidor foi encerrado",
        "partida" => "o servidor reiniciou no meio",
        outra => outra,
    }
}

/// Uma linha do histórico da tarefa aberta: para que coluna ela foi e por quê.
pub fn linha_da_passagem(passagem: &PassagemDaTarefa) -> String {
    format!("{} · {}", rotulo_da_coluna(passagem.para), rotulo_da_causa(&passagem.causa))
}

/// O que a tarefa aberta diz dela numa linha, depois do bot e do template: a prioridade, quantas
/// vezes já rodou e, parada em Falhou ou em Concluída, como a última tentativa acabou.
pub fn dados_da_tarefa(tarefa: &Tarefa) -> Vec<String> {
    let mut dados = vec![format!("Prioridade {}", rotulo_da_prioridade(tarefa.prioridade))];
    dados.push(match tarefa.tentativas {
        0 => "ainda não rodou".to_owned(),
        1 => "1 tentativa".to_owned(),
        tentativas => format!("{tentativas} tentativas"),
    });
    if matches!(tarefa.coluna, ColunaDaTarefa::Falhou | ColunaDaTarefa::Concluida)
        && let Some(desfecho) = &tarefa.desfecho
    {
        dados.push(format!("a última: {}", rotulo_do_desfecho_da_tarefa(desfecho)));
    }
    dados
}

/// As arquivadas de um ambiente, para a lista delas: do que o servidor manda quando se pedem
/// também as arquivadas, só elas, da arquivada por último para a mais antiga. O id desempata.
pub fn so_as_arquivadas(tarefas: Vec<Tarefa>) -> Vec<Tarefa> {
    let mut arquivadas: Vec<Tarefa> = tarefas.into_iter().filter(|tarefa| tarefa.arquivada_em.is_some()).collect();
    arquivadas.sort_by(|a, b| (Reverse(a.arquivada_em), &a.id).cmp(&(Reverse(b.arquivada_em), &b.id)));
    arquivadas
}

/// A linha da conversa de um bot que está rodando uma tarefa. O pedido de aprovação de uma tarefa
/// só se decide na tarefa aberta: a linha diz que ele existe e leva até lá. `titulo` é o da
/// tarefa, quando o app a conhece.
pub fn frase_da_tarefa_do_bot(titulo: Option<&str>, espera_aprovacao: bool) -> String {
    let qual = match titulo {
        Some(titulo) => format!("a tarefa «{titulo}»"),
        None => "uma tarefa".to_owned(),
    };
    if espera_aprovacao {
        format!("Este bot está rodando {qual} e espera a sua aprovação.")
    } else {
        format!("Este bot está rodando {qual}.")
    }
}

/// A frase do aviso do quadro para um pedido que não deu certo. As recusas do servidor que a
/// pessoa pode resolver ganham frase própria; o resto cai na frase geral do tipo do erro.
pub fn mensagem_da_recusa(erro: &ErroApi) -> String {
    let ErroApi::Servidor { codigo, .. } = erro else {
        return mensagem_geral(erro);
    };
    match codigo.as_str() {
        "tarefa_rodando" => "A tarefa está rodando. Pare a tarefa ou espere o fim dela.".to_owned(),
        "tarefa_ja_rodou" => "O bot de uma tarefa que já rodou não muda.".to_owned(),
        "movimento_invalido" => "A tarefa já saiu dessa coluna.".to_owned(),
        "limite_de_tarefas" => format!(
            "O ambiente chegou ao limite de {} tarefas. Arquive as que já terminaram para criar outra.",
            limites::TAREFAS_ATIVAS_POR_AMBIENTE
        ),
        "tarefa_arquivada" => "A tarefa foi arquivada e não muda mais.".to_owned(),
        "limite_de_ambientes" => {
            format!("O servidor chegou ao limite de {} ambientes. Apague um ambiente sem tarefas para criar outro.", limites::AMBIENTES)
        }
        "limite_de_templates" => {
            format!("O servidor chegou ao limite de {} templates. Apague um que nenhuma tarefa usa para criar outro.", limites::TEMPLATES)
        }
        "ambiente_com_tarefas" => "Só um ambiente sem tarefas pode ser apagado, e as arquivadas também contam.".to_owned(),
        "template_em_uso" => "Há tarefa usando este template. Conclua ou arquive a tarefa, ou troque o template dela.".to_owned(),
        "dados_invalidos" => "O servidor não aceitou os dados. Confira os campos e tente de novo.".to_owned(),
        NAO_ENCONTRADO => "O servidor não achou o que foi pedido: pode ter sido apagado em outro aparelho.".to_owned(),
        _ => mensagem_geral(erro),
    }
}

/// A frase de um erro sem frase própria, pelo tipo dele: as mesmas da tela "Motores".
fn mensagem_geral(erro: &ErroApi) -> String {
    match erro {
        ErroApi::Rede(_) => "Sem resposta do servidor. Confira a rede e tente de novo.".to_owned(),
        ErroApi::Prazo => "O servidor demorou demais para responder. Tente de novo.".to_owned(),
        ErroApi::NoCaminho { status } => format!("Algo no caminho até o servidor respondeu {status}. Tente de novo."),
        ErroApi::Servidor { codigo, .. } => format!("O servidor recusou o pedido ({codigo})."),
        ErroApi::RespostaInvalida => "O servidor respondeu algo fora do contrato.".to_owned(),
        ErroApi::IdInvalido => "Este item tem um identificador que o app não reconhece.".to_owned(),
        // Quem trata é a janela, pela regra do 401: a sessão acaba antes de a frase aparecer.
        ErroApi::NaoAutenticado => "O servidor não reconhece mais este computador.".to_owned(),
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::contrato::{Aprovacao, AprovacaoEstado};

    use ColunaDaTarefa::{Backlog, Concluida, Falhou, Pronta, Revisao, Rodando};

    const AMBIENTE: &str = "amb0000000000001";
    const OUTRO_AMBIENTE: &str = "amb0000000000002";
    const BOT: &str = "bot0000000000001";

    fn ambiente(id: &str, nome: &str) -> Ambiente {
        Ambiente { id: id.into(), nome: nome.into(), criado_em: 1, atualizado_em: 1 }
    }

    fn template(n: u64, nome: &str) -> Template {
        Template {
            id: format!("tpl{n:013}"),
            nome: nome.into(),
            instrucoes: String::new(),
            revisao: "nenhuma".into(),
            criado_em: n,
            atualizado_em: n,
        }
    }

    fn id_da_tarefa(n: u64) -> String {
        format!("tarefa{n:010}")
    }

    /// A tarefa `n` do ambiente, na coluna dada, ainda sem rodar.
    fn tarefa(n: u64, coluna: ColunaDaTarefa) -> Tarefa {
        Tarefa {
            id: id_da_tarefa(n),
            ambiente_id: AMBIENTE.into(),
            bot_id: BOT.into(),
            template_id: None,
            titulo: format!("tarefa {n}"),
            descricao: String::new(),
            prioridade: 1,
            coluna,
            desfecho: None,
            tentativas: 0,
            gasto: crate::contrato::GastoDaTarefa::default(),
            pronta_em: None,
            arquivada_em: None,
            criada_em: n,
            atualizada_em: n,
        }
    }

    fn na_tentativa(tentativas: u64, tarefa: Tarefa) -> Tarefa {
        Tarefa { tentativas, ..tarefa }
    }

    fn arquivada(tarefa: Tarefa) -> Tarefa {
        Tarefa { arquivada_em: Some(99), ..tarefa }
    }

    fn salva(tarefa: Tarefa) -> Evento {
        Evento::TarefaSalva { tarefa }
    }

    fn foto(ambientes: Vec<Ambiente>, tarefas: Vec<Tarefa>, templates: Vec<Template>, andando: bool) -> Foto {
        Foto::Pronta { ambientes, tarefas, templates, esteira: Esteira { andando } }
    }

    /// O quadro depois de uma foto em dia com um ambiente e as tarefas dadas.
    fn com(tarefas: Vec<Tarefa>) -> Quadro {
        let mut quadro = Quadro::default();
        assert!(quadro.aplicar_foto(foto(vec![ambiente(AMBIENTE, "Site")], tarefas, vec![template(1, "Revisor")], true), 0));
        quadro
    }

    fn coluna_de(quadro: &Quadro, n: u64) -> Option<ColunaDaTarefa> {
        quadro.tarefa(&id_da_tarefa(n)).map(|tarefa| tarefa.coluna)
    }

    fn titulos(tarefas: &[&Tarefa]) -> Vec<String> {
        tarefas.iter().map(|tarefa| tarefa.titulo.clone()).collect()
    }

    fn nomes_dos_ambientes(quadro: &Quadro) -> Vec<&str> {
        quadro.ambientes().iter().map(|ambiente| ambiente.nome.as_str()).collect()
    }

    fn nomes_dos_templates(quadro: &Quadro) -> Vec<&str> {
        quadro.templates().iter().map(|template| template.nome.as_str()).collect()
    }

    // --- R1: `tarefa_salva` do fluxo --------------------------------------------------------

    #[test]
    fn r1_tarefa_salva_do_fluxo_entra_troca_e_diz_quando_a_coluna_mudou() {
        let mut quadro = com(vec![tarefa(1, Backlog)]);
        // Tarefa que o app não conhecia: entra, e não há coluna de antes para comparar.
        assert_eq!(quadro.aplicar_evento(&salva(tarefa(2, Backlog))), EfeitoNoQuadro::Mudou);
        // Mesma coluna, outro título: mudou, mas não de coluna.
        let editada = Tarefa { titulo: "editada".into(), ..tarefa(1, Backlog) };
        assert_eq!(quadro.aplicar_evento(&salva(editada.clone())), EfeitoNoQuadro::Mudou);
        assert_eq!(quadro.tarefa(&id_da_tarefa(1)), Some(&editada));
        // Outra coluna.
        assert_eq!(quadro.aplicar_evento(&salva(tarefa(1, Pronta))), EfeitoNoQuadro::TarefaMudouDeColuna(id_da_tarefa(1)));
        assert_eq!(coluna_de(&quadro, 1), Some(Pronta));
        assert_eq!(coluna_de(&quadro, 2), Some(Backlog));
    }

    #[test]
    fn r1_tarefa_salva_com_menos_tentativas_que_a_guardada_e_pulada() {
        // A resposta de mover para Pronta chegou primeiro, já rodando, na primeira tentativa.
        let mut quadro = com(vec![tarefa(1, Backlog)]);
        let rodando = na_tentativa(1, tarefa(1, Rodando));
        assert!(quadro.aplicar_resposta_da_tarefa(rodando.clone(), quadro.revisao_da_tarefa(&id_da_tarefa(1))));
        let antes = quadro.clone();
        // O evento da passagem por Pronta, do mesmo pedido, chega depois e é mais velho.
        assert_eq!(quadro.aplicar_evento(&salva(tarefa(1, Pronta))), EfeitoNoQuadro::Nada);
        assert_eq!(quadro, antes, "o evento pulado não muda nada, nem a revisão");
        // O evento de Rodando traz as mesmas tentativas: vale, e a coluna é a mesma.
        assert_eq!(quadro.aplicar_evento(&salva(rodando)), EfeitoNoQuadro::Mudou);
        // O fim da tentativa.
        let concluida = na_tentativa(1, tarefa(1, Concluida));
        assert_eq!(quadro.aplicar_evento(&salva(concluida)), EfeitoNoQuadro::TarefaMudouDeColuna(id_da_tarefa(1)));
        assert_eq!(coluna_de(&quadro, 1), Some(Concluida));
    }

    #[test]
    fn r1_com_tentativas_iguais_ou_maiores_vale_a_ordem_do_fluxo() {
        let mut quadro = com(vec![na_tentativa(1, tarefa(1, Falhou))]);
        // "Mandar de novo": Pronta ainda com uma tentativa, depois Rodando com duas.
        assert_eq!(quadro.aplicar_evento(&salva(na_tentativa(1, tarefa(1, Pronta)))), EfeitoNoQuadro::TarefaMudouDeColuna(id_da_tarefa(1)));
        assert_eq!(
            quadro.aplicar_evento(&salva(na_tentativa(2, tarefa(1, Rodando)))),
            EfeitoNoQuadro::TarefaMudouDeColuna(id_da_tarefa(1))
        );
        assert_eq!(quadro.tarefa(&id_da_tarefa(1)).map(|tarefa| (tarefa.coluna, tarefa.tentativas)), Some((Rodando, 2)));
    }

    #[test]
    fn r1_a_tarefa_arquivada_sai_do_quadro_e_nao_volta() {
        let mut quadro = com(vec![tarefa(1, Backlog), tarefa(2, Backlog)]);
        let (foto_no_pedido, tarefa_no_pedido) = (quadro.revisao(), quadro.revisao_da_tarefa(&id_da_tarefa(1)));
        assert_eq!(quadro.aplicar_evento(&salva(arquivada(tarefa(1, Backlog)))), EfeitoNoQuadro::Mudou);
        assert_eq!(coluna_de(&quadro, 1), None);
        assert_eq!(titulos(&quadro.da_coluna(AMBIENTE, Backlog)), ["tarefa 2"]);
        // Nem pela foto pedida antes, nem pela resposta de um pedido de antes.
        assert!(!quadro.aplicar_foto(com(vec![tarefa(1, Backlog), tarefa(2, Backlog)]).para_foto(), foto_no_pedido));
        assert!(!quadro.aplicar_resposta_da_tarefa(tarefa(1, Pronta), tarefa_no_pedido));
        assert_eq!(coluna_de(&quadro, 1), None);
        // A arquivada que o app nem conhecia também não entra.
        assert_eq!(quadro.aplicar_evento(&salva(arquivada(tarefa(7, Concluida)))), EfeitoNoQuadro::Mudou);
        assert_eq!(coluna_de(&quadro, 7), None);
    }

    impl Quadro {
        /// A foto que o servidor daria deste quadro.
        fn para_foto(&self) -> Foto {
            Foto::Pronta {
                ambientes: self.ambientes().to_vec(),
                tarefas: self.tarefas.itens().to_vec(),
                templates: self.templates().to_vec(),
                esteira: Esteira { andando: self.andando.unwrap_or(true) },
            }
        }
    }

    // --- R2: a resposta de um pedido do app sobre uma tarefa --------------------------------

    #[test]
    fn r2_a_resposta_entra_se_o_fluxo_nao_mexeu_na_tarefa_desde_o_pedido() {
        let mut quadro = com(vec![tarefa(1, Backlog), tarefa(2, Backlog)]);
        let no_pedido = quadro.revisao_da_tarefa(&id_da_tarefa(1));
        // Um evento de outra tarefa, no meio, não atrapalha.
        quadro.aplicar_evento(&salva(tarefa(2, Pronta)));
        assert!(quadro.aplicar_resposta_da_tarefa(tarefa(1, Pronta), no_pedido));
        assert_eq!(coluna_de(&quadro, 1), Some(Pronta));
    }

    #[test]
    fn r2_a_resposta_de_mover_e_descartada_se_o_fluxo_ja_foi_mais_longe() {
        let mut quadro = com(vec![tarefa(1, Backlog)]);
        let no_pedido = quadro.revisao_da_tarefa(&id_da_tarefa(1));
        // Os eventos do próprio pedido chegam todos antes da resposta dele.
        for evento in [tarefa(1, Pronta), na_tentativa(1, tarefa(1, Rodando)), na_tentativa(1, tarefa(1, Concluida))] {
            quadro.aplicar_evento(&salva(evento));
        }
        let antes = quadro.clone();
        assert!(!quadro.aplicar_resposta_da_tarefa(na_tentativa(1, tarefa(1, Rodando)), no_pedido));
        assert_eq!(quadro, antes, "a resposta descartada não muda nada");
        assert_eq!(coluna_de(&quadro, 1), Some(Concluida));
    }

    #[test]
    fn r2_a_resposta_de_criar_usa_a_revisao_zero_e_nao_repete_o_que_o_fluxo_trouxe() {
        let mut quadro = com(Vec::new());
        assert_eq!(quadro.revisao_da_tarefa(&id_da_tarefa(1)), 0);
        assert!(quadro.aplicar_resposta_da_tarefa(tarefa(1, Backlog), 0));
        assert_eq!(coluna_de(&quadro, 1), Some(Backlog));

        // O evento da criação, e outro depois dele, chegaram antes da resposta.
        quadro.aplicar_evento(&salva(tarefa(2, Backlog)));
        quadro.aplicar_evento(&salva(tarefa(2, Pronta)));
        assert!(!quadro.aplicar_resposta_da_tarefa(tarefa(2, Backlog), 0));
        assert_eq!(coluna_de(&quadro, 2), Some(Pronta));
    }

    #[test]
    fn r2_a_resposta_de_arquivar_tira_a_tarefa_ou_e_descartada_pela_mesma_regra() {
        let mut quadro = com(vec![tarefa(1, Backlog), tarefa(2, Backlog)]);
        let no_pedido = quadro.revisao_da_tarefa(&id_da_tarefa(1));
        assert!(quadro.aplicar_resposta_da_tarefa(arquivada(tarefa(1, Backlog)), no_pedido));
        assert_eq!(coluna_de(&quadro, 1), None);
        // O evento da mesma arquivação chega depois e não acha o que tirar.
        assert_eq!(quadro.aplicar_evento(&salva(arquivada(tarefa(1, Backlog)))), EfeitoNoQuadro::Mudou);
        assert_eq!(coluna_de(&quadro, 1), None);

        // Arquivada em outro aparelho e, antes de a resposta chegar, o fluxo já tinha mexido nela.
        let no_pedido = quadro.revisao_da_tarefa(&id_da_tarefa(2));
        quadro.aplicar_evento(&salva(Tarefa { titulo: "editada".into(), ..tarefa(2, Backlog) }));
        assert!(!quadro.aplicar_resposta_da_tarefa(arquivada(tarefa(2, Backlog)), no_pedido));
        assert_eq!(coluna_de(&quadro, 2), Some(Backlog), "quem tira é o evento da arquivação, que vem pelo fluxo");

        // O evento da arquivação chegou antes da resposta dela: a resposta é velha e não muda nada.
        let no_pedido = quadro.revisao_da_tarefa(&id_da_tarefa(2));
        quadro.aplicar_evento(&salva(arquivada(tarefa(2, Backlog))));
        let antes = quadro.clone();
        assert!(!quadro.aplicar_resposta_da_tarefa(arquivada(tarefa(2, Backlog)), no_pedido));
        assert_eq!(quadro, antes);
    }

    // --- R3: a foto -------------------------------------------------------------------------

    #[test]
    fn r3_a_foto_em_dia_toma_o_lugar_de_tudo() {
        let mut quadro = Quadro::default();
        assert_eq!((quadro.suporte(), quadro.andando(), quadro.revisao()), (Suporte::Desconhecido, None, 0));
        let primeira = foto(
            vec![ambiente(AMBIENTE, "Site"), ambiente(OUTRO_AMBIENTE, "Loja")],
            vec![tarefa(1, Backlog), tarefa(2, Rodando)],
            vec![template(1, "Revisor")],
            false,
        );
        assert!(quadro.aplicar_foto(primeira, quadro.revisao()));
        assert_eq!(quadro.suporte(), Suporte::Sim);
        assert_eq!(quadro.andando(), Some(false));
        assert_eq!(nomes_dos_ambientes(&quadro), ["Site", "Loja"]);
        assert_eq!(nomes_dos_templates(&quadro), ["Revisor"]);
        assert_eq!(quadro.revisao(), 0, "a foto não sobe a revisão");

        // Outra foto em dia: o que não veio nela saiu.
        assert!(quadro.aplicar_foto(foto(vec![ambiente(AMBIENTE, "Site novo")], vec![tarefa(2, Concluida)], Vec::new(), true), 0));
        assert_eq!(nomes_dos_ambientes(&quadro), ["Site novo"]);
        assert_eq!((coluna_de(&quadro, 1), coluna_de(&quadro, 2)), (None, Some(Concluida)));
        assert!(quadro.templates().is_empty());
        assert_eq!(quadro.andando(), Some(true));
    }

    #[test]
    fn r3_a_foto_nao_guarda_tarefa_arquivada() {
        let quadro = com(vec![tarefa(1, Backlog), arquivada(tarefa(2, Concluida))]);
        assert_eq!((coluna_de(&quadro, 1), coluna_de(&quadro, 2)), (Some(Backlog), None));
    }

    #[test]
    fn r3_a_foto_atrasada_so_acrescenta_e_nao_mexe_na_esteira() {
        let mut quadro = Quadro::default();
        quadro.aplicar_foto(
            foto(vec![ambiente(AMBIENTE, "Site")], vec![tarefa(1, Backlog), tarefa(2, Backlog)], vec![template(1, "Revisor")], false),
            0,
        );
        let no_pedido = quadro.revisao();
        // Enquanto a foto vinha: uma tarefa mudou, outra foi arquivada, e a esteira foi retomada.
        quadro.aplicar_evento(&salva(tarefa(1, Pronta)));
        quadro.aplicar_evento(&salva(arquivada(tarefa(2, Backlog))));
        quadro.aplicar_evento(&Evento::EsteiraMudou { andando: true });
        // A foto é de antes de tudo isso, e traz o que o app não conhecia.
        let velha = foto(
            vec![ambiente(AMBIENTE, "Site de antes"), ambiente(OUTRO_AMBIENTE, "Loja")],
            vec![tarefa(1, Backlog), tarefa(2, Backlog), tarefa(3, Backlog)],
            vec![template(1, "Revisor de antes"), template(2, "Pesquisador")],
            false,
        );
        assert!(!quadro.aplicar_foto(velha, no_pedido), "a foto velha pede outra busca");
        assert_eq!(coluna_de(&quadro, 1), Some(Pronta), "a mudada fica como o evento deixou");
        assert_eq!(coluna_de(&quadro, 2), None, "a arquivada não volta");
        assert_eq!(coluna_de(&quadro, 3), Some(Backlog), "a desconhecida entra");
        assert_eq!(nomes_dos_ambientes(&quadro), ["Site", "Loja"]);
        assert_eq!(nomes_dos_templates(&quadro), ["Revisor", "Pesquisador"]);
        assert_eq!(quadro.andando(), Some(true), "a esteira fica como o evento deixou");
        // A busca seguinte, em dia, faz a limpeza.
        assert!(quadro.aplicar_foto(foto(vec![ambiente(AMBIENTE, "Site")], vec![tarefa(1, Pronta)], Vec::new(), true), quadro.revisao()));
        assert_eq!((nomes_dos_ambientes(&quadro), coluna_de(&quadro, 3)), (vec!["Site"], None));
    }

    #[test]
    fn r3_qualquer_mudanca_envelhece_a_foto_a_caminho() {
        type Mudanca = fn(&mut Quadro);
        let mudancas: [(&str, Mudanca); 8] = [
            ("evento de tarefa", |quadro| drop(quadro.aplicar_evento(&salva(tarefa(1, Pronta))))),
            ("evento de ambiente", |quadro| drop(quadro.aplicar_evento(&Evento::AmbienteSalvo { ambiente: ambiente(AMBIENTE, "x") }))),
            ("ambiente apagado", |quadro| drop(quadro.aplicar_evento(&Evento::AmbienteApagado { ambiente_id: OUTRO_AMBIENTE.into() }))),
            ("evento de template", |quadro| drop(quadro.aplicar_evento(&Evento::TemplateSalvo { template: template(1, "x") }))),
            ("template apagado", |quadro| drop(quadro.aplicar_evento(&Evento::TemplateApagado { template_id: template(1, "").id }))),
            ("evento da esteira", |quadro| drop(quadro.aplicar_evento(&Evento::EsteiraMudou { andando: true }))),
            ("resposta de tarefa", |quadro| assert!(quadro.aplicar_resposta_da_tarefa(tarefa(1, Pronta), 0))),
            ("resposta da esteira", |quadro| assert!(quadro.aplicar_resposta_da_esteira(&Esteira { andando: true }, 0))),
        ];
        for (nome, mudar) in mudancas {
            let mut quadro = com(vec![tarefa(1, Backlog)]);
            let no_pedido = quadro.revisao();
            mudar(&mut quadro);
            assert!(quadro.revisao() > no_pedido, "{nome}");
            assert!(!quadro.aplicar_foto(com(vec![tarefa(1, Backlog)]).para_foto(), no_pedido), "{nome}");
        }
        // O evento que não é do quadro não envelhece nada.
        let mut quadro = com(vec![tarefa(1, Backlog)]);
        assert_eq!(quadro.aplicar_evento(&Evento::Ressincronizar), EfeitoNoQuadro::Nada);
        let de_turno =
            Evento::TarefaTexto { tarefa_id: id_da_tarefa(1), mensagem_id: "msg0000000000001".into(), posicao: 0, trecho: "x".into() };
        assert_eq!(quadro.aplicar_evento(&de_turno), EfeitoNoQuadro::Nada);
        assert_eq!(quadro.revisao(), 0);
    }

    #[test]
    fn r3_a_foto_de_um_servidor_anterior_so_diz_que_o_quadro_nao_existe() {
        let mut quadro = Quadro::default();
        assert!(quadro.aplicar_foto(Foto::ServidorAnterior, 0));
        assert_eq!(quadro.suporte(), Suporte::ServidorAnterior);
        assert!(quadro.ambientes().is_empty());
        assert_eq!(quadro.andando(), None);
        // O servidor foi atualizado: a foto seguinte traz o quadro.
        assert!(quadro.aplicar_foto(foto(vec![ambiente(AMBIENTE, "Site")], Vec::new(), Vec::new(), true), quadro.revisao()));
        assert_eq!(quadro.suporte(), Suporte::Sim);
    }

    // --- R4: um pedido por tarefa -----------------------------------------------------------

    #[test]
    fn r4_um_pedido_por_tarefa_de_cada_vez() {
        let mut quadro = com(vec![tarefa(1, Backlog), tarefa(2, Backlog)]);
        let (primeira, segunda) = (id_da_tarefa(1), id_da_tarefa(2));
        assert!(!quadro.em_curso(&primeira));
        assert!(quadro.comecar(&primeira));
        assert!(quadro.em_curso(&primeira));
        assert!(!quadro.comecar(&primeira), "o segundo pedido da mesma tarefa não sai");
        assert!(quadro.comecar(&segunda), "o de outra tarefa sai");
        quadro.terminar(&primeira);
        assert!(!quadro.em_curso(&primeira));
        assert!(quadro.em_curso(&segunda));
        assert!(quadro.comecar(&primeira), "depois de o primeiro voltar, sai outro");
        // Terminar o que não começou não é erro.
        quadro.terminar("tarefa0000000009");
    }

    #[test]
    fn r4_o_pedido_em_curso_nao_mexe_na_revisao_nem_no_que_a_foto_vale() {
        let mut quadro = com(vec![tarefa(1, Backlog)]);
        let no_pedido = quadro.revisao();
        assert!(quadro.comecar(&id_da_tarefa(1)));
        assert_eq!(quadro.revisao(), no_pedido);
        assert!(quadro.aplicar_foto(com(vec![tarefa(1, Backlog)]).para_foto(), no_pedido));
        assert!(quadro.em_curso(&id_da_tarefa(1)), "a foto não solta o pedido que ainda não voltou");
    }

    #[test]
    fn parando_vale_enquanto_a_tarefa_esta_em_rodando() {
        let mut quadro = com(vec![na_tentativa(1, tarefa(1, Rodando)), tarefa(2, Backlog)]);
        let (rodando, parada) = (id_da_tarefa(1), id_da_tarefa(2));
        assert!(!quadro.parando(&rodando));
        quadro.marcar_parando(&rodando);
        assert!(quadro.parando(&rodando));
        // Um evento que a deixa em Rodando não desfaz a marca.
        quadro.aplicar_evento(&salva(na_tentativa(1, tarefa(1, Rodando))));
        assert!(quadro.parando(&rodando));
        // O fim da tentativa, sim.
        quadro.aplicar_evento(&salva(na_tentativa(1, tarefa(1, Falhou))));
        assert!(!quadro.parando(&rodando));
        // O aceite que chega depois de a tarefa sair de Rodando não marca nada, nem o de uma
        // tarefa parada ou desconhecida.
        quadro.marcar_parando(&rodando);
        quadro.marcar_parando(&parada);
        quadro.marcar_parando("tarefa0000000009");
        assert!(!quadro.parando(&rodando) && !quadro.parando(&parada) && !quadro.parando("tarefa0000000009"));
        // Mandada de novo, ela roda sem a marca da tentativa anterior.
        quadro.aplicar_evento(&salva(na_tentativa(2, tarefa(1, Rodando))));
        assert!(!quadro.parando(&rodando));
    }

    #[test]
    fn parando_sai_com_a_resposta_a_arquivada_e_a_foto_que_tiram_a_tarefa_de_rodando() {
        let rodando = id_da_tarefa(1);
        let marcado = || {
            let mut quadro = com(vec![na_tentativa(1, tarefa(1, Rodando))]);
            quadro.marcar_parando(&rodando);
            quadro
        };
        let mut quadro = marcado();
        assert!(quadro.aplicar_resposta_da_tarefa(na_tentativa(1, tarefa(1, Falhou)), quadro.revisao_da_tarefa(&rodando)));
        assert!(!quadro.parando(&rodando));

        let mut quadro = marcado();
        quadro.aplicar_evento(&salva(arquivada(na_tentativa(1, tarefa(1, Falhou)))));
        assert!(!quadro.parando(&rodando));

        let mut quadro = marcado();
        assert!(quadro.aplicar_foto(com(vec![na_tentativa(1, tarefa(1, Falhou))]).para_foto(), quadro.revisao()));
        assert!(!quadro.parando(&rodando));

        // A foto em dia que ainda a traz em Rodando mantém a marca.
        let mut quadro = marcado();
        assert!(quadro.aplicar_foto(com(vec![na_tentativa(1, tarefa(1, Rodando))]).para_foto(), quadro.revisao()));
        assert!(quadro.parando(&rodando));
    }

    // --- R5: a esteira ----------------------------------------------------------------------

    #[test]
    fn r5_esteira_mudou_sempre_vale() {
        let mut quadro = com(Vec::new());
        assert_eq!(quadro.aplicar_evento(&Evento::EsteiraMudou { andando: false }), EfeitoNoQuadro::Mudou);
        assert_eq!(quadro.andando(), Some(false));
        assert_eq!(quadro.aplicar_evento(&Evento::EsteiraMudou { andando: true }), EfeitoNoQuadro::Mudou);
        assert_eq!(quadro.andando(), Some(true));
        assert_eq!(quadro.revisao_da_esteira(), 2);
    }

    #[test]
    fn r5_a_resposta_da_esteira_so_vale_se_nenhum_evento_dela_chegou_no_meio() {
        let mut quadro = Quadro::default();
        quadro.aplicar_foto(foto(Vec::new(), Vec::new(), Vec::new(), false), 0);
        // "Retomar": a resposta chega sem evento no meio.
        let no_pedido = quadro.revisao_da_esteira();
        assert!(quadro.aplicar_resposta_da_esteira(&Esteira { andando: true }, no_pedido));
        assert_eq!(quadro.andando(), Some(true));
        // Uma segunda resposta com a mesma revisão guardada não entra.
        assert!(!quadro.aplicar_resposta_da_esteira(&Esteira { andando: false }, no_pedido));
        assert_eq!(quadro.andando(), Some(true));

        // A leitura pedida antes de um `esteira_mudou` é mais velha que ele.
        let no_pedido = quadro.revisao_da_esteira();
        quadro.aplicar_evento(&Evento::EsteiraMudou { andando: true });
        let antes = quadro.clone();
        assert!(!quadro.aplicar_resposta_da_esteira(&Esteira { andando: false }, no_pedido));
        assert_eq!(quadro, antes);
    }

    // --- R6: ambientes e templates ----------------------------------------------------------

    #[test]
    fn r6_ambiente_salvo_e_apagado_pelo_fluxo() {
        let mut quadro = com(Vec::new());
        assert_eq!(quadro.aplicar_evento(&Evento::AmbienteSalvo { ambiente: ambiente(OUTRO_AMBIENTE, "Loja") }), EfeitoNoQuadro::Mudou);
        assert_eq!(quadro.aplicar_evento(&Evento::AmbienteSalvo { ambiente: ambiente(AMBIENTE, "Site novo") }), EfeitoNoQuadro::Mudou);
        assert_eq!(nomes_dos_ambientes(&quadro), ["Site novo", "Loja"]);
        assert_eq!(quadro.ambiente(OUTRO_AMBIENTE).map(|ambiente| ambiente.nome.as_str()), Some("Loja"));

        let (foto_no_pedido, ambiente_no_pedido) = (quadro.revisao(), quadro.revisao_do_ambiente(AMBIENTE));
        let apagado = Evento::AmbienteApagado { ambiente_id: AMBIENTE.into() };
        assert_eq!(quadro.aplicar_evento(&apagado), EfeitoNoQuadro::AmbienteApagado(AMBIENTE.into()));
        assert_eq!(nomes_dos_ambientes(&quadro), ["Loja"]);
        assert_eq!(quadro.ambiente(AMBIENTE), None);
        // Não volta pela foto pedida antes, nem pela resposta de um renomear de antes.
        let velha = foto(vec![ambiente(AMBIENTE, "Site"), ambiente(OUTRO_AMBIENTE, "Loja")], Vec::new(), Vec::new(), true);
        assert!(!quadro.aplicar_foto(velha, foto_no_pedido));
        assert!(!quadro.aplicar_resposta_do_ambiente(ambiente(AMBIENTE, "Renomeado"), ambiente_no_pedido));
        assert_eq!(nomes_dos_ambientes(&quadro), ["Loja"]);
        // O ambiente apagado que o app nem conhecia também é avisado: quem decide é a janela.
        let desconhecido = Evento::AmbienteApagado { ambiente_id: "amb0000000000009".into() };
        assert_eq!(quadro.aplicar_evento(&desconhecido), EfeitoNoQuadro::AmbienteApagado("amb0000000000009".into()));
    }

    #[test]
    fn r6_a_resposta_de_ambiente_segue_a_revisao_do_ambiente() {
        let mut quadro = com(Vec::new());
        // Criar: revisão zero.
        assert!(quadro.aplicar_resposta_do_ambiente(ambiente(OUTRO_AMBIENTE, "Loja"), quadro.revisao_do_ambiente(OUTRO_AMBIENTE)));
        assert_eq!(nomes_dos_ambientes(&quadro), ["Site", "Loja"]);
        // Renomear, com um evento do mesmo ambiente no meio: a resposta é descartada.
        let no_pedido = quadro.revisao_do_ambiente(AMBIENTE);
        quadro.aplicar_evento(&Evento::AmbienteSalvo { ambiente: ambiente(AMBIENTE, "Renomeado em outro aparelho") });
        assert!(!quadro.aplicar_resposta_do_ambiente(ambiente(AMBIENTE, "Renomeado aqui"), no_pedido));
        assert_eq!(nomes_dos_ambientes(&quadro), ["Renomeado em outro aparelho", "Loja"]);
        // Sem evento no meio, entra.
        let no_pedido = quadro.revisao_do_ambiente(AMBIENTE);
        assert!(quadro.aplicar_resposta_do_ambiente(ambiente(AMBIENTE, "Renomeado aqui"), no_pedido));
        assert_eq!(nomes_dos_ambientes(&quadro), ["Renomeado aqui", "Loja"]);
        // Apagar pelo app: sai na hora, e o evento que chega depois não muda o resultado.
        quadro.tirar_ambiente(OUTRO_AMBIENTE);
        assert_eq!(nomes_dos_ambientes(&quadro), ["Renomeado aqui"]);
        quadro.aplicar_evento(&Evento::AmbienteApagado { ambiente_id: OUTRO_AMBIENTE.into() });
        assert_eq!(nomes_dos_ambientes(&quadro), ["Renomeado aqui"]);
    }

    #[test]
    fn r6_template_salvo_e_apagado_some_da_lista() {
        let mut quadro = com(Vec::new());
        assert_eq!(quadro.aplicar_evento(&Evento::TemplateSalvo { template: template(2, "Pesquisador") }), EfeitoNoQuadro::Mudou);
        assert_eq!(quadro.aplicar_evento(&Evento::TemplateSalvo { template: template(1, "Revisor chefe") }), EfeitoNoQuadro::Mudou);
        assert_eq!(nomes_dos_templates(&quadro), ["Revisor chefe", "Pesquisador"]);
        assert_eq!(quadro.template(&template(2, "").id).map(|template| template.nome.as_str()), Some("Pesquisador"));

        let (foto_no_pedido, template_no_pedido) = (quadro.revisao(), quadro.revisao_do_template(&template(1, "").id));
        assert_eq!(quadro.aplicar_evento(&Evento::TemplateApagado { template_id: template(1, "").id }), EfeitoNoQuadro::Mudou);
        assert_eq!(nomes_dos_templates(&quadro), ["Pesquisador"]);
        assert_eq!(quadro.template(&template(1, "").id), None, "o formulário aberto não o acha mais");
        let velha = foto(vec![ambiente(AMBIENTE, "Site")], Vec::new(), vec![template(1, "Revisor"), template(2, "Pesquisador")], true);
        assert!(!quadro.aplicar_foto(velha, foto_no_pedido));
        assert!(!quadro.aplicar_resposta_do_template(template(1, "Editado"), template_no_pedido));
        assert_eq!(nomes_dos_templates(&quadro), ["Pesquisador"]);
    }

    #[test]
    fn r6_a_resposta_de_template_segue_a_revisao_do_template() {
        let mut quadro = com(Vec::new());
        assert!(quadro.aplicar_resposta_do_template(template(2, "Pesquisador"), quadro.revisao_do_template(&template(2, "").id)));
        let no_pedido = quadro.revisao_do_template(&template(1, "").id);
        quadro.aplicar_evento(&Evento::TemplateSalvo { template: template(1, "Editado em outro aparelho") });
        assert!(!quadro.aplicar_resposta_do_template(template(1, "Editado aqui"), no_pedido));
        assert_eq!(nomes_dos_templates(&quadro), ["Editado em outro aparelho", "Pesquisador"]);
        quadro.tirar_template(&template(2, "").id);
        assert_eq!(nomes_dos_templates(&quadro), ["Editado em outro aparelho"]);
    }

    // --- As colunas -------------------------------------------------------------------------

    #[test]
    fn as_colunas_da_tela_sao_cinco_e_a_revisao_so_aparece_com_tarefa_nela() {
        let quadro = com(vec![tarefa(1, Backlog), tarefa(2, Concluida)]);
        assert_eq!(quadro.colunas_na_tela(AMBIENTE), [Backlog, Pronta, Rodando, Falhou, Concluida]);
        // Vazio, ou desconhecido, o ambiente mostra as mesmas cinco.
        assert_eq!(quadro.colunas_na_tela(OUTRO_AMBIENTE), [Backlog, Pronta, Rodando, Falhou, Concluida]);

        let mut quadro = quadro;
        quadro.aplicar_evento(&salva(tarefa(1, Revisao)));
        assert_eq!(quadro.colunas_na_tela(AMBIENTE), [Backlog, Pronta, Rodando, Revisao, Falhou, Concluida]);
        // A tarefa em Revisão de um ambiente não põe a coluna no outro.
        assert_eq!(quadro.colunas_na_tela(OUTRO_AMBIENTE), [Backlog, Pronta, Rodando, Falhou, Concluida]);
        // Saiu de lá, a coluna some.
        quadro.aplicar_evento(&salva(tarefa(1, Concluida)));
        assert_eq!(quadro.colunas_na_tela(AMBIENTE), [Backlog, Pronta, Rodando, Falhou, Concluida]);
    }

    /// A tarefa `n` com o que a ordem das colunas olha.
    fn ordenavel(n: u64, coluna: ColunaDaTarefa, prioridade: u64, criada_em: u64, pronta_em: Option<u64>, atualizada_em: u64) -> Tarefa {
        Tarefa { prioridade, criada_em, pronta_em, atualizada_em, ..tarefa(n, coluna) }
    }

    #[test]
    fn o_backlog_vai_da_prioridade_maior_para_a_menor_e_depois_da_criada_antes() {
        let quadro = com(vec![
            ordenavel(1, Backlog, 1, 50, None, 900),
            ordenavel(2, Backlog, 3, 60, None, 100),
            ordenavel(3, Backlog, 1, 40, None, 800),
            ordenavel(4, Backlog, 0, 10, None, 700),
            // Mesma prioridade e mesmo instante: o id desempata.
            ordenavel(6, Backlog, 3, 60, None, 100),
            ordenavel(5, Backlog, 3, 60, None, 100),
        ]);
        assert_eq!(titulos(&quadro.da_coluna(AMBIENTE, Backlog)), ["tarefa 2", "tarefa 5", "tarefa 6", "tarefa 3", "tarefa 1", "tarefa 4"]);
    }

    #[test]
    fn a_pronta_segue_a_fila_do_servidor() {
        // Prioridade maior, depois a que entrou antes na fila, e não a criada antes.
        let quadro = com(vec![
            ordenavel(1, Pronta, 1, 10, Some(300), 300),
            ordenavel(2, Pronta, 1, 20, Some(200), 200),
            ordenavel(3, Pronta, 2, 30, Some(400), 400),
            ordenavel(5, Pronta, 1, 5, Some(200), 200),
            ordenavel(4, Pronta, 0, 1, Some(100), 100),
        ]);
        assert_eq!(titulos(&quadro.da_coluna(AMBIENTE, Pronta)), ["tarefa 3", "tarefa 2", "tarefa 5", "tarefa 1", "tarefa 4"]);
    }

    #[test]
    fn a_rodando_vai_da_que_mudou_ha_mais_tempo_e_as_terminadas_da_que_mudou_por_ultimo() {
        let em = |coluna| {
            com(vec![
                ordenavel(1, coluna, 3, 1, None, 500),
                ordenavel(2, coluna, 0, 2, None, 700),
                ordenavel(3, coluna, 1, 3, None, 600),
                ordenavel(5, coluna, 1, 4, None, 600),
                ordenavel(4, coluna, 1, 5, None, 600),
            ])
        };
        assert_eq!(titulos(&em(Rodando).da_coluna(AMBIENTE, Rodando)), ["tarefa 1", "tarefa 3", "tarefa 4", "tarefa 5", "tarefa 2"]);
        for coluna in [Falhou, Concluida, Revisao] {
            assert_eq!(
                titulos(&em(coluna).da_coluna(AMBIENTE, coluna)),
                ["tarefa 2", "tarefa 3", "tarefa 4", "tarefa 5", "tarefa 1"],
                "{coluna:?}"
            );
        }
    }

    #[test]
    fn cada_coluna_so_traz_as_tarefas_dela_e_do_ambiente() {
        let do_outro = Tarefa { ambiente_id: OUTRO_AMBIENTE.into(), ..tarefa(3, Backlog) };
        let quadro = com(vec![tarefa(1, Backlog), tarefa(2, Pronta), do_outro]);
        assert_eq!(titulos(&quadro.da_coluna(AMBIENTE, Backlog)), ["tarefa 1"]);
        assert_eq!(titulos(&quadro.da_coluna(AMBIENTE, Pronta)), ["tarefa 2"]);
        assert_eq!(titulos(&quadro.da_coluna(OUTRO_AMBIENTE, Backlog)), ["tarefa 3"]);
        assert!(quadro.da_coluna(AMBIENTE, Rodando).is_empty());
        assert!(quadro.da_coluna("amb0000000000009", Backlog).is_empty());
    }

    // --- As ações ---------------------------------------------------------------------------

    #[test]
    fn as_acoes_de_cada_coluna_com_a_do_cartao_na_frente() {
        use Acao::{Arquivar, Editar, MandarDeNovo, Parar, PorNaFila, TirarDaFila, VoltarAoBacklog};
        let quadro = Quadro::default();
        let acoes = |coluna| quadro.acoes(&tarefa(1, coluna));
        assert_eq!(acoes(Backlog), [PorNaFila, Editar, Arquivar]);
        assert_eq!(acoes(Pronta), [TirarDaFila, Editar]);
        assert_eq!(acoes(Rodando), [Parar]);
        assert_eq!(acoes(Falhou), [MandarDeNovo, VoltarAoBacklog, Editar, Arquivar]);
        assert_eq!(acoes(Concluida), [Arquivar]);
        assert!(acoes(Revisao).is_empty());
        // A arquivada não tem ação, venha de onde vier.
        for coluna in [Backlog, Falhou, Concluida] {
            assert!(quadro.acoes(&arquivada(tarefa(1, coluna))).is_empty(), "{coluna:?}");
        }
    }

    #[test]
    fn cada_acao_tem_o_rotulo_do_botao_e_o_movimento_que_o_servidor_aceita() {
        use Acao::{Arquivar, Editar, MandarDeNovo, Parar, PorNaFila, TirarDaFila, VoltarAoBacklog};
        let esperado = [
            (PorNaFila, "Pôr na fila", Some(MovimentoDaTarefaPara::Pronta)),
            (TirarDaFila, "Tirar da fila", Some(MovimentoDaTarefaPara::Backlog)),
            (Parar, "Parar", None),
            (MandarDeNovo, "Mandar de novo", Some(MovimentoDaTarefaPara::Pronta)),
            (VoltarAoBacklog, "Voltar ao Backlog", Some(MovimentoDaTarefaPara::Backlog)),
            (Editar, "Editar", None),
            (Arquivar, "Arquivar", None),
        ];
        for (acao, rotulo, movimento) in esperado {
            assert_eq!((acao.rotulo(), acao.movimento()), (rotulo, movimento), "{acao:?}");
        }
        // Os movimentos da pessoa no servidor: Backlog para Pronta, Pronta para Backlog, e de Falhou
        // para as duas. Nenhuma coluna oferece um movimento para onde a tarefa já está.
        let quadro = Quadro::default();
        let movimentos = |coluna| quadro.acoes(&tarefa(1, coluna)).into_iter().filter_map(Acao::movimento).collect::<Vec<_>>();
        assert_eq!(movimentos(Backlog), [MovimentoDaTarefaPara::Pronta]);
        assert_eq!(movimentos(Pronta), [MovimentoDaTarefaPara::Backlog]);
        assert_eq!(movimentos(Falhou), [MovimentoDaTarefaPara::Pronta, MovimentoDaTarefaPara::Backlog]);
        for coluna in [Rodando, Revisao, Concluida] {
            assert!(movimentos(coluna).is_empty(), "{coluna:?}");
        }
    }

    // --- O resumo do ambiente ---------------------------------------------------------------

    fn pedido_da_tarefa(n: u64, estado: AprovacaoEstado) -> Aprovacao {
        Aprovacao {
            id: format!("apr{n:013}"),
            bot_id: BOT.into(),
            mensagem_id: "msg0000000000002".into(),
            ferramenta: "Bash".into(),
            resumo: "echo oi".into(),
            estado,
            criada_em: n,
            resolvida_em: None,
            tarefa_id: Some(id_da_tarefa(n)),
        }
    }

    #[test]
    fn o_resumo_do_ambiente_conta_as_rodando_e_as_da_fila_e_ve_o_pedido_pendente() {
        let do_outro = Tarefa { ambiente_id: OUTRO_AMBIENTE.into(), ..tarefa(9, Rodando) };
        let quadro =
            com(vec![tarefa(1, Rodando), tarefa(2, Pronta), tarefa(3, Pronta), tarefa(4, Backlog), tarefa(5, Concluida), do_outro]);
        let mut aprovacoes = Aprovacoes::default();
        let resumo = quadro.resumo_do_ambiente(AMBIENTE, &aprovacoes);
        assert_eq!(resumo, ResumoDoAmbiente { espera_aprovacao: false, rodando: 1, na_fila: 2 });
        assert_eq!(
            quadro.resumo_do_ambiente(OUTRO_AMBIENTE, &aprovacoes),
            ResumoDoAmbiente { espera_aprovacao: false, rodando: 1, na_fila: 0 }
        );
        assert_eq!(quadro.resumo_do_ambiente("amb0000000000009", &aprovacoes), ResumoDoAmbiente::default());

        // O pedido resolvido não conta; o pendente da tarefa de outro ambiente, só no outro.
        aprovacoes.aplicar_evento(pedido_da_tarefa(1, AprovacaoEstado::Aprovada));
        aprovacoes.aplicar_evento(pedido_da_tarefa(9, AprovacaoEstado::Pendente));
        assert!(!quadro.resumo_do_ambiente(AMBIENTE, &aprovacoes).espera_aprovacao);
        assert!(quadro.resumo_do_ambiente(OUTRO_AMBIENTE, &aprovacoes).espera_aprovacao);
        // O pedido da conversa de um bot, sem tarefa, não é de ambiente nenhum.
        aprovacoes.aplicar_evento(Aprovacao { tarefa_id: None, ..pedido_da_tarefa(7, AprovacaoEstado::Pendente) });
        assert!(!quadro.resumo_do_ambiente(AMBIENTE, &aprovacoes).espera_aprovacao);
    }

    #[test]
    fn a_linha_do_ambiente_diz_o_primeiro_estado_que_valer() {
        let resumo = |espera_aprovacao, rodando, na_fila| ResumoDoAmbiente { espera_aprovacao, rodando, na_fila }.rotulo();
        assert_eq!(resumo(true, 2, 3).as_deref(), Some("aguardando aprovação"));
        assert_eq!(resumo(false, 2, 3).as_deref(), Some("2 rodando"));
        assert_eq!(resumo(false, 1, 0).as_deref(), Some("1 rodando"));
        assert_eq!(resumo(false, 0, 3).as_deref(), Some("3 na fila"));
        assert_eq!(resumo(false, 0, 0), None);
    }

    // --- O cartão ---------------------------------------------------------------------------

    #[test]
    fn o_cartao_diz_o_bot_o_template_e_so_a_prioridade_e_a_tentativa_fora_do_comum() {
        let quadro = com(Vec::new());
        let aprovacoes = Aprovacoes::default();
        let comum = quadro.cartao(&tarefa(1, Backlog), Some("Scout"), &aprovacoes);
        assert_eq!(
            comum,
            Cartao {
                titulo: "tarefa 1".into(),
                de_quem: "Scout".into(),
                prioridade: None,
                prioridade_alta: false,
                tentativa: None,
                selo: None
            }
        );

        // O template conhecido vai ao lado do bot; o que o app não conhece não é escrito.
        let com_template = Tarefa { template_id: Some(template(1, "Revisor").id), ..tarefa(2, Backlog) };
        assert_eq!(quadro.cartao(&com_template, Some("Scout"), &aprovacoes).de_quem, "Scout · Revisor");
        let de_template_sumido = Tarefa { template_id: Some(template(9, "Sumido").id), ..tarefa(3, Backlog) };
        assert_eq!(quadro.cartao(&de_template_sumido, Some("Scout"), &aprovacoes).de_quem, "Scout");
        // O bot que não está na lista de bots do app.
        assert_eq!(quadro.cartao(&com_template, None, &aprovacoes).de_quem, "bot desconhecido · Revisor");

        // A prioridade Normal não é escrita; só a que passa dela é destacada.
        let da_prioridade = |prioridade| {
            let cartao = quadro.cartao(&Tarefa { prioridade, ..tarefa(4, Backlog) }, Some("Scout"), &aprovacoes);
            (cartao.prioridade, cartao.prioridade_alta)
        };
        assert_eq!([0, 1, 2, 3].map(da_prioridade), [(Some("Baixa"), false), (None, false), (Some("Alta"), true), (Some("Urgente"), true)]);

        // A tentativa só aparece da segunda em diante.
        let da_tentativa = |tentativas| quadro.cartao(&na_tentativa(tentativas, tarefa(5, Rodando)), Some("Scout"), &aprovacoes).tentativa;
        assert_eq!([0, 1, 2, 7].map(da_tentativa), [None, None, Some("tentativa 2".to_owned()), Some("tentativa 7".to_owned())]);
    }

    #[test]
    fn o_selo_diz_que_a_tarefa_roda_ou_espera_a_pessoa_e_como_a_que_falhou_acabou() {
        let quadro = com(Vec::new());
        let mut aprovacoes = Aprovacoes::default();
        let selo = |tarefa: &Tarefa, aprovacoes: &Aprovacoes| quadro.cartao(tarefa, Some("Scout"), aprovacoes).selo;

        assert_eq!(selo(&tarefa(1, Rodando), &aprovacoes), Some(Selo::Rodando));
        // O pedido pendente da própria tarefa é o que muda o selo: o resolvido e o de outra tarefa, não.
        aprovacoes.aplicar_evento(pedido_da_tarefa(1, AprovacaoEstado::Aprovada));
        aprovacoes.aplicar_evento(pedido_da_tarefa(2, AprovacaoEstado::Pendente));
        assert_eq!(selo(&tarefa(1, Rodando), &aprovacoes), Some(Selo::Rodando));
        assert_eq!(selo(&tarefa(2, Rodando), &aprovacoes), Some(Selo::EsperaAprovacao));

        // Só a tarefa em Falhou mostra o desfecho, e a que não tem desfecho não mostra nada.
        let com_desfecho = |coluna, desfecho: &str| Tarefa { desfecho: Some(desfecho.into()), ..tarefa(3, coluna) };
        assert_eq!(selo(&com_desfecho(Falhou, "parada"), &aprovacoes), Some(Selo::Desfecho("parada".into())));
        assert_eq!(selo(&tarefa(3, Falhou), &aprovacoes), None);
        for coluna in [Backlog, Pronta, Revisao, Concluida] {
            assert_eq!(selo(&com_desfecho(coluna, "completa"), &aprovacoes), None, "{coluna:?}");
        }
        // Nas outras colunas, nem o pedido pendente põe selo: a tarefa não está rodando.
        assert_eq!(selo(&tarefa(2, Pronta), &aprovacoes), None);
    }

    #[test]
    fn o_selo_tem_o_texto_do_cartao_e_o_desfecho_desconhecido_sai_como_veio() {
        assert_eq!(Selo::EsperaAprovacao.rotulo(), "espera aprovação");
        assert_eq!(Selo::Rodando.rotulo(), "rodando…");
        let desfechos =
            ["parada", "falhou", "aprovacao_expirada", "interrompida", "do_futuro"].map(|desfecho| Selo::Desfecho(desfecho.into()));
        let rotulos: Vec<&str> = desfechos.iter().map(Selo::rotulo).collect();
        assert_eq!(rotulos, ["parada", "falhou", "aprovação vencida", "interrompida", "do_futuro"]);
    }

    #[test]
    fn o_valor_da_coluna_e_o_que_vai_pela_rede() {
        let valores = [Backlog, Pronta, Rodando, Revisao, Falhou, Concluida].map(valor_da_coluna);
        assert_eq!(valores, ["backlog", "pronta", "rodando", "revisao", "falhou", "concluida"]);
    }

    // --- Os rótulos -------------------------------------------------------------------------

    #[test]
    fn os_rotulos_das_colunas() {
        let nomes = [Backlog, Pronta, Rodando, Revisao, Falhou, Concluida].map(rotulo_da_coluna);
        assert_eq!(nomes, ["Backlog", "Pronta", "Rodando", "Revisão", "Falhou", "Concluída"]);
    }

    #[test]
    fn os_rotulos_das_prioridades_sao_os_da_lista_do_formulario() {
        assert_eq!([0, 1, 2, 3].map(rotulo_da_prioridade), ["Baixa", "Normal", "Alta", "Urgente"]);
        for (valor, rotulo) in PRIORIDADES {
            assert_eq!(rotulo_da_prioridade(u64::try_from(valor).expect("a lista não tem valor negativo")), rotulo);
        }
        // Acima da maior do contrato, o nome da maior.
        assert_eq!(rotulo_da_prioridade(4), "Urgente");
        assert_eq!(rotulo_da_prioridade(u64::MAX), "Urgente");
    }

    #[test]
    fn os_rotulos_dos_desfechos_e_o_desconhecido_como_veio() {
        // Os desfechos de `apps/server/src/tarefas.ts`.
        let esperado = [
            ("completa", "completa"),
            ("falhou", "falhou"),
            ("parada", "parada"),
            ("aprovacao_expirada", "aprovação vencida"),
            ("interrompida", "interrompida"),
            ("desfecho_do_futuro", "desfecho_do_futuro"),
        ];
        for (desfecho, rotulo) in esperado {
            assert_eq!(rotulo_do_desfecho_da_tarefa(desfecho), rotulo);
        }
    }

    #[test]
    fn os_rotulos_das_causas_e_a_desconhecida_como_veio() {
        // As causas de `apps/server/src/tarefas.ts`.
        let esperado = [
            ("criada", "criada"),
            ("pessoa", "movida pela pessoa"),
            ("fila", "chamada pela fila"),
            ("turno_completo", "o bot terminou"),
            ("turno_falhou", "o turno falhou"),
            ("turno_parado", "parada pela pessoa"),
            ("aprovacao_expirada", "o pedido de aprovação venceu"),
            ("servidor_encerrando", "o servidor foi encerrado"),
            ("partida", "o servidor reiniciou no meio"),
            ("causa_do_futuro", "causa_do_futuro"),
        ];
        for (causa, rotulo) in esperado {
            assert_eq!(rotulo_da_causa(causa), rotulo);
        }
    }

    // --- As recusas -------------------------------------------------------------------------

    fn recusa(status: u16, codigo: &str) -> ErroApi {
        ErroApi::Servidor { status, codigo: codigo.into() }
    }

    #[test]
    fn cada_recusa_do_servidor_que_a_pessoa_resolve_tem_frase_propria() {
        let esperado = [
            (recusa(409, "tarefa_rodando"), "A tarefa está rodando. Pare a tarefa ou espere o fim dela."),
            (recusa(409, "tarefa_ja_rodou"), "O bot de uma tarefa que já rodou não muda."),
            (recusa(409, "movimento_invalido"), "A tarefa já saiu dessa coluna."),
            (
                recusa(409, "limite_de_tarefas"),
                "O ambiente chegou ao limite de 200 tarefas. Arquive as que já terminaram para criar outra.",
            ),
            (recusa(409, "tarefa_arquivada"), "A tarefa foi arquivada e não muda mais."),
            (
                recusa(409, "limite_de_ambientes"),
                "O servidor chegou ao limite de 200 ambientes. Apague um ambiente sem tarefas para criar outro.",
            ),
            (
                recusa(409, "limite_de_templates"),
                "O servidor chegou ao limite de 100 templates. Apague um que nenhuma tarefa usa para criar outro.",
            ),
            (recusa(409, "ambiente_com_tarefas"), "Só um ambiente sem tarefas pode ser apagado, e as arquivadas também contam."),
            (recusa(409, "template_em_uso"), "Há tarefa usando este template. Conclua ou arquive a tarefa, ou troque o template dela."),
            (recusa(400, "dados_invalidos"), "O servidor não aceitou os dados. Confira os campos e tente de novo."),
            (recusa(404, "nao_encontrado"), "O servidor não achou o que foi pedido: pode ter sido apagado em outro aparelho."),
        ];
        for (erro, frase) in &esperado {
            assert_eq!(mensagem_da_recusa(erro), *frase, "{erro:?}");
        }
        let frases: HashSet<String> = esperado.iter().map(|(erro, _)| mensagem_da_recusa(erro)).collect();
        assert_eq!(frases.len(), esperado.len(), "cada recusa diz uma coisa");
    }

    #[test]
    fn o_resto_cai_na_frase_geral_do_tipo_do_erro() {
        let esperado = [
            (recusa(409, "sem_turno_ativo"), "O servidor recusou o pedido (sem_turno_ativo)."),
            (recusa(503, "servidor_encerrando"), "O servidor recusou o pedido (servidor_encerrando)."),
            (ErroApi::Rede("conexão recusada".into()), "Sem resposta do servidor. Confira a rede e tente de novo."),
            (ErroApi::Prazo, "O servidor demorou demais para responder. Tente de novo."),
            (ErroApi::NoCaminho { status: 502 }, "Algo no caminho até o servidor respondeu 502. Tente de novo."),
            (ErroApi::RespostaInvalida, "O servidor respondeu algo fora do contrato."),
            (ErroApi::IdInvalido, "Este item tem um identificador que o app não reconhece."),
            (ErroApi::NaoAutenticado, "O servidor não reconhece mais este computador."),
        ];
        for (erro, frase) in esperado {
            assert_eq!(mensagem_da_recusa(&erro), frase, "{erro:?}");
        }
        // O detalhe da falha de rede não vai para a tela.
        assert!(!mensagem_da_recusa(&ErroApi::Rede("conexão recusada".into())).contains("recusada"));
    }

    // --- A tarefa aberta, as arquivadas e a linha da conversa do bot ---------------------------

    fn passagem(seq: u64, para: ColunaDaTarefa, causa: &str) -> PassagemDaTarefa {
        PassagemDaTarefa {
            id: format!("passagem{seq:08}"),
            tarefa_id: id_da_tarefa(1),
            seq,
            de: None,
            para,
            causa: causa.into(),
            mensagem_id: None,
            nota: None,
            criada_em: seq,
        }
    }

    #[test]
    fn a_linha_do_historico_diz_a_coluna_e_a_causa() {
        let linhas = [
            (passagem(1, Backlog, "criada"), "Backlog · criada"),
            (passagem(2, Pronta, "pessoa"), "Pronta · movida pela pessoa"),
            (passagem(3, Rodando, "fila"), "Rodando · chamada pela fila"),
            (passagem(4, Falhou, "turno_parado"), "Falhou · parada pela pessoa"),
            (passagem(5, Concluida, "turno_completo"), "Concluída · o bot terminou"),
            (passagem(6, Revisao, "causa_do_futuro"), "Revisão · causa_do_futuro"),
        ];
        for (passagem, linha) in linhas {
            assert_eq!(linha_da_passagem(&passagem), linha);
        }
    }

    #[test]
    fn os_dados_da_tarefa_aberta_dizem_a_prioridade_as_tentativas_e_o_fim_da_ultima() {
        assert_eq!(dados_da_tarefa(&tarefa(1, Backlog)), ["Prioridade Normal", "ainda não rodou"]);
        let rodando = Tarefa { prioridade: 3, ..na_tentativa(1, tarefa(2, Rodando)) };
        assert_eq!(dados_da_tarefa(&rodando), ["Prioridade Urgente", "1 tentativa"]);
        let parada = Tarefa { desfecho: Some("parada".into()), ..na_tentativa(2, tarefa(3, Falhou)) };
        assert_eq!(dados_da_tarefa(&parada), ["Prioridade Normal", "2 tentativas", "a última: parada"]);
        let concluida = Tarefa { desfecho: Some("completa".into()), prioridade: 0, ..na_tentativa(1, tarefa(4, Concluida)) };
        assert_eq!(dados_da_tarefa(&concluida), ["Prioridade Baixa", "1 tentativa", "a última: completa"]);
        // De volta à fila, o desfecho da tentativa anterior já não é o estado da tarefa.
        let de_novo = Tarefa { desfecho: Some("parada".into()), ..na_tentativa(1, tarefa(5, Pronta)) };
        assert_eq!(dados_da_tarefa(&de_novo), ["Prioridade Normal", "1 tentativa"]);
    }

    #[test]
    fn a_lista_de_arquivadas_so_tem_as_arquivadas_da_ultima_para_a_mais_antiga() {
        let em = |quando: u64, tarefa: Tarefa| Tarefa { arquivada_em: Some(quando), ..tarefa };
        let do_servidor = vec![
            tarefa(1, Backlog),
            em(10, tarefa(2, Concluida)),
            em(30, tarefa(3, Falhou)),
            tarefa(4, Rodando),
            em(30, tarefa(5, Concluida)),
            em(20, tarefa(6, Backlog)),
        ];
        let arquivadas = so_as_arquivadas(do_servidor);
        let ids: Vec<&str> = arquivadas.iter().map(|tarefa| tarefa.id.as_str()).collect();
        assert_eq!(ids, [id_da_tarefa(3), id_da_tarefa(5), id_da_tarefa(6), id_da_tarefa(2)]);
        assert_eq!(so_as_arquivadas(vec![tarefa(1, Backlog)]), Vec::new());
    }

    #[test]
    fn a_linha_da_conversa_do_bot_diz_a_tarefa_que_ele_roda_e_se_ela_espera_a_pessoa() {
        assert_eq!(frase_da_tarefa_do_bot(Some("Conferir o site"), false), "Este bot está rodando a tarefa «Conferir o site».");
        assert_eq!(
            frase_da_tarefa_do_bot(Some("Conferir o site"), true),
            "Este bot está rodando a tarefa «Conferir o site» e espera a sua aprovação."
        );
        // A tarefa que o app ainda não conhece não tem título para mostrar.
        assert_eq!(frase_da_tarefa_do_bot(None, false), "Este bot está rodando uma tarefa.");
        assert_eq!(frase_da_tarefa_do_bot(None, true), "Este bot está rodando uma tarefa e espera a sua aprovação.");
    }

    #[test]
    fn a_frase_do_servidor_anterior_fala_do_servidor() {
        assert!(SERVIDOR_ANTERIOR.starts_with("Este servidor ainda não tem ambientes"));
    }

    #[test]
    fn a_tarefa_de_um_servidor_anterior_ao_gasto_e_lida_sem_nada_medido() {
        use crate::contrato::GastoDaTarefa;

        // Um servidor anterior ao campo não o manda: a tarefa é lida, com duração zero e sem custo nem tokens.
        let mut sem_o_campo = serde_json::to_value(tarefa(1, Backlog)).expect("a tarefa em JSON");
        assert!(sem_o_campo.as_object_mut().expect("um objeto").remove("gasto").is_some());
        let lida: Tarefa = serde_json::from_value(sem_o_campo.clone()).expect("a tarefa do servidor anterior");
        assert_eq!(lida, tarefa(1, Backlog));
        assert_eq!(lida.gasto, GastoDaTarefa { duracao_ms: 0, custo_usd: None, tokens_entrada: None, tokens_saida: None });

        // O servidor de agora manda a conta inteira, com o custo em fração.
        sem_o_campo["gasto"] = serde_json::json!({ "duracaoMs": 93000, "custoUsd": 0.4275, "tokensEntrada": 18400, "tokensSaida": 2100 });
        let com_a_conta: Tarefa = serde_json::from_value(sem_o_campo).expect("a tarefa com o gasto");
        assert_eq!(
            com_a_conta.gasto,
            GastoDaTarefa { duracao_ms: 93_000, custo_usd: Some(0.4275), tokens_entrada: Some(18_400), tokens_saida: Some(2100) }
        );
    }
}
