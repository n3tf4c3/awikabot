//! A janela do app: a tela de pareamento e a de conversa, com os cartões de aprovação, o
//! formulário de bot e a tela "Motores", do acesso de cada motor. O quadro de tarefas, que abre no
//! lugar da conversa, fica no módulo `quadro`.
//!
//! Todo pedido ao servidor roda em segundo plano e volta para cá com a credencial que o fez. O
//! resultado só é usado se essa credencial ainda for a da sessão atual, e só a recusa do token
//! pelo próprio servidor desfaz o pareamento: a mesma regra do app de celular.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use awikabot_cliente::api::{Api, Credencial, ErroApi};
use awikabot_cliente::aprovacoes::{Aprovacoes, Item, Situacao, intercalar, rotulo_do_desfecho, situacao_do_bot};
use awikabot_cliente::catalogo::{
    Opcao, ROTULO_OUTRO_MODELO, modelo_marcado, motores_para_criar, nome_do_motor, opcoes_de_esforco, opcoes_de_modelo,
    texto_ao_escolher_outro, trocar_motor,
};
use awikabot_cliente::contrato::{
    AcessoDoMotor, Aprovacao, AprovacaoEstado, Bot, Catalogo, CorDeBot, DecisaoAprovacao, DecisaoAprovacaoDecisao, Evento, ListaAcessos,
    ListaAprovacoes, ListaBots, ListaMensagens, Mensagem, MensagemEstado, MensagemPapel, ModoDeAcesso, PedidoPareamento, PedidoTurno,
    RespostaPareamento, RespostaTurno, VERSAO_PROTOCOLO, limites,
};
use awikabot_cliente::conversa::{Conversa, Efeito, TurnosTerminados};
use awikabot_cliente::cor_do_bot::{ORDEM, cor_do_bot, nome_da_cor, nome_no_contrato, posicao};
use awikabot_cliente::despareamento::Despareamento;
use awikabot_cliente::endereco::normalizar_endereco;
use awikabot_cliente::fluxo::{Conexao, FimDoFluxo, Sinal, seguir};
use awikabot_cliente::formulario_bot::{CamposBot, ErrosBot, OPCOES_DE_ACESSO, campos_do_bot, edicao_do_bot, validar_bot};
use awikabot_cliente::guarda_de_rascunhos::{Dona, GuardaDeRascunhos};
use awikabot_cliente::lista_de_bots::ListaDeBots;
use awikabot_cliente::motores::{self, Lista, Motores, Operacao, rotulo_da_assinatura, rotulo_do_modo};
use awikabot_cliente::quadro::{EfeitoNoQuadro, Quadro, frase_da_tarefa_do_bot};
use awikabot_cliente::rascunho::{Envio, Rascunhos};
use awikabot_cliente::recarga::{Carga, Recarga};
use awikabot_cliente::sessao::{self, Cofre, Sessao};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    Animation, AnimationExt, AnyElement, AnyView, AnyWindowHandle, App, Context, ElementId, Entity, FocusHandle, Focusable, KeyBinding,
    ScrollHandle, SharedString, Subscription, SystemNotification, SystemNotificationResponse, Task, Window, WindowHandle, actions, div,
    prelude::*, px,
};

use crate::atualizador::{Configuracao, PainelDeAtualizacao};
use crate::bandeja::{self, DaBandeja};
use crate::campo::{CampoDeTexto, Confirmado};
use crate::desenho::{self, Icone, Olhar};
use crate::tema;

mod quadro;

use quadro::{FormularioDoQuadro, Lugar, TelaDeTemplates};

actions!(janela, [ProximoCampo, CampoAnterior, Cancelar, AcionarBotao, FecharAJanela, AlternarBarra]);

const CONTEXTO: &str = "Janela";
/// O contexto de um botão de cartão de aprovação com o teclado nele: é só aí que Enter e Espaço decidem.
const CONTEXTO_DA_DECISAO: &str = "DecisaoDoCartao";
/// O código tem doze caracteres; a folga é para os hifens e espaços que a pessoa digitar.
const LIMITE_DO_CODIGO: usize = 40;
const LIMITE_DO_ENDERECO: usize = 300;
/// O campo da chave de API aceita mais que o contrato: a chave colada com espaços em volta não pode
/// perder o fim no campo. Quem diz que ela passou do limite é a validação, antes do pedido.
const LIMITE_DO_CAMPO_DA_CHAVE: usize = 2 * limites::CHAVE_DE_API;

/// Como o sistema identifica o app: no Windows, é o nome sob o qual os avisos aparecem. O build
/// de desenvolvimento tem identidade própria, para não se misturar com o app instalado.
pub const IDENTIDADE: &str = if cfg!(debug_assertions) { "awikabot.desktop.desenvolvimento" } else { "awikabot.desktop" };
pub const NOME_DO_APP: &str = "awikabot";
/// Começo da etiqueta do aviso do sistema de um pedido de aprovação; o resto é o id do pedido.
const ETIQUETA_DE_APROVACAO: &str = "aprovacao:";

/// Liga as teclas da janela. Chamado uma vez, na partida do app.
pub fn registrar_teclas(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", ProximoCampo, Some(CONTEXTO)),
        KeyBinding::new("shift-tab", CampoAnterior, Some(CONTEXTO)),
        KeyBinding::new("escape", Cancelar, Some(CONTEXTO)),
        KeyBinding::new("enter", AcionarBotao, Some(CONTEXTO_DA_DECISAO)),
        KeyBinding::new("space", AcionarBotao, Some(CONTEXTO_DA_DECISAO)),
        // Control+B no Windows, Command+B no macOS: recolhe e abre a barra dos bots.
        KeyBinding::new("secondary-b", AlternarBarra, Some(CONTEXTO)),
    ]);
    // No macOS, Command+W fecha a janela, como o botão vermelho dela.
    if cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("cmd-w", FecharAJanela, Some(CONTEXTO))]);
    }
}

/// Diz ao sistema quem é o app. Chamado uma vez, na partida, antes de abrir a janela.
pub fn identificar_o_app(cx: &mut App) {
    cx.set_app_identity(IDENTIDADE, NOME_DO_APP);
}

/// Leva para a janela o clique num aviso do sistema. Chamado uma vez, depois de a janela abrir.
pub fn ligar_avisos(janela: WindowHandle<Janela>, cx: &mut App) {
    cx.on_system_notification_response(move |resposta, cx| {
        // Uma janela que já fechou não tem o que mostrar.
        let _ = janela.update(cx, |janela, window, cx| janela.ao_responder_aviso(&resposta, window, cx));
    });
}

/// Onde está a janela do app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presenca {
    NaTela,
    /// Fechada para a bandeja: o app continua aberto, sem janela à mostra.
    Escondida,
    /// Aberto pelo Windows na entrada da sessão, o app começa só na bandeja.
    NuncaMostrada,
}

/// Liga a janela ao ícone da bandeja. Fechar a janela só a esconde: o app segue conectado e
/// avisando dos pedidos pelo sistema. O ícone a mostra de novo ou encerra o app. Chamado uma vez,
/// depois de a janela abrir, e só quando o ícone foi para a bandeja; `sem_mostrar` quando a
/// janela foi aberta sem aparecer.
pub fn ligar_bandeja(janela: WindowHandle<Janela>, mut eventos: mpsc::UnboundedReceiver<DaBandeja>, sem_mostrar: bool, cx: &mut App) {
    let _ = janela.update(cx, |janela, window, cx| {
        janela.com_bandeja = true;
        if sem_mostrar {
            janela.presenca = Presenca::NuncaMostrada;
        }
        window.on_window_should_close(cx, |window, cx| {
            // Sem a raiz não há o que esconder: a janela fecha como fecharia sem bandeja.
            let Some(Some(raiz)) = window.root::<Janela>() else { return true };
            raiz.update(cx, |janela, cx| janela.ir_para_a_bandeja(window, cx));
            false
        });
    });
    cx.spawn(async move |cx| {
        while let Some(pedido) = eventos.next().await {
            cx.update(|cx| match pedido {
                DaBandeja::Abrir => {
                    let _ = janela.update(cx, |janela, window, cx| janela.trazer_para_a_frente(window, cx));
                }
                DaBandeja::Sair => cx.quit(),
            });
        }
    })
    .detach();
}

fn etiqueta_do_aviso(aprovacao_id: &str) -> String {
    format!("{ETIQUETA_DE_APROVACAO}{aprovacao_id}")
}

// O sinal leva um evento do contrato, e cada um sai da fila na hora em que chega: ver `Sinal`.
#[allow(clippy::large_enum_variant)]
enum DoFluxo {
    Sinal(Sinal),
    Fim(FimDoFluxo),
}

/// O fluxo de eventos de uma sessão. Quando a sessão sai de cena, a thread do fluxo é avisada
/// para parar, e a tarefa que a escuta é cancelada.
struct FluxoAtivo {
    parar: Arc<AtomicBool>,
    _escuta: Task<()>,
}

impl Drop for FluxoAtivo {
    fn drop(&mut self) {
        self.parar.store(true, Ordering::Relaxed);
    }
}

struct Pareamento {
    servidor: Entity<CampoDeTexto>,
    codigo: Entity<CampoDeTexto>,
    nome: Entity<CampoDeTexto>,
    ocupado: bool,
    aviso: Option<SharedString>,
    /// O "Desparear" que trouxe a pessoa até aqui, enquanto não terminou ou se algo dele falhou.
    despareamento: Option<Box<Despareamento>>,
    _assinaturas: Vec<Subscription>,
}

/// O formulário de criar ou editar um bot, aberto no lugar da conversa.
struct Formulario {
    /// O bot em edição; `None` quando é um bot novo.
    bot: Option<Bot>,
    nome: Entity<CampoDeTexto>,
    modelo: Entity<CampoDeTexto>,
    instrucoes: Entity<CampoDeTexto>,
    /// Escolhido na lista ao criar; na edição, o do bot, que não muda.
    motor: String,
    /// Escolhido na lista; vazio é o padrão do motor.
    esforco: String,
    /// Escolhida na linha de cores; `None` é a automática.
    cor: Option<CorDeBot>,
    /// Escolhido na lista; vazio segue o acesso escolhido para o motor.
    acesso: String,
    erros: ErrosBot,
    ocupado: bool,
    aviso: Option<SharedString>,
    _assinaturas: Vec<Subscription>,
}

/// O campo da chave de API de um motor, na tela "Motores".
struct CampoDaChave {
    motor: String,
    campo: Entity<CampoDeTexto>,
    _assinatura: Subscription,
}

/// A tela "Motores", aberta no lugar da conversa: o acesso de cada motor, a assinatura ou uma chave
/// de API. A chave digitada fica só no campo dela, que é mascarado, e sai dele quando o servidor a
/// guarda: não vai para rascunho, disco nem preferência.
struct TelaDeMotores {
    /// Qual abertura da tela é esta: a resposta de um pedido de uma abertura anterior não mexe nela.
    abertura: u64,
    estado: Motores,
    /// Um campo por motor, na ordem da lista.
    chaves: Vec<CampoDaChave>,
}

impl TelaDeMotores {
    fn campo_da_chave(&self, motor: &str) -> Option<&Entity<CampoDeTexto>> {
        self.chaves.iter().find(|chave| chave.motor == motor).map(|chave| &chave.campo)
    }
}

/// De onde saiu um pedido da tela "Motores": a sessão, a abertura da tela e o motor.
struct PedidoDeMotor {
    credencial: Credencial,
    abertura: u64,
    motor: String,
}

/// Onde a pessoa está na leitura de uma conversa: a do bot selecionado ou a de uma tarefa aberta.
struct Leitura {
    rolagem: ScrollHandle,
    /// A conversa acabou de ser aberta: a página que chegar a leva ao fim, onde quer que estivesse.
    abrir_no_fim: bool,
    /// Chegou algo na conversa aberta enquanto a pessoa lia mais acima: o botão de descer avisa.
    novidade_abaixo: bool,
    /// A conversa foi mandada ao fim e ainda não foi desenhada lá.
    rolando_ao_fim: bool,
}

impl Leitura {
    /// A de uma conversa que acabou de abrir.
    fn nova() -> Self {
        Self { rolagem: ScrollHandle::new(), abrir_no_fim: true, novidade_abaixo: false, rolando_ao_fim: false }
    }
}

/// O foco dos dois botões de um cartão de aprovação pendente. Nasce com o cartão e some com ele:
/// o teclado que está num botão nunca passa sozinho para o botão de outro pedido.
struct FocoDoCartao {
    aprovar: FocusHandle,
    negar: FocusHandle,
}

/// A sessão em uso: o que veio do cofre ou do pareamento, mais o que está na tela.
struct SessaoAberta {
    credencial: Credencial,
    bots: ListaDeBots,
    selecionado: Option<String>,
    conversa: Conversa,
    /// O pedido da página anterior da conversa aberta já saiu e ainda não voltou.
    carregando_anteriores: bool,
    /// A última resposta que cada bot terminou: o aceite atrasado de um envio não reabre o turno.
    terminados: TurnosTerminados,
    /// O que a pessoa está escrevendo para cada bot. O campo mostra o do bot selecionado.
    rascunhos: Rascunhos,
    /// A sessão dona dos rascunhos guardados no disco.
    dona: Dona,
    /// Os rascunhos mudaram depois da última gravação no disco.
    rascunhos_por_gravar: bool,
    /// A gravação marcada para quando a pessoa parar de digitar. Sai de cena com a sessão.
    _gravacao_dos_rascunhos: Option<Task<()>>,
    /// Os pedidos de aprovação de todos os bots: os pendentes, os resolvidos nesta execução e os
    /// já resolvidos que vieram com a página de cada conversa.
    aprovacoes: Aprovacoes,
    /// A busca dos pendentes: o pedido que já esperava antes de o app conectar só chega por ela.
    /// Se falha, tenta de novo sozinha, e a tela avisa enquanto isso.
    carga_de_aprovacoes: Carga,
    recarga_de_aprovacoes: Recarga,
    /// A tentativa marcada. Sai de cena com a sessão, e um pedido novo a troca.
    _espera_de_aprovacoes: Option<Task<()>>,
    /// Pedidos cuja decisão já saiu daqui e ainda não voltou do servidor.
    decidindo: HashSet<String>,
    /// O foco dos botões dos cartões pendentes que estão na tela, pelo id do pedido.
    foco_dos_cartoes: HashMap<String, FocoDoCartao>,
    /// O pedido de parar a resposta já saiu e ainda não voltou.
    parando: bool,
    /// O que ocupa a área central: a conversa ou o quadro de um ambiente. O formulário de bot e a
    /// tela "Motores" abrem por cima, e fechá-los volta a este lugar.
    lugar: Lugar,
    /// Os ambientes, as tarefas, os templates e a esteira, pela foto e pelo fluxo de eventos.
    quadro: Quadro,
    /// A busca da foto do quadro. Se falha, tenta de novo sozinha, e a lateral avisa enquanto isso.
    carga_do_quadro: Carga,
    recarga_do_quadro: Recarga,
    /// A tentativa marcada. Sai de cena com a sessão, e um pedido novo a troca.
    _espera_do_quadro: Option<Task<()>>,
    /// O formulário de ambiente ou o de tarefa, quando aberto: fica no lugar da conversa ou das
    /// colunas, por baixo do formulário de bot e da tela "Motores".
    formulario_do_quadro: Option<FormularioDoQuadro>,
    /// Quantos formulários do quadro foram abertos nesta sessão.
    aberturas_do_quadro: u64,
    /// Quantas vezes a pessoa mudou de lugar dentro do quadro nesta sessão: cada tarefa aberta e cada
    /// lista de arquivadas leva o número da abertura dela, e a resposta de uma abertura que já
    /// passou não mexe na tela.
    aberturas_de_tarefa: u64,
    /// A frase do último pedido do quadro que não deu certo. Fica no cabeçalho do quadro e nos
    /// formulários dele, e sai no pedido seguinte ou quando a pessoa muda de lugar.
    aviso_do_quadro: Option<SharedString>,
    /// O pedido de retomar a fila já saiu e ainda não voltou.
    retomando: bool,
    formulario: Option<Formulario>,
    /// A tela "Motores", quando aberta. Nunca junto com o formulário.
    motores: Option<TelaDeMotores>,
    /// Quantas vezes a tela "Motores" foi aberta nesta sessão.
    aberturas_dos_motores: u64,
    /// O catálogo de motores, buscado ao abrir o formulário. `None` enquanto não chega, ou quando o
    /// servidor é anterior a ele: o formulário segue com o "Auto", o "Outro" e o motor padrão.
    catalogo: Option<Catalogo>,
    compositor: Entity<CampoDeTexto>,
    conexao: Option<Conexao>,
    aviso: Option<SharedString>,
    /// Onde a pessoa está na leitura da conversa do bot selecionado.
    leitura: Leitura,
    _assinaturas: [Subscription; 2],
    _fluxo: FluxoAtivo,
}

enum Tela {
    Pareamento(Pareamento),
    Sessao(Box<SessaoAberta>),
}

const AVISO_DE_RECUSA: &str = "O servidor não reconhece mais este computador. Pareie de novo.";
const AVISO_SEM_CONFIRMACAO: &str =
    "O servidor demorou demais e não deu para confirmar se a mensagem chegou. Confira a conversa antes de mandar de novo.";

pub struct Janela {
    api: Api,
    cofre: Arc<dyn Cofre>,
    tela: Tela,
    foco: FocusHandle,
    /// O campo que deve receber o teclado no próximo desenho: quem troca de tela nem sempre tem
    /// a janela à mão para dar o foco na hora.
    foco_pendente: Option<FocusHandle>,
    /// O último campo que teve o teclado: é para ele que o teclado volta depois de um clique num botão.
    ultimo_campo: Option<FocusHandle>,
    desta_janela: AnyWindowHandle,
    /// A janela está na frente: quem está olhando para ela não precisa de aviso do sistema.
    na_frente: bool,
    /// Se a janela está na tela ou só o ícone na bandeja.
    presenca: Presenca,
    /// O app tem o ícone na bandeja (no macOS, na barra de menus): fechar a janela só a esconde.
    com_bandeja: bool,
    /// Pedidos de aprovação com aviso do sistema ainda à mostra.
    avisados: HashSet<String>,
    /// O aviso de versão nova. Não existe onde não há pacote para baixar.
    atualizacao: Option<Entity<PainelDeAtualizacao>>,
    /// Onde os rascunhos ficam entre uma abertura e outra. Sem ela, vivem só na memória.
    guarda: Option<GuardaDeRascunhos>,
    /// A barra dos bots recolhida: só os fantasminhas, numa coluna estreita.
    barra_recolhida: bool,
    /// A pessoa já recolheu ou abriu a barra nesta abertura: só então a largura muda aos poucos.
    /// A barra que abre com o app aparece já na largura dela.
    barra_alternada: bool,
    _observadores: [Subscription; 3],
}

/// Quanto esperar, depois da última tecla, para gravar os rascunhos no disco.
const ESPERA_PARA_GRAVAR: Duration = Duration::from_millis(500);

fn mensagem_do_erro(erro: &ErroApi) -> SharedString {
    let do_servidor = |codigo: &str| -> Option<&'static str> {
        Some(match codigo {
            "codigo_invalido" => "Código inválido ou vencido. Gere outro no servidor.",
            "muitas_tentativas" => "Muitas tentativas erradas. O servidor bloqueou o pareamento por alguns minutos.",
            "turno_em_andamento" => "O bot ainda está respondendo.",
            "limite_de_turnos" => "O servidor já está com o máximo de respostas em andamento.",
            "nao_encontrado" => "Este bot não existe mais no servidor.",
            "dados_invalidos" => "O servidor não aceitou os dados enviados.",
            "sem_chave" => "Não há chave de API guardada para o motor deste bot. Guarde a chave do motor ou escolha outro acesso.",
            _ => return None,
        })
    };
    match erro {
        ErroApi::Servidor { codigo, .. } => match do_servidor(codigo) {
            Some(mensagem) => mensagem.into(),
            None => format!("Não deu certo: {erro}.").into(),
        },
        ErroApi::Rede(_) => "Sem resposta do servidor. Confira o endereço e a rede.".into(),
        ErroApi::Prazo => "O servidor demorou demais para responder. Tente de novo.".into(),
        outro => format!("Não deu certo: {outro}.").into(),
    }
}

fn nome_padrao_do_aparelho() -> String {
    // O nome que a pessoa vê na lista de aparelhos do servidor; ela pode trocar antes de parear.
    #[cfg(target_os = "macos")]
    if let Some(nome) = nome_do_mac() {
        return nome;
    }
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "Computador".to_owned())
}

/// O nome do Mac, como está em Ajustes do Sistema > Geral > Sobre. Um app aberto pelo Finder não
/// tem as variáveis de ambiente de nome do computador.
#[cfg(target_os = "macos")]
fn nome_do_mac() -> Option<String> {
    use objc2::rc::Retained;
    use objc2_foundation::NSString;

    #[link(name = "SystemConfiguration", kind = "framework")]
    unsafe extern "C" {
        /// Devolve uma cópia do nome (um `CFString`, que é o mesmo objeto que um `NSString`), ou nulo.
        fn SCDynamicStoreCopyComputerName(armazem: *const std::ffi::c_void, codificacao: *mut u32) -> *mut NSString;
    }
    // SAFETY: sem armazém e sem pedir a codificação, a função só lê o nome; a cópia que ela
    // devolve passa a ser de quem chamou, e o `Retained` a libera.
    let nome = unsafe { Retained::from_raw(SCDynamicStoreCopyComputerName(std::ptr::null(), std::ptr::null_mut())) }?.to_string();
    let nome: String = nome.trim().chars().take(limites::NOME_DISPOSITIVO).collect();
    (!nome.is_empty()).then_some(nome)
}

fn tema_para(window: &Window) -> tema::Tema {
    tema::fixado_para_a_prova().unwrap_or_else(|| tema::da_aparencia(window.appearance()))
}

impl Janela {
    pub fn new(
        cofre: Arc<dyn Cofre>,
        atualizacao: Option<Configuracao>,
        guarda: Option<GuardaDeRascunhos>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        tema::usar(tema_para(window));
        let observadores = [
            // O tema acompanha o do sistema, inclusive quando a pessoa o troca com o app aberto.
            cx.observe_window_appearance(window, |_, window, _| {
                tema::usar(tema_para(window));
                window.refresh();
            }),
            cx.observe_window_activation(window, |janela: &mut Self, window, cx| janela.ao_mudar_de_plano(window.is_window_active(), cx)),
            // O "Sair", a atualização e o Windows desligando encerram o app: o que a pessoa digitou
            // por último, ainda à espera de ir para o disco, vai agora.
            cx.on_app_quit(|janela: &mut Self, _| {
                janela.gravar_rascunhos();
                async {}
            }),
        ];
        let pareamento = Self::tela_de_pareamento(None, cx);
        window.focus(&pareamento.servidor.focus_handle(cx), cx);
        let mut janela = Self {
            api: Api::new(),
            cofre,
            tela: Tela::Pareamento(pareamento),
            foco: cx.focus_handle(),
            foco_pendente: None,
            ultimo_campo: None,
            desta_janela: window.window_handle(),
            na_frente: window.is_window_active(),
            presenca: Presenca::NaTela,
            com_bandeja: false,
            avisados: HashSet::new(),
            atualizacao: atualizacao.map(|configuracao| cx.new(|cx| PainelDeAtualizacao::new(configuracao, cx))),
            guarda,
            barra_recolhida: false,
            barra_alternada: false,
            _observadores: observadores,
        };
        // Quem já pareou este computador abre direto na conversa. Se o token não valer mais, o
        // primeiro pedido descobre, e o app volta ao pareamento explicando.
        if let Some(guardada) = sessao::carregar(janela.cofre.as_ref()) {
            janela.entrar(guardada.credencial(), guardada.dispositivo.id, cx);
        }
        janela
    }

    fn tela_de_pareamento(aviso: Option<SharedString>, cx: &mut Context<Self>) -> Pareamento {
        let servidor = cx.new(|cx| CampoDeTexto::new("https://bots.exemplo.com", LIMITE_DO_ENDERECO, cx));
        let codigo = cx.new(|cx| CampoDeTexto::new("XXXX-XXXX-XXXX", LIMITE_DO_CODIGO, cx));
        let nome = cx.new(|cx| {
            let mut campo = CampoDeTexto::new("Nome deste computador", limites::NOME_DISPOSITIVO, cx);
            campo.definir(&nome_padrao_do_aparelho(), cx);
            campo
        });
        let assinaturas = [&servidor, &codigo, &nome]
            .map(|campo| cx.subscribe(campo, |janela: &mut Self, _, _: &Confirmado, cx| janela.parear(cx)))
            .into();
        Pareamento { servidor, codigo, nome, ocupado: false, aviso, despareamento: None, _assinaturas: assinaturas }
    }

