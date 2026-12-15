//! A janela dirigida sem tela, pelo apoio de testes da GPUI, contra o servidor de verdade:
//! o que se digita, as teclas e os cliques passam pelo mesmo caminho de uma pessoa usando o
//! app. O cofre é o de memória; o do sistema tem teste próprio em `cofre_do_sistema.rs`.

use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

use awikabot_cliente::aprovacoes::{Situacao, situacao_do_bot};
use awikabot_cliente::contrato::{
    AcessoDoMotor, AcessoDoMotorAssinatura, Ambiente, AmbienteEntrada, BotEdicao, BotEntrada, ColunaDaTarefa, CorDeBot, Mensagem,
    MensagemPapel, ModoDeAcesso, MovimentoDaTarefa, MovimentoDaTarefaPara, PedidoPareamento, Tarefa, TarefaEntrada,
};
use awikabot_cliente::despareamento::Revogacao;
use awikabot_cliente::motores::{Lista, rotulo_da_assinatura};
use awikabot_cliente::servidor_de_teste::{RespostaFalsa, ServidorDeTeste, ServidorFalso, enviar_direto, obter_direto};
use awikabot_cliente::sessao::{CofreEmMemoria, Sessao};
use gpui::{
    ClipboardItem, Modifiers, ScrollDelta, ScrollWheelEvent, TestAppContext, TouchPhase, VisualTestContext, WindowVisibility, point,
};

use super::desenho::{LARGURA_DA_BARRA, LARGURA_DA_BARRA_RECOLHIDA};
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
            &BotEntrada {
                perfil: None,
                nome: nome.into(),
                instrucoes: None,
                modelo: None,
                motor: None,
                esforco: None,
                cor: None,
                acesso: None,
            },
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
fn cofre_expo_ao_expirar_nao_devolve_o_foco_ao_chat(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Teste");
    cx.simulate_input("anotação");
    clicar(&mut cx, "abrir-cofre");
    cx.simulate_input("12345678-aaaa-cccc-bbbb-123456789abc");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("antes-do-prazo");
    cx.executor().advance_clock(awikabot_cliente::expo::PRAZO + Duration::from_secs(1));
    assert!(na_tela(&mut cx, "expo-expirado"));
    assert!(!na_tela(&mut cx, "expo-guardar"));
    assert!(!na_tela(&mut cx, "enviar"));
    cx.simulate_input("colagem-atrasada");
    clicar(&mut cx, "fechar-cofre");
    janela.read_with(&cx, |j, cx| {
        assert_eq!(aberta(j).unwrap().compositor.read(cx).texto(), "anotação");
        assert!(!j.cofre.ler().unwrap().unwrap().contains("antes-do-prazo"));
    });
    assert!(Api::new().listar_mensagens(&guardada.credencial(), &bot.id).unwrap().mensagens.is_empty());
}

