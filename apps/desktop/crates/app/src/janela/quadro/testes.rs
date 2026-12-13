//! O quadro dirigido pela janela, como em `janela::testes`: os cliques e as teclas são os de uma
//! pessoa, e o que muda no servidor é feito por outro aparelho, pela API.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use awikabot_cliente::api::Api;
use awikabot_cliente::contrato::{
    Ambiente, AmbienteEntrada, Aprovacao, AprovacaoEstado, Bot, DecisaoAprovacao, DecisaoAprovacaoDecisao, Evento, GastoDaTarefa,
    ListaMensagens, ListaPassagens, ListaTarefasArquivadas, Mensagem, MensagemEstado, MensagemPapel, MovimentoDaTarefa,
    MovimentoDaTarefaPara, PedidoTurno, RevisaoDeTemplate, Rotina, TarefaEntrada, Template, TemplateEdicao, TemplateEntrada, limites,
};
use awikabot_cliente::fluxo::{Conexao, Sinal};
use awikabot_cliente::formulario_tarefa::{ErrosTarefa, ErrosTemplate, validar_template_em_edicao};
use awikabot_cliente::gasto::{NADA_MEDIDO, conta_da_tarefa};
use awikabot_cliente::quadro::{COMENTARIO_DO_REVISOR, NotaDaPassagem, RevisaoNaTela, linha_da_passagem, revisao_na_tela};
use awikabot_cliente::rotinas::{CamposRotina, ErrosRotina, edicao_de_ligar, fuso_no_formato, mensagem_do_horario, validar_rotina};
use awikabot_cliente::servidor_de_teste::{Portao, RespostaFalsa, ServidorDeTeste, ServidorFalso, enviar_direto};
use awikabot_cliente::sessao::Sessao;
use gpui::{Entity, SystemNotificationResponse, TestAppContext, VisualTestContext};

use super::super::testes::{
    aberta, abrir, abrir_com_bot, abrir_no_falso, aviso_da_sessao, botao_com_o_teclado, clicar, cofre_com, coluna_no_servidor,
    criar_bot_pela_api, esperar, esperar_fora, estados_dos_pedidos, na_tela, parear_pela_api, por_tarefa_na_fila, sessao_sem_servidor,
    texto_do_campo,
};
use super::super::{DoFluxo, no_fim};
use super::formularios::{FormularioDeAmbiente, FormularioDeTarefa, Qual};
use super::rotinas::{AVISO_DE_ROTINA_APAGADA, FormularioDeRotina, SERVIDOR_SEM_ROTINAS};
use super::templates::{AVISO_DE_TEMPLATE_APAGADO, FormularioDeTemplate, PedidoDeTemplate};
use super::*;

const COLUNAS_DE_SEMPRE: [&str; 5] = ["coluna-backlog", "coluna-pronta", "coluna-rodando", "coluna-falhou", "coluna-concluida"];

/// O ambiente cujo quadro está no lugar da conversa.
fn no_quadro(janela: &Janela) -> Option<&str> {
    aberta(janela).and_then(SessaoAberta::ambiente_aberto)
}

fn ambientes_conhecidos(janela: &Janela) -> usize {
    aberta(janela).map_or(0, |sessao| sessao.quadro.ambientes().len())
}

fn coluna_no_app(janela: &Janela, tarefa_id: &str) -> Option<ColunaDaTarefa> {
    aberta(janela)?.quadro.tarefa(tarefa_id).map(|tarefa| tarefa.coluna)
}

/// O selo que o cartão da tarefa mostra.
fn selo_no_app(janela: &Janela, tarefa_id: &str) -> Option<Selo> {
    let sessao = aberta(janela)?;
    sessao.quadro.cartao(sessao.quadro.tarefa(tarefa_id)?, None, &sessao.aprovacoes).selo
}

/// A janela aberta num servidor com um bot, e o quadro de um ambiente que outro aparelho criou
/// depois: o ambiente chega pelo fluxo de eventos, e a pessoa clica nele na lateral.
fn abrir_com_quadro(cx: &mut TestAppContext) -> (ServidorDeTeste, Sessao, Bot, Ambiente, Entity<Janela>, VisualTestContext) {
    let (servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
    esperar(&mut cx, &janela, "a foto do quadro, sem ambiente", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta && sessao.quadro.suporte() == Suporte::Sim)
    });
    assert!(!na_tela(&mut cx, "ambiente-0") && !na_tela(&mut cx, "coluna-backlog"));
    let ambiente: Ambiente = enviar_direto(&guardada.credencial(), "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
    esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);
    clicar(&mut cx, "ambiente-0");
    janela.read_with(&cx, |janela, _| assert_eq!(no_quadro(janela), Some(ambiente.id.as_str())));
    (servidor, guardada, bot, ambiente, janela, cx)
}

// --- Contra o servidor de verdade ------------------------------------------------------

#[gpui::test]
fn o_clique_no_ambiente_mostra_as_colunas_no_lugar_da_conversa_e_a_revisao_so_com_tarefa(cx: &mut TestAppContext) {
    let (_servidor, _guardada, _bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
    for coluna in COLUNAS_DE_SEMPRE {
        assert!(na_tela(&mut cx, coluna), "falta a coluna: {coluna}");
    }
    // Só a tarefa de um template que pede revisão passa pela Revisão: vazia, ela não ocupa lugar.
    assert!(!na_tela(&mut cx, "coluna-revisao"));
    // A conversa saiu da tela, e a fila do servidor anda: não há faixa.
    assert!(!na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "esteira-parada"));
    janela.read_with(&cx, |janela, _| {
        let sessao = aberta(janela).expect("sessão");
        assert_eq!(sessao.quadro.andando(), Some(true));
        assert!(sessao._espera_do_quadro.is_none());
    });
}

/// Com quem está o teclado: o campo de mensagem (`true`) ou outro lugar. O texto digitado não
/// serve de prova: sem estar na tela, o campo não recebe o que se digita, com ou sem o teclado.
fn teclado_no_campo_de_mensagem(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| aberta(janela.read(cx)).is_some_and(|sessao| sessao.compositor.focus_handle(cx).is_focused(window)))
}

fn area(cx: &mut VisualTestContext, seletor: &'static str) -> gpui::Bounds<gpui::Pixels> {
    cx.run_until_parked();
    cx.debug_bounds(seletor).unwrap_or_else(|| panic!("não está na tela: {seletor}"))
}

#[gpui::test]
fn a_secao_de_ambientes_fica_entre_os_bots_e_o_rodape_sem_tirar_nada_do_lugar(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
    esperar(&mut cx, &janela, "a foto do quadro", |janela| aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta));
    // O topo e o rodapé da lateral, onde as provas visuais e o roteiro de atualização clicam.
    const DE_SEMPRE: [&str; 4] = ["novo-bot", "bot-0", "motores", "desparear"];
    let antes = DE_SEMPRE.map(|seletor| area(&mut cx, seletor));

    let _: Ambiente = enviar_direto(&guardada.credencial(), "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
    esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);
    assert_eq!(DE_SEMPRE.map(|seletor| area(&mut cx, seletor)), antes);
    let (bot, ambiente, motores) = (antes[1], area(&mut cx, "ambiente-0"), antes[2]);
    assert!(bot.bottom() <= ambiente.top() && ambiente.bottom() <= motores.top(), "{bot:?} {ambiente:?} {motores:?}");
    assert!(ambiente.left() >= bot.left() && ambiente.right() <= bot.right(), "a linha do ambiente é da lateral: {ambiente:?}");

    // O quadro ocupa o lugar da conversa, ao lado da lateral, com as colunas lado a lado.
    clicar(&mut cx, "ambiente-0");
    assert_eq!(DE_SEMPRE.map(|seletor| area(&mut cx, seletor)), antes);
    let colunas = COLUNAS_DE_SEMPRE.map(|seletor| area(&mut cx, seletor));
    assert!(colunas[0].left() >= bot.right(), "{colunas:?}");
    for par in colunas.windows(2) {
        assert!(par[0].right() <= par[1].left() && par[0].top() == par[1].top(), "{par:?}");
        assert!(par[0].size.width >= px(LARGURA_MINIMA_DA_COLUNA));
    }
}

#[gpui::test]
fn tarefa_criada_e_movida_por_outro_aparelho_aparece_muda_de_coluna_e_mostra_o_selo(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();

    let entrada =
        TarefaEntrada { bot_id: bot.id.clone(), template_id: None, titulo: "!comando ls -la".into(), descricao: None, prioridade: None };
    let tarefa: Tarefa = enviar_direto(&credencial, &format!("/v1/ambientes/{}/tarefas", ambiente.id), &entrada);
    esperar(&mut cx, &janela, "a tarefa no Backlog", |janela| coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Backlog));
    assert!(na_tela(&mut cx, "tarefa-backlog-0") && !na_tela(&mut cx, "selo-backlog-0"));
    let (coluna, cartao) = (area(&mut cx, "coluna-backlog"), area(&mut cx, "tarefa-backlog-0"));
    assert!(coluna.left() <= cartao.left() && cartao.right() <= coluna.right() && coluna.top() < cartao.top(), "{coluna:?} {cartao:?}");

    // Posta na fila, com o bot e o ambiente livres, ela começa na hora e para no pedido de aprovação.
    let movimento = MovimentoDaTarefa { para: MovimentoDaTarefaPara::Pronta, tentativa: None };
    let _: Tarefa = enviar_direto(&credencial, &format!("/v1/tarefas/{}/mover", tarefa.id), &movimento);
    esperar(&mut cx, &janela, "a tarefa rodando, à espera da pessoa", |janela| {
        coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Rodando) && selo_no_app(janela, &tarefa.id) == Some(Selo::EsperaAprovacao)
    });
    assert!(na_tela(&mut cx, "tarefa-rodando-0") && na_tela(&mut cx, "selo-rodando-0"));
    assert!(!na_tela(&mut cx, "tarefa-backlog-0"));
    // O quadro só mostra: quem decide é o cartão, na conversa do bot.
    assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "negar"));
    let pedido = janela.read_with(&cx, |janela, _| {
        let sessao = aberta(janela).expect("sessão");
        let resumo = sessao.quadro.resumo_do_ambiente(&ambiente.id, &sessao.aprovacoes);
        assert_eq!(resumo.rotulo().as_deref(), Some("aguardando aprovação"));
        sessao.aprovacoes.do_bot(&bot.id)[0].clone()
    });

    Api::new()
        .decidir_aprovacao(&credencial, &pedido.id, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Aprovar })
        .expect("aprovar de outro aparelho");
    esperar(&mut cx, &janela, "a tarefa concluída", |janela| coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Concluida));
    assert!(na_tela(&mut cx, "tarefa-concluida-0") && !na_tela(&mut cx, "selo-concluida-0"));
    assert!(!na_tela(&mut cx, "tarefa-rodando-0"));

    // Uma tarefa que não termina sozinha (`!demora`, no motor simulado) roda sem esperar ninguém;
    // parada por outro aparelho, vai a Falhou com o desfecho.
    let longa = por_tarefa_na_fila(&credencial, &ambiente, &bot, "Tarefa longa", Some("!demora um instante".into()));
    esperar(&mut cx, &janela, "a tarefa longa rodando", |janela| selo_no_app(janela, &longa.id) == Some(Selo::Rodando));
    assert!(na_tela(&mut cx, "tarefa-rodando-0") && na_tela(&mut cx, "selo-rodando-0"));
    Api::new().parar_tarefa(&credencial, &longa.id, longa.tentativas).expect("parar de outro aparelho");
    esperar(&mut cx, &janela, "a tarefa longa em Falhou", |janela| coluna_no_app(janela, &longa.id) == Some(ColunaDaTarefa::Falhou));
    janela.read_with(&cx, |janela, _| assert_eq!(selo_no_app(janela, &longa.id), Some(Selo::Desfecho("parada".into()))));
    assert!(na_tela(&mut cx, "tarefa-falhou-0") && na_tela(&mut cx, "selo-falhou-0"));
    assert_eq!(coluna_no_servidor(&credencial, &longa), ColunaDaTarefa::Falhou);
}

#[gpui::test]
fn o_clique_num_bot_volta_a_conversa_dele_com_o_rascunho_e_o_teclado_no_campo(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
    cx.simulate_input("rascunho");
    let _: Ambiente = enviar_direto(&guardada.credencial(), "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
    esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);

    clicar(&mut cx, "ambiente-0");
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "enviar"));
    // O campo de mensagem não está na tela, e o teclado não fica nele; o rascunho continua lá.
    assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));
    // Um clique numa área vazia do quadro também não devolve o teclado ao campo.
    let coluna = area(&mut cx, "coluna-backlog");
    cx.simulate_click(coluna.center(), gpui::Modifiers::none());
    assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));
    assert_eq!(texto_do_campo(&janela, &mut cx), "rascunho");

    clicar(&mut cx, "bot-0");
    janela.read_with(&cx, |janela, _| assert_eq!(no_quadro(janela), None));
    assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "coluna-backlog"));
    assert!(teclado_no_campo_de_mensagem(&janela, &mut cx));
    assert_eq!(texto_do_campo(&janela, &mut cx), "rascunho");
    cx.simulate_input(" de volta");
    assert_eq!(texto_do_campo(&janela, &mut cx), "rascunho de volta");
}

#[gpui::test]
fn tab_no_quadro_nao_derruba_o_app_nem_leva_o_teclado_ao_cartao_que_nao_esta_na_tela(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
    // O bot selecionado tem um pedido pendente, cujo cartão está na conversa, fora da tela.
    Api::new().enviar_turno(&guardada.credencial(), &bot.id, &PedidoTurno { texto: "!comando ls".into() }).expect("turno");
    esperar(&mut cx, &janela, "o pedido pendente do bot", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
    assert!(!na_tela(&mut cx, "aprovar"));

    // O quadro não tem campo nem botão no percurso: o Tab não tem para onde ir.
    for tecla in ["tab", "tab", "shift-tab", "space", "enter"] {
        cx.simulate_keystrokes(tecla);
    }
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));
    janela.read_with(&cx, |janela, _| {
        assert_eq!(estados_dos_pedidos(janela), [AprovacaoEstado::Pendente], "ninguém decide o que não está vendo");
        assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
    });
    assert!(na_tela(&mut cx, "coluna-backlog"));

    // De volta à conversa, o cartão está lá, e o Tab chega ao botão dele.
    clicar(&mut cx, "bot-0");
    assert!(na_tela(&mut cx, "aprovar"));
    cx.simulate_keystrokes("tab");
    assert!(matches!(botao_com_o_teclado(&janela, &mut cx), Some((_, DecisaoAprovacaoDecisao::Aprovar))));
}

#[gpui::test]
fn ambiente_apagado_em_outro_aparelho_fecha_o_quadro_dele_com_o_aviso(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();

    // Outro ambiente apagado não mexe no quadro aberto.
    let outro: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Outro".into() });
    esperar(&mut cx, &janela, "os dois ambientes na lateral", |janela| ambientes_conhecidos(janela) == 2);
    Api::new().apagar_ambiente(&credencial, &outro.id).expect("apagar o outro");
    esperar(&mut cx, &janela, "só o ambiente aberto na lateral", |janela| ambientes_conhecidos(janela) == 1);
    janela.read_with(&cx, |janela, _| {
        assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
        assert_eq!(aviso_da_sessao(janela), None);
    });
    assert!(na_tela(&mut cx, "coluna-backlog"));

    Api::new().apagar_ambiente(&credencial, &ambiente.id).expect("apagar o aberto");
    esperar(&mut cx, &janela, "de volta à conversa", |janela| no_quadro(janela).is_none());
    janela.read_with(&cx, |janela, _| assert_eq!(aviso_da_sessao(janela).as_deref(), Some(AVISO_DE_AMBIENTE_APAGADO)));
    assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "ambiente-0"));
    // O teclado voltou ao campo de mensagem.
    cx.simulate_input("oi");
    assert_eq!(texto_do_campo(&janela, &mut cx), "oi");
}

#[gpui::test]
fn a_tela_de_motores_e_o_formulario_abrem_por_cima_do_quadro_e_fechar_volta_a_ele(cx: &mut TestAppContext) {
    let (_servidor, _guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let por_cima = |janela: &Janela| {
        let sessao = aberta(janela).expect("sessão");
        (sessao.motores.is_some(), sessao.formulario.is_some(), sessao.ambiente_aberto().map(str::to_owned))
    };
    let aberto = Some(ambiente.id.clone());

    clicar(&mut cx, "motores");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (true, false, aberto.clone())));
    assert!(!na_tela(&mut cx, "coluna-backlog"));
    clicar(&mut cx, "fechar-motores");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, aberto.clone())));
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "enviar"));
    // Fechada a tela, o teclado fica na janela, não no campo de mensagem, que não está na tela.
    assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));

    clicar(&mut cx, "novo-bot");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, true, aberto.clone())));
    assert!(!na_tela(&mut cx, "coluna-backlog"));
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, aberto.clone())));
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "enviar"));
    assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));

    // O clique no ambiente fecha o que estava por cima, como o clique num bot.
    clicar(&mut cx, "motores");
    clicar(&mut cx, "ambiente-0");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, aberto.clone())));
    assert!(na_tela(&mut cx, "coluna-backlog"));
}

#[gpui::test]
fn com_o_quadro_aberto_o_clique_no_aviso_do_sistema_leva_a_conversa_do_bot_que_pediu(cx: &mut TestAppContext) {
    let (_servidor, guardada, _primeiro, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let segundo = criar_bot_pela_api(&guardada, "Vigia");
    esperar(&mut cx, &janela, "segundo bot na lista", |janela| aberta(janela).is_some_and(|sessao| sessao.bots.len() == 2));

    cx.deactivate_window();
    Api::new().enviar_turno(&guardada.credencial(), &segundo.id, &PedidoTurno { texto: "!comando ls".into() }).expect("turno");
    esperar(&mut cx, &janela, "pedido do segundo bot conhecido", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tem_pendente(&segundo.id))
    });
    let avisos = cx.shown_system_notifications();
    assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");

    // O cartão do pedido fica na conversa: o clique no aviso sai do quadro.
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
    esperar(&mut cx, &janela, "a conversa do segundo bot no lugar do quadro", |janela| {
        no_quadro(janela).is_none() && aberta(janela).is_some_and(|sessao| sessao.selecionado.as_deref() == Some(segundo.id.as_str()))
    });
    assert!(na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "coluna-backlog"));
}

// --- Ações e formulários, contra o servidor de verdade ----------------------------------

/// O formulário do quadro que está na área central.
fn formulario(janela: &Janela) -> Option<&FormularioDoQuadro> {
    aberta(janela)?.formulario_do_quadro.as_ref()
}

fn do_ambiente(janela: &Janela) -> Option<&FormularioDeAmbiente> {
    match &formulario(janela)?.qual {
        Qual::Ambiente(formulario) => Some(formulario),
        Qual::Tarefa(_) => None,
    }
}

fn da_tarefa(janela: &Janela) -> Option<&FormularioDeTarefa> {
    match &formulario(janela)?.qual {
        Qual::Tarefa(formulario) => Some(formulario),
        Qual::Ambiente(_) => None,
    }
}

/// A frase que o quadro e os formulários dele mostram depois de um pedido que não deu certo.
fn aviso_do_quadro(janela: &Janela) -> Option<String> {
    aberta(janela).and_then(|sessao| sessao.aviso_do_quadro.as_ref()).map(ToString::to_string)
}

/// O que está no nome do formulário de ambiente, e o aviso que o campo mostra.
fn nome_e_aviso(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> (String, Option<String>) {
    cx.run_until_parked();
    janela.read_with(cx, |janela, cx| {
        let formulario = do_ambiente(janela).expect("formulário de ambiente");
        (formulario.nome.read(cx).texto().to_owned(), formulario.erro(cx))
    })
}

/// O título e a descrição do formulário de tarefa, e os avisos que os campos mostram.
fn textos_e_avisos(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> (String, String, ErrosTarefa) {
    cx.run_until_parked();
    janela.read_with(cx, |janela, cx| {
        let formulario = da_tarefa(janela).expect("formulário de tarefa");
        (formulario.titulo.read(cx).texto().to_owned(), formulario.descricao.read(cx).texto().to_owned(), formulario.erros(cx))
    })
}

/// O bot, o template e a prioridade marcados nas listas do formulário de tarefa.
fn escolhas(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> (String, Option<String>, i64) {
    cx.run_until_parked();
    janela.read_with(cx, |janela, _| {
        let formulario = da_tarefa(janela).expect("formulário de tarefa");
        (formulario.bot_id.clone(), formulario.template_id.clone(), formulario.prioridade)
    })
}

/// O item do bot na lista do formulário de tarefa, que segue a ordem da lateral.
fn item_do_bot(janela: &Entity<Janela>, cx: &mut VisualTestContext, bot: &Bot) -> &'static str {
    cx.run_until_parked();
    let indice =
        janela.read_with(cx, |janela, _| aberta(janela).and_then(|sessao| sessao.bots.iter().position(|outro| outro.id == bot.id)));
    ["tarefa-bot-0", "tarefa-bot-1"][indice.expect("o bot na lista")]
}

fn sem_formulario(janela: &Janela) -> bool {
    formulario(janela).is_none()
}

fn ambientes_no_servidor(credencial: &Credencial) -> Vec<Ambiente> {
    Api::new().listar_ambientes(credencial).expect("ambientes no servidor").ambientes
}

/// As tarefas do ambiente no servidor, com as arquivadas.
fn tarefas_no_servidor(credencial: &Credencial, ambiente: &Ambiente) -> Vec<Tarefa> {
    Api::new().listar_tarefas(credencial, &ambiente.id, true).expect("tarefas no servidor").tarefas
}

fn tarefa_no_servidor(credencial: &Credencial, tarefa: &Tarefa) -> Tarefa {
    Api::new().obter_tarefa(credencial, &tarefa.id).expect("tarefa no servidor")
}

/// Uma tarefa criada por outro aparelho, no Backlog, já conhecida do app.
fn criar_tarefa_pela_api(
    cx: &mut VisualTestContext,
    janela: &Entity<Janela>,
    credencial: &Credencial,
    (ambiente, bot): (&Ambiente, &Bot),
    titulo: &str,
) -> Tarefa {
    let entrada = TarefaEntrada { bot_id: bot.id.clone(), template_id: None, titulo: titulo.into(), descricao: None, prioridade: None };
    let tarefa: Tarefa = enviar_direto(credencial, &format!("/v1/ambientes/{}/tarefas", ambiente.id), &entrada);
    esperar(cx, janela, "a tarefa no Backlog", |janela| coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Backlog));
    tarefa
}

const SEM_NOME: &str = "Informe um nome com até 60 caracteres.";
const SEM_TITULO: &str = "Informe um título com até 120 caracteres.";

#[gpui::test]
fn o_formulario_de_ambiente_cria_renomeia_e_apaga_no_servidor(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
    let credencial = guardada.credencial();
    esperar(&mut cx, &janela, "a foto do quadro, sem ambiente", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta && sessao.quadro.suporte() == Suporte::Sim)
    });

    clicar(&mut cx, "novo-ambiente");
    assert!(na_tela(&mut cx, "salvar-ambiente") && na_tela(&mut cx, "cancelar-ambiente"));
    // Só o ambiente que existe pode ser apagado; e a conversa saiu da área central.
    assert!(!na_tela(&mut cx, "apagar-ambiente") && !na_tela(&mut cx, "enviar"));
    assert_eq!(nome_e_aviso(&janela, &mut cx), (String::new(), None));
    assert!(!na_tela(&mut cx, "aviso-do-nome"));

    // Sem nome, o aviso aparece no campo e nada sai do app.
    clicar(&mut cx, "salvar-ambiente");
    assert_eq!(nome_e_aviso(&janela, &mut cx), (String::new(), Some(SEM_NOME.into())));
    assert!(na_tela(&mut cx, "aviso-do-nome"));
    janela.read_with(&cx, |janela, _| {
        assert!(do_ambiente(janela).is_some_and(|formulario| formulario.pedido.is_none()));
        assert_eq!(aviso_do_quadro(janela), None);
    });
    // Dali em diante o aviso acompanha o campo, sem novo clique: sai quando o nome vale e volta quando deixa de valer.
    cx.simulate_input("Loja");
    assert_eq!(nome_e_aviso(&janela, &mut cx), ("Loja".into(), None));
    assert!(!na_tela(&mut cx, "aviso-do-nome"));
    cx.simulate_keystrokes(&"backspace ".repeat(4));
    assert_eq!(nome_e_aviso(&janela, &mut cx), (String::new(), Some(SEM_NOME.into())));
    assert!(na_tela(&mut cx, "aviso-do-nome"));

    // "Cancelar" fecha sem mandar nada, e o teclado volta ao campo de mensagem.
    cx.simulate_input("Não vai ficar");
    clicar(&mut cx, "cancelar-ambiente");
    janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
    assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "salvar-ambiente"));
    cx.simulate_input("oi");
    assert_eq!(texto_do_campo(&janela, &mut cx), "oi");
    assert!(ambientes_no_servidor(&credencial).is_empty());

    // O formulário abre vazio de novo. O ambiente criado abre o quadro dele, com o nome sem os espaços das pontas.
    clicar(&mut cx, "novo-ambiente");
    assert_eq!(nome_e_aviso(&janela, &mut cx), (String::new(), None));
    cx.simulate_input("  Loja  ");
    clicar(&mut cx, "salvar-ambiente");
    esperar(&mut cx, &janela, "o quadro do ambiente novo", |janela| no_quadro(janela).is_some() && sem_formulario(janela));
    let criados = ambientes_no_servidor(&credencial);
    assert_eq!(criados.iter().map(|ambiente| ambiente.nome.as_str()).collect::<Vec<_>>(), ["Loja"]);
    janela.read_with(&cx, |janela, _| {
        assert_eq!((no_quadro(janela), ambientes_conhecidos(janela)), (Some(criados[0].id.as_str()), 1));
    });
    assert!(na_tela(&mut cx, "coluna-backlog") && na_tela(&mut cx, "ambiente-0") && !na_tela(&mut cx, "ambiente-1"));

    // "Renomear" abre o mesmo formulário com o nome; salvar sem mudar só fecha.
    clicar(&mut cx, "renomear-ambiente");
    assert!(na_tela(&mut cx, "apagar-ambiente") && !na_tela(&mut cx, "coluna-backlog"));
    assert_eq!(nome_e_aviso(&janela, &mut cx), ("Loja".into(), None));
    clicar(&mut cx, "salvar-ambiente");
    janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela) && no_quadro(janela).is_some()));
    assert_eq!(ambientes_no_servidor(&credencial), criados, "nada mudou: nenhum pedido saiu");

    // Enter no nome salva, e a pessoa continua no quadro do ambiente.
    clicar(&mut cx, "renomear-ambiente");
    cx.simulate_keystrokes(&"backspace ".repeat(4));
    cx.simulate_input("Site");
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "o ambiente renomeado", |janela| {
        sem_formulario(janela) && aberta(janela).is_some_and(|sessao| sessao.quadro.ambientes()[0].nome == "Site")
    });
    let renomeados = ambientes_no_servidor(&credencial);
    assert_eq!((renomeados.len(), renomeados[0].id.as_str(), renomeados[0].nome.as_str()), (1, criados[0].id.as_str(), "Site"));
    janela.read_with(&cx, |janela, _| assert_eq!(no_quadro(janela), Some(criados[0].id.as_str())));
    assert!(na_tela(&mut cx, "coluna-backlog"));

    // "Apagar ambiente" apaga no servidor e volta à conversa, sem o aviso de quem foi apagado por outro aparelho.
    clicar(&mut cx, "renomear-ambiente");
    clicar(&mut cx, "apagar-ambiente");
    esperar(&mut cx, &janela, "de volta à conversa, sem o ambiente", |janela| {
        no_quadro(janela).is_none() && sem_formulario(janela) && ambientes_conhecidos(janela) == 0
    });
    assert!(ambientes_no_servidor(&credencial).is_empty());
    // O evento do ambiente apagado já passou quando o de um ambiente novo chega: nem ele trouxe aviso.
    let _: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Outro".into() });
    esperar(&mut cx, &janela, "o ambiente de outro aparelho", |janela| ambientes_conhecidos(janela) == 1);
    janela.read_with(&cx, |janela, _| assert_eq!((aviso_da_sessao(janela), aviso_do_quadro(janela)), (None, None)));
    assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "aviso-da-sessao"));
    cx.simulate_input("!");
    assert_eq!(texto_do_campo(&janela, &mut cx), "oi!");
}

#[gpui::test]
fn apagar_um_ambiente_com_tarefas_vira_frase_e_esc_fecha_o_formulario(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let _tarefa = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Conferir");

    clicar(&mut cx, "renomear-ambiente");
    assert!(!na_tela(&mut cx, "aviso-do-quadro"));
    clicar(&mut cx, "apagar-ambiente");
    esperar(&mut cx, &janela, "a frase da recusa", |janela| aviso_do_quadro(janela).is_some());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(aviso_do_quadro(janela).as_deref(), Some("Só um ambiente sem tarefas pode ser apagado, e as arquivadas também contam."));
        // O formulário fica, pronto para outro pedido, e o quadro continua o do ambiente.
        assert!(do_ambiente(janela).is_some_and(|formulario| formulario.pedido.is_none()));
        assert_eq!((no_quadro(janela), aviso_da_sessao(janela)), (Some(ambiente.id.as_str()), None));
    });
    assert!(na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "apagar-ambiente"));
    assert_eq!(ambientes_no_servidor(&credencial).len(), 1);

    // Esc fecha o formulário e leva a frase junto: de volta às colunas.
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| {
        assert!(sem_formulario(janela));
        assert_eq!((no_quadro(janela), aviso_do_quadro(janela)), (Some(ambiente.id.as_str()), None));
    });
    assert!(na_tela(&mut cx, "coluna-backlog") && na_tela(&mut cx, "tarefa-backlog-0") && !na_tela(&mut cx, "aviso-do-quadro"));
}

#[gpui::test]
fn o_formulario_de_tarefa_avisa_no_campo_e_cria_a_tarefa_com_o_que_foi_marcado_nas_listas(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let segundo = criar_bot_pela_api(&guardada, "Vigia");
    esperar(&mut cx, &janela, "o segundo bot e os templates de fábrica", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.bots.len() == 2 && sessao.quadro.templates().len() == 3)
    });
    let templates: Vec<String> = janela.read_with(&cx, |janela, _| {
        aberta(janela).expect("sessão").quadro.templates().iter().map(|template| template.id.clone()).collect()
    });
    let sem_titulo = ErrosTarefa { titulo: Some(SEM_TITULO.into()), ..ErrosTarefa::default() };

    clicar(&mut cx, "nova-tarefa");
    assert!(na_tela(&mut cx, "salvar-tarefa") && na_tela(&mut cx, "cancelar-tarefa") && !na_tela(&mut cx, "coluna-backlog"));
    // O formulário abre com o bot selecionado na lateral, sem template e na prioridade normal.
    assert_eq!(escolhas(&janela, &mut cx), (bot.id.clone(), None, 1));
    assert_eq!(textos_e_avisos(&janela, &mut cx), (String::new(), String::new(), ErrosTarefa::default()));
    assert!(!na_tela(&mut cx, "aviso-do-titulo"));

    // Sem título, o aviso aparece no campo e nada sai do app.
    clicar(&mut cx, "salvar-tarefa");
    assert_eq!(textos_e_avisos(&janela, &mut cx).2, sem_titulo);
    assert!(na_tela(&mut cx, "aviso-do-titulo") && !na_tela(&mut cx, "aviso-da-descricao") && !na_tela(&mut cx, "aviso-do-bot"));
    janela.read_with(&cx, |janela, _| {
        assert!(da_tarefa(janela).is_some_and(|formulario| !formulario.ocupado));
        assert_eq!(aviso_do_quadro(janela), None);
    });
    assert!(tarefas_no_servidor(&credencial, &ambiente).is_empty());
    // Dali em diante o aviso acompanha o campo, sem novo clique.
    cx.simulate_input("Conferir");
    assert_eq!(textos_e_avisos(&janela, &mut cx), ("Conferir".into(), String::new(), ErrosTarefa::default()));
    assert!(!na_tela(&mut cx, "aviso-do-titulo"));
    cx.simulate_keystrokes(&"backspace ".repeat(8));
    assert_eq!(textos_e_avisos(&janela, &mut cx), (String::new(), String::new(), sem_titulo));
    assert!(na_tela(&mut cx, "aviso-do-titulo"));

    // Tab leva à descrição, onde Enter quebra a linha em vez de salvar; Shift+Tab volta ao título.
    cx.simulate_input("Conferir o estoque");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("linha um");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("linha dois");
    cx.simulate_keystrokes("shift-tab");
    cx.simulate_input("!");
    assert_eq!(textos_e_avisos(&janela, &mut cx), ("Conferir o estoque!".into(), "linha um\nlinha dois".into(), ErrosTarefa::default()));
    assert!(tarefas_no_servidor(&credencial, &ambiente).is_empty());

    // As listas: os dois bots, o "Sem template" e os três templates, as quatro prioridades.
    for item in [
        "tarefa-bot-0",
        "tarefa-bot-1",
        "tarefa-template-0",
        "tarefa-template-1",
        "tarefa-template-2",
        "tarefa-template-3",
        "tarefa-prioridade-0",
        "tarefa-prioridade-1",
        "tarefa-prioridade-2",
        "tarefa-prioridade-3",
    ] {
        assert!(na_tela(&mut cx, item), "falta na lista: {item}");
    }
    assert!(!na_tela(&mut cx, "tarefa-bot-2") && !na_tela(&mut cx, "tarefa-template-4") && !na_tela(&mut cx, "tarefa-prioridade-4"));
    assert!(!na_tela(&mut cx, "tarefa-sem-bot") && !na_tela(&mut cx, "tarefa-bot-travado"));
    let (do_primeiro, do_segundo) = (item_do_bot(&janela, &mut cx, &bot), item_do_bot(&janela, &mut cx, &segundo));
    for (item, escolhido) in [(do_segundo, &segundo), (do_primeiro, &bot), (do_segundo, &segundo)] {
        clicar(&mut cx, item);
        assert_eq!(escolhas(&janela, &mut cx).0, escolhido.id);
    }
    for (item, template) in
        [("tarefa-template-1", Some(0)), ("tarefa-template-3", Some(2)), ("tarefa-template-0", None), ("tarefa-template-2", Some(1))]
    {
        clicar(&mut cx, item);
        assert_eq!(escolhas(&janela, &mut cx).1, template.map(|indice: usize| templates[indice].clone()));
    }
    for (item, prioridade) in
        [("tarefa-prioridade-0", 0), ("tarefa-prioridade-1", 1), ("tarefa-prioridade-2", 2), ("tarefa-prioridade-3", 3)]
    {
        clicar(&mut cx, item);
        assert_eq!(escolhas(&janela, &mut cx).2, prioridade);
    }

    clicar(&mut cx, "salvar-tarefa");
    esperar(&mut cx, &janela, "a tarefa criada, no Backlog", |janela| {
        sem_formulario(janela)
            && aberta(janela).is_some_and(|sessao| sessao.quadro.da_coluna(&ambiente.id, ColunaDaTarefa::Backlog).len() == 1)
    });
    let criadas = tarefas_no_servidor(&credencial, &ambiente);
    assert_eq!(criadas.len(), 1);
    let criada = &criadas[0];
    assert_eq!((criada.titulo.as_str(), criada.descricao.as_str()), ("Conferir o estoque!", "linha um\nlinha dois"));
    assert_eq!((criada.bot_id.as_str(), criada.template_id.as_deref()), (segundo.id.as_str(), Some(templates[1].as_str())));
    assert_eq!((criada.prioridade, criada.coluna, criada.tentativas), (3, ColunaDaTarefa::Backlog, 0));
    janela.read_with(&cx, |janela, _| assert_eq!(coluna_no_app(janela, &criada.id), Some(ColunaDaTarefa::Backlog)));
    assert!(na_tela(&mut cx, "tarefa-backlog-0") && na_tela(&mut cx, "acao-backlog-0") && !na_tela(&mut cx, "salvar-tarefa"));

    // "Cancelar" fecha sem mandar nada.
    clicar(&mut cx, "nova-tarefa");
    cx.simulate_input("Não vai ficar");
    clicar(&mut cx, "cancelar-tarefa");
    janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
    assert!(na_tela(&mut cx, "coluna-backlog"));
    assert_eq!(tarefas_no_servidor(&credencial, &ambiente), criadas);

    // O formulário abre limpo de novo, e Enter no título salva, com o que as listas tinham de padrão.
    clicar(&mut cx, "nova-tarefa");
    assert_eq!(escolhas(&janela, &mut cx), (bot.id.clone(), None, 1));
    assert_eq!(textos_e_avisos(&janela, &mut cx), (String::new(), String::new(), ErrosTarefa::default()));
    cx.simulate_input("Pelo teclado");
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "a segunda tarefa criada", |janela| {
        sem_formulario(janela)
            && aberta(janela).is_some_and(|sessao| sessao.quadro.da_coluna(&ambiente.id, ColunaDaTarefa::Backlog).len() == 2)
    });
    let todas = tarefas_no_servidor(&credencial, &ambiente);
    let pelo_teclado = todas.iter().find(|tarefa| tarefa.titulo == "Pelo teclado").expect("a tarefa criada pelo teclado");
    assert_eq!(todas.len(), 2);
    assert_eq!((pelo_teclado.bot_id.as_str(), pelo_teclado.template_id.as_deref()), (bot.id.as_str(), None));
    assert_eq!((pelo_teclado.descricao.as_str(), pelo_teclado.prioridade), ("", 1));
}