    /// Roda um pedido em segundo plano e entrega o resultado de volta à janela.
    fn em_segundo_plano<R: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        pedido: impl FnOnce(Api) -> R + Send + 'static,
        depois: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
    ) {
        let api = self.api.clone();
        cx.spawn(async move |janela, cx| {
            let resultado = cx.background_executor().spawn(async move { pedido(api) }).await;
            janela.update(cx, |janela, cx| depois(janela, resultado, cx)).ok();
        })
        .detach();
    }

    // --- Pareamento -------------------------------------------------------------

    fn parear(&mut self, cx: &mut Context<Self>) {
        let Tela::Pareamento(tela) = &mut self.tela else { return };
        if tela.ocupado {
            return;
        }
        let servidor = match normalizar_endereco(tela.servidor.read(cx).texto()) {
            Ok(servidor) => servidor,
            Err(motivo) => {
                tela.aviso = Some(motivo.mensagem().into());
                cx.notify();
                return;
            }
        };
        let pedido =
            PedidoPareamento { codigo: tela.codigo.read(cx).texto().to_owned(), nome: tela.nome.read(cx).texto().trim().to_owned() };
        if pedido.codigo.trim().is_empty() || pedido.nome.is_empty() {
            tela.aviso = Some("Informe o código de pareamento e o nome deste computador.".into());
            cx.notify();
            return;
        }
        tela.ocupado = true;
        tela.aviso = None;
        cx.notify();

        let destino = servidor.clone();
        self.em_segundo_plano(
            cx,
            move |api| api.parear(&destino, &pedido),
            move |janela, resposta, cx| janela.ao_parear(servidor, resposta, cx),
        );
    }

    fn ao_parear(&mut self, servidor: String, resposta: Result<RespostaPareamento, ErroApi>, cx: &mut Context<Self>) {
        let Tela::Pareamento(tela) = &mut self.tela else { return };
        tela.ocupado = false;
        match resposta {
            Ok(resposta) if resposta.servidor.protocolo == VERSAO_PROTOCOLO => {
                let nova = Sessao { servidor, token: resposta.token, dispositivo: resposta.dispositivo };
                // A sessão só passa a valer depois de guardada.
                match sessao::guardar(self.cofre.as_ref(), &nova) {
                    Ok(()) => self.entrar(nova.credencial(), nova.dispositivo.id.clone(), cx),
                    Err(_) => {
                        tela.aviso = Some("Não foi possível guardar o pareamento neste computador. Tente de novo.".into());
                        // O token que não vai ser usado é revogado, para não ficar um aparelho fantasma no servidor.
                        let sem_uso = nova.credencial();
                        self.em_segundo_plano(cx, move |api| api.revogar_dispositivo(&sem_uso), |_, _, _| {});
                    }
                }
            }
            Ok(resposta) => {
                tela.aviso = Some(
                    format!(
                        "Este app e o servidor falam versões diferentes do protocolo (app: {VERSAO_PROTOCOLO}, servidor: {}). Atualize o mais antigo.",
                        resposta.servidor.protocolo
                    )
                    .into(),
                );
                // O token que não vai ser usado é revogado, para não ficar um aparelho fantasma no servidor.
                let sem_uso = Credencial { servidor, token: resposta.token };
                self.em_segundo_plano(cx, move |api| api.revogar_dispositivo(&sem_uso), |_, _, _| {});
            }
            Err(erro) => tela.aviso = Some(mensagem_do_erro(&erro)),
        }
        cx.notify();
    }

    // --- Sessão -----------------------------------------------------------------

    fn entrar(&mut self, credencial: Credencial, dispositivo: String, cx: &mut Context<Self>) {
        // Os rascunhos que esta sessão deixou no disco, de uma abertura anterior.
        let dona = Dona { servidor: credencial.servidor.clone(), dispositivo };
        let mut rascunhos = Rascunhos::default();
        if let Some(guarda) = &self.guarda {
            for (bot_id, texto) in guarda.carregar(&dona) {
                rascunhos.editar(&bot_id, &texto);
            }
        }
        // Enter envia; Shift+Enter quebra a linha. O campo cresce com o texto até seis linhas.
        let compositor = cx.new(|cx| CampoDeTexto::area("Escreva para o bot", limites::TEXTO, (1, 6), true, cx));
        let assinaturas = [
            cx.subscribe(&compositor, |janela: &mut Self, _, _: &Confirmado, cx| janela.enviar(cx)),
            // Cada mudança do campo vai para o rascunho do bot selecionado.
            cx.observe(&compositor, |janela: &mut Self, _, cx| janela.guardar_rascunho(cx)),
        ];
        self.foco_pendente = Some(compositor.focus_handle(cx));

        // O fluxo bloqueia enquanto durar: fica numa thread só dele e fala com a janela por um canal.
        let parar = Arc::new(AtomicBool::new(false));
        let (envio, mut recebimento) = mpsc::unbounded();
        let (do_fluxo, parar_fluxo) = (credencial.clone(), parar.clone());
        let iniciada = std::thread::Builder::new().name("awikabot-fluxo".into()).spawn(move || {
            let fim = seguir(&do_fluxo, &parar_fluxo, &mut |sinal| {
                let _ = envio.unbounded_send(DoFluxo::Sinal(sinal));
            });
            let _ = envio.unbounded_send(DoFluxo::Fim(fim));
        });
        let da_sessao = credencial.clone();
        let escuta = cx.spawn(async move |janela, cx| {
            while let Some(recebido) = recebimento.next().await {
                if janela.update(cx, |janela, cx| janela.do_fluxo(&da_sessao, recebido, cx)).is_err() {
                    break;
                }
            }
        });

        self.tela = Tela::Sessao(Box::new(SessaoAberta {
            credencial: credencial.clone(),
            bots: ListaDeBots::default(),
            selecionado: None,
            conversa: Conversa::default(),
            carregando_anteriores: false,
            terminados: TurnosTerminados::default(),
            rascunhos,
            dona,
            rascunhos_por_gravar: false,
            _gravacao_dos_rascunhos: None,
            aprovacoes: Aprovacoes::default(),
            carga_de_aprovacoes: Carga::default(),
            recarga_de_aprovacoes: Recarga::default(),
            _espera_de_aprovacoes: None,
            decidindo: HashSet::new(),
            foco_dos_cartoes: HashMap::new(),
            parando: false,
            lugar: Lugar::Conversa,
            quadro: Quadro::default(),
            carga_do_quadro: Carga::default(),
            recarga_do_quadro: Recarga::default(),
            _espera_do_quadro: None,
            formulario_do_quadro: None,
            aberturas_do_quadro: 0,
            aberturas_de_tarefa: 0,
            aviso_do_quadro: None,
            retomando: false,
            formulario: None,
            motores: None,
            aberturas_dos_motores: 0,
            catalogo: None,
            compositor,
            conexao: None,
            aviso: iniciada.is_err().then(|| "Não foi possível acompanhar o servidor em tempo real.".into()),
            leitura: Leitura::nova(),
            _assinaturas: assinaturas,
            _fluxo: FluxoAtivo { parar, _escuta: escuta },
        }));
        self.carregar_bots(&credencial, cx);
        self.carregar_aprovacoes(&credencial, cx);
        self.carregar_quadro(&credencial, cx);
        cx.notify();
    }

    /// A sessão atual, se ela ainda for a que fez o pedido.
    fn sessao_de(&mut self, credencial: &Credencial) -> Option<&mut SessaoAberta> {
        match &mut self.tela {
            Tela::Sessao(sessao) if &sessao.credencial == credencial => Some(sessao),
            _ => None,
        }
    }

    /// Volta ao pareamento. A sessão sai de cena, o fluxo dela para e o cofre é esvaziado antes de
    /// qualquer outra coisa: um pareamento feito em seguida não corre o risco de ser apagado por
    /// uma limpeza atrasada.
    fn sair(&mut self, aviso: Option<SharedString>, cx: &mut Context<Self>) {
        // Quem chama é a recusa do token pelo servidor. Se nem apagar nem sobrescrever deu certo,
        // a sessão antiga volta na próxima abertura, e o servidor a recusa de novo.
        let _ = sessao::esquecer(self.cofre.as_ref());
        self.ir_ao_pareamento(aviso, None, cx);
    }

    fn ir_ao_pareamento(&mut self, aviso: Option<SharedString>, despareamento: Option<Despareamento>, cx: &mut Context<Self>) {
        // Os avisos do sistema eram da sessão que acabou.
        for aprovacao_id in std::mem::take(&mut self.avisados) {
            cx.dismiss_system_notification(&etiqueta_do_aviso(&aprovacao_id));
        }
        // Os rascunhos também: o que foi escrito para os bots de um pareamento que acabou não fica
        // no disco. A gravação marcada sai de cena com a sessão, logo abaixo, e não os traz de volta.
        if let Some(guarda) = &self.guarda {
            let _ = guarda.apagar();
        }
        let mut pareamento = Self::tela_de_pareamento(aviso, cx);
        pareamento.despareamento = despareamento.map(Box::new);
        self.foco_pendente = Some(pareamento.servidor.focus_handle(cx));
        self.tela = Tela::Pareamento(pareamento);
        cx.notify();
    }

    /// Trata a resposta de um pedido da sessão `credencial`. Devolve o valor se deu certo e a
    /// sessão ainda é a mesma; a recusa do token pelo servidor desfaz o pareamento.
    fn conferir<T>(&mut self, credencial: &Credencial, resposta: Result<T, ErroApi>, cx: &mut Context<Self>) -> Option<T> {
        self.sessao_de(credencial)?;
        match resposta {
            Ok(valor) => Some(valor),
            Err(ErroApi::NaoAutenticado) => {
                self.sair(Some(AVISO_DE_RECUSA.into()), cx);
                None
            }
            Err(erro) => {
                if let Some(sessao) = self.sessao_de(credencial) {
                    sessao.aviso = Some(mensagem_do_erro(&erro));
                }
                cx.notify();
                None
            }
        }
    }

    /// Busca a lista de bots. Se um evento mudar a lista durante a busca, o que chega pode ser mais
    /// velho que ele: só acrescenta o bot que faltava, e a busca é refeita.
    fn carregar_bots(&mut self, credencial: &Credencial, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let revisao = sessao.bots.revisao();
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_bots(&do_pedido),
            move |janela, resposta, cx| janela.ao_carregar_bots(&da_resposta, revisao, resposta, cx),
        );
    }

    fn ao_carregar_bots(&mut self, credencial: &Credencial, revisao: u64, resposta: Result<ListaBots, ErroApi>, cx: &mut Context<Self>) {
        let Some(lista) = self.conferir(credencial, resposta, cx) else { return };
        let Some(sessao) = self.sessao_de(credencial) else { return };
        if !sessao.bots.aplicar_lista(lista.bots, revisao) {
            // A seleção fica como está até chegar uma lista em dia.
            cx.notify();
            self.carregar_bots(credencial, cx);
            return;
        }
        let escolhido = sessao.selecionado.clone().filter(|id| sessao.bots.iter().any(|bot| &bot.id == id));
        let primeiro = sessao.bots.first().map(|bot| bot.id.clone());
        match escolhido.or(primeiro) {
            Some(id) => self.selecionar(credencial, id, cx),
            None => cx.notify(),
        }
    }

    fn selecionar(&mut self, credencial: &Credencial, bot_id: String, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        if sessao.selecionado.as_deref() != Some(bot_id.as_str()) {
            // O que está no campo é do bot que sai de cena: fica guardado com ele, e o campo passa a
            // mostrar o rascunho do bot que entra. Assim o texto de um nunca é enviado ao outro.
            let no_campo = sessao.compositor.read(cx).texto().to_owned();
            match sessao.selecionado.as_deref() {
                Some(anterior) => {
                    sessao.rascunhos_por_gravar |= sessao.rascunhos.editar(anterior, &no_campo);
                    let do_novo = sessao.rascunhos.texto(&bot_id).to_owned();
                    if do_novo != no_campo {
                        sessao.compositor.update(cx, |campo, cx| campo.definir(&do_novo, cx));
                    }
                }
                // A primeira seleção da sessão: não há de quem guardar. O campo mostra o rascunho
                // que ficou no disco de uma abertura anterior; o que a pessoa digitou antes de a
                // lista chegar fica no lugar dele.
                None if no_campo.is_empty() => {
                    let guardado = sessao.rascunhos.texto(&bot_id).to_owned();
                    if !guardado.is_empty() {
                        sessao.compositor.update(cx, |campo, cx| campo.definir(&guardado, cx));
                    }
                }
                None => {
                    sessao.rascunhos_por_gravar |= sessao.rascunhos.editar(&bot_id, &no_campo);
                }
            }
            sessao.conversa = Conversa::default();
            sessao.carregando_anteriores = false;
            sessao.selecionado = Some(bot_id.clone());
            sessao.parando = false;
            sessao.leitura.abrir_no_fim = true;
            sessao.leitura.novidade_abaixo = false;
        }
        cx.notify();
        self.agendar_gravacao_dos_rascunhos(cx);
        self.carregar_mensagens(credencial, bot_id, cx);
    }

    /// O campo mudou: o texto vai para o rascunho do bot selecionado.
    fn guardar_rascunho(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(bot_id) = sessao.selecionado.as_deref() else { return };
        sessao.rascunhos_por_gravar |= sessao.rascunhos.editar(bot_id, sessao.compositor.read(cx).texto());
        self.agendar_gravacao_dos_rascunhos(cx);
    }

    /// Marca a gravação dos rascunhos para quando a pessoa parar de digitar. Cada mudança adia a
    /// marcada; a que chega a sair grava o que houver no momento.
    fn agendar_gravacao_dos_rascunhos(&mut self, cx: &mut Context<Self>) {
        if self.guarda.is_none() {
            return;
        }
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if !sessao.rascunhos_por_gravar {
            return;
        }
        sessao._gravacao_dos_rascunhos = Some(cx.spawn(async move |janela, cx| {
            cx.background_executor().timer(ESPERA_PARA_GRAVAR).await;
            let _ = janela.update(cx, |janela, _| janela.gravar_rascunhos());
        }));
    }

    /// Grava agora os rascunhos da sessão, se mudaram desde a última vez. Se o disco ou a cifra
    /// recusarem, o texto continua no campo e na memória, e a próxima mudança tenta de novo.
    fn gravar_rascunhos(&mut self) {
        let (Some(guarda), Tela::Sessao(sessao)) = (&self.guarda, &mut self.tela) else { return };
        if std::mem::take(&mut sessao.rascunhos_por_gravar) && guarda.gravar(&sessao.dona, sessao.rascunhos.com_texto()).is_err() {
            sessao.rascunhos_por_gravar = true;
        }
    }

    /// O clique num bot da lista: troca de conversa e fecha o formulário, de bot ou do quadro, ou a
    /// tela "Motores", se estavam abertos. Quem estava no quadro volta à conversa.
    fn escolher_na_lista(&mut self, credencial: &Credencial, bot_id: String, cx: &mut Context<Self>) {
        if self.sessao_de(credencial).is_some_and(|sessao| sessao.formulario.is_some()) {
            self.fechar_formulario(cx);
        }
        // Quem escolheu um bot não é levado depois à tarefa que ainda estava sendo buscada.
        if let Some(sessao) = self.sessao_de(credencial) {
            sessao.aberturas_de_tarefa += 1;
        }
        self.fechar_motores(cx);
        self.fechar_formulario_do_quadro(cx);
        self.voltar_a_conversa(None, cx);
        self.selecionar(credencial, bot_id, cx);
    }

    fn carregar_mensagens(&mut self, credencial: &Credencial, bot_id: String, cx: &mut Context<Self>) {
        let (do_pedido, da_resposta, do_bot) = (credencial.clone(), credencial.clone(), bot_id.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_mensagens(&do_pedido, &bot_id),
            move |janela, resposta, cx| janela.ao_receber_pagina(&da_resposta, &do_bot, resposta, cx),
        );
    }

    /// A página mais recente da conversa de `bot_id` chegou. Ela pode ter sido montada antes de um
    /// evento que o fluxo já entregou: entra mensagem por mensagem, sem desfazer o que já terminou.
    fn ao_receber_pagina(
        &mut self,
        credencial: &Credencial,
        bot_id: &str,
        resposta: Result<ListaMensagens, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(pagina) = self.conferir(credencial, resposta, cx) else { return };
        let Some(sessao) = self.sessao_de(credencial) else { return };
        // Os pedidos já resolvidos da página valem seja qual for a conversa aberta agora. Um
        // servidor anterior a esse campo não o manda.
        sessao.aprovacoes.aplicar_resolvidas(pagina.aprovacoes.unwrap_or_default());
        for mensagem in &pagina.mensagens {
            sessao.terminados.registrar(mensagem);
        }
        // A resposta de um bot que a pessoa já deixou de olhar não entra na conversa do outro.
        if sessao.selecionado.as_deref() == Some(bot_id) {
            let ultima_antes = sessao.conversa.mensagens.last().cloned();
            sessao.conversa.aplicar_pagina_recente(pagina.mensagens, pagina.tem_mais);
            if std::mem::take(&mut sessao.leitura.abrir_no_fim) {
                ir_ao_fim(&mut sessao.leitura);
            } else {
                // Uma busca de novo, com a conversa já aberta: quem lia mais acima continua onde estava.
                let mudou_o_fim = sessao.conversa.mensagens.last() != ultima_antes.as_ref();
                acompanhar_o_fim(&mut sessao.leitura, mudou_o_fim);
            }
            cx.notify();
        }
    }

    /// O botão de descer: leva a conversa aberta ao fim.
    fn descer(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        ir_ao_fim(&mut sessao.leitura);
        cx.notify();
    }

    /// Busca a página anterior à mensagem mais antiga da conversa aberta, a pedido da pessoa.
    fn carregar_anteriores(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(bot_id) = sessao.selecionado.clone() else { return };
        let Some(antes) = sessao.conversa.cursor_das_anteriores() else { return };
        if sessao.carregando_anteriores {
            return;
        }
        sessao.carregando_anteriores = true;
        sessao.aviso = None;
        cx.notify();
        let credencial = sessao.credencial.clone();
        let (do_pedido, da_resposta, do_bot) = (credencial.clone(), credencial, bot_id.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_mensagens_anteriores(&do_pedido, &bot_id, antes),
            move |janela, resposta, cx| janela.ao_receber_anteriores(&da_resposta, &do_bot, antes, resposta, cx),
        );
    }

    /// A página anterior a `antes` chegou. O que o fluxo trouxe durante o pedido fica como está,
    /// e a leitura continua na mensagem em que a pessoa estava.
    fn ao_receber_anteriores(
        &mut self,
        credencial: &Credencial,
        bot_id: &str,
        antes: u64,
        resposta: Result<ListaMensagens, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        if let Some(sessao) = self.sessao_de(credencial)
            && sessao.selecionado.as_deref() == Some(bot_id)
        {
            sessao.carregando_anteriores = false;
            cx.notify();
        }
        let Some(pagina) = self.conferir(credencial, resposta, cx) else { return };
        let Some(sessao) = self.sessao_de(credencial) else { return };
        sessao.aprovacoes.aplicar_resolvidas(pagina.aprovacoes.unwrap_or_default());
        if sessao.selecionado.as_deref() == Some(bot_id) {
            let onde_estava = sessao.conversa.mensagens.first().map(|primeira| primeira.id.clone());
            let da_conversa = sessao.aprovacoes.da_conversa_do_bot(bot_id);
            if sessao.conversa.aplicar_pagina_anterior(antes, pagina.mensagens, pagina.tem_mais)
                && let Some(mensagem_id) = onde_estava
                && let Some(posicao) = posicao_na_conversa(
                    &sessao.conversa,
                    &da_conversa,
                    0,
                    |item| matches!(item, Item::Mensagem(mensagem) if mensagem.id == mensagem_id),
                )
            {
                // As mensagens novas entram acima; a que estava no alto da lista continua no alto.
                sessao.leitura.rolagem.scroll_to_top_of_item(posicao);
            }
        }
        cx.notify();
    }

    /// Começa o envio do que está no campo ao bot selecionado. O texto continua no campo: só sai
    /// quando o servidor aceitar.
    fn comecar_envio(&mut self, cx: &mut Context<Self>) -> Option<(Credencial, Envio)> {
        let Tela::Sessao(sessao) = &mut self.tela else { return None };
        let bot_id = sessao.selecionado.clone()?;
        sessao.rascunhos.editar(&bot_id, sessao.compositor.read(cx).texto());
        let envio = sessao.rascunhos.comecar_envio(&bot_id)?;
        sessao.aviso = None;
        cx.notify();
        Some((sessao.credencial.clone(), envio))
    }

    /// Enter no campo e o botão "Enviar" chegam aqui, e seguem a mesma regra.
    fn enviar(&mut self, cx: &mut Context<Self>) {
        let Some((credencial, envio)) = self.comecar_envio(cx) else { return };
        let (do_pedido, bot_id, pedido) = (credencial.clone(), envio.bot_id().to_owned(), PedidoTurno { texto: envio.texto().to_owned() });
        self.em_segundo_plano(
            cx,
            move |api| api.enviar_turno(&do_pedido, &bot_id, &pedido),
            move |janela, resposta, cx| janela.ao_enviar(&credencial, &envio, resposta, cx),
        );
    }

    /// A resposta de um envio. Recusa e falha de rede deixam o texto no campo, com o aviso do
    /// motivo. No aceite, sai do campo só o que foi enviado: o que a pessoa digitou depois fica.
    fn ao_enviar(&mut self, credencial: &Credencial, envio: &Envio, resposta: Result<RespostaTurno, ErroApi>, cx: &mut Context<Self>) {
        let sem_confirmacao = matches!(resposta, Err(ErroApi::Prazo));
        // O servidor sabe de um turno que o app não via: a lista de bots conserta o "respondendo".
        let turno_que_nao_se_via = matches!(&resposta, Err(ErroApi::Servidor { codigo, .. }) if codigo == "turno_em_andamento");
        let aceito = self.conferir(credencial, resposta, cx);
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Some(turno) = aceito else {
            sessao.rascunhos.recusar(envio);
            if sem_confirmacao {
                // A resposta não chegou a tempo, mas o servidor pode ter criado o turno: a conversa é
                // buscada de novo, para a pessoa ver o que chegou. Uma mensagem igual nela não
                // confirma o envio, porque pode ter vindo de outro aparelho: o texto fica no campo,
                // e quem decide se manda de novo é a pessoa. A mesma regra do app de celular.
                sessao.aviso = Some(AVISO_SEM_CONFIRMACAO.into());
                let bot_id = envio.bot_id().to_owned();
                if sessao.selecionado.as_deref() == Some(bot_id.as_str()) {
                    self.carregar_mensagens(credencial, bot_id, cx);
                }
                self.carregar_bots(credencial, cx);
            } else if turno_que_nao_se_via {
                self.carregar_bots(credencial, cx);
            }
            return;
        };
        let bot_id = envio.bot_id();
        let na_tela = sessao.selecionado.as_deref() == Some(bot_id);
        if na_tela {
            sessao.rascunhos.editar(bot_id, sessao.compositor.read(cx).texto());
        }
        sessao.rascunhos.aceitar(envio);
        // O que foi enviado sai também do disco.
        sessao.rascunhos_por_gravar = true;
        if na_tela {
            let fica = sessao.rascunhos.texto(bot_id).to_owned();
            if sessao.compositor.read(cx).texto() != fica {
                sessao.compositor.update(cx, |campo, cx| campo.definir(&fica, cx));
            }
        }
        // O fim deste turno pode ter chegado pelo fluxo antes do aceite: aí o bot já não responde.
        if !sessao.terminados.ja_terminou(&turno.bot) {
            sessao.bots.marcar_turno(bot_id, true);
        }
        if na_tela {
            sessao.conversa.registrar_turno(turno);
            // Quem acabou de enviar quer ver a resposta chegar.
            ir_ao_fim(&mut sessao.leitura);
        }
        cx.notify();
        self.agendar_gravacao_dos_rascunhos(cx);
    }

    /// Para a resposta em andamento do bot selecionado.
    fn parar(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(bot_id) = sessao.selecionado.clone() else { return };
        if sessao.parando {
            return;
        }
        sessao.parando = true;
        sessao.aviso = None;
        cx.notify();
        let credencial = sessao.credencial.clone();
        let (do_pedido, da_resposta, do_bot) = (credencial.clone(), credencial, bot_id.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.parar_turno(&do_pedido, &bot_id),
            move |janela, resposta, cx| {
                if let Some(sessao) = janela.sessao_de(&da_resposta)
                    && sessao.selecionado.as_deref() == Some(do_bot.as_str())
                {
                    sessao.parando = false;
                }
                // A resposta terminou sozinha antes de o pedido chegar: não há o que avisar.
                let ja_tinha_terminado = matches!(&resposta, Err(ErroApi::Servidor { codigo, .. }) if codigo == "sem_turno_ativo");
                if !ja_tinha_terminado {
                    janela.conferir(&da_resposta, resposta, cx);
                }
                cx.notify();
            },
        );
    }

    fn desparear(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let credencial = sessao.credencial.clone();
        // A sessão local acaba de qualquer jeito, com o cofre esvaziado antes de qualquer outra
        // coisa. O que não der certo, no cofre ou no servidor, fica dito na tela de pareamento.
        let (despareamento, tentativa) = Despareamento::comecar(credencial.clone(), self.cofre.as_ref());
        self.ir_ao_pareamento(None, Some(despareamento), cx);
        self.revogar_despareado(credencial, tentativa, cx);
    }

    fn revogar_despareado(&mut self, credencial: Credencial, tentativa: u32, cx: &mut Context<Self>) {
        let da_resposta = credencial.clone();
        self.em_segundo_plano(
            cx,
            move |api| api.revogar_dispositivo(&credencial),
            move |janela, resposta, cx| {
                // Vale só para o despareamento desta credencial, se a tela ainda for a dele.
                let Tela::Pareamento(tela) = &mut janela.tela else { return };
                let Some(despareamento) = tela.despareamento.as_mut().filter(|em_curso| em_curso.credencial() == &da_resposta) else {
                    return;
                };
                despareamento.ao_revogar(tentativa, &resposta);
                if despareamento.concluido() {
                    tela.despareamento = None;
                }
                cx.notify();
            },
        );
    }

    /// Repete o que falhou no despareamento: apagar o cofre, avisar o servidor, ou os dois.
    fn tentar_desparear_de_novo(&mut self, cx: &mut Context<Self>) {
        let Tela::Pareamento(tela) = &mut self.tela else { return };
        let Some(despareamento) = tela.despareamento.as_mut() else { return };
        let nova_tentativa = despareamento.tentar_de_novo(self.cofre.as_ref());
        let credencial = despareamento.credencial().clone();
        if despareamento.concluido() {
            tela.despareamento = None;
        }
        if let Some(tentativa) = nova_tentativa {
            self.revogar_despareado(credencial, tentativa, cx);
        }
        cx.notify();
    }

    // --- Aprovações ---------------------------------------------------------------

    /// Busca os pedidos pendentes, numa rodada nova que desliga a tentativa marcada. Se a busca
    /// falha, tenta de novo sozinha, com espera crescente, até dar certo ou a sessão acabar.
    fn carregar_aprovacoes(&mut self, credencial: &Credencial, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let rodada = sessao.recarga_de_aprovacoes.pedir();
        sessao._espera_de_aprovacoes = None;
        self.buscar_aprovacoes(credencial, rodada, cx);
    }

    /// Se um evento de aprovação chegar durante a busca, a lista pode ser mais velha que ele: ela só
    /// acrescenta o que faltava, e a busca é refeita.
    fn buscar_aprovacoes(&mut self, credencial: &Credencial, rodada: u64, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let revisao = sessao.aprovacoes.revisao();
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_aprovacoes(&do_pedido),
            move |janela, resposta, cx| janela.ao_buscar_aprovacoes(&da_resposta, rodada, revisao, resposta, cx),
        );
    }

    fn ao_buscar_aprovacoes(
        &mut self,
        credencial: &Credencial,
        rodada: u64,
        revisao: u64,
        resposta: Result<ListaAprovacoes, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let lista = match resposta {
            Ok(lista) => lista,
            // A recusa do token segue o caminho de todos os pedidos: desfaz o pareamento.
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<ListaAprovacoes>(credencial, Err(ErroApi::NaoAutenticado), cx);
                return;
            }
            Err(_) => {
                let Some(sessao) = self.sessao_de(credencial) else { return };
                // A falha de uma rodada que já não vale não marca tentativa nenhuma.
                let Some(espera) = sessao.recarga_de_aprovacoes.ao_falhar(rodada) else { return };
                sessao.carga_de_aprovacoes = Carga::Falhou;
                let da_espera = credencial.clone();
                sessao._espera_de_aprovacoes = Some(cx.spawn(async move |janela, cx| {
                    cx.background_executor().timer(espera).await;
                    janela.update(cx, |janela, cx| janela.tentar_aprovacoes_de_novo(&da_espera, rodada, cx)).ok();
                }));
                cx.notify();
                return;
            }
        };
        let Some(sessao) = self.sessao_de(credencial) else { return };
        sessao.carga_de_aprovacoes = Carga::Pronta;
        let em_dia = sessao.aprovacoes.aplicar_pendentes(lista.aprovacoes, revisao);
        cx.notify();
        if !em_dia {
            self.carregar_aprovacoes(credencial, cx);
        }
    }

    /// "Buscar pedidos de novo": uma rodada nova, na hora, sem esperar a tentativa marcada.
    fn buscar_pedidos_agora(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let credencial = sessao.credencial.clone();
        self.carregar_aprovacoes(&credencial, cx);
    }

    /// A tentativa marcada depois de uma falha. Só sai se a rodada dela ainda for a atual.
    fn tentar_aprovacoes_de_novo(&mut self, credencial: &Credencial, rodada: u64, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        if sessao.recarga_de_aprovacoes.vale(rodada) {
            self.buscar_aprovacoes(credencial, rodada, cx);
        }
    }

    /// Aprova ou nega um pedido. A decisão só vale quando o servidor responde.
    fn decidir(&mut self, aprovacao_id: String, decisao: DecisaoAprovacaoDecisao, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if !sessao.decidindo.insert(aprovacao_id.clone()) {
            return;
        }
        sessao.aviso = None;
        cx.notify();
        let credencial = sessao.credencial.clone();
        let (do_pedido, da_resposta, do_pedido_de_aprovacao) = (credencial.clone(), credencial, aprovacao_id.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.decidir_aprovacao(&do_pedido, &do_pedido_de_aprovacao, &DecisaoAprovacao { decisao }),
            move |janela, resposta, cx| {
                let Some(sessao) = janela.sessao_de(&da_resposta) else { return };
                sessao.decidindo.remove(&aprovacao_id);
                cx.notify();
                if matches!(&resposta, Err(ErroApi::Servidor { codigo, .. }) if codigo == "ja_resolvida" || codigo == "nao_encontrado") {
                    // Outro aparelho decidiu antes, ou o pedido expirou: a lista do servidor diz o que ainda espera.
                    sessao.aviso = Some("Este pedido já tinha sido resolvido.".into());
                    janela.carregar_aprovacoes(&da_resposta, cx);
                    return;
                }
                let Some(resolvida) = janela.conferir(&da_resposta, resposta, cx) else { return };
                janela.recolher_aviso(&resolvida.id, cx);
                if let Some(sessao) = janela.sessao_de(&da_resposta) {
                    sessao.aprovacoes.aplicar_decisao(resolvida);
                }
            },
        );
    }

    /// Avisa pelo sistema que um bot parou à espera da pessoa. Quem está com a janela na frente
    /// já vê o cartão ou a marca na lista de bots. O aviso não leva o conteúdo do pedido, que
    /// pode ter dado sensível e apareceria na tela de bloqueio: a decisão é no cartão.
    fn avisar_pedido(&mut self, aprovacao: &Aprovacao, cx: &mut Context<Self>) {
        if self.na_frente || aprovacao.estado != AprovacaoEstado::Pendente {
            return;
        }
        let Tela::Sessao(sessao) = &self.tela else { return };
        if sessao.aprovacoes.obter(&aprovacao.id).is_none_or(|guardada| guardada.estado != AprovacaoEstado::Pendente) {
            return;
        }
        let bot = sessao.bots.iter().find(|bot| bot.id == aprovacao.bot_id).map_or("Um bot", |bot| bot.nome.as_str());
        cx.show_system_notification(SystemNotification {
            tag: etiqueta_do_aviso(&aprovacao.id).into(),
            title: format!("{bot} pede aprovação").into(),
            body: format!("Quer usar {}. Abra o awikabot para ver o pedido e decidir.", aprovacao.ferramenta).into(),
            actions: Vec::new(),
        });
        self.avisados.insert(aprovacao.id.clone());
        let desta_janela = self.desta_janela;
        cx.defer(move |cx| {
            let _ = desta_janela.update(cx, |_, window, _| window.request_attention());
        });
    }

    fn recolher_aviso(&mut self, aprovacao_id: &str, cx: &mut Context<Self>) {
        if self.avisados.remove(aprovacao_id) {
            cx.dismiss_system_notification(&etiqueta_do_aviso(aprovacao_id));
        }
    }

    fn ao_mudar_de_plano(&mut self, na_frente: bool, cx: &mut Context<Self>) {
        self.na_frente = na_frente;
        if na_frente {
            // De volta ao app, os avisos já cumpriram o papel.
            for aprovacao_id in std::mem::take(&mut self.avisados) {
                cx.dismiss_system_notification(&etiqueta_do_aviso(&aprovacao_id));
            }
        }
    }

    /// A pessoa fechou a janela com o ícone na bandeja: ela some da tela e da barra de tarefas, e
    /// os pedidos que chegarem viram aviso do sistema.
    fn ir_para_a_bandeja(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        bandeja::esconder(window);
        self.presenca = Presenca::Escondida;
        self.ao_mudar_de_plano(false, cx);
        cx.notify();
    }

    /// Mostra a janela, se estava na bandeja, e a traz para a frente.
    fn trazer_para_a_frente(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A janela que nunca apareceu a GPUI põe na tela ao ativá-la, no lugar e no tamanho
        // pedidos na abertura; a escondida depois de aparecer volta como estava.
        if self.presenca == Presenca::Escondida {
            bandeja::mostrar(window);
        }
        self.presenca = Presenca::NaTela;
        window.activate_window();
        cx.activate(true);
        cx.notify();
    }

    /// A pessoa clicou num aviso do sistema: a janela vem para a frente, onde está o cartão do
    /// pedido, também se estava na bandeja. O cartão de um pedido feito numa conversa fica na
    /// conversa do bot; o de um pedido de tarefa, só na tarefa aberta.
    fn ao_responder_aviso(&mut self, resposta: &SystemNotificationResponse, window: &mut Window, cx: &mut Context<Self>) {
        let Some(aprovacao_id) = resposta.tag.strip_prefix(ETIQUETA_DE_APROVACAO) else { return };
        self.trazer_para_a_frente(window, cx);
        self.avisados.remove(aprovacao_id);
        self.fechar_motores(cx);
        self.fechar_formulario_do_quadro(cx);
        // A tela de templates fica por cima da tarefa: com ela aberta, o cartão não estaria à vista.
        self.fechar_templates(cx);
        let Tela::Sessao(sessao) = &self.tela else { return };
        let credencial = sessao.credencial.clone();
        let do_pedido = sessao.aprovacoes.obter(aprovacao_id).map(|aprovacao| (aprovacao.bot_id.clone(), aprovacao.tarefa_id.clone()));
        match do_pedido {
            Some((bot_id, Some(tarefa_id))) => self.ir_a_tarefa(&credencial, &tarefa_id, Some(aprovacao_id), &bot_id, cx),
            Some((bot_id, None)) => self.ir_a_conversa_do_bot(&credencial, bot_id, cx),
            None => self.voltar_a_conversa(None, cx),
        }
    }

    /// Leva a pessoa à conversa de um bot, de onde quer que ela esteja no quadro.
    fn ir_a_conversa_do_bot(&mut self, credencial: &Credencial, bot_id: String, cx: &mut Context<Self>) {
        self.voltar_a_conversa(None, cx);
        self.selecionar(credencial, bot_id, cx);
    }

    // --- Formulário de bot --------------------------------------------------------

    /// Abre o formulário no lugar da conversa: vazio para um bot novo, ou com os dados do bot.
    fn abrir_formulario(&mut self, bot: Option<Bot>, cx: &mut Context<Self>) {
        let Tela::Sessao(_) = &self.tela else { return };
        let campos = bot.as_ref().map(campos_do_bot).unwrap_or_default();
        let nome = cx.new(|cx| {
            let mut campo = CampoDeTexto::new("Como o bot aparece na lista", limites::NOME_BOT, cx);
            campo.definir(&campos.nome, cx);
            campo
        });
        let modelo = cx.new(|cx| {
            let mut campo = CampoDeTexto::new("Padrão do motor", limites::MODELO, cx);
            campo.definir(&campos.modelo, cx);
            campo
        });
        // Nas instruções, Enter quebra a linha: o que salva é o botão, ou Enter nos outros campos.
        let instrucoes = cx.new(|cx| {
            let mut campo = CampoDeTexto::area("O que este bot precisa saber e como deve agir", limites::INSTRUCOES, (6, 14), false, cx);
            campo.definir(&campos.instrucoes, cx);
            campo
        });
        let assinaturas =
            [&nome, &modelo].map(|campo| cx.subscribe(campo, |janela: &mut Self, _, _: &Confirmado, cx| janela.salvar_bot(cx))).into();
        self.foco_pendente = Some(nome.focus_handle(cx));
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let credencial = sessao.credencial.clone();
        // O formulário toma o lugar da tela "Motores", se ela estava aberta.
        sessao.motores = None;
        sessao.formulario = Some(Formulario {
            bot,
            nome,
            modelo,
            instrucoes,
            motor: campos.motor,
            esforco: campos.esforco,
            cor: campos.cor,
            acesso: campos.acesso,
            erros: ErrosBot::default(),
            ocupado: false,
            aviso: None,
            _assinaturas: assinaturas,
        });
        self.carregar_catalogo(&credencial, cx);
        cx.notify();
    }

    /// Busca o catálogo de novo a cada formulário: um servidor atualizado pode ter mudado as listas.
    fn carregar_catalogo(&mut self, credencial: &Credencial, cx: &mut Context<Self>) {
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.catalogo(&do_pedido),
            move |janela, resposta, cx| match resposta {
                Ok(catalogo) => {
                    if let Some(sessao) = janela.sessao_de(&da_resposta) {
                        sessao.catalogo = Some(catalogo);
                        cx.notify();
                    }
                }
                Err(ErroApi::NaoAutenticado) => {
                    janela.conferir::<Catalogo>(&da_resposta, Err(ErroApi::NaoAutenticado), cx);
                }
                // Sem catálogo o formulário funciona: um servidor anterior à rota responde 404.
                Err(_) => {}
            },
        );
    }

    /// Um item da lista de modelos: o campo fica com o modelo dele, e "Auto" o esvazia.
    fn escolher_modelo(&mut self, valor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        formulario.modelo.update(cx, |campo, cx| campo.definir(valor, cx));
        cx.notify();
    }

    /// "Outro": o teclado vai ao campo do modelo, que perde o modelo da lista, se era um.
    fn escolher_outro_modelo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        let opcoes = opcoes_de_modelo(sessao.catalogo.as_ref(), &formulario.motor);
        if let Some(texto) = texto_ao_escolher_outro(formulario.modelo.read(cx).texto(), &opcoes) {
            formulario.modelo.update(cx, |campo, cx| campo.definir(&texto, cx));
        }
        self.foco_pendente = Some(formulario.modelo.focus_handle(cx));
        cx.notify();
    }

    /// Só ao criar: o motor de um bot não muda.
    fn escolher_motor(&mut self, motor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        if formulario.bot.is_some() {
            return;
        }
        let atuais = CamposBot {
            modelo: formulario.modelo.read(cx).texto().to_owned(),
            motor: formulario.motor.clone(),
            esforco: formulario.esforco.clone(),
            ..CamposBot::default()
        };
        let trocados = trocar_motor(sessao.catalogo.as_ref(), &atuais, motor);
        if trocados.modelo != atuais.modelo {
            formulario.modelo.update(cx, |campo, cx| campo.definir(&trocados.modelo, cx));
        }
        formulario.motor = trocados.motor;
        formulario.esforco = trocados.esforco;
        cx.notify();
    }

    fn escolher_esforco(&mut self, valor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        formulario.esforco = valor.to_owned();
        cx.notify();
    }

    /// `None` é a cor automática.
    fn escolher_cor(&mut self, cor: Option<CorDeBot>, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        formulario.cor = cor;
        cx.notify();
    }

    /// Vale para qualquer motor, ao criar e ao editar: quem diz se a chave existe é o servidor, ao salvar.
    fn escolher_acesso_do_bot(&mut self, valor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        formulario.acesso = valor.to_owned();
        cx.notify();
    }

    fn editar_selecionado(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let bot = sessao.selecionado.as_ref().and_then(|id| sessao.bots.iter().find(|bot| &bot.id == id)).cloned();
        if bot.is_some() {
            self.abrir_formulario(bot, cx);
        }
    }

    fn fechar_formulario(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.formulario.take().is_some() {
            self.foco_pendente = Some(sessao.foco_do_lugar(&self.foco, cx));
            cx.notify();
        }
    }

    fn salvar_bot(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        if formulario.ocupado {
            return;
        }
        let campos = CamposBot {
            nome: formulario.nome.read(cx).texto().to_owned(),
            instrucoes: formulario.instrucoes.read(cx).texto().to_owned(),
            modelo: formulario.modelo.read(cx).texto().to_owned(),
            motor: formulario.motor.clone(),
            esforco: formulario.esforco.clone(),
            cor: formulario.cor,
            acesso: formulario.acesso.clone(),
        };
        formulario.aviso = None;
        let entrada = match validar_bot(&campos) {
            Ok(entrada) => entrada,
            Err(erros) => {
                // O teclado vai para o primeiro campo a corrigir.
                let a_corrigir = if erros.nome.is_some() {
                    &formulario.nome
                } else if erros.modelo.is_some() {
                    &formulario.modelo
                } else {
                    &formulario.instrucoes
                };
                self.foco_pendente = Some(a_corrigir.focus_handle(cx));
                formulario.erros = erros;
                cx.notify();
                return;
            }
        };
        formulario.erros = ErrosBot::default();
        let credencial = sessao.credencial.clone();
        let (do_pedido, da_resposta) = (credencial.clone(), credencial);
        let depois = move |janela: &mut Self, resposta: Result<Bot, ErroApi>, cx: &mut Context<Self>| {
            janela.ao_salvar_bot(&da_resposta, resposta, cx)
        };
        match &formulario.bot {
            None => {
                formulario.ocupado = true;
                self.em_segundo_plano(cx, move |api| api.criar_bot(&do_pedido, &entrada), depois);
            }
            Some(bot) => match edicao_do_bot(bot, &entrada) {
                // Nada mudou: salvar é só fechar.
                None => self.fechar_formulario(cx),
                Some(edicao) => {
                    formulario.ocupado = true;
                    let bot_id = bot.id.clone();
                    self.em_segundo_plano(cx, move |api| api.editar_bot(&do_pedido, &bot_id, &edicao), depois);
                }
            },
        }
        cx.notify();
    }

    fn ao_salvar_bot(&mut self, credencial: &Credencial, resposta: Result<Bot, ErroApi>, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        match resposta {
            Ok(bot) => {
                let id = bot.id.clone();
                sessao.bots.guardar(bot);
                self.fechar_formulario(cx);
                self.selecionar(credencial, id, cx);
            }
            // A recusa do token segue o caminho de todos os pedidos: desfaz o pareamento.
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<Bot>(credencial, Err(ErroApi::NaoAutenticado), cx);
            }
            // Os outros erros ficam no formulário, com o que a pessoa digitou.
            Err(erro) => {
                if let Some(formulario) = &mut sessao.formulario {
                    formulario.ocupado = false;
                    formulario.aviso = Some(mensagem_do_erro(&erro));
                }
                cx.notify();
            }
        }
    }

    // --- Motores -------------------------------------------------------------------

    /// Abre a tela "Motores" no lugar da conversa, ou do formulário, e busca o acesso de cada motor.
    fn abrir_motores(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.motores.is_some() {
            return;
        }
        sessao.formulario = None;
        sessao.aberturas_dos_motores += 1;
        sessao.motores = Some(TelaDeMotores { abertura: sessao.aberturas_dos_motores, estado: Motores::default(), chaves: Vec::new() });
        let credencial = sessao.credencial.clone();
        // O teclado sai do campo de mensagem, que deixa a tela; vai para o campo da primeira chave
        // quando a lista chegar.
        self.foco_pendente = Some(self.foco.clone());
        self.buscar_acessos(&credencial, cx);
        cx.notify();
    }

    fn fechar_motores(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.motores.take().is_some() {
            self.foco_pendente = Some(sessao.foco_do_lugar(&self.foco, cx));
            cx.notify();
        }
    }

    /// A tela "Motores" da sessão `credencial`, se ela ainda for a desta abertura.
    fn tela_de_motores(&mut self, credencial: &Credencial, abertura: u64) -> Option<&mut TelaDeMotores> {
        self.sessao_de(credencial)?.motores.as_mut().filter(|tela| tela.abertura == abertura)
    }

    /// Busca o acesso de cada motor. Uma busca pedida antes da resposta de um pedido da tela é
    /// mais velha que ela: não desfaz o que a resposta trouxe, e é refeita.
    fn buscar_acessos(&mut self, credencial: &Credencial, cx: &mut Context<Self>) {
        let Some(tela) = self.sessao_de(credencial).and_then(|sessao| sessao.motores.as_mut()) else { return };
        let (abertura, revisao) = (tela.abertura, tela.estado.buscar());
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_acessos(&do_pedido),
            move |janela, resposta, cx| janela.ao_buscar_acessos(&da_resposta, abertura, revisao, resposta, cx),
        );
    }

    fn ao_buscar_acessos(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        revisao: u64,
        resposta: Result<ListaAcessos, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        // A recusa do token segue o caminho de todos os pedidos: desfaz o pareamento.
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<ListaAcessos>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(tela) = self.tela_de_motores(credencial, abertura) else { return };
        let de_novo = tela.estado.aplicar_busca(resposta.map(|lista| lista.acessos), revisao);
        // Um campo de chave para cada motor da lista; o de um motor que continua fica com o que tinha.
        let mut antes = std::mem::take(&mut tela.chaves);
        let ordem: Vec<String> = tela.estado.acessos().iter().map(|acesso| acesso.motor.clone()).collect();
        for motor in ordem {
            let chave = match antes.iter().position(|chave| chave.motor == motor) {
                Some(posicao) => antes.swap_remove(posicao),
                None => {
                    let campo = cx.new(|cx| CampoDeTexto::mascarado("Cole aqui a chave de API", LIMITE_DO_CAMPO_DA_CHAVE, cx));
                    let do_campo = motor.clone();
                    // Enter no campo guarda a chave, como o botão.
                    let assinatura =
                        cx.subscribe(&campo, move |janela: &mut Self, _, _: &Confirmado, cx| janela.guardar_chave(&do_campo, cx));
                    CampoDaChave { motor, campo, _assinatura: assinatura }
                }
            };
            tela.chaves.push(chave);
        }
        cx.notify();
        if de_novo {
            self.buscar_acessos(credencial, cx);
        }
    }

    /// "Tentar de novo", quando a busca da lista falhou.
    fn buscar_acessos_de_novo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let credencial = sessao.credencial.clone();
        self.buscar_acessos(&credencial, cx);
        cx.notify();
    }

    /// "Assinatura" ou "Chave de API".
    fn escolher_acesso(&mut self, motor: &str, modo: ModoDeAcesso, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.motores else { return };
        if !tela.estado.pedir_escolha(motor, modo) {
            return;
        }
        let origem = PedidoDeMotor { credencial: sessao.credencial.clone(), abertura: tela.abertura, motor: motor.to_owned() };
        self.mandar_pedido_de_motor(
            origem,
            Operacao::Escolher(modo),
            None,
            move |api, credencial, motor| api.escolher_acesso(credencial, motor, modo),
            cx,
        );
    }

    /// "Guardar chave", ou Enter no campo da chave. A chave sai do campo só quando o servidor a guarda.
    fn guardar_chave(&mut self, motor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.motores else { return };
        let Some(campo) = tela.campo_da_chave(motor) else { return };
        let digitado = campo.read(cx).texto().to_owned();
        let Some(chave) = tela.estado.pedir_guardar(motor, &digitado) else {
            // Fora do formato: o motivo aparece no motor, e nada sai do app.
            cx.notify();
            return;
        };
        let origem = PedidoDeMotor { credencial: sessao.credencial.clone(), abertura: tela.abertura, motor: motor.to_owned() };
        self.mandar_pedido_de_motor(
            origem,
            Operacao::GuardarChave,
            Some(digitado),
            move |api, credencial, motor| api.guardar_chave(credencial, motor, &chave),
            cx,
        );
    }

    fn apagar_chave(&mut self, motor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.motores else { return };
        if !tela.estado.pedir_apagar(motor) {
            return;
        }
        let origem = PedidoDeMotor { credencial: sessao.credencial.clone(), abertura: tela.abertura, motor: motor.to_owned() };
        self.mandar_pedido_de_motor(origem, Operacao::ApagarChave, None, |api, credencial, motor| api.apagar_chave(credencial, motor), cx);
    }

    /// Manda o pedido de um motor, já marcado como em curso na tela, e leva a resposta à abertura da
    /// tela que o fez. `enviado` é o texto do campo da chave quando ela saiu.
    fn mandar_pedido_de_motor(
        &mut self,
        origem: PedidoDeMotor,
        operacao: Operacao,
        enviado: Option<String>,
        pedido: impl FnOnce(&Api, &Credencial, &str) -> Result<AcessoDoMotor, ErroApi> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let (credencial, motor) = (origem.credencial.clone(), origem.motor.clone());
        self.em_segundo_plano(
            cx,
            move |api| pedido(&api, &credencial, &motor),
            move |janela, resposta, cx| janela.ao_mudar_acesso(&origem, operacao, resposta, enviado.as_deref(), cx),
        );
    }

    /// A resposta de um pedido da tela "Motores".
    fn ao_mudar_acesso(
        &mut self,
        origem: &PedidoDeMotor,
        operacao: Operacao,
        resposta: Result<AcessoDoMotor, ErroApi>,
        enviado: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let PedidoDeMotor { credencial, abertura, motor } = origem;
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<AcessoDoMotor>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(tela) = self.tela_de_motores(credencial, *abertura) else { return };
        let depois = tela.estado.ao_responder(motor, operacao, resposta);
        if depois.limpar_o_campo
            && let Some(campo) = tela.campo_da_chave(motor).cloned()
            // Sai do campo a chave que foi guardada; o que a pessoa digitou depois de pedir fica.
            && Some(campo.read(cx).texto()) == enviado
        {
            campo.update(cx, |campo, cx| campo.definir("", cx));
        }
        cx.notify();
        if depois.buscar_a_lista {
            self.buscar_acessos(credencial, cx);
        }
    }

    // --- Fluxo de eventos ---------------------------------------------------------

    fn do_fluxo(&mut self, credencial: &Credencial, recebido: DoFluxo, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        match recebido {
            DoFluxo::Fim(FimDoFluxo::NaoAutenticado) => self.sair(Some(AVISO_DE_RECUSA.into()), cx),
            DoFluxo::Fim(FimDoFluxo::Parado) => {}
            DoFluxo::Sinal(Sinal::Conexao(conexao)) => {
                sessao.conexao = Some(conexao);
                cx.notify();
            }
            DoFluxo::Sinal(Sinal::Evento(evento)) => {
                match &evento {
                    Evento::BotSalvo { bot } => sessao.bots.guardar(bot.clone()),
                    Evento::TurnoIniciado { bot_id, .. } => sessao.bots.marcar_turno(bot_id, true),
                    Evento::TurnoTerminado { bot_id, mensagem } => {
                        sessao.terminados.registrar(mensagem);
                        sessao.bots.marcar_turno(bot_id, false);
                        if sessao.selecionado.as_deref() == Some(bot_id.as_str()) {
                            sessao.parando = false;
                        }
                    }
                    Evento::AprovacaoPedida { aprovacao } | Evento::AprovacaoResolvida { aprovacao } => {
                        sessao.aprovacoes.aplicar_evento(aprovacao.clone());
                    }
                    // O que é do quadro de tarefas é dele, logo abaixo.
                    Evento::Texto { .. }
                    | Evento::Ressincronizar
                    | Evento::TemplateSalvo { .. }
                    | Evento::TemplateApagado { .. }
                    | Evento::AmbienteSalvo { .. }
                    | Evento::AmbienteApagado { .. }
                    | Evento::TarefaSalva { .. }
                    | Evento::TarefaTurnoIniciado { .. }
                    | Evento::TarefaTexto { .. }
                    | Evento::TarefaTurnoTerminado { .. }
                    | Evento::EsteiraMudou { .. } => {}
                }
                // Todo evento passa pelo quadro, aberto ou não: a lateral conta as tarefas de cada
                // ambiente, e o quadro que abrir depois já está em dia.
                let no_quadro = sessao.quadro.aplicar_evento(&evento);
                let recarregar = match sessao.selecionado.clone() {
                    Some(bot_id) => (sessao.conversa.aplicar(&bot_id, &evento) == Efeito::Recarregar).then_some(bot_id),
                    None => None,
                };
                // Só o que é da conversa aberta mexe nela. Quem lia mais acima continua onde estava.
                if sessao.selecionado.as_deref().is_some_and(|bot_id| do_bot(&evento) == Some(bot_id)) {
                    acompanhar_o_fim(&mut sessao.leitura, true);
                }
                cx.notify();
                match &evento {
                    Evento::AprovacaoPedida { aprovacao } => self.avisar_pedido(aprovacao, cx),
                    Evento::AprovacaoResolvida { aprovacao } => self.recolher_aviso(&aprovacao.id, cx),
                    _ => {}
                }
                match &no_quadro {
                    EfeitoNoQuadro::AmbienteApagado(ambiente_id) => self.ao_apagar_ambiente(ambiente_id, cx),
                    // O template apagado sai do formulário de tarefa que estiver aberto.
                    EfeitoNoQuadro::Mudou | EfeitoNoQuadro::TarefaMudouDeColuna(_) => self.conferir_formulario_do_quadro(cx),
                    EfeitoNoQuadro::Nada => {}
                }
                // A tarefa aberta segue os eventos dela: a conversa, os pedidos e o histórico.
                self.tarefa_aberta_do_fluxo(credencial, &evento, &no_quadro, cx);
                if evento == Evento::Ressincronizar {
                    // O servidor avisou que este aparelho perdeu eventos: tudo é buscado de novo.
                    self.carregar_bots(credencial, cx);
                    self.carregar_aprovacoes(credencial, cx);
                    self.carregar_quadro(credencial, cx);
                } else if let Some(bot_id) = recarregar {
                    self.carregar_mensagens(credencial, bot_id, cx);
                }
            }
        }
    }

    // --- Teclado ------------------------------------------------------------------

    /// Os campos da tela, na ordem em que o Tab passa por eles.
    fn campos_em_ordem(&self, cx: &App) -> Vec<FocusHandle> {
        let campos: Vec<&Entity<CampoDeTexto>> = match &self.tela {
            Tela::Pareamento(tela) => vec![&tela.servidor, &tela.codigo, &tela.nome],
            Tela::Sessao(sessao) => match (&sessao.motores, &sessao.formulario, &sessao.formulario_do_quadro) {
                (Some(motores), ..) => motores.chaves.iter().map(|chave| &chave.campo).collect(),
                (None, Some(formulario), _) => vec![&formulario.nome, &formulario.modelo, &formulario.instrucoes],
                (None, None, Some(formulario)) => formulario.campos(),
                // A tela de templates: os dois campos do formulário, ou nenhum, na lista.
                (None, None, None) if sessao.tela_de_templates().is_some() => {
                    sessao.tela_de_templates().map(TelaDeTemplates::campos).unwrap_or_default()
                }
                (None, None, None) => match sessao.lugar {
                    Lugar::Conversa => vec![&sessao.compositor],
                    // O quadro não tem campo: o campo de mensagem não está na tela.
                    Lugar::Quadro(_) => Vec::new(),
                },
            },
        };
        campos.into_iter().map(|campo| campo.focus_handle(cx)).collect()
    }

    /// Por onde o Tab passa: os campos e, na conversa, os botões dos cartões de aprovação pendentes,
    /// na ordem em que estão na tela. Cada botão vem com o id do pedido que ele decide.
    fn percurso_do_tab(&self, cx: &App) -> Vec<(FocusHandle, Option<String>)> {
        let mut percurso: Vec<_> = self.campos_em_ordem(cx).into_iter().map(|campo| (campo, None)).collect();
        if let Tela::Sessao(sessao) = &self.tela {
            for aprovacao_id in cartoes_com_botoes(sessao) {
                if let Some(foco) = sessao.foco_dos_cartoes.get(&aprovacao_id) {
                    percurso.push((foco.aprovar.clone(), Some(aprovacao_id.clone())));
                    percurso.push((foco.negar.clone(), Some(aprovacao_id)));
                }
            }
        }
        percurso
    }

    /// Cria o foco dos botões de cada cartão que entrou na tela e solta o dos que saíram. Devolve
    /// `true` se o teclado estava num botão que saiu: ele não passa para o botão de outro pedido.
    fn acertar_foco_dos_cartoes(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let Tela::Sessao(sessao) = &mut self.tela else { return false };
        let na_tela = cartoes_com_botoes(sessao);
        let mut ficou_sem_botao = false;
        sessao.foco_dos_cartoes.retain(|aprovacao_id, foco| {
            let fica = na_tela.contains(aprovacao_id);
            ficou_sem_botao |= !fica && (foco.aprovar.is_focused(window) || foco.negar.is_focused(window));
            fica
        });
        for aprovacao_id in na_tela {
            sessao
                .foco_dos_cartoes
                .entry(aprovacao_id)
                .or_insert_with(|| FocoDoCartao { aprovar: cx.focus_handle(), negar: cx.focus_handle() });
        }
        ficou_sem_botao
    }

    fn andar_entre_campos(&mut self, para_frente: bool, window: &mut Window, cx: &mut Context<Self>) {
        let percurso = self.percurso_do_tab(cx);
        // Tela sem campo nem botão no percurso, como o quadro e a "Motores" sem lista: o Tab não
        // tem para onde ir.
        if percurso.is_empty() {
            return;
        }
        let quantos = percurso.len();
        let proximo = match percurso.iter().position(|(foco, _)| foco.is_focused(window)) {
            Some(atual) if para_frente => (atual + 1) % quantos,
            Some(atual) => (atual + quantos - 1) % quantos,
            None => 0,
        };
        let (foco, cartao) = &percurso[proximo];
        window.focus(foco, cx);
        // O cartão do botão que recebe o teclado vem para a tela: ninguém decide o que não está vendo.
        let (Some(aprovacao_id), Tela::Sessao(sessao)) = (cartao, &self.tela) else { return };
        match &sessao.lugar {
            Lugar::Conversa => {
                let Some(bot_id) = sessao.selecionado.as_deref() else { return };
                let da_conversa = sessao.aprovacoes.da_conversa_do_bot(bot_id);
                if let Some(posicao) = posicao_na_conversa(&sessao.conversa, &da_conversa, 0, |item| e_o_cartao(item, aprovacao_id)) {
                    sessao.leitura.rolagem.scroll_to_item(posicao);
                }
            }
            Lugar::Quadro(aberto) => {
                if let Some(tarefa) = aberto.tarefa_com_botoes() {
                    tarefa.rolar_ate_o_pedido(&sessao.aprovacoes, aprovacao_id);
                }
            }
        }
    }

    fn proximo_campo(&mut self, _: &ProximoCampo, window: &mut Window, cx: &mut Context<Self>) {
        self.andar_entre_campos(true, window, cx);
    }

    fn campo_anterior(&mut self, _: &CampoAnterior, window: &mut Window, cx: &mut Context<Self>) {
        self.andar_entre_campos(false, window, cx);
    }

    /// Esc fecha o que está por cima, uma camada por vez: a tela "Motores" ou o formulário de bot;
    /// sem eles, o formulário do quadro; e, no quadro, a tarefa arquivada aberta, a lista de
    /// arquivadas e a tarefa aberta, nessa ordem. Na conversa e nas colunas, não faz nada.
    fn cancelar(&mut self, _: &Cancelar, _: &mut Window, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        if sessao.motores.is_some() {
            self.fechar_motores(cx);
        } else if sessao.formulario.is_some() {
            self.fechar_formulario(cx);
        } else if sessao.tela_de_templates().is_some() {
            self.fechar_camada_de_templates(cx);
        } else if sessao.formulario_do_quadro.is_some() {
            self.fechar_formulario_do_quadro(cx);
        } else {
            self.fechar_camada_do_quadro(cx);
        }
    }

    /// Command+W no macOS: o mesmo que o botão de fechar da janela. Com o ícone na barra de menus
    /// ela só sai da tela; sem ele, fecha, e o app encerra.
    fn fechar_a_janela(&mut self, _: &FecharAJanela, window: &mut Window, cx: &mut Context<Self>) {
        if self.com_bandeja {
            self.ir_para_a_bandeja(window, cx);
        } else {
            window.remove_window();
        }
    }

    /// Recolhe a barra dos bots, ou a abre, pelo botão do rodapé dela ou pelo atalho.
    fn alternar_barra(&mut self, cx: &mut Context<Self>) {
        self.barra_recolhida = !self.barra_recolhida;
        self.barra_alternada = true;
        cx.notify();
    }

    fn alternar_barra_pelo_teclado(&mut self, _: &AlternarBarra, _: &mut Window, cx: &mut Context<Self>) {
        // Só há barra com a sessão aberta.
        if matches!(self.tela, Tela::Sessao(_)) {
            self.alternar_barra(cx);
        }
    }
}

