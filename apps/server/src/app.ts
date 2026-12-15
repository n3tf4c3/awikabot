import { Hono, type Context } from 'hono';
import { bodyLimit } from 'hono/body-limit';
import { streamSSE } from 'hono/streaming';
import {
  lerSkill,
  EsquemaAmbienteEdicao,
  EsquemaAmbienteEntrada,
  EsquemaConfiguracaoDoCanal,
  EsquemaDelegacao,
  EsquemaConsultaAoLider,
  EsquemaEnvioAoCanal,
  EsquemaNovoFluxoDoCanal,
  EsquemaParadaDoCanal,
  EsquemaRepasseDoCanal,
  EsquemaBotEdicao,
  EsquemaBotEntrada,
  EsquemaAvisoDoDispositivo,
  EsquemaAtualizarPermissoesGoogleDoBot,
  EsquemaChaveDoMotor,
  EsquemaConclusaoOAuthGoogle,
  EsquemaDecisaoAprovacao,
  EsquemaEscolhaDeAcesso,
  EsquemaInicioOAuthGoogle,
  EsquemaMovimentoDaTarefa,
  EsquemaOperacaoGoogle,
  EsquemaParadaDaTarefa,
  EsquemaPedidoPareamento,
  EsquemaPedidoTurno,
  EsquemaRotinaEdicao,
  EsquemaRotinaEntrada,
  EsquemaTarefaEdicao,
  EsquemaTarefaEntrada,
  EsquemaTemplateEdicao,
  EsquemaTemplateEntrada,
  INTERVALO_PING_MS,
  LIMITES,
  VERSAO_PROTOCOLO,
  type Bot,
  type Dispositivo,
  type InfoDoServidor,
  type ListaMensagens,
  type ListaPendencias,
  type ListaTarefasArquivadas,
  type ModoDeAcesso,
  type Saude,
} from '@awikabot/core';
import type { ZodType } from 'zod';
import { gravarPerfil, perfilDoBot, profissoes } from './profissoes';
import type { AcessosDosMotores } from './acessos';
import { apagarAmbiente, criarAmbiente, editarAmbiente, limiteDeAmbientesAtingido, listarAmbientes, obterAmbiente } from './ambientes';
import type { GestorDeAprovacoes } from './aprovacoes';
import { emTransacao, type Banco } from './banco';
import {
  criarBot,
  editarBot,
  esquecerSessoesDoMotor,
  gravarSessaoMotor,
  listarBots,
  obterBot,
  paraContrato,
  type BotInterno,
} from './bots';
import { CATALOGO, catalogoDoServidor, esforcoValido, motorDoCatalogo, motorParaCriarBot } from './catalogo';
import {
  configurarCanal, delegarPorFuncao, enviarAoCanal, perfilEmUso, equipeDoCanal, lerCanal, pararNoCanal, repassarNoCanal, salvarFluxoDoCanal, type ResultadoCanal,
} from './canais';
import { listarMensagens, listarMensagensDaTarefa } from './conversa';
import {
  autenticar,
  dispositivoAtivo,
  gravarEnderecoDeAviso,
  origemDoPedido,
  parear,
  revogar,
  type LimitadorDeTentativas,
} from './dispositivos';
import type { Esteira } from './esteira';
import { FilaDeEventos, type Barramento, type LimitesDaFila } from './eventos';
import type { ErroIntegracaoGoogle, GestorIntegracaoGoogle } from './google';
import { listarPendencias } from './pendencias';
import {
  apagarRotina,
  criarRotina,
  dispararRotina,
  editarRotina,
  limiteDeRotinasAtingido,
  listarExecucoes,
  listarRotinas,
  obterRotina,
  type ResultadoDeRotina,
} from './rotinas';
import {
  arquivarTarefa,
  criarTarefa,
  editarTarefa,
  esquecerSessoesDasTarefas,
  esquecerSessoesDasTarefasDoMotor,
  lerCursorDeArquivadas,
  listarPassagens,
  listarTarefas,
  listarTarefasArquivadas,
  moverTarefa,
  obterTarefa,
  tarefaParaContrato,
  templateEmUso,
  type ResultadoDeTarefa,
} from './tarefas';
import { apagarTemplate, criarTemplate, editarTemplate, limiteDeTemplatesAtingido, listarTemplates } from './templates';
import type { GestorDeTurnos } from './turnos';

export interface Dependencias {
  versao: string;
  pastaDePerfis?: string;
  banco: Banco;
  barramento: Barramento;
  turnos: GestorDeTurnos;
  /** A fila das tarefas. É a mesma que o gestor de turnos chama quando um turno termina. */
  esteira: Esteira;
  /**
   * A agenda das rotinas. As rotas de rotina leem a hora dela, com que o próximo horário é
   * calculado, e pedem que ela olhe o próximo horário de novo depois de cada mudança.
   */
  agenda: { agora(): number; reprogramar(): void };
  aprovacoes: GestorDeAprovacoes;
  limitador: LimitadorDeTentativas;
  /** O acesso de cada motor (`acessos.ts`). Sem ele, as rotas de `/v1/motores` respondem 404. */
  acessos?: AcessosDosMotores;
  /** Plano de controle e conector isolado da integração Google (`google.ts`). */
  google?: GestorIntegracaoGoogle;
  /** Motores ainda não prontos em que este servidor aceita criar bot (`AWIKA_MOTORES_EM_PROVA`). */
  motoresEmProva?: readonly string[];
  /** Intervalo do sinal de vida do fluxo de eventos. Menor nos testes. */
  intervaloPingMs?: number;
  /** Quanto a fila de cada app conectado ao fluxo de eventos guarda. Menor nos testes. */
  limitesDaFilaDeEventos?: LimitesDaFila;
}

/** O que o Hono guarda em cada pedido. Não é o ambiente da esteira, que é o `Ambiente` do contrato. */
type AmbienteDoHono = { Variables: { dispositivo: Dispositivo; token: string } };
type Contexto = Context<AmbienteDoHono>;

/** O maior texto de turno, no pior caso de UTF-8, mais folga para o JSON em volta. */
const CORPO_MAXIMO = LIMITES.texto * 4 + 4096;

async function lerCorpo<T>(c: Contexto, esquema: ZodType<T>, seVazio?: T): Promise<{ dados: T } | { resposta: Response }> {
  let bruto: unknown;
  try {
    const texto = await c.req.text();
    bruto = texto === '' && seVazio !== undefined ? seVazio : JSON.parse(texto);
  } catch {
    return { resposta: c.json({ erro: 'json_invalido' }, 400) };
  }
  const lido = esquema.safeParse(bruto);
  if (!lido.success) return { resposta: c.json({ erro: 'dados_invalidos' }, 400) };
  return { dados: lido.data };
}