#[gpui::test]
fn o_titulo_com_emojis_para_no_limite_contado_em_caracteres_e_o_servidor_guarda_todos(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    clicar(&mut cx, "nova-tarefa");
    // Cada foguete ocupa duas unidades no texto e conta um caractere, como no contrato: cabem 120, e o 121º não entra.
    for _ in 0..=limites::TITULO_TAREFA {
        cx.simulate_input("🚀");
    }
    let no_limite = "🚀".repeat(limites::TITULO_TAREFA);
    assert_eq!(textos_e_avisos(&janela, &mut cx), (no_limite.clone(), String::new(), ErrosTarefa::default()));

    clicar(&mut cx, "salvar-tarefa");
    esperar(&mut cx, &janela, "a tarefa criada", sem_formulario);
    let criadas = tarefas_no_servidor(&credencial, &ambiente);
    assert_eq!(criadas.iter().map(|tarefa| tarefa.titulo.as_str()).collect::<Vec<_>>(), [no_limite.as_str()]);
    janela.read_with(&cx, |janela, _| assert_eq!(aviso_do_quadro(janela), None));
}

#[gpui::test]
fn o_botao_do_cartao_de_cada_coluna_muda_a_tarefa_no_servidor(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let no_servidor = |tarefa: &Tarefa| tarefa_no_servidor(&credencial, tarefa);

    // Backlog, "Pôr na fila": com o bot livre, a tarefa começa na hora e para no pedido de aprovação.
    let primeira = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "!comando ls -la");
    assert!(na_tela(&mut cx, "acao-backlog-0") && !na_tela(&mut cx, "acao-rodando-0"));
    clicar(&mut cx, "acao-backlog-0");
    esperar_fora(&mut cx, "a primeira tarefa rodando, no servidor", || no_servidor(&primeira).coluna == ColunaDaTarefa::Rodando);
    esperar(&mut cx, &janela, "a primeira tarefa à espera da pessoa", |janela| {
        selo_no_app(janela, &primeira.id) == Some(Selo::EsperaAprovacao)
            && aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(&primeira.id))
    });
    assert!(na_tela(&mut cx, "acao-rodando-0") && !na_tela(&mut cx, "acao-backlog-0"));

    // Com o bot ocupado, a segunda tarefa posta na fila espera em Pronta.
    let segunda = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Segunda");
    clicar(&mut cx, "acao-backlog-0");
    esperar_fora(&mut cx, "a segunda tarefa na fila, no servidor", || no_servidor(&segunda).coluna == ColunaDaTarefa::Pronta);
    esperar(&mut cx, &janela, "a segunda tarefa em Pronta", |janela| coluna_no_app(janela, &segunda.id) == Some(ColunaDaTarefa::Pronta));

    // Pronta, "Tirar da fila": de volta ao Backlog.
    clicar(&mut cx, "acao-pronta-0");
    esperar_fora(&mut cx, "a segunda tarefa fora da fila, no servidor", || no_servidor(&segunda).coluna == ColunaDaTarefa::Backlog);
    esperar(&mut cx, &janela, "a segunda tarefa no Backlog", |janela| coluna_no_app(janela, &segunda.id) == Some(ColunaDaTarefa::Backlog));
    assert!(!na_tela(&mut cx, "acao-pronta-0"));

    // Rodando, "Parar": a tarefa vai a Falhou, com o desfecho.
    clicar(&mut cx, "acao-rodando-0");
    esperar_fora(&mut cx, "a primeira tarefa parada, no servidor", || no_servidor(&primeira).coluna == ColunaDaTarefa::Falhou);
    esperar(&mut cx, &janela, "a primeira tarefa em Falhou", |janela| coluna_no_app(janela, &primeira.id) == Some(ColunaDaTarefa::Falhou));
    janela.read_with(&cx, |janela, _| {
        let sessao = aberta(janela).expect("sessão");
        assert_eq!(selo_no_app(janela, &primeira.id), Some(Selo::Desfecho("parada".into())));
        assert!(!sessao.quadro.parando(&primeira.id) && !sessao.quadro.em_curso(&primeira.id));
        assert_eq!(aviso_do_quadro(janela), None);
    });

    // Falhou, "Mandar de novo": outra tentativa, que outro aparelho aprova até o fim.
    clicar(&mut cx, "acao-falhou-0");
    esperar_fora(&mut cx, "a segunda tentativa, no servidor", || no_servidor(&primeira).tentativas == 2);
    esperar_fora(&mut cx, "a primeira tarefa concluída, no servidor", || {
        for pedido in Api::new().listar_aprovacoes(&credencial).expect("pedidos pendentes").aprovacoes {
            // O pedido pode ter sido resolvido entre a lista e a decisão.
            let _ = Api::new().decidir_aprovacao(&credencial, &pedido.id, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Aprovar });
        }
        no_servidor(&primeira).coluna == ColunaDaTarefa::Concluida
    });
    esperar(&mut cx, &janela, "a primeira tarefa em Concluída", |janela| {
        coluna_no_app(janela, &primeira.id) == Some(ColunaDaTarefa::Concluida)
    });

    // Concluída, "Arquivar": a tarefa sai do quadro e fica arquivada no servidor.
    clicar(&mut cx, "acao-concluida-0");
    esperar_fora(&mut cx, "a primeira tarefa arquivada, no servidor", || no_servidor(&primeira).arquivada_em.is_some());
    esperar(&mut cx, &janela, "a primeira tarefa fora do quadro", |janela| coluna_no_app(janela, &primeira.id).is_none());
    assert!(!na_tela(&mut cx, "tarefa-concluida-0") && !na_tela(&mut cx, "acao-concluida-0"));
    // A outra tarefa ficou onde a pessoa a deixou.
    assert_eq!(no_servidor(&segunda).coluna, ColunaDaTarefa::Backlog);
    assert!(na_tela(&mut cx, "acao-backlog-0"));
}

#[gpui::test]
fn a_edicao_manda_so_o_que_mudou_e_o_bot_da_tarefa_que_ja_rodou_fica_travado(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let segundo = criar_bot_pela_api(&guardada, "Vigia");
    esperar(&mut cx, &janela, "o segundo bot na lista", |janela| aberta(janela).is_some_and(|sessao| sessao.bots.len() == 2));
    let nova = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Conferir");
    // O cartão não tem botão de editar: quem edita é a tarefa aberta. O caminho é o que o
    // botão dela chama.
    let editar = |cx: &mut VisualTestContext, tarefa: &Tarefa| {
        janela.update(cx, |janela, cx| janela.agir_na_tarefa(&tarefa.id, Acao::Editar, cx));
        cx.run_until_parked();
    };

    editar(&mut cx, &nova);
    assert!(na_tela(&mut cx, "salvar-tarefa") && na_tela(&mut cx, "tarefa-bot-0") && na_tela(&mut cx, "tarefa-bot-1"));
    assert!(!na_tela(&mut cx, "tarefa-bot-travado"));
    assert_eq!(textos_e_avisos(&janela, &mut cx), ("Conferir".into(), String::new(), ErrosTarefa::default()));
    assert_eq!(escolhas(&janela, &mut cx), (bot.id.clone(), None, 1));
    // Salvar sem mudar nada só fecha.
    clicar(&mut cx, "salvar-tarefa");
    janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
    assert_eq!(tarefa_no_servidor(&credencial, &nova), nova, "nada mudou: nenhum pedido saiu");

    // O teclado cai no fim do título; o bot e a prioridade vêm das listas.
    editar(&mut cx, &nova);
    cx.simulate_input(" o estoque");
    let do_segundo = item_do_bot(&janela, &mut cx, &segundo);
    clicar(&mut cx, do_segundo);
    clicar(&mut cx, "tarefa-prioridade-2");
    clicar(&mut cx, "salvar-tarefa");
    esperar(&mut cx, &janela, "a tarefa editada", |janela| {
        sem_formulario(janela)
            && aberta(janela).and_then(|sessao| sessao.quadro.tarefa(&nova.id)).is_some_and(|tarefa| tarefa.titulo == "Conferir o estoque")
    });
    let editada = tarefa_no_servidor(&credencial, &nova);
    assert_eq!((editada.titulo.as_str(), editada.bot_id.as_str(), editada.prioridade), ("Conferir o estoque", segundo.id.as_str(), 2));
    assert_eq!((editada.descricao.as_str(), editada.template_id.as_deref(), editada.coluna), ("", None, ColunaDaTarefa::Backlog));
    janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(&nova.id))));

    // A tarefa que está rodando não se edita: o formulário nem abre.
    let rodou = por_tarefa_na_fila(&credencial, &ambiente, &bot, "!comando ls -la", None);
    esperar(&mut cx, &janela, "a tarefa rodando", |janela| coluna_no_app(janela, &rodou.id) == Some(ColunaDaTarefa::Rodando));
    editar(&mut cx, &rodou);
    janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));

    // Parada, ela já rodou uma vez: o formulário mostra o bot sem lista, e ele não muda.
    Api::new().parar_tarefa(&credencial, &rodou.id, rodou.tentativas).expect("parar de outro aparelho");
    esperar(&mut cx, &janela, "a tarefa em Falhou", |janela| coluna_no_app(janela, &rodou.id) == Some(ColunaDaTarefa::Falhou));
    editar(&mut cx, &rodou);
    assert!(na_tela(&mut cx, "tarefa-bot-travado") && !na_tela(&mut cx, "tarefa-bot-0") && !na_tela(&mut cx, "tarefa-bot-1"));
    janela.update(&mut cx, |janela, cx| janela.escolher_bot_da_tarefa(&segundo.id, cx));
    assert_eq!(escolhas(&janela, &mut cx).0, bot.id);
    cx.simulate_input(" de novo");
    clicar(&mut cx, "salvar-tarefa");
    esperar(&mut cx, &janela, "a tarefa que falhou, editada", |janela| {
        sem_formulario(janela)
            && aberta(janela)
                .and_then(|sessao| sessao.quadro.tarefa(&rodou.id))
                .is_some_and(|tarefa| tarefa.titulo == "!comando ls -la de novo")
    });
    let depois = tarefa_no_servidor(&credencial, &rodou);
    assert_eq!((depois.titulo.as_str(), depois.bot_id.as_str()), ("!comando ls -la de novo", bot.id.as_str()));
    assert_eq!((depois.coluna, depois.tentativas), (ColunaDaTarefa::Falhou, 1));
}

#[gpui::test]
fn esc_fecha_uma_camada_de_cada_vez_e_tab_passa_pelos_campos_do_formulario(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let por_cima = |janela: &Janela| {
        let sessao = aberta(janela).expect("sessão");
        (sessao.motores.is_some(), sessao.formulario.is_some(), sessao.formulario_do_quadro.is_some())
    };
    // O bot selecionado tem um pedido pendente: o cartão dele fica na conversa, fora do percurso do Tab do formulário.
    Api::new().enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: "!comando ls".into() }).expect("turno");
    esperar(&mut cx, &janela, "o pedido pendente do bot", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);

    // O teclado cai no título; Tab vai à descrição e volta ao título, e Shift+Tab faz o caminho contrário.
    clicar(&mut cx, "nova-tarefa");
    cx.simulate_input("a");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("b");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("c");
    cx.simulate_keystrokes("shift-tab");
    cx.simulate_input("d");
    assert_eq!(textos_e_avisos(&janela, &mut cx), ("ac".into(), "bd".into(), ErrosTarefa::default()));
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);

    // A tela "Motores" abre por cima do formulário; Esc a fecha, e o teclado volta ao título.
    clicar(&mut cx, "motores");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (true, false, true)));
    assert!(!na_tela(&mut cx, "salvar-tarefa"));
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, true)));
    assert!(na_tela(&mut cx, "salvar-tarefa"));
    cx.simulate_input("e");
    assert_eq!(textos_e_avisos(&janela, &mut cx).0, "ace");

    // O formulário de bot também: Esc fecha só ele.
    clicar(&mut cx, "novo-bot");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, true, true)));
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, true)));
    cx.simulate_input("f");
    assert_eq!(textos_e_avisos(&janela, &mut cx), ("acef".into(), "bd".into(), ErrosTarefa::default()));

    // Esc no formulário do quadro volta às colunas, sem salvar, com o teclado na janela.
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| {
        assert_eq!(por_cima(janela), (false, false, false));
        assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
    });
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "salvar-tarefa"));
    assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));
    assert!(tarefas_no_servidor(&credencial, &ambiente).is_empty());

    // O clique num bot fecha o formulário do quadro e volta à conversa dele.
    clicar(&mut cx, "renomear-ambiente");
    assert!(na_tela(&mut cx, "salvar-ambiente"));
    clicar(&mut cx, "bot-0");
    janela.read_with(&cx, |janela, _| {
        assert_eq!(por_cima(janela), (false, false, false));
        assert_eq!(no_quadro(janela), None);
    });
    // O cartão do pedido está na conversa, e o teclado, no campo de mensagem.
    assert!(na_tela(&mut cx, "aprovar") && teclado_no_campo_de_mensagem(&janela, &mut cx));

    // Aberto da conversa, o formulário de ambiente fecha com Esc de volta ao campo de mensagem.
    clicar(&mut cx, "novo-ambiente");
    assert!(na_tela(&mut cx, "salvar-ambiente") && !na_tela(&mut cx, "aprovar") && !teclado_no_campo_de_mensagem(&janela, &mut cx));
    // Daqui o cartão do pedido também não está na tela: o Tab não sai do nome para os botões dele.
    cx.simulate_input("x");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("y");
    assert_eq!(nome_e_aviso(&janela, &mut cx).0, "xy");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    // E o teclado volta ao nome, não ao campo de mensagem, quando a tela "Motores" fecha por cima dele.
    clicar(&mut cx, "motores");
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, true)));
    assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));
    cx.simulate_input("z");
    assert_eq!(nome_e_aviso(&janela, &mut cx).0, "xyz");
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, false)));
    assert!(na_tela(&mut cx, "aprovar") && teclado_no_campo_de_mensagem(&janela, &mut cx));

    // O clique num ambiente fecha o formulário e abre o quadro dele.
    clicar(&mut cx, "novo-ambiente");
    clicar(&mut cx, "ambiente-0");
    janela.read_with(&cx, |janela, _| {
        assert_eq!(por_cima(janela), (false, false, false));
        assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
    });

    // Abrir um formulário do quadro tira da frente a tela "Motores" e o formulário de bot.
    clicar(&mut cx, "motores");
    clicar(&mut cx, "novo-ambiente");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, true)));
    assert!(na_tela(&mut cx, "salvar-ambiente"));
    clicar(&mut cx, "novo-bot");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, true, true)));
    assert!(!na_tela(&mut cx, "salvar-ambiente"));
    clicar(&mut cx, "novo-ambiente");
    janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, true)));
    assert!(na_tela(&mut cx, "salvar-ambiente"));
    cx.simulate_keystrokes("escape");

    // Ninguém decidiu o pedido nem criou nada no meio do caminho.
    janela.read_with(&cx, |janela, _| {
        assert!(aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tem_pendente(&bot.id) && sessao.decidindo.is_empty()));
    });
    assert_eq!(ambientes_no_servidor(&credencial).len(), 1);
}

#[gpui::test]
fn sem_bot_nenhum_o_formulario_de_tarefa_manda_criar_um_bot_e_nao_salva(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let servidor = ServidorDeTeste::subir();
    let guardada = parear_pela_api(&servidor, "Computador de teste");
    let credencial = guardada.credencial();
    let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
    esperar(&mut cx, &janela, "sessão conectada, com a foto do quadro", |janela| {
        aberta(janela).is_some_and(|sessao| {
            sessao.conexao == Some(Conexao::Conectada) && sessao.carga_do_quadro == Carga::Pronta && sessao.quadro.suporte() == Suporte::Sim
        })
    });

    // O ambiente se cria sem bot nenhum.
    clicar(&mut cx, "novo-ambiente");
    cx.simulate_input("Loja");
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "o quadro do ambiente novo", |janela| no_quadro(janela).is_some() && sem_formulario(janela));
    let ambiente = ambientes_no_servidor(&credencial).remove(0);

    clicar(&mut cx, "nova-tarefa");
    assert!(na_tela(&mut cx, "tarefa-sem-bot") && !na_tela(&mut cx, "tarefa-bot-0") && !na_tela(&mut cx, "tarefa-bot-travado"));
    cx.simulate_input("Conferir");
    clicar(&mut cx, "salvar-tarefa");
    let sem_bot = ErrosTarefa { bot: Some("Escolha um bot da lista.".into()), ..ErrosTarefa::default() };
    assert_eq!(textos_e_avisos(&janela, &mut cx), ("Conferir".into(), String::new(), sem_bot));
    janela.read_with(&cx, |janela, _| assert!(da_tarefa(janela).is_some_and(|formulario| !formulario.ocupado)));
    // A frase da lista já diz o que fazer: o aviso do campo não a repete.
    assert!(na_tela(&mut cx, "salvar-tarefa") && na_tela(&mut cx, "tarefa-sem-bot") && !na_tela(&mut cx, "aviso-do-bot"));
    assert!(tarefas_no_servidor(&credencial, &ambiente).is_empty());

    // O bot que outro aparelho cria entra na lista do formulário aberto, com o aviso de que falta escolher.
    let bot = criar_bot_pela_api(&guardada, "Scout");
    esperar(&mut cx, &janela, "o bot na lista", |janela| aberta(janela).is_some_and(|sessao| sessao.bots.len() == 1));
    assert!(na_tela(&mut cx, "tarefa-bot-0") && na_tela(&mut cx, "aviso-do-bot") && !na_tela(&mut cx, "tarefa-sem-bot"));
    clicar(&mut cx, "tarefa-bot-0");
    assert_eq!(textos_e_avisos(&janela, &mut cx), ("Conferir".into(), String::new(), ErrosTarefa::default()));
    assert!(!na_tela(&mut cx, "aviso-do-bot"));
    clicar(&mut cx, "salvar-tarefa");
    esperar(&mut cx, &janela, "a tarefa criada", sem_formulario);
    let criadas = tarefas_no_servidor(&credencial, &ambiente);
    assert_eq!(criadas.len(), 1);
    assert_eq!((criadas[0].titulo.as_str(), criadas[0].bot_id.as_str()), ("Conferir", bot.id.as_str()));
}

#[gpui::test]
fn sem_bot_selecionado_o_aviso_do_ambiente_apagado_em_outro_aparelho_tambem_aparece(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let servidor = ServidorDeTeste::subir();
    let guardada = parear_pela_api(&servidor, "Computador de teste");
    let credencial = guardada.credencial();
    let ambiente: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
    let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
    esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);
    clicar(&mut cx, "ambiente-0");
    janela.read_with(&cx, |janela, _| {
        assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
        assert!(aberta(janela).is_some_and(|sessao| sessao.selecionado.is_none() && sessao.bots.is_empty()));
    });
    assert!(!na_tela(&mut cx, "aviso-da-sessao"));

    Api::new().apagar_ambiente(&credencial, &ambiente.id).expect("apagar de outro aparelho");
    esperar(&mut cx, &janela, "de volta à área da conversa", |janela| no_quadro(janela).is_none());
    janela.read_with(&cx, |janela, _| assert_eq!(aviso_da_sessao(janela).as_deref(), Some(AVISO_DE_AMBIENTE_APAGADO)));
    // Sem bot não há conversa, mas a pessoa fica sabendo por que o quadro sumiu.
    assert!(na_tela(&mut cx, "aviso-da-sessao") && !na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "coluna-backlog"));
}

#[gpui::test]
fn o_clique_no_aviso_do_sistema_fecha_o_formulario_do_quadro_e_leva_a_conversa(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
    clicar(&mut cx, "nova-tarefa");
    cx.simulate_input("Não vai ficar");

    cx.deactivate_window();
    Api::new().enviar_turno(&guardada.credencial(), &bot.id, &PedidoTurno { texto: "!comando ls".into() }).expect("turno");
    esperar(&mut cx, &janela, "pedido do bot conhecido", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tem_pendente(&bot.id))
    });
    let avisos = cx.shown_system_notifications();
    assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");

    // O cartão do pedido fica na conversa: o clique no aviso tira o formulário e o quadro da frente.
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
    esperar(&mut cx, &janela, "a conversa do bot no lugar do formulário", |janela| no_quadro(janela).is_none() && sem_formulario(janela));
    assert!(na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "salvar-tarefa") && !na_tela(&mut cx, "coluna-backlog"));
}

// --- Contra o servidor de mentira ------------------------------------------------------

const AMBIENTE_UM: &str = "ambienteambient1";
const AMBIENTE_DOIS: &str = "ambienteambient2";
const BOT_DE_MENTIRA: &str = "botbotbotbotbot1";
const NAO_ENCONTRADO: &str = r#"{"erro":"nao_encontrado"}"#;

fn ambiente_de_mentira(id: &str, nome: &str) -> String {
    format!(r#"{{"id":"{id}","nome":"{nome}","criadoEm":1,"atualizadoEm":1}}"#)
}

/// Uma tarefa do primeiro ambiente.
fn tarefa_de_mentira(id: &str, coluna: &str) -> String {
    format!(
        r#"{{"id":"{id}","ambienteId":"{AMBIENTE_UM}","botId":"{BOT_DE_MENTIRA}","templateId":null,"titulo":"Conferir","descricao":"","prioridade":1,"coluna":"{coluna}","desfecho":null,"tentativas":1,"prontaEm":null,"arquivadaEm":null,"criadaEm":1,"atualizadaEm":1}}"#
    )
}

/// O fluxo de eventos que abre e fica aberto, sem contar nada.
fn fluxo_parado() -> RespostaFalsa {
    RespostaFalsa::fluxo("id: p-1\nevent: ping\ndata: \n\n").segurando(Duration::from_secs(30))
}

/// Um servidor com um bot, em que o fluxo de eventos é o que `fluxo` disser e as rotas da foto
/// do quadro respondem o que `quadro` disser, pelo caminho do pedido.
fn servidor_com_quadro(
    fluxo: impl Fn() -> RespostaFalsa + Send + Sync + 'static,
    quadro: impl Fn(&str) -> RespostaFalsa + Send + Sync + 'static,
) -> ServidorFalso {
    servidor_com_pedidos(fluxo, quadro, |_, _| None)
}

/// O mesmo servidor, em que os pedidos que mudam o quadro, os que não são `GET`, respondem o
/// que `pedidos` disser, pelo método e pelo caminho; com `None`, o pedido segue para as rotas de sempre.
fn servidor_com_pedidos(
    fluxo: impl Fn() -> RespostaFalsa + Send + Sync + 'static,
    quadro: impl Fn(&str) -> RespostaFalsa + Send + Sync + 'static,
    pedidos: impl Fn(&str, &str) -> Option<RespostaFalsa> + Send + Sync + 'static,
) -> ServidorFalso {
    servidor_com_rotas(fluxo, quadro, move |metodo, caminho| if metodo == "GET" { None } else { pedidos(metodo, caminho) })
}

/// O mesmo servidor, em que qualquer pedido, também os `GET`, responde o que `rotas` disser,
/// pelo método e pelo caminho, com a consulta; com `None`, o pedido segue para as rotas de sempre.
fn servidor_com_rotas(
    fluxo: impl Fn() -> RespostaFalsa + Send + Sync + 'static,
    quadro: impl Fn(&str) -> RespostaFalsa + Send + Sync + 'static,
    rotas: impl Fn(&str, &str) -> Option<RespostaFalsa> + Send + Sync + 'static,
) -> ServidorFalso {
    ServidorFalso::subir(move |_, recebido| {
        let mut partes = recebido.linha.split(' ');
        let (metodo, caminho) = (partes.next().unwrap_or_default(), partes.next().unwrap_or_default());
        if let Some(resposta) = rotas(metodo, caminho) {
            return resposta;
        }
        if caminho.starts_with("/v1/eventos") {
            fluxo()
        } else if caminho.starts_with("/v1/ambientes") || caminho == "/v1/templates" || caminho == "/v1/esteira" {
            quadro(caminho)
        } else if caminho == "/v1/aprovacoes" {
            RespostaFalsa::json(200, r#"{"aprovacoes":[]}"#)
        } else if caminho.contains("/mensagens") {
            RespostaFalsa::json(200, r#"{"mensagens":[],"temMais":false}"#)
        } else if caminho == "/v1/bots" {
            RespostaFalsa::json(
                200,
                &format!(
                    r#"{{"bots":[{{"id":"{BOT_DE_MENTIRA}","nome":"Scout","instrucoes":"","modelo":null,"motor":"claude-code","esforco":null,"criadoEm":1,"atualizadoEm":1,"turnoAtivo":false}}]}}"#
                ),
            )
        } else {
            RespostaFalsa::json(404, NAO_ENCONTRADO)
        }
    })
}

/// A resposta de uma rota da foto: os ambientes, as tarefas do primeiro deles e a esteira.
fn foto_de_mentira(caminho: &str, ambientes: &[String], tarefas: &[String], andando: bool) -> RespostaFalsa {
    let corpo = if caminho == "/v1/ambientes" {
        format!(r#"{{"ambientes":[{}]}}"#, ambientes.join(","))
    } else if caminho == format!("/v1/ambientes/{AMBIENTE_UM}/tarefas") {
        format!(r#"{{"tarefas":[{}]}}"#, tarefas.join(","))
    } else if caminho.ends_with("/tarefas") {
        r#"{"tarefas":[]}"#.to_owned()
    } else if caminho == "/v1/templates" {
        r#"{"templates":[]}"#.to_owned()
    } else {
        format!(r#"{{"andando":{andando}}}"#)
    };
    RespostaFalsa::json(200, &corpo)
}

#[gpui::test]
fn servidor_anterior_ao_quadro_mostra_a_frase_sem_lista_e_sem_nova_busca(cx: &mut TestAppContext) {
    let fotos = Arc::new(AtomicUsize::new(0));
    let do_servidor = fotos.clone();
    let falso = servidor_com_quadro(fluxo_parado, move |_| {
        do_servidor.fetch_add(1, Ordering::SeqCst);
        RespostaFalsa::json(404, NAO_ENCONTRADO)
    });
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    let contadas = fotos.clone();
    // A busca da abertura e a do primeiro contato do fluxo de eventos.
    esperar(&mut cx, &janela, "as duas buscas respondidas pelo servidor anterior", move |janela| {
        aberta(janela).is_some_and(|sessao| sessao.quadro.suporte() == Suporte::ServidorAnterior) && contadas.load(Ordering::SeqCst) == 2
    });
    assert!(na_tela(&mut cx, "ambientes-servidor-anterior"));
    assert!(!na_tela(&mut cx, "ambiente-0") && !na_tela(&mut cx, "ambientes-sem-lista"));
    assert!(!na_tela(&mut cx, "buscar-quadro-de-novo"), "buscar de novo não muda nada: é o servidor que precisa ser atualizado");
    janela.read_with(&cx, |janela, _| {
        let sessao = aberta(janela).expect("o 404 do servidor não é recusa do token: a sessão continua");
        assert_eq!((sessao.carga_do_quadro, sessao._espera_do_quadro.is_some()), (Carga::Pronta, false));
        assert_eq!(sessao.aviso, None);
    });
    // Só a lista de ambientes foi pedida: o resto da foto nem sai.
    assert_eq!(fotos.load(Ordering::SeqCst), 2);
    // O resto do app segue como antes.
    assert!(na_tela(&mut cx, "enviar"));
}

/// Um servidor em que as primeiras `quedas` buscas da lista de ambientes caem no caminho e as
/// seguintes trazem um ambiente. Devolve também quantas buscas chegaram.
fn servidor_com_a_foto_caindo(quedas: usize) -> (ServidorFalso, Arc<AtomicUsize>) {
    let buscas = Arc::new(AtomicUsize::new(0));
    let do_servidor = buscas.clone();
    let falso = servidor_com_quadro(fluxo_parado, move |caminho| {
        if caminho == "/v1/ambientes" && do_servidor.fetch_add(1, Ordering::SeqCst) < quedas {
            return RespostaFalsa::html(502);
        }
        foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true)
    });
    (falso, buscas)
}

/// Abre a janela no servidor falso e espera as duas primeiras buscas da foto caírem: a da
/// abertura e a do primeiro contato do fluxo de eventos, com a nova tentativa marcada.
fn abrir_com_duas_fotos_caidas(
    falso: &ServidorFalso,
    buscas: &Arc<AtomicUsize>,
    cx: &mut TestAppContext,
) -> (Entity<Janela>, VisualTestContext) {
    cx.executor().allow_parking();
    let guardada = Sessao { servidor: falso.base.clone(), ..sessao_sem_servidor() };
    let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
    let contadas = buscas.clone();
    esperar(&mut cx, &janela, "as duas buscas caídas, com a nova tentativa marcada", move |janela| {
        aberta(janela).is_some_and(|sessao| {
            sessao.conexao == Some(Conexao::Conectada)
                && sessao.carga_do_quadro == Carga::Falhou
                && sessao._espera_do_quadro.is_some()
                && contadas.load(Ordering::SeqCst) == 2
        })
    });
    assert!(na_tela(&mut cx, "ambientes-sem-lista") && na_tela(&mut cx, "buscar-quadro-de-novo"));
    assert!(!na_tela(&mut cx, "ambiente-0"));
    (janela, cx)
}

fn com_o_ambiente_na_lateral(janela: &Janela) -> bool {
    aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta) && ambientes_conhecidos(janela) == 1
}

#[gpui::test]
fn buscar_de_novo_traz_os_ambientes_na_hora_depois_de_a_foto_cair(cx: &mut TestAppContext) {
    let (falso, buscas) = servidor_com_a_foto_caindo(2);
    let (janela, mut cx) = abrir_com_duas_fotos_caidas(&falso, &buscas, cx);

    // Sem o relógio andar: o botão pede a foto na hora.
    clicar(&mut cx, "buscar-quadro-de-novo");
    esperar(&mut cx, &janela, "o ambiente na lateral", com_o_ambiente_na_lateral);
    assert!(na_tela(&mut cx, "ambiente-0"));
    assert!(!na_tela(&mut cx, "ambientes-sem-lista") && !na_tela(&mut cx, "buscar-quadro-de-novo"));
    assert_eq!(buscas.load(Ordering::SeqCst), 3);
    janela.update(&mut cx, |janela, cx| {
        let sessao = aberta(janela).expect("sessão");
        let (credencial, revisao) = (sessao.credencial.clone(), sessao.quadro.revisao());
        janela.ao_buscar_quadro(&credencial, 1, revisao, Ok(Foto::ServidorAnterior), cx);
        assert_eq!(aberta(janela).expect("sessão").quadro.suporte(), Suporte::Sim);
    });
}

#[gpui::test]
fn a_foto_que_caiu_duas_vezes_volta_sozinha(cx: &mut TestAppContext) {
    let (falso, buscas) = servidor_com_a_foto_caindo(2);
    let (janela, mut cx) = abrir_com_duas_fotos_caidas(&falso, &buscas, cx);

    // A tentativa marcada sai sozinha, com o fluxo de eventos aberto e sem reabrir o app.
    cx.executor().advance_clock(Duration::from_secs(30));
    esperar(&mut cx, &janela, "o ambiente na lateral", com_o_ambiente_na_lateral);
    assert!(na_tela(&mut cx, "ambiente-0") && !na_tela(&mut cx, "ambientes-sem-lista"));
    assert_eq!(buscas.load(Ordering::SeqCst), 3);
}

#[gpui::test]
fn o_aviso_de_que_o_app_perdeu_eventos_faz_a_foto_do_quadro_ser_buscada_de_novo(cx: &mut TestAppContext) {
    // O fluxo abre, espera no portão e só então manda o `ressincronizar` do servidor.
    let portao = Portao::default();
    let do_fluxo = portao.clone();
    let (com_o_segundo, fotos) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
    let (do_servidor, contadas_no_servidor) = (com_o_segundo.clone(), fotos.clone());
    let falso = servidor_com_quadro(
        move || {
            RespostaFalsa::fluxo(concat!(
                "id: p-1\nevent: ping\ndata: \n\n",
                "id: p-2\nevent: evento\ndata: {\"tipo\":\"ressincronizar\"}\n\n"
            ))
            .esperando_no_meio(&do_fluxo)
            .segurando(Duration::from_secs(30))
        },
        move |caminho| {
            let mut ambientes = vec![ambiente_de_mentira(AMBIENTE_UM, "Loja")];
            if caminho == "/v1/ambientes" {
                // A resposta é decidida antes de a busca ser contada: quando o teste vê a
                // contagem, as buscas contadas já não mudam.
                if do_servidor.load(Ordering::SeqCst) {
                    ambientes.push(ambiente_de_mentira(AMBIENTE_DOIS, "Site"));
                }
                contadas_no_servidor.fetch_add(1, Ordering::SeqCst);
            }
            foto_de_mentira(caminho, &ambientes, &[], true)
        },
    );
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    let contadas = fotos.clone();
    // A foto da abertura e a do primeiro contato do fluxo de eventos.
    esperar(&mut cx, &janela, "as duas fotos da abertura, com um ambiente", move |janela| {
        com_o_ambiente_na_lateral(janela) && contadas.load(Ordering::SeqCst) == 2
    });

    // Outro aparelho cria um ambiente, e o evento dele se perde: o app só sabe pelo aviso.
    com_o_segundo.store(true, Ordering::SeqCst);
    portao.abrir();
    esperar(&mut cx, &janela, "o ambiente novo, pela foto refeita", |janela| ambientes_conhecidos(janela) == 2);
    assert!(na_tela(&mut cx, "ambiente-1"));
    assert_eq!(fotos.load(Ordering::SeqCst), 3);
}

#[gpui::test]
fn com_a_fila_parada_o_quadro_avisa_e_a_revisao_aparece_quando_tem_tarefa(cx: &mut TestAppContext) {
    let falso = servidor_com_quadro(fluxo_parado, |caminho| {
        let tarefas = [tarefa_de_mentira("tarefatarefatar1", "revisao"), tarefa_de_mentira("tarefatarefatar2", "pronta")];
        foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, false)
    });
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    esperar(&mut cx, &janela, "o ambiente na lateral", com_o_ambiente_na_lateral);
    // Na lateral, nada de faixa: ela é do quadro.
    assert!(!na_tela(&mut cx, "esteira-parada"));

    clicar(&mut cx, "ambiente-0");
    assert!(na_tela(&mut cx, "esteira-parada"));
    for coluna in COLUNAS_DE_SEMPRE {
        assert!(na_tela(&mut cx, coluna), "falta a coluna: {coluna}");
    }
    assert!(na_tela(&mut cx, "coluna-revisao") && na_tela(&mut cx, "tarefa-revisao-0") && na_tela(&mut cx, "tarefa-pronta-0"));
    // A tarefa da fila conta na linha do ambiente.
    janela.read_with(&cx, |janela, _| {
        let sessao = aberta(janela).expect("sessão");
        assert_eq!(sessao.quadro.andando(), Some(false));
        assert_eq!(sessao.quadro.resumo_do_ambiente(AMBIENTE_UM, &sessao.aprovacoes).rotulo().as_deref(), Some("1 na fila"));
    });
}

// --- Ações, contra o servidor de mentira -----------------------------------------------

const TAREFA_UM: &str = "tarefatarefatar1";
const TAREFA_DOIS: &str = "tarefatarefatar2";
const TAREFA_TRES: &str = "tarefatarefatar3";
const TEMPLATE_DE_MENTIRA: &str = "templatetemplat1";

fn recusa_de_mentira(codigo: &str) -> RespostaFalsa {
    RespostaFalsa::json(409, &format!(r#"{{"erro":"{codigo}"}}"#))
}

/// Quantos pedidos chegaram ao servidor de mentira com a linha começando assim.
fn chegaram(falso: &ServidorFalso, comeco: &str) -> usize {
    falso.pedidos().iter().filter(|pedido| pedido.linha.starts_with(comeco)).count()
}

/// Abre a janela no servidor falso e o quadro do primeiro ambiente dele.
fn abrir_o_quadro_no_falso(falso: &ServidorFalso, cx: &mut TestAppContext) -> (Entity<Janela>, VisualTestContext) {
    let (janela, mut cx) = abrir_no_falso(falso, cx);
    esperar(&mut cx, &janela, "os ambientes na lateral", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta) && ambientes_conhecidos(janela) > 0
    });
    clicar(&mut cx, "ambiente-0");
    janela.read_with(&cx, |janela, _| assert_eq!(no_quadro(janela), Some(AMBIENTE_UM)));
    (janela, cx)
}

/// Tira ou põe, à mão, a marca de que um pedido do app sobre a tarefa está a caminho.
fn marcar_pedido_a_caminho(janela: &Entity<Janela>, cx: &mut VisualTestContext, tarefa_id: &str, a_caminho: bool) {
    janela.update(cx, |janela, cx| {
        let Tela::Sessao(sessao) = &mut janela.tela else { panic!("sem sessão") };
        if a_caminho {
            assert!(sessao.quadro.comecar(tarefa_id));
        } else {
            sessao.quadro.terminar(tarefa_id);
        }
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn num_servidor_anterior_ao_quadro_nao_ha_onde_criar_ambiente(cx: &mut TestAppContext) {
    let falso = servidor_com_quadro(fluxo_parado, |_| RespostaFalsa::json(404, NAO_ENCONTRADO));
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    esperar(&mut cx, &janela, "a resposta do servidor anterior", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.quadro.suporte() == Suporte::ServidorAnterior)
    });
    assert!(na_tela(&mut cx, "ambientes-servidor-anterior") && !na_tela(&mut cx, "novo-ambiente"));
    // Nem o caminho do botão abre o formulário.
    janela.update(&mut cx, |janela, cx| janela.abrir_formulario_de_ambiente(None, cx));
    janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
    assert!(na_tela(&mut cx, "enviar"));
}

#[gpui::test]
fn a_recusa_do_servidor_vira_frase_no_quadro_em_que_aconteceu(cx: &mut TestAppContext) {
    let falso = servidor_com_pedidos(
        fluxo_parado,
        |caminho| {
            let ambientes = [ambiente_de_mentira(AMBIENTE_UM, "Loja"), ambiente_de_mentira(AMBIENTE_DOIS, "Site")];
            let tarefas = [tarefa_de_mentira(TAREFA_UM, "backlog"), tarefa_de_mentira(TAREFA_DOIS, "revisao")];
            foto_de_mentira(caminho, &ambientes, &tarefas, true)
        },
        // Outro aparelho já tirou a tarefa do Backlog, e o evento dele não chegou a este app.
        |_, caminho| caminho.ends_with("/mover").then(|| recusa_de_mentira("movimento_invalido")),
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    // O cartão em Revisão não tem botão: quem decide uma revisão abre a tarefa.
    assert!(na_tela(&mut cx, "acao-backlog-0") && na_tela(&mut cx, "tarefa-revisao-0") && !na_tela(&mut cx, "acao-revisao-0"));
    assert!(!na_tela(&mut cx, "aviso-do-quadro"));

    clicar(&mut cx, "acao-backlog-0");
    esperar(&mut cx, &janela, "a frase da recusa", |janela| aviso_do_quadro(janela).is_some());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(aviso_do_quadro(janela).as_deref(), Some("A tarefa já saiu dessa coluna."));
        // O botão volta a responder, a tarefa fica onde o app a conhece, e a sessão não é desfeita.
        assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_UM)));
        assert_eq!((coluna_no_app(janela, TAREFA_UM), aviso_da_sessao(janela)), (Some(ColunaDaTarefa::Backlog), None));
    });
    assert!(na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "acao-backlog-0"));
    assert_eq!(chegaram(&falso, &format!("POST /v1/tarefas/{TAREFA_UM}/mover ")), 1);

    // A frase é do quadro em que o pedido saiu: o de outro ambiente abre sem ela.
    clicar(&mut cx, "ambiente-1");
    janela.read_with(&cx, |janela, _| assert_eq!((no_quadro(janela), aviso_do_quadro(janela)), (Some(AMBIENTE_DOIS), None)));
    assert!(!na_tela(&mut cx, "aviso-do-quadro"));

    // A recusa que volta depois de a pessoa trocar de quadro também não aparece no outro.
    clicar(&mut cx, "ambiente-0");
    let credencial = janela.read_with(&cx, |janela, _| aberta(janela).expect("sessão").credencial.clone());
    janela.update(&mut cx, |janela, cx| {
        janela.agir_na_tarefa(TAREFA_UM, Acao::PorNaFila, cx);
        janela.abrir_quadro(&credencial, AMBIENTE_DOIS.into(), cx);
    });
    esperar_fora(&mut cx, "o segundo pedido no servidor", || chegaram(&falso, &format!("POST /v1/tarefas/{TAREFA_UM}/mover ")) == 2);
    esperar(&mut cx, &janela, "a resposta do segundo pedido", |janela| {
        aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_UM))
    });
    janela.read_with(&cx, |janela, _| assert_eq!((no_quadro(janela), aviso_do_quadro(janela)), (Some(AMBIENTE_DOIS), None)));
    assert!(!na_tela(&mut cx, "aviso-do-quadro"));
}