/// Os pedidos pendentes cujos botões estão na tela, na ordem em que aparecem. É a única fonte dos
/// botões de decisão: o desenho só põe botões nos cartões desta lista, e o Tab só passa por eles.
///
/// - Na conversa do bot selecionado: os pedidos feitos nela. O de uma tarefa que o bot roda não
///   entra: a conversa dele só aponta para a tarefa.
/// - Na tarefa aberta do quadro, sem a lista de arquivadas por cima: os pedidos daquela tarefa.
/// - Com um formulário, a tela "Motores" ou a de templates por cima, nas colunas, nas arquivadas, ou
///   com a decisão a caminho do servidor: nenhum.
fn cartoes_com_botoes(sessao: &SessaoAberta) -> Vec<String> {
    if sessao.com_algo_por_cima() {
        return Vec::new();
    }
    let (conversa, da_conversa) = match &sessao.lugar {
        Lugar::Conversa => {
            let Some(bot) = sessao.selecionado.as_ref().and_then(|id| sessao.bots.iter().find(|bot| &bot.id == id)) else {
                return Vec::new();
            };
            (&sessao.conversa, sessao.aprovacoes.da_conversa_do_bot(&bot.id))
        }
        Lugar::Quadro(aberto) => {
            let Some(tarefa) = aberto.tarefa_com_botoes() else { return Vec::new() };
            (&tarefa.conversa, sessao.aprovacoes.da_tarefa(&tarefa.tarefa_id))
        }
    };
    intercalar(&conversa.mensagens, &da_conversa)
        .into_iter()
        .filter_map(|item| match item {
            Item::Aprovacao(aprovacao) if aprovacao.estado == AprovacaoEstado::Pendente && !sessao.decidindo.contains(&aprovacao.id) => {
                Some(aprovacao.id.clone())
            }
            _ => None,
        })
        .collect()
}

/// Em que filho da lista de mensagens da tela está um item de uma conversa, a do bot ou a de uma
/// tarefa aberta, com os pedidos dela. `antes_dos_itens` conta os filhos fixos que a lista tem
/// antes da conversa; o botão das mensagens anteriores, quando existe, vem logo depois deles.
fn posicao_na_conversa(
    conversa: &Conversa,
    da_conversa: &[&Aprovacao],
    antes_dos_itens: usize,
    e_o_item: impl Fn(&Item<'_>) -> bool,
) -> Option<usize> {
    let posicao = intercalar(&conversa.mensagens, da_conversa).iter().position(e_o_item)?;
    Some(antes_dos_itens + usize::from(conversa.tem_mais) + posicao)
}

/// O item é o cartão deste pedido.
fn e_o_cartao(item: &Item<'_>, aprovacao_id: &str) -> bool {
    matches!(item, Item::Aprovacao(aprovacao) if aprovacao.id == aprovacao_id)
}

/// O bot de quem é o evento, quando é de um bot só.
fn do_bot(evento: &Evento) -> Option<&str> {
    match evento {
        Evento::BotSalvo { bot } => Some(&bot.id),
        Evento::TurnoIniciado { bot_id, .. } | Evento::Texto { bot_id, .. } | Evento::TurnoTerminado { bot_id, .. } => Some(bot_id),
        Evento::AprovacaoPedida { aprovacao } | Evento::AprovacaoResolvida { aprovacao } => Some(&aprovacao.bot_id),
        // O turno de uma tarefa não mexe na conversa do bot: quem diz que ele ficou ocupado é o
        // `bot_salvo` que o servidor manda junto.
        Evento::Ressincronizar
        | Evento::TemplateSalvo { .. }
        | Evento::TemplateApagado { .. }
        | Evento::AmbienteSalvo { .. }
        | Evento::AmbienteApagado { .. }
        | Evento::TarefaSalva { .. }
        | Evento::TarefaTurnoIniciado { .. }
        | Evento::TarefaTexto { .. }
        | Evento::TarefaTurnoTerminado { .. }
        | Evento::EsteiraMudou { .. } => None,
    }
}

/// Quanto acima do fim a conversa ainda conta como no fim: o resto de uma linha.
const FOLGA_DO_FIM: f32 = 24.;

/// A rolagem está no fim, ou tudo cabe na tela. O deslocamento fica mais negativo à medida que a
/// conversa desce, e no fim vale o máximo com o sinal trocado.
fn esta_no_fim(deslocamento: gpui::Pixels, maximo: gpui::Pixels) -> bool {
    -deslocamento >= maximo - px(FOLGA_DO_FIM)
}

/// Pelo último desenho da conversa: é ele que diz onde a pessoa estava antes do que acabou de chegar.
fn no_fim(rolagem: &ScrollHandle) -> bool {
    esta_no_fim(rolagem.offset().y, rolagem.max_offset().y)
}

fn ir_ao_fim(leitura: &mut Leitura) {
    leitura.rolagem.scroll_to_bottom();
    leitura.novidade_abaixo = false;
    leitura.rolando_ao_fim = true;
}

/// Mudou a conversa aberta. Quem estava no fim continua nele, vendo o que chega; quem lia mais
/// acima continua onde estava, e o botão de descer avisa que há novidade.
fn acompanhar_o_fim(leitura: &mut Leitura, ha_novidade: bool) {
    if no_fim(&leitura.rolagem) {
        ir_ao_fim(leitura);
    } else if ha_novidade {
        leitura.novidade_abaixo = true;
    }
}

/// No começo de um desenho. Devolve `true` se a conversa foi mandada ao fim e ainda não foi
/// desenhada lá: este desenho não mostra o botão de descer. Quem desceu até o fim já viu a novidade.
fn acertar_leitura(leitura: &mut Leitura) -> bool {
    let descendo = std::mem::take(&mut leitura.rolando_ao_fim);
    if leitura.novidade_abaixo && no_fim(&leitura.rolagem) {
        leitura.novidade_abaixo = false;
    }
    descendo
}

/// O bot ainda está respondendo: é quando o botão de enviar dá lugar ao de parar.
fn respondendo(bot: &Bot, conversa: &Conversa) -> bool {
    bot.turno_ativo || conversa.mensagens.last().is_some_and(|ultima| ultima.estado == MensagemEstado::EmAndamento)
}

// --- Desenho ------------------------------------------------------------------

pub(crate) fn botao(id: impl Into<ElementId>, rotulo: impl Into<SharedString>, principal: bool) -> gpui::Stateful<gpui::Div> {
    let base = div().id(id).h(px(30.)).px_3().flex().items_center().justify_center().rounded_md().cursor_pointer().child(rotulo.into());
    if principal {
        base.bg(tema::destaque()).text_color(tema::texto_no_destaque()).font_weight(gpui::FontWeight::SEMIBOLD)
    } else {
        base.bg(tema::elevado()).border_1().border_color(tema::borda_de_controle()).hover(|estilo| estilo.bg(tema::sob_o_mouse()))
    }
}

fn rotulo_do_campo(texto: &'static str) -> gpui::Div {
    div().text_size(px(tema::TAMANHO_PEQUENO)).text_color(tema::texto_secundario()).child(texto)
}

pub(crate) fn texto_pequeno(texto: impl Into<SharedString>, cor: gpui::Rgba) -> gpui::Div {
    div().text_size(px(tema::TAMANHO_PEQUENO)).text_color(cor).child(texto.into())
}

/// Um campo do formulário: rótulo, o campo, uma explicação e o erro de validação, se houver.
fn campo_do_formulario(
    rotulo: &'static str,
    campo: &Entity<CampoDeTexto>,
    explicacao: Option<&'static str>,
    erro: Option<&String>,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(rotulo_do_campo(rotulo))
        .child(campo.clone())
        .children(explicacao.map(|texto| texto_pequeno(texto, tema::texto_apagado())))
        .children(erro.map(|texto| texto_pequeno(texto.clone(), tema::estado_de_erro())))
}

fn rotulo_do_estado(mensagem: &Mensagem) -> Option<(&'static str, gpui::Rgba)> {
    match mensagem.estado {
        MensagemEstado::Completa => None,
        MensagemEstado::EmAndamento => Some(("Respondendo…", tema::texto_secundario())),
        MensagemEstado::Parada => Some(("Resposta interrompida", tema::estado_de_aviso())),
        MensagemEstado::Falhou => Some(("A resposta falhou", tema::estado_de_erro())),
    }
}

/// A largura da barra dos bots aberta e recolhida.
const LARGURA_DA_BARRA: f32 = 240.;
const LARGURA_DA_BARRA_RECOLHIDA: f32 = 56.;
/// Quanto a barra leva para mudar de largura.
const TROCA_DA_BARRA: Duration = Duration::from_millis(220);

/// O texto que aparece ao parar o mouse num botão sem rótulo.
struct Dica(SharedString);

impl Render for Dica {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(tema::elevado())
            .border_1()
            .border_color(tema::borda_de_controle())
            .text_size(px(tema::TAMANHO_PEQUENO))
            .text_color(tema::texto())
            .child(self.0.clone())
    }
}

fn dica(texto: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let texto = texto.into();
    move |_, cx| cx.new(|_| Dica(texto.clone())).into()
}

/// Um botão só com ícone. O nome dele vem na dica.
fn botao_de_icone(id: impl Into<ElementId>, icone: Icone, nome: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .hover(|estilo| estilo.bg(tema::sob_o_mouse()))
        .child(desenho::icone(icone, tema::texto_secundario(), 16.))
        .tooltip(dica(nome))
}

fn cor_de(bot: &Bot) -> gpui::Rgba {
    tema::cor_de_bot(cor_do_bot(bot))
}

/// Para onde o fantasminha olha na lista: para a pessoa, quando espera por ela; para a frente,
/// quando responde.
fn olhar_na_lista(situacao: Option<Situacao>) -> Olhar {
    match situacao {
        Some(Situacao::AguardandoAprovacao) => Olhar::Cima,
        Some(Situacao::Respondendo) => Olhar::Frente,
        None => Olhar::Parado,
    }
}

/// O fantasminha de um bot, que flutua enquanto ele responde.
fn fantasminha_do_bot(id: impl Into<ElementId>, bot: &Bot, situacao: Option<Situacao>, largura: f32) -> AnyElement {
    let figura = desenho::fantasminha(cor_de(bot), largura, olhar_na_lista(situacao));
    if situacao == Some(Situacao::Respondendo) { desenho::flutuando(id, figura).into_any_element() } else { figura.into_any_element() }
}

fn cor_do_desfecho(estado: AprovacaoEstado) -> gpui::Rgba {
    match estado {
        AprovacaoEstado::Aprovada => tema::estado_ok(),
        AprovacaoEstado::Negada => tema::estado_de_erro(),
        AprovacaoEstado::Expirada | AprovacaoEstado::Pendente => tema::estado_de_aviso(),
    }
}

impl Janela {
    fn desenhar_pareamento(&self, tela: &Pareamento, cx: &mut Context<Self>) -> gpui::Div {
        let aviso = tela.aviso.clone().map(|texto| div().text_color(tema::estado_de_erro()).child(texto));
        // O que ficou por fazer do "Desparear": o acesso deste computador pode continuar valendo.
        let despareamento = tela.despareamento.as_ref().and_then(|despareamento| {
            let texto = despareamento.aviso()?;
            Some(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(div().text_color(tema::estado_de_erro()).debug_selector(|| "aviso-de-despareamento".into()).child(texto))
                    .when(despareamento.pode_tentar_de_novo(), |bloco| {
                        bloco.child(
                            botao("tentar-desparear", "Tentar de novo", false)
                                .debug_selector(|| "tentar-desparear".into())
                                .on_click(cx.listener(|janela, _, _, cx| janela.tentar_desparear_de_novo(cx))),
                        )
                    }),
            )
        });
        div().size_full().flex().items_center().justify_center().child(
            div()
                .w(px(380.))
                .flex()
                .flex_col()
                .gap_3()
                .child(div().text_size(px(22.)).text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child(NOME_DO_APP))
                .child(
                    div()
                        .text_color(tema::texto_secundario())
                        .child("Para parear, gere um código no servidor com o comando parear e informe abaixo."),
                )
                .children(despareamento)
                .child(div().flex().flex_col().gap_1().child(rotulo_do_campo("Endereço do servidor")).child(tela.servidor.clone()))
                .child(div().flex().flex_col().gap_1().child(rotulo_do_campo("Código de pareamento")).child(tela.codigo.clone()))
                .child(div().flex().flex_col().gap_1().child(rotulo_do_campo("Nome deste computador")).child(tela.nome.clone()))
                .children(aviso)
                .child(
                    botao("parear", if tela.ocupado { "Pareando…" } else { "Parear" }, true)
                        .on_click(cx.listener(|janela, _, _, cx| janela.parear(cx))),
                )
                .child(texto_pequeno(format!("Protocolo {VERSAO_PROTOCOLO}"), tema::texto_apagado()))
                .children(self.atualizacao.clone()),
        )
    }

    /// A barra dos bots. Aberta, cada linha tem o fantasminha, o nome e o que o bot está fazendo;
    /// recolhida, só os fantasminhas, com o nome na dica. Os botões e as linhas têm os mesmos nomes
    /// de teste nas duas, e o clique numa linha faz o mesmo.
    fn desenhar_lateral(&self, sessao: &SessaoAberta, cx: &mut Context<Self>) -> AnyElement {
        let recolhida = self.barra_recolhida;
        let (antes, largura) =
            if recolhida { (LARGURA_DA_BARRA, LARGURA_DA_BARRA_RECOLHIDA) } else { (LARGURA_DA_BARRA_RECOLHIDA, LARGURA_DA_BARRA) };
        let conteudo = if recolhida { self.desenhar_trilho(sessao, cx) } else { self.desenhar_lista(sessao, cx) };
        // O conteúdo já tem a largura final; a barra o descobre ou o cobre enquanto muda de largura.
        let barra = div()
            .debug_selector(|| "barra-de-bots".into())
            .w(px(largura))
            .flex_none()
            .h_full()
            .overflow_hidden()
            .bg(tema::painel())
            .border_r_1()
            .border_color(tema::divisoria())
            .child(conteudo.w(px(largura - 1.)).flex_none().h_full());
        if !self.barra_alternada {
            return barra.into_any_element();
        }
        // Um id por estado: cada troca começa uma animação nova. Com o sistema pedindo menos
        // movimento, a GPUI desenha direto a largura final.
        barra
            .with_animation(
                ("troca-da-barra", usize::from(recolhida)),
                Animation::new(TROCA_DA_BARRA).with_easing(gpui::ease_out_quint()).with_max_fps(60.),
                move |barra, t| barra.w(px(antes + (largura - antes) * t)),
            )
            .into_any_element()
    }

