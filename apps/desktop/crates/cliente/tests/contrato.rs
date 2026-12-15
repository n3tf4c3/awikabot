//! O cliente em Rust falando com o servidor de verdade, pela rede.
//!
//! É o par de `apps/server/src/contrato-app.test.ts`: os testes de unidade usam respostas
//! escritas à mão; este prova que os dois lados concordam. Sobe o pacote de produção do
//! servidor (`pnpm server:build`) com o motor simulado e um banco descartável.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use awikabot_cliente::api::{Api, Credencial, ErroApi};
use awikabot_cliente::aprovacoes::{Aprovacoes, Item, Situacao, intercalar, situacao_do_bot};
use awikabot_cliente::catalogo::{Opcao, modelo_marcado, motores_para_criar, opcoes_de_esforco, opcoes_de_modelo};
use awikabot_cliente::chave_do_motor::validar_chave;
use awikabot_cliente::contrato::{
    AcessoDoMotorAssinatura, Ambiente, AmbienteEdicao, AmbienteEntrada, Aprovacao, AprovacaoEstado, Bot, BotEdicao, BotEntrada,
    ColunaDaTarefa, DecisaoAprovacao, DecisaoAprovacaoDecisao, Esteira, Evento, ListaMensagens, MOTOR_PADRAO, Mensagem, MensagemEstado,
    MensagemPapel, ModoDeAcesso, MotorDoCatalogoFamilia, MotorDoCatalogoPapeis, MovimentoDaTarefa, MovimentoDaTarefaPara, PassagemDaTarefa,
    PedidoPareamento, PedidoTurno, RevisaoDeTemplate, RotinaEdicao, RotinaEntrada, SaudeStatus, Tarefa, TarefaEdicao, TarefaEntrada,
    Template, TemplateEdicao, TemplateEntrada, VERSAO_PROTOCOLO, limites,
};
use awikabot_cliente::conversa::{Conversa, Efeito};
use awikabot_cliente::fluxo::{Conexao, FimDoFluxo, Sinal, seguir};
use awikabot_cliente::formulario_bot::{CamposBot, campos_do_bot, edicao_do_bot, validar_bot};
use awikabot_cliente::formulario_tarefa::{
    CamposTarefa, CamposTemplate, campos_da_tarefa, campos_do_template, edicao_da_tarefa, edicao_do_template, revisao_na_lista,
    revisao_na_lista_com_bots, validar_tarefa, validar_template,
};
use awikabot_cliente::gasto::{NADA_MEDIDO, conta_da_tarefa, duracao_na_tela};
use awikabot_cliente::lista_de_bots::ListaDeBots;
use awikabot_cliente::motores::{Depois, Motores, Operacao};
use awikabot_cliente::pendencias::{Ids, TipoDePendencia, lista};
use awikabot_cliente::quadro::{
    Acao, COMENTARIO_DO_REVISOR, EfeitoNoQuadro, EsperaNaRevisao, Foto, NOTA_DA_REVISAO, NotaDaPassagem, Quadro, ResumoDoAmbiente,
    RevisaoNaTela, Selo, Suporte, buscar_arquivadas, buscar_foto, cursor_das_arquivadas, espera_na_revisao, linha_da_passagem,
    mensagem_da_recusa, revisao_na_tela, rotulo_da_causa, rotulo_do_desfecho_da_tarefa,
};
use awikabot_cliente::rotinas::{
    CamposRotina, campos_da_rotina, edicao_da_rotina, edicao_de_ligar, estado_da_rotina, frase_do_horario, linha_da_execucao,
    validar_rotina,
};
use awikabot_cliente::servidor_de_teste::{RespostaFalsa, ServidorDeTeste, ServidorFalso, enviar_direto, obter_direto};

#[path = "contrato/canal.rs"]
mod canal;

/// Espera o próximo sinal que satisfaz a condição, descartando os outros.
fn esperar<T>(sinais: &Receiver<Sinal>, o_que: &str, mut condicao: impl FnMut(&Sinal) -> Option<T>) -> T {
    let limite = Instant::now() + Duration::from_secs(10);
    loop {
        let resta = limite.checked_duration_since(Instant::now()).unwrap_or_else(|| panic!("não chegou: {o_que}"));
        let sinal = sinais.recv_timeout(resta).unwrap_or_else(|_| panic!("não chegou: {o_que}"));
        if let Some(valor) = condicao(&sinal) {
            return valor;
        }
    }
}

#[test]
fn cliente_em_rust_contra_o_servidor() {
    let servidor = ServidorDeTeste::subir();
    let api = Api::new();

    // Saúde: sem token, só o estado.
    assert_eq!(api.saude(&servidor.base).expect("saúde").status, SaudeStatus::Ok);

    // Pareamento: o código vai como a pessoa digitaria, e só vale uma vez.
    let codigo = servidor.codigo_de_pareamento();
    let pedido = PedidoPareamento { codigo: format!("  {}  ", codigo.to_lowercase()), nome: "Desktop de teste".into() };
    let pareado = api.parear(&servidor.base, &pedido).expect("parear");
    assert!(pareado.token.len() >= 43);
    assert_eq!(pareado.servidor.protocolo, VERSAO_PROTOCOLO);
    assert_eq!(pareado.dispositivo.nome, "Desktop de teste");
    assert_eq!(api.parear(&servidor.base, &pedido), Err(ErroApi::Servidor { status: 401, codigo: "codigo_invalido".into() }));

    let credencial = Credencial { servidor: servidor.base.clone(), token: pareado.token.clone() };
    let token_errado = Credencial { servidor: servidor.base.clone(), token: "x".repeat(43) };
    assert_eq!(api.listar_bots(&token_errado), Err(ErroApi::NaoAutenticado));

    // Fluxo de eventos numa thread, como a interface fará em segundo plano.
    let parar = Arc::new(AtomicBool::new(false));
    let (envio, sinais) = channel();
    let fluxo = {
        let (credencial, parar) = (credencial.clone(), parar.clone());
        std::thread::spawn(move || {
            seguir(&credencial, &parar, &mut |sinal| {
                let _ = envio.send(sinal);
            })
        })
    };
    esperar(&sinais, "conexão aberta", |sinal| (*sinal == Sinal::Conexao(Conexao::Conectada)).then_some(()));
    // Conexão sem ponto de retomada: o cliente pede uma carga inicial a si mesmo.
    esperar(&sinais, "pedido de carga inicial", |sinal| (*sinal == Sinal::Evento(Evento::Ressincronizar)).then_some(()));

    // Bots.
    assert!(api.listar_bots(&credencial).expect("lista vazia").bots.is_empty());
    let bot = api
        .criar_bot(
            &credencial,
            &BotEntrada {
                perfil: None,
                nome: "Scout".into(),
                instrucoes: Some("Seja breve.".into()),
                modelo: None,
                motor: None,
                esforco: None,
                cor: None,
                acesso: None,
            },
        )
        .expect("criar bot");
    assert_eq!((bot.nome.as_str(), bot.instrucoes.as_str(), bot.modelo.as_deref(), bot.turno_ativo), ("Scout", "Seja breve.", None, false));
    let salvo = esperar(&sinais, "evento do bot salvo", |sinal| match sinal {
        Sinal::Evento(Evento::BotSalvo { bot }) => Some(bot.clone()),
        _ => None,
    });
    assert_eq!(salvo, bot);
    assert_eq!(api.listar_bots(&credencial).expect("lista").bots, vec![bot.clone()]);
    assert_eq!(api.listar_mensagens(&credencial, "id-que-nao-e-id"), Err(ErroApi::IdInvalido));

    // Conversa com resposta aos poucos.
    let turno = api.enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: "olá mundo".into() }).expect("turno");
    assert_eq!(
        (turno.usuario.papel, turno.bot.papel, turno.bot.estado),
        (MensagemPapel::Usuario, MensagemPapel::Bot, MensagemEstado::EmAndamento)
    );
    let mut juntado = String::new();
    let terminada = esperar(&sinais, "fim do turno", |sinal| match sinal {
        Sinal::Evento(Evento::Texto { mensagem_id, posicao, trecho, .. }) => {
            assert_eq!(mensagem_id, &turno.bot.id);
            // A posição conta como o servidor conta: em unidades UTF-16 do texto já recebido.
            assert_eq!(*posicao as usize, juntado.encode_utf16().count());
            juntado.push_str(trecho);
            None
        }
        Sinal::Evento(Evento::TurnoTerminado { mensagem, .. }) => Some(mensagem.clone()),
        _ => None,
    });
    assert_eq!(juntado, "Você disse: olá mundo");
    assert_eq!(
        (terminada.id.as_str(), terminada.texto.as_str(), terminada.estado),
        (turno.bot.id.as_str(), "Você disse: olá mundo", MensagemEstado::Completa)
    );

    let conversa = api.listar_mensagens(&credencial, &bot.id).expect("mensagens");
    assert!(!conversa.tem_mais);
    let resumo: Vec<_> = conversa.mensagens.iter().map(|m| (m.seq, m.papel, m.estado, m.texto.as_str())).collect();
    assert_eq!(
        resumo,
        vec![
            (1, MensagemPapel::Usuario, MensagemEstado::Completa, "olá mundo"),
            (2, MensagemPapel::Bot, MensagemEstado::Completa, "Você disse: olá mundo"),
        ]
    );

    // Aprovação: o pedido chega pelo fluxo, a decisão vai pela API, e a segunda decisão é recusada.
    api.enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: "!comando echo oi".into() }).expect("turno com comando");
    let pedida = esperar(&sinais, "pedido de aprovação", |sinal| match sinal {
        Sinal::Evento(Evento::AprovacaoPedida { aprovacao }) => Some(aprovacao.clone()),
        _ => None,
    });
    assert_eq!(
        (pedida.ferramenta.as_str(), pedida.resumo.as_str(), pedida.estado, pedida.resolvida_em),
        ("Bash", "echo oi", AprovacaoEstado::Pendente, None)
    );
    assert_eq!(api.listar_aprovacoes(&credencial).expect("pendentes").aprovacoes, vec![pedida.clone()]);

    let aprovar = DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Aprovar };
    let decidida = api.decidir_aprovacao(&credencial, &pedida.id, &aprovar).expect("aprovar");
    assert_eq!(decidida.estado, AprovacaoEstado::Aprovada);
    assert!(decidida.resolvida_em.is_some());
    let permitido = esperar(&sinais, "fim do turno aprovado", |sinal| match sinal {
        Sinal::Evento(Evento::TurnoTerminado { mensagem, .. }) => Some(mensagem.texto.clone()),
        _ => None,
    });
    assert_eq!(permitido, "Comando permitido: echo oi");
    assert_eq!(
        api.decidir_aprovacao(&credencial, &pedida.id, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Negar }),
        Err(ErroApi::Servidor { status: 409, codigo: "ja_resolvida".into() })
    );

    // Desparear: a API passa a recusar o token, e o fluxo para sozinho, sem tentar de novo.
    api.revogar_dispositivo(&credencial).expect("desparear");
    assert_eq!(api.listar_bots(&credencial), Err(ErroApi::NaoAutenticado));
    let limite = Instant::now() + Duration::from_secs(40);
    while !fluxo.is_finished() {
        assert!(Instant::now() < limite, "o fluxo não parou depois da revogação");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(fluxo.join().expect("thread do fluxo"), FimDoFluxo::NaoAutenticado);
    assert!(!parar.load(Ordering::Relaxed));
}

// --- Passo 3: editar bot, parar turno e decidir aprovações ----------------------------------

/// Um aparelho pareado, com o fluxo de eventos correndo numa thread.
struct Aparelho {
    api: Api,
    credencial: Credencial,
    sinais: Receiver<Sinal>,
    parar: Arc<AtomicBool>,
}

impl Aparelho {
    fn parear(servidor: &ServidorDeTeste) -> Self {
        let api = Api::new();
        let pedido = PedidoPareamento { codigo: servidor.codigo_de_pareamento(), nome: "Desktop de teste".into() };
        let token = api.parear(&servidor.base, &pedido).expect("parear").token;
        let credencial = Credencial { servidor: servidor.base.clone(), token };

        let parar = Arc::new(AtomicBool::new(false));
        let (envio, sinais) = channel();
        {
            let (credencial, parar) = (credencial.clone(), parar.clone());
            std::thread::spawn(move || {
                seguir(&credencial, &parar, &mut |sinal| {
                    let _ = envio.send(sinal);
                })
            });
        }
        esperar(&sinais, "conexão aberta", |sinal| (*sinal == Sinal::Conexao(Conexao::Conectada)).then_some(()));
        esperar(&sinais, "pedido de carga inicial", |sinal| (*sinal == Sinal::Evento(Evento::Ressincronizar)).then_some(()));
        Self { api, credencial, sinais, parar }
    }

    fn token_errado(&self) -> Credencial {
        Credencial { servidor: self.credencial.servidor.clone(), token: "x".repeat(43) }
    }

    fn criar_bot(&self, nome: &str) -> Bot {
        let entrada = BotEntrada {
            perfil: None,
            nome: nome.into(),
            instrucoes: Some("Seja breve.".into()),
            modelo: None,
            motor: None,
            esforco: None,
            cor: None,
            acesso: None,
        };
        let bot = self.api.criar_bot(&self.credencial, &entrada).expect("criar bot");
        assert_eq!(self.bot_salvo(), bot);
        bot
    }

    /// Manda a mensagem e devolve a resposta do bot, ainda em andamento.
    fn enviar(&self, bot: &Bot, texto: &str) -> Mensagem {
        self.api.enviar_turno(&self.credencial, &bot.id, &PedidoTurno { texto: texto.into() }).expect("turno").bot
    }

    fn bot_salvo(&self) -> Bot {
        esperar(&self.sinais, "evento do bot salvo", |sinal| match sinal {
            Sinal::Evento(Evento::BotSalvo { bot }) => Some(bot.clone()),
            _ => None,
        })
    }

    fn aprovacao_pedida(&self) -> Aprovacao {
        esperar(&self.sinais, "pedido de aprovação", |sinal| match sinal {
            Sinal::Evento(Evento::AprovacaoPedida { aprovacao }) => Some(aprovacao.clone()),
            _ => None,
        })
    }

    fn aprovacao_resolvida(&self) -> Aprovacao {
        esperar(&self.sinais, "aprovação resolvida", |sinal| match sinal {
            Sinal::Evento(Evento::AprovacaoResolvida { aprovacao }) => Some(aprovacao.clone()),
            _ => None,
        })
    }

    fn turno_terminado(&self) -> Mensagem {
        esperar(&self.sinais, "fim do turno", |sinal| match sinal {
            Sinal::Evento(Evento::TurnoTerminado { mensagem, .. }) => Some(mensagem.clone()),
            _ => None,
        })
    }
}

impl Drop for Aparelho {
    fn drop(&mut self) {
        // O fluxo vê o pedido de parada quando a conexão cair, junto com o servidor de teste.
        self.parar.store(true, Ordering::Relaxed);
    }
}

fn recusa(status: u16, codigo: &str) -> ErroApi {
    ErroApi::Servidor { status, codigo: codigo.into() }
}

/// Tem a forma de um id do servidor, mas nenhum bot nem pedido com ele.
const ID_QUE_NAO_EXISTE: &str = "naoexiste0000000";
const NEGAR: DecisaoAprovacao = DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Negar };
const APROVAR: DecisaoAprovacao = DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Aprovar };

#[test]
fn editar_bot_contra_o_servidor() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let campos = |bot: &Bot| (bot.nome.clone(), bot.instrucoes.clone(), bot.modelo.clone());

    // Só o nome: o resto fica como estava, e o evento do fluxo traz o bot como a resposta.
    let so_o_nome =
        BotEdicao { perfil: None, nome: Some("Batedor".into()), instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None };
    let renomeado = api.editar_bot(credencial, &bot.id, &so_o_nome).expect("editar o nome");
    assert_eq!(campos(&renomeado), ("Batedor".into(), "Seja breve.".into(), None));
    assert_eq!((renomeado.id.as_str(), renomeado.criado_em, renomeado.turno_ativo), (bot.id.as_str(), bot.criado_em, false));
    assert!(renomeado.atualizado_em >= bot.atualizado_em);
    assert_eq!(aparelho.bot_salvo(), renomeado);

    // Instruções e modelo juntos.
    let com_modelo = BotEdicao {
        perfil: None,
        nome: None,
        instrucoes: Some("Responda em uma linha.".into()),
        modelo: Some(Some("modelo-x".into())),
        esforco: None,
        cor: None,
        acesso: None,
    };
    let editado = api.editar_bot(credencial, &bot.id, &com_modelo).expect("editar instruções e modelo");
    assert_eq!(campos(&editado), ("Batedor".into(), "Responda em uma linha.".into(), Some("modelo-x".into())));
    assert_eq!(aparelho.bot_salvo(), editado);

    // `Some(None)` vai como `null`: o bot volta ao modelo padrão do motor.
    let sem_modelo = BotEdicao { perfil: None, nome: None, instrucoes: None, modelo: Some(None), esforco: None, cor: None, acesso: None };
    let no_padrao = api.editar_bot(credencial, &bot.id, &sem_modelo).expect("tirar o modelo");
    assert_eq!(campos(&no_padrao), ("Batedor".into(), "Responda em uma linha.".into(), None));
    assert_eq!(aparelho.bot_salvo(), no_padrao);
    assert_eq!(api.listar_bots(credencial).expect("lista").bots, vec![no_padrao.clone()]);

    // O caminho da janela: o formulário aberto com o bot, mexido, validado e reduzido ao que mudou.
    assert_eq!(edicao_do_bot(&no_padrao, &validar_bot(&campos_do_bot(&no_padrao)).expect("o bot do servidor é válido")), None);
    let digitado = CamposBot {
        nome: "  Scout 😀 ".into(),
        instrucoes: String::new(),
        modelo: " familia.modelo:4.5[1m] ".into(),
        ..CamposBot::default()
    };
    let entrada = validar_bot(&digitado).expect("formulário válido");
    let edicao = edicao_do_bot(&no_padrao, &entrada).expect("os três campos mudaram");
    let do_formulario = api.editar_bot(credencial, &bot.id, &edicao).expect("editar pelo formulário");
    assert_eq!(campos(&do_formulario), ("Scout 😀".into(), String::new(), Some("familia.modelo:4.5[1m]".into())));
    assert_eq!(aparelho.bot_salvo(), do_formulario);
    // O servidor guardou o que o formulário entregou: aberto de novo, não há o que salvar.
    assert_eq!(edicao_do_bot(&do_formulario, &entrada), None);

    // O limite do nome é o mesmo dos dois lados: 60 emojis passam; 61, o formulário barra e o servidor também.
    let no_limite = CamposBot { nome: "😀".repeat(60), ..campos_do_bot(&do_formulario) };
    let edicao = edicao_do_bot(&do_formulario, &validar_bot(&no_limite).expect("nome no limite")).expect("o nome mudou");
    assert_eq!(api.editar_bot(credencial, &bot.id, &edicao).expect("nome no limite").nome, "😀".repeat(60));
    assert!(validar_bot(&CamposBot { nome: "😀".repeat(61), ..no_limite }).is_err());
    let acima =
        BotEdicao { perfil: None, nome: Some("😀".repeat(61)), instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None };
    assert_eq!(api.editar_bot(credencial, &bot.id, &acima), Err(recusa(400, "dados_invalidos")));

    // Recusas: o que o servidor não aceita, e o que nem sai do cliente.
    let opcao_de_linha_de_comando = BotEdicao {
        perfil: None,
        nome: None,
        instrucoes: None,
        modelo: Some(Some("--flag".into())),
        esforco: None,
        cor: None,
        acesso: None,
    };
    assert_eq!(api.editar_bot(credencial, &bot.id, &opcao_de_linha_de_comando), Err(recusa(400, "dados_invalidos")));
    let vazia = BotEdicao { perfil: None, nome: None, instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None };
    assert_eq!(api.editar_bot(credencial, &bot.id, &vazia), Err(recusa(400, "dados_invalidos")));
    assert_eq!(api.editar_bot(credencial, ID_QUE_NAO_EXISTE, &so_o_nome), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.editar_bot(credencial, "../dispositivo", &so_o_nome), Err(ErroApi::IdInvalido));
    assert_eq!(api.editar_bot(&aparelho.token_errado(), &bot.id, &so_o_nome), Err(ErroApi::NaoAutenticado));
}

#[test]
fn antigravity_em_prova_so_como_executor() {
    let servidor = ServidorDeTeste::subir_com(&[("AWIKA_MOTORES_EM_PROVA", "antigravity")]);
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let catalogo = api.catalogo(credencial).expect("catálogo");
    let motor = catalogo.motores.iter().find(|m| m.id == "antigravity").unwrap();
    assert!(!motor.pronto);
    assert_eq!(motor.papeis, [MotorDoCatalogoPapeis::Worker]);
    let opcoes = motores_para_criar(Some(&catalogo));
    assert_eq!(opcoes.len(), 3);
    assert_eq!(opcoes[2].rotulo, "Antigravity (em teste)");
    let campos = CamposBot { nome: "Teste".into(), motor: opcoes[2].valor.clone(), ..CamposBot::default() };
    let bot = api.criar_bot(credencial, &validar_bot(&campos).expect("formulário válido")).expect("criar em prova");
    assert_eq!(bot.motor, "antigravity");
}

