//! A tela "Motores": o acesso de cada motor de agente, a assinatura ou uma chave de API, que vale
//! para os bots do motor sem acesso próprio.
//!
//! Quem guarda o acesso e a chave é o servidor, e nenhuma resposta devolve a chave: a tela só sabe
//! se há uma guardada. Aqui fica o que a tela mostra e faz, sem interface: a lista e se ela já
//! chegou, o pedido em curso de cada motor (um por vez), a mensagem de cada desfecho e o que fazer
//! depois dele. A chave digitada não fica aqui: ela passa por `pedir_guardar` a caminho do pedido.

use std::collections::HashMap;

use crate::api::ErroApi;
use crate::chave_do_motor::{MINIMO, validar_chave};
use crate::contrato::{AcessoDoMotor, AcessoDoMotorAssinatura, AcessoDoMotorEstadoLogin, ModoDeAcesso, limites};

/// O motor cujas conversas dependem do acesso: o servidor guarda as do Codex numa pasta para cada
/// acesso, e trocá-lo faz os bots dele sem acesso próprio começarem uma conversa nova com o modelo.
const MOTOR_QUE_TROCA_AS_CONVERSAS: &str = "codex";

pub const SERVIDOR_ANTERIOR: &str = "Este servidor ainda não tem a escolha do acesso dos motores. Atualize o servidor para usar esta tela.";

pub fn troca_as_conversas(motor: &str) -> bool {
    motor == MOTOR_QUE_TROCA_AS_CONVERSAS
}

/// O aviso que fica à vista no motor que troca as conversas.
pub fn aviso_de_conversa_nova(nome: &str) -> String {
    format!(
        "Trocar o acesso do {nome} faz os bots dele sem acesso próprio começarem uma conversa nova com o modelo. O histórico na tela fica."
    )
}

pub fn rotulo_do_modo(modo: ModoDeAcesso) -> &'static str {
    match modo {
        ModoDeAcesso::Assinatura => "Assinatura",
        ModoDeAcesso::Chave => "Chave de API",
    }
}

/// A situação do login da assinatura no servidor, como a tela a diz.
pub fn rotulo_da_assinatura(acesso: &AcessoDoMotor) -> &'static str {
    use AcessoDoMotorEstadoLogin::*;
    match acesso.assinatura {
        AcessoDoMotorAssinatura::Conectada => match acesso.estado_login {
            None => "login salvo, uso ainda não confirmado",
            Some(Verificando) => "verificando o login…",
            Some(Usado) => "login usado com sucesso",
            Some(Recusado) => "login recusado. Confira a conta no servidor.",
            Some(Indisponivel) => "verificação indisponível. Confira a rede e o perfil.",
            Some(Expirando) => "login perto do fim. Renove no servidor.",
            Some(Vencido) => "prazo do login atingido. Entre de novo no servidor.",
        },
        AcessoDoMotorAssinatura::Ausente => "sem login no servidor",
        AcessoDoMotorAssinatura::Desconhecida => "o servidor não sabe conferir",
    }
}

pub fn alerta_da_assinatura(acesso: &AcessoDoMotor) -> bool {
    use AcessoDoMotorEstadoLogin::*;
    matches!(acesso.estado_login, Some(Recusado | Indisponivel | Expirando | Vencido))
}

/// O que a tela sabe da lista de motores.
#[derive(Debug, Clone, PartialEq)]
pub enum Lista {
    Carregando,
    Pronta(Vec<AcessoDoMotor>),
    /// O servidor é anterior à escolha do acesso: respondeu 404 à rota.
    ServidorAnterior,
    /// A busca falhou, e a tela ainda não tinha a lista. Leva o motivo.
    Falhou(String),
}

/// O pedido que a pessoa fez para um motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operacao {
    Escolher(ModoDeAcesso),
    GuardarChave,
    ApagarChave,
}

impl Operacao {
    /// O rótulo do botão do pedido enquanto ele não volta.
    pub fn rotulo_em_curso(self) -> &'static str {
        match self {
            Self::Escolher(_) => "Trocando…",
            Self::GuardarChave => "Guardando…",
            Self::ApagarChave => "Apagando…",
        }
    }
}

