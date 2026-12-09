//! A lista "Precisa de você" dirigida pela janela: a entrada na lateral, a lista, o clique em cada
//! linha e o aviso do sistema da revisão. Usa os apoios dos testes do quadro.

use awikabot_cliente::pendencias::TipoDePendencia;

use super::*;

/// As pendências que a sessão calcula agora, pelo tipo, na ordem da tela.
fn tipos_na_lista(janela: &Janela) -> Vec<TipoDePendencia> {
    aberta(janela).map(|sessao| sessao.pendencias().into_iter().map(|linha| linha.tipo).collect()).unwrap_or_default()
}

fn lista_aberta(janela: &Janela) -> bool {
    aberta(janela).is_some_and(|sessao| sessao.pendencias.is_some())
}

fn na_conversa_do_bot(janela: &Janela) -> bool {
    aberta(janela).is_some_and(|sessao| {
        matches!(sessao.lugar, Lugar::Conversa) && sessao.selecionado.as_deref() == Some(BOT_DE_MENTIRA) && sessao.pendencias.is_none()
    })
}

/// Abre a lista pela entrada da lateral e confere que ela tomou o lugar do centro.
fn abrir_a_lista(janela: &Entity<Janela>, cx: &mut VisualTestContext) {
    clicar(cx, "precisa-de-voce");
    janela.read_with(cx, |janela, _| assert!(lista_aberta(janela), "a lista abriu"));
    assert!(!na_tela(cx, "enviar") && !na_tela(cx, "coluna-backlog"));
}

/// Um servidor de mentira com uma pendência de cada tipo: um pedido feito na conversa do bot, um
/// pedido da tarefa que roda, a fila parada, a tarefa que o juiz reprovou duas vezes e a que falhou.
fn servidor_com_uma_de_cada() -> ServidorFalso {
    servidor_com_rotas(
        fluxo_parado,
        |caminho| {
            let tarefas = [
                em_revisao_de_mentira(TAREFA_UM, "revisao_sem_acordo"),
                tarefa_de_mentira(TAREFA_DOIS, "falhou"),
                tarefa_de_mentira(TAREFA_TRES, "rodando"),
            ];
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, false)
        },
        |metodo, caminho| {
            if metodo == "GET" && caminho == "/v1/aprovacoes" {
                let pendentes = [
                    pedido_de_tarefa_de_mentira(PEDIDO_UM, None, "pendente", 2),
                    pedido_de_tarefa_de_mentira(PEDIDO_DOIS, Some(TAREFA_TRES), "pendente", 3),
                ];
                Some(RespostaFalsa::json(200, &format!(r#"{{"aprovacoes":[{}]}}"#, pendentes.join(","))))
            } else if metodo == "GET" && caminho.starts_with("/v1/tarefas/") && caminho.ends_with("/passagens") {
                Some(RespostaFalsa::json(200, r#"{"passagens":[]}"#))
            } else {
                caminho.ends_with("/tarefas?arquivadas=1").then(|| RespostaFalsa::json(200, r#"{"tarefas":[]}"#))
            }
        },
    )
}

const UMA_DE_CADA: [TipoDePendencia; 5] = [
    TipoDePendencia::Aprovacao,
    TipoDePendencia::Aprovacao,
    TipoDePendencia::EsteiraParada,
    TipoDePendencia::Revisao,
    TipoDePendencia::Falhou,
];

#[gpui::test]
fn o_clique_em_cada_linha_da_lista_leva_aonde_a_pendencia_mora(cx: &mut TestAppContext) {
    let falso = servidor_com_uma_de_cada();
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    esperar(&mut cx, &janela, "as cinco pendências", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta) && tipos_na_lista(janela) == UMA_DE_CADA
    });
    // Na lateral, a entrada com a contagem; a lista, só no clique.
    assert!(na_tela(&mut cx, "precisa-de-voce") && na_tela(&mut cx, "contagem-de-pendencias"));
    assert!(!na_tela(&mut cx, "pendencia-0"));

    abrir_a_lista(&janela, &mut cx);
    for linha in ["pendencia-0", "pendencia-1", "pendencia-2", "pendencia-3", "pendencia-4"] {
        assert!(na_tela(&mut cx, linha), "falta a linha {linha}");
    }
    assert!(!na_tela(&mut cx, "pendencia-5") && !na_tela(&mut cx, "pendencias-vazia") && !na_tela(&mut cx, "pendencias-incompleta"));
    // A lista só leva: nenhum cartão tem botão, e o teclado fica na janela.
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
    assert!(teclado_na_janela(&janela, &mut cx));
    cx.simulate_keystrokes("tab enter space");
    cx.run_until_parked();
    assert_eq!(chegaram(&falso, "POST "), 0, "da lista, nada se decide");

    // O pedido feito na conversa: a conversa do bot, com o cartão dele.
    clicar(&mut cx, "pendencia-0");
    esperar(&mut cx, &janela, "a conversa do bot", na_conversa_do_bot);
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM]);

    // O pedido da tarefa: a tarefa aberta no quadro dela, com o cartão do pedido.
    abrir_a_lista(&janela, &mut cx);
    clicar(&mut cx, "pendencia-1");
    esperar(&mut cx, &janela, "a tarefa do pedido aberta", |janela| tarefa_carregada(janela, TAREFA_TRES) && !lista_aberta(janela));
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_DOIS]);

    // A fila parada: o quadro do ambiente, com a faixa do "Retomar", sem tarefa aberta.
    abrir_a_lista(&janela, &mut cx);
    clicar(&mut cx, "pendencia-2");
    janela.read_with(&cx, |janela, _| {
        assert_eq!((no_quadro(janela), id_da_tarefa_na_tela(janela), lista_aberta(janela)), (Some(AMBIENTE_UM), None, false));
    });
    assert!(na_tela(&mut cx, "esteira-parada"));

    // A revisão e a que falhou: a tarefa aberta.
    for (linha, tarefa_id) in [("pendencia-3", TAREFA_UM), ("pendencia-4", TAREFA_DOIS)] {
        abrir_a_lista(&janela, &mut cx);
        clicar(&mut cx, linha);
        esperar(&mut cx, &janela, "a tarefa da linha aberta", |janela| tarefa_carregada(janela, tarefa_id) && !lista_aberta(janela));
    }
    // A lista não mudou nada no servidor.
    assert_eq!(chegaram(&falso, "POST "), 0);
}

