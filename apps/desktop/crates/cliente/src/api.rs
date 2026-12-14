//! Pedidos HTTP ao servidor. Bloqueiam a thread de quem chama: a interface os roda em segundo plano.

use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body, http};

use crate::contrato::{
    AcessoDoMotor, Ambiente, AmbienteEdicao, AmbienteEntrada, Aprovacao, Bot, BotEdicao, BotEntrada, Catalogo, ChaveDoMotor,
    DecisaoAprovacao, Erro, EscolhaDeAcesso, Esteira, ExecucaoDeRotina, ListaAcessos, ListaAmbientes, ListaAprovacoes, ListaBots,
    ListaExecucoes, ListaMensagens, ListaPassagens, ListaPendencias, ListaRotinas, ListaTarefas, ListaTarefasArquivadas, ListaTemplates,
    ModoDeAcesso, MovimentoDaTarefa, MovimentoDaTarefaPara, ParadaDaTarefa, PedidoPareamento, PedidoTurno, RespostaPareamento,
    RespostaTurno, Rotina, RotinaEdicao, RotinaEntrada, Saude, Tarefa, TarefaEdicao, TarefaEntrada, Template, TemplateEdicao,
    TemplateEntrada,
};
use crate::formulario_bot::motor_valido;

mod canal;
mod google;

/// Quanto o pedido que guarda a chave de um motor pode levar. Para o Codex, o servidor roda o
/// `codex login` antes de responder, e dá a ele até 30 segundos.
const PRAZO_DE_GUARDAR_A_CHAVE: Duration = Duration::from_secs(45);

/// Código que o servidor manda quando recusa o token do aparelho.
const NAO_AUTENTICADO: &str = "nao_autenticado";

/// O que o aparelho guarda depois de pareado: onde o servidor está e o token dele.
#[derive(Clone, PartialEq, Eq)]
pub struct Credencial {
    pub servidor: String,
    pub token: String,
}

// O token nunca aparece numa mensagem de depuração.
impl std::fmt::Debug for Credencial {
    fn fmt(&self, saida: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        saida.debug_struct("Credencial").field("servidor", &self.servidor).field("token", &"(oculto)").finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErroApi {
    /// O servidor recusou o token: 401 com `nao_autenticado` no corpo. Só este erro desfaz o pareamento.
    NaoAutenticado,
    /// Resposta de erro do servidor, com o código do contrato.
    Servidor { status: u16, codigo: String },
    /// Status de erro com corpo fora do contrato: veio de um proxy ou do túnel, não do servidor.
    NoCaminho { status: u16 },
    /// Sem resposta: rede, certificado ou redirecionamento.
    Rede(String),
    /// O pedido saiu e a resposta não chegou no prazo: o servidor pode tê-lo atendido ou não.
    Prazo,
    /// Resposta de sucesso que não segue o contrato.
    RespostaInvalida,
    /// Identificador que não tem a forma dos ids do servidor.
    IdInvalido,
}

impl std::fmt::Display for ErroApi {
    fn fmt(&self, saida: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NaoAutenticado => write!(saida, "o servidor não reconhece mais este aparelho"),
            Self::Servidor { status, codigo } => write!(saida, "o servidor respondeu {status} ({codigo})"),
            Self::NoCaminho { status } => write!(saida, "resposta {status} no caminho até o servidor"),
            Self::Rede(motivo) => write!(saida, "sem resposta do servidor: {motivo}"),
            Self::Prazo => write!(saida, "o servidor não respondeu no prazo"),
            Self::RespostaInvalida => write!(saida, "o servidor respondeu algo fora do contrato"),
            Self::IdInvalido => write!(saida, "identificador inválido"),
        }
    }
}

impl std::error::Error for ErroApi {}

/// Os ids do servidor têm 16 letras minúsculas ou dígitos. Nada fora disso entra num caminho.
pub(crate) fn id_valido(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// Cursor de paginação de tarefas arquivadas: `<inteiro>-<id>`, sem zero à esquerda.
pub(crate) fn cursor_de_arquivadas_valido(cursor: &str) -> bool {
    let Some((instante, id)) = cursor.split_once('-') else { return false };
    let instante_ok = !instante.is_empty()
        && (instante == "0" || !instante.starts_with('0'))
        && instante.bytes().all(|byte| byte.is_ascii_digit())
        && instante.parse::<u64>().is_ok();
    instante_ok && id_valido(id)
}

/// A configuração comum dos agentes: status de erro chega como resposta, para o corpo ser lido;
/// redirecionamento é erro; certificado conferido pelo sistema.
pub(crate) fn configurar_agente() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(true)
        .user_agent(concat!("awikabot-desktop/", env!("CARGO_PKG_VERSION")))
        .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
}

/// Lê o corpo de um status de erro e diz quem recusou: o servidor, pelo contrato, ou algo no caminho.
pub(crate) fn erro_do_status(status: u16, corpo: &str) -> ErroApi {
    match serde_json::from_str::<Erro>(corpo) {
        Ok(erro) if status == 401 && erro.erro == NAO_AUTENTICADO => ErroApi::NaoAutenticado,
        Ok(erro) => ErroApi::Servidor { status, codigo: erro.erro },
        Err(_) => ErroApi::NoCaminho { status },
    }
}

type Resposta = Result<http::Response<Body>, ureq::Error>;

/// O prazo estourado fica à parte: quem mandou um pedido que muda algo no servidor não sabe se
/// ele foi atendido.
fn da_rede(erro: ureq::Error) -> ErroApi {
    match erro {
        ureq::Error::Timeout(_) => ErroApi::Prazo,
        outro => ErroApi::Rede(outro.to_string()),
    }
}

fn ler_texto(resposta: Resposta) -> Result<(u16, String), ErroApi> {
    let mut resposta = resposta.map_err(da_rede)?;
    let status = resposta.status().as_u16();
    let corpo = resposta.body_mut().read_to_string().map_err(da_rede)?;
    Ok((status, corpo))
}

fn ler<T: DeserializeOwned>(resposta: Resposta) -> Result<T, ErroApi> {
    let (status, corpo) = ler_texto(resposta)?;
    if !(200..300).contains(&status) {
        return Err(erro_do_status(status, &corpo));
    }
    serde_json::from_str(&corpo).map_err(|_| ErroApi::RespostaInvalida)
}

fn ler_sem_corpo(resposta: Resposta) -> Result<(), ErroApi> {
    let (status, corpo) = ler_texto(resposta)?;
    if (200..300).contains(&status) { Ok(()) } else { Err(erro_do_status(status, &corpo)) }
}

fn portador(credencial: &Credencial) -> String {
    format!("Bearer {}", credencial.token)
}

/// Cliente dos pedidos comuns. Barato de clonar: o agente compartilha as conexões.
#[derive(Clone)]
pub struct Api {
    agente: Agent,
}

impl Default for Api {
    fn default() -> Self {
        Self::new()
    }
}

impl Api {
    pub fn new() -> Self {
        Self::com_prazo(Duration::from_secs(15))
    }