#[test]
fn catalogo_e_motor_do_bot_contra_o_servidor() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);

    // O catálogo que o formulário usa: o Claude Code pronto, worker e juiz, com "Auto" no topo dos modelos.
    let catalogo = api.catalogo(credencial).expect("catálogo");
    let claude = catalogo.motores.iter().find(|motor| motor.id == MOTOR_PADRAO).expect("o motor padrão está no catálogo");
    assert_eq!(
        (claude.familia, claude.pronto, claude.papeis.as_slice()),
        (MotorDoCatalogoFamilia::Agente, true, &[MotorDoCatalogoPapeis::Worker, MotorDoCatalogoPapeis::Decisao][..])
    );
    // O Codex entrou pronto na etapa 7: os dois motores vão para a lista de criar.
    assert_eq!(
        motores_para_criar(Some(&catalogo)),
        vec![Opcao { valor: MOTOR_PADRAO.into(), rotulo: "Claude Code".into() }, Opcao { valor: "codex".into(), rotulo: "Codex".into() }]
    );
    let modelos: Vec<String> = opcoes_de_modelo(Some(&catalogo), MOTOR_PADRAO).into_iter().map(|opcao| opcao.valor).collect();
    assert_eq!(modelos, ["", "fable", "opus", "sonnet", "haiku"]);
    let esforcos: Vec<String> = opcoes_de_esforco(Some(&catalogo), MOTOR_PADRAO, "").into_iter().map(|opcao| opcao.valor).collect();
    assert_eq!(esforcos, ["", "low", "medium", "high", "xhigh", "max"]);
    assert_eq!(api.catalogo(&aparelho.token_errado()), Err(ErroApi::NaoAutenticado));

    // Criado pelas listas: o motor, um modelo sugerido e um esforço chegam ao servidor como foram escolhidos.
    let campos = CamposBot { nome: "Scout".into(), modelo: "opus".into(), esforco: "high".into(), ..CamposBot::default() };
    let bot = api.criar_bot(credencial, &validar_bot(&campos).expect("formulário válido")).expect("criar pelas listas");
    assert_eq!((bot.motor.as_str(), bot.modelo.as_deref(), bot.esforco.as_deref()), (MOTOR_PADRAO, Some("opus"), Some("high")));
    assert_eq!(aparelho.bot_salvo(), bot);
    assert_eq!(modelo_marcado(&campos_do_bot(&bot).modelo, &opcoes_de_modelo(Some(&catalogo), &bot.motor)), Some("opus"));

    // Um modelo fora da lista é aceito, se passar no formato; na lista, ele é o "Outro".
    let fora = CamposBot { nome: "Outro".into(), modelo: "claude-modelo-novo[1m]".into(), ..CamposBot::default() };
    let outro = api.criar_bot(credencial, &validar_bot(&fora).expect("formulário válido")).expect("modelo fora da lista");
    assert_eq!(outro.modelo.as_deref(), Some("claude-modelo-novo[1m]"));
    assert_eq!(modelo_marcado(&campos_do_bot(&outro).modelo, &opcoes_de_modelo(Some(&catalogo), &outro.motor)), None);
    aparelho.bot_salvo();

    // O pedido de um cliente anterior ao motor, sem os campos novos: o motor padrão e o esforço padrão.
    let antigo = api
        .criar_bot(
            credencial,
            &BotEntrada {
                perfil: None,
                nome: "Antigo".into(),
                instrucoes: None,
                modelo: None,
                motor: None,
                esforco: None,
                cor: None,
                acesso: None,
            },
        )
        .expect("criar sem motor");
    assert_eq!((antigo.motor.as_str(), antigo.esforco.as_deref()), (MOTOR_PADRAO, None));
    aparelho.bot_salvo();

    // Motor que o servidor não roda e esforço que o motor não lista são recusados.
    let antigravity = BotEntrada { motor: Some("antigravity".into()), ..validar_bot(&campos).expect("válido") };
    assert_eq!(api.criar_bot(credencial, &antigravity), Err(recusa(400, "dados_invalidos")));
    let turbo = BotEntrada { esforco: Some("turbo".into()), ..validar_bot(&campos).expect("válido") };
    assert_eq!(api.criar_bot(credencial, &turbo), Err(recusa(400, "dados_invalidos")));

    // A edição muda o esforço e volta ao padrão com nulo; o motor fica o da criação.
    let baixo =
        BotEdicao { perfil: None, nome: None, instrucoes: None, modelo: None, esforco: Some(Some("low".into())), cor: None, acesso: None };
    assert_eq!(api.editar_bot(credencial, &bot.id, &baixo).expect("esforço baixo").esforco.as_deref(), Some("low"));
    aparelho.bot_salvo();
    let padrao = BotEdicao { perfil: None, nome: None, instrucoes: None, modelo: None, esforco: Some(None), cor: None, acesso: None };
    let no_padrao = api.editar_bot(credencial, &bot.id, &padrao).expect("esforço padrão");
    assert_eq!((no_padrao.esforco.as_deref(), no_padrao.motor.as_str()), (None, MOTOR_PADRAO));
    let invalido = BotEdicao {
        perfil: None,
        nome: None,
        instrucoes: None,
        modelo: None,
        esforco: Some(Some("turbo".into())),
        cor: None,
        acesso: None,
    };
    assert_eq!(api.editar_bot(credencial, &bot.id, &invalido), Err(recusa(400, "dados_invalidos")));
}

#[test]
fn acesso_dos_motores_contra_o_servidor() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    // O que a tela "Motores" guarda.
    let mut tela = Motores::default();

    // A lista: os motores de agente, na ordem do catálogo, todos pela assinatura até alguém escolher.
    let revisao = tela.buscar();
    assert!(!tela.aplicar_busca(api.listar_acessos(credencial).map(|lista| lista.acessos), revisao));
    let resumo: Vec<_> =
        tela.acessos().iter().map(|acesso| (acesso.motor.as_str(), acesso.pronto, acesso.modo, acesso.chave_guardada)).collect();
    assert_eq!(
        resumo,
        [
            (MOTOR_PADRAO, true, ModoDeAcesso::Assinatura, false),
            ("codex", true, ModoDeAcesso::Assinatura, false),
            ("antigravity", false, ModoDeAcesso::Assinatura, false),
        ]
    );
    // O Antigravity não tem login que o servidor saiba conferir. O do Claude Code depende da conta de
    // quem roda o teste, e só a forma é conferida, pelo contrato.
    assert_eq!(tela.acesso("antigravity").map(|acesso| acesso.assinatura), Some(AcessoDoMotorAssinatura::Desconhecida));
    assert_eq!(api.listar_acessos(&aparelho.token_errado()), Err(ErroApi::NaoAutenticado));

    // Sem chave guardada, a chave não vale como acesso.
    assert!(tela.pedir_escolha(MOTOR_PADRAO, ModoDeAcesso::Chave));
    let resposta = api.escolher_acesso(credencial, MOTOR_PADRAO, ModoDeAcesso::Chave);
    assert_eq!(resposta, Err(recusa(409, "sem_chave")));
    assert!(tela.ao_responder(MOTOR_PADRAO, Operacao::Escolher(ModoDeAcesso::Chave), resposta).buscar_a_lista);

    // Guardar: a chave vai aparada, o modo não muda, e a resposta só diz que há uma chave guardada.
    let chave = tela.pedir_guardar(MOTOR_PADRAO, "  sk-ant-api03-chave-de-teste-0123456789\n").expect("chave no formato");
    let guardada = api.guardar_chave(credencial, MOTOR_PADRAO, &chave).expect("guardar a chave");
    assert_eq!((guardada.modo, guardada.chave_guardada), (ModoDeAcesso::Assinatura, true));
    let depois = tela.ao_responder(MOTOR_PADRAO, Operacao::GuardarChave, Ok(guardada.clone()));
    assert_eq!(depois, Depois { limpar_o_campo: true, buscar_a_lista: false });
    assert_eq!(tela.acesso(MOTOR_PADRAO), Some(&guardada));

    // Escolher a chave: agora vale.
    assert!(tela.pedir_escolha(MOTOR_PADRAO, ModoDeAcesso::Chave));
    let escolhida = api.escolher_acesso(credencial, MOTOR_PADRAO, ModoDeAcesso::Chave).expect("escolher a chave");
    assert_eq!((escolhida.modo, escolhida.chave_guardada), (ModoDeAcesso::Chave, true));
    tela.ao_responder(MOTOR_PADRAO, Operacao::Escolher(ModoDeAcesso::Chave), Ok(escolhida));

    // Nenhuma resposta traz a chave: nem a lista, nem a resposta de guardar.
    let lista = api.listar_acessos(credencial).expect("lista com a chave guardada");
    for texto in [serde_json::to_string(&lista).expect("json"), serde_json::to_string(&guardada).expect("json")] {
        assert!(!texto.contains("chave-de-teste"), "a chave voltou numa resposta");
    }
    let revisao = tela.buscar();
    assert!(!tela.aplicar_busca(Ok(lista.acessos), revisao));
    assert_eq!(tela.acesso(MOTOR_PADRAO).map(|acesso| (acesso.modo, acesso.chave_guardada)), Some((ModoDeAcesso::Chave, true)));
    // Os outros motores não mudaram.
    assert_eq!(tela.acesso("codex").map(|acesso| (acesso.modo, acesso.chave_guardada)), Some((ModoDeAcesso::Assinatura, false)));

    // Recusas: o formato que só o servidor confere, o motor que não existe, e o que nem sai do cliente.
    assert_eq!(api.guardar_chave(credencial, MOTOR_PADRAO, "curta"), Err(recusa(400, "dados_invalidos")));
    assert_eq!(api.guardar_chave(credencial, MOTOR_PADRAO, "com espaço no meio"), Err(recusa(400, "dados_invalidos")));
    assert!(validar_chave("curta").is_err() && validar_chave("com espaço no meio").is_err(), "a tela recusa o mesmo antes de pedir");
    assert_eq!(api.escolher_acesso(credencial, "nao-existe", ModoDeAcesso::Assinatura), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.apagar_chave(credencial, "nao-existe"), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.apagar_chave(credencial, "../dispositivo"), Err(ErroApi::IdInvalido));
    assert_eq!(api.guardar_chave(&aparelho.token_errado(), MOTOR_PADRAO, &chave), Err(ErroApi::NaoAutenticado));

    // Apagar a chave em uso volta o motor à assinatura.
    assert!(tela.pedir_apagar(MOTOR_PADRAO));
    let apagada = api.apagar_chave(credencial, MOTOR_PADRAO).expect("apagar a chave");
    assert_eq!((apagada.modo, apagada.chave_guardada), (ModoDeAcesso::Assinatura, false));
    tela.ao_responder(MOTOR_PADRAO, Operacao::ApagarChave, Ok(apagada.clone()));
    assert_eq!(
        tela.aviso(MOTOR_PADRAO).map(|aviso| aviso.texto.as_str()),
        Some("Chave apagada. O Claude Code voltou a usar a assinatura.")
    );
    assert_eq!(api.listar_acessos(credencial).expect("lista").acessos[0], apagada);
    // Sem a chave, escolher a assinatura de novo é aceito e não muda nada.
    assert_eq!(api.escolher_acesso(credencial, MOTOR_PADRAO, ModoDeAcesso::Assinatura), Ok(apagada));
}

#[test]
fn acesso_do_bot_contra_o_servidor() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);

    // O formulário como abre: o bot nasce seguindo o acesso do motor.
    let padrao = api.criar_bot(credencial, &validar_bot(&CamposBot { nome: "Padrão".into(), ..CamposBot::default() }).expect("válido"));
    assert_eq!(padrao.expect("criar sem acesso").acesso, None);
    aparelho.bot_salvo();

    // A assinatura escolhida na lista chega ao servidor, volta na resposta e no evento, e o formulário
    // reaberto e salvo sem mexer não gera edição.
    let campos = CamposBot { nome: "Scout".into(), acesso: "assinatura".into(), ..CamposBot::default() };
    let bot = api.criar_bot(credencial, &validar_bot(&campos).expect("válido")).expect("criar pela assinatura");
    assert_eq!(bot.acesso, Some(ModoDeAcesso::Assinatura));
    assert_eq!(aparelho.bot_salvo(), bot);
    assert_eq!(campos_do_bot(&bot).acesso, "assinatura");
    assert_eq!(edicao_do_bot(&bot, &validar_bot(&campos_do_bot(&bot)).expect("válido")), None);

    // A chave que ninguém guardou para o motor é recusada, na criação e na edição, e o bot fica como estava.
    let pela_chave = CamposBot { nome: "Chave".into(), acesso: "chave".into(), ..CamposBot::default() };
    assert_eq!(api.criar_bot(credencial, &validar_bot(&pela_chave).expect("válido")), Err(recusa(409, "sem_chave")));
    let para_a_chave = edicao_do_bot(&bot, &validar_bot(&CamposBot { acesso: "chave".into(), ..campos_do_bot(&bot) }).expect("válido"));
    assert_eq!(api.editar_bot(credencial, &bot.id, &para_a_chave.expect("há edição")), Err(recusa(409, "sem_chave")));

    // "Padrão do motor" vai como nulo e devolve o bot ao acesso do motor; o resto do bot não muda.
    let de_volta = edicao_do_bot(&bot, &validar_bot(&CamposBot { acesso: String::new(), ..campos_do_bot(&bot) }).expect("válido"));
    let no_padrao = api.editar_bot(credencial, &bot.id, &de_volta.expect("há edição")).expect("voltar ao acesso do motor");
    assert_eq!((no_padrao.acesso, no_padrao.nome.as_str()), (None, "Scout"));
    assert_eq!(aparelho.bot_salvo(), no_padrao);
    let lista = api.listar_bots(credencial).expect("listar").bots;
    assert_eq!(lista.iter().map(|bot| bot.acesso).collect::<Vec<_>>(), [None, None]);
}

#[test]
fn parar_turno_contra_o_servidor() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");

    // Sem turno, não há o que parar.
    assert_eq!(api.parar_turno(credencial, &bot.id), Err(recusa(409, "sem_turno_ativo")));
    assert_eq!(api.parar_turno(credencial, ID_QUE_NAO_EXISTE), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.parar_turno(credencial, "id-que-nao-e-id"), Err(ErroApi::IdInvalido));
    assert_eq!(api.parar_turno(&aparelho.token_errado(), &bot.id), Err(ErroApi::NaoAutenticado));

    // O motor simulado devolve o texto palavra por palavra: com 600 palavras, a resposta leva segundos.
    let pergunta = "palavra ".repeat(600);
    let resposta = aparelho.enviar(&bot, &pergunta);
    assert_eq!(resposta.estado, MensagemEstado::EmAndamento);
    esperar(&aparelho.sinais, "primeiro trecho da resposta", |sinal| matches!(sinal, Sinal::Evento(Evento::Texto { .. })).then_some(()));
    assert!(api.listar_bots(credencial).expect("lista").bots[0].turno_ativo);

    api.parar_turno(credencial, &bot.id).expect("parar o turno");
    let parada = aparelho.turno_terminado();
    assert_eq!((parada.id.as_str(), parada.estado), (resposta.id.as_str(), MensagemEstado::Parada));
    // Ficou o que já tinha chegado, e só isso.
    let inteira = format!("Você disse: {}", pergunta.trim_end());
    assert!(!parada.texto.is_empty() && parada.texto.len() < inteira.len() && inteira.starts_with(&parada.texto), "{:?}", parada.texto);

    let conversa = api.listar_mensagens(credencial, &bot.id).expect("mensagens");
    assert_eq!(conversa.mensagens.last(), Some(&parada));
    assert!(!api.listar_bots(credencial).expect("lista").bots[0].turno_ativo);
    // Parado, o turno acabou: parar de novo é recusado, e o bot aceita outra mensagem.
    assert_eq!(api.parar_turno(credencial, &bot.id), Err(recusa(409, "sem_turno_ativo")));
    aparelho.enviar(&bot, "olá");
    assert_eq!(aparelho.turno_terminado().texto, "Você disse: olá");

    // Parar com um pedido de aprovação à espera: o pedido expira e a ação não roda.
    let resposta = aparelho.enviar(&bot, "!comando echo oi");
    let pedida = aparelho.aprovacao_pedida();
    assert_eq!((pedida.mensagem_id.as_str(), pedida.estado), (resposta.id.as_str(), AprovacaoEstado::Pendente));
    api.parar_turno(credencial, &bot.id).expect("parar com aprovação pendente");
    let expirada = aparelho.aprovacao_resolvida();
    assert_eq!((expirada.id.as_str(), expirada.estado), (pedida.id.as_str(), AprovacaoEstado::Expirada));
    let parada = aparelho.turno_terminado();
    assert_eq!((parada.id.as_str(), parada.estado, parada.texto.as_str()), (resposta.id.as_str(), MensagemEstado::Parada, ""));
    assert!(api.listar_aprovacoes(credencial).expect("pendentes").aprovacoes.is_empty());
    assert_eq!(api.decidir_aprovacao(credencial, &pedida.id, &APROVAR), Err(recusa(409, "ja_resolvida")));
}

#[test]
fn negar_aprovacao_contra_o_servidor() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    // O que a janela guarda: o que chega pelo fluxo, pela lista e pela resposta da decisão.
    let mut aprovacoes = Aprovacoes::default();

    let revisao = aprovacoes.revisao();
    assert!(aprovacoes.aplicar_pendentes(api.listar_aprovacoes(credencial).expect("nenhum pendente").aprovacoes, revisao));
    assert_eq!(situacao_do_bot(&bot, &aprovacoes), None);

    let resposta = aparelho.enviar(&bot, "!comando echo oi");
    let pedida = aparelho.aprovacao_pedida();
    assert_eq!(
        (pedida.bot_id.as_str(), pedida.mensagem_id.as_str(), pedida.ferramenta.as_str(), pedida.resumo.as_str(), pedida.estado),
        (bot.id.as_str(), resposta.id.as_str(), "Bash", "echo oi", AprovacaoEstado::Pendente)
    );

    // Enquanto pendente, o pedido vem na lista. Aqui a lista foi pedida antes de o evento ser
    // aplicado: ela acrescenta o pedido, mas não está em dia; a busca seguinte está.
    let revisao = aprovacoes.revisao();
    let pendentes = api.listar_aprovacoes(credencial).expect("pendentes").aprovacoes;
    assert_eq!(pendentes, vec![pedida.clone()]);
    aprovacoes.aplicar_evento(pedida.clone());
    assert!(!aprovacoes.aplicar_pendentes(pendentes.clone(), revisao));
    let revisao = aprovacoes.revisao();
    assert!(aprovacoes.aplicar_pendentes(pendentes, revisao));
    assert_eq!(aprovacoes.obter(&pedida.id), Some(&pedida));
    assert_eq!(situacao_do_bot(&bot, &aprovacoes), Some(Situacao::AguardandoAprovacao));

    // Negar: a resposta traz o pedido resolvido, o fluxo repete, e a ação não roda.
    let negada = api.decidir_aprovacao(credencial, &pedida.id, &NEGAR).expect("negar");
    assert_eq!((negada.id.as_str(), negada.estado), (pedida.id.as_str(), AprovacaoEstado::Negada));
    assert!(negada.resolvida_em.is_some_and(|instante| instante >= pedida.criada_em));
    assert_eq!(Aprovacao { estado: AprovacaoEstado::Pendente, resolvida_em: None, ..negada.clone() }, pedida);
    aprovacoes.aplicar_decisao(negada.clone());
    assert_eq!(aparelho.aprovacao_resolvida(), negada);
    aprovacoes.aplicar_evento(negada.clone());
    let terminada = aparelho.turno_terminado();
    assert_eq!((terminada.id.as_str(), terminada.estado), (resposta.id.as_str(), MensagemEstado::Completa));
    assert!(terminada.texto.starts_with("Comando negado: "), "{:?}", terminada.texto);

    // A segunda decisão é recusada, seja qual for, e a primeira continua valendo.
    assert_eq!(api.decidir_aprovacao(credencial, &pedida.id, &APROVAR), Err(recusa(409, "ja_resolvida")));
    assert_eq!(api.decidir_aprovacao(credencial, &pedida.id, &NEGAR), Err(recusa(409, "ja_resolvida")));
    assert_eq!(api.decidir_aprovacao(credencial, ID_QUE_NAO_EXISTE, &NEGAR), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.decidir_aprovacao(credencial, "id-que-nao-e-id", &NEGAR), Err(ErroApi::IdInvalido));

    // Resolvido, o pedido deixa de vir na lista; o app fica com o desfecho, e uma cópia pendente
    // que chegasse atrasada não o desfaria.
    let pendentes = api.listar_aprovacoes(credencial).expect("pendentes").aprovacoes;
    assert!(pendentes.is_empty());
    let revisao = aprovacoes.revisao();
    assert!(aprovacoes.aplicar_pendentes(pendentes, revisao));
    aprovacoes.aplicar_evento(pedida.clone());
    assert_eq!(aprovacoes.obter(&pedida.id), Some(&negada));
    assert_eq!(aprovacoes.do_bot(&bot.id), vec![&negada]);
    assert_eq!(situacao_do_bot(&bot, &aprovacoes), None);

    // Quem abre o app depois não viu nada disso pelo fluxo: a página da conversa traz o pedido já
    // resolvido, preso à resposta em que ele surgiu.
    let pagina = api.listar_mensagens(credencial, &bot.id).expect("mensagens");
    assert_eq!(pagina.aprovacoes, Some(vec![negada.clone()]));
    assert_eq!(pagina.mensagens.last().map(|ultima| ultima.id.as_str()), Some(negada.mensagem_id.as_str()));
    let mut reaberto = Aprovacoes::default();
    reaberto.aplicar_resolvidas(pagina.aprovacoes.unwrap_or_default());
    assert_eq!(reaberto.do_bot(&bot.id), vec![&negada]);
    assert_eq!(situacao_do_bot(&bot, &reaberto), None);
}

#[test]
fn paginas_anteriores_da_conversa_contra_o_servidor() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");

    // O primeiro turno pede uma aprovação, que é negada: ela fica presa à resposta mais antiga.
    let primeira_resposta = aparelho.enviar(&bot, "!comando echo oi");
    let pedida = aparelho.aprovacao_pedida();
    let negada = api.decidir_aprovacao(credencial, &pedida.id, &NEGAR).expect("negar");
    assert_eq!(aparelho.turno_terminado().id, primeira_resposta.id);
    // Mais 25 turnos: 52 mensagens, duas a mais do que cabe numa página.
    for numero in 2..=26 {
        let resposta = aparelho.enviar(&bot, &format!("mensagem {numero}"));
        assert_eq!(aparelho.turno_terminado().id, resposta.id);
    }

    // A página mais recente: as 50 últimas, e o aviso de que há mais antes delas.
    let recente = api.listar_mensagens(credencial, &bot.id).expect("página mais recente");
    assert_eq!(recente.mensagens.len(), limites::MENSAGENS_POR_PAGINA);
    assert_eq!(recente.mensagens.iter().map(|mensagem| mensagem.seq).collect::<Vec<_>>(), (3..=52).collect::<Vec<_>>());
    assert!(recente.tem_mais);
    assert_eq!(recente.aprovacoes, Some(Vec::new()), "o pedido da resposta mais antiga não é desta página");

    let mut conversa = Conversa::default();
    conversa.aplicar_pagina_recente(recente.mensagens.clone(), recente.tem_mais);
    let cursor = conversa.cursor_das_anteriores().expect("há mensagens anteriores");
    assert_eq!(cursor, 3);

    // A página anterior ao cursor: o que faltava, sem repetir a mensagem do cursor, com o pedido
    // resolvido da resposta que ela traz.
    let anterior = api.listar_mensagens_anteriores(credencial, &bot.id, cursor).expect("página anterior");
    assert_eq!(anterior.mensagens.iter().map(|mensagem| mensagem.seq).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(anterior.mensagens[0].texto, "!comando echo oi");
    assert_eq!(anterior.mensagens[1].id, primeira_resposta.id);
    assert!(!anterior.tem_mais);
    assert_eq!(anterior.aprovacoes, Some(vec![negada.clone()]));

    // Juntas, as duas páginas dão a conversa inteira, uma mensagem de cada, e o pedido aparece
    // uma vez mesmo que a página chegue duas vezes.
    let mut aprovacoes = Aprovacoes::default();
    aprovacoes.aplicar_resolvidas(recente.aprovacoes.unwrap_or_default());
    for _ in 0..2 {
        aprovacoes.aplicar_resolvidas(anterior.aprovacoes.clone().unwrap_or_default());
    }
    assert!(conversa.aplicar_pagina_anterior(cursor, anterior.mensagens.clone(), anterior.tem_mais));
    assert!(!conversa.aplicar_pagina_anterior(cursor, anterior.mensagens, anterior.tem_mais), "a mesma página não entra duas vezes");
    assert_eq!(conversa.mensagens.iter().map(|mensagem| mensagem.seq).collect::<Vec<_>>(), (1..=52).collect::<Vec<_>>());
    assert_eq!(conversa.cursor_das_anteriores(), None);
    assert_eq!(aprovacoes.do_bot(&bot.id), vec![&negada]);

    // Antes da primeira mensagem não há nada; o cursor zero não é um cursor.
    let antes_de_tudo = api.listar_mensagens_anteriores(credencial, &bot.id, 1).expect("página vazia");
    assert!(antes_de_tudo.mensagens.is_empty() && !antes_de_tudo.tem_mais);
    assert_eq!(api.listar_mensagens_anteriores(credencial, &bot.id, 0), Err(recusa(400, "dados_invalidos")));
    // As mesmas recusas da página mais recente.
    assert_eq!(api.listar_mensagens_anteriores(credencial, ID_QUE_NAO_EXISTE, 3), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.listar_mensagens_anteriores(credencial, "id-que-nao-e-id", 3), Err(ErroApi::IdInvalido));
    assert_eq!(api.listar_mensagens_anteriores(&aparelho.token_errado(), &bot.id, 3), Err(ErroApi::NaoAutenticado));
}

// --- Etapa 8: o turno de tarefa visto da conversa do bot --------------------------------------

// Aqui o ambiente e a tarefa são de outro aparelho: o teste os cria e move direto, com o token do
// aparelho (`enviar_direto` e `obter_direto`, do apoio de testes), e lê a resposta nos tipos do contrato.