#[gpui::test]
fn esc_fechar_e_os_cliques_da_lateral_tiram_a_lista_e_ela_tira_o_que_estava_por_cima(cx: &mut TestAppContext) {
    let falso = servidor_com_uma_de_cada();
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    esperar(&mut cx, &janela, "as pendências", |janela| tipos_na_lista(janela) == UMA_DE_CADA);

    // Esc e "Fechar" voltam ao que estava por baixo.
    abrir_a_lista(&janela, &mut cx);
    cx.simulate_keystrokes("escape");
    janela.read_with(&cx, |janela, _| assert!(!lista_aberta(janela)));
    assert!(na_tela(&mut cx, "enviar"));
    abrir_a_lista(&janela, &mut cx);
    clicar(&mut cx, "fechar-pendencias");
    janela.read_with(&cx, |janela, _| assert!(!lista_aberta(janela)));

    // O clique num bot ou num ambiente da lateral leva a ele, e a lista sai.
    abrir_a_lista(&janela, &mut cx);
    clicar(&mut cx, "bot-0");
    esperar(&mut cx, &janela, "a conversa do bot", na_conversa_do_bot);
    abrir_a_lista(&janela, &mut cx);
    clicar(&mut cx, "ambiente-0");
    janela.read_with(&cx, |janela, _| assert_eq!((no_quadro(janela), lista_aberta(janela)), (Some(AMBIENTE_UM), false)));

    // "Motores" e o formulário de bot tiram a lista; a lista os tira ao abrir.
    abrir_a_lista(&janela, &mut cx);
    clicar(&mut cx, "motores");
    janela.read_with(&cx, |janela, _| assert!(!lista_aberta(janela) && aberta(janela).is_some_and(|sessao| sessao.motores.is_some())));
    abrir_a_lista(&janela, &mut cx);
    janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some_and(|sessao| sessao.motores.is_none())));
    clicar(&mut cx, "novo-bot");
    janela.read_with(&cx, |janela, _| assert!(!lista_aberta(janela) && aberta(janela).is_some_and(|sessao| sessao.formulario.is_some())));
    abrir_a_lista(&janela, &mut cx);
    janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some_and(|sessao| sessao.formulario.is_none())));
    // Fechada, a lista devolve o quadro que estava por baixo.
    cx.simulate_keystrokes("escape");
    assert!(na_tela(&mut cx, "coluna-backlog"));

    // Com a barra recolhida, a entrada continua lá, com o mesmo nome, e abre a lista.
    clicar(&mut cx, "recolher-barra");
    janela.read_with(&cx, |janela, _| assert!(janela.barra_recolhida));
    assert!(na_tela(&mut cx, "contagem-de-pendencias"));
    abrir_a_lista(&janela, &mut cx);
    assert!(na_tela(&mut cx, "pendencia-4"));
}