const RECUSA_DO_TOKEN: &str = r#"{"erro":"nao_autenticado"}"#;

#[gpui::test]
fn a_recusa_do_token_num_botao_do_quadro_desfaz_o_pareamento(cx: &mut TestAppContext) {
    let falso = servidor_com_pedidos(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "backlog")], true),
        |_, caminho| caminho.ends_with("/mover").then(|| RespostaFalsa::json(401, RECUSA_DO_TOKEN)),
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "acao-backlog-0");
    esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
    assert_eq!(chegaram(&falso, "POST /v1/tarefas/"), 1);
}

#[gpui::test]
fn a_recusa_do_token_num_formulario_do_quadro_desfaz_o_pareamento(cx: &mut TestAppContext) {
    let falso = servidor_com_pedidos(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true),
        |metodo, caminho| (metodo == "POST" && caminho == "/v1/ambientes").then(|| RespostaFalsa::json(401, RECUSA_DO_TOKEN)),
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "novo-ambiente");
    cx.simulate_input("Site");
    clicar(&mut cx, "salvar-ambiente");
    esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
    assert_eq!(chegaram(&falso, "POST /v1/ambientes "), 1);
}

#[gpui::test]
fn com_um_pedido_a_caminho_sobre_a_tarefa_o_segundo_nao_sai_e_o_parar_aceito_vira_parando(cx: &mut TestAppContext) {
    // O servidor de mentira lembra que a primeira tarefa foi para a fila: uma foto refeita não a traz de volta.
    let na_fila = Arc::new(AtomicBool::new(false));
    let (da_foto, do_pedido) = (na_fila.clone(), na_fila.clone());
    let falso = servidor_com_pedidos(
        fluxo_parado,
        move |caminho| {
            let coluna = if da_foto.load(Ordering::SeqCst) { "pronta" } else { "backlog" };
            let tarefas = [
                tarefa_de_mentira(TAREFA_UM, coluna),
                tarefa_de_mentira(TAREFA_DOIS, "rodando"),
                tarefa_de_mentira(TAREFA_TRES, "backlog"),
            ];
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
        },
        move |_, caminho| {
            if caminho == format!("/v1/tarefas/{TAREFA_UM}/mover") {
                do_pedido.store(true, Ordering::SeqCst);
                Some(RespostaFalsa::json(200, &tarefa_de_mentira(TAREFA_UM, "pronta")))
            } else if caminho == format!("/v1/tarefas/{TAREFA_TRES}/mover") {
                Some(recusa_de_mentira("movimento_invalido"))
            } else if caminho == format!("/v1/tarefas/{TAREFA_DOIS}/parar") {
                Some(RespostaFalsa::json(204, ""))
            } else {
                None
            }
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let pedidos_de = |tarefa_id: &str| chegaram(&falso, &format!("POST /v1/tarefas/{tarefa_id}/"));

    // Dois toques seguidos no mesmo botão, o segundo antes de a resposta do primeiro voltar: só um pedido sai.
    janela.update(&mut cx, |janela, cx| {
        janela.agir_na_tarefa(TAREFA_UM, Acao::PorNaFila, cx);
        assert!(aberta(janela).is_some_and(|sessao| sessao.quadro.em_curso(TAREFA_UM)));
        janela.agir_na_tarefa(TAREFA_UM, Acao::PorNaFila, cx);
    });
    esperar(&mut cx, &janela, "a primeira tarefa na fila", |janela| {
        coluna_no_app(janela, TAREFA_UM) == Some(ColunaDaTarefa::Pronta)
            && aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_UM))
    });
    assert_eq!(pedidos_de(TAREFA_UM), 1);

    // Com o pedido a caminho, o botão do cartão está na tela, apagado, e o clique nele não manda nada.
    marcar_pedido_a_caminho(&janela, &mut cx, TAREFA_TRES, true);
    assert!(na_tela(&mut cx, "acao-backlog-0") && !na_tela(&mut cx, "acao-backlog-1"));
    clicar(&mut cx, "acao-backlog-0");
    cx.run_until_parked();
    assert_eq!(pedidos_de(TAREFA_TRES), 0);
    // Nem a edição abre por cima de um pedido a caminho.
    janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(TAREFA_TRES, Acao::Editar, cx));
    janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
    // O pedido voltou: a edição abre, e o mesmo clique, no mesmo lugar, agora sai.
    marcar_pedido_a_caminho(&janela, &mut cx, TAREFA_TRES, false);
    janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(TAREFA_TRES, Acao::Editar, cx));
    janela.read_with(&cx, |janela, _| assert!(da_tarefa(janela).is_some()));
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
    clicar(&mut cx, "acao-backlog-0");
    esperar(&mut cx, &janela, "a recusa do servidor", |janela| aviso_do_quadro(janela).is_some());
    assert_eq!(pedidos_de(TAREFA_TRES), 1);

    // "Parar": o servidor aceita, e até a tarefa sair de Rodando o botão diz "Parando…" e não manda outro.
    clicar(&mut cx, "acao-rodando-0");
    esperar(&mut cx, &janela, "o aceite de parar", |janela| aberta(janela).is_some_and(|sessao| sessao.quadro.parando(TAREFA_DOIS)));
    janela.read_with(&cx, |janela, _| {
        assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_DOIS)));
        // O pedido novo levou a frase do anterior.
        assert_eq!((coluna_no_app(janela, TAREFA_DOIS), aviso_do_quadro(janela)), (Some(ColunaDaTarefa::Rodando), None));
    });
    assert_eq!(pedidos_de(TAREFA_DOIS), 1);
    assert!(na_tela(&mut cx, "acao-rodando-0"));
    clicar(&mut cx, "acao-rodando-0");
    cx.run_until_parked();
    assert_eq!(pedidos_de(TAREFA_DOIS), 1);
    // Nem pelo caminho dos botões da tarefa aberta.
    janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(TAREFA_DOIS, Acao::Parar, cx));
    cx.run_until_parked();
    assert_eq!(pedidos_de(TAREFA_DOIS), 1);
}

#[gpui::test]
fn parar_com_a_tentativa_antiga_renova_o_quadro_sem_parar_a_nova(cx: &mut TestAppContext) {
    let mudou = Arc::new(AtomicBool::new(false));
    let da_foto = mudou.clone();
    let falso = servidor_com_pedidos(
        fluxo_parado,
        move |caminho| {
            let mut tarefa = tarefa_de_mentira(TAREFA_UM, "rodando");
            if da_foto.load(Ordering::SeqCst) {
                tarefa = tarefa.replace(r#""tentativas":1"#, r#""tentativas":2"#);
            }
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa], true)
        },
        move |_, caminho| {
            caminho.ends_with("/parar").then(|| {
                mudou.store(true, Ordering::SeqCst);
                recusa_de_mentira("tentativa_desatualizada")
            })
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "acao-rodando-0");
    esperar(&mut cx, &janela, "a foto da segunda tentativa", |janela| {
        aberta(janela).and_then(|sessao| sessao.quadro.tarefa(TAREFA_UM)).is_some_and(|t| t.tentativas == 2)
    });
    janela.update(&mut cx, |janela, cx| {
        assert_eq!(aviso_do_quadro(janela).as_deref(), Some("Outra tentativa começou. Confira a tarefa antes de parar."));
        // Um clique no botão antigo também não pode mandar a parada da tentativa nova.
        janela.acionar_botao_da_tarefa(TAREFA_UM, 1, Acao::Parar, cx);
        let quadro = &aberta(janela).unwrap().quadro;
        assert!(!quadro.parando(TAREFA_UM) && !quadro.em_curso(TAREFA_UM));
    });
    assert_eq!(chegaram(&falso, &format!("POST /v1/tarefas/{TAREFA_UM}/parar ")), 1);
}

#[gpui::test]
fn parar_uma_tarefa_que_terminou_sozinha_nao_e_erro_na_tela(cx: &mut TestAppContext) {
    let falso = servidor_com_pedidos(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "rodando")], true),
        // A tentativa acabou antes de o pedido chegar, e o evento dela ainda não chegou ao app.
        |_, caminho| caminho.ends_with("/parar").then(|| recusa_de_mentira("sem_turno_ativo")),
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "acao-rodando-0");
    esperar(&mut cx, &janela, "a resposta do pedido de parar", |janela| {
        aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_UM))
    });
    assert_eq!(chegaram(&falso, &format!("POST /v1/tarefas/{TAREFA_UM}/parar ")), 1);
    janela.read_with(&cx, |janela, _| {
        assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None));
        assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.parando(TAREFA_UM)));
    });
    assert!(!na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "acao-rodando-0"));
}

#[gpui::test]
fn retomar_na_faixa_da_fila_parada_manda_o_pedido_e_a_faixa_some_com_a_resposta(cx: &mut TestAppContext) {
    let tentativas = Arc::new(AtomicUsize::new(0));
    let do_servidor = tentativas.clone();
    let falso = servidor_com_pedidos(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], false),
        move |metodo, caminho| {
            (metodo == "POST" && caminho == "/v1/esteira/retomar").then(|| {
                // A primeira tentativa cai no caminho; a segunda chega ao servidor.
                if do_servidor.fetch_add(1, Ordering::SeqCst) == 0 {
                    RespostaFalsa::html(502)
                } else {
                    RespostaFalsa::json(200, r#"{"andando":true}"#)
                }
            })
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    assert!(na_tela(&mut cx, "esteira-parada") && na_tela(&mut cx, "retomar-esteira") && !na_tela(&mut cx, "aviso-do-quadro"));

    clicar(&mut cx, "retomar-esteira");
    esperar(&mut cx, &janela, "a frase da falha", |janela| aviso_do_quadro(janela).is_some());
    janela.read_with(&cx, |janela, _| {
        let sessao = aberta(janela).expect("a resposta de um proxy não desfaz o pareamento");
        assert_eq!(aviso_do_quadro(janela).as_deref(), Some("Algo no caminho até o servidor respondeu 502. Tente de novo."));
        assert_eq!((sessao.quadro.andando(), sessao.retomando), (Some(false), false));
    });
    assert!(na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "esteira-parada"));

    // Dois toques seguidos, o segundo antes de a resposta do primeiro voltar: só um pedido sai.
    janela.update(&mut cx, |janela, cx| {
        janela.retomar_esteira(cx);
        assert!(aberta(janela).is_some_and(|sessao| sessao.retomando));
        janela.retomar_esteira(cx);
    });
    esperar(&mut cx, &janela, "a fila andando", |janela| aberta(janela).is_some_and(|sessao| sessao.quadro.andando() == Some(true)));
    janela.read_with(&cx, |janela, _| {
        assert_eq!(aviso_do_quadro(janela), None);
        assert!(aberta(janela).is_some_and(|sessao| !sessao.retomando));
    });
    assert!(!na_tela(&mut cx, "esteira-parada") && !na_tela(&mut cx, "retomar-esteira") && !na_tela(&mut cx, "aviso-do-quadro"));
    assert_eq!(chegaram(&falso, "POST /v1/esteira/retomar "), 2);
}

#[gpui::test]
fn o_template_apagado_em_outro_aparelho_sai_da_lista_e_da_escolha_do_formulario_aberto(cx: &mut TestAppContext) {
    // O fluxo abre, espera no portão e só então conta que o template foi apagado.
    let portao = Portao::default();
    let do_fluxo = portao.clone();
    let falso = servidor_com_quadro(
        move || {
            RespostaFalsa::fluxo(concat!(
                "id: p-1\nevent: ping\ndata: \n\n",
                "id: p-2\nevent: evento\ndata: {\"tipo\":\"template_apagado\",\"templateId\":\"templatetemplat1\"}\n\n"
            ))
            .esperando_no_meio(&do_fluxo)
            .segurando(Duration::from_secs(30))
        },
        |caminho| {
            if caminho == "/v1/templates" {
                return RespostaFalsa::json(
                    200,
                    &format!(
                        r#"{{"templates":[{{"id":"{TEMPLATE_DE_MENTIRA}","nome":"Revisar","instrucoes":"Revise.","criadoEm":1,"atualizadoEm":1}}]}}"#
                    ),
                );
            }
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true)
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "nova-tarefa");
    assert!(na_tela(&mut cx, "tarefa-template-1") && !na_tela(&mut cx, "tarefa-template-2"));
    clicar(&mut cx, "tarefa-template-1");
    cx.simulate_input("Conferir");
    assert_eq!(escolhas(&janela, &mut cx).1.as_deref(), Some(TEMPLATE_DE_MENTIRA));

    portao.abrir();
    esperar(&mut cx, &janela, "a escolha de volta ao \"Sem template\"", |janela| {
        da_tarefa(janela).is_some_and(|formulario| formulario.template_id.is_none())
    });
    assert!(na_tela(&mut cx, "tarefa-template-0") && !na_tela(&mut cx, "tarefa-template-1"));
    // O formulário continua aberto, com o que a pessoa digitou.
    assert_eq!(textos_e_avisos(&janela, &mut cx), ("Conferir".into(), String::new(), ErrosTarefa::default()));
}

#[gpui::test]
fn o_evento_do_proprio_apagar_que_chega_antes_da_resposta_nao_vira_aviso_de_outro_aparelho(cx: &mut TestAppContext) {
    let falso = servidor_com_pedidos(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true),
        |metodo, caminho| (metodo == "DELETE" && caminho == format!("/v1/ambientes/{AMBIENTE_UM}")).then(|| RespostaFalsa::json(204, "")),
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "renomear-ambiente");
    assert!(na_tela(&mut cx, "apagar-ambiente"));
    let credencial = janela.read_with(&cx, |janela, _| aberta(janela).expect("sessão").credencial.clone());

    // O clique em "Apagar ambiente" e, antes de a resposta dele voltar, o evento do servidor.
    janela.update(&mut cx, |janela, cx| {
        janela.apagar_ambiente(cx);
        let evento = Evento::AmbienteApagado { ambiente_id: AMBIENTE_UM.into() };
        janela.do_fluxo(&credencial, DoFluxo::Sinal(Sinal::Evento(evento)), cx);
        assert_eq!((no_quadro(janela), aviso_da_sessao(janela)), (None, None));
        assert!(sem_formulario(janela));
    });
    esperar_fora(&mut cx, "o pedido de apagar no servidor", || chegaram(&falso, "DELETE /v1/ambientes/") == 1);
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert_eq!((no_quadro(janela), aviso_da_sessao(janela), ambientes_conhecidos(janela)), (None, None, 0));
        assert!(sem_formulario(janela));
    });
    assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "aviso-da-sessao") && !na_tela(&mut cx, "ambiente-0"));
}

// --- A tarefa aberta --------------------------------------------------------------------

/// A tarefa cujo painel está na tela, aberta pelo cartão ou pela lista de arquivadas.
fn tarefa_na_tela(janela: &Janela) -> Option<&TarefaAberta> {
    let Lugar::Quadro(aberto) = &aberta(janela)?.lugar else { return None };
    aberto.tarefa_na_tela()
}

fn id_da_tarefa_na_tela(janela: &Janela) -> Option<&str> {
    tarefa_na_tela(janela).map(|tarefa| tarefa.tarefa_id.as_str())
}

/// A tarefa está na tela, com a conversa e o histórico já buscados.
fn tarefa_carregada(janela: &Janela, tarefa_id: &str) -> bool {
    tarefa_na_tela(janela).is_some_and(|tarefa| {
        tarefa.tarefa_id == tarefa_id && tarefa.carga_da_conversa == Carga::Pronta && tarefa.carga_do_historico == Carga::Pronta
    })
}

/// As linhas do histórico da tarefa que está na tela.
fn historico(janela: &Janela) -> Vec<String> {
    tarefa_na_tela(janela)
        .map(|tarefa| tarefa.passagens.iter().map(|passagem| linha_da_passagem(passagem).linha).collect())
        .unwrap_or_default()
}

/// As notas que o histórico da tarefa na tela mostra, cada uma com o rótulo dela, na ordem das passagens.
fn notas_do_historico(janela: &Janela) -> Vec<NotaDaPassagem> {
    tarefa_na_tela(janela)
        .map(|tarefa| tarefa.passagens.iter().filter_map(|passagem| linha_da_passagem(passagem).nota).collect())
        .unwrap_or_default()
}

/// O que a tarefa na tela diz da revisão, acima dos botões.
fn revisao_da_tarefa_na_tela(janela: &Janela) -> Option<RevisaoNaTela> {
    let aberta_na_tela = tarefa_na_tela(janela)?;
    revisao_na_tela(aberta(janela)?.quadro.tarefa(&aberta_na_tela.tarefa_id)?, &aberta_na_tela.passagens)
}

fn ultima_do_historico(janela: &Janela) -> Option<String> {
    historico(janela).pop()
}

fn seqs_da_tarefa(janela: &Janela) -> Vec<u64> {
    tarefa_na_tela(janela).map(|tarefa| tarefa.conversa.mensagens.iter().map(|mensagem| mensagem.seq).collect()).unwrap_or_default()
}

fn ultimo_texto_da_tarefa(janela: &Janela) -> Option<String> {
    tarefa_na_tela(janela)?.conversa.mensagens.last().map(|mensagem| mensagem.texto.clone())
}

/// A abertura da tarefa que está na tela.
fn abertura_na_tela(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> u64 {
    janela.read_with(cx, |janela, _| tarefa_na_tela(janela).expect("tarefa aberta").abertura)
}

fn credencial_da(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> Credencial {
    janela.read_with(cx, |janela, _| aberta(janela).expect("sessão").credencial.clone())
}

/// Os botões de ação da tarefa aberta, na ordem da tabela das colunas.
const BOTOES_DA_TAREFA: [&str; 9] = [
    "tarefa-por-na-fila",
    "tarefa-tirar-da-fila",
    "tarefa-parar",
    "tarefa-mandar-de-novo",
    "tarefa-aprovar-entrega",
    "tarefa-rodar-de-novo",
    "tarefa-para-o-backlog",
    "tarefa-editar",
    "tarefa-arquivar",
];

/// Os botões de ação que estão na tela.
fn botoes_da_tarefa(cx: &mut VisualTestContext) -> Vec<&'static str> {
    BOTOES_DA_TAREFA.into_iter().filter(|seletor| na_tela(cx, seletor)).collect()
}

/// Os pedidos cujos cartões têm botões de decisão, pelo id.
fn pedidos_com_botoes(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    janela.read_with(cx, |janela, _| {
        let mut ids: Vec<String> = aberta(janela).map(|sessao| sessao.foco_dos_cartoes.keys().cloned().collect()).unwrap_or_default();
        ids.sort();
        ids
    })
}

/// O teclado está na janela, sem campo e sem botão.
fn teclado_na_janela(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| janela.read(cx).foco.is_focused(window))
}

/// As arquivadas da lista que está aberta, pelo título, na ordem da tela.
fn titulos_das_arquivadas(janela: &Janela) -> Option<Vec<String>> {
    let Lugar::Quadro(aberto) = &aberta(janela)?.lugar else { return None };
    let arquivadas = aberto.arquivadas.as_ref().filter(|arquivadas| arquivadas.carga == Carga::Pronta)?;
    Some(arquivadas.tarefas.iter().map(|tarefa| tarefa.titulo.clone()).collect())
}

#[gpui::test]
fn o_clique_no_cartao_abre_a_tarefa_e_cada_botao_dela_muda_a_tarefa_no_servidor(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let no_servidor = |tarefa: &Tarefa| tarefa_no_servidor(&credencial, tarefa);
    let livre = |janela: &Janela, tarefa: &Tarefa| {
        aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(&tarefa.id) && !sessao.quadro.parando(&tarefa.id))
    };
    let primeira = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "!comando ls -la");

    // O clique no cartão troca as colunas pelo painel da tarefa: os botões do Backlog, o
    // histórico e a conversa, sem campo de mensagem.
    clicar(&mut cx, "tarefa-backlog-0");
    esperar(&mut cx, &janela, "a primeira tarefa aberta", |janela| tarefa_carregada(janela, &primeira.id));
    assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "conversa-da-tarefa") && na_tela(&mut cx, "historico-da-tarefa"));
    assert!(!na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "tarefa-buscar-de-novo"));
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-por-na-fila", "tarefa-editar", "tarefa-arquivar"]);
    janela.read_with(&cx, |janela, _| {
        assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
        assert_eq!(historico(janela), ["Backlog · criada"]);
        assert!(seqs_da_tarefa(janela).is_empty(), "a tarefa ainda não rodou");
    });

    // "Pôr na fila": com o bot livre, a tarefa começa na hora e para no pedido de aprovação.
    clicar(&mut cx, "tarefa-por-na-fila");
    esperar_fora(&mut cx, "a primeira rodando, no servidor", || no_servidor(&primeira).coluna == ColunaDaTarefa::Rodando);
    esperar(&mut cx, &janela, "o pedido da tarefa e o histórico até Rodando", |janela| {
        livre(janela, &primeira)
            && aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tarefa_tem_pendente(&primeira.id))
            && historico(janela) == ["Backlog · criada", "Pronta · movida pela pessoa", "Rodando · chamada pela fila"]
    });
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-parar"]);
    assert!(na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "selo-da-tarefa"));

    // "Parar": a tentativa acaba em Falhou. A resposta do parar não traz a tarefa: o histórico vem pelo evento.
    clicar(&mut cx, "tarefa-parar");
    esperar_fora(&mut cx, "a primeira parada, no servidor", || no_servidor(&primeira).coluna == ColunaDaTarefa::Falhou);
    esperar(&mut cx, &janela, "a primeira em Falhou, com o histórico", |janela| {
        livre(janela, &primeira)
            && coluna_no_app(janela, &primeira.id) == Some(ColunaDaTarefa::Falhou)
            && ultima_do_historico(janela).as_deref() == Some("Falhou · parada pela pessoa")
    });
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-mandar-de-novo", "tarefa-para-o-backlog", "tarefa-editar", "tarefa-arquivar"]);
    assert!(!na_tela(&mut cx, "aprovar"), "parada a tentativa, o pedido dela não espera mais ninguém");

    // "Mandar de novo": outra tentativa. O servidor põe um aviso de nova tentativa antes do
    // texto, e o motor simulado, que só pede aprovação com o "!comando" no começo, termina a tarefa.
    clicar(&mut cx, "tarefa-mandar-de-novo");
    esperar_fora(&mut cx, "a segunda tentativa terminada, no servidor", || {
        let tarefa = no_servidor(&primeira);
        (tarefa.coluna, tarefa.tentativas) == (ColunaDaTarefa::Concluida, 2)
    });
    esperar(&mut cx, &janela, "a primeira concluída, com o histórico", |janela| {
        livre(janela, &primeira)
            && coluna_no_app(janela, &primeira.id) == Some(ColunaDaTarefa::Concluida)
            && ultima_do_historico(janela).as_deref() == Some("Concluída · o bot terminou")
    });
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-arquivar"]);

    // "Voltar": as colunas de novo, com a tarefa na dela e sem cartão de pedido.
    clicar(&mut cx, "voltar-ao-quadro");
    assert!(na_tela(&mut cx, "coluna-backlog") && na_tela(&mut cx, "tarefa-concluida-0") && !na_tela(&mut cx, "tarefa-rodando-0"));
    assert!(!na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "pedido-pendente"));
    janela.read_with(&cx, |janela, _| assert_eq!((no_quadro(janela), id_da_tarefa_na_tela(janela)), (Some(ambiente.id.as_str()), None)));

    // Outra tarefa ocupa o bot, parada no pedido de aprovação dela: a segunda, posta na fila, espera em Pronta.
    let ocupada = por_tarefa_na_fila(&credencial, &ambiente, &bot, "!comando whoami", None);
    esperar(&mut cx, &janela, "a tarefa que ocupa o bot", |janela| {
        coluna_no_app(janela, &ocupada.id) == Some(ColunaDaTarefa::Rodando)
            && aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tarefa_tem_pendente(&ocupada.id))
    });
    let segunda = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Segunda");
    clicar(&mut cx, "tarefa-backlog-0");
    esperar(&mut cx, &janela, "a segunda tarefa aberta", |janela| tarefa_carregada(janela, &segunda.id));
    clicar(&mut cx, "tarefa-por-na-fila");
    esperar_fora(&mut cx, "a segunda na fila, no servidor", || no_servidor(&segunda).coluna == ColunaDaTarefa::Pronta);
    esperar(&mut cx, &janela, "a segunda em Pronta, com o histórico", |janela| {
        livre(janela, &segunda)
            && coluna_no_app(janela, &segunda.id) == Some(ColunaDaTarefa::Pronta)
            && historico(janela) == ["Backlog · criada", "Pronta · movida pela pessoa"]
    });
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-tirar-da-fila", "tarefa-editar"]);

    // "Tirar da fila": de volta ao Backlog.
    clicar(&mut cx, "tarefa-tirar-da-fila");
    esperar_fora(&mut cx, "a segunda fora da fila, no servidor", || no_servidor(&segunda).coluna == ColunaDaTarefa::Backlog);
    esperar(&mut cx, &janela, "a segunda no Backlog, com o histórico", |janela| {
        livre(janela, &segunda)
            && coluna_no_app(janela, &segunda.id) == Some(ColunaDaTarefa::Backlog)
            && historico(janela) == ["Backlog · criada", "Pronta · movida pela pessoa", "Backlog · movida pela pessoa"]
    });

    // "Editar": o formulário abre por cima da tarefa, e salvar volta a ela.
    clicar(&mut cx, "tarefa-editar");
    assert!(na_tela(&mut cx, "salvar-tarefa") && !na_tela(&mut cx, "tarefa-aberta"));
    cx.simulate_input(" de novo");
    clicar(&mut cx, "salvar-tarefa");
    esperar_fora(&mut cx, "o título novo, no servidor", || no_servidor(&segunda).titulo == "Segunda de novo");
    esperar(&mut cx, &janela, "a tarefa aberta de novo", |janela| {
        sem_formulario(janela) && livre(janela, &segunda) && id_da_tarefa_na_tela(janela) == Some(segunda.id.as_str())
    });
    assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "titulo-da-tarefa"));

    // "Arquivar": a tarefa sai do quadro, o painel dela fecha, e não há aviso: foi a própria pessoa.
    clicar(&mut cx, "tarefa-arquivar");
    esperar_fora(&mut cx, "a segunda arquivada, no servidor", || no_servidor(&segunda).arquivada_em.is_some());
    esperar(&mut cx, &janela, "a segunda fora do quadro", |janela| {
        coluna_no_app(janela, &segunda.id).is_none() && id_da_tarefa_na_tela(janela).is_none()
    });
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "aviso-do-quadro"));
    janela.read_with(&cx, |janela, _| assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None)));

    // A que roda: parada e, de Falhou, "Voltar ao Backlog".
    clicar(&mut cx, "tarefa-rodando-0");
    esperar(&mut cx, &janela, "a tarefa que roda, aberta", |janela| tarefa_carregada(janela, &ocupada.id));
    clicar(&mut cx, "tarefa-parar");
    esperar_fora(&mut cx, "a que rodava parada, no servidor", || no_servidor(&ocupada).coluna == ColunaDaTarefa::Falhou);
    esperar(&mut cx, &janela, "a que rodava em Falhou", |janela| {
        livre(janela, &ocupada) && coluna_no_app(janela, &ocupada.id) == Some(ColunaDaTarefa::Falhou)
    });
    clicar(&mut cx, "tarefa-para-o-backlog");
    esperar_fora(&mut cx, "a que rodava no Backlog, no servidor", || no_servidor(&ocupada).coluna == ColunaDaTarefa::Backlog);
    esperar(&mut cx, &janela, "a que rodava no Backlog, com o histórico", |janela| {
        livre(janela, &ocupada)
            && coluna_no_app(janela, &ocupada.id) == Some(ColunaDaTarefa::Backlog)
            && ultima_do_historico(janela).as_deref() == Some("Backlog · movida pela pessoa")
    });
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-por-na-fila", "tarefa-editar", "tarefa-arquivar"]);
    janela.read_with(&cx, |janela, _| assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None)));
}

#[gpui::test]
fn na_tarefa_aberta_o_cartao_do_pedido_aprova_e_nega_pelo_clique_e_pelo_teclado(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    // Outro aparelho põe uma tarefa na fila; ela roda até o pedido de aprovação, e a pessoa a abre pelo cartão.
    let abrir_a_que_espera = |cx: &mut VisualTestContext, titulo: &str| {
        let tarefa = por_tarefa_na_fila(&credencial, &ambiente, &bot, titulo, None);
        esperar(cx, &janela, "a tarefa rodando, à espera da pessoa", |janela| {
            coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Rodando)
                && selo_no_app(janela, &tarefa.id) == Some(Selo::EsperaAprovacao)
        });
        // Nas colunas o pedido é só o selo do cartão da tarefa: não há o que decidir ali.
        assert!(na_tela(cx, "tarefa-rodando-0") && !na_tela(cx, "aprovar") && !na_tela(cx, "pedido-pendente"));
        assert_eq!(pedidos_com_botoes(&janela, cx), Vec::<String>::new());
        clicar(cx, "tarefa-rodando-0");
        esperar(cx, &janela, "a tarefa aberta, com a conversa", |janela| {
            tarefa_carregada(janela, &tarefa.id) && seqs_da_tarefa(janela).len() == 2
        });
        let pedido = janela.read_with(cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            let pendentes: Vec<Aprovacao> = sessao
                .aprovacoes
                .da_tarefa(&tarefa.id)
                .into_iter()
                .filter(|aprovacao| aprovacao.estado == AprovacaoEstado::Pendente)
                .cloned()
                .collect();
            assert_eq!(pendentes.len(), 1, "um pedido pendente da tarefa: {pendentes:?}");
            pendentes[0].clone()
        });
        assert_eq!(pedidos_com_botoes(&janela, cx), std::slice::from_ref(&pedido.id));
        assert!(na_tela(cx, "resposta-em-pausa"), "a resposta espera a decisão na tarefa aberta");
        (tarefa, pedido)
    };
    let estado = |janela: &Janela, pedido: &Aprovacao| aberta(janela)?.aprovacoes.obter(&pedido.id).map(|aprovacao| aprovacao.estado);
    let terminou = |cx: &mut VisualTestContext, tarefa: &Tarefa, pedido: &Aprovacao, como: AprovacaoEstado| {
        esperar_fora(cx, "a tarefa terminada, no servidor", || coluna_no_servidor(&credencial, tarefa) == ColunaDaTarefa::Concluida);
        esperar(cx, &janela, "o pedido resolvido e a tarefa concluída", |janela| {
            estado(janela, pedido) == Some(como)
                && coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Concluida)
                && ultima_do_historico(janela).as_deref() == Some("Concluída · o bot terminou")
                && aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty())
        });
        // Resolvido, o cartão vira uma linha da conversa da tarefa.
        assert!(!na_tela(cx, "aprovar") && !na_tela(cx, "pedido-pendente") && na_tela(cx, "pedido-resolvido"));
        assert!(!na_tela(cx, "resposta-em-pausa"), "a decisão encerrou a pausa");
        assert_eq!(pedidos_com_botoes(&janela, cx), Vec::<String>::new());
    };

    // Pelo clique, "Aprovar": o cartão está no meio da conversa da tarefa, com o pedido inteiro.
    let (primeira, pedido) = abrir_a_que_espera(&mut cx, "!comando ls -la");
    assert_eq!(pedido.tarefa_id.as_deref(), Some(primeira.id.as_str()));
    assert!(pedido.resumo.contains("ls -la"), "o cartão mostra o comando: {:?}", pedido.resumo);
    let (lista, cartao, botao) = (area(&mut cx, "conversa-da-tarefa"), area(&mut cx, "pedido-pendente"), area(&mut cx, "aprovar"));
    assert!(lista.intersects(&cartao) && cartao.left() >= lista.left() && cartao.right() <= lista.right(), "{cartao:?} em {lista:?}");
    assert!(cartao.intersects(&botao) && na_tela(&mut cx, "negar"), "{botao:?} em {cartao:?}");
    clicar(&mut cx, "aprovar");
    terminou(&mut cx, &primeira, &pedido, AprovacaoEstado::Aprovada);
    janela.read_with(&cx, |janela, _| {
        assert_eq!(ultimo_texto_da_tarefa(janela).as_deref(), Some("Comando permitido: ls -la"));
        assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None));
    });
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-arquivar"]);
    // Decidido pelo clique, o teclado não fica em botão nenhum: a tarefa aberta não tem campo.
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    assert!(teclado_na_janela(&janela, &mut cx));
    clicar(&mut cx, "voltar-ao-quadro");

    // Pelo clique, "Negar": a ação não roda.
    let (segunda, pedido) = abrir_a_que_espera(&mut cx, "!gravar notas.txt");
    clicar(&mut cx, "negar");
    terminou(&mut cx, &segunda, &pedido, AprovacaoEstado::Negada);
    janela.read_with(&cx, |janela, _| {
        assert!(ultimo_texto_da_tarefa(janela).is_some_and(|texto| texto.starts_with("Gravação negada")), "a ação não rodou");
    });
    clicar(&mut cx, "voltar-ao-quadro");

    // Pelo teclado: ele começa na janela, onde Enter e Espaço não decidem nada.
    let (terceira, pedido) = abrir_a_que_espera(&mut cx, "!comando whoami");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    cx.simulate_keystrokes("enter space enter");
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert_eq!(estado(janela, &pedido), Some(AprovacaoEstado::Pendente));
        assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
    });
    // Tab para no "Aprovar" do cartão, e Espaço aprova.
    cx.simulate_keystrokes("tab");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), Some((pedido.id.clone(), DecisaoAprovacaoDecisao::Aprovar)));
    cx.simulate_keystrokes("space");
    terminou(&mut cx, &terceira, &pedido, AprovacaoEstado::Aprovada);
    janela.read_with(&cx, |janela, _| assert_eq!(ultimo_texto_da_tarefa(janela).as_deref(), Some("Comando permitido: whoami")));
    // Decidido o pedido, o botão some e o teclado fica na janela.
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    assert!(teclado_na_janela(&janela, &mut cx));
    clicar(&mut cx, "voltar-ao-quadro");

    // Tab e Shift+Tab andam só pelos dois botões do cartão, e Enter no "Negar" nega.
    let (quarta, pedido) = abrir_a_que_espera(&mut cx, "!gravar outras.txt");
    let no_aprovar = Some((pedido.id.clone(), DecisaoAprovacaoDecisao::Aprovar));
    let no_negar = Some((pedido.id.clone(), DecisaoAprovacaoDecisao::Negar));
    cx.simulate_keystrokes("tab tab");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_negar);
    cx.simulate_keystrokes("tab");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_aprovar, "sem campo na tela, o Tab dá a volta nos botões");
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_negar);
    janela.read_with(&cx, |janela, _| assert_eq!(estado(janela, &pedido), Some(AprovacaoEstado::Pendente), "andar não decide nada"));
    cx.simulate_keystrokes("enter");
    terminou(&mut cx, &quarta, &pedido, AprovacaoEstado::Negada);
    assert!(Api::new().listar_aprovacoes(&credencial).expect("pendentes").aprovacoes.is_empty());
}