#[gpui::test]
fn cofre_expo_so_envia_o_estado_e_preserva_o_rascunho(cx: &mut TestAppContext) {
    use awikabot_cliente::expo::Estado;
    cx.executor().allow_parking();
    let servidor = ServidorDeTeste::subir();
    let guardada = parear_pela_api(&servidor, "Computador de teste");
    let bot = criar_bot_pela_api(&guardada, "Engenharia");
    let cofre = cofre_com(&guardada);
    let (janela, mut cx) = abrir(&cofre, cx);
    esperar(&mut cx, &janela, "bot disponível", pronta_com_bot);
    cx.simulate_input("rascunho reservado");
    clicar(&mut cx, "abrir-cofre");
    assert!(!na_tela(&mut cx, "enviar"));
    cx.simulate_input("12345678-aaaa-cccc-bbbb-123456789abc");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("marcador-ficticio");
    clicar(&mut cx, "expo-guardar");
    assert!(na_tela(&mut cx, "expo-uma"));
    assert!(cofre.valor().unwrap().contains("marcador-ficticio"));
    clicar(&mut cx, "expo-uma");
    esperar(&mut cx, &janela, "primeira consulta", |j| aberta(j).is_some_and(|s| s.historico_expo.len() == 3));
    assert!(na_tela(&mut cx, "expo-enviar"));
    clicar(&mut cx, "fechar-cofre");
    assert!(Api::new().listar_mensagens(&guardada.credencial(), &bot.id).unwrap().mensagens.is_empty());
    clicar(&mut cx, "abrir-cofre");
    clicar(&mut cx, "expo-sempre");
    esperar(&mut cx, &janela, "consulta autorizada", |j| aberta(j).is_some_and(|s| s.historico_expo.len() == 5));
    clicar(&mut cx, "expo-enviar");
    esperar(&mut cx, &janela, "turno do bot", resposta_completa);
    let mensagens = Api::new().listar_mensagens(&guardada.credencial(), &bot.id).unwrap().mensagens;
    assert_eq!(mensagens.len(), 2);
    assert_eq!(mensagens[0].texto, Estado::Concluida.mensagem());
    assert!(mensagens.iter().all(|m| !m.texto.contains("marcador-ficticio")));
    janela.read_with(&cx, |j, cx| assert_eq!(aberta(j).unwrap().compositor.read(cx).texto(), "rascunho reservado"));
    clicar(&mut cx, "abrir-cofre");
    clicar(&mut cx, "expo-repetir");
    clicar(&mut cx, "expo-revogar");
    assert!(na_tela(&mut cx, "expo-guardar"));
    assert!(!na_tela(&mut cx, "expo-enviar"));
    assert!(!cofre.valor().unwrap().contains("marcador-ficticio"));
    assert_eq!(sessao::carregar(cofre.as_ref()), Some(guardada));
    cx.simulate_keystrokes("escape");
    assert!(na_tela(&mut cx, "enviar"));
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
            dispositivo: awikabot_cliente::contrato::Dispositivo { id: "abcdefgh12345678".into(), nome: "Computador".into(), criado_em: 1 },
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
        assert_eq!(aviso_do_pareamento(janela).as_deref(), Some("Não foi possível guardar o pareamento neste computador. Tente de novo."));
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
    let edicao = BotEdicao {
        perfil: None,
        nome: Some("Scout editado".into()),
        instrucoes: None,
        modelo: None,
        esforco: None,
        cor: None,
        acesso: None,
    };
    Api::new().editar_bot(&credencial, &scout.id, &edicao).expect("editar pela API");
    esperar(&mut cx, &janela, "o bot novo e a edição pelo fluxo", |janela| {
        aberta(janela).is_some_and(|sessao| {
            sessao.bots.iter().any(|bot| bot.id == novo.id) && sessao.bots.iter().any(|bot| bot.nome == "Scout editado")
        })
    });
    // A pessoa abre o bot novo.
    janela.update(&mut cx, |janela, cx| janela.selecionar(&credencial, novo.id.clone(), cx));

    // A lista velha chega agora: não tira o bot novo, não desfaz a edição, não muda a seleção.
    janela.update(&mut cx, |janela, cx| {
        let rodada = aberta(janela).expect("sessão").rodada_dos_bots;
        janela.ao_carregar_bots(&credencial, rodada, revisao, antiga, cx);
    });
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
        let textos: Vec<_> = aberta(janela).expect("sessão").conversa.mensagens.iter().map(|mensagem| mensagem.texto.as_str()).collect();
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
fn editor_de_profissao_salva_skill_memoria_e_destino(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Ana");
    clicar(&mut cx, "editar-bot");
    esperar(&mut cx, &janela, "a biblioteca", |j| aberta(j).is_some_and(|s| s.formulario.as_ref().is_some_and(|f| f.profissoes_prontas())));
    clicar(&mut cx, "profissao-redacao");
    clicar(&mut cx, "proxima-revisao");
    assert!(na_tela(&mut cx, "importar-skill"));
    cx.simulate_keystrokes("tab tab tab");
    cx.simulate_input("Preferir datas por extenso.");
    clicar(&mut cx, "salvar-bot");
    esperar(&mut cx, &janela, "a especialidade no bot", |j| {
        aberta(j).is_some_and(|s| s.formulario.is_none() && s.bots[0].especialidade.is_some())
    });
    let perfil = Api::new().perfil(&guardada.credencial(), &bot.id).unwrap();
    assert_eq!((perfil.titulo.as_str(), perfil.proxima.as_str()), ("Redator", "revisao"));
    assert!(!perfil.skill.is_empty());
    assert_eq!(perfil.memoria, "Preferir datas por extenso.");
}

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

    // A busca da abertura, sem pedidos, chega depois da lista nova na mesma revisão.
    janela.update(&mut cx, |janela, cx| {
        let sessao = aberta(janela).expect("sessão");
        let (credencial, revisao) = (sessao.credencial.clone(), sessao.aprovacoes.revisao());
        janela.ao_buscar_aprovacoes(&credencial, 1, revisao, Ok(ListaAprovacoes { aprovacoes: vec![] }), cx);
        assert!(com_o_cartao_do_pedido(janela));
        let sessao = aberta(janela).expect("sessão");
        let revisao = sessao.bots.revisao();
        let rodada = sessao.rodada_dos_bots;
        assert!(rodada > 0 && !sessao.bots.is_empty());
        janela.ao_carregar_bots(&credencial, rodada - 1, revisao, Ok(ListaBots { bots: vec![] }), cx);
        assert!(!aberta(janela).expect("sessão").bots.is_empty());
    });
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
    esperar(&mut cx, &janela, "catálogo e histórico ao iniciar a conversa", |janela| {
        com_catalogo(janela) && aberta(janela).is_some_and(|sessao| !sessao.leitura.abrir_no_fim)
    });
    assert!(na_tela(&mut cx, "motor-da-conversa") && na_tela(&mut cx, "inicio-da-conversa"));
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
    assert!(na_tela(&mut cx, "resposta-em-pausa") && !na_tela(&mut cx, "inicio-da-conversa"));
    let pergunta = cx.debug_bounds("pergunta").expect("pergunta na conversa");
    let lista = cx.debug_bounds("mensagens").expect("conversa");
    assert!(pergunta.left() > lista.center().x && pergunta.right() <= lista.right(), "pergunta curta à direita");
    assert!(pergunta.size.height <= px(70.), "a pergunta de uma linha ficou espremida: {pergunta:?}");

    clicar(&mut cx, "aprovar");
    esperar(&mut cx, &janela, "pedido aprovado e resposta completa", |janela| {
        estados_dos_pedidos(janela) == [AprovacaoEstado::Aprovada] && resposta_completa(janela)
    });
    assert!(!na_tela(&mut cx, "aprovar"), "resolvido, o cartão vira uma linha, sem botões");
    assert!(!na_tela(&mut cx, "resposta-em-pausa"));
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
    let movimento = MovimentoDaTarefa { para: MovimentoDaTarefaPara::Pronta, tentativa: None };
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
    assert!(!na_tela(&mut cx, "resposta-em-pausa") && !na_tela(&mut cx, "inicio-da-conversa"));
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
        aberta(janela).is_some_and(|sessao| sessao.ambiente_aberto() == Some(ambiente.id.as_str()) && sessao.foco_dos_cartoes.len() == 1)
    });
    assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "negar") && !na_tela(&mut cx, "enviar"));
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

    // Uma tarefa que não termina sozinha (`!demora`, no motor simulado): a conversa do bot diz que
    // ele roda a tarefa, e o "Parar" dela, que é o do bot, para a tarefa.
    let longa = por_tarefa_na_fila(&credencial, &ambiente, &bot, "Tarefa longa", Some("!demora um instante".into()));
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
    api.decidir_aprovacao(&outro.credencial(), &pedido.id, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Negar }).expect("negar");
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
    esperar(&mut cx, &janela, "o pedido pendente aparece sem o fluxo", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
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
    assert!(!aviso.body.contains("senha-do-banco") && !aviso.title.contains("senha-do-banco"), "o aviso não leva o conteúdo: {aviso:?}");
    // Nem o nome da ferramenta: do pedido, o aviso só diz qual bot espera, como o aviso push do celular.
    let ferramenta = janela.read_with(&cx, |janela, _| {
        let sessao = aberta(janela).expect("sessão aberta");
        sessao.aprovacoes.do_bot(&segundo.id).first().map(|pedido| pedido.ferramenta.clone()).expect("o pedido do segundo bot")
    });
    assert!(!ferramenta.is_empty());
    assert!(
        !aviso.body.contains(&ferramenta) && !aviso.title.contains(&ferramenta),
        "o aviso não diz a ferramenta ({ferramenta}): {aviso:?}"
    );
    assert_eq!(aviso.body.as_ref(), "Abra o awikabot para ver o pedido e decidir.");
    assert!(aviso.actions.is_empty(), "a decisão é no cartão, que mostra o pedido inteiro");

    // O clique no aviso traz a janela para a conversa do bot que pediu.
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: aviso.tag.clone(), action_id: None });
    esperar(&mut cx, &janela, "conversa do segundo bot aberta", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.selecionado.as_deref() == Some(segundo.id.as_str()))
            && estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]
    });
    assert!(na_tela(&mut cx, "aprovar"));
}