/// A mensagem de um motor, depois de um pedido dele.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aviso {
    pub texto: String,
    pub erro: bool,
}

impl Aviso {
    fn ok(texto: impl Into<String>) -> Self {
        Self { texto: texto.into(), erro: false }
    }

    fn erro(texto: impl Into<String>) -> Self {
        Self { texto: texto.into(), erro: true }
    }
}

/// O que a tela faz depois da resposta de um pedido.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Depois {
    /// A chave foi guardada: ela sai do campo.
    pub limpar_o_campo: bool,
    /// A lista da tela pode estar velha: ela é buscada de novo.
    pub buscar_a_lista: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Motores {
    lista: Lista,
    buscando: bool,
    /// Sobe a cada resposta de pedido aplicada à lista: uma busca pedida antes dela é mais velha.
    revisao: u64,
    em_curso: HashMap<String, Operacao>,
    avisos: HashMap<String, Aviso>,
    /// O motivo de uma busca que falhou quando a tela já tinha a lista.
    aviso_da_tela: Option<String>,
}

impl Default for Motores {
    fn default() -> Self {
        Self {
            lista: Lista::Carregando,
            buscando: false,
            revisao: 0,
            em_curso: HashMap::new(),
            avisos: HashMap::new(),
            aviso_da_tela: None,
        }
    }
}

/// A mensagem de um erro que não é de um código conhecido do servidor.
fn mensagem_geral(erro: &ErroApi) -> String {
    match erro {
        ErroApi::Rede(_) => "Sem resposta do servidor. Confira a rede e tente de novo.".to_owned(),
        ErroApi::Prazo => "O servidor demorou demais para responder. Tente de novo.".to_owned(),
        ErroApi::NoCaminho { status } => format!("Algo no caminho até o servidor respondeu {status}. Tente de novo."),
        ErroApi::Servidor { codigo, .. } => format!("O servidor recusou o pedido ({codigo})."),
        ErroApi::RespostaInvalida => "O servidor respondeu algo fora do contrato.".to_owned(),
        ErroApi::IdInvalido => "Este motor tem um identificador que o app não aceita.".to_owned(),
        ErroApi::NaoAutenticado => "O servidor não reconhece mais este computador.".to_owned(),
    }
}

/// A mensagem do desfecho de um pedido que não deu certo, e se a lista precisa ser buscada de novo.
fn mensagem_do_erro(operacao: Operacao, nome: &str, erro: &ErroApi) -> (String, bool) {
    let codigo = match erro {
        ErroApi::Servidor { codigo, .. } => codigo.as_str(),
        ErroApi::Prazo => {
            // O pedido pode ter sido atendido: a lista diz o que valeu.
            let texto = match operacao {
                Operacao::GuardarChave => {
                    "O servidor demorou demais e não deu para confirmar se a chave foi guardada. Confira a lista antes de tentar de novo."
                }
                _ => "O servidor demorou demais e não deu para confirmar a mudança. Confira a lista antes de tentar de novo.",
            };
            return (texto.to_owned(), true);
        }
        outro => return (mensagem_geral(outro), false),
    };
    match codigo {
        // A lista da tela dizia que havia chave; outro aparelho pode tê-la apagado.
        "sem_chave" => ("Guarde uma chave de API deste motor antes de escolher esse acesso.".to_owned(), true),
        "motor_em_uso" => (format!("Um bot do {nome} está respondendo. Espere a resposta terminar e tente de novo."), false),
        "terminal_em_uso" => ("Há um turno com terminal autorizado. Aguarde o fim dele para guardar a chave.".to_owned(), false),
        "chave_nao_guardada" => {
            ("O servidor não conseguiu guardar a chave. Tente de novo; se continuar, confira o servidor.".to_owned(), false)
        }
        "dados_invalidos" if operacao == Operacao::GuardarChave => (
            format!(
                "O servidor não aceitou a chave: ela tem de ter de {MINIMO} a {} caracteres, sem espaços nem acentos.",
                limites::CHAVE_DE_API
            ),
            false,
        ),
        "dados_invalidos" => ("O servidor não aceitou o pedido.".to_owned(), false),
        "nao_encontrado" => ("O servidor não conhece este motor. A lista foi buscada de novo.".to_owned(), true),
        _ => (mensagem_geral(erro), false),
    }
}