#[gpui::test]
fn a_contagem_anda_com_os_eventos_e_a_revisao_que_para_na_pessoa_avisa_pelo_sistema(cx: &mut TestAppContext) {
    let falso = servidor_com_quadro(fluxo_parado, |caminho| {
        foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "rodando")], true)
    });
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    esperar(&mut cx, &janela, "a foto, sem pendência", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta && sessao.quadro.tarefa(TAREFA_UM).is_some())
    });
    abrir_a_lista(&janela, &mut cx);
    assert!(na_tela(&mut cx, "pendencias-vazia") && !na_tela(&mut cx, "pendencia-0"));
    let salvar = |cx: &mut VisualTestContext, mudar: &dyn Fn(&mut Tarefa)| {
        let mut tarefa =
            janela.read_with(cx, |janela, _| aberta(janela).and_then(|sessao| sessao.quadro.tarefa(TAREFA_UM).cloned()).expect("tarefa"));
        mudar(&mut tarefa);
        tarefa.atualizada_em += 1;
        chegar_do_fluxo(&janela, cx, Evento::TarefaSalva { tarefa });
    };

    // Um pedido chega com a lista aberta: ela ganha a linha, sem botão.
    chegar_do_fluxo(
        &janela,
        &mut cx,
        Evento::AprovacaoPedida { aprovacao: pedido_de_tarefa(PEDIDO_UM, None, AprovacaoEstado::Pendente, 2) },
    );
    janela.read_with(&cx, |janela, _| assert_eq!(tipos_na_lista(janela), [TipoDePendencia::Aprovacao]));
    assert!(na_tela(&mut cx, "pendencia-0") && !na_tela(&mut cx, "pendencias-vazia"));
    assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());

    // Com a janela fora da frente, o juiz reprova pela segunda vez: a lista ganha a revisão, e o
    // sistema avisa só com o nome do bot.
    cx.deactivate_window();
    let antes = cx.shown_system_notifications().len();
    salvar(&mut cx, &|tarefa| {
        tarefa.coluna = ColunaDaTarefa::Revisao;
        tarefa.desfecho = Some("revisao_sem_acordo".into());
    });
    janela.read_with(&cx, |janela, _| assert_eq!(tipos_na_lista(janela), [TipoDePendencia::Aprovacao, TipoDePendencia::Revisao]));
    let avisos = cx.shown_system_notifications();
    assert_eq!(avisos.len(), antes + 1, "só o da revisão: o pedido chegou com a janela na frente: {avisos:?}");
    let revisao = avisos.last().expect("aviso da revisão");
    assert_eq!(revisao.tag.as_ref(), format!("revisao:{TAREFA_UM}"));
    assert_eq!(revisao.title.as_ref(), "Scout espera a sua revisão");
    assert!(!revisao.title.contains("Conferir") && !revisao.body.contains("Conferir") && !revisao.body.contains("Loja"), "{revisao:?}");

    // O mesmo estado que chega de novo não avisa outra vez.
    salvar(&mut cx, &|tarefa| tarefa.titulo = "Conferir tudo".into());
    assert_eq!(cx.shown_system_notifications().len(), antes + 1);

    // O pedido resolvido noutro aparelho sai da lista; a tarefa que deixa de esperar a pessoa
    // sai da lista e leva o aviso dela.
    chegar_do_fluxo(
        &janela,
        &mut cx,
        Evento::AprovacaoResolvida { aprovacao: pedido_de_tarefa(PEDIDO_UM, None, AprovacaoEstado::Aprovada, 2) },
    );
    janela.read_with(&cx, |janela, _| assert_eq!(tipos_na_lista(janela), [TipoDePendencia::Revisao]));
    salvar(&mut cx, &|tarefa| {
        tarefa.coluna = ColunaDaTarefa::Concluida;
        tarefa.desfecho = Some("completa".into());
    });
    janela.read_with(&cx, |janela, _| assert!(tipos_na_lista(janela).is_empty()));
    assert!(cx.dismissed_system_notifications().iter().any(|etiqueta| etiqueta.as_ref() == format!("revisao:{TAREFA_UM}")));
    assert!(na_tela(&mut cx, "pendencias-vazia"));
}