/// O clique no botão da barra de tarefas, no Windows, ativa a janela ainda minimizada e só depois
/// a restaura. Se o aviso fosse recolhido já na ativação, o Windows perderia a restauração, e a
/// janela ficaria minimizada até um segundo clique: o aviso só sai com a janela à mostra.
#[gpui::test]
fn a_janela_minimizada_ativada_so_recolhe_o_aviso_depois_de_voltar_a_tela(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
    // A pessoa minimiza a janela: ela some da tela e deixa de ser a ativa.
    cx.simulate_visibility_change(WindowVisibility::Hidden);
    cx.deactivate_window();
    janela.read_with(&cx, |janela, _| assert!(!janela.na_frente));
    Api::new().enviar_turno(&guardada.credencial(), &bot.id, &PedidoTurno { texto: "!comando uptime".into() }).expect("turno");
    esperar(&mut cx, &janela, "pedido pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
    let avisos = cx.shown_system_notifications();
    assert_eq!(avisos.len(), 1, "o pedido com a janela minimizada vira aviso: {avisos:?}");
    let etiqueta = avisos[0].tag.to_string();

    // O clique no botão: primeiro a ativação, com a janela ainda minimizada.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| assert!(!janela.na_frente, "ativa e minimizada, a janela ainda não está na frente"));
    assert!(cx.dismissed_system_notifications().is_empty(), "o aviso fica enquanto a janela não volta à tela");

    // Depois a restauração: com a janela à mostra, o aviso cumpriu o papel.
    cx.simulate_visibility_change(WindowVisibility::Visible);
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| assert!(janela.na_frente));
    assert_eq!(cx.dismissed_system_notifications().iter().map(ToString::to_string).collect::<Vec<_>>(), vec![etiqueta]);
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
    let etiqueta = etiqueta_do_pedido(&pedido.id);
    assert_eq!(cx.delivered_system_notifications().iter().map(|aviso| aviso.tag.to_string()).collect::<Vec<_>>(), vec![etiqueta.clone()]);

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
fn atualizar_a_tela_de_motores_mostra_a_recusa_sem_iniciar_login(cx: &mut TestAppContext) {
    let buscas = AtomicUsize::new(0);
    let falso = servidor_com_motores(move |metodo, caminho| {
        assert_eq!((metodo, caminho), ("GET", "/v1/motores/acessos"));
        if buscas.fetch_add(1, Ordering::SeqCst) == 0 {
            RespostaFalsa::json(200, ACESSOS_DE_MENTIRA)
        } else {
            let lista = ACESSOS_DE_MENTIRA.replace(r#""assinatura":"ausente""#, r#""assinatura":"conectada","estadoLogin":"recusado""#);
            RespostaFalsa::json(200, &lista)
        }
    });
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    clicar(&mut cx, "motores");
    esperar(&mut cx, &janela, "motores carregados", motores_carregados);
    clicar(&mut cx, "motores-atualizar");
    esperar(&mut cx, &janela, "aviso de login recusado", |janela| {
        tela_de_motores(janela)
            .and_then(|tela| tela.estado.acesso("claude-code"))
            .is_some_and(|acesso| rotulo_da_assinatura(acesso).contains("recusado"))
    });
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
        let assinaturas: Vec<_> = tela_de_motores(janela).expect("tela").estado.acessos().iter().map(rotulo_da_assinatura).collect();
        assert_eq!(assinaturas, ["sem login no servidor", "login salvo, uso ainda não confirmado", "o servidor não sabe conferir"]);
    });

    // O Codex com um bot respondendo não troca de acesso.
    clicar(&mut cx, "acesso-codex-chave");
    esperar(&mut cx, &janela, "o aviso do motor em uso", |janela| {
        aviso_do_motor(janela, "codex").as_deref() == Some("Um bot do Codex está respondendo. Espere a resposta terminar e tente de novo.")
    });
    janela
        .read_with(&cx, |janela, _| assert_eq!(acesso_na_tela(janela, "codex").map(|acesso| acesso.modo), Some(ModoDeAcesso::Assinatura)));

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

    // Uma resposta que não termina sozinha (`!demora`, no motor simulado): o bot segue respondendo
    // até o clique em "Parar", por mais que o teste demore a chegar nele.
    cx.simulate_input("!demora um instante");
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
        assert!(!ultima.texto.is_empty() && "um instante".starts_with(&ultima.texto), "fica o que já tinha chegado: {:?}", ultima.texto);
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

/// A recusa do último envio ao bot selecionado, que fica embaixo da conversa dele.
fn aviso_do_envio(janela: &Janela) -> Option<String> {
    let sessao = aberta(janela)?;
    sessao.avisos_de_envio.get(sessao.selecionado.as_deref()?).map(ToString::to_string)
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
    // Uma resposta que não termina sozinha (`!demora`, no motor simulado): o servidor recusa outro
    // envio para o mesmo bot até alguém a parar. Com uma resposta longa no lugar, que termina em
    // poucos segundos, uma máquina lenta só chegava ao segundo Enter depois do fim dela, e o servidor
    // aceitava o envio.
    cx.simulate_input("!demora um instante");
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "resposta chegando", |janela| {
        ultima_mensagem(janela).is_some_and(|ultima| ultima.estado == MensagemEstado::EmAndamento && !ultima.texto.is_empty())
    });
    assert_eq!(texto_do_campo(&janela, &mut cx), "", "aceito o envio, o texto sai do campo");

    // Enter com o bot ainda respondendo: o servidor responde 409, e o texto não pode sumir.
    cx.simulate_input("não me perca");
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "aviso da recusa", |janela| aviso_do_envio(janela).is_some());
    janela.read_with(&cx, |janela, _| assert_eq!(aviso_do_envio(janela).as_deref(), Some("O bot ainda está respondendo.")));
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
    janela.read_with(&cx, |janela, _| assert_eq!((aviso_do_envio(janela), aviso_da_sessao(janela)), (None, None)));
}

