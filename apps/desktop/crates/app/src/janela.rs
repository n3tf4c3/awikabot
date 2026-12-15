//! A janela do app: a tela de pareamento e a de conversa, com os cartões de aprovação, o
//! formulário de bot e a tela "Motores", do acesso de cada motor. O quadro de tarefas, que abre no
//! lugar da conversa, fica no módulo `quadro`, e as telas e controles ficam nos submódulos ao lado.
//!
//! Todo pedido ao servidor roda em segundo plano e volta para cá com a credencial que o fez. O
//! resultado só é usado se essa credencial ainda for a da sessão atual, e só a recusa do token
//! pelo próprio servidor desfaz o pareamento: a mesma regra do app de celular.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use awikabot_cliente::api::{Api, Credencial, ErroApi};
use awikabot_cliente::aprovacoes::{Aprovacoes, Item, intercalar};
use awikabot_cliente::contrato::{
    Aprovacao, AprovacaoEstado, Bot, Catalogo, DecisaoAprovacao, DecisaoAprovacaoDecisao, Evento, ListaAprovacoes, ListaBots,
    ListaMensagens, MensagemEstado, PedidoTurno, RespostaTurno, limites,
};
use awikabot_cliente::conversa::{Conversa, Efeito, TurnosTerminados};
use awikabot_cliente::despareamento::Despareamento;
use awikabot_cliente::fluxo::{Conexao, FimDoFluxo, Sinal, seguir};
use awikabot_cliente::guarda_de_rascunhos::{Dona, GuardaDeRascunhos};
use awikabot_cliente::lista_de_bots::ListaDeBots;
use awikabot_cliente::pendencias::{Destino, aplicar_evento_vendo_a_revisao, espera_a_pessoa_na_revisao};
use awikabot_cliente::quadro::{EfeitoNoQuadro, Quadro};
use awikabot_cliente::rascunho::{Envio, Rascunhos};
use awikabot_cliente::recarga::{Carga, Recarga};
use awikabot_cliente::sessao::{self, Cofre};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AnyWindowHandle, App, Context, Entity, FocusHandle, Focusable, KeyBinding, Pixels, ScrollHandle, SharedString, Subscription,
    SystemNotification, SystemNotificationResponse, Task, Window, WindowHandle, actions, div, point, prelude::*, px,
};

use crate::atualizador::{Configuracao, PainelDeAtualizacao};
use crate::bandeja::{self, DaBandeja};
use crate::campo::{CampoDeTexto, Confirmado};
use crate::tema;

mod delegacao;
mod desenho;
mod expo;
mod formulario_bot;
mod google;
mod motores;
mod pareamento;
mod pendencias;
mod quadro;
#[cfg(test)]
mod testes;

pub(crate) use desenho::{botao, texto_pequeno};
use desenho::{campo_do_formulario, cor_de, dica, rotulo_do_campo};
use formulario_bot::Formulario;
use google::TelaIntegracaoGoogle;
use motores::TelaDeMotores;
use pareamento::Pareamento;
use pendencias::TelaDePendencias;
use quadro::{FormularioDoQuadro, Lugar, TelaDeRotinas, TelaDeTemplates};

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
/// Começo da etiqueta do aviso do sistema de uma tarefa que espera a revisão da pessoa; o resto é o
/// id da tarefa.
const ETIQUETA_DE_REVISAO: &str = "revisao:";

/// Começo da etiqueta do aviso do sistema de uma aprovação externa Google; o resto é o id do pedido.
const ETIQUETA_DE_GOOGLE: &str = "google:";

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

fn etiqueta_do_pedido(aprovacao_id: &str) -> String {
    format!("{ETIQUETA_DE_APROVACAO}{aprovacao_id}")
}

fn etiqueta_da_revisao(tarefa_id: &str) -> String {
    format!("{ETIQUETA_DE_REVISAO}{tarefa_id}")
}

fn etiqueta_do_google(aprovacao_id: &str) -> String {
    format!("{ETIQUETA_DE_GOOGLE}{aprovacao_id}")
}

/// O nome do bot no título de um aviso do sistema.
fn nome_no_aviso<'a>(sessao: &'a SessaoAberta, bot_id: &str) -> &'a str {
    sessao.bots.iter().find(|bot| bot.id == bot_id).map_or("Um bot", |bot| bot.nome.as_str())
}