    /// Com outro prazo para cada pedido inteiro. Só os testes usam outro valor.
    pub fn com_prazo(prazo: Duration) -> Self {
        Self { agente: configurar_agente().timeout_global(Some(prazo)).build().new_agent() }
    }

    fn obter<T: DeserializeOwned>(&self, credencial: &Credencial, caminho: &str) -> Result<T, ErroApi> {
        let url = format!("{}{caminho}", credencial.servidor);
        ler(self.agente.get(url).header("accept", "application/json").header("authorization", portador(credencial)).call())
    }

    fn enviar<T: DeserializeOwned>(
        &self,
        servidor: &str,
        token: Option<&str>,
        caminho: &str,
        corpo: &impl Serialize,
    ) -> Result<T, ErroApi> {
        let mut pedido = self.agente.post(format!("{servidor}{caminho}")).header("accept", "application/json");
        if let Some(token) = token {
            pedido = pedido.header("authorization", format!("Bearer {token}"));
        }
        ler(pedido.send_json(corpo))
    }

    /// `PATCH` com corpo: só os campos presentes mudam.
    fn alterar<T: DeserializeOwned>(&self, credencial: &Credencial, caminho: &str, corpo: &impl Serialize) -> Result<T, ErroApi> {
        let url = format!("{}{caminho}", credencial.servidor);
        ler(self.agente.patch(url).header("accept", "application/json").header("authorization", portador(credencial)).send_json(corpo))
    }

    /// `POST` sem corpo, com resposta do contrato.
    fn pedir<T: DeserializeOwned>(&self, credencial: &Credencial, caminho: &str) -> Result<T, ErroApi> {
        let url = format!("{}{caminho}", credencial.servidor);
        ler(self.agente.post(url).header("accept", "application/json").header("authorization", portador(credencial)).send_empty())
    }

    /// `GET /healthz`: não pede token e só diz se o servidor está de pé.
    pub fn saude(&self, servidor: &str) -> Result<Saude, ErroApi> {
        ler(self.agente.get(format!("{servidor}/healthz")).header("accept", "application/json").call())
    }

    /// Troca o código de uso único pelo token deste aparelho. O código vai como a pessoa digitou.
    pub fn parear(&self, servidor: &str, pedido: &PedidoPareamento) -> Result<RespostaPareamento, ErroApi> {
        self.enviar(servidor, None, "/v1/parear", pedido)
    }

    /// "Desparear": o aparelho invalida o próprio token no servidor.
    pub fn revogar_dispositivo(&self, credencial: &Credencial) -> Result<(), ErroApi> {
        let url = format!("{}/v1/dispositivo", credencial.servidor);
        ler_sem_corpo(self.agente.delete(url).header("authorization", portador(credencial)).call())
    }

