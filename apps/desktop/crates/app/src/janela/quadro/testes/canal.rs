//! O canal pelos controles reais. O segundo aparelho lê a equipe e as tarefas pelo servidor.

use super::*;
use awikabot_cliente::canal::entrega;

fn canal_pronto(janela: &Janela) -> Option<&awikabot_cliente::contrato::Canal> {
    let tela = aberta(janela)?.tela_do_canal()?;
    if !tela.pronta() {
        return None;
    }
    tela.dados.as_ref()
}

#[gpui::test]
fn pedido_de_revisao_na_conversa_do_autor_espera_a_escolha_do_ambiente_e_a_confirmacao(cx: &mut TestAppContext) {
    use awikabot_cliente::contrato::{BotEdicao, ConfiguracaoDoCanal, PerfilProfissional};
    let (_servidor, guardada, autor, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let revisor = criar_bot_pela_api(&guardada, "Zeca");
    let api = Api::new();
    let c = guardada.credencial();
    for (bot, funcao) in [(&autor, "redacao"), (&revisor, "revisao")] {
        let perfil = PerfilProfissional {
            funcao: funcao.into(),
            titulo: "Especialista".into(),
            proxima: String::new(),
            versao: 0,
            skill: "Somente sua parte".into(),
            memoria: "Uso privado".into(),
        };
        api.editar_bot(
            &c,
            &bot.id,
            &BotEdicao { perfil: Some(perfil), nome: None, instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None },
        )
        .unwrap();
    }
    let equipe = ConfiguracaoDoCanal { membros: vec![autor.id.clone(), revisor.id.clone()], lider_id: None };
    api.configurar_canal(&c, &ambiente.id, &equipe).unwrap();
    esperar(&mut cx, &janela, "os especialistas", |j| aberta(j).unwrap().bots.iter().filter(|b| b.especialidade.is_some()).count() == 2);
    let indice = janela.read_with(&cx, |j, _| aberta(j).unwrap().bots.iter().position(|b| b.id == autor.id).unwrap());
    let seletor = ["bot-0", "bot-1"][indice];
    clicar(&mut cx, seletor);
    cx.simulate_resize(gpui::size(px(960.), px(640.)));
    let texto = "Revise esta nota para a equipe.";
    cx.simulate_input(texto);
    assert!(na_tela(&mut cx, "sugerir-delegacao"));
    let anterior = janela.read_with(&cx, |j, cx| aberta(j).unwrap().destino_sugerido(cx).unwrap());
    clicar(&mut cx, "sugerir-delegacao");
    cx.simulate_keystrokes("secondary-a backspace");
    cx.simulate_input("Escreva um convite");
    janela.update(&mut cx, |j, cx| j.mostrar_equipes(anterior, cx));
    assert!(!na_tela(&mut cx, "delegar-ambiente-0"));
    assert_eq!(texto_do_campo(&janela, &mut cx), "Escreva um convite");
    cx.simulate_keystrokes("secondary-a backspace");
    cx.simulate_input(texto);
    cx.simulate_keystrokes("enter");
    assert!(na_tela(&mut cx, "delegar-ambiente-0"));
    cx.simulate_keystrokes("escape");
    assert!(!na_tela(&mut cx, "delegar-ambiente-0"));
    assert_eq!(texto_do_campo(&janela, &mut cx), texto);
    clicar(&mut cx, "sugerir-delegacao");
    clicar(&mut cx, "delegar-ambiente-0");
    esperar(&mut cx, &janela, "prévia da revisão", |j| {
        canal_pronto(j).is_some_and(|canal| canal.pedidos.is_empty())
            && aberta(j).unwrap().tela_do_canal().unwrap().compositor.ordem == [revisor.id.clone()]
    });
    assert!(api.listar_mensagens(&c, &autor.id).unwrap().mensagens.is_empty());
    assert!(api.canal(&c, &ambiente.id).unwrap().pedidos.is_empty());
    clicar(&mut cx, "enviar-canal");
    esperar(&mut cx, &janela, "entrega do revisor", |j| {
        canal_pronto(j).is_some_and(|canal| canal.pedidos.first().is_some_and(|p| entrega(p).is_some()))
    });
    let foto = api.canal(&c, &ambiente.id).unwrap();
    assert_eq!(foto.pedidos.len(), 1);
    assert_eq!(foto.pedidos[0].ordem, [revisor.id]);
    assert_eq!(foto.pedidos[0].texto, texto);
    assert_ne!(foto.pedidos[0].revisao_privada, Some(true));
    clicar(&mut cx, seletor);
    assert_eq!(texto_do_campo(&janela, &mut cx), texto);
    clicar(&mut cx, "sugerir-delegacao");
    clicar(&mut cx, "enviar-aqui");
    esperar(&mut cx, &janela, "envio direto escolhido", |j| aberta(j).unwrap().conversa.mensagens.len() == 2);
    assert_eq!(api.listar_mensagens(&c, &autor.id).unwrap().mensagens[0].texto, texto);
    assert_eq!(api.canal(&c, &ambiente.id).unwrap().pedidos.len(), 1);
}

#[gpui::test]
fn delega_por_funcao_compartilha_uma_linha_e_abre_no_kanban(cx: &mut TestAppContext) {
    use awikabot_cliente::contrato::{BotEdicao, ConfiguracaoDoCanal, PerfilProfissional};
    let (_servidor, guardada, autor, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let revisor = criar_bot_pela_api(&guardada, "Lia");
    let api = Api::new();
    let c = guardada.credencial();
    for (bot, funcao, proxima) in [(&autor, "redacao", "revisao"), (&revisor, "revisao", "")] {
        let perfil = PerfilProfissional {
            funcao: funcao.into(),
            titulo: funcao.into(),
            proxima: proxima.into(),
            versao: 0,
            skill: "Faça sua parte".into(),
            memoria: "Privado\nUnidades métricas".into(),
        };
        api.editar_bot(
            &c,
            &bot.id,
            &BotEdicao { perfil: Some(perfil), nome: None, instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None },
        )
        .unwrap();
    }
    let equipe = ConfiguracaoDoCanal { membros: vec![autor.id, revisor.id], lider_id: None };
    api.configurar_canal(&c, &ambiente.id, &equipe).unwrap();
    esperar(&mut cx, &janela, "as duas profissões", |j| aberta(j).unwrap().bots.iter().filter(|b| b.especialidade.is_some()).count() == 2);
    clicar(&mut cx, "canal");
    esperar(&mut cx, &janela, "a equipe", |j| canal_pronto(j).is_some());
    cx.simulate_input("Preparar a nota");
    clicar(&mut cx, "mencao-0");
    clicar(&mut cx, "delegar-canal");
    esperar(&mut cx, &janela, "autor e revisor", |j| {
        canal_pronto(j).is_some() && aberta(j).unwrap().tela_do_canal().unwrap().compositor.ordem == equipe.membros
    });
    clicar(&mut cx, "memoria-canal");
    esperar(&mut cx, &janela, "a memória", |j| canal_pronto(j).is_some());
    clicar(&mut cx, "trecho-1");
    janela
        .read_with(&cx, |j, _| assert_eq!(aberta(j).unwrap().tela_do_canal().unwrap().compositor.compartilhar.as_ref().unwrap().linha, 1));
    clicar(&mut cx, "enviar-canal");
    esperar(&mut cx, &janela, "o parecer", |j| {
        canal_pronto(j).is_some_and(|canal| canal.pedidos.first().is_some_and(|p| p.revisao_privada == Some(true) && entrega(p).is_some()))
    });
    assert!(!na_tela(&mut cx, "repassar-0"));
    clicar(&mut cx, "kanban-geral");
    assert!(na_tela(&mut cx, "colunas-gerais"));
    let ids = janela.read_with(&cx, |j, _| {
        let sessao = aberta(j).unwrap();
        let mut etapas = sessao.quadro.tarefas().iter().map(|t| (t.canal.as_ref().unwrap().etapa, t.id.clone())).collect::<Vec<_>>();
        etapas.sort();
        etapas
    });
    assert_eq!(ids.len(), 2);
    assert!(!na_tela(&mut cx, "geral-4-1"), "um único cartão por pedido");
    clicar(&mut cx, "detalhes-4-0");
    assert!(na_tela(&mut cx, "etapa-painel-0") && na_tela(&mut cx, "etapa-painel-1"));
    assert!(!na_tela(&mut cx, "mover-painel-0"));
    clicar(&mut cx, "etapa-painel-0");
    esperar(&mut cx, &janela, "autor pelo painel do pedido", |j| id_da_tarefa_na_tela(j) == Some(ids[0].1.as_str()));
    clicar(&mut cx, "kanban-geral");
    clicar(&mut cx, "anterior-4-0-0");
    esperar(&mut cx, &janela, "a primeira etapa", |j| id_da_tarefa_na_tela(j) == Some(ids[0].1.as_str()));
    clicar(&mut cx, "kanban-geral");
    clicar(&mut cx, "geral-4-0");
    esperar(&mut cx, &janela, "o parecer pelo Kanban", |j| id_da_tarefa_na_tela(j) == Some(ids[1].1.as_str()));
}

#[gpui::test]
fn kanban_abre_as_seis_etapas_de_dois_pedidos_com_o_mesmo_texto(cx: &mut TestAppContext) {
    use awikabot_cliente::contrato::{ConfiguracaoDoCanal, EnvioAoCanal};
    let (_servidor, guardada, primeiro, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let segundo = criar_bot_pela_api(&guardada, "Lia");
    let terceiro = criar_bot_pela_api(&guardada, "Caio");
    let api = Api::new();
    let c = guardada.credencial();
    let equipe = ConfiguracaoDoCanal { membros: vec![primeiro.id, segundo.id, terceiro.id], lider_id: None };
    api.configurar_canal(&c, &ambiente.id, &equipe).unwrap();
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    clicar(&mut cx, "kanban-geral");
    assert!(na_tela(&mut cx, "contagem-kanban"), "a lateral mostra o resumo do Kanban");
    // Envia o segundo só depois da conclusão do primeiro, para conhecer a ordem dos cartões.
    for (chave, total, resumo) in [("pedido-01", 3, "1 pedido · 3 etapas"), ("pedido-02", 6, "2 pedidos · 6 etapas")] {
        let envio = EnvioAoCanal {
            funcao_inicial: None,
            compartilhar: None,
            chave: chave.into(),
            texto: "Preparar o boletim de estoque da semana.".into(),
            ordem: equipe.membros.clone(),
        };
        api.enviar_ao_canal(&c, &ambiente.id, &envio).unwrap();
        esperar(&mut cx, &janela, "as três etapas concluídas por pedido", |j| {
            let tarefas = aberta(j).unwrap().quadro.tarefas();
            tarefas.len() == total && tarefas.iter().all(|t| t.coluna == ColunaDaTarefa::Concluida)
        });
        janela.read_with(&cx, |j, _| assert_eq!(aberta(j).unwrap().quadro.resumo_do_kanban(), resumo));
    }
    let canal = api.canal(&c, &ambiente.id).unwrap();
    assert_eq!(canal.pedidos.len(), 2);
    assert_ne!(canal.pedidos[0].id, canal.pedidos[1].id);
    assert!(!na_tela(&mut cx, "geral-4-2"), "há apenas dois cartões para seis tarefas");
    // O canal e a coluna Concluída mostram primeiro o mais recente. O id esperado vem do servidor.
    let alvos = [["anterior-4-0-0", "anterior-4-0-1", "geral-4-0"], ["anterior-4-1-0", "anterior-4-1-1", "geral-4-1"]];
    for (largura, altura) in [(1280., 800.), (980., 680.), (960., 640.), (760., 600.)] {
        cx.simulate_resize(gpui::size(px(largura), px(altura)));
        let entrada = area(&mut cx, "kanban-geral");
        let resumo = area(&mut cx, "contagem-kanban");
        assert!(resumo.left() >= entrada.left() && resumo.right() <= entrada.right() && resumo.bottom() <= entrada.bottom());
        for (pedido, seletores) in canal.pedidos.iter().zip(alvos) {
            assert_eq!(pedido.etapas.len(), seletores.len());
            for (etapa, seletor) in pedido.etapas.iter().zip(seletores) {
                clicar(&mut cx, "kanban-geral");
                let quadro = area(&mut cx, "colunas-gerais");
                if largura >= 960. {
                    assert!(area(&mut cx, seletor).right() <= quadro.right(), "{seletor} só aparece depois de rolar em {largura}");
                }
                if area(&mut cx, seletor).right() > quadro.right() {
                    cx.simulate_event(gpui::ScrollWheelEvent {
                        position: quadro.center(),
                        delta: gpui::ScrollDelta::Pixels(gpui::point(px(-1_000_000.), px(0.))),
                        modifiers: gpui::Modifiers::none(),
                        touch_phase: gpui::TouchPhase::Moved,
                    });
                    cx.run_until_parked();
                }
                let alvo = area(&mut cx, seletor);
                assert!(alvo.left() >= quadro.left() && alvo.right() <= quadro.right(), "{seletor} fora da largura de {largura}");
                assert!(alvo.top() >= quadro.top() && alvo.bottom() <= quadro.bottom(), "{seletor} fora da altura de {altura}");
                clicar(&mut cx, seletor);
                esperar(&mut cx, &janela, &format!("a tarefa de {seletor} em {largura} × {altura}"), |j| {
                    aberta(j).unwrap().pendencias.is_none() && id_da_tarefa_na_tela(j).is_some()
                });
                janela.read_with(&cx, |j, _| assert_eq!(id_da_tarefa_na_tela(j), Some(etapa.tarefa_id.as_str()), "{seletor}"));
            }
        }
    }
}

#[gpui::test]
fn kanban_mostra_as_seis_colunas_com_cartoes_sem_rolar_na_janela_de_960(cx: &mut TestAppContext) {
    use ColunaDaTarefa::{Backlog, Concluida, Falhou, Pronta, Revisao, Rodando};
    use awikabot_cliente::contrato::OrigemDoCanal;

    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let agenda = criar_bot_pela_api(&guardada, "Ana da Agenda");
    esperar(&mut cx, &janela, "a responsável anterior no quadro", |j| aberta(j).unwrap().bots.iter().any(|b| b.id == agenda.id));
    cx.simulate_resize(gpui::size(px(960.), px(640.)));
    clicar(&mut cx, "kanban-geral");
    // Eventos controlados mantêm todas as colunas ocupadas ao mesmo tempo, inclusive Revisão.
    let mut primeira = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &agenda), "Boletim");
    let pedido_id = primeira.id.clone();
    let origem = |etapa| Some(OrigemDoCanal { pedido_id: pedido_id.clone(), etapa, de_rotina: None });
    primeira.coluna = Concluida;
    primeira.canal = origem(1);
    chegar_do_fluxo(&janela, &mut cx, Evento::TarefaSalva { tarefa: primeira });
    for coluna in [Backlog, Pronta, Rodando, Revisao, Falhou, Concluida] {
        let mut tarefa = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Rever o boletim de estoque");
        tarefa.coluna = coluna;
        if coluna == Concluida {
            tarefa.canal = origem(2);
        }
        chegar_do_fluxo(&janela, &mut cx, Evento::TarefaSalva { tarefa });
    }
    let quadro = area(&mut cx, "colunas-gerais");
    let mut direita = quadro.left();
    for id in ["geral-0-0", "geral-1-0", "geral-2-0", "geral-3-0", "geral-4-0", "geral-5-0"] {
        let cartao = area(&mut cx, id);
        assert!(cartao.left() >= direita && cartao.right() <= quadro.right(), "{id} fora do quadro ou sobreposto");
        assert!(cartao.size.width > px(0.) && cartao.bottom() <= quadro.bottom());
        direita = cartao.right();
    }
    // O nome que cabe em uma linha na janela larga ganha uma segunda linha na estreita.
    let estreita = area(&mut cx, "anterior-5-0-0");
    cx.simulate_resize(gpui::size(px(1500.), px(800.)));
    let larga = area(&mut cx, "anterior-5-0-0");
    assert!(estreita.size.height > larga.size.height, "nome cortado na primeira linha");
}

#[gpui::test]
fn canal_sugere_sem_executar_repassa_salva_fluxo_e_abre_tarefa(cx: &mut TestAppContext) {
    let (_servidor, guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    criar_bot_pela_api(&guardada, "Lia");
    esperar(&mut cx, &janela, "os dois bots", |j| aberta(j).unwrap().bots.len() == 2);
    let credencial = guardada.credencial();
    let api = Api::new();

    clicar(&mut cx, "canal");
    esperar(&mut cx, &janela, "o canal sem equipe", |j| canal_pronto(j).is_some_and(|c| c.membros.is_empty()));
    assert!(!na_tela(&mut cx, "coluna-backlog"));
    clicar(&mut cx, "salvar-equipe");
    assert!(na_tela(&mut cx, "aviso-canal"));
    clicar(&mut cx, "membro-0");
    clicar(&mut cx, "membro-1");
    clicar(&mut cx, "lider-0");
    clicar(&mut cx, "sem-lider");
    clicar(&mut cx, "lider-0");
    clicar(&mut cx, "salvar-equipe");
    esperar(&mut cx, &janela, "a equipe com líder", |j| canal_pronto(j).is_some_and(|c| c.membros.len() == 2 && c.lider_id.is_some()));
    let foto = api.canal(&credencial, &ambiente.id).unwrap();
    assert_eq!(foto.lider_id.as_ref(), foto.membros.first());

    cx.simulate_input("Faça a nota");
    clicar(&mut cx, "sugerir-canal");
    esperar(&mut cx, &janela, "a sequência sugerida", |j| {
        canal_pronto(j).is_some() && aberta(j).unwrap().tela_do_canal().unwrap().compositor.ordem.len() == 1
    });
    assert!(api.listar_tarefas(&credencial, &ambiente.id, false).unwrap().tarefas.is_empty());
    clicar(&mut cx, "mencao-1");
    clicar(&mut cx, "mencao-1");
    clicar(&mut cx, "enviar-canal");
    esperar(&mut cx, &janela, "a primeira etapa concluída", |j| {
        canal_pronto(j).and_then(|c| c.pedidos.first()).and_then(entrega).is_some()
    });
    assert!(na_tela(&mut cx, "repassar-0"));
    clicar(&mut cx, "repassar-0");
    clicar(&mut cx, "repassar-para-0");
    esperar(&mut cx, &janela, "o repasse concluído", |j| {
        canal_pronto(j).and_then(|c| c.pedidos.first()).is_some_and(|p| p.etapas.len() == 2 && entrega(p).is_some())
    });
    assert!(!na_tela(&mut cx, "repassar-0"));

    clicar(&mut cx, "salvar-fluxo-0");
    cx.simulate_input("Nota e revisão");
    clicar(&mut cx, "confirmar-fluxo");
    esperar(&mut cx, &janela, "o fluxo salvo", |j| canal_pronto(j).is_some_and(|c| c.fluxos.len() == 1));
    clicar(&mut cx, "fluxo-0");
    janela.read_with(&cx, |j, _| assert_eq!(aberta(j).unwrap().tela_do_canal().unwrap().compositor.ordem, foto.membros));
    assert_eq!(api.canal(&credencial, &ambiente.id).unwrap().pedidos.len(), 1);
    cx.simulate_input("!demora Espere");
    clicar(&mut cx, "enviar-canal");
    esperar(&mut cx, &janela, "o novo pedido em andamento", |j| {
        canal_pronto(j).is_some_and(|c| c.pedidos.len() == 2 && c.pedidos[0].etapas[0].coluna == "rodando")
    });
    clicar(&mut cx, "parar-canal-0");
    esperar(&mut cx, &janela, "a primeira tarefa interrompida", |j| {
        canal_pronto(j).is_some_and(|c| c.pedidos[0].parado && c.pedidos[0].etapas[0].coluna == "falhou")
    });
    let ultimo = &api.canal(&credencial, &ambiente.id).unwrap().pedidos[0];
    assert_eq!(ultimo.etapas.len(), 1);
    clicar(&mut cx, "tarefa-do-canal-0-0");
    esperar(&mut cx, &janela, "a tarefa aberta", |j| id_da_tarefa_na_tela(j) == Some(ultimo.etapas[0].tarefa_id.as_str()));
    assert!(!na_tela(&mut cx, "tela-canal"));

    // Uma sequência salva continua visível mesmo depois da saída de um membro. Não se reduz
    // silenciosamente ao primeiro bot.
    let equipe = awikabot_cliente::contrato::ConfiguracaoDoCanal { membros: vec![foto.membros[0].clone()], lider_id: None };
    api.configurar_canal(&credencial, &ambiente.id, &equipe).unwrap();
    clicar(&mut cx, "canal");
    esperar(&mut cx, &janela, "o canal com um membro a menos", |j| canal_pronto(j).is_some_and(|c| c.membros.len() == 1));
    assert!(na_tela(&mut cx, "fluxo-indisponivel-0") && !na_tela(&mut cx, "fluxo-0"));
    clicar(&mut cx, "fluxo-indisponivel-0");
    assert!(!na_tela(&mut cx, "ordem-canal"));
}

#[gpui::test]
fn canal_fecha_uma_camada_por_vez_e_nao_compete_com_as_outras_telas(cx: &mut TestAppContext) {
    let (_servidor, _guardada, _bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
    clicar(&mut cx, "canal");
    esperar(&mut cx, &janela, "lista de membros", |j| canal_pronto(j).is_some());
    clicar(&mut cx, "membro-0");
    clicar(&mut cx, "salvar-equipe");
    esperar(&mut cx, &janela, "canal com membro", |j| canal_pronto(j).is_some_and(|c| c.membros.len() == 1));
    clicar(&mut cx, "equipe-canal");
    clicar(&mut cx, "voltar-canal");
    assert!(na_tela(&mut cx, "enviar-canal"));
    clicar(&mut cx, "equipe-canal");
    cx.simulate_keystrokes("escape");
    assert!(na_tela(&mut cx, "enviar-canal"));
    cx.simulate_keystrokes("escape");
    assert!(na_tela(&mut cx, "coluna-backlog"));
    clicar(&mut cx, "canal");
    clicar(&mut cx, "rotinas");
    assert!(na_tela(&mut cx, "rotinas-da-tela") && !na_tela(&mut cx, "tela-canal"));
    clicar(&mut cx, "canal");
    clicar(&mut cx, "templates");
    assert!(na_tela(&mut cx, "fechar-templates") && !na_tela(&mut cx, "tela-canal"));
    clicar(&mut cx, "canal");
    esperar(&mut cx, &janela, "canal reaberto", |j| canal_pronto(j).is_some());
    cx.simulate_resize(gpui::size(gpui::px(640.), gpui::px(420.)));
    cx.run_until_parked();
    for seletor in ["canal", "nova-tarefa", "equipe-canal", "atualizar-canal", "fechar-canal"] {
        let controle = cx.debug_bounds(seletor).unwrap();
        assert!(controle.right() <= gpui::px(640.) && controle.bottom() <= gpui::px(420.), "{seletor} em {controle:?}");
    }
    clicar(&mut cx, "atualizar-canal");
    clicar(&mut cx, "fechar-canal");
    assert!(na_tela(&mut cx, "coluna-backlog"));
    janela.read_with(&cx, |j, _| assert!(!aberta(j).unwrap().com_algo_por_cima()));
}

#[gpui::test]
fn um_servidor_sem_canal_mantem_o_quadro_disponivel(cx: &mut TestAppContext) {
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true),
        |_, caminho| caminho.ends_with("/canal").then(|| RespostaFalsa::json(404, NAO_ENCONTRADO)),
    );
    let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
    clicar(&mut cx, "canal");
    esperar(&mut cx, &janela, "a recusa do servidor antigo", |j| {
        aberta(j).unwrap().tela_do_canal().is_some_and(|t| t.pronta() && t.dados.is_none())
    });
    assert!(na_tela(&mut cx, "aviso-canal") && !na_tela(&mut cx, "enviar-canal"));
    clicar(&mut cx, "fechar-canal");
    assert!(na_tela(&mut cx, "coluna-backlog"));
}

#[gpui::test]
fn o_aviso_na_tela_do_canal_abre_a_tarefa_sem_decidir_a_aprovacao(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    clicar(&mut cx, "canal");
    esperar(&mut cx, &janela, "a equipe do canal", |j| canal_pronto(j).is_some());
    cx.deactivate_window();
    let tarefa = por_tarefa_na_fila(&guardada.credencial(), &ambiente, &bot, "!comando uptime", None);
    esperar(&mut cx, &janela, "o pedido de aprovação", |j| aberta(j).is_some_and(|s| s.aprovacoes.tarefa_tem_pendente(&tarefa.id)));
    assert!(!na_tela(&mut cx, "aprovar"));
    let avisos = cx.shown_system_notifications();
    assert_eq!(avisos.len(), 1);
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
    esperar(&mut cx, &janela, "o cartão na tarefa", |j| {
        tarefa_carregada(j, &tarefa.id) && seqs_da_tarefa(j).len() == 2 && aberta(j).is_some_and(|s| s.tela_do_canal().is_none())
    });
    assert!(na_tela(&mut cx, "aprovar"));
    assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
}