/// O que a janela guarda com a conversa de um bot aberta, alimentado pelo fluxo como em `janela.rs`.
#[derive(Default)]
struct Tela {
    bots: ListaDeBots,
    aprovacoes: Aprovacoes,
    conversa: Conversa,
    /// Quantas vezes um evento mandou buscar a conversa de novo.
    recargas: usize,
    /// Os eventos que passaram, na ordem.
    vistos: Vec<Evento>,
}

impl Tela {
    /// Recebe do fluxo até o evento que satisfaz a condição, aplicando cada um.
    fn receber_ate(&mut self, aparelho: &Aparelho, bot_id: &str, o_que: &str, condicao: impl Fn(&Evento) -> bool) {
        esperar(&aparelho.sinais, o_que, |sinal| {
            let Sinal::Evento(evento) = sinal else { return None };
            match evento {
                Evento::BotSalvo { bot } => self.bots.guardar(bot.clone()),
                Evento::TurnoIniciado { bot_id, .. } => self.bots.marcar_turno(bot_id, true),
                Evento::TurnoTerminado { bot_id, .. } => self.bots.marcar_turno(bot_id, false),
                Evento::AprovacaoPedida { aprovacao } | Evento::AprovacaoResolvida { aprovacao } => {
                    self.aprovacoes.aplicar_evento(aprovacao.clone())
                }
                _ => {}
            }
            if self.conversa.aplicar(bot_id, evento) == Efeito::Recarregar {
                self.recargas += 1;
            }
            self.vistos.push(evento.clone());
            condicao(evento).then_some(())
        });
    }

    fn bot(&self, id: &str) -> &Bot {
        self.bots.iter().find(|bot| bot.id == id).expect("o bot está na lista")
    }
}

fn criar_tarefa(credencial: &Credencial, ambiente: &Ambiente, bot: &Bot, titulo: &str, descricao: Option<String>) -> Tarefa {
    let entrada = TarefaEntrada { bot_id: bot.id.clone(), template_id: None, titulo: titulo.into(), descricao, prioridade: None };
    enviar_direto(credencial, &format!("/v1/ambientes/{}/tarefas", ambiente.id), &entrada)
}

fn mover_para_pronta(credencial: &Credencial, tarefa: &Tarefa) -> Tarefa {
    enviar_direto(
        credencial,
        &format!("/v1/tarefas/{}/mover", tarefa.id),
        &MovimentoDaTarefa { para: MovimentoDaTarefaPara::Pronta, tentativa: None },
    )
}

#[test]
fn turno_de_tarefa_visto_da_conversa_do_bot() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    // A conversa do bot já tem um turno, para a tela ter o que mostrar.
    let resposta = aparelho.enviar(&bot, "olá");
    assert_eq!(aparelho.turno_terminado().id, resposta.id);

    // O app aberto na conversa do bot: a lista de bots, os pendentes e a página da conversa.
    let mut tela = Tela::default();
    let revisao = tela.bots.revisao();
    assert!(tela.bots.aplicar_lista(api.listar_bots(credencial).expect("lista").bots, revisao));
    let revisao = tela.aprovacoes.revisao();
    assert!(tela.aprovacoes.aplicar_pendentes(api.listar_aprovacoes(credencial).expect("pendentes").aprovacoes, revisao));
    let pagina_antes = api.listar_mensagens(credencial, &bot.id).expect("mensagens");
    tela.conversa.aplicar_pagina_recente(pagina_antes.mensagens.clone(), pagina_antes.tem_mais);
    let conversa_antes = tela.conversa.clone();
    assert_eq!(conversa_antes.mensagens.len(), 2);
    assert!(!tela.bot(&bot.id).turno_ativo);

    // Outro cliente cria o ambiente e a tarefa e a põe na fila. Bot e ambiente livres: ela já volta rodando.
    let ambiente: Ambiente = enviar_direto(credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Convivência".into() });
    let tarefa = criar_tarefa(credencial, &ambiente, &bot, "!comando echo esteira", None);
    assert_eq!((tarefa.coluna, tarefa.bot_id.as_str()), (ColunaDaTarefa::Backlog, bot.id.as_str()));
    assert_eq!(mover_para_pronta(credencial, &tarefa).coluna, ColunaDaTarefa::Rodando);

    // O turno da tarefa para no pedido de aprovação. O bot aparece ocupado pelo `bot_salvo`, sem
    // nenhum `turno_iniciado`, e os eventos da tarefa não mexem na conversa aberta.
    tela.receber_ate(&aparelho, &bot.id, "pedido de aprovação da tarefa", |evento| matches!(evento, Evento::AprovacaoPedida { .. }));
    assert_eq!((tela.bot(&bot.id).turno_ativo, tela.bot(&bot.id).tarefa_ativa.as_deref()), (true, Some(tarefa.id.as_str())));
    assert!(!tela.vistos.iter().any(|evento| matches!(evento, Evento::TurnoIniciado { .. })));
    let iniciado = tela.vistos.iter().find_map(|evento| match evento {
        Evento::TarefaTurnoIniciado { tarefa_id, bot_id, mensagem_id } => Some((tarefa_id.clone(), bot_id.clone(), mensagem_id.clone())),
        _ => None,
    });
    let (tarefa_do_turno, bot_do_turno, mensagem_da_tarefa) = iniciado.expect("o começo do turno da tarefa");
    assert_eq!((tarefa_do_turno, bot_do_turno), (tarefa.id.clone(), bot.id.clone()));
    assert_eq!((&tela.conversa, tela.recargas), (&conversa_antes, 0));

    // O pedido da tarefa está na lista de pendentes e deixa o bot "aguardando aprovação", mas não é
    // cartão da conversa do bot: ali ele é só o que a linha da tarefa aponta, e o cartão é da tarefa.
    let pedida = tela.aprovacoes.pendente_em_tarefa_do_bot(&bot.id).cloned().expect("o pedido da tarefa");
    assert_eq!(
        (pedida.tarefa_id.as_deref(), pedida.mensagem_id.as_str(), pedida.ferramenta.as_str(), pedida.resumo.as_str()),
        (Some(tarefa.id.as_str()), mensagem_da_tarefa.as_str(), "Bash", "echo esteira")
    );
    assert_eq!(api.listar_aprovacoes(credencial).expect("pendentes").aprovacoes, vec![pedida.clone()]);
    assert_eq!(situacao_do_bot(tela.bot(&bot.id), &tela.aprovacoes), Some(Situacao::AguardandoAprovacao));
    assert!(tela.aprovacoes.da_conversa_do_bot(&bot.id).is_empty());
    assert_eq!(tela.aprovacoes.da_tarefa(&tarefa.id), [&pedida]);
    let itens = intercalar(&tela.conversa.mensagens, &tela.aprovacoes.da_conversa_do_bot(&bot.id));
    assert_eq!(itens.len(), 2);
    assert!(itens.iter().all(|item| matches!(item, Item::Mensagem(_))), "{itens:?}");
    // Na conversa da tarefa, o cartão vem depois da resposta em andamento, que é a mensagem dele.
    let pagina_da_tarefa = api.listar_mensagens_da_tarefa(credencial, &tarefa.id).expect("página da tarefa");
    let itens = intercalar(&pagina_da_tarefa.mensagens, &tela.aprovacoes.da_tarefa(&tarefa.id));
    assert_eq!((itens.len(), itens.last()), (3, Some(&Item::Aprovacao(&pedida))));
    // A resposta da tarefa não é mensagem da conversa do bot.
    assert_eq!(api.listar_mensagens(credencial, &bot.id).expect("mensagens"), pagina_antes);
    assert!(!pagina_antes.mensagens.iter().any(|mensagem| mensagem.id == mensagem_da_tarefa));

    // A decisão vai pelo caminho de sempre, e a tarefa segue até o fim.
    let aprovada = api.decidir_aprovacao(credencial, &pedida.id, &APROVAR).expect("aprovar o pedido da tarefa");
    assert_eq!((aprovada.estado, aprovada.tarefa_id.as_deref()), (AprovacaoEstado::Aprovada, Some(tarefa.id.as_str())));
    tela.aprovacoes.aplicar_decisao(aprovada.clone());
    tela.receber_ate(
        &aparelho,
        &bot.id,
        "bot livre depois da tarefa",
        |evento| matches!(evento, Evento::BotSalvo { bot } if !bot.turno_ativo),
    );
    let terminada = tela.vistos.iter().find_map(|evento| match evento {
        Evento::TarefaTurnoTerminado { tarefa_id, mensagem } if tarefa_id == &tarefa.id => Some(mensagem.clone()),
        _ => None,
    });
    let terminada = terminada.expect("o fim do turno da tarefa");
    assert_eq!(
        (terminada.id.as_str(), terminada.estado, terminada.texto.as_str(), terminada.tarefa_id.as_deref()),
        (mensagem_da_tarefa.as_str(), MensagemEstado::Completa, "Comando permitido: echo esteira", Some(tarefa.id.as_str()))
    );
    let concluida: Tarefa = obter_direto(credencial, &format!("/v1/tarefas/{}", tarefa.id));
    assert_eq!((concluida.coluna, concluida.desfecho.as_deref()), (ColunaDaTarefa::Concluida, Some("completa")));
    assert_eq!((tela.bot(&bot.id).turno_ativo, tela.bot(&bot.id).tarefa_ativa.as_deref()), (false, None));
    assert_eq!(situacao_do_bot(tela.bot(&bot.id), &tela.aprovacoes), None);
    let da_conversa =
        |evento: &Evento| matches!(evento, Evento::TurnoIniciado { .. } | Evento::TurnoTerminado { .. } | Evento::Texto { .. });
    assert!(!tela.vistos.iter().any(da_conversa));
    // Resolvido, a conversa do bot continua como estava: o pedido nunca foi cartão ali nem vira
    // linha, e deixa de ser apontado. Ele fica com a tarefa.
    assert_eq!((&tela.conversa, tela.recargas), (&conversa_antes, 0));
    assert_eq!(tela.aprovacoes.obter(&pedida.id), Some(&aprovada));
    assert_eq!(tela.aprovacoes.pendente_em_tarefa_do_bot(&bot.id), None);
    assert!(tela.aprovacoes.da_conversa_do_bot(&bot.id).is_empty());
    assert_eq!(tela.aprovacoes.da_tarefa(&tarefa.id), [&aprovada]);
    // A página da conversa continua sem as mensagens e sem o pedido da tarefa; as duas mensagens
    // da tentativa e o pedido resolvido estão na página da tarefa.
    assert_eq!(api.listar_mensagens(credencial, &bot.id).expect("mensagens"), pagina_antes);
    let da_tarefa: ListaMensagens = obter_direto(credencial, &format!("/v1/tarefas/{}/mensagens", tarefa.id));
    let resumo: Vec<_> = da_tarefa.mensagens.iter().map(|mensagem| (mensagem.papel, mensagem.tarefa_id.as_deref())).collect();
    assert_eq!(resumo, vec![(MensagemPapel::Usuario, Some(tarefa.id.as_str())), (MensagemPapel::Bot, Some(tarefa.id.as_str()))]);
    assert_eq!(da_tarefa.aprovacoes, Some(vec![aprovada.clone()]));

    // Uma segunda tarefa, longa: o "Parar" da conversa, que é o do bot, para a tarefa.
    let longa = criar_tarefa(credencial, &ambiente, &bot, "Tarefa longa", Some("palavra ".repeat(600).trim_end().into()));
    assert_eq!(mover_para_pronta(credencial, &longa).coluna, ColunaDaTarefa::Rodando);
    tela.receber_ate(
        &aparelho,
        &bot.id,
        "primeiro trecho da tarefa longa",
        |evento| matches!(evento, Evento::TarefaTexto { tarefa_id, .. } if tarefa_id == &longa.id),
    );
    assert_eq!((tela.bot(&bot.id).turno_ativo, tela.bot(&bot.id).tarefa_ativa.as_deref()), (true, Some(longa.id.as_str())));
    // Com o bot ocupado pela tarefa, a mensagem da conversa é recusada como num turno em andamento.
    assert_eq!(
        api.enviar_turno(credencial, &bot.id, &PedidoTurno { texto: "oi".into() }).map(|_| ()),
        Err(recusa(409, "turno_em_andamento"))
    );
    api.parar_turno(credencial, &bot.id).expect("parar a tarefa pelo bot");
    tela.receber_ate(
        &aparelho,
        &bot.id,
        "bot livre depois da parada",
        |evento| matches!(evento, Evento::BotSalvo { bot } if !bot.turno_ativo),
    );
    let parada = tela.vistos.iter().find_map(|evento| match evento {
        Evento::TarefaTurnoTerminado { tarefa_id, mensagem } if tarefa_id == &longa.id => Some(mensagem.estado),
        _ => None,
    });
    assert_eq!(parada, Some(MensagemEstado::Parada));
    let falhou: Tarefa = obter_direto(credencial, &format!("/v1/tarefas/{}", longa.id));
    assert_eq!((falhou.coluna, falhou.desfecho.as_deref()), (ColunaDaTarefa::Falhou, Some("parada")));
    assert_eq!((tela.bot(&bot.id).turno_ativo, tela.bot(&bot.id).tarefa_ativa.as_deref()), (false, None));
    assert!(!tela.vistos.iter().any(da_conversa));
    assert_eq!((&tela.conversa, tela.recargas), (&conversa_antes, 0));
    assert_eq!(api.listar_mensagens(credencial, &bot.id).expect("mensagens"), pagina_antes);
    // A lista de bots buscada de novo diz o mesmo que o fluxo deixou na tela.
    assert_eq!(api.listar_bots(credencial).expect("lista").bots, tela.bots.to_vec());
    assert_eq!(api.parar_turno(credencial, &bot.id), Err(recusa(409, "sem_turno_ativo")));
}

// --- Etapa 8, passo 3: o quadro de tarefas pelo cliente ---------------------------------------

// Daqui em diante os pedidos de ambiente e de tarefa são os do próprio cliente (`api.rs`), e o que
// volta deles e do fluxo entra no `Quadro` pelas regras de `quadro.rs`.

/// O que a janela guarda com o quadro aberto, alimentado pelo fluxo.
#[derive(Default)]
struct Mesa {
    quadro: Quadro,
    aprovacoes: Aprovacoes,
    /// Cada evento que passou e o que ele fez no quadro, na ordem.
    passos: Vec<(Evento, EfeitoNoQuadro)>,
}

impl Mesa {
    /// O quadro depois da primeira foto.
    fn aberta(aparelho: &Aparelho) -> Self {
        let mut mesa = Self::default();
        assert!(mesa.fotografar(aparelho), "sem evento aplicado no meio, a foto chega em dia");
        mesa
    }

    /// Busca a foto e a aplica com a revisão de antes do pedido, como a janela faz.
    fn fotografar(&mut self, aparelho: &Aparelho) -> bool {
        let revisao = self.quadro.revisao();
        let foto = buscar_foto(&aparelho.api, &aparelho.credencial).expect("foto do quadro");
        self.quadro.aplicar_foto(foto, revisao)
    }

    fn aplicar(&mut self, evento: &Evento) -> EfeitoNoQuadro {
        if let Evento::AprovacaoPedida { aprovacao } | Evento::AprovacaoResolvida { aprovacao } = evento {
            self.aprovacoes.aplicar_evento(aprovacao.clone());
        }
        let efeito = self.quadro.aplicar_evento(evento);
        self.passos.push((evento.clone(), efeito.clone()));
        efeito
    }

    /// Recebe do fluxo até o evento que satisfaz a condição, aplicando cada um.
    fn receber_ate(&mut self, aparelho: &Aparelho, o_que: &str, condicao: impl Fn(&Evento) -> bool) {
        esperar(&aparelho.sinais, o_que, |sinal| {
            let Sinal::Evento(evento) = sinal else { return None };
            self.aplicar(evento);
            condicao(evento).then_some(())
        });
    }

    /// Recebe até o `tarefa_salva` que traz a tarefa na coluna.
    fn receber_ate_a_coluna(&mut self, aparelho: &Aparelho, tarefa_id: &str, coluna: ColunaDaTarefa) {
        self.receber_ate(
            aparelho,
            &format!("a tarefa em {coluna:?}"),
            |evento| matches!(evento, Evento::TarefaSalva { tarefa } if tarefa.id == tarefa_id && tarefa.coluna == coluna),
        );
    }

    /// De cada `tarefa_salva` da tarefa: a coluna e as tentativas que o evento trouxe, e o que ele fez no quadro.
    fn passos_da_tarefa(&self, tarefa_id: &str) -> Vec<(ColunaDaTarefa, u64, EfeitoNoQuadro)> {
        let da_tarefa = |(evento, efeito): &(Evento, EfeitoNoQuadro)| match evento {
            Evento::TarefaSalva { tarefa } if tarefa.id == tarefa_id => Some((tarefa.coluna, tarefa.tentativas, efeito.clone())),
            _ => None,
        };
        self.passos.iter().filter_map(da_tarefa).collect()
    }

    fn coluna(&self, tarefa_id: &str) -> Option<ColunaDaTarefa> {
        self.quadro.tarefa(tarefa_id).map(|tarefa| tarefa.coluna)
    }
}

const EDICAO_VAZIA: TarefaEdicao = TarefaEdicao { titulo: None, descricao: None, prioridade: None, bot_id: None, template_id: None };
const PARA_A_FILA: MovimentoDaTarefaPara = MovimentoDaTarefaPara::Pronta;
const PARA_O_BACKLOG: MovimentoDaTarefaPara = MovimentoDaTarefaPara::Backlog;

fn ambiente_chamado(nome: &str) -> AmbienteEntrada {
    AmbienteEntrada { nome: nome.into() }
}

fn tarefa_de(bot: &Bot, titulo: &str, descricao: &str) -> TarefaEntrada {
    TarefaEntrada { bot_id: bot.id.clone(), template_id: None, titulo: titulo.into(), descricao: Some(descricao.into()), prioridade: None }
}

/// Uma descrição que o motor simulado leva segundos para devolver: uma palavra a cada 15 ms.
fn descricao_longa() -> String {
    "palavra ".repeat(600).trim_end().to_owned()
}

/// O efeito do evento que traz a tarefa com uma passagem nova: outra coluna, ou a revisão parando na pessoa.
fn mudou_de_coluna(tarefa: &Tarefa) -> EfeitoNoQuadro {
    EfeitoNoQuadro::TarefaAndou(tarefa.id.clone())
}

/// Das passagens de uma tarefa: a ordem, de onde, para onde, a causa e se há mensagem presa a ela.
fn caminho(passagens: &[PassagemDaTarefa]) -> Vec<(u64, Option<ColunaDaTarefa>, ColunaDaTarefa, &str, bool)> {
    passagens
        .iter()
        .map(|passagem| (passagem.seq, passagem.de, passagem.para, passagem.causa.as_str(), passagem.mensagem_id.is_some()))
        .collect()
}

/// O custo e os tokens que a conta de uma tarefa traz, na ordem do contrato.
fn informado(tarefa: &Tarefa) -> (Option<f64>, Option<u64>, Option<u64>) {
    (tarefa.gasto.custo_usd, tarefa.gasto.tokens_entrada, tarefa.gasto.tokens_saida)
}

/// O que a conta soma depois de `turnos` turnos completos do motor simulado, que informa o mesmo
/// gasto em cada um (`USO_SIMULADO`, em `motor-simulado.ts`): 0,015625 dólar, 12 tokens de
/// entrada e 8 de saída. O custo é uma fração exata em binário, e a soma não perde nada.
fn informado_em(turnos: u32) -> (Option<f64>, Option<u64>, Option<u64>) {
    (Some(0.015625 * f64::from(turnos)), Some(12 * u64::from(turnos)), Some(8 * u64::from(turnos)))
}

/// A conta como a tarefa aberta a escreve, sem a duração, que muda a cada execução: dela se
/// confere que o servidor mediu alguma coisa e que a tela diz o que ele mediu.
fn conta_sem_a_duracao(tarefa: &Tarefa) -> Vec<String> {
    let mut conta = conta_da_tarefa(tarefa).expect("a conta de uma tarefa que já rodou");
    assert!(tarefa.gasto.duracao_ms > 0, "{:?}", tarefa.gasto);
    assert_eq!(conta.remove(1), duracao_na_tela(tarefa.gasto.duracao_ms));
    conta
}

#[test]
fn ambientes_criados_renomeados_e_apagados_pelo_cliente() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let mut mesa = Mesa::aberta(&aparelho);
    assert_eq!((mesa.quadro.suporte(), mesa.quadro.ambientes().len()), (Suporte::Sim, 0));
    assert!(api.listar_ambientes(credencial).expect("ambientes").ambientes.is_empty());

    // Criar: o nome vai aparado, e a resposta entra com a revisão zero de quem ainda não existia.
    let site = api.criar_ambiente(credencial, &ambiente_chamado("  Site  ")).expect("criar ambiente");
    assert_eq!(site.nome, "Site");
    assert!(mesa.quadro.aplicar_resposta_do_ambiente(site.clone(), mesa.quadro.revisao_do_ambiente(&site.id)));
    assert_eq!(mesa.quadro.ambientes(), std::slice::from_ref(&site));
    // O evento do mesmo pedido chega depois e diz o mesmo.
    mesa.receber_ate(&aparelho, "ambiente criado", |evento| matches!(evento, Evento::AmbienteSalvo { .. }));
    assert_eq!(mesa.passos.last(), Some(&(Evento::AmbienteSalvo { ambiente: site.clone() }, EfeitoNoQuadro::Mudou)));
    assert_eq!(mesa.quadro.ambientes(), std::slice::from_ref(&site));

    // Renomear, com o evento aplicado antes da resposta: ela chega velha e é descartada.
    let no_pedido = mesa.quadro.revisao_do_ambiente(&site.id);
    let loja = api.renomear_ambiente(credencial, &site.id, &AmbienteEdicao { nome: "Loja".into() }).expect("renomear");
    assert_eq!((loja.id.as_str(), loja.nome.as_str(), loja.criado_em), (site.id.as_str(), "Loja", site.criado_em));
    mesa.receber_ate(
        &aparelho,
        "ambiente renomeado",
        |evento| matches!(evento, Evento::AmbienteSalvo { ambiente } if ambiente.nome == "Loja"),
    );
    assert!(!mesa.quadro.aplicar_resposta_do_ambiente(loja.clone(), no_pedido));
    assert_eq!(mesa.quadro.ambiente(&site.id), Some(&loja));
    assert_eq!(api.listar_ambientes(credencial).expect("ambientes").ambientes, vec![loja.clone()]);

    // As recusas.
    let outro_nome = AmbienteEdicao { nome: "Outro".into() };
    assert_eq!(api.criar_ambiente(credencial, &ambiente_chamado("   ")), Err(recusa(400, "dados_invalidos")));
    let longo_demais = "a".repeat(limites::NOME_AMBIENTE + 1);
    assert_eq!(api.criar_ambiente(credencial, &ambiente_chamado(&longo_demais)), Err(recusa(400, "dados_invalidos")));
    assert_eq!(api.renomear_ambiente(credencial, &site.id, &AmbienteEdicao { nome: longo_demais }), Err(recusa(400, "dados_invalidos")));
    assert_eq!(api.renomear_ambiente(credencial, ID_QUE_NAO_EXISTE, &outro_nome), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.renomear_ambiente(credencial, "id-que-nao-e-id", &outro_nome), Err(ErroApi::IdInvalido));
    assert_eq!(api.apagar_ambiente(credencial, ID_QUE_NAO_EXISTE), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.apagar_ambiente(credencial, "id-que-nao-e-id"), Err(ErroApi::IdInvalido));
    let token_errado = aparelho.token_errado();
    assert_eq!(api.listar_ambientes(&token_errado), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.criar_ambiente(&token_errado, &ambiente_chamado("Outro")), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.renomear_ambiente(&token_errado, &site.id, &outro_nome), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.apagar_ambiente(&token_errado, &site.id), Err(ErroApi::NaoAutenticado));

    // Ambiente com tarefa não se apaga, e a arquivada também conta.
    let tarefa = api.criar_tarefa(credencial, &site.id, &tarefa_de(&bot, "Fazer o site", "")).expect("criar tarefa");
    assert_eq!(api.apagar_ambiente(credencial, &site.id), Err(recusa(409, "ambiente_com_tarefas")));
    assert!(api.arquivar_tarefa(credencial, &tarefa.id).expect("arquivar").arquivada_em.is_some());
    assert!(api.listar_tarefas(credencial, &site.id, false).expect("tarefas").tarefas.is_empty());
    let recusada = api.apagar_ambiente(credencial, &site.id).expect_err("ambiente só com tarefa arquivada");
    assert_eq!(recusada, recusa(409, "ambiente_com_tarefas"));
    assert!(mensagem_da_recusa(&recusada).contains("arquivadas"), "{}", mensagem_da_recusa(&recusada));

    // O ambiente sem tarefa sai: pela resposta, na hora, e o evento que chega depois avisa quem o tem aberto.
    let vazio = api.criar_ambiente(credencial, &ambiente_chamado(&"a".repeat(limites::NOME_AMBIENTE))).expect("nome no limite");
    mesa.receber_ate(
        &aparelho,
        "segundo ambiente",
        |evento| matches!(evento, Evento::AmbienteSalvo { ambiente } if ambiente.id == vazio.id),
    );
    assert_eq!(mesa.quadro.ambientes(), [loja.clone(), vazio.clone()]);
    api.apagar_ambiente(credencial, &vazio.id).expect("apagar o ambiente vazio");
    mesa.quadro.tirar_ambiente(&vazio.id);
    assert_eq!(mesa.quadro.ambientes(), std::slice::from_ref(&loja));
    mesa.receber_ate(&aparelho, "ambiente apagado", |evento| matches!(evento, Evento::AmbienteApagado { .. }));
    let apagado = (Evento::AmbienteApagado { ambiente_id: vazio.id.clone() }, EfeitoNoQuadro::AmbienteApagado(vazio.id.clone()));
    assert_eq!(mesa.passos.last(), Some(&apagado));
    assert_eq!(mesa.quadro.ambientes(), std::slice::from_ref(&loja));
    assert_eq!(api.apagar_ambiente(credencial, &vazio.id), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.listar_tarefas(credencial, &vazio.id, false), Err(recusa(404, "nao_encontrado")));

    // A foto buscada de novo diz o mesmo que as respostas e o fluxo deixaram no quadro.
    let antes = mesa.quadro.ambientes().to_vec();
    assert!(mesa.fotografar(&aparelho));
    assert_eq!(mesa.quadro.ambientes(), antes);
    assert_eq!(antes, vec![loja]);
}