/// A mensagem de um pedido que deu certo.
fn mensagem_do_aceite(operacao: Operacao, antes: Option<&AcessoDoMotor>, depois: &AcessoDoMotor) -> Option<String> {
    let mudou_o_modo = antes.is_some_and(|antes| antes.modo != depois.modo);
    let conversa_nova = if mudou_o_modo && troca_as_conversas(&depois.motor) {
        " Cada bot dele sem acesso próprio começa uma conversa nova com o modelo na próxima mensagem."
    } else {
        ""
    };
    let nome = &depois.nome;
    Some(match operacao {
        Operacao::GuardarChave if depois.modo == ModoDeAcesso::Chave => "Chave trocada. O motor já usa a nova.".to_owned(),
        Operacao::GuardarChave => format!("Chave guardada. Para o motor usá-la, escolha \"{}\".", rotulo_do_modo(ModoDeAcesso::Chave)),
        Operacao::ApagarChave if mudou_o_modo => format!("Chave apagada. O {nome} voltou a usar a assinatura.{conversa_nova}"),
        Operacao::ApagarChave => "Chave apagada.".to_owned(),
        Operacao::Escolher(_) if !mudou_o_modo => return None,
        Operacao::Escolher(ModoDeAcesso::Chave) => {
            format!("Os bots do {nome} sem acesso próprio passam a usar a chave de API.{conversa_nova}")
        }
        Operacao::Escolher(ModoDeAcesso::Assinatura) => {
            format!("Os bots do {nome} sem acesso próprio passam a usar a assinatura.{conversa_nova}")
        }
    })
}

impl Motores {
    pub fn lista(&self) -> &Lista {
        &self.lista
    }

    /// Os motores da lista, na ordem do servidor; vazia enquanto ela não chega.
    pub fn acessos(&self) -> &[AcessoDoMotor] {
        match &self.lista {
            Lista::Pronta(acessos) => acessos,
            _ => &[],
        }
    }

    pub fn acesso(&self, motor: &str) -> Option<&AcessoDoMotor> {
        self.acessos().iter().find(|acesso| acesso.motor == motor)
    }

    pub fn em_curso(&self, motor: &str) -> Option<Operacao> {
        self.em_curso.get(motor).copied()
    }

    pub fn aviso(&self, motor: &str) -> Option<&Aviso> {
        self.avisos.get(motor)
    }

    pub fn aviso_da_tela(&self) -> Option<&str> {
        self.aviso_da_tela.as_deref()
    }

    pub fn buscando(&self) -> bool {
        self.buscando
    }

    /// Começa uma busca da lista e devolve a revisão de agora, que a resposta traz de volta. A tela
    /// que ainda não tinha a lista volta a dizer que carrega.
    pub fn buscar(&mut self) -> u64 {
        self.buscando = true;
        if !matches!(self.lista, Lista::Pronta(_)) {
            self.lista = Lista::Carregando;
        }
        self.aviso_da_tela = None;
        self.revisao
    }

    /// A resposta de `GET /v1/motores/acessos`. Devolve `true` se ela é mais velha que a resposta de
    /// um pedido já aplicada: a lista fica como está, e quem chamou busca de novo.
    pub fn aplicar_busca(&mut self, resposta: Result<Vec<AcessoDoMotor>, ErroApi>, revisao_no_pedido: u64) -> bool {
        self.buscando = false;
        match resposta {
            Ok(acessos) if self.revisao == revisao_no_pedido => {
                self.lista = Lista::Pronta(acessos);
                false
            }
            Ok(_) => true,
            Err(ErroApi::Servidor { status: 404, codigo }) if codigo == "nao_encontrado" => {
                self.lista = Lista::ServidorAnterior;
                false
            }
            Err(erro) => {
                let motivo = mensagem_geral(&erro);
                match self.lista {
                    // A lista que a tela tinha continua valendo; o motivo fica à vista.
                    Lista::Pronta(_) => self.aviso_da_tela = Some(motivo),
                    _ => self.lista = Lista::Falhou(motivo),
                }
                false
            }
        }
    }