#[gpui::test]
fn o_clique_no_aviso_do_sistema_de_um_pedido_de_tarefa_abre_a_tarefa_com_o_cartao_dele(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
    let (api, credencial) = (Api::new(), guardada.credencial());
    let ambiente: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
    esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);

    // A pessoa está na conversa do bot, com a janela fora da frente, quando a tarefa pede aprovação.
    cx.deactivate_window();
    let tarefa = por_tarefa_na_fila(&credencial, &ambiente, &bot, "!comando uptime", None);
    esperar(&mut cx, &janela, "o pedido da tarefa conhecido", |janela| {
        coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Rodando)
            && aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tarefa_tem_pendente(&tarefa.id))
    });
    let avisos = cx.shown_system_notifications();
    assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");
    assert!(!avisos[0].body.contains("uptime") && !avisos[0].title.contains("uptime"), "o aviso não leva o pedido: {avisos:?}");

    // O clique no aviso leva ao quadro do ambiente da tarefa, com ela aberta e o cartão à vista.
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
    esperar(&mut cx, &janela, "a tarefa aberta no quadro dela", |janela| {
        no_quadro(janela) == Some(ambiente.id.as_str()) && tarefa_carregada(janela, &tarefa.id) && seqs_da_tarefa(janela).len() == 2
    });
    assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "coluna-backlog"));
    let (lista, botao) = (area(&mut cx, "conversa-da-tarefa"), area(&mut cx, "aprovar"));
    assert!(lista.intersects(&botao) && botao.bottom() <= lista.bottom(), "o cartão está à vista: {botao:?} em {lista:?}");

    // O aviso só traz a pessoa ao cartão. O teclado saiu do campo de mensagem, que deixou a
    // tela, e ficou na janela: Enter e Espaço logo depois do aviso não decidem nada.
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    assert!(teclado_na_janela(&janela, &mut cx));
    cx.simulate_keystrokes("enter space enter");
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert_eq!(estados_dos_pedidos(janela), [AprovacaoEstado::Pendente]);
        assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
    });
    assert_eq!(api.listar_aprovacoes(&credencial).expect("pendentes").aprovacoes.len(), 1, "o pedido continua pendente no servidor");

    // Quem decide é o botão do cartão.
    clicar(&mut cx, "aprovar");
    esperar_fora(&mut cx, "a tarefa concluída, no servidor", || coluna_no_servidor(&credencial, &tarefa) == ColunaDaTarefa::Concluida);
}

#[gpui::test]
fn a_lista_de_arquivadas_e_buscada_a_cada_abertura_e_a_arquivada_abre_so_para_leitura(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let (api, credencial) = (Api::new(), guardada.credencial());
    // Uma tarefa que rodou até o fim e que outro aparelho arquivou.
    let arquivar_a_que_rodou = |cx: &mut VisualTestContext, titulo: &str| {
        let tarefa = por_tarefa_na_fila(&credencial, &ambiente, &bot, titulo, None);
        esperar_fora(cx, "a tarefa concluída, no servidor", || coluna_no_servidor(&credencial, &tarefa) == ColunaDaTarefa::Concluida);
        api.arquivar_tarefa(&credencial, &tarefa.id).expect("arquivar de outro aparelho");
        tarefa
    };
    let primeira = arquivar_a_que_rodou(&mut cx, "Primeira");
    assert!(na_tela(&mut cx, "ver-arquivadas") && !na_tela(&mut cx, "arquivadas"));

    clicar(&mut cx, "ver-arquivadas");
    esperar(&mut cx, &janela, "a lista de arquivadas", |janela| titulos_das_arquivadas(janela).is_some());
    janela.read_with(&cx, |janela, _| assert_eq!(titulos_das_arquivadas(janela), Some(vec!["Primeira".to_owned()])));
    assert!(na_tela(&mut cx, "arquivadas") && na_tela(&mut cx, "arquivada-0") && !na_tela(&mut cx, "arquivada-1"));
    assert!(!na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "arquivadas-sem-lista"));

    // A arquivada abre por cima da lista: a conversa e o histórico dela, e botão de ação nenhum.
    clicar(&mut cx, "arquivada-0");
    esperar(&mut cx, &janela, "a arquivada aberta", |janela| tarefa_carregada(janela, &primeira.id) && seqs_da_tarefa(janela).len() == 2);
    assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "arquivadas"));
    assert_eq!(botoes_da_tarefa(&mut cx), Vec::<&str>::new());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(
            historico(janela),
            ["Backlog · criada", "Pronta · movida pela pessoa", "Rodando · chamada pela fila", "Concluída · o bot terminou"]
        );
    });
    // Nem pelo caminho que os botões chamam ela muda: o quadro não a tem.
    janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(&primeira.id, Acao::Arquivar, cx));
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(&primeira.id))));

    // "Voltar" fecha a arquivada e mostra a lista; "Fechar" volta às colunas.
    clicar(&mut cx, "voltar-ao-quadro");
    assert!(na_tela(&mut cx, "arquivadas") && na_tela(&mut cx, "arquivada-0") && !na_tela(&mut cx, "tarefa-aberta"));
    clicar(&mut cx, "fechar-arquivadas");
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "arquivadas"));

    // Outra tarefa é arquivada com a lista fechada: aberta de novo, a lista vem do servidor,
    // com a arquivada por último no alto.
    let segunda = arquivar_a_que_rodou(&mut cx, "Segunda");
    clicar(&mut cx, "ver-arquivadas");
    esperar(&mut cx, &janela, "a lista de arquivadas, de novo", |janela| titulos_das_arquivadas(janela).is_some());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(titulos_das_arquivadas(janela), Some(vec!["Segunda".to_owned(), "Primeira".to_owned()]));
    });
    clicar(&mut cx, "arquivada-0");
    esperar(&mut cx, &janela, "a segunda arquivada aberta", |janela| tarefa_carregada(janela, &segunda.id));
    clicar(&mut cx, "voltar-ao-quadro");
    clicar(&mut cx, "fechar-arquivadas");

    // A tarefa aberta que outro aparelho arquiva: o painel fecha, e a pessoa fica sabendo por quê.
    let ativa = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Ativa");
    clicar(&mut cx, "tarefa-backlog-0");
    esperar(&mut cx, &janela, "a tarefa ativa aberta", |janela| tarefa_carregada(janela, &ativa.id));
    api.arquivar_tarefa(&credencial, &ativa.id).expect("arquivar de outro aparelho");
    esperar(&mut cx, &janela, "o painel fechado, com o aviso", |janela| {
        id_da_tarefa_na_tela(janela).is_none() && aviso_do_quadro(janela).is_some()
    });
    janela.read_with(&cx, |janela, _| {
        assert_eq!(aviso_do_quadro(janela).as_deref(), Some(AVISO_DE_TAREFA_ARQUIVADA));
        assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
    });
    assert!(na_tela(&mut cx, "coluna-backlog") && na_tela(&mut cx, "aviso-do-quadro") && !na_tela(&mut cx, "tarefa-aberta"));
    assert_eq!(tarefas_no_servidor(&credencial, &ambiente).iter().filter(|tarefa| tarefa.arquivada_em.is_some()).count(), 3);
}

#[gpui::test]
fn esc_fecha_uma_camada_por_vez_da_arquivada_aberta_ate_as_colunas(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let (api, credencial) = (Api::new(), guardada.credencial());
    let arquivada = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Arquivada");
    api.arquivar_tarefa(&credencial, &arquivada.id).expect("arquivar de outro aparelho");
    esperar(&mut cx, &janela, "a arquivada fora do quadro", |janela| coluna_no_app(janela, &arquivada.id).is_none());
    let ativa = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Ativa");
    // De cima para baixo: a tela "Motores", o formulário do quadro, a arquivada aberta, a lista
    // de arquivadas e a tarefa aberta pelo cartão.
    let camadas = |janela: &Janela| {
        let sessao = aberta(janela).expect("sessão");
        let Lugar::Quadro(aberto) = &sessao.lugar else { panic!("fora do quadro") };
        (
            sessao.motores.is_some(),
            sessao.formulario_do_quadro.is_some(),
            aberto.arquivadas.as_ref().and_then(|arquivadas| arquivadas.aberta.as_ref()).map(|tarefa| tarefa.tarefa_id.clone()),
            aberto.arquivadas.is_some(),
            aberto.tarefa.as_ref().map(|tarefa| tarefa.tarefa_id.clone()),
        )
    };
    let (da_arquivada, da_ativa) = (Some(arquivada.id.clone()), Some(ativa.id.clone()));

    clicar(&mut cx, "tarefa-backlog-0");
    esperar(&mut cx, &janela, "a tarefa ativa aberta", |janela| tarefa_carregada(janela, &ativa.id));
    // O cabeçalho do quadro continua na tela: a lista de arquivadas abre por cima da tarefa.
    clicar(&mut cx, "ver-arquivadas");
    esperar(&mut cx, &janela, "a lista de arquivadas", |janela| titulos_das_arquivadas(janela).is_some());
    assert!(na_tela(&mut cx, "arquivadas") && !na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "tarefa-por-na-fila"));
    clicar(&mut cx, "arquivada-0");
    esperar(&mut cx, &janela, "a arquivada aberta", |janela| tarefa_carregada(janela, &arquivada.id));
    clicar(&mut cx, "motores");
    janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (true, false, da_arquivada.clone(), true, da_ativa.clone())));
    assert!(!na_tela(&mut cx, "tarefa-aberta"));

    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, false, da_arquivada.clone(), true, da_ativa.clone())));
    assert!(na_tela(&mut cx, "tarefa-aberta") && botoes_da_tarefa(&mut cx).is_empty());

    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, false, None, true, da_ativa.clone())));
    assert!(na_tela(&mut cx, "arquivadas") && na_tela(&mut cx, "arquivada-0") && !na_tela(&mut cx, "tarefa-aberta"));

    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, false, None, false, da_ativa.clone())));
    assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "arquivadas"));
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-por-na-fila", "tarefa-editar", "tarefa-arquivar"]);

    // O formulário de edição abre por cima da tarefa: Esc fecha só ele, sem salvar.
    clicar(&mut cx, "tarefa-editar");
    cx.simulate_input(" que não fica");
    janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, true, None, false, da_ativa.clone())));
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, false, None, false, da_ativa.clone())));
    assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "salvar-tarefa"));

    // A tarefa aberta fecha, e as colunas voltam; daí em diante Esc não faz nada.
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, false, None, false, None)));
    assert!(na_tela(&mut cx, "coluna-backlog") && na_tela(&mut cx, "tarefa-backlog-0") && !na_tela(&mut cx, "tarefa-aberta"));
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| {
        assert_eq!(camadas(janela), (false, false, None, false, None));
        assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
    });
    assert!(na_tela(&mut cx, "coluna-backlog"));
    // Nada mudou no servidor pelo caminho.
    assert_eq!(tarefa_no_servidor(&credencial, &ativa), ativa);
}

// --- A tarefa aberta, contra o servidor de mentira ---------------------------------------

const PEDIDO_UM: &str = "aprovacao0000001";
const PEDIDO_DOIS: &str = "aprovacao0000002";
const PEDIDO_TRES: &str = "aprovacao0000003";
const PEDIDO_QUATRO: &str = "aprovacao0000004";

/// Um pedido de aprovação do bot de mentira: de uma tarefa, ou feito na conversa dele.
fn pedido_de_tarefa(id: &str, tarefa_id: Option<&str>, estado: AprovacaoEstado, criada_em: u64) -> Aprovacao {
    Aprovacao {
        id: id.into(),
        bot_id: BOT_DE_MENTIRA.into(),
        mensagem_id: "mensagem00000001".into(),
        ferramenta: "Bash".into(),
        resumo: "ls".into(),
        estado,
        criada_em,
        resolvida_em: (estado != AprovacaoEstado::Pendente).then_some(criada_em + 10),
        tarefa_id: tarefa_id.map(str::to_owned),
    }
}

/// O mesmo pedido, como o servidor o manda.
fn pedido_de_tarefa_de_mentira(id: &str, tarefa_id: Option<&str>, estado: &str, criada_em: u64) -> String {
    let resolvida_em = if estado == "pendente" { "null".to_owned() } else { (criada_em + 10).to_string() };
    let da_tarefa = tarefa_id.map(|tarefa_id| format!(r#","tarefaId":"{tarefa_id}""#)).unwrap_or_default();
    format!(
        r#"{{"id":"{id}","botId":"{BOT_DE_MENTIRA}","mensagemId":"mensagem00000001","ferramenta":"Bash","resumo":"ls","estado":"{estado}","criadaEm":{criada_em},"resolvidaEm":{resolvida_em}{da_tarefa}}}"#
    )
}

/// Uma mensagem da conversa da primeira tarefa: as ímpares são o pedido, as pares, a resposta.
fn mensagem_da_tarefa(seq: u64) -> Mensagem {
    Mensagem {
        id: format!("mensagem{seq:08}"),
        bot_id: BOT_DE_MENTIRA.into(),
        seq,
        papel: if seq % 2 == 1 { MensagemPapel::Usuario } else { MensagemPapel::Bot },
        texto: format!("mensagem {seq}"),
        estado: MensagemEstado::Completa,
        criada_em: seq,
        tarefa_id: Some(TAREFA_UM.into()),
    }
}

/// Uma página da conversa da primeira tarefa, como o servidor a manda.
fn pagina_de_mentira(seqs: std::ops::RangeInclusive<u64>, tem_mais: bool) -> RespostaFalsa {
    let mensagens: Vec<String> = seqs
        .map(|seq| {
            let papel = if seq % 2 == 1 { "usuario" } else { "bot" };
            format!(
                r#"{{"id":"mensagem{seq:08}","botId":"{BOT_DE_MENTIRA}","seq":{seq},"papel":"{papel}","texto":"mensagem {seq}","estado":"completa","criadaEm":{seq},"tarefaId":"{TAREFA_UM}"}}"#
            )
        })
        .collect();
    RespostaFalsa::json(200, &format!(r#"{{"mensagens":[{}],"temMais":{tem_mais}}}"#, mensagens.join(",")))
}

/// As primeiras `quantas` passagens de uma tarefa que foi criada, posta na fila e chamada por ela.
fn passagens_de_mentira(tarefa_id: &str, quantas: usize) -> RespostaFalsa {
    const PASSOS: [(&str, &str, &str); 3] =
        [("null", "backlog", "criada"), (r#""backlog""#, "pronta", "pessoa"), (r#""pronta""#, "rodando", "fila")];
    let passagens: Vec<String> = PASSOS
        .iter()
        .take(quantas)
        .zip(1..)
        .map(|((de, para, causa), seq)| {
            format!(
                r#"{{"id":"passagem0000000{seq}","tarefaId":"{tarefa_id}","seq":{seq},"de":{de},"para":"{para}","causa":"{causa}","mensagemId":null,"criadaEm":{seq}}}"#
            )
        })
        .collect();
    RespostaFalsa::json(200, &format!(r#"{{"passagens":[{}]}}"#, passagens.join(",")))
}

/// O bot de mentira, ocupado com a primeira tarefa.
fn bot_rodando_a_tarefa() -> RespostaFalsa {
    RespostaFalsa::json(
        200,
        &format!(
            r#"{{"bots":[{{"id":"{BOT_DE_MENTIRA}","nome":"Scout","instrucoes":"","modelo":null,"motor":"claude-code","esforco":null,"criadoEm":1,"atualizadoEm":1,"turnoAtivo":true,"tarefaAtiva":"{TAREFA_UM}"}}]}}"#
        ),
    )
}

/// Entrega um evento à janela, como o fluxo de eventos faria.
fn chegar_do_fluxo(janela: &Entity<Janela>, cx: &mut VisualTestContext, evento: Evento) {
    let credencial = credencial_da(janela, cx);
    janela.update(cx, |janela, cx| janela.do_fluxo(&credencial, DoFluxo::Sinal(Sinal::Evento(evento)), cx));
    cx.run_until_parked();
}

#[gpui::test]
fn so_os_pedidos_da_tarefa_aberta_tem_botoes_nela_e_o_teclado_nao_passa_ao_botao_de_outro_cartao(cx: &mut TestAppContext) {
    // O servidor de verdade só tem um pedido pendente por tarefa de cada vez; este tem dois da
    // primeira tarefa, um de outra e um feito na conversa do bot. Ele não lê o corpo da
    // decisão: responde pelo pedido a que ela foi endereçada.
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| {
            let tarefas = [tarefa_de_mentira(TAREFA_UM, "rodando"), tarefa_de_mentira(TAREFA_DOIS, "rodando")];
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
        },
        |metodo, caminho| {
            if metodo == "POST" && caminho == format!("/v1/aprovacoes/{PEDIDO_UM}") {
                Some(RespostaFalsa::json(200, &pedido_de_tarefa_de_mentira(PEDIDO_UM, Some(TAREFA_UM), "aprovada", 2)))
            } else if metodo == "POST" && caminho == format!("/v1/aprovacoes/{PEDIDO_DOIS}") {
                Some(RespostaFalsa::json(200, &pedido_de_tarefa_de_mentira(PEDIDO_DOIS, Some(TAREFA_UM), "negada", 3)))
            } else if caminho == "/v1/aprovacoes" {
                let pendentes = [
                    pedido_de_tarefa_de_mentira(PEDIDO_UM, Some(TAREFA_UM), "pendente", 2),
                    pedido_de_tarefa_de_mentira(PEDIDO_DOIS, Some(TAREFA_UM), "pendente", 3),
                    pedido_de_tarefa_de_mentira(PEDIDO_TRES, Some(TAREFA_DOIS), "pendente", 4),
                    pedido_de_tarefa_de_mentira(PEDIDO_QUATRO, None, "pendente", 5),
                ];
                Some(RespostaFalsa::json(200, &format!(r#"{{"aprovacoes":[{}]}}"#, pendentes.join(","))))
            } else if caminho == "/v1/bots" {
                Some(bot_rodando_a_tarefa())
            } else {
                caminho.ends_with("/tarefas/arquivadas").then(|| RespostaFalsa::json(200, r#"{"tarefas":[],"temMais":false}"#))
            }
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    esperar(&mut cx, &janela, "os quatro pedidos pendentes", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente; 4]);
    let decisoes = || {
        let linhas = falso.pedidos().into_iter().map(|pedido| pedido.linha);
        linhas.filter(|linha| linha.starts_with("POST /v1/aprovacoes/")).collect::<Vec<_>>()
    };
    let decisao_do = |id: &str| format!("POST /v1/aprovacoes/{id} HTTP/1.1");
    let estado = |janela: &Janela, id: &str| aberta(janela)?.aprovacoes.obter(id).map(|aprovacao| aprovacao.estado);
    let no_botao = |id: &str, decisao| Some((id.to_owned(), decisao));

    // Nas colunas, nenhum cartão de pedido: o Tab não tem aonde ir.
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
    assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "pedido-pendente"));
    cx.simulate_keystrokes("tab");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);

    // Na primeira tarefa aberta, só os dois pedidos dela têm botões.
    clicar(&mut cx, "tarefa-rodando-0");
    esperar(&mut cx, &janela, "a primeira tarefa aberta", |janela| {
        tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.tarefa_id == TAREFA_UM && tarefa.carga_da_conversa == Carga::Pronta)
    });
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM, PEDIDO_DOIS]);
    for esperado in [
        no_botao(PEDIDO_UM, DecisaoAprovacaoDecisao::Aprovar),
        no_botao(PEDIDO_UM, DecisaoAprovacaoDecisao::Negar),
        no_botao(PEDIDO_DOIS, DecisaoAprovacaoDecisao::Aprovar),
        no_botao(PEDIDO_DOIS, DecisaoAprovacaoDecisao::Negar),
        no_botao(PEDIDO_UM, DecisaoAprovacaoDecisao::Aprovar),
    ] {
        cx.simulate_keystrokes("tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), esperado);
    }
    assert_eq!(decisoes(), Vec::<String>::new(), "andar entre os botões não decide nada");

    // Com a lista de arquivadas por cima, os cartões da tarefa que ficou por baixo saem da
    // tela e ficam sem botões: nem Tab nem Enter nem Espaço decidem o que a pessoa não vê.
    clicar(&mut cx, "ver-arquivadas");
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
    assert!(na_tela(&mut cx, "arquivadas") && !na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "pedido-pendente"));
    cx.simulate_keystrokes("tab enter tab space");
    cx.run_until_parked();
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    assert_eq!(decisoes(), Vec::<String>::new(), "sem cartão na tela, nada se decide");
    clicar(&mut cx, "fechar-arquivadas");
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM, PEDIDO_DOIS]);
    cx.simulate_keystrokes("tab");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_botao(PEDIDO_UM, DecisaoAprovacaoDecisao::Aprovar));

    // Enter no "Aprovar" do primeiro cartão decide o primeiro pedido, e só ele.
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "o primeiro pedido aprovado", |janela| {
        estado(janela, PEDIDO_UM) == Some(AprovacaoEstado::Aprovada) && aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty())
    });
    assert_eq!(decisoes(), vec![decisao_do(PEDIDO_UM)], "uma decisão, e a do pedido do botão");

    // O cartão que ficou é agora o primeiro com botões, mas o teclado não foi para o botão
    // dele: ficou na janela. Enter e Espaço, agora, não decidem o outro pedido.
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_DOIS]);
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    assert!(teclado_na_janela(&janela, &mut cx));
    cx.simulate_keystrokes("enter space enter");
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert_eq!(estado(janela, PEDIDO_DOIS), Some(AprovacaoEstado::Pendente));
        assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
    });
    assert_eq!(decisoes(), vec![decisao_do(PEDIDO_UM)], "o pedido do outro cartão continua à espera da pessoa");

    // Para decidir o outro, a pessoa vai até o botão dele: Tab, Tab, e Espaço no "Negar".
    cx.simulate_keystrokes("tab tab");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_botao(PEDIDO_DOIS, DecisaoAprovacaoDecisao::Negar));
    cx.simulate_keystrokes("space");
    esperar(&mut cx, &janela, "o segundo pedido negado", |janela| estado(janela, PEDIDO_DOIS) == Some(AprovacaoEstado::Negada));
    assert_eq!(decisoes(), vec![decisao_do(PEDIDO_UM), decisao_do(PEDIDO_DOIS)]);
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
    assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "pedido-pendente"));

    // Na conversa do bot, só o pedido feito nela tem cartão; o das tarefas é a linha que leva à tarefa.
    clicar(&mut cx, "bot-0");
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_QUATRO]);
    assert!(na_tela(&mut cx, "tarefa-do-bot") && na_tela(&mut cx, "abrir-tarefa-do-bot") && na_tela(&mut cx, "aprovar"));
    for esperado in
        [no_botao(PEDIDO_QUATRO, DecisaoAprovacaoDecisao::Aprovar), no_botao(PEDIDO_QUATRO, DecisaoAprovacaoDecisao::Negar), None]
    {
        cx.simulate_keystrokes("tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), esperado);
    }

    // "Abrir a tarefa" leva à tarefa que o bot roda, onde nada mais espera a pessoa.
    clicar(&mut cx, "abrir-tarefa-do-bot");
    esperar(&mut cx, &janela, "a primeira tarefa aberta de novo", |janela| {
        no_quadro(janela) == Some(AMBIENTE_UM) && id_da_tarefa_na_tela(janela) == Some(TAREFA_UM)
    });
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(estado(janela, PEDIDO_TRES), Some(AprovacaoEstado::Pendente));
        assert_eq!(estado(janela, PEDIDO_QUATRO), Some(AprovacaoEstado::Pendente));
    });
    assert_eq!(decisoes(), vec![decisao_do(PEDIDO_UM), decisao_do(PEDIDO_DOIS)]);
}

#[gpui::test]
fn o_aviso_de_uma_tarefa_que_o_app_nao_conhece_busca_a_tarefa_e_sem_ela_leva_a_conversa_do_bot(cx: &mut TestAppContext) {
    // A foto não traz tarefa nenhuma: o app só as conhece se buscar uma a uma.
    let existe = Arc::new(AtomicBool::new(false));
    let do_servidor = existe.clone();
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| {
            let ambientes = [ambiente_de_mentira(AMBIENTE_UM, "Loja"), ambiente_de_mentira(AMBIENTE_DOIS, "Site")];
            foto_de_mentira(caminho, &ambientes, &[], true)
        },
        move |metodo, caminho| {
            if metodo != "GET" {
                None
            } else if caminho == format!("/v1/tarefas/{TAREFA_UM}") && do_servidor.load(Ordering::SeqCst) {
                Some(RespostaFalsa::json(200, &tarefa_de_mentira(TAREFA_UM, "rodando")))
            } else if caminho == format!("/v1/tarefas/{TAREFA_DOIS}") {
                Some(RespostaFalsa::json(200, &tarefa_de_mentira(TAREFA_DOIS, "rodando")))
            } else if caminho == format!("/v1/tarefas/{TAREFA_TRES}") {
                Some(RespostaFalsa::json(401, RECUSA_DO_TOKEN))
            } else {
                None
            }
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let credencial = credencial_da(&janela, &mut cx);
    let buscas = |tarefa_id: &str| chegaram(&falso, &format!("GET /v1/tarefas/{tarefa_id} "));
    clicar(&mut cx, "ambiente-1");
    janela.read_with(&cx, |janela, _| assert_eq!(no_quadro(janela), Some(AMBIENTE_DOIS)));

    // O pedido de uma tarefa cujos eventos se perderam: o app sabe do pedido, não da tarefa.
    cx.deactivate_window();
    cx.run_until_parked();
    let pedido = pedido_de_tarefa(PEDIDO_UM, Some(TAREFA_UM), AprovacaoEstado::Pendente, 2);
    chegar_do_fluxo(&janela, &mut cx, Evento::AprovacaoPedida { aprovacao: pedido });
    let avisos = cx.shown_system_notifications();
    assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");
    let clique = || SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None };

    // A busca da tarefa falha: a pessoa vai à conversa do bot, que diz o que houve. O cartão
    // do pedido não está lá.
    cx.simulate_system_notification_response(clique());
    esperar(&mut cx, &janela, "a conversa do bot, sem a tarefa", |janela| no_quadro(janela).is_none() && aviso_da_sessao(janela).is_some());
    assert_eq!(buscas(TAREFA_UM), 1);
    assert!(na_tela(&mut cx, "enviar") && na_tela(&mut cx, "aviso-da-sessao"));
    assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "pedido-pendente") && !na_tela(&mut cx, "tarefa-aberta"));
    janela.read_with(&cx, |janela, _| {
        let sessao = aberta(janela).expect("sessão");
        assert_eq!(sessao.selecionado.as_deref(), Some(BOT_DE_MENTIRA));
        assert!(sessao.aprovacoes.tarefa_tem_pendente(TAREFA_UM) && coluna_no_app(janela, TAREFA_UM).is_none());
    });
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());

    // Agora o servidor entrega a tarefa: o mesmo clique a busca, e o quadro do ambiente dela
    // abre com ela e com o cartão do pedido.
    existe.store(true, Ordering::SeqCst);
    cx.simulate_system_notification_response(clique());
    esperar(&mut cx, &janela, "a tarefa aberta no quadro dela", |janela| {
        no_quadro(janela) == Some(AMBIENTE_UM)
            && tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.tarefa_id == TAREFA_UM && tarefa.carga_da_conversa == Carga::Pronta)
    });
    assert_eq!(buscas(TAREFA_UM), 2);
    janela.read_with(&cx, |janela, _| assert_eq!(coluna_no_app(janela, TAREFA_UM), Some(ColunaDaTarefa::Rodando)));
    assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "enviar"));
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM]);
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);

    // Conhecida a tarefa, o clique seguinte não busca nada: ela já está aberta.
    cx.simulate_system_notification_response(clique());
    cx.run_until_parked();
    assert_eq!(buscas(TAREFA_UM), 2);
    janela.read_with(&cx, |janela, _| assert_eq!((no_quadro(janela), id_da_tarefa_na_tela(janela)), (Some(AMBIENTE_UM), Some(TAREFA_UM))));

    // A tarefa que chega depois de a pessoa ir a outro lugar não a tira de lá.
    janela.update(&mut cx, |janela, cx| {
        janela.ir_a_tarefa(&credencial, TAREFA_DOIS, None, BOT_DE_MENTIRA, cx);
        janela.abrir_quadro(&credencial, AMBIENTE_DOIS.into(), cx);
    });
    esperar_fora(&mut cx, "a busca da segunda tarefa", || buscas(TAREFA_DOIS) == 1);
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| assert_eq!((no_quadro(janela), id_da_tarefa_na_tela(janela)), (Some(AMBIENTE_DOIS), None)));
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "tarefa-aberta"));

    // A recusa do token, também nesta busca, desfaz o pareamento.
    janela.update(&mut cx, |janela, cx| janela.ir_a_tarefa(&credencial, TAREFA_TRES, None, BOT_DE_MENTIRA, cx));
    esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
    assert_eq!(buscas(TAREFA_TRES), 1);
}

fn leitura_da_tarefa(janela: &Janela) -> &Leitura {
    &tarefa_na_tela(janela).expect("tarefa aberta").leitura
}

/// Rola a conversa da tarefa até o começo com a roda do mouse, como a pessoa faz para ler o que veio antes.
fn rolar_a_tarefa_ao_comeco(cx: &mut VisualTestContext) {
    let lista = area(cx, "conversa-da-tarefa");
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: lista.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(1_000_000.))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_conversa_da_tarefa_carrega_as_mensagens_anteriores_e_so_desce_sozinha_com_a_pessoa_no_fim(cx: &mut TestAppContext) {
    // 52 mensagens, duas a mais do que cabe numa página.
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "concluida")], true),
        |_, caminho| match caminho.strip_prefix(format!("/v1/tarefas/{TAREFA_UM}").as_str())? {
            "/mensagens" => Some(pagina_de_mentira(3..=52, true)),
            "/mensagens?antes=3" => Some(pagina_de_mentira(1..=2, false)),
            "/passagens" => Some(passagens_de_mentira(TAREFA_UM, 3)),
            _ => None,
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "tarefa-concluida-0");
    esperar(&mut cx, &janela, "a página mais recente da tarefa", |janela| {
        tarefa_carregada(janela, TAREFA_UM) && seqs_da_tarefa(janela).len() == limites::MENSAGENS_POR_PAGINA
    });
    janela.read_with(&cx, |janela, _| assert_eq!(seqs_da_tarefa(janela), (3..=52).collect::<Vec<_>>()));
    // A conversa abre no fim: não há por que descer.
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| assert!(no_fim(&leitura_da_tarefa(janela).rolagem)));
    assert!(!na_tela(&mut cx, "tarefa-descer"));

    // No começo estão o histórico e o botão que busca o que veio antes; o de descer aparece.
    rolar_a_tarefa_ao_comeco(&mut cx);
    assert!(na_tela(&mut cx, "tarefa-descer") && na_tela(&mut cx, "tarefa-carregar-anteriores"));
    let (lista, historico_na_tela) = (area(&mut cx, "conversa-da-tarefa"), area(&mut cx, "historico-da-tarefa"));
    assert!(lista.intersects(&historico_na_tela), "o histórico está à vista: {historico_na_tela:?} em {lista:?}");
    clicar(&mut cx, "tarefa-carregar-anteriores");
    esperar(&mut cx, &janela, "a página anterior na conversa", |janela| seqs_da_tarefa(janela).len() == 52);
    janela.read_with(&cx, |janela, _| {
        let aberta = tarefa_na_tela(janela).expect("tarefa aberta");
        assert_eq!(seqs_da_tarefa(janela), (1..=52).collect::<Vec<_>>(), "todas as mensagens, uma vez cada, em ordem");
        assert!(!aberta.conversa.tem_mais && !aberta.carregando_anteriores);
        // A leitura continua onde estava: no alto da lista está a mensagem que era a primeira,
        // depois do bloco do histórico e das duas que chegaram.
        assert_eq!(aberta.leitura.rolagem.top_item(), 3);
        assert_eq!(aviso_do_quadro(janela), None);
    });
    assert!(!na_tela(&mut cx, "tarefa-carregar-anteriores"), "sem mais nada antes, o botão some");
    assert_eq!(chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/mensagens?antes=3 ")), 1);

    // A mensagem que termina em outra tarefa não é desta conversa.
    let terminar = |cx: &mut VisualTestContext, tarefa_id: &str, seq: u64| {
        let mensagem = Mensagem { tarefa_id: Some(tarefa_id.into()), ..mensagem_da_tarefa(seq) };
        chegar_do_fluxo(&janela, cx, Evento::TarefaTurnoTerminado { tarefa_id: tarefa_id.into(), mensagem });
    };
    terminar(&mut cx, TAREFA_DOIS, 53);
    janela.read_with(&cx, |janela, _| assert!(seqs_da_tarefa(janela).len() == 52 && !leitura_da_tarefa(janela).novidade_abaixo));

    // A que chega nesta, com a pessoa lendo lá em cima, não rola nada: o botão de descer avisa.
    terminar(&mut cx, TAREFA_UM, 53);
    janela.read_with(&cx, |janela, _| {
        let leitura = leitura_da_tarefa(janela);
        assert_eq!(seqs_da_tarefa(janela).len(), 53);
        assert!(leitura.novidade_abaixo && !no_fim(&leitura.rolagem));
        assert_eq!(leitura.rolagem.top_item(), 3);
    });
    clicar(&mut cx, "tarefa-descer");
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        let leitura = leitura_da_tarefa(janela);
        assert!(no_fim(&leitura.rolagem) && !leitura.novidade_abaixo);
    });
    assert!(!na_tela(&mut cx, "tarefa-descer"));

    // Com a pessoa no fim, o que chega leva a conversa junto.
    terminar(&mut cx, TAREFA_UM, 54);
    janela.read_with(&cx, |janela, _| {
        let leitura = leitura_da_tarefa(janela);
        assert_eq!(seqs_da_tarefa(janela).len(), 54);
        assert!(no_fim(&leitura.rolagem) && !leitura.novidade_abaixo);
    });
    assert!(!na_tela(&mut cx, "tarefa-descer"));
}