/// A janela está na frente quando é a ativa e está à mostra, não só ativa. No Windows, o clique
/// no botão da barra de tarefas ativa a janela minimizada e só depois manda restaurá-la; se o
/// app recolhe os avisos do sistema nesse meio tempo, o Windows perde a restauração, e a janela
/// fica ativa e minimizada até um segundo clique. Visto numa máquina virtual com o Windows 11.
fn esta_na_frente(window: &Window) -> bool {
    window.is_window_active() && window.is_visible()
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
    expo: Option<Box<expo::Painel>>,
    abertura_expo: u64,
    historico_expo: Vec<String>,
    credencial: Credencial,
    bots: ListaDeBots,
    rodada_dos_bots: u64,
    selecionado: Option<String>,
    conversa: Conversa,
    /// O pedido da página anterior da conversa aberta já saiu e ainda não voltou.
    carregando_anteriores: bool,
    /// A última resposta que cada bot terminou: o aceite atrasado de um envio não reabre o turno.
    terminados: TurnosTerminados,
    /// O que a pessoa está escrevendo para cada bot. O campo mostra o do bot selecionado.
    rascunhos: Rascunhos,
    escolhendo_equipe: bool,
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
    larguras_do_kanban: HashMap<awikabot_cliente::contrato::ColunaDaTarefa, gpui::Pixels>,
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
    /// A tela "Integrações Google", quando aberta. Nunca junto com as outras camadas.
    google: Option<TelaIntegracaoGoogle>,
    /// Aprovações externas Google pendentes na sessão, mantidas ao vivo pelo fluxo de eventos.
    aprovacoes_google: Vec<awikabot_cliente::contrato::AprovacaoGoogle>,
    /// Sobe a cada mudança local ou evento nas aprovações Google, para uma busca velha não desfazer evento.
    revisao_aprovacoes_google: u64,
    /// A lista "Precisa de você", quando aberta. Nunca junto com o formulário de bot, a tela
    /// "Motores" ou o formulário do quadro: abrir um deles a fecha, e ela os fecha ao abrir.
    pendencias: Option<TelaDePendencias>,
    /// Quantas vezes a tela "Motores" foi aberta nesta sessão.
    aberturas_dos_motores: u64,
    /// Quantas vezes a tela "Integrações Google" foi aberta nesta sessão.
    aberturas_do_google: u64,
    /// O catálogo de motores, buscado ao entrar e ao abrir o formulário. `None` enquanto não chega, ou quando o
    /// servidor é anterior a ele: o formulário segue com o "Auto", o "Outro" e o motor padrão.
    catalogo: Option<Catalogo>,
    compositor: Entity<CampoDeTexto>,
    conexao: Option<Conexao>,
    /// O aviso que vale em qualquer conversa: o ambiente apagado em outro aparelho, a falha ao
    /// acompanhar o servidor, o pedido que já tinha sido resolvido.
    aviso: Option<SharedString>,
    /// A recusa do último envio de cada bot, pelo id dele: só aparece na conversa desse bot. Sai
    /// quando um envio novo a ele começa ou quando o campo dele fica vazio.
    avisos_de_envio: HashMap<String, SharedString>,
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
    /// A janela está na frente, ativa e à mostra (`esta_na_frente`): quem está olhando para ela
    /// não precisa de aviso do sistema.
    na_frente: bool,
    /// Se a janela está na tela ou só o ícone na bandeja.
    presenca: Presenca,
    /// O app tem o ícone na bandeja (no macOS, na barra de menus): fechar a janela só a esconde.
    com_bandeja: bool,
    /// As etiquetas dos avisos do sistema ainda à mostra: os de pedidos de aprovação e os de
    /// tarefas que esperam a revisão da pessoa.
    avisados: HashSet<String>,
    /// O aviso de versão nova. Não existe onde não há pacote para baixar.
    atualizacao: Option<Entity<PainelDeAtualizacao>>,
    /// Onde os rascunhos ficam entre uma abertura e outra. Sem ela, vivem só na memória.
    guarda: Option<GuardaDeRascunhos>,
    /// A barra dos bots recolhida: só os mascotes, numa coluna estreita.
    barra_recolhida: bool,
    /// A pessoa já recolheu ou abriu a barra nesta abertura: só então a largura muda aos poucos.
    /// A barra que abre com o app aparece já na largura dela.
    barra_alternada: bool,
    _observadores: [Subscription; 4],
}

