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
    AcessoDoMotorAssinatura, Ambiente, AmbienteEntrada, Aprovacao, AprovacaoEstado, Bot, BotEdicao, BotEntrada, ColunaDaTarefa,
    DecisaoAprovacao, DecisaoAprovacaoDecisao, Evento, ListaMensagens, MOTOR_PADRAO, Mensagem, MensagemEstado, MensagemPapel, ModoDeAcesso,
    MotorDoCatalogoFamilia, MotorDoCatalogoPapeis, MovimentoDaTarefa, MovimentoDaTarefaPara, PedidoPareamento, PedidoTurno, SaudeStatus,
    Tarefa, TarefaEntrada, VERSAO_PROTOCOLO, limites,
};
use awikabot_cliente::conversa::{Conversa, Efeito};
use awikabot_cliente::fluxo::{Conexao, FimDoFluxo, Sinal, seguir};
use awikabot_cliente::formulario_bot::{CamposBot, campos_do_bot, edicao_do_bot, validar_bot};
use awikabot_cliente::lista_de_bots::ListaDeBots;
use awikabot_cliente::motores::{Depois, Motores, Operacao};
use awikabot_cliente::servidor_de_teste::{ServidorDeTeste, enviar_direto, obter_direto};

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
    let so_o_nome = BotEdicao { nome: Some("Batedor".into()), instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None };
    let renomeado = api.editar_bot(credencial, &bot.id, &so_o_nome).expect("editar o nome");
    assert_eq!(campos(&renomeado), ("Batedor".into(), "Seja breve.".into(), None));
    assert_eq!((renomeado.id.as_str(), renomeado.criado_em, renomeado.turno_ativo), (bot.id.as_str(), bot.criado_em, false));
    assert!(renomeado.atualizado_em >= bot.atualizado_em);
    assert_eq!(aparelho.bot_salvo(), renomeado);

    // Instruções e modelo juntos.
    let com_modelo = BotEdicao {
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
    let sem_modelo = BotEdicao { nome: None, instrucoes: None, modelo: Some(None), esforco: None, cor: None, acesso: None };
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
    let acima = BotEdicao { nome: Some("😀".repeat(61)), instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None };
    assert_eq!(api.editar_bot(credencial, &bot.id, &acima), Err(recusa(400, "dados_invalidos")));

    // Recusas: o que o servidor não aceita, e o que nem sai do cliente.
    let opcao_de_linha_de_comando =
        BotEdicao { nome: None, instrucoes: None, modelo: Some(Some("--flag".into())), esforco: None, cor: None, acesso: None };
    assert_eq!(api.editar_bot(credencial, &bot.id, &opcao_de_linha_de_comando), Err(recusa(400, "dados_invalidos")));
    let vazia = BotEdicao { nome: None, instrucoes: None, modelo: None, esforco: None, cor: None, acesso: None };
    assert_eq!(api.editar_bot(credencial, &bot.id, &vazia), Err(recusa(400, "dados_invalidos")));
    assert_eq!(api.editar_bot(credencial, ID_QUE_NAO_EXISTE, &so_o_nome), Err(recusa(404, "nao_encontrado")));
    assert_eq!(api.editar_bot(credencial, "../dispositivo", &so_o_nome), Err(ErroApi::IdInvalido));
    assert_eq!(api.editar_bot(&aparelho.token_errado(), &bot.id, &so_o_nome), Err(ErroApi::NaoAutenticado));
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
            &BotEntrada { nome: "Antigo".into(), instrucoes: None, modelo: None, motor: None, esforco: None, cor: None, acesso: None },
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
    let baixo = BotEdicao { nome: None, instrucoes: None, modelo: None, esforco: Some(Some("low".into())), cor: None, acesso: None };
    assert_eq!(api.editar_bot(credencial, &bot.id, &baixo).expect("esforço baixo").esforco.as_deref(), Some("low"));
    aparelho.bot_salvo();
    let padrao = BotEdicao { nome: None, instrucoes: None, modelo: None, esforco: Some(None), cor: None, acesso: None };
    let no_padrao = api.editar_bot(credencial, &bot.id, &padrao).expect("esforço padrão");
    assert_eq!((no_padrao.esforco.as_deref(), no_padrao.motor.as_str()), (None, MOTOR_PADRAO));
    let invalido = BotEdicao { nome: None, instrucoes: None, modelo: None, esforco: Some(Some("turbo".into())), cor: None, acesso: None };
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

// --- Etapa 8: a esteira vista pelo cliente que ainda não tem quadro ---------------------------

// O cliente ainda não tem pedido de ambiente nem de tarefa: o teste os faz direto, com o token do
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
    enviar_direto(credencial, &format!("/v1/tarefas/{}/mover", tarefa.id), &MovimentoDaTarefa { para: MovimentoDaTarefaPara::Pronta })
}

#[test]
fn turno_de_tarefa_visto_pelo_cliente_sem_quadro() {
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

    // O pedido da tarefa está na lista de pendentes, deixa o bot "aguardando aprovação" e vira
    // cartão no fim da conversa do bot que a executa.
    let pedida = tela.aprovacoes.do_bot(&bot.id).into_iter().find(|aprovacao| aprovacao.estado == AprovacaoEstado::Pendente).cloned();
    let pedida = pedida.expect("o pedido da tarefa");
    assert_eq!(
        (pedida.tarefa_id.as_deref(), pedida.mensagem_id.as_str(), pedida.ferramenta.as_str(), pedida.resumo.as_str()),
        (Some(tarefa.id.as_str()), mensagem_da_tarefa.as_str(), "Bash", "echo esteira")
    );
    assert_eq!(api.listar_aprovacoes(credencial).expect("pendentes").aprovacoes, vec![pedida.clone()]);
    assert_eq!(situacao_do_bot(tela.bot(&bot.id), &tela.aprovacoes), Some(Situacao::AguardandoAprovacao));
    let itens = intercalar(&tela.conversa.mensagens, &tela.aprovacoes.do_bot(&bot.id));
    assert_eq!(itens.len(), 3);
    assert_eq!(itens.last(), Some(&Item::Aprovacao(&pedida)));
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
    // Resolvido, o cartão some da conversa do bot sem deixar linha: a mensagem dele não está ali.
    assert_eq!((&tela.conversa, tela.recargas), (&conversa_antes, 0));
    assert_eq!(tela.aprovacoes.obter(&pedida.id), Some(&aprovada));
    let itens = intercalar(&tela.conversa.mensagens, &tela.aprovacoes.do_bot(&bot.id));
    assert!(itens.iter().all(|item| matches!(item, Item::Mensagem(_))), "{itens:?}");
    // A página da conversa continua sem as mensagens e sem o pedido da tarefa; as duas mensagens
    // da tentativa e o pedido resolvido estão na página da tarefa.
    assert_eq!(api.listar_mensagens(credencial, &bot.id).expect("mensagens"), pagina_antes);
    let da_tarefa: ListaMensagens = obter_direto(credencial, &format!("/v1/tarefas/{}/mensagens", tarefa.id));
    let resumo: Vec<_> = da_tarefa.mensagens.iter().map(|mensagem| (mensagem.papel, mensagem.tarefa_id.as_deref())).collect();
    assert_eq!(resumo, vec![(MensagemPapel::Usuario, Some(tarefa.id.as_str())), (MensagemPapel::Bot, Some(tarefa.id.as_str()))]);
    assert_eq!(da_tarefa.aprovacoes, Some(vec![aprovada.clone()]));

    // Uma segunda tarefa, longa: o "Parar" do cliente de hoje, que é o do bot, para a tarefa.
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