#[gpui::test]
fn o_historico_da_tarefa_aberta_e_buscado_de_novo_quando_ela_muda_de_coluna_pela_resposta_e_pelo_evento(cx: &mut TestAppContext) {
    // O servidor de mentira lembra quantas passagens a primeira tarefa já fez.
    let passos = Arc::new(AtomicUsize::new(1));
    let (da_foto, das_rotas) = (passos.clone(), passos.clone());
    let falso = servidor_com_rotas(
        fluxo_parado,
        move |caminho| {
            let coluna = ["backlog", "pronta", "rodando"][da_foto.load(Ordering::SeqCst) - 1];
            let tarefas = [tarefa_de_mentira(TAREFA_UM, coluna), tarefa_de_mentira(TAREFA_DOIS, "concluida")];
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
        },
        move |metodo, caminho| {
            if caminho == format!("/v1/tarefas/{TAREFA_UM}/passagens") {
                Some(passagens_de_mentira(TAREFA_UM, das_rotas.load(Ordering::SeqCst)))
            } else if metodo == "POST" && caminho == format!("/v1/tarefas/{TAREFA_UM}/mover") {
                das_rotas.store(2, Ordering::SeqCst);
                Some(RespostaFalsa::json(200, &tarefa_de_mentira(TAREFA_UM, "pronta")))
            } else {
                None
            }
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let buscas = || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/passagens "));
    clicar(&mut cx, "tarefa-backlog-0");
    esperar(&mut cx, &janela, "a primeira tarefa aberta", |janela| tarefa_carregada(janela, TAREFA_UM));
    janela.read_with(&cx, |janela, _| assert_eq!(historico(janela), ["Backlog · criada"]));
    assert_eq!(buscas(), 1);

    // Pela resposta: o fluxo de eventos deste servidor não conta nada, e só a resposta do
    // pedido diz que a tarefa mudou de coluna.
    clicar(&mut cx, "tarefa-por-na-fila");
    esperar(&mut cx, &janela, "a passagem para Pronta no histórico", |janela| historico(janela).len() == 2);
    janela.read_with(&cx, |janela, _| {
        assert_eq!(historico(janela), ["Backlog · criada", "Pronta · movida pela pessoa"]);
        assert_eq!(coluna_no_app(janela, TAREFA_UM), Some(ColunaDaTarefa::Pronta));
    });
    assert_eq!(buscas(), 2);

    // Pelo evento: a fila chama a tarefa.
    let salvar = |cx: &mut VisualTestContext, tarefa_id: &str, mudar: &dyn Fn(&mut Tarefa)| {
        let mut tarefa =
            janela.read_with(cx, |janela, _| aberta(janela).and_then(|sessao| sessao.quadro.tarefa(tarefa_id).cloned()).expect("tarefa"));
        mudar(&mut tarefa);
        tarefa.atualizada_em += 1;
        chegar_do_fluxo(&janela, cx, Evento::TarefaSalva { tarefa });
    };
    passos.store(3, Ordering::SeqCst);
    salvar(&mut cx, TAREFA_UM, &|tarefa: &mut Tarefa| tarefa.coluna = ColunaDaTarefa::Rodando);
    esperar(&mut cx, &janela, "a passagem para Rodando no histórico", |janela| historico(janela).len() == 3);
    janela.read_with(&cx, |janela, _| assert_eq!(ultima_do_historico(janela).as_deref(), Some("Rodando · chamada pela fila")));
    assert_eq!(buscas(), 3);
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-parar"]);

    // O evento que não troca a coluna da tarefa, e a troca de coluna de outra, não pedem o histórico desta.
    salvar(&mut cx, TAREFA_UM, &|tarefa: &mut Tarefa| tarefa.titulo = "Outro título".into());
    salvar(&mut cx, TAREFA_DOIS, &|tarefa: &mut Tarefa| tarefa.coluna = ColunaDaTarefa::Falhou);
    janela.read_with(&cx, |janela, _| assert_eq!(coluna_no_app(janela, TAREFA_DOIS), Some(ColunaDaTarefa::Falhou)));
    assert_eq!(buscas(), 3);
}

#[gpui::test]
fn a_resposta_de_uma_abertura_velha_e_descartada_e_o_aviso_de_eventos_perdidos_refaz_a_tarefa_aberta(cx: &mut TestAppContext) {
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| {
            let tarefas = [tarefa_de_mentira(TAREFA_UM, "backlog"), tarefa_de_mentira(TAREFA_DOIS, "concluida")];
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
        },
        |_, caminho| {
            if caminho.ends_with("/passagens") {
                Some(passagens_de_mentira(TAREFA_UM, 1))
            } else {
                caminho.ends_with("/tarefas/arquivadas").then(|| RespostaFalsa::json(200, r#"{"tarefas":[],"temMais":false}"#))
            }
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let credencial = credencial_da(&janela, &mut cx);
    let mensagens = || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/mensagens "));
    let passagens = || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/passagens "));

    // A pessoa abre a tarefa, volta às colunas e abre de novo: são duas aberturas.
    clicar(&mut cx, "tarefa-backlog-0");
    esperar(&mut cx, &janela, "a primeira tarefa aberta", |janela| tarefa_carregada(janela, TAREFA_UM));
    let velha = abertura_na_tela(&janela, &mut cx);
    clicar(&mut cx, "voltar-ao-quadro");
    clicar(&mut cx, "tarefa-backlog-0");
    esperar(&mut cx, &janela, "a primeira tarefa aberta de novo", |janela| tarefa_carregada(janela, TAREFA_UM));
    let nova = abertura_na_tela(&janela, &mut cx);
    assert_ne!(velha, nova);
    assert_eq!((mensagens(), passagens()), (2, 2));

    // O que uma resposta traria: uma página com mais para trás e um pedido resolvido, e um histórico de duas passagens.
    let pagina = || ListaMensagens {
        mensagens: vec![mensagem_da_tarefa(7), mensagem_da_tarefa(8)],
        tem_mais: true,
        aprovacoes: Some(vec![Aprovacao {
            mensagem_id: "mensagem00000008".into(),
            ..pedido_de_tarefa(PEDIDO_UM, Some(TAREFA_UM), AprovacaoEstado::Aprovada, 2)
        }]),
    };
    let passagem = |seq: u64, para: ColunaDaTarefa, causa: &str| PassagemDaTarefa {
        id: format!("passagem0000000{seq}"),
        tarefa_id: TAREFA_UM.into(),
        seq,
        de: None,
        para,
        causa: causa.into(),
        mensagem_id: None,
        nota: None,
        criada_em: seq,
    };
    let duas = || ListaPassagens {
        passagens: vec![passagem(1, ColunaDaTarefa::Backlog, "criada"), passagem(2, ColunaDaTarefa::Pronta, "pessoa")],
    };
    let como_abriu = |janela: &Janela| {
        let aberta_agora = tarefa_na_tela(janela).expect("tarefa aberta");
        assert!(aberta_agora.conversa.mensagens.is_empty() && !aberta_agora.conversa.tem_mais);
        assert_eq!((aberta_agora.carga_da_conversa, aberta_agora.carga_do_historico), (Carga::Pronta, Carga::Pronta));
        assert_eq!(historico(janela), ["Backlog · criada"]);
        assert!(aberta(janela).is_some_and(|sessao| sessao.aprovacoes.obter(PEDIDO_UM).is_none()));
        assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None));
    };

    // As respostas da abertura que fechou não mexem na de agora: nem a página, nem as
    // anteriores, nem o histórico, nem a falha.
    let pedido_do_historico = janela.read_with(&cx, |janela, _| tarefa_na_tela(janela).expect("tarefa aberta").pedido_do_historico);
    janela.update(&mut cx, |janela, cx| {
        janela.ao_receber_pagina_da_tarefa(&credencial, velha, TAREFA_UM, Ok(pagina()), cx);
        janela.ao_receber_anteriores_da_tarefa(&credencial, velha, TAREFA_UM, 7, Ok(pagina()), cx);
        janela.ao_receber_passagens(&credencial, velha, TAREFA_UM, pedido_do_historico, Ok(duas()), cx);
        janela.ao_receber_pagina_da_tarefa(&credencial, velha, TAREFA_UM, Err(ErroApi::Rede("caiu".into())), cx);
        janela.ao_receber_passagens(&credencial, velha, TAREFA_UM, pedido_do_historico, Err(ErroApi::Rede("caiu".into())), cx);
        // A resposta de outra tarefa, com a abertura desta, também não.
        janela.ao_receber_pagina_da_tarefa(&credencial, nova, TAREFA_DOIS, Ok(pagina()), cx);
        // E, do histórico, só vale a resposta do último pedido.
        janela.ao_receber_passagens(&credencial, nova, TAREFA_UM, pedido_do_historico - 1, Ok(duas()), cx);
        como_abriu(janela);
    });
    assert!(!na_tela(&mut cx, "tarefa-buscar-de-novo") && !na_tela(&mut cx, "pedido-resolvido"));

    // O servidor avisa que o app perdeu eventos: a conversa e o histórico da tarefa aberta são
    // pedidos de novo, e o que foi pedido antes do aviso deixa de valer.
    chegar_do_fluxo(&janela, &mut cx, Evento::Ressincronizar);
    esperar_fora(&mut cx, "a conversa e o histórico pedidos de novo", || (mensagens(), passagens()) == (3, 3));
    esperar(&mut cx, &janela, "a tarefa aberta, refeita", |janela| tarefa_carregada(janela, TAREFA_UM));
    let refeita = abertura_na_tela(&janela, &mut cx);
    assert_ne!(nova, refeita);
    janela.update(&mut cx, |janela, cx| {
        janela.ao_receber_pagina_da_tarefa(&credencial, nova, TAREFA_UM, Ok(pagina()), cx);
        janela.ao_receber_passagens(&credencial, nova, TAREFA_UM, pedido_do_historico, Ok(duas()), cx);
        como_abriu(janela);
    });

    // Com a abertura de agora, as mesmas respostas entram.
    let pedido_do_historico = janela.read_with(&cx, |janela, _| tarefa_na_tela(janela).expect("tarefa aberta").pedido_do_historico);
    janela.update(&mut cx, |janela, cx| {
        janela.ao_receber_pagina_da_tarefa(&credencial, refeita, TAREFA_UM, Ok(pagina()), cx);
        janela.ao_receber_passagens(&credencial, refeita, TAREFA_UM, pedido_do_historico, Ok(duas()), cx);
    });
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert_eq!(seqs_da_tarefa(janela), [7, 8]);
        assert!(tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.conversa.tem_mais));
        assert_eq!(historico(janela), ["Backlog · criada", "Pronta · movida pela pessoa"]);
        let resolvido = aberta(janela).and_then(|sessao| sessao.aprovacoes.obter(PEDIDO_UM)).map(|aprovacao| aprovacao.estado);
        assert_eq!(resolvido, Some(AprovacaoEstado::Aprovada));
    });
    assert!(na_tela(&mut cx, "pedido-resolvido") && na_tela(&mut cx, "tarefa-carregar-anteriores"));

    // A lista de arquivadas também é de quem a pediu: a resposta de uma lista que a pessoa
    // fechou não entra na que ela abriu depois.
    let lista_aberta = |janela: &Janela| {
        let Some(Lugar::Quadro(aberto)) = aberta(janela).map(|sessao| &sessao.lugar) else { return None };
        aberto.arquivadas.as_ref().filter(|arquivadas| arquivadas.carga == Carga::Pronta).map(|arquivadas| arquivadas.abertura)
    };
    clicar(&mut cx, "ver-arquivadas");
    esperar(&mut cx, &janela, "a lista de arquivadas", |janela| lista_aberta(janela).is_some());
    let lista_velha = janela.read_with(&cx, |janela, _| lista_aberta(janela)).expect("a lista aberta");
    clicar(&mut cx, "fechar-arquivadas");
    clicar(&mut cx, "ver-arquivadas");
    esperar(&mut cx, &janela, "a lista de arquivadas, aberta de novo", |janela| lista_aberta(janela).is_some());
    let lista_nova = janela.read_with(&cx, |janela, _| lista_aberta(janela)).expect("a lista aberta de novo");
    assert_ne!(lista_velha, lista_nova);
    let arquivada = janela.read_with(&cx, |janela, _| {
        let tarefa = aberta(janela).and_then(|sessao| sessao.quadro.tarefa(TAREFA_DOIS)).cloned().expect("a segunda tarefa");
        Tarefa { titulo: "Arquivada".into(), arquivada_em: Some(9), ..tarefa }
    });
    janela.update(&mut cx, |janela, cx| {
        janela.ao_listar_arquivadas(
            &credencial,
            lista_velha,
            Ok(ListaTarefasArquivadas { tarefas: vec![arquivada.clone()], tem_mais: false }),
            cx,
        );
        janela.ao_listar_arquivadas(&credencial, lista_velha, Err(ErroApi::Rede("caiu".into())), cx);
        assert_eq!(titulos_das_arquivadas(janela), Some(Vec::new()));
        janela.ao_listar_arquivadas(
            &credencial,
            lista_nova,
            Ok(ListaTarefasArquivadas { tarefas: vec![arquivada.clone()], tem_mais: false }),
            cx,
        );
        assert_eq!(titulos_das_arquivadas(janela), Some(vec!["Arquivada".to_owned()]));
    });
}

#[gpui::test]
fn com_a_busca_da_tarefa_falhando_o_painel_avisa_e_buscar_de_novo_pede_so_o_que_falhou(cx: &mut TestAppContext) {
    let (com_conversa, com_historico) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (da_conversa, do_historico) = (com_conversa.clone(), com_historico.clone());
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "backlog")], true),
        move |_, caminho| match caminho.strip_prefix(format!("/v1/tarefas/{TAREFA_UM}").as_str())? {
            "/mensagens" if !da_conversa.load(Ordering::SeqCst) => Some(RespostaFalsa::json(404, NAO_ENCONTRADO)),
            "/passagens" if do_historico.load(Ordering::SeqCst) => Some(passagens_de_mentira(TAREFA_UM, 1)),
            _ => None,
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let pedidos_de = |o_que: &str| chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/{o_que} "));
    let cargas = |janela: &Janela| tarefa_na_tela(janela).map(|tarefa| (tarefa.carga_da_conversa, tarefa.carga_do_historico));

    // Nem a conversa nem o histórico vêm: o painel abre assim mesmo, diz e oferece buscar de novo.
    clicar(&mut cx, "tarefa-backlog-0");
    esperar(&mut cx, &janela, "as duas buscas falharam", |janela| cargas(janela) == Some((Carga::Falhou, Carga::Falhou)));
    assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "tarefa-sem-tudo") && na_tela(&mut cx, "tarefa-buscar-de-novo"));
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-por-na-fila", "tarefa-editar", "tarefa-arquivar"]);
    janela.read_with(&cx, |janela, _| assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None)));
    assert_eq!((pedidos_de("mensagens"), pedidos_de("passagens")), (1, 1));

    // A conversa volta, o histórico ainda não: o botão pede os dois, e o aviso continua.
    com_conversa.store(true, Ordering::SeqCst);
    clicar(&mut cx, "tarefa-buscar-de-novo");
    esperar(&mut cx, &janela, "a conversa veio, o histórico não", |janela| cargas(janela) == Some((Carga::Pronta, Carga::Falhou)));
    assert_eq!((pedidos_de("mensagens"), pedidos_de("passagens")), (2, 2));
    assert!(na_tela(&mut cx, "tarefa-sem-tudo") && na_tela(&mut cx, "tarefa-buscar-de-novo"));

    // Agora só o histórico é pedido de novo; com ele, o aviso sai.
    com_historico.store(true, Ordering::SeqCst);
    clicar(&mut cx, "tarefa-buscar-de-novo");
    esperar(&mut cx, &janela, "o histórico veio", |janela| tarefa_carregada(janela, TAREFA_UM));
    assert_eq!((pedidos_de("mensagens"), pedidos_de("passagens")), (2, 3));
    janela.read_with(&cx, |janela, _| assert_eq!(historico(janela), ["Backlog · criada"]));
    assert!(!na_tela(&mut cx, "tarefa-sem-tudo") && !na_tela(&mut cx, "tarefa-buscar-de-novo"));

    // A lista de arquivadas que o servidor não entrega diz que não veio, e fechar volta à tarefa.
    clicar(&mut cx, "ver-arquivadas");
    esperar(&mut cx, &janela, "a lista de arquivadas falhou", |janela| {
        let Some(Lugar::Quadro(aberto)) = aberta(janela).map(|sessao| &sessao.lugar) else { return false };
        aberto.arquivadas.as_ref().is_some_and(|arquivadas| arquivadas.carga == Carga::Falhou)
    });
    assert!(na_tela(&mut cx, "arquivadas") && na_tela(&mut cx, "arquivadas-sem-lista") && !na_tela(&mut cx, "arquivada-0"));
    assert_eq!(chegaram(&falso, &format!("GET /v1/ambientes/{AMBIENTE_UM}/tarefas/arquivadas ")), 1);
    clicar(&mut cx, "fechar-arquivadas");
    assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "arquivadas"));
    janela.read_with(&cx, |janela, _| assert_eq!(aviso_da_sessao(janela), None));
}

/// Abre o quadro num servidor de mentira que recusa o token numa rota de leitura.
fn abrir_com_a_rota_recusada(recusada: fn(&str) -> bool, cx: &mut TestAppContext) -> (ServidorFalso, Entity<Janela>, VisualTestContext) {
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "backlog")], true),
        move |_, caminho| recusada(caminho).then(|| RespostaFalsa::json(401, RECUSA_DO_TOKEN)),
    );
    let (janela, cx) = abrir_o_quadro_no_falso(&falso, cx);
    (falso, janela, cx)
}

#[gpui::test]
fn a_recusa_do_token_no_historico_da_tarefa_aberta_desfaz_o_pareamento(cx: &mut TestAppContext) {
    let (_falso, janela, mut cx) = abrir_com_a_rota_recusada(|caminho| caminho.ends_with("/passagens"), cx);
    clicar(&mut cx, "tarefa-backlog-0");
    esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
}

#[gpui::test]
fn a_recusa_do_token_na_conversa_da_tarefa_aberta_desfaz_o_pareamento(cx: &mut TestAppContext) {
    let (_falso, janela, mut cx) =
        abrir_com_a_rota_recusada(|caminho| caminho.contains("/v1/tarefas/") && caminho.ends_with("/mensagens"), cx);
    clicar(&mut cx, "tarefa-backlog-0");
    esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
}

#[gpui::test]
fn a_recusa_do_token_na_lista_de_arquivadas_desfaz_o_pareamento(cx: &mut TestAppContext) {
    let (falso, janela, mut cx) = abrir_com_a_rota_recusada(|caminho| caminho.ends_with("/tarefas/arquivadas"), cx);
    clicar(&mut cx, "ver-arquivadas");
    esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
    assert_eq!(chegaram(&falso, &format!("GET /v1/ambientes/{AMBIENTE_UM}/tarefas/arquivadas ")), 1);
}

// --- A revisão da entrega ---------------------------------------------------------------

/// O que o juiz de mentira escreveu na segunda reprovação: duas linhas, com o que pareceria marcação.
const NOTA_DO_JUIZ: &str = "Falta o rodapé.\n<b>Refaça</b> [aqui](http://exemplo.invalid).";

/// Os botões da tarefa aberta que espera a pessoa em Revisão.
const BOTOES_DA_REVISAO: [&str; 4] = ["tarefa-aprovar-entrega", "tarefa-rodar-de-novo", "tarefa-para-o-backlog", "tarefa-arquivar"];

const HISTORICO_ATE_A_PESSOA: [&str; 5] = [
    "Revisão · o bot terminou",
    "Pronta · entrega reprovada",
    "Rodando · chamada pela fila",
    "Revisão · o bot terminou",
    "Segue em Revisão · entrega reprovada de novo",
];

/// Uma tarefa do primeiro ambiente em Revisão, com o desfecho dado.
fn em_revisao_de_mentira(id: &str, desfecho: &str) -> String {
    tarefa_de_mentira(id, "revisao").replace(r#""desfecho":null"#, &format!(r#""desfecho":"{desfecho}""#))
}

/// As primeiras `quantas` passagens de uma tarefa reprovada duas vezes seguidas: a última
/// não sai de Revisão e leva a nota dele.
fn passagens_da_revisao_de_mentira(tarefa_id: &str, quantas: usize) -> RespostaFalsa {
    let nota = format!(r#""{}""#, NOTA_DO_JUIZ.replace('\n', "\\n").replace('"', "\\\""));
    let passos = [
        ("rodando", "revisao", "turno_completo", "null".to_owned()),
        ("revisao", "pronta", "revisao_reprovada", r#""Falta o rodapé.""#.to_owned()),
        ("pronta", "rodando", "fila", "null".to_owned()),
        ("rodando", "revisao", "turno_completo", "null".to_owned()),
        ("revisao", "revisao", "revisao_sem_acordo", nota),
    ];
    let passagens: Vec<String> = passos
        .iter()
        .take(quantas)
        .zip(1..)
        .map(|((de, para, causa, nota), seq)| {
            let mensagem = if seq == 4 { r#""mensagem00000004""# } else { "null" };
            format!(
                r#"{{"id":"passagem0000000{seq}","tarefaId":"{tarefa_id}","seq":{seq},"de":"{de}","para":"{para}","causa":"{causa}","mensagemId":{mensagem},"nota":{nota},"criadaEm":{seq}}}"#
            )
        })
        .collect();
    RespostaFalsa::json(200, &format!(r#"{{"passagens":[{}]}}"#, passagens.join(",")))
}

/// O que a tarefa aberta diz quando a segunda reprovação do juiz a deixou com a pessoa.
fn esperando_a_pessoa_com_a_nota(nota: &str) -> Option<RevisaoNaTela> {
    Some(RevisaoNaTela::EsperaVoce {
        motivo: "Espera você: entrega reprovada de novo.".into(),
        nota: Some(NotaDaPassagem { rotulo: COMENTARIO_DO_REVISOR, texto: nota.into() }),
    })
}

#[gpui::test]
fn em_revisao_o_cartao_diz_quem_a_tarefa_espera_e_so_a_tarefa_aberta_que_espera_a_pessoa_tem_botoes(cx: &mut TestAppContext) {
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| {
            let tarefas = [em_revisao_de_mentira(TAREFA_UM, "completa"), em_revisao_de_mentira(TAREFA_DOIS, "revisao_sem_acordo")];
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
        },
        |metodo, caminho| {
            if caminho == format!("/v1/tarefas/{TAREFA_UM}/passagens") {
                Some(passagens_da_revisao_de_mentira(TAREFA_UM, 1))
            } else if caminho == format!("/v1/tarefas/{TAREFA_DOIS}/passagens") {
                Some(passagens_da_revisao_de_mentira(TAREFA_DOIS, 5))
            } else if caminho == format!("/v1/tarefas/{TAREFA_DOIS}/mensagens") {
                Some(RespostaFalsa::json(
                    200,
                    &format!(
                        r#"{{"mensagens":[{{"id":"mensagem00000004","botId":"{BOT_DE_MENTIRA}","seq":4,"papel":"bot","texto":"Entrega","estado":"completa","criadaEm":4,"tarefaId":"{TAREFA_DOIS}"}}],"temMais":false}}"#
                    ),
                ))
            } else if metodo == "POST" && caminho.starts_with("/v1/tarefas/") {
                // Outro aparelho já mandou a tarefa rodar de novo, ela voltou à Revisão, e nenhum
                // desses eventos chegou a este app: no servidor, é o juiz que ela espera.
                Some(recusa_de_mentira("tarefa_em_revisao"))
            } else {
                None
            }
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let pedidos = || chegaram(&falso, "POST /v1/tarefas/");

    // Os dois cartões na coluna, cada um com o selo de quem a tarefa espera, e nenhum com botão.
    assert!(na_tela(&mut cx, "coluna-revisao") && na_tela(&mut cx, "tarefa-revisao-0") && na_tela(&mut cx, "tarefa-revisao-1"));
    assert!(na_tela(&mut cx, "selo-revisao-0") && na_tela(&mut cx, "selo-revisao-1"));
    assert!(!na_tela(&mut cx, "acao-revisao-0") && !na_tela(&mut cx, "acao-revisao-1"));
    janela.read_with(&cx, |janela, _| {
        assert_eq!(selo_no_app(janela, TAREFA_UM), Some(Selo::AguardaParecer));
        assert_eq!(selo_no_app(janela, TAREFA_DOIS), Some(Selo::EsperaVoce));
    });
    // A que espera a pessoa chama por ela com a cor de aviso; a que espera o juiz, não.
    assert!(cor_do_selo(&Selo::EsperaVoce) == tema::estado_de_aviso() && cor_do_selo(&Selo::AguardaParecer) != tema::estado_de_aviso());

    // Das colunas, nem o caminho do botão aprova a entrega: a tarefa não está aberta.
    janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(TAREFA_DOIS, Acao::AprovarEntrega, cx));
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_DOIS))));
    assert_eq!(pedidos(), 0);

    // A que espera o juiz, aberta: a frase diz que ele está revisando, e não há botão nenhum.
    clicar(&mut cx, "tarefa-revisao-0");
    esperar(&mut cx, &janela, "a tarefa do juiz aberta", |janela| tarefa_carregada(janela, TAREFA_UM));
    assert!(na_tela(&mut cx, "revisao-da-tarefa") && na_tela(&mut cx, "selo-da-tarefa") && !na_tela(&mut cx, "nota-da-revisao"));
    assert!(botoes_da_tarefa(&mut cx).is_empty());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(revisao_da_tarefa_na_tela(janela), Some(RevisaoNaTela::AguardaParecer));
        assert_eq!(historico(janela), HISTORICO_ATE_A_PESSOA[..1]);
    });
    // Nem o caminho dos botões move, edita ou arquiva a tarefa que o juiz está revisando.
    for acao in [Acao::AprovarEntrega, Acao::RodarDeNovo, Acao::VoltarAoBacklog, Acao::Editar, Acao::Arquivar] {
        janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(TAREFA_UM, acao, cx));
    }
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
    assert_eq!(pedidos(), 0);

    // A que espera a pessoa, aberta: o motivo, a nota inteira com o rótulo de quem a escreveu, e os botões.
    clicar(&mut cx, "voltar-ao-quadro");
    clicar(&mut cx, "tarefa-revisao-1");
    esperar(&mut cx, &janela, "a tarefa da pessoa aberta", |janela| tarefa_carregada(janela, TAREFA_DOIS));
    assert!(na_tela(&mut cx, "revisao-da-tarefa") && na_tela(&mut cx, "nota-da-revisao") && na_tela(&mut cx, "selo-da-tarefa"));
    assert_eq!(botoes_da_tarefa(&mut cx), BOTOES_DA_REVISAO);
    janela.read_with(&cx, |janela, _| {
        assert_eq!(revisao_da_tarefa_na_tela(janela), esperando_a_pessoa_com_a_nota(NOTA_DO_JUIZ));
        assert_eq!(historico(janela), HISTORICO_ATE_A_PESSOA);
        // No histórico, cada nota fica na passagem dela, como veio.
        let notas: Vec<String> = notas_do_historico(janela).into_iter().map(|nota| format!("{}: {}", nota.rotulo, nota.texto)).collect();
        assert_eq!(notas, ["Comentário do revisor: Falta o rodapé.".to_owned(), format!("Comentário do revisor: {NOTA_DO_JUIZ}")]);
    });
    // Os botões cabem no painel, e a nota não empurra a conversa para fora dele.
    let (painel, nota, conversa) = (area(&mut cx, "tarefa-aberta"), area(&mut cx, "nota-da-revisao"), area(&mut cx, "conversa-da-tarefa"));
    assert!(painel.top() <= nota.top() && nota.bottom() <= conversa.top() && conversa.bottom() <= painel.bottom(), "{nota:?} {conversa:?}");
    for botao in BOTOES_DA_REVISAO {
        let do_botao = area(&mut cx, botao);
        assert!(nota.bottom() <= do_botao.top() && do_botao.right() <= painel.right(), "{botao}: {do_botao:?}");
    }

    // Com a tela de templates por cima, a tarefa não está à vista, e a entrega não se aprova.
    clicar(&mut cx, "templates");
    assert!(!na_tela(&mut cx, "tarefa-aprovar-entrega"));
    janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(TAREFA_DOIS, Acao::AprovarEntrega, cx));
    cx.run_until_parked();
    assert_eq!(pedidos(), 0);
    clicar(&mut cx, "fechar-templates");

    // O clique em "Aprovar entrega" manda o pedido; a recusa do servidor vira frase, e a tarefa fica onde está.
    clicar(&mut cx, "tarefa-aprovar-entrega");
    esperar(&mut cx, &janela, "a frase da recusa", |janela| aviso_do_quadro(janela).is_some());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(
            aviso_do_quadro(janela).as_deref(),
            Some("A entrega aguarda o parecer da revisão. Espere a decisão para alterar a tarefa.")
        );
        assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_DOIS)));
        assert_eq!((coluna_no_app(janela, TAREFA_DOIS), aviso_da_sessao(janela)), (Some(ColunaDaTarefa::Revisao), None));
    });
    assert_eq!(chegaram(&falso, &format!("POST /v1/tarefas/{TAREFA_DOIS}/mover ")), 1);
    assert_eq!(pedidos(), 1);
}

#[gpui::test]
fn a_revisao_que_para_na_pessoa_sem_a_tarefa_trocar_de_coluna_traz_os_botoes_e_busca_o_historico_com_a_nota(cx: &mut TestAppContext) {
    // O servidor de mentira lembra quantas passagens a tarefa já fez.
    let passos = Arc::new(AtomicUsize::new(4));
    let das_rotas = passos.clone();
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| {
            let tarefas = [em_revisao_de_mentira(TAREFA_UM, "completa"), tarefa_de_mentira(TAREFA_DOIS, "concluida")];
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
        },
        move |_, caminho| {
            (caminho == format!("/v1/tarefas/{TAREFA_UM}/passagens"))
                .then(|| passagens_da_revisao_de_mentira(TAREFA_UM, das_rotas.load(Ordering::SeqCst)))
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let buscas = || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/passagens "));
    clicar(&mut cx, "tarefa-revisao-0");
    esperar(&mut cx, &janela, "a tarefa aberta, esperando o juiz", |janela| tarefa_carregada(janela, TAREFA_UM));
    assert!(botoes_da_tarefa(&mut cx).is_empty());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(revisao_da_tarefa_na_tela(janela), Some(RevisaoNaTela::AguardaParecer));
        assert_eq!(historico(janela), HISTORICO_ATE_A_PESSOA[..4]);
    });
    assert_eq!(buscas(), 1);

    // O juiz reprova de novo: o evento traz a mesma coluna e as mesmas tentativas, só com outro
    // desfecho. Ele vale, os botões aparecem, e o histórico é buscado de novo, com a passagem da nota.
    let salvar = |cx: &mut VisualTestContext, mudar: &dyn Fn(&mut Tarefa)| {
        let mut tarefa =
            janela.read_with(cx, |janela, _| aberta(janela).and_then(|sessao| sessao.quadro.tarefa(TAREFA_UM).cloned()).expect("tarefa"));
        mudar(&mut tarefa);
        tarefa.atualizada_em += 1;
        chegar_do_fluxo(&janela, cx, Evento::TarefaSalva { tarefa });
    };
    passos.store(5, Ordering::SeqCst);
    salvar(&mut cx, &|tarefa: &mut Tarefa| tarefa.desfecho = Some("revisao_sem_acordo".into()));
    janela.read_with(&cx, |janela, _| assert_eq!(selo_no_app(janela, TAREFA_UM), Some(Selo::EsperaVoce)));
    // Os botões já aparecem, mas a resposta ainda não chegou e a aprovação fica inativa.
    assert_eq!(botoes_da_tarefa(&mut cx), BOTOES_DA_REVISAO);
    esperar(&mut cx, &janela, "a passagem da nota no histórico", |janela| historico(janela).len() == 5);
    janela.read_with(&cx, |janela, _| {
        assert_eq!(historico(janela), HISTORICO_ATE_A_PESSOA);
        assert_eq!(revisao_da_tarefa_na_tela(janela), esperando_a_pessoa_com_a_nota(NOTA_DO_JUIZ));
    });
    assert!(na_tela(&mut cx, "nota-da-revisao"));
    clicar(&mut cx, "tarefa-aprovar-entrega");
    janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(TAREFA_UM, Acao::AprovarEntrega, cx));
    cx.run_until_parked();
    assert_eq!(chegaram(&falso, "POST /v1/tarefas/"), 0);
    assert_eq!(buscas(), 2);

    // O evento que não muda a coluna nem o desfecho não pede o histórico de novo.
    salvar(&mut cx, &|tarefa: &mut Tarefa| tarefa.titulo = "Outro título".into());
    janela.read_with(&cx, |janela, _| assert_eq!(revisao_da_tarefa_na_tela(janela), esperando_a_pessoa_com_a_nota(NOTA_DO_JUIZ)));
    assert_eq!(buscas(), 2);
}

/// Um template que pede a revisão do juiz, criado por outro aparelho.
fn template_com_revisao(credencial: &Credencial) -> Template {
    let entrada = TemplateEntrada {
        nome: "Com revisão".into(),
        instrucoes: None,
        revisao: Some(RevisaoDeTemplate::Juiz),
        revisor_bot_id: None,
        revisor_template_id: None,
    };
    enviar_direto(credencial, "/v1/templates", &entrada)
}

/// Outro aparelho cria uma tarefa do template e a põe na fila. Com `!juiz reprovada` na descrição,
/// o juiz do motor simulado a reprova todas as vezes.
fn por_na_fila_a_tarefa_que_o_juiz_reprova(
    credencial: &Credencial,
    ambiente: &Ambiente,
    bot: &Bot,
    template: &Template,
    titulo: &str,
) -> Tarefa {
    let entrada = TarefaEntrada {
        bot_id: bot.id.clone(),
        template_id: Some(template.id.clone()),
        titulo: titulo.into(),
        descricao: Some("!juiz reprovada".into()),
        prioridade: None,
    };
    let tarefa: Tarefa = enviar_direto(credencial, &format!("/v1/ambientes/{}/tarefas", ambiente.id), &entrada);
    let movimento = MovimentoDaTarefa { para: MovimentoDaTarefaPara::Pronta, tentativa: None };
    enviar_direto(credencial, &format!("/v1/tarefas/{}/mover", tarefa.id), &movimento)
}

/// A nota que o juiz do motor simulado deixa em toda decisão.
const NOTA_DO_SIMULADO: &str = "resposta do motor simulado";

#[gpui::test]
fn a_tarefa_que_o_juiz_reprova_duas_vezes_espera_a_pessoa_que_aprova_a_entrega_ou_manda_rodar_de_novo(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let no_servidor = |tarefa: &Tarefa| tarefa_no_servidor(&credencial, tarefa);
    let passagens_no_servidor = |tarefa: &Tarefa| Api::new().listar_passagens(&credencial, &tarefa.id).expect("passagens").passagens;
    let livre = |janela: &Janela, tarefa: &Tarefa| aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(&tarefa.id));
    let parou_na_pessoa = |janela: &Janela, tarefa: &Tarefa, tentativas: u64| {
        selo_no_app(janela, &tarefa.id) == Some(Selo::EsperaVoce)
            && aberta(janela).and_then(|sessao| sessao.quadro.tarefa(&tarefa.id)).is_some_and(|tarefa| tarefa.tentativas == tentativas)
    };
    let template = template_com_revisao(&credencial);

    // A tarefa roda, o juiz reprova, ela roda de novo, e a segunda reprovação a deixa em Revisão.
    let primeira = por_na_fila_a_tarefa_que_o_juiz_reprova(&credencial, &ambiente, &bot, &template, "Primeira");
    esperar(&mut cx, &janela, "a primeira em Revisão, esperando a pessoa", |janela| parou_na_pessoa(janela, &primeira, 2));
    assert!(na_tela(&mut cx, "coluna-revisao") && na_tela(&mut cx, "tarefa-revisao-0") && na_tela(&mut cx, "selo-revisao-0"));
    assert!(!na_tela(&mut cx, "acao-revisao-0"), "aprovar a entrega não é botão de cartão");
    assert_eq!(no_servidor(&primeira).desfecho.as_deref(), Some("revisao_sem_acordo"));

    // Aberta: por que espera, a nota do juiz, os botões e o histórico inteiro da revisão.
    clicar(&mut cx, "tarefa-revisao-0");
    esperar(&mut cx, &janela, "a primeira aberta", |janela| tarefa_carregada(janela, &primeira.id));
    assert!(na_tela(&mut cx, "revisao-da-tarefa") && na_tela(&mut cx, "nota-da-revisao"));
    assert_eq!(botoes_da_tarefa(&mut cx), BOTOES_DA_REVISAO);
    janela.read_with(&cx, |janela, _| {
        assert_eq!(revisao_da_tarefa_na_tela(janela), esperando_a_pessoa_com_a_nota(NOTA_DO_SIMULADO));
        let ate_rodar = ["Backlog · criada", "Pronta · movida pela pessoa", "Rodando · chamada pela fila"];
        assert_eq!(historico(janela), [&ate_rodar[..], &HISTORICO_ATE_A_PESSOA[..]].concat());
        let notas = notas_do_historico(janela);
        assert_eq!(notas.len(), 2, "uma nota em cada reprovação: {notas:?}");
        assert!(notas.iter().all(|nota| (nota.rotulo, nota.texto.as_str()) == (COMENTARIO_DO_REVISOR, NOTA_DO_SIMULADO)));
    });

    // "Aprovar entrega": a tarefa vai para Concluída, no servidor e na tela.
    clicar(&mut cx, "tarefa-aprovar-entrega");
    esperar_fora(&mut cx, "a primeira concluída, no servidor", || no_servidor(&primeira).coluna == ColunaDaTarefa::Concluida);
    esperar(&mut cx, &janela, "a primeira concluída, com o histórico", |janela| {
        livre(janela, &primeira)
            && coluna_no_app(janela, &primeira.id) == Some(ColunaDaTarefa::Concluida)
            && ultima_do_historico(janela).as_deref() == Some("Concluída · aprovada pela pessoa")
    });
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-arquivar"]);
    assert!(!na_tela(&mut cx, "revisao-da-tarefa") && !na_tela(&mut cx, "nota-da-revisao"));
    let aprovada = no_servidor(&primeira);
    assert_eq!((aprovada.desfecho.as_deref(), aprovada.tentativas), (Some("completa"), 2));
    janela.read_with(&cx, |janela, _| assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None)));
    clicar(&mut cx, "voltar-ao-quadro");
    assert!(na_tela(&mut cx, "tarefa-concluida-0") && !na_tela(&mut cx, "coluna-revisao"));

    // "Rodar de novo": a tarefa volta à fila pela mão da pessoa, e a conta de reprovações recomeça.
    let segunda = por_na_fila_a_tarefa_que_o_juiz_reprova(&credencial, &ambiente, &bot, &template, "Segunda");
    esperar(&mut cx, &janela, "a segunda em Revisão, esperando a pessoa", |janela| parou_na_pessoa(janela, &segunda, 2));
    clicar(&mut cx, "tarefa-revisao-0");
    esperar(&mut cx, &janela, "a segunda aberta", |janela| tarefa_carregada(janela, &segunda.id));
    clicar(&mut cx, "tarefa-rodar-de-novo");
    let da_pessoa = |de, para| {
        passagens_no_servidor(&segunda)
            .iter()
            .any(|passagem| (passagem.de, passagem.para, passagem.causa.as_str()) == (Some(de), para, "pessoa"))
    };
    esperar_fora(&mut cx, "a segunda de volta à fila, no servidor", || da_pessoa(ColunaDaTarefa::Revisao, ColunaDaTarefa::Pronta));
    // Mais duas tentativas e duas reprovações, e ela espera a pessoa outra vez.
    esperar(&mut cx, &janela, "a segunda em Revisão de novo, na quarta tentativa", |janela| {
        livre(janela, &segunda)
            && parou_na_pessoa(janela, &segunda, 4)
            && historico(janela).len() == 15
            && ultima_do_historico(janela).as_deref() == Some("Segue em Revisão · entrega reprovada de novo")
    });
    janela.read_with(&cx, |janela, _| {
        assert_eq!(historico(janela)[8..10], ["Pronta · movida pela pessoa", "Rodando · chamada pela fila"]);
        assert_eq!(revisao_da_tarefa_na_tela(janela), esperando_a_pessoa_com_a_nota(NOTA_DO_SIMULADO));
    });
    assert_eq!(botoes_da_tarefa(&mut cx), BOTOES_DA_REVISAO);

    // "Voltar ao Backlog": a tarefa sai da Revisão sem rodar.
    clicar(&mut cx, "tarefa-para-o-backlog");
    esperar_fora(&mut cx, "a segunda no Backlog, no servidor", || no_servidor(&segunda).coluna == ColunaDaTarefa::Backlog);
    esperar(&mut cx, &janela, "a segunda no Backlog, com o histórico", |janela| {
        livre(janela, &segunda)
            && coluna_no_app(janela, &segunda.id) == Some(ColunaDaTarefa::Backlog)
            && ultima_do_historico(janela).as_deref() == Some("Backlog · movida pela pessoa")
    });
    assert!(da_pessoa(ColunaDaTarefa::Revisao, ColunaDaTarefa::Backlog));
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-por-na-fila", "tarefa-editar", "tarefa-arquivar"]);
    assert!(!na_tela(&mut cx, "revisao-da-tarefa"));

    // "Arquivar", da Revisão: a terceira sai do quadro, e o painel dela fecha sem aviso.
    clicar(&mut cx, "voltar-ao-quadro");
    let terceira = por_na_fila_a_tarefa_que_o_juiz_reprova(&credencial, &ambiente, &bot, &template, "Terceira");
    esperar(&mut cx, &janela, "a terceira em Revisão, esperando a pessoa", |janela| parou_na_pessoa(janela, &terceira, 2));
    clicar(&mut cx, "tarefa-revisao-0");
    esperar(&mut cx, &janela, "a terceira aberta", |janela| tarefa_carregada(janela, &terceira.id));
    clicar(&mut cx, "tarefa-arquivar");
    esperar_fora(&mut cx, "a terceira arquivada, no servidor", || no_servidor(&terceira).arquivada_em.is_some());
    esperar(&mut cx, &janela, "a terceira fora do quadro", |janela| {
        coluna_no_app(janela, &terceira.id).is_none() && id_da_tarefa_na_tela(janela).is_none()
    });
    assert_eq!(no_servidor(&terceira).coluna, ColunaDaTarefa::Revisao);
    janela.read_with(&cx, |janela, _| assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None)));
}