    pub fn listar_bots(&self, credencial: &Credencial) -> Result<ListaBots, ErroApi> {
        self.obter(credencial, "/v1/bots")
    }

    /// Os motores, modelos e esforços que o servidor conhece, para as listas do formulário. Um
    /// servidor anterior à rota responde 404.
    pub fn catalogo(&self, credencial: &Credencial) -> Result<Catalogo, ErroApi> {
        self.obter(credencial, "/v1/catalogo")
    }

    pub fn criar_bot(&self, credencial: &Credencial, entrada: &BotEntrada) -> Result<Bot, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), "/v1/bots", entrada)
    }

    /// `PATCH /v1/bots/:id`: só os campos presentes mudam. Modelo `Some(None)` vai como `null` e
    /// quer dizer "voltar ao padrão do motor".
    pub fn editar_bot(&self, credencial: &Credencial, bot_id: &str, edicao: &BotEdicao) -> Result<Bot, ErroApi> {
        if !id_valido(bot_id) {
            return Err(ErroApi::IdInvalido);
        }
        let url = format!("{}/v1/bots/{bot_id}", credencial.servidor);
        ler(self.agente.patch(url).header("accept", "application/json").header("authorization", portador(credencial)).send_json(edicao))
    }

    /// A página mais recente da conversa, em ordem crescente.
    pub fn listar_mensagens(&self, credencial: &Credencial, bot_id: &str) -> Result<ListaMensagens, ErroApi> {
        if !id_valido(bot_id) {
            return Err(ErroApi::IdInvalido);
        }
        self.obter(credencial, &format!("/v1/bots/{bot_id}/mensagens"))
    }

    /// A página anterior à mensagem de `seq` igual a `antes`, em ordem crescente: é o cursor que a
    /// conversa dá em `cursor_das_anteriores`. O número é o único texto que entra na consulta.
    pub fn listar_mensagens_anteriores(&self, credencial: &Credencial, bot_id: &str, antes: u64) -> Result<ListaMensagens, ErroApi> {
        if !id_valido(bot_id) {
            return Err(ErroApi::IdInvalido);
        }
        self.obter(credencial, &format!("/v1/bots/{bot_id}/mensagens?antes={antes}"))
    }

    pub fn enviar_turno(&self, credencial: &Credencial, bot_id: &str, pedido: &PedidoTurno) -> Result<RespostaTurno, ErroApi> {
        if !id_valido(bot_id) {
            return Err(ErroApi::IdInvalido);
        }
        self.enviar(&credencial.servidor, Some(&credencial.token), &format!("/v1/bots/{bot_id}/turnos"), pedido)
    }

    /// `POST /v1/bots/:id/turnos/atual/parar`: responde 204 sem corpo; sem turno ativo, 409
    /// `sem_turno_ativo`. A resposta parada chega pelo fluxo, em `turno_terminado`.
    pub fn parar_turno(&self, credencial: &Credencial, bot_id: &str) -> Result<(), ErroApi> {
        if !id_valido(bot_id) {
            return Err(ErroApi::IdInvalido);
        }
        let url = format!("{}/v1/bots/{bot_id}/turnos/atual/parar", credencial.servidor);
        ler_sem_corpo(self.agente.post(url).header("accept", "application/json").header("authorization", portador(credencial)).send_empty())
    }

    /// Os pedidos de aprovação pendentes, de todos os bots, do mais antigo para o mais novo.
    pub fn listar_aprovacoes(&self, credencial: &Credencial) -> Result<ListaAprovacoes, ErroApi> {
        self.obter(credencial, "/v1/aprovacoes")
    }

    /// Aprova ou nega um pedido. Só um aparelho pareado decide; o motor só pede.
    pub fn decidir_aprovacao(&self, credencial: &Credencial, aprovacao_id: &str, decisao: &DecisaoAprovacao) -> Result<Aprovacao, ErroApi> {
        if !id_valido(aprovacao_id) {
            return Err(ErroApi::IdInvalido);
        }
        self.enviar(&credencial.servidor, Some(&credencial.token), &format!("/v1/aprovacoes/{aprovacao_id}"), decisao)
    }

    // --- Acesso dos motores -----------------------------------------------------------------
    //
    // Nenhuma resposta destas rotas traz a chave: todas levam só o acesso, com `chave_guardada`.

    /// `GET /v1/motores/acessos`: o acesso de cada motor de agente, na ordem do catálogo. Um
    /// servidor anterior à rota responde 404 `nao_encontrado`.
    pub fn listar_acessos(&self, credencial: &Credencial) -> Result<ListaAcessos, ErroApi> {
        self.obter(credencial, "/v1/motores/acessos")
    }

    /// `PUT /v1/motores/:id/acesso`: a assinatura ou a chave, para os bots do motor sem acesso próprio.
    /// Sem chave guardada, a chave é recusada com 409 `sem_chave`; no Codex, com um bot dele
    /// respondendo, 409 `motor_em_uso`.
    pub fn escolher_acesso(&self, credencial: &Credencial, motor: &str, modo: ModoDeAcesso) -> Result<AcessoDoMotor, ErroApi> {
        let url = url_do_motor(credencial, motor, "acesso")?;
        ler(self
            .agente
            .put(url)
            .header("accept", "application/json")
            .header("authorization", portador(credencial))
            .send_json(EscolhaDeAcesso { modo }))
    }

    /// `PUT /v1/motores/:id/chave`: guarda a chave, ou troca a guardada. O modo não muda. A chave vai
    /// só no corpo do pedido, nunca no endereço nem num cabeçalho.
    pub fn guardar_chave(&self, credencial: &Credencial, motor: &str, chave: &str) -> Result<AcessoDoMotor, ErroApi> {
        let url = url_do_motor(credencial, motor, "chave")?;
        let corpo = ChaveDoMotor { chave: chave.to_owned() };
        let pedido = self.agente.put(url).config().timeout_global(Some(PRAZO_DE_GUARDAR_A_CHAVE)).build();
        ler(pedido.header("accept", "application/json").header("authorization", portador(credencial)).send_json(corpo))
    }

    /// `DELETE /v1/motores/:id/chave`: se a chave estava em uso, o motor volta à assinatura.
    pub fn apagar_chave(&self, credencial: &Credencial, motor: &str) -> Result<AcessoDoMotor, ErroApi> {
        let url = url_do_motor(credencial, motor, "chave")?;
        ler(self.agente.delete(url).header("accept", "application/json").header("authorization", portador(credencial)).call())
    }

    // --- Ambientes, tarefas e a esteira -----------------------------------------------------
    //
    // Um servidor anterior à esteira responde 404 `nao_encontrado` a todas estas rotas. Todo id
    // passa por `caminho_com_id` antes de entrar no endereço.

    /// `GET /v1/ambientes`: do mais antigo para o mais novo.
    pub fn listar_ambientes(&self, credencial: &Credencial) -> Result<ListaAmbientes, ErroApi> {
        self.obter(credencial, "/v1/ambientes")
    }

    pub fn criar_ambiente(&self, credencial: &Credencial, entrada: &AmbienteEntrada) -> Result<Ambiente, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), "/v1/ambientes", entrada)
    }

    /// `PATCH /v1/ambientes/:id`: o nome é tudo o que se edita.
    pub fn renomear_ambiente(&self, credencial: &Credencial, ambiente_id: &str, edicao: &AmbienteEdicao) -> Result<Ambiente, ErroApi> {
        self.alterar(credencial, &caminho_com_id("/v1/ambientes/", ambiente_id, "")?, edicao)
    }

    /// `DELETE /v1/ambientes/:id`: responde 204 sem corpo. Com qualquer tarefa, arquivada inclusive,
    /// 409 `ambiente_com_tarefas`.
    pub fn apagar_ambiente(&self, credencial: &Credencial, ambiente_id: &str) -> Result<(), ErroApi> {
        let url = format!("{}{}", credencial.servidor, caminho_com_id("/v1/ambientes/", ambiente_id, "")?);
        ler_sem_corpo(self.agente.delete(url).header("accept", "application/json").header("authorization", portador(credencial)).call())
    }

    /// `GET /v1/ambientes/:id/tarefas`: as tarefas do ambiente. As arquivadas só vêm com
    /// `com_arquivadas`, junto das outras.
    pub fn listar_tarefas(&self, credencial: &Credencial, ambiente_id: &str, com_arquivadas: bool) -> Result<ListaTarefas, ErroApi> {
        let consulta = if com_arquivadas { "/tarefas?arquivadas=1" } else { "/tarefas" };
        self.obter(credencial, &caminho_com_id("/v1/ambientes/", ambiente_id, consulta)?)
    }

    /// `GET /v1/ambientes/:id/tarefas/arquivadas`: página das tarefas arquivadas, da última
    /// arquivada para a mais antiga. `antes` é o cursor `<arquivadaEm>-<id>` da última tarefa da
    /// página anterior. Um servidor anterior à rota responde 404 `nao_encontrado`.
    pub fn listar_tarefas_arquivadas(
        &self,
        credencial: &Credencial,
        ambiente_id: &str,
        antes: Option<&str>,
        limite: Option<u32>,
    ) -> Result<ListaTarefasArquivadas, ErroApi> {
        if let Some(cursor) = antes
            && !cursor_de_arquivadas_valido(cursor)
        {
            return Err(ErroApi::IdInvalido);
        }
        let mut parametros = Vec::new();
        if let Some(cursor) = antes {
            parametros.push(format!("antes={cursor}"));
        }
        if let Some(n) = limite {
            parametros.push(format!("limite={n}"));
        }
        let sufixo =
            if parametros.is_empty() { "/tarefas/arquivadas".to_owned() } else { format!("/tarefas/arquivadas?{}", parametros.join("&")) };
        self.obter(credencial, &caminho_com_id("/v1/ambientes/", ambiente_id, &sufixo)?)
    }

    /// `POST /v1/ambientes/:id/tarefas`: a tarefa nasce no Backlog.
    pub fn criar_tarefa(&self, credencial: &Credencial, ambiente_id: &str, entrada: &TarefaEntrada) -> Result<Tarefa, ErroApi> {
        let caminho = caminho_com_id("/v1/ambientes/", ambiente_id, "/tarefas")?;
        self.enviar(&credencial.servidor, Some(&credencial.token), &caminho, entrada)
    }

    pub fn obter_tarefa(&self, credencial: &Credencial, tarefa_id: &str) -> Result<Tarefa, ErroApi> {
        self.obter(credencial, &caminho_com_id("/v1/tarefas/", tarefa_id, "")?)
    }

    /// `PATCH /v1/tarefas/:id`: só os campos presentes mudam, e `template_id` `Some(None)` vai como
    /// `null`, que tira o template. Rodando, 409 `tarefa_rodando`; trocar o bot depois da primeira
    /// tentativa, 409 `tarefa_ja_rodou`. Mudar o pedido em revisão humana ou depois de concluído,
    /// 409 `pedido_da_entrega_bloqueado`.
    pub fn editar_tarefa(&self, credencial: &Credencial, tarefa_id: &str, edicao: &TarefaEdicao) -> Result<Tarefa, ErroApi> {
        self.alterar(credencial, &caminho_com_id("/v1/tarefas/", tarefa_id, "")?, edicao)
    }

    /// `POST /v1/tarefas/:id/mover`. A resposta é a tarefa lida depois de a fila andar: movida para
    /// Pronta com o bot e o ambiente livres, ela já volta rodando. Movimento que a coluna não
    /// admite, 409 `movimento_invalido`.
    pub fn mover_tarefa(&self, credencial: &Credencial, tarefa_id: &str, para: MovimentoDaTarefaPara) -> Result<Tarefa, ErroApi> {
        self.mover(credencial, tarefa_id, MovimentoDaTarefa { para, tentativa: None })
    }

    pub fn aprovar_entrega(&self, credencial: &Credencial, tarefa_id: &str, tentativa: u64) -> Result<Tarefa, ErroApi> {
        self.mover(credencial, tarefa_id, MovimentoDaTarefa { para: MovimentoDaTarefaPara::Concluida, tentativa: Some(tentativa) })
    }

    fn mover(&self, credencial: &Credencial, tarefa_id: &str, movimento: MovimentoDaTarefa) -> Result<Tarefa, ErroApi> {
        let caminho = caminho_com_id("/v1/tarefas/", tarefa_id, "/mover")?;
        self.enviar(&credencial.servidor, Some(&credencial.token), &caminho, &movimento)
    }

    /// `POST /v1/tarefas/:id/arquivar`: só do Backlog, de Falhou ou de Concluída.
    pub fn arquivar_tarefa(&self, credencial: &Credencial, tarefa_id: &str) -> Result<Tarefa, ErroApi> {
        self.pedir(credencial, &caminho_com_id("/v1/tarefas/", tarefa_id, "/arquivar")?)
    }

    /// `POST /v1/tarefas/:id/parar`: responde 204 sem corpo; sem tentativa em curso, 409
    /// `sem_turno_ativo`. Se outra tentativa já começou, 409 `tentativa_desatualizada`.
    pub fn parar_tarefa(&self, credencial: &Credencial, tarefa_id: &str, tentativa: u64) -> Result<(), ErroApi> {
        let url = format!("{}{}", credencial.servidor, caminho_com_id("/v1/tarefas/", tarefa_id, "/parar")?);
        let pedido = self.agente.post(url).header("accept", "application/json").header("authorization", portador(credencial));
        ler_sem_corpo(pedido.send_json(ParadaDaTarefa { tentativa }))
    }

    /// `GET /v1/tarefas/:id/passagens`: o histórico de colunas, em ordem crescente de `seq`.
    pub fn listar_passagens(&self, credencial: &Credencial, tarefa_id: &str) -> Result<ListaPassagens, ErroApi> {
        self.obter(credencial, &caminho_com_id("/v1/tarefas/", tarefa_id, "/passagens")?)
    }

    /// A página mais recente da conversa da tarefa, igual à de um bot.
    pub fn listar_mensagens_da_tarefa(&self, credencial: &Credencial, tarefa_id: &str) -> Result<ListaMensagens, ErroApi> {
        self.obter(credencial, &caminho_com_id("/v1/tarefas/", tarefa_id, "/mensagens")?)
    }

    /// A página anterior à mensagem de `seq` igual a `antes`, como em `listar_mensagens_anteriores`.
    pub fn listar_mensagens_anteriores_da_tarefa(
        &self,
        credencial: &Credencial,
        tarefa_id: &str,
        antes: u64,
    ) -> Result<ListaMensagens, ErroApi> {
        self.obter(credencial, &caminho_com_id("/v1/tarefas/", tarefa_id, &format!("/mensagens?antes={antes}"))?)
    }

    /// `GET /v1/esteira`: parada, nenhuma tarefa em Pronta começa.
    pub fn esteira(&self, credencial: &Credencial) -> Result<Esteira, ErroApi> {
        self.obter(credencial, "/v1/esteira")
    }

    /// `POST /v1/esteira/retomar`: com a esteira já andando, só olha a fila.
    pub fn retomar_esteira(&self, credencial: &Credencial) -> Result<Esteira, ErroApi> {
        self.pedir(credencial, "/v1/esteira/retomar")
    }

    /// `GET /v1/pendencias`: tudo o que espera a pessoa, só com os ids. Um servidor anterior à
    /// rota responde 404. A janela não a usa: calcula a lista do que já guarda
    /// (`pendencias::lista`); o teste de contrato compara as duas.
    pub fn listar_pendencias(&self, credencial: &Credencial) -> Result<ListaPendencias, ErroApi> {
        self.obter(credencial, "/v1/pendencias")
    }

    /// `GET /v1/templates`: do mais antigo para o mais novo.
    pub fn listar_templates(&self, credencial: &Credencial) -> Result<ListaTemplates, ErroApi> {
        self.obter(credencial, "/v1/templates")
    }

    /// `POST /v1/templates`: o template novo, sem tarefa nenhuma usando.
    pub fn criar_template(&self, credencial: &Credencial, entrada: &TemplateEntrada) -> Result<Template, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), "/v1/templates", entrada)
    }

    /// `PATCH /v1/templates/:id`: só os campos presentes mudam.
    pub fn editar_template(&self, credencial: &Credencial, template_id: &str, edicao: &TemplateEdicao) -> Result<Template, ErroApi> {
        self.alterar(credencial, &caminho_com_id("/v1/templates/", template_id, "")?, edicao)
    }

    /// `DELETE /v1/templates/:id`: responde 204 sem corpo. O template de uma tarefa viva fica: 409
    /// `template_em_uso`.
    pub fn apagar_template(&self, credencial: &Credencial, template_id: &str) -> Result<(), ErroApi> {
        let url = format!("{}{}", credencial.servidor, caminho_com_id("/v1/templates/", template_id, "")?);
        ler_sem_corpo(self.agente.delete(url).header("accept", "application/json").header("authorization", portador(credencial)).call())
    }

    // --- Rotinas ----------------------------------------------------------------------------

    /// `GET /v1/rotinas`: todas as rotinas do servidor. Um servidor anterior às rotinas responde
    /// 404 `nao_encontrado`.
    pub fn listar_rotinas(&self, credencial: &Credencial) -> Result<ListaRotinas, ErroApi> {
        self.obter(credencial, "/v1/rotinas")
    }

    /// `POST /v1/rotinas`: a rotina nova, desligada e sem próximo horário. No teto do servidor, 409
    /// `limite_de_rotinas`.
    pub fn criar_rotina(&self, credencial: &Credencial, entrada: &RotinaEntrada) -> Result<Rotina, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), "/v1/rotinas", entrada)
    }

    /// `PATCH /v1/rotinas/:id`: edita a rotina, ligar e desligar inclusive.
    pub fn editar_rotina(&self, credencial: &Credencial, rotina_id: &str, edicao: &RotinaEdicao) -> Result<Rotina, ErroApi> {
        self.alterar(credencial, &caminho_com_id("/v1/rotinas/", rotina_id, "")?, edicao)
    }

    /// `DELETE /v1/rotinas/:id`: responde 204 sem corpo. O histórico vai junto; as tarefas ficam.
    pub fn apagar_rotina(&self, credencial: &Credencial, rotina_id: &str) -> Result<(), ErroApi> {
        let url = format!("{}{}", credencial.servidor, caminho_com_id("/v1/rotinas/", rotina_id, "")?);
        ler_sem_corpo(self.agente.delete(url).header("accept", "application/json").header("authorization", portador(credencial)).call())
    }

    /// `POST /v1/rotinas/:id/rodar`: o "rodar agora". Responde com a execução, que diz se a tarefa
    /// nasceu ou por que o disparo pulou; vale também com a rotina desligada.
    pub fn rodar_rotina(&self, credencial: &Credencial, rotina_id: &str) -> Result<ExecucaoDeRotina, ErroApi> {
        self.pedir(credencial, &caminho_com_id("/v1/rotinas/", rotina_id, "/rodar")?)
    }

    /// `GET /v1/rotinas/:id/execucoes`: o histórico da rotina, da execução mais nova para a mais
    /// antiga, com as últimas que o servidor guarda.
    pub fn listar_execucoes(&self, credencial: &Credencial, rotina_id: &str) -> Result<ListaExecucoes, ErroApi> {
        self.obter(credencial, &caminho_com_id("/v1/rotinas/", rotina_id, "/execucoes")?)
    }
}

