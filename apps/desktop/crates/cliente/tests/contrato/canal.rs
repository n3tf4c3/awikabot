//! Um canal completo, com dois clientes emparelhados e o servidor do workspace.

use super::{Aparelho, ColunaDaTarefa, ErroApi, Evento, ServidorDeTeste, Sinal, ambiente_chamado, esperar};
use awikabot_cliente::canal::entrega;
use awikabot_cliente::contrato::{ConfiguracaoDoCanal, ConsultaAoLider, EnvioAoCanal, NovoFluxoDoCanal, ParadaDoCanal, RepasseDoCanal};

fn esperar_conclusao(aparelho: &Aparelho, tarefa_id: &str) {
    esperar(&aparelho.sinais, "a entrega do canal pelo fluxo", |sinal| {
        matches!(sinal, Sinal::Evento(Evento::TarefaSalva { tarefa }) if tarefa.id == tarefa_id && tarefa.coluna == ColunaDaTarefa::Concluida).then_some(())
    });
}

#[test]
fn kanban_reaberto_mantem_o_titulo_da_rotina_apagada_e_a_origem_da_etapa_arquivada() {
    use super::{CamposRotina, Mesa, validar_rotina};
    use awikabot_cliente::contrato::{BotEdicao, PerfilProfissional};

    let servidor = ServidorDeTeste::subir();
    let a = Aparelho::parear(&servidor);
    let (api, c) = (&a.api, &a.credencial);
    let ambiente = api.criar_ambiente(c, &ambiente_chamado("Boletim")).unwrap().id;
    let mut equipe = ConfiguracaoDoCanal { membros: vec![], lider_id: None };
    for (funcao, proxima) in [("agenda", "redacao"), ("redacao", "")] {
        let id = a.criar_bot(funcao).id;
        let perfil = PerfilProfissional {
            funcao: funcao.into(),
            titulo: funcao.into(),
            proxima: proxima.into(),
            versao: 0,
            skill: "Prepare o boletim".into(),
            memoria: String::new(),
        };
        let edicao = BotEdicao { perfil: Some(perfil), nome: None, instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None };
        let atualizado = api.editar_bot(c, &id, &edicao).unwrap();
        assert_eq!(a.bot_salvo(), atualizado);
        equipe.membros.push(id);
    }
    api.configurar_canal(c, &ambiente, &equipe).unwrap();
    let entrada = validar_rotina(&CamposRotina {
        titulo: "Boletim da semana".into(),
        descricao: "Resumir o estoque".into(),
        ambiente_id: ambiente.clone(),
        bot_id: equipe.membros[0].clone(),
        ..CamposRotina::default()
    })
    .unwrap();
    let rotina = api.criar_rotina(c, &entrada).unwrap();
    let primeira = api.rodar_rotina(c, &rotina.id).unwrap().tarefa_id.unwrap();
    let segunda = esperar(&a.sinais, "a entrega do redator", |sinal| match sinal {
        Sinal::Evento(Evento::TarefaSalva { tarefa })
            if tarefa.bot_id == equipe.membros[1] && tarefa.coluna == ColunaDaTarefa::Concluida =>
        {
            Some(tarefa.clone())
        }
        _ => None,
    });
    assert_eq!(segunda.rotina_id.as_ref(), Some(&rotina.id));
    assert_eq!(segunda.canal.as_ref().unwrap().de_rotina, Some(true));
    api.arquivar_tarefa(c, &segunda.id).unwrap();
    api.apagar_rotina(c, &rotina.id).unwrap();

    // Um aparelho novo não viu o evento e não tem o id da rotina guardado.
    let b = Aparelho::parear(&servidor);
    let mesa = Mesa::aberta(&b);
    let cartoes = mesa.quadro.colunas_do_kanban().into_iter().flat_map(|(_, cartoes)| cartoes).collect::<Vec<_>>();
    assert_eq!(cartoes.len(), 1);
    assert_eq!(cartoes[0].atual.id, primeira);
    assert_eq!(cartoes[0].atual.rotina_id, None);
    assert_eq!(cartoes[0].titulo(), entrada.titulo);
    let pagina = b.api.listar_tarefas_arquivadas(&b.credencial, &ambiente, None, None).unwrap();
    assert_eq!(pagina.tarefas.len(), 1);
    assert_eq!(pagina.tarefas[0].rotina_id, None);
    assert_eq!(pagina.tarefas[0].canal, segunda.canal);
}

