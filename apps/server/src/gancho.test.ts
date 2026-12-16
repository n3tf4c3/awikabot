// O lado do gancho que o motor executa: qualquer coisa fora do esperado tem de virar "negar".
import { createServer, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { afterAll, afterEach, describe, expect, it } from 'vitest';
import { normalizarCodigoPareamento } from '@awikabot/core';
import { AcessosDosMotores } from './acessos';
import { criarAmbiente, pastaDoAmbiente } from './ambientes';
import { GestorDeAprovacoes } from './aprovacoes';
import { abrirBanco } from './banco';
import { criarBot } from './bots';
import { CATALOGO } from './catalogo';
import { criarCodigo, parear } from './dispositivos';
import { configuracaoGerenciada, configuracaoPorOpcao, gerenciadaInstalada, PRAZO_DO_GANCHO_S } from './configuracao-motor';
import { listarMensagensDaTarefa } from './conversa';
import { Barramento } from './eventos';
import {
  chamarGoogleNoServidor,
  criarAppDoGancho,
  executarGancho,
  executarGoogleCli,
  Ganchos,
  PRAZO_DO_PEDIDO_MS,
  TAMANHO_MAXIMO_PEDIDO_GOOGLE,
  type RespostaDoGancho,
  type RespostaGoogleDoTurno,
} from './gancho';
import { GestorIntegracaoGoogle } from './google';
import { classificarFalha, prepararChamada } from './motor-claude-code';
import { criarMotorDirigido, type TurnoDirigido } from './motor-dirigido';
import { FERRAMENTA_BUSCA_MCP, FERRAMENTA_MCP_GOOGLE, TERMINAL_BLOQUEADO } from './politica';
import { criarTarefa, moverTarefa } from './tarefas';
import { GestorDeTurnos } from './turnos';

const servidores: Server[] = [];
afterEach(async () => {
  for (const servidor of servidores.splice(0)) {
    servidor.closeAllConnections();
    await new Promise<void>((fim) => servidor.close(() => fim()));
  }
});

async function subir(tratar: Parameters<typeof createServer>[1]): Promise<number> {
  const servidor = createServer(tratar);
  servidores.push(servidor);
  await new Promise<void>((pronto) => servidor.listen(0, '127.0.0.1', () => pronto()));
  return (servidor.address() as AddressInfo).port;
}

async function rodar(configuracao: { porta: number; token: string } | null, prazoMs = 2000) {
  const saidas: string[] = [];
  await executarGancho(configuracao, { prazoMs, escrever: (saida) => saidas.push(saida), lerEntrada: () => '{"tool_name":"Bash"}' });
  expect(saidas).toHaveLength(1);
  const { hookSpecificOutput: resposta } = JSON.parse(saidas[0] ?? '{}') as {
    hookSpecificOutput: { hookEventName: string; permissionDecision: string; permissionDecisionReason: string };
  };
  expect(resposta.hookEventName).toBe('PreToolUse');
  return { decisao: resposta.permissionDecision, motivo: resposta.permissionDecisionReason };
}

describe('gancho executado pelo motor', () => {
  it('repassa a decisão de permitir, com o token do turno', async () => {
    let tokenRecebido: string | undefined;
    const porta = await subir((pedido, resposta) => {
      tokenRecebido = String(pedido.headers['x-awika-turno']);
      resposta.end(JSON.stringify({ decisao: 'allow', motivo: 'aprovado pela pessoa' }));
    });
    expect(await rodar({ porta, token: 'token-do-turno' })).toEqual({ decisao: 'allow', motivo: 'aprovado pela pessoa' });
    expect(tokenRecebido).toBe('token-do-turno');
  });

  it('nega sem configuração', async () => {
    expect(await rodar(null)).toEqual({ decisao: 'deny', motivo: 'gancho sem configuração' });
  });

  it('nega quando não há servidor na porta', async () => {
    const porta = await subir(() => {});
    servidores[0]?.close();
    expect((await rodar({ porta, token: 'x' })).decisao).toBe('deny');
  });

  it.each([
    ['uma resposta que não é JSON', 'isto não é JSON'],
    ['uma decisão desconhecida', JSON.stringify({ decisao: 'talvez' })],
    ['um corpo vazio', ''],
  ])('nega diante de %s', async (_caso, corpo) => {
    const porta = await subir((_pedido, resposta) => resposta.end(corpo));
    expect((await rodar({ porta, token: 'x' })).decisao).toBe('deny');
  });

  it('nega por conta própria quando o servidor aceita o pedido e nunca responde', async () => {
    const porta = await subir(() => {
      // Servidor travado: recebe e fica em silêncio.
    });
    const inicio = Date.now();
    expect(await rodar({ porta, token: 'x' }, 150)).toEqual({ decisao: 'deny', motivo: 'servidor de aprovação não respondeu a tempo' });
    expect(Date.now() - inicio).toBeLessThan(1500);
  });

  it('desiste antes de o motor cortar o gancho', () => {
    // Um gancho cortado pelo motor não bloqueia a ferramenta: o gancho precisa negar primeiro.
    expect(PRAZO_DO_PEDIDO_MS).toBeLessThan(PRAZO_DO_GANCHO_S * 1000);
  });
});

describe('gancho de um turno de tarefa', () => {
  it('no turno de tarefa a pasta de trabalho é a do ambiente: leitura dentro dela passa, a pasta do próprio bot fica de fora, e o pedido leva a tarefa', async () => {
    const raiz = mkdtempSync(path.join(os.tmpdir(), 'awikabot-gancho-tarefa-'));
    const banco = abrirBanco(':memory:');
    try {
      const barramento = new Barramento();
      const ganchos = new Ganchos();
      const aprovacoes = new GestorDeAprovacoes({ banco, barramento });
      const gancho = criarAppDoGancho({ ganchos, aprovacoes });
      const dirigido = criarMotorDirigido();
      const turnos = new GestorDeTurnos({
        banco,
        barramento,
        motor: dirigido.motor,
        limite: 4,
        pastaDosBots: raiz,
        aprovacoes: { ganchos, aprovacoes, comando: 'gancho-de-teste', porta: 1 },
      });
      const perguntar = async (turno: TurnoDirigido, ferramenta: string, entrada: Record<string, unknown>): Promise<RespostaDoGancho> => {
        const resposta = await gancho.request('/gancho', {
          method: 'POST',
          headers: { 'content-type': 'application/json', 'x-awika-turno': turno.pedido.gancho?.token ?? '' },
          body: JSON.stringify({ tool_name: ferramenta, tool_input: entrada }),
        });
        return (await resposta.json()) as RespostaDoGancho;
      };

      const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
      const ambienteId = criarAmbiente(banco, { nome: 'Site' }).id;
      const criada = criarTarefa(banco, ambienteId, { botId: bot.id, templateId: null, titulo: 'Tarefa', descricao: '', prioridade: 1 });
      if (!criada.ok) throw new Error('a tarefa do teste não foi criada');
      const pronta = moverTarefa(banco, criada.tarefa.id, 'pronta');
      if (!pronta.ok) throw new Error('a tarefa do teste não foi para Pronta');
      const doAmbiente = pastaDoAmbiente(raiz, ambienteId);
      const doBot = path.resolve(raiz, bot.id);
      expect(doAmbiente).not.toBe(doBot);

      // O turno da tarefa: o gestor registra no gancho a pasta do ambiente e a tarefa.
      expect(turnos.iniciarDaTarefa({ bot, tarefa: pronta.tarefa, pasta: doAmbiente, instrucoes: '', texto: 'Tarefa' }).ok).toBe(true);
      const daTarefa = dirigido.turnos[0]!;
      expect(daTarefa.pedido.pasta).toBe(doAmbiente);
      expect(await perguntar(daTarefa, 'Read', { file_path: path.join(doAmbiente, 'notas.txt') })).toMatchObject({ decisao: 'allow' });
      const fora = 'o bot só lê arquivos da própria pasta de trabalho';
      expect(await perguntar(daTarefa, 'Read', { file_path: path.join(doBot, 'notas.txt') })).toEqual({ decisao: 'deny', motivo: fora });
      expect(await perguntar(daTarefa, 'Write', { file_path: path.join(doBot, 'notas.txt'), content: 'x' })).toMatchObject({ decisao: 'deny' });
      expect(aprovacoes.pendentes()).toEqual([]);

      // O que pede aprovação leva a tarefa, com o bot e a resposta do turno.
      const resposta = listarMensagensDaTarefa(banco, pronta.tarefa.id, null, 10).mensagens[1]!;
      const comando = perguntar(daTarefa, 'Bash', { command: 'echo tarefa' });
      const gravacao = perguntar(daTarefa, 'Write', { file_path: path.join(doAmbiente, 'notas.txt'), content: 'x' });
      const esperando = async (quantos: number): Promise<void> => {
        for (let i = 0; i < 400 && aprovacoes.pendentes().length < quantos; i += 1) await new Promise((ok) => setTimeout(ok, 5));
        expect(aprovacoes.pendentes()).toHaveLength(quantos);
      };
      await esperando(2);
      for (const pendente of aprovacoes.pendentes()) {
        expect(pendente).toMatchObject({ tarefaId: pronta.tarefa.id, botId: bot.id, mensagemId: resposta.id, estado: 'pendente' });
      }
      expect(aprovacoes.pendentes().map((pendente) => pendente.ferramenta).sort()).toEqual(['Bash', 'Write']);
      // O fim do turno expira os dois, e o motor recebe "negado".
      daTarefa.terminar();
      expect(await comando).toMatchObject({ decisao: 'deny' });
      expect(await gravacao).toMatchObject({ decisao: 'deny' });
      for (let i = 0; i < 400 && turnos.ativo(bot.id); i += 1) await new Promise((ok) => setTimeout(ok, 5));
      expect(turnos.ativo(bot.id)).toBe(false);

      // Na conversa do mesmo bot, a pasta é a dele, a do ambiente fica de fora, e o pedido não tem tarefa.
      expect(turnos.iniciar(bot, 'oi').ok).toBe(true);
      const daConversa = dirigido.turnos[1]!;
      expect(daConversa.pedido.pasta).toBe(doBot);
      expect(await perguntar(daConversa, 'Read', { file_path: path.join(doBot, 'notas.txt') })).toMatchObject({ decisao: 'allow' });
      expect(await perguntar(daConversa, 'Read', { file_path: path.join(doAmbiente, 'notas.txt') })).toEqual({ decisao: 'deny', motivo: fora });
      const semTarefa = perguntar(daConversa, 'Bash', { command: 'echo conversa' });
      await esperando(1);
      expect(aprovacoes.pendentes()[0]).toMatchObject({ tarefaId: null, botId: bot.id });
      daConversa.terminar();
      expect(await semTarefa).toMatchObject({ decisao: 'deny' });
      for (let i = 0; i < 400 && turnos.ativo(bot.id); i += 1) await new Promise((ok) => setTimeout(ok, 5));
      // O token de um turno que terminou não vale mais.
      expect(await perguntar(daTarefa, 'Read', { file_path: path.join(doAmbiente, 'notas.txt') })).toEqual({ decisao: 'deny', motivo: 'turno desconhecido' });
    } finally {
      banco.close();
      rmSync(raiz, { recursive: true, force: true });
    }
  });

  it('no turno de bot revisor com pasta de leitura, deixa ler só o ambiente e nega escrita e comandos sem cartão', async () => {
    const raiz = mkdtempSync(path.join(os.tmpdir(), 'awika-gancho-revisor-'));
    const ambiente = path.join(raiz, 'amb');
    const fora = path.join(raiz, 'fora');
    try {
      const ganchos = new Ganchos();
      let cartoes = 0;
      const aprovacoes = {
        pedir: async () => {
          cartoes += 1;
          return 'aprovar' as const;
        },
      } as unknown as GestorDeAprovacoes;
      const app = criarAppDoGancho({ ganchos, aprovacoes });
      const token = ganchos.registrarDecisor(ambiente);
      const perguntar = async (ferramenta: string, entrada: Record<string, unknown>): Promise<RespostaDoGancho> => {
        const resposta = await app.request('/gancho', {
          method: 'POST',
          headers: { 'content-type': 'application/json', 'x-awika-turno': token },
          body: JSON.stringify({ tool_name: ferramenta, tool_input: entrada }),
        });
        return (await resposta.json()) as RespostaDoGancho;
      };

      expect(await perguntar('StructuredOutput', { resposta: 'aprovada', motivo: 'ok' })).toEqual({
        decisao: 'allow',
        motivo: 'entrega da resposta',
      });
      expect(await perguntar('Read', { file_path: path.join(ambiente, 'codigo.ts') })).toEqual({
        decisao: 'allow',
        motivo: 'leitura dentro da pasta do ambiente',
      });
      expect(await perguntar('Read', { file_path: path.join(fora, 'segredo.txt') })).toEqual({
        decisao: 'deny',
        motivo: 'o bot só lê arquivos da própria pasta de trabalho',
      });
      expect(await perguntar('Write', { file_path: path.join(ambiente, 'codigo.ts'), content: 'x' })).toEqual({
        decisao: 'deny',
        motivo: 'o turno do bot revisor só lê arquivos da pasta do ambiente',
      });
      expect(await perguntar('Bash', { command: 'ls' })).toEqual({
        decisao: 'deny',
        motivo: 'o turno do bot revisor só lê arquivos da pasta do ambiente',
      });
      expect(cartoes).toBe(0);
    } finally {
      rmSync(raiz, { recursive: true, force: true });
    }
  });
});

describe('configuração do motor', () => {
  const pasta = mkdtempSync(path.join(os.tmpdir(), 'awikabot-config-motor-'));
  afterAll(() => {
    rmSync(pasta, { recursive: true, force: true });
  });
  const comando = '"/usr/local/bin/node" "/app/server.mjs" gancho';

  it('a gerenciada leva o gancho em toda ferramenta e bloqueia ganchos de outras origens', () => {
    expect(configuracaoGerenciada(comando)).toEqual({
      allowManagedHooksOnly: true,
      hooks: { PreToolUse: [{ matcher: '*', hooks: [{ type: 'command', command: comando, timeout: PRAZO_DO_GANCHO_S }] }] },
    });
  });

  it('só dá a instalação por boa quando o arquivo é exatamente o esperado', () => {
    const arquivo = path.join(pasta, 'managed-settings.json');
    expect(gerenciadaInstalada(comando, arquivo)).toBe(false);

    writeFileSync(arquivo, JSON.stringify(configuracaoGerenciada(comando), null, 2));
    expect(gerenciadaInstalada(comando, arquivo)).toBe(true);
    expect(gerenciadaInstalada('"node" "outro.mjs" gancho', arquivo)).toBe(false);

    writeFileSync(arquivo, JSON.stringify({ ...configuracaoGerenciada(comando), allowManagedHooksOnly: false }));
    expect(gerenciadaInstalada(comando, arquivo)).toBe(false);
    writeFileSync(arquivo, JSON.stringify(configuracaoPorOpcao(comando)));
    expect(gerenciadaInstalada(comando, arquivo)).toBe(false);
    writeFileSync(arquivo, 'não é JSON');
    expect(gerenciadaInstalada(comando, arquivo)).toBe(false);
  });
});

describe('chamada do motor', () => {
  const gancho = { comando: 'node server.mjs gancho', porta: 8791, token: 'token-do-turno' };
  const pedido = { instrucoes: 'Seja breve.', modelo: 'claude-opus-5-5', esforco: 'high', sessao: 'sessao-1', gancho };

  it('nunca lê a configuração deixada na pasta do bot', () => {
    for (const ganchoGerenciado of [true, false]) {
      expect(prepararChamada(pedido, { ambiente: {}, ganchoGerenciado }).args).toContain('--setting-sources=user');
    }
  });

  it('fora da imagem, leva o gancho na linha de comando', () => {
    const { args } = prepararChamada(pedido, { ambiente: {}, ganchoGerenciado: false });
    expect(args).toContain(`--settings=${JSON.stringify(configuracaoPorOpcao(gancho.comando))}`);
  });

  it('na imagem, o gancho é o gerenciado e não vai na linha de comando', () => {
    const { args } = prepararChamada(pedido, { ambiente: {}, ganchoGerenciado: true });
    expect(args.some((arg) => arg.startsWith('--settings='))).toBe(false);
  });

  it('entrega ao gancho a porta e o token deste turno, por cima do que vier do ambiente', () => {
    const { ambiente } = prepararChamada(pedido, { ambiente: { PATH: '/usr/bin', AWIKA_TURNO_TOKEN: 'velho' }, ganchoGerenciado: true });
    expect(ambiente).toEqual({ PATH: '/usr/bin', AWIKA_PORTA_GANCHO: '8791', AWIKA_TURNO_TOKEN: 'token-do-turno' });
  });

  it('toda opção vai na forma nome=valor', () => {
    const { args } = prepararChamada(pedido, { ambiente: {}, ganchoGerenciado: false });
    expect(args.filter((arg) => arg !== '-p' && !/^--[a-z-]+(=|$)/.test(arg))).toEqual([]);
    expect(args).toContain('--append-system-prompt=Seja breve.');
    expect(args).toContain('--resume=sessao-1');
    expect(args).toContain('--effort=high');
  });

  it('o turno de bot não tira ferramentas nem prende a resposta a um esquema', () => {
    const { args } = prepararChamada(pedido, { ambiente: {}, ganchoGerenciado: true });
    expect(args.some((arg) => arg.startsWith('--tools') || arg.startsWith('--json-schema') || arg === '--strict-mcp-config')).toBe(false);
  });

  it('o turno de decisão roda sem ferramentas nem servidor MCP, com a resposta presa ao esquema', () => {
    const esquema = { type: 'object', properties: { resposta: { type: 'boolean' } } };
    const { args } = prepararChamada({ ...pedido, saida: { esquema } }, { ambiente: {}, ganchoGerenciado: true });
    expect(args).toEqual(expect.arrayContaining(['--tools=', '--strict-mcp-config', `--json-schema=${JSON.stringify(esquema)}`, '--setting-sources=user']));
    expect(args.filter((arg) => arg !== '-p' && !/^--[a-z-]+(=|$)/.test(arg))).toEqual([]);
  });

  it('o turno de bot revisor com leitura libera só Read, Glob e Grep, sem servidor MCP e preso ao esquema', () => {
    const esquema = { type: 'object', properties: { resposta: { type: 'string' } } };
    const { args } = prepararChamada({ ...pedido, saida: { esquema, permitirLeitura: true } }, { ambiente: {}, ganchoGerenciado: true });
    expect(args).toEqual(
      expect.arrayContaining(['--tools=Read,Glob,Grep', '--strict-mcp-config', `--json-schema=${JSON.stringify(esquema)}`, '--setting-sources=user']),
    );
    expect(args).not.toContain('--tools=');
    expect(args.filter((arg) => arg !== '-p' && !/^--[a-z-]+(=|$)/.test(arg))).toEqual([]);
  });

  it('sem modelo nem esforço, deixa o padrão do motor', () => {
    const { args } = prepararChamada({ ...pedido, modelo: null, esforco: null }, { ambiente: {}, ganchoGerenciado: true });
    expect(args.some((arg) => arg.startsWith('--model') || arg.startsWith('--effort'))).toBe(false);
  });

  it('habilita mcp-google com --strict-mcp-config só para bot autorizado, nunca para decisor e sem token em argv', () => {
    const cmd = { command: '/usr/local/bin/node', args: ['/app/server.mjs', 'mcp-google'] };
    const { args, ambiente } = prepararChamada(
      { ...pedido, mcpGoogle: true },
      { ambiente: { PATH: '/usr/bin' }, ganchoGerenciado: true, comandoMcpGoogle: cmd },
    );
    expect(args).toContain('--strict-mcp-config');
    const mcpArg = args.find((arg) => arg.startsWith('--mcp-config='));
    expect(mcpArg).toBeDefined();
    expect(JSON.parse(mcpArg!.slice('--mcp-config='.length))).toEqual({
      mcpServers: { awikabot_google: { command: '/usr/local/bin/node', args: ['/app/server.mjs', 'mcp-google'] } },
    });
    expect(args.join(' ')).not.toContain(gancho.token);
    expect(args.filter((arg) => arg !== '-p' && !/^--[a-z-]+(=|$)/.test(arg))).toEqual([]);
    expect(ambiente).toMatchObject({ AWIKA_PORTA_GANCHO: String(gancho.porta), AWIKA_TURNO_TOKEN: gancho.token });

    // Decisor nunca recebe mcp-google mesmo se mcpGoogle vier true.
    const decisor = prepararChamada(
      { ...pedido, mcpGoogle: true, saida: { esquema: { type: 'object' } } },
      { ambiente: {}, ganchoGerenciado: true, comandoMcpGoogle: cmd },
    );
    expect(decisor.args.some((arg) => arg.startsWith('--mcp-config='))).toBe(false);

    // Sem gancho ou sem comandoMcpGoogle, nada é adicionado.
    expect(prepararChamada({ ...pedido, mcpGoogle: true, gancho: null }, { ambiente: {}, ganchoGerenciado: true, comandoMcpGoogle: cmd }).args.some((arg) => arg.startsWith('--mcp-config='))).toBe(false);
    expect(prepararChamada({ ...pedido, mcpGoogle: true }, { ambiente: {}, ganchoGerenciado: true }).args.some((arg) => arg.startsWith('--mcp-config='))).toBe(false);
  });
});

describe('gancho com terminal bloqueado e conector Google', () => {
  it('permite mcp-google e ToolSearch mesmo com terminal bloqueado só para turno de bot com Google habilitado', async () => {
    const raiz = mkdtempSync(path.join(os.tmpdir(), 'awikabot-gancho-bloqueado-'));
    try {
      const acessos = new AcessosDosMotores({
        pasta: path.join(raiz, 'acessos'),
        catalogo: CATALOGO,
        ambientes: {},
        codex: { binario: 'codex' },
        bloquearTerminal: true,
      });
      const ganchos = new Ganchos(acessos);
      const app = criarAppDoGancho({ ganchos, aprovacoes: null });
      const perguntar = async (token: string, ferramenta: string): Promise<RespostaDoGancho> => {
        const res = await app.request('/gancho', {
          method: 'POST',
          headers: { 'content-type': 'application/json', 'x-awika-turno': token },
          body: JSON.stringify({ tool_name: ferramenta, tool_input: {} }),
        });
        return (await res.json()) as RespostaDoGancho;
      };

      const tokenComGoogle = ganchos.registrar({ botId: 'bot-1', mensagemId: 'm1', pasta: raiz, funcao: 'agenda', googleHabilitado: true });
      const tokenSemGoogle = ganchos.registrar({ botId: 'bot-2', mensagemId: 'm2', pasta: raiz });
      const tokenDecisor = ganchos.registrarDecisor(raiz);

      expect(await perguntar(tokenComGoogle, FERRAMENTA_MCP_GOOGLE)).toEqual({ decisao: 'allow', motivo: 'conector Google do bot' });
      expect(await perguntar(tokenComGoogle, FERRAMENTA_BUSCA_MCP)).toEqual({
        decisao: 'allow',
        motivo: 'descoberta de ferramenta do conector Google',
      });
      expect((await perguntar(tokenComGoogle, 'Bash')).decisao).toBe('deny');
      expect((await perguntar(tokenComGoogle, 'mcp__outro__rodar')).decisao).toBe('deny');

      // Bot sem Google habilitado continua bloqueado pelo terminal.
      expect(await perguntar(tokenSemGoogle, FERRAMENTA_MCP_GOOGLE)).toEqual({ decisao: 'deny', motivo: TERMINAL_BLOQUEADO });
      expect(await perguntar(tokenSemGoogle, FERRAMENTA_BUSCA_MCP)).toEqual({ decisao: 'deny', motivo: TERMINAL_BLOQUEADO });

      // Decisor nunca recebe acesso ao conector Google.
      expect((await perguntar(tokenDecisor, FERRAMENTA_MCP_GOOGLE)).decisao).toBe('deny');
      expect((await perguntar(tokenDecisor, FERRAMENTA_BUSCA_MCP)).decisao).toBe('deny');
    } finally {
      rmSync(raiz, { recursive: true, force: true });
    }
  });
});

describe('classificação da falha do motor para o log', () => {
  it.each([
    ['No conversation found with session ID: abc', 'sessão do motor não encontrada'],
    ['Invalid API key · Please run /login', 'motor sem login válido'],
    ['Login reached its time limit', 'motor sem login válido'],
    ['Login expired', 'motor sem login válido'],
    ['OAuth refresh failed: getaddrinfo EAI_AGAIN', 'não classificado'],
    ['Claude usage limit reached. Your limit will reset at 3pm', 'limite de uso do motor'],
    ['', 'sem saída de erro'],
    ['a pessoa escreveu: minha senha é 1234', 'não classificado'],
  ])('%s', (saida, classe) => {
    expect(classificarFalha(saida)).toBe(classe);
  });
});

describe('ponte segura de turno para o conector Google', () => {
  it('isola permissões por turno, recusa decisor e bloqueia escrita até aprovação humana sem expor tokens', async () => {
    const raiz = mkdtempSync(path.join(os.tmpdir(), 'awikabot-gancho-google-'));
    const banco = abrirBanco(':memory:');
    try {
      const barramento = new Barramento();
      const eventos: { tipo: string; aprovacao?: { id: string; estado: string } }[] = [];
      barramento.assinar(undefined, (item) => {
        eventos.push(item.evento as { tipo: string; aprovacao?: { id: string; estado: string } });
      });

      const chamadasExternas: string[] = [];
      const fetchMock: typeof fetch = async (input) => {
        const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url;
        if (url === 'https://oauth2.googleapis.com/token') {
          return new Response(
            JSON.stringify({
              access_token: 'token-teste-0000',
              refresh_token: 'refresh-teste-0000',
              expires_in: 3600,
              scope: 'https://www.googleapis.com/auth/calendar.readonly https://www.googleapis.com/auth/gmail.send',
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          );
        }
        return new Response(null, { status: 200 });
      };

      const google = new GestorIntegracaoGoogle({
        banco,
        pastaCredenciais: path.join(raiz, 'acessos', 'google'),
        clientId: 'cliente-gancho-google',
        fetchFn: fetchMock,
        conector: {
          async executar(pedido) {
            chamadasExternas.push(`${pedido.servico}.${pedido.operacao}:${pedido.destino}`);
            return { resumo: `OK ${pedido.servico}.${pedido.operacao} (${pedido.destino})` };
          },
        },
      });
      const inicio = google.iniciarOAuth({
        servicos: [
          { servico: 'calendar', leitura: true, escrita: false },
          { servico: 'gmail', leitura: false, escrita: true },
        ],
        redirectUri: 'http://127.0.0.1:43210/cb',
      });
      if (!inicio.ok) throw new Error(inicio.erro);
      expect((await google.concluirOAuth({ codigo: 'ok', estado: inicio.dados.estado })).ok).toBe(true);

      const botAutorizado = criarBot(banco, { nome: 'Secretaria', instrucoes: '', modelo: null });
      const botSemPermissao = criarBot(banco, { nome: 'Outro', instrucoes: '', modelo: null });
      const pareado = parear(banco, normalizarCodigoPareamento(criarCodigo(banco))!, 'Desktop')!;
      google.atualizarPermissoesDoBot(botAutorizado.id, [
        { servico: 'calendar', leitura: true, escrita: false },
        { servico: 'gmail', leitura: false, escrita: true },
      ]);

      const ganchos = new Ganchos();
      const tokenOk = ganchos.registrar({ botId: botAutorizado.id, mensagemId: 'm1', pasta: raiz });
      const tokenOutro = ganchos.registrar({ botId: botSemPermissao.id, mensagemId: 'm2', pasta: raiz });
      const tokenDecisor = ganchos.registrarDecisor(raiz);
      const gancho = criarAppDoGancho({ ganchos, aprovacoes: null, google, barramento, prazoAprovacaoGoogleMs: 300 });

      const chamar = async (token: string, corpo: unknown) => {
        const res = await gancho.request('/google/executar', {
          method: 'POST',
          headers: { 'content-type': 'application/json', 'x-awika-turno': token },
          body: JSON.stringify(corpo),
        });
        return { status: res.status, corpo: (await res.json()) as RespostaGoogleDoTurno };
      };

      // 1. Token desconhecido e turno de decisor são sempre recusados.
      expect((await chamar('invalido', { servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'primary' })).status).toBe(401);
      expect(await chamar(tokenDecisor, { servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'primary' })).toEqual({
        status: 403,
        corpo: { ok: false, erro: 'decisor_sem_google' },
      });

      // 2. Leitura autorizada passa só para o bot com permissão e sem vazar tokens.
      const leituraOk = await chamar(tokenOk, { servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'primary' });
      expect(leituraOk).toEqual({ status: 200, corpo: { ok: true, resumo: 'OK calendar.listar_eventos (primary)' } });
      expect(JSON.stringify(leituraOk)).not.toContain('token-teste-0000');

      const leituraOutro = await chamar(tokenOutro, { servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'primary' });
      expect(leituraOutro).toEqual({ status: 403, corpo: { ok: false, erro: 'permissao_negada' } });

      // 3. Escrita bloqueia até decisão humana (ignorando aprovacaoId forjado pelo turno) e executa após aprovação.
      const esperaAprovar = chamar(tokenOk, {
        servico: 'gmail',
        modo: 'escrita',
        operacao: 'enviar',
        destino: 'equipe@exemplo.test',
        resumoAcao: 'Enviar ata',
        aprovacaoId: 'aprovforjada0001',
      });
      await new Promise((ok) => setTimeout(ok, 20));
      const pendente1 = google.listarAprovacoesPendentes()[0]!;
      expect(pendente1.id).not.toBe('aprovforjada0001');
      expect(eventos.some((e) => e.tipo === 'google_aprovacao_pedida' && e.aprovacao?.id === pendente1.id)).toBe(true);
      expect(chamadasExternas).toEqual(['calendar.listar_eventos:primary']);

      google.decidirAprovacao(pendente1.id, 'aprovar', pareado.dispositivo.id);
      expect(await esperaAprovar).toEqual({ status: 200, corpo: { ok: true, resumo: 'OK gmail.enviar (equipe@exemplo.test)' } });
      expect(chamadasExternas).toEqual(['calendar.listar_eventos:primary', 'gmail.enviar:equipe@exemplo.test']);

      // 4. Negação humana bloqueia sem chamar o conector.
      const esperaNegar = chamar(tokenOk, {
        servico: 'gmail',
        modo: 'escrita',
        operacao: 'enviar',
        destino: 'nao@exemplo.test',
        resumoAcao: 'Não enviar',
      });
      await new Promise((ok) => setTimeout(ok, 20));
      const pendente2 = google.listarAprovacoesPendentes()[0]!;
      google.decidirAprovacao(pendente2.id, 'negar', pareado.dispositivo.id);
      expect(await esperaNegar).toEqual({ status: 403, corpo: { ok: false, erro: 'aprovacao_negada' } });
      expect(chamadasExternas).toHaveLength(2);

      // 5. Prazo vencido bloqueia e emite evento de expiração.
      const esperaExpirar = await chamar(tokenOk, {
        servico: 'gmail',
        modo: 'escrita',
        operacao: 'enviar',
        destino: 'tarde@exemplo.test',
        resumoAcao: 'Expira',
      });
      expect(esperaExpirar).toEqual({ status: 403, corpo: { ok: false, erro: 'aprovacao_expirada' } });
      expect(chamadasExternas).toHaveLength(2);

      // 6. Se o turno encerrar enquanto espera, expira a aprovação imediatamente e libera a requisição sem depender da decisão humana.
      const tokenCurto = ganchos.registrar({ botId: botAutorizado.id, mensagemId: 'm3', pasta: raiz });
      const esperaEncerrado = chamar(tokenCurto, {
        servico: 'gmail',
        modo: 'escrita',
        operacao: 'enviar',
        destino: 'abortado@exemplo.test',
        resumoAcao: 'Turno vai parar',
      });
      await new Promise((ok) => setTimeout(ok, 20));
      const pendente4 = google.listarAprovacoesPendentes()[0]!;
      ganchos.remover(tokenCurto);
      expect(await esperaEncerrado).toEqual({ status: 401, corpo: { ok: false, erro: 'turno_encerrado' } });
      expect(google.listarAprovacoesPendentes()).toHaveLength(0);
      expect(eventos.some((e) => e.tipo === 'google_aprovacao_resolvida' && e.aprovacao?.id === pendente4.id)).toBe(true);
      expect(google.decidirAprovacao(pendente4.id, 'aprovar', pareado.dispositivo.id)).toBe('ja_resolvida');
      expect(chamadasExternas).toHaveLength(2);

      // 7. Corpo acima do teto de 64 KiB é recusado com 413.
      const grande = await gancho.request('/google/executar', {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-awika-turno': tokenOk },
        body: JSON.stringify({ servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'x'.repeat(TAMANHO_MAXIMO_PEDIDO_GOOGLE + 64) }),
      });
      expect(grande.status).toBe(413);
      expect(await grande.json()).toEqual({ ok: false, erro: 'pedido_grande_demais' });

      // 8. Desconectar a conta Google durante a espera desbloqueia e impede execução.
      const esperaDesconectar = chamar(tokenOk, {
        servico: 'gmail',
        modo: 'escrita',
        operacao: 'enviar',
        destino: 'desc@exemplo.test',
        resumoAcao: 'Conta desconectada',
      });
      await new Promise((ok) => setTimeout(ok, 20));
      await google.desconectar();
      expect(await esperaDesconectar).toEqual({ status: 403, corpo: { ok: false, erro: 'aprovacao_expirada' } });
      expect(chamadasExternas).toHaveLength(2);

      google.encerrar();
    } finally {
      banco.close();
      rmSync(raiz, { recursive: true, force: true });
    }
  });
});

describe('chamarGoogleNoServidor e executarGoogleCli', () => {
  it('falha fechado sem configuração, com corpo acima do limite ou com resposta inválida/indisponível', async () => {
    expect(await chamarGoogleNoServidor(null, '{}')).toEqual({ status: 401, resposta: { ok: false, erro: 'gancho_sem_configuracao' } });
    expect(await chamarGoogleNoServidor({ porta: 1, token: 't' }, 'x'.repeat(TAMANHO_MAXIMO_PEDIDO_GOOGLE + 1))).toEqual({
      status: 413,
      resposta: { ok: false, erro: 'pedido_grande_demais' },
    });

    const portaMalformada = await subir((_req, res) => {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end('nao-json');
    });
    expect(await chamarGoogleNoServidor({ porta: portaMalformada, token: 't' }, '{}')).toEqual({
      status: 502,
      resposta: { ok: false, erro: 'resposta_invalida' },
    });

    const portaCamposExtras = await subir((req, res) => {
      expect(req.url).toBe('/google/executar');
      expect(req.headers['x-awika-turno']).toBe('token-ficticio');
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ ok: true, resumo: 'OK', access_token: 'nunca-vazar' }));
    });
    const limpo = await chamarGoogleNoServidor({ porta: portaCamposExtras, token: 'token-ficticio' }, '{"ok":1}');
    expect(limpo).toEqual({ status: 200, resposta: { ok: true, resumo: 'OK' } });
    expect(JSON.stringify(limpo)).not.toContain('nunca-vazar');

    const saidas: string[] = [];
    const okCli = await executarGoogleCli(
      { porta: portaCamposExtras, token: 'token-ficticio' },
      { lerEntrada: () => '{"servico":"calendar"}', escrever: (s) => saidas.push(s) },
    );
    expect(okCli).toBe(true);
    expect(JSON.parse(saidas.join(''))).toEqual({ ok: true, resumo: 'OK' });

    const saidasErro: string[] = [];
    const erroCli = await executarGoogleCli(null, { lerEntrada: () => '{}', escrever: (s) => saidasErro.push(s) });
    expect(erroCli).toBe(false);
    expect(JSON.parse(saidasErro.join(''))).toEqual({ ok: false, erro: 'gancho_sem_configuracao' });
  });
});
