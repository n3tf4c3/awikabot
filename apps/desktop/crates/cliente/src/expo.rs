//! Integração local. Nenhuma operação aceita um destino, comando ou texto do motor.
//! O item nativo continua sendo o da sessão: desparear apaga os dois de uma vez.
use crate::api::{Credencial, configurar_agente, id_valido};
use crate::sessao::{Cofre, Sessao};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

// A janela é única. Serializa também cartões concorrentes criados pela biblioteca no mesmo processo.
static ESCRITA: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub const PRAZO: Duration = Duration::from_secs(120);
const ENDERECO: &str = "https://api.expo.dev/graphql";
const CONSULTA: &str = "query Estado($id: String!) { app { byId(appId: $id) { id builds(offset: 0, limit: 1) { status } } } }";

#[derive(Serialize, Deserialize)]
struct Item {
    #[serde(flatten)]
    sessao: Sessao,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expo: Option<Conexao>,
}

// Sem Debug. O token nunca faz parte de Sessao, Credencial nem de um pedido ao servidor.
#[derive(Serialize, Deserialize)]
struct Conexao {
    versao: u64,
    projeto: String,
    token: String,
    bot: Option<String>,
    usos: u64,
}

impl Conexao {
    fn marca(&self) -> [u8; 32] {
        Sha256::new().chain_update(self.versao.to_le_bytes()).chain_update(self.token.as_bytes()).finalize().into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erro {
    Cofre,
    Projeto,
    Token,
    Expirou,
    Negado,
    Indisponivel,
    Provedor,
}

impl Erro {
    pub fn aviso(self) -> &'static str {
        match self {
            Self::Cofre => "O cofre não confirmou a operação. Confira a conexão antes de prosseguir.",
            Self::Projeto => "Informe o ID do projeto EAS em formato UUID.",
            Self::Token => "Confira o token de acesso do Expo. Use até 512 caracteres, sem espaços.",
            Self::Expirou => "O cartão expirou. Abra o cofre novamente.",
            Self::Negado => "Sem autorização válida para esta consulta.",
            Self::Indisponivel => "Não foi possível confirmar a compilação. Confira o projeto e a conexão.",
            Self::Provedor => "O Expo recusou o acesso. Confira o token e as permissões no Expo.",
        }
    }
}

fn projeto_valido(id: &str) -> bool {
    id.len() == 36 && id.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
}
fn token_valido(token: &str) -> bool {
    !token.is_empty() && token.len() <= 512 && token.bytes().all(|b| b.is_ascii_graphic())
}

impl Item {
    fn ler(cofre: &dyn Cofre, dono: &Credencial) -> Result<Self, Erro> {
        let valor = cofre.ler().map_err(|_| Erro::Cofre)?.ok_or(Erro::Cofre)?;
        let item: Self = serde_json::from_str(&valor).map_err(|_| Erro::Cofre)?;
        if item.sessao.credencial() != *dono {
            return Err(Erro::Negado);
        }
        Ok(item)
    }