#[test]
fn tarefa_criada_editada_movida_e_arquivada_pelo_cliente() {
    use ColunaDaTarefa::{Backlog, Falhou, Pronta, Rodando};

    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let outro_bot = aparelho.criar_bot("Revisor");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let templates = api.listar_templates(credencial).expect("templates").templates;
    assert_eq!(templates.len(), 3, "os três templates de fábrica");
    assert_eq!(api.listar_templates(&aparelho.token_errado()), Err(ErroApi::NaoAutenticado));
    let mut mesa = Mesa::aberta(&aparelho);
    assert_eq!(mesa.quadro.templates(), templates);

    // Criar pelo formulário: o título vai aparado, a descrição como foi digitada, e a tarefa nasce no Backlog.
    let campos = CamposTarefa {
        titulo: "  Fazer o site  ".into(),
        descricao: " com calma ".into(),
        bot_id: bot.id.clone(),
        ..CamposTarefa::default()
    };
    let entrada = validar_tarefa(&campos).expect("formulário válido");
    let criada = api.criar_tarefa(credencial, &ambiente.id, &entrada).expect("criar tarefa");
    assert_eq!((criada.titulo.as_str(), criada.descricao.as_str(), criada.prioridade), ("Fazer o site", " com calma ", 1));
    assert_eq!(
        (criada.ambiente_id.as_str(), criada.bot_id.as_str(), criada.template_id.as_deref()),
        (ambiente.id.as_str(), bot.id.as_str(), None)
    );
    assert_eq!(
        (criada.coluna, criada.tentativas, criada.desfecho.as_deref(), criada.pronta_em, criada.arquivada_em),
        (Backlog, 0, None, None, None)
    );
    // A resposta entra com a revisão zero, e o evento do mesmo pedido, que chega depois, diz o mesmo.
    assert!(mesa.quadro.aplicar_resposta_da_tarefa(criada.clone(), mesa.quadro.revisao_da_tarefa(&criada.id)));
    mesa.receber_ate_a_coluna(&aparelho, &criada.id, Backlog);
    assert_eq!(mesa.passos_da_tarefa(&criada.id), [(Backlog, 0, EfeitoNoQuadro::Mudou)]);
    assert_eq!(mesa.quadro.tarefa(&criada.id), Some(&criada));
    assert_eq!(api.obter_tarefa(credencial, &criada.id), Ok(criada.clone()));
    assert_eq!(api.listar_tarefas(credencial, &ambiente.id, false).expect("tarefas").tarefas, vec![criada.clone()]);

    // Editar pelo formulário: só o que mudou vai ao servidor. Antes da primeira tentativa, o bot ainda troca.
    let mut campos = campos_da_tarefa(&criada);
    assert_eq!(edicao_da_tarefa(&criada, &validar_tarefa(&campos).expect("válido")), None, "sem mudança, não há pedido");
    campos.titulo = "Refazer o site".into();
    campos.prioridade = 3;
    campos.bot_id = outro_bot.id.clone();
    campos.template_id = Some(templates[0].id.clone());
    let edicao = edicao_da_tarefa(&criada, &validar_tarefa(&campos).expect("válido")).expect("há o que editar");
    let esperada = TarefaEdicao {
        titulo: Some("Refazer o site".into()),
        descricao: None,
        prioridade: Some(3),
        bot_id: Some(outro_bot.id.clone()),
        template_id: Some(Some(templates[0].id.clone())),
    };
    assert_eq!(edicao, esperada);
    let editada = api.editar_tarefa(credencial, &criada.id, &edicao).expect("editar");
    assert_eq!((editada.titulo.as_str(), editada.descricao.as_str(), editada.prioridade), ("Refazer o site", " com calma ", 3));
    assert_eq!(
        (editada.bot_id.as_str(), editada.template_id.as_deref(), editada.coluna),
        (outro_bot.id.as_str(), Some(templates[0].id.as_str()), Backlog)
    );
    // Tirar o template é mandar nulo, que é diferente de não mandar.
    let sem_o_template = TarefaEdicao { template_id: Some(None), ..EDICAO_VAZIA };
    let sem_template = api.editar_tarefa(credencial, &criada.id, &sem_o_template).expect("tirar o template");
    assert_eq!((sem_template.template_id.as_deref(), sem_template.titulo.as_str()), (None, "Refazer o site"));

    // O que o servidor não aceita.
    let outro_titulo = TarefaEdicao { titulo: Some("Outro".into()), ..EDICAO_VAZIA };
    let titulo_longo = TarefaEdicao { titulo: Some("a".repeat(limites::TITULO_TAREFA + 1)), ..EDICAO_VAZIA };
    let de_bot_nenhum = TarefaEdicao { bot_id: Some(ID_QUE_NAO_EXISTE.into()), ..EDICAO_VAZIA };
    for invalida in [&EDICAO_VAZIA, &titulo_longo, &de_bot_nenhum] {
        assert_eq!(api.editar_tarefa(credencial, &criada.id, invalida), Err(recusa(400, "dados_invalidos")), "{invalida:?}");
    }
    let sem_bot = TarefaEntrada { bot_id: ID_QUE_NAO_EXISTE.into(), ..entrada.clone() };
    assert_eq!(api.criar_tarefa(credencial, &ambiente.id, &sem_bot), Err(recusa(400, "dados_invalidos")));
    assert_eq!(api.criar_tarefa(credencial, ID_QUE_NAO_EXISTE, &entrada), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.obter_tarefa(credencial, ID_QUE_NAO_EXISTE), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.editar_tarefa(credencial, ID_QUE_NAO_EXISTE, &outro_titulo), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.mover_tarefa(credencial, ID_QUE_NAO_EXISTE, PARA_A_FILA), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.arquivar_tarefa(credencial, ID_QUE_NAO_EXISTE), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.listar_tarefas(credencial, ID_QUE_NAO_EXISTE, true), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.criar_tarefa(credencial, "id-que-nao-e-id", &entrada), Err(ErroApi::IdInvalido));
    assert_eq!(api.mover_tarefa(credencial, "id-que-nao-e-id", PARA_A_FILA), Err(ErroApi::IdInvalido));
    let token_errado = aparelho.token_errado();
    assert_eq!(api.criar_tarefa(&token_errado, &ambiente.id, &entrada), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.listar_tarefas(&token_errado, &ambiente.id, false), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.obter_tarefa(&token_errado, &criada.id), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.editar_tarefa(&token_errado, &criada.id, &outro_titulo), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.mover_tarefa(&token_errado, &criada.id, PARA_A_FILA), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.arquivar_tarefa(&token_errado, &criada.id), Err(ErroApi::NaoAutenticado));

    // Uma tarefa longa entra na fila e, com o bot e o ambiente livres, já volta rodando.
    let longa = api.criar_tarefa(credencial, &ambiente.id, &tarefa_de(&bot, "Tarefa longa", &descricao_longa())).expect("criar a longa");
    let rodando = api.mover_tarefa(credencial, &longa.id, PARA_A_FILA).expect("pôr na fila");
    assert_eq!((rodando.coluna, rodando.tentativas, rodando.pronta_em.is_some()), (Rodando, 1, true));
    // Rodando, ela não se edita, não se move e não se arquiva.
    let recusadas = [
        api.editar_tarefa(credencial, &longa.id, &outro_titulo),
        api.mover_tarefa(credencial, &longa.id, PARA_O_BACKLOG),
        api.arquivar_tarefa(credencial, &longa.id),
    ];
    for recusada in recusadas {
        assert_eq!(recusada, Err(recusa(409, "tarefa_rodando")));
    }
    // O ambiente roda uma tarefa de cada vez: a outra, de outro bot, espera em Pronta.
    let na_fila = api.mover_tarefa(credencial, &criada.id, PARA_A_FILA).expect("pôr a outra na fila");
    assert_eq!((na_fila.coluna, na_fila.tentativas, na_fila.pronta_em.is_some()), (Pronta, 0, true));
    // Da Pronta não se arquiva, e mover para onde ela já está é aceito sem mudar nada.
    assert_eq!(api.arquivar_tarefa(credencial, &criada.id), Err(recusa(409, "movimento_invalido")));
    assert_eq!(api.mover_tarefa(credencial, &criada.id, PARA_A_FILA), Ok(na_fila.clone()));
    let tirada = api.mover_tarefa(credencial, &criada.id, PARA_O_BACKLOG).expect("tirar da fila");
    assert_eq!(tirada.coluna, Backlog);

    // Parada, a longa cai em Falhou. O fluxo contou cada passagem dela ao quadro.
    api.parar_tarefa(credencial, &longa.id, rodando.tentativas).expect("parar a longa");
    mesa.receber_ate_a_coluna(&aparelho, &longa.id, Falhou);
    let falhou = mesa.quadro.tarefa(&longa.id).cloned().expect("a longa no quadro");
    assert_eq!((falhou.desfecho.as_deref(), falhou.tentativas), (Some("parada"), 1));
    let passos = [
        (Backlog, 0, EfeitoNoQuadro::Mudou),
        (Pronta, 0, mudou_de_coluna(&longa)),
        (Rodando, 1, mudou_de_coluna(&longa)),
        (Falhou, 1, mudou_de_coluna(&longa)),
    ];
    assert_eq!(mesa.passos_da_tarefa(&longa.id), passos);

    // Depois da primeira tentativa o bot não troca mais, e o formulário nem manda o campo.
    let de_outro_bot = TarefaEdicao { bot_id: Some(outro_bot.id.clone()), ..EDICAO_VAZIA };
    let recusada = api.editar_tarefa(credencial, &longa.id, &de_outro_bot).expect_err("o bot de uma tarefa que já rodou");
    assert_eq!(recusada, recusa(409, "tarefa_ja_rodou"));
    assert_eq!(mensagem_da_recusa(&recusada), "O bot de uma tarefa que já rodou não muda.");
    let mut campos = campos_da_tarefa(&falhou);
    campos.bot_id = outro_bot.id.clone();
    campos.descricao = String::new();
    let edicao = edicao_da_tarefa(&falhou, &validar_tarefa(&campos).expect("válido")).expect("a descrição mudou");
    assert_eq!(edicao, TarefaEdicao { descricao: Some(String::new()), ..EDICAO_VAZIA });
    let curta = api.editar_tarefa(credencial, &longa.id, &edicao).expect("editar a que falhou");
    assert_eq!((curta.descricao.as_str(), curta.bot_id.as_str(), curta.coluna), ("", bot.id.as_str(), Falhou));

    // De Falhou ela volta ao Backlog, e de lá se arquiva: a coluna não muda, e ela não tem mais ação.
    assert_eq!(mesa.quadro.acoes(&curta), [Acao::MandarDeNovo, Acao::VoltarAoBacklog, Acao::Editar, Acao::Arquivar]);
    let para_o_backlog = Acao::VoltarAoBacklog.movimento().expect("é um movimento");
    assert_eq!(api.mover_tarefa(credencial, &longa.id, para_o_backlog).expect("voltar ao backlog").coluna, Backlog);
    let arquivada = api.arquivar_tarefa(credencial, &longa.id).expect("arquivar");
    assert_eq!((arquivada.coluna, arquivada.arquivada_em.is_some()), (Backlog, true));
    assert!(mesa.quadro.acoes(&arquivada).is_empty());
    // Arquivar de novo é aceito sem mudar nada, e a arquivada não anda mais.
    assert_eq!(api.arquivar_tarefa(credencial, &longa.id), Ok(arquivada.clone()));
    let recusada = api.mover_tarefa(credencial, &longa.id, PARA_A_FILA).expect_err("mover a arquivada");
    assert_eq!(recusada, recusa(409, "movimento_invalido"));
    assert_eq!(mensagem_da_recusa(&recusada), "A tarefa já saiu dessa coluna.");

    // A arquivada some da lista do quadro e aparece na que pede as arquivadas.
    let por_id = |mut tarefas: Vec<Tarefa>| {
        tarefas.sort_by(|uma, outra| uma.id.cmp(&outra.id));
        tarefas
    };
    assert_eq!(api.listar_tarefas(credencial, &ambiente.id, false).expect("tarefas").tarefas, vec![tirada.clone()]);
    let com_arquivadas = api.listar_tarefas(credencial, &ambiente.id, true).expect("com as arquivadas").tarefas;
    assert_eq!(por_id(com_arquivadas), por_id(vec![tirada.clone(), arquivada.clone()]));
    assert_eq!(api.obter_tarefa(credencial, &longa.id), Ok(arquivada.clone()));

    // No quadro, o evento da arquivação tira a tarefa, e o que fica é o que o servidor lista.
    mesa.receber_ate(
        &aparelho,
        "tarefa arquivada",
        |evento| matches!(evento, Evento::TarefaSalva { tarefa } if tarefa.id == longa.id && tarefa.arquivada_em.is_some()),
    );
    assert_eq!(mesa.passos.last(), Some(&(Evento::TarefaSalva { tarefa: arquivada }, EfeitoNoQuadro::Mudou)));
    assert_eq!(mesa.quadro.tarefa(&longa.id), None);
    assert_eq!(mesa.quadro.da_coluna(&ambiente.id, Backlog), [&tirada]);
    assert_eq!(mesa.quadro.resumo_do_ambiente(&ambiente.id, &mesa.aprovacoes), ResumoDoAmbiente::default());
}

/// A tarefa aberta na tela: a conversa dela, alimentada pelo fluxo.
struct TarefaAberta {
    id: String,
    conversa: Conversa,
    /// Quantas vezes um evento mandou buscar a página de novo.
    recargas: usize,
}

/// Recebe do fluxo até o evento que satisfaz a condição, aplicando cada um ao quadro e à conversa
/// da tarefa aberta. Quando a conversa pede, a página é buscada de novo, como a janela faz.
fn receber_na_tarefa(mesa: &mut Mesa, aberta: &mut TarefaAberta, aparelho: &Aparelho, o_que: &str, condicao: impl Fn(&Evento) -> bool) {
    esperar(&aparelho.sinais, o_que, |sinal| {
        let Sinal::Evento(evento) = sinal else { return None };
        mesa.aplicar(evento);
        if aberta.conversa.aplicar_da_tarefa(&aberta.id, evento) == Efeito::Recarregar {
            let pagina = aparelho.api.listar_mensagens_da_tarefa(&aparelho.credencial, &aberta.id).expect("página da tarefa");
            aberta.conversa.aplicar_pagina_recente(pagina.mensagens, pagina.tem_mais);
            aberta.recargas += 1;
        }
        condicao(evento).then_some(())
    });
}

#[test]
fn conversa_e_passagens_da_tarefa_pelo_cliente() {
    use ColunaDaTarefa::{Backlog, Concluida, Pronta, Rodando};

    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let tarefa = api.criar_tarefa(credencial, &ambiente.id, &tarefa_de(&bot, "!comando echo oi", "")).expect("criar tarefa");
    let mut mesa = Mesa::aberta(&aparelho);

    // A tarefa aberta antes de rodar: nenhuma mensagem, e só a passagem da criação.
    let vazia = api.listar_mensagens_da_tarefa(credencial, &tarefa.id).expect("página vazia");
    assert!(vazia.mensagens.is_empty() && !vazia.tem_mais);
    let mut aberta = TarefaAberta { id: tarefa.id.clone(), conversa: Conversa::default(), recargas: 0 };
    aberta.conversa.aplicar_pagina_recente(vazia.mensagens, vazia.tem_mais);
    let passagens = api.listar_passagens(credencial, &tarefa.id).expect("passagens").passagens;
    assert_eq!(caminho(&passagens), [(1, None, Backlog, "criada", false)]);

    // Na fila, ela roda e para no pedido de aprovação. O começo da tentativa traz duas mensagens
    // que a conversa não tinha, e a página é buscada uma vez: o pedido e a resposta ainda vazia.
    assert_eq!(api.mover_tarefa(credencial, &tarefa.id, PARA_A_FILA).expect("pôr na fila").coluna, Rodando);
    receber_na_tarefa(&mut mesa, &mut aberta, &aparelho, "pedido de aprovação", |evento| {
        matches!(evento, Evento::AprovacaoPedida { .. })
    });
    assert_eq!(aberta.recargas, 1);
    let vistas: Vec<_> = aberta.conversa.mensagens.iter().map(|mensagem| (mensagem.papel, mensagem.texto.as_str())).collect();
    assert_eq!(vistas, [(MensagemPapel::Usuario, "!comando echo oi"), (MensagemPapel::Bot, "")]);
    assert_eq!(aberta.conversa.mensagens[1].estado, MensagemEstado::EmAndamento);

    // O pedido é da tarefa: vira cartão na conversa dela, e não na do bot que a executa.
    let pedidas: Vec<Aprovacao> = mesa.aprovacoes.da_tarefa(&tarefa.id).into_iter().cloned().collect();
    assert_eq!(pedidas.len(), 1);
    let pedida = &pedidas[0];
    assert_eq!(
        (pedida.tarefa_id.as_deref(), pedida.mensagem_id.as_str(), pedida.estado),
        (Some(tarefa.id.as_str()), aberta.conversa.mensagens[1].id.as_str(), AprovacaoEstado::Pendente)
    );
    assert!(mesa.aprovacoes.da_conversa_do_bot(&bot.id).is_empty());
    assert!(mesa.aprovacoes.tarefa_tem_pendente(&tarefa.id));
    assert_eq!(mesa.aprovacoes.pendente_em_tarefa_do_bot(&bot.id), Some(pedida));
    let itens = intercalar(&aberta.conversa.mensagens, &mesa.aprovacoes.da_tarefa(&tarefa.id));
    assert_eq!((itens.len(), itens.last()), (3, Some(&Item::Aprovacao(pedida))));
    // O ambiente dela aparece na lateral esperando a pessoa.
    let resumo = mesa.quadro.resumo_do_ambiente(&ambiente.id, &mesa.aprovacoes);
    assert_eq!(resumo, ResumoDoAmbiente { espera_aprovacao: true, rodando: 1, na_fila: 0 });
    assert_eq!(resumo.rotulo().as_deref(), Some("aguardando aprovação"));

    // Aprovado, a resposta chega trecho por trecho pelo fluxo: antes do fim do turno, a conversa já a tem inteira.
    let aprovada = api.decidir_aprovacao(credencial, &pedida.id, &APROVAR).expect("aprovar o pedido da tarefa");
    mesa.aprovacoes.aplicar_decisao(aprovada.clone());
    receber_na_tarefa(
        &mut mesa,
        &mut aberta,
        &aparelho,
        "último trecho da resposta",
        |evento| matches!(evento, Evento::TarefaTexto { trecho, .. } if trecho == "oi"),
    );
    let resposta = &aberta.conversa.mensagens[1];
    assert_eq!((resposta.texto.as_str(), resposta.estado), ("Comando permitido: echo oi", MensagemEstado::EmAndamento));
    receber_na_tarefa(
        &mut mesa,
        &mut aberta,
        &aparelho,
        "tarefa concluída",
        |evento| matches!(evento, Evento::TarefaSalva { tarefa } if tarefa.coluna == Concluida),
    );
    assert_eq!(aberta.recargas, 1, "depois da primeira página, os eventos bastam");
    assert!(!mesa.aprovacoes.tarefa_tem_pendente(&tarefa.id));
    assert_eq!(mesa.aprovacoes.pendente_em_tarefa_do_bot(&bot.id), None);
    assert_eq!(mesa.aprovacoes.da_tarefa(&tarefa.id), [&aprovada]);
    assert_eq!(mesa.quadro.resumo_do_ambiente(&ambiente.id, &mesa.aprovacoes), ResumoDoAmbiente::default());

    // A página buscada no fim é a conversa que os eventos montaram, com o pedido resolvido junto.
    let pagina = api.listar_mensagens_da_tarefa(credencial, &tarefa.id).expect("página da tarefa");
    assert_eq!(aberta.conversa.mensagens, pagina.mensagens);
    assert!(!pagina.tem_mais);
    assert_eq!(pagina.aprovacoes, Some(vec![aprovada.clone()]));
    let (pedido, resposta) = (&pagina.mensagens[0], &pagina.mensagens[1]);
    assert_eq!((resposta.texto.as_str(), resposta.estado), ("Comando permitido: echo oi", MensagemEstado::Completa));
    assert_eq!((pedido.tarefa_id.as_deref(), resposta.tarefa_id.as_deref()), (Some(tarefa.id.as_str()), Some(tarefa.id.as_str())));
    // As mensagens da tarefa não são da conversa do bot.
    assert!(api.listar_mensagens(credencial, &bot.id).expect("conversa do bot").mensagens.is_empty());

    // A página anterior a uma mensagem da tarefa, pelo `seq` dela, como na conversa de um bot.
    let anterior = api.listar_mensagens_anteriores_da_tarefa(credencial, &tarefa.id, resposta.seq).expect("página anterior");
    assert_eq!((&anterior.mensagens, anterior.tem_mais), (&vec![pedido.clone()], false));
    assert_eq!(anterior.aprovacoes, Some(Vec::new()), "o pedido é da resposta, que não está nesta página");
    let mut so_o_fim = Conversa { mensagens: vec![resposta.clone()], tem_mais: true };
    assert!(so_o_fim.aplicar_pagina_anterior(resposta.seq, anterior.mensagens, anterior.tem_mais));
    assert_eq!((&so_o_fim.mensagens, so_o_fim.cursor_das_anteriores()), (&pagina.mensagens, None));
    let antes_de_tudo = api.listar_mensagens_anteriores_da_tarefa(credencial, &tarefa.id, pedido.seq).expect("página vazia");
    assert!(antes_de_tudo.mensagens.is_empty() && !antes_de_tudo.tem_mais);
    assert_eq!(api.listar_mensagens_anteriores_da_tarefa(credencial, &tarefa.id, 0), Err(recusa(400, "dados_invalidos")));

    // As passagens, na ordem, com a causa de cada uma; as do turno levam a resposta dele.
    let passagens = api.listar_passagens(credencial, &tarefa.id).expect("passagens").passagens;
    let esperado = [
        (1, None, Backlog, "criada", false),
        (2, Some(Backlog), Pronta, "pessoa", false),
        (3, Some(Pronta), Rodando, "fila", true),
        (4, Some(Rodando), Concluida, "turno_completo", true),
    ];
    assert_eq!(caminho(&passagens), esperado);
    assert!(passagens.iter().all(|passagem| passagem.tarefa_id == tarefa.id));
    assert_eq!(
        (passagens[2].mensagem_id.as_deref(), passagens[3].mensagem_id.as_deref()),
        (Some(resposta.id.as_str()), Some(resposta.id.as_str()))
    );
    let causas: Vec<_> = passagens.iter().map(|passagem| rotulo_da_causa(&passagem.causa)).collect();
    assert_eq!(causas, ["criada", "movida pela pessoa", "chamada pela fila", "o bot terminou"]);

    // As recusas das três leituras.
    assert_eq!(api.listar_passagens(credencial, ID_QUE_NAO_EXISTE), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.listar_mensagens_da_tarefa(credencial, ID_QUE_NAO_EXISTE), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.listar_mensagens_anteriores_da_tarefa(credencial, ID_QUE_NAO_EXISTE, 3), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.listar_passagens(credencial, "id-que-nao-e-id"), Err(ErroApi::IdInvalido));
    assert_eq!(api.listar_mensagens_da_tarefa(credencial, "id-que-nao-e-id"), Err(ErroApi::IdInvalido));
    let token_errado = aparelho.token_errado();
    assert_eq!(api.listar_passagens(&token_errado, &tarefa.id), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.listar_mensagens_da_tarefa(&token_errado, &tarefa.id), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.listar_mensagens_anteriores_da_tarefa(&token_errado, &tarefa.id, 3), Err(ErroApi::NaoAutenticado));
}