    fn estado_da_conexao(sessao: &SessaoAberta) -> (&'static str, gpui::Rgba) {
        match sessao.conexao {
            Some(Conexao::Conectada) => ("Conectado", tema::estado_ok()),
            Some(Conexao::Reconectando) => ("Reconectando…", tema::estado_de_aviso()),
            None => ("Conectando…", tema::texto_secundario()),
        }
    }

    fn botao_de_alternar_a_barra(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (icone, nome) = if self.barra_recolhida { (Icone::Abrir, "Abrir a barra") } else { (Icone::Recolher, "Recolher a barra") };
        botao_de_icone("recolher-barra", icone, nome)
            .debug_selector(|| "recolher-barra".into())
            .on_click(cx.listener(|janela, _, _, cx| janela.alternar_barra(cx)))
    }

    fn desenhar_lista(&self, sessao: &SessaoAberta, cx: &mut Context<Self>) -> gpui::Div {
        let (estado, cor) = Self::estado_da_conexao(sessao);
        let credencial = sessao.credencial.clone();
        // Com o quadro aberto, o destaque da lateral é do ambiente, não do bot.
        let na_conversa = matches!(sessao.lugar, Lugar::Conversa);
        let bots = sessao.bots.iter().enumerate().map(|(indice, bot)| {
            let escolhido = na_conversa && sessao.selecionado.as_deref() == Some(bot.id.as_str());
            let (credencial, id) = (credencial.clone(), bot.id.clone());
            // Bot parado à espera da pessoa vem antes de "respondendo": é o que ela precisa saber.
            let situacao = situacao_do_bot(bot, &sessao.aprovacoes);
            let rotulo = situacao.map(|situacao| {
                let cor = match situacao {
                    Situacao::AguardandoAprovacao => tema::estado_de_aviso(),
                    Situacao::Respondendo => tema::texto_secundario(),
                };
                texto_pequeno(situacao.rotulo(), cor).flex_none()
            });
            div()
                .id(("bot", indice))
                .debug_selector(move || format!("bot-{indice}"))
                .px_3()
                .py_1p5()
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .when(escolhido, |linha| linha.bg(tema::selecionado()).text_color(tema::texto_forte()))
                .when(!escolhido, |linha| linha.hover(|estilo| estilo.bg(tema::sob_o_mouse())))
                .child(fantasminha_do_bot(("flutua", indice), bot, situacao, 14.))
                .child(div().flex_1().min_w_0().truncate().child(bot.nome.clone()))
                .children(rotulo)
                .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_na_lista(&credencial, id.clone(), cx)))
        });

        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .p_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(tema::divisoria())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(desenho::orquestrador(18.))
                            .child(div().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child("Bots")),
                    )
                    .child(
                        botao("novo-bot", "Novo bot", false)
                            .debug_selector(|| "novo-bot".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_formulario(None, cx))),
                    ),
            )
            .child(div().id("lista-de-bots").flex_1().min_h_0().overflow_y_scroll().py_1().children(bots))
            // Ancorada embaixo: o topo da lateral e o rodapé ficam onde as provas visuais clicam.
            .child(self.desenhar_ambientes(sessao, cx))
            .child(
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .border_t_1()
                    .border_color(tema::divisoria())
                    .children(self.atualizacao.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(texto_pequeno(estado, cor).min_w_0().truncate())
                            .child(self.botao_de_alternar_a_barra(cx)),
                    )
                    // Acima do "Desparear", que fica no pé da lateral, onde as provas visuais clicam.
                    .child(
                        botao("motores", "Motores", false)
                            .debug_selector(|| "motores".into())
                            .when(sessao.motores.is_some(), |botao| botao.bg(tema::selecionado()).text_color(tema::texto_forte()))
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_motores(cx))),
                    )
                    .child(
                        botao("desparear", "Desparear", false)
                            .debug_selector(|| "desparear".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.desparear(cx))),
                    ),
            )
    }

    /// A barra recolhida: o orquestrador, o "Novo bot" e um fantasminha por bot, com uma marca no
    /// que espera pela pessoa. O aviso de versão nova não cabe aqui: aparece quando a barra abre.
    fn desenhar_trilho(&self, sessao: &SessaoAberta, cx: &mut Context<Self>) -> gpui::Div {
        let (estado, cor) = Self::estado_da_conexao(sessao);
        let credencial = sessao.credencial.clone();
        let na_conversa = matches!(sessao.lugar, Lugar::Conversa);
        let bots = sessao.bots.iter().enumerate().map(|(indice, bot)| {
            let escolhido = na_conversa && sessao.selecionado.as_deref() == Some(bot.id.as_str());
            let (credencial, id) = (credencial.clone(), bot.id.clone());
            let situacao = situacao_do_bot(bot, &sessao.aprovacoes);
            let nome: SharedString = match situacao {
                Some(situacao) => format!("{} · {}", bot.nome, situacao.rotulo()).into(),
                None => bot.nome.clone().into(),
            };
            // A marca não pisca: um desenho parado não redesenha a janela.
            let marca = (situacao == Some(Situacao::AguardandoAprovacao)).then(|| {
                div()
                    .absolute()
                    .top(px(4.))
                    .right(px(4.))
                    .size(px(9.))
                    .rounded_full()
                    .bg(tema::estado_de_aviso())
                    .border_2()
                    .border_color(tema::painel())
            });
            div()
                .id(("bot", indice))
                .debug_selector(move || format!("bot-{indice}"))
                .relative()
                .flex_none()
                .size(px(40.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .when(escolhido, |linha| linha.bg(tema::selecionado()))
                .when(!escolhido, |linha| linha.hover(|estilo| estilo.bg(tema::sob_o_mouse())))
                .child(fantasminha_do_bot(("flutua", indice), bot, situacao, 22.))
                .children(marca)
                .tooltip(dica(nome))
                .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_na_lista(&credencial, id.clone(), cx)))
        });

        div()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w_full()
                    .py_3()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(tema::divisoria())
                    .child(desenho::orquestrador(22.))
                    .child(
                        botao_de_icone("novo-bot", Icone::Mais, "Novo bot")
                            .bg(tema::elevado())
                            .border_1()
                            .border_color(tema::borda_de_controle())
                            .debug_selector(|| "novo-bot".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_formulario(None, cx))),
                    ),
            )
            .child(
                div()
                    .id("lista-de-bots")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .py_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .children(bots),
            )
            .child(
                div()
                    .w_full()
                    .py_3()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(tema::divisoria())
                    .child(
                        div()
                            .id("estado-da-conexao")
                            .size(px(14.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().size(px(8.)).rounded_full().bg(cor))
                            .tooltip(dica(estado)),
                    )
                    .child(self.botao_de_alternar_a_barra(cx))
                    .child(
                        botao_de_icone("desparear", Icone::Desparear, "Desparear")
                            .debug_selector(|| "desparear".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.desparear(cx))),
                    ),
            )
    }

    /// Uma mensagem da conversa. `de_quem_pede` é o nome de quem escreveu ao bot: a pessoa, na
    /// conversa dele, ou a tarefa, na conversa dela.
    fn desenhar_mensagem(mensagem: &Mensagem, nome_do_bot: &str, cor_do_bot: gpui::Rgba, de_quem_pede: &'static str) -> gpui::Div {
        let da_pessoa = mensagem.papel == MensagemPapel::Usuario;
        let quem = if da_pessoa {
            texto_pequeno(de_quem_pede, tema::texto_secundario())
        } else {
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(desenho::fantasminha(cor_do_bot, 10., Olhar::Parado))
                .child(texto_pequeno(nome_do_bot.to_owned(), tema::texto_secundario()))
        };
        // Enquanto a resposta chega, o orquestrador vai comendo o caminho com o bot atrás dele.
        let estado = rotulo_do_estado(mensagem).map(|(texto, cor)| {
            let linha = div().flex().items_center().gap_2();
            let linha = if mensagem.estado == MensagemEstado::EmAndamento {
                let id = SharedString::from(format!("carregando-{}", mensagem.id));
                linha.child(desenho::trem(id, cor_do_bot, tema::ALTURA_DA_LINHA))
            } else {
                linha
            };
            linha.child(texto_pequeno(texto, cor))
        });
        div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded_md()
            .when(da_pessoa, |bloco| bloco.bg(tema::elevado()))
            .child(quem)
            .when(!mensagem.texto.is_empty(), |bloco| {
                bloco.child(div().w_full().min_w_0().whitespace_normal().text_color(tema::texto()).child(mensagem.texto.clone()))
            })
            .children(estado)
    }

    /// Um botão do cartão de aprovação. Decide pelo clique e, com o teclado nele, por Enter ou
    /// Espaço; a borda mostra onde o teclado está. O pedido que ele decide é o do cartão em que foi
    /// desenhado, e só esse: o id vai preso ao botão, não à posição dele na tela.
    fn botao_de_decisao(
        base: gpui::Stateful<gpui::Div>,
        foco: &FocusHandle,
        aprovacao_id: &str,
        decisao: DecisaoAprovacaoDecisao,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let (do_clique, do_teclado) = (aprovacao_id.to_owned(), aprovacao_id.to_owned());
        base.border_2()
            .on_click(cx.listener(move |janela, _, _, cx| janela.decidir(do_clique.clone(), decisao, cx)))
            .key_context(CONTEXTO_DA_DECISAO)
            .track_focus(foco)
            .focus(|estilo| estilo.border_color(tema::texto_forte()))
            .on_action(cx.listener(move |janela, _: &AcionarBotao, _, cx| janela.decidir(do_teclado.clone(), decisao, cx)))
    }

    /// O cartão de um pedido de aprovação. Enquanto pendente, mostra o pedido inteiro e os dois
    /// botões: é o que está escrito aqui que a pessoa aprova. Depois de resolvido, vira uma linha.
    /// Só tem botões o cartão que `cartoes_com_botoes` listou para este desenho: é de lá que vem o
    /// foco deles, e sem foco não há botão.
    fn desenhar_aprovacao(&self, sessao: &SessaoAberta, aprovacao: &Aprovacao, indice: usize, cx: &mut Context<Self>) -> gpui::Div {
        if let Some(desfecho) = rotulo_do_desfecho(aprovacao.estado) {
            return div()
                .w_full()
                .min_w_0()
                .flex_none()
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .debug_selector(|| "pedido-resolvido".into())
                .child(texto_pequeno(desfecho, cor_do_desfecho(aprovacao.estado)).flex_none())
                .child(texto_pequeno(aprovacao.ferramenta.clone(), tema::texto_secundario()).flex_none())
                .child(texto_pequeno(aprovacao.resumo.clone(), tema::texto_apagado()).flex_1().min_w_0().truncate());
        }

        let enviando = sessao.decidindo.contains(&aprovacao.id);
        let botoes = if enviando {
            div().child(texto_pequeno("Enviando a decisão…", tema::texto_secundario()))
        } else if let Some(foco) = sessao.foco_dos_cartoes.get(&aprovacao.id) {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Self::botao_de_decisao(
                    botao(("aprovar", indice), "Aprovar", true).border_color(tema::destaque()).debug_selector(|| "aprovar".into()),
                    &foco.aprovar,
                    &aprovacao.id,
                    DecisaoAprovacaoDecisao::Aprovar,
                    cx,
                ))
                .child(Self::botao_de_decisao(
                    botao(("negar", indice), "Negar", false).debug_selector(|| "negar".into()),
                    &foco.negar,
                    &aprovacao.id,
                    DecisaoAprovacaoDecisao::Negar,
                    cx,
                ))
        } else {
            div()
        };
        div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .bg(tema::elevado())
            .border_1()
            .border_color(tema::estado_de_aviso())
            .debug_selector(|| "pedido-pendente".into())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child("Pedido de aprovação"))
                    .child(texto_pequeno(aprovacao.ferramenta.clone(), tema::texto_secundario())),
            )
            // O pedido inteiro, com as quebras de linha dele; um pedido longo rola dentro do cartão.
            .child(
                div()
                    .id(("resumo", indice))
                    .w_full()
                    .min_w_0()
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .whitespace_normal()
                    .text_color(tema::texto())
                    .child(aprovacao.resumo.clone()),
            )
            .child(botoes)
            .child(texto_pequeno("Sem resposta, o pedido expira e a ação não roda.", tema::texto_apagado()))
    }

    fn desenhar_conversa(&self, sessao: &SessaoAberta, descendo: bool, cx: &mut Context<Self>) -> gpui::Div {
        let bot = sessao.selecionado.as_ref().and_then(|id| sessao.bots.iter().find(|bot| &bot.id == id));
        let aviso = sessao
            .aviso
            .clone()
            .map(|texto| div().px_4().pb_2().text_color(tema::estado_de_aviso()).debug_selector(|| "aviso-da-sessao".into()).child(texto));
        let Some(bot) = bot else {
            // Sem bot não há conversa, mas o aviso da sessão continua valendo: é assim que a pessoa
            // sabe, por exemplo, que o ambiente em que estava foi apagado em outro aparelho.
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(tema::texto_secundario())
                        .child("Nenhum bot ainda. Crie um em \"Novo bot\"."),
                )
                .children(aviso);
        };

        let cor_do_bot = cor_de(bot);
        // No alto da conversa, o fantasminha conta o que houve por último: espera, responde, falhou
        // ou foi parado.
        let situacao = situacao_do_bot(bot, &sessao.aprovacoes);
        let olhar = match (situacao, sessao.conversa.mensagens.last().map(|ultima| ultima.estado)) {
            (Some(situacao), _) => olhar_na_lista(Some(situacao)),
            (None, Some(MensagemEstado::Falhou)) => Olhar::Xis,
            (None, Some(MensagemEstado::Parada)) => Olhar::Fechados,
            (None, Some(MensagemEstado::EmAndamento)) => Olhar::Frente,
            _ => Olhar::Parado,
        };
        let figura = desenho::fantasminha(cor_do_bot, 18., olhar);
        let figura = if olhar == Olhar::Frente {
            desenho::flutuando("flutua-no-alto", figura).into_any_element()
        } else {
            figura.into_any_element()
        };
        // Só os pedidos feitos nesta conversa: o de uma tarefa que o bot roda se decide na tarefa.
        let da_conversa = sessao.aprovacoes.da_conversa_do_bot(&bot.id);
        let itens = intercalar(&sessao.conversa.mensagens, &da_conversa);
        let itens = itens.iter().enumerate().map(|(indice, item)| match item {
            Item::Mensagem(mensagem) => Self::desenhar_mensagem(mensagem, &bot.nome, cor_do_bot, "Você"),
            Item::Aprovacao(aprovacao) => self.desenhar_aprovacao(sessao, aprovacao, indice, cx),
        });
        let itens: Vec<gpui::Div> = itens.collect();
        // O bot está rodando uma tarefa: a conversa dele diz qual, e se ela espera a pessoa, e leva
        // até lá. O cartão do pedido, com os botões, só existe na tarefa aberta.
        let da_tarefa = bot.tarefa_ativa.as_deref().map(|tarefa_id| {
            let titulo = sessao.quadro.tarefa(tarefa_id).map(|tarefa| tarefa.titulo.as_str());
            let espera = sessao.aprovacoes.tarefa_tem_pendente(tarefa_id);
            div()
                .w_full()
                .min_w_0()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(if espera { tema::estado_de_aviso() } else { tema::divisoria() })
                .debug_selector(|| "tarefa-do-bot".into())
                .child(div().flex_1().min_w_0().whitespace_normal().child(frase_da_tarefa_do_bot(titulo, espera)))
                .child(
                    botao("abrir-tarefa-do-bot", "Abrir a tarefa", espera)
                        .flex_none()
                        .debug_selector(|| "abrir-tarefa-do-bot".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.abrir_tarefa_do_bot(cx))),
                )
        });
        // O servidor entrega a conversa em páginas: as mensagens mais antigas vêm a pedido.
        let anteriores = sessao.conversa.tem_mais.then(|| {
            div().w_full().flex_none().flex().justify_center().child(
                botao(
                    "carregar-anteriores",
                    if sessao.carregando_anteriores { "Carregando…" } else { "Carregar mensagens anteriores" },
                    false,
                )
                .debug_selector(|| "carregar-anteriores".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.carregar_anteriores(cx))),
            )
        });
        // Quem lê mais acima volta ao fim por aqui; o rótulo diz se chegou algo enquanto isso.
        let descer = (!descendo && !no_fim(&sessao.leitura.rolagem)).then(|| {
            let rotulo = if sessao.leitura.novidade_abaixo { "Novas mensagens" } else { "Ir para o fim" };
            div().absolute().bottom_3().right_6().child(
                botao("descer", rotulo, sessao.leitura.novidade_abaixo)
                    .debug_selector(|| "descer".into())
                    .on_click(cx.listener(|janela, _, _, cx| janela.descer(cx))),
            )
        });
        // A busca dos pendentes falhou e tenta de novo sozinha; enquanto isso, a pessoa sabe e pode pedir já.
        let sem_pedidos = (sessao.carga_de_aprovacoes == Carga::Falhou).then(|| {
            div()
                .px_4()
                .pb_2()
                .flex()
                .flex_col()
                .items_start()
                .gap_1()
                .child(
                    div()
                        .text_color(tema::estado_de_aviso())
                        .debug_selector(|| "pedidos-sem-conferir".into())
                        .child("Não foi possível buscar os pedidos de aprovação. Pode haver um pedido esperando por você."),
                )
                .child(
                    botao("buscar-pedidos", "Buscar pedidos de novo", false)
                        .debug_selector(|| "buscar-pedidos".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.buscar_pedidos_agora(cx))),
                )
        });
        let acao = if respondendo(bot, &sessao.conversa) {
            botao("parar", if sessao.parando { "Parando…" } else { "Parar" }, false)
                .debug_selector(|| "parar".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.parar(cx)))
        } else {
            botao("enviar", "Enviar", true).debug_selector(|| "enviar".into()).on_click(cx.listener(|janela, _, _, cx| janela.enviar(cx)))
        };

        // Sem largura mínima zero, um texto longo empurra a coluna para fora da janela em vez de quebrar.
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .p_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(tema::divisoria())
                    .child(figura)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(tema::texto_forte())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(bot.nome.clone()),
                    )
                    .child(
                        botao("editar-bot", "Editar", false)
                            .debug_selector(|| "editar-bot".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.editar_selecionado(cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        div()
                            .id("mensagens")
                            .debug_selector(|| "mensagens".into())
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&sessao.leitura.rolagem)
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2()
                            // A ordem dos filhos é a que `posicao_na_conversa` conta: a linha da
                            // tarefa vem depois de todos os itens.
                            .children(anteriores)
                            .children(itens)
                            .children(da_tarefa),
                    )
                    .children(descer),
            )
            .children(sem_pedidos)
            .children(aviso)
            .child(
                div()
                    .p_3()
                    .flex()
                    .items_end()
                    .gap_2()
                    .border_t_1()
                    .border_color(tema::divisoria())
                    .child(div().flex_1().min_w_0().child(sessao.compositor.clone()))
                    .child(acao.flex_none()),
            )
    }

    /// Uma lista de escolha única, em botões: o marcado tem a cor de destaque. Cada item tem o nome de
    /// teste `{lista}-{valor}`, com `vazio` no lugar do valor vazio ("Auto", "Padrão" e "Padrão do motor").
    fn lista_do_formulario(
        &self,
        lista: &'static str,
        opcoes: Vec<Opcao>,
        marcado: Option<&str>,
        escolher: fn(&mut Self, &str, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div().flex().flex_wrap().gap_2().children(opcoes.into_iter().enumerate().map(|(indice, opcao)| {
            let seletor = format!("{lista}-{}", if opcao.valor.is_empty() { "vazio" } else { opcao.valor.as_str() });
            let principal = marcado == Some(opcao.valor.as_str());
            let valor = opcao.valor;
            botao((lista, indice), opcao.rotulo, principal)
                .debug_selector(move || seletor)
                .on_click(cx.listener(move |janela, _, _, cx| escolher(janela, &valor, cx)))
        }))
    }

    fn desenhar_formulario(&self, formulario: &Formulario, catalogo: Option<&Catalogo>, cx: &mut Context<Self>) -> gpui::Div {
        let texto_do_modelo = formulario.modelo.read(cx).texto().to_owned();
        let opcoes_do_modelo = opcoes_de_modelo(catalogo, &formulario.motor);
        let marcado = modelo_marcado(&texto_do_modelo, &opcoes_do_modelo).map(str::to_owned);
        let lista_de_modelos = self.lista_do_formulario("modelo", opcoes_do_modelo, marcado.as_deref(), Self::escolher_modelo, cx).child(
            botao("modelo-outro", ROTULO_OUTRO_MODELO, marcado.is_none())
                .debug_selector(|| "modelo-outro".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.escolher_outro_modelo(cx))),
        );
        let escolha_do_motor = match &formulario.bot {
            None => {
                self.lista_do_formulario("motor", motores_para_criar(catalogo), Some(formulario.motor.as_str()), Self::escolher_motor, cx)
            }
            Some(_) => div()
                .text_color(tema::texto_forte())
                .debug_selector(|| "motor-do-bot".into())
                .child(nome_do_motor(catalogo, &formulario.motor)),
        };
        let motor = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(rotulo_do_campo("Motor"))
            .child(escolha_do_motor)
            .child(texto_pequeno("Escolhido na criação: a conversa fica guardada no motor, e ele não muda.", tema::texto_apagado()))
            .children(formulario.erros.motor.clone().map(|erro| texto_pequeno(erro, tema::estado_de_erro())));
        let opcoes_do_esforco = opcoes_de_esforco(catalogo, &formulario.motor, &formulario.esforco);
        let esforco = (opcoes_do_esforco.len() > 1).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(rotulo_do_campo("Esforço"))
                .child(self.lista_do_formulario(
                    "esforco",
                    opcoes_do_esforco,
                    Some(formulario.esforco.as_str()),
                    Self::escolher_esforco,
                    cx,
                ))
                .child(texto_pequeno("Quanto o modelo pensa antes de responder. Padrão deixa o motor decidir.", tema::texto_apagado()))
                .children(formulario.erros.esforco.clone().map(|erro| texto_pequeno(erro, tema::estado_de_erro())))
        });
        // "Automática" e um fantasminha de cada cor. Os nomes de teste são `cor-automatica` e
        // `cor-{nome no contrato}`.
        let automatica = botao("cor-automatica", "Automática", formulario.cor.is_none())
            .debug_selector(|| "cor-automatica".into())
            .on_click(cx.listener(|janela, _, _, cx| janela.escolher_cor(None, cx)));
        let amostras = ORDEM.into_iter().map(|cor| {
            let seletor = format!("cor-{}", nome_no_contrato(cor));
            let marcada = formulario.cor == Some(cor);
            div()
                .id(("cor", posicao(cor)))
                .flex_none()
                .size(px(34.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .border_2()
                .border_color(if marcada { tema::destaque() } else { tema::borda_de_controle() })
                .bg(if marcada { tema::selecionado() } else { tema::elevado() })
                .hover(|estilo| estilo.bg(tema::sob_o_mouse()))
                .child(desenho::fantasminha(tema::cor_de_bot(posicao(cor)), 18., Olhar::Parado))
                .tooltip(dica(nome_da_cor(cor)))
                .debug_selector(move || seletor)
                .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_cor(Some(cor), cx)))
        });
        let cor = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(rotulo_do_campo("Cor"))
            .child(div().flex().flex_wrap().items_center().gap_2().child(automatica).children(amostras))
            .child(texto_pequeno(
                match formulario.cor {
                    Some(escolhida) => format!("{}. Aparece igual em todo computador.", nome_da_cor(escolhida)),
                    None => "Automática: o app escolhe uma cor para o bot, e ela não muda.".to_owned(),
                },
                tema::texto_apagado(),
            ));
        let opcoes_do_acesso =
            OPCOES_DE_ACESSO.iter().map(|(valor, rotulo)| Opcao { valor: (*valor).to_owned(), rotulo: (*rotulo).to_owned() }).collect();
        let acesso = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(rotulo_do_campo("Acesso"))
            .child(self.lista_do_formulario(
                "acesso",
                opcoes_do_acesso,
                Some(formulario.acesso.as_str()),
                Self::escolher_acesso_do_bot,
                cx,
            ))
            .child(texto_pequeno(
                "Como este bot paga pelo uso do motor. Padrão do motor segue o acesso escolhido para o motor; a chave de API é a guardada para ele.",
                tema::texto_apagado(),
            ))
            .children(formulario.erros.acesso.clone().map(|erro| texto_pequeno(erro, tema::estado_de_erro())));
        let titulo: SharedString = match &formulario.bot {
            Some(bot) => format!("Editar {}", bot.nome).into(),
            None => "Novo bot".into(),
        };
        let aviso = formulario.aviso.clone().map(|texto| div().text_color(tema::estado_de_erro()).child(texto));
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .p_3()
                    .truncate()
                    .border_b_1()
                    .border_color(tema::divisoria())
                    .text_color(tema::texto_forte())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(titulo),
            )
            .child(
                div().id("formulario-de-bot").flex_1().min_h_0().overflow_y_scroll().p_4().child(
                    div()
                        .w_full()
                        .max_w(px(560.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(campo_do_formulario("Nome", &formulario.nome, None, formulario.erros.nome.as_ref()))
                        .child(motor)
                        .child(div().flex().flex_col().gap_1().child(rotulo_do_campo("Modelo")).child(lista_de_modelos))
                        .child(campo_do_formulario(
                            "Nome do modelo",
                            &formulario.modelo,
                            Some("Auto, ou o campo em branco, usa o modelo padrão do motor. Para um modelo fora da lista, digite aqui."),
                            formulario.erros.modelo.as_ref(),
                        ))
                        .children(esforco)
                        .child(cor)
                        .child(acesso)
                        .child(campo_do_formulario(
                            "Instruções",
                            &formulario.instrucoes,
                            Some("Enter quebra a linha. Para salvar, use o botão, ou Enter no nome ou no modelo."),
                            formulario.erros.instrucoes.as_ref(),
                        ))
                        .children(aviso)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    botao("salvar-bot", if formulario.ocupado { "Salvando…" } else { "Salvar" }, true)
                                        .debug_selector(|| "salvar-bot".into())
                                        .on_click(cx.listener(|janela, _, _, cx| janela.salvar_bot(cx))),
                                )
                                .child(
                                    botao("cancelar-bot", "Cancelar", false)
                                        .debug_selector(|| "cancelar-bot".into())
                                        .on_click(cx.listener(|janela, _, _, cx| janela.fechar_formulario(cx))),
                                ),
                        ),
                ),
            )
    }

    /// O cartão de um motor na tela "Motores": a assinatura no servidor, a escolha do acesso e a
    /// chave de API. Os nomes de teste levam o id do motor, como `acesso-codex-chave`.
    fn desenhar_motor(&self, tela: &TelaDeMotores, acesso: &AcessoDoMotor, indice: usize, cx: &mut Context<Self>) -> gpui::Div {
        let motor = acesso.motor.clone();
        let em_curso = tela.estado.em_curso(&motor);
        let seletor = |nome: &str| {
            let seletor = format!("{nome}-{motor}");
            move || seletor
        };
        let escolha = [(ModoDeAcesso::Assinatura, "acesso-assinatura", "assinatura"), (ModoDeAcesso::Chave, "acesso-chave", "chave")].map(
            |(modo, id, sufixo)| {
                let (do_seletor, do_clique) = (motor.clone(), motor.clone());
                botao((id, indice), rotulo_do_modo(modo), acesso.modo == modo)
                    .debug_selector(move || format!("acesso-{do_seletor}-{sufixo}"))
                    .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_acesso(&do_clique, modo, cx)))
            },
        );
        let guardar = {
            let motor = motor.clone();
            let rotulo = if em_curso == Some(Operacao::GuardarChave) { Operacao::GuardarChave.rotulo_em_curso() } else { "Guardar chave" };
            botao(("guardar-chave", indice), rotulo, true)
                .debug_selector(seletor("guardar-chave"))
                .on_click(cx.listener(move |janela, _, _, cx| janela.guardar_chave(&motor, cx)))
        };
        let apagar = acesso.chave_guardada.then(|| {
            let motor = motor.clone();
            let rotulo = if em_curso == Some(Operacao::ApagarChave) { Operacao::ApagarChave.rotulo_em_curso() } else { "Apagar chave" };
            botao(("apagar-chave", indice), rotulo, false)
                .debug_selector(seletor("apagar-chave"))
                .on_click(cx.listener(move |janela, _, _, cx| janela.apagar_chave(&motor, cx)))
        });
        // O desfecho do último pedido, ou o que está a caminho do servidor.
        let situacao = match (em_curso, tela.estado.aviso(&motor)) {
            (Some(operacao), _) => Some(texto_pequeno(operacao.rotulo_em_curso(), tema::texto_secundario())),
            (None, Some(aviso)) => {
                Some(texto_pequeno(aviso.texto.clone(), if aviso.erro { tema::estado_de_erro() } else { tema::estado_ok() }))
            }
            (None, None) => None,
        };
        let guardada = if acesso.chave_guardada {
            "Há uma chave guardada no servidor. Uma nova toma o lugar dela."
        } else {
            "Nenhuma chave guardada."
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .bg(tema::elevado())
            .border_1()
            .border_color(tema::divisoria())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child(acesso.nome.clone()))
                    .when(!acesso.pronto, |linha| {
                        linha.child(texto_pequeno("em prova", tema::estado_de_aviso()).debug_selector(seletor("em-prova")))
                    }),
            )
            .child(
                texto_pequeno(format!("Assinatura no servidor: {}", rotulo_da_assinatura(acesso.assinatura)), tema::texto_secundario())
                    .debug_selector(seletor("assinatura")),
            )
            .child(rotulo_do_campo("Acesso"))
            .child(div().flex().items_center().gap_2().children(escolha))
            .when(motores::troca_as_conversas(&motor), |cartao| {
                cartao.child(
                    texto_pequeno(motores::aviso_de_conversa_nova(&acesso.nome), tema::estado_de_aviso())
                        .debug_selector(seletor("aviso-de-conversa-nova")),
                )
            })
            .child(rotulo_do_campo("Chave de API"))
            .children(tela.campo_da_chave(&motor).map(|campo| div().debug_selector(seletor("chave")).child(campo.clone())))
            .child(texto_pequeno(guardada, tema::texto_apagado()))
            .child(div().flex().items_center().gap_2().child(guardar).children(apagar))
            .children(situacao.map(|situacao| situacao.debug_selector(seletor("aviso"))))
    }

    /// A tela "Motores", no lugar da conversa.
    fn desenhar_motores(&self, tela: &TelaDeMotores, cx: &mut Context<Self>) -> gpui::Div {
        let conteudo = match tela.estado.lista() {
            Lista::Carregando => div().text_color(tema::texto_secundario()).child("Buscando os motores…"),
            Lista::ServidorAnterior => div()
                .text_color(tema::estado_de_aviso())
                .debug_selector(|| "motores-servidor-anterior".into())
                .child(motores::SERVIDOR_ANTERIOR),
            Lista::Falhou(motivo) => div()
                .flex()
                .flex_col()
                .items_start()
                .gap_2()
                .child(div().text_color(tema::estado_de_erro()).debug_selector(|| "motores-sem-lista".into()).child(motivo.clone()))
                .child(
                    botao("motores-buscar-de-novo", "Tentar de novo", false)
                        .debug_selector(|| "motores-buscar-de-novo".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.buscar_acessos_de_novo(cx))),
                ),
            Lista::Pronta(acessos) => div()
                .flex()
                .flex_col()
                .gap_3()
                .children(tela.estado.aviso_da_tela().map(|aviso| div().text_color(tema::estado_de_aviso()).child(aviso.to_owned())))
                .children(acessos.iter().enumerate().map(|(indice, acesso)| self.desenhar_motor(tela, acesso, indice, cx))),
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .p_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(tema::divisoria())
                    .child(div().flex_1().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child("Motores"))
                    .child(
                        botao("fechar-motores", "Fechar", false)
                            .debug_selector(|| "fechar-motores".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_motores(cx))),
                    ),
            )
            .child(
                div().id("tela-de-motores").flex_1().min_h_0().overflow_y_scroll().p_4().child(
                    div()
                        .w_full()
                        .max_w(px(560.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(div().text_color(tema::texto_secundario()).child(
                            "O acesso de cada motor vale para os bots dele sem acesso próprio. A chave de API fica guardada no servidor: depois de guardada, ela não volta ao app.",
                        ))
                        .child(conteudo),
                ),
            )
    }
}

impl Focusable for Janela {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.foco.clone()
    }
}