    fn gravar(&self, cofre: &dyn Cofre) -> Result<(), Erro> {
        cofre.gravar(&serde_json::to_string(self).map_err(|_| Erro::Cofre)?).map_err(|_| Erro::Cofre)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Permissao {
    UmaVez,
    AteRevogar,
    Repetir,
}

/// Metadados públicos para o cartão. Só os cliques locais podem mudar a conexão.
pub struct Cartao {
    dono: Credencial,
    bot: String,
    abertura: Instant,
    ativo: Arc<AtomicBool>,
    projeto: Option<String>,
    autorizado: Option<String>,
    usos: u64,
    usado: bool,
    marca: Option<[u8; 32]>,
}

impl Drop for Cartao {
    fn drop(&mut self) {
        self.ativo.store(false, Ordering::Release);
    }
}

impl Cartao {
    pub fn abrir(cofre: &dyn Cofre, dono: &Credencial, bot: &str) -> Result<Self, Erro> {
        if !id_valido(bot) {
            return Err(Erro::Negado);
        }
        let item = Item::ler(cofre, dono)?;
        let mut cartao = Self {
            dono: dono.clone(),
            bot: bot.into(),
            abertura: Instant::now(),
            ativo: Arc::new(AtomicBool::new(true)),
            projeto: None,
            autorizado: None,
            usos: 0,
            usado: false,
            marca: None,
        };
        cartao.atualizar(item.expo);
        Ok(cartao)
    }
    fn atualizar(&mut self, conexao: Option<Conexao>) {
        self.ativo.store(false, Ordering::Release);
        self.ativo = Arc::new(AtomicBool::new(true));
        self.marca = conexao.as_ref().map(Conexao::marca);
        self.usos = conexao.as_ref().map_or(0, |c| c.usos);
        self.autorizado = conexao.as_ref().and_then(|c| c.bot.clone());
        self.projeto = conexao.map(|c| c.projeto);
    }
    pub fn projeto(&self) -> Option<&str> {
        self.projeto.as_deref()
    }
    pub fn autorizado(&self) -> Option<&str> {
        self.autorizado.as_deref()
    }
    pub fn usos(&self) -> u64 {
        self.usos
    }
    pub fn recorrente(&self) -> bool {
        self.autorizado() == Some(&self.bot)
    }
    pub fn expirou(&self) -> bool {
        self.abertura.elapsed() >= PRAZO
    }
    pub fn conectar(&mut self, cofre: &dyn Cofre, projeto: &str, token: &str) -> Result<(), Erro> {
        let _guarda = ESCRITA.lock().map_err(|_| Erro::Cofre)?;
        if self.expirou() {
            return Err(Erro::Expirou);
        }
        if !projeto_valido(projeto) {
            return Err(Erro::Projeto);
        }
        if !token_valido(token) {
            return Err(Erro::Token);
        }
        let mut item = Item::ler(cofre, &self.dono)?;
        if item.expo.is_some() || self.projeto.is_some() {
            return Err(Erro::Negado);
        }
        let versao = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_| Erro::Cofre)?.as_nanos() as u64;
        item.expo = Some(Conexao { versao, projeto: projeto.to_ascii_lowercase(), token: token.into(), bot: None, usos: 0 });
        item.gravar(cofre)?;
        self.atualizar(item.expo);
        Ok(())
    }
    pub fn desconectar(&mut self, cofre: &dyn Cofre) -> Result<(), Erro> {
        self.ativo.store(false, Ordering::Release);
        let _guarda = ESCRITA.lock().map_err(|_| Erro::Cofre)?;
        let mut item = Item::ler(cofre, &self.dono)?;
        if item.expo.as_ref().map(Conexao::marca) != self.marca {
            return Err(Erro::Negado);
        }
        item.expo = None;
        item.gravar(cofre)?;
        self.atualizar(None);
        self.usado = false;
        Ok(())
    }
    /// A interface serializa estas alterações na thread principal. A reserva é
    /// persistida antes de devolver a operação, inclusive se a rede falhar.
    pub fn autorizar(&mut self, cofre: &dyn Cofre, bot: &str, modo: Permissao) -> Result<Consulta, Erro> {
        let _guarda = ESCRITA.lock().map_err(|_| Erro::Cofre)?;
        if self.expirou() {
            return Err(Erro::Expirou);
        }
        if bot != self.bot || self.usado || !self.ativo.load(Ordering::Acquire) {
            return Err(Erro::Negado);
        }
        let mut item = Item::ler(cofre, &self.dono)?;
        let c = item.expo.as_mut().ok_or(Erro::Negado)?;
        let marca = c.marca();
        if Some(marca) != self.marca
            || Some(c.projeto.as_str()) != self.projeto()
            || c.usos != self.usos
            || c.bot != self.autorizado
            || !projeto_valido(&c.projeto)
            || !token_valido(&c.token)
        {
            return Err(Erro::Negado);
        }
        match (modo, c.bot.as_deref()) {
            (Permissao::UmaVez, None) => {}
            (Permissao::AteRevogar, None) => c.bot = Some(self.bot.clone()),
            (Permissao::Repetir, Some(id)) if id == bot => {}
            _ => return Err(Erro::Negado),
        }
        c.usos = c.usos.checked_add(1).ok_or(Erro::Negado)?;
        item.gravar(cofre)?;
        self.atualizar(item.expo);
        self.usado = true;
        Ok(Consulta {
            marca,
            ativo: self.ativo.clone(),
            dono: self.dono.clone(),
            abertura: self.abertura,
            projeto: self.projeto.clone().ok_or(Erro::Negado)?,
            usos: self.usos,
            autoridade: self.autorizado.clone(),
        })
    }
}

/// A operação não é clonável. Ao fechar, revogar ou expirar, descarta a resposta.
pub struct Consulta {
    marca: [u8; 32],
    ativo: Arc<AtomicBool>,
    dono: Credencial,
    abertura: Instant,
    projeto: String,
    usos: u64,
    autoridade: Option<String>,
}
impl Consulta {
    fn conferir(&self, cofre: &dyn Cofre) -> Result<Conexao, Erro> {
        let c = Item::ler(cofre, &self.dono)?.expo.ok_or(Erro::Negado)?;
        if self.abertura.elapsed() >= PRAZO {
            return Err(Erro::Expirou);
        }
        if !self.ativo.load(Ordering::Acquire)
            || c.marca() != self.marca
            || c.projeto != self.projeto
            || c.usos != self.usos
            || c.bot != self.autoridade
            || !token_valido(&c.token)
        {
            return Err(Erro::Negado);
        }
        Ok(c)
    }
    pub fn executar(self, cofre: &dyn Cofre) -> Result<Estado, Erro> {
        self.com_transporte(cofre, consultar)
    }
    #[cfg(feature = "teste-suporte")]
    pub fn executar_simulada(self, cofre: &dyn Cofre) -> Result<Estado, Erro> {
        self.com_transporte(cofre, |c| {
            let resposta = serde_json::json!({"data":{"app":{"byId":{"id": c.projeto,"builds":[{"status":"FINISHED"}]}}}});
            serde_json::to_vec(&resposta).map_err(|_| Erro::Indisponivel)
        })
    }
    fn com_transporte(self, cofre: &dyn Cofre, enviar: impl FnOnce(&Conexao) -> Result<Vec<u8>, Erro>) -> Result<Estado, Erro> {
        let c = self.conferir(cofre)?;
        let corpo = enviar(&c)?;
        if self.conferir(cofre)?.token != c.token {
            return Err(Erro::Negado);
        }
        interpretar(&corpo, &self.projeto)
    }
}

fn consultar(c: &Conexao) -> Result<Vec<u8>, Erro> {
    requisicao(
        c,
        #[cfg(test)]
        ENDERECO,
    )
}

fn requisicao(c: &Conexao, #[cfg(test)] endereco: &str) -> Result<Vec<u8>, Erro> {
    #[cfg(not(test))]
    let endereco = ENDERECO;
    let agente = configurar_agente().timeout_global(Some(Duration::from_secs(15))).build().new_agent();
    let mut resposta = agente
        .post(endereco)
        .header("authorization", format!("Bearer {}", c.token))
        .send_json(serde_json::json!({"query":CONSULTA,"variables":{"id":c.projeto}}))
        .map_err(|_| Erro::Indisponivel)?;
    match resposta.status().as_u16() {
        200 => resposta.body_mut().with_config().limit(16384).read_to_vec().map_err(|_| Erro::Indisponivel),
        401 | 403 => Err(Erro::Provedor),
        _ => Err(Erro::Indisponivel),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Estado {
    Nenhuma,
    Fila,
    Preparando,
    Cancelando,
    Rodando,
    Concluida,
    Falhou,
    Cancelada,
}
impl Estado {
    pub fn mensagem(self) -> &'static str {
        match self {
            Self::Nenhuma => "Expo/EAS · Nenhuma compilação encontrada.",
            Self::Fila => "Expo/EAS · Última compilação na fila.",
            Self::Preparando => "Expo/EAS · Última compilação em preparação.",
            Self::Cancelando => "Expo/EAS · Cancelamento da última compilação em andamento.",
            Self::Rodando => "Expo/EAS · Última compilação em andamento.",
            Self::Concluida => "Expo/EAS · Última compilação concluída.",
            Self::Falhou => "Expo/EAS · Última compilação falhou.",
            Self::Cancelada => "Expo/EAS · Última compilação cancelada.",
        }
    }
}

fn interpretar(corpo: &[u8], projeto: &str) -> Result<Estado, Erro> {
    let v: serde_json::Value = serde_json::from_slice(corpo).map_err(|_| Erro::Indisponivel)?;
    let app = &v["data"]["app"]["byId"];
    // O Expo também recusa acesso com HTTP 200. Só o código estruturado identifica
    // essa recusa. Não usar a mensagem do provedor nem aceitar dados parciais.
    if app.is_null()
        && let Some(erros) = v["errors"].as_array()
        && !erros.is_empty()
        && erros.iter().all(|erro| erro["extensions"]["errorCode"] == "UNAUTHORIZED_ERROR")
    {
        return Err(Erro::Provedor);
    }
    if v.get("errors").is_some() || app["id"].as_str() != Some(projeto) {
        return Err(Erro::Indisponivel);
    }
    let builds = app["builds"].as_array().ok_or(Erro::Indisponivel)?;
    let [build] = builds.as_slice() else { return if builds.is_empty() { Ok(Estado::Nenhuma) } else { Err(Erro::Indisponivel) } };
    match build["status"].as_str() {
        Some("NEW") => Ok(Estado::Preparando),
        Some("IN_QUEUE") => Ok(Estado::Fila),
        Some("PENDING_CANCEL") => Ok(Estado::Cancelando),
        Some("IN_PROGRESS") => Ok(Estado::Rodando),
        Some("FINISHED") => Ok(Estado::Concluida),
        Some("ERRORED") => Ok(Estado::Falhou),
        Some("CANCELED") => Ok(Estado::Cancelada),
        _ => Err(Erro::Indisponivel),
    }
}

#[cfg(test)]
mod testes;
