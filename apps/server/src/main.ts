import { readFileSync } from 'node:fs';
import type { Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import { serve } from '@hono/node-server';
import { EsquemaBotEntrada, MOTOR_PADRAO } from '@awikabot/core';
import pacote from '../package.json' with { type: 'json' };
import { AcessosDosMotores } from './acessos';
import { assinaturasIsoladas, type Assinaturas } from './assinaturas';
import { manterAssinatura } from './manter-assinatura';
import { Agenda } from './agenda';
import { criarApp } from './app';
import { expirarPendentesNaPartida, GestorDeAprovacoes } from './aprovacoes';
import { AvisoPush } from './aviso';
import { BackupRecusado, conferirBanco, fazerBackup } from './backup';
import { abrirBanco, EsquemaIncompleto, EsquemaMaisNovo, type Banco } from './banco';
import { MigracaoRecusada, migrarBackupCompose, type AcessoMigracao } from './migrar-isolado';
import { marcarInterrompidas } from './conversa';
import { criarCodigo, LimitadorDeTentativas, listarDispositivos, revogar, revogarTodos } from './dispositivos';
import { ambienteDoMotor, ambienteDoPodman, EnvInvalida, lerEnv, lerEnvDoGancho, lerGoogleMcpAtivo, lerPastaDoBot, type Env } from './env';
import { executarIsolado } from './executor-isolado';
import { opcoesIsoladas, perfilDoMotor, raizDaAssinatura, type Isolamento } from './isolamento';
import { criarMotorIsolado } from './motor-isolado';
import { Esteira } from './esteira';
import { Barramento } from './eventos';
import { expirarAprovacoesGoogleNaPartida, GestorIntegracaoGoogle } from './google';
import { CATALOGO, esforcoValido, MOTOR_ANTIGRAVITY, MOTOR_CODEX, motorDoCatalogo, motorParaCriarBot } from './catalogo';
import { EsquemaPergunta, subirEscada, type Pergunta } from './decisao';
import { criarJuiz } from './juiz';
import { decidirNoGanchoDoAntigravity } from './configuracao-antigravity';
import { codexGerenciadoInstalado, configuracaoDoCodexToml, requisitosDoCodexToml } from './configuracao-codex';
import { configuracaoGerenciada, gerenciadaInstalada } from './configuracao-motor';
import { criarAppDoGancho, executarGancho, executarGoogleCli, Ganchos } from './gancho';
import { executarMcpGoogle } from './mcp-google';
import { comAcesso, despacharPorMotor, type ComandoMcpGoogle, type Motor } from './motor';
import { criarMotorAntigravity } from './motor-antigravity';
import { contextoProfissional, reconstituirPerfis } from './profissoes';
import { criarMotorClaudeCode } from './motor-claude-code';
import { criarMotorCodex } from './motor-codex';
import { criarMotorSimulado } from './motor-simulado';
import { desligarTodas } from './rotinas';
import { conferirSaude, registrarProcesso } from './saude';
import { marcarRevisoesInterrompidas, marcarTarefasInterrompidas } from './tarefas';
import { GestorDeTurnos } from './turnos';

function lerEnvOuSair(): Env {
  try {
    return lerEnv(process.env);
  } catch (erro) {
    if (erro instanceof EnvInvalida) {
      // Configuração inválida derruba o processo na partida, antes de atender qualquer pedido.
      console.error(erro.message);
      process.exit(1);
    }
    throw erro;
  }
}

/** A linha de comando do gancho: este mesmo programa, com o subcomando `gancho`. */
const comandoDoGancho = (): string => `${JSON.stringify(process.execPath)} ${JSON.stringify(process.argv[1] ?? '')} gancho`;
/** O gancho do Antigravity é outro subcomando: ele não consulta o servidor, só nega o que não conhece. */
const comandoDoGanchoDoAntigravity = (): string => `${comandoDoGancho()}-antigravity`;
/** Como os três motores lançam o servidor MCP stdio fechado do conector Google, sem passar por shell. */
const comandoMcpGoogle = (): ComandoMcpGoogle | undefined =>
  process.argv[1] ? { command: process.execPath, args: [process.argv[1], 'mcp-google'] } : undefined;

/**
 * Os motores deste processo, depois de conferir a configuração gerenciada. Cada turno roda no motor
 * pedido; o simulado, só de teste, responde por todos.
 */
function criarMotores(env: Env, somente?: string): Motor {
  const ganchoGerenciado = env.AWIKA_GANCHO === 'gerenciado';
  if (ganchoGerenciado && env.AWIKA_MOTOR === 'claude-code' && !gerenciadaInstalada(comandoDoGancho())) {
    // Sem o gancho instalado, o motor rodaria sem ninguém para perguntar. Melhor não subir.
    console.error('AWIKA_GANCHO=gerenciado, mas a configuração gerenciada do motor não está instalada como esperado.');
    process.exit(1);
  }
  if (ganchoGerenciado && env.AWIKA_MOTOR === 'claude-code' && !codexGerenciadoInstalado()) {
    // Sem a configuração do Codex em /etc/codex, o bot dele pesquisaria na web e usaria os conectores da conta sem cartão.
    console.error('AWIKA_GANCHO=gerenciado, mas a configuração gerenciada do Codex não está instalada como esperado.');
    process.exit(1);
  }
  const mcpGoogle = comandoMcpGoogle();
  return env.AWIKA_MOTOR === 'simulado'
    ? criarMotorSimulado()
    : despacharPorMotor({
        [MOTOR_PADRAO]: criarMotorClaudeCode({ binario: env.AWIKA_CLAUDE_BIN, ambiente: ambienteDoMotor(process.env, 'claude-code'), ganchoGerenciado, comandoMcpGoogle: mcpGoogle }),
        ...(!somente || somente === MOTOR_CODEX ? {
          [MOTOR_CODEX]: criarMotorCodex({ binario: env.AWIKA_CODEX_BIN, ambiente: ambienteDoMotor(process.env, 'codex'), configuracaoGerenciada: ganchoGerenciado, comandoMcpGoogle: mcpGoogle }),
        } : {}),
        [MOTOR_ANTIGRAVITY]: criarMotorAntigravity({
          binario: env.AWIKA_AGY_BIN,
          ambiente: ambienteDoMotor(process.env, 'antigravity'),
          // Fora de `trabalho/`: a pasta da sessão não pode ser a do bot, nem ficar dentro dela.
          pastaDasSessoes: path.join(env.AWIKA_DADOS, 'antigravity'),
          comandoDoGancho: comandoDoGanchoDoAntigravity(),
          comandoMcpGoogle: mcpGoogle,
        }),
      });
}

/**
 * O acesso de cada motor, escolhido pelo app: a assinatura ou uma chave de API, guardadas em
 * `acessos/`, fora do banco e do backup.
 */
function criarAcessos(env: Env, opcoes: Isolamento | null, assinaturas?: Assinaturas): AcessosDosMotores {
  const isolado = opcoes !== null;
  const dados = path.resolve(env.AWIKA_DADOS);
  return new AcessosDosMotores({
    sessoesIsoladas: isolado,
    perfilIsolado: opcoes ? motor => {
      try {
        perfilDoMotor(opcoes, motor);
        return { assinatura: 'conectada', estadoLogin: assinaturas?.estado(motor) };
      } catch (erro) {
        return { assinatura: (erro as NodeJS.ErrnoException).code === 'ENOENT' ? 'ausente' : 'desconhecida' };
      }
    } : undefined,
    bloquearTerminal: isolado || env.AWIKA_TERMINAL === 'bloqueado',
    pasta: path.join(dados, 'acessos'),
    catalogo: CATALOGO,
    ambientes: isolado ? {
      [MOTOR_PADRAO]: { HOME: dados, CLAUDE_CONFIG_DIR: path.join(raizDaAssinatura(opcoes, MOTOR_PADRAO), 'claude') },
      [MOTOR_CODEX]: { HOME: dados, CODEX_HOME: path.join(raizDaAssinatura(opcoes, MOTOR_CODEX), 'codex'), PATH: '/usr/local/bin:/usr/bin:/bin' },
      [MOTOR_ANTIGRAVITY]: {},
    } : {
      [MOTOR_PADRAO]: ambienteDoMotor(process.env, 'claude-code'),
      [MOTOR_CODEX]: ambienteDoMotor(process.env, 'codex'),
      [MOTOR_ANTIGRAVITY]: ambienteDoMotor(process.env, 'antigravity'),
    },
    codex: { binario: env.AWIKA_CODEX_BIN },
  });
}

/** Os motores com o acesso aplicado a cada turno: o do bot, se ele escolheu um, ou o do motor, que é também o do juiz. */
function criarMotoresComAcesso(env: Env) {
  const opcoes = env.AWIKA_ISOLAMENTO === 'podman' ? opcoesIsoladas(env, process.platform, process.getuid?.()) : null;
  const assinaturas = opcoes?.renovar ? assinaturasIsoladas(opcoes, ambienteDoPodman(process.env)) : undefined;
  const acessos = criarAcessos(env, opcoes, assinaturas);
  const base = opcoes ? despacharIsolado(env, opcoes, assinaturas) : criarMotores(env);
  const motor = comAcesso(base, (motor, acesso) => acessos.ajusteDoTurno(motor, acesso));
  return { acessos, motor };
}

function despacharIsolado(env: Env, opcoes: Isolamento, assinaturas?: Assinaturas): Motor {
  const isolado = criarMotorIsolado(opcoes, ambienteDoPodman(process.env));
  const motor = assinaturas?.proteger(isolado) ?? isolado;
  return despacharPorMotor({
    [MOTOR_PADRAO]: motor,
    [MOTOR_CODEX]: motor,
    ...(motorParaCriarBot(MOTOR_ANTIGRAVITY, CATALOGO, env.AWIKA_MOTORES_EM_PROVA) ? { [MOTOR_ANTIGRAVITY]: motor } : {}),
  });
}

function servir(env: Env, banco: Banco): void {
  const pastaDePerfis = path.join(env.AWIKA_DADOS, 'especialistas');
  reconstituirPerfis(banco, pastaDePerfis);
  const { acessos, motor } = criarMotoresComAcesso(env);
  const interrompidas = marcarInterrompidas(banco);
  expirarPendentesNaPartida(banco);
  expirarAprovacoesGoogleNaPartida(banco);
  // A tarefa que rodava vira falha da tentativa. Nada volta a rodar sozinho, nem ela, nem as da fila.
  const tarefasInterrompidas = marcarTarefasInterrompidas(banco);
  // A que esperava o juiz passa a esperar a pessoa: a revisão também não recomeça sozinha.
  const revisoesInterrompidas = marcarRevisoesInterrompidas(banco);

  const barramento = new Barramento();
  const aprovacoes = new GestorDeAprovacoes({ banco, barramento });
  // Cada pedido de aprovação também vira aviso push, para chegar ao celular com o app fechado. A
  // tarefa cuja revisão para na pessoa também: quem diz quando é a esteira, mais abaixo.
  const avisoPush =
    env.AWIKA_AVISO_PUSH === 'desligado'
      ? null
      : new AvisoPush({ banco, endereco: env.AWIKA_AVISO_PUSH === 'expo' ? undefined : env.AWIKA_AVISO_PUSH });
  if (avisoPush) {
    barramento.assinar(undefined, (item) => {
      if (item.evento.tipo === 'aprovacao_pedida' || item.evento.tipo === 'google_aprovacao_pedida') {
        avisoPush.avisarPedido(item.evento.aprovacao).catch(() => console.error('aviso push: falha inesperada'));
      }
    });
  }
  const ganchos = new Ganchos(acessos);
  // As pastas dos bots e as dos ambientes moram na mesma raiz, que é a que o backup leva.
  const trabalho = path.join(env.AWIKA_DADOS, 'trabalho');
  // O gestor chama a esteira, e a esteira precisa do gestor: ela nasce logo depois dele.
  let esteira: Esteira | null = null;
  const turnos = new GestorDeTurnos({
    banco,
    motor,
    barramento,
    limite: env.AWIKA_TURNOS_SIMULTANEOS,
    pastaDosBots: trabalho,
    // Todo turno que termina, de conversa, de tarefa ou do juiz, solta uma vaga: a fila é olhada de novo.
    aoLiberar: () => esteira?.despachar(),
    aprovacoes: {
      ganchos,
      aprovacoes,
      comando: comandoDoGancho(),
      porta: env.AWIKA_PORTA_GANCHO,
    },
  });
  // O juiz que revisa a entrega das tarefas. O turno dele roda numa pasta do servidor, fora das dos
  // bots e dos ambientes, e o gancho só deixa passar a entrega da resposta.
  const pastaDoDecisor = path.join(env.AWIKA_DADOS, 'decisor');
  const ganchoDoDecisor = { ganchos, comando: comandoDoGancho(), porta: env.AWIKA_PORTA_GANCHO };
  const juiz = criarJuiz({
    motor,
    motorId: env.AWIKA_JUIZ_MOTOR,
    modelo: env.AWIKA_JUIZ_MODELO,
    esforco: env.AWIKA_JUIZ_ESFORCO,
    pasta: pastaDoDecisor,
    gancho: ganchoDoDecisor,
    // O que o turno do juiz gastou entra na conta da tarefa que ele revisou: quem sabe qual é, é a esteira.
    aoUso: (pergunta, uso) => esteira?.anotarUsoDoJuiz(pergunta, uso),
  });
  // Criada depois de as tarefas interrompidas virarem falha: com tarefa em Pronta, começa parada.
  esteira = new Esteira({
    banco,
    turnos,
    barramento,
    raiz: trabalho,
    juiz,
    pastaDoDecisor,
    // O bot revisor roda como um decisor com o motor, o modelo, o esforço, o acesso e as instruções
    // do bot escolhido no template (mais as do template do revisor, quando há). No Claude Code lê a
    // pasta do ambiente sob o gancho; no Codex julga só pelo texto, na pasta do decisor.
    criarBotRevisor: (pedido) =>
      criarJuiz({
        id: `bot:${pedido.bot.id}`,
        motor,
        motorId: pedido.bot.motor,
        acesso: pedido.bot.acesso,
        modelo: pedido.bot.modelo,
        esforco: pedido.bot.esforco,
        pasta: pedido.pasta,
        instrucoes: pedido.instrucoes,
        ...(pedido.bot.especialidade && { contextoPrivado: contextoProfissional(banco, pedido.bot.id, 'parecer') }),
        permitirLeitura: pedido.permitirLeitura,
        gancho: ganchoDoDecisor,
        aoUso: pedido.aoUso,
      }),
    // Só a revisão que para na pessoa com o servidor no ar avisa: a que já esperava antes desta
    // partida, não.
    aoPararNaPessoa: (tarefa) => {
      avisoPush?.avisarRevisao(tarefa).catch(() => console.error('aviso push: falha inesperada'));
    },
  });
  const esteiraParada = !esteira.estado().andando;
  // A agenda das rotinas. O horário que passou com o servidor fora fica como perdido: nada dispara
  // na partida. A tarefa que um disparo cria em Pronta é despachada pela esteira, que pode estar
  // parada desde a partida, como com a que a pessoa põe lá.
  const daAgenda = esteira;
  const agenda = new Agenda({ banco, publicar: (evento) => barramento.publicar(evento), despachar: () => daAgenda.despachar() });
  agenda.iniciar();
  const google = new GestorIntegracaoGoogle({
    banco,
    pastaCredenciais: path.join(path.resolve(env.AWIKA_DADOS), 'acessos', 'google'),
    clientId: env.AWIKA_GOOGLE_CLIENT_ID,
    clientSecret: env.AWIKA_GOOGLE_CLIENT_SECRET,
  });
  const app = criarApp({
    pastaDePerfis,
    versao: pacote.version,
    banco,
    barramento,
    turnos,
    esteira,
    agenda,
    aprovacoes,
    limitador: new LimitadorDeTentativas(),
    acessos,
    google,
    motoresEmProva: env.AWIKA_MOTORES_EM_PROVA,
  });

  // O gancho do motor fala com o servidor por uma porta só de loopback, fora da API pública.
  const servidorDoGancho = serve({
    fetch: criarAppDoGancho({ ganchos, aprovacoes, google, barramento }).fetch,
    hostname: '127.0.0.1',
    port: env.AWIKA_PORTA_GANCHO,
  }) as Server;

  const servidor = serve({ fetch: app.fetch, hostname: env.AWIKA_HOST, port: env.AWIKA_PORTA }, () => {
    console.log(`awikabot ${pacote.version} ouvindo em ${env.AWIKA_HOST}:${env.AWIKA_PORTA}, motor ${env.AWIKA_MOTOR === 'simulado' ? 'simulado' : 'de cada bot'}`);
    if (env.AWIKA_MOTORES_EM_PROVA.length > 0) console.log(`Motores em prova, que aceitam bot novo: ${env.AWIKA_MOTORES_EM_PROVA.join(', ')}`);
    if (interrompidas > 0) console.log(`${interrompidas} turno(s) interrompido(s) na última parada foram marcados como falha.`);
    if (tarefasInterrompidas > 0) console.log(`${tarefasInterrompidas} tarefa(s) que rodavam na última parada foram para "Falhou".`);
    if (revisoesInterrompidas > 0) {
      console.log(`${revisoesInterrompidas} tarefa(s) que esperavam o juiz na última parada ficaram em "Revisão", à espera da pessoa.`);
    }
    if (esteiraParada) console.log('Há tarefa em "Pronta": a esteira espera ser retomada pelo app.');
  }) as Server;
  // A vigia da saúde precisa saber qual processo derrubar se o servidor travar.
  const esquecerProcesso = registrarProcesso(env.AWIKA_DADOS);

  let encerrando = false;
  const encerrar = (): void => {
    if (encerrando) return;
    encerrando = true;
    // Nenhum disparo depois daqui: a tarefa criada agora só iria a Falhou na partida seguinte.
    agenda.parar();
    // Primeiro os turnos: cada resposta é gravada como parada, com o que já tinha chegado. O turno
    // do juiz para junto, e o que ele devolver daqui em diante não é gravado.
    void turnos.pararTodos().then(() => {
      google.encerrar();
      servidorDoGancho.close();
      servidorDoGancho.closeAllConnections();
      servidor.close(() => {
        banco.close();
        esquecerProcesso();
        process.exit(0);
      });
      servidor.closeAllConnections();
    });
  };
  process.on('SIGTERM', encerrar);
  process.on('SIGINT', encerrar);
}

/** Lê toda a entrada padrão. */
async function lerEntradaPadrao(): Promise<string> {
  let texto = '';
  process.stdin.setEncoding('utf8');
  for await (const parte of process.stdin) texto += String(parte);
  return texto;
}

const USO_DE_JULGAR = 'Uso: julgar [--motor=<id>] [--modelo=<modelo>] [--esforco=<esforço>] < pergunta.json';

/**
 * Faz uma pergunta ao juiz, fora do servidor: a pergunta em JSON pela entrada padrão, a decisão em
 * JSON na saída. Serve para conferir o juiz com o motor de verdade. O gancho é atendido por este
 * processo, numa porta de loopback só dele, e só deixa passar a entrega da resposta. Sai com 0
 * quando o juiz decidiu e com 2 quando a pergunta subiria para a pessoa.
 */
async function julgar(env: Env, opcoes: string[]): Promise<void> {
  const lidas = new Map<string, string>();
  for (const opcao of opcoes) {
    const casada = /^--(motor|modelo|esforco)=(.*)$/s.exec(opcao);
    if (!casada?.[1] || lidas.has(casada[1])) {
      console.error(USO_DE_JULGAR);
      process.exitCode = 64;
      return;
    }
    lidas.set(casada[1], casada[2] ?? '');
  }
  const motorId = lidas.get('motor') ?? MOTOR_PADRAO;
  const motorDoJuiz = motorDoCatalogo(motorId);
  const modelo = EsquemaBotEntrada.shape.modelo.safeParse(lidas.get('modelo') ?? null);
  const esforco = lidas.get('esforco') ?? null;
  if (!motorDoJuiz?.papeis.includes('decisao') || !modelo.success || !esforcoValido(motorDoJuiz, esforco)) {
    console.error('Motor, modelo ou esforço que o juiz não aceita. O motor tem de ter o papel de decisão no catálogo.');
    process.exitCode = 64;
    return;
  }
  let pergunta: Pergunta;
  try {
    pergunta = EsquemaPergunta.parse(JSON.parse(await lerEntradaPadrao()));
  } catch {
    console.error('A entrada padrão não traz uma pergunta válida.');
    process.exitCode = 64;
    return;
  }

  const { motor } = criarMotoresComAcesso(env);
  const ganchos = new Ganchos();
  const servidorDoGancho = serve({ fetch: criarAppDoGancho({ ganchos, aprovacoes: null }).fetch, hostname: '127.0.0.1', port: 0 }) as Server;
  await new Promise<void>((pronto) => servidorDoGancho.once('listening', () => pronto()));
  const juiz = criarJuiz({
    motor,
    motorId,
    modelo: modelo.data,
    esforco,
    pasta: path.join(env.AWIKA_DADOS, 'decisor'),
    gancho: { ganchos, comando: comandoDoGancho(), porta: (servidorDoGancho.address() as AddressInfo).port },
  });
  const resultado = await subirEscada([juiz], pergunta);
  servidorDoGancho.closeAllConnections();
  servidorDoGancho.close();
  console.log(JSON.stringify(resultado, null, 2));
  process.exitCode = resultado.quem === 'decisor' ? 0 : 2;
}

const formatarInstante =(instante: number | null): string => (instante === null ? '-' : new Date(instante).toISOString());

const USO =
  'Uso: servir | parear | dispositivos | revogar <id> | revogar-todos | desligar-rotinas | backup <arquivo> | conferir-banco <arquivo> | migrar-compose-para-isolado <origem.tar> <destino.tar> --dados=<caminho> | saude | julgar [opções] | configuracao-do-motor | configuracao-do-codex <configuracao|requisitos>';

const USO_DE_MIGRAR =
  'Uso: migrar-compose-para-isolado <origem.tar> <destino.tar> --dados=<AWIKA_DADOS> [--acesso-claude=assinatura|chave] [--acesso-codex=assinatura|chave] [--permitir-sessoes-ausentes]';

function lerAcessoMigracao(valor: string): AcessoMigracao | null {
  return valor === 'assinatura' || valor === 'chave' ? valor : null;
}

function executarMigracaoCompose(args: string[]): void {
  const posicionais: string[] = [];
  let pastaDadosDestino: string | undefined;
  let acessoClaude: AcessoMigracao | undefined;
  let acessoCodex: AcessoMigracao | undefined;
  let permitirSessoesAusentes = false;

  for (const arg of args) {
    if (arg === '--permitir-sessoes-ausentes') {
      permitirSessoesAusentes = true;
    } else if (arg.startsWith('--dados=')) {
      if (pastaDadosDestino !== undefined) {
        console.error(USO_DE_MIGRAR);
        process.exitCode = 64;
        return;
      }
      pastaDadosDestino = arg.slice('--dados='.length);
    } else if (arg.startsWith('--acesso-claude=')) {
      const lido = lerAcessoMigracao(arg.slice('--acesso-claude='.length));
      if (!lido || acessoClaude !== undefined) {
        console.error(USO_DE_MIGRAR);
        process.exitCode = 64;
        return;
      }
      acessoClaude = lido;
    } else if (arg.startsWith('--acesso-codex=')) {
      const lido = lerAcessoMigracao(arg.slice('--acesso-codex='.length));
      if (!lido || acessoCodex !== undefined) {
        console.error(USO_DE_MIGRAR);
        process.exitCode = 64;
        return;
      }
      acessoCodex = lido;
    } else if (arg.startsWith('--')) {
      console.error(USO_DE_MIGRAR);
      process.exitCode = 64;
      return;
    } else {
      posicionais.push(arg);
    }
  }

  const [origem, destino] = posicionais;
  if (posicionais.length !== 2 || !origem || !destino || !pastaDadosDestino) {
    console.error(USO_DE_MIGRAR);
    process.exitCode = 64;
    return;
  }

  try {
    const resumo = migrarBackupCompose({
      origem,
      destino,
      pastaDadosDestino,
      acessoPadrao: {
        ...(acessoClaude ? { 'claude-code': acessoClaude } : {}),
        ...(acessoCodex ? { codex: acessoCodex } : {}),
      },
      permitirSessoesAusentes,
    });
    console.log(`Backup isolado migrado em ${resumo.arquivo}`);
    console.log(`${resumo.bytes} bytes, sha256 ${resumo.tarSha256}`);
    console.log(
      `esquema ${resumo.versaoDoEsquema}, ${resumo.bots} bot(s), ${resumo.mensagens} mensagem(ns), ${resumo.aparelhosAtivos} aparelho(s) ativo(s), banco sha256 ${resumo.bancoSha256}`,
    );
    console.log(
      `sessões migradas: ${resumo.sessoesMigradas.claude} Claude Code, ${resumo.sessoesMigradas.codex} Codex (${resumo.referenciasConversa} conversa(s), ${resumo.referenciasTarefa} tarefa(s), ${resumo.arquivosTrabalho} arquivo(s) de trabalho)`,
    );
    if (resumo.sessoesAusentes > 0) {
      console.log(`sessões ausentes no backup de origem: ${resumo.sessoesAusentes}`);
    }
    if (resumo.arquivosNaoAtribuidos.claude > 0 || resumo.arquivosNaoAtribuidos.codex > 0) {
      console.log(
        `arquivos sem atribuição preservados só no backup legado: ${resumo.arquivosNaoAtribuidos.claude} Claude Code, ${resumo.arquivosNaoAtribuidos.codex} Codex`,
      );
    }
    console.log(`Próximo passo no host Linux: sh deploy/restaurar.sh --isolado ${pastaDadosDestino} ${resumo.arquivo}`);
  } catch (erro) {
    const conhecido = erro instanceof MigracaoRecusada || erro instanceof EsquemaMaisNovo;
    console.error(conhecido ? erro.message : `Migração não concluída: ${erro instanceof Error ? erro.message : 'erro desconhecido'}`);
    process.exitCode = 1;
  }
}

function copiarBanco(banco: Banco, destino: string | undefined): void {
  if (!destino) {
    console.error('Informe o arquivo de destino do backup. Ele não pode existir.');
    process.exitCode = 64;
    return;
  }
  try {
    const resumo = fazerBackup(banco, destino);
    console.log(`Backup gravado em ${resumo.arquivo}`);
    console.log(`${resumo.bytes} bytes, sha256 ${resumo.sha256}`);
    console.log(
      `esquema ${resumo.versaoDoEsquema}, ${resumo.bots} bot(s), ${resumo.mensagens} mensagem(ns), ${resumo.aparelhosAtivos} aparelho(s) ativo(s)`,
    );
    console.log('O arquivo leva as conversas e os aparelhos pareados. Guarde-o cifrado.');
  } catch (erro) {
    // Erro que não é a recusa conhecida pode citar o caminho; a mensagem do SQLite não leva dado do banco.
    console.error(erro instanceof BackupRecusado ? erro.message : `Backup não concluído: ${erro instanceof Error ? erro.message : 'erro desconhecido'}`);
    process.exitCode = 1;
  }
}

function abrirBancoOuSair(env: Env): Banco {
  try {
    return abrirBanco(path.join(env.AWIKA_DADOS, 'awikabot.db'));
  } catch (erro) {
    if (erro instanceof EsquemaMaisNovo || erro instanceof EsquemaIncompleto) {
      // Um servidor mais antigo que o banco não sobe nem grava nele, nem para revogar aparelhos. O
      // banco a que falta uma tabela ou um índice também não: cada pedido falharia.
      console.error(erro.message);
      process.exit(1);
    }
    throw erro;
  }
}

function administrar(env: Env, comando: string, argumento: string | undefined): void {
  const banco = abrirBancoOuSair(env);

  switch (comando) {
    case 'servir':
      servir(env, banco);
      break;
    case 'parear':
      console.log(`Código de pareamento: ${criarCodigo(banco)}`);
      console.log('Vale por 5 minutos e só uma vez.');
      break;
    case 'dispositivos':
      for (const dispositivo of listarDispositivos(banco)) {
        const situacao = dispositivo.revogadoEm === null ? 'ativo' : 'revogado';
        console.log(`${dispositivo.id}  ${situacao}  visto em ${formatarInstante(dispositivo.vistoEm)}  ${dispositivo.nome}`);
      }
      break;
    case 'revogar':
      if (!argumento || !revogar(banco, argumento)) {
        console.error('Informe o id de um aparelho ativo (veja o comando "dispositivos").');
        process.exitCode = 1;
      } else {
        console.log('Aparelho revogado.');
      }
      break;
    case 'revogar-todos': {
      // Rodado pelo `deploy/restaurar.sh`, com o servidor parado, antes de o banco restaurado atender alguém.
      const revogados = revogarTodos(banco);
      console.log(`${revogados} aparelho(s) revogado(s). Nenhum aparelho entra até parear de novo (comando "parear").`);
      break;
    }
    case 'desligar-rotinas': {
      // Rodado pelo `deploy/restaurar.sh`, logo depois do `revogar-todos`: um banco restaurado
      // noutro lugar não dispara as tarefas de produção.
      const desligadas = desligarTodas(banco);
      console.log(`${desligadas} rotina(s) desligada(s). Quem as liga de novo é a pessoa, pelo app.`);
      break;
    }
    case 'backup':
      copiarBanco(banco, argumento);
      break;
    default:
      console.error(USO);
      process.exitCode = 64;
  }
  // Fechar grava no arquivo do banco o que ficou no diário (WAL): depois de um comando, o
  // `awikabot.db` sozinho tem tudo, e é só ele que a restauração leva para o lugar. O Node já fecha
  // o banco ao sair; aqui isso não depende dele, e o `pnpm verificar` confere que não sobra diário.
  if (comando !== 'servir') banco.close();
}

/**
 * Confere um arquivo de banco, sem abrir o banco do servidor nem gravar nada. É o que o
 * `deploy/restaurar.sh` roda sobre o banco extraído, antes de ele ir para o lugar.
 */
function conferirArquivoDoBanco(arquivo: string | undefined): void {
  if (!arquivo) {
    console.error('Informe o arquivo do banco a conferir.');
    process.exitCode = 64;
    return;
  }
  try {
    const resumo = conferirBanco(arquivo);
    console.log(`Banco íntegro: esquema ${resumo.versaoDoEsquema}, ${resumo.bots} bot(s), ${resumo.mensagens} mensagem(ns), ${resumo.aparelhosAtivos} aparelho(s) ativo(s)`);
  } catch (erro) {
    // A mensagem do SQLite não leva dado do banco.
    const conhecido = erro instanceof BackupRecusado || erro instanceof EsquemaMaisNovo;
    console.error(conhecido ? erro.message : `O arquivo não é um banco íntegro: ${erro instanceof Error ? erro.message : 'erro desconhecido'}`);
    process.exitCode = 1;
  }
}

const [comando = 'servir', argumento] = process.argv.slice(2);
if (comando === 'manter-assinatura') {
  try {
    const env = lerEnvOuSair();
    if (env.AWIKA_GANCHO !== 'gerenciado' || env.AWIKA_ISOLAMENTO !== 'local' || env.AWIKA_DADOS !== '/data' ||
        (argumento !== MOTOR_PADRAO && argumento !== MOTOR_CODEX && argumento !== MOTOR_ANTIGRAVITY)) process.exit(1);
    console.log(await manterAssinatura(argumento, ambienteDoMotor(process.env, argumento)));
  } catch {
    process.exit(1);
  }
} else if (comando === 'turno-isolado') {
  try {
    const env = lerEnvOuSair();
    if (env.AWIKA_MOTOR !== 'claude-code' || env.AWIKA_GANCHO !== 'gerenciado' || env.AWIKA_ISOLAMENTO !== 'local') process.exit(1);
    await executarIsolado((id) => criarMotores(env, id), comandoDoGancho());
  } catch {
    process.exit(1);
  }
} else if (comando === 'gancho') {
  // Chamado pelo motor antes de cada ferramenta. Não abre o banco nem lê a configuração do servidor.
  await executarGancho(lerEnvDoGancho(process.env));
} else if (comando === 'google-executar') {
  // Chamado por um turno (local ou no contêiner isolado) para executar uma operação tipada no
  // conector Google pelo canal do gancho. Não abre o banco nem lê credenciais OAuth.
  const ok = await executarGoogleCli(lerEnvDoGancho(process.env));
  process.exitCode = ok ? 0 : 1;
} else if (comando === 'mcp-google') {
  // Servidor MCP stdio fechado expondo apenas a ferramenta tipada `google_executar` sobre o canal
  // do gancho em loopback (local ou no contêiner isolado). Sem banco nem credenciais OAuth.
  await executarMcpGoogle({ configuracao: lerEnvDoGancho(process.env), versao: pacote.version });
} else if (comando === 'gancho-antigravity') {
  // Chamado pelo Antigravity antes de cada ferramenta. Decide só pelo nome dela, e no terminal
  // reescreve a linha do comando para ela partir da pasta do bot; sair sem dizer nada deixa o
  // pedido de permissão seguir para o driver.
  let entrada = '';
  try {
    entrada = readFileSync(0, 'utf8');
  } catch {
    // Sem entrada, o gancho nega.
  }
  const decisao = decidirNoGanchoDoAntigravity(entrada, lerPastaDoBot(process.env), lerGoogleMcpAtivo(process.env));
  if (decisao !== null) process.stdout.write(JSON.stringify(decisao));
} else if (comando === 'configuracao-do-motor') {
  // Usado no build da imagem: imprime a configuração gerenciada do motor, com o gancho deste programa.
  console.log(JSON.stringify(configuracaoGerenciada(comandoDoGancho()), null, 2));
} else if (comando === 'configuracao-do-codex') {
  // Usado no build da imagem: imprime /etc/codex/managed_config.toml ou /etc/codex/requirements.toml.
  if (argumento === 'configuracao') process.stdout.write(configuracaoDoCodexToml());
  else if (argumento === 'requisitos') process.stdout.write(requisitosDoCodexToml());
  else {
    console.error(USO);
    process.exitCode = 64;
  }
} else if (comando === 'conferir-banco') {
  conferirArquivoDoBanco(argumento);
} else if (comando === 'migrar-compose-para-isolado') {
  executarMigracaoCompose(process.argv.slice(3));
} else if (comando === 'julgar') {
  await julgar(lerEnvOuSair(), process.argv.slice(3));
} else if (comando === 'saude') {
  // Chamado pelo health check da imagem. Não abre o banco: pergunta ao servidor que está no ar.
  const env = lerEnvOuSair();
  const { saudavel, derrubou } = await conferirSaude({
    host: env.AWIKA_HOST,
    porta: env.AWIKA_PORTA,
    reiniciar: argumento === '--reiniciar',
    pasta: env.AWIKA_DADOS,
  });
  if (derrubou) console.error('O servidor não respondeu a conferências seguidas e foi derrubado para reiniciar.');
  process.exitCode = saudavel ? 0 : 1;
} else {
  administrar(lerEnvOuSair(), comando, argumento);
}