#[test]
fn parar_a_tentativa_vista_em_outro_aparelho_nao_para_a_seguinte() {
    let servidor = ServidorDeTeste::subir();
    let primeiro = Aparelho::parear(&servidor);
    let segundo = Aparelho::parear(&servidor);
    let (api, credencial) = (&primeiro.api, &primeiro.credencial);
    let bot = primeiro.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let entrada = tarefa_de(&bot, "Duas tentativas", "!demora aguarde");
    let tarefa = api.criar_tarefa(credencial, &ambiente.id, &entrada).expect("criar tarefa");
    let mut mesa = Mesa::aberta(&primeiro);
    let primeira = api.mover_tarefa(credencial, &tarefa.id, PARA_A_FILA).expect("pôr na fila");
    let vista = segundo.api.obter_tarefa(&segundo.credencial, &tarefa.id).expect("ler a primeira tentativa");
    assert_eq!(vista.tentativas, 1);
    api.parar_tarefa(credencial, &tarefa.id, primeira.tentativas).expect("parar a primeira");
    mesa.receber_ate_a_coluna(&primeiro, &tarefa.id, ColunaDaTarefa::Falhou);

    let atual = api.mover_tarefa(credencial, &tarefa.id, PARA_A_FILA).expect("tentar de novo");
    assert_eq!((atual.coluna, atual.tentativas), (ColunaDaTarefa::Rodando, 2));
    let atrasada = segundo.api.parar_tarefa(&segundo.credencial, &vista.id, vista.tentativas);
    assert_eq!(atrasada, Err(recusa(409, "tentativa_desatualizada")));
    assert_eq!(api.obter_tarefa(credencial, &tarefa.id), Ok(atual.clone()));
    api.parar_tarefa(credencial, &tarefa.id, atual.tentativas).expect("parar a atual");
    mesa.receber_ate_a_coluna(&primeiro, &tarefa.id, ColunaDaTarefa::Falhou);
    let parada = api.obter_tarefa(credencial, &tarefa.id).expect("ler a tarefa parada");
    assert_eq!((parada.tentativas, parada.desfecho.as_deref()), (2, Some("parada")));
}

#[test]
fn parar_tarefa_pelo_cliente() {
    use ColunaDaTarefa::{Backlog, Concluida, Falhou, Pronta, Rodando};

    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let tarefa = api.criar_tarefa(credencial, &ambiente.id, &tarefa_de(&bot, "Tarefa longa", &descricao_longa())).expect("criar tarefa");
    let mut mesa = Mesa::aberta(&aparelho);

    // Sem turno, não há o que parar.
    assert_eq!(api.parar_tarefa(credencial, &tarefa.id, 1), Err(recusa(409, "sem_turno_ativo")));
    assert_eq!(api.parar_tarefa(credencial, ID_QUE_NAO_EXISTE, 1), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.parar_tarefa(credencial, "id-que-nao-e-id", 1), Err(ErroApi::IdInvalido));
    assert_eq!(api.parar_tarefa(&aparelho.token_errado(), &tarefa.id, 1), Err(ErroApi::NaoAutenticado));

    // O botão do cartão no Backlog põe na fila, e a tarefa roda.
    let do_cartao = mesa.quadro.acoes(&tarefa).first().copied().expect("a ação do cartão");
    assert_eq!((do_cartao, do_cartao.movimento()), (Acao::PorNaFila, Some(PARA_A_FILA)));
    assert_eq!(api.mover_tarefa(credencial, &tarefa.id, PARA_A_FILA).expect("pôr na fila").coluna, Rodando);
    mesa.receber_ate(
        &aparelho,
        "primeiro trecho da tarefa",
        |evento| matches!(evento, Evento::TarefaTexto { tarefa_id, .. } if tarefa_id == &tarefa.id),
    );
    let rodando = mesa.quadro.tarefa(&tarefa.id).cloned().expect("a tarefa no quadro");
    assert_eq!((rodando.coluna, mesa.quadro.acoes(&rodando)), (Rodando, vec![Acao::Parar]));
    assert_eq!(mesa.quadro.resumo_do_ambiente(&ambiente.id, &mesa.aprovacoes).rotulo().as_deref(), Some("1 rodando"));
    // A primeira tentativa ainda roda: a conta só soma o que já acabou, e a tela não mostra zero.
    assert_eq!(conta_da_tarefa(&rodando), Some(vec!["1 tentativa".to_owned(), NADA_MEDIDO.to_owned()]));

    // O "Parar" da tarefa: o aceite marca que ela está parando, e quem a leva a Falhou é o fim do turno.
    assert!(mesa.quadro.comecar(&tarefa.id));
    api.parar_tarefa(credencial, &tarefa.id, rodando.tentativas).expect("parar a tarefa");
    mesa.quadro.terminar(&tarefa.id);
    mesa.quadro.marcar_parando(&tarefa.id, rodando.tentativas);
    assert!(mesa.quadro.parando(&tarefa.id) && !mesa.quadro.em_curso(&tarefa.id));
    mesa.receber_ate_a_coluna(&aparelho, &tarefa.id, Falhou);
    assert_eq!(mesa.passos.last().map(|(_, efeito)| efeito.clone()), Some(mudou_de_coluna(&tarefa)));
    assert!(!mesa.quadro.parando(&tarefa.id));
    let parada = mesa.quadro.tarefa(&tarefa.id).cloned().expect("a tarefa no quadro");
    assert_eq!((parada.desfecho.as_deref().map(rotulo_do_desfecho_da_tarefa), parada.tentativas), (Some("parada"), 1));
    assert_eq!(api.obter_tarefa(credencial, &tarefa.id), Ok(parada.clone()));
    // A conta da tentativa parada chegou pelo evento: a duração, que é do servidor, e nada do
    // motor, que não informa gasto no turno parado. A tela diz isso, e não zero.
    assert_eq!(informado(&parada), (None, None, None));
    assert_eq!(conta_sem_a_duracao(&parada), ["1 tentativa", "custo e tokens: o motor não informou"]);

    // Da resposta ficou o que já tinha chegado, e só isso.
    let pagina = api.listar_mensagens_da_tarefa(credencial, &tarefa.id).expect("mensagens da tarefa");
    let (pedido, resposta) = (&pagina.mensagens[0], &pagina.mensagens[1]);
    assert_eq!(pedido.texto, format!("Tarefa longa\n\n{}", descricao_longa()));
    let inteira = format!("Você disse: {}", pedido.texto);
    assert_eq!(resposta.estado, MensagemEstado::Parada);
    assert!(
        !resposta.texto.is_empty() && resposta.texto.len() < inteira.len() && inteira.starts_with(&resposta.texto),
        "{:?}",
        resposta.texto
    );
    let passagens = api.listar_passagens(credencial, &tarefa.id).expect("passagens").passagens;
    assert_eq!(caminho(&passagens).last(), Some(&(4, Some(Rodando), Falhou, "turno_parado", true)));
    // Parada, a tentativa acabou: não há mais o que parar.
    assert_eq!(api.parar_tarefa(credencial, &tarefa.id, rodando.tentativas), Err(recusa(409, "sem_turno_ativo")));

    // "Mandar de novo", agora com um pedido curto: a mesma tarefa roda outra vez, na segunda tentativa.
    let encurtar = TarefaEdicao { descricao: Some(String::new()), ..EDICAO_VAZIA };
    let curta = api.editar_tarefa(credencial, &tarefa.id, &encurtar).expect("encurtar a tarefa");
    let do_cartao = mesa.quadro.acoes(&curta).first().copied().expect("a ação do cartão");
    assert_eq!(do_cartao, Acao::MandarDeNovo);
    let de_novo = api.mover_tarefa(credencial, &tarefa.id, do_cartao.movimento().expect("é um movimento")).expect("mandar de novo");
    assert_eq!((de_novo.coluna, de_novo.tentativas, de_novo.desfecho.as_deref()), (Rodando, 2, None));
    mesa.receber_ate_a_coluna(&aparelho, &tarefa.id, Concluida);
    // O que o fluxo contou da tarefa, do começo ao fim: a volta à fila ainda traz uma tentativa, e a segunda rodada, duas.
    let contado: Vec<_> = mesa.passos_da_tarefa(&tarefa.id).into_iter().map(|(coluna, tentativas, _)| (coluna, tentativas)).collect();
    let esperado = [(Backlog, 0), (Pronta, 0), (Rodando, 1), (Falhou, 1), (Falhou, 1), (Pronta, 1), (Rodando, 2), (Concluida, 2)];
    assert_eq!(contado, esperado);
    let concluida = api.obter_tarefa(credencial, &tarefa.id).expect("a tarefa concluída");
    assert_eq!((concluida.coluna, concluida.desfecho.as_deref(), concluida.tentativas), (Concluida, Some("completa"), 2));
    // A conta das duas tentativas: a parada não informa uso, a completa informa o do motor simulado, e a
    // duração das duas é o servidor que mede e soma.
    assert_eq!(informado(&concluida), informado_em(1));
    assert!(concluida.gasto.duracao_ms > parada.gasto.duracao_ms, "{:?} depois de {:?}", concluida.gasto, parada.gasto);
    let na_tela = ["2 tentativas", "custo informado pelo motor: US$ 0,0156", "tokens: 12 de entrada, 8 de saída"];
    assert_eq!(conta_sem_a_duracao(&concluida), na_tela);
    assert_eq!(mesa.quadro.tarefa(&tarefa.id), Some(&concluida));
    assert_eq!(mesa.quadro.acoes(&concluida), [Acao::Arquivar]);
    // A conversa da tarefa tem as duas tentativas, e o pedido da segunda avisa que é outra.
    let pagina = api.listar_mensagens_da_tarefa(credencial, &tarefa.id).expect("mensagens da tarefa");
    assert_eq!(pagina.mensagens.len(), 4);
    assert!(pagina.mensagens[2].texto.starts_with("Nova tentativa desta tarefa."), "{:?}", pagina.mensagens[2].texto);
    assert_eq!(pagina.mensagens[3].texto, format!("Você disse: {}", pagina.mensagens[2].texto));
}

#[test]
fn esteira_lida_e_retomada_pelo_cliente() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let mut quadro = Quadro::default();
    assert_eq!(quadro.andando(), None);

    // Ler: sem tarefa esperando na partida, a esteira anda.
    let no_pedido = quadro.revisao_da_esteira();
    let lida = api.esteira(credencial).expect("ler a esteira");
    assert_eq!(lida, Esteira { andando: true });
    assert!(quadro.aplicar_resposta_da_esteira(&lida, no_pedido));
    assert_eq!(quadro.andando(), Some(true));

    // Retomar com ela andando responde o mesmo.
    let no_pedido = quadro.revisao_da_esteira();
    let retomada = api.retomar_esteira(credencial).expect("retomar a esteira");
    assert_eq!(retomada, Esteira { andando: true });
    assert!(quadro.aplicar_resposta_da_esteira(&retomada, no_pedido));
    // Uma resposta pedida antes dessa, que chegasse agora, não entra.
    assert!(!quadro.aplicar_resposta_da_esteira(&Esteira { andando: false }, no_pedido));
    assert_eq!(quadro.andando(), Some(true));

    let token_errado = aparelho.token_errado();
    assert_eq!(api.esteira(&token_errado), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.retomar_esteira(&token_errado), Err(ErroApi::NaoAutenticado));

    // Retomar o que já andava não avisa ninguém: até o evento seguinte, o do bot criado agora, o
    // fluxo não trouxe `esteira_mudou`.
    let entrada = BotEntrada {
        perfil: None,
        nome: "Scout".into(),
        instrucoes: None,
        modelo: None,
        motor: None,
        esforco: None,
        acesso: None,
        cor: None,
    };
    api.criar_bot(credencial, &entrada).expect("criar bot");
    let mut antes_do_bot = Vec::new();
    esperar(&aparelho.sinais, "evento do bot salvo", |sinal| {
        let Sinal::Evento(evento) = sinal else { return None };
        antes_do_bot.push(evento.clone());
        matches!(evento, Evento::BotSalvo { .. }).then_some(())
    });
    assert!(!antes_do_bot.iter().any(|evento| matches!(evento, Evento::EsteiraMudou { .. })), "{antes_do_bot:?}");
}

/// O corpo que o servidor manda para o que não existe, rota ou id.
const NAO_ENCONTRADO: &str = r#"{"erro":"nao_encontrado"}"#;