function inteiroDaQuery(valor: string | undefined, minimo: number, maximo: number): number | null | 'invalido' {
  if (valor === undefined) return null;
  if (!/^\d{1,15}$/.test(valor)) return 'invalido';
  const numero = Number(valor);
  return numero >= minimo && numero <= maximo ? numero : 'invalido';
}

export function criarApp(deps: Dependencias): Hono<AmbienteDoHono> {
  const app = new Hono<AmbienteDoHono>();
  const intervaloPingMs = deps.intervaloPingMs ?? INTERVALO_PING_MS;
  // Versão e protocolo só saem na resposta do pareamento, para quem provou ter um código.
  const servidor = (): InfoDoServidor => ({ versao: deps.versao, protocolo: VERSAO_PROTOCOLO });

  app.use('*', async (c, next) => {
    await next();
    c.header('cache-control', 'no-store');
    c.header('x-content-type-options', 'nosniff');
    // A API só devolve JSON e um fluxo de eventos: nada aqui deve ser carregado ou emoldurado por uma página.
    c.header('content-security-policy', "default-src 'none'; frame-ancestors 'none'");
    c.header('x-frame-options', 'DENY');
    c.header('referrer-policy', 'no-referrer');
    // Só tem efeito quando a resposta chega por HTTPS, que é o caso do túnel.
    c.header('strict-transport-security', 'max-age=31536000');
  });
  app.onError((erro, c) => {
    console.error(`erro interno: ${erro.message}`);
    return c.json({ erro: 'erro_interno' }, 500);
  });
  app.notFound((c) => c.json({ erro: 'nao_encontrado' }, 404));

  // A saúde passa pelo banco: "ok" quer dizer que o servidor atende e que o banco responde, com as
  // tabelas do produto. A leitura de cada uma termina num banco vazio e falha se a tabela falta.
  app.get('/healthz', (c) => {
    try {
      deps.banco
        .prepare(
          'SELECT (SELECT 1 FROM dispositivos LIMIT 1), (SELECT 1 FROM codigos_pareamento LIMIT 1), (SELECT 1 FROM bots LIMIT 1), (SELECT 1 FROM mensagens LIMIT 1), (SELECT 1 FROM aprovacoes LIMIT 1), (SELECT 1 FROM templates LIMIT 1), (SELECT 1 FROM ambientes LIMIT 1), (SELECT 1 FROM tarefas LIMIT 1), (SELECT 1 FROM tarefa_passagens LIMIT 1), (SELECT 1 FROM rotinas LIMIT 1), (SELECT 1 FROM rotina_execucoes LIMIT 1), (SELECT 1 FROM canais LIMIT 1), (SELECT 1 FROM pedidos_canal LIMIT 1), (SELECT 1 FROM etapas_canal LIMIT 1), (SELECT 1 FROM fluxos_canal LIMIT 1), (SELECT 1 FROM perfis_bot LIMIT 1), (SELECT 1 FROM integracao_google LIMIT 1), (SELECT 1 FROM bot_permissoes_google LIMIT 1), (SELECT 1 FROM google_aprovacoes LIMIT 1)',
        )
        .get();
    } catch {
      return c.json({ erro: 'banco_indisponivel' }, 503);
    }
    return c.json({ status: 'ok' } satisfies Saude);
  });
  app.all('/healthz', (c) => {
    c.header('allow', 'GET');
    return c.json({ erro: 'metodo_nao_permitido' }, 405);
  });

  app.use('/v1/*', bodyLimit({ maxSize: CORPO_MAXIMO, onError: (c) => c.json({ erro: 'corpo_grande_demais' }, 413) }));

  // Único ponto sem token: troca um código de uso único pelo token do aparelho.
  app.post('/v1/parear', async (c) => {
    // O servidor do Node entrega a conexão ao Hono em `env.incoming`.
    const conexao = (c.env as { incoming?: { socket?: { remoteAddress?: string } } } | undefined)?.incoming?.socket?.remoteAddress;
    const origem = origemDoPedido(c.req.header('cf-connecting-ip'), conexao);
    if (deps.limitador.bloqueado(origem)) return c.json({ erro: 'muitas_tentativas' }, 429);
    const corpo = await lerCorpo(c, EsquemaPedidoPareamento);
    if ('resposta' in corpo) return corpo.resposta;
    // De novo depois da leitura: pedidos simultâneos passaram juntos pela conferência de cima. Daqui
    // até registrar a falha não há espera, então nenhum outro pedido se encaixa no meio.
    if (deps.limitador.bloqueado(origem)) return c.json({ erro: 'muitas_tentativas' }, 429);
    const pareado = parear(deps.banco, corpo.dados.codigo, corpo.dados.nome);
    if (!pareado) {
      deps.limitador.registrarFalha(origem);
      return c.json({ erro: 'codigo_invalido' }, 401);
    }
    return c.json({ token: pareado.token, dispositivo: pareado.dispositivo, servidor: servidor() });
  });

  // Daqui para baixo, tudo em /v1 exige o token de um aparelho pareado e não revogado.
  app.use('/v1/*', async (c, next) => {
    const token = /^Bearer ([A-Za-z0-9_-]{43,64})$/.exec(c.req.header('authorization') ?? '')?.[1];
    const dispositivo = token ? autenticar(deps.banco, token) : null;
    if (!token || !dispositivo) return c.json({ erro: 'nao_autenticado' }, 401);
    c.set('dispositivo', dispositivo);
    c.set('token', token);
    await next();
  });

  // "Desparear": o próprio aparelho invalida o token dele no servidor.
  app.delete('/v1/dispositivo', (c) => {
    revogar(deps.banco, c.get('dispositivo').id);
    return c.body(null, 204);
  });

  // O endereço de aviso push deste aparelho: com ele, o pedido de aprovação chega com o app fechado.
  app.put('/v1/dispositivo/aviso', async (c) => {
    const corpo = await lerCorpo(c, EsquemaAvisoDoDispositivo);
    if ('resposta' in corpo) return corpo.resposta;
    // O aparelho pode ter sido revogado enquanto o corpo chegava: a gravação confere de novo e recusa.
    if (!gravarEnderecoDeAviso(deps.banco, c.get('dispositivo').id, corpo.dados.endereco)) {
      return c.json({ erro: 'nao_autenticado' }, 401);
    }
    return c.body(null, 204);
  });

  app.delete('/v1/dispositivo/aviso', (c) => {
    if (!gravarEnderecoDeAviso(deps.banco, c.get('dispositivo').id, null)) return c.json({ erro: 'nao_autenticado' }, 401);
    return c.body(null, 204);
  });

  // O que o app oferece nas listas do formulário. O modelo é sugestão; o motor e o esforço, não.
  app.get('/v1/catalogo', (c) => c.json(catalogoDoServidor(deps.motoresEmProva)));

  // O acesso de cada motor: a assinatura ou uma chave de API. A chave entra por aqui e nenhuma
  // resposta a devolve: todas levam só o acesso, com `chaveGuardada`.
  app.get('/v1/motores/acessos', (c) => {
    if (!deps.acessos) return c.json({ erro: 'nao_encontrado' }, 404);
    return c.json({ acessos: deps.acessos.listar() });
  });

  // O Codex e os motores isolados separam as sessões por acesso. Trocá-lo enquanto um bot
  // responde deixaria o turno gravar a sessão de uma pasta que o turno seguinte não lê.
  // `ativo` vale para o turno da conversa e para a tarefa que o bot roda.
  const motorEmUso = (motor: string): boolean =>
    !!deps.acessos?.trocaAsConversas(motor) && listarBots(deps.banco).some((bot) => bot.motor === motor && deps.turnos.ativo(bot.id));

  // A conversa de cada tarefa com o modelo mora na mesma pasta que a do bot que a executa: quando a
  // dos bots se perde, a das tarefas deles também.
  const esquecerSessoesDoMotorEDasTarefas = (motor: string): void => {
    // O modo fica em arquivo. Confirmar primeiro a limpeza no SQLite: mesmo com queda
    // entre os dois, nenhuma conversa fica apontando para a pasta errada.
    emTransacao(deps.banco, () => {
      esquecerSessoesDoMotor(deps.banco, motor);
      esquecerSessoesDasTarefasDoMotor(deps.banco, motor);
    });
  };

  /** O bot como sai pela API: ocupado se roda um turno, e com a tarefa, se o turno é de uma. */
  const botDoContrato = (bot: BotInterno): Bot => paraContrato(bot, deps.turnos.ativo(bot.id), deps.turnos.tarefaAtiva(bot.id));

  app.put('/v1/motores/:id/acesso', async (c) => {
    const acessos = deps.acessos;
    if (!acessos) return c.json({ erro: 'nao_encontrado' }, 404);
    const corpo = await lerCorpo(c, EsquemaEscolhaDeAcesso);
    if ('resposta' in corpo) return corpo.resposta;
    const motor = c.req.param('id');
    if (!acessos.acesso(motor)) return c.json({ erro: 'nao_encontrado' }, 404);
    if (motorEmUso(motor)) return c.json({ erro: 'motor_em_uso' }, 409);
    const escolhido = acessos.escolher(motor, corpo.dados.modo, esquecerSessoesDoMotorEDasTarefas);
    if (escolhido === 'nao_encontrado') return c.json({ erro: 'nao_encontrado' }, 404);
    if (escolhido === 'sem_chave') return c.json({ erro: 'sem_chave' }, 409);
    return c.json(escolhido.acesso);
  });

  app.put('/v1/motores/:id/chave', async (c) => {
    const acessos = deps.acessos;
    if (!acessos) return c.json({ erro: 'nao_encontrado' }, 404);
    const corpo = await lerCorpo(c, EsquemaChaveDoMotor);
    if ('resposta' in corpo) return corpo.resposta;
    const motor = c.req.param('id');
    if (!acessos.acesso(motor)) return c.json({ erro: 'nao_encontrado' }, 404);
    if (motorEmUso(motor)) return c.json({ erro: 'motor_em_uso' }, 409);
    const guardado = await acessos.guardarChave(motor, corpo.dados.chave);
    if (guardado === 'terminal_em_uso') return c.json({ erro: guardado }, 409);
    if (guardado === 'nao_encontrado') return c.json({ erro: 'nao_encontrado' }, 404);
    if (guardado === 'falhou') return c.json({ erro: 'chave_nao_guardada' }, 500);
    return c.json(guardado);
  });

  app.delete('/v1/motores/:id/chave', (c) => {
    const acessos = deps.acessos;
    if (!acessos) return c.json({ erro: 'nao_encontrado' }, 404);
    const motor = c.req.param('id');
    if (!acessos.acesso(motor)) return c.json({ erro: 'nao_encontrado' }, 404);
    if (motorEmUso(motor)) return c.json({ erro: 'motor_em_uso' }, 409);
    const apagado = acessos.apagarChave(motor, esquecerSessoesDoMotorEDasTarefas);
    if (apagado === 'nao_encontrado') return c.json({ erro: 'nao_encontrado' }, 404);
    return c.json(apagado.acesso);
  });

  app.get('/v1/profissoes', (c) => c.json({ profissoes }));
  app.get('/v1/bots/:id/perfil', (c) => {
    const perfil = perfilDoBot(deps.banco, c.req.param('id'));
    c.header('Cache-Control', 'no-store');
    return perfil ? c.json(perfil) : c.json({ erro: 'nao_encontrado' }, 404);
  });

  app.get('/v1/bots', (c) =>
    c.json({ bots: listarBots(deps.banco).map(botDoContrato) }),
  );

  // O acesso que um bot escolhe para si só vale num motor que tem acesso a escolher, e a chave, só
  // depois de guardada para o motor dele: um bot criado para a chave que não existe falharia todo turno.
  const acessoDoBotRecusado = (motor: string, acesso: ModoDeAcesso | null): 'dados_invalidos' | 'sem_chave' | null => {
    if (acesso === null) return null;
    const doMotor = deps.acessos?.acesso(motor);
    if (!doMotor) return 'dados_invalidos';
    return acesso === 'chave' && !doMotor.chaveGuardada ? 'sem_chave' : null;
  };

  app.post('/v1/bots', async (c) => {
    const corpo = await lerCorpo(c, EsquemaBotEntrada);
    if ('resposta' in corpo) return corpo.resposta;
    // Um modelo fora da lista do catálogo vale; um motor ou um esforço que o servidor não sabe rodar, não.
    const motor = motorParaCriarBot(corpo.dados.motor, CATALOGO, deps.motoresEmProva ?? []);
    if (!motor || !esforcoValido(motor, corpo.dados.esforco)) return c.json({ erro: 'dados_invalidos' }, 400);
    const recusa = acessoDoBotRecusado(motor.id, corpo.dados.acesso);
    if (recusa) return c.json({ erro: recusa }, recusa === 'sem_chave' ? 409 : 400);
    const perfil = corpo.dados.perfil;
    if (perfil && !lerSkill(perfil.skill)) return c.json({ erro: 'formato_skill_invalido' }, 400);
    if (perfil && perfil.versao !== 0) return c.json({ erro: 'perfil_desatualizado' }, 409);
    const bot = emTransacao(deps.banco, () => {
      const criado = criarBot(deps.banco, corpo.dados);
      if (perfil) gravarPerfil(deps.banco, criado.id, perfil, deps.pastaDePerfis);
      return botDoContrato(perfil ? obterBot(deps.banco, criado.id)! : criado);
    });
    deps.barramento.publicar({ tipo: 'bot_salvo', bot });
    return c.json(bot, 201);
  });

  app.patch('/v1/bots/:id', async (c) => {
    const corpo = await lerCorpo(c, EsquemaBotEdicao);
    if ('resposta' in corpo) return corpo.resposta;
    const atual = obterBot(deps.banco, c.req.param('id'));
    if (!atual) return c.json({ erro: 'nao_encontrado' }, 404);
    // O esforço é conferido contra o motor do bot, que a edição não muda. Voltar ao padrão sempre vale.
    const motor = motorDoCatalogo(atual.motor);
    const esforco = corpo.dados.esforco;
    if (esforco !== undefined && esforco !== null && !(motor && esforcoValido(motor, esforco))) {
      return c.json({ erro: 'dados_invalidos' }, 400);
    }
    // O acesso só é conferido quando a edição o troca: o bot que já roda pela chave continua editável
    // depois de a chave ser apagada, e é pela edição que ele sai dela.
    const acesso = corpo.dados.acesso;
    const trocaDeAcesso = acesso !== undefined && acesso !== atual.acesso;
    let esquecerSessao = false;
    if (trocaDeAcesso) {
      const recusa = acessoDoBotRecusado(atual.motor, acesso);
      if (recusa) return c.json({ erro: recusa }, recusa === 'sem_chave' ? 409 : 400);
      // Quando cada acesso guarda as conversas numa pasta, o bot que muda de um para o outro começa
      // uma conversa nova com o modelo, e a troca espera o turno dele terminar, que ainda grava a sessão.
      const muda =
        !!deps.acessos?.trocaAsConversas(atual.motor) &&
        deps.acessos?.acessoEfetivo(atual.motor, atual.acesso) !== deps.acessos?.acessoEfetivo(atual.motor, acesso);
      if (muda && deps.turnos.ativo(atual.id)) return c.json({ erro: 'turno_em_andamento' }, 409);
      esquecerSessao = muda;
    }
    const perfil = corpo.dados.perfil;
    if (perfil) {
      if (!lerSkill(perfil.skill)) return c.json({ erro: 'formato_skill_invalido' }, 400);
      if (perfil.versao !== (atual.especialidade?.versao ?? 0)) return c.json({ erro: 'perfil_desatualizado' }, 409);
      if (deps.turnos.ativo(atual.id) || perfilEmUso(deps.banco, atual.id)) return c.json({ erro: 'perfil_em_uso' }, 409);
      esquecerSessao = true;
    }
    const editado = emTransacao(deps.banco, () => {
      if (perfil) gravarPerfil(deps.banco, atual.id, perfil, deps.pastaDePerfis);
      const salvo = editarBot(deps.banco, atual.id, corpo.dados);
      if (salvo && esquecerSessao) {
        gravarSessaoMotor(deps.banco, salvo.id, null);
        esquecerSessoesDasTarefas(deps.banco, salvo.id);
      }
      return salvo;
    });
    if (!editado) return c.json({ erro: 'nao_encontrado' }, 404);
    const bot = botDoContrato(editado);
    deps.barramento.publicar({ tipo: 'bot_salvo', bot });
    return c.json(bot);
  });

  // Os templates: o papel de um bot numa tarefa. Qualquer aparelho pareado os lê e os muda.
  app.get('/v1/templates', (c) => c.json({ templates: listarTemplates(deps.banco) }));

  app.post('/v1/templates', async (c) => {
    const corpo = await lerCorpo(c, EsquemaTemplateEntrada);
    if ('resposta' in corpo) return corpo.resposta;
    // A conta vem depois do corpo, no mesmo trecho síncrono da gravação: dois pedidos juntos não passam do teto.
    if (limiteDeTemplatesAtingido(deps.banco)) return c.json({ erro: 'limite_de_templates' }, 409);
    const criado = criarTemplate(deps.banco, corpo.dados);
    if (!criado.ok) return c.json({ erro: criado.motivo }, 400);
    deps.barramento.publicar({ tipo: 'template_salvo', template: criado.template });
    return c.json(criado.template, 201);
  });

  app.patch('/v1/templates/:id', async (c) => {
    const corpo = await lerCorpo(c, EsquemaTemplateEdicao);
    if ('resposta' in corpo) return corpo.resposta;
    const editado = editarTemplate(deps.banco, c.req.param('id'), corpo.dados);
    if (!editado.ok) return c.json({ erro: editado.motivo }, editado.motivo === 'nao_encontrado' ? 404 : 400);
    deps.barramento.publicar({ tipo: 'template_salvo', template: editado.template });
    // Uma tarefa em Revisão pode estar esperando o bot revisor que acabou de ser trocado aqui.
    deps.esteira.despachar();
    return c.json(editado.template);
  });

  app.delete('/v1/templates/:id', (c) => {
    const id = c.req.param('id');
    // O template de uma tarefa viva fica: a tentativa seguinte dela rodaria sem o papel escolhido.
    if (templateEmUso(deps.banco, id)) return c.json({ erro: 'template_em_uso' }, 409);
    if (!apagarTemplate(deps.banco, id)) return c.json({ erro: 'nao_encontrado' }, 404);
    deps.barramento.publicar({ tipo: 'template_apagado', templateId: id });
    return c.body(null, 204);
  });

  // Os ambientes: cada um é uma pasta de trabalho no servidor, de onde as tarefas dele rodam. O app
  // manda só o nome; a pasta sai do id, que o servidor gera.
  app.get('/v1/ambientes', (c) => c.json({ ambientes: listarAmbientes(deps.banco) }));

  app.post('/v1/ambientes', async (c) => {
    const corpo = await lerCorpo(c, EsquemaAmbienteEntrada);
    if ('resposta' in corpo) return corpo.resposta;
    // Como nos templates: a conta e a gravação no mesmo trecho síncrono, depois do corpo.
    if (limiteDeAmbientesAtingido(deps.banco)) return c.json({ erro: 'limite_de_ambientes' }, 409);
    const ambiente = criarAmbiente(deps.banco, corpo.dados);
    deps.barramento.publicar({ tipo: 'ambiente_salvo', ambiente });
    return c.json(ambiente, 201);
  });

  app.patch('/v1/ambientes/:id', async (c) => {
    const corpo = await lerCorpo(c, EsquemaAmbienteEdicao);
    if ('resposta' in corpo) return corpo.resposta;
    const ambiente = editarAmbiente(deps.banco, c.req.param('id'), corpo.dados);
    if (!ambiente) return c.json({ erro: 'nao_encontrado' }, 404);
    deps.barramento.publicar({ tipo: 'ambiente_salvo', ambiente });
    return c.json(ambiente);
  });

  // Só o ambiente sem tarefa se apaga, e a pasta dele fica no disco: o servidor nunca a apaga.
  app.delete('/v1/ambientes/:id', (c) => {
    const id = c.req.param('id');
    const apagado = apagarAmbiente(deps.banco, id);
    if (apagado === 'nao_encontrado') return c.json({ erro: 'nao_encontrado' }, 404);
    if (apagado === 'ambiente_com_tarefas' || apagado === 'ambiente_com_rotinas') return c.json({ erro: apagado }, 409);
    deps.barramento.publicar({ tipo: 'ambiente_apagado', ambienteId: id });
    return c.body(null, 204);
  });

  // Cada mensagem tem uma chave do cliente. A fila é avisada só depois da gravação atômica.
  const baseCanal = '/v1/ambientes/:id/canal';
  app.get(baseCanal, (c) => {
    const id = c.req.param('id');
    if (!obterAmbiente(deps.banco, id)) return c.json({ erro: 'nao_encontrado' }, 404);
    return c.json(lerCanal(deps.banco, id));
  });

  function gravarNoCanal<T>(sufixo: string, esquema: ZodType<T>, gravar: (banco: Banco, id: string, dados: T) => ResultadoCanal) {
    app.post(baseCanal + sufixo, async (c) => {
      const corpo = await lerCorpo(c, esquema);
      if ('resposta' in corpo) return corpo.resposta;
      const id = c.req.param('id')!;
      if (!obterAmbiente(deps.banco, id)) return c.json({ erro: 'nao_encontrado' }, 404);
      const resultado = gravar(deps.banco, id, corpo.dados);
      if ('erro' in resultado) return c.json({ erro: resultado.erro }, 409);
      if (resultado.tarefa) {
        const tarefa = resultado.tarefa;
        if (tarefa.coluna === 'rodando') deps.turnos.pararTarefa(tarefa.id, tarefa.tentativas);
        deps.barramento.publicar({ tipo: 'tarefa_salva', tarefa: tarefaParaContrato(tarefa) });
        deps.esteira.despachar();
      }
      return c.json(lerCanal(deps.banco, id));
    });
  }
  gravarNoCanal('', EsquemaConfiguracaoDoCanal, configurarCanal);
  gravarNoCanal('/pedidos', EsquemaEnvioAoCanal, enviarAoCanal);
  gravarNoCanal('/repassar', EsquemaRepasseDoCanal, repassarNoCanal);
  gravarNoCanal('/fluxos', EsquemaNovoFluxoDoCanal, salvarFluxoDoCanal);
  gravarNoCanal('/parar', EsquemaParadaDoCanal, pararNoCanal);

  app.post('/v1/ambientes/:id/canal/distribuir', async (c) => {
    const corpo = await lerCorpo(c, EsquemaDelegacao);
    if ('resposta' in corpo) return corpo.resposta;
    const id = c.req.param('id');
    if (!obterAmbiente(deps.banco, id)) return c.json({ erro: 'nao_encontrado' }, 404);
    const sugestao = delegarPorFuncao(deps.banco, id, corpo.dados.inicio ?? { funcao: corpo.dados.funcao! });
    return 'erro' in sugestao ? c.json(sugestao, 409) : c.json(sugestao);
  });

  app.post('/v1/ambientes/:id/canal/sugerir', async (c) => {
    const corpo = await lerCorpo(c, EsquemaConsultaAoLider);
    if ('resposta' in corpo) return corpo.resposta;
    const id = c.req.param('id');
    if (!obterAmbiente(deps.banco, id)) return c.json({ erro: 'nao_encontrado' }, 404);
    const { liderId, membros } = equipeDoCanal(deps.banco, id);
    if (!liderId) return c.json({ erro: 'lider_indisponivel' }, 409);
    const ordem = await deps.esteira.sugerirEquipe(liderId, membros, corpo.dados.texto, c.req.raw.signal);
    if (!dispositivoAtivo(deps.banco, c.get('dispositivo').id)) return c.json({ erro: 'nao_autenticado' }, 401);
    const atual = equipeDoCanal(deps.banco, id);
    if (atual.liderId !== liderId || atual.membros.join() !== membros.join()) return c.json({ erro: 'canal_desatualizado' }, 409);
    if (!ordem) return c.json({ erro: 'lider_indisponivel' }, 409);
    return c.json({ ordem });
  });

  // As tarefas. A resposta e o evento levam a tarefa do contrato, sem a sessão do motor. O pedido
  // que não muda nada, como mover para a coluna em que a tarefa já está, responde e não avisa.
  const responderTarefa = (c: Contexto, resultado: ResultadoDeTarefa, status: 200 | 201 = 200): Response => {
    if (!resultado.ok) {
      const motivo = resultado.motivo;
      return c.json({ erro: motivo }, motivo === 'nao_encontrado' ? 404 : motivo === 'dados_invalidos' ? 400 : 409);
    }
    const tarefa = tarefaParaContrato(resultado.tarefa);
    if (resultado.mudou) deps.barramento.publicar({ tipo: 'tarefa_salva', tarefa });
    return c.json(tarefa, status);
  };

  app.get('/v1/ambientes/:id/tarefas', (c) => {
    const ambiente = obterAmbiente(deps.banco, c.req.param('id'));
    if (!ambiente) return c.json({ erro: 'nao_encontrado' }, 404);
    const arquivadas = c.req.query('arquivadas');
    if (arquivadas !== undefined && arquivadas !== '1') return c.json({ erro: 'dados_invalidos' }, 400);
    const tarefas = listarTarefas(deps.banco, ambiente.id, { arquivadas: arquivadas === '1' });
    return c.json({ tarefas: tarefas.map(tarefaParaContrato) });
  });

  // Página das tarefas arquivadas do ambiente, da última arquivada para a mais antiga.
  app.get('/v1/ambientes/:id/tarefas/arquivadas', (c) => {
    const ambiente = obterAmbiente(deps.banco, c.req.param('id'));
    if (!ambiente) return c.json({ erro: 'nao_encontrado' }, 404);
    const antes = lerCursorDeArquivadas(c.req.query('antes'));
    const limite = inteiroDaQuery(c.req.query('limite'), 1, LIMITES.arquivadasPorPagina);
    if (antes === 'invalido' || limite === 'invalido') return c.json({ erro: 'dados_invalidos' }, 400);
    const pagina = listarTarefasArquivadas(deps.banco, ambiente.id, antes, limite ?? LIMITES.arquivadasPorPagina);
    return c.json({
      tarefas: pagina.tarefas.map(tarefaParaContrato),
      temMais: pagina.temMais,
    } satisfies ListaTarefasArquivadas);
  });

  // A tarefa nasce no Backlog: criar não põe nada para rodar.
  app.post('/v1/ambientes/:id/tarefas', async (c) => {
    const corpo = await lerCorpo(c, EsquemaTarefaEntrada);
    if ('resposta' in corpo) return corpo.resposta;
    return responderTarefa(c, criarTarefa(deps.banco, c.req.param('id'), corpo.dados), 201);
  });

  app.get('/v1/tarefas/:id', (c) => {
    const tarefa = obterTarefa(deps.banco, c.req.param('id'));
    if (!tarefa) return c.json({ erro: 'nao_encontrado' }, 404);
    return c.json(tarefaParaContrato(tarefa));
  });

  // A tarefa que entra em Pronta, ou é editada lá, pode ser a próxima da fila: a esteira olha a fila
  // no mesmo trecho síncrono da gravação, depois do aviso da mudança. A resposta leva a tarefa como
  // ficou depois disso, que pode já ser Rodando.
  const responderEDespachar = (c: Contexto, resultado: ResultadoDeTarefa): Response => {
    if (!resultado.ok || !resultado.mudou || resultado.tarefa.coluna !== 'pronta') return responderTarefa(c, resultado);
    deps.barramento.publicar({ tipo: 'tarefa_salva', tarefa: tarefaParaContrato(resultado.tarefa) });
    deps.esteira.despachar();
    return c.json(tarefaParaContrato(obterTarefa(deps.banco, resultado.tarefa.id) ?? resultado.tarefa));
  };

  // Nas três rotas abaixo a tarefa é lida depois do corpo, dentro da gravação: enquanto o corpo
  // chegava, outro aparelho pode tê-la movido.
  app.patch('/v1/tarefas/:id', async (c) => {
    const corpo = await lerCorpo(c, EsquemaTarefaEdicao);
    if ('resposta' in corpo) return corpo.resposta;
    return responderEDespachar(c, editarTarefa(deps.banco, c.req.param('id'), corpo.dados));
  });

  app.post('/v1/tarefas/:id/mover', async (c) => {
    const corpo = await lerCorpo(c, EsquemaMovimentoDaTarefa);
    if ('resposta' in corpo) return corpo.resposta;
    return responderEDespachar(c, moverTarefa(deps.banco, c.req.param('id'), corpo.dados.para, Date.now(), corpo.dados.tentativa));
  });

  app.post('/v1/tarefas/:id/arquivar', (c) => {
    const resultado = arquivarTarefa(deps.banco, c.req.param('id'));
    const resposta = responderTarefa(c, resultado);
    if (resultado.ok && resultado.mudou) deps.esteira.despachar();
    return resposta;
  });

  // Clientes antigos mandam o pedido sem corpo. Ele só pode valer para a primeira tentativa.
  app.post('/v1/tarefas/:id/parar', async (c) => {
    const corpo = await lerCorpo(c, EsquemaParadaDaTarefa, { tentativa: 1 });
    if ('resposta' in corpo) return corpo.resposta;
    const id = c.req.param('id');
    if (!obterTarefa(deps.banco, id)) return c.json({ erro: 'nao_encontrado' }, 404);
    const motivo = deps.turnos.pararTarefa(id, corpo.dados.tentativa);
    if (motivo) return c.json({ erro: motivo }, 409);
    return c.body(null, 204);
  });

  app.get('/v1/tarefas/:id/passagens', (c) => {
    const tarefa = obterTarefa(deps.banco, c.req.param('id'));
    if (!tarefa) return c.json({ erro: 'nao_encontrado' }, 404);
    return c.json({ passagens: listarPassagens(deps.banco, tarefa.id) });
  });

  // A esteira anda ou espera a pessoa. Depois de uma partida com tarefa em Pronta, ela espera.
  app.get('/v1/esteira', (c) => c.json(deps.esteira.estado()));

  app.post('/v1/esteira/retomar', (c) => c.json(deps.esteira.retomar()));

  // As rotinas: um horário e o molde da tarefa que cada disparo cria em Pronta. A rotina nasce
  // desligada; ligar e desligar é edição, com token de aparelho, como tudo aqui.
  const responderRotina = (c: Contexto, resultado: ResultadoDeRotina, status: 200 | 201 = 200): Response => {
    if (!resultado.ok) return c.json({ erro: resultado.motivo }, resultado.motivo === 'nao_encontrado' ? 404 : 400);
    deps.barramento.publicar({ tipo: 'rotina_salva', rotina: resultado.rotina });
    deps.agenda.reprogramar();
    return c.json(resultado.rotina, status);
  };

  app.get('/v1/rotinas', (c) => c.json({ rotinas: listarRotinas(deps.banco) }));

  app.post('/v1/rotinas', async (c) => {
    const corpo = await lerCorpo(c, EsquemaRotinaEntrada);
    if ('resposta' in corpo) return corpo.resposta;
    // Como nos templates: a conta e a gravação no mesmo trecho síncrono, depois do corpo.
    if (limiteDeRotinasAtingido(deps.banco)) return c.json({ erro: 'limite_de_rotinas' }, 409);
    return responderRotina(c, criarRotina(deps.banco, corpo.dados, deps.agenda.agora()), 201);
  });

  app.patch('/v1/rotinas/:id', async (c) => {
    const corpo = await lerCorpo(c, EsquemaRotinaEdicao);
    if ('resposta' in corpo) return corpo.resposta;
    return responderRotina(c, editarRotina(deps.banco, c.req.param('id'), corpo.dados, deps.agenda.agora()));
  });

  // Apaga a rotina e o histórico dela; as tarefas que ela criou ficam no quadro.
  app.delete('/v1/rotinas/:id', (c) => {
    const id = c.req.param('id');
    if (!apagarRotina(deps.banco, id)) return c.json({ erro: 'nao_encontrado' }, 404);
    deps.barramento.publicar({ tipo: 'rotina_apagada', rotinaId: id });
    deps.agenda.reprogramar();
    return c.body(null, 204);
  });

  // "Rodar agora": um disparo fora do horário, também com a rotina desligada, para a pessoa ver a
  // tarefa antes de ligar. Segue a regra de não acumular, e o próximo horário não muda. A resposta é
  // o registro do disparo, que diz se a tarefa nasceu.
  app.post('/v1/rotinas/:id/rodar', (c) => {
    const agora = deps.agenda.agora();
    const disparo = dispararRotina(deps.banco, c.req.param('id'), 'agora', agora, agora);
    if (!disparo) return c.json({ erro: 'nao_encontrado' }, 404);
    deps.barramento.publicar({ tipo: 'rotina_salva', rotina: disparo.rotina });
    if (disparo.tarefa) {
      deps.barramento.publicar({ tipo: 'tarefa_salva', tarefa: tarefaParaContrato(disparo.tarefa) });
      deps.esteira.despachar();
    }
    return c.json(disparo.execucao, 201);
  });

  app.get('/v1/rotinas/:id/execucoes', (c) => {
    const rotina = obterRotina(deps.banco, c.req.param('id'));
    if (!rotina) return c.json({ erro: 'nao_encontrado' }, 404);
    return c.json({ execucoes: listarExecucoes(deps.banco, rotina.id) });
  });

  // "Precisa de você": tudo o que espera a pessoa, em todos os bots e ambientes. Só ids e momentos:
  // a lista leva ao cartão ou à tarefa, e não decide nada.
  app.get('/v1/pendencias', (c) => c.json(listarPendencias(deps.banco, deps.esteira.paradaDesde()) satisfies ListaPendencias));

  // Uma página de mensagens, da conversa de um bot ou de uma tarefa: as duas saem iguais.
  const responderPagina = (c: Contexto, listar: (antes: number | null, limite: number) => ListaMensagens): Response => {
    const antes = inteiroDaQuery(c.req.query('antes'), 1, Number.MAX_SAFE_INTEGER);
    const limite = inteiroDaQuery(c.req.query('limite'), 1, LIMITES.mensagensPorPagina);
    if (antes === 'invalido' || limite === 'invalido') return c.json({ erro: 'dados_invalidos' }, 400);
    const pagina = listar(antes, limite ?? LIMITES.mensagensPorPagina);
    // A resposta em andamento sai com o que já chegou; o banco só recebe o texto no fim do turno.
    const mensagens = pagina.mensagens.map((mensagem) =>
      mensagem.estado === 'em_andamento'
        ? { ...mensagem, texto: deps.turnos.textoParcial(mensagem.id) ?? mensagem.texto }
        : mensagem,
    );
    // O que já foi decidido em cada resposta vem junto: é o que a conversa mostra de um pedido antigo.
    const aprovacoes = deps.aprovacoes.resolvidasDasMensagens(
      mensagens.filter((mensagem) => mensagem.papel === 'bot').map((mensagem) => mensagem.id),
    );
    return c.json({ mensagens, temMais: pagina.temMais, aprovacoes } satisfies ListaMensagens);
  };

  // A conversa do bot não traz as mensagens das tarefas que ele executa: essas saem pela tarefa.
  app.get('/v1/bots/:id/mensagens', (c) => {
    const bot = obterBot(deps.banco, c.req.param('id'));
    if (!bot) return c.json({ erro: 'nao_encontrado' }, 404);
    return responderPagina(c, (antes, limite) => listarMensagens(deps.banco, bot.id, antes, limite));
  });

  app.get('/v1/tarefas/:id/mensagens', (c) => {
    const tarefa = obterTarefa(deps.banco, c.req.param('id'));
    if (!tarefa) return c.json({ erro: 'nao_encontrado' }, 404);
    return responderPagina(c, (antes, limite) => listarMensagensDaTarefa(deps.banco, tarefa.id, antes, limite));
  });

  app.post('/v1/bots/:id/turnos', async (c) => {
    const corpo = await lerCorpo(c, EsquemaPedidoTurno);
    if ('resposta' in corpo) return corpo.resposta;
    // O bot é lido depois do corpo, no mesmo trecho síncrono que começa o turno: enquanto o corpo
    // chegava, o turno anterior pode ter gravado a sessão do motor, e outro aparelho, editado o bot.
    const bot = obterBot(deps.banco, c.req.param('id'));
    if (!bot) return c.json({ erro: 'nao_encontrado' }, 404);
    const inicio = deps.turnos.iniciar(bot, corpo.dados.texto);
    if (!inicio.ok) {
      // O servidor saindo é indisponibilidade, não erro do pedido: o app tenta de novo depois.
      const status = inicio.motivo === 'servidor_encerrando' ? 503 : inicio.motivo === 'turno_em_andamento' ? 409 : 429;
      return c.json({ erro: inicio.motivo }, status);
    }
    return c.json({ usuario: inicio.usuario, bot: inicio.bot }, 201);
  });

  // Para o que o bot estiver rodando, tarefa inclusive: o app sem quadro vê o bot ocupado e só tem este "Parar".
  app.post('/v1/bots/:id/turnos/atual/parar', (c) => {
    if (!obterBot(deps.banco, c.req.param('id'))) return c.json({ erro: 'nao_encontrado' }, 404);
    if (!deps.turnos.parar(c.req.param('id'))) return c.json({ erro: 'sem_turno_ativo' }, 409);
    return c.body(null, 204);
  });

  app.get('/v1/aprovacoes', (c) => c.json({ aprovacoes: deps.aprovacoes.pendentes() }));

  // A única porta de entrada de uma decisão: um aparelho pareado. O motor só pede; nunca aprova.
  app.post('/v1/aprovacoes/:id', async (c) => {
    const corpo = await lerCorpo(c, EsquemaDecisaoAprovacao);
    if ('resposta' in corpo) return corpo.resposta;
    const resultado = deps.aprovacoes.decidir(c.req.param('id'), corpo.dados.decisao, c.get('dispositivo').id);
    if (resultado === 'nao_encontrado') return c.json({ erro: 'nao_encontrado' }, 404);
    if (resultado === 'ja_resolvida') return c.json({ erro: 'ja_resolvida' }, 409);
    return c.json(resultado);
  });

  // --- Integração com serviços do Google ------------------------------------

  const statusErroGoogle = (erro: ErroIntegracaoGoogle): 400 | 403 | 409 | 502 | 503 => {
    switch (erro) {
      case 'redirect_invalido':
      case 'estado_oauth_invalido':
      case 'operacao_invalida':
      case 'resumo_obrigatorio':
        return 400;
      case 'permissao_negada':
      case 'escopo_google_insuficiente':
      case 'aprovacao_invalida':
        return 403;
      case 'conta_desconectada':
      case 'token_google_invalido':
        return 409;
      case 'oauth_nao_configurado':
        return 503;
      case 'troca_oauth_falhou':
      case 'provedor_indisponivel':
      case 'resposta_insegura':
        return 502;
    }
  };

  app.get('/v1/integracoes/google', (c) => {
    if (!deps.google) return c.json({ erro: 'nao_encontrado' }, 404);
    return c.json(deps.google.estado());
  });

  app.post('/v1/integracoes/google/oauth/iniciar', async (c) => {
    if (!deps.google) return c.json({ erro: 'nao_encontrado' }, 404);
    const corpo = await lerCorpo(c, EsquemaInicioOAuthGoogle);
    if ('resposta' in corpo) return corpo.resposta;
    const inicio = deps.google.iniciarOAuth(corpo.dados);
    if (!inicio.ok) return c.json({ erro: inicio.erro }, statusErroGoogle(inicio.erro));
    return c.json(inicio.dados, 201);
  });

  app.post('/v1/integracoes/google/oauth/concluir', async (c) => {
    if (!deps.google) return c.json({ erro: 'nao_encontrado' }, 404);
    const corpo = await lerCorpo(c, EsquemaConclusaoOAuthGoogle);
    if ('resposta' in corpo) return corpo.resposta;
    const conclusao = await deps.google.concluirOAuth(corpo.dados);
    if (!conclusao.ok) return c.json({ erro: conclusao.erro }, statusErroGoogle(conclusao.erro));
    return c.json(conclusao.integracao);
  });

  app.delete('/v1/integracoes/google', async (c) => {
    if (!deps.google) return c.json({ erro: 'nao_encontrado' }, 404);
    const pendentesAntes = deps.google.listarAprovacoesPendentes();
    const desconexao = await deps.google.desconectar();
    for (const pendente of pendentesAntes) {
      deps.barramento.publicar({
        tipo: 'google_aprovacao_resolvida',
        aprovacao: { ...pendente, estado: 'expirada' },
      });
    }
    return c.json(desconexao);
  });

  app.get('/v1/integracoes/google/aprovacoes', (c) => {
    if (!deps.google) return c.json({ erro: 'nao_encontrado' }, 404);
    return c.json({ aprovacoes: deps.google.listarAprovacoesPendentes() });
  });

  app.post('/v1/integracoes/google/aprovacoes/:id', async (c) => {
    if (!deps.google) return c.json({ erro: 'nao_encontrado' }, 404);
    const corpo = await lerCorpo(c, EsquemaDecisaoAprovacao);
    if ('resposta' in corpo) return corpo.resposta;
    const resultado = deps.google.decidirAprovacao(c.req.param('id'), corpo.dados.decisao, c.get('dispositivo').id);
    if (resultado === 'nao_encontrado') return c.json({ erro: 'nao_encontrado' }, 404);
    if (resultado === 'ja_resolvida') return c.json({ erro: 'ja_resolvida' }, 409);
    deps.barramento.publicar({ tipo: 'google_aprovacao_resolvida', aprovacao: resultado });
    return c.json(resultado);
  });

  app.get('/v1/bots/:id/integracoes/google', (c) => {
    if (!deps.google) return c.json({ erro: 'nao_encontrado' }, 404);
    const bot = obterBot(deps.banco, c.req.param('id'));
    if (!bot) return c.json({ erro: 'nao_encontrado' }, 404);
    return c.json({ botId: bot.id, permissoes: deps.google.permissoesDoBot(bot.id) });
  });

  app.put('/v1/bots/:id/integracoes/google', async (c) => {
    if (!deps.google) return c.json({ erro: 'nao_encontrado' }, 404);
    const corpo = await lerCorpo(c, EsquemaAtualizarPermissoesGoogleDoBot);
    if ('resposta' in corpo) return corpo.resposta;
    const bot = obterBot(deps.banco, c.req.param('id'));
    if (!bot) return c.json({ erro: 'nao_encontrado' }, 404);
    const atualizadas = deps.google.atualizarPermissoesDoBot(bot.id, corpo.dados.permissoes);
    if (atualizadas === 'duplicado') return c.json({ erro: 'dados_invalidos' }, 400);
    const botAtualizado = obterBot(deps.banco, bot.id);
    if (botAtualizado) deps.barramento.publicar({ tipo: 'bot_salvo', bot: botDoContrato(botAtualizado) });
    return c.json({ botId: bot.id, permissoes: atualizadas });
  });

  app.post('/v1/bots/:id/integracoes/google/executar', async (c) => {
    if (!deps.google) return c.json({ erro: 'nao_encontrado' }, 404);
    const corpo = await lerCorpo(c, EsquemaOperacaoGoogle);
    if ('resposta' in corpo) return corpo.resposta;
    const bot = obterBot(deps.banco, c.req.param('id'));
    if (!bot) return c.json({ erro: 'nao_encontrado' }, 404);
    const execucao = await deps.google.executarOperacao(bot.id, corpo.dados);
    if (!execucao.ok) return c.json({ erro: execucao.erro }, statusErroGoogle(execucao.erro));
    if (execucao.resultado.estado === 'aguardando_aprovacao' && execucao.resultado.aprovacao) {
      deps.barramento.publicar({ tipo: 'google_aprovacao_pedida', aprovacao: execucao.resultado.aprovacao });
    }
    return c.json(execucao.resultado, execucao.resultado.estado === 'aguardando_aprovacao' ? 202 : 200);
  });

  app.get('/v1/eventos', (c) => {
    const token = c.get('token');
    const aparelho = c.get('dispositivo').id;
    const desde = c.req.header('last-event-id') ?? c.req.query('desde');

    return streamSSE(c, async (fluxo) => {
      // O app que lê devagar não faz o servidor guardar eventos sem teto: a fila solta o que passar dele.
      const fila = new FilaDeEventos(deps.limitesDaFilaDeEventos);
      let acordar: (() => void) | null = null;
      // Quem conecta sem ponto de retomada recebe o ponto atual no primeiro sinal de vida.
      const cursorInicial = desde === undefined ? deps.barramento.cursor() : undefined;
      const cancelar = deps.barramento.assinar(desde, (item) => {
        fila.por(item);
        acordar?.();
      });
      fluxo.onAbort(() => {
        cancelar();
        acordar?.();
      });

      try {
        // Primeiro sinal de vida: o app sabe que a conexão abriu antes de qualquer evento.
        await fluxo.writeSSE({ id: cursorInicial, event: 'ping', data: '' });
        let revogado = false;
        while (!revogado && !fluxo.aborted && !fluxo.closed) {
          for (let item = fila.tirar(); item !== undefined; item = fila.tirar()) {
            // Aparelho revogado não recebe mais nada, nem no meio de um turno: a conferência é
            // a cada evento, e vale também para a revogação feita pelo comando do servidor.
            if (!dispositivoAtivo(deps.banco, aparelho)) {
              revogado = true;
              break;
            }
            await fluxo.writeSSE({ id: item.id, event: 'evento', data: item.dados });
          }
          if (revogado) break;
          const semNovidade = await new Promise<boolean>((ok) => {
            const relogio = setTimeout(() => ok(true), intervaloPingMs);
            acordar = () => {
              clearTimeout(relogio);
              ok(false);
            };
          });
          acordar = null;
          if (semNovidade) {
            // Sem evento para conferir, a revogação é vista no sinal de vida.
            if (!autenticar(deps.banco, token)) break;
            await fluxo.writeSSE({ event: 'ping', data: '' });
          }
        }
      } finally {
        cancelar();
      }
    });
  });

  return app;
}