#[gpui::test]
fn a_tarefa_que_o_juiz_aprova_passa_pela_revisao_e_chega_a_concluida_com_a_nota_no_historico(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let template = template_com_revisao(&credencial);
    // Sem marca na descrição, o juiz do motor simulado aprova.
    let entrada = TarefaEntrada {
        bot_id: bot.id.clone(),
        template_id: Some(template.id),
        titulo: "Aprovada".into(),
        descricao: None,
        prioridade: None,
    };
    let tarefa: Tarefa = enviar_direto(&credencial, &format!("/v1/ambientes/{}/tarefas", ambiente.id), &entrada);
    esperar(&mut cx, &janela, "a tarefa no Backlog", |janela| coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Backlog));
    clicar(&mut cx, "tarefa-backlog-0");
    esperar(&mut cx, &janela, "a tarefa aberta", |janela| tarefa_carregada(janela, &tarefa.id));
    // Antes de rodar, a tarefa não tem conta.
    assert!(!na_tela(&mut cx, "conta-da-tarefa"));
    janela.read_with(&cx, |janela, _| assert_eq!(conta_na_tela(janela), None));

    clicar(&mut cx, "tarefa-por-na-fila");
    esperar(&mut cx, &janela, "a tarefa concluída pelo juiz, com o histórico", |janela| {
        coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Concluida)
            && ultima_do_historico(janela).as_deref() == Some("Concluída · entrega aprovada")
    });
    janela.read_with(&cx, |janela, _| {
        assert_eq!(
            historico(janela),
            [
                "Backlog · criada",
                "Pronta · movida pela pessoa",
                "Rodando · chamada pela fila",
                "Revisão · o bot terminou",
                "Concluída · entrega aprovada"
            ]
        );
        assert_eq!(notas_do_historico(janela), [NotaDaPassagem { rotulo: COMENTARIO_DO_REVISOR, texto: NOTA_DO_SIMULADO.into() }]);
        assert_eq!(revisao_da_tarefa_na_tela(janela), None);
    });
    assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-arquivar"]);
    assert!(!na_tela(&mut cx, "revisao-da-tarefa") && !na_tela(&mut cx, "coluna-revisao"));
    assert_eq!(coluna_no_servidor(&credencial, &tarefa), ColunaDaTarefa::Concluida);

    // A conta chegou pelos eventos, sem a tarefa ser aberta de novo: uma tentativa e o turno do
    // juiz, cada um com o gasto que o motor simulado informa, e a duração que o servidor mediu.
    assert!(na_tela(&mut cx, "conta-da-tarefa"));
    let conta = janela.read_with(&cx, |janela, _| conta_na_tela(janela)).expect("a conta da tarefa que rodou");
    assert_eq!(conta.len(), 4, "{conta:?}");
    assert_eq!(conta[0], "1 tentativa");
    assert!(conta[1] != "0 s" && conta[1] != NADA_MEDIDO, "a duração medida pelo servidor: {conta:?}");
    assert_eq!(conta[2..], ["custo informado pelo motor: US$ 0,0312", "tokens: 24 de entrada, 16 de saída"]);
}

// --- A conta da tarefa ------------------------------------------------------------------

/// A conta que a tarefa na tela mostra, sob os dados.
fn conta_na_tela(janela: &Janela) -> Option<Vec<String>> {
    let aberta_na_tela = tarefa_na_tela(janela)?;
    let do_quadro = aberta(janela)?.quadro.tarefa(&aberta_na_tela.tarefa_id);
    conta_da_tarefa(aberta_na_tela.arquivada.as_ref().or(do_quadro)?)
}

fn partes(conta: &[&str]) -> Option<Vec<String>> {
    Some(conta.iter().map(|parte| (*parte).to_owned()).collect())
}

#[gpui::test]
fn a_conta_da_tarefa_aberta_acompanha_o_gasto_que_o_evento_traz_e_diz_o_que_o_motor_nao_informou(cx: &mut TestAppContext) {
    // A tarefa de mentira vem sem o campo `gasto`, como a de um servidor anterior à conta, e na
    // primeira tentativa.
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| {
            let tarefas = [tarefa_de_mentira(TAREFA_UM, "rodando")];
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
        },
        |_, caminho| (caminho == format!("/v1/tarefas/{TAREFA_UM}/passagens")).then(|| passagens_de_mentira(TAREFA_UM, 3)),
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let buscas = || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/passagens "));
    clicar(&mut cx, "tarefa-rodando-0");
    esperar(&mut cx, &janela, "a tarefa aberta", |janela| tarefa_carregada(janela, TAREFA_UM));
    janela.read_with(&cx, |janela, _| assert_eq!(conta_na_tela(janela), partes(&["1 tentativa", NADA_MEDIDO])));
    let uma_linha = area(&mut cx, "conta-da-tarefa");
    assert_eq!(buscas(), 1);

    let salvar = |cx: &mut VisualTestContext, mudar: &dyn Fn(&mut Tarefa)| {
        let mut tarefa =
            janela.read_with(cx, |janela, _| aberta(janela).and_then(|sessao| sessao.quadro.tarefa(TAREFA_UM).cloned()).expect("tarefa"));
        mudar(&mut tarefa);
        tarefa.atualizada_em += 1;
        chegar_do_fluxo(&janela, cx, Evento::TarefaSalva { tarefa });
    };

    // A tentativa de um motor que não informa gasto: só a duração, e nada de zero no resto. O
    // evento que só muda a conta não pede o histórico de novo.
    salvar(&mut cx, &|tarefa: &mut Tarefa| tarefa.gasto.duracao_ms = 72_000);
    janela.read_with(&cx, |janela, _| {
        assert_eq!(conta_na_tela(janela), partes(&["1 tentativa", "1 min 12 s", "custo e tokens: o motor não informou"]));
    });
    assert_eq!(buscas(), 1);

    // A segunda tentativa, de um motor que informa: a conta cresce na tarefa aberta, sem reabrir.
    salvar(&mut cx, &|tarefa: &mut Tarefa| {
        tarefa.tentativas = 2;
        tarefa.gasto =
            GastoDaTarefa { duracao_ms: 93_000, custo_usd: Some(0.4275), tokens_entrada: Some(18_400), tokens_saida: Some(2100) };
    });
    let cheia = ["2 tentativas", "1 min 33 s", "custo informado pelo motor: US$ 0,4275", "tokens: 18.400 de entrada, 2.100 de saída"];
    janela.read_with(&cx, |janela, _| assert_eq!(conta_na_tela(janela), partes(&cheia)));

    // O evento atrasado, de uma tentativa anterior, não leva a conta para trás.
    salvar(&mut cx, &|tarefa: &mut Tarefa| {
        tarefa.tentativas = 1;
        tarefa.gasto = GastoDaTarefa { duracao_ms: 72_000, ..GastoDaTarefa::default() };
    });
    janela.read_with(&cx, |janela, _| assert_eq!(conta_na_tela(janela), partes(&cheia)));

    // A conta fica entre os dados e os botões. Na janela do tamanho que o app abre, a de números
    // enormes quebra de linha dentro do painel, sem empurrar nada para fora dele.
    cx.simulate_resize(gpui::size(gpui::px(980.), gpui::px(680.)));
    let cheia_na_tela = area(&mut cx, "conta-da-tarefa");
    assert!(
        cheia_na_tela.top() >= area(&mut cx, "titulo-da-tarefa").bottom() && cheia_na_tela.bottom() <= area(&mut cx, "tarefa-parar").top()
    );
    salvar(&mut cx, &|tarefa: &mut Tarefa| {
        tarefa.tentativas = 1234;
        tarefa.gasto = GastoDaTarefa {
            duracao_ms: u64::MAX,
            custo_usd: Some(1_234_567.891),
            tokens_entrada: Some(u64::MAX),
            tokens_saida: Some(u64::MAX),
        };
    });
    let (longa, painel) = (area(&mut cx, "conta-da-tarefa"), area(&mut cx, "tarefa-aberta"));
    assert!(longa.size.height > uma_linha.size.height, "a conta longa ocupa mais de uma linha: {longa:?} {uma_linha:?} {painel:?}");
    assert!(longa.left() >= painel.left() && longa.right() <= painel.right());
    assert!(longa.bottom() <= area(&mut cx, "tarefa-parar").top());
    assert_eq!(buscas(), 1);
}

// --- A tela de templates ----------------------------------------------------------------

fn tela_de_templates(janela: &Janela) -> Option<&TelaDeTemplates> {
    aberta(janela)?.tela_de_templates()
}

fn do_template(janela: &Janela) -> Option<&FormularioDeTemplate> {
    tela_de_templates(janela)?.formulario.as_ref()
}

/// A tela de templates está aberta, na lista e sem formulário.
fn na_lista_de_templates(janela: &Janela) -> bool {
    tela_de_templates(janela).is_some_and(|tela| tela.formulario.is_none())
}

/// O nome e as instruções de cada template que o app conhece, na ordem da lista.
fn templates_no_app(janela: &Janela) -> Vec<(String, String)> {
    aberta(janela)
        .map(|sessao| sessao.quadro.templates().iter().map(|template| (template.nome.clone(), template.instrucoes.clone())).collect())
        .unwrap_or_default()
}

fn templates_no_servidor(credencial: &Credencial) -> Vec<Template> {
    Api::new().listar_templates(credencial).expect("templates no servidor").templates
}

/// O nome e as instruções do formulário de template, e os avisos que os campos mostram.
fn texto_do_template(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> (String, String, ErrosTemplate) {
    cx.run_until_parked();
    janela.read_with(cx, |janela, cx| {
        let formulario = do_template(janela).expect("formulário de template");
        let campos = formulario.campos(cx);
        (campos.nome, campos.instrucoes, formulario.erros(cx))
    })
}

/// Os pedidos de decisão que chegaram ao servidor de mentira.
fn decisoes_no_falso(falso: &ServidorFalso) -> Vec<String> {
    falso.pedidos().into_iter().map(|pedido| pedido.linha).filter(|linha| linha.starts_with("POST /v1/aprovacoes/")).collect()
}

/// Os três templates que o servidor traz de fábrica.
const DE_FABRICA: usize = 3;

#[gpui::test]
fn a_tela_de_templates_cria_edita_so_o_que_mudou_e_apaga_no_servidor(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    esperar(&mut cx, &janela, "os templates de fábrica", |janela| templates_no_app(janela).len() == DE_FABRICA);

    // O botão está no cabeçalho do quadro; a lista toma o lugar das colunas, e o cabeçalho fica.
    assert!(na_tela(&mut cx, "templates") && !na_tela(&mut cx, "novo-template") && na_tela(&mut cx, "coluna-backlog"));
    clicar(&mut cx, "templates");
    janela.read_with(&cx, |janela, _| assert!(na_lista_de_templates(janela)));
    assert!(na_tela(&mut cx, "novo-template") && na_tela(&mut cx, "fechar-templates") && !na_tela(&mut cx, "coluna-backlog"));
    assert!(na_tela(&mut cx, "template-0") && na_tela(&mut cx, "template-2") && !na_tela(&mut cx, "template-3"));
    assert!(na_tela(&mut cx, "nova-tarefa") && na_tela(&mut cx, "ver-arquivadas"));

    // O formulário abre vazio; só o template que existe pode ser apagado.
    clicar(&mut cx, "novo-template");
    assert!(na_tela(&mut cx, "salvar-template") && na_tela(&mut cx, "cancelar-template") && !na_tela(&mut cx, "apagar-template"));
    assert!(!na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "template-0"));
    assert_eq!(texto_do_template(&janela, &mut cx), (String::new(), String::new(), ErrosTemplate::default()));

    // Sem nome, o aviso aparece no campo e nada sai do app.
    clicar(&mut cx, "salvar-template");
    assert_eq!(texto_do_template(&janela, &mut cx).2, ErrosTemplate { nome: Some(SEM_NOME.into()), ..ErrosTemplate::default() });
    assert!(na_tela(&mut cx, "aviso-do-nome-do-template") && !na_tela(&mut cx, "aviso-das-instrucoes-do-template"));
    janela.read_with(&cx, |janela, _| {
        assert!(do_template(janela).is_some_and(|formulario| formulario.pedido.is_none()));
        assert_eq!(aviso_do_quadro(janela), None);
    });
    assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA);

    // O aviso acompanha o campo; Tab leva às instruções, onde Enter quebra a linha.
    cx.simulate_input("Escritor");
    assert!(!na_tela(&mut cx, "aviso-do-nome-do-template"));
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Escreva o texto.");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Seja breve.");
    assert_eq!(texto_do_template(&janela, &mut cx), ("Escritor".into(), "Escreva o texto.\nSeja breve.".into(), ErrosTemplate::default()));
    assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA, "nada saiu antes do Salvar");

    clicar(&mut cx, "salvar-template");
    esperar(&mut cx, &janela, "o template criado, na lista", |janela| {
        na_lista_de_templates(janela) && templates_no_app(janela).len() == DE_FABRICA + 1
    });
    let criados = templates_no_servidor(&credencial);
    assert_eq!(criados.len(), DE_FABRICA + 1);
    let criado = criados.last().expect("o template novo").clone();
    assert_eq!((criado.nome.as_str(), criado.instrucoes.as_str()), ("Escritor", "Escreva o texto.\nSeja breve."));
    assert!(na_tela(&mut cx, "template-3") && !na_tela(&mut cx, "salvar-template"));

    // Abrir o template traz o que ele tem; salvar sem mudar só fecha, sem pedido nenhum.
    clicar(&mut cx, "template-3");
    assert!(na_tela(&mut cx, "apagar-template") && !na_tela(&mut cx, "novo-template"));
    assert_eq!(texto_do_template(&janela, &mut cx), ("Escritor".into(), "Escreva o texto.\nSeja breve.".into(), ErrosTemplate::default()));
    clicar(&mut cx, "salvar-template");
    janela.read_with(&cx, |janela, _| assert!(na_lista_de_templates(janela)));
    assert_eq!(templates_no_servidor(&credencial), criados, "nada mudou: nenhum pedido saiu");

    // Só o nome muda: as instruções que outro aparelho trocou no meio não são desfeitas.
    clicar(&mut cx, "template-3");
    let edicao = TemplateEdicao {
        nome: None,
        instrucoes: Some("Instruções de outro aparelho.".into()),
        revisao: None,
        revisor_bot_id: None,
        revisor_template_id: None,
    };
    Api::new().editar_template(&credencial, &criado.id, &edicao).expect("edição de outro aparelho");
    esperar(&mut cx, &janela, "as instruções de outro aparelho", |janela| {
        templates_no_app(janela).get(DE_FABRICA).is_some_and(|(_, instrucoes)| instrucoes == "Instruções de outro aparelho.")
    });
    cx.simulate_keystrokes(&"backspace ".repeat("Escritor".len()));
    cx.simulate_input("Redator");
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "o template renomeado", |janela| {
        na_lista_de_templates(janela) && templates_no_app(janela).get(DE_FABRICA).is_some_and(|(nome, _)| nome == "Redator")
    });
    let editados = templates_no_servidor(&credencial);
    assert_eq!(editados.len(), DE_FABRICA + 1);
    let editado = &editados[DE_FABRICA];
    assert_eq!((editado.id.as_str(), editado.nome.as_str()), (criado.id.as_str(), "Redator"));
    assert_eq!(editado.instrucoes, "Instruções de outro aparelho.", "só o nome foi mandado");

    // "Apagar template" apaga no servidor e volta à lista, sem frase.
    clicar(&mut cx, "template-3");
    clicar(&mut cx, "apagar-template");
    esperar(&mut cx, &janela, "o template apagado", |janela| na_lista_de_templates(janela) && templates_no_app(janela).len() == DE_FABRICA);
    assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA);
    janela.read_with(&cx, |janela, _| assert_eq!(aviso_do_quadro(janela), None));
    assert!(!na_tela(&mut cx, "template-3") && na_tela(&mut cx, "template-2") && na_tela(&mut cx, "novo-template"));

    // "Cancelar" fecha o formulário sem mandar nada, e "Fechar" volta às colunas.
    clicar(&mut cx, "novo-template");
    cx.simulate_input("Não vai ficar");
    clicar(&mut cx, "cancelar-template");
    janela.read_with(&cx, |janela, _| assert!(na_lista_de_templates(janela)));
    assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA);
    clicar(&mut cx, "fechar-templates");
    janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none()));
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "novo-template"));
}

/// A revisão marcada no formulário de template, no valor do contrato.
fn revisao_do_formulario(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    janela.read_with(cx, |janela, _| do_template(janela).expect("formulário de template").revisao.clone())
}

#[gpui::test]
fn o_formulario_de_template_escolhe_a_revisao_manda_so_ela_quando_so_ela_muda_e_a_lista_diz_quem_pede_uma(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    esperar(&mut cx, &janela, "os templates de fábrica", |janela| templates_no_app(janela).len() == DE_FABRICA);
    assert!(templates_no_servidor(&credencial).iter().all(|template| template.revisao == "nenhuma"), "os de fábrica não pedem revisão");

    // A lista não diz nada da revisão de quem não pede uma.
    clicar(&mut cx, "templates");
    assert!(na_tela(&mut cx, "template-0") && !na_tela(&mut cx, "revisao-do-template-0") && !na_tela(&mut cx, "revisao-do-template-2"));

    // O formulário abre em "Sem revisão", com as duas escolhas e a frase do que o juiz faz e custa.
    clicar(&mut cx, "novo-template");
    assert!(na_tela(&mut cx, "template-revisao-0") && na_tela(&mut cx, "template-revisao-1") && na_tela(&mut cx, "ajuda-da-revisao"));
    assert!(!na_tela(&mut cx, "template-revisao-desconhecida"));
    assert_eq!(revisao_do_formulario(&janela, &mut cx), "nenhuma");
    // A lista fica entre as instruções e os botões, dentro do formulário.
    let (formulario, lista, ajuda, salvar) = (
        area(&mut cx, "formulario-de-template"),
        area(&mut cx, "template-revisao-1"),
        area(&mut cx, "ajuda-da-revisao"),
        area(&mut cx, "salvar-template"),
    );
    assert!(
        lista.bottom() <= ajuda.top() && ajuda.bottom() <= salvar.top() && salvar.bottom() <= formulario.bottom(),
        "{lista:?} {ajuda:?} {salvar:?}"
    );
    assert!(formulario.left() <= ajuda.left() && ajuda.right() <= formulario.right(), "a frase quebra dentro do formulário: {ajuda:?}");

    // "Pelo juiz": o clique marca, e o template criado pede revisão no servidor.
    cx.simulate_input("Com revisão");
    clicar(&mut cx, "template-revisao-1");
    assert_eq!(revisao_do_formulario(&janela, &mut cx), "juiz");
    assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA, "nada saiu antes do Salvar");
    clicar(&mut cx, "salvar-template");
    esperar(&mut cx, &janela, "o template criado, na lista", |janela| {
        na_lista_de_templates(janela) && templates_no_app(janela).len() == DE_FABRICA + 1
    });
    let criado = templates_no_servidor(&credencial).last().expect("o template novo").clone();
    assert_eq!((criado.nome.as_str(), criado.revisao.as_str()), ("Com revisão", "juiz"));
    // Só a linha dele diz que pede revisão.
    assert!(na_tela(&mut cx, "revisao-do-template-3") && !na_tela(&mut cx, "revisao-do-template-2"));

    // Editar outro campo não mexe na revisão: o servidor continua com "juiz".
    clicar(&mut cx, "template-3");
    assert_eq!(revisao_do_formulario(&janela, &mut cx), "juiz");
    cx.simulate_input(" do site");
    clicar(&mut cx, "salvar-template");
    esperar(&mut cx, &janela, "o template renomeado", |janela| {
        na_lista_de_templates(janela) && templates_no_app(janela).get(DE_FABRICA).is_some_and(|(nome, _)| nome == "Com revisão do site")
    });
    let renomeado = templates_no_servidor(&credencial)[DE_FABRICA].clone();
    assert_eq!((renomeado.nome.as_str(), renomeado.revisao.as_str()), ("Com revisão do site", "juiz"));

    // Só a revisão muda: as instruções que outro aparelho trocou no meio não são desfeitas.
    clicar(&mut cx, "template-3");
    let edicao = TemplateEdicao {
        nome: None,
        instrucoes: Some("Instruções de outro aparelho.".into()),
        revisao: None,
        revisor_bot_id: None,
        revisor_template_id: None,
    };
    Api::new().editar_template(&credencial, &criado.id, &edicao).expect("edição de outro aparelho");
    esperar(&mut cx, &janela, "as instruções de outro aparelho", |janela| {
        templates_no_app(janela).get(DE_FABRICA).is_some_and(|(_, instrucoes)| instrucoes == "Instruções de outro aparelho.")
    });
    clicar(&mut cx, "template-revisao-0");
    assert_eq!(revisao_do_formulario(&janela, &mut cx), "nenhuma");
    clicar(&mut cx, "salvar-template");
    esperar_fora(&mut cx, "o template sem revisão, no servidor", || templates_no_servidor(&credencial)[DE_FABRICA].revisao == "nenhuma");
    esperar(&mut cx, &janela, "a lista de novo", na_lista_de_templates);
    let sem_revisao = templates_no_servidor(&credencial)[DE_FABRICA].clone();
    assert_eq!(
        (sem_revisao.nome.as_str(), sem_revisao.instrucoes.as_str(), sem_revisao.revisao.as_str()),
        ("Com revisão do site", "Instruções de outro aparelho.", "nenhuma"),
        "só a revisão foi mandada"
    );
    assert!(!na_tela(&mut cx, "revisao-do-template-3"));
    janela.read_with(&cx, |janela, _| assert_eq!(aviso_do_quadro(janela), None));
}

#[gpui::test]
fn a_revisao_que_o_app_nao_conhece_aparece_como_veio_e_a_edicao_de_outro_campo_nao_a_leva(cx: &mut TestAppContext) {
    // Um servidor mais novo, com uma revisão que este app não tem na lista.
    let falso = servidor_com_quadro(fluxo_parado, |caminho| {
        if caminho == "/v1/templates" {
            let template = format!(
                r#"{{"id":"{TEMPLATE_DE_MENTIRA}","nome":"Revisar","instrucoes":"Revise.","revisao":"bot_revisor","criadoEm":1,"atualizadoEm":1}}"#
            );
            return RespostaFalsa::json(200, &format!(r#"{{"templates":[{template}]}}"#));
        }
        foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true)
    });
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    // O que o "Salvar" mandaria agora: a mesma conta que ele faz, sem o pedido sair.
    let edicao = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        janela.read_with(cx, |janela, cx| {
            let formulario = do_template(janela).expect("formulário de template");
            validar_template_em_edicao(formulario.template.as_ref().expect("template em edição"), &formulario.campos(cx)).expect("válido")
        })
    };

    // A lista diz a revisão como veio.
    clicar(&mut cx, "templates");
    assert!(na_tela(&mut cx, "template-0") && na_tela(&mut cx, "revisao-do-template-0"));

    // No formulário, ela aparece marcada, ao lado das três que o app conhece, e nada mudou.
    clicar(&mut cx, "template-0");
    assert!(
        na_tela(&mut cx, "template-revisao-desconhecida")
            && na_tela(&mut cx, "template-revisao-0")
            && na_tela(&mut cx, "template-revisao-1")
            && na_tela(&mut cx, "template-revisao-2")
    );
    assert_eq!(revisao_do_formulario(&janela, &mut cx), "bot_revisor");
    assert_eq!(edicao(&mut cx), None);
    // O clique nela não muda nada.
    clicar(&mut cx, "template-revisao-desconhecida");
    assert_eq!(revisao_do_formulario(&janela, &mut cx), "bot_revisor");

    // Mudar o nome não leva a revisão: o servidor fica com a que tem.
    cx.simulate_input(" tudo");
    assert_eq!(
        edicao(&mut cx),
        Some(TemplateEdicao {
            nome: Some("Revisar tudo".into()),
            instrucoes: None,
            revisao: None,
            revisor_bot_id: None,
            revisor_template_id: None,
        })
    );

    // Escolhida uma das outras, ela vai, e a desconhecida sai da lista.
    clicar(&mut cx, "template-revisao-1");
    assert_eq!(revisao_do_formulario(&janela, &mut cx), "juiz");
    assert!(!na_tela(&mut cx, "template-revisao-desconhecida"));
    assert_eq!(
        edicao(&mut cx),
        Some(TemplateEdicao {
            nome: Some("Revisar tudo".into()),
            instrucoes: None,
            revisao: Some(RevisaoDeTemplate::Juiz),
            revisor_bot_id: None,
            revisor_template_id: None,
        })
    );
    assert_eq!(chegaram(&falso, "PATCH "), 0, "nada saiu sem o Salvar");
}

#[gpui::test]
fn criar_e_editar_template_com_bot_revisor_na_tela(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    esperar(&mut cx, &janela, "os templates de fábrica", |janela| templates_no_app(janela).len() == DE_FABRICA);

    clicar(&mut cx, "templates");
    clicar(&mut cx, "novo-template");
    cx.simulate_input("Revisado por bot");
    // Os campos do bot revisor só aparecem ao escolher "Pelo bot".
    assert!(!na_tela(&mut cx, "template-revisor-bot-0") && !na_tela(&mut cx, "template-revisor-template-nenhum"));
    clicar(&mut cx, "template-revisao-2");
    assert_eq!(revisao_do_formulario(&janela, &mut cx), "bot");
    assert!(na_tela(&mut cx, "template-revisor-bot-0") && na_tela(&mut cx, "template-revisor-template-nenhum"));
    // O primeiro bot elegível já nasce marcado; escolhe também o template "Revisor" (índice 1).
    clicar(&mut cx, "template-revisor-template-1");
    clicar(&mut cx, "salvar-template");
    esperar(&mut cx, &janela, "template salvo com bot revisor", |janela| {
        na_lista_de_templates(janela) && templates_no_app(janela).len() == DE_FABRICA + 1
    });

    let criado = templates_no_servidor(&credencial)[DE_FABRICA].clone();
    assert_eq!(criado.revisao, "bot");
    assert_eq!(criado.revisor_bot_id.as_deref(), Some(bot.id.as_str()));
    assert_eq!(criado.revisor_template_id.as_deref(), Some("tplrevisor000001"));
    assert!(na_tela(&mut cx, "revisao-do-template-3"));

    // Abrir para editar: o próprio template não aparece na lista "Template do revisor".
    clicar(&mut cx, "template-3");
    assert!(
        na_tela(&mut cx, "template-revisor-bot-0")
            && na_tela(&mut cx, "template-revisor-template-2")
            && !na_tela(&mut cx, "template-revisor-template-3")
    );
    // Voltar para "Sem revisão" oculta e limpa os campos do revisor no servidor.
    clicar(&mut cx, "template-revisao-0");
    assert!(!na_tela(&mut cx, "template-revisor-bot-0"));
    clicar(&mut cx, "salvar-template");
    esperar_fora(&mut cx, "revisão limpa no servidor", || templates_no_servidor(&credencial)[DE_FABRICA].revisao == "nenhuma");
    let limpo = templates_no_servidor(&credencial)[DE_FABRICA].clone();
    assert_eq!((limpo.revisao.as_str(), limpo.revisor_bot_id, limpo.revisor_template_id), ("nenhuma", None, None));
}

#[gpui::test]
fn apagar_um_template_em_uso_vira_frase_o_formulario_fica_e_o_template_ainda_se_edita(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let template: Template = enviar_direto(
        &credencial,
        "/v1/templates",
        &TemplateEntrada {
            nome: "Escritor".into(),
            instrucoes: Some("Escreva.".into()),
            revisao: None,
            revisor_bot_id: None,
            revisor_template_id: None,
        },
    );
    esperar(&mut cx, &janela, "o template novo", |janela| templates_no_app(janela).len() == DE_FABRICA + 1);
    let entrada = TarefaEntrada {
        bot_id: bot.id.clone(),
        template_id: Some(template.id.clone()),
        titulo: "Conferir".into(),
        descricao: None,
        prioridade: None,
    };
    let _tarefa: Tarefa = enviar_direto(&credencial, &format!("/v1/ambientes/{}/tarefas", ambiente.id), &entrada);

    clicar(&mut cx, "templates");
    clicar(&mut cx, "template-3");
    assert!(!na_tela(&mut cx, "aviso-do-quadro"));
    clicar(&mut cx, "apagar-template");
    esperar(&mut cx, &janela, "a frase da recusa", |janela| aviso_do_quadro(janela).is_some());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(
            aviso_do_quadro(janela).as_deref(),
            Some("Antes de apagar, retire este template das tarefas e rotinas que o usam e da revisão de outros templates.")
        );
        // O formulário fica, pronto para outro pedido, com o que a pessoa tinha.
        assert!(do_template(janela).is_some_and(|formulario| formulario.pedido.is_none()));
    });
    assert!(na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "apagar-template") && na_tela(&mut cx, "salvar-template"));
    assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA + 1);

    // O template em uso se edita: o nome muda e a frase sai.
    cx.simulate_input("!");
    clicar(&mut cx, "salvar-template");
    esperar(&mut cx, &janela, "o nome novo", |janela| {
        na_lista_de_templates(janela) && templates_no_app(janela).get(DE_FABRICA).is_some_and(|(nome, _)| nome == "Escritor!")
    });
    janela.read_with(&cx, |janela, _| assert_eq!(aviso_do_quadro(janela), None));
    assert_eq!(templates_no_servidor(&credencial)[DE_FABRICA].nome, "Escritor!");
}

#[gpui::test]
fn template_de_outro_aparelho_aparece_muda_e_some_na_lista_aberta_e_o_apagado_fecha_o_formulario(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    esperar(&mut cx, &janela, "os templates de fábrica", |janela| templates_no_app(janela).len() == DE_FABRICA);
    clicar(&mut cx, "templates");
    assert!(!na_tela(&mut cx, "template-3"));

    // Um template criado por outro aparelho entra na lista aberta, e a mudança de nome também.
    let primeiro: Template = enviar_direto(
        &credencial,
        "/v1/templates",
        &TemplateEntrada { nome: "Escritor".into(), instrucoes: None, revisao: None, revisor_bot_id: None, revisor_template_id: None },
    );
    esperar(&mut cx, &janela, "o template de outro aparelho", |janela| templates_no_app(janela).len() == DE_FABRICA + 1);
    assert!(na_tela(&mut cx, "template-3") && !na_tela(&mut cx, "template-4"));
    let edicao =
        TemplateEdicao { nome: Some("Redator".into()), instrucoes: None, revisao: None, revisor_bot_id: None, revisor_template_id: None };
    Api::new().editar_template(&credencial, &primeiro.id, &edicao).expect("edição de outro aparelho");
    esperar(&mut cx, &janela, "o nome novo na lista", |janela| {
        templates_no_app(janela).get(DE_FABRICA).is_some_and(|(nome, _)| nome == "Redator")
    });
    let segundo: Template = enviar_direto(
        &credencial,
        "/v1/templates",
        &TemplateEntrada { nome: "Tradutor".into(), instrucoes: None, revisao: None, revisor_bot_id: None, revisor_template_id: None },
    );
    esperar(&mut cx, &janela, "o segundo template", |janela| templates_no_app(janela).len() == DE_FABRICA + 2);
    assert!(na_tela(&mut cx, "template-4"));

    // O formulário aberto com um deles: apagar o outro não o fecha, e a lista encolhe.
    clicar(&mut cx, "template-3");
    cx.simulate_input("!");
    Api::new().apagar_template(&credencial, &segundo.id).expect("apagar em outro aparelho");
    esperar(&mut cx, &janela, "o outro template fora da lista", |janela| templates_no_app(janela).len() == DE_FABRICA + 1);
    janela.read_with(&cx, |janela, _| {
        assert!(do_template(janela).is_some_and(|formulario| formulario.template.as_ref().is_some_and(|t| t.id == primeiro.id)));
        assert_eq!(aviso_do_quadro(janela), None);
    });
    assert_eq!(texto_do_template(&janela, &mut cx).0, "Redator!", "o que a pessoa digitou continua no formulário");

    // Apagar o do formulário o fecha, com a frase, e a tela segue aberta na lista.
    Api::new().apagar_template(&credencial, &primeiro.id).expect("apagar em outro aparelho");
    esperar(&mut cx, &janela, "o formulário fechado pela frase", na_lista_de_templates);
    janela.read_with(&cx, |janela, _| {
        assert_eq!(aviso_do_quadro(janela).as_deref(), Some(AVISO_DE_TEMPLATE_APAGADO));
        assert_eq!(templates_no_app(janela).len(), DE_FABRICA);
    });
    assert!(na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "salvar-template"));
    assert!(!na_tela(&mut cx, "template-3"));
}

#[gpui::test]
fn esc_fecha_uma_camada_de_cada_vez_na_tela_de_templates_e_tab_passa_pelos_dois_campos(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    esperar(&mut cx, &janela, "os templates de fábrica", |janela| templates_no_app(janela).len() == DE_FABRICA);

    clicar(&mut cx, "templates");
    // Na lista não há campo: o Tab não tem para onde ir.
    cx.simulate_keystrokes("tab");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    clicar(&mut cx, "novo-template");
    cx.simulate_input("a");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("b");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("c");
    cx.simulate_keystrokes("shift-tab");
    cx.simulate_input("d");
    assert_eq!(texto_do_template(&janela, &mut cx), ("ac".into(), "bd".into(), ErrosTemplate::default()));

    // O primeiro Esc fecha o formulário, o segundo a tela, e nada foi salvo.
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert!(na_lista_de_templates(janela)));
    assert!(na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "salvar-template"));
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| {
        assert!(tela_de_templates(janela).is_none());
        assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
    });
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "novo-template"));
    assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA);

    // "Arquivadas" e "Renomear", no cabeçalho, também tiram a tela da frente: o que a pessoa pediu fica à vista.
    clicar(&mut cx, "templates");
    clicar(&mut cx, "ver-arquivadas");
    janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none()));
    assert!(na_tela(&mut cx, "arquivadas") && !na_tela(&mut cx, "novo-template"));
    clicar(&mut cx, "fechar-arquivadas");
    clicar(&mut cx, "templates");
    clicar(&mut cx, "renomear-ambiente");
    janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none()));
    assert!(na_tela(&mut cx, "salvar-ambiente") && !na_tela(&mut cx, "novo-template"));
    cx.simulate_keystrokes("escape");

    // O clique num bot tira a tela da frente, e o quadro aberto de novo vem sem ela.
    clicar(&mut cx, "templates");
    clicar(&mut cx, "bot-0");
    janela.read_with(&cx, |janela, _| assert!(no_quadro(janela).is_none() && tela_de_templates(janela).is_none()));
    assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "novo-template"));
    clicar(&mut cx, "ambiente-0");
    janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none()));
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "novo-template"));
}