/// Um servidor de mentira com dois ambientes, em que o primeiro foi apagado entre a lista de
/// ambientes e o pedido das tarefas dele. `com_templates` diz se a rota de templates responde.
fn servidor_com_ambiente_apagado_no_meio(com_templates: bool) -> ServidorFalso {
    ServidorFalso::subir(move |_, pedido| match pedido.linha.split(' ').nth(1).unwrap_or_default() {
        "/v1/ambientes" => RespostaFalsa::json(
            200,
            r#"{"ambientes":[{"id":"amb0000000000001","nome":"Apagado","criadoEm":1,"atualizadoEm":1},{"id":"amb0000000000002","nome":"Loja","criadoEm":2,"atualizadoEm":2}]}"#,
        ),
        "/v1/ambientes/amb0000000000001/tarefas" => RespostaFalsa::json(404, NAO_ENCONTRADO),
        "/v1/ambientes/amb0000000000002/tarefas" => RespostaFalsa::json(200, r#"{"tarefas":[]}"#),
        "/v1/templates" if com_templates => RespostaFalsa::json(200, r#"{"templates":[]}"#),
        "/v1/templates" => RespostaFalsa::json(404, NAO_ENCONTRADO),
        // Um servidor que tem o quadro mas é anterior às rotinas.
        "/v1/rotinas" => RespostaFalsa::json(404, NAO_ENCONTRADO),
        "/v1/esteira" => RespostaFalsa::json(200, r#"{"andando":false}"#),
        _ => RespostaFalsa::html(500),
    })
}

fn linhas_dos_pedidos(servidor: &ServidorFalso) -> Vec<String> {
    servidor.pedidos().into_iter().map(|pedido| pedido.linha).collect()
}

#[test]
fn foto_do_quadro_e_servidor_anterior() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");

    // O servidor de verdade, ainda sem ambiente: a foto traz os templates de fábrica e a esteira andando.
    let templates = api.listar_templates(credencial).expect("templates").templates;
    assert_eq!(templates.len(), 3);
    let esteira = Esteira { andando: true };
    let vazia = Foto::Pronta {
        ambientes: Vec::new(),
        tarefas: Vec::new(),
        templates: templates.clone(),
        rotinas: Some(Vec::new()),
        esteira: esteira.clone(),
    };
    assert_eq!(buscar_foto(api, credencial), Ok(vazia));

    // Com dois ambientes: as tarefas de todos, na ordem dos ambientes, sem a arquivada.
    let site = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let loja = api.criar_ambiente(credencial, &ambiente_chamado("Loja")).expect("criar ambiente");
    let da_loja = api.criar_tarefa(credencial, &loja.id, &tarefa_de(&bot, "Abrir a loja", "")).expect("criar tarefa");
    let do_site = api.criar_tarefa(credencial, &site.id, &tarefa_de(&bot, "Fazer o site", "")).expect("criar tarefa");
    let velha = api.criar_tarefa(credencial, &site.id, &tarefa_de(&bot, "Velha", "")).expect("criar tarefa");
    api.arquivar_tarefa(credencial, &velha.id).expect("arquivar");
    let foto = buscar_foto(api, credencial).expect("foto do quadro");
    let esperada = Foto::Pronta {
        ambientes: vec![site.clone(), loja.clone()],
        tarefas: vec![do_site.clone(), da_loja.clone()],
        templates: templates.clone(),
        rotinas: Some(Vec::new()),
        esteira,
    };
    assert_eq!(foto, esperada);
    let mut quadro = Quadro::default();
    assert_eq!(quadro.suporte(), Suporte::Desconhecido);
    assert!(quadro.aplicar_foto(foto, quadro.revisao()));
    assert_eq!((quadro.suporte(), quadro.andando()), (Suporte::Sim, Some(true)));
    assert_eq!(quadro.ambientes(), [site.clone(), loja.clone()]);
    assert_eq!(quadro.da_coluna(&site.id, ColunaDaTarefa::Backlog), [&do_site]);
    assert_eq!(quadro.da_coluna(&loja.id, ColunaDaTarefa::Backlog), [&da_loja]);
    assert_eq!(quadro.tarefa(&velha.id), None);
    // O token recusado é o erro de sempre, que desfaz o pareamento; não é servidor anterior.
    assert_eq!(buscar_foto(api, &aparelho.token_errado()), Err(ErroApi::NaoAutenticado));

    // Um servidor anterior à esteira não tem a rota de ambientes, e responde como a tudo o que não
    // conhece: 404 com `nao_encontrado`. A foto diz isso, sem pedir mais nada.
    let credencial_de = |falso: &ServidorFalso| Credencial { servidor: falso.base.clone(), token: "x".repeat(43) };
    let anterior = ServidorFalso::subir(|_, _| RespostaFalsa::json(404, NAO_ENCONTRADO));
    assert_eq!(buscar_foto(api, &credencial_de(&anterior)), Ok(Foto::ServidorAnterior));
    assert_eq!(linhas_dos_pedidos(&anterior), ["GET /v1/ambientes HTTP/1.1"]);
    assert!(quadro.aplicar_foto(Foto::ServidorAnterior, quadro.revisao()));
    assert_eq!(quadro.suporte(), Suporte::ServidorAnterior);

    // Um 404 sem o corpo do servidor veio de algo no caminho: é falha comum, não servidor anterior.
    let proxy = ServidorFalso::subir(|_, _| RespostaFalsa::html(404));
    assert_eq!(buscar_foto(api, &credencial_de(&proxy)), Err(ErroApi::NoCaminho { status: 404 }));
    // E o 404 do servidor por outro motivo também não.
    let outro_motivo = ServidorFalso::subir(|_, _| RespostaFalsa::json(404, r#"{"erro":"outro_motivo"}"#));
    assert_eq!(buscar_foto(api, &credencial_de(&outro_motivo)), Err(recusa(404, "outro_motivo")));

    // O ambiente apagado entre a lista e o pedido das tarefas dele fica fora da foto, que segue.
    let no_meio = servidor_com_ambiente_apagado_no_meio(true);
    let foto = buscar_foto(api, &credencial_de(&no_meio)).expect("foto sem o ambiente apagado");
    let Foto::Pronta { ambientes, tarefas, templates, rotinas, esteira } = foto else { panic!("a foto de um servidor com ambientes") };
    assert_eq!(ambientes.iter().map(|ambiente| ambiente.nome.as_str()).collect::<Vec<_>>(), ["Loja"]);
    assert!(tarefas.is_empty() && templates.is_empty());
    // O servidor anterior às rotinas tem o quadro: a foto segue, só sem elas.
    assert_eq!(rotinas, None);
    assert_eq!(esteira, Esteira { andando: false });
    // Um pedido depois do outro, e as tarefas sem as arquivadas.
    let pedidos = [
        "GET /v1/ambientes HTTP/1.1",
        "GET /v1/ambientes/amb0000000000001/tarefas HTTP/1.1",
        "GET /v1/ambientes/amb0000000000002/tarefas HTTP/1.1",
        "GET /v1/templates HTTP/1.1",
        "GET /v1/rotinas HTTP/1.1",
        "GET /v1/esteira HTTP/1.1",
    ];
    assert_eq!(linhas_dos_pedidos(&no_meio), pedidos);

    // Só a lista de ambientes diz que o servidor é anterior: a mesma resposta nos templates falha a foto inteira.
    let sem_templates = servidor_com_ambiente_apagado_no_meio(false);
    assert_eq!(buscar_foto(api, &credencial_de(&sem_templates)), Err(recusa(404, "nao_encontrado")));
}

/// O bot, o ambiente e uma tarefa curta no Backlog, com o quadro aberto e em dia com o fluxo.
fn quadro_com_uma_tarefa(aparelho: &Aparelho) -> (Mesa, Tarefa) {
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let tarefa = api.criar_tarefa(credencial, &ambiente.id, &tarefa_de(&bot, "Diga oi", "")).expect("criar tarefa");
    let mut mesa = Mesa::aberta(aparelho);
    // O evento da criação ainda estava no fluxo: aplicado agora, não cai no meio do pedido seguinte.
    mesa.receber_ate_a_coluna(aparelho, &tarefa.id, ColunaDaTarefa::Backlog);
    assert_eq!(mesa.quadro.tarefa(&tarefa.id), Some(&tarefa));
    (mesa, tarefa)
}

#[test]
fn resposta_de_mover_contra_evento_mais_novo() {
    use ColunaDaTarefa::{Backlog, Concluida, Pronta, Rodando};

    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let (mut mesa, tarefa) = quadro_com_uma_tarefa(&aparelho);

    // "Pôr na fila": o servidor responde depois de a fila andar, com a tarefa já rodando.
    let no_pedido = mesa.quadro.revisao_da_tarefa(&tarefa.id);
    assert!(mesa.quadro.comecar(&tarefa.id));
    let resposta = api.mover_tarefa(credencial, &tarefa.id, PARA_A_FILA).expect("pôr na fila");
    assert_eq!((resposta.coluna, resposta.tentativas), (Rodando, 1));

    // A resposta fica na mão enquanto o fluxo conta tudo, até o fim da tentativa.
    mesa.receber_ate_a_coluna(&aparelho, &tarefa.id, Concluida);
    let passos = [
        (Backlog, 0, EfeitoNoQuadro::Mudou),
        (Pronta, 0, mudou_de_coluna(&tarefa)),
        (Rodando, 1, mudou_de_coluna(&tarefa)),
        (Concluida, 1, mudou_de_coluna(&tarefa)),
    ];
    assert_eq!(mesa.passos_da_tarefa(&tarefa.id), passos);
    let concluida = mesa.quadro.tarefa(&tarefa.id).cloned().expect("a tarefa no quadro");

    // Aplicada só agora, com a revisão de antes do pedido, ela é mais velha que o quadro: descartada.
    assert!(!mesa.quadro.aplicar_resposta_da_tarefa(resposta, no_pedido));
    mesa.quadro.terminar(&tarefa.id);
    assert_eq!(mesa.quadro.tarefa(&tarefa.id), Some(&concluida));
    assert_eq!((concluida.coluna, concluida.desfecho.as_deref()), (Concluida, Some("completa")));
    assert_eq!(api.obter_tarefa(credencial, &tarefa.id), Ok(concluida));
}

#[test]
fn resposta_de_mover_antes_dos_eventos_do_proprio_pedido() {
    use ColunaDaTarefa::{Backlog, Concluida, Pronta, Rodando};

    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let (mut mesa, tarefa) = quadro_com_uma_tarefa(&aparelho);

    // A resposta de "Pôr na fila" entra antes de qualquer evento do pedido, com a tarefa já rodando.
    let no_pedido = mesa.quadro.revisao_da_tarefa(&tarefa.id);
    let resposta = api.mover_tarefa(credencial, &tarefa.id, PARA_A_FILA).expect("pôr na fila");
    assert_eq!((resposta.coluna, resposta.tentativas), (Rodando, 1));
    assert!(mesa.quadro.aplicar_resposta_da_tarefa(resposta, no_pedido));
    assert_eq!(mesa.coluna(&tarefa.id), Some(Rodando));

    // Os eventos do mesmo pedido chegam depois, a começar pela passagem por Pronta, que é mais
    // velha que a resposta. A cada evento aplicado, a coluna da tarefa no quadro.
    let mut colunas = vec![Rodando];
    esperar(&aparelho.sinais, "a tarefa concluída", |sinal| {
        let Sinal::Evento(evento) = sinal else { return None };
        mesa.aplicar(evento);
        let coluna = mesa.coluna(&tarefa.id).expect("a tarefa fica no quadro");
        colunas.push(coluna);
        (coluna == Concluida).then_some(())
    });
    assert!(!colunas.contains(&Pronta), "a tarefa não volta de Rodando para Pronta: {colunas:?}");
    colunas.dedup();
    assert_eq!(colunas, [Rodando, Concluida]);
    // O evento de Pronta foi pulado; o de Rodando repetiu a resposta; o do fim trocou a coluna.
    let passos = [
        (Backlog, 0, EfeitoNoQuadro::Mudou),
        (Pronta, 0, EfeitoNoQuadro::Nada),
        (Rodando, 1, EfeitoNoQuadro::Mudou),
        (Concluida, 1, mudou_de_coluna(&tarefa)),
    ];
    assert_eq!(mesa.passos_da_tarefa(&tarefa.id), passos);
    let concluida = api.obter_tarefa(credencial, &tarefa.id).expect("a tarefa concluída");
    assert_eq!((concluida.coluna, concluida.desfecho.as_deref(), concluida.tentativas), (Concluida, Some("completa"), 1));
    assert_eq!(mesa.quadro.tarefa(&tarefa.id), Some(&concluida));
}

#[test]
fn foto_atrasada_so_acrescenta() {
    let servidor = ServidorDeTeste::subir();
    let primeiro = Aparelho::parear(&servidor);
    let (api, credencial) = (&primeiro.api, &primeiro.credencial);
    let bot = primeiro.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let [mudada, arquivada, quieta] = ["Mudar", "Arquivar", "Ficar"]
        .map(|titulo| api.criar_tarefa(credencial, &ambiente.id, &tarefa_de(&bot, titulo, "")).expect("criar tarefa"));

    // Outro aparelho abre o app agora: o fluxo dele só traz o que acontecer daqui em diante.
    let segundo = Aparelho::parear(&servidor);
    let mut mesa = Mesa::default();
    let no_pedido = mesa.quadro.revisao();
    let foto = buscar_foto(&segundo.api, &segundo.credencial).expect("foto do quadro");
    let Foto::Pronta { tarefas: da_foto, .. } = &foto else { panic!("a foto de um servidor com ambientes") };
    assert_eq!(da_foto.len(), 3);

    // Enquanto a foto vinha, o primeiro aparelho mudou uma tarefa e arquivou outra, e o fluxo contou.
    let editada =
        api.editar_tarefa(credencial, &mudada.id, &TarefaEdicao { titulo: Some("Mudada".into()), ..EDICAO_VAZIA }).expect("editar");
    api.arquivar_tarefa(credencial, &arquivada.id).expect("arquivar");
    mesa.receber_ate(
        &segundo,
        "tarefa arquivada",
        |evento| matches!(evento, Evento::TarefaSalva { tarefa } if tarefa.id == arquivada.id && tarefa.arquivada_em.is_some()),
    );
    assert_eq!(mesa.quadro.tarefa(&mudada.id), Some(&editada));

    // A foto chega velha: só acrescenta o que o app não conhecia, e pede outra busca.
    assert!(!mesa.quadro.aplicar_foto(foto, no_pedido));
    assert_eq!(mesa.quadro.tarefa(&mudada.id), Some(&editada), "a mudada fica como o evento deixou");
    assert_eq!(mesa.quadro.tarefa(&arquivada.id), None, "a arquivada não volta");
    assert_eq!(mesa.quadro.tarefa(&quieta.id), Some(&quieta), "a que o app não conhecia entra");
    assert_eq!(mesa.quadro.ambientes(), std::slice::from_ref(&ambiente));
    assert_eq!(mesa.quadro.templates().len(), 3);
    assert_eq!((mesa.quadro.suporte(), mesa.quadro.andando()), (Suporte::Sim, None), "a esteira espera a foto em dia");

    // A busca refeita chega em dia e deixa o quadro como o servidor lista.
    assert!(mesa.fotografar(&segundo));
    assert_eq!(mesa.quadro.andando(), Some(true));
    let do_servidor = api.listar_tarefas(credencial, &ambiente.id, false).expect("tarefas").tarefas;
    assert_eq!(do_servidor.len(), 2);
    let no_quadro: Vec<Tarefa> = mesa.quadro.da_coluna(&ambiente.id, ColunaDaTarefa::Backlog).into_iter().cloned().collect();
    let por_id = |mut tarefas: Vec<Tarefa>| {
        tarefas.sort_by(|uma, outra| uma.id.cmp(&outra.id));
        tarefas
    };
    assert_eq!(por_id(no_quadro), por_id(do_servidor));
}

#[test]
fn templates_criados_editados_e_apagados_pelo_cliente() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let mut mesa = Mesa::aberta(&aparelho);
    let de_fabrica = mesa.quadro.templates().to_vec();
    assert_eq!(de_fabrica.len(), 3, "os três templates de fábrica");

    // Criar pelo formulário: o nome vai aparado, as instruções como foram digitadas, e a resposta
    // entra com a revisão zero de quem ainda não existia.
    let campos =
        CamposTemplate { nome: "  Revisor de texto  ".into(), instrucoes: " Leia com calma.\n".into(), ..CamposTemplate::default() };
    let entrada = validar_template(&campos).expect("válido");
    // A revisão sempre vai na criação, e o formulário novo nasce sem ela.
    assert_eq!(entrada.revisao, Some(RevisaoDeTemplate::Nenhuma));
    let revisor = api.criar_template(credencial, &entrada).expect("criar template");
    assert_eq!((revisor.nome.as_str(), revisor.instrucoes.as_str()), ("Revisor de texto", " Leia com calma.\n"));
    assert_eq!((revisor.revisao.as_str(), revisao_na_lista(&revisor)), ("nenhuma", None));
    assert!(mesa.quadro.aplicar_resposta_do_template(revisor.clone(), mesa.quadro.revisao_do_template(&revisor.id)));
    assert_eq!(mesa.quadro.templates().last(), Some(&revisor));
    // O evento do mesmo pedido chega depois e diz o mesmo.
    mesa.receber_ate(
        &aparelho,
        "template criado",
        |evento| matches!(evento, Evento::TemplateSalvo { template } if template.id == revisor.id),
    );
    assert_eq!(mesa.passos.last(), Some(&(Evento::TemplateSalvo { template: revisor.clone() }, EfeitoNoQuadro::Mudou)));
    assert_eq!(mesa.quadro.templates().len(), de_fabrica.len() + 1);
    assert_eq!(api.listar_templates(credencial).expect("templates").templates.last(), Some(&revisor));

    // Instruções vazias valem: o servidor guarda o texto vazio.
    let sem_instrucoes = api
        .criar_template(
            credencial,
            &TemplateEntrada { nome: "Vazio".into(), instrucoes: None, revisao: None, revisor_bot_id: None, revisor_template_id: None },
        )
        .expect("criar sem instruções");
    assert_eq!(sem_instrucoes.instrucoes, "");
    mesa.receber_ate(
        &aparelho,
        "template sem instruções",
        |evento| matches!(evento, Evento::TemplateSalvo { template } if template.id == sem_instrucoes.id),
    );

    // Editar manda só o que mudou, e o servidor guarda o resto como estava.
    let nova = validar_template(&CamposTemplate { nome: "Revisor".into(), ..campos_do_template(&revisor) }).expect("válido");
    let edicao = edicao_do_template(&revisor, &nova).expect("o nome mudou");
    assert_eq!(
        edicao,
        TemplateEdicao { nome: Some("Revisor".into()), instrucoes: None, revisao: None, revisor_bot_id: None, revisor_template_id: None }
    );
    let no_pedido = mesa.quadro.revisao_do_template(&revisor.id);
    let editado = api.editar_template(credencial, &revisor.id, &edicao).expect("editar");
    assert_eq!(
        (editado.nome.as_str(), editado.instrucoes.as_str(), editado.criado_em),
        ("Revisor", " Leia com calma.\n", revisor.criado_em)
    );
    // O evento chega antes da resposta: ela vem velha e é descartada, sem desfazer o que o fluxo trouxe.
    mesa.receber_ate(
        &aparelho,
        "template editado",
        |evento| matches!(evento, Evento::TemplateSalvo { template } if template.id == revisor.id && template.nome == "Revisor"),
    );
    assert!(!mesa.quadro.aplicar_resposta_do_template(editado.clone(), no_pedido));
    assert_eq!(mesa.quadro.template(&revisor.id), Some(&editado));
    assert_eq!(edicao_do_template(&editado, &nova), None, "sem mudança, o formulário não faz pedido");

    // A revisão é um campo como os outros: trocada no formulário, só ela vai, e o servidor guarda o resto.
    let com_juiz = validar_template(&CamposTemplate { revisao: "juiz".into(), ..campos_do_template(&editado) }).expect("válido");
    let so_a_revisao = edicao_do_template(&editado, &com_juiz).expect("a revisão mudou");
    assert_eq!(
        so_a_revisao,
        TemplateEdicao {
            nome: None,
            instrucoes: None,
            revisao: Some(RevisaoDeTemplate::Juiz),
            revisor_bot_id: None,
            revisor_template_id: None,
        }
    );
    let editado = api.editar_template(credencial, &revisor.id, &so_a_revisao).expect("pedir a revisão");
    assert_eq!((editado.nome.as_str(), editado.instrucoes.as_str(), editado.revisao.as_str()), ("Revisor", " Leia com calma.\n", "juiz"));
    assert_eq!(revisao_na_lista(&editado).as_deref(), Some("revisão pelo juiz"));
    mesa.receber_ate(
        &aparelho,
        "template com revisão",
        |evento| matches!(evento, Evento::TemplateSalvo { template } if template.id == revisor.id && template.revisao == "juiz"),
    );
    assert_eq!(mesa.quadro.template(&revisor.id), Some(&editado));
    // O formulário aberto de novo traz a revisão do servidor, e sem mudança não há pedido.
    assert_eq!(campos_do_template(&editado).revisao, "juiz");
    assert_eq!(edicao_do_template(&editado, &validar_template(&campos_do_template(&editado)).expect("válido")), None);
    // Outro campo editado não leva a revisão, e o servidor a mantém.
    let outras =
        validar_template(&CamposTemplate { instrucoes: "Leia duas vezes.".into(), ..campos_do_template(&editado) }).expect("válido");
    let so_as_instrucoes = edicao_do_template(&editado, &outras).expect("as instruções mudaram");
    assert_eq!(
        so_as_instrucoes,
        TemplateEdicao {
            nome: None,
            instrucoes: Some("Leia duas vezes.".into()),
            revisao: None,
            revisor_bot_id: None,
            revisor_template_id: None,
        }
    );
    let editado = api.editar_template(credencial, &revisor.id, &so_as_instrucoes).expect("editar as instruções");
    assert_eq!((editado.instrucoes.as_str(), editado.revisao.as_str()), ("Leia duas vezes.", "juiz"));

    // As recusas.
    let outro_nome =
        TemplateEdicao { nome: Some("Outro".into()), instrucoes: None, revisao: None, revisor_bot_id: None, revisor_template_id: None };
    assert_eq!(
        api.criar_template(
            credencial,
            &TemplateEntrada { nome: "   ".into(), instrucoes: None, revisao: None, revisor_bot_id: None, revisor_template_id: None },
        ),
        Err(recusa(400, "dados_invalidos"))
    );
    let nome_longo = "a".repeat(limites::NOME_TEMPLATE + 1);
    assert_eq!(
        api.criar_template(
            credencial,
            &TemplateEntrada { nome: nome_longo.clone(), instrucoes: None, revisao: None, revisor_bot_id: None, revisor_template_id: None },
        ),
        Err(recusa(400, "dados_invalidos"))
    );
    let instrucoes_longas = "i".repeat(limites::INSTRUCOES + 1);
    assert_eq!(
        api.editar_template(
            credencial,
            &revisor.id,
            &TemplateEdicao {
                nome: None,
                instrucoes: Some(instrucoes_longas),
                revisao: None,
                revisor_bot_id: None,
                revisor_template_id: None,
            },
        ),
        Err(recusa(400, "dados_invalidos"))
    );
    assert_eq!(
        api.editar_template(
            credencial,
            &revisor.id,
            &TemplateEdicao { nome: Some(nome_longo), instrucoes: None, revisao: None, revisor_bot_id: None, revisor_template_id: None },
        ),
        Err(recusa(400, "dados_invalidos"))
    );
    assert_eq!(api.editar_template(credencial, ID_QUE_NAO_EXISTE, &outro_nome), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.editar_template(credencial, "id-que-nao-e-id", &outro_nome), Err(ErroApi::IdInvalido));
    assert_eq!(api.apagar_template(credencial, ID_QUE_NAO_EXISTE), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.apagar_template(credencial, "id-que-nao-e-id"), Err(ErroApi::IdInvalido));
    let token_errado = aparelho.token_errado();
    assert_eq!(api.criar_template(&token_errado, &entrada), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.editar_template(&token_errado, &revisor.id, &outro_nome), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.apagar_template(&token_errado, &revisor.id), Err(ErroApi::NaoAutenticado));

    // Template de tarefa viva não se apaga: em Backlog ela já o usa. A frase diz o que fazer.
    let entrada_da_tarefa = TarefaEntrada { template_id: Some(revisor.id.clone()), ..tarefa_de(&bot, "Revisar o site", "") };
    let tarefa = api.criar_tarefa(credencial, &ambiente.id, &entrada_da_tarefa).expect("criar tarefa com o template");
    assert_eq!(tarefa.template_id.as_deref(), Some(revisor.id.as_str()));
    let recusada = api.apagar_template(credencial, &revisor.id).expect_err("template em uso");
    assert_eq!(recusada, recusa(409, "template_em_uso"));
    assert_eq!(
        mensagem_da_recusa(&recusada),
        "Antes de apagar, retire este template das tarefas e rotinas que o usam e da revisão de outros templates."
    );
    assert!(api.listar_templates(credencial).expect("templates").templates.contains(&editado), "a recusa não apagou nada");
    // O template em uso ainda se edita: só apagar é que a tarefa impede.
    assert_eq!(api.editar_template(credencial, &revisor.id, &outro_nome).expect("editar em uso").nome, "Outro");
    mesa.receber_ate(
        &aparelho,
        "template editado em uso",
        |evento| matches!(evento, Evento::TemplateSalvo { template } if template.id == revisor.id && template.nome == "Outro"),
    );

    // Arquivada a tarefa, o template sai: pela resposta, na hora, e o evento que chega depois só confirma.
    api.arquivar_tarefa(credencial, &tarefa.id).expect("arquivar");
    api.apagar_template(credencial, &revisor.id).expect("apagar o template que nenhuma tarefa usa");
    mesa.quadro.tirar_template(&revisor.id);
    assert_eq!(mesa.quadro.template(&revisor.id), None);
    mesa.receber_ate(&aparelho, "template apagado", |evento| matches!(evento, Evento::TemplateApagado { .. }));
    assert_eq!(mesa.passos.last(), Some(&(Evento::TemplateApagado { template_id: revisor.id.clone() }, EfeitoNoQuadro::Mudou)));
    assert_eq!(mesa.quadro.template(&revisor.id), None);
    assert_eq!(api.apagar_template(credencial, &revisor.id), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.editar_template(credencial, &revisor.id, &outro_nome), Err(recusa(404, "nao_encontrado")));

    // A foto buscada de novo diz o mesmo que as respostas e o fluxo deixaram no quadro.
    let antes = mesa.quadro.templates().to_vec();
    assert!(mesa.fotografar(&aparelho));
    assert_eq!(mesa.quadro.templates(), antes);
    assert_eq!(antes.len(), de_fabrica.len() + 1, "os de fábrica e o sem instruções");
    assert!(antes.contains(&sem_instrucoes));
}

// --- Etapa 8, passo 4: a revisão da entrega pelo cliente ----------------------------------------

/// O que o juiz simulado escreve como motivo em toda decisão: é a nota da passagem.
const NOTA_DO_JUIZ_SIMULADO: &str = "resposta do motor simulado";

/// Um template que pede a revisão do juiz, criado pelo formulário.
fn template_com_revisao(aparelho: &Aparelho) -> Template {
    let campos = CamposTemplate { nome: "Com revisão".into(), revisao: "juiz".into(), ..CamposTemplate::default() };
    let entrada = validar_template(&campos).expect("válido");
    assert_eq!(entrada.revisao, Some(RevisaoDeTemplate::Juiz));
    let template = aparelho.api.criar_template(&aparelho.credencial, &entrada).expect("criar template com revisão");
    assert_eq!((template.revisao.as_str(), revisao_na_lista(&template).as_deref()), ("juiz", Some("revisão pelo juiz")));
    template
}

fn tarefa_com_o_template(template: &Template, bot: &Bot, titulo: &str, descricao: &str) -> TarefaEntrada {
    TarefaEntrada { template_id: Some(template.id.clone()), ..tarefa_de(bot, titulo, descricao) }
}

/// Das passagens de uma tarefa: de onde, para onde, a causa e a nota.
fn caminho_com_nota(passagens: &[PassagemDaTarefa]) -> Vec<(Option<ColunaDaTarefa>, ColunaDaTarefa, &str, Option<&str>)> {
    passagens.iter().map(|passagem| (passagem.de, passagem.para, passagem.causa.as_str(), passagem.nota.as_deref())).collect()
}

/// O histórico como a tarefa aberta o escreve: a linha de cada passagem e, da que tem nota, o rótulo dela.
fn historico_na_tela(passagens: &[PassagemDaTarefa]) -> Vec<(String, Option<&'static str>)> {
    let da_passagem = |passagem| {
        let linha = linha_da_passagem(passagem);
        (linha.linha, linha.nota.map(|nota| nota.rotulo))
    };
    passagens.iter().map(da_passagem).collect()
}

/// Recebe até o `tarefa_salva` que traz a tarefa em Revisão com o desfecho.
fn receber_ate_a_revisao_com(mesa: &mut Mesa, aparelho: &Aparelho, tarefa_id: &str, desfecho: &str) {
    mesa.receber_ate(aparelho, &format!("a tarefa em Revisão com o desfecho {desfecho}"), |evento| {
        matches!(evento, Evento::TarefaSalva { tarefa } if tarefa.id == tarefa_id
            && tarefa.coluna == ColunaDaTarefa::Revisao
            && tarefa.desfecho.as_deref() == Some(desfecho))
    });
}

#[test]
fn a_entrega_que_o_juiz_aprova_passa_pela_revisao_e_chega_a_concluida_com_a_nota() {
    use ColunaDaTarefa::{Backlog, Concluida, Pronta, Revisao, Rodando};

    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let template = template_com_revisao(&aparelho);
    let entrada = tarefa_com_o_template(&template, &bot, "Resumir o texto", "");
    let tarefa = api.criar_tarefa(credencial, &ambiente.id, &entrada).expect("criar tarefa");
    let mut mesa = Mesa::aberta(&aparelho);
    assert_eq!(mesa.quadro.template(&template.id), Some(&template), "a foto traz o template com a revisão");

    // Na fila, a tarefa roda, a entrega vai para a Revisão e o juiz simulado a aprova. O fluxo
    // conta cada passagem ao quadro, e nenhuma é descartada.
    assert_eq!(api.mover_tarefa(credencial, &tarefa.id, PARA_A_FILA).expect("pôr na fila").coluna, Rodando);
    mesa.receber_ate_a_coluna(&aparelho, &tarefa.id, Concluida);
    let andou = mudou_de_coluna(&tarefa);
    let criada = (Backlog, 0, EfeitoNoQuadro::Mudou);
    let passos = [criada, (Pronta, 0, andou.clone()), (Rodando, 1, andou.clone()), (Revisao, 1, andou.clone()), (Concluida, 1, andou)];
    assert_eq!(mesa.passos_da_tarefa(&tarefa.id), passos);
    // Em Revisão ela esperava o juiz: o evento chegou com o desfecho `completa`.
    let em_revisao = mesa.passos.iter().find_map(|(evento, _)| match evento {
        Evento::TarefaSalva { tarefa: salva } if salva.id == tarefa.id && salva.coluna == Revisao => Some(salva.clone()),
        _ => None,
    });
    let em_revisao = em_revisao.expect("a tarefa passou pela Revisão");
    assert_eq!(espera_na_revisao(&em_revisao), Some(EsperaNaRevisao::OJuiz));
    assert_eq!(mesa.quadro.cartao(&em_revisao, Some(&bot.nome), &mesa.aprovacoes).selo, Some(Selo::AguardaParecer));
    assert_eq!(revisao_na_tela(&em_revisao, &[]), Some(RevisaoNaTela::AguardaParecer));
    assert!(mesa.quadro.acoes(&em_revisao).is_empty() && mesa.quadro.acao_do_cartao(&em_revisao).is_none());

    let concluida = api.obter_tarefa(credencial, &tarefa.id).expect("a tarefa concluída");
    assert_eq!((concluida.coluna, concluida.desfecho.as_deref(), concluida.tentativas), (Concluida, Some("completa"), 1));
    assert_eq!(mesa.quadro.tarefa(&tarefa.id), Some(&concluida));
    assert_eq!((espera_na_revisao(&concluida), mesa.quadro.acoes(&concluida)), (None, vec![Acao::Arquivar]));

    // A conta: o evento da Revisão traz o gasto da tentativa, e o da aprovação soma o turno do
    // juiz, no custo, nos tokens e na duração. A tentativa continua uma só.
    assert_eq!(informado(&em_revisao), informado_em(1));
    assert_eq!(
        conta_sem_a_duracao(&em_revisao),
        ["1 tentativa", "custo informado pelo motor: US$ 0,0156", "tokens: 12 de entrada, 8 de saída"]
    );
    assert_eq!(informado(&concluida), informado_em(2));
    assert!(concluida.gasto.duracao_ms > em_revisao.gasto.duracao_ms, "{:?} depois de {:?}", concluida.gasto, em_revisao.gasto);
    assert_eq!(
        conta_sem_a_duracao(&concluida),
        ["1 tentativa", "custo informado pelo motor: US$ 0,0312", "tokens: 24 de entrada, 16 de saída"]
    );

    // As passagens lidas pelo cliente: a da aprovação leva a nota do juiz.
    let passagens = api.listar_passagens(credencial, &tarefa.id).expect("passagens").passagens;
    let esperado = [
        (None, Backlog, "criada", None),
        (Some(Backlog), Pronta, "pessoa", None),
        (Some(Pronta), Rodando, "fila", None),
        (Some(Rodando), Revisao, "turno_completo", None),
        (Some(Revisao), Concluida, "revisao_aprovada", Some(NOTA_DO_JUIZ_SIMULADO)),
    ];
    assert_eq!(caminho_com_nota(&passagens), esperado);
    let na_tela = [
        ("Backlog · criada".to_owned(), None),
        ("Pronta · movida pela pessoa".to_owned(), None),
        ("Rodando · chamada pela fila".to_owned(), None),
        ("Revisão · o bot terminou".to_owned(), None),
        ("Concluída · entrega aprovada".to_owned(), Some(COMENTARIO_DO_REVISOR)),
    ];
    assert_eq!(historico_na_tela(&passagens), na_tela);
    assert_eq!(revisao_na_tela(&concluida, &passagens), None);
}

#[test]
fn a_entrega_que_o_juiz_reprova_duas_vezes_espera_a_pessoa_e_o_cliente_a_aprova() {
    use ColunaDaTarefa::{Backlog, Concluida, Pronta, Revisao, Rodando};

    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let template = template_com_revisao(&aparelho);
    // A marca na descrição é o que faz o juiz simulado reprovar.
    let entrada = tarefa_com_o_template(&template, &bot, "Resumir o texto", "Resuma. !juiz reprovada");
    let tarefa = api.criar_tarefa(credencial, &ambiente.id, &entrada).expect("criar tarefa");
    let mut mesa = Mesa::aberta(&aparelho);

    // Reprovada, a tarefa volta à fila sozinha e roda de novo; na segunda reprovação seguida, fica
    // em Revisão e passa a esperar a pessoa. O último evento não troca a coluna nem as tentativas,
    // só o desfecho, e mesmo assim entra no quadro e manda buscar o histórico.
    api.mover_tarefa(credencial, &tarefa.id, PARA_A_FILA).expect("pôr na fila");
    receber_ate_a_revisao_com(&mut mesa, &aparelho, &tarefa.id, "revisao_sem_acordo");
    let andou = mudou_de_coluna(&tarefa);
    let passos = [
        (Backlog, 0, EfeitoNoQuadro::Mudou),
        (Pronta, 0, andou.clone()),
        (Rodando, 1, andou.clone()),
        (Revisao, 1, andou.clone()),
        (Pronta, 1, andou.clone()),
        (Rodando, 2, andou.clone()),
        (Revisao, 2, andou.clone()),
        (Revisao, 2, andou),
    ];
    assert_eq!(mesa.passos_da_tarefa(&tarefa.id), passos);

    // No quadro, ela espera a pessoa: o selo do cartão diz isso, o cartão não tem botão, e a
    // tarefa aberta tem os quatro, com "Aprovar entrega" primeiro.
    let parada = mesa.quadro.tarefa(&tarefa.id).cloned().expect("a tarefa no quadro");
    assert_eq!((parada.coluna, parada.desfecho.as_deref(), parada.tentativas), (Revisao, Some("revisao_sem_acordo"), 2));
    assert_eq!(api.obter_tarefa(credencial, &tarefa.id), Ok(parada.clone()));
    assert_eq!(espera_na_revisao(&parada), Some(EsperaNaRevisao::APessoa));
    let cartao = mesa.quadro.cartao(&parada, Some(&bot.nome), &mesa.aprovacoes);
    assert_eq!((cartao.selo, cartao.tentativa.as_deref()), (Some(Selo::EsperaVoce), Some("tentativa 2")));
    assert_eq!(mesa.quadro.acao_do_cartao(&parada), None);
    assert_eq!(mesa.quadro.acoes(&parada), [Acao::AprovarEntrega, Acao::RodarDeNovo, Acao::VoltarAoBacklog, Acao::Arquivar]);
    // A conta que a tarefa aberta mostra a quem vai decidir: duas tentativas e duas revisões do
    // juiz, quatro turnos somados.
    assert_eq!(informado(&parada), informado_em(4));
    assert_eq!(
        conta_sem_a_duracao(&parada),
        ["2 tentativas", "custo informado pelo motor: US$ 0,0625", "tokens: 48 de entrada, 32 de saída"]
    );

    // As passagens lidas pelo cliente, com a nota das duas reprovações.
    let passagens = api.listar_passagens(credencial, &tarefa.id).expect("passagens").passagens;
    let nota = Some(NOTA_DO_JUIZ_SIMULADO);
    let ate_a_pessoa = vec![
        (None, Backlog, "criada", None),
        (Some(Backlog), Pronta, "pessoa", None),
        (Some(Pronta), Rodando, "fila", None),
        (Some(Rodando), Revisao, "turno_completo", None),
        (Some(Revisao), Pronta, "revisao_reprovada", nota),
        (Some(Pronta), Rodando, "fila", None),
        (Some(Rodando), Revisao, "turno_completo", None),
        (Some(Revisao), Revisao, "revisao_sem_acordo", nota),
    ];
    assert_eq!(caminho_com_nota(&passagens), ate_a_pessoa);
    let comentario = Some(COMENTARIO_DO_REVISOR);
    let na_tela = [
        ("Backlog · criada".to_owned(), None),
        ("Pronta · movida pela pessoa".to_owned(), None),
        ("Rodando · chamada pela fila".to_owned(), None),
        ("Revisão · o bot terminou".to_owned(), None),
        ("Pronta · entrega reprovada".to_owned(), comentario),
        ("Rodando · chamada pela fila".to_owned(), None),
        ("Revisão · o bot terminou".to_owned(), None),
        ("Segue em Revisão · entrega reprovada de novo".to_owned(), comentario),
    ];
    assert_eq!(historico_na_tela(&passagens), na_tela);
    // A tarefa aberta diz por que espera a pessoa e mostra o comentário da última revisão.
    let do_revisor = NotaDaPassagem { rotulo: COMENTARIO_DO_REVISOR, texto: NOTA_DO_JUIZ_SIMULADO.into() };
    let esperando = RevisaoNaTela::EsperaVoce { motivo: "Espera você: entrega reprovada de novo.".into(), nota: Some(do_revisor) };
    assert_eq!(revisao_na_tela(&parada, &passagens), Some(esperando));

    // "Aprovar entrega" é o `mover` para Concluída: a resposta entra no quadro e o evento só confirma.
    let aprovar = Acao::AprovarEntrega.movimento().expect("o movimento de aprovar");
    assert_eq!(aprovar, MovimentoDaTarefaPara::Concluida);
    let no_pedido = mesa.quadro.revisao_da_tarefa(&tarefa.id);
    let outro = Aparelho::parear(&servidor);
    let edicao = TarefaEdicao { titulo: Some("Pedido novo".into()), descricao: Some("Outra entrega".into()), ..EDICAO_VAZIA };
    assert_eq!(outro.api.editar_tarefa(&outro.credencial, &tarefa.id, &edicao), Err(recusa(409, "pedido_da_entrega_bloqueado")));
    assert_eq!(api.obter_tarefa(credencial, &tarefa.id), Ok(parada.clone()));
    assert_eq!(outro.api.aprovar_entrega(&outro.credencial, &tarefa.id, 1), Err(recusa(409, "entrega_desatualizada")));
    assert_eq!(api.mover_tarefa(credencial, &tarefa.id, aprovar), Err(recusa(409, "entrega_desatualizada")));
    let aprovada = api.aprovar_entrega(credencial, &tarefa.id, parada.tentativas).expect("aprovar a entrega");
    assert_eq!(aprovada.titulo, parada.titulo);
    assert_eq!(aprovada.descricao, parada.descricao);
    assert_eq!(outro.api.editar_tarefa(&outro.credencial, &tarefa.id, &edicao), Err(recusa(409, "pedido_da_entrega_bloqueado")));
    assert_eq!((aprovada.coluna, aprovada.desfecho.as_deref(), aprovada.tentativas), (Concluida, Some("completa"), 2));
    // Quem aprova é a pessoa, sem turno nenhum: a conta não muda.
    assert_eq!(aprovada.gasto, parada.gasto);
    assert!(mesa.quadro.aplicar_resposta_da_tarefa(aprovada.clone(), no_pedido));
    mesa.receber_ate_a_coluna(&aparelho, &tarefa.id, Concluida);
    assert_eq!(mesa.quadro.tarefa(&tarefa.id), Some(&aprovada));
    assert_eq!((espera_na_revisao(&aprovada), mesa.quadro.acoes(&aprovada)), (None, vec![Acao::Arquivar]));

    // A passagem da pessoa não tem nota, e o histórico diz que foi ela quem aprovou.
    let passagens = api.listar_passagens(credencial, &tarefa.id).expect("passagens").passagens;
    assert_eq!(caminho_com_nota(&passagens).len(), ate_a_pessoa.len() + 1);
    assert_eq!(caminho_com_nota(&passagens).last(), Some(&(Some(Revisao), Concluida, "pessoa", None)));
    assert_eq!(historico_na_tela(&passagens).last(), Some(&("Concluída · aprovada pela pessoa".to_owned(), None)));
    assert_eq!(revisao_na_tela(&aprovada, &passagens), None);
}

#[test]
fn a_revisao_sem_decisao_espera_a_pessoa_que_manda_rodar_de_novo_e_depois_volta_ao_backlog() {
    use ColunaDaTarefa::{Backlog, Pronta, Revisao, Rodando};

    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let template = template_com_revisao(&aparelho);
    // A marca faz o juiz simulado responder fora do esquema: a revisão fica sem decisão.
    let entrada = tarefa_com_o_template(&template, &bot, "Resumir o texto", "Resuma. !juiz invalida");
    let tarefa = api.criar_tarefa(credencial, &ambiente.id, &entrada).expect("criar tarefa");
    let mut mesa = Mesa::aberta(&aparelho);

    // Sem decisão, nada vira aprovação: já na primeira tentativa a tarefa espera a pessoa.
    api.mover_tarefa(credencial, &tarefa.id, PARA_A_FILA).expect("pôr na fila");
    receber_ate_a_revisao_com(&mut mesa, &aparelho, &tarefa.id, "revisao_sem_decisao");
    let andou = mudou_de_coluna(&tarefa);
    let criada = (Backlog, 0, EfeitoNoQuadro::Mudou);
    let passos =
        [criada, (Pronta, 0, andou.clone()), (Rodando, 1, andou.clone()), (Revisao, 1, andou.clone()), (Revisao, 1, andou.clone())];
    assert_eq!(mesa.passos_da_tarefa(&tarefa.id), passos);
    let parada = mesa.quadro.tarefa(&tarefa.id).cloned().expect("a tarefa no quadro");
    assert_eq!(espera_na_revisao(&parada), Some(EsperaNaRevisao::APessoa));
    assert_eq!(mesa.quadro.cartao(&parada, Some(&bot.nome), &mesa.aprovacoes).selo, Some(Selo::EsperaVoce));

    // A nota desta passagem é uma frase do servidor, e não o que o motor escreveu: o rótulo diz isso.
    let passagens = api.listar_passagens(credencial, &tarefa.id).expect("passagens").passagens;
    let ultima = passagens.last().expect("a passagem da revisão");
    assert_eq!((ultima.de, ultima.para, ultima.causa.as_str()), (Some(Revisao), Revisao, "revisao_sem_decisao"));
    let frase = ultima.nota.clone().expect("a frase do servidor");
    assert!(!frase.is_empty() && frase != NOTA_DO_JUIZ_SIMULADO, "{frase:?}");
    let do_servidor = NotaDaPassagem { rotulo: NOTA_DA_REVISAO, texto: frase };
    let linha = linha_da_passagem(ultima);
    assert_eq!((linha.linha.as_str(), linha.nota.as_ref()), ("Segue em Revisão · revisão sem decisão", Some(&do_servidor)));
    let esperando = RevisaoNaTela::EsperaVoce { motivo: "Espera você: revisão sem decisão.".into(), nota: Some(do_servidor) };
    assert_eq!(revisao_na_tela(&parada, &passagens), Some(esperando));

    // "Rodar de novo" é o `mover` para Pronta: a tarefa roda outra tentativa e volta à Revisão.
    let rodar = Acao::RodarDeNovo.movimento().expect("o movimento de rodar de novo");
    assert_eq!(rodar, MovimentoDaTarefaPara::Pronta);
    api.mover_tarefa(credencial, &tarefa.id, rodar).expect("rodar de novo");
    mesa.receber_ate_a_coluna(&aparelho, &tarefa.id, Rodando);
    receber_ate_a_revisao_com(&mut mesa, &aparelho, &tarefa.id, "revisao_sem_decisao");
    let de_novo = mesa.quadro.tarefa(&tarefa.id).cloned().expect("a tarefa no quadro");
    assert_eq!((de_novo.coluna, de_novo.tentativas, espera_na_revisao(&de_novo)), (Revisao, 2, Some(EsperaNaRevisao::APessoa)));
    let depois_de_criada = mesa.passos_da_tarefa(&tarefa.id).split_off(1);
    assert!(depois_de_criada.iter().all(|(_, _, efeito)| *efeito == andou), "nenhum evento da tarefa foi descartado");

    // "Voltar ao Backlog" tira a tarefa da Revisão, e a passagem é da pessoa.
    let voltar = Acao::VoltarAoBacklog.movimento().expect("o movimento de voltar");
    let no_backlog = api.mover_tarefa(credencial, &tarefa.id, voltar).expect("voltar ao Backlog");
    assert_eq!((no_backlog.coluna, no_backlog.tentativas), (Backlog, 2));
    mesa.receber_ate_a_coluna(&aparelho, &tarefa.id, Backlog);
    assert_eq!(mesa.quadro.tarefa(&tarefa.id), Some(&no_backlog));
    let passagens = api.listar_passagens(credencial, &tarefa.id).expect("passagens").passagens;
    assert_eq!(caminho_com_nota(&passagens).last(), Some(&(Some(Revisao), Backlog, "pessoa", None)));
    assert_eq!(historico_na_tela(&passagens).last(), Some(&("Backlog · movida pela pessoa".to_owned(), None)));
}

#[test]
fn enquanto_o_juiz_decide_o_servidor_recusa_a_pessoa_e_o_cliente_nao_oferece_acao() {
    use ColunaDaTarefa::Revisao;

    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let template = template_com_revisao(&aparelho);
    // A marca deixa o juiz simulado sem responder: a tarefa fica esperando por ele.
    let entrada = tarefa_com_o_template(&template, &bot, "Resumir o texto", "Resuma. !juiz demora");
    let tarefa = api.criar_tarefa(credencial, &ambiente.id, &entrada).expect("criar tarefa");
    let mut mesa = Mesa::aberta(&aparelho);
    api.mover_tarefa(credencial, &tarefa.id, PARA_A_FILA).expect("pôr na fila");
    mesa.receber_ate_a_coluna(&aparelho, &tarefa.id, Revisao);

    // O cliente não oferece ação nenhuma, no cartão nem na tarefa aberta.
    let com_o_juiz = mesa.quadro.tarefa(&tarefa.id).cloned().expect("a tarefa no quadro");
    assert_eq!((com_o_juiz.desfecho.as_deref(), espera_na_revisao(&com_o_juiz)), (Some("completa"), Some(EsperaNaRevisao::OJuiz)));
    assert!(mesa.quadro.acoes(&com_o_juiz).is_empty() && mesa.quadro.acao_do_cartao(&com_o_juiz).is_none());
    assert_eq!(mesa.quadro.cartao(&com_o_juiz, Some(&bot.nome), &mesa.aprovacoes).selo, Some(Selo::AguardaParecer));
    let passagens = api.listar_passagens(credencial, &tarefa.id).expect("passagens").passagens;
    assert_eq!(revisao_na_tela(&com_o_juiz, &passagens), Some(RevisaoNaTela::AguardaParecer));

    // E o servidor recusa o que um pedido de outro lugar tentaria: a recusa vira frase.
    let titulo_novo = TarefaEdicao { titulo: Some("Outro".into()), ..EDICAO_VAZIA };
    let recusadas = [
        api.mover_tarefa(credencial, &tarefa.id, MovimentoDaTarefaPara::Concluida),
        api.mover_tarefa(credencial, &tarefa.id, PARA_A_FILA),
        api.mover_tarefa(credencial, &tarefa.id, PARA_O_BACKLOG),
        api.editar_tarefa(credencial, &tarefa.id, &titulo_novo),
        api.arquivar_tarefa(credencial, &tarefa.id),
    ];
    for recusada in recusadas {
        let erro = recusada.expect_err("o juiz ainda decide");
        assert_eq!(erro, recusa(409, "tarefa_em_revisao"));
        assert_eq!(mensagem_da_recusa(&erro), "A entrega aguarda o parecer da revisão. Espere a decisão para alterar a tarefa.");
    }
    // Nada mudou: a tarefa segue com o juiz, e não há turno dela para parar.
    assert_eq!(api.obter_tarefa(credencial, &tarefa.id), Ok(com_o_juiz));
    assert_eq!(api.parar_tarefa(credencial, &tarefa.id, 1), Err(recusa(409, "sem_turno_ativo")));
}

/// A lista que o app calcula, como tipo e ids, na mesma forma da rota.
fn lista_calculada(mesa: &Mesa, aparelho: &Aparelho) -> Vec<(&'static str, Ids)> {
    let bots = aparelho.api.listar_bots(&aparelho.credencial).expect("bots").bots;
    lista(&mesa.aprovacoes, &mesa.quadro, &bots).into_iter().map(|linha| (linha.tipo.valor(), linha.ids)).collect()
}

/// A lista da rota, sem o tipo que este app não conhece.
fn lista_do_servidor(aparelho: &Aparelho) -> Vec<(&'static str, Ids)> {
    let resposta = aparelho.api.listar_pendencias(&aparelho.credencial).expect("pendências");
    assert!(!resposta.tem_mais);
    let conhecidas = resposta
        .pendencias
        .iter()
        .filter_map(|pendencia| TipoDePendencia::do_contrato(&pendencia.tipo).map(|tipo| (tipo.valor(), Ids::da_pendencia(pendencia))));
    conhecidas.collect()
}

fn ids(bot: &Bot, tarefa: Option<&Tarefa>, aprovacao: Option<&Aprovacao>) -> Ids {
    Ids {
        bot_id: Some(bot.id.clone()),
        tarefa_id: tarefa.map(|tarefa| tarefa.id.clone()),
        ambiente_id: tarefa.map(|tarefa| tarefa.ambiente_id.clone()),
        aprovacao_id: aprovacao.map(|aprovacao| aprovacao.id.clone()),
    }
}

/// A lista "Precisa de você" que o desktop calcula do que já guarda é a mesma da rota do servidor,
/// item por item, enquanto as pendências entram e saem pelo fluxo. A fila parada pede um servidor
/// que reinicie com tarefa em Pronta, que este apoio não faz: fica nos testes de unidade.
#[test]
fn a_lista_calculada_pelo_desktop_e_a_mesma_da_rota_do_servidor() {
    use ColunaDaTarefa::{Backlog, Concluida, Falhou};

    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    // Cada bot roda um turno por vez, e cada ambiente uma tarefa: um de cada para cada pendência.
    let (atlas, scout, vigia) = (aparelho.criar_bot("Atlas"), aparelho.criar_bot("Scout"), aparelho.criar_bot("Vigia"));
    let site = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let docs = api.criar_ambiente(credencial, &ambiente_chamado("Docs")).expect("criar outro ambiente");
    let template = template_com_revisao(&aparelho);
    let com_pedido = api.criar_tarefa(credencial, &site.id, &tarefa_de(&scout, "!comando echo oi", "")).expect("criar tarefa");
    let reprovada = tarefa_com_o_template(&template, &vigia, "Resumir o texto", "Resuma. !juiz reprovada");
    let reprovada = api.criar_tarefa(credencial, &docs.id, &reprovada).expect("criar tarefa com revisão");
    let mut mesa = Mesa::aberta(&aparelho);
    assert!(lista_calculada(&mesa, &aparelho).is_empty() && lista_do_servidor(&aparelho).is_empty());

    // Um pedido na conversa de um bot, outro numa tarefa, e uma entrega que o juiz reprova duas vezes.
    aparelho.enviar(&atlas, "!comando echo oi");
    mesa.receber_ate(
        &aparelho,
        "o pedido da conversa",
        |evento| matches!(evento, Evento::AprovacaoPedida { aprovacao } if aprovacao.bot_id == atlas.id),
    );
    let com_pedido = api.mover_tarefa(credencial, &com_pedido.id, PARA_A_FILA).expect("pôr na fila");
    mesa.receber_ate(
        &aparelho,
        "o pedido da tarefa",
        |evento| matches!(evento, Evento::AprovacaoPedida { aprovacao } if aprovacao.tarefa_id.as_deref() == Some(com_pedido.id.as_str())),
    );
    api.mover_tarefa(credencial, &reprovada.id, PARA_A_FILA).expect("pôr na fila a que o juiz reprova");
    receber_ate_a_revisao_com(&mut mesa, &aparelho, &reprovada.id, "revisao_sem_acordo");

    let pendentes = mesa.aprovacoes.pendentes().into_iter().cloned().collect::<Vec<_>>();
    let (da_conversa, da_tarefa) = (&pendentes[0], &pendentes[1]);
    let esperada = vec![
        ("aprovacao", ids(&atlas, None, Some(da_conversa))),
        ("aprovacao", ids(&scout, Some(&com_pedido), Some(da_tarefa))),
        ("revisao", ids(&vigia, Some(&reprovada), None)),
    ];
    assert_eq!(lista_calculada(&mesa, &aparelho), esperada);
    assert_eq!(lista_do_servidor(&aparelho), esperada);

    // O pedido da conversa é aprovado, e a tarefa com o pedido é parada: o pedido dela expira, e
    // ela vai para Falhou.
    api.decidir_aprovacao(credencial, &da_conversa.id, &APROVAR).expect("aprovar o pedido da conversa");
    mesa.receber_ate(
        &aparelho,
        "o pedido da conversa resolvido",
        |evento| matches!(evento, Evento::AprovacaoResolvida { aprovacao } if aprovacao.id == da_conversa.id),
    );
    api.parar_tarefa(credencial, &com_pedido.id, com_pedido.tentativas).expect("parar a tarefa com o pedido");
    mesa.receber_ate(
        &aparelho,
        "o pedido da tarefa expirado",
        |evento| matches!(evento, Evento::AprovacaoResolvida { aprovacao } if aprovacao.id == da_tarefa.id),
    );
    mesa.receber_ate_a_coluna(&aparelho, &com_pedido.id, Falhou);
    let esperada = vec![("revisao", ids(&vigia, Some(&reprovada), None)), ("falhou", ids(&scout, Some(&com_pedido), None))];
    assert_eq!(lista_calculada(&mesa, &aparelho), esperada);
    assert_eq!(lista_do_servidor(&aparelho), esperada);

    // A pessoa aprova a entrega e devolve a que falhou ao Backlog: nada mais espera por ela.
    let tentativa = mesa.quadro.tarefa(&reprovada.id).unwrap().tentativas;
    api.aprovar_entrega(credencial, &reprovada.id, tentativa).expect("aprovar a entrega");
    mesa.receber_ate_a_coluna(&aparelho, &reprovada.id, Concluida);
    assert_eq!(mesa.quadro.tarefa(&reprovada.id).map(|tarefa| tarefa.coluna), Some(Concluida));
    api.mover_tarefa(credencial, &com_pedido.id, PARA_O_BACKLOG).expect("voltar ao Backlog");
    mesa.receber_ate_a_coluna(&aparelho, &com_pedido.id, Backlog);
    assert!(lista_calculada(&mesa, &aparelho).is_empty() && lista_do_servidor(&aparelho).is_empty());
}

// --- Etapa 9, passo 5: as rotinas pelo cliente ---------------------------------------------------

fn agora_ms() -> u64 {
    u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("relógio").as_millis()).expect("cabe")
}

#[test]
fn apagar_rotina_desvincula_so_as_tarefas_dela_nos_dois_aparelhos_sem_buscar_outra_foto() {
    let servidor = ServidorDeTeste::subir();
    let autor = Aparelho::parear(&servidor);
    let leitor = Aparelho::parear(&servidor);
    let (api, c) = (&autor.api, &autor.credencial);
    let ambiente = api.criar_ambiente(c, &ambiente_chamado("Boletim")).unwrap();
    let entrada = validar_rotina(&CamposRotina {
        titulo: "Boletim".into(),
        ambiente_id: ambiente.id.clone(),
        bot_id: autor.criar_bot("Editor").id,
        ..CamposRotina::default()
    })
    .unwrap();
    let rotina = api.criar_rotina(c, &entrada).unwrap();
    let outra = api.criar_rotina(c, &entrada).unwrap();
    let mut a = Mesa::aberta(&autor);
    let mut b = Mesa::aberta(&leitor);
    for id in [&rotina.id, &outra.id, &rotina.id] {
        let tarefa = api.rodar_rotina(c, id).unwrap().tarefa_id.expect("o disparo criou uma tarefa");
        for (mesa, aparelho) in [(&mut a, &autor), (&mut b, &leitor)] {
            mesa.receber_ate_a_coluna(aparelho, &tarefa, ColunaDaTarefa::Concluida);
            assert_eq!(mesa.quadro.tarefa(&tarefa).unwrap().rotina_id.as_ref(), Some(id));
        }
    }

    api.apagar_rotina(c, &rotina.id).unwrap();
    a.quadro.tirar_rotina(&rotina.id);
    b.receber_ate(&leitor, "exclusão pelo outro desktop", |e| matches!(e, Evento::RotinaApagada { rotina_id } if rotina_id == &rotina.id));
    let atuais = api.listar_tarefas(c, &ambiente.id, false).unwrap().tarefas;
    assert_eq!(atuais.len(), 3);
    assert_eq!(atuais.iter().filter(|t| t.rotina_id.is_none()).count(), 2);
    assert_eq!(atuais.iter().filter(|t| t.rotina_id.as_ref() == Some(&outra.id)).count(), 1);
    for mesa in [b, a] {
        assert_eq!(mesa.quadro.rotina(&rotina.id), None);
        assert_eq!(mesa.quadro.rotina(&outra.id).unwrap().id, outra.id);
        for tarefa in &atuais {
            assert_eq!(mesa.quadro.tarefa(&tarefa.id), Some(tarefa), "a exclusão deve bastar para atualizar o quadro");
        }
    }
}

#[test]
fn rotinas_criadas_ligadas_rodadas_e_apagadas_pelo_cliente() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Site")).expect("criar ambiente");
    let mut mesa = Mesa::aberta(&aparelho);
    // O servidor de agora tem as rotinas, e nenhuma ainda.
    assert_eq!((mesa.quadro.tem_rotinas(), mesa.quadro.rotinas().len()), (Some(true), 0));

    // Criar pelo formulário: nasce desligada e sem próximo horário, e a resposta entra com a revisão
    // zero de quem ainda não existia.
    let campos = CamposRotina {
        titulo: "  Conferir o site ".into(),
        ambiente_id: ambiente.id.clone(),
        bot_id: bot.id.clone(),
        ..CamposRotina::default()
    };
    let entrada = validar_rotina(&campos).expect("válida");
    let rotina = api.criar_rotina(credencial, &entrada).expect("criar rotina");
    assert_eq!((rotina.titulo.as_str(), rotina.ligada, rotina.proximo_disparo), ("Conferir o site", false, None));
    assert_eq!(
        (frase_do_horario(&rotina), estado_da_rotina(&rotina, agora_ms())),
        ("Todo dia às 09:00".to_owned(), "desligada".to_owned())
    );
    assert!(mesa.quadro.aplicar_resposta_da_rotina(rotina.clone(), mesa.quadro.revisao_da_rotina(&rotina.id)));
    mesa.receber_ate(&aparelho, "rotina criada", |evento| matches!(evento, Evento::RotinaSalva { rotina: salva } if salva.id == rotina.id));
    assert_eq!(mesa.passos.last(), Some(&(Evento::RotinaSalva { rotina: rotina.clone() }, EfeitoNoQuadro::Mudou)));
    assert_eq!(mesa.quadro.rotinas(), std::slice::from_ref(&rotina));
    assert_eq!(api.listar_rotinas(credencial).expect("rotinas").rotinas, std::slice::from_ref(&rotina));

    // Ligar é uma edição só com `ligada`: o servidor calcula o próximo horário, no futuro.
    let no_pedido = mesa.quadro.revisao_da_rotina(&rotina.id);
    let ligada = api.editar_rotina(credencial, &rotina.id, &edicao_de_ligar(true)).expect("ligar");
    let proximo = ligada.proximo_disparo.expect("ligada, sabe o próximo horário");
    assert!(ligada.ligada && proximo > agora_ms() && proximo <= agora_ms() + 86_400_000, "próximo horário: {proximo}");
    assert!(estado_da_rotina(&ligada, agora_ms()).starts_with("ligada · próxima em "), "{}", estado_da_rotina(&ligada, agora_ms()));
    // O evento chega antes da resposta: ela vem velha e é descartada, sem desfazer o que o fluxo trouxe.
    mesa.receber_ate(&aparelho, "rotina ligada", |evento| matches!(evento, Evento::RotinaSalva { rotina: salva } if salva.ligada));
    assert!(!mesa.quadro.aplicar_resposta_da_rotina(ligada.clone(), no_pedido));
    assert_eq!(mesa.quadro.rotina(&rotina.id), Some(&ligada));

    // Editar manda só o que mudou: toda semana, na segunda, sem tocar no resto. O próximo horário muda com ele.
    let semanal = validar_rotina(&CamposRotina { frequencia: "toda_semana".into(), dia_da_semana: Some(1), ..campos_da_rotina(&ligada) })
        .expect("válida");
    let edicao = edicao_da_rotina(&ligada, &semanal).expect("o horário mudou");
    assert!(edicao.frequencia.is_some() && edicao.dia_da_semana == Some(Some(1)) && edicao.titulo.is_none(), "{edicao:?}");
    let editada = api.editar_rotina(credencial, &rotina.id, &edicao).expect("editar");
    assert_eq!(
        (frase_do_horario(&editada), editada.ligada, editada.titulo.as_str()),
        ("Toda semana, segunda às 09:00".to_owned(), true, "Conferir o site")
    );
    assert!(editada.proximo_disparo.is_some_and(|novo| novo > agora_ms() && novo <= agora_ms() + 7 * 86_400_000));
    assert_eq!(edicao_da_rotina(&editada, &validar_rotina(&campos_da_rotina(&editada)).expect("válida")), None, "sem mudança, sem pedido");
    mesa.receber_ate(
        &aparelho,
        "rotina editada",
        |evento| matches!(evento, Evento::RotinaSalva { rotina: salva } if salva.frequencia == "toda_semana"),
    );

    // "Rodar agora": a tarefa nasce em Pronta, com a rotina, e o histórico a registra; o horário não muda.
    let execucao = api.rodar_rotina(credencial, &rotina.id).expect("rodar agora");
    assert_eq!((execucao.origem.as_str(), execucao.resultado.as_str(), execucao.causa.as_deref()), ("agora", "criada", None));
    mesa.receber_ate(&aparelho, "a rotina após rodar agora", |evento| {
        matches!(evento, Evento::RotinaSalva { rotina: salva } if salva.id == rotina.id && salva.atualizada_em > editada.atualizada_em)
    });
    let tarefa_id = execucao.tarefa_id.clone().expect("a tarefa que nasceu");
    mesa.receber_ate(&aparelho, "a tarefa da rotina", |evento| matches!(evento, Evento::TarefaSalva { tarefa } if tarefa.id == tarefa_id));
    let da_rotina = mesa.quadro.tarefa(&tarefa_id).expect("no quadro");
    assert_eq!((da_rotina.rotina_id.as_deref(), da_rotina.titulo.as_str()), (Some(rotina.id.as_str()), "Conferir o site"));
    let historico = api.listar_execucoes(credencial, &rotina.id).expect("histórico").execucoes;
    assert_eq!(historico, std::slice::from_ref(&execucao));
    assert_eq!(linha_da_execucao(&historico[0], agora_ms()), "agora · rodar agora · a tarefa foi criada");
    assert_eq!(api.listar_rotinas(credencial).expect("rotinas").rotinas[0].proximo_disparo, editada.proximo_disparo);

    // A foto buscada de novo traz a rotina como o fluxo a deixou.
    let antes = mesa.quadro.rotinas().to_vec();
    assert!(mesa.fotografar(&aparelho));
    assert_eq!(mesa.quadro.rotinas(), antes);

    // As recusas. O fuso no formato que o servidor não conhece é dele recusar.
    let em_marte = RotinaEntrada { fuso: "Marte/Olimpo".into(), ..entrada.clone() };
    assert_eq!(api.criar_rotina(credencial, &em_marte), Err(recusa(400, "dados_invalidos")));
    let so_o_titulo = RotinaEdicao { titulo: Some("Outro".into()), ..edicao_de_ligar(true) };
    assert_eq!(api.editar_rotina(credencial, ID_QUE_NAO_EXISTE, &so_o_titulo), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.rodar_rotina(credencial, ID_QUE_NAO_EXISTE), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.listar_execucoes(credencial, ID_QUE_NAO_EXISTE), Err(recusa(404, "nao_encontrado")));
    for errado in [
        api.editar_rotina(credencial, "id-que-nao-e-id", &so_o_titulo).map(|_| ()),
        api.rodar_rotina(credencial, "id-que-nao-e-id").map(|_| ()),
        api.listar_execucoes(credencial, "id-que-nao-e-id").map(|_| ()),
        api.apagar_rotina(credencial, "id-que-nao-e-id"),
    ] {
        assert_eq!(errado, Err(ErroApi::IdInvalido));
    }
    let token_errado = aparelho.token_errado();
    assert_eq!(api.listar_rotinas(&token_errado), Err(ErroApi::NaoAutenticado));
    assert_eq!(api.rodar_rotina(&token_errado, &rotina.id), Err(ErroApi::NaoAutenticado));

    // O ambiente de uma rotina não se apaga, e a frase diz o que fazer; sem a rotina, ele se apaga.
    let vazio = api.criar_ambiente(credencial, &ambiente_chamado("Vazio")).expect("criar ambiente");
    let so_rotina =
        api.criar_rotina(credencial, &RotinaEntrada { ambiente_id: vazio.id.clone(), ..entrada.clone() }).expect("criar rotina");
    let recusada = api.apagar_ambiente(credencial, &vazio.id).expect_err("ambiente com rotina");
    assert_eq!(recusada, recusa(409, "ambiente_com_rotinas"));
    assert_eq!(mensagem_da_recusa(&recusada), "O ambiente tem rotina. Apague a rotina, ou leve-a a outro ambiente, antes de apagar este.");
    api.apagar_rotina(credencial, &so_rotina.id).expect("apagar a rotina do ambiente vazio");
    api.apagar_ambiente(credencial, &vazio.id).expect("o ambiente sem rotina se apaga");

    // Apagar: pela resposta, na hora, e o evento que chega depois só confirma.
    api.apagar_rotina(credencial, &rotina.id).expect("apagar a rotina");
    mesa.quadro.tirar_rotina(&rotina.id);
    assert_eq!(mesa.quadro.rotina(&rotina.id), None);
    mesa.receber_ate(
        &aparelho,
        "rotina apagada",
        |evento| matches!(evento, Evento::RotinaApagada { rotina_id } if *rotina_id == rotina.id),
    );
    assert_eq!(mesa.passos.last(), Some(&(Evento::RotinaApagada { rotina_id: rotina.id.clone() }, EfeitoNoQuadro::Mudou)));
    assert_eq!(api.apagar_rotina(credencial, &rotina.id), Err(recusa(404, "nao_encontrado")));
    assert!(mesa.fotografar(&aparelho));
    assert!(mesa.quadro.rotinas().is_empty());
}

#[test]
fn bot_revisor_no_template_e_revisao_da_tarefa_no_contrato() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let executor = aparelho.criar_bot("Dev");
    let revisor = aparelho.criar_bot("Revisor");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Projeto")).expect("criar ambiente");
    let mut mesa = Mesa::aberta(&aparelho);

    let campos = CamposTemplate {
        nome: "Revisado por bot".into(),
        instrucoes: "Entregue com testes.".into(),
        revisao: "bot".into(),
        revisor_bot_id: Some(revisor.id.clone()),
        revisor_template_id: Some("tplrevisor000001".into()),
    };
    let entrada = validar_template(&campos).expect("válido");
    let criado = api.criar_template(credencial, &entrada).expect("criar template com bot revisor");
    assert_eq!(criado.revisao, "bot");
    assert_eq!(criado.revisor_bot_id.as_deref(), Some(revisor.id.as_str()));
    assert_eq!(criado.revisor_template_id.as_deref(), Some("tplrevisor000001"));
    assert_eq!(revisao_na_lista_com_bots(&criado, &[executor.clone(), revisor.clone()]).as_deref(), Some("revisão por Revisor"));
    // O template do revisor fica protegido contra remoção enquanto estiver em uso.
    let erro = api.apagar_template(credencial, "tplrevisor000001").expect_err("referenciado pelo revisor");
    assert_eq!(erro, recusa(409, "template_em_uso"));
    assert!(mensagem_da_recusa(&erro).contains("revisão de outros templates"));

    // Uma tarefa com o template passa pelo bot revisor, lê o ambiente pelo gancho e conclui.
    let tarefa = api
        .criar_tarefa(credencial, &ambiente.id, &tarefa_com_o_template(&criado, &executor, "Conferir", "!revisor-ler arquivo.txt"))
        .expect("criar tarefa");
    api.mover_tarefa(credencial, &tarefa.id, MovimentoDaTarefaPara::Pronta).expect("mover");
    mesa.receber_ate(
        &aparelho,
        "concluída pelo bot revisor",
        |evento| matches!(evento, Evento::TarefaSalva { tarefa: salva } if salva.id == tarefa.id && salva.coluna == ColunaDaTarefa::Concluida),
    );
    let passagens = api.listar_passagens(credencial, &tarefa.id).expect("passagens").passagens;
    assert_eq!(passagens.last().and_then(|p| p.nota.as_deref()), Some("ferramenta permitida: arquivo.txt"));

    // Editar para "Sem revisão" limpa os dois campos do revisor e libera o template do revisor.
    let sem = validar_template(&CamposTemplate {
        revisao: "nenhuma".into(),
        revisor_bot_id: None,
        revisor_template_id: None,
        ..campos_do_template(&criado)
    })
    .expect("válido");
    let edicao = edicao_do_template(&criado, &sem).expect("mudou");
    let limpo = api.editar_template(credencial, &criado.id, &edicao).expect("limpar revisão");
    assert_eq!((limpo.revisao.as_str(), limpo.revisor_bot_id, limpo.revisor_template_id), ("nenhuma", None, None));
    api.apagar_template(credencial, "tplrevisor000001").expect("sem referência, a exclusão passa");
}