#[gpui::test]
fn falha_de_rede_no_envio_pelo_botao_deixa_o_texto_no_campo(cx: &mut TestAppContext) {
    let (servidor, _guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
    cx.simulate_input("ainda estou aqui");
    // O servidor sai do ar antes do clique.
    drop(servidor);
    clicar(&mut cx, "enviar");
    esperar(&mut cx, &janela, "aviso da falha de rede", |janela| aviso_do_envio(janela).is_some());
    janela.read_with(&cx, |janela, _| {
        assert_eq!(aviso_do_envio(janela).as_deref(), Some("Sem resposta do servidor. Confira o endereço e a rede."));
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
    // O aviso vale enquanto o texto recusado está no campo: apagado o texto, ele sai.
    cx.simulate_keystrokes("secondary-a backspace");
    assert_eq!(texto_do_campo(&janela, &mut cx), "");
    janela.read_with(&cx, |janela, _| assert_eq!(aviso_do_envio(janela), None));
    assert!(!na_tela(&mut cx, "aviso-do-envio"));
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
    let aceite = Api::new().enviar_turno(&guardada.credencial(), &bot.id, &PedidoTurno { texto: envio.texto().to_owned() }).expect("turno");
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
fn a_lateral_na_janela_minima_mostra_tres_bots_e_dois_ambientes(cx: &mut TestAppContext) {
    let (_servidor, guardada, _, janela, mut cx) = abrir_com_bot(cx, "Atlas");
    criar_bot_pela_api(&guardada, "Vigia");
    let terceiro = criar_bot_pela_api(&guardada, "Scout");
    for nome in ["Editorial", "Laboratório", "Pesquisa"] {
        let _: Ambiente = enviar_direto(&guardada.credencial(), "/v1/ambientes", &AmbienteEntrada { nome: nome.into() });
    }
    esperar(&mut cx, &janela, "três bots e três ambientes", |janela| {
        aberta(janela).is_some_and(|s| s.bots.len() == 3 && s.quadro.ambientes().len() == 3)
    });
    cx.simulate_resize(gpui::size(px(640.), px(420.)));
    cx.run_until_parked();
    let lista = cx.debug_bounds("lista-de-bots").unwrap();
    let ultimo = cx.debug_bounds("bot-2").unwrap();
    assert!(cx.debug_bounds("bot-0").unwrap().top() >= lista.top() && ultimo.bottom() <= lista.bottom(), "{ultimo:?} em {lista:?}");
    let motores = cx.debug_bounds("motores").unwrap();
    let desparear = cx.debug_bounds("desparear").unwrap();
    assert!(motores.right() <= desparear.left() && desparear.bottom() <= px(420.));
    assert!(cx.debug_bounds("ambiente-1").unwrap().bottom() <= cx.debug_bounds("lista-de-ambientes").unwrap().bottom());
    clicar(&mut cx, "bot-2");
    esperar(&mut cx, &janela, "terceiro bot selecionado", |j| selecionado(j) == Some(terceiro.id.as_str()));
    cx.simulate_resize(gpui::size(px(980.), px(680.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("motores").unwrap().bottom() <= cx.debug_bounds("desparear").unwrap().top());
    assert_eq!(cx.debug_bounds("bot-2").unwrap().size.height, px(48.));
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
        assert_eq!(aviso_do_envio(janela).as_deref(), Some(AVISO_SEM_CONFIRMACAO));
        let sessao = aberta(janela).expect("sessão");
        assert!(!sessao.rascunhos.enviando(&bot.id), "o envio sem confirmação já voltou");
    });
    // Uma mensagem igual na conversa não confirma o envio: pode ter vindo de outro aparelho. O
    // texto fica, e quem decide se manda de novo é a pessoa.
    assert_eq!(texto_do_campo(&janela, &mut cx), "chegou?");
}

#[gpui::test]
fn a_recusa_pelo_limite_de_turnos_fica_so_na_conversa_do_bot_recusado(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    // Uma vaga só: com o Scout respondendo, o servidor recusa o envio ao Vigia com 429
    // `limite_de_turnos`, como no Pi com quatro bots respondendo e um quinto.
    let servidor = ServidorDeTeste::subir_com(&[("AWIKA_TURNOS_SIMULTANEOS", "1")]);
    let guardada = parear_pela_api(&servidor, "Computador de teste");
    let scout = criar_bot_pela_api(&guardada, "Scout");
    let vigia = criar_bot_pela_api(&guardada, "Vigia");
    let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
    esperar(&mut cx, &janela, "sessão conectada, com os dois bots", |janela| {
        pronta_com_bot(janela) && aberta(janela).is_some_and(|sessao| sessao.bots.len() == 2)
    });
    janela.read_with(&cx, |janela, _| assert_eq!(selecionado(janela), Some(scout.id.as_str())));

    // O Scout ocupa a vaga com uma resposta que não termina sozinha.
    cx.simulate_input("!demora um instante");
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "resposta do Scout chegando", |janela| {
        ultima_mensagem(janela).is_some_and(|ultima| ultima.estado == MensagemEstado::EmAndamento && !ultima.texto.is_empty())
    });

    // O envio ao Vigia é recusado pelo limite: o aviso aparece na conversa dele, e o texto fica.
    clicar(&mut cx, "bot-1");
    esperar(&mut cx, &janela, "conversa do Vigia aberta", |janela| selecionado(janela) == Some(vigia.id.as_str()));
    cx.simulate_input("para o Vigia");
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "envio ao Vigia de volta", |janela| {
        aberta(janela).is_some_and(|sessao| !sessao.rascunhos.enviando(&vigia.id))
    });
    assert!(na_tela(&mut cx, "aviso-do-envio"), "a recusa aparece na conversa do Vigia");
    janela.read_with(&cx, |janela, _| {
        assert_eq!(aviso_do_envio(janela).as_deref(), Some("O servidor já está com o máximo de respostas em andamento."));
        assert_eq!(aviso_da_sessao(janela), None);
    });
    assert_eq!(texto_do_campo(&janela, &mut cx), "para o Vigia", "recusado o envio, o texto fica no campo");
    assert_eq!(enviadas_ao_servidor(&guardada.credencial(), &vigia), Vec::<String>::new(), "nada chegou ao Vigia");

    // Na conversa do Scout, cuja mensagem foi aceita, a recusa do Vigia não aparece.
    clicar(&mut cx, "bot-0");
    esperar(&mut cx, &janela, "conversa do Scout aberta", |janela| selecionado(janela) == Some(scout.id.as_str()));
    assert!(!na_tela(&mut cx, "aviso-da-sessao"), "a recusa do Vigia não é aviso da sessão");
    assert!(!na_tela(&mut cx, "aviso-do-envio"), "a recusa do Vigia não aparece na conversa do Scout");

    // De volta ao Vigia, com o texto ainda no campo, o aviso continua lá.
    clicar(&mut cx, "bot-1");
    esperar(&mut cx, &janela, "conversa do Vigia aberta de novo", |janela| selecionado(janela) == Some(vigia.id.as_str()));
    assert_eq!(texto_do_campo(&janela, &mut cx), "para o Vigia");
    assert!(na_tela(&mut cx, "aviso-do-envio"), "de volta ao Vigia, a recusa continua à vista");

    // Liberada a vaga, o mesmo texto vai ao Vigia com outro Enter, e o aviso sai.
    clicar(&mut cx, "bot-0");
    esperar(&mut cx, &janela, "conversa do Scout aberta", |janela| selecionado(janela) == Some(scout.id.as_str()));
    clicar(&mut cx, "parar");
    esperar(&mut cx, &janela, "resposta do Scout interrompida", |janela| {
        ultima_mensagem(janela).is_some_and(|ultima| ultima.estado == MensagemEstado::Parada)
    });
    clicar(&mut cx, "bot-1");
    esperar(&mut cx, &janela, "conversa do Vigia aberta", |janela| selecionado(janela) == Some(vigia.id.as_str()));
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "resposta do Vigia", |janela| {
        resposta_completa(janela) && ultima_mensagem(janela).is_some_and(|ultima| ultima.texto == "Você disse: para o Vigia")
    });
    assert_eq!(texto_do_campo(&janela, &mut cx), "");
    assert!(!na_tela(&mut cx, "aviso-do-envio"), "aceito o envio, o aviso da recusa sai");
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

#[gpui::test]
fn a_conversa_no_fim_continua_nele_quando_a_area_dela_encolhe_e_o_botao_de_descer_nao_cobre_a_tarefa(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
    let (api, credencial) = (Api::new(), guardada.credencial());
    // Uma conversa mais alta que a janela, com a pessoa no fim.
    for numero in 1..=3 {
        api.enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: "palavra ".repeat(200) }).expect("turno");
        esperar(&mut cx, &janela, "resposta completa", |janela| {
            resposta_completa(janela) && aberta(janela).is_some_and(|sessao| sessao.conversa.mensagens.len() == 2 * numero)
        });
    }
    janela.read_with(&cx, |janela, _| {
        assert!(aberta(janela).expect("sessão").leitura.rolagem.max_offset().y > px(0.), "a conversa não cabe")
    });
    assert!(rolagem_no_fim(&janela, &mut cx));

    // O bot passa a rodar uma tarefa que não termina sozinha: a conversa termina na linha dela.
    let ambiente: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Quadro".into() });
    let tarefa = por_tarefa_na_fila(&credencial, &ambiente, &bot, "Tarefa longa", Some("!demora um instante".into()));
    esperar(&mut cx, &janela, "bot ocupado pela tarefa", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.bots[0].tarefa_ativa.as_deref() == Some(tarefa.id.as_str()))
    });
    assert!(na_tela(&mut cx, "abrir-tarefa-do-bot"));
    assert!(rolagem_no_fim(&janela, &mut cx), "a linha da tarefa entra com a conversa no fim");

    // Enter com o bot ocupado: o aviso da recusa entra abaixo da conversa e encolhe a área dela.
    // A conversa continua no fim, sem o botão de descer, que ficaria por cima do "Abrir a tarefa".
    cx.simulate_input("ainda aí?");
    cx.simulate_keystrokes("enter");
    esperar(&mut cx, &janela, "aviso da recusa", |janela| aviso_do_envio(janela).is_some());
    assert!(na_tela(&mut cx, "aviso-do-envio"));
    assert!(rolagem_no_fim(&janela, &mut cx), "o aviso não tira a conversa do fim");
    assert!(!na_tela(&mut cx, "descer"), "no fim, não há botão de descer");
    let (lista, linha) = (cx.debug_bounds("mensagens").expect("lista"), cx.debug_bounds("tarefa-do-bot").expect("linha da tarefa"));
    assert!(linha.bottom() <= lista.bottom(), "a linha da tarefa está inteira à vista: {linha:?} em {lista:?}");

    // Quem sobe para ler continua podendo sair do fim, e o botão volta.
    rolar_ao_comeco(&mut cx);
    assert!(!rolagem_no_fim(&janela, &mut cx));
    assert!(na_tela(&mut cx, "descer"));

    clicar(&mut cx, "parar");
    esperar(&mut cx, &janela, "bot livre depois de parar", |janela| {
        aberta(janela).is_some_and(|sessao| !sessao.bots[0].turno_ativo && !sessao.parando)
    });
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
            let pendentes = [pedido_de_mentira(PRIMEIRO, "ls", 2, "pendente"), pedido_de_mentira(SEGUNDO, "rm -rf build", 3, "pendente")];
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

