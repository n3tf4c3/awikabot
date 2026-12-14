//! Estado puro da tela "Integrações Google" no desktop, sem GPUI.
//!
//! Mantém o estado da conexão OAuth, a seleção prévia do que será pedido antes do consentimento,
//! as permissões de leitura e escrita separadas por serviço e por bot (nascendo desligadas) e as
//! aprovações externas pendentes.

use crate::api::ErroApi;
use crate::contrato::{
    AprovacaoGoogle, AtualizarPermissoesGoogleDoBot, DesconexaoGoogle, EstadoServicoGoogle, InicioOAuthGoogle, IntegracaoGoogle,
    ListaAprovacoesGoogle, PermissaoGoogleDoBot, PermissoesGoogleDoBot, RespostaInicioOAuthGoogle, ServicoGoogle, SolicitacaoServicoGoogle,
};

/// Os seis serviços Google em ordem fixa de exibição.
pub const SERVICOS_GOOGLE: [ServicoGoogle; 6] = [
    ServicoGoogle::Gmail,
    ServicoGoogle::Calendar,
    ServicoGoogle::Drive,
    ServicoGoogle::Docs,
    ServicoGoogle::Slides,
    ServicoGoogle::Sheets,
];

/// Mensagem exibida quando o servidor ainda é anterior às rotas de integração Google.
pub const SERVIDOR_ANTERIOR: &str = "Este servidor ainda não suporta a integração com o Google. Atualize o servidor para conectar a conta.";

/// Redirect local padrão para colar o código OAuth no desktop.
pub const REDIRECT_PADRAO_OAUTH: &str = "http://127.0.0.1:43210/awikabot/google/callback";

pub fn nome_do_servico(servico: ServicoGoogle) -> &'static str {
    match servico {
        ServicoGoogle::Gmail => "Gmail",
        ServicoGoogle::Calendar => "Google Agenda",
        ServicoGoogle::Drive => "Google Drive",
        ServicoGoogle::Docs => "Documentos",
        ServicoGoogle::Slides => "Apresentações",
        ServicoGoogle::Sheets => "Planilhas",
    }
}

pub fn nome_curto_do_servico(servico: ServicoGoogle) -> &'static str {
    match servico {
        ServicoGoogle::Gmail => "Gmail",
        ServicoGoogle::Calendar => "Agenda",
        ServicoGoogle::Drive => "Drive",
        ServicoGoogle::Docs => "Docs",
        ServicoGoogle::Slides => "Slides",
        ServicoGoogle::Sheets => "Sheets",
    }
}

/// Texto curto exibido no cabeçalho da conversa do bot quando ele tem serviços Google habilitados.
pub fn resumo_dos_servicos_do_bot(servicos: Option<&[ServicoGoogle]>) -> Option<String> {
    let lista = servicos?;
    if lista.is_empty() {
        return None;
    }
    let nomes: Vec<&str> = lista.iter().copied().map(nome_curto_do_servico).collect();
    Some(format!("Google: {}", nomes.join(", ")))
}