/// Quanto esperar, depois da última tecla, para gravar os rascunhos no disco.
const ESPERA_PARA_GRAVAR: Duration = Duration::from_millis(500);

fn mensagem_do_erro(erro: &ErroApi) -> SharedString {
    let do_servidor = |codigo: &str| -> Option<&'static str> {
        Some(match codigo {
            "codigo_invalido" => "Código inválido ou vencido. Gere outro no servidor.",
            "muitas_tentativas" => "Muitas tentativas erradas. O servidor bloqueou o pareamento por alguns minutos.",
            "perfil_em_uso" => {
                "O bot tem um turno, um pedido ou uma rotina ativa. Conclua o trabalho ou desligue a rotina antes de mudar o perfil."
            }
            "formato_skill_invalido" => {
                "Revise o SKILL.md. Use uma linha @saida por uso (tarefa, canal ou conversa), como @saida canal SIM|NAO ou @saida tarefa TOTAL-{inteiro}."
            }
            "perfil_desatualizado" => "Outro aparelho alterou o perfil. Reabra a edição para ver a versão atual.",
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
            cx.observe_window_activation(window, |janela: &mut Self, window, cx| janela.ao_mudar_de_plano(esta_na_frente(window), cx)),
            cx.observe_window_visibility(window, |janela: &mut Self, _, window, cx| janela.ao_mudar_de_plano(esta_na_frente(window), cx)),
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
            na_frente: esta_na_frente(window),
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
            rodada_dos_bots: 0,
            selecionado: None,
            conversa: Conversa::default(),
            carregando_anteriores: false,
            terminados: TurnosTerminados::default(),
            rascunhos,
            escolhendo_equipe: false,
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
            larguras_do_kanban: HashMap::new(),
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
            google: None,
            aprovacoes_google: Vec::new(),
            revisao_aprovacoes_google: 0,
            expo: None,
            abertura_expo: 0,
            historico_expo: Vec::new(),
            pendencias: None,
            aberturas_dos_motores: 0,
            aberturas_do_google: 0,
            catalogo: None,
            compositor,
            conexao: None,
            aviso: iniciada.is_err().then(|| "Não foi possível acompanhar o servidor em tempo real.".into()),
            avisos_de_envio: HashMap::new(),
            leitura: Leitura::nova(),
            _assinaturas: assinaturas,
            _fluxo: FluxoAtivo { parar, _escuta: escuta },
        }));
        self.carregar_bots(&credencial, cx);
        self.carregar_catalogo(&credencial, cx);
        self.carregar_aprovacoes(&credencial, cx);
        self.carregar_aprovacoes_google(&credencial, cx);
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
        for etiqueta in std::mem::take(&mut self.avisados) {
            cx.dismiss_system_notification(&etiqueta);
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
        sessao.rodada_dos_bots += 1;
        let rodada = sessao.rodada_dos_bots;
        let revisao = sessao.bots.revisao();
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_bots(&do_pedido),
            move |janela, resposta, cx| janela.ao_carregar_bots(&da_resposta, rodada, revisao, resposta, cx),
        );
    }

    fn ao_carregar_bots(
        &mut self,
        credencial: &Credencial,
        rodada: u64,
        revisao: u64,
        resposta: Result<ListaBots, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        if !matches!(resposta, Err(ErroApi::NaoAutenticado)) && self.sessao_de(credencial).is_none_or(|s| s.rodada_dos_bots != rodada) {
            return;
        }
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
        sessao.escolhendo_equipe = false;
        if sessao.selecionado.as_deref() != Some(bot_id.as_str()) {
            sessao.expo = None;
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
        let texto = sessao.compositor.read(cx).texto();
        // A recusa vale enquanto o texto recusado estiver no campo.
        let sem_recusa = texto.is_empty() && sessao.avisos_de_envio.remove(bot_id).is_some();
        let mudou = sessao.rascunhos.editar(bot_id, texto);
        sessao.rascunhos_por_gravar |= mudou;
        if mudou {
            sessao.escolhendo_equipe = false;
        }
        if sem_recusa || mudou {
            cx.notify();
        }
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
        self.fechar_google(cx);
        self.fechar_formulario_do_quadro(cx);
        self.fechar_pendencias(cx);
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
        sessao.avisos_de_envio.remove(&bot_id);
        cx.notify();
        Some((sessao.credencial.clone(), envio))
    }

    /// Enter no campo e o botão "Enviar" chegam aqui, e seguem a mesma regra.
    fn enviar(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if let Some(destino) = sessao.destino_sugerido(cx) {
            self.mostrar_equipes(destino, cx);
            return;
        }
        self.enviar_aqui(cx);
    }

    fn enviar_aqui(&mut self, cx: &mut Context<Self>) {
        if let Tela::Sessao(sessao) = &mut self.tela {
            sessao.escolhendo_equipe = false;
        }
        let Some((credencial, envio)) = self.comecar_envio(cx) else { return };
        let (do_pedido, bot_id, pedido) = (credencial.clone(), envio.bot_id().to_owned(), PedidoTurno { texto: envio.texto().to_owned() });
        self.em_segundo_plano(
            cx,
            move |api| api.enviar_turno(&do_pedido, &bot_id, &pedido),
            move |janela, resposta, cx| janela.ao_enviar(&credencial, &envio, resposta, cx),
        );
    }

    /// A resposta de um envio. Recusa e falha de rede deixam o texto no campo, com o aviso do
    /// motivo embaixo da conversa do bot do envio, e só dela. No aceite, sai do campo só o que foi
    /// enviado: o que a pessoa digitou depois fica.
    fn ao_enviar(&mut self, credencial: &Credencial, envio: &Envio, resposta: Result<RespostaTurno, ErroApi>, cx: &mut Context<Self>) {
        let sem_confirmacao = matches!(resposta, Err(ErroApi::Prazo));
        // O servidor sabe de um turno que o app não via: a lista de bots conserta o "respondendo".
        let turno_que_nao_se_via = matches!(&resposta, Err(ErroApi::Servidor { codigo, .. }) if codigo == "turno_em_andamento");
        // A recusa é do bot que recebeu o envio, não da sessão: a do limite de turnos, por exemplo,
        // não pode aparecer na conversa de outro bot, cuja mensagem foi aceita. Só a recusa do
        // token segue o caminho de todos os pedidos.
        let (aceito, recusa) = match resposta {
            Err(erro) if !matches!(erro, ErroApi::NaoAutenticado) => {
                (None, Some(if sem_confirmacao { AVISO_SEM_CONFIRMACAO.into() } else { mensagem_do_erro(&erro) }))
            }
            resposta => (self.conferir(credencial, resposta, cx), None),
        };
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Some(turno) = aceito else {
            sessao.rascunhos.recusar(envio);
            if let Some(recusa) = recusa {
                sessao.avisos_de_envio.insert(envio.bot_id().to_owned(), recusa);
                cx.notify();
            }
            if sem_confirmacao {
                // A resposta não chegou a tempo, mas o servidor pode ter criado o turno: a conversa é
                // buscada de novo, para a pessoa ver o que chegou. Uma mensagem igual nela não
                // confirma o envio, porque pode ter vindo de outro aparelho: o texto fica no campo,
                // e quem decide se manda de novo é a pessoa. A mesma regra do app de celular.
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
        if !sessao.recarga_de_aprovacoes.vale(rodada) {
            return;
        }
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
    /// pode ter dado sensível e apareceria na tela de bloqueio, nem o nome da ferramenta: só diz
    /// qual bot espera, como o aviso push do celular. A decisão é no cartão.
    fn avisar_pedido(&mut self, aprovacao: &Aprovacao, cx: &mut Context<Self>) {
        if self.na_frente || aprovacao.estado != AprovacaoEstado::Pendente {
            return;
        }
        let Tela::Sessao(sessao) = &self.tela else { return };
        if sessao.aprovacoes.obter(&aprovacao.id).is_none_or(|guardada| guardada.estado != AprovacaoEstado::Pendente) {
            return;
        }
        let titulo = format!("{} pede aprovação", nome_no_aviso(sessao, &aprovacao.bot_id));
        self.mostrar_aviso(etiqueta_do_pedido(&aprovacao.id), titulo, "Abra o awikabot para ver o pedido e decidir.", cx);
    }

    /// Avisa pelo sistema que a revisão de uma tarefa parou na pessoa. A mesma regra do aviso do
    /// pedido: só com a janela fora da frente, e só o nome do bot. Nem o título da tarefa, nem a
    /// entrega, nem a nota do juiz, nem o nome do ambiente: é o texto do aviso push.
    fn avisar_revisao(&mut self, tarefa_id: &str, cx: &mut Context<Self>) {
        if self.na_frente {
            return;
        }
        let Tela::Sessao(sessao) = &self.tela else { return };
        if !espera_a_pessoa_na_revisao(&sessao.quadro, tarefa_id) {
            return;
        }
        let Some(tarefa) = sessao.quadro.tarefa(tarefa_id) else { return };
        let titulo = format!("{} espera a sua revisão", nome_no_aviso(sessao, &tarefa.bot_id));
        self.mostrar_aviso(etiqueta_da_revisao(tarefa_id), titulo, "Abra o awikabot para ver a entrega e decidir.", cx);
    }

    /// Avisa pelo sistema que um bot aguarda aprovação de uma ação externa Google. Nunca leva
    /// serviço, destino nem conteúdo — só o nome do bot, como o aviso push do celular.
    fn avisar_aprovacao_google(&mut self, aprovacao: &awikabot_cliente::contrato::AprovacaoGoogle, cx: &mut Context<Self>) {
        if self.na_frente || aprovacao.estado != awikabot_cliente::contrato::AprovacaoGoogleEstado::Pendente {
            return;
        }
        let Tela::Sessao(sessao) = &self.tela else { return };
        let titulo = format!("{} pede aprovação", nome_no_aviso(sessao, &aprovacao.bot_id));
        self.mostrar_aviso(etiqueta_do_google(&aprovacao.id), titulo, "Abra o awikabot para ver o pedido e decidir.", cx);
    }

    fn mostrar_aviso(&mut self, etiqueta: String, titulo: String, corpo: &'static str, cx: &mut Context<Self>) {
        cx.show_system_notification(SystemNotification {
            tag: etiqueta.clone().into(),
            title: titulo.into(),
            body: corpo.into(),
            actions: Vec::new(),
        });
        self.avisados.insert(etiqueta);
        let desta_janela = self.desta_janela;
        cx.defer(move |cx| {
            let _ = desta_janela.update(cx, |_, window, _| window.request_attention());
        });
    }

    fn recolher_aviso(&mut self, aprovacao_id: &str, cx: &mut Context<Self>) {
        self.recolher_etiqueta(&etiqueta_do_pedido(aprovacao_id), cx);
    }

    fn recolher_etiqueta(&mut self, etiqueta: &str, cx: &mut Context<Self>) {
        if self.avisados.remove(etiqueta) {
            cx.dismiss_system_notification(etiqueta);
        }
    }

    /// Recolhe o aviso de cada tarefa que deixou de esperar a revisão da pessoa: pela pessoa,
    /// noutro aparelho ou aqui, por evento, por resposta de um pedido ou por uma foto do quadro.
    fn recolher_avisos_de_revisao_vencidos(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let vencidos: Vec<String> = self
            .avisados
            .iter()
            .filter(|etiqueta| {
                etiqueta.strip_prefix(ETIQUETA_DE_REVISAO).is_some_and(|tarefa_id| !espera_a_pessoa_na_revisao(&sessao.quadro, tarefa_id))
            })
            .cloned()
            .collect();
        for etiqueta in vencidos {
            self.recolher_etiqueta(&etiqueta, cx);
        }
    }

    fn ao_mudar_de_plano(&mut self, na_frente: bool, cx: &mut Context<Self>) {
        self.na_frente = na_frente;
        if na_frente {
            // De volta ao app, os avisos já cumpriram o papel. Só com a janela já restaurada: ver
            // `esta_na_frente`.
            for etiqueta in std::mem::take(&mut self.avisados) {
                cx.dismiss_system_notification(&etiqueta);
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

    /// A pessoa clicou num aviso do sistema: a janela vem para a frente, também se estava na
    /// bandeja, e a pessoa vai aonde o aviso a chama, pelo mesmo caminho do clique na lista "Precisa
    /// de você". O cartão de um pedido feito numa conversa fica na conversa do bot; o de um pedido de
    /// tarefa, só na tarefa aberta; a revisão, na tarefa aberta.
    fn ao_responder_aviso(&mut self, resposta: &SystemNotificationResponse, window: &mut Window, cx: &mut Context<Self>) {
        let etiqueta = resposta.tag.to_string();
        if etiqueta.starts_with(ETIQUETA_DE_GOOGLE) {
            self.trazer_para_a_frente(window, cx);
            self.avisados.remove(&etiqueta);
            self.abrir_google(cx);
            return;
        }
        let (pedido, revisao) = (etiqueta.strip_prefix(ETIQUETA_DE_APROVACAO), etiqueta.strip_prefix(ETIQUETA_DE_REVISAO));
        if pedido.is_none() && revisao.is_none() {
            return;
        }
        self.trazer_para_a_frente(window, cx);
        self.avisados.remove(&etiqueta);
        let Tela::Sessao(sessao) = &self.tela else { return };
        let destino = match (pedido, revisao) {
            (Some(aprovacao_id), _) => sessao.aprovacoes.obter(aprovacao_id).map(|aprovacao| match &aprovacao.tarefa_id {
                Some(tarefa_id) => Destino::Tarefa {
                    tarefa_id: tarefa_id.clone(),
                    bot_id: aprovacao.bot_id.clone(),
                    aprovacao_id: Some(aprovacao_id.to_owned()),
                },
                None => Destino::Conversa { bot_id: aprovacao.bot_id.clone() },
            }),
            // A tarefa que o quadro não tem mais não tem painel: a pessoa fica onde estava.
            (None, Some(tarefa_id)) => Some(sessao.quadro.tarefa(tarefa_id).map_or(Destino::Nenhum, |tarefa| Destino::Tarefa {
                tarefa_id: tarefa.id.clone(),
                bot_id: tarefa.bot_id.clone(),
                aprovacao_id: None,
            })),
            (None, None) => None,
        };
        match destino {
            Some(destino) => self.ir_ao_destino(destino, cx),
            // O pedido que o app não conhece: o que está por cima fecha, e a pessoa vai à conversa.
            None => {
                self.ir_ao_destino(Destino::Nenhum, cx);
                self.voltar_a_conversa(None, cx);
            }
        }
    }

    /// Leva a pessoa à conversa de um bot, de onde quer que ela esteja no quadro.
    fn ir_a_conversa_do_bot(&mut self, credencial: &Credencial, bot_id: String, cx: &mut Context<Self>) {
        self.voltar_a_conversa(None, cx);
        self.selecionar(credencial, bot_id, cx);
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
                    Evento::GoogleAprovacaoPedida { aprovacao } => {
                        sessao.aprovacoes_google.retain(|item| item.id != aprovacao.id);
                        sessao.aprovacoes_google.push(aprovacao.clone());
                        sessao.revisao_aprovacoes_google += 1;
                        if let Some(tela) = &mut sessao.google {
                            tela.estado.aplicar_aprovacao_evento(aprovacao.clone(), false);
                        }
                    }
                    Evento::GoogleAprovacaoResolvida { aprovacao } => {
                        sessao.aprovacoes_google.retain(|item| item.id != aprovacao.id);
                        sessao.revisao_aprovacoes_google += 1;
                        if let Some(tela) = &mut sessao.google {
                            tela.estado.aplicar_aprovacao_evento(aprovacao.clone(), true);
                        }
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
                    | Evento::EsteiraMudou { .. }
                    // As rotinas vivem no quadro: quem as aplica é o quadro, logo abaixo.
                    | Evento::RotinaSalva { .. }
                    | Evento::RotinaApagada { .. } => {}
                }
                // Todo evento passa pelo quadro, aberto ou não: a lateral conta as tarefas de cada
                // ambiente, e o quadro que abrir depois já está em dia. A tarefa que passa a
                // esperar a revisão da pessoa ganha aviso do sistema, logo abaixo.
                let (no_quadro, revisao_parou) = aplicar_evento_vendo_a_revisao(&mut sessao.quadro, &evento);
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
                    Evento::GoogleAprovacaoPedida { aprovacao } => self.avisar_aprovacao_google(aprovacao, cx),
                    Evento::GoogleAprovacaoResolvida { aprovacao } => self.recolher_etiqueta(&etiqueta_do_google(&aprovacao.id), cx),
                    _ => {}
                }
                if let Some(tarefa_id) = revisao_parou {
                    self.avisar_revisao(&tarefa_id, cx);
                }
                self.recolher_avisos_de_revisao_vencidos(cx);
                match &no_quadro {
                    EfeitoNoQuadro::AmbienteApagado(ambiente_id) => self.ao_apagar_ambiente(ambiente_id, cx),
                    // O template apagado sai do formulário de tarefa que estiver aberto.
                    EfeitoNoQuadro::Mudou | EfeitoNoQuadro::TarefaAndou(_) => self.conferir_formulario_do_quadro(cx),
                    EfeitoNoQuadro::Nada => {}
                }
                // A tarefa aberta segue os eventos dela: a conversa, os pedidos e o histórico.
                self.tarefa_aberta_do_fluxo(credencial, &evento, &no_quadro, cx);
                self.canal_do_fluxo(&evento, cx);
                if evento == Evento::Ressincronizar {
                    // O servidor avisou que este aparelho perdeu eventos: tudo é buscado de novo.
                    self.carregar_bots(credencial, cx);
                    self.carregar_aprovacoes(credencial, cx);
                    self.carregar_aprovacoes_google(credencial, cx);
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
            Tela::Sessao(sessao) if let Some(painel) = &sessao.expo => painel.campos(),
            // A lista "Precisa de você" não tem campo: o teclado fica na janela.
            Tela::Sessao(sessao) if sessao.pendencias.is_some() => Vec::new(),
            Tela::Sessao(sessao) if let Some(google) = &sessao.google => google.campos(),
            Tela::Sessao(sessao) => match (&sessao.motores, &sessao.formulario, &sessao.formulario_do_quadro) {
                (Some(motores), ..) => motores.chaves.iter().map(|chave| &chave.campo).collect(),
                (None, Some(formulario), _) => formulario.campos(),
                (None, None, Some(formulario)) => formulario.campos(),
                // A tela de templates: os dois campos do formulário, ou nenhum, na lista.
                (None, None, None) if sessao.tela_de_templates().is_some() => {
                    sessao.tela_de_templates().map(TelaDeTemplates::campos).unwrap_or_default()
                }
                // A tela de rotinas: os quatro campos de texto do formulário, ou nenhum, na lista.
                (None, None, None) if sessao.tela_de_rotinas().is_some() => {
                    sessao.tela_de_rotinas().map(TelaDeRotinas::campos).unwrap_or_default()
                }
                (None, None, None) if let Some(canal) = sessao.tela_do_canal() => canal.campo().into_iter().collect(),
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

    /// Esc fecha o que está por cima, uma camada por vez: a lista "Precisa de você", a tela
    /// "Motores" ou o formulário de bot; sem eles, o formulário do quadro; e, no quadro, a tarefa
    /// arquivada aberta, a lista de arquivadas e a tarefa aberta, nessa ordem. Na conversa,
    /// dispensa a escolha do ambiente sem enviar nem apagar o rascunho.
    fn cancelar(&mut self, _: &Cancelar, window: &mut Window, cx: &mut Context<Self>) {
        if cx.stop_active_drag(window) {
            cx.notify();
            return;
        }
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.expo.is_some() {
            self.fechar_expo(cx);
        } else if sessao.pendencias.as_mut().is_some_and(|p| p.nova_para.take().is_some() || p.detalhe.take().is_some()) {
            cx.notify();
        } else if sessao.pendencias.is_some() {
            self.fechar_pendencias(cx);
        } else if sessao.motores.is_some() {
            self.fechar_motores(cx);
        } else if sessao.google.is_some() {
            self.fechar_google(cx);
        } else if sessao.formulario.is_some() {
            self.fechar_formulario(cx);
        } else if sessao.tela_de_templates().is_some() {
            self.fechar_camada_de_templates(cx);
        } else if sessao.tela_de_rotinas().is_some() {
            self.fechar_camada_de_rotinas(cx);
        } else if sessao.tela_do_canal().is_some() {
            self.fechar_camada_do_canal(cx);
        } else if sessao.formulario_do_quadro.is_some() {
            self.fechar_formulario_do_quadro(cx);
        } else if matches!(sessao.lugar, Lugar::Conversa) && sessao.escolhendo_equipe {
            sessao.escolhendo_equipe = false;
            cx.notify();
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
/// - Com um formulário, a tela "Motores" ou a de templates ou de rotinas por cima, nas colunas, nas arquivadas, ou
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
        | Evento::EsteiraMudou { .. }
        | Evento::RotinaSalva { .. }
        | Evento::RotinaApagada { .. }
        | Evento::GoogleAprovacaoPedida { .. }
        | Evento::GoogleAprovacaoResolvida { .. } => None,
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

/// Até onde a conversa conta como colada no fim: só o arredondamento da GPUI, que guarda o máximo
/// com duas casas. Bem menos que `FOLGA_DO_FIM`: quem sobe uns poucos pixels já saiu do fim e não é
/// puxado de volta.
const COLADA_NO_FIM: f32 = 0.5;

/// No começo de um desenho que mostra a conversa. A que estava colada no fim continua nele, mesmo
/// que a área dela encolha sem a pessoa rolar: o aviso que entra abaixo dela, o campo que cresce, a
/// janela mais baixa. Sem isso, o deslocamento fica onde estava, o fim sai da tela e o botão de
/// descer aparece por cima do último item, que é a linha da tarefa com o "Abrir a tarefa".
///
/// O deslocamento vai além do fim, e a GPUI o traz para o máximo novo ao desenhar. Um pedido de
/// rolar até um item, como o do Tab que leva ao cartão, é aplicado depois e vale sobre este.
fn manter_no_fim(leitura: &Leitura) {
    let deslocamento = leitura.rolagem.offset();
    if -deslocamento.y >= leitura.rolagem.max_offset().y - px(COLADA_NO_FIM) {
        leitura.rolagem.set_offset(point(deslocamento.x, Pixels::MIN));
    }
}

/// O bot ainda está respondendo: é quando o botão de enviar dá lugar ao de parar.
fn respondendo(bot: &Bot, conversa: &Conversa) -> bool {
    bot.turno_ativo || conversa.mensagens.last().is_some_and(|ultima| ultima.estado == MensagemEstado::EmAndamento)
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
            let por_cima = sessao.com_algo_por_cima();
            if !por_cima && matches!(sessao.lugar, Lugar::Conversa) {
                manter_no_fim(&sessao.leitura);
            }
            // A da tarefa só é acertada no desenho que a mostra: com um formulário, a tela
            // "Motores" ou a de templates por cima, o desenho que a levaria ao fim ainda não aconteceu.
            if !por_cima
                && let Lugar::Quadro(aberto) = &mut sessao.lugar
                && let Some(leitura) = aberto.leitura_na_tela()
            {
                descendo_na_tarefa = acertar_leitura(leitura);
                manter_no_fim(leitura);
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
            Tela::Sessao(sessao) if let Some(painel) = &sessao.expo => self.desenhar_expo(sessao, painel, cx),
            Tela::Sessao(sessao) => {
                let central = match (&sessao.pendencias, &sessao.google, &sessao.motores, &sessao.formulario, &sessao.formulario_do_quadro)
                {
                    (Some(pendencias), ..) => self.desenhar_pendencias(sessao, pendencias, cx),
                    (None, Some(google), ..) => self.desenhar_google(sessao, google, cx),
                    (None, None, Some(motores), ..) => self.desenhar_motores(motores, cx),
                    (None, None, None, Some(formulario), _) => self.desenhar_formulario(formulario, sessao.catalogo.as_ref(), cx),
                    (None, None, None, None, Some(formulario)) => self.desenhar_formulario_do_quadro(sessao, formulario, cx),
                    (None, None, None, None, None) => match &sessao.lugar {
                        Lugar::Conversa => self.desenhar_conversa(sessao, descendo, window, cx),
                        Lugar::Quadro(aberto) => self.desenhar_quadro(sessao, aberto, descendo_na_tarefa, cx),
                    },
                };
                div().size_full().flex().child(self.desenhar_lateral(sessao, window, cx)).child(central)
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