impl Render for Janela {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(foco) = self.foco_pendente.take() {
            window.focus(&foco, cx);
        }
        let ficou_sem_botao = self.acertar_foco_dos_cartoes(window, cx);
        // A rolagem só chega ao fim depois deste desenho, que ainda a vê onde estava: este não mostra
        // o botão de descer, e o quadro seguinte desenha de novo, já com ela no fim. Vale para a
        // conversa do bot e para a da tarefa que está na tela.
        let (mut descendo, mut descendo_na_tarefa) = (false, false);
        if let Tela::Sessao(sessao) = &mut self.tela {
            descendo = acertar_leitura(&mut sessao.leitura);
            // A da tarefa só é acertada no desenho que a mostra: com um formulário, a tela
            // "Motores" ou a de templates por cima, o desenho que a levaria ao fim ainda não aconteceu.
            if !sessao.com_algo_por_cima()
                && let Lugar::Quadro(aberto) = &mut sessao.lugar
                && let Some(leitura) = aberto.leitura_na_tela()
            {
                descendo_na_tarefa = acertar_leitura(leitura);
            }
            if descendo || descendo_na_tarefa {
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }
        }
        // Um clique num botão ou numa área vazia deixa o teclado na janela, sem campo nenhum:
        // ele volta para o campo em que estava, para a pessoa seguir digitando. O mesmo vale para
        // o teclado que estava no botão de um cartão que saiu da tela, decidido ou não. Onde não
        // há campo, como na tarefa aberta, esse teclado fica na janela: nunca passa sozinho ao
        // botão de outro cartão.
        let campos = self.campos_em_ordem(cx);
        if let Some(com_o_teclado) = campos.iter().find(|campo| campo.is_focused(window)) {
            self.ultimo_campo = Some(com_o_teclado.clone());
        } else if ficou_sem_botao || self.foco.is_focused(window) {
            let de_volta = self.ultimo_campo.clone().filter(|ultimo| campos.contains(ultimo)).or_else(|| campos.first().cloned());
            match de_volta {
                Some(campo) => window.focus(&campo, cx),
                None if ficou_sem_botao => window.focus(&self.foco, cx),
                None => {}
            }
        }
        let conteudo = match &self.tela {
            Tela::Pareamento(tela) => self.desenhar_pareamento(tela, cx),
            Tela::Sessao(sessao) => {
                let central = match (&sessao.motores, &sessao.formulario, &sessao.formulario_do_quadro) {
                    (Some(motores), ..) => self.desenhar_motores(motores, cx),
                    (None, Some(formulario), _) => self.desenhar_formulario(formulario, sessao.catalogo.as_ref(), cx),
                    (None, None, Some(formulario)) => self.desenhar_formulario_do_quadro(sessao, formulario, cx),
                    (None, None, None) => match &sessao.lugar {
                        Lugar::Conversa => self.desenhar_conversa(sessao, descendo, cx),
                        Lugar::Quadro(aberto) => self.desenhar_quadro(sessao, aberto, descendo_na_tarefa, cx),
                    },
                };
                div().size_full().flex().child(self.desenhar_lateral(sessao, cx)).child(central)
            }
        };
        div()
            .key_context(CONTEXTO)
            .track_focus(&self.foco)
            .on_action(cx.listener(Self::proximo_campo))
            .on_action(cx.listener(Self::campo_anterior))
            .on_action(cx.listener(Self::cancelar))
            .on_action(cx.listener(Self::fechar_a_janela))
            .on_action(cx.listener(Self::alternar_barra_pelo_teclado))
            .size_full()
            .bg(tema::fundo())
            .text_color(tema::texto())
            .text_size(px(tema::TAMANHO_DO_TEXTO))
            .line_height(px(tema::ALTURA_DA_LINHA))
            .child(conteudo)
    }
}

#[cfg(test)]
mod testes {
    //! A janela dirigida sem tela, pelo apoio de testes da GPUI, contra o servidor de verdade:
    //! o que se digita, as teclas e os cliques passam pelo mesmo caminho de uma pessoa usando o
    //! app. O cofre é o de memória; o do sistema tem teste próprio em `cofre_do_sistema.rs`.

    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    use awikabot_cliente::contrato::{
        AcessoDoMotorAssinatura, Ambiente, AmbienteEntrada, BotEdicao, BotEntrada, ColunaDaTarefa, ModoDeAcesso, MovimentoDaTarefa,
        MovimentoDaTarefaPara, Tarefa, TarefaEntrada,
    };
    use awikabot_cliente::despareamento::Revogacao;
    use awikabot_cliente::servidor_de_teste::{RespostaFalsa, ServidorDeTeste, ServidorFalso, enviar_direto, obter_direto};
    use awikabot_cliente::sessao::CofreEmMemoria;
    use gpui::{ClipboardItem, Modifiers, ScrollDelta, ScrollWheelEvent, TestAppContext, TouchPhase, VisualTestContext, point};

    use super::*;
    use crate::campo;

    pub(super) fn abrir(cofre: &Arc<CofreEmMemoria>, cx: &mut TestAppContext) -> (Entity<Janela>, VisualTestContext) {
        abrir_com_guarda(cofre, None, cx)
    }

    /// Abre a janela com os rascunhos guardados em `guarda`, como o app instalado faz.
    fn abrir_com_guarda(
        cofre: &Arc<CofreEmMemoria>,
        guarda: Option<GuardaDeRascunhos>,
        cx: &mut TestAppContext,
    ) -> (Entity<Janela>, VisualTestContext) {
        cx.update(|cx| {
            campo::registrar_teclas(cx);
            registrar_teclas(cx);
            identificar_o_app(cx);
        });
        let do_app: Arc<dyn Cofre> = cofre.clone();
        let janela = cx.add_window(|window, cx| Janela::new(do_app, None, guarda, window, cx));
        cx.update(|cx| ligar_avisos(janela, cx));
        let mut cx = VisualTestContext::from_window(janela.into(), cx);
        // Como no app, que abre a janela na frente.
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let raiz = janela.root(&mut cx).expect("raiz da janela");
        (raiz, cx)
    }