#[gpui::test]
fn com_a_janela_na_frente_ou_pela_foto_a_revisao_nao_avisa(cx: &mut TestAppContext) {
    let na_revisao = Arc::new(AtomicBool::new(false));
    let do_servidor = na_revisao.clone();
    let falso = servidor_com_quadro(fluxo_parado, move |caminho| {
        let tarefa = if do_servidor.load(Ordering::SeqCst) {
            em_revisao_de_mentira(TAREFA_UM, "revisao_sem_acordo")
        } else {
            tarefa_de_mentira(TAREFA_UM, "rodando")
        };
        foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa], true)
    });
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    esperar(&mut cx, &janela, "a tarefa rodando", |janela| coluna_no_app(janela, TAREFA_UM) == Some(ColunaDaTarefa::Rodando));

    // Pela foto, com a janela fora da frente: a lista mostra, o sistema não avisa.
    cx.deactivate_window();
    na_revisao.store(true, Ordering::SeqCst);
    janela.update(&mut cx, |janela, cx| janela.buscar_quadro_agora(cx));
    esperar(&mut cx, &janela, "a revisão pela foto", |janela| tipos_na_lista(janela) == [TipoDePendencia::Revisao]);
    assert_eq!(cx.shown_system_notifications(), Vec::new());

    // Pelo evento, com a janela na frente: nada de aviso.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let mut tarefa =
        janela.read_with(&cx, |janela, _| aberta(janela).and_then(|sessao| sessao.quadro.tarefa(TAREFA_UM).cloned()).expect("tarefa"));
    tarefa.coluna = ColunaDaTarefa::Rodando;
    tarefa.desfecho = None;
    tarefa.atualizada_em += 1;
    chegar_do_fluxo(&janela, &mut cx, Evento::TarefaSalva { tarefa: tarefa.clone() });
    tarefa.coluna = ColunaDaTarefa::Revisao;
    tarefa.desfecho = Some("revisao_sem_acordo".into());
    tarefa.atualizada_em += 1;
    chegar_do_fluxo(&janela, &mut cx, Evento::TarefaSalva { tarefa });
    janela.read_with(&cx, |janela, _| assert_eq!(tipos_na_lista(janela), [TipoDePendencia::Revisao]));
    assert_eq!(cx.shown_system_notifications(), Vec::new());
}