    /// Marca o pedido como em curso. Só um por vez para cada motor, e só com a lista na tela.
    fn comecar(&mut self, motor: &str, operacao: Operacao) -> bool {
        if self.acesso(motor).is_none() || self.em_curso.contains_key(motor) {
            return false;
        }
        self.em_curso.insert(motor.to_owned(), operacao);
        self.avisos.remove(motor);
        true
    }

    /// "Assinatura" ou "Chave de API". Devolve `true` se o pedido deve sair; escolher o que já vale não
    /// pede nada.
    pub fn pedir_escolha(&mut self, motor: &str, modo: ModoDeAcesso) -> bool {
        if self.acesso(motor).is_some_and(|acesso| acesso.modo == modo) {
            return false;
        }
        self.comecar(motor, Operacao::Escolher(modo))
    }

    /// "Guardar chave", com o texto do campo. Devolve a chave pronta para o pedido, ou `None`: fora
    /// do formato, a mensagem fica no motor e nada sai daqui.
    pub fn pedir_guardar(&mut self, motor: &str, digitada: &str) -> Option<String> {
        if self.acesso(motor).is_none() || self.em_curso.contains_key(motor) {
            return None;
        }
        match validar_chave(digitada) {
            Ok(chave) => self.comecar(motor, Operacao::GuardarChave).then_some(chave),
            Err(recusa) => {
                self.avisos.insert(motor.to_owned(), Aviso::erro(recusa.mensagem()));
                None
            }
        }
    }

    /// "Apagar chave". Devolve `true` se o pedido deve sair.
    pub fn pedir_apagar(&mut self, motor: &str) -> bool {
        self.comecar(motor, Operacao::ApagarChave)
    }