/// Rótulo legível do estado de um serviço na conexão Google atual.
pub fn rotulo_do_servico_na_conta(servico: &EstadoServicoGoogle) -> &'static str {
    match (servico.leitura_concedida, servico.escrita_concedida) {
        (true, true) => "Leitura e escrita concedidas",
        (true, false) => "Somente leitura concedida",
        (false, true) => "Somente escrita concedida",
        (false, false) => "Não concedido",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CargaGoogle {
    Carregando,
    ServidorAnterior,
    Falhou(String),
    Pronta(IntegracaoGoogle),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvisoGoogle {
    pub texto: String,
    pub erro: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemEscopoPrevisto {
    pub servico: ServicoGoogle,
    pub rotulo: String,
    pub escopo: String,
}

#[derive(Debug, Clone)]
pub struct EstadoIntegracaoGoogle {
    carga: CargaGoogle,
    buscando: bool,
    ocupado: bool,
    selecao_oauth: Vec<SolicitacaoServicoGoogle>,
    oauth_em_andamento: Option<RespostaInicioOAuthGoogle>,
    bot_selecionado: Option<String>,
    permissoes_bot: Vec<PermissaoGoogleDoBot>,
    carregando_permissoes: bool,
    salvando_permissoes: bool,
    aprovacoes: Vec<AprovacaoGoogle>,
    aviso: Option<AvisoGoogle>,
}

impl Default for EstadoIntegracaoGoogle {
    fn default() -> Self {
        Self::novo()
    }
}

impl EstadoIntegracaoGoogle {
    pub fn novo() -> Self {
        Self {
            carga: CargaGoogle::Carregando,
            buscando: false,
            ocupado: false,
            // Começa com tudo desligado até a pessoa escolher o que deseja autorizar no OAuth.
            selecao_oauth: SERVICOS_GOOGLE
                .into_iter()
                .map(|servico| SolicitacaoServicoGoogle { servico, leitura: false, escrita: false })
                .collect(),
            oauth_em_andamento: None,
            bot_selecionado: None,
            permissoes_bot: permissoes_desligadas(),
            carregando_permissoes: false,
            salvando_permissoes: false,
            aprovacoes: Vec::new(),
            aviso: None,
        }
    }

    pub fn carga(&self) -> &CargaGoogle {
        &self.carga
    }

    pub fn integracao(&self) -> Option<&IntegracaoGoogle> {
        match &self.carga {
            CargaGoogle::Pronta(estado) => Some(estado),
            _ => None,
        }
    }

    pub fn buscando(&self) -> bool {
        self.buscando
    }

    pub fn ocupado(&self) -> bool {
        self.ocupado
    }

    pub fn selecao_oauth(&self) -> &[SolicitacaoServicoGoogle] {
        &self.selecao_oauth
    }

    pub fn oauth_em_andamento(&self) -> Option<&RespostaInicioOAuthGoogle> {
        self.oauth_em_andamento.as_ref()
    }

    pub fn bot_selecionado(&self) -> Option<&str> {
        self.bot_selecionado.as_deref()
    }

    pub fn permissoes_bot(&self) -> &[PermissaoGoogleDoBot] {
        &self.permissoes_bot
    }

    pub fn carregando_permissoes(&self) -> bool {
        self.carregando_permissoes
    }

    pub fn salvando_permissoes(&self) -> bool {
        self.salvando_permissoes
    }

    pub fn aprovacoes(&self) -> &[AprovacaoGoogle] {
        &self.aprovacoes
    }

    pub fn aviso(&self) -> Option<&AvisoGoogle> {
        self.aviso.as_ref()
    }

    pub fn iniciar_busca(&mut self) -> bool {
        if self.buscando {
            return false;
        }
        self.buscando = true;
        true
    }

    pub fn aplicar_estado(&mut self, resposta: Result<IntegracaoGoogle, ErroApi>) {
        self.buscando = false;
        match resposta {
            Ok(integracao) => {
                self.carga = CargaGoogle::Pronta(integracao);
            }
            Err(ErroApi::Servidor { status: 404, codigo }) if codigo == "nao_encontrado" => {
                self.carga = CargaGoogle::ServidorAnterior;
            }
            Err(erro) => {
                if !matches!(self.carga, CargaGoogle::Pronta(_)) {
                    self.carga = CargaGoogle::Falhou(descrever_erro(&erro));
                } else {
                    self.aviso = Some(AvisoGoogle { texto: descrever_erro(&erro), erro: true });
                }
            }
        }
    }

    /// Alterna um modo (leitura ou escrita) que será pedido no consentimento OAuth.
    pub fn alternar_escopo_oauth(&mut self, servico: ServicoGoogle, escrita: bool) {
        if let Some(item) = self.selecao_oauth.iter_mut().find(|s| s.servico == servico) {
            if escrita {
                item.escrita = !item.escrita;
            } else {
                item.leitura = !item.leitura;
            }
        }
    }

    /// Lista exatamente o que será solicitado ao Google antes de abrir o consentimento OAuth.
    pub fn escopos_previstos(&self) -> Vec<ItemEscopoPrevisto> {
        let Some(integracao) = self.integracao() else { return Vec::new() };
        let mut lista = Vec::new();
        for escolha in &self.selecao_oauth {
            let Some(def) = integracao.servicos.iter().find(|s| s.servico == escolha.servico) else { continue };
            if escolha.leitura {
                lista.push(ItemEscopoPrevisto {
                    servico: escolha.servico,
                    rotulo: format!("{} (leitura): {}", def.nome, def.descricao_leitura),
                    escopo: def.escopo_leitura.clone(),
                });
            }
            if escolha.escrita {
                lista.push(ItemEscopoPrevisto {
                    servico: escolha.servico,
                    rotulo: format!("{} (escrita): {}", def.nome, def.descricao_escrita),
                    escopo: def.escopo_escrita.clone(),
                });
            }
        }
        lista
    }

    /// Monta o pedido de início do OAuth se houver ao menos uma permissão marcada.
    pub fn preparar_inicio_oauth(&mut self, redirect_uri: &str) -> Option<InicioOAuthGoogle> {
        if self.ocupado {
            return None;
        }
        let escolhidos: Vec<SolicitacaoServicoGoogle> = self.selecao_oauth.iter().filter(|s| s.leitura || s.escrita).cloned().collect();
        if escolhidos.is_empty() {
            self.aviso = Some(AvisoGoogle {
                texto: "Selecione ao menos um serviço (leitura ou escrita) antes de iniciar o OAuth.".into(),
                erro: true,
            });
            return None;
        }
        self.ocupado = true;
        self.aviso = None;
        Some(InicioOAuthGoogle { servicos: escolhidos, redirect_uri: redirect_uri.to_owned() })
    }

    pub fn aplicar_inicio_oauth(&mut self, resposta: Result<RespostaInicioOAuthGoogle, ErroApi>) {
        self.ocupado = false;
        match resposta {
            Ok(dados) => {
                self.oauth_em_andamento = Some(dados);
                self.aviso = Some(AvisoGoogle {
                    texto: "Autorização iniciada. Conclua o consentimento no navegador e cole o código abaixo.".into(),
                    erro: false,
                });
            }
            Err(erro) => {
                self.aviso = Some(AvisoGoogle { texto: descrever_erro(&erro), erro: true });
            }
        }
    }

    pub fn cancelar_oauth(&mut self) {
        self.oauth_em_andamento = None;
    }

    pub fn iniciar_conclusao_oauth(&mut self, codigo: &str) -> Option<(String, String)> {
        if self.ocupado {
            return None;
        }
        let estado = self.oauth_em_andamento.as_ref()?.estado.clone();
        let codigo = codigo.trim();
        if codigo.len() < 4 {
            self.aviso = Some(AvisoGoogle { texto: "Cole o código retornado pelo Google para concluir a conexão.".into(), erro: true });
            return None;
        }
        self.ocupado = true;
        self.aviso = None;
        Some((codigo.to_owned(), estado))
    }

    pub fn aplicar_conclusao_oauth(&mut self, resposta: Result<IntegracaoGoogle, ErroApi>) {
        self.ocupado = false;
        match resposta {
            Ok(integracao) => {
                let conectados = integracao.servicos_conectados;
                self.oauth_em_andamento = None;
                self.carga = CargaGoogle::Pronta(integracao);
                self.aviso =
                    Some(AvisoGoogle { texto: format!("Conta Google conectada ({conectados} de 6 serviços ativos)."), erro: false });
            }
            Err(erro) => {
                self.aviso = Some(AvisoGoogle { texto: descrever_erro(&erro), erro: true });
            }
        }
    }

    pub fn iniciar_desconexao(&mut self) -> bool {
        if self.ocupado {
            return false;
        }
        self.ocupado = true;
        self.aviso = None;
        true
    }

    pub fn aplicar_desconexao(&mut self, resposta: Result<DesconexaoGoogle, ErroApi>) {
        self.ocupado = false;
        match resposta {
            Ok(resultado) => {
                self.oauth_em_andamento = None;
                self.aprovacoes.clear();
                let texto = if resultado.revogacao_remota {
                    "Conta Google desconectada e acesso revogado.".into()
                } else {
                    "Conta Google desconectada localmente. Confira também a revogação na sua conta Google.".into()
                };
                self.aviso = Some(AvisoGoogle { texto, erro: false });
            }
            Err(erro) => {
                self.aviso = Some(AvisoGoogle { texto: descrever_erro(&erro), erro: true });
            }
        }
    }

    /// Seleciona um bot para editar suas permissões Google; limpa o estado anterior até carregar.
    pub fn selecionar_bot(&mut self, bot_id: String) -> bool {
        if self.bot_selecionado.as_deref() == Some(bot_id.as_str()) && !self.carregando_permissoes {
            return false;
        }
        self.bot_selecionado = Some(bot_id);
        self.permissoes_bot = permissoes_desligadas();
        self.carregando_permissoes = true;
        true
    }

    pub fn aplicar_permissoes_bot(&mut self, bot_id: &str, resposta: Result<PermissoesGoogleDoBot, ErroApi>) {
        if self.bot_selecionado.as_deref() != Some(bot_id) {
            return;
        }
        self.carregando_permissoes = false;
        match resposta {
            Ok(lista) => self.permissoes_bot = lista.permissoes,
            Err(erro) => self.aviso = Some(AvisoGoogle { texto: descrever_erro(&erro), erro: true }),
        }
    }

    pub fn alternar_permissao_bot(&mut self, servico: ServicoGoogle, escrita: bool) {
        if let Some(item) = self.permissoes_bot.iter_mut().find(|p| p.servico == servico) {
            if escrita {
                item.escrita = !item.escrita;
            } else {
                item.leitura = !item.leitura;
            }
        }
    }

    pub fn preparar_salvar_permissoes(&mut self) -> Option<(String, AtualizarPermissoesGoogleDoBot)> {
        if self.salvando_permissoes || self.carregando_permissoes {
            return None;
        }
        let bot_id = self.bot_selecionado.clone()?;
        self.salvando_permissoes = true;
        self.aviso = None;
        let permissoes = self
            .permissoes_bot
            .iter()
            .map(|p| SolicitacaoServicoGoogle { servico: p.servico, leitura: p.leitura, escrita: p.escrita })
            .collect();
        Some((bot_id, AtualizarPermissoesGoogleDoBot { permissoes }))
    }

    pub fn aplicar_salvar_permissoes(&mut self, bot_id: &str, resposta: Result<PermissoesGoogleDoBot, ErroApi>) {
        self.salvando_permissoes = false;
        match resposta {
            Ok(lista) => {
                if self.bot_selecionado.as_deref() == Some(bot_id) {
                    self.permissoes_bot = lista.permissoes;
                }
                self.aviso = Some(AvisoGoogle { texto: "Permissões do bot salvas.".into(), erro: false });
            }
            Err(erro) => self.aviso = Some(AvisoGoogle { texto: descrever_erro(&erro), erro: true }),
        }
    }

    pub fn aplicar_aprovacoes(&mut self, resposta: Result<ListaAprovacoesGoogle, ErroApi>) {
        if let Ok(lista) = resposta {
            self.aprovacoes = lista.aprovacoes;
        }
    }

    pub fn aplicar_decisao(&mut self, aprovacao_id: &str, resposta: Result<AprovacaoGoogle, ErroApi>) {
        match resposta {
            Ok(decidida) => {
                self.aprovacoes.retain(|item| item.id != aprovacao_id);
                let texto = if decidida.estado == crate::contrato::AprovacaoGoogleEstado::Aprovada {
                    "Ação externa Google aprovada para uso único."
                } else {
                    "Ação externa Google negada."
                };
                self.aviso = Some(AvisoGoogle { texto: texto.into(), erro: false });
            }
            Err(erro) => self.aviso = Some(AvisoGoogle { texto: descrever_erro(&erro), erro: true }),
        }
    }

    /// Aplica evento em tempo real (`google_aprovacao_pedida` / `google_aprovacao_resolvida`).
    pub fn aplicar_aprovacao_evento(&mut self, aprovacao: AprovacaoGoogle, resolvida: bool) {
        self.aprovacoes.retain(|item| item.id != aprovacao.id);
        if !resolvida {
            self.aprovacoes.push(aprovacao);
        }
    }

    /// Define um aviso direto na tela (ex.: retorno automático OAuth recusado ou expirado).
    pub fn definir_aviso(&mut self, texto: impl Into<String>, erro: bool) {
        self.aviso = Some(AvisoGoogle { texto: texto.into(), erro });
    }
}

fn permissoes_desligadas() -> Vec<PermissaoGoogleDoBot> {
    SERVICOS_GOOGLE.into_iter().map(|servico| PermissaoGoogleDoBot { servico, leitura: false, escrita: false }).collect()
}

fn descrever_erro(erro: &ErroApi) -> String {
    match erro {
        ErroApi::Servidor { codigo, .. } => match codigo.as_str() {
            "oauth_nao_configurado" => "O servidor ainda não tem AWIKA_GOOGLE_CLIENT_ID configurado.".into(),
            "escopo_google_insuficiente" => "O Google não concedeu permissão suficiente para concluir esta ação.".into(),
            "estado_oauth_invalido" => "A solicitação de autorização expirou ou já foi usada. Inicie novamente.".into(),
            "troca_oauth_falhou" => "Não foi possível validar o código com o Google. Tente iniciar de novo.".into(),
            "ja_resolvida" => "Este pedido já foi decidido ou expirou.".into(),
            outro => format!("O servidor recusou a operação ({outro})."),
        },
        outro => format!("Não foi possível falar com o servidor: {outro}."),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn integracao_exemplo(conectada: bool, leitura_agenda: bool, escrita_agenda: bool) -> IntegracaoGoogle {
        IntegracaoGoogle {
            conectada,
            oauth_configurado: true,
            versao_conexao: u64::from(conectada),
            conta_rotulo: conectada.then(|| "conta@teste.invalid".into()),
            conectada_em: conectada.then_some(1_700_000_000_000),
            servicos_conectados: u64::from(leitura_agenda || escrita_agenda),
            servicos: SERVICOS_GOOGLE
                .into_iter()
                .map(|servico| EstadoServicoGoogle {
                    servico,
                    nome: nome_do_servico(servico).into(),
                    leitura_concedida: servico == ServicoGoogle::Calendar && leitura_agenda,
                    escrita_concedida: servico == ServicoGoogle::Calendar && escrita_agenda,
                    escopo_leitura: format!("https://www.googleapis.com/auth/{servico:?}.readonly"),
                    escopo_escrita: format!("https://www.googleapis.com/auth/{servico:?}.write"),
                    descricao_leitura: format!("Ler {}", nome_do_servico(servico)),
                    descricao_escrita: format!("Escrever {}", nome_do_servico(servico)),
                })
                .collect(),
        }
    }

    #[test]
    fn resumo_dos_servicos_do_bot_formata_ordem_e_omite_quando_vazio() {
        assert_eq!(resumo_dos_servicos_do_bot(None), None);
        assert_eq!(resumo_dos_servicos_do_bot(Some(&[])), None);
        assert_eq!(
            resumo_dos_servicos_do_bot(Some(&[ServicoGoogle::Gmail, ServicoGoogle::Calendar, ServicoGoogle::Sheets])),
            Some("Google: Gmail, Agenda, Sheets".into())
        );
    }

    #[test]
    fn previa_antes_do_oauth_mostra_exatamente_os_servicos_e_modos_marcados() {
        let mut estado = EstadoIntegracaoGoogle::novo();
        estado.aplicar_estado(Ok(integracao_exemplo(false, false, false)));

        // Começa com tudo desligado: tentar iniciar sem selecionar nada avisa e não manda pedido.
        assert!(estado.escopos_previstos().is_empty());
        assert!(estado.preparar_inicio_oauth(REDIRECT_PADRAO_OAUTH).is_none());
        assert!(estado.aviso().is_some_and(|a| a.erro));

        estado.alternar_escopo_oauth(ServicoGoogle::Calendar, false);
        estado.alternar_escopo_oauth(ServicoGoogle::Gmail, true);
        let previstos = estado.escopos_previstos();
        assert_eq!(previstos.len(), 2);
        assert_eq!(previstos[0].servico, ServicoGoogle::Gmail);
        assert!(previstos[0].rotulo.contains("(escrita)"));
        assert_eq!(previstos[1].servico, ServicoGoogle::Calendar);
        assert!(previstos[1].rotulo.contains("(leitura)"));

        let pedido = estado.preparar_inicio_oauth(REDIRECT_PADRAO_OAUTH).expect("pedido válido");
        assert_eq!(pedido.servicos.len(), 2);
        assert!(estado.ocupado());
    }

    #[test]
    fn servidor_anterior_e_consentimento_parcial_sao_representados_sem_erro() {
        let mut antigo = EstadoIntegracaoGoogle::novo();
        antigo.aplicar_estado(Err(ErroApi::Servidor { status: 404, codigo: "nao_encontrado".into() }));
        assert_eq!(antigo.carga(), &CargaGoogle::ServidorAnterior);

        let mut parcial = EstadoIntegracaoGoogle::novo();
        let dados = integracao_exemplo(true, true, false);
        parcial.aplicar_estado(Ok(dados.clone()));
        let agenda = dados.servicos.iter().find(|s| s.servico == ServicoGoogle::Calendar).unwrap();
        let gmail = dados.servicos.iter().find(|s| s.servico == ServicoGoogle::Gmail).unwrap();
        assert_eq!(rotulo_do_servico_na_conta(agenda), "Somente leitura concedida");
        assert_eq!(rotulo_do_servico_na_conta(gmail), "Não concedido");
    }

    #[test]
    fn permissoes_do_bot_nascem_desligadas_e_salvam_leitura_e_escrita_separadamente() {
        let mut estado = EstadoIntegracaoGoogle::novo();
        assert!(estado.selecionar_bot("bot0000000000001".into()));
        assert!(estado.carregando_permissoes());
        assert!(estado.preparar_salvar_permissoes().is_none());

        estado.aplicar_permissoes_bot(
            "bot0000000000001",
            Ok(PermissoesGoogleDoBot { bot_id: "bot0000000000001".into(), permissoes: permissoes_desligadas() }),
        );
        assert!(!estado.carregando_permissoes());
        assert!(estado.permissoes_bot().iter().all(|p| !p.leitura && !p.escrita));

        estado.alternar_permissao_bot(ServicoGoogle::Calendar, false);
        estado.alternar_permissao_bot(ServicoGoogle::Drive, true);
        let (bot_id, pedido) = estado.preparar_salvar_permissoes().expect("pronto para salvar");
        assert_eq!(bot_id, "bot0000000000001");
        assert!(pedido.permissoes.iter().any(|p| p.servico == ServicoGoogle::Calendar && p.leitura && !p.escrita));
        assert!(pedido.permissoes.iter().any(|p| p.servico == ServicoGoogle::Drive && !p.leitura && p.escrita));
    }

    #[test]
    fn desconexao_limpa_oauth_e_aprovacoes_mesmo_sem_revogacao_remota() {
        let mut estado = EstadoIntegracaoGoogle::novo();
        assert!(estado.iniciar_desconexao());
        estado.aplicar_desconexao(Ok(DesconexaoGoogle { desconectada: true, revogacao_remota: false, aprovacoes_expiradas: 2 }));
        assert!(!estado.ocupado());
        assert!(estado.aprovacoes().is_empty());
        assert!(estado.aviso().is_some_and(|a| !a.erro && a.texto.contains("localmente")));
    }
}