#[gpui::test]
fn o_clique_no_aviso_da_revisao_abre_a_tarefa_tambem_com_a_lista_ou_os_motores_por_cima(cx: &mut TestAppContext) {
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "rodando")], true),
        |metodo, caminho| {
            (metodo == "GET" && caminho.starts_with("/v1/tarefas/") && caminho.ends_with("/passagens"))
                .then(|| RespostaFalsa::json(200, r#"{"passagens":[]}"#))
        },
    );
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    esperar(&mut cx, &janela, "a tarefa rodando", |janela| coluna_no_app(janela, TAREFA_UM) == Some(ColunaDaTarefa::Rodando));
    let revisar = |cx: &mut VisualTestContext, desfecho: &str| {
        let mut tarefa =
            janela.read_with(cx, |janela, _| aberta(janela).and_then(|sessao| sessao.quadro.tarefa(TAREFA_UM).cloned()).expect("tarefa"));
        tarefa.coluna = ColunaDaTarefa::Revisao;
        tarefa.desfecho = Some(desfecho.into());
        tarefa.atualizada_em += 1;
        chegar_do_fluxo(&janela, cx, Evento::TarefaSalva { tarefa });
    };

    for por_cima in ["precisa-de-voce", "motores"] {
        // A tarefa volta ao juiz e para de novo na pessoa, com a janela fora da frente.
        revisar(&mut cx, "completa");
        cx.deactivate_window();
        revisar(&mut cx, "revisao_sem_acordo");
        let aviso = cx.shown_system_notifications().pop().expect("aviso da revisão");
        assert_eq!(aviso.tag.as_ref(), format!("revisao:{TAREFA_UM}"));

        clicar(&mut cx, por_cima);
        cx.simulate_system_notification_response(SystemNotificationResponse { tag: aviso.tag.clone(), action_id: None });
        esperar(&mut cx, &janela, "a tarefa aberta no quadro dela", |janela| {
            tarefa_carregada(janela, TAREFA_UM) && aberta(janela).is_some_and(|sessao| !sessao.com_algo_por_cima())
        });
        assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "pendencia-0") && !na_tela(&mut cx, "fechar-motores"));
        janela.read_with(&cx, |janela, _| assert!(janela.avisados.is_empty()));
        clicar(&mut cx, "voltar-ao-quadro");
    }
}

#[gpui::test]
fn com_a_busca_dos_pedidos_falhando_a_lista_diz_que_pode_estar_incompleta(cx: &mut TestAppContext) {
    let falso = servidor_com_rotas(
        fluxo_parado,
        |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "falhou")], true),
        |metodo, caminho| (metodo == "GET" && caminho == "/v1/aprovacoes").then(|| RespostaFalsa::html(502)),
    );
    let (janela, mut cx) = abrir_no_falso(&falso, cx);
    esperar(&mut cx, &janela, "a foto pronta e os pedidos falhando", |janela| {
        aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta && sessao.carga_de_aprovacoes == Carga::Falhou)
    });
    abrir_a_lista(&janela, &mut cx);
    // O que se sabe continua na lista, com o aviso de que pode faltar algo.
    assert!(na_tela(&mut cx, "pendencias-incompleta") && na_tela(&mut cx, "pendencia-0") && !na_tela(&mut cx, "pendencias-vazia"));
}

// --- Contra o servidor de verdade ------------------------------------------------------

#[gpui::test]
fn a_tarefa_que_o_juiz_reprova_duas_vezes_entra_na_lista_abre_pelo_clique_e_sai_com_a_entrega_aprovada(cx: &mut TestAppContext) {
    let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
    let credencial = guardada.credencial();
    let template = template_com_revisao(&credencial);
    let tarefa = por_na_fila_a_tarefa_que_o_juiz_reprova(&credencial, &ambiente, &bot, &template, "Revisar a página");
    esperar(&mut cx, &janela, "a tarefa na lista, esperando a pessoa", |janela| tipos_na_lista(janela) == [TipoDePendencia::Revisao]);

    // A lista do desktop é a mesma da rota do servidor.
    let do_servidor = Api::new().listar_pendencias(&credencial).expect("pendências");
    assert_eq!(do_servidor.pendencias.len(), 1);
    assert_eq!(
        (do_servidor.pendencias[0].tipo.as_str(), do_servidor.pendencias[0].tarefa_id.as_deref()),
        ("revisao", Some(tarefa.id.as_str()))
    );

    abrir_a_lista(&janela, &mut cx);
    clicar(&mut cx, "pendencia-0");
    esperar(&mut cx, &janela, "a tarefa aberta", |janela| tarefa_carregada(janela, &tarefa.id) && !lista_aberta(janela));
    clicar(&mut cx, "tarefa-aprovar-entrega");
    esperar(&mut cx, &janela, "a lista vazia, com a entrega aprovada", |janela| {
        coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Concluida) && tipos_na_lista(janela).is_empty()
    });
    assert!(Api::new().listar_pendencias(&credencial).expect("pendências").pendencias.is_empty());
}