#[test]
fn perfil_privado_e_distribuicao_sem_lider() {
    use awikabot_cliente::contrato::{BotEdicao, Delegacao, PerfilProfissional};
    let servidor = ServidorDeTeste::subir();
    let a = Aparelho::parear(&servidor);
    let (api, c) = (&a.api, &a.credencial);
    let ambiente = api.criar_ambiente(c, &ambiente_chamado("Jornal")).unwrap().id;
    let lista = api.profissoes(c).unwrap().profissoes;
    let mut equipe = ConfiguracaoDoCanal { membros: vec![], lider_id: None };
    for (funcao, proxima) in [("redacao", "revisao"), ("revisao", "")] {
        let base = lista.iter().find(|p| p.funcao == funcao).unwrap();
        let id = a.criar_bot(&base.titulo).id;
        let perfil = PerfilProfissional {
            funcao: funcao.into(),
            titulo: base.titulo.clone(),
            proxima: proxima.into(),
            versao: 0,
            skill: base.skill.clone(),
            memoria: "Privado\nPreferir unidades métricas".into(),
        };
        let edicao = BotEdicao { perfil: Some(perfil), nome: None, instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None };
        let bot = api.editar_bot(c, &id, &edicao).unwrap();
        assert_eq!(a.bot_salvo(), bot);
        assert_eq!(bot.especialidade.unwrap().emblema, base.emblema);
        equipe.membros.push(id);
    }
    api.configurar_canal(c, &ambiente, &equipe).unwrap();
    let inicio = equipe.membros[0].clone();
    let p = api.perfil(c, &inicio).unwrap();
    assert_eq!(p.versao, 1);
    let (trecho, _) = awikabot_cliente::profissao::linhas_para_revisao(&p, &inicio, &equipe.membros[1]).pop().unwrap();
    let ordem = api.distribuir(c, &ambiente, &Delegacao { inicio: Some(inicio), funcao: None }).unwrap().ordem;
    assert_eq!(ordem, equipe.membros);
    let funcao_inicial = Some("redacao".into());
    assert_eq!(api.distribuir(c, &ambiente, &Delegacao { inicio: None, funcao: funcao_inicial.clone() }).unwrap().ordem, ordem);
    let envio =
        EnvioAoCanal { funcao_inicial, chave: "revisao-01".into(), ordem, texto: "Preparar nota".into(), compartilhar: Some(trecho) };
    let foto = api.enviar_ao_canal(c, &ambiente, &envio).unwrap();
    assert_eq!(foto.pedidos[0].revisao_privada, Some(true));
    assert!(!format!("{foto:?}").contains("Privado"));
    esperar_conclusao(&a, &foto.pedidos[0].etapas[0].tarefa_id);
}