/// O caminho de uma rota com um id no meio. Só um id com a forma dos do servidor entra nele.
fn caminho_com_id(antes: &str, id: &str, depois: &str) -> Result<String, ErroApi> {
    if !id_valido(id) {
        return Err(ErroApi::IdInvalido);
    }
    Ok(format!("{antes}{id}{depois}"))
}

/// O endereço de uma rota de um motor. Só um id com a forma dos do catálogo entra no caminho.
fn url_do_motor(credencial: &Credencial, motor: &str, rota: &str) -> Result<String, ErroApi> {
    if !motor_valido(motor) {
        return Err(ErroApi::IdInvalido);
    }
    Ok(format!("{}/v1/motores/{motor}/{rota}", credencial.servidor))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn so_o_401_do_servidor_desfaz_o_pareamento() {
        assert_eq!(erro_do_status(401, r#"{"erro":"nao_autenticado"}"#), ErroApi::NaoAutenticado);
        // 401 com outro código, ou de outro status, é erro do servidor, não recusa do token.
        assert_eq!(
            erro_do_status(401, r#"{"erro":"codigo_invalido"}"#),
            ErroApi::Servidor { status: 401, codigo: "codigo_invalido".into() }
        );
        assert_eq!(
            erro_do_status(403, r#"{"erro":"nao_autenticado"}"#),
            ErroApi::Servidor { status: 403, codigo: "nao_autenticado".into() }
        );
        // 401 de proxy ou de túnel: corpo que não é do contrato.
        assert_eq!(erro_do_status(401, "<html>Unauthorized</html>"), ErroApi::NoCaminho { status: 401 });
        assert_eq!(erro_do_status(401, ""), ErroApi::NoCaminho { status: 401 });
        assert_eq!(erro_do_status(502, r#"{"mensagem":"bad gateway"}"#), ErroApi::NoCaminho { status: 502 });
    }

    #[test]
    fn so_ids_do_servidor_entram_num_caminho() {
        assert!(id_valido("abcdefgh12345678"));
        for ruim in ["", "abc", "abcdefgh1234567/", "../../../../etc/x", "ABCDEFGH12345678", "abcdefgh123456789"] {
            assert!(!id_valido(ruim), "{ruim}");
        }
    }

    #[test]
    fn resposta_que_nao_chega_no_prazo_e_prazo_e_nao_falha_de_rede() {
        // Um servidor que aceita a conexão, lê o pedido e não responde.
        let escuta = std::net::TcpListener::bind("127.0.0.1:0").expect("porta livre");
        let servidor = format!("http://127.0.0.1:{}", escuta.local_addr().expect("endereço").port());
        let calado = std::thread::spawn(move || {
            let (conexao, _) = escuta.accept().expect("conexão");
            std::thread::sleep(Duration::from_secs(2));
            drop(conexao);
        });
        let credencial = Credencial { servidor, token: "t".repeat(43) };
        let pedido = PedidoTurno { texto: "oi".into() };
        let resposta = Api::com_prazo(Duration::from_millis(300)).enviar_turno(&credencial, "abcdefgh12345678", &pedido);
        assert_eq!(resposta, Err(ErroApi::Prazo));
        calado.join().expect("servidor calado");
    }

    #[test]
    fn ninguem_ouvindo_e_falha_de_rede_e_nao_prazo() {
        let morto = {
            let escuta = std::net::TcpListener::bind("127.0.0.1:0").expect("porta livre");
            format!("http://127.0.0.1:{}", escuta.local_addr().expect("endereço").port())
        };
        let credencial = Credencial { servidor: morto, token: "t".repeat(43) };
        let resposta = Api::com_prazo(Duration::from_secs(5)).listar_bots(&credencial);
        assert!(matches!(resposta, Err(ErroApi::Rede(_))), "{resposta:?}");
    }

    #[test]
    fn so_ids_de_motor_do_catalogo_entram_no_caminho() {
        let credencial = Credencial { servidor: "https://bots.exemplo.com".into(), token: "t".repeat(43) };
        assert_eq!(url_do_motor(&credencial, "claude-code", "chave"), Ok("https://bots.exemplo.com/v1/motores/claude-code/chave".into()));
        for ruim in ["", "Codex", "../dispositivo", "codex/acesso", "codex?x=1", "-codex", &"m".repeat(41)] {
            assert_eq!(url_do_motor(&credencial, ruim, "acesso"), Err(ErroApi::IdInvalido), "{ruim}");
        }
        // Recusado antes de sair: nem a chave chega a ir.
        let api = Api::com_prazo(Duration::from_millis(1));
        assert_eq!(api.guardar_chave(&credencial, "../dispositivo", "sk-ant-12345678"), Err(ErroApi::IdInvalido));
    }

    #[test]
    fn so_ids_do_servidor_entram_nos_caminhos_de_ambiente_e_de_tarefa() {
        assert_eq!(caminho_com_id("/v1/tarefas/", "abcdefgh12345678", "/mover"), Ok("/v1/tarefas/abcdefgh12345678/mover".into()));
        for ruim in ["", "abc", "../dispositivo", "abcdefgh1234567/", "abcdefgh1234567?", "ABCDEFGH12345678", "abcdefgh123456789"] {
            assert_eq!(caminho_com_id("/v1/tarefas/", ruim, ""), Err(ErroApi::IdInvalido), "{ruim}");
        }

        // Cada pedido novo com id recusa antes de sair: ninguém ouve no endereço, e quem tentasse a
        // rede voltaria com outro erro.
        let credencial = Credencial { servidor: "http://127.0.0.1:9".into(), token: "t".repeat(43) };
        let api = Api::com_prazo(Duration::from_millis(1));
        let ruim = "../dispositivo";
        let entrada =
            TarefaEntrada { bot_id: "abcdefgh12345678".into(), template_id: None, titulo: "t".into(), descricao: None, prioridade: None };
        let edicao = TarefaEdicao { titulo: Some("t".into()), descricao: None, prioridade: None, bot_id: None, template_id: None };
        let recusados = [
            ("renomear_ambiente", api.renomear_ambiente(&credencial, ruim, &AmbienteEdicao { nome: "n".into() }).err()),
            ("apagar_ambiente", api.apagar_ambiente(&credencial, ruim).err()),
            ("listar_tarefas", api.listar_tarefas(&credencial, ruim, false).err()),
            ("listar_tarefas com arquivadas", api.listar_tarefas(&credencial, ruim, true).err()),
            ("listar_tarefas_arquivadas", api.listar_tarefas_arquivadas(&credencial, ruim, None, None).err()),
            (
                "listar_tarefas_arquivadas cursor inválido",
                api.listar_tarefas_arquivadas(&credencial, "abcdefgh12345678", Some("10-../etc"), None).err(),
            ),
            (
                "listar_tarefas_arquivadas cursor com zero à esquerda",
                api.listar_tarefas_arquivadas(&credencial, "abcdefgh12345678", Some("01-abcdefgh12345678"), None).err(),
            ),
            ("criar_tarefa", api.criar_tarefa(&credencial, ruim, &entrada).err()),
            ("obter_tarefa", api.obter_tarefa(&credencial, ruim).err()),
            ("editar_tarefa", api.editar_tarefa(&credencial, ruim, &edicao).err()),
            ("mover_tarefa", api.mover_tarefa(&credencial, ruim, MovimentoDaTarefaPara::Pronta).err()),
            ("arquivar_tarefa", api.arquivar_tarefa(&credencial, ruim).err()),
            ("parar_tarefa", api.parar_tarefa(&credencial, ruim, 1).err()),
            ("listar_passagens", api.listar_passagens(&credencial, ruim).err()),
            ("listar_mensagens_da_tarefa", api.listar_mensagens_da_tarefa(&credencial, ruim).err()),
            ("listar_mensagens_anteriores_da_tarefa", api.listar_mensagens_anteriores_da_tarefa(&credencial, ruim, 3).err()),
        ];
        for (pedido, erro) in recusados {
            assert_eq!(erro, Some(ErroApi::IdInvalido), "{pedido}");
        }
    }

    #[test]
    fn so_ids_do_servidor_entram_nos_caminhos_de_template() {
        // Recusado antes de sair: ninguém ouve no endereço.
        let credencial = Credencial { servidor: "http://127.0.0.1:9".into(), token: "t".repeat(43) };
        let api = Api::com_prazo(Duration::from_millis(1));
        let edicao =
            TemplateEdicao { nome: Some("n".into()), instrucoes: None, revisao: None, revisor_bot_id: None, revisor_template_id: None };
        for ruim in ["", "abc", "../dispositivo", "abcdefgh1234567?", "ABCDEFGH12345678"] {
            assert_eq!(api.editar_template(&credencial, ruim, &edicao).err(), Some(ErroApi::IdInvalido), "editar {ruim}");
            assert_eq!(api.apagar_template(&credencial, ruim).err(), Some(ErroApi::IdInvalido), "apagar {ruim}");
        }
    }

    #[test]
    fn a_credencial_nao_mostra_o_token() {
        let credencial = Credencial { servidor: "https://bots.exemplo.com".into(), token: "segredo-do-aparelho".into() };
        assert!(!format!("{credencial:?}").contains("segredo-do-aparelho"));
    }
}