// --- Integrações Google -------------------------------------------------------

#[gpui::test]
fn integracoes_google_mostra_previa_oauth_salva_permissoes_e_sinaliza_no_cabecalho(cx: &mut TestAppContext) {
    use awikabot_cliente::contrato::ServicoGoogle;

    cx.executor().allow_parking();
    let servidor = ServidorDeTeste::subir_com(&[("AWIKA_GOOGLE_CLIENT_ID", "cliente-google-gpui-teste")]);
    let guardada = parear_pela_api(&servidor, "Computador de teste");
    let bot = criar_bot_pela_api(&guardada, "Scout");
    let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
    esperar(&mut cx, &janela, "sessão conectada com o bot", pronta_com_bot);
    cx.simulate_resize(gpui::size(px(1000.), px(1600.)));
    assert!(!na_tela(&mut cx, "bot-servicos-google"), "bot começa sem serviços Google ativos");

    // Abre a partir da tela "Motores" e fecha pelo Esc.
    clicar(&mut cx, "motores");
    esperar(&mut cx, &janela, "motores carregados", motores_carregados);
    clicar(&mut cx, "motores-integracoes-google");
    esperar(&mut cx, &janela, "integração Google carregada", |janela| {
        aberta(janela).and_then(|s| s.google.as_ref()).is_some_and(|t| {
            matches!(t.estado.carga(), awikabot_cliente::google::CargaGoogle::Pronta(_)) && !t.estado.carregando_permissoes()
        })
    });
    assert!(!na_tela(&mut cx, "enviar"), "a tela Google toma o lugar da conversa");
    cx.simulate_keystrokes("escape");
    assert!(na_tela(&mut cx, "enviar"), "Esc fecha a tela Google");

    // Reabre pelo botão "Google" no cabeçalho da conversa.
    clicar(&mut cx, "abrir-integracoes-google");
    esperar(&mut cx, &janela, "permissões carregadas", |janela| {
        aberta(janela).and_then(|s| s.google.as_ref()).is_some_and(|t| {
            matches!(t.estado.carga(), awikabot_cliente::google::CargaGoogle::Pronta(_)) && !t.estado.carregando_permissoes()
        })
    });

    // Prévia de escopos antes do consentimento e início do fluxo OAuth PKCE.
    assert!(!na_tela(&mut cx, "google-previa-escopos"));
    clicar(&mut cx, "google-oauth-leitura-calendar");
    clicar(&mut cx, "google-oauth-escrita-gmail");
    assert!(na_tela(&mut cx, "google-previa-escopos"), "mostra exatamente o que será solicitado antes de abrir o navegador");
    clicar(&mut cx, "google-iniciar-oauth");
    esperar(&mut cx, &janela, "OAuth preparado no servidor", |janela| {
        aberta(janela).and_then(|s| s.google.as_ref()).is_some_and(|t| t.estado.oauth_em_andamento().is_some())
    });
    assert!(na_tela(&mut cx, "google-oauth-pendente"));
    assert!(na_tela(&mut cx, "google-abrir-navegador"));
    assert!(na_tela(&mut cx, "google-codigo-oauth"));
    clicar(&mut cx, "google-cancelar-oauth");
    assert!(!na_tela(&mut cx, "google-oauth-pendente"));

    // Permissões separadas por bot e por serviço: salva e sinaliza no cabeçalho do bot.
    clicar(&mut cx, "google-bot-leitura-calendar");
    clicar(&mut cx, "google-bot-escrita-gmail");
    clicar(&mut cx, "google-salvar-permissoes");
    esperar(&mut cx, &janela, "permissões salvas", |janela| {
        aberta(janela).and_then(|s| s.google.as_ref()).is_some_and(|t| !t.estado.salvando_permissoes() && t.estado.aviso().is_some())
    });
    let no_servidor = Api::new().permissoes_google_do_bot(&guardada.credencial(), &bot.id).expect("permissões no servidor");
    assert!(no_servidor.permissoes.iter().any(|p| p.servico == ServicoGoogle::Calendar && p.leitura && !p.escrita));
    assert!(no_servidor.permissoes.iter().any(|p| p.servico == ServicoGoogle::Gmail && !p.leitura && p.escrita));

    clicar(&mut cx, "fechar-google");
    assert!(na_tela(&mut cx, "enviar"));
    assert!(na_tela(&mut cx, "bot-servicos-google"), "o cabeçalho da conversa sinaliza os serviços Google do bot");
}