#[test]
fn sugestao_e_repasse_no_canal_com_fluxo_reutilizado_e_parado() {
    let servidor = ServidorDeTeste::subir();
    let a = Aparelho::parear(&servidor);
    let b = Aparelho::parear(&servidor);
    let (api, c) = (&a.api, &a.credencial);
    let ambiente = api.criar_ambiente(c, &ambiente_chamado("Site")).unwrap().id;
    assert_eq!(api.canal(c, "../nao"), Err(ErroApi::IdInvalido));
    assert_eq!(api.canal(&a.token_errado(), &ambiente), Err(ErroApi::NaoAutenticado));
    assert!(api.canal(c, &ambiente).unwrap().membros.is_empty());
    let primeiro = a.criar_bot("Ana").id;
    let segundo = a.criar_bot("Bia").id;
    let equipe = ConfiguracaoDoCanal { membros: vec![primeiro.clone(), segundo.clone()], lider_id: Some(primeiro.clone()) };
    let canal = api.configurar_canal(c, &ambiente, &equipe).unwrap();
    assert_eq!(canal.membros, equipe.membros);
    assert_eq!(b.api.canal(&b.credencial, &ambiente).unwrap(), canal);

    let consulta = ConsultaAoLider { texto: "Rever os números".into() };
    let sugestao = api.consultar_lider(c, &ambiente, &consulta).unwrap();
    assert_eq!(sugestao.ordem, [primeiro]);
    assert!(api.listar_tarefas(c, &ambiente, false).unwrap().tarefas.is_empty());

    let envio =
        EnvioAoCanal { funcao_inicial: None, compartilhar: None, chave: "pedido-01".into(), texto: consulta.texto, ordem: sugestao.ordem };
    let foto = api.enviar_ao_canal(c, &ambiente, &envio).unwrap();
    let pedido = &foto.pedidos[0];
    let id = pedido.etapas[0].tarefa_id.clone();
    esperar_conclusao(&a, &id);
    let repetida = api.enviar_ao_canal(c, &ambiente, &envio).unwrap();
    assert_eq!(repetida.pedidos.len(), 1);
    assert!(!repetida.pedidos[0].pode_parar);
    assert_eq!(entrega(&repetida.pedidos[0]).unwrap().tarefa_id, id);

    let repasse = RepasseDoCanal { pedido_id: pedido.id.clone(), tarefa_id: id.clone(), bot_id: segundo };
    let seguinte = b.api.repassar_no_canal(&b.credencial, &ambiente, &repasse).unwrap();
    let id2 = &seguinte.pedidos[0].etapas[1].tarefa_id;
    esperar_conclusao(&a, id2);
    assert_eq!(api.repassar_no_canal(c, &ambiente, &repasse), Err(ErroApi::Servidor { status: 409, codigo: "canal_desatualizado".into() }));
    let segunda = api.obter_tarefa(c, id2).unwrap();
    let origem = segunda.canal.unwrap();
    assert_eq!((&origem.pedido_id, origem.etapa), (&pedido.id, 2));
    let texto = segunda.descricao;
    assert!(texto.contains("Entrega anterior") && texto.contains(&envio.texto));
    let tarefas = api.listar_tarefas(c, &ambiente, false).unwrap().tarefas;
    assert_eq!(tarefas.len(), 2);
    let primeira = tarefas.iter().find(|t| t.id == id).unwrap().canal.as_ref().unwrap();
    assert_eq!((&primeira.pedido_id, primeira.etapa), (&pedido.id, 1));

    let novo = NovoFluxoDoCanal { pedido_id: pedido.id.clone(), tarefa_id: id2.clone(), nome: "Revisão".into() };
    let salva = api.salvar_fluxo_do_canal(c, &ambiente, &novo).unwrap();
    assert_eq!(salva.fluxos[0].ordem, equipe.membros);
    let rodar = EnvioAoCanal {
        funcao_inicial: None,
        compartilhar: None,
        chave: "pedido-02".into(),
        texto: "!demora Teste".into(),
        ordem: salva.fluxos[0].ordem.clone(),
    };
    let foto = api.enviar_ao_canal(c, &ambiente, &rodar).unwrap();
    let atual = &foto.pedidos[0];
    assert_eq!(atual.etapas.len(), 1);
    assert!(atual.pode_parar);
    let etapa = &atual.etapas[0];
    assert_eq!(etapa.coluna, "rodando");
    let parada = ParadaDoCanal { pedido_id: atual.id.clone(), tarefa_id: etapa.tarefa_id.clone(), tentativa: etapa.tentativa };
    let parada = api.parar_no_canal(c, &ambiente, &parada).unwrap();
    assert!(parada.pedidos[0].parado);
    assert!(!parada.pedidos[0].pode_parar);
    assert_eq!(parada.pedidos[0].etapas.len(), 1);
}