#[test]
fn paginacao_de_tarefas_arquivadas_e_fallback_para_servidor_anterior() {
    let servidor = ServidorDeTeste::subir();
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);
    let bot = aparelho.criar_bot("Scout");
    let ambiente = api.criar_ambiente(credencial, &ambiente_chamado("Arquivo")).expect("criar ambiente");

    let ativa = api.criar_tarefa(credencial, &ambiente.id, &tarefa_de(&bot, "Ativa", "")).expect("ativa");
    let mut ids_arquivadas = Vec::new();
    for nome in ["Arq 1", "Arq 2", "Arq 3"] {
        let tarefa = api.criar_tarefa(credencial, &ambiente.id, &tarefa_de(&bot, nome, "")).expect("criar");
        let arquivada = api.arquivar_tarefa(credencial, &tarefa.id).expect("arquivar");
        ids_arquivadas.push(arquivada.id);
    }

    let p1 = api.listar_tarefas_arquivadas(credencial, &ambiente.id, None, Some(2)).expect("página 1");
    assert_eq!(p1.tarefas.len(), 2);
    assert!(p1.tem_mais);
    assert!(p1.tarefas.iter().all(|t| t.id != ativa.id && t.arquivada_em.is_some()));

    let cursor = cursor_das_arquivadas(&p1.tarefas).expect("cursor");
    let p2 = api.listar_tarefas_arquivadas(credencial, &ambiente.id, Some(&cursor), Some(2)).expect("página 2");
    assert_eq!(p2.tarefas.len(), 1);
    assert!(!p2.tem_mais);

    let mut todas: Vec<String> = p1.tarefas.into_iter().chain(p2.tarefas).map(|t| t.id).collect();
    todas.sort();
    ids_arquivadas.sort();
    assert_eq!(todas, ids_arquivadas);

    // Num servidor anterior à rota paginada (`404 nao_encontrado`), `buscar_arquivadas` cai para `?arquivadas=1`.
    let arquivada_antiga = format!(
        r#"{{"id":"tarefaantiga0001","ambienteId":"amb0000000000001","botId":"{}","templateId":null,"titulo":"Antiga","descricao":"","prioridade":1,"coluna":"concluida","desfecho":"completa","tentativas":1,"prontaEm":1,"arquivadaEm":50,"criadaEm":1,"atualizadaEm":50}}"#,
        bot.id
    );
    let ativa_antiga = format!(
        r#"{{"id":"tarefaantiga0002","ambienteId":"amb0000000000001","botId":"{}","templateId":null,"titulo":"Ativa","descricao":"","prioridade":1,"coluna":"backlog","desfecho":null,"tentativas":0,"prontaEm":null,"arquivadaEm":null,"criadaEm":2,"atualizadaEm":2}}"#,
        bot.id
    );
    let falso = ServidorFalso::subir(move |_, pedido| match pedido.linha.split(' ').nth(1).unwrap_or_default() {
        "/v1/ambientes/amb0000000000001/tarefas/arquivadas" => RespostaFalsa::json(404, NAO_ENCONTRADO),
        "/v1/ambientes/amb0000000000001/tarefas?arquivadas=1" => {
            RespostaFalsa::json(200, &format!(r#"{{"tarefas":[{ativa_antiga},{arquivada_antiga}]}}"#))
        }
        _ => RespostaFalsa::json(404, NAO_ENCONTRADO),
    });
    let cred_falsa = Credencial { servidor: falso.base.clone(), token: "x".repeat(43) };
    let fallback = buscar_arquivadas(api, &cred_falsa, "amb0000000000001", None).expect("fallback");
    assert!(!fallback.tem_mais);
    assert_eq!(fallback.tarefas.len(), 1);
    assert_eq!(fallback.tarefas[0].id, "tarefaantiga0001");
}

#[test]
fn integracao_google_pelo_cliente_contra_o_servidor() {
    use awikabot_cliente::contrato::{
        AtualizarPermissoesGoogleDoBot, ConclusaoOAuthGoogle, InicioOAuthGoogle, OperacaoGoogle, OperacaoGoogleModo, ServicoGoogle,
        SolicitacaoServicoGoogle,
    };

    // O segredo do código OAuth nunca aparece em `{:?}`.
    let conclusao = ConclusaoOAuthGoogle { codigo: "codigo-secreto-oauth".into(), estado: "estado-secreto-oauth-1234".into() };
    let depuracao = format!("{conclusao:?}");
    assert!(!depuracao.contains("codigo-secreto-oauth"));
    assert!(!depuracao.contains("estado-secreto-oauth"));

    let servidor = ServidorDeTeste::subir_com(&[("AWIKA_GOOGLE_CLIENT_ID", "cliente-ficticio-contrato")]);
    let aparelho = Aparelho::parear(&servidor);
    let (api, credencial) = (&aparelho.api, &aparelho.credencial);

    let estado = api.integracao_google(credencial).expect("estado inicial do Google");
    assert!(!estado.conectada);
    assert!(estado.oauth_configurado);
    assert_eq!(estado.servicos_conectados, 0);
    assert_eq!(estado.servicos.len(), 6);

    let inicio = api
        .iniciar_oauth_google(
            credencial,
            &InicioOAuthGoogle {
                servicos: vec![SolicitacaoServicoGoogle { servico: ServicoGoogle::Calendar, leitura: true, escrita: false }],
                redirect_uri: "http://127.0.0.1:43210/callback".into(),
            },
        )
        .expect("iniciar OAuth PKCE");
    assert!(inicio.url_autorizacao.contains("code_challenge_method=S256"));
    assert_eq!(inicio.escopos_solicitados.len(), 1);

    let bot = aparelho.criar_bot("Agendador");
    assert_eq!(bot.servicos_google, None);
    let permissoes = api.permissoes_google_do_bot(credencial, &bot.id).expect("permissões iniciais");
    assert_eq!(permissoes.permissoes.len(), 6);
    assert!(permissoes.permissoes.iter().all(|p| !p.leitura && !p.escrita));

    let atualizadas = api
        .atualizar_permissoes_google_do_bot(
            credencial,
            &bot.id,
            &AtualizarPermissoesGoogleDoBot {
                permissoes: vec![SolicitacaoServicoGoogle { servico: ServicoGoogle::Calendar, leitura: true, escrita: false }],
            },
        )
        .expect("atualizar permissões");
    assert!(atualizadas.permissoes.iter().any(|p| p.servico == ServicoGoogle::Calendar && p.leitura && !p.escrita));

    // O bot na lista passa a exibir os serviços Google ativos.
    let bots = api.listar_bots(credencial).expect("listar bots").bots;
    assert_eq!(bots.iter().find(|b| b.id == bot.id).and_then(|b| b.servicos_google.clone()), Some(vec![ServicoGoogle::Calendar]));

    // Sem conta conectada, a execução é recusada com 409 conta_desconectada.
    let execucao = api.executar_operacao_google(
        credencial,
        &bot.id,
        &OperacaoGoogle {
            servico: ServicoGoogle::Calendar,
            modo: OperacaoGoogleModo::Leitura,
            operacao: "listar_eventos".into(),
            destino: "primary".into(),
            resumo_acao: None,
            aprovacao_id: None,
            parametros: None,
        },
    );
    assert_eq!(execucao, Err(recusa(409, "conta_desconectada")));

    assert!(api.listar_aprovacoes_google(credencial).expect("aprovações pendentes").aprovacoes.is_empty());
    let desconectada = api.desconectar_google(credencial).expect("desconectar");
    assert!(desconectada.desconectada);
}