#[gpui::test]
fn integracoes_google_aprova_acao_externa_e_desconecta_contra_servidor_falso(cx: &mut TestAppContext) {
    use std::sync::atomic::AtomicBool;

    let conectada = Arc::new(AtomicBool::new(true));
    let conectada_srv = conectada.clone();
    let servidor = ServidorFalso::subir(move |_, recebido| {
        let mut partes = recebido.linha.split(' ');
        let (metodo, caminho) = (partes.next().unwrap_or_default(), partes.next().unwrap_or_default());
        if caminho.starts_with("/v1/eventos") {
            RespostaFalsa::fluxo("id: p-1\nevent: ping\ndata: \n\n").segurando(Duration::from_secs(30))
        } else if metodo == "GET" && caminho == "/v1/integracoes/google" {
            let ativa = conectada_srv.load(std::sync::atomic::Ordering::SeqCst);
            let corpo = format!(
                r#"{{"conectada":{ativa},"oauthConfigurado":true,"versaoConexao":2,"contaRotulo":{},"conectadaEm":{},"servicosConectados":{},"servicos":[
                    {{"servico":"gmail","nome":"Gmail","leituraConcedida":{ativa},"escritaConcedida":{ativa},"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Enviar"}},
                    {{"servico":"calendar","nome":"Google Agenda","leituraConcedida":{ativa},"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Criar"}},
                    {{"servico":"drive","nome":"Google Drive","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"}},
                    {{"servico":"docs","nome":"Google Docs","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"}},
                    {{"servico":"slides","nome":"Google Slides","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"}},
                    {{"servico":"sheets","nome":"Google Sheets","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"}}
                ]}}"#,
                if ativa { r#""conta@exemplo.test""# } else { "null" },
                if ativa { "1700000000000" } else { "null" },
                if ativa { 2 } else { 0 }
            );
            RespostaFalsa::json(200, &corpo)
        } else if metodo == "DELETE" && caminho == "/v1/integracoes/google" {
            conectada_srv.store(false, std::sync::atomic::Ordering::SeqCst);
            RespostaFalsa::json(200, r#"{"desconectada":true,"revogacaoRemota":true,"aprovacoesExpiradas":0}"#)
        } else if metodo == "GET" && caminho == "/v1/integracoes/google/aprovacoes" {
            RespostaFalsa::json(
                200,
                r#"{"aprovacoes":[{"id":"gaprov0000000001","botId":"botbotbotbotbot1","versaoConexao":2,"servico":"gmail","operacao":"gmail.enviar_email","destino":"equipe@exemplo.test","resumo":"Enviar resumo semanal","estado":"pendente","criadaEm":10,"expiraEm":9999999999999,"resolvidaEm":null}]}"#,
            )
        } else if metodo == "POST" && caminho == "/v1/integracoes/google/aprovacoes/gaprov0000000001" {
            RespostaFalsa::json(
                200,
                r#"{"id":"gaprov0000000001","botId":"botbotbotbotbot1","versaoConexao":2,"servico":"gmail","operacao":"gmail.enviar_email","destino":"equipe@exemplo.test","resumo":"Enviar resumo semanal","estado":"aprovada","criadaEm":10,"expiraEm":9999999999999,"resolvidaEm":20}"#,
            )
        } else if metodo == "GET" && caminho == "/v1/bots/botbotbotbotbot1/integracoes/google" {
            RespostaFalsa::json(
                200,
                r#"{"botId":"botbotbotbotbot1","permissoes":[
                    {"servico":"gmail","leitura":true,"escrita":true},
                    {"servico":"calendar","leitura":true,"escrita":false},
                    {"servico":"drive","leitura":false,"escrita":false},
                    {"servico":"docs","leitura":false,"escrita":false},
                    {"servico":"slides","leitura":false,"escrita":false},
                    {"servico":"sheets","leitura":false,"escrita":false}
                ]}"#,
            )
        } else if caminho == "/v1/aprovacoes" {
            RespostaFalsa::json(200, r#"{"aprovacoes":[]}"#)
        } else if caminho.contains("/mensagens") {
            RespostaFalsa::json(200, r#"{"mensagens":[],"temMais":false}"#)
        } else if caminho == "/v1/bots" {
            RespostaFalsa::json(
                200,
                r#"{"bots":[{"id":"botbotbotbotbot1","nome":"Scout","instrucoes":"","modelo":null,"motor":"claude-code","esforco":null,"criadoEm":1,"atualizadoEm":1,"turnoAtivo":false,"servicosGoogle":["gmail","calendar"]}]}"#,
            )
        } else {
            RespostaFalsa::json(404, r#"{"erro":"nao_encontrado"}"#)
        }
    });

    let (janela, mut cx) = abrir_no_falso(&servidor, cx);
    cx.simulate_resize(gpui::size(px(980.), px(680.)));
    assert!(na_tela(&mut cx, "bot-servicos-google"));
    clicar(&mut cx, "abrir-integracoes-google");
    esperar(&mut cx, &janela, "conta conectada e aprovação pendente", |janela| {
        aberta(janela).and_then(|s| s.google.as_ref()).is_some_and(|t| {
            matches!(t.estado.carga(), awikabot_cliente::google::CargaGoogle::Pronta(i) if i.conectada) && !t.estado.aprovacoes().is_empty()
        })
    });
    assert!(na_tela(&mut cx, "google-desconectar"));
    assert!(na_tela(&mut cx, "google-aprovacoes"));
    let area_aprovacoes = cx.debug_bounds("google-aprovacoes").expect("cartão de aprovações");
    let area_conta = cx.debug_bounds("google-estado-conta").expect("estado da conta");
    let area_aprovar = cx.debug_bounds("google-aprovar-0").expect("botão aprovar");
    assert!(area_aprovacoes.origin.y < area_conta.origin.y, "aprovações pendentes aparecem no topo da tela, acima do estado da conta");
    assert!(area_aprovar.bottom() <= px(680.), "botão Aprovar fica visível sem rolar na janela padrão de 980x680");

    // Aprova a ação externa Google pelo botão do cartão.
    clicar(&mut cx, "google-aprovar-0");
    esperar(&mut cx, &janela, "aprovação Google decidida", |janela| {
        aberta(janela).and_then(|s| s.google.as_ref()).is_some_and(|t| t.estado.aprovacoes().is_empty())
    });
    assert!(!na_tela(&mut cx, "google-aprovacoes"));

    // Desconecta a conta Google imediatamente.
    clicar(&mut cx, "google-desconectar");
    esperar(&mut cx, &janela, "conta Google desconectada", |janela| {
        aberta(janela)
            .and_then(|s| s.google.as_ref())
            .is_some_and(|t| matches!(t.estado.carga(), awikabot_cliente::google::CargaGoogle::Pronta(i) if !i.conectada))
    });
    assert!(!na_tela(&mut cx, "google-desconectar"));

    let linhas: Vec<String> = servidor.pedidos().into_iter().map(|p| p.linha).collect();
    assert!(linhas.iter().any(|l| l.starts_with("POST /v1/integracoes/google/aprovacoes/gaprov0000000001 ")));
    assert!(linhas.iter().any(|l| l.starts_with("DELETE /v1/integracoes/google ")));
}