    /// A resposta de um pedido do motor. O acesso que volta toma o lugar do que a tela tinha.
    pub fn ao_responder(&mut self, motor: &str, operacao: Operacao, resposta: Result<AcessoDoMotor, ErroApi>) -> Depois {
        if self.em_curso.get(motor) == Some(&operacao) {
            self.em_curso.remove(motor);
        }
        let nome = self.acesso(motor).map_or_else(|| motor.to_owned(), |acesso| acesso.nome.clone());
        match resposta {
            Ok(depois) => {
                let antes = self.acesso(motor).cloned();
                if let Lista::Pronta(acessos) = &mut self.lista
                    && let Some(lugar) = acessos.iter_mut().find(|acesso| acesso.motor == motor)
                {
                    *lugar = depois.clone();
                    self.revisao += 1;
                }
                match mensagem_do_aceite(operacao, antes.as_ref(), &depois) {
                    Some(texto) => self.avisos.insert(motor.to_owned(), Aviso::ok(texto)),
                    None => self.avisos.remove(motor),
                };
                Depois { limpar_o_campo: operacao == Operacao::GuardarChave, buscar_a_lista: false }
            }
            Err(erro) => {
                let (texto, buscar_a_lista) = mensagem_do_erro(operacao, &nome, &erro);
                self.avisos.insert(motor.to_owned(), Aviso::erro(texto));
                Depois { limpar_o_campo: false, buscar_a_lista }
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn acesso(motor: &str, nome: &str, modo: ModoDeAcesso, chave_guardada: bool) -> AcessoDoMotor {
        AcessoDoMotor {
            motor: motor.into(),
            nome: nome.into(),
            pronto: true,
            modo,
            chave_guardada,
            assinatura: AcessoDoMotorAssinatura::Conectada,
            estado_login: None,
        }
    }

    fn lista_do_servidor() -> Vec<AcessoDoMotor> {
        vec![
            acesso("claude-code", "Claude Code", ModoDeAcesso::Assinatura, false),
            acesso("codex", "Codex", ModoDeAcesso::Assinatura, true),
            AcessoDoMotor {
                pronto: false,
                assinatura: AcessoDoMotorAssinatura::Desconhecida,
                ..acesso("antigravity", "Antigravity", ModoDeAcesso::Assinatura, false)
            },
        ]
    }

    fn com_a_lista() -> Motores {
        let mut motores = Motores::default();
        let revisao = motores.buscar();
        assert!(!motores.aplicar_busca(Ok(lista_do_servidor()), revisao));
        motores
    }

    fn recusa(status: u16, codigo: &str) -> ErroApi {
        ErroApi::Servidor { status, codigo: codigo.into() }
    }

    fn aviso(motores: &Motores, motor: &str) -> Option<(String, bool)> {
        motores.aviso(motor).map(|aviso| (aviso.texto.clone(), aviso.erro))
    }

    // --- A lista ---------------------------------------------------------------------------------

    #[test]
    fn a_tela_abre_carregando_e_mostra_a_lista_na_ordem_do_servidor() {
        let mut motores = Motores::default();
        assert_eq!(motores.lista(), &Lista::Carregando);
        assert!(motores.acessos().is_empty());
        let revisao = motores.buscar();
        assert!(!motores.aplicar_busca(Ok(lista_do_servidor()), revisao));
        let ids: Vec<&str> = motores.acessos().iter().map(|acesso| acesso.motor.as_str()).collect();
        assert_eq!(ids, ["claude-code", "codex", "antigravity"]);
    }

    #[test]
    fn o_servidor_anterior_a_rota_pede_atualizacao_e_o_404_de_outra_coisa_e_falha() {
        let mut motores = Motores::default();
        let revisao = motores.buscar();
        motores.aplicar_busca(Err(recusa(404, "nao_encontrado")), revisao);
        assert_eq!(motores.lista(), &Lista::ServidorAnterior);
        assert!(SERVIDOR_ANTERIOR.contains("Atualize o servidor"));

        // Uma página de proxy com 404 não é o servidor dizendo que não tem a rota.
        let mut motores = Motores::default();
        let revisao = motores.buscar();
        motores.aplicar_busca(Err(ErroApi::NoCaminho { status: 404 }), revisao);
        assert_eq!(motores.lista(), &Lista::Falhou("Algo no caminho até o servidor respondeu 404. Tente de novo.".into()));
    }

    #[test]
    fn a_busca_que_falha_sem_lista_diz_o_motivo_e_buscar_de_novo_volta_a_carregar() {
        let mut motores = Motores::default();
        let revisao = motores.buscar();
        motores.aplicar_busca(Err(ErroApi::Rede("recusada".into())), revisao);
        assert_eq!(motores.lista(), &Lista::Falhou("Sem resposta do servidor. Confira a rede e tente de novo.".into()));
        motores.buscar();
        assert_eq!(motores.lista(), &Lista::Carregando);
    }

    #[test]
    fn a_busca_que_falha_com_a_lista_na_tela_nao_a_tira_e_avisa() {
        let mut motores = com_a_lista();
        let revisao = motores.buscar();
        motores.aplicar_busca(Err(ErroApi::Prazo), revisao);
        assert_eq!(motores.acessos(), lista_do_servidor().as_slice());
        assert_eq!(motores.aviso_da_tela(), Some("O servidor demorou demais para responder. Tente de novo."));
        motores.buscar();
        assert_eq!(motores.aviso_da_tela(), None);
    }

    #[test]
    fn a_lista_pedida_antes_da_resposta_de_um_pedido_nao_a_desfaz() {
        let mut motores = com_a_lista();
        let no_pedido = motores.buscar();
        assert!(motores.pedir_escolha("codex", ModoDeAcesso::Chave));
        motores.ao_responder("codex", Operacao::Escolher(ModoDeAcesso::Chave), Ok(acesso("codex", "Codex", ModoDeAcesso::Chave, true)));
        // A busca saiu antes da troca e traz o Codex ainda na assinatura: fica a troca, e a busca é refeita.
        assert!(motores.aplicar_busca(Ok(lista_do_servidor()), no_pedido));
        assert_eq!(motores.acesso("codex").map(|acesso| acesso.modo), Some(ModoDeAcesso::Chave));
        let em_dia = motores.buscar();
        assert!(!motores.aplicar_busca(Ok(lista_do_servidor()), em_dia));
        assert_eq!(motores.acesso("codex").map(|acesso| acesso.modo), Some(ModoDeAcesso::Assinatura));
    }

    // --- Os pedidos ----------------------------------------------------------------------------

    #[test]
    fn um_pedido_por_vez_para_cada_motor_e_so_com_a_lista_na_tela() {
        let mut sem_lista = Motores::default();
        assert!(!sem_lista.pedir_apagar("codex"));
        assert_eq!(sem_lista.pedir_guardar("codex", "abcdefgh"), None);

        let mut motores = com_a_lista();
        assert!(motores.pedir_apagar("codex"));
        assert_eq!(motores.em_curso("codex"), Some(Operacao::ApagarChave));
        assert!(!motores.pedir_escolha("codex", ModoDeAcesso::Chave), "o Codex já tem um pedido em curso");
        assert_eq!(motores.pedir_guardar("codex", "abcdefgh"), None);
        // Outro motor não espera por este.
        assert!(motores.pedir_escolha("claude-code", ModoDeAcesso::Chave));
        assert!(!motores.pedir_apagar("nao-existe"));
    }

    #[test]
    fn escolher_o_acesso_que_ja_vale_nao_pede_nada() {
        let mut motores = com_a_lista();
        assert!(!motores.pedir_escolha("claude-code", ModoDeAcesso::Assinatura));
        assert_eq!(motores.em_curso("claude-code"), None);
    }

    #[test]
    fn a_chave_fora_do_formato_nao_sai_e_o_motivo_fica_no_motor() {
        let mut motores = com_a_lista();
        assert_eq!(motores.pedir_guardar("claude-code", "   "), None);
        assert_eq!(aviso(&motores, "claude-code"), Some(("Cole a chave de API no campo.".into(), true)));
        assert_eq!(motores.pedir_guardar("claude-code", "curta"), None);
        assert_eq!(motores.em_curso("claude-code"), None);
        assert!(aviso(&motores, "claude-code").is_some_and(|(texto, erro)| erro && texto.starts_with("A chave de API tem de 8 a 512")));
        // A chave aparada é o que vai no pedido; o aviso anterior sai.
        assert_eq!(motores.pedir_guardar("claude-code", " sk-ant-12345678\n"), Some("sk-ant-12345678".into()));
        assert_eq!(motores.em_curso("claude-code"), Some(Operacao::GuardarChave));
        assert_eq!(motores.aviso("claude-code"), None);
    }

    #[test]
    fn guardada_a_chave_ela_sai_do_campo_e_a_tela_diz_como_usa_la() {
        let mut motores = com_a_lista();
        motores.pedir_guardar("claude-code", "sk-ant-12345678");
        let depois = motores.ao_responder(
            "claude-code",
            Operacao::GuardarChave,
            Ok(acesso("claude-code", "Claude Code", ModoDeAcesso::Assinatura, true)),
        );
        assert_eq!(depois, Depois { limpar_o_campo: true, buscar_a_lista: false });
        assert_eq!(motores.em_curso("claude-code"), None);
        assert_eq!(motores.acesso("claude-code").map(|acesso| acesso.chave_guardada), Some(true));
        assert_eq!(aviso(&motores, "claude-code"), Some(("Chave guardada. Para o motor usá-la, escolha \"Chave de API\".".into(), false)));

        // Com a chave já em uso, a nova toma o lugar da antiga na hora.
        motores.pedir_guardar("claude-code", "sk-ant-87654321");
        motores.ao_responder("claude-code", Operacao::GuardarChave, Ok(acesso("claude-code", "Claude Code", ModoDeAcesso::Chave, true)));
        assert_eq!(aviso(&motores, "claude-code"), Some(("Chave trocada. O motor já usa a nova.".into(), false)));
    }

    #[test]
    fn a_chave_que_o_servidor_nao_guardou_fica_no_campo_com_o_motivo() {
        let mut motores = com_a_lista();
        for (erro, esperado) in [
            (
                recusa(500, "chave_nao_guardada"),
                "O servidor não conseguiu guardar a chave. Tente de novo; se continuar, confira o servidor.",
            ),
            (
                recusa(400, "dados_invalidos"),
                "O servidor não aceitou a chave: ela tem de ter de 8 a 512 caracteres, sem espaços nem acentos.",
            ),
            (recusa(409, "motor_em_uso"), "Um bot do Claude Code está respondendo. Espere a resposta terminar e tente de novo."),
            (recusa(409, "terminal_em_uso"), "Há um turno com terminal autorizado. Aguarde o fim dele para guardar a chave."),
            (ErroApi::Rede("recusada".into()), "Sem resposta do servidor. Confira a rede e tente de novo."),
        ] {
            motores.pedir_guardar("claude-code", "sk-ant-12345678").expect("o pedido sai");
            let depois = motores.ao_responder("claude-code", Operacao::GuardarChave, Err(erro));
            assert_eq!(depois, Depois::default(), "{esperado}");
            assert_eq!(aviso(&motores, "claude-code"), Some((esperado.to_owned(), true)));
            assert_eq!(motores.em_curso("claude-code"), None, "o motor fica livre para tentar de novo");
        }
    }

    #[test]
    fn o_prazo_estourado_nao_confirma_nada_e_busca_a_lista() {
        let mut motores = com_a_lista();
        motores.pedir_guardar("claude-code", "sk-ant-12345678");
        let depois = motores.ao_responder("claude-code", Operacao::GuardarChave, Err(ErroApi::Prazo));
        assert_eq!(depois, Depois { limpar_o_campo: false, buscar_a_lista: true });
        assert!(aviso(&motores, "claude-code").is_some_and(|(texto, _)| texto.contains("não deu para confirmar se a chave foi guardada")));

        motores.pedir_escolha("codex", ModoDeAcesso::Chave);
        let depois = motores.ao_responder("codex", Operacao::Escolher(ModoDeAcesso::Chave), Err(ErroApi::Prazo));
        assert!(depois.buscar_a_lista);
    }

    #[test]
    fn escolher_a_chave_sem_chave_guardada_pede_para_guardar_e_busca_a_lista() {
        let mut motores = com_a_lista();
        assert!(motores.pedir_escolha("claude-code", ModoDeAcesso::Chave));
        let depois = motores.ao_responder("claude-code", Operacao::Escolher(ModoDeAcesso::Chave), Err(recusa(409, "sem_chave")));
        assert_eq!(depois, Depois { limpar_o_campo: false, buscar_a_lista: true });
        assert_eq!(
            aviso(&motores, "claude-code"),
            Some(("Guarde uma chave de API deste motor antes de escolher esse acesso.".into(), true))
        );
        assert_eq!(motores.acesso("claude-code").map(|acesso| acesso.modo), Some(ModoDeAcesso::Assinatura));
    }

    #[test]
    fn trocar_o_acesso_do_codex_avisa_da_conversa_nova_e_o_motor_em_uso_espera() {
        let mut motores = com_a_lista();
        motores.pedir_escolha("codex", ModoDeAcesso::Chave);
        let depois = motores.ao_responder("codex", Operacao::Escolher(ModoDeAcesso::Chave), Err(recusa(409, "motor_em_uso")));
        assert_eq!(depois, Depois::default());
        assert_eq!(
            aviso(&motores, "codex"),
            Some(("Um bot do Codex está respondendo. Espere a resposta terminar e tente de novo.".into(), true))
        );

        motores.pedir_escolha("codex", ModoDeAcesso::Chave);
        motores.ao_responder("codex", Operacao::Escolher(ModoDeAcesso::Chave), Ok(acesso("codex", "Codex", ModoDeAcesso::Chave, true)));
        assert_eq!(
            aviso(&motores, "codex"),
            Some((
                "Os bots do Codex sem acesso próprio passam a usar a chave de API. Cada bot dele sem acesso próprio começa uma conversa nova com o modelo na próxima mensagem."
                    .into(),
                false
            ))
        );
        // Apagar a chave em uso volta à assinatura, e o Codex começa conversa nova de novo.
        motores.pedir_apagar("codex");
        motores.ao_responder("codex", Operacao::ApagarChave, Ok(acesso("codex", "Codex", ModoDeAcesso::Assinatura, false)));
        assert_eq!(
            aviso(&motores, "codex"),
            Some((
                "Chave apagada. O Codex voltou a usar a assinatura. Cada bot dele sem acesso próprio começa uma conversa nova com o modelo na próxima mensagem."
                    .into(),
                false
            ))
        );

        // Nos outros motores, a troca não fala de conversa nova.
        motores.pedir_escolha("claude-code", ModoDeAcesso::Chave);
        motores.ao_responder(
            "claude-code",
            Operacao::Escolher(ModoDeAcesso::Chave),
            Ok(acesso("claude-code", "Claude Code", ModoDeAcesso::Chave, true)),
        );
        assert_eq!(
            aviso(&motores, "claude-code"),
            Some(("Os bots do Claude Code sem acesso próprio passam a usar a chave de API.".into(), false))
        );
        assert!(troca_as_conversas("codex") && !troca_as_conversas("claude-code"));
        assert!(aviso_de_conversa_nova("Codex").contains("conversa nova"));
    }

    #[test]
    fn apagar_a_chave_que_nao_estava_em_uso_so_diz_que_apagou() {
        let mut motores = com_a_lista();
        motores.pedir_apagar("codex");
        let depois = motores.ao_responder("codex", Operacao::ApagarChave, Ok(acesso("codex", "Codex", ModoDeAcesso::Assinatura, false)));
        assert_eq!(depois, Depois::default());
        assert_eq!(aviso(&motores, "codex"), Some(("Chave apagada.".into(), false)));
        assert_eq!(motores.acesso("codex").map(|acesso| acesso.chave_guardada), Some(false));
    }

    #[test]
    fn o_motor_que_o_servidor_nao_conhece_mais_busca_a_lista() {
        let mut motores = com_a_lista();
        motores.pedir_apagar("antigravity");
        let depois = motores.ao_responder("antigravity", Operacao::ApagarChave, Err(recusa(404, "nao_encontrado")));
        assert!(depois.buscar_a_lista);
        assert_eq!(aviso(&motores, "antigravity"), Some(("O servidor não conhece este motor. A lista foi buscada de novo.".into(), true)));
    }

    #[test]
    fn os_rotulos_da_tela() {
        assert_eq!(rotulo_do_modo(ModoDeAcesso::Assinatura), "Assinatura");
        assert_eq!(rotulo_do_modo(ModoDeAcesso::Chave), "Chave de API");
        let mut motor = acesso("claude-code", "Claude Code", ModoDeAcesso::Assinatura, false);
        assert_eq!(rotulo_da_assinatura(&motor), "login salvo, uso ainda não confirmado");
        motor.assinatura = AcessoDoMotorAssinatura::Ausente;
        assert_eq!(rotulo_da_assinatura(&motor), "sem login no servidor");
        motor.assinatura = AcessoDoMotorAssinatura::Desconhecida;
        assert_eq!(rotulo_da_assinatura(&motor), "o servidor não sabe conferir");
        assert_eq!(Operacao::GuardarChave.rotulo_em_curso(), "Guardando…");
    }

    #[test]
    fn diferencia_uso_de_recusa_indisponibilidade_e_prazo() {
        use AcessoDoMotorEstadoLogin::*;
        let mut motor = acesso("claude-code", "Claude Code", ModoDeAcesso::Assinatura, false);
        for (estado, aviso, trecho) in [
            (Verificando, false, "verificando"),
            (Usado, false, "com sucesso"),
            (Recusado, true, "recusado"),
            (Indisponivel, true, "rede"),
            (Expirando, true, "perto do fim"),
            (Vencido, true, "prazo"),
        ] {
            motor.estado_login = Some(estado);
            assert_eq!(alerta_da_assinatura(&motor), aviso);
            assert!(rotulo_da_assinatura(&motor).contains(trecho));
        }
    }
}