    /// Espera uma condição da janela, deixando as tarefas e a rede andarem.
    pub(super) fn esperar(cx: &mut VisualTestContext, janela: &Entity<Janela>, o_que: &str, condicao: impl Fn(&Janela) -> bool) {
        let limite = Instant::now() + Duration::from_secs(20);
        loop {
            cx.run_until_parked();
            if janela.read_with(cx, |janela, _| condicao(janela)) {
                return;
            }
            assert!(Instant::now() < limite, "não aconteceu: {o_que}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Espera algo que se vê de fora do app, como o estado no servidor.
    pub(super) fn esperar_fora(cx: &mut VisualTestContext, o_que: &str, condicao: impl Fn() -> bool) {
        let limite = Instant::now() + Duration::from_secs(20);
        while !condicao() {
            assert!(Instant::now() < limite, "não aconteceu: {o_que}");
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Clica no meio de um elemento que está na tela, achado pelo nome de teste dele.
    pub(super) fn clicar(cx: &mut VisualTestContext, seletor: &'static str) {
        cx.run_until_parked();
        let area = cx.debug_bounds(seletor).unwrap_or_else(|| panic!("não está na tela: {seletor}"));
        cx.simulate_click(area.center(), Modifiers::none());
    }

    pub(super) fn na_tela(cx: &mut VisualTestContext, seletor: &'static str) -> bool {
        cx.run_until_parked();
        cx.debug_bounds(seletor).is_some()
    }

    pub(super) fn aberta(janela: &Janela) -> Option<&SessaoAberta> {
        match &janela.tela {
            Tela::Sessao(sessao) => Some(sessao),
            Tela::Pareamento(_) => None,
        }
    }

    fn aviso_do_pareamento(janela: &Janela) -> Option<String> {
        match &janela.tela {
            Tela::Pareamento(tela) => tela.aviso.as_ref().map(ToString::to_string),
            Tela::Sessao(_) => None,
        }
    }

    fn despareamento(janela: &Janela) -> Option<&Despareamento> {
        match &janela.tela {
            Tela::Pareamento(tela) => tela.despareamento.as_deref(),
            Tela::Sessao(_) => None,
        }
    }

    /// Uma sessão guardada para um endereço onde ninguém ouve: o servidor fora do ar.
    pub(super) fn sessao_sem_servidor() -> Sessao {
        let escuta = std::net::TcpListener::bind("127.0.0.1:0").expect("porta livre");
        let servidor = format!("http://127.0.0.1:{}", escuta.local_addr().expect("endereço").port());
        Sessao {
            servidor,
            token: "t".repeat(43),
            dispositivo: awikabot_cliente::contrato::Dispositivo { id: "abcdefgh12345678".into(), nome: "Computador".into(), criado_em: 1 },
        }
    }

    fn conectada(janela: &Janela) -> bool {
        aberta(janela).is_some_and(|sessao| sessao.conexao == Some(Conexao::Conectada))
    }

    pub(super) fn pronta_com_bot(janela: &Janela) -> bool {
        conectada(janela) && aberta(janela).is_some_and(|sessao| !sessao.bots.is_empty() && sessao.selecionado.is_some())
    }

    fn ultima_mensagem(janela: &Janela) -> Option<&Mensagem> {
        aberta(janela)?.conversa.mensagens.last()
    }

    fn resposta_completa(janela: &Janela) -> bool {
        ultima_mensagem(janela).is_some_and(|ultima| ultima.estado == MensagemEstado::Completa && ultima.papel == MensagemPapel::Bot)
    }

    /// Os pedidos de aprovação do bot selecionado, do mais antigo para o mais novo.
    fn pedidos(janela: &Janela) -> Vec<Aprovacao> {
        let Some(sessao) = aberta(janela) else { return Vec::new() };
        let Some(bot_id) = &sessao.selecionado else { return Vec::new() };
        sessao.aprovacoes.do_bot(bot_id).into_iter().cloned().collect()
    }

    pub(super) fn estados_dos_pedidos(janela: &Janela) -> Vec<AprovacaoEstado> {
        pedidos(janela).iter().map(|aprovacao| aprovacao.estado).collect()
    }

    /// Um computador já pareado, como ficaria no cofre.
    pub(super) fn parear_pela_api(servidor: &ServidorDeTeste, nome: &str) -> Sessao {
        let pedido = PedidoPareamento { codigo: servidor.codigo_de_pareamento(), nome: nome.into() };
        let resposta = Api::new().parear(&servidor.base, &pedido).expect("parear pela API");
        Sessao { servidor: servidor.base.clone(), token: resposta.token, dispositivo: resposta.dispositivo }
    }

    pub(super) fn criar_bot_pela_api(sessao: &Sessao, nome: &str) -> Bot {
        Api::new()
            .criar_bot(
                &sessao.credencial(),
                &BotEntrada { nome: nome.into(), instrucoes: None, modelo: None, motor: None, esforco: None, cor: None, acesso: None },
            )
            .expect("criar bot pela API")
    }

    pub(super) fn cofre_com(guardada: &Sessao) -> Arc<CofreEmMemoria> {
        Arc::new(CofreEmMemoria::com(&sessao::serializar(guardada)))
    }

    /// Um servidor com um computador pareado e um bot, e a janela aberta nele, já conectada.
    pub(super) fn abrir_com_bot(
        cx: &mut TestAppContext,
        nome_do_bot: &str,
    ) -> (ServidorDeTeste, Sessao, Bot, Entity<Janela>, VisualTestContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        let bot = criar_bot_pela_api(&guardada, nome_do_bot);
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "sessão conectada, com o bot selecionado", pronta_com_bot);
        (servidor, guardada, bot, janela, cx)
    }

    #[gpui::test]
    fn endereco_sem_https_fora_da_rede_local_nem_sai_do_app(cx: &mut TestAppContext) {
        let cofre = Arc::new(CofreEmMemoria::default());
        let (janela, mut cx) = abrir(&cofre, cx);
        cx.simulate_input("http://bots.exemplo.com");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("ABCD-EFGH-2345");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert_eq!(
                aviso_do_pareamento(janela).as_deref(),
                Some("Use https:// neste endereço. http:// só vale para localhost e endereços da rede local.")
            );
            let Tela::Pareamento(tela) = &janela.tela else { panic!("devia continuar no pareamento") };
            assert!(!tela.ocupado, "nenhum pedido devia ter saído");
        });
        assert!(cofre.tentativas_de_gravar().is_empty());
    }

    #[gpui::test]
    fn pareia_pelo_teclado_guarda_a_sessao_conversa_e_despareia(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let cofre = Arc::new(CofreEmMemoria::default());
        let (janela, mut cx) = abrir(&cofre, cx);

        // Código errado primeiro: a mensagem do servidor aparece, a tela continua a mesma e nada é guardado.
        cx.simulate_input(&servidor.base);
        cx.simulate_keystrokes("tab");
        cx.simulate_input("AAAA-AAAA-AAAA");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "aviso de código inválido", |janela| aviso_do_pareamento(janela).is_some());
        janela.read_with(&cx, |janela, _| {
            assert_eq!(aviso_do_pareamento(janela).as_deref(), Some("Código inválido ou vencido. Gere outro no servidor."));
        });
        assert_eq!(cofre.valor(), None);

        // Apaga o código errado com a tecla de apagar e digita o certo.
        cx.simulate_keystrokes(&"backspace ".repeat(14));
        cx.simulate_input(&servidor.codigo_de_pareamento().to_lowercase());
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "sessão conectada", conectada);

        // A sessão foi para o cofre, com o endereço normalizado e um token que o servidor aceita.
        let guardada = sessao::carregar(cofre.as_ref()).expect("sessão guardada no cofre");
        assert_eq!(guardada.servidor, servidor.base);
        assert!(Api::new().listar_bots(&guardada.credencial()).is_ok());

        // Um bot criado pelo formulário: o teclado cai no nome, e Enter salva.
        clicar(&mut cx, "novo-bot");
        cx.simulate_input("Scout");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "bot criado e selecionado", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.bots.len() == 1 && sessao.selecionado.is_some() && sessao.formulario.is_none())
        });
        // Sem clicar em nada: fechado o formulário, o teclado volta ao campo de mensagem.
        cx.simulate_input("olá mundo");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "resposta completa do bot", resposta_completa);
        janela.read_with(&cx, |janela, cx| {
            let sessao = aberta(janela).expect("sessão");
            let textos: Vec<_> = sessao.conversa.mensagens.iter().map(|mensagem| (mensagem.papel, mensagem.texto.as_str())).collect();
            assert_eq!(textos, vec![(MensagemPapel::Usuario, "olá mundo"), (MensagemPapel::Bot, "Você disse: olá mundo")]);
            assert_eq!(sessao.compositor.read(cx).texto(), "", "o campo esvazia depois de enviar");
            assert_eq!(sessao.aviso, None);
        });

        // Desparear volta ao começo, esvazia o cofre, e o servidor passa a recusar o token.
        clicar(&mut cx, "desparear");
        janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_none()));
        assert_eq!(cofre.valor(), None);
        esperar(
            &mut cx,
            &janela,
            "o servidor confirma o despareamento",
            |janela| matches!(&janela.tela, Tela::Pareamento(tela) if tela.despareamento.is_none()),
        );
        assert!(!na_tela(&mut cx, "aviso-de-despareamento"), "com tudo feito, não há aviso");
        assert_eq!(Api::new().listar_bots(&guardada.credencial()), Err(ErroApi::NaoAutenticado));

        // De volta ao pareamento, o teclado cai no endereço do servidor.
        cx.simulate_input("bots.exemplo.com");
        janela.read_with(&cx, |janela, cx| {
            let Tela::Pareamento(tela) = &janela.tela else { panic!("devia estar no pareamento") };
            assert_eq!(tela.servidor.read(cx).texto(), "bots.exemplo.com");
        });
    }

    #[gpui::test]
    fn abre_direto_na_conversa_com_a_sessao_que_estava_no_cofre(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador já pareado");
        criar_bot_pela_api(&guardada, "Scout");

        let cofre = cofre_com(&guardada);
        let (janela, mut cx) = abrir(&cofre, cx);
        // Antes de qualquer resposta da rede, a tela já é a da conversa.
        janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some(), "devia abrir sem passar pelo pareamento"));
        esperar(&mut cx, &janela, "bots carregados e fluxo conectado", pronta_com_bot);
        assert_eq!(sessao::carregar(cofre.as_ref()), Some(guardada), "abrir não mexe no cofre");
    }

    #[gpui::test]
    fn cofre_com_lixo_ou_endereco_adulterado_cai_no_pareamento(cx: &mut TestAppContext) {
        let adulterada = r#"{"servidor":"http://bots.exemplo.com","token":"tttttttttttttttttttttttttttttttttttttttttttt","dispositivo":{"id":"abcdefgh12345678","nome":"x","criadoEm":1}}"#;
        for conteudo in ["isto não é uma sessão", "", adulterada] {
            let cofre = Arc::new(CofreEmMemoria::com(conteudo));
            let (janela, cx) = abrir(&cofre, cx);
            janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_none(), "{conteudo:?}"));
        }
    }

    #[gpui::test]
    fn token_revogado_no_servidor_volta_ao_pareamento_e_esvazia_o_cofre(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador perdido");
        let cofre = cofre_com(&guardada);
        let (janela, mut cx) = abrir(&cofre, cx);
        esperar(&mut cx, &janela, "sessão conectada", conectada);

        // O dono revoga este computador a partir de outro lugar; o próximo pedido do app descobre.
        Api::new().revogar_dispositivo(&guardada.credencial()).expect("revogar");
        let credencial = guardada.credencial();
        janela.update(&mut cx, |janela, cx| janela.carregar_bots(&credencial, cx));
        esperar(&mut cx, &janela, "volta ao pareamento", |janela| aberta(janela).is_none());
        janela.read_with(&cx, |janela, _| assert_eq!(aviso_do_pareamento(janela).as_deref(), Some(AVISO_DE_RECUSA)));
        assert_eq!(cofre.valor(), None);
    }

    #[gpui::test]
    fn recusa_que_vem_do_caminho_e_servidor_fora_do_ar_nao_desfazem_o_pareamento(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        // Um proxy que responde 401 com uma página dele, a tudo.
        let proxy = ServidorFalso::subir(|_, _| RespostaFalsa::html(401));
        // Um endereço onde não há ninguém ouvindo.
        let morto = {
            let escuta = std::net::TcpListener::bind("127.0.0.1:0").expect("porta livre");
            format!("http://127.0.0.1:{}", escuta.local_addr().expect("endereço").port())
        };
        for (caso, endereco) in [("401 de proxy", proxy.base.clone()), ("servidor fora do ar", morto)] {
            let guardada = Sessao {
                servidor: endereco,
                token: "t".repeat(43),
                dispositivo: awikabot_cliente::contrato::Dispositivo {
                    id: "abcdefgh12345678".into(),
                    nome: "Computador".into(),
                    criado_em: 1,
                },
            };
            let cofre = cofre_com(&guardada);
            let (janela, mut cx) = abrir(&cofre, cx);
            esperar(&mut cx, &janela, caso, |janela| aberta(janela).is_some_and(|sessao| sessao.aviso.is_some()));
            janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some(), "{caso}: a sessão devia continuar"));
            assert_eq!(sessao::carregar(cofre.as_ref()), Some(guardada), "{caso}: o cofre devia continuar com a sessão");
        }
    }

    #[gpui::test]
    fn desparear_com_o_cofre_so_de_leitura_e_o_servidor_fora_do_ar_avisa_que_o_acesso_continua(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let guardada = sessao_sem_servidor();
        let cofre = cofre_com(&guardada);
        // O cofre ainda lê, mas recusa apagar e sobrescrever.
        cofre.falhar_ao_apagar(true);
        cofre.falhar_ao_gravar(true);
        let (janela, mut cx) = abrir(&cofre, cx);
        esperar(&mut cx, &janela, "sessão aberta sem servidor", |janela| aberta(janela).is_some_and(|sessao| sessao.aviso.is_some()));

        clicar(&mut cx, "desparear");
        janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_none(), "a sessão local acaba de qualquer jeito"));
        esperar(&mut cx, &janela, "a revogação sem resposta", |janela| {
            despareamento(janela).is_some_and(|despareamento| despareamento.revogacao() == Revogacao::SemConfirmacao)
        });
        janela.read_with(&cx, |janela, _| {
            let aviso = despareamento(janela).and_then(Despareamento::aviso).expect("aviso do despareamento");
            assert!(aviso.starts_with("Este computador continua com acesso ao servidor"), "{aviso}");
        });
        assert!(na_tela(&mut cx, "aviso-de-despareamento"));
        assert!(na_tela(&mut cx, "tentar-desparear"));

        // O aviso diz a verdade: reaberto, o app volta à mesma sessão.
        assert_eq!(sessao::carregar(cofre.as_ref()), Some(guardada.clone()));
        let (reaberta, cx) = abrir(&cofre, &mut cx);
        reaberta.read_with(&cx, |janela, _| {
            assert_eq!(aberta(janela).map(|sessao| &sessao.credencial), Some(&guardada.credencial()));
        });
    }

    #[gpui::test]
    fn tentar_de_novo_termina_o_despareamento_que_o_servidor_nao_confirmou(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        // Um caminho que responde 502 a tudo até ser consertado; depois, aceita a revogação.
        let consertado = Arc::new(AtomicBool::new(false));
        let do_servidor = consertado.clone();
        let falso = ServidorFalso::subir(move |_, pedido| {
            if do_servidor.load(Ordering::SeqCst) && pedido.linha.starts_with("DELETE /v1/dispositivo ") {
                RespostaFalsa::json(204, "")
            } else {
                RespostaFalsa::html(502)
            }
        });
        let guardada = Sessao { servidor: falso.base.clone(), ..sessao_sem_servidor() };
        let cofre = cofre_com(&guardada);
        let (janela, mut cx) = abrir(&cofre, cx);
        esperar(&mut cx, &janela, "sessão aberta com o caminho fora do ar", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.aviso.is_some())
        });

        clicar(&mut cx, "desparear");
        assert_eq!(cofre.valor(), None, "o cofre se esvazia na hora");
        esperar(&mut cx, &janela, "a revogação sem confirmação", |janela| {
            despareamento(janela).is_some_and(|despareamento| despareamento.revogacao() == Revogacao::SemConfirmacao)
        });
        janela.read_with(&cx, |janela, _| {
            let aviso = despareamento(janela).and_then(Despareamento::aviso).expect("aviso do despareamento");
            assert!(aviso.contains("pode continuar valendo"), "{aviso}");
        });

        consertado.store(true, Ordering::SeqCst);
        clicar(&mut cx, "tentar-desparear");
        esperar(&mut cx, &janela, "o despareamento terminado", |janela| despareamento(janela).is_none());
        assert!(!na_tela(&mut cx, "aviso-de-despareamento"));
        let revogacoes = falso.pedidos().iter().filter(|pedido| pedido.linha.starts_with("DELETE /v1/dispositivo ")).count();
        assert_eq!(revogacoes, 2, "uma revogação a cada tentativa");
    }

    #[gpui::test]
    fn pareamento_que_nao_pode_ser_guardado_nao_vale_e_o_token_e_revogado(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let cofre = Arc::new(CofreEmMemoria::default());
        cofre.falhar_ao_gravar(true);
        let (janela, mut cx) = abrir(&cofre, cx);

        cx.simulate_input(&servidor.base);
        cx.simulate_keystrokes("tab");
        cx.simulate_input(&servidor.codigo_de_pareamento());
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "aviso de falha ao guardar", |janela| aviso_do_pareamento(janela).is_some());
        janela.read_with(&cx, |janela, _| {
            assert_eq!(
                aviso_do_pareamento(janela).as_deref(),
                Some("Não foi possível guardar o pareamento neste computador. Tente de novo.")
            );
        });

        // O token que o servidor entregou e não pôde ser guardado deixa de valer lá.
        let tentativa = cofre.tentativas_de_gravar().pop().expect("o app tentou guardar a sessão");
        let recusada = sessao::ler_guardada(Some(&tentativa)).expect("o que o app tentou gravar é uma sessão");
        esperar_fora(&mut cx, "o token que não foi guardado deixa de valer no servidor", || {
            Api::new().listar_bots(&recusada.credencial()) == Err(ErroApi::NaoAutenticado)
        });
    }

    #[gpui::test]
    fn lista_de_bots_atrasada_nao_desfaz_o_bot_novo_nem_a_edicao_que_o_fluxo_trouxe(cx: &mut TestAppContext) {
        let (_servidor, guardada, scout, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let credencial = guardada.credencial();
        // Uma busca da lista sai agora, e a resposta dela fica com o que o servidor tinha neste instante.
        let revisao = janela.read_with(&cx, |janela, _| aberta(janela).expect("sessão").bots.revisao());
        let antiga = Api::new().listar_bots(&credencial);

        // Enquanto ela não chega, outro aparelho cria um bot e renomeia o primeiro, e o fluxo traz as duas mudanças.
        let novo = criar_bot_pela_api(&guardada, "Vigia");
        let edicao =
            BotEdicao { nome: Some("Scout editado".into()), instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None };
        Api::new().editar_bot(&credencial, &scout.id, &edicao).expect("editar pela API");
        esperar(&mut cx, &janela, "o bot novo e a edição pelo fluxo", |janela| {
            aberta(janela).is_some_and(|sessao| {
                sessao.bots.iter().any(|bot| bot.id == novo.id) && sessao.bots.iter().any(|bot| bot.nome == "Scout editado")
            })
        });
        // A pessoa abre o bot novo.
        janela.update(&mut cx, |janela, cx| janela.selecionar(&credencial, novo.id.clone(), cx));

        // A lista velha chega agora: não tira o bot novo, não desfaz a edição, não muda a seleção.
        janela.update(&mut cx, |janela, cx| janela.ao_carregar_bots(&credencial, revisao, antiga, cx));
        let como_esta = |janela: &Janela| {
            let sessao = aberta(janela).expect("sessão");
            let nomes: Vec<String> = sessao.bots.iter().map(|bot| bot.nome.clone()).collect();
            (nomes, sessao.selecionado.clone())
        };
        let esperado = (vec!["Scout editado".to_owned(), "Vigia".to_owned()], Some(novo.id.clone()));
        janela.read_with(&cx, |janela, _| assert_eq!(como_esta(janela), esperado));

        // A busca é refeita, e a lista em dia diz o mesmo.
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| assert_eq!(como_esta(janela), esperado));
    }

    #[gpui::test]
    fn resposta_atrasada_de_uma_sessao_antiga_nao_derruba_a_nova(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let antiga = parear_pela_api(&servidor, "Sessão antiga");
        let nova = parear_pela_api(&servidor, "Sessão nova");
        let cofre = cofre_com(&nova);
        let (janela, mut cx) = abrir(&cofre, cx);
        esperar(&mut cx, &janela, "sessão nova conectada", conectada);

        // Chega agora a recusa de um pedido feito pela sessão antiga, antes de a pessoa trocar de sessão.
        let valor = janela.update(&mut cx, |janela, cx| janela.conferir::<()>(&antiga.credencial(), Err(ErroApi::NaoAutenticado), cx));
        assert_eq!(valor, None);
        janela.read_with(&cx, |janela, _| {
            assert_eq!(aberta(janela).map(|sessao| &sessao.credencial), Some(&nova.credencial()), "a sessão nova devia continuar");
        });
        assert_eq!(sessao::carregar(cofre.as_ref()), Some(nova.clone()));

        // A mesma recusa, para a sessão que está em uso, desfaz o pareamento.
        janela.update(&mut cx, |janela, cx| janela.conferir::<()>(&nova.credencial(), Err(ErroApi::NaoAutenticado), cx));
        janela.read_with(&cx, |janela, _| assert_eq!(aviso_do_pareamento(janela).as_deref(), Some(AVISO_DE_RECUSA)));
        assert_eq!(cofre.valor(), None);
    }

    #[gpui::test]
    fn depois_de_clicar_em_enviar_o_teclado_continua_no_campo_de_mensagem(cx: &mut TestAppContext) {
        let (_servidor, _guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.simulate_input("primeira");
        clicar(&mut cx, "enviar");
        esperar(&mut cx, &janela, "primeira resposta completa", resposta_completa);
        // Sem clicar no campo: o clique no botão não pode ter levado o teclado embora.
        cx.simulate_input("segunda");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "segunda resposta completa", |janela| {
            resposta_completa(janela) && aberta(janela).is_some_and(|sessao| sessao.conversa.mensagens.len() == 4)
        });
        janela.read_with(&cx, |janela, _| {
            let textos: Vec<_> =
                aberta(janela).expect("sessão").conversa.mensagens.iter().map(|mensagem| mensagem.texto.as_str()).collect();
            assert_eq!(textos, vec!["primeira", "Você disse: primeira", "segunda", "Você disse: segunda"]);
        });
    }

    #[gpui::test]
    fn o_aviso_de_versao_nova_aparece_no_pareamento_e_na_conversa(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        // De onde as versões sairiam não responde nada de útil: o painel fica só com a opção de avisar.
        let sem_versoes = ServidorFalso::subir(|_, _| RespostaFalsa::html(404));
        let pasta = std::env::temp_dir().join(format!("awikabot-teste-janela-atualizacao-{}", std::process::id()));
        let configuracao = Configuracao {
            origem: awikabot_cliente::atualizacao::Origem::de_teste(&sem_versoes.base),
            plataforma: "windows-x64".into(),
            atual: awikabot_cliente::atualizacao::Versao::deste_app(),
            pasta: pasta.clone(),
            politica: crate::confianca::politica_de_ninguem(),
            espera: Duration::ZERO,
            instalar: Arc::new(|_, _| Ok(())),
        };
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        criar_bot_pela_api(&guardada, "Scout");

        // Sem sessão: a tela é a de pareamento.
        cx.update(|cx| {
            campo::registrar_teclas(cx);
            registrar_teclas(cx);
            identificar_o_app(cx);
        });
        let sem_sessao: Arc<dyn Cofre> = Arc::new(CofreEmMemoria::default());
        let de_pareamento = cx.add_window(|window, cx| Janela::new(sem_sessao, Some(configuracao.clone()), None, window, cx));
        let mut no_pareamento = VisualTestContext::from_window(de_pareamento.into(), cx);
        assert!(na_tela(&mut no_pareamento, "alternar-aviso-de-versao"));

        // Com sessão: a tela é a da conversa, e o aviso fica na lateral.
        let com_sessao: Arc<dyn Cofre> = cofre_com(&guardada);
        let de_conversa = no_pareamento.add_window(|window, cx| Janela::new(com_sessao, Some(configuracao), None, window, cx));
        let mut na_conversa = VisualTestContext::from_window(de_conversa.into(), &no_pareamento);
        let raiz = de_conversa.root(&mut na_conversa).expect("raiz da janela");
        esperar(&mut na_conversa, &raiz, "sessão conectada, com o bot selecionado", pronta_com_bot);
        assert!(na_tela(&mut na_conversa, "alternar-aviso-de-versao"));
        let _ = std::fs::remove_dir_all(pasta);
    }

    // --- Formulário de bot --------------------------------------------------------

    #[gpui::test]
    fn cria_um_bot_pelo_formulario_com_nome_modelo_e_instrucoes(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "sessão conectada", conectada);

        clicar(&mut cx, "novo-bot");
        // Salvar sem nome não manda nada ao servidor: o erro aparece no campo.
        clicar(&mut cx, "salvar-bot");
        janela.read_with(&cx, |janela, _| {
            let formulario = aberta(janela).and_then(|sessao| sessao.formulario.as_ref()).expect("o formulário continua aberto");
            assert!(formulario.erros.nome.is_some(), "faltou o erro do nome");
            assert!(!formulario.ocupado, "nenhum pedido devia ter saído");
        });
        assert_eq!(Api::new().listar_bots(&guardada.credencial()).expect("listar").bots, Vec::new());

        // O teclado está no nome; Tab leva ao modelo e depois às instruções, onde Enter quebra a linha.
        cx.simulate_input("Scout");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("modelo-de-teste");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("Responda curto.");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("Em português.");
        clicar(&mut cx, "salvar-bot");
        esperar(&mut cx, &janela, "bot criado e formulário fechado", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.formulario.is_none() && sessao.bots.len() == 1 && sessao.selecionado.is_some())
        });

        let no_servidor = Api::new().listar_bots(&guardada.credencial()).expect("listar").bots;
        assert_eq!(no_servidor.len(), 1);
        assert_eq!(
            (no_servidor[0].nome.as_str(), no_servidor[0].modelo.as_deref(), no_servidor[0].instrucoes.as_str()),
            ("Scout", Some("modelo-de-teste"), "Responda curto.\nEm português.")
        );
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(sessao.selecionado.as_deref(), Some(no_servidor[0].id.as_str()), "o bot novo fica selecionado");
        });
    }

    #[gpui::test]
    fn edita_o_bot_selecionado_e_so_manda_o_que_mudou(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let listar = || Api::new().listar_bots(&guardada.credencial()).expect("listar").bots;

        // O formulário abre com os dados do bot. Esc fecha sem salvar o que foi digitado.
        clicar(&mut cx, "editar-bot");
        janela.read_with(&cx, |janela, cx| {
            let formulario = aberta(janela).and_then(|sessao| sessao.formulario.as_ref()).expect("formulário aberto");
            assert_eq!(formulario.nome.read(cx).texto(), "Scout");
            assert_eq!(formulario.bot.as_ref().map(|bot| bot.id.as_str()), Some(bot.id.as_str()));
        });
        cx.simulate_input(" que não vai ficar");
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some_and(|sessao| sessao.formulario.is_none())));
        assert_eq!(listar()[0].nome, "Scout");

        // Salvar sem mudar nada só fecha: o bot não é regravado.
        clicar(&mut cx, "editar-bot");
        clicar(&mut cx, "salvar-bot");
        janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some_and(|sessao| sessao.formulario.is_none())));
        assert_eq!(listar()[0].atualizado_em, bot.atualizado_em, "nada foi enviado ao servidor");

        // Troca o nome e põe um modelo; Enter no campo de modelo salva.
        clicar(&mut cx, "editar-bot");
        cx.simulate_keystrokes(&format!("{}-a", campo::tecla_principal()));
        cx.simulate_input("Batedor");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("modelo:2[beta]");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "bot editado e formulário fechado", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.formulario.is_none() && sessao.bots.iter().any(|bot| bot.nome == "Batedor"))
        });
        let editado = listar().remove(0);
        assert_eq!(
            (editado.nome.as_str(), editado.modelo.as_deref(), editado.id.as_str()),
            ("Batedor", Some("modelo:2[beta]"), bot.id.as_str())
        );

        // Apagar o modelo devolve o bot ao padrão do motor.
        clicar(&mut cx, "editar-bot");
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes(&format!("{}-a backspace enter", campo::tecla_principal()));
        esperar_fora(&mut cx, "modelo de volta ao padrão no servidor", || listar()[0].modelo.is_none());
        esperar(&mut cx, &janela, "formulário fechado", |janela| aberta(janela).is_some_and(|sessao| sessao.formulario.is_none()));
    }

    fn com_catalogo(janela: &Janela) -> bool {
        aberta(janela).is_some_and(|sessao| sessao.catalogo.is_some())
    }

    fn formulario_fechado(janela: &Janela) -> bool {
        aberta(janela).is_some_and(|sessao| sessao.formulario.is_none())
    }

    #[gpui::test]
    fn escolhe_a_cor_do_bot_e_volta_para_a_automatica(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "sessão conectada", conectada);
        let listar = || Api::new().listar_bots(&guardada.credencial()).expect("listar").bots;
        let cor_no_formulario = |cx: &mut VisualTestContext| {
            janela.read_with(cx, |janela, _| aberta(janela).and_then(|sessao| sessao.formulario.as_ref()).expect("formulário aberto").cor)
        };

        // O formulário abre na automática, com as seis cores ao lado.
        clicar(&mut cx, "novo-bot");
        for seletor in ["cor-automatica", "cor-menta", "cor-coral", "cor-ambar", "cor-lavanda", "cor-ceu", "cor-rosa"] {
            assert!(na_tela(&mut cx, seletor), "falta na tela: {seletor}");
        }
        assert_eq!(cor_no_formulario(&mut cx), None);
        cx.simulate_input("Coral");
        clicar(&mut cx, "cor-coral");
        assert_eq!(cor_no_formulario(&mut cx), Some(CorDeBot::Coral));
        clicar(&mut cx, "salvar-bot");
        esperar(&mut cx, &janela, "bot criado e formulário fechado", |janela| {
            formulario_fechado(janela) && aberta(janela).is_some_and(|sessao| sessao.bots.len() == 1)
        });
        assert_eq!(listar()[0].cor.as_deref(), Some("coral"));

        // A edição abre com a cor do bot; outra cor troca, e "Automática" devolve o bot à cor do id.
        clicar(&mut cx, "editar-bot");
        assert_eq!(cor_no_formulario(&mut cx), Some(CorDeBot::Coral));
        clicar(&mut cx, "cor-ceu");
        clicar(&mut cx, "salvar-bot");
        esperar_fora(&mut cx, "cor trocada no servidor", || listar()[0].cor.as_deref() == Some("ceu"));
        esperar(&mut cx, &janela, "formulário fechado", formulario_fechado);
        clicar(&mut cx, "editar-bot");
        clicar(&mut cx, "cor-automatica");
        clicar(&mut cx, "salvar-bot");
        esperar_fora(&mut cx, "cor automática no servidor", || listar()[0].cor.is_none());
        esperar(&mut cx, &janela, "formulário fechado", formulario_fechado);
    }

    #[gpui::test]
    fn escolhe_o_acesso_do_bot_pela_lista_e_mostra_a_recusa_da_chave_que_nao_existe(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "sessão conectada", conectada);
        let listar = || Api::new().listar_bots(&guardada.credencial()).expect("listar").bots;
        let acesso_no_formulario =
            |janela: &Janela| aberta(janela).and_then(|sessao| sessao.formulario.as_ref()).map(|formulario| formulario.acesso.clone());

        // O formulário abre seguindo o acesso do motor, com as três opções na tela.
        clicar(&mut cx, "novo-bot");
        for seletor in ["acesso-vazio", "acesso-assinatura", "acesso-chave"] {
            assert!(na_tela(&mut cx, seletor), "falta na tela: {seletor}");
        }
        janela.read_with(&cx, |janela, _| assert_eq!(acesso_no_formulario(janela).as_deref(), Some("")));
        cx.simulate_input("Scout");
        clicar(&mut cx, "acesso-assinatura");
        clicar(&mut cx, "salvar-bot");
        esperar(&mut cx, &janela, "bot criado e formulário fechado", |janela| {
            formulario_fechado(janela) && aberta(janela).is_some_and(|sessao| sessao.bots.len() == 1)
        });
        assert_eq!(listar()[0].acesso, Some(ModoDeAcesso::Assinatura));

        // A edição abre com o acesso do bot. A chave que ninguém guardou para o motor é recusada pelo
        // servidor: o formulário fica aberto, com a escolha e a frase, e o bot continua como estava.
        clicar(&mut cx, "editar-bot");
        janela.read_with(&cx, |janela, _| assert_eq!(acesso_no_formulario(janela).as_deref(), Some("assinatura")));
        clicar(&mut cx, "acesso-chave");
        clicar(&mut cx, "salvar-bot");
        esperar(&mut cx, &janela, "recusa da chave no formulário", |janela| {
            aberta(janela).and_then(|sessao| sessao.formulario.as_ref()).is_some_and(|formulario| {
                !formulario.ocupado && formulario.aviso.as_ref().is_some_and(|aviso| aviso.contains("chave de API guardada"))
            })
        });
        janela.read_with(&cx, |janela, _| assert_eq!(acesso_no_formulario(janela).as_deref(), Some("chave")));
        assert_eq!(listar()[0].acesso, Some(ModoDeAcesso::Assinatura));

        // "Padrão do motor" devolve o bot ao acesso do motor.
        clicar(&mut cx, "acesso-vazio");
        clicar(&mut cx, "salvar-bot");
        esperar_fora(&mut cx, "acesso de volta ao do motor no servidor", || listar()[0].acesso.is_none());
        esperar(&mut cx, &janela, "formulário fechado", formulario_fechado);
    }

    #[gpui::test]
    fn cria_e_edita_um_bot_pelas_listas_de_motor_modelo_e_esforco(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "sessão conectada", conectada);
        let listar = || Api::new().listar_bots(&guardada.credencial()).expect("listar").bots;

        // O formulário busca o catálogo e mostra as listas: o motor, "Auto" no topo dos modelos e "Padrão" nos esforços.
        clicar(&mut cx, "novo-bot");
        esperar(&mut cx, &janela, "catálogo carregado", com_catalogo);
        for seletor in ["motor-claude-code", "modelo-vazio", "modelo-opus", "modelo-outro", "esforco-vazio", "esforco-high"] {
            assert!(na_tela(&mut cx, seletor), "falta na tela: {seletor}");
        }
        cx.simulate_input("Scout");
        clicar(&mut cx, "motor-claude-code");
        clicar(&mut cx, "modelo-opus");
        clicar(&mut cx, "esforco-high");
        janela.read_with(&cx, |janela, cx| {
            let formulario = aberta(janela).and_then(|sessao| sessao.formulario.as_ref()).expect("formulário aberto");
            assert_eq!(
                (formulario.modelo.read(cx).texto(), formulario.motor.as_str(), formulario.esforco.as_str()),
                ("opus", "claude-code", "high")
            );
        });
        clicar(&mut cx, "salvar-bot");
        esperar(&mut cx, &janela, "bot criado e formulário fechado", |janela| {
            formulario_fechado(janela) && aberta(janela).is_some_and(|sessao| sessao.bots.len() == 1)
        });
        let criado = listar().remove(0);
        assert_eq!(
            (criado.nome.as_str(), criado.motor.as_str(), criado.modelo.as_deref(), criado.esforco.as_deref()),
            ("Scout", "claude-code", Some("opus"), Some("high"))
        );

        // Na edição o motor só aparece. "Auto" e "Padrão" devolvem o bot aos padrões do motor.
        clicar(&mut cx, "editar-bot");
        assert!(na_tela(&mut cx, "motor-do-bot"));
        assert!(!na_tela(&mut cx, "motor-claude-code"), "o motor não se escolhe na edição");
        clicar(&mut cx, "modelo-vazio");
        clicar(&mut cx, "esforco-vazio");
        clicar(&mut cx, "salvar-bot");
        esperar_fora(&mut cx, "modelo e esforço de volta ao padrão no servidor", || {
            let bot = listar().remove(0);
            bot.modelo.is_none() && bot.esforco.is_none()
        });
        assert_eq!(listar()[0].motor, "claude-code");
        esperar(&mut cx, &janela, "formulário fechado", formulario_fechado);

        // "Outro" esvazia o campo que tinha um modelo da lista e leva o teclado a ele; um modelo fora da
        // lista é aceito, e Enter no campo salva.
        clicar(&mut cx, "editar-bot");
        clicar(&mut cx, "modelo-sonnet");
        clicar(&mut cx, "modelo-outro");
        janela.read_with(&cx, |janela, cx| {
            let formulario = aberta(janela).and_then(|sessao| sessao.formulario.as_ref()).expect("formulário aberto");
            assert_eq!(formulario.modelo.read(cx).texto(), "");
        });
        cx.simulate_input("claude-modelo-novo");
        cx.simulate_keystrokes("enter");
        esperar_fora(&mut cx, "modelo fora da lista no servidor", || listar()[0].modelo.as_deref() == Some("claude-modelo-novo"));
        esperar(&mut cx, &janela, "formulário fechado", formulario_fechado);
    }

    #[gpui::test]
    fn modelo_fora_da_regra_fica_no_formulario_com_o_erro_do_campo(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        clicar(&mut cx, "editar-bot");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("modelo com espaço");
        cx.simulate_keystrokes("enter");
        janela.read_with(&cx, |janela, _| {
            let formulario = aberta(janela).and_then(|sessao| sessao.formulario.as_ref()).expect("o formulário continua aberto");
            assert!(formulario.erros.modelo.is_some());
            assert_eq!((formulario.erros.nome.as_ref(), formulario.erros.instrucoes.as_ref()), (None, None));
        });
        let no_servidor = Api::new().listar_bots(&guardada.credencial()).expect("listar").bots;
        assert_eq!(no_servidor[0].atualizado_em, bot.atualizado_em, "nada foi enviado ao servidor");
    }

    // --- Cartões de aprovação -----------------------------------------------------

    const BOT_COM_PEDIDO: &str = "botbotbotbotbot1";

    /// Um servidor em que o fluxo de eventos abre e fica aberto, sem contar nada do pedido, e em que
    /// as primeiras `quedas` buscas dos pendentes caem no caminho; as seguintes trazem um pedido
    /// que já esperava antes de o app conectar. Devolve também quantas buscas dos pendentes chegaram.
    fn servidor_com_pedido_que_ja_esperava(quedas: usize) -> (ServidorFalso, Arc<AtomicUsize>) {
        let bot = format!(
            r#"{{"id":"{BOT_COM_PEDIDO}","nome":"Vigia","instrucoes":"","modelo":null,"motor":"claude-code","esforco":null,"criadoEm":1,"atualizadoEm":1,"turnoAtivo":true}}"#
        );
        let pedido = format!(
            r#"{{"id":"pedidopedido0001","botId":"{BOT_COM_PEDIDO}","mensagemId":"mensagemmensag01","ferramenta":"Bash","resumo":"echo oi","estado":"pendente","criadaEm":1,"resolvidaEm":null}}"#
        );
        let buscas = Arc::new(AtomicUsize::new(0));
        let do_servidor = buscas.clone();
        let falso = ServidorFalso::subir(move |_, recebido| {
            let caminho = recebido.linha.split(' ').nth(1).unwrap_or_default();
            if caminho.starts_with("/v1/eventos") {
                return RespostaFalsa::fluxo("id: p-1\nevent: ping\ndata: \n\n").segurando(Duration::from_secs(30));
            }
            if caminho == "/v1/aprovacoes" {
                return if do_servidor.fetch_add(1, Ordering::SeqCst) < quedas {
                    RespostaFalsa::html(502)
                } else {
                    RespostaFalsa::json(200, &format!(r#"{{"aprovacoes":[{pedido}]}}"#))
                };
            }
            if caminho == "/v1/bots" {
                return RespostaFalsa::json(200, &format!(r#"{{"bots":[{bot}]}}"#));
            }
            if caminho.starts_with(&format!("/v1/bots/{BOT_COM_PEDIDO}/mensagens")) {
                return RespostaFalsa::json(200, r#"{"mensagens":[],"temMais":false}"#);
            }
            RespostaFalsa::json(404, r#"{"erro":"nao_encontrado"}"#)
        });
        (falso, buscas)
    }

    /// Abre a janela no servidor falso e espera as duas primeiras buscas dos pendentes caírem: a da
    /// abertura e a do primeiro contato do fluxo de eventos, com a nova tentativa marcada.
    fn abrir_com_duas_buscas_caidas(
        falso: &ServidorFalso,
        buscas: &Arc<AtomicUsize>,
        cx: &mut TestAppContext,
    ) -> (Entity<Janela>, VisualTestContext) {
        let guardada = Sessao { servidor: falso.base.clone(), ..sessao_sem_servidor() };
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        let contadas = buscas.clone();
        esperar(&mut cx, &janela, "as duas buscas caídas, com a nova tentativa marcada", move |janela| {
            aberta(janela).is_some_and(|sessao| {
                sessao.conexao == Some(Conexao::Conectada)
                    && sessao.carga_de_aprovacoes == Carga::Falhou
                    && sessao._espera_de_aprovacoes.is_some()
                    && contadas.load(Ordering::SeqCst) == 2
            })
        });
        assert!(na_tela(&mut cx, "pedidos-sem-conferir"));
        assert!(!na_tela(&mut cx, "aprovar"));
        (janela, cx)
    }

    fn com_o_cartao_do_pedido(janela: &Janela) -> bool {
        aberta(janela).is_some_and(|sessao| sessao.carga_de_aprovacoes == Carga::Pronta && sessao.aprovacoes.tem_pendente(BOT_COM_PEDIDO))
    }

    #[gpui::test]
    fn o_pedido_que_ja_esperava_aparece_quando_a_busca_volta_sozinha_depois_de_cair_duas_vezes(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (falso, buscas) = servidor_com_pedido_que_ja_esperava(2);
        let (janela, mut cx) = abrir_com_duas_buscas_caidas(&falso, &buscas, cx);

        // A tentativa marcada sai sozinha, com o fluxo de eventos aberto e sem reabrir o app.
        cx.executor().advance_clock(Duration::from_secs(30));
        esperar(&mut cx, &janela, "o cartão do pedido que já esperava", com_o_cartao_do_pedido);
        assert!(na_tela(&mut cx, "aprovar"));
        assert!(!na_tela(&mut cx, "pedidos-sem-conferir"));
        assert_eq!(buscas.load(Ordering::SeqCst), 3);
    }

    #[gpui::test]
    fn buscar_pedidos_de_novo_traz_o_cartao_na_hora(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (falso, buscas) = servidor_com_pedido_que_ja_esperava(2);
        let (janela, mut cx) = abrir_com_duas_buscas_caidas(&falso, &buscas, cx);

        // Sem o relógio andar: o botão pede a lista na hora.
        clicar(&mut cx, "buscar-pedidos");
        esperar(&mut cx, &janela, "o cartão do pedido que já esperava", com_o_cartao_do_pedido);
        assert!(na_tela(&mut cx, "aprovar"));
        assert_eq!(buscas.load(Ordering::SeqCst), 3);
    }

    #[gpui::test]
    fn o_cartao_aprova_pelo_botao_e_o_bot_segue(cx: &mut TestAppContext) {
        let (_servidor, _guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.simulate_input("!comando ls -la");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "pedido de aprovação pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);

        // O bot está parado à espera da pessoa: é isso que a lista de bots diz, e o cartão mostra o pedido inteiro.
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(situacao_do_bot(&sessao.bots[0], &sessao.aprovacoes), Some(Situacao::AguardandoAprovacao));
            let pedido = &pedidos(janela)[0];
            assert_eq!(pedido.bot_id, bot.id);
            assert!(pedido.resumo.contains("ls -la"), "o cartão mostra o comando: {:?}", pedido.resumo);
        });
        assert!(na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "negar"));

        clicar(&mut cx, "aprovar");
        esperar(&mut cx, &janela, "pedido aprovado e resposta completa", |janela| {
            estados_dos_pedidos(janela) == [AprovacaoEstado::Aprovada] && resposta_completa(janela)
        });
        assert!(!na_tela(&mut cx, "aprovar"), "resolvido, o cartão vira uma linha, sem botões");
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(situacao_do_bot(&sessao.bots[0], &sessao.aprovacoes), None);
            assert!(sessao.decidindo.is_empty());
        });
    }

    #[gpui::test]
    fn o_cartao_nega_pelo_botao_e_a_acao_nao_roda(cx: &mut TestAppContext) {
        let (_servidor, _guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.simulate_input("!gravar notas.txt");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "pedido de aprovação pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
        clicar(&mut cx, "negar");
        esperar(&mut cx, &janela, "pedido negado e turno terminado", |janela| {
            estados_dos_pedidos(janela) == [AprovacaoEstado::Negada]
                && ultima_mensagem(janela).is_some_and(|ultima| ultima.estado != MensagemEstado::EmAndamento)
        });
    }

    /// Uma tarefa do bot, criada e posta na fila por outro aparelho.
    pub(super) fn por_tarefa_na_fila(
        credencial: &Credencial,
        ambiente: &Ambiente,
        bot: &Bot,
        titulo: &str,
        descricao: Option<String>,
    ) -> Tarefa {
        let entrada = TarefaEntrada { bot_id: bot.id.clone(), template_id: None, titulo: titulo.into(), descricao, prioridade: None };
        let tarefa: Tarefa = enviar_direto(credencial, &format!("/v1/ambientes/{}/tarefas", ambiente.id), &entrada);
        let movimento = MovimentoDaTarefa { para: MovimentoDaTarefaPara::Pronta };
        let movida: Tarefa = enviar_direto(credencial, &format!("/v1/tarefas/{}/mover", tarefa.id), &movimento);
        assert_eq!(movida.coluna, ColunaDaTarefa::Rodando, "bot e ambiente livres: a tarefa começa na hora");
        movida
    }

    pub(super) fn coluna_no_servidor(credencial: &Credencial, tarefa: &Tarefa) -> ColunaDaTarefa {
        obter_direto::<Tarefa>(credencial, &format!("/v1/tarefas/{}", tarefa.id)).coluna
    }

    #[gpui::test]
    fn o_pedido_de_uma_tarefa_fica_fora_da_conversa_do_bot_que_leva_a_tarefa_e_o_parar_do_bot_para_a_tarefa(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let credencial = guardada.credencial();
        assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "tarefa-do-bot"));

        let ambiente: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Quadro".into() });
        let tarefa = por_tarefa_na_fila(&credencial, &ambiente, &bot, "!comando ls -la", None);
        esperar(&mut cx, &janela, "pedido de aprovação da tarefa", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);

        // O bot aparece ocupado e à espera da pessoa. A conversa dele não ganhou mensagem nenhuma
        // nem o cartão do pedido: as mensagens e o pedido são da tarefa.
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!((sessao.bots[0].turno_ativo, sessao.bots[0].tarefa_ativa.as_deref()), (true, Some(tarefa.id.as_str())));
            assert_eq!(situacao_do_bot(&sessao.bots[0], &sessao.aprovacoes), Some(Situacao::AguardandoAprovacao));
            assert!(sessao.conversa.mensagens.is_empty());
            let pedido = &pedidos(janela)[0];
            assert_eq!((pedido.bot_id.as_str(), pedido.tarefa_id.as_deref()), (bot.id.as_str(), Some(tarefa.id.as_str())));
            assert!(pedido.resumo.contains("ls -la"), "o pedido é o do comando: {:?}", pedido.resumo);
            assert!(sessao.foco_dos_cartoes.is_empty(), "nenhum botão de decisão na conversa do bot");
        });
        assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "negar") && !na_tela(&mut cx, "pedido-pendente"));
        // No lugar do cartão, a linha que diz que a tarefa espera a pessoa e leva até ela.
        assert!(na_tela(&mut cx, "tarefa-do-bot") && na_tela(&mut cx, "abrir-tarefa-do-bot"));
        assert!(na_tela(&mut cx, "parar") && !na_tela(&mut cx, "enviar"), "com o bot numa tarefa, o botão é o de parar");
        // Pelo teclado também não há o que decidir aqui: o Tab não acha botão de decisão.
        cx.simulate_keystrokes("tab enter");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        janela.read_with(&cx, |janela, _| {
            assert_eq!(estados_dos_pedidos(janela), [AprovacaoEstado::Pendente]);
            assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
        });

        // "Abrir a tarefa" leva ao quadro do ambiente dela, com a tarefa aberta: é lá que o cartão
        // tem os botões, e é por eles que o pedido se decide.
        clicar(&mut cx, "abrir-tarefa-do-bot");
        esperar(&mut cx, &janela, "a tarefa aberta, com o cartão do pedido", |janela| {
            aberta(janela)
                .is_some_and(|sessao| sessao.ambiente_aberto() == Some(ambiente.id.as_str()) && sessao.foco_dos_cartoes.len() == 1)
        });
        assert!(
            na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "negar") && !na_tela(&mut cx, "enviar")
        );
        clicar(&mut cx, "aprovar");
        esperar(&mut cx, &janela, "pedido aprovado e bot livre", |janela| {
            estados_dos_pedidos(janela) == [AprovacaoEstado::Aprovada] && aberta(janela).is_some_and(|sessao| !sessao.bots[0].turno_ativo)
        });
        assert_eq!(coluna_no_servidor(&credencial, &tarefa), ColunaDaTarefa::Concluida);

        // De volta à conversa do bot: o pedido resolvido da tarefa não deixou cartão nem linha, a
        // conversa continua vazia, e a linha da tarefa saiu com ela.
        clicar(&mut cx, "bot-0");
        assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "pedido-resolvido") && !na_tela(&mut cx, "tarefa-do-bot"));
        assert!(na_tela(&mut cx, "enviar"), "terminada a tarefa, volta o botão de enviar");
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(situacao_do_bot(&sessao.bots[0], &sessao.aprovacoes), None);
            assert!(sessao.decidindo.is_empty() && sessao.conversa.mensagens.is_empty());
            assert_eq!(sessao.aviso, None);
        });

        // Uma tarefa longa: a conversa do bot diz que ele roda a tarefa, e o "Parar" dela, que é o
        // do bot, para a tarefa.
        let longa = por_tarefa_na_fila(&credencial, &ambiente, &bot, "Tarefa longa", Some("palavra ".repeat(600).trim_end().into()));
        esperar(&mut cx, &janela, "bot ocupado pela tarefa longa", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.bots[0].tarefa_ativa.as_deref() == Some(longa.id.as_str()))
        });
        assert!(na_tela(&mut cx, "tarefa-do-bot") && na_tela(&mut cx, "abrir-tarefa-do-bot") && !na_tela(&mut cx, "aprovar"));
        clicar(&mut cx, "parar");
        esperar(&mut cx, &janela, "bot livre depois de parar", |janela| {
            aberta(janela).is_some_and(|sessao| !sessao.bots[0].turno_ativo && !sessao.parando)
        });
        assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "parar") && !na_tela(&mut cx, "tarefa-do-bot"));
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert!(sessao.conversa.mensagens.is_empty());
            assert_eq!(sessao.aviso, None);
        });
        assert_eq!(coluna_no_servidor(&credencial, &longa), ColunaDaTarefa::Falhou);
    }

    #[gpui::test]
    fn pedido_que_ja_esperava_aparece_ao_abrir_o_app_e_decisao_de_outro_aparelho_chega_pelo_fluxo(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        let outro = parear_pela_api(&servidor, "Celular");
        let bot = criar_bot_pela_api(&guardada, "Scout");
        let api = Api::new();
        // O pedido nasce antes de o app abrir.
        api.enviar_turno(&outro.credencial(), &bot.id, &PedidoTurno { texto: "!comando whoami".into() }).expect("turno");
        esperar_fora_do_app("pedido pendente no servidor", || {
            api.listar_aprovacoes(&outro.credencial()).is_ok_and(|lista| lista.aprovacoes.len() == 1)
        });

        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "o pedido que já esperava aparece", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
        assert!(na_tela(&mut cx, "aprovar"));

        // O celular nega: o cartão daqui acompanha, sem ninguém clicar em nada.
        let pedido = janela.read_with(&cx, |janela, _| pedidos(janela)[0].clone());
        api.decidir_aprovacao(&outro.credencial(), &pedido.id, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Negar })
            .expect("negar");
        esperar(&mut cx, &janela, "pedido negado pelo outro aparelho", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Negada]);
        assert!(!na_tela(&mut cx, "aprovar"));
    }

    #[gpui::test]
    fn pedido_resolvido_antes_de_o_app_abrir_aparece_na_conversa_como_linha(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        let outro = parear_pela_api(&servidor, "Celular");
        let bot = criar_bot_pela_api(&guardada, "Scout");
        let api = Api::new();
        // O pedido nasce, é negado e o turno termina antes de o app abrir: nada disso passa pelo fluxo daqui.
        api.enviar_turno(&outro.credencial(), &bot.id, &PedidoTurno { texto: "!comando whoami".into() }).expect("turno");
        esperar_fora_do_app("pedido pendente no servidor", || {
            api.listar_aprovacoes(&outro.credencial()).is_ok_and(|lista| lista.aprovacoes.len() == 1)
        });
        let pedido = api.listar_aprovacoes(&outro.credencial()).expect("pendentes").aprovacoes.remove(0);
        let negada = api
            .decidir_aprovacao(&outro.credencial(), &pedido.id, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Negar })
            .expect("negar");
        esperar_fora_do_app("turno terminado no servidor", || {
            api.listar_bots(&outro.credencial()).is_ok_and(|lista| !lista.bots[0].turno_ativo)
        });

        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "o pedido resolvido vem com a conversa", |janela| pedidos(janela) == [negada.clone()]);
        assert!(na_tela(&mut cx, "pedido-resolvido"), "a linha do pedido está na conversa");
        assert!(!na_tela(&mut cx, "aprovar"), "resolvido, não há o que decidir");
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(situacao_do_bot(&sessao.bots[0], &sessao.aprovacoes), None);
            assert_eq!(ultima_mensagem(janela).map(|ultima| ultima.id.as_str()), Some(negada.mensagem_id.as_str()));
        });
    }

    #[gpui::test]
    fn sem_o_fluxo_de_eventos_o_pedido_que_esperava_ainda_aparece_ao_abrir(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        // Um caminho que deixa passar os pedidos comuns e derruba o fluxo de eventos, como um proxy mal configurado.
        let servidor = ServidorFalso::subir(|_, pedido| {
            let linha = pedido.linha.as_str();
            if linha.contains("/v1/eventos") {
                RespostaFalsa::html(502)
            } else if linha.contains("/v1/aprovacoes") {
                RespostaFalsa::json(
                    200,
                    r#"{"aprovacoes":[{"id":"aprovacao0000001","botId":"botbotbotbotbot1","mensagemId":"mensagem00000001","ferramenta":"Bash","resumo":"ls","estado":"pendente","criadaEm":2,"resolvidaEm":null}]}"#,
                )
            } else if linha.contains("/mensagens") {
                RespostaFalsa::json(200, r#"{"mensagens":[],"temMais":false}"#)
            } else if linha.contains("/v1/bots") {
                RespostaFalsa::json(
                    200,
                    r#"{"bots":[{"id":"botbotbotbotbot1","nome":"Scout","instrucoes":"","modelo":null,"criadoEm":1,"atualizadoEm":1,"turnoAtivo":true}]}"#,
                )
            } else {
                RespostaFalsa::html(404)
            }
        });
        let guardada = Sessao {
            servidor: servidor.base.clone(),
            token: "t".repeat(43),
            dispositivo: awikabot_cliente::contrato::Dispositivo { id: "abcdefgh12345678".into(), nome: "Computador".into(), criado_em: 1 },
        };
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "o pedido pendente aparece sem o fluxo", |janela| {
            estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]
        });
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_ne!(sessao.conexao, Some(Conexao::Conectada), "o fluxo não conectou neste teste");
            assert_eq!(situacao_do_bot(&sessao.bots[0], &sessao.aprovacoes), Some(Situacao::AguardandoAprovacao));
        });
        assert!(na_tela(&mut cx, "aprovar"), "o cartão está na conversa, com os botões");
    }

    fn esperar_fora_do_app(o_que: &str, condicao: impl Fn() -> bool) {
        let limite = Instant::now() + Duration::from_secs(20);
        while !condicao() {
            assert!(Instant::now() < limite, "não aconteceu: {o_que}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[gpui::test]
    fn decidir_um_pedido_que_outro_aparelho_ja_resolveu_avisa_e_nao_desfaz_o_desfecho(cx: &mut TestAppContext) {
        let (servidor, _guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let outro = parear_pela_api(&servidor, "Celular");
        cx.simulate_input("!comando date");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "pedido de aprovação pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
        let pedido = janela.read_with(&cx, |janela, _| pedidos(janela)[0].clone());
        assert_eq!(pedido.bot_id, bot.id);

        // O celular nega; antes de o evento chegar aqui, a pessoa aprova no computador.
        Api::new()
            .decidir_aprovacao(&outro.credencial(), &pedido.id, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Negar })
            .expect("negar pelo celular");
        janela.update(&mut cx, |janela, cx| janela.decidir(pedido.id.clone(), DecisaoAprovacaoDecisao::Aprovar, cx));
        esperar(&mut cx, &janela, "o desfecho do servidor prevalece", |janela| {
            estados_dos_pedidos(janela) == [AprovacaoEstado::Negada] && aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty())
        });
        janela.read_with(&cx, |janela, _| {
            assert_eq!(
                aberta(janela).and_then(|sessao| sessao.aviso.as_ref()).map(ToString::to_string).as_deref(),
                Some("Este pedido já tinha sido resolvido.")
            );
        });
    }

    // --- Aviso do sistema ---------------------------------------------------------

    #[gpui::test]
    fn com_a_janela_na_frente_o_pedido_nao_gera_aviso_do_sistema(cx: &mut TestAppContext) {
        let (_servidor, _guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        janela.read_with(&cx, |janela, _| assert!(janela.na_frente, "a janela de teste abre na frente"));
        cx.simulate_input("!comando ls");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "pedido de aprovação pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
        assert_eq!(cx.shown_system_notifications(), Vec::new(), "quem está olhando para o app vê o cartão");
    }

    #[gpui::test]
    fn com_a_janela_em_segundo_plano_o_pedido_gera_aviso_sem_o_conteudo_e_o_clique_abre_a_conversa(cx: &mut TestAppContext) {
        let (_servidor, guardada, primeiro, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let segundo = criar_bot_pela_api(&guardada, "Vigia");
        esperar(&mut cx, &janela, "segundo bot na lista", |janela| aberta(janela).is_some_and(|sessao| sessao.bots.len() == 2));
        janela.read_with(&cx, |janela, _| {
            assert_eq!(aberta(janela).and_then(|sessao| sessao.selecionado.as_deref()), Some(primeiro.id.as_str()));
        });

        // A pessoa vai para outro programa; o segundo bot, que nem está na tela, pede uma aprovação.
        cx.deactivate_window();
        janela.read_with(&cx, |janela, _| assert!(!janela.na_frente));
        Api::new()
            .enviar_turno(&guardada.credencial(), &segundo.id, &PedidoTurno { texto: "!comando cat senha-do-banco.txt".into() })
            .expect("turno");
        esperar(&mut cx, &janela, "pedido do segundo bot conhecido", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tem_pendente(&segundo.id))
        });

        let avisos = cx.shown_system_notifications();
        assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");
        let aviso = &avisos[0];
        assert_eq!(aviso.title.as_ref(), "Vigia pede aprovação");
        assert!(
            !aviso.body.contains("senha-do-banco") && !aviso.title.contains("senha-do-banco"),
            "o aviso não leva o conteúdo: {aviso:?}"
        );
        assert!(aviso.actions.is_empty(), "a decisão é no cartão, que mostra o pedido inteiro");

        // O clique no aviso traz a janela para a conversa do bot que pediu.
        cx.simulate_system_notification_response(SystemNotificationResponse { tag: aviso.tag.clone(), action_id: None });
        esperar(&mut cx, &janela, "conversa do segundo bot aberta", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.selecionado.as_deref() == Some(segundo.id.as_str()))
                && estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]
        });
        assert!(na_tela(&mut cx, "aprovar"));
    }

    // --- Bandeja -------------------------------------------------------------------

    /// Liga a janela de teste a um ícone de mentira, pelo mesmo caminho do app: os eventos que o
    /// ícone de verdade mandaria entram pelo canal devolvido.
    fn ligar_bandeja_de_teste(cx: &mut VisualTestContext, sem_mostrar: bool) -> mpsc::UnboundedSender<DaBandeja> {
        let (icone, eventos) = mpsc::unbounded();
        let janela = cx.window_handle().downcast::<Janela>().expect("a janela do app");
        TestAppContext::update(cx, |cx| ligar_bandeja(janela, eventos, sem_mostrar, cx));
        icone
    }

    /// O que o Windows faz com a janela escondida: ela deixa de ser a da frente.
    fn fechar_para_a_bandeja(cx: &mut VisualTestContext) {
        assert!(!cx.simulate_close(), "com o ícone na bandeja, fechar não fecha a janela");
        cx.deactivate_window();
        cx.run_until_parked();
    }

    #[gpui::test]
    fn com_a_bandeja_fechar_so_esconde_e_o_pedido_vira_aviso_que_traz_a_janela_de_volta(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let _icone = ligar_bandeja_de_teste(&mut cx, false);
        fechar_para_a_bandeja(&mut cx);
        janela.read_with(&cx, |janela, _| {
            assert_eq!(janela.presenca, Presenca::Escondida);
            assert!(!janela.na_frente);
            assert!(conectada(janela), "a sessão segue conectada");
        });

        Api::new().enviar_turno(&guardada.credencial(), &bot.id, &PedidoTurno { texto: "!comando uptime".into() }).expect("turno");
        esperar(&mut cx, &janela, "pedido pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
        let avisos = cx.shown_system_notifications();
        assert_eq!(avisos.len(), 1, "o pedido que chega com a janela na bandeja vira aviso: {avisos:?}");

        // O clique no aviso traz a janela escondida de volta, no cartão do pedido.
        cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
        esperar(&mut cx, &janela, "janela de volta, na frente", |janela| janela.presenca == Presenca::NaTela && janela.na_frente);
        assert!(na_tela(&mut cx, "aprovar"));
    }

    #[gpui::test]
    fn o_icone_da_bandeja_mostra_a_janela_escondida(cx: &mut TestAppContext) {
        let (_servidor, _guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let icone = ligar_bandeja_de_teste(&mut cx, false);
        fechar_para_a_bandeja(&mut cx);
        janela.read_with(&cx, |janela, _| assert_eq!(janela.presenca, Presenca::Escondida));

        icone.unbounded_send(DaBandeja::Abrir).expect("clique no ícone");
        esperar(&mut cx, &janela, "janela de volta, na frente", |janela| janela.presenca == Presenca::NaTela && janela.na_frente);
        // E fecha para a bandeja de novo, quantas vezes for.
        fechar_para_a_bandeja(&mut cx);
        janela.read_with(&cx, |janela, _| assert_eq!(janela.presenca, Presenca::Escondida));
    }

    #[gpui::test]
    fn aberto_pelo_windows_o_app_comeca_so_na_bandeja_e_o_icone_mostra_a_janela(cx: &mut TestAppContext) {
        let (_servidor, _guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.deactivate_window();
        let icone = ligar_bandeja_de_teste(&mut cx, true);
        janela.read_with(&cx, |janela, _| {
            assert_eq!(janela.presenca, Presenca::NuncaMostrada);
            assert!(aberta(janela).is_some(), "a sessão do cofre abre mesmo sem a janela à mostra");
        });
        icone.unbounded_send(DaBandeja::Abrir).expect("clique no ícone");
        esperar(&mut cx, &janela, "janela na frente", |janela| janela.presenca == Presenca::NaTela && janela.na_frente);
    }

    #[gpui::test]
    fn o_aviso_do_sistema_e_recolhido_quando_o_pedido_e_resolvido_em_outro_aparelho(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.deactivate_window();
        let api = Api::new();
        api.enviar_turno(&guardada.credencial(), &bot.id, &PedidoTurno { texto: "!comando uptime".into() }).expect("turno");
        esperar(&mut cx, &janela, "pedido pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
        let pedido = janela.read_with(&cx, |janela, _| pedidos(janela)[0].clone());
        let etiqueta = etiqueta_do_aviso(&pedido.id);
        assert_eq!(
            cx.delivered_system_notifications().iter().map(|aviso| aviso.tag.to_string()).collect::<Vec<_>>(),
            vec![etiqueta.clone()]
        );

        api.decidir_aprovacao(&guardada.credencial(), &pedido.id, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Aprovar })
            .expect("aprovar de outro lugar");
        esperar(&mut cx, &janela, "pedido aprovado", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Aprovada]);
        assert_eq!(cx.dismissed_system_notifications().iter().map(ToString::to_string).collect::<Vec<_>>(), vec![etiqueta]);
        assert_eq!(cx.delivered_system_notifications(), Vec::new());
    }

    // --- Motores -------------------------------------------------------------------

    const CHAVE_DE_TESTE: &str = "sk-ant-api03-chave-de-teste-0123456789";

    fn tela_de_motores(janela: &Janela) -> Option<&TelaDeMotores> {
        aberta(janela)?.motores.as_ref()
    }

    fn acesso_na_tela<'a>(janela: &'a Janela, motor: &str) -> Option<&'a AcessoDoMotor> {
        tela_de_motores(janela)?.estado.acesso(motor)
    }

    fn aviso_do_motor(janela: &Janela, motor: &str) -> Option<String> {
        tela_de_motores(janela)?.estado.aviso(motor).map(|aviso| aviso.texto.clone())
    }

    fn motores_carregados(janela: &Janela) -> bool {
        tela_de_motores(janela).is_some_and(|tela| !tela.estado.acessos().is_empty())
    }

    fn texto_da_chave(janela: &Entity<Janela>, motor: &str, cx: &mut VisualTestContext) -> String {
        cx.run_until_parked();
        janela.read_with(cx, |janela, cx| {
            let campo = tela_de_motores(janela).and_then(|tela| tela.campo_da_chave(motor)).expect("o campo da chave está na tela");
            campo.read(cx).texto().to_owned()
        })
    }

    #[gpui::test]
    fn na_tela_de_motores_a_chave_e_guardada_escolhida_e_apagada_pelos_botoes_e_pelo_teclado(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let do_claude = || {
            let lista = Api::new().listar_acessos(&guardada.credencial()).expect("acessos no servidor");
            lista.acessos.into_iter().find(|acesso| acesso.motor == "claude-code").expect("o Claude Code está na lista")
        };
        // Um rascunho para o bot: a chave não pode ir parar nele.
        cx.simulate_input("rascunho do bot");

        clicar(&mut cx, "motores");
        esperar(&mut cx, &janela, "a lista dos motores", motores_carregados);
        assert!(!na_tela(&mut cx, "enviar"), "a tela toma o lugar da conversa");
        for seletor in [
            "acesso-claude-code-assinatura",
            "acesso-claude-code-chave",
            "chave-claude-code",
            "guardar-chave-claude-code",
            "assinatura-claude-code",
            "chave-codex",
            "aviso-de-conversa-nova-codex",
            "em-prova-antigravity",
        ] {
            assert!(na_tela(&mut cx, seletor), "falta na tela: {seletor}");
        }
        for seletor in ["apagar-chave-claude-code", "aviso-de-conversa-nova-claude-code", "em-prova-claude-code"] {
            assert!(!na_tela(&mut cx, seletor), "sobra na tela: {seletor}");
        }
        janela.read_with(&cx, |janela, _| {
            let antigravity = acesso_na_tela(janela, "antigravity").expect("o Antigravity está na lista");
            assert_eq!(antigravity.assinatura, AcessoDoMotorAssinatura::Desconhecida);
        });

        // "Chave de API" sem chave guardada: o servidor recusa, e a tela diz o que fazer.
        clicar(&mut cx, "acesso-claude-code-chave");
        esperar(&mut cx, &janela, "o aviso de que falta a chave", |janela| {
            aviso_do_motor(janela, "claude-code").as_deref() == Some("Guarde uma chave de API deste motor antes de escolher esse acesso.")
        });
        assert_eq!(do_claude().modo, ModoDeAcesso::Assinatura);

        // O teclado foi para o campo da chave do primeiro motor. Uma chave fora do formato não sai do app.
        cx.simulate_input("curta");
        assert_eq!(texto_da_chave(&janela, "claude-code", &mut cx), "curta");
        clicar(&mut cx, "guardar-chave-claude-code");
        janela.read_with(&cx, |janela, _| {
            let aviso = aviso_do_motor(janela, "claude-code").unwrap_or_default();
            assert!(aviso.starts_with("A chave de API tem de 8 a 512 caracteres"), "{aviso}");
            assert_eq!(tela_de_motores(janela).and_then(|tela| tela.estado.em_curso("claude-code")), None, "nenhum pedido saiu");
        });
        assert!(!do_claude().chave_guardada);

        // A chave de verdade, colada com o fim de linha; Enter guarda.
        let principal = campo::tecla_principal();
        cx.simulate_keystrokes(&format!("{principal}-a backspace"));
        cx.write_to_clipboard(ClipboardItem::new_string(format!("  {CHAVE_DE_TESTE}\n")));
        cx.simulate_keystrokes(&format!("{principal}-v enter"));
        esperar(&mut cx, &janela, "a chave guardada", |janela| {
            acesso_na_tela(janela, "claude-code").is_some_and(|acesso| acesso.chave_guardada)
        });
        let no_servidor = do_claude();
        assert_eq!((no_servidor.modo, no_servidor.chave_guardada), (ModoDeAcesso::Assinatura, true));
        assert_eq!(texto_da_chave(&janela, "claude-code", &mut cx), "", "a chave sai do campo depois de guardada");
        janela.read_with(&cx, |janela, _| {
            assert_eq!(
                aviso_do_motor(janela, "claude-code").as_deref(),
                Some("Chave guardada. Para o motor usá-la, escolha \"Chave de API\".")
            );
        });
        assert!(na_tela(&mut cx, "apagar-chave-claude-code"));
        // Desfazer no campo não a traz de volta.
        cx.simulate_keystrokes(&format!("{principal}-z"));
        assert_eq!(texto_da_chave(&janela, "claude-code", &mut cx), "");

        // A chave não foi para o rascunho nem para o campo de mensagem, e o servidor não a devolve.
        janela.read_with(&cx, |janela, cx| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(sessao.compositor.read(cx).texto(), "rascunho do bot");
            let rascunhos: Vec<(String, String)> =
                sessao.rascunhos.com_texto().map(|(bot_id, texto)| (bot_id.to_owned(), texto.to_owned())).collect();
            assert_eq!(rascunhos, [(bot.id.clone(), "rascunho do bot".to_owned())]);
        });
        assert!(!format!("{:?}", Api::new().listar_acessos(&guardada.credencial())).contains(CHAVE_DE_TESTE));

        // Tab passa ao campo do motor seguinte.
        cx.simulate_keystrokes("tab");
        cx.simulate_input("do codex");
        assert_eq!(texto_da_chave(&janela, "codex", &mut cx), "do codex");
        assert_eq!(texto_da_chave(&janela, "claude-code", &mut cx), "");

        // Agora a chave vale como acesso.
        clicar(&mut cx, "acesso-claude-code-chave");
        esperar(&mut cx, &janela, "o Claude Code na chave", |janela| {
            acesso_na_tela(janela, "claude-code").is_some_and(|acesso| acesso.modo == ModoDeAcesso::Chave)
        });
        assert_eq!(do_claude().modo, ModoDeAcesso::Chave);

        // Apagar a chave em uso volta o motor à assinatura.
        clicar(&mut cx, "apagar-chave-claude-code");
        esperar(&mut cx, &janela, "a chave apagada", |janela| {
            acesso_na_tela(janela, "claude-code").is_some_and(|acesso| !acesso.chave_guardada)
        });
        let no_servidor = do_claude();
        assert_eq!((no_servidor.modo, no_servidor.chave_guardada), (ModoDeAcesso::Assinatura, false));
        janela.read_with(&cx, |janela, _| {
            assert_eq!(aviso_do_motor(janela, "claude-code").as_deref(), Some("Chave apagada. O Claude Code voltou a usar a assinatura."));
        });
        assert!(!na_tela(&mut cx, "apagar-chave-claude-code"));

        // Esc fecha a tela: a conversa volta, com o rascunho no campo e o teclado nele.
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert!(tela_de_motores(janela).is_none()));
        assert!(na_tela(&mut cx, "enviar"));
        cx.simulate_input(" e mais");
        assert_eq!(texto_do_campo(&janela, &mut cx), "rascunho do bot e mais");
    }

    #[gpui::test]
    fn a_tela_de_motores_o_formulario_e_a_conversa_se_revezam_no_mesmo_lugar(cx: &mut TestAppContext) {
        let (_servidor, _guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let no_lugar = |janela: &Janela| {
            let sessao = aberta(janela).expect("sessão");
            (sessao.motores.is_some(), sessao.formulario.is_some())
        };

        clicar(&mut cx, "motores");
        esperar(&mut cx, &janela, "a lista dos motores", motores_carregados);
        // O formulário toma o lugar da tela, e a tela, o do formulário.
        clicar(&mut cx, "novo-bot");
        janela.read_with(&cx, |janela, _| assert_eq!(no_lugar(janela), (false, true)));
        clicar(&mut cx, "motores");
        janela.read_with(&cx, |janela, _| assert_eq!(no_lugar(janela), (true, false)));
        // O botão "Fechar" volta à conversa, e o clique num bot da lista também.
        clicar(&mut cx, "fechar-motores");
        janela.read_with(&cx, |janela, _| assert_eq!(no_lugar(janela), (false, false)));
        assert!(na_tela(&mut cx, "enviar"));
        clicar(&mut cx, "motores");
        clicar(&mut cx, "bot-0");
        janela.read_with(&cx, |janela, _| assert_eq!(no_lugar(janela), (false, false)));
        assert!(na_tela(&mut cx, "enviar"));
    }

    /// Um servidor com um bot e o fluxo de eventos aberto, em que as rotas dos motores respondem o que
    /// `motores` disser, pelo método e pelo caminho do pedido.
    fn servidor_com_motores(motores: impl Fn(&str, &str) -> RespostaFalsa + Send + Sync + 'static) -> ServidorFalso {
        ServidorFalso::subir(move |_, recebido| {
            let mut partes = recebido.linha.split(' ');
            let (metodo, caminho) = (partes.next().unwrap_or_default(), partes.next().unwrap_or_default());
            if caminho.starts_with("/v1/eventos") {
                RespostaFalsa::fluxo("id: p-1\nevent: ping\ndata: \n\n").segurando(Duration::from_secs(30))
            } else if caminho.starts_with("/v1/motores") {
                motores(metodo, caminho)
            } else if caminho == "/v1/aprovacoes" {
                RespostaFalsa::json(200, r#"{"aprovacoes":[]}"#)
            } else if caminho.contains("/mensagens") {
                RespostaFalsa::json(200, r#"{"mensagens":[],"temMais":false}"#)
            } else if caminho == "/v1/bots" {
                RespostaFalsa::json(
                    200,
                    r#"{"bots":[{"id":"botbotbotbotbot1","nome":"Scout","instrucoes":"","modelo":null,"motor":"claude-code","esforco":null,"criadoEm":1,"atualizadoEm":1,"turnoAtivo":false}]}"#,
                )
            } else {
                RespostaFalsa::json(404, r#"{"erro":"nao_encontrado"}"#)
            }
        })
    }

    const ACESSOS_DE_MENTIRA: &str = r#"{"acessos":[
        {"motor":"claude-code","nome":"Claude Code","pronto":true,"modo":"assinatura","chaveGuardada":false,"assinatura":"ausente"},
        {"motor":"codex","nome":"Codex","pronto":true,"modo":"assinatura","chaveGuardada":true,"assinatura":"conectada"},
        {"motor":"antigravity","nome":"Antigravity","pronto":false,"modo":"assinatura","chaveGuardada":false,"assinatura":"desconhecida"}
    ]}"#;

    /// Abre a janela numa sessão do servidor falso, com o bot na tela.
    pub(super) fn abrir_no_falso(falso: &ServidorFalso, cx: &mut TestAppContext) -> (Entity<Janela>, VisualTestContext) {
        cx.executor().allow_parking();
        let guardada = Sessao { servidor: falso.base.clone(), ..sessao_sem_servidor() };
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "sessão conectada, com o bot selecionado", pronta_com_bot);
        (janela, cx)
    }

    #[gpui::test]
    fn servidor_anterior_a_escolha_do_acesso_pede_para_atualizar_o_servidor(cx: &mut TestAppContext) {
        let falso = servidor_com_motores(|_, _| RespostaFalsa::json(404, r#"{"erro":"nao_encontrado"}"#));
        let (janela, mut cx) = abrir_no_falso(&falso, cx);
        clicar(&mut cx, "motores");
        esperar(&mut cx, &janela, "a tela diz que o servidor é anterior", |janela| {
            tela_de_motores(janela).is_some_and(|tela| tela.estado.lista() == &Lista::ServidorAnterior)
        });
        assert!(na_tela(&mut cx, "motores-servidor-anterior"));
        assert!(!na_tela(&mut cx, "motores-buscar-de-novo"), "buscar de novo não muda nada: é o servidor que precisa ser atualizado");
        // O 404 do servidor não é recusa do token: a sessão continua.
        janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some_and(|sessao| sessao.aviso.is_none())));
    }

    #[gpui::test]
    fn tab_na_tela_de_motores_sem_campo_de_chave_nao_derruba_o_app(cx: &mut TestAppContext) {
        let falso = servidor_com_motores(|_, _| RespostaFalsa::json(404, r#"{"erro":"nao_encontrado"}"#));
        let (janela, mut cx) = abrir_no_falso(&falso, cx);
        clicar(&mut cx, "motores");
        esperar(&mut cx, &janela, "a tela sem lista, sem campo de chave", |janela| {
            tela_de_motores(janela).is_some_and(|tela| tela.estado.lista() == &Lista::ServidorAnterior && tela.chaves.is_empty())
        });
        // Sem campo nenhum na tela, o Tab não tem para onde ir: nada muda, e o app continua de pé.
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes("shift-tab");
        assert!(na_tela(&mut cx, "motores-servidor-anterior"));
        // Fechada a tela, o Tab volta a andar pelo campo de mensagem.
        clicar(&mut cx, "fechar-motores");
        cx.simulate_input("oi");
        assert_eq!(texto_do_campo(&janela, &mut cx), "oi");
    }

    #[gpui::test]
    fn sem_resposta_do_servidor_a_tela_de_motores_diz_o_motivo(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (janela, mut cx) = abrir(&cofre_com(&sessao_sem_servidor()), cx);
        clicar(&mut cx, "motores");
        let sem_rede = Lista::Falhou("Sem resposta do servidor. Confira a rede e tente de novo.".into());
        esperar(&mut cx, &janela, "a falha da busca na tela", |janela| {
            tela_de_motores(janela).is_some_and(|tela| tela.estado.lista() == &sem_rede)
        });
        assert!(na_tela(&mut cx, "motores-sem-lista") && na_tela(&mut cx, "motores-buscar-de-novo"));
        // Servidor fora do ar não desfaz o pareamento.
        janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some()));
    }

    #[gpui::test]
    fn as_recusas_do_servidor_aparecem_no_motor_e_a_chave_fica_no_campo(cx: &mut TestAppContext) {
        let buscas = Arc::new(AtomicUsize::new(0));
        let contadas = buscas.clone();
        let falso = servidor_com_motores(move |metodo, caminho| match (metodo, caminho) {
            // A primeira busca cai no caminho; a seguinte traz a lista.
            ("GET", "/v1/motores/acessos") if contadas.fetch_add(1, Ordering::SeqCst) == 0 => RespostaFalsa::html(502),
            ("GET", "/v1/motores/acessos") => RespostaFalsa::json(200, ACESSOS_DE_MENTIRA),
            ("PUT", "/v1/motores/codex/acesso") => RespostaFalsa::json(409, r#"{"erro":"motor_em_uso"}"#),
            ("PUT", "/v1/motores/claude-code/chave") => RespostaFalsa::json(500, r#"{"erro":"chave_nao_guardada"}"#),
            ("PUT", "/v1/motores/antigravity/chave") => RespostaFalsa::json(400, r#"{"erro":"dados_invalidos"}"#),
            _ => RespostaFalsa::json(404, r#"{"erro":"nao_encontrado"}"#),
        });
        let (janela, mut cx) = abrir_no_falso(&falso, cx);

        clicar(&mut cx, "motores");
        esperar(&mut cx, &janela, "a busca que caiu", |janela| {
            tela_de_motores(janela).is_some_and(|tela| matches!(tela.estado.lista(), Lista::Falhou(_)))
        });
        janela.read_with(&cx, |janela, _| {
            let lista = tela_de_motores(janela).map(|tela| tela.estado.lista().clone());
            assert_eq!(lista, Some(Lista::Falhou("Algo no caminho até o servidor respondeu 502. Tente de novo.".into())));
        });
        clicar(&mut cx, "motores-buscar-de-novo");
        esperar(&mut cx, &janela, "a lista dos motores", motores_carregados);
        assert_eq!(buscas.load(Ordering::SeqCst), 2);
        // O que o servidor diz de cada um: o login da assinatura e a chave guardada do Codex.
        assert!(na_tela(&mut cx, "apagar-chave-codex") && !na_tela(&mut cx, "apagar-chave-claude-code"));
        janela.read_with(&cx, |janela, _| {
            let assinaturas: Vec<_> = tela_de_motores(janela)
                .expect("tela")
                .estado
                .acessos()
                .iter()
                .map(|acesso| rotulo_da_assinatura(acesso.assinatura))
                .collect();
            assert_eq!(assinaturas, ["sem login no servidor", "conectada", "o servidor não sabe conferir"]);
        });

        // O Codex com um bot respondendo não troca de acesso.
        clicar(&mut cx, "acesso-codex-chave");
        esperar(&mut cx, &janela, "o aviso do motor em uso", |janela| {
            aviso_do_motor(janela, "codex").as_deref()
                == Some("Um bot do Codex está respondendo. Espere a resposta terminar e tente de novo.")
        });
        janela.read_with(&cx, |janela, _| {
            assert_eq!(acesso_na_tela(janela, "codex").map(|acesso| acesso.modo), Some(ModoDeAcesso::Assinatura))
        });

        // A chave que o servidor não conseguiu guardar fica no campo, para tentar de novo.
        cx.simulate_input(CHAVE_DE_TESTE);
        clicar(&mut cx, "guardar-chave-claude-code");
        esperar(&mut cx, &janela, "o aviso da chave não guardada", |janela| {
            aviso_do_motor(janela, "claude-code").as_deref()
                == Some("O servidor não conseguiu guardar a chave. Tente de novo; se continuar, confira o servidor.")
        });
        assert_eq!(texto_da_chave(&janela, "claude-code", &mut cx), CHAVE_DE_TESTE);

        // O formato que só o servidor recusou: o campo do Antigravity, pelo clique, e Enter.
        clicar(&mut cx, "chave-antigravity");
        cx.simulate_input("AIzaSy-chave-de-teste");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "o aviso dos dados inválidos", |janela| {
            aviso_do_motor(janela, "antigravity").as_deref()
                == Some("O servidor não aceitou a chave: ela tem de ter de 8 a 512 caracteres, sem espaços nem acentos.")
        });
        assert_eq!(texto_da_chave(&janela, "antigravity", &mut cx), "AIzaSy-chave-de-teste");
        assert_eq!(texto_da_chave(&janela, "claude-code", &mut cx), CHAVE_DE_TESTE, "cada motor tem o próprio campo");

        // A chave foi só no corpo dos pedidos: nem no endereço, nem num cabeçalho.
        let pedidos = falso.pedidos();
        assert!(pedidos.iter().any(|pedido| pedido.linha.starts_with("PUT /v1/motores/claude-code/chave ")));
        for pedido in &pedidos {
            assert!(!pedido.linha.contains("chave-de-teste"), "{}", pedido.linha);
            assert!(pedido.cabecalhos.iter().all(|(_, valor)| !valor.contains("chave-de-teste")));
        }
    }

    // --- Parar um turno -----------------------------------------------------------

    #[gpui::test]
    fn parar_interrompe_a_resposta_em_andamento(cx: &mut TestAppContext) {
        let (_servidor, _guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "parar"));

        // O motor de teste devolve o texto palavra por palavra: com muitas palavras, dá tempo de parar.
        cx.simulate_input(&"palavra ".repeat(600));
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "resposta chegando", |janela| {
            ultima_mensagem(janela).is_some_and(|ultima| ultima.estado == MensagemEstado::EmAndamento && !ultima.texto.is_empty())
        });
        assert!(na_tela(&mut cx, "parar") && !na_tela(&mut cx, "enviar"), "com o bot respondendo, o botão é o de parar");

        clicar(&mut cx, "parar");
        esperar(&mut cx, &janela, "resposta interrompida", |janela| {
            ultima_mensagem(janela).is_some_and(|ultima| ultima.estado == MensagemEstado::Parada)
        });
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            let ultima = sessao.conversa.mensagens.last().expect("resposta");
            assert!(ultima.texto.split_whitespace().count() < 600, "a resposta parou antes do fim");
            assert!(!sessao.parando && !sessao.bots[0].turno_ativo);
            assert_eq!(sessao.aviso, None);
        });
        assert!(na_tela(&mut cx, "enviar"), "parada a resposta, volta o botão de enviar");
    }

    // --- Rascunho: o texto do campo de mensagem ------------------------------------

    pub(super) fn texto_do_campo(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> String {
        cx.run_until_parked();
        janela.read_with(cx, |janela, cx| aberta(janela).map(|sessao| sessao.compositor.read(cx).texto().to_owned()).unwrap_or_default())
    }

    pub(super) fn aviso_da_sessao(janela: &Janela) -> Option<String> {
        aberta(janela).and_then(|sessao| sessao.aviso.as_ref()).map(ToString::to_string)
    }

    fn selecionado(janela: &Janela) -> Option<&str> {
        aberta(janela).and_then(|sessao| sessao.selecionado.as_deref())
    }

    /// O que a pessoa escreveu em cada conversa, pelo que o servidor guardou.
    fn enviadas_ao_servidor(credencial: &Credencial, bot: &Bot) -> Vec<String> {
        let pagina = Api::new().listar_mensagens(credencial, &bot.id).expect("mensagens no servidor");
        pagina.mensagens.into_iter().filter(|mensagem| mensagem.papel == MensagemPapel::Usuario).map(|mensagem| mensagem.texto).collect()
    }

    #[gpui::test]
    fn envio_recusado_pelo_servidor_deixa_o_texto_no_campo_e_so_o_aceite_o_tira(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        // Uma resposta longa: enquanto ela chega, o servidor recusa outro envio para o mesmo bot.
        cx.simulate_input(&"palavra ".repeat(600));
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "resposta chegando", |janela| {
            ultima_mensagem(janela).is_some_and(|ultima| ultima.estado == MensagemEstado::EmAndamento && !ultima.texto.is_empty())
        });
        assert_eq!(texto_do_campo(&janela, &mut cx), "", "aceito o envio, o texto sai do campo");

        // Enter com o bot ainda respondendo: o servidor responde 409, e o texto não pode sumir.
        cx.simulate_input("não me perca");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "aviso da recusa", |janela| aviso_da_sessao(janela).is_some());
        janela.read_with(&cx, |janela, _| assert_eq!(aviso_da_sessao(janela).as_deref(), Some("O bot ainda está respondendo.")));
        assert_eq!(texto_do_campo(&janela, &mut cx), "não me perca", "recusado o envio, o texto fica no campo");
        assert_eq!(enviadas_ao_servidor(&guardada.credencial(), &bot).len(), 1, "a mensagem recusada não entrou na conversa");

        // Parada a resposta, o mesmo texto vai com outro Enter, sem ser digitado de novo.
        clicar(&mut cx, "parar");
        esperar(&mut cx, &janela, "resposta interrompida", |janela| {
            ultima_mensagem(janela).is_some_and(|ultima| ultima.estado == MensagemEstado::Parada)
        });
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "resposta à mensagem que tinha sido recusada", |janela| {
            resposta_completa(janela) && ultima_mensagem(janela).is_some_and(|ultima| ultima.texto == "Você disse: não me perca")
        });
        assert_eq!(texto_do_campo(&janela, &mut cx), "");
        janela.read_with(&cx, |janela, _| assert_eq!(aviso_da_sessao(janela), None));
    }

    #[gpui::test]
    fn falha_de_rede_no_envio_pelo_botao_deixa_o_texto_no_campo(cx: &mut TestAppContext) {
        let (servidor, _guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.simulate_input("ainda estou aqui");
        // O servidor sai do ar antes do clique.
        drop(servidor);
        clicar(&mut cx, "enviar");
        esperar(&mut cx, &janela, "aviso da falha de rede", |janela| aviso_da_sessao(janela).is_some());
        janela.read_with(&cx, |janela, _| {
            assert_eq!(aviso_da_sessao(janela).as_deref(), Some("Sem resposta do servidor. Confira o endereço e a rede."));
            assert!(aberta(janela).is_some_and(|sessao| sessao.conversa.mensagens.is_empty()), "nada entrou na conversa");
        });
        assert_eq!(texto_do_campo(&janela, &mut cx), "ainda estou aqui", "sem resposta do servidor, o texto fica no campo");
        // O teclado continua no campo, e o envio que falhou não o prende: a pessoa segue escrevendo.
        cx.simulate_input("!");
        assert_eq!(texto_do_campo(&janela, &mut cx), "ainda estou aqui!");
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert!(!sessao.rascunhos.enviando(sessao.selecionado.as_deref().expect("bot selecionado")), "o envio que falhou já voltou");
        });
    }

    #[gpui::test]
    fn o_aceite_que_demora_tira_do_campo_so_o_que_foi_enviado(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.simulate_input("primeira");
        // O envio sai e o aceite demora: o teste faz o papel da rede lenta, segurando a resposta.
        let (credencial, envio) = janela.update(&mut cx, |janela, cx| janela.comecar_envio(cx)).expect("envio começado");
        assert_eq!((envio.bot_id(), envio.texto()), (bot.id.as_str(), "primeira"));
        assert_eq!(texto_do_campo(&janela, &mut cx), "primeira", "o texto fica no campo até o servidor aceitar");

        // Com o envio a caminho, outro Enter não manda o mesmo texto de novo, e a pessoa segue escrevendo.
        cx.simulate_keystrokes("enter");
        cx.simulate_input(" e a seguinte");
        let aceite =
            Api::new().enviar_turno(&guardada.credencial(), &bot.id, &PedidoTurno { texto: envio.texto().to_owned() }).expect("turno");
        janela.update(&mut cx, |janela, cx| janela.ao_enviar(&credencial, &envio, Ok(aceite), cx));
        assert_eq!(texto_do_campo(&janela, &mut cx), " e a seguinte", "o que foi digitado depois do envio não se perde");

        esperar(&mut cx, &janela, "resposta completa", resposta_completa);
        assert_eq!(enviadas_ao_servidor(&guardada.credencial(), &bot), vec!["primeira"], "o segundo Enter não mandou nada");
        // O que ficou no campo vai no envio seguinte, pelo Enter.
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "segunda resposta completa", |janela| {
            resposta_completa(janela) && aberta(janela).is_some_and(|sessao| sessao.conversa.mensagens.len() == 4)
        });
        assert_eq!(enviadas_ao_servidor(&guardada.credencial(), &bot), vec!["primeira", "e a seguinte"]);
        assert_eq!(texto_do_campo(&janela, &mut cx), "");
    }

    #[gpui::test]
    fn cada_bot_tem_o_proprio_rascunho_na_troca_pela_lista_e_pelo_aviso_do_sistema(cx: &mut TestAppContext) {
        let (_servidor, guardada, primeiro, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let segundo = criar_bot_pela_api(&guardada, "Vigia");
        esperar(&mut cx, &janela, "segundo bot na lista", |janela| aberta(janela).is_some_and(|sessao| sessao.bots.len() == 2));
        janela.read_with(&cx, |janela, _| {
            let nomes: Vec<_> = aberta(janela).expect("sessão").bots.iter().map(|bot| bot.nome.as_str()).collect();
            assert_eq!(nomes, vec!["Scout", "Vigia"]);
            assert_eq!(selecionado(janela), Some(primeiro.id.as_str()));
        });

        // Pela lista: o texto escrito para o Scout não vai junto para a conversa do Vigia.
        cx.simulate_input("para o Scout");
        clicar(&mut cx, "bot-1");
        esperar(&mut cx, &janela, "conversa do Vigia aberta", |janela| selecionado(janela) == Some(segundo.id.as_str()));
        assert_eq!(texto_do_campo(&janela, &mut cx), "", "o campo do Vigia é dele");
        cx.simulate_input("para o Vigia");
        clicar(&mut cx, "bot-0");
        esperar(&mut cx, &janela, "conversa do Scout aberta", |janela| selecionado(janela) == Some(primeiro.id.as_str()));
        assert_eq!(texto_do_campo(&janela, &mut cx), "para o Scout", "de volta ao Scout, o rascunho dele continua lá");

        // Pelo aviso do sistema: o Vigia pede uma aprovação com a janela em segundo plano.
        cx.deactivate_window();
        Api::new().enviar_turno(&guardada.credencial(), &segundo.id, &PedidoTurno { texto: "!comando ls".into() }).expect("turno");
        esperar(&mut cx, &janela, "pedido do Vigia conhecido", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tem_pendente(&segundo.id))
        });
        let aviso = cx.shown_system_notifications().pop().expect("aviso do sistema");
        cx.simulate_system_notification_response(SystemNotificationResponse { tag: aviso.tag.clone(), action_id: None });
        esperar(&mut cx, &janela, "conversa do Vigia aberta pelo aviso", |janela| selecionado(janela) == Some(segundo.id.as_str()));
        assert_eq!(texto_do_campo(&janela, &mut cx), "para o Vigia", "o aviso abre a conversa do Vigia com o rascunho do Vigia");

        // De volta ao Scout, Enter manda ao Scout o texto do Scout; o do Vigia continua guardado.
        clicar(&mut cx, "bot-0");
        esperar(&mut cx, &janela, "conversa do Scout aberta", |janela| selecionado(janela) == Some(primeiro.id.as_str()));
        assert_eq!(texto_do_campo(&janela, &mut cx), "para o Scout");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "resposta do Scout", resposta_completa);
        assert_eq!(texto_do_campo(&janela, &mut cx), "");
        assert_eq!(enviadas_ao_servidor(&guardada.credencial(), &primeiro), vec!["para o Scout"]);
        assert_eq!(enviadas_ao_servidor(&guardada.credencial(), &segundo), vec!["!comando ls"], "nada do que foi digitado chegou ao Vigia");
        clicar(&mut cx, "bot-1");
        esperar(&mut cx, &janela, "conversa do Vigia aberta", |janela| selecionado(janela) == Some(segundo.id.as_str()));
        assert_eq!(texto_do_campo(&janela, &mut cx), "para o Vigia");
    }

    #[gpui::test]
    fn a_barra_recolhe_e_abre_pelo_botao_e_pelo_atalho_e_continua_servindo(cx: &mut TestAppContext) {
        let (_servidor, guardada, primeiro, janela, mut cx) = abrir_com_bot(cx, "Scout");
        // Sem animação, a barra muda direto para a largura final e o teste não espera o relógio.
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let segundo = criar_bot_pela_api(&guardada, "Vigia");
        esperar(&mut cx, &janela, "segundo bot na lista", |janela| aberta(janela).is_some_and(|sessao| sessao.bots.len() == 2));
        let largura = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            f32::from(cx.debug_bounds("barra-de-bots").expect("barra dos bots na tela").size.width)
        };
        assert_eq!(largura(&mut cx), LARGURA_DA_BARRA);

        // Pelo botão do rodapé: a barra recolhe e as linhas continuam abrindo a conversa.
        clicar(&mut cx, "recolher-barra");
        assert_eq!(largura(&mut cx), LARGURA_DA_BARRA_RECOLHIDA);
        clicar(&mut cx, "bot-1");
        esperar(&mut cx, &janela, "conversa do Vigia aberta", |janela| selecionado(janela) == Some(segundo.id.as_str()));
        clicar(&mut cx, "bot-0");
        esperar(&mut cx, &janela, "conversa do Scout aberta", |janela| selecionado(janela) == Some(primeiro.id.as_str()));
        // O "Novo bot" da barra recolhida abre o formulário, e ela continua recolhida.
        clicar(&mut cx, "novo-bot");
        esperar(&mut cx, &janela, "formulário aberto", |janela| aberta(janela).is_some_and(|sessao| sessao.formulario.is_some()));
        assert_eq!(largura(&mut cx), LARGURA_DA_BARRA_RECOLHIDA);
        clicar(&mut cx, "cancelar-bot");
        esperar(&mut cx, &janela, "formulário fechado", |janela| aberta(janela).is_some_and(|sessao| sessao.formulario.is_none()));

        // Pelo atalho, com o teclado no campo de mensagem: a barra abre, e nada entra no campo.
        cx.simulate_input("rascunho");
        cx.simulate_keystrokes("secondary-b");
        assert_eq!(largura(&mut cx), LARGURA_DA_BARRA);
        assert_eq!(texto_do_campo(&janela, &mut cx), "rascunho");
        cx.simulate_keystrokes("secondary-b");
        assert_eq!(largura(&mut cx), LARGURA_DA_BARRA_RECOLHIDA);
        clicar(&mut cx, "recolher-barra");
        assert_eq!(largura(&mut cx), LARGURA_DA_BARRA);
        // Aberta de novo, a linha do bot e o "Desparear" continuam no lugar de sempre.
        assert!(na_tela(&mut cx, "desparear"));
        clicar(&mut cx, "bot-1");
        esperar(&mut cx, &janela, "conversa do Vigia aberta", |janela| selecionado(janela) == Some(segundo.id.as_str()));
    }

    #[gpui::test]
    fn envio_sem_resposta_no_prazo_deixa_o_texto_avisa_e_busca_a_conversa(cx: &mut TestAppContext) {
        let (_servidor, _guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.simulate_input("chegou?");
        let (credencial, envio) = janela.update(&mut cx, |janela, cx| janela.comecar_envio(cx)).expect("envio começado");
        // O pedido chega ao servidor, mas a resposta não volta a tempo: o teste faz o papel da rede.
        Api::new().enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: envio.texto().to_owned() }).expect("turno");
        janela.update(&mut cx, |janela, cx| janela.ao_enviar(&credencial, &envio, Err(ErroApi::Prazo), cx));

        esperar(&mut cx, &janela, "a conversa mostra o que chegou ao servidor", |janela| {
            resposta_completa(janela) && aberta(janela).is_some_and(|sessao| sessao.conversa.mensagens.len() == 2)
        });
        janela.read_with(&cx, |janela, _| {
            assert_eq!(aviso_da_sessao(janela).as_deref(), Some(AVISO_SEM_CONFIRMACAO));
            let sessao = aberta(janela).expect("sessão");
            assert!(!sessao.rascunhos.enviando(&bot.id), "o envio sem confirmação já voltou");
        });
        // Uma mensagem igual na conversa não confirma o envio: pode ter vindo de outro aparelho. O
        // texto fica, e quem decide se manda de novo é a pessoa.
        assert_eq!(texto_do_campo(&janela, &mut cx), "chegou?");
    }

    // --- Rascunhos guardados entre uma abertura e outra -----------------------------

    /// Uma cifra de mentira: a de verdade é do sistema e tem teste próprio. Aqui importa o caminho
    /// do texto entre a janela e o disco.
    struct CifraDeTeste;

    impl awikabot_cliente::guarda_de_rascunhos::Cifra for CifraDeTeste {
        fn cifrar(&self, claro: &[u8]) -> Option<Vec<u8>> {
            Some(claro.to_vec())
        }

        fn decifrar(&self, cifrado: &[u8]) -> Option<Vec<u8>> {
            Some(cifrado.to_vec())
        }
    }

    /// A pasta de dados de um teste, apagada no fim.
    struct PastaDeDados(std::path::PathBuf);

    impl PastaDeDados {
        fn nova(nome: &str) -> Self {
            let pasta = std::env::temp_dir().join(format!("awikabot-teste-janela-{}-{nome}", std::process::id()));
            let _ = std::fs::remove_dir_all(&pasta);
            Self(pasta)
        }

        fn guarda(&self) -> GuardaDeRascunhos {
            GuardaDeRascunhos::new(self.arquivo(), Arc::new(CifraDeTeste))
        }

        fn arquivo(&self) -> std::path::PathBuf {
            self.0.join("rascunhos.bin")
        }
    }

    impl Drop for PastaDeDados {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dona_de(guardada: &Sessao) -> Dona {
        Dona { servidor: guardada.servidor.clone(), dispositivo: guardada.dispositivo.id.clone() }
    }

    fn no_disco(pasta: &PastaDeDados, guardada: &Sessao) -> Vec<(String, String)> {
        pasta.guarda().carregar(&dona_de(guardada)).into_iter().collect()
    }

    /// Deixa passar a espera da gravação, como a pessoa que parou de digitar.
    fn parar_de_digitar(cx: &mut VisualTestContext) {
        cx.executor().advance_clock(ESPERA_PARA_GRAVAR + Duration::from_millis(50));
        cx.run_until_parked();
    }

    fn abrir_com_bot_e_guarda(
        cx: &mut TestAppContext,
        pasta: &PastaDeDados,
    ) -> (ServidorDeTeste, Sessao, Bot, Arc<CofreEmMemoria>, Entity<Janela>, VisualTestContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        let bot = criar_bot_pela_api(&guardada, "Scout");
        let cofre = cofre_com(&guardada);
        let (janela, mut cx) = abrir_com_guarda(&cofre, Some(pasta.guarda()), cx);
        esperar(&mut cx, &janela, "sessão conectada, com o bot selecionado", pronta_com_bot);
        (servidor, guardada, bot, cofre, janela, cx)
    }

    #[gpui::test]
    fn o_rascunho_volta_na_abertura_seguinte_e_o_que_foi_enviado_sai_do_disco(cx: &mut TestAppContext) {
        let pasta = PastaDeDados::nova("rascunho-volta");
        let (_servidor, guardada, bot, cofre, janela, mut cx) = abrir_com_bot_e_guarda(cx, &pasta);

        cx.simulate_input("meio escrito");
        cx.run_until_parked();
        assert_eq!(no_disco(&pasta, &guardada), Vec::new(), "enquanto a pessoa digita, nada vai ao disco");
        parar_de_digitar(&mut cx);
        assert_eq!(no_disco(&pasta, &guardada), vec![(bot.id.clone(), "meio escrito".to_owned())]);

        // O app fecha e abre de novo: o campo do bot volta com o que estava escrito.
        cx.update(|window, _| window.remove_window());
        drop(janela);
        let (outra, mut cx) = abrir_com_guarda(&cofre, Some(pasta.guarda()), &mut cx);
        esperar(&mut cx, &outra, "sessão conectada de novo", pronta_com_bot);
        assert_eq!(texto_do_campo(&outra, &mut cx), "meio escrito");

        // Enviado, o texto sai do campo e também do disco.
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &outra, "resposta completa", resposta_completa);
        assert_eq!(texto_do_campo(&outra, &mut cx), "");
        parar_de_digitar(&mut cx);
        assert!(!pasta.arquivo().exists(), "sem rascunho nenhum, não há arquivo");
    }

    #[gpui::test]
    fn ao_sair_do_app_o_ultimo_texto_vai_para_o_disco_sem_esperar(cx: &mut TestAppContext) {
        let pasta = PastaDeDados::nova("rascunho-sair");
        let (_servidor, guardada, bot, _cofre, _janela, mut cx) = abrir_com_bot_e_guarda(cx, &pasta);
        cx.simulate_input("última frase");
        cx.run_until_parked();
        assert_eq!(no_disco(&pasta, &guardada), Vec::new());
        // O "Sair" do ícone, a atualização e o Windows desligando encerram o app por aqui.
        cx.quit();
        assert_eq!(no_disco(&pasta, &guardada), vec![(bot.id, "última frase".to_owned())]);
    }

    #[gpui::test]
    fn desparear_apaga_os_rascunhos_do_disco(cx: &mut TestAppContext) {
        let pasta = PastaDeDados::nova("rascunho-desparear");
        let (_servidor, guardada, _bot, _cofre, _janela, mut cx) = abrir_com_bot_e_guarda(cx, &pasta);
        cx.simulate_input("não deixe isto para trás");
        parar_de_digitar(&mut cx);
        assert_eq!(no_disco(&pasta, &guardada).len(), 1);

        cx.simulate_input(" e mais isto");
        clicar(&mut cx, "desparear");
        assert!(!pasta.arquivo().exists(), "o despareamento apaga o arquivo");
        // A gravação que esperava a pessoa parar de digitar saiu de cena com a sessão.
        parar_de_digitar(&mut cx);
        assert!(!pasta.arquivo().exists(), "e nada o traz de volta");
    }

    // --- Rolagem da conversa ---------------------------------------------------------

    fn rolagem_no_fim(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> bool {
        cx.run_until_parked();
        janela.read_with(cx, |janela, _| aberta(janela).is_some_and(|sessao| no_fim(&sessao.leitura.rolagem)))
    }

    fn deslocamento(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> gpui::Pixels {
        cx.run_until_parked();
        janela.read_with(cx, |janela, _| aberta(janela).expect("sessão").leitura.rolagem.offset().y)
    }

    #[test]
    fn no_fim_e_o_deslocamento_maximo_com_a_folga_de_uma_linha() {
        assert!(esta_no_fim(px(0.), px(0.)), "tudo cabe na tela");
        assert!(esta_no_fim(px(-500.), px(500.)));
        assert!(esta_no_fim(px(-490.), px(500.)), "a folga é o resto de uma linha");
        assert!(!esta_no_fim(px(-400.), px(500.)));
        assert!(!esta_no_fim(px(0.), px(500.)), "no começo de uma conversa que não cabe");
    }

    #[gpui::test]
    fn quem_le_mais_acima_nao_e_puxado_para_o_fim_e_o_botao_desce(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let (api, credencial) = (Api::new(), guardada.credencial());
        // Uma conversa mais alta que a janela, que chega com a pessoa no fim: ela acompanha.
        for numero in 1..=15 {
            api.enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: format!("mensagem {numero}") }).expect("turno");
            esperar(&mut cx, &janela, "resposta completa", |janela| {
                resposta_completa(janela) && aberta(janela).is_some_and(|sessao| sessao.conversa.mensagens.len() == 2 * numero)
            });
            assert!(rolagem_no_fim(&janela, &mut cx), "quem estava no fim continua nele");
        }
        assert!(!na_tela(&mut cx, "descer"), "no fim, não há para onde descer");

        // A pessoa sobe para ler o começo, e outro aparelho manda mais uma mensagem.
        rolar_ao_comeco(&mut cx);
        let lendo = deslocamento(&janela, &mut cx);
        assert!(!rolagem_no_fim(&janela, &mut cx), "a conversa tem de passar da altura da janela");
        assert!(na_tela(&mut cx, "descer"), "de fora do fim, o botão leva de volta");
        janela.read_with(&cx, |janela, _| assert!(!aberta(janela).expect("sessão").leitura.novidade_abaixo));
        api.enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: "mais uma".into() }).expect("turno");
        esperar(&mut cx, &janela, "mais uma resposta completa", |janela| {
            resposta_completa(janela) && aberta(janela).is_some_and(|sessao| sessao.conversa.mensagens.len() == 32)
        });
        assert_eq!(deslocamento(&janela, &mut cx), lendo, "a leitura fica onde estava");
        janela.read_with(&cx, |janela, _| assert!(aberta(janela).expect("sessão").leitura.novidade_abaixo, "o botão avisa da novidade"));

        // O botão desce até o fim, e dali em diante o que chega continua à vista.
        clicar(&mut cx, "descer");
        assert!(rolagem_no_fim(&janela, &mut cx));
        assert!(!na_tela(&mut cx, "descer"));
        janela.read_with(&cx, |janela, _| assert!(!aberta(janela).expect("sessão").leitura.novidade_abaixo));
        api.enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: "palavra ".repeat(200) }).expect("turno");
        esperar(&mut cx, &janela, "a resposta seguinte completa", |janela| {
            resposta_completa(janela) && aberta(janela).is_some_and(|sessao| sessao.conversa.mensagens.len() == 34)
        });
        assert!(rolagem_no_fim(&janela, &mut cx), "no fim, a conversa acompanha o que chega");
    }

    // --- Resposta HTTP que chega depois do evento ----------------------------------

    #[gpui::test]
    fn pagina_pedida_antes_do_fim_do_turno_e_entregue_depois_nao_desfaz_a_resposta(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let credencial = guardada.credencial();
        cx.simulate_input(&"palavra ".repeat(200));
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "resposta chegando", |janela| {
            ultima_mensagem(janela).is_some_and(|ultima| ultima.estado == MensagemEstado::EmAndamento && !ultima.texto.is_empty())
        });
        // A página como o servidor a monta agora, com a resposta pela metade. É ela que vai chegar
        // atrasada: o teste faz o papel da rede lenta e só a entrega depois do fim do turno.
        let antiga = Api::new().listar_mensagens(&credencial, &bot.id).expect("página no meio do turno");
        assert_eq!(antiga.mensagens.last().map(|ultima| ultima.estado), Some(MensagemEstado::EmAndamento));

        esperar(&mut cx, &janela, "fim do turno pelo fluxo", |janela| {
            resposta_completa(janela) && aberta(janela).is_some_and(|sessao| !sessao.bots[0].turno_ativo)
        });
        let completa = janela.read_with(&cx, |janela, _| ultima_mensagem(janela).cloned().expect("resposta"));
        assert_eq!(completa.texto, format!("Você disse: {}", "palavra ".repeat(200).trim_end()));

        janela.update(&mut cx, |janela, cx| janela.ao_receber_pagina(&credencial, &bot.id, Ok(antiga), cx));
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(sessao.conversa.mensagens.len(), 2);
            assert_eq!(sessao.conversa.mensagens.last(), Some(&completa), "a página antiga não desfaz o fim do turno");
            assert!(!sessao.bots[0].turno_ativo);
        });
        assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "parar"), "terminado o turno, a ação é enviar");
    }

    #[gpui::test]
    fn aceite_do_envio_entregue_depois_do_fim_do_turno_nao_marca_o_bot_como_respondendo(cx: &mut TestAppContext) {
        let (_servidor, _guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.simulate_input("oi");
        let (credencial, envio) = janela.update(&mut cx, |janela, cx| janela.comecar_envio(cx)).expect("envio começado");
        // O envio chega ao servidor, o turno roda inteiro e o fim dele vem pelo fluxo. O aceite fica
        // para trás: o teste faz o papel da rede lenta e só o entrega depois.
        let aceite = Api::new().enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: envio.texto().to_owned() }).expect("turno");
        assert_eq!(aceite.bot.estado, MensagemEstado::EmAndamento);
        esperar(&mut cx, &janela, "fim do turno pelo fluxo", |janela| {
            resposta_completa(janela) && aberta(janela).is_some_and(|sessao| !sessao.bots[0].turno_ativo)
        });

        janela.update(&mut cx, |janela, cx| janela.ao_enviar(&credencial, &envio, Ok(aceite), cx));
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert!(!sessao.bots[0].turno_ativo, "o aceite atrasado não reabre o turno que já terminou");
            let textos: Vec<_> = sessao.conversa.mensagens.iter().map(|mensagem| (mensagem.estado, mensagem.texto.as_str())).collect();
            assert_eq!(textos, vec![(MensagemEstado::Completa, "oi"), (MensagemEstado::Completa, "Você disse: oi")]);
        });
        assert_eq!(texto_do_campo(&janela, &mut cx), "", "aceito o envio, o texto sai do campo");
        assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "parar"), "terminado o turno, a ação é enviar");
    }

    // --- Páginas anteriores da conversa --------------------------------------------

    fn seqs_da_conversa(janela: &Janela) -> Vec<u64> {
        aberta(janela).map(|sessao| sessao.conversa.mensagens.iter().map(|mensagem| mensagem.seq).collect()).unwrap_or_default()
    }

    /// Rola a conversa até o começo com a roda do mouse, como a pessoa faz para ler o que veio antes.
    fn rolar_ao_comeco(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        let lista = cx.debug_bounds("mensagens").expect("lista de mensagens na tela");
        cx.simulate_event(ScrollWheelEvent {
            position: lista.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(1_000_000.))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
        });
    }

    #[gpui::test]
    fn carrega_as_mensagens_anteriores_pelo_botao_sem_repetir_nada_e_sem_perder_o_ponto_de_leitura(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        let bot = criar_bot_pela_api(&guardada, "Scout");
        let (api, credencial) = (Api::new(), guardada.credencial());
        let turno_terminado = || api.listar_bots(&credencial).is_ok_and(|lista| !lista.bots[0].turno_ativo);

        // O primeiro turno pede uma aprovação, que é negada: ela fica ligada à resposta mais antiga da conversa.
        api.enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: "!comando whoami".into() }).expect("turno");
        esperar_fora_do_app("pedido pendente no servidor", || {
            api.listar_aprovacoes(&credencial).is_ok_and(|lista| lista.aprovacoes.len() == 1)
        });
        let pedido = api.listar_aprovacoes(&credencial).expect("pendentes").aprovacoes.remove(0);
        let negada =
            api.decidir_aprovacao(&credencial, &pedido.id, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Negar }).expect("negar");
        esperar_fora_do_app("primeiro turno terminado", turno_terminado);
        // Mais 25 turnos: 52 mensagens, duas a mais do que cabe numa página.
        for numero in 2..=26 {
            api.enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: format!("mensagem {numero}") }).expect("turno");
            esperar_fora_do_app("turno terminado", turno_terminado);
        }

        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "página mais recente", |janela| {
            pronta_com_bot(janela) && seqs_da_conversa(janela).len() == limites::MENSAGENS_POR_PAGINA
        });
        janela.read_with(&cx, |janela, _| {
            assert_eq!(seqs_da_conversa(janela), (3..=52).collect::<Vec<_>>());
            assert_eq!(pedidos(janela), Vec::new(), "o pedido da resposta mais antiga ainda não veio");
        });

        // Ao conectar, o fluxo pede uma carga de tudo, que leva a conversa de volta ao fim: o teste
        // dá tempo de ela passar antes de rolar.
        std::thread::sleep(Duration::from_millis(300));
        cx.run_until_parked();

        // A conversa abre no fim. No começo dela está o botão que busca o que veio antes.
        rolar_ao_comeco(&mut cx);
        clicar(&mut cx, "carregar-anteriores");
        esperar(&mut cx, &janela, "página anterior na conversa", |janela| seqs_da_conversa(janela).len() == 52);
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(seqs_da_conversa(janela), (1..=52).collect::<Vec<_>>(), "todas as mensagens, uma vez cada, em ordem");
            assert!(!sessao.conversa.tem_mais && !sessao.carregando_anteriores);
            assert_eq!(pedidos(janela), vec![negada.clone()], "o pedido resolvido da resposta mais antiga veio com a página dela");
            assert_eq!(sessao.aviso, None);
        });
        assert!(!na_tela(&mut cx, "carregar-anteriores"), "sem mais nada antes, o botão some");
        // A leitura continua onde estava: no alto da lista está a mensagem que era a primeira (a
        // terceira da conversa), depois das duas que chegaram e da linha do pedido resolvido.
        janela.read_with(&cx, |janela, _| assert_eq!(aberta(janela).expect("sessão").leitura.rolagem.top_item(), 3));

        // Subindo, a pessoa chega à resposta mais antiga e à linha do pedido ligado a ela.
        rolar_ao_comeco(&mut cx);
        let lista = cx.debug_bounds("mensagens").expect("lista de mensagens");
        let linha = cx.debug_bounds("pedido-resolvido").expect("linha do pedido resolvido");
        assert!(lista.intersects(&linha), "a linha do pedido está à vista: {linha:?} em {lista:?}");

        // Um turno novo entra no fim, e o que foi carregado antes continua na conversa.
        cx.simulate_input("mais uma");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "resposta do turno novo", |janela| resposta_completa(janela) && seqs_da_conversa(janela).len() == 54);
        janela.read_with(&cx, |janela, _| {
            assert_eq!(seqs_da_conversa(janela), (1..=54).collect::<Vec<_>>());
            assert_eq!(pedidos(janela), vec![negada.clone()]);
        });
    }

    // --- Decisão de aprovação pelo teclado ----------------------------------------

    /// O botão de cartão que está com o teclado: o id do pedido e o que o botão decide.
    pub(super) fn botao_com_o_teclado(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> Option<(String, DecisaoAprovacaoDecisao)> {
        cx.run_until_parked();
        cx.update(|window, cx| {
            let sessao = aberta(janela.read(cx))?;
            sessao.foco_dos_cartoes.iter().find_map(|(aprovacao_id, foco)| {
                if foco.aprovar.is_focused(window) {
                    Some((aprovacao_id.clone(), DecisaoAprovacaoDecisao::Aprovar))
                } else if foco.negar.is_focused(window) {
                    Some((aprovacao_id.clone(), DecisaoAprovacaoDecisao::Negar))
                } else {
                    None
                }
            })
        })
    }

    #[gpui::test]
    fn tab_leva_o_teclado_ao_aprovar_do_cartao_e_espaco_aprova(cx: &mut TestAppContext) {
        let (_servidor, guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.simulate_input("!comando ls -la");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "pedido de aprovação pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
        let pedido = janela.read_with(&cx, |janela, _| pedidos(janela)[0].clone());
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None, "o teclado começa no campo de mensagem");

        // Só com o teclado: Tab sai do campo e para no "Aprovar" do cartão.
        cx.simulate_keystrokes("tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), Some((pedido.id.clone(), DecisaoAprovacaoDecisao::Aprovar)));
        // O que se digita com o teclado no botão não vai para o campo de mensagem.
        cx.simulate_input("x");
        assert_eq!(texto_do_campo(&janela, &mut cx), "");

        cx.simulate_keystrokes("space");
        esperar(&mut cx, &janela, "pedido aprovado e resposta completa", |janela| {
            estados_dos_pedidos(janela) == [AprovacaoEstado::Aprovada] && resposta_completa(janela)
        });
        // Quem decide é o servidor, com a decisão que o botão mandou.
        janela.read_with(&cx, |janela, _| {
            assert_eq!(ultima_mensagem(janela).map(|ultima| ultima.texto.as_str()), Some("Comando permitido: ls -la"));
        });
        assert!(Api::new().listar_aprovacoes(&guardada.credencial()).expect("pendentes").aprovacoes.is_empty());

        // Decidido o pedido, o botão some e o teclado volta ao campo de mensagem.
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        cx.simulate_input("obrigado");
        assert_eq!(texto_do_campo(&janela, &mut cx), "obrigado");
    }

    #[gpui::test]
    fn tab_e_shift_tab_andam_entre_o_campo_e_os_botoes_do_cartao_e_enter_no_negar_nega(cx: &mut TestAppContext) {
        let (_servidor, _guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.simulate_input("!gravar notas.txt");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "pedido de aprovação pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
        let pedido = janela.read_with(&cx, |janela, _| pedidos(janela)[0].clone());
        let no_aprovar = Some((pedido.id.clone(), DecisaoAprovacaoDecisao::Aprovar));
        let no_negar = Some((pedido.id.clone(), DecisaoAprovacaoDecisao::Negar));

        cx.simulate_keystrokes("tab tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_negar);
        cx.simulate_keystrokes("shift-tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_aprovar);
        cx.simulate_keystrokes("shift-tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None, "antes do Aprovar está o campo de mensagem");
        // Do campo, Shift+Tab dá a volta e cai no último botão; Tab, de novo no campo.
        cx.simulate_keystrokes("shift-tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_negar);
        cx.simulate_keystrokes("tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        janela.read_with(&cx, |janela, _| assert_eq!(estados_dos_pedidos(janela), [AprovacaoEstado::Pendente], "andar não decide nada"));

        cx.simulate_keystrokes("tab tab enter");
        esperar(&mut cx, &janela, "pedido negado e turno terminado", |janela| {
            estados_dos_pedidos(janela) == [AprovacaoEstado::Negada]
                && ultima_mensagem(janela).is_some_and(|ultima| ultima.estado != MensagemEstado::EmAndamento)
        });
        janela.read_with(&cx, |janela, _| {
            assert!(ultima_mensagem(janela).is_some_and(|ultima| ultima.texto.starts_with("Gravação negada")), "a ação não rodou");
        });
    }

    fn pedido_de_mentira(id: &str, resumo: &str, criada_em: u64, estado: &str) -> String {
        let resolvida_em = if estado == "pendente" { "null".to_owned() } else { (criada_em + 10).to_string() };
        format!(
            r#"{{"id":"{id}","botId":"botbotbotbotbot1","mensagemId":"mensagem00000001","ferramenta":"Bash","resumo":"{resumo}","estado":"{estado}","criadaEm":{criada_em},"resolvidaEm":{resolvida_em}}}"#
        )
    }

    #[gpui::test]
    fn com_dois_cartoes_o_teclado_decide_so_o_pedido_do_botao_em_que_esta(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        const PRIMEIRO: &str = "aprovacao0000001";
        const SEGUNDO: &str = "aprovacao0000002";
        // O servidor de verdade só tem um pedido pendente por conversa de cada vez; este tem dois.
        // Ele não lê o corpo da decisão: responde pelo pedido a que ela foi endereçada.
        let servidor = ServidorFalso::subir(|_, pedido| {
            let linha = pedido.linha.as_str();
            if linha.contains("/v1/eventos") {
                RespostaFalsa::html(502)
            } else if linha.starts_with("POST ") && linha.contains(PRIMEIRO) {
                RespostaFalsa::json(200, &pedido_de_mentira(PRIMEIRO, "ls", 2, "aprovada"))
            } else if linha.starts_with("POST ") && linha.contains(SEGUNDO) {
                RespostaFalsa::json(200, &pedido_de_mentira(SEGUNDO, "rm -rf build", 3, "negada"))
            } else if linha.contains("/v1/aprovacoes") {
                let pendentes =
                    [pedido_de_mentira(PRIMEIRO, "ls", 2, "pendente"), pedido_de_mentira(SEGUNDO, "rm -rf build", 3, "pendente")];
                RespostaFalsa::json(200, &format!(r#"{{"aprovacoes":[{}]}}"#, pendentes.join(",")))
            } else if linha.contains("/mensagens") {
                RespostaFalsa::json(200, r#"{"mensagens":[],"temMais":false}"#)
            } else if linha.contains("/v1/bots") {
                RespostaFalsa::json(
                    200,
                    r#"{"bots":[{"id":"botbotbotbotbot1","nome":"Scout","instrucoes":"","modelo":null,"criadoEm":1,"atualizadoEm":1,"turnoAtivo":true}]}"#,
                )
            } else {
                RespostaFalsa::html(404)
            }
        });
        let guardada = Sessao {
            servidor: servidor.base.clone(),
            token: "t".repeat(43),
            dispositivo: awikabot_cliente::contrato::Dispositivo { id: "abcdefgh12345678".into(), nome: "Computador".into(), criado_em: 1 },
        };
        let decisoes_enviadas =
            || servidor.pedidos().into_iter().map(|pedido| pedido.linha).filter(|linha| linha.starts_with("POST ")).collect::<Vec<_>>();
        let decisao_do = |id: &str| format!("POST /v1/aprovacoes/{id} HTTP/1.1");
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "os dois pedidos pendentes", |janela| {
            estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente, AprovacaoEstado::Pendente]
        });
        janela.read_with(&cx, |janela, _| {
            let ids: Vec<_> = pedidos(janela).into_iter().map(|pedido| pedido.id).collect();
            assert_eq!(ids, vec![PRIMEIRO, SEGUNDO], "na tela, o primeiro cartão é o do pedido mais antigo");
        });

        // Só com o teclado, a volta inteira: campo, os dois botões do primeiro cartão, os dois do
        // segundo, campo de novo.
        let no_botao = |id: &str, decisao| Some((id.to_owned(), decisao));
        for esperado in [
            no_botao(PRIMEIRO, DecisaoAprovacaoDecisao::Aprovar),
            no_botao(PRIMEIRO, DecisaoAprovacaoDecisao::Negar),
            no_botao(SEGUNDO, DecisaoAprovacaoDecisao::Aprovar),
            no_botao(SEGUNDO, DecisaoAprovacaoDecisao::Negar),
            None,
            no_botao(PRIMEIRO, DecisaoAprovacaoDecisao::Aprovar),
        ] {
            cx.simulate_keystrokes("tab");
            assert_eq!(botao_com_o_teclado(&janela, &mut cx), esperado);
        }
        assert_eq!(decisoes_enviadas(), Vec::<String>::new(), "andar entre os botões não decide nada");

        // Enter no "Aprovar" do primeiro cartão decide o primeiro pedido, e só ele.
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "primeiro pedido aprovado", |janela| {
            estados_dos_pedidos(janela) == [AprovacaoEstado::Aprovada, AprovacaoEstado::Pendente]
                && aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty())
        });
        assert_eq!(decisoes_enviadas(), vec![decisao_do(PRIMEIRO)], "uma decisão, e a do pedido do botão");

        // O cartão que ficou passou a ser o primeiro da tela, mas o teclado não foi para o botão
        // dele: voltou ao campo. Enter e Espaço, agora, não decidem o outro pedido.
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        cx.simulate_keystrokes("enter space enter");
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert_eq!(estados_dos_pedidos(janela), [AprovacaoEstado::Aprovada, AprovacaoEstado::Pendente]);
            assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
        });
        assert_eq!(decisoes_enviadas(), vec![decisao_do(PRIMEIRO)], "o pedido do outro cartão continua à espera da pessoa");

        // Para decidir o outro, a pessoa vai até o botão dele: Tab, Tab, e Espaço no "Negar".
        cx.simulate_keystrokes("tab tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_botao(SEGUNDO, DecisaoAprovacaoDecisao::Negar));
        cx.simulate_keystrokes("space");
        esperar(&mut cx, &janela, "segundo pedido negado", |janela| {
            estados_dos_pedidos(janela) == [AprovacaoEstado::Aprovada, AprovacaoEstado::Negada]
        });
        assert_eq!(decisoes_enviadas(), vec![decisao_do(PRIMEIRO), decisao_do(SEGUNDO)]);
    }

    #[gpui::test]
    fn o_clique_no_aviso_do_sistema_abre_a_conversa_e_nao_poe_o_teclado_em_botao_de_decisao(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.deactivate_window();
        let api = Api::new();
        api.enviar_turno(&guardada.credencial(), &bot.id, &PedidoTurno { texto: "!comando uptime".into() }).expect("turno");
        esperar(&mut cx, &janela, "pedido pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
        let aviso = cx.shown_system_notifications().pop().expect("aviso do sistema");
        cx.simulate_system_notification_response(SystemNotificationResponse { tag: aviso.tag.clone(), action_id: None });
        assert!(na_tela(&mut cx, "aprovar"), "o cartão está na conversa");

        // O aviso só traz a pessoa ao cartão. Enter e Espaço logo depois dele não decidem nada.
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        cx.simulate_keystrokes("enter space enter");
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert_eq!(estados_dos_pedidos(janela), [AprovacaoEstado::Pendente]);
            assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
        });
        assert_eq!(
            api.listar_aprovacoes(&guardada.credencial()).expect("pendentes").aprovacoes.len(),
            1,
            "o pedido continua pendente no servidor"
        );
    }
}