#[gpui::test]
fn o_template_criado_pela_tela_aparece_no_formulario_de_tarefa_e_vai_na_tarefa(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    esperar(&mut cx, &janela, "os templates de fábrica", |janela| templates_no_app(janela).len() == DE_FABRICA);

    clicar(&mut cx, "templates");
    clicar(&mut cx, "novo-template");
    cx.simulate_input("Escritor");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Escreva.");
    clicar(&mut cx, "salvar-template");
    esperar(&mut cx, &janela, "o template criado", |janela| {
        na_lista_de_templates(janela) && templates_no_app(janela).len() == DE_FABRICA + 1
    });
    let template = templates_no_servidor(&credencial).pop().expect("o template criado");
    assert_eq!(template.nome, "Escritor");

    // "Nova tarefa", no cabeçalho, tira a tela de templates da frente e abre o formulário de tarefa.
    clicar(&mut cx, "nova-tarefa");
    janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none() && da_tarefa(janela).is_some()));
    assert!(na_tela(&mut cx, "salvar-tarefa") && !na_tela(&mut cx, "novo-template"));
    // O "Sem template" e os quatro templates: o novo é o último.
    assert!(na_tela(&mut cx, "tarefa-template-4") && !na_tela(&mut cx, "tarefa-template-5"));
    clicar(&mut cx, "tarefa-template-4");
    assert_eq!(escolhas(&janela, &mut cx).1.as_deref(), Some(template.id.as_str()));
    cx.simulate_input("Conferir");
    clicar(&mut cx, "salvar-tarefa");
    esperar(&mut cx, &janela, "a tarefa criada", |janela| {
        sem_formulario(janela)
            && aberta(janela).is_some_and(|sessao| sessao.quadro.da_coluna(&ambiente.id, ColunaDaTarefa::Backlog).len() == 1)
    });
    let criadas = tarefas_no_servidor(&credencial, &ambiente);
    assert_eq!(criadas.len(), 1);
    assert_eq!(criadas[0].template_id.as_deref(), Some(template.id.as_str()));
}

#[gpui::test]
fn o_clique_no_aviso_do_sistema_com_a_tela_de_templates_aberta_fecha_a_tela_e_leva_ao_pedido(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
    let (api, credencial) = (Api::new(), guardada.credencial());
    let ambiente: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
    esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);
    clicar(&mut cx, "ambiente-0");
    clicar(&mut cx, "templates");
    clicar(&mut cx, "novo-template");
    cx.simulate_input("Não vai ficar");

    cx.deactivate_window();
    let tarefa = por_tarefa_na_fila(&credencial, &ambiente, &bot, "!comando uptime", None);
    esperar(&mut cx, &janela, "o pedido da tarefa conhecido", |janela| {
        coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Rodando)
            && aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tarefa_tem_pendente(&tarefa.id))
    });
    let avisos = cx.shown_system_notifications();
    assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");

    // O cartão fica na tarefa, que a tela de templates cobria: o clique a tira da frente.
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
    esperar(&mut cx, &janela, "a tarefa aberta no lugar da tela de templates", |janela| {
        no_quadro(janela) == Some(ambiente.id.as_str())
            && tela_de_templates(janela).is_none()
            && tarefa_carregada(janela, &tarefa.id)
            && seqs_da_tarefa(janela).len() == 2
    });
    assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "aprovar"));
    assert!(!na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "salvar-template"));

    // O teclado ficou na janela: Enter e Espaço não decidem nada, e o pedido segue pendente.
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    cx.simulate_keystrokes("enter space enter");
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert_eq!(estados_dos_pedidos(janela), [AprovacaoEstado::Pendente]);
        assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
    });
    assert_eq!(api.listar_aprovacoes(&credencial).expect("pendentes").aprovacoes.len(), 1);
    clicar(&mut cx, "aprovar");
    esperar_fora(&mut cx, "a tarefa concluída, no servidor", || coluna_no_servidor(&credencial, &tarefa) == ColunaDaTarefa::Concluida);
}

/// Um servidor de mentira com uma tarefa rodando e um pedido de aprovação pendente dela.
fn falso_com_o_pedido_da_tarefa() -> ServidorFalso {
    servidor_com_rotas(
        fluxo_parado,
        |caminho| {
            let tarefas = [tarefa_de_mentira(TAREFA_UM, "rodando")];
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
        },
        |metodo, caminho| {
            if metodo == "POST" && caminho == format!("/v1/aprovacoes/{PEDIDO_UM}") {
                Some(RespostaFalsa::json(200, &pedido_de_tarefa_de_mentira(PEDIDO_UM, Some(TAREFA_UM), "aprovada", 2)))
            } else if caminho == "/v1/aprovacoes" {
                let pendente = pedido_de_tarefa_de_mentira(PEDIDO_UM, Some(TAREFA_UM), "pendente", 2);
                Some(RespostaFalsa::json(200, &format!(r#"{{"aprovacoes":[{pendente}]}}"#)))
            } else if caminho == "/v1/bots" {
                Some(bot_rodando_a_tarefa())
            } else {
                caminho.ends_with("/tarefas/arquivadas").then(|| RespostaFalsa::json(200, r#"{"tarefas":[],"temMais":false}"#))
            }
        },
    )
}

#[gpui::test]
fn ir_a_tarefa_ja_aberta_com_a_tela_de_templates_por_cima_nao_tira_o_teclado_do_campo_nem_gasta_a_leitura(cx: &mut TestAppContext) {
    let falso = falso_com_o_pedido_da_tarefa();
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let credencial = credencial_da(&janela, &mut cx);
    clicar(&mut cx, "tarefa-rodando-0");
    esperar(&mut cx, &janela, "a tarefa aberta", |janela| {
        tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.tarefa_id == TAREFA_UM && tarefa.carga_da_conversa == Carga::Pronta)
    });
    // A leitura da tarefa ainda tem de descer ao fim, no primeiro desenho que a mostrar.
    let descendo = |janela: &Entity<Janela>, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        janela.read_with(cx, |janela, _| leitura_da_tarefa(janela).rolando_ao_fim)
    };
    janela.update(&mut cx, |janela, cx| {
        let Tela::Sessao(sessao) = &mut janela.tela else { panic!("sem sessão") };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { panic!("sem quadro") };
        aberto.leitura_na_tela().expect("leitura da tarefa").rolando_ao_fim = true;
        // A tela abre no mesmo passo, antes de qualquer desenho: a tarefa não chega a ser vista.
        janela.abrir_templates(cx);
    });
    clicar(&mut cx, "novo-template");
    cx.simulate_input("a");
    cx.run_until_parked();
    // Com a tela por cima, a tarefa não é desenhada: o desenho que a levaria ao fim não aconteceu.
    assert!(descendo(&janela, &mut cx), "a leitura da tarefa que está escondida não é acertada");

    // Ir a uma tarefa que já está aberta, por baixo da tela, só traz o cartão: o teclado fica no campo.
    janela.update(&mut cx, |janela, cx| janela.ir_a_tarefa(&credencial, TAREFA_UM, None, BOT_DE_MENTIRA, cx));
    cx.run_until_parked();
    cx.simulate_input("b");
    assert_eq!(texto_do_template(&janela, &mut cx).0, "ab");
    janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_some()));

    // Fechada a tela, a tarefa é desenhada e a leitura chega ao fim.
    cx.simulate_keystrokes("escape escape");
    assert!(!descendo(&janela, &mut cx), "a leitura desceu quando a tarefa voltou à tela");
}

#[gpui::test]
fn o_evento_do_proprio_apagar_de_template_que_chega_antes_da_resposta_nao_vira_aviso_de_outro_aparelho(cx: &mut TestAppContext) {
    let falso = servidor_com_pedidos(fluxo_parado, lista_com_o_revisar, |metodo, caminho| {
        (metodo == "DELETE" && caminho == format!("/v1/templates/{TEMPLATE_DE_MENTIRA}")).then(|| RespostaFalsa::json(204, ""))
    });
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let credencial = credencial_da(&janela, &mut cx);
    clicar(&mut cx, "templates");
    clicar(&mut cx, "template-0");

    // O clique em "Apagar template" e, antes de a resposta dele voltar, o evento do servidor.
    janela.update(&mut cx, |janela, cx| {
        janela.apagar_template(cx);
        let evento = Evento::TemplateApagado { template_id: TEMPLATE_DE_MENTIRA.into() };
        janela.do_fluxo(&credencial, DoFluxo::Sinal(Sinal::Evento(evento)), cx);
        assert_eq!(aviso_do_quadro(janela), None);
        assert!(na_lista_de_templates(janela));
    });
    esperar_fora(&mut cx, "o pedido de apagar no servidor", || chegaram(&falso, "DELETE /v1/templates/") == 1);
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert_eq!((aviso_do_quadro(janela), templates_no_app(janela).len()), (None, 0));
        assert!(na_lista_de_templates(janela));
    });
    assert!(!na_tela(&mut cx, "aviso-do-quadro") && !na_tela(&mut cx, "template-0"));
}

#[gpui::test]
fn o_clique_no_aviso_com_a_tarefa_do_pedido_ja_aberta_por_baixo_da_tela_de_templates_traz_a_tarefa_de_volta(cx: &mut TestAppContext) {
    let falso = falso_com_o_pedido_da_tarefa();
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "tarefa-rodando-0");
    esperar(&mut cx, &janela, "a tarefa aberta", |janela| {
        tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.tarefa_id == TAREFA_UM && tarefa.carga_da_conversa == Carga::Pronta)
    });
    // A tela de templates cobre a tarefa, e a janela sai da frente quando um segundo pedido chega.
    clicar(&mut cx, "templates");
    clicar(&mut cx, "novo-template");
    cx.simulate_input("Não vai ficar");
    cx.deactivate_window();
    let pedido = pedido_de_tarefa(PEDIDO_DOIS, Some(TAREFA_UM), AprovacaoEstado::Pendente, 5);
    chegar_do_fluxo(&janela, &mut cx, Evento::AprovacaoPedida { aprovacao: pedido });
    let avisos = cx.shown_system_notifications();
    assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());

    // A tarefa do pedido já estava aberta, por baixo: o clique tira a tela da frente e traz os cartões.
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert!(tela_de_templates(janela).is_none());
        assert_eq!(id_da_tarefa_na_tela(janela), Some(TAREFA_UM));
    });
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM, PEDIDO_DOIS]);
    assert!(na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "salvar-template"));
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    cx.simulate_keystrokes("enter space");
    cx.run_until_parked();
    assert_eq!(decisoes_no_falso(&falso), Vec::<String>::new(), "o aviso só traz a pessoa ao cartão");
}

#[gpui::test]
fn a_tarefa_buscada_antes_de_a_pessoa_abrir_ou_fechar_a_tela_de_templates_nao_a_leva_para_outro_lugar(cx: &mut TestAppContext) {
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| {
            let tarefas = [tarefa_de_mentira(TAREFA_UM, "backlog")];
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
        },
        |metodo, caminho| {
            (metodo == "GET" && caminho == format!("/v1/tarefas/{TAREFA_DOIS}"))
                .then(|| RespostaFalsa::json(200, &tarefa_de_mentira(TAREFA_DOIS, "backlog")))
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let credencial = credencial_da(&janela, &mut cx);

    // A tarefa que o app não conhece é buscada, e a pessoa abre a tela de templates antes da resposta.
    janela.update(&mut cx, |janela, cx| {
        janela.ir_a_tarefa(&credencial, TAREFA_DOIS, None, BOT_DE_MENTIRA, cx);
        janela.abrir_templates(cx);
    });
    esperar_fora(&mut cx, "a busca da tarefa", || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_DOIS} ")) == 1);
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert!(na_lista_de_templates(janela), "a resposta não tira a pessoa de onde ela foi");
        assert_eq!(id_da_tarefa_na_tela(janela), None);
    });
    assert!(na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "tarefa-aberta"));

    // Com a tela aberta, outra busca, e a pessoa fecha a tela antes da resposta: fica nas colunas.
    janela.update(&mut cx, |janela, cx| {
        janela.ir_a_tarefa(&credencial, TAREFA_DOIS, None, BOT_DE_MENTIRA, cx);
        janela.fechar_templates(cx);
    });
    esperar_fora(&mut cx, "a segunda busca da tarefa", || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_DOIS} ")) == 2);
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert!(tela_de_templates(janela).is_none());
        assert_eq!(id_da_tarefa_na_tela(janela), None);
    });
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "tarefa-aberta"));
}

#[gpui::test]
fn o_formulario_de_template_manda_um_pedido_de_cada_vez(cx: &mut TestAppContext) {
    let falso = servidor_com_pedidos(fluxo_parado, lista_com_o_revisar, |metodo, caminho| match (metodo, caminho) {
        ("POST", "/v1/templates") => Some(RespostaFalsa::json(201, TEMPLATE_NOVO)),
        ("DELETE", _) => Some(RespostaFalsa::json(204, "")),
        _ => None,
    });
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "templates");
    clicar(&mut cx, "novo-template");
    cx.simulate_input("Novo");

    // Dois "Salvar" seguidos, antes da resposta do primeiro: só um pedido sai.
    janela.update(&mut cx, |janela, cx| {
        janela.salvar_template(cx);
        janela.salvar_template(cx);
    });
    esperar_fora(&mut cx, "o pedido de criar", || chegaram(&falso, "POST /v1/templates ") >= 1);
    esperar(&mut cx, &janela, "o formulário fechado pela resposta", na_lista_de_templates);
    assert_eq!(chegaram(&falso, "POST /v1/templates "), 1);

    // "Apagar" duas vezes, e um "Salvar" no meio, com o primeiro ainda sem resposta: só o apagar sai, uma vez.
    clicar(&mut cx, "template-0");
    janela.update(&mut cx, |janela, cx| {
        janela.apagar_template(cx);
        janela.apagar_template(cx);
        janela.salvar_template(cx);
    });
    esperar_fora(&mut cx, "o pedido de apagar", || chegaram(&falso, "DELETE /v1/templates/") >= 1);
    esperar(&mut cx, &janela, "o formulário fechado pela resposta", na_lista_de_templates);
    assert_eq!((chegaram(&falso, "DELETE /v1/templates/"), chegaram(&falso, "PATCH /v1/templates/")), (1, 0));
}

#[gpui::test]
fn com_a_tela_de_templates_sobre_a_tarefa_aberta_o_cartao_perde_os_botoes_e_volta_com_eles(cx: &mut TestAppContext) {
    let falso = falso_com_o_pedido_da_tarefa();
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    esperar(&mut cx, &janela, "o pedido pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
    clicar(&mut cx, "tarefa-rodando-0");
    esperar(&mut cx, &janela, "a tarefa aberta", |janela| {
        tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.tarefa_id == TAREFA_UM && tarefa.carga_da_conversa == Carga::Pronta)
    });
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM]);
    assert!(na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "negar"));

    // Com a tela de templates por cima, os cartões saem da tela e ficam sem botão: nem Tab,
    // nem Enter, nem Espaço decidem o que a pessoa não vê.
    clicar(&mut cx, "templates");
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
    assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "negar") && !na_tela(&mut cx, "tarefa-aberta"));
    cx.simulate_keystrokes("tab enter tab space");
    cx.run_until_parked();
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    // No formulário, o Tab fica entre os dois campos, e Enter no nome só tenta salvar.
    clicar(&mut cx, "novo-template");
    cx.simulate_keystrokes("tab tab tab");
    cx.run_until_parked();
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
    assert_eq!(decisoes_no_falso(&falso), Vec::<String>::new(), "sem cartão na tela, nada se decide");

    // Esc fecha o formulário, depois a tela; a tarefa aberta e os botões estão onde estavam.
    cx.simulate_keystrokes("escape");
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| {
        assert!(tela_de_templates(janela).is_none());
        assert_eq!(id_da_tarefa_na_tela(janela), Some(TAREFA_UM));
    });
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM]);
    assert!(na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "tarefa-aberta"));
    cx.simulate_keystrokes("tab");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), Some((PEDIDO_UM.to_owned(), DecisaoAprovacaoDecisao::Aprovar)));

    // "Fechar", na lista, faz o mesmo que o Esc.
    clicar(&mut cx, "templates");
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
    clicar(&mut cx, "fechar-templates");
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM]);
    assert!(na_tela(&mut cx, "aprovar"));
    assert_eq!(decisoes_no_falso(&falso), Vec::<String>::new());
}

const TEMPLATE_NOVO: &str = r#"{"id":"templatetemplat9","nome":"Novo","instrucoes":"","criadoEm":1,"atualizadoEm":1}"#;

fn template_de_mentira(id: &str, nome: &str) -> Template {
    Template {
        id: id.into(),
        nome: nome.into(),
        instrucoes: String::new(),
        revisao: "nenhuma".into(),
        revisor_bot_id: None,
        revisor_template_id: None,
        criado_em: 1,
        atualizado_em: 1,
    }
}

/// A abertura do formulário de template que está na tela.
fn abertura_do_template(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> u64 {
    cx.run_until_parked();
    janela.read_with(cx, |janela, _| do_template(janela).expect("formulário de template").abertura)
}

/// A lista de templates de um servidor de mentira que tem só o "Revisar".
fn lista_com_o_revisar(caminho: &str) -> RespostaFalsa {
    if caminho == "/v1/templates" {
        let template = format!(r#"{{"id":"{TEMPLATE_DE_MENTIRA}","nome":"Revisar","instrucoes":"Revise.","criadoEm":1,"atualizadoEm":1}}"#);
        return RespostaFalsa::json(200, &format!(r#"{{"templates":[{template}]}}"#));
    }
    foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true)
}

#[gpui::test]
fn a_resposta_que_chega_depois_de_sair_da_tela_vale_para_o_quadro_e_nao_reabre_nem_mexe_no_formulario(cx: &mut TestAppContext) {
    let falso =
        servidor_com_quadro(fluxo_parado, |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true));
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let credencial = credencial_da(&janela, &mut cx);
    let pedido_de = |abertura| PedidoDeTemplate { credencial: credencial.clone(), abertura, revisao: 0 };

    // O pedido do formulário saiu, e a pessoa deixou a tela antes da resposta: Esc e Esc.
    clicar(&mut cx, "templates");
    clicar(&mut cx, "novo-template");
    cx.simulate_input("Novo");
    let velha = abertura_do_template(&janela, &mut cx);
    cx.simulate_keystrokes("escape escape");
    janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none()));
    janela.update(&mut cx, |janela, cx| {
        janela.ao_salvar_template(&pedido_de(velha), Ok(template_de_mentira("templatetemplat9", "Novo")), cx)
    });
    cx.run_until_parked();
    // A resposta entrou no quadro, mas não reabriu a tela que a pessoa deixou.
    janela.read_with(&cx, |janela, _| {
        assert!(tela_de_templates(janela).is_none());
        assert_eq!(templates_no_app(janela), [("Novo".to_owned(), String::new())]);
    });
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "salvar-template"));

    // Outro pedido a caminho: a pessoa fecha o formulário, abre outro e começa a digitar.
    clicar(&mut cx, "templates");
    clicar(&mut cx, "novo-template");
    let anterior = abertura_do_template(&janela, &mut cx);
    clicar(&mut cx, "cancelar-template");
    clicar(&mut cx, "novo-template");
    cx.simulate_input("Digitando");
    assert_ne!(abertura_do_template(&janela, &mut cx), anterior);
    let intacto = |janela: &Entity<Janela>, cx: &mut VisualTestContext| {
        assert_eq!(texto_do_template(janela, cx), ("Digitando".into(), String::new(), ErrosTemplate::default()));
        janela.read_with(cx, |janela, _| {
            assert!(do_template(janela).is_some_and(|formulario| formulario.pedido.is_none() && formulario.template.is_none()));
            assert_eq!(aviso_do_quadro(janela), None);
        });
    };

    // A falha do pedido velho não põe frase no formulário novo.
    janela.update(&mut cx, |janela, cx| janela.ao_salvar_template(&pedido_de(anterior), Err(ErroApi::Prazo), cx));
    cx.run_until_parked();
    intacto(&janela, &mut cx);
    // O acerto dele entra no quadro e não fecha o formulário novo.
    janela.update(&mut cx, |janela, cx| {
        janela.ao_salvar_template(&pedido_de(anterior), Ok(template_de_mentira("templatetemplat8", "Outro")), cx);
    });
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| assert_eq!(templates_no_app(janela).len(), 2));
    intacto(&janela, &mut cx);
    // O apagar que volta depois também só vale para o quadro.
    janela.update(&mut cx, |janela, cx| janela.depois_de_apagar_template(&pedido_de(anterior), "templatetemplat8", Ok(()), cx));
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| assert_eq!(templates_no_app(janela).len(), 1));
    intacto(&janela, &mut cx);
    assert!(na_tela(&mut cx, "salvar-template"));
}

#[gpui::test]
fn a_resposta_de_um_pedido_que_o_fluxo_ja_passou_na_frente_nao_desfaz_o_que_o_fluxo_trouxe(cx: &mut TestAppContext) {
    let falso = servidor_com_pedidos(fluxo_parado, lista_com_o_revisar, |metodo, caminho| match (metodo, caminho) {
        ("PATCH", _) => {
            let corpo =
                format!(r#"{{"id":"{TEMPLATE_DE_MENTIRA}","nome":"Do pedido","instrucoes":"Revise.","criadoEm":1,"atualizadoEm":2}}"#);
            Some(RespostaFalsa::json(200, &corpo))
        }
        ("POST", "/v1/templates") => Some(RespostaFalsa::json(201, TEMPLATE_NOVO)),
        _ => None,
    });
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    let credencial = credencial_da(&janela, &mut cx);
    let do_outro_aparelho = Template {
        id: TEMPLATE_DE_MENTIRA.into(),
        nome: "Do outro aparelho".into(),
        instrucoes: "Revise.".into(),
        revisao: "nenhuma".into(),
        revisor_bot_id: None,
        revisor_template_id: None,
        criado_em: 1,
        atualizado_em: 3,
    };
    clicar(&mut cx, "templates");
    clicar(&mut cx, "template-0");
    cx.simulate_keystrokes(&"backspace ".repeat("Revisar".len()));
    cx.simulate_input("Do pedido");

    // O clique em "Salvar" e, antes de a resposta dele voltar, o evento de outro aparelho: o
    // evento é mais novo, e a resposta, pedida antes dele, não o desfaz.
    janela.update(&mut cx, |janela, cx| {
        janela.salvar_template(cx);
        janela.do_fluxo(&credencial, DoFluxo::Sinal(Sinal::Evento(Evento::TemplateSalvo { template: do_outro_aparelho })), cx);
    });
    esperar_fora(&mut cx, "o pedido de editar no servidor", || chegaram(&falso, "PATCH /v1/templates/") == 1);
    esperar(&mut cx, &janela, "o formulário fechado pela resposta", na_lista_de_templates);
    janela.read_with(&cx, |janela, _| {
        assert_eq!(templates_no_app(janela), [("Do outro aparelho".to_owned(), "Revise.".to_owned())]);
    });

    // O mesmo para um template criado: o evento do próprio template chegou antes da resposta.
    clicar(&mut cx, "novo-template");
    cx.simulate_input("Novo");
    let do_fluxo = template_de_mentira("templatetemplat9", "Do fluxo");
    janela.update(&mut cx, |janela, cx| {
        janela.salvar_template(cx);
        janela.do_fluxo(&credencial, DoFluxo::Sinal(Sinal::Evento(Evento::TemplateSalvo { template: do_fluxo })), cx);
    });
    esperar_fora(&mut cx, "o pedido de criar no servidor", || chegaram(&falso, "POST /v1/templates ") == 1);
    esperar(&mut cx, &janela, "o formulário fechado pela resposta", na_lista_de_templates);
    janela.read_with(&cx, |janela, _| {
        let nomes: Vec<_> = templates_no_app(janela).into_iter().map(|(nome, _)| nome).collect();
        assert_eq!(nomes, ["Do outro aparelho", "Do fluxo"]);
    });
}

#[gpui::test]
fn a_recusa_do_servidor_vira_frase_no_formulario_de_template_e_a_do_token_desfaz_o_pareamento(cx: &mut TestAppContext) {
    let falso = servidor_com_pedidos(
        fluxo_parado,
        |caminho| {
            if caminho == "/v1/templates" {
                return RespostaFalsa::json(
                    200,
                    &format!(
                        r#"{{"templates":[{{"id":"{TEMPLATE_DE_MENTIRA}","nome":"Revisar","instrucoes":"Revise.","criadoEm":1,"atualizadoEm":1}}]}}"#
                    ),
                );
            }
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true)
        },
        |metodo, caminho| match (metodo, caminho) {
            ("POST", "/v1/templates") => Some(RespostaFalsa::json(400, r#"{"erro":"dados_invalidos"}"#)),
            ("PATCH", _) => Some(RespostaFalsa::json(404, NAO_ENCONTRADO)),
            ("DELETE", _) => Some(RespostaFalsa::json(401, r#"{"erro":"nao_autenticado"}"#)),
            _ => None,
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "templates");

    clicar(&mut cx, "novo-template");
    cx.simulate_input("Novo");
    clicar(&mut cx, "salvar-template");
    esperar(&mut cx, &janela, "a frase do 400", |janela| aviso_do_quadro(janela).is_some());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(aviso_do_quadro(janela).as_deref(), Some("O servidor não aceitou os dados. Confira os campos e tente de novo."));
        assert!(do_template(janela).is_some_and(|formulario| formulario.pedido.is_none()));
    });
    assert_eq!(texto_do_template(&janela, &mut cx).0, "Novo");
    cx.simulate_keystrokes("escape");

    clicar(&mut cx, "template-0");
    cx.simulate_input("!");
    clicar(&mut cx, "salvar-template");
    esperar(&mut cx, &janela, "a frase do 404", |janela| {
        aviso_do_quadro(janela).is_some_and(|frase| frase.starts_with("O servidor não achou"))
    });
    janela.read_with(&cx, |janela, _| assert!(do_template(janela).is_some_and(|formulario| formulario.pedido.is_none())));
    assert!(na_tela(&mut cx, "salvar-template") && na_tela(&mut cx, "apagar-template"));

    // A recusa do token, no apagar, desfaz o pareamento como em qualquer outro pedido.
    clicar(&mut cx, "apagar-template");
    esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
}

mod canal;
mod pendencias;

// --- A tela de rotinas ------------------------------------------------------------------

fn tela_de_rotinas(janela: &Janela) -> Option<&TelaDeRotinas> {
    aberta(janela)?.tela_de_rotinas()
}

fn da_rotina(janela: &Janela) -> Option<&FormularioDeRotina> {
    tela_de_rotinas(janela)?.formulario.as_ref()
}

/// A tela de rotinas está aberta, na lista e sem formulário.
fn na_lista_de_rotinas(janela: &Janela) -> bool {
    tela_de_rotinas(janela).is_some_and(|tela| tela.formulario.is_none())
}

fn rotinas_no_app(janela: &Janela) -> Vec<Rotina> {
    aberta(janela).map(|sessao| sessao.quadro.rotinas().to_vec()).unwrap_or_default()
}

fn rotinas_no_servidor(credencial: &Credencial) -> Vec<Rotina> {
    Api::new().listar_rotinas(credencial).expect("rotinas no servidor").rotinas
}

/// O que o formulário de rotina tem, como iria ao servidor, e os avisos que os campos mostram.
fn campos_da_rotina_na_tela(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> (CamposRotina, ErrosRotina) {
    cx.run_until_parked();
    janela.read_with(cx, |janela, cx| {
        let formulario = da_rotina(janela).expect("formulário de rotina");
        (formulario.campos(cx), formulario.erros(cx))
    })
}

/// Rola o formulário de rotina até o fim com a roda do mouse: o histórico e "Apagar rotina" ficam
/// abaixo da janela de teste.
fn rolar_o_formulario_da_rotina_ao_fim(cx: &mut VisualTestContext) {
    let corpo = area(cx, "formulario-de-rotina");
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: corpo.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-1_000_000.))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
    });
    cx.run_until_parked();
}

/// O elemento está na tela e inteiro dentro da janela, onde um clique o alcança.
fn dentro_da_janela(cx: &mut VisualTestContext, seletor: &'static str) -> bool {
    let janela = area(cx, "formulario-de-rotina");
    cx.debug_bounds(seletor).is_some_and(|area| area.top() >= janela.top() && area.bottom() <= janela.bottom())
}

/// Quantas linhas o histórico do formulário de rotina tem, depois de buscado.
fn execucoes_na_tela(janela: &Janela) -> Option<usize> {
    da_rotina(janela).filter(|formulario| formulario.historico_pronto()).map(FormularioDeRotina::execucoes)
}

#[gpui::test]
fn a_tela_de_rotinas_cria_liga_roda_agora_mostra_o_historico_edita_e_apaga_no_servidor(cx: &mut TestAppContext) {
    let (servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    esperar(&mut cx, &janela, "o servidor com rotinas", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.quadro.tem_rotinas() == Some(true))
    });

    // O botão está no cabeçalho do quadro; a lista toma o lugar das colunas, e o cabeçalho fica.
    assert!(na_tela(&mut cx, "rotinas") && na_tela(&mut cx, "coluna-backlog"));
    clicar(&mut cx, "rotinas");
    janela.read_with(&cx, |janela, _| assert!(na_lista_de_rotinas(janela)));
    assert!(na_tela(&mut cx, "nova-rotina") && na_tela(&mut cx, "fechar-rotinas") && !na_tela(&mut cx, "coluna-backlog"));
    assert!(!na_tela(&mut cx, "rotina-0") && !na_tela(&mut cx, "servidor-sem-rotinas"));

    // O formulário abre no ambiente aberto, com o bot, todo dia às 9:00 e o fuso do sistema, e avisa
    // do acesso do bot. Só a rotina que existe se liga, roda e se apaga.
    clicar(&mut cx, "nova-rotina");
    assert!(na_tela(&mut cx, "salvar-rotina") && na_tela(&mut cx, "cancelar-rotina") && na_tela(&mut cx, "aviso-do-acesso"));
    assert!(!na_tela(&mut cx, "apagar-rotina") && !na_tela(&mut cx, "rodar-rotina") && !na_tela(&mut cx, "ligar-rotina"));
    assert!(!na_tela(&mut cx, "historico-da-rotina") && !na_tela(&mut cx, "rotina-dia-0"));
    let (campos, erros) = campos_da_rotina_na_tela(&janela, &mut cx);
    assert_eq!((campos.ambiente_id.as_str(), campos.bot_id.as_str()), (ambiente.id.as_str(), bot.id.as_str()));
    assert_eq!((campos.frequencia.as_str(), campos.hora, campos.minuto, campos.dia_da_semana), ("todo_dia", 9, 0, None));
    assert!(fuso_no_formato(&campos.fuso), "o fuso do sistema: {:?}", campos.fuso);
    assert_eq!(erros, ErrosRotina::default());

    // Sem título, o aviso aparece no campo e nada sai do app.
    clicar(&mut cx, "salvar-rotina");
    assert!(na_tela(&mut cx, "aviso-do-titulo-da-rotina"));
    assert!(rotinas_no_servidor(&credencial).is_empty());

    // Toda semana: a escolha do dia aparece, com segunda marcada; a pessoa troca para sexta.
    cx.simulate_input("Conferir o site");
    assert!(!na_tela(&mut cx, "aviso-do-titulo-da-rotina"));
    clicar(&mut cx, "rotina-frequencia-3");
    assert!(na_tela(&mut cx, "rotina-dia-5"));
    assert_eq!(campos_da_rotina_na_tela(&janela, &mut cx).0.dia_da_semana, Some(1));
    clicar(&mut cx, "rotina-dia-5");
    clicar(&mut cx, "rotina-prioridade-2");
    clicar(&mut cx, "rotina-template-1");
    clicar(&mut cx, "salvar-rotina");
    esperar(&mut cx, &janela, "a rotina criada, na lista", |janela| na_lista_de_rotinas(janela) && rotinas_no_app(janela).len() == 1);
    let criadas = rotinas_no_servidor(&credencial);
    assert_eq!(criadas.len(), 1);
    let criada = criadas[0].clone();
    assert_eq!(
        (criada.titulo.as_str(), criada.frequencia.as_str(), criada.dia_da_semana, criada.prioridade, criada.ligada),
        ("Conferir o site", "toda_semana", Some(5), 2, false)
    );
    assert!(criada.template_id.is_some());
    assert!(na_tela(&mut cx, "rotina-0") && na_tela(&mut cx, "estado-da-rotina-0") && na_tela(&mut cx, "ligar-rotina-0"));

    // "Ligar", na linha: o servidor calcula o próximo horário, e o clique não abre o formulário.
    clicar(&mut cx, "ligar-rotina-0");
    esperar(&mut cx, &janela, "a rotina ligada", |janela| rotinas_no_app(janela).first().is_some_and(|rotina| rotina.ligada));
    janela.read_with(&cx, |janela, _| assert!(na_lista_de_rotinas(janela)));
    let ligada = rotinas_no_servidor(&credencial).remove(0);
    assert!(ligada.ligada && ligada.proximo_disparo.is_some());

    // O formulário da rotina que existe: o histórico vazio, e "Rodar agora" cria a tarefa e a mostra nele.
    clicar(&mut cx, "rotina-0");
    assert!(dentro_da_janela(&mut cx, "rodar-rotina") && dentro_da_janela(&mut cx, "ligar-rotina") && na_tela(&mut cx, "apagar-rotina"));
    assert!(!dentro_da_janela(&mut cx, "historico-da-rotina"), "o histórico fica embaixo, depois dos botões");
    esperar(&mut cx, &janela, "o histórico vazio", |janela| execucoes_na_tela(janela) == Some(0));
    assert!(na_tela(&mut cx, "historico-da-rotina") && !na_tela(&mut cx, "execucao-0"));
    clicar(&mut cx, "rodar-rotina");
    esperar(&mut cx, &janela, "o disparo no histórico", |janela| execucoes_na_tela(janela) == Some(1));
    assert_eq!(rotinas_no_servidor(&credencial)[0].proximo_disparo, ligada.proximo_disparo, "rodar agora não mexe no horário");
    // "Desligar", no formulário, é a mesma edição.
    clicar(&mut cx, "ligar-rotina");
    esperar(&mut cx, &janela, "a rotina desligada", |janela| rotinas_no_app(janela).first().is_some_and(|rotina| !rotina.ligada));
    assert!(!rotinas_no_servidor(&credencial)[0].ligada);
    rolar_o_formulario_da_rotina_ao_fim(&mut cx);
    assert!(dentro_da_janela(&mut cx, "execucao-0"));
    let execucoes = Api::new().listar_execucoes(&credencial, &criada.id).expect("histórico").execucoes;
    assert_eq!((execucoes.len(), execucoes[0].origem.as_str(), execucoes[0].resultado.as_str()), (1, "agora", "criada"));
    let tarefa_id = execucoes[0].tarefa_id.clone().expect("a tarefa criada");
    esperar(&mut cx, &janela, "a tarefa da rotina no quadro", |janela| coluna_no_app(janela, &tarefa_id).is_some());
    janela.read_with(&cx, |janela, _| assert!(da_rotina(janela).is_some(), "rodar não fecha o formulário"));

    // Com o histórico aberto, uma execução em outro aparelho deve aparecer sem reabrir a tela.
    let outro = parear_pela_api(&servidor, "Segundo desktop");
    Api::new().rodar_rotina(&outro.credencial(), &criada.id).expect("rodar em outro desktop");
    esperar(&mut cx, &janela, "a execução do outro aparelho no histórico", |janela| execucoes_na_tela(janela) == Some(2));

    // Só o título muda: o resto fica como o servidor tem.
    cx.simulate_keystrokes(&"backspace ".repeat("Conferir o site".len()));
    cx.simulate_input("Conferir a loja");
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "a rotina renomeada", |janela| {
        na_lista_de_rotinas(janela) && rotinas_no_app(janela).first().is_some_and(|rotina| rotina.titulo == "Conferir a loja")
    });
    let editada = rotinas_no_servidor(&credencial).remove(0);
    assert_eq!((editada.frequencia.as_str(), editada.dia_da_semana, editada.ligada), ("toda_semana", Some(5), false));

    // "Apagar rotina" apaga no servidor e volta à lista, sem frase; a tarefa que ela criou fica.
    clicar(&mut cx, "rotina-0");
    rolar_o_formulario_da_rotina_ao_fim(&mut cx);
    clicar(&mut cx, "apagar-rotina");
    esperar(&mut cx, &janela, "a rotina apagada", |janela| na_lista_de_rotinas(janela) && rotinas_no_app(janela).is_empty());
    assert!(rotinas_no_servidor(&credencial).is_empty());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(aviso_do_quadro(janela), None);
        assert!(coluna_no_app(janela, &tarefa_id).is_some());
    });

    // "Cancelar" fecha o formulário sem mandar nada, e "Fechar" volta às colunas.
    clicar(&mut cx, "nova-rotina");
    cx.simulate_input("Não vai ficar");
    clicar(&mut cx, "cancelar-rotina");
    janela.read_with(&cx, |janela, _| assert!(na_lista_de_rotinas(janela)));
    assert!(rotinas_no_servidor(&credencial).is_empty());
    clicar(&mut cx, "fechar-rotinas");
    janela.read_with(&cx, |janela, _| assert!(tela_de_rotinas(janela).is_none()));
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "nova-rotina"));
}