#[gpui::test]
fn integracoes_google_mostra_aviso_em_servidor_anterior(cx: &mut TestAppContext) {
    let servidor = servidor_com_motores(|_, _| RespostaFalsa::json(404, r#"{"erro":"nao_encontrado"}"#));
    let (janela, mut cx) = abrir_no_falso(&servidor, cx);
    clicar(&mut cx, "abrir-integracoes-google");
    esperar(&mut cx, &janela, "aviso de servidor anterior", |janela| {
        aberta(janela)
            .and_then(|s| s.google.as_ref())
            .is_some_and(|t| matches!(t.estado.carga(), awikabot_cliente::google::CargaGoogle::ServidorAnterior))
    });
    assert!(na_tela(&mut cx, "google-servidor-anterior"));
    cx.simulate_keystrokes("escape");
    assert!(na_tela(&mut cx, "enviar"));
}

#[gpui::test]
fn integracoes_google_conclui_oauth_automaticamente_pelo_loopback_e_avisa_aprovacao_ao_vivo(cx: &mut TestAppContext) {
    use std::io::{Read, Write};
    use std::sync::atomic::AtomicBool;

    let estado_oauth = "estado-loopback-gpui-01";
    let liberar_sse = Arc::new(AtomicBool::new(false));
    let liberar_sse_srv = liberar_sse.clone();

    let evento_sse = concat!(
        "id: e-1\n",
        "event: evento\n",
        "data: {\"tipo\":\"google_aprovacao_pedida\",\"aprovacao\":{\"id\":\"gaprov9999999999\",\"botId\":\"botbotbotbotbot1\",\"versaoConexao\":2,\"servico\":\"gmail\",\"operacao\":\"enviar\",\"destino\":\"sigiloso@exemplo.test\",\"resumo\":\"Corpo confidencial\",\"estado\":\"pendente\",\"criadaEm\":10,\"expiraEm\":9999999999999,\"resolvidaEm\":null}}\n\n"
    );

    let servidor = ServidorFalso::subir(move |_, recebido| {
        let mut partes = recebido.linha.split(' ');
        let (metodo, caminho) = (partes.next().unwrap_or_default(), partes.next().unwrap_or_default());
        if caminho.starts_with("/v1/eventos") {
            let limite = Instant::now() + Duration::from_secs(5);
            while !liberar_sse_srv.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < limite {
                std::thread::sleep(Duration::from_millis(10));
            }
            RespostaFalsa::fluxo(evento_sse).segurando(Duration::from_secs(30))
        } else if metodo == "GET" && caminho == "/v1/integracoes/google" {
            RespostaFalsa::json(
                200,
                r#"{"conectada":false,"oauthConfigurado":true,"versaoConexao":0,"contaRotulo":null,"conectadaEm":null,"servicosConectados":0,"servicos":[
                    {"servico":"gmail","nome":"Gmail","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Enviar"},
                    {"servico":"calendar","nome":"Google Agenda","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Criar"},
                    {"servico":"drive","nome":"Google Drive","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"},
                    {"servico":"docs","nome":"Google Docs","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"},
                    {"servico":"slides","nome":"Google Slides","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"},
                    {"servico":"sheets","nome":"Google Sheets","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"}
                ]}"#,
            )
        } else if metodo == "POST" && caminho == "/v1/integracoes/google/oauth/iniciar" {
            RespostaFalsa::json(
                201,
                &format!(
                    r#"{{"urlAutorizacao":"https://accounts.google.com/o/oauth2/v2/auth?state={estado_oauth}","estado":"{estado_oauth}","escoposSolicitados":["s:r"],"expiraEm":9999999999999}}"#
                ),
            )
        } else if metodo == "POST" && caminho == "/v1/integracoes/google/oauth/concluir" {
            RespostaFalsa::json(
                200,
                r#"{"conectada":true,"oauthConfigurado":true,"versaoConexao":1,"contaRotulo":"auto@exemplo.test","conectadaEm":1700000000000,"servicosConectados":1,"servicos":[
                    {"servico":"gmail","nome":"Gmail","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Enviar"},
                    {"servico":"calendar","nome":"Google Agenda","leituraConcedida":true,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Criar"},
                    {"servico":"drive","nome":"Google Drive","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"},
                    {"servico":"docs","nome":"Google Docs","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"},
                    {"servico":"slides","nome":"Google Slides","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"},
                    {"servico":"sheets","nome":"Google Sheets","leituraConcedida":false,"escritaConcedida":false,"escopoLeitura":"s:r","escopoEscrita":"s:w","descricaoLeitura":"Ler","descricaoEscrita":"Gravar"}
                ]}"#,
            )
        } else if metodo == "GET" && caminho == "/v1/integracoes/google/aprovacoes" {
            RespostaFalsa::json(200, r#"{"aprovacoes":[]}"#)
        } else if metodo == "GET" && caminho == "/v1/bots/botbotbotbotbot1/integracoes/google" {
            RespostaFalsa::json(
                200,
                r#"{"botId":"botbotbotbotbot1","permissoes":[
                    {"servico":"gmail","leitura":false,"escrita":false},
                    {"servico":"calendar","leitura":false,"escrita":false},
                    {"servico":"drive","leitura":false,"escrita":false},
                    {"servico":"docs","leitura":false,"escrita":false},
                    {"servico":"slides","leitura":false,"escrita":false},
                    {"servico":"sheets","leitura":false,"escrita":false}
                ]}"#,
            )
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
    });

    cx.executor().allow_parking();
    let guardada = Sessao { servidor: servidor.base.clone(), ..sessao_sem_servidor() };
    let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
    // Só libera o evento SSE depois que a janela já está fora da frente (evita corrida no macOS rápido).
    cx.deactivate_window();
    cx.run_until_parked();
    janela.read_with(&cx, |janela, _| assert!(!janela.na_frente));
    liberar_sse.store(true, std::sync::atomic::Ordering::SeqCst);
    esperar(&mut cx, &janela, "aprovação Google recebida por evento ao vivo", |janela| {
        aberta(janela).is_some_and(|s| s.aprovacoes_google.len() == 1)
    });

    // O aviso do sistema nunca carrega destino nem resumo; clicar nele abre a tela Google.
    let aviso = cx.shown_system_notifications().into_iter().find(|n| n.tag.as_ref() == "google:gaprov9999999999").expect("aviso Google");
    assert!(!aviso.title.contains("sigiloso") && !aviso.body.contains("confidencial"));
    cx.simulate_resize(gpui::size(px(1000.), px(1600.)));
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: aviso.tag.clone(), action_id: None });
    esperar(&mut cx, &janela, "tela Google aberta pelo aviso", |janela| {
        aberta(janela)
            .and_then(|s| s.google.as_ref())
            .is_some_and(|t| matches!(t.estado.carga(), awikabot_cliente::google::CargaGoogle::Pronta(_)))
    });

    // Inicia OAuth: o app abre um loopback efêmero e conclui a conexão automaticamente ao receber o retorno.
    clicar(&mut cx, "google-oauth-leitura-calendar");
    clicar(&mut cx, "google-iniciar-oauth");
    esperar(&mut cx, &janela, "OAuth pendente com loopback pronto", |janela| {
        aberta(janela).and_then(|s| s.google.as_ref()).is_some_and(|t| t.estado.oauth_em_andamento().is_some())
    });
    let redirect = janela
        .read_with(&cx, |janela, _| aberta(janela).and_then(|s| s.google.as_ref()).and_then(|t| t.redirect_loopback.clone()))
        .expect("redirect loopback ativo");
    assert!(redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/google/callback"));
    let endereco = redirect.strip_prefix("http://").unwrap().split('/').next().unwrap().to_owned();
    let mut stream = std::net::TcpStream::connect(&endereco).expect("conectar ao receptor loopback");
    let req = format!(
        "GET /google/callback?code=cod-auto-loopback&state={estado_oauth} HTTP/1.1\r\nHost: {endereco}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).expect("enviar callback");
    let mut resp = String::new();
    stream.read_to_string(&mut resp).expect("ler resposta html");
    assert!(resp.starts_with("HTTP/1.1 200 OK"));
    assert!(!resp.contains("cod-auto-loopback"));

    esperar(&mut cx, &janela, "conta Google conectada automaticamente", |janela| {
        aberta(janela)
            .and_then(|s| s.google.as_ref())
            .is_some_and(|t| matches!(t.estado.carga(), awikabot_cliente::google::CargaGoogle::Pronta(i) if i.conectada))
    });
}
