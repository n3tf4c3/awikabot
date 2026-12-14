// Gerado de packages/core/src/index.ts. Não editar à mão.
// Para atualizar: pnpm --filter @awikabot/core contrato
// O teste do core falha enquanto este arquivo estiver diferente do que o contrato diz.

use serde::{Deserialize, Serialize};

/// Versão do contrato entre servidor e clientes.
pub const VERSAO_PROTOCOLO: u64 = 1;
/// Intervalo do sinal de vida do fluxo de eventos, em milissegundos.
pub const INTERVALO_PING_MS: u64 = 15000;
/// Quanto um pedido de aprovação espera pela pessoa, em milissegundos.
pub const ESPERA_APROVACAO_MS: u64 = 900000;
/// O motor do bot que não diz o seu.
pub const MOTOR_PADRAO: &str = "claude-code";

/// Limites que o servidor aplica. O cliente usa os mesmos nos campos.
pub mod limites {
    pub const NOME_DISPOSITIVO: usize = 60;
    pub const NOME_BOT: usize = 60;
    pub const NOME_PROFISSAO: usize = 40;
    pub const SKILL: usize = 4000;
    pub const MEMORIA_BOT: usize = 6000;
    pub const TRECHO_MEMORIA: usize = 600;
    pub const NOME_TEMPLATE: usize = 60;
    pub const NOME_AMBIENTE: usize = 60;
    pub const TEMPLATES: usize = 100;
    pub const AMBIENTES: usize = 200;
    pub const MEMBROS_DO_CANAL: usize = 12;
    pub const ETAPAS_DO_CANAL: usize = 4;
    pub const PEDIDO_DO_CANAL: usize = 4000;
    pub const PREVIA_DO_CANAL: usize = 2000;
    pub const PEDIDOS_POR_CANAL_NA_TELA: usize = 20;
    pub const NOME_FLUXO_DO_CANAL: usize = 60;
    pub const FLUXOS_DO_CANAL: usize = 30;
    pub const TITULO_TAREFA: usize = 120;
    pub const DESCRICAO_TAREFA: usize = 16000;
    pub const PRIORIDADE_MAXIMA: usize = 3;
    pub const TAREFAS_ATIVAS_POR_AMBIENTE: usize = 200;
    pub const ARQUIVADAS_POR_PAGINA: usize = 50;
    pub const INSTRUCOES: usize = 8000;
    pub const MODELO: usize = 80;
    pub const TEXTO: usize = 20000;
    pub const MENSAGENS_POR_PAGINA: usize = 50;
    pub const FERRAMENTA: usize = 100;
    pub const RESUMO_APROVACAO: usize = 4000;
    pub const CHAVE_DE_API: usize = 512;
    pub const NOTA_DA_PASSAGEM: usize = 2000;
    pub const PENDENCIAS_NA_LISTA: usize = 500;
    pub const ROTINAS: usize = 50;
    pub const EXECUCOES_POR_ROTINA: usize = 100;
    pub const FUSO: usize = 64;
    pub const DESTINO_GOOGLE: usize = 240;
    pub const PARAMETROS_GOOGLE: usize = 20;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SaudeStatus {
    #[serde(rename = "ok")]
    Ok,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saude {
    pub status: SaudeStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InfoDoServidor {
    pub versao: String,
    pub protocolo: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Erro {
    pub erro: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dispositivo {
    pub id: String,
    pub nome: String,
    pub criado_em: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RespostaPareamento {
    pub token: String,
    pub dispositivo: Dispositivo,
    pub servidor: InfoDoServidor,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeloSugerido {
    pub id: String,
    pub nome: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EsforcoDoMotor {
    pub id: String,
    pub nome: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MotorDoCatalogoFamilia {
    #[serde(rename = "agente")]
    Agente,
    #[serde(rename = "decisor")]
    Decisor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MotorDoCatalogoPapeis {
    #[serde(rename = "orquestrador")]
    Orquestrador,
    #[serde(rename = "worker")]
    Worker,
    #[serde(rename = "decisao")]
    Decisao,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotorDoCatalogo {
    pub id: String,
    pub nome: String,
    pub familia: MotorDoCatalogoFamilia,
    pub modelos: Vec<ModeloSugerido>,
    pub esforcos: Vec<EsforcoDoMotor>,
    pub papeis: Vec<MotorDoCatalogoPapeis>,
    pub pronto: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub em_prova: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalogo {
    pub motores: Vec<MotorDoCatalogo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModoDeAcesso {
    #[serde(rename = "assinatura")]
    Assinatura,
    #[serde(rename = "chave")]
    Chave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AcessoDoMotorAssinatura {
    #[serde(rename = "conectada")]
    Conectada,
    #[serde(rename = "ausente")]
    Ausente,
    #[serde(rename = "desconhecida")]
    Desconhecida,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AcessoDoMotorEstadoLogin {
    #[serde(rename = "verificando")]
    Verificando,
    #[serde(rename = "usado")]
    Usado,
    #[serde(rename = "recusado")]
    Recusado,
    #[serde(rename = "indisponivel")]
    Indisponivel,
    #[serde(rename = "expirando")]
    Expirando,
    #[serde(rename = "vencido")]
    Vencido,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcessoDoMotor {
    pub motor: String,
    pub nome: String,
    pub pronto: bool,
    pub modo: ModoDeAcesso,
    pub chave_guardada: bool,
    pub assinatura: AcessoDoMotorAssinatura,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estado_login: Option<AcessoDoMotorEstadoLogin>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaAcessos {
    pub acessos: Vec<AcessoDoMotor>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profissao {
    pub funcao: String,
    pub titulo: String,
    pub skill: String,
    pub ferramentas: String,
    pub emblema: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Biblioteca {
    pub profissoes: Vec<Profissao>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Especialidade {
    pub funcao: String,
    pub titulo: String,
    pub emblema: String,
    pub versao: u64,
    pub proxima: String,
}

fn padrao_bot_motor() -> String {
    "claude-code".to_owned()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub especialidade: Option<Especialidade>,
    pub id: String,
    pub nome: String,
    pub instrucoes: String,
    pub modelo: Option<String>,
    #[serde(default = "padrao_bot_motor")]
    pub motor: String,
    #[serde(default)]
    pub esforco: Option<String>,
    #[serde(default)]
    pub cor: Option<String>,
    #[serde(default)]
    pub acesso: Option<ModoDeAcesso>,
    pub criado_em: u64,
    pub atualizado_em: u64,
    pub turno_ativo: bool,
    #[serde(default)]
    pub tarefa_ativa: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servicos_google: Option<Vec<ServicoGoogle>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaBots {
    pub bots: Vec<Bot>,
}

fn padrao_template_revisao() -> String {
    "nenhuma".to_owned()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: String,
    pub nome: String,
    pub instrucoes: String,
    #[serde(default = "padrao_template_revisao")]
    pub revisao: String,
    #[serde(default)]
    pub revisor_bot_id: Option<String>,
    #[serde(default)]
    pub revisor_template_id: Option<String>,
    pub criado_em: u64,
    pub atualizado_em: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaTemplates {
    pub templates: Vec<Template>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MensagemPapel {
    #[serde(rename = "usuario")]
    Usuario,
    #[serde(rename = "bot")]
    Bot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MensagemEstado {
    #[serde(rename = "completa")]
    Completa,
    #[serde(rename = "em_andamento")]
    EmAndamento,
    #[serde(rename = "parada")]
    Parada,
    #[serde(rename = "falhou")]
    Falhou,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mensagem {
    pub id: String,
    pub bot_id: String,
    pub seq: u64,
    pub papel: MensagemPapel,
    pub texto: String,
    pub estado: MensagemEstado,
    pub criada_em: u64,
    #[serde(default)]
    pub tarefa_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaMensagens {
    pub mensagens: Vec<Mensagem>,
    pub tem_mais: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aprovacoes: Option<Vec<Aprovacao>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RespostaTurno {
    pub usuario: Mensagem,
    pub bot: Mensagem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AprovacaoEstado {
    #[serde(rename = "pendente")]
    Pendente,
    #[serde(rename = "aprovada")]
    Aprovada,
    #[serde(rename = "negada")]
    Negada,
    #[serde(rename = "expirada")]
    Expirada,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Aprovacao {
    pub id: String,
    pub bot_id: String,
    pub mensagem_id: String,
    pub ferramenta: String,
    pub resumo: String,
    pub estado: AprovacaoEstado,
    pub criada_em: u64,
    pub resolvida_em: Option<u64>,
    #[serde(default)]
    pub tarefa_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaAprovacoes {
    pub aprovacoes: Vec<Aprovacao>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ambiente {
    pub id: String,
    pub nome: String,
    pub criado_em: u64,
    pub atualizado_em: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaAmbientes {
    pub ambientes: Vec<Ambiente>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FluxoDoCanal {
    pub id: String,
    pub nome: String,
    pub ordem: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EtapaDoCanal {
    pub tarefa_id: String,
    pub bot_id: String,
    pub coluna: String,
    pub tentativa: u64,
    pub resposta: Option<String>,
    pub desfecho: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PedidoDoCanal {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revisao_privada: Option<bool>,
    pub id: String,
    pub texto: String,
    pub ordem: Vec<String>,
    pub parado: bool,
    pub pode_parar: bool,
    pub bloqueio: Option<String>,
    pub etapas: Vec<EtapaDoCanal>,
    pub criado_em: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Canal {
    pub membros: Vec<String>,
    pub lider_id: Option<String>,
    pub fluxos: Vec<FluxoDoCanal>,
    pub pedidos: Vec<PedidoDoCanal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SugestaoDoCanal {
    pub ordem: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColunaDaTarefa {
    #[serde(rename = "backlog")]
    Backlog,
    #[serde(rename = "pronta")]
    Pronta,
    #[serde(rename = "rodando")]
    Rodando,
    #[serde(rename = "revisao")]
    Revisao,
    #[serde(rename = "falhou")]
    Falhou,
    #[serde(rename = "concluida")]
    Concluida,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GastoDaTarefa {
    pub duracao_ms: u64,
    pub custo_usd: Option<f64>,
    pub tokens_entrada: Option<u64>,
    pub tokens_saida: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrigemDoCanal {
    pub pedido_id: String,
    pub etapa: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub de_rotina: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tarefa {
    #[serde(default)]
    pub canal: Option<OrigemDoCanal>,
    pub id: String,
    pub ambiente_id: String,
    pub bot_id: String,
    pub template_id: Option<String>,
    pub titulo: String,
    pub descricao: String,
    pub prioridade: u64,
    pub coluna: ColunaDaTarefa,
    pub desfecho: Option<String>,
    pub tentativas: u64,
    #[serde(default)]
    pub gasto: GastoDaTarefa,
    pub pronta_em: Option<u64>,
    pub arquivada_em: Option<u64>,
    pub criada_em: u64,
    pub atualizada_em: u64,
    #[serde(default)]
    pub rotina_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaTarefas {
    pub tarefas: Vec<Tarefa>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaTarefasArquivadas {
    pub tarefas: Vec<Tarefa>,
    pub tem_mais: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassagemDaTarefa {
    pub id: String,
    pub tarefa_id: String,
    pub seq: u64,
    pub de: Option<ColunaDaTarefa>,
    pub para: ColunaDaTarefa,
    pub causa: String,
    pub mensagem_id: Option<String>,
    #[serde(default)]
    pub nota: Option<String>,
    pub criada_em: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaPassagens {
    pub passagens: Vec<PassagemDaTarefa>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Esteira {
    pub andando: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pendencia {
    pub tipo: String,
    pub desde: u64,
    pub bot_id: Option<String>,
    pub tarefa_id: Option<String>,
    pub ambiente_id: Option<String>,
    pub aprovacao_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaPendencias {
    pub pendencias: Vec<Pendencia>,
    pub tem_mais: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rotina {
    pub id: String,
    pub ambiente_id: String,
    pub bot_id: String,
    pub template_id: Option<String>,
    pub titulo: String,
    pub descricao: String,
    pub prioridade: u64,
    pub frequencia: String,
    pub hora: u64,
    pub minuto: u64,
    pub dia_da_semana: Option<u64>,
    pub fuso: String,
    pub ligada: bool,
    pub proximo_disparo: Option<u64>,
    pub criada_em: u64,
    pub atualizada_em: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaRotinas {
    pub rotinas: Vec<Rotina>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecucaoDeRotina {
    pub id: String,
    pub rotina_id: String,
    pub momento: u64,
    pub origem: String,
    pub resultado: String,
    pub causa: Option<String>,
    pub tarefa_id: Option<String>,
    pub criada_em: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaExecucoes {
    pub execucoes: Vec<ExecucaoDeRotina>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ServicoGoogle {
    #[serde(rename = "gmail")]
    Gmail,
    #[serde(rename = "calendar")]
    Calendar,
    #[serde(rename = "drive")]
    Drive,
    #[serde(rename = "docs")]
    Docs,
    #[serde(rename = "slides")]
    Slides,
    #[serde(rename = "sheets")]
    Sheets,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EstadoServicoGoogle {
    pub servico: ServicoGoogle,
    pub nome: String,
    pub leitura_concedida: bool,
    pub escrita_concedida: bool,
    pub escopo_leitura: String,
    pub escopo_escrita: String,
    pub descricao_leitura: String,
    pub descricao_escrita: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegracaoGoogle {
    pub conectada: bool,
    pub oauth_configurado: bool,
    pub versao_conexao: u64,
    pub conta_rotulo: Option<String>,
    pub conectada_em: Option<u64>,
    pub servicos_conectados: u64,
    pub servicos: Vec<EstadoServicoGoogle>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RespostaInicioOAuthGoogle {
    pub url_autorizacao: String,
    pub estado: String,
    pub escopos_solicitados: Vec<String>,
    pub expira_em: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesconexaoGoogle {
    pub desconectada: bool,
    pub revogacao_remota: bool,
    pub aprovacoes_expiradas: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissaoGoogleDoBot {
    pub servico: ServicoGoogle,
    pub leitura: bool,
    pub escrita: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissoesGoogleDoBot {
    pub bot_id: String,
    pub permissoes: Vec<PermissaoGoogleDoBot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AprovacaoGoogleEstado {
    #[serde(rename = "pendente")]
    Pendente,
    #[serde(rename = "aprovada")]
    Aprovada,
    #[serde(rename = "negada")]
    Negada,
    #[serde(rename = "consumida")]
    Consumida,
    #[serde(rename = "expirada")]
    Expirada,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AprovacaoGoogle {
    pub id: String,
    pub bot_id: String,
    pub versao_conexao: u64,
    pub servico: ServicoGoogle,
    pub operacao: String,
    pub destino: String,
    pub resumo: String,
    pub estado: AprovacaoGoogleEstado,
    pub criada_em: u64,
    pub expira_em: u64,
    pub resolvida_em: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListaAprovacoesGoogle {
    pub aprovacoes: Vec<AprovacaoGoogle>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResultadoOperacaoGoogleEstado {
    #[serde(rename = "executada")]
    Executada,
    #[serde(rename = "aguardando_aprovacao")]
    AguardandoAprovacao,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultadoOperacaoGoogle {
    pub estado: ResultadoOperacaoGoogleEstado,
    pub resumo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aprovacao: Option<AprovacaoGoogle>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo")]
pub enum Evento {
    #[serde(rename = "turno_iniciado", rename_all = "camelCase")]
    TurnoIniciado {
        bot_id: String,
        mensagem_id: String,
    },
    #[serde(rename = "texto", rename_all = "camelCase")]
    Texto {
        bot_id: String,
        mensagem_id: String,
        posicao: u64,
        trecho: String,
    },
    #[serde(rename = "turno_terminado", rename_all = "camelCase")]
    TurnoTerminado {
        bot_id: String,
        mensagem: Mensagem,
    },
    #[serde(rename = "bot_salvo", rename_all = "camelCase")]
    BotSalvo {
        bot: Bot,
    },
    #[serde(rename = "aprovacao_pedida", rename_all = "camelCase")]
    AprovacaoPedida {
        aprovacao: Aprovacao,
    },
    #[serde(rename = "aprovacao_resolvida", rename_all = "camelCase")]
    AprovacaoResolvida {
        aprovacao: Aprovacao,
    },
    #[serde(rename = "google_aprovacao_pedida", rename_all = "camelCase")]
    GoogleAprovacaoPedida {
        aprovacao: AprovacaoGoogle,
    },
    #[serde(rename = "google_aprovacao_resolvida", rename_all = "camelCase")]
    GoogleAprovacaoResolvida {
        aprovacao: AprovacaoGoogle,
    },
    #[serde(rename = "template_salvo", rename_all = "camelCase")]
    TemplateSalvo {
        template: Template,
    },
    #[serde(rename = "template_apagado", rename_all = "camelCase")]
    TemplateApagado {
        template_id: String,
    },
    #[serde(rename = "ambiente_salvo", rename_all = "camelCase")]
    AmbienteSalvo {
        ambiente: Ambiente,
    },
    #[serde(rename = "ambiente_apagado", rename_all = "camelCase")]
    AmbienteApagado {
        ambiente_id: String,
    },
    #[serde(rename = "tarefa_salva", rename_all = "camelCase")]
    TarefaSalva {
        tarefa: Tarefa,
    },
    #[serde(rename = "tarefa_turno_iniciado", rename_all = "camelCase")]
    TarefaTurnoIniciado {
        tarefa_id: String,
        bot_id: String,
        mensagem_id: String,
    },
    #[serde(rename = "tarefa_texto", rename_all = "camelCase")]
    TarefaTexto {
        tarefa_id: String,
        mensagem_id: String,
        posicao: u64,
        trecho: String,
    },
    #[serde(rename = "tarefa_turno_terminado", rename_all = "camelCase")]
    TarefaTurnoTerminado {
        tarefa_id: String,
        mensagem: Mensagem,
    },
    #[serde(rename = "esteira_mudou", rename_all = "camelCase")]
    EsteiraMudou {
        andando: bool,
    },
    #[serde(rename = "rotina_salva", rename_all = "camelCase")]
    RotinaSalva {
        rotina: Rotina,
    },
    #[serde(rename = "rotina_apagada", rename_all = "camelCase")]
    RotinaApagada {
        rotina_id: String,
    },
    #[serde(rename = "ressincronizar")]
    Ressincronizar,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PedidoPareamento {
    pub codigo: String,
    pub nome: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CorDeBot {
    #[serde(rename = "menta")]
    Menta,
    #[serde(rename = "coral")]
    Coral,
    #[serde(rename = "ambar")]
    Ambar,
    #[serde(rename = "lavanda")]
    Lavanda,
    #[serde(rename = "ceu")]
    Ceu,
    #[serde(rename = "rosa")]
    Rosa,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfilProfissional {
    pub funcao: String,
    pub titulo: String,
    pub skill: String,
    pub proxima: String,
    pub versao: u64,
    pub memoria: String,
}

/// Leva um segredo: o texto de depuração diz os campos e nunca o valor deles.
impl std::fmt::Debug for PerfilProfissional {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PerfilProfissional").field("funcao", &format_args!("<oculto>")).field("titulo", &format_args!("<oculto>")).field("skill", &format_args!("<oculto>")).field("proxima", &format_args!("<oculto>")).field("versao", &format_args!("<oculto>")).field("memoria", &format_args!("<oculto>")).finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Delegacao {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inicio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub funcao: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrechoMemoria {
    pub origem: String,
    pub destino: String,
    pub versao: u64,
    pub linha: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotEntrada {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perfil: Option<PerfilProfissional>,
    pub nome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrucoes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modelo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub esforco: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cor: Option<CorDeBot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acesso: Option<ModoDeAcesso>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotEdicao {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perfil: Option<PerfilProfissional>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrucoes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::opcional_nulo")]
    pub modelo: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::opcional_nulo")]
    pub esforco: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::opcional_nulo")]
    pub cor: Option<Option<CorDeBot>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::opcional_nulo")]
    pub acesso: Option<Option<ModoDeAcesso>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RevisaoDeTemplate {
    #[serde(rename = "nenhuma")]
    Nenhuma,
    #[serde(rename = "juiz")]
    Juiz,
    #[serde(rename = "bot")]
    Bot,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateEntrada {
    pub nome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrucoes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revisao: Option<RevisaoDeTemplate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revisor_bot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revisor_template_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateEdicao {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrucoes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revisao: Option<RevisaoDeTemplate>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::opcional_nulo")]
    pub revisor_bot_id: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::opcional_nulo")]
    pub revisor_template_id: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AmbienteEntrada {
    pub nome: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AmbienteEdicao {
    pub nome: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfiguracaoDoCanal {
    pub membros: Vec<String>,
    pub lider_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvioAoCanal {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub funcao_inicial: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compartilhar: Option<TrechoMemoria>,
    pub chave: String,
    pub texto: String,
    pub ordem: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepasseDoCanal {
    pub pedido_id: String,
    pub tarefa_id: String,
    pub bot_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NovoFluxoDoCanal {
    pub pedido_id: String,
    pub tarefa_id: String,
    pub nome: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParadaDoCanal {
    pub pedido_id: String,
    pub tarefa_id: String,
    pub tentativa: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsultaAoLider {
    pub texto: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TarefaEntrada {
    pub bot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_id: Option<String>,
    pub titulo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descricao: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prioridade: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TarefaEdicao {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titulo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descricao: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prioridade: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::opcional_nulo")]
    pub template_id: Option<Option<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MovimentoDaTarefaPara {
    #[serde(rename = "backlog")]
    Backlog,
    #[serde(rename = "pronta")]
    Pronta,
    #[serde(rename = "concluida")]
    Concluida,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovimentoDaTarefa {
    pub para: MovimentoDaTarefaPara,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tentativa: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParadaDaTarefa {
    pub tentativa: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FrequenciaDeRotina {
    #[serde(rename = "de_hora_em_hora")]
    DeHoraEmHora,
    #[serde(rename = "todo_dia")]
    TodoDia,
    #[serde(rename = "dias_uteis")]
    DiasUteis,
    #[serde(rename = "toda_semana")]
    TodaSemana,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RotinaEntrada {
    pub ambiente_id: String,
    pub bot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_id: Option<String>,
    pub titulo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descricao: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prioridade: Option<u64>,
    pub frequencia: FrequenciaDeRotina,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hora: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minuto: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dia_da_semana: Option<u64>,
    pub fuso: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RotinaEdicao {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambiente_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::opcional_nulo")]
    pub template_id: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titulo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descricao: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prioridade: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequencia: Option<FrequenciaDeRotina>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hora: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minuto: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::opcional_nulo")]
    pub dia_da_semana: Option<Option<u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuso: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ligada: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PedidoTurno {
    pub texto: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DecisaoAprovacaoDecisao {
    #[serde(rename = "aprovar")]
    Aprovar,
    #[serde(rename = "negar")]
    Negar,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisaoAprovacao {
    pub decisao: DecisaoAprovacaoDecisao,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AvisoDoDispositivo {
    pub endereco: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EscolhaDeAcesso {
    pub modo: ModoDeAcesso,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChaveDoMotor {
    pub chave: String,
}

/// Leva um segredo: o texto de depuração diz os campos e nunca o valor deles.
impl std::fmt::Debug for ChaveDoMotor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChaveDoMotor").field("chave", &format_args!("<oculto>")).finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SolicitacaoServicoGoogle {
    pub servico: ServicoGoogle,
    pub leitura: bool,
    pub escrita: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InicioOAuthGoogle {
    pub servicos: Vec<SolicitacaoServicoGoogle>,
    pub redirect_uri: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConclusaoOAuthGoogle {
    pub codigo: String,
    pub estado: String,
}

/// Leva um segredo: o texto de depuração diz os campos e nunca o valor deles.
impl std::fmt::Debug for ConclusaoOAuthGoogle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConclusaoOAuthGoogle").field("codigo", &format_args!("<oculto>")).field("estado", &format_args!("<oculto>")).finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AtualizarPermissoesGoogleDoBot {
    pub permissoes: Vec<SolicitacaoServicoGoogle>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParametroGoogle {
    pub chave: String,
    pub valor: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OperacaoGoogleModo {
    #[serde(rename = "leitura")]
    Leitura,
    #[serde(rename = "escrita")]
    Escrita,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperacaoGoogle {
    pub servico: ServicoGoogle,
    pub modo: OperacaoGoogleModo,
    pub operacao: String,
    pub destino: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumo_acao: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aprovacao_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parametros: Option<Vec<ParametroGoogle>>,
}