#[gpui::test]
fn as_listas_de_ambiente_e_de_bot_levam_a_rotina_a_outro_quadro_e_a_edicao_troca_so_o_bot(cx: &mut TestAppContext) {
    let (_servidor, guardada, primeiro, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let segundo = criar_bot_pela_api(&guardada, "Vigia");
    let obras: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Obras".into() });
    esperar(&mut cx, &janela, "o segundo bot e o segundo ambiente no app", |janela| {
        ambientes_conhecidos(janela) == 2 && aberta(janela).is_some_and(|sessao| sessao.bots.len() == 2)
    });
    // O índice de cada opção é a posição na lista que o app desenha.
    let (do_segundo, do_primeiro, de_obras) = janela.read_with(&cx, |janela, _| {
        let sessao = aberta(janela).expect("sessão");
        let bot = |id: &str| sessao.bots.iter().position(|bot| bot.id == id).expect("bot na lista");
        let de_obras = sessao.quadro.ambientes().iter().position(|outro| outro.id == obras.id).expect("ambiente na lista");
        (bot(&segundo.id), bot(&primeiro.id), de_obras)
    });

    clicar(&mut cx, "rotinas");
    clicar(&mut cx, "nova-rotina");
    cx.simulate_input("Conferir a obra");
    assert_eq!(campos_da_rotina_na_tela(&janela, &mut cx).0.ambiente_id, ambiente.id, "abre no ambiente do quadro");
    clicar(&mut cx, ["rotina-ambiente-0", "rotina-ambiente-1"][de_obras]);
    clicar(&mut cx, ["rotina-bot-0", "rotina-bot-1"][do_segundo]);
    let campos = campos_da_rotina_na_tela(&janela, &mut cx).0;
    assert_eq!((campos.ambiente_id.as_str(), campos.bot_id.as_str()), (obras.id.as_str(), segundo.id.as_str()));
    clicar(&mut cx, "salvar-rotina");
    esperar(&mut cx, &janela, "a rotina criada", |janela| na_lista_de_rotinas(janela) && rotinas_no_app(janela).len() == 1);
    let criada = rotinas_no_servidor(&credencial).remove(0);
    assert_eq!((criada.ambiente_id.as_str(), criada.bot_id.as_str()), (obras.id.as_str(), segundo.id.as_str()));

    // De volta ao primeiro bot: o ambiente e o título ficam como estavam.
    clicar(&mut cx, "rotina-0");
    clicar(&mut cx, ["rotina-bot-0", "rotina-bot-1"][do_primeiro]);
    rolar_o_formulario_da_rotina_ao_fim(&mut cx);
    clicar(&mut cx, "salvar-rotina");
    esperar(&mut cx, &janela, "a rotina com o primeiro bot", |janela| {
        na_lista_de_rotinas(janela) && rotinas_no_app(janela).first().is_some_and(|rotina| rotina.bot_id == primeiro.id)
    });
    let editada = rotinas_no_servidor(&credencial).remove(0);
    assert_eq!((editada.ambiente_id.as_str(), editada.bot_id.as_str()), (obras.id.as_str(), primeiro.id.as_str()));
    assert_eq!(editada.titulo, "Conferir a obra");
}

#[gpui::test]
fn o_horario_que_nao_se_le_avisa_no_campo_e_o_fuso_que_o_servidor_nao_conhece_vira_frase(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    clicar(&mut cx, "rotinas");
    clicar(&mut cx, "nova-rotina");
    cx.simulate_input("Conferir");
    // Tab passa pelo título, pela descrição, pelo horário e pelo fuso.
    cx.simulate_keystrokes("tab tab");
    cx.simulate_keystrokes(&"backspace ".repeat(5));
    cx.simulate_input("25:00");
    clicar(&mut cx, "salvar-rotina");
    assert!(na_tela(&mut cx, "aviso-do-horario-da-rotina") && !na_tela(&mut cx, "aviso-do-titulo-da-rotina"));
    assert_eq!(campos_da_rotina_na_tela(&janela, &mut cx).1.horario(), Some(mensagem_do_horario()));
    assert!(rotinas_no_servidor(&credencial).is_empty());

    // O teclado ficou no horário, o primeiro campo a corrigir.
    cx.simulate_keystrokes(&"backspace ".repeat(5));
    cx.simulate_input("7:30");
    assert!(!na_tela(&mut cx, "aviso-do-horario-da-rotina"));
    cx.simulate_keystrokes("tab");
    cx.simulate_keystrokes(&"backspace ".repeat(limites::FUSO));
    cx.simulate_input("Marte/Olimpo");
    let (campos, erros) = campos_da_rotina_na_tela(&janela, &mut cx);
    assert_eq!((campos.hora, campos.minuto, campos.fuso.as_str(), erros), (7, 30, "Marte/Olimpo", ErrosRotina::default()));
    clicar(&mut cx, "salvar-rotina");
    esperar(&mut cx, &janela, "a recusa do servidor", |janela| aviso_do_quadro(janela).is_some());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(aviso_do_quadro(janela).as_deref(), Some("O servidor não aceitou os dados. Confira os campos e tente de novo."));
        assert!(da_rotina(janela).is_some_and(|formulario| formulario.pedido.is_none()), "o formulário fica com o que a pessoa digitou");
    });
    assert!(na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "salvar-rotina"));
    assert!(rotinas_no_servidor(&credencial).is_empty());
}

#[gpui::test]
fn esc_fecha_uma_camada_de_cada_vez_na_tela_de_rotinas_que_divide_o_lugar_com_a_de_templates(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    clicar(&mut cx, "rotinas");
    // Na lista não há campo: o Tab não tem para onde ir.
    cx.simulate_keystrokes("tab");
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    clicar(&mut cx, "nova-rotina");
    cx.simulate_input("a");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("b");
    cx.simulate_keystrokes("shift-tab");
    cx.simulate_input("c");
    let (campos, _) = campos_da_rotina_na_tela(&janela, &mut cx);
    assert_eq!((campos.titulo.as_str(), campos.descricao.as_str()), ("ac", "b"));

    // O primeiro Esc fecha o formulário, o segundo a tela, e nada foi salvo.
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert!(na_lista_de_rotinas(janela)));
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| {
        assert!(tela_de_rotinas(janela).is_none());
        assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
    });
    assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "nova-rotina"));
    assert!(rotinas_no_servidor(&credencial).is_empty());

    // As duas telas do cabeçalho dividem o lugar: abrir uma fecha a outra.
    clicar(&mut cx, "rotinas");
    clicar(&mut cx, "templates");
    janela.read_with(&cx, |janela, _| assert!(tela_de_rotinas(janela).is_none() && tela_de_templates(janela).is_some()));
    assert!(na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "nova-rotina"));
    clicar(&mut cx, "rotinas");
    janela.read_with(&cx, |janela, _| assert!(tela_de_rotinas(janela).is_some() && tela_de_templates(janela).is_none()));
    assert!(na_tela(&mut cx, "nova-rotina") && !na_tela(&mut cx, "novo-template"));

    // "Nova tarefa" e "Arquivadas" tiram a tela da frente; o clique num bot também.
    clicar(&mut cx, "nova-tarefa");
    janela.read_with(&cx, |janela, _| assert!(tela_de_rotinas(janela).is_none() && da_tarefa(janela).is_some()));
    cx.simulate_keystrokes("escape");
    clicar(&mut cx, "rotinas");
    clicar(&mut cx, "ver-arquivadas");
    janela.read_with(&cx, |janela, _| assert!(tela_de_rotinas(janela).is_none()));
    clicar(&mut cx, "fechar-arquivadas");
    clicar(&mut cx, "rotinas");
    clicar(&mut cx, "bot-0");
    janela.read_with(&cx, |janela, _| assert!(no_quadro(janela).is_none() && tela_de_rotinas(janela).is_none()));
    clicar(&mut cx, "ambiente-0");
    janela.read_with(&cx, |janela, _| assert!(tela_de_rotinas(janela).is_none()));
}

#[gpui::test]
fn apagar_rotina_desvincula_a_tarefa_nas_duas_janelas_sem_reabrir_o_quadro(cx: &mut TestAppContext) {
    let (servidor, sessao, bot, ambiente, primeira, mut a) = abrir_com_quadro(cx);
    let outro = parear_pela_api(&servidor, "Segundo desktop");
    let (segunda, mut b) = abrir(&cofre_com(&outro), cx);
    esperar(&mut b, &segunda, "o segundo quadro conectado", |j| {
        aberta(j).is_some_and(|s| s.quadro.ambiente(&ambiente.id).is_some() && s.conexao == Some(Conexao::Conectada))
    });
    clicar(&mut b, "ambiente-0");
    let entrada =
        validar_rotina(&CamposRotina { titulo: "Boletim".into(), ambiente_id: ambiente.id, bot_id: bot.id, ..CamposRotina::default() })
            .unwrap();
    let api = Api::new();
    let c = sessao.credencial();
    let rotina = api.criar_rotina(&c, &entrada).unwrap();
    let tarefa = api.rodar_rotina(&c, &rotina.id).unwrap().tarefa_id.unwrap();
    for (ctx, janela) in [(&mut a, &primeira), (&mut b, &segunda)] {
        esperar(ctx, janela, "a tarefa concluída nos dois quadros", |j| {
            coluna_no_app(j, &tarefa) == Some(ColunaDaTarefa::Concluida) && rotinas_no_app(j).len() == 1
        });
        janela.read_with(ctx, |j, _| assert_eq!(aberta(j).unwrap().quadro.tarefa(&tarefa).unwrap().rotina_id.as_ref(), Some(&rotina.id)));
        clicar(ctx, "rotinas");
        clicar(ctx, "rotina-0");
        esperar(ctx, janela, "a execução da rotina", |j| execucoes_na_tela(j) == Some(1));
    }
    rolar_o_formulario_da_rotina_ao_fim(&mut a);
    clicar(&mut a, "apagar-rotina");
    for (ctx, janela, aviso) in [(&mut a, &primeira, None), (&mut b, &segunda, Some(AVISO_DE_ROTINA_APAGADA))] {
        esperar(ctx, janela, "a rotina saiu da lista", |j| na_lista_de_rotinas(j) && rotinas_no_app(j).is_empty());
        janela.read_with(ctx, |j, _| {
            assert_eq!(aviso_do_quadro(j).as_deref(), aviso);
            let atual = aberta(j).unwrap().quadro.tarefa(&tarefa).unwrap();
            assert_eq!(atual.coluna, ColunaDaTarefa::Concluida);
            assert_eq!(atual.rotina_id, None, "a tarefa continua, sem referência à rotina apagada");
        });
    }
}

#[gpui::test]
fn a_rotina_de_outro_aparelho_aparece_na_lista_aberta_e_a_apagada_fecha_o_formulario_com_a_frase(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    clicar(&mut cx, "rotinas");
    let entrada = validar_rotina(&CamposRotina {
        titulo: "De outro aparelho".into(),
        ambiente_id: ambiente.id.clone(),
        bot_id: bot.id.clone(),
        ..CamposRotina::default()
    })
    .expect("válida");
    let rotina = Api::new().criar_rotina(&credencial, &entrada).expect("criar de outro aparelho");
    esperar(&mut cx, &janela, "a rotina de outro aparelho", |janela| rotinas_no_app(janela).len() == 1);
    assert!(na_tela(&mut cx, "rotina-0"));

    clicar(&mut cx, "rotina-0");
    esperar(&mut cx, &janela, "o histórico vazio", |janela| execucoes_na_tela(janela) == Some(0));
    // Ligada em outro aparelho: o formulário aberto acompanha o estado dela.
    Api::new().editar_rotina(&credencial, &rotina.id, &edicao_de_ligar(true)).expect("ligar de outro aparelho");
    esperar(&mut cx, &janela, "a rotina ligada", |janela| rotinas_no_app(janela).first().is_some_and(|rotina| rotina.ligada));
    janela.read_with(&cx, |janela, _| assert!(da_rotina(janela).is_some()));

    Api::new().apagar_rotina(&credencial, &rotina.id).expect("apagar de outro aparelho");
    esperar(&mut cx, &janela, "o formulário fechado", na_lista_de_rotinas);
    janela.read_with(&cx, |janela, _| {
        assert_eq!(aviso_do_quadro(janela).as_deref(), Some(AVISO_DE_ROTINA_APAGADA));
        assert!(rotinas_no_app(janela).is_empty());
    });
    assert!(na_tela(&mut cx, "aviso-do-quadro") && !na_tela(&mut cx, "rotina-0") && !na_tela(&mut cx, "salvar-rotina"));
}

#[gpui::test]
fn o_servidor_sem_rotinas_mostra_a_frase_e_nao_oferece_rotina_nova(cx: &mut TestAppContext) {
    let falso =
        servidor_com_quadro(fluxo_parado, |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true));
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    esperar(&mut cx, &janela, "a foto sem rotinas", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.quadro.tem_rotinas() == Some(false))
    });
    clicar(&mut cx, "ambiente-0");
    clicar(&mut cx, "rotinas");
    assert!(na_tela(&mut cx, "servidor-sem-rotinas") && na_tela(&mut cx, "fechar-rotinas") && !na_tela(&mut cx, "nova-rotina"));
    assert_eq!(SERVIDOR_SEM_ROTINAS, "Este servidor ainda não tem rotinas. Atualize o servidor para usá-las.");
    // O quadro segue: só as rotinas faltam.
    clicar(&mut cx, "fechar-rotinas");
    assert!(na_tela(&mut cx, "coluna-backlog"));
}

#[gpui::test]
fn o_clique_no_aviso_do_sistema_com_a_tela_de_rotinas_aberta_fecha_a_tela_e_leva_ao_pedido(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
    let (api, credencial) = (Api::new(), guardada.credencial());
    let ambiente: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
    esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);
    clicar(&mut cx, "ambiente-0");
    clicar(&mut cx, "rotinas");
    clicar(&mut cx, "nova-rotina");
    // Com a tela por cima, o pedido que chegar não tem botões: ninguém decide o que não vê.
    cx.simulate_input("Não vai ficar");

    cx.deactivate_window();
    let tarefa = por_tarefa_na_fila(&credencial, &ambiente, &bot, "!comando uptime", None);
    esperar(&mut cx, &janela, "o pedido da tarefa conhecido", |janela| {
        coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Rodando)
            && aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tarefa_tem_pendente(&tarefa.id))
    });
    let avisos = cx.shown_system_notifications();
    assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");

    // O cartão fica na tarefa, que a tela de rotinas cobria: o clique a tira da frente.
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
    esperar(&mut cx, &janela, "a tarefa aberta no lugar da tela de rotinas", |janela| {
        no_quadro(janela) == Some(ambiente.id.as_str())
            && tela_de_rotinas(janela).is_none()
            && tarefa_carregada(janela, &tarefa.id)
            && seqs_da_tarefa(janela).len() == 2
    });
    assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "aprovar"));
    assert!(!na_tela(&mut cx, "nova-rotina") && !na_tela(&mut cx, "salvar-rotina"));

    // O teclado ficou na janela: Enter e Espaço não decidem nada, e o pedido segue pendente.
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    cx.simulate_keystrokes("enter space enter");
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert_eq!(estados_dos_pedidos(janela), [AprovacaoEstado::Pendente]);
        assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
    });
    assert_eq!(api.listar_aprovacoes(&credencial).expect("pendentes").aprovacoes.len(), 1);
    clicar(&mut cx, "aprovar");
    esperar_fora(&mut cx, "a tarefa concluída, no servidor", || coluna_no_servidor(&credencial, &tarefa) == ColunaDaTarefa::Concluida);
}

#[gpui::test]
fn o_clique_no_aviso_com_a_tarefa_do_pedido_ja_aberta_por_baixo_da_tela_de_rotinas_traz_a_tarefa_de_volta(cx: &mut TestAppContext) {
    let falso = falso_com_o_pedido_da_tarefa();
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "tarefa-rodando-0");
    esperar(&mut cx, &janela, "a tarefa aberta", |janela| {
        tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.tarefa_id == TAREFA_UM && tarefa.carga_da_conversa == Carga::Pronta)
    });
    // A tela de rotinas cobre a tarefa, e a janela sai da frente quando um segundo pedido chega.
    // Este servidor é de antes das rotinas: a tela abre só com a frase, e cobre a tarefa do mesmo jeito.
    clicar(&mut cx, "rotinas");
    assert!(na_tela(&mut cx, "servidor-sem-rotinas"));
    cx.deactivate_window();
    let pedido = pedido_de_tarefa(PEDIDO_DOIS, Some(TAREFA_UM), AprovacaoEstado::Pendente, 5);
    chegar_do_fluxo(&janela, &mut cx, Evento::AprovacaoPedida { aprovacao: pedido });
    let avisos = cx.shown_system_notifications();
    assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());

    // A tarefa do pedido já estava aberta, por baixo: o clique tira a tela da frente e traz os cartões.
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| {
        assert!(tela_de_rotinas(janela).is_none());
        assert_eq!(id_da_tarefa_na_tela(janela), Some(TAREFA_UM));
    });
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM, PEDIDO_DOIS]);
    assert!(na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "servidor-sem-rotinas"));
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
    cx.simulate_keystrokes("enter space");
    cx.run_until_parked();
    assert_eq!(decisoes_no_falso(&falso), Vec::<String>::new(), "o aviso só traz a pessoa ao cartão");
}

#[gpui::test]
fn a_lista_de_arquivadas_carrega_paginas_pelo_botao_e_abre_item_da_segunda_pagina(cx: &mut TestAppContext) {
    let arq_um = format!(
        r#"{{"id":"{TAREFA_UM}","ambienteId":"{AMBIENTE_UM}","botId":"{BOT_DE_MENTIRA}","templateId":null,"titulo":"Mais nova arquivada","descricao":"","prioridade":1,"coluna":"concluida","desfecho":"completa","tentativas":1,"prontaEm":1,"arquivadaEm":200,"criadaEm":1,"atualizadaEm":200}}"#
    );
    let arq_dois = format!(
        r#"{{"id":"{TAREFA_DOIS}","ambienteId":"{AMBIENTE_UM}","botId":"{BOT_DE_MENTIRA}","templateId":null,"titulo":"Mais antiga arquivada","descricao":"","prioridade":1,"coluna":"falhou","desfecho":"parada","tentativas":1,"prontaEm":1,"arquivadaEm":100,"criadaEm":1,"atualizadaEm":100}}"#
    );
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true),
        move |metodo, caminho| {
            if metodo == "GET" && caminho == format!("/v1/ambientes/{AMBIENTE_UM}/tarefas/arquivadas") {
                Some(RespostaFalsa::json(200, &format!(r#"{{"tarefas":[{arq_um}],"temMais":true}}"#)))
            } else if metodo == "GET" && caminho == format!("/v1/ambientes/{AMBIENTE_UM}/tarefas/arquivadas?antes=200-{TAREFA_UM}") {
                Some(RespostaFalsa::json(200, &format!(r#"{{"tarefas":[{arq_dois}],"temMais":false}}"#)))
            } else if metodo == "GET" && caminho == format!("/v1/tarefas/{TAREFA_DOIS}/passagens") {
                Some(passagens_de_mentira(TAREFA_DOIS, 1))
            } else {
                None
            }
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);

    clicar(&mut cx, "ver-arquivadas");
    esperar(&mut cx, &janela, "primeira página de arquivadas", |janela| {
        titulos_das_arquivadas(janela) == Some(vec!["Mais nova arquivada".into()])
    });
    assert!(na_tela(&mut cx, "arquivada-0") && !na_tela(&mut cx, "arquivada-1") && na_tela(&mut cx, "carregar-mais-arquivadas"));

    clicar(&mut cx, "carregar-mais-arquivadas");
    esperar(&mut cx, &janela, "segunda página de arquivadas", |janela| {
        titulos_das_arquivadas(janela) == Some(vec!["Mais nova arquivada".into(), "Mais antiga arquivada".into()])
    });
    assert!(na_tela(&mut cx, "arquivada-1") && !na_tela(&mut cx, "carregar-mais-arquivadas"));

    // Abrir a tarefa vinda da segunda página funciona como qualquer arquivada, só para leitura.
    clicar(&mut cx, "arquivada-1");
    esperar(&mut cx, &janela, "segunda arquivada aberta", |janela| {
        tarefa_na_tela(janela).is_some_and(|t| t.tarefa_id == TAREFA_DOIS && t.carga_da_conversa == Carga::Pronta)
    });
    assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "tarefa-editar"));
}

#[gpui::test]
fn servidor_anterior_as_arquivadas_paginadas_e_ao_bot_revisor(cx: &mut TestAppContext) {
    // Simula um servidor anterior às migrações 14 e 15:
    // - templates não trazem `revisorBotId` nem `revisorTemplateId`;
    // - POST /v1/templates recusa `revisao: "bot"` com 400 `dados_invalidos`;
    // - `/tarefas/arquivadas` responde 404, enquanto `?arquivadas=1` responde a lista completa.
    let arquivada = format!(
        r#"{{"id":"{TAREFA_UM}","ambienteId":"{AMBIENTE_UM}","botId":"{BOT_DE_MENTIRA}","templateId":null,"titulo":"Legada","descricao":"","prioridade":1,"coluna":"concluida","desfecho":"completa","tentativas":1,"prontaEm":1,"arquivadaEm":50,"criadaEm":1,"atualizadaEm":50}}"#
    );
    let template_legado = format!(
        r#"{{"id":"{TEMPLATE_DE_MENTIRA}","nome":"Legado","instrucoes":"Revise.","revisao":"juiz","criadoEm":1,"atualizadoEm":1}}"#
    );
    let falso = servidor_com_rotas(
        fluxo_parado,
        move |caminho| match caminho {
            "/v1/templates" => RespostaFalsa::json(200, &format!(r#"{{"templates":[{template_legado}]}}"#)),
            _ => foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true),
        },
        move |metodo, caminho| match (metodo, caminho) {
            ("GET", c) if c == format!("/v1/ambientes/{AMBIENTE_UM}/tarefas/arquivadas") => Some(RespostaFalsa::json(404, NAO_ENCONTRADO)),
            ("GET", c) if c == format!("/v1/ambientes/{AMBIENTE_UM}/tarefas?arquivadas=1") => {
                Some(RespostaFalsa::json(200, &format!(r#"{{"tarefas":[{arquivada}]}}"#)))
            }
            ("POST", "/v1/templates") => Some(RespostaFalsa::json(400, r#"{"erro":"dados_invalidos"}"#)),
            _ => None,
        },
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);

    // 1. Arquivadas: o desktop faz fallback transparente para `?arquivadas=1`.
    clicar(&mut cx, "ver-arquivadas");
    esperar(&mut cx, &janela, "arquivada carregada pelo fallback", |janela| titulos_das_arquivadas(janela) == Some(vec!["Legada".into()]));
    assert!(na_tela(&mut cx, "arquivada-0") && !na_tela(&mut cx, "carregar-mais-arquivadas"));
    clicar(&mut cx, "fechar-arquivadas");

    // 2. Templates: o legado abre normalmente e tentar criar `revisao: "bot"` mostra o erro sem fechar o formulário.
    clicar(&mut cx, "templates");
    assert!(na_tela(&mut cx, "template-0"));
    clicar(&mut cx, "novo-template");
    cx.simulate_input("Com bot revisor");
    clicar(&mut cx, "template-revisao-2");
    clicar(&mut cx, "salvar-template");
    esperar(&mut cx, &janela, "recusa do servidor antigo no formulário", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.aviso_do_quadro.is_some())
    });
    assert!(na_tela(&mut cx, "salvar-template") && na_tela(&mut cx, "aviso-do-quadro"));
    assert_eq!(chegaram(&falso, "POST /v1/templates "), 1);
}

fn iniciar_arraste(cx: &mut VisualTestContext, origem: &'static str, alvo: gpui::Point<gpui::Pixels>) {
    use gpui::{Modifiers, MouseButton::Left, point, px};
    let area = cx.debug_bounds(origem).expect(origem);
    let de = area.origin + point(area.size.width / 2., px(10.));
    cx.simulate_mouse_move(de, None, Modifiers::default());
    cx.simulate_mouse_down(de, Left, Modifiers::default());
    cx.simulate_mouse_move(de + point(px(8.), px(2.)), Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(alvo, Left, Modifiers::default());
    cx.run_until_parked();
}

fn arrastar(cx: &mut VisualTestContext, origem: &'static str, alvo: gpui::Point<gpui::Pixels>) {
    iniciar_arraste(cx, origem, alvo);
    cx.simulate_mouse_up(alvo, gpui::MouseButton::Left, gpui::Modifiers::default());
    cx.run_until_parked();
}

fn bot_na_lateral(janela: &Entity<Janela>, cx: &mut VisualTestContext, bot: &Bot) -> &'static str {
    match item_do_bot(janela, cx, bot) {
        "tarefa-bot-0" => "bot-0",
        _ => "bot-1",
    }
}

#[gpui::test]
fn arrastar_bot_para_cartao_delega_sem_enfileirar_nos_dois_quadros(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let outro = criar_bot_pela_api(&guardada, "Vigia");
    esperar(&mut cx, &janela, "os dois bots", |j| aberta(j).is_some_and(|s| s.bots.len() == 2));
    let t = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Somar 17 e 25");
    for (destino, alvo) in [(&outro, "tarefa-backlog-0"), (&bot, "geral-0-0")] {
        let origem = bot_na_lateral(&janela, &mut cx, destino);
        let ponto = area(&mut cx, alvo).center();
        arrastar(&mut cx, origem, ponto);
        esperar(&mut cx, &janela, "o novo responsável no mesmo cartão", |j| {
            aberta(j).is_some_and(|s| !s.quadro.em_curso(&t.id) && s.quadro.tarefa(&t.id).is_some_and(|atual| atual.bot_id == destino.id))
        });
        assert!(na_tela(&mut cx, alvo));
        let atual = tarefa_no_servidor(&credencial, &t);
        assert_eq!(atual, Tarefa { bot_id: destino.id.clone(), atualizada_em: atual.atualizada_em, ..t.clone() });
        if destino.id == outro.id {
            clicar(&mut cx, "kanban-geral");
            clicar(&mut cx, "detalhes-0-0");
            clicar(&mut cx, "recolher-barra");
        }
    }
    assert!(na_tela(&mut cx, "painel-kanban"));
    assert_eq!(tarefas_no_servidor(&credencial, &ambiente).len(), 1);
}

#[gpui::test]
fn arrastar_bot_cancelado_ou_com_edicao_concorrente_preserva_o_responsavel(cx: &mut TestAppContext) {
    use awikabot_cliente::contrato::TarefaEdicao;
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let outro = criar_bot_pela_api(&guardada, "Vigia");
    esperar(&mut cx, &janela, "os dois bots", |j| aberta(j).is_some_and(|s| s.bots.len() == 2));
    let t = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Conferir");
    let origem = bot_na_lateral(&janela, &mut cx, &outro);
    let alvo = area(&mut cx, "tarefa-backlog-0").center();
    let soltar = |cx: &mut VisualTestContext| {
        cx.simulate_mouse_up(alvo, gpui::MouseButton::Left, gpui::Modifiers::default());
        cx.run_until_parked();
        janela.read_with(cx, |j, _| assert!(!aberta(j).unwrap().quadro.em_curso(&t.id)));
        assert!(na_tela(cx, "tarefa-backlog-0") && !na_tela(cx, "salvar-tarefa"));
    };
    iniciar_arraste(&mut cx, origem, alvo);
    cx.simulate_keystrokes("escape");
    soltar(&mut cx);
    assert_eq!(tarefa_no_servidor(&credencial, &t), t);
    iniciar_arraste(&mut cx, origem, alvo);
    let edicao = TarefaEdicao { titulo: Some("Alterada".into()), descricao: None, prioridade: None, bot_id: None, template_id: None };
    let alterada = Api::new().editar_tarefa(&credencial, &t.id, &edicao).unwrap();
    esperar(&mut cx, &janela, "edição durante o gesto", |j| aberta(j).unwrap().quadro.tarefa(&t.id) == Some(&alterada));
    soltar(&mut cx);
    assert_eq!(tarefa_no_servidor(&credencial, &t), alterada);
}

#[gpui::test]
fn arrastar_bot_para_backlog_abre_tarefa_e_so_salvar_cria(cx: &mut TestAppContext) {
    let (_servidor, guardada, _, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let outro = criar_bot_pela_api(&guardada, "Vigia");
    esperar(&mut cx, &janela, "os dois bots", |j| aberta(j).is_some_and(|s| s.bots.len() == 2));
    let origem = bot_na_lateral(&janela, &mut cx, &outro);
    let alvo = area(&mut cx, "coluna-backlog").center();
    arrastar(&mut cx, origem, alvo);
    assert!(na_tela(&mut cx, "salvar-tarefa"), "soltar o bot no espaço livre deve abrir o formulário");
    assert_eq!(escolhas(&janela, &mut cx).0, outro.id);
    cx.simulate_keystrokes("escape");
    assert!(tarefas_no_servidor(&credencial, &ambiente).is_empty());
    let segundo: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Site".into() });
    esperar(&mut cx, &janela, "dois ambientes", |j| ambientes_conhecidos(j) == 2);
    clicar(&mut cx, "kanban-geral");
    let alvo = area(&mut cx, "destino-geral-backlog").center();
    arrastar(&mut cx, origem, alvo);
    assert!(na_tela(&mut cx, "delegar-ambiente-1"));
    cx.simulate_keystrokes("escape");
    assert!(!na_tela(&mut cx, "delegar-ambiente-1") && na_tela(&mut cx, "colunas-gerais"));
    arrastar(&mut cx, origem, alvo);
    let indice = janela.read_with(&cx, |j, _| aberta(j).unwrap().quadro.ambientes().iter().position(|a| a.id == segundo.id).unwrap());
    clicar(&mut cx, ["delegar-ambiente-0", "delegar-ambiente-1"][indice]);
    assert_eq!(escolhas(&janela, &mut cx).0, outro.id);
    cx.simulate_input("Revisar a soma");
    clicar(&mut cx, "salvar-tarefa");
    esperar(&mut cx, &janela, "salvou no ambiente escolhido", sem_formulario);
    let lista = tarefas_no_servidor(&credencial, &segundo);
    assert_eq!(lista.len(), 1);
    assert_eq!(lista[0].bot_id, outro.id);
    assert_eq!(lista[0].titulo, "Revisar a soma");
    assert_eq!(lista[0].coluna, ColunaDaTarefa::Backlog);
    assert_eq!(lista[0].tentativas, 0);
    assert!(tarefas_no_servidor(&credencial, &ambiente).is_empty());

    // A delegação parou no Backlog. É só o segundo gesto, no cartão, que executa.
    clicar(&mut cx, "kanban-geral");
    clicar(&mut cx, "detalhes-0-0");
    let fila = area(&mut cx, "destino-geral-pronta").center();
    arrastar(&mut cx, "geral-0-0", fila);
    esperar(&mut cx, &janela, "a tarefa delegada terminou", |j| coluna_no_app(j, &lista[0].id) == Some(ColunaDaTarefa::Concluida));
    assert!(na_tela(&mut cx, "painel-kanban"));
    let pronta = tarefa_no_servidor(&credencial, &lista[0]);
    assert_eq!(pronta.bot_id, outro.id);
    assert_eq!(pronta.tentativas, 1);
    let historico = Api::new().listar_passagens(&credencial, &pronta.id).unwrap();
    use ColunaDaTarefa::{Backlog, Concluida, Pronta, Rodando};
    assert_eq!(historico.passagens.iter().map(|p| p.para).collect::<Vec<_>>(), [Backlog, Pronta, Rodando, Concluida]);
}

#[gpui::test]
fn arrastar_no_ambiente_e_no_geral_respeita_as_colunas_e_o_servidor(cx: &mut TestAppContext) {
    use gpui::{point, px};
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let t = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "!comando ls");
    cx.run_until_parked();
    let falhou = cx.debug_bounds("coluna-falhou").unwrap().center();
    arrastar(&mut cx, "tarefa-backlog-0", falhou);
    assert_eq!(tarefa_no_servidor(&credencial, &t).coluna, ColunaDaTarefa::Backlog);
    let pronta = cx.debug_bounds("coluna-pronta").unwrap().center();
    arrastar(&mut cx, "tarefa-backlog-0", pronta);
    esperar(&mut cx, &janela, "primeira iniciou pelo arraste", |j| selo_no_app(j, &t.id) == Some(Selo::EsperaAprovacao));
    let outra = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Aguardar");
    clicar(&mut cx, "kanban-geral");
    cx.run_until_parked();
    let pronta = cx.debug_bounds("destino-geral-pronta").unwrap().center();
    iniciar_arraste(&mut cx, "geral-0-0", pronta);
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(pronta, gpui::MouseButton::Left, gpui::Modifiers::default());
    cx.run_until_parked();
    assert!(na_tela(&mut cx, "geral-0-0"));
    assert_eq!(tarefa_no_servidor(&credencial, &outra).coluna, ColunaDaTarefa::Backlog);
    arrastar(&mut cx, "geral-0-0", pronta);
    esperar(&mut cx, &janela, "na fila pelo Kanban geral", |j| {
        aberta(j).is_some_and(|s| !s.quadro.em_curso(&outra.id)) && coluna_no_app(j, &outra.id) == Some(ColunaDaTarefa::Pronta)
    });
    assert_eq!(tarefa_no_servidor(&credencial, &outra).coluna, ColunaDaTarefa::Pronta);
    let backlog = cx.debug_bounds("destino-geral-backlog").unwrap().center();
    arrastar(&mut cx, "geral-1-0", backlog);
    esperar(&mut cx, &janela, "devolvida ao Backlog", |j| coluna_no_app(j, &outra.id) == Some(ColunaDaTarefa::Backlog));
    assert_eq!(tarefa_no_servidor(&credencial, &outra).coluna, ColunaDaTarefa::Backlog);
    let antes = cx.debug_bounds("destino-geral-backlog").unwrap();
    arrastar(&mut cx, "largura-backlog", antes.top_right() + point(px(80.), px(10.)));
    let depois = cx.debug_bounds("destino-geral-backlog").unwrap();
    assert!(depois.size.width > antes.size.width + px(45.), "{antes:?} -> {depois:?}");
    let position = cx.debug_bounds("largura-backlog").unwrap().center();
    let button = gpui::MouseButton::Left;
    let modifiers = gpui::Modifiers::default();
    cx.simulate_mouse_move(position, None, modifiers);
    cx.simulate_event(gpui::MouseDownEvent { position, button, modifiers, click_count: 2, first_mouse: false });
    cx.simulate_event(gpui::MouseUpEvent { position, button, modifiers, click_count: 2 });
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("destino-geral-backlog").unwrap().size.width, antes.size.width);
    assert_eq!(tarefa_no_servidor(&credencial, &t).coluna, ColunaDaTarefa::Rodando);

    clicar(&mut cx, "detalhes-0-0");
    assert!(na_tela(&mut cx, "painel-kanban"));
    clicar(&mut cx, "recolher-detalhe");
    assert!(!na_tela(&mut cx, "painel-kanban"));
    clicar(&mut cx, "detalhes-0-0");
    cx.simulate_keystrokes("escape");
    assert!(!na_tela(&mut cx, "painel-kanban") && na_tela(&mut cx, "colunas-gerais"));
    clicar(&mut cx, "detalhes-0-0");
    clicar(&mut cx, "mover-painel-0");
    esperar(&mut cx, &janela, "na fila pelo painel", |j| {
        aberta(j).is_some_and(|s| !s.quadro.em_curso(&outra.id)) && coluna_no_app(j, &outra.id) == Some(ColunaDaTarefa::Pronta)
    });
    assert_eq!(tarefa_no_servidor(&credencial, &outra).coluna, ColunaDaTarefa::Pronta);
    assert!(na_tela(&mut cx, "painel-kanban"));
    clicar(&mut cx, "ir-a-tarefa");
    esperar(&mut cx, &janela, "abriu a tarefa selecionada", |j| id_da_tarefa_na_tela(j) == Some(outra.id.as_str()));
}

#[gpui::test]
fn editar_em_outro_aparelho_durante_o_arraste_impede_enfileirar_o_novo_pedido(cx: &mut TestAppContext) {
    use awikabot_cliente::contrato::TarefaEdicao;
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let tarefa = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Rascunho");
    cx.run_until_parked();
    let fila = cx.debug_bounds("coluna-pronta").unwrap().center();
    iniciar_arraste(&mut cx, "tarefa-backlog-0", fila);
    // O destino continua permitido, mas a pessoa começou a arrastar outra versão.
    let edicao = TarefaEdicao { titulo: Some("Outro pedido".into()), descricao: None, prioridade: None, bot_id: None, template_id: None };
    Api::new().editar_tarefa(&credencial, &tarefa.id, &edicao).unwrap();
    esperar(&mut cx, &janela, "pedido atualizado durante o arraste", |j| {
        aberta(j).and_then(|s| s.quadro.tarefa(&tarefa.id)).is_some_and(|t| t.titulo == "Outro pedido")
    });
    cx.simulate_mouse_up(fila, gpui::MouseButton::Left, gpui::Modifiers::default());
    cx.run_until_parked();
    janela.read_with(&cx, |j, _| assert!(!aberta(j).unwrap().quadro.em_curso(&tarefa.id)));
    assert_eq!(tarefa_no_servidor(&credencial, &tarefa).coluna, ColunaDaTarefa::Backlog);
}
