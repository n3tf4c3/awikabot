import type { Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { serve } from '@hono/node-server';
import { afterAll, beforeEach, describe, expect, it } from 'vitest';
import {
  EsquemaAmbiente,
  EsquemaAprovacao,
  EsquemaBot,
  EsquemaCatalogo,
  EsquemaErro,
  EsquemaEvento,
  EsquemaAcessoDoMotor,
  EsquemaListaAcessos,
  EsquemaListaAmbientes,
  EsquemaListaAprovacoes,
  EsquemaListaBots,
  EsquemaListaMensagens,
  EsquemaListaPassagens,
  EsquemaListaTarefas,
  EsquemaListaTarefasArquivadas,
  EsquemaListaTemplates,
  EsquemaRespostaPareamento,
  EsquemaRespostaTurno,
  EsquemaSaude,
  EsquemaTarefa,
  GASTO_ZERADO,
  EsquemaTemplate,
  LIMITES,
  MOTOR_PADRAO,
  VERSAO_PROTOCOLO,
  type Evento,
  type Tarefa,
} from '@awikabot/core';
import { AcessosDosMotores } from './acessos';
import { criarApp } from './app';
import { GestorDeAprovacoes } from './aprovacoes';
import { abrirBanco } from './banco';
import { gravarSessaoMotor, obterBot } from './bots';
import { CATALOGO, MOTOR_ANTIGRAVITY, MOTOR_CODEX } from './catalogo';
import { criarCodigo, enderecosDeAviso, LimitadorDeTentativas, revogar, VALIDADE_CODIGO_MS } from './dispositivos';
import { Esteira } from './esteira';
import { Barramento } from './eventos';
import { ajustarAmbiente, avisoDeBotSemChave, comAcesso, type Motor, type PedidoMotor, type ResultadoMotor } from './motor';
import { criarMotorDirigido } from './motor-dirigido';
import { criarMotorSimulado } from './motor-simulado';
import { obterTarefa } from './tarefas';
import { GestorDeTurnos } from './turnos';

const pastaTemporaria = mkdtempSync(path.join(os.tmpdir(), 'awikabot-teste-'));
afterAll(() => {
  rmSync(pastaTemporaria, { recursive: true, force: true });
});

/** Um `codex login --with-api-key` de mentira: grava o login por chave em `CODEX_HOME`, como o de verdade. */
const loginDoCodexDeMentira = path.join(pastaTemporaria, 'codex-login-de-mentira.mjs');
writeFileSync(
  loginDoCodexDeMentira,
  `import { writeFileSync } from 'node:fs';
import path from 'node:path';
process.stdin.resume();
process.stdin.on('end', () => writeFileSync(path.join(process.env.CODEX_HOME, 'auth.json'), JSON.stringify({ auth_mode: 'apikey' })));
`,
);
let pastasDeAcessos = 0;

function montar(
  opcoes: {
    atrasoMs?: number;
    limite?: number;
    intervaloPingMs?: number;
    motoresEmProva?: string[];
    filaDeEventos?: { itens: number; caracteres: number };
    /** No lugar do motor simulado, para o teste decidir quando cada turno termina. */
    motor?: Motor;
  } = {},
) {
  const banco = abrirBanco(':memory:');
  const barramento = new Barramento();
  pastasDeAcessos += 1;
  const casa = path.join(pastaTemporaria, `casa-${pastasDeAcessos}`);
  const acessos = new AcessosDosMotores({
    pasta: path.join(pastaTemporaria, `acessos-${pastasDeAcessos}`),
    catalogo: CATALOGO,
    ambientes: { [MOTOR_PADRAO]: { HOME: casa }, [MOTOR_CODEX]: { HOME: casa, CODEX_HOME: path.join(casa, 'codex') }, [MOTOR_ANTIGRAVITY]: { HOME: casa } },
    codex: { binario: process.execPath, prefixo: [loginDoCodexDeMentira] },
  });
  // Como em produção: o gestor chama a esteira quando um turno termina, e ela nasce logo depois dele.
  let esteira: Esteira | null = null;
  const turnos = new GestorDeTurnos({
    banco,
    barramento,
    aoLiberar: () => esteira?.despachar(),
    // Como em produção: cada turno leva o ajuste do acesso que vale para o bot.
    motor: comAcesso(opcoes.motor ?? criarMotorSimulado({ atrasoMs: opcoes.atrasoMs ?? 1 }), (motor, acesso) =>
      acessos.ajusteDoTurno(motor, acesso),
    ),
    limite: opcoes.limite ?? 4,
    pastaDosBots: pastaTemporaria,
  });
  esteira = new Esteira({ banco, turnos, barramento, raiz: pastaTemporaria });
  const aprovacoes = new GestorDeAprovacoes({ banco, barramento });
  const app = criarApp({
    versao: '9.9.9-teste',
    banco,
    barramento,
    turnos,
    esteira,
    agenda: { agora: Date.now, reprogramar: () => undefined },
    aprovacoes,
    limitador: new LimitadorDeTentativas(),
    acessos,
    intervaloPingMs: opcoes.intervaloPingMs ?? 40,
    motoresEmProva: opcoes.motoresEmProva,
    limitesDaFilaDeEventos: opcoes.filaDeEventos,
  });

  const pedir = (
    caminho: string,
    opcoesPedido: {
      metodo?: string;
      corpo?: unknown;
      token?: string | null;
      /** O `CF-Connecting-IP`, que a Cloudflare escreve nos pedidos que chegam pelo túnel. */
      ipDaCloudflare?: string;
      /** O endereço de quem abriu a conexão; pelo túnel, é sempre o do cloudflared. */
      conexao?: string;
    } = {},
  ) => {
    const cabecalhos: Record<string, string> = {};
    if (opcoesPedido.corpo !== undefined) cabecalhos['content-type'] = 'application/json';
    if (opcoesPedido.token) cabecalhos.authorization = `Bearer ${opcoesPedido.token}`;
    if (opcoesPedido.ipDaCloudflare !== undefined) cabecalhos['cf-connecting-ip'] = opcoesPedido.ipDaCloudflare;
    return app.request(
      caminho,
      {
        method: opcoesPedido.metodo ?? (opcoesPedido.corpo === undefined ? 'GET' : 'POST'),
        headers: cabecalhos,
        body: opcoesPedido.corpo === undefined ? undefined : JSON.stringify(opcoesPedido.corpo),
      },
      // Como o servidor do Node entrega a conexão ao Hono.
      opcoesPedido.conexao === undefined ? undefined : { incoming: { socket: { remoteAddress: opcoesPedido.conexao } } },
    );
  };

  const parearAparelho = async (nome = 'Celular de teste') => {
    const resposta = await pedir('/v1/parear', { corpo: { codigo: criarCodigo(banco), nome } });
    return EsquemaRespostaPareamento.parse(await resposta.json());
  };

  const esperarFimDoTurno = async (botId: string): Promise<void> => {
    for (let i = 0; i < 400 && turnos.ativo(botId); i += 1) await new Promise((ok) => setTimeout(ok, 5));
    expect(turnos.ativo(botId)).toBe(false);
  };

  return { app, banco, barramento, turnos, aprovacoes, acessos, pedir, parearAparelho, esperarFimDoTurno };
}

let ambiente: ReturnType<typeof montar>;
let token: string;
beforeEach(async () => {
  ambiente = montar();
  token = (await ambiente.parearAparelho()).token;
});

const erroDe = async (resposta: Response): Promise<string> => EsquemaErro.parse(await resposta.json()).erro;

describe('saúde', () => {
  it('responde 200 com o contrato do core e os cabeçalhos de segurança', async () => {
    const resposta = await ambiente.pedir('/healthz');
    expect(resposta.status).toBe(200);
    expect(resposta.headers.get('content-type')).toMatch(/^application\/json/);
    expect(resposta.headers.get('cache-control')).toBe('no-store');
    expect(resposta.headers.get('x-content-type-options')).toBe('nosniff');
    expect(resposta.headers.get('content-security-policy')).toBe("default-src 'none'; frame-ancestors 'none'");
    expect(resposta.headers.get('x-frame-options')).toBe('DENY');
    expect(resposta.headers.get('referrer-policy')).toBe('no-referrer');
    expect(resposta.headers.get('strict-transport-security')).toBe('max-age=31536000');
    // Sem token, a rota diz só que o servidor está de pé: nem versão, nem protocolo.
    const corpo: unknown = await resposta.json();
    expect(corpo).toEqual({ status: 'ok' });
    expect(EsquemaSaude.safeParse(corpo).success).toBe(true);
  });

  it('entrega a versão e o protocolo só na resposta do pareamento', async () => {
    const pareado = await ambiente.parearAparelho();
    expect(pareado.servidor).toEqual({ versao: '9.9.9-teste', protocolo: VERSAO_PROTOCOLO });
  });

  it('responde 503 quando o banco não responde', async () => {
    ambiente.banco.close();
    const resposta = await ambiente.pedir('/healthz');
    expect(resposta.status).toBe(503);
    expect(await erroDe(resposta)).toBe('banco_indisponivel');
  });

  it.each(['dispositivos', 'codigos_pareamento', 'bots', 'mensagens', 'aprovacoes', 'templates', 'ambientes', 'tarefas', 'tarefa_passagens',
    'canais', 'pedidos_canal', 'etapas_canal', 'fluxos_canal', 'perfis_bot'])(
    'responde 503 quando falta a tabela %s, e ok com ela vazia',
    async (tabela) => {
      ambiente.banco.exec(`DELETE FROM aprovacoes; DELETE FROM mensagens; DELETE FROM ${tabela}`);
      expect((await ambiente.pedir('/healthz')).status).toBe(200);

      ambiente.banco.exec('PRAGMA foreign_keys = OFF');
      ambiente.banco.exec(`DROP TABLE ${tabela}`);
      const resposta = await ambiente.pedir('/healthz');
      expect(resposta.status).toBe(503);
      expect(await erroDe(resposta)).toBe('banco_indisponivel');
    },
  );

  it.each(['POST', 'PUT', 'DELETE'])('recusa %s com 405', async (metodo) => {
    const resposta = await ambiente.pedir('/healthz', { metodo });
    expect(resposta.status).toBe(405);
    expect(resposta.headers.get('allow')).toBe('GET');
  });

  it.each(['/', '/healthz/x', '/api'])('%s responde 404', async (caminho) => {
    const resposta = await ambiente.pedir(caminho);
    expect(resposta.status).toBe(404);
    expect(await erroDe(resposta)).toBe('nao_encontrado');
  });
});

describe('pareamento (F1)', () => {
  it('troca um código válido por um token que autentica', async () => {
    const pareado = await ambiente.parearAparelho('Meu celular');
    expect(pareado.dispositivo.nome).toBe('Meu celular');
    expect(pareado.servidor.protocolo).toBe(VERSAO_PROTOCOLO);
    expect((await ambiente.pedir('/v1/bots', { token: pareado.token })).status).toBe(200);
  });

  it('aceita o código como a pessoa digitar e só uma vez', async () => {
    const codigo = criarCodigo(ambiente.banco);
    const digitado = codigo.replaceAll('-', ' ').toLowerCase();
    expect((await ambiente.pedir('/v1/parear', { corpo: { codigo: digitado, nome: 'A' } })).status).toBe(200);
    const repetido = await ambiente.pedir('/v1/parear', { corpo: { codigo, nome: 'B' } });
    expect(repetido.status).toBe(401);
    expect(await erroDe(repetido)).toBe('codigo_invalido');
  });

  it('recusa código vencido', async () => {
    const codigo = criarCodigo(ambiente.banco, Date.now() - VALIDADE_CODIGO_MS - 1);
    const resposta = await ambiente.pedir('/v1/parear', { corpo: { codigo, nome: 'A' } });
    expect(resposta.status).toBe(401);
  });

  it('recusa corpo fora do contrato sem gastar tentativa', async () => {
    const resposta = await ambiente.pedir('/v1/parear', { corpo: { codigo: 'curto', nome: 'A' } });
    expect(resposta.status).toBe(400);
    expect(await erroDe(resposta)).toBe('dados_invalidos');
  });

  it('trava depois de cinco códigos errados, mesmo para um código certo', async () => {
    for (let i = 0; i < 5; i += 1) {
      const resposta = await ambiente.pedir('/v1/parear', { corpo: { codigo: 'AAAA-AAAA-AAAA', nome: 'A' } });
      expect(resposta.status).toBe(401);
    }
    const certo = await ambiente.pedir('/v1/parear', { corpo: { codigo: criarCodigo(ambiente.banco), nome: 'A' } });
    expect(certo.status).toBe(429);
    expect(await erroDe(certo)).toBe('muitas_tentativas');
  });

  describe('trava por origem', () => {
    const ERRADO = { codigo: 'AAAA-AAAA-AAAA', nome: 'A' };
    const CLOUDFLARED = '172.30.0.3';
    const errarCinco = async (origem: { ipDaCloudflare?: string; conexao?: string }): Promise<void> => {
      for (let i = 0; i < 5; i += 1) expect((await ambiente.pedir('/v1/parear', { corpo: ERRADO, ...origem })).status).toBe(401);
    };
    const parearDe = async (origem: { ipDaCloudflare?: string; conexao?: string }): Promise<number> =>
      (await ambiente.pedir('/v1/parear', { corpo: { codigo: criarCodigo(ambiente.banco), nome: 'B' }, ...origem })).status;

    it('pelo túnel, quem errou cinco vezes fica travado e outra pessoa ainda pareia', async () => {
      await errarCinco({ ipDaCloudflare: '203.0.113.7', conexao: CLOUDFLARED });
      expect(await parearDe({ ipDaCloudflare: '203.0.113.7', conexao: CLOUDFLARED })).toBe(429);
      expect(await parearDe({ ipDaCloudflare: '198.51.100.9', conexao: CLOUDFLARED })).toBe(200);
    });

    it('sem o cabeçalho da Cloudflare, a origem é o endereço da conexão', async () => {
      await errarCinco({ conexao: '192.168.0.20' });
      expect(await parearDe({ conexao: '192.168.0.20' })).toBe(429);
      expect(await parearDe({ conexao: '192.168.0.21' })).toBe(200);
    });

    it('no IPv6, o mesmo /64 é uma origem só', async () => {
      await errarCinco({ ipDaCloudflare: '2001:db8:1:2::a', conexao: CLOUDFLARED });
      expect(await parearDe({ ipDaCloudflare: '2001:db8:1:2:ffff:ffff:ffff:1', conexao: CLOUDFLARED })).toBe(429);
      expect(await parearDe({ ipDaCloudflare: '2001:db8:1:3::a', conexao: CLOUDFLARED })).toBe(200);
    });

    it('um cabeçalho que não é endereço não cria origem nova', async () => {
      await errarCinco({ ipDaCloudflare: 'qualquer-coisa-1', conexao: '192.168.0.30' });
      expect(await parearDe({ ipDaCloudflare: 'qualquer-coisa-2', conexao: '192.168.0.30' })).toBe(429);
    });

    it('pedidos simultâneos da mesma origem não passam de cinco erros', async () => {
      const respostas = await Promise.all(
        Array.from({ length: 12 }, () => ambiente.pedir('/v1/parear', { corpo: ERRADO, ipDaCloudflare: '203.0.113.7', conexao: CLOUDFLARED })),
      );
      const estados = respostas.map((resposta) => resposta.status);
      expect(estados.filter((estado) => estado === 401)).toHaveLength(5);
      expect(estados.filter((estado) => estado === 429)).toHaveLength(7);
    });
  });

  it('guarda só o hash do token e do código', async () => {
    const codigo = criarCodigo(ambiente.banco);
    const linhas = JSON.stringify([
      ambiente.banco.prepare('SELECT * FROM dispositivos').all(),
      ambiente.banco.prepare('SELECT * FROM codigos_pareamento').all(),
    ]);
    expect(linhas).not.toContain(token);
    expect(linhas).not.toContain(codigo.replaceAll('-', ''));
  });
});

describe('autenticação', () => {
  it.each([
    ['sem cabeçalho', null],
    ['token desconhecido', 'x'.repeat(43)],
    ['token com formato errado', 'curto'],
  ])('recusa %s com 401', async (_caso, candidato) => {
    const resposta = await ambiente.pedir('/v1/bots', { token: candidato });
    expect(resposta.status).toBe(401);
    expect(await erroDe(resposta)).toBe('nao_autenticado');
  });

  it('recusa o token de um aparelho revogado e mantém o dos outros', async () => {
    const outro = await ambiente.parearAparelho('Outro');
    expect(revogar(ambiente.banco, outro.dispositivo.id)).toBe(true);
    expect((await ambiente.pedir('/v1/bots', { token: outro.token })).status).toBe(401);
    expect((await ambiente.pedir('/v1/bots', { token })).status).toBe(200);
  });

  it('deixa o aparelho se desparear, invalidando só o próprio token', async () => {
    const outro = await ambiente.parearAparelho('Outro');
    expect((await ambiente.pedir('/v1/dispositivo', { token: outro.token, metodo: 'DELETE' })).status).toBe(204);
    expect((await ambiente.pedir('/v1/bots', { token: outro.token })).status).toBe(401);
    expect((await ambiente.pedir('/v1/dispositivo', { token: outro.token, metodo: 'DELETE' })).status).toBe(401);
    expect((await ambiente.pedir('/v1/bots', { token })).status).toBe(200);
  });

  it('exige token em todas as rotas de /v1, menos o pareamento', async () => {
    const rotas: [string, string][] = [
      ['DELETE', '/v1/dispositivo'],
      ['PUT', '/v1/dispositivo/aviso'],
      ['DELETE', '/v1/dispositivo/aviso'],
      ['GET', '/v1/aprovacoes'],
      ['POST', '/v1/aprovacoes/abcdefgh12345678'],
      ['GET', '/v1/catalogo'],
      ['GET', '/v1/motores/acessos'],
      ['PUT', '/v1/motores/claude-code/acesso'],
      ['PUT', '/v1/motores/claude-code/chave'],
      ['DELETE', '/v1/motores/claude-code/chave'],
      ['GET', '/v1/bots'],
      ['POST', '/v1/bots'],
      ['PATCH', '/v1/bots/abcdefgh12345678'],
      ['GET', '/v1/bots/abcdefgh12345678/mensagens'],
      ['POST', '/v1/bots/abcdefgh12345678/turnos'],
      ['POST', '/v1/bots/abcdefgh12345678/turnos/atual/parar'],
      ['GET', '/v1/profissoes'],
      ['GET', '/v1/bots/abcdefgh12345678/perfil'],
      ['POST', '/v1/ambientes/abcdefgh12345678/canal/distribuir'],
      ['GET', '/v1/templates'],
      ['POST', '/v1/templates'],
      ['PATCH', '/v1/templates/abcdefgh12345678'],
      ['DELETE', '/v1/templates/abcdefgh12345678'],
      ['GET', '/v1/ambientes'],
      ['POST', '/v1/ambientes'],
      ['PATCH', '/v1/ambientes/abcdefgh12345678'],
      ['DELETE', '/v1/ambientes/abcdefgh12345678'],
      ['GET', '/v1/ambientes/abcdefgh12345678/canal'],
      ['POST', '/v1/ambientes/abcdefgh12345678/canal'],
      ['POST', '/v1/ambientes/abcdefgh12345678/canal/pedidos'],
      ['POST', '/v1/ambientes/abcdefgh12345678/canal/repassar'],
      ['POST', '/v1/ambientes/abcdefgh12345678/canal/fluxos'],
      ['POST', '/v1/ambientes/abcdefgh12345678/canal/parar'],
      ['POST', '/v1/ambientes/abcdefgh12345678/canal/sugerir'],
      ['GET', '/v1/ambientes/abcdefgh12345678/tarefas'],
      ['GET', '/v1/ambientes/abcdefgh12345678/tarefas/arquivadas'],
      ['POST', '/v1/ambientes/abcdefgh12345678/tarefas'],
      ['GET', '/v1/tarefas/abcdefgh12345678'],
      ['PATCH', '/v1/tarefas/abcdefgh12345678'],
      ['POST', '/v1/tarefas/abcdefgh12345678/mover'],
      ['POST', '/v1/tarefas/abcdefgh12345678/arquivar'],
      ['GET', '/v1/tarefas/abcdefgh12345678/passagens'],
      ['POST', '/v1/tarefas/abcdefgh12345678/parar'],
      ['GET', '/v1/tarefas/abcdefgh12345678/mensagens'],
      ['GET', '/v1/esteira'],
      ['POST', '/v1/esteira/retomar'],
      ['GET', '/v1/pendencias'],
      ['GET', '/v1/rotinas'],
      ['POST', '/v1/rotinas'],
      ['GET', '/v1/integracoes/google'],
      ['POST', '/v1/integracoes/google/oauth/iniciar'],
      ['POST', '/v1/integracoes/google/oauth/concluir'],
      ['DELETE', '/v1/integracoes/google'],
      ['GET', '/v1/integracoes/google/aprovacoes'],
      ['POST', '/v1/integracoes/google/aprovacoes/abcdefgh12345678'],
      ['GET', '/v1/bots/abcdefgh12345678/integracoes/google'],
      ['PUT', '/v1/bots/abcdefgh12345678/integracoes/google'],
      ['POST', '/v1/bots/abcdefgh12345678/integracoes/google/executar'],
      ['PATCH', '/v1/rotinas/abcdefgh12345678'],
      ['DELETE', '/v1/rotinas/abcdefgh12345678'],
      ['POST', '/v1/rotinas/abcdefgh12345678/rodar'],
      ['GET', '/v1/rotinas/abcdefgh12345678/execucoes'],
      ['GET', '/v1/eventos'],
      ['GET', '/v1/rota-que-nao-existe'],
    ];
    for (const [metodo, caminho] of rotas) {
      const resposta = await ambiente.pedir(caminho, { metodo });
      expect(`${metodo} ${caminho} ${resposta.status}`).toBe(`${metodo} ${caminho} 401`);
    }
  });
});

describe('bots (F2)', () => {
  it('cria, lista e edita um bot', async () => {
    const criado = await ambiente.pedir('/v1/bots', { token, corpo: { nome: ' Scout ', instrucoes: 'Seja breve.' } });
    expect(criado.status).toBe(201);
    const bot = EsquemaBot.parse(await criado.json());
    expect(bot).toMatchObject({ nome: 'Scout', instrucoes: 'Seja breve.', modelo: null, turnoAtivo: false });

    const editado = await ambiente.pedir(`/v1/bots/${bot.id}`, { token, metodo: 'PATCH', corpo: { modelo: 'sonnet' } });
    expect(EsquemaBot.parse(await editado.json())).toMatchObject({ nome: 'Scout', instrucoes: 'Seja breve.', modelo: 'sonnet' });

    const lista = EsquemaListaBots.parse(await (await ambiente.pedir('/v1/bots', { token })).json());
    expect(lista.bots.map((item) => [item.nome, item.modelo])).toEqual([['Scout', 'sonnet']]);
  });

  it('não expõe a sessão do motor', async () => {
    const criado = await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Scout' } });
    expect(Object.keys((await criado.json()) as object).sort()).toEqual(
      ['acesso', 'atualizadoEm', 'cor', 'criadoEm', 'esforco', 'id', 'instrucoes', 'modelo', 'motor', 'nome', 'tarefaAtiva', 'turnoAtivo'].sort(),
    );
  });

  it.each([
    ['nome vazio', { nome: '  ' }],
    ['modelo que parece opção de linha de comando', { nome: 'Scout', modelo: '--dangerously-skip-permissions' }],
    ['campo com tipo errado', { nome: 42 }],
  ])('recusa criação com %s', async (_caso, corpo) => {
    const resposta = await ambiente.pedir('/v1/bots', { token, corpo });
    expect(resposta.status).toBe(400);
    expect(await erroDe(resposta)).toBe('dados_invalidos');
  });

  it('cria no motor padrão, com o esforço padrão, quando o pedido não diz', async () => {
    const criado = await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Scout' } });
    expect(EsquemaBot.parse(await criado.json())).toMatchObject({ motor: 'claude-code', esforco: null, modelo: null });
  });

  it('grava o motor, o modelo e o esforço escolhidos nas listas', async () => {
    const criado = await ambiente.pedir('/v1/bots', {
      token,
      corpo: { nome: 'Scout', motor: 'claude-code', modelo: 'opus', esforco: 'high' },
    });
    expect(criado.status).toBe(201);
    const bot = EsquemaBot.parse(await criado.json());
    expect(bot).toMatchObject({ motor: 'claude-code', modelo: 'opus', esforco: 'high' });
    const lista = EsquemaListaBots.parse(await (await ambiente.pedir('/v1/bots', { token })).json());
    expect(lista.bots.map((item) => [item.motor, item.modelo, item.esforco])).toEqual([['claude-code', 'opus', 'high']]);
  });

  it('aceita um modelo fora do catálogo, se passar no formato', async () => {
    const criado = await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Scout', modelo: 'claude-modelo-que-nao-existe[1m]' } });
    expect(criado.status).toBe(201);
    expect(EsquemaBot.parse(await criado.json()).modelo).toBe('claude-modelo-que-nao-existe[1m]');
  });

  it.each([
    ['motor fora do catálogo', { nome: 'Scout', motor: 'antigravity' }],
    ['esforço que o motor não lista', { nome: 'Scout', esforco: 'turbo' }],
    ['motor fora do formato', { nome: 'Scout', motor: 'Claude Code' }],
    ['esforço com cara de opção', { nome: 'Scout', esforco: '--x' }],
  ])('recusa criação com %s', async (_caso, corpo) => {
    const resposta = await ambiente.pedir('/v1/bots', { token, corpo });
    expect(resposta.status).toBe(400);
    expect(await erroDe(resposta)).toBe('dados_invalidos');
    expect(EsquemaListaBots.parse(await (await ambiente.pedir('/v1/bots', { token })).json()).bots).toEqual([]);
  });

  it('cria no Codex, com o esforço da lista dele', async () => {
    const criado = await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Codex', motor: 'codex', modelo: 'gpt-6-luna', esforco: 'max' } });
    expect(criado.status).toBe(201);
    expect(EsquemaBot.parse(await criado.json())).toMatchObject({ motor: 'codex', modelo: 'gpt-6-luna', esforco: 'max' });
    const ultra = await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Codex', motor: 'codex', esforco: 'ultra' } });
    expect(ultra.status).toBe(400);
  });

  it('não cria no Antigravity, que ainda não está pronto nem em prova neste servidor', async () => {
    const resposta = await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Antigravity', motor: 'antigravity' } });
    expect(resposta.status).toBe(400);
  });

  it('a edição muda o esforço, confere com o motor do bot e nunca muda o motor', async () => {
    const criado = EsquemaBot.parse(await (await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Scout' } })).json());
    const editar = (corpo: unknown) => ambiente.pedir(`/v1/bots/${criado.id}`, { token, metodo: 'PATCH', corpo });

    expect(EsquemaBot.parse(await (await editar({ esforco: 'low' })).json()).esforco).toBe('low');
    const recusado = await editar({ esforco: 'turbo' });
    expect(recusado.status).toBe(400);
    expect(await erroDe(recusado)).toBe('dados_invalidos');
    expect(EsquemaBot.parse(await (await editar({ esforco: null })).json()).esforco).toBeNull();

    // O motor vindo numa edição é ignorado; sozinho, faz uma edição vazia.
    const comMotor = EsquemaBot.parse(await (await editar({ nome: 'Scout 2', motor: 'outro' })).json());
    expect(comMotor).toMatchObject({ nome: 'Scout 2', motor: 'claude-code' });
    expect((await editar({ motor: 'outro' })).status).toBe(400);
  });

  it('grava a cor escolhida, e a edição sem cor não a apaga', async () => {
    const semCor = EsquemaBot.parse(await (await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Scout' } })).json());
    expect(semCor.cor).toBeNull();

    const criado = await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Coral', cor: 'coral' } });
    expect(criado.status).toBe(201);
    const bot = EsquemaBot.parse(await criado.json());
    expect(bot.cor).toBe('coral');
    const editar = (corpo: unknown) => ambiente.pedir(`/v1/bots/${bot.id}`, { token, metodo: 'PATCH', corpo });

    // O celular não tem a escolha da cor: a edição dele não manda o campo, e a cor fica.
    expect(EsquemaBot.parse(await (await editar({ nome: 'Coral 2' })).json()).cor).toBe('coral');
    expect(EsquemaBot.parse(await (await editar({ cor: 'ceu' })).json()).cor).toBe('ceu');
    for (const cor of ['azul', '#ff0000', 'Ceu']) {
      const recusado = await editar({ cor });
      expect(recusado.status).toBe(400);
      expect(await erroDe(recusado)).toBe('dados_invalidos');
    }
    expect((await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Azul', cor: 'azul' } })).status).toBe(400);
    expect(EsquemaBot.parse(await (await editar({ cor: null })).json()).cor).toBeNull();

    const lista = EsquemaListaBots.parse(await (await ambiente.pedir('/v1/bots', { token })).json());
    // Os dois nascem no mesmo milissegundo, e a ordem entre eles sai do id, que é sorteado.
    expect(lista.bots.map((item) => [item.nome, item.cor]).sort()).toEqual([
      ['Coral 2', null],
      ['Scout', null],
    ]);
  });

  it('responde 400 a JSON quebrado e 404 a bot inexistente', async () => {
    const quebrado = await ambiente.app.request('/v1/bots', {
      method: 'POST',
      headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
      body: '{nome:',
    });
    expect(quebrado.status).toBe(400);
    expect(await erroDe(quebrado)).toBe('json_invalido');

    const inexistente = await ambiente.pedir('/v1/bots/abcdefgh12345678', { token, metodo: 'PATCH', corpo: { nome: 'X' } });
    expect(inexistente.status).toBe(404);
  });
});

describe('catálogo (F2)', () => {
  it('entrega os motores conhecidos, conferidos contra o esquema', async () => {
    const resposta = await ambiente.pedir('/v1/catalogo', { token });
    expect(resposta.status).toBe(200);
    const catalogo = EsquemaCatalogo.parse(await resposta.json());
    const claude = catalogo.motores.find((motor) => motor.id === 'claude-code');
    expect(claude).toMatchObject({ familia: 'agente', pronto: true, papeis: ['worker', 'decisao'] });
    expect(claude?.modelos.map((modelo) => modelo.id)).toEqual(['fable', 'opus', 'sonnet', 'haiku']);
    expect(claude?.esforcos.map((esforco) => esforco.id)).toEqual(['low', 'medium', 'high', 'xhigh', 'max']);
    const codex = catalogo.motores.find((motor) => motor.id === 'codex');
    expect(codex).toMatchObject({ familia: 'agente', pronto: true, papeis: ['worker', 'decisao'] });
    expect(codex?.esforcos.map((esforco) => esforco.id)).toEqual(['low', 'medium', 'high', 'xhigh', 'max']);
    // O Antigravity aparece no catálogo como não pronto: os apps não o oferecem.
    const antigravity = catalogo.motores.find((motor) => motor.id === 'antigravity');
    expect(antigravity).toMatchObject({ familia: 'agente', pronto: false, papeis: ['worker'] });
    expect(antigravity).not.toHaveProperty('emProva');
    expect(antigravity?.esforcos.map((esforco) => esforco.id)).toEqual(['low', 'medium', 'high']);
    // O motor simulado é só de teste: nunca aparece para a pessoa escolher.
    expect(catalogo.motores.map((motor) => motor.id)).not.toContain('simulado');
  });
});

describe('acesso dos motores', () => {
  const CHAVE = 'sk-ant-chave-de-teste-0123456789';

  it('não grava uma chave por cima de um turno autorizado a usar o terminal', async () => {
    const acesso = ambiente.acessos;
    expect(acesso.reservarTerminal('turno-do-teste')).toBe(true);
    try {
      const resposta = await ambiente.pedir(`/v1/motores/${MOTOR_PADRAO}/chave`, { token, metodo: 'PUT', corpo: { chave: CHAVE } });
      expect(resposta.status).toBe(409);
      expect(await resposta.json()).toEqual({ erro: 'terminal_em_uso' });
      expect(acesso.acesso(MOTOR_PADRAO)?.chaveGuardada).toBe(false);
    } finally {
      acesso.encerrarTurno('turno-do-teste');
    }
  });

  it('lista os motores de agente com o acesso de cada um, pela assinatura até alguém escolher', async () => {
    const resposta = await ambiente.pedir('/v1/motores/acessos', { token });
    expect(resposta.status).toBe(200);
    const lista = EsquemaListaAcessos.parse(await resposta.json());
    expect(lista.acessos.map((acesso) => [acesso.motor, acesso.modo, acesso.chaveGuardada])).toEqual([
      [MOTOR_PADRAO, 'assinatura', false],
      [MOTOR_CODEX, 'assinatura', false],
      [MOTOR_ANTIGRAVITY, 'assinatura', false],
    ]);
  });

  it('guarda a chave sem devolvê-la em resposta nenhuma, e só então a deixa ser escolhida', async () => {
    const semChave = await ambiente.pedir(`/v1/motores/${MOTOR_PADRAO}/acesso`, { token, metodo: 'PUT', corpo: { modo: 'chave' } });
    expect([semChave.status, await erroDe(semChave)]).toEqual([409, 'sem_chave']);

    const guardada = await ambiente.pedir(`/v1/motores/${MOTOR_PADRAO}/chave`, { token, metodo: 'PUT', corpo: { chave: ` ${CHAVE} ` } });
    expect(guardada.status).toBe(200);
    const texto = await guardada.text();
    expect(texto).not.toContain(CHAVE);
    expect(EsquemaAcessoDoMotor.parse(JSON.parse(texto))).toMatchObject({ modo: 'assinatura', chaveGuardada: true });

    const escolhida = await ambiente.pedir(`/v1/motores/${MOTOR_PADRAO}/acesso`, { token, metodo: 'PUT', corpo: { modo: 'chave' } });
    expect(EsquemaAcessoDoMotor.parse(await escolhida.json())).toMatchObject({ modo: 'chave', chaveGuardada: true });
    const lista = await (await ambiente.pedir('/v1/motores/acessos', { token })).text();
    expect(lista).not.toContain(CHAVE);

    const apagada = await ambiente.pedir(`/v1/motores/${MOTOR_PADRAO}/chave`, { token, metodo: 'DELETE' });
    expect(EsquemaAcessoDoMotor.parse(await apagada.json())).toMatchObject({ modo: 'assinatura', chaveGuardada: false });
  });

  it('recusa chave fora do formato, modo desconhecido e motor que não existe', async () => {
    for (const chave of ['curta', 'com espaço no meio 0123456789', 'x'.repeat(513), 'acentuação-0123456789']) {
      const resposta = await ambiente.pedir(`/v1/motores/${MOTOR_PADRAO}/chave`, { token, metodo: 'PUT', corpo: { chave } });
      expect([resposta.status, await erroDe(resposta)]).toEqual([400, 'dados_invalidos']);
    }
    const modo = await ambiente.pedir(`/v1/motores/${MOTOR_PADRAO}/acesso`, { token, metodo: 'PUT', corpo: { modo: 'outro' } });
    expect(modo.status).toBe(400);
    const pedidos: [string, string, unknown][] = [
      ['PUT', '/v1/motores/nao-existe/acesso', { modo: 'assinatura' }],
      ['PUT', '/v1/motores/nao-existe/chave', { chave: CHAVE }],
      ['DELETE', '/v1/motores/nao-existe/chave', undefined],
    ];
    for (const [metodo, caminho, corpo] of pedidos) {
      const resposta = await ambiente.pedir(caminho, { token, metodo, corpo });
      expect(`${metodo} ${caminho} ${resposta.status}`).toBe(`${metodo} ${caminho} 404`);
    }
  });

  it('trocar o acesso do Codex esquece as sessões dos bots dele, e espera o turno de um deles terminar', async () => {
    const terminar: (() => void)[] = [];
    const motor: Motor = (pedido) => ({
      parar: () => {},
      fim: new Promise<ResultadoMotor>((ok) => {
        terminar.push(() => ok({ estado: 'completa', texto: 'ok', sessao: pedido.sessao ?? 'sessao-nova' }));
      }),
    });
    ambiente = montar({ motor });
    token = (await ambiente.parearAparelho()).token;
    const criar = async (motorDoBot: string) =>
      EsquemaBot.parse(await (await ambiente.pedir('/v1/bots', { token, corpo: { nome: motorDoBot, motor: motorDoBot } })).json());
    const doCodex = await criar(MOTOR_CODEX);
    const doClaude = await criar(MOTOR_PADRAO);
    gravarSessaoMotor(ambiente.banco, doCodex.id, 'sessao-da-pasta-de-sempre');
    gravarSessaoMotor(ambiente.banco, doClaude.id, 'sessao-do-claude');

    const guardada = await ambiente.pedir(`/v1/motores/${MOTOR_CODEX}/chave`, {
      token,
      metodo: 'PUT',
      corpo: { chave: 'sk-proj-chave-de-teste-0123456789' },
    });
    expect(EsquemaAcessoDoMotor.parse(await guardada.json())).toMatchObject({ chaveGuardada: true, modo: 'assinatura' });
    // Guardar a chave não troca a pasta: a sessão continua.
    expect(obterBot(ambiente.banco, doCodex.id)?.sessaoMotor).toBe('sessao-da-pasta-de-sempre');

    expect((await ambiente.pedir(`/v1/bots/${doCodex.id}/turnos`, { token, corpo: { texto: 'oi' } })).status).toBe(201);
    const emUso = await ambiente.pedir(`/v1/motores/${MOTOR_CODEX}/acesso`, { token, metodo: 'PUT', corpo: { modo: 'chave' } });
    expect([emUso.status, await erroDe(emUso)]).toEqual([409, 'motor_em_uso']);
    for (const fim of terminar) fim();
    await ambiente.esperarFimDoTurno(doCodex.id);

    const trocado = await ambiente.pedir(`/v1/motores/${MOTOR_CODEX}/acesso`, { token, metodo: 'PUT', corpo: { modo: 'chave' } });
    expect(EsquemaAcessoDoMotor.parse(await trocado.json())).toMatchObject({ modo: 'chave' });
    expect(obterBot(ambiente.banco, doCodex.id)?.sessaoMotor).toBeNull();
    // O bot de outro motor fica com a conversa dele.
    expect(obterBot(ambiente.banco, doClaude.id)?.sessaoMotor).toBe('sessao-do-claude');

    gravarSessaoMotor(ambiente.banco, doCodex.id, 'sessao-da-pasta-da-chave');
    const deVolta = await ambiente.pedir(`/v1/motores/${MOTOR_CODEX}/chave`, { token, metodo: 'DELETE' });
    expect(EsquemaAcessoDoMotor.parse(await deVolta.json())).toMatchObject({ modo: 'assinatura', chaveGuardada: false });
    expect(obterBot(ambiente.banco, doCodex.id)?.sessaoMotor).toBeNull();
  });
});

describe('acesso de cada bot', () => {
  const CHAVE = 'sk-ant-chave-de-teste-0123456789';
  const AMBIENTE_DA_PARTIDA = { HOME: '/casa', ANTHROPIC_API_KEY: 'chave-do-ambiente-do-servidor' };

  /** Um motor que guarda cada pedido que recebe e termina o turno na hora. */
  function montarComMotorQueAnota() {
    const pedidos: PedidoMotor[] = [];
    const motor: Motor = (pedido) => {
      pedidos.push(pedido);
      return { parar: () => {}, fim: Promise.resolve({ estado: 'completa', texto: 'ok', sessao: pedido.sessao ?? 'sessao-nova' }) };
    };
    ambiente = montar({ motor });
    return pedidos;
  }
  const criar = (corpo: unknown) => ambiente.pedir('/v1/bots', { token, corpo });
  const editar = (id: string, corpo: unknown) => ambiente.pedir(`/v1/bots/${id}`, { token, metodo: 'PATCH', corpo });
  const guardarChave = (motor: string, chave = CHAVE) => ambiente.pedir(`/v1/motores/${motor}/chave`, { token, metodo: 'PUT', corpo: { chave } });
  const rodar = async (botId: string) => {
    expect((await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto: 'oi' } })).status).toBe(201);
    await ambiente.esperarFimDoTurno(botId);
  };

  it('o bot nasce seguindo o acesso do motor, e pode escolher o dele na criação e na edição', async () => {
    const semEscolha = EsquemaBot.parse(await (await criar({ nome: 'Padrão' })).json());
    expect(semEscolha.acesso).toBeNull();

    const criado = await criar({ nome: 'Assinatura', acesso: 'assinatura' });
    expect(criado.status).toBe(201);
    const bot = EsquemaBot.parse(await criado.json());
    expect(bot.acesso).toBe('assinatura');

    // A edição que não fala do acesso não o muda; `null` volta a seguir o motor.
    expect(EsquemaBot.parse(await (await editar(bot.id, { nome: 'Outro nome' })).json()).acesso).toBe('assinatura');
    expect(EsquemaBot.parse(await (await editar(bot.id, { acesso: null })).json()).acesso).toBeNull();
    const lista = EsquemaListaBots.parse(await (await ambiente.pedir('/v1/bots', { token })).json());
    // Os dois bots, e só eles, cada um pelo nome: a ordem da lista não é deste caso, e dois bots
    // criados no mesmo milissegundo saem na ordem do id.
    expect(lista.bots).toHaveLength(2);
    expect(Object.fromEntries(lista.bots.map((item) => [item.nome, item.acesso]))).toEqual({ Padrão: null, 'Outro nome': null });

    for (const resposta of [await criar({ nome: 'X', acesso: 'gratis' }), await editar(bot.id, { acesso: 'gratis' })]) {
      expect([resposta.status, await erroDe(resposta)]).toEqual([400, 'dados_invalidos']);
    }
  });

  it('a chave só vale para o bot depois de guardada para o motor dele', async () => {
    const recusado = await criar({ nome: 'Chave', acesso: 'chave' });
    expect([recusado.status, await erroDe(recusado)]).toEqual([409, 'sem_chave']);
    expect(EsquemaListaBots.parse(await (await ambiente.pedir('/v1/bots', { token })).json()).bots).toEqual([]);

    const bot = EsquemaBot.parse(await (await criar({ nome: 'Scout' })).json());
    const edicao = await editar(bot.id, { acesso: 'chave' });
    expect([edicao.status, await erroDe(edicao)]).toEqual([409, 'sem_chave']);
    expect(obterBot(ambiente.banco, bot.id)?.acesso).toBeNull();

    // A chave de um motor não serve ao bot de outro.
    await guardarChave(MOTOR_CODEX, 'sk-proj-chave-de-teste-0123456789');
    expect((await editar(bot.id, { acesso: 'chave' })).status).toBe(409);

    await guardarChave(MOTOR_PADRAO);
    const criado = await criar({ nome: 'Chave', acesso: 'chave' });
    expect(criado.status).toBe(201);
    const texto = await criado.text();
    expect(texto).not.toContain(CHAVE);
    expect(EsquemaBot.parse(JSON.parse(texto)).acesso).toBe('chave');
    expect(EsquemaBot.parse(await (await editar(bot.id, { acesso: 'chave' })).json()).acesso).toBe('chave');
  });

  it('cada turno roda com o acesso do bot, e o que não escolheu segue o do motor', async () => {
    const pedidos = montarComMotorQueAnota();
    token = (await ambiente.parearAparelho()).token;
    await guardarChave(MOTOR_PADRAO);
    const padrao = EsquemaBot.parse(await (await criar({ nome: 'Padrão' })).json());
    const pelaChave = EsquemaBot.parse(await (await criar({ nome: 'Chave', acesso: 'chave' })).json());
    const pelaAssinatura = EsquemaBot.parse(await (await criar({ nome: 'Assinatura', acesso: 'assinatura' })).json());
    const ambienteDoTurno = async (botId: string) => {
      await rodar(botId);
      const pedido = pedidos.at(-1);
      return ajustarAmbiente(AMBIENTE_DA_PARTIDA, pedido?.ajusteDeAmbiente);
    };

    // Com o motor na assinatura, só o bot da chave leva a chave guardada ao processo.
    expect(await ambienteDoTurno(padrao.id)).toEqual(AMBIENTE_DA_PARTIDA);
    expect(await ambienteDoTurno(pelaChave.id)).toEqual({ HOME: '/casa', ANTHROPIC_API_KEY: CHAVE });
    expect(await ambienteDoTurno(pelaAssinatura.id)).toEqual({ HOME: '/casa' });

    // Com o motor na chave, o bot da assinatura continua sem chave nenhuma no ambiente.
    await ambiente.pedir(`/v1/motores/${MOTOR_PADRAO}/acesso`, { token, metodo: 'PUT', corpo: { modo: 'chave' } });
    expect(await ambienteDoTurno(padrao.id)).toEqual({ HOME: '/casa', ANTHROPIC_API_KEY: CHAVE });
    expect(await ambienteDoTurno(pelaAssinatura.id)).toEqual({ HOME: '/casa' });
    expect(await ambienteDoTurno(pelaChave.id)).toEqual({ HOME: '/casa', ANTHROPIC_API_KEY: CHAVE });

    // A chave não aparece na conversa nem na lista de bots.
    for (const caminho of ['/v1/bots', `/v1/bots/${pelaChave.id}/mensagens`]) {
      expect(await (await ambiente.pedir(caminho, { token })).text()).not.toContain(CHAVE);
    }
  });

  it('o bot da chave não roda pela assinatura quando a chave some: o turno falha e diz por quê', async () => {
    const pedidos = montarComMotorQueAnota();
    token = (await ambiente.parearAparelho()).token;
    await guardarChave(MOTOR_PADRAO);
    const bot = EsquemaBot.parse(await (await criar({ nome: 'Chave', acesso: 'chave' })).json());
    await rodar(bot.id);
    expect(pedidos).toHaveLength(1);

    await ambiente.pedir(`/v1/motores/${MOTOR_PADRAO}/chave`, { token, metodo: 'DELETE' });
    await rodar(bot.id);
    // O motor não subiu de novo, e a sessão do turno anterior continua no bot.
    expect(pedidos).toHaveLength(1);
    expect(obterBot(ambiente.banco, bot.id)?.sessaoMotor).toBe('sessao-nova');
    const lista = EsquemaListaMensagens.parse(await (await ambiente.pedir(`/v1/bots/${bot.id}/mensagens`, { token })).json());
    expect(lista.mensagens.at(-1)).toMatchObject({ papel: 'bot', estado: 'falhou', texto: avisoDeBotSemChave(MOTOR_PADRAO) });

    // É pela edição que o bot sai da chave que não existe mais.
    expect(EsquemaBot.parse(await (await editar(bot.id, { acesso: null })).json()).acesso).toBeNull();
    await rodar(bot.id);
    expect(pedidos).toHaveLength(2);
  });

  it('no Codex, o bot que troca de acesso começa conversa nova, e só ele', async () => {
    const terminar: (() => void)[] = [];
    const motor: Motor = (pedido) => ({
      parar: () => {},
      fim: new Promise<ResultadoMotor>((ok) => {
        terminar.push(() => ok({ estado: 'completa', texto: 'ok', sessao: pedido.sessao ?? 'sessao-nova' }));
      }),
    });
    ambiente = montar({ motor });
    token = (await ambiente.parearAparelho()).token;
    await guardarChave(MOTOR_CODEX, 'sk-proj-chave-de-teste-0123456789');
    await guardarChave(MOTOR_PADRAO);
    const novo = async (corpo: object) => EsquemaBot.parse(await (await criar({ motor: MOTOR_CODEX, ...corpo })).json());
    const bot = await novo({ nome: 'Troca' });
    const vizinho = await novo({ nome: 'Vizinho' });
    const comChave = await novo({ nome: 'Com chave', acesso: 'chave' });
    const doClaude = EsquemaBot.parse(await (await criar({ nome: 'Claude' })).json());
    for (const item of [bot, vizinho, comChave, doClaude]) gravarSessaoMotor(ambiente.banco, item.id, `sessao-de-${item.nome}`);
    const sessao = (id: string) => obterBot(ambiente.banco, id)?.sessaoMotor;

    // Dizer "assinatura" a um bot que já rodava por ela, pelo motor, não muda a pasta das conversas.
    expect((await editar(bot.id, { acesso: 'assinatura' })).status).toBe(200);
    expect(sessao(bot.id)).toBe('sessao-de-Troca');

    // A troca espera o turno do bot terminar: ele ainda grava a sessão da pasta de antes.
    expect((await ambiente.pedir(`/v1/bots/${bot.id}/turnos`, { token, corpo: { texto: 'oi' } })).status).toBe(201);
    const respondendo = await editar(bot.id, { acesso: 'chave' });
    expect([respondendo.status, await erroDe(respondendo)]).toEqual([409, 'turno_em_andamento']);
    // O resto do bot continua editável no meio do turno.
    expect((await editar(bot.id, { nome: 'Troca 2' })).status).toBe(200);
    for (const fim of terminar) fim();
    await ambiente.esperarFimDoTurno(bot.id);

    expect(EsquemaBot.parse(await (await editar(bot.id, { acesso: 'chave' })).json()).acesso).toBe('chave');
    expect(sessao(bot.id)).toBeNull();
    expect(sessao(vizinho.id)).toBe('sessao-de-Vizinho');

    // A troca do acesso do motor leva os bots que o seguem, não o que tem o próprio acesso.
    gravarSessaoMotor(ambiente.banco, bot.id, 'sessao-da-pasta-da-chave');
    const doMotor = await ambiente.pedir(`/v1/motores/${MOTOR_CODEX}/acesso`, { token, metodo: 'PUT', corpo: { modo: 'chave' } });
    expect(doMotor.status).toBe(200);
    expect(sessao(vizinho.id)).toBeNull();
    expect(sessao(bot.id)).toBe('sessao-da-pasta-da-chave');
    expect(sessao(comChave.id)).toBe('sessao-de-Com chave');

    // Voltar a seguir o motor, que agora roda pela chave, deixa o bot na mesma pasta.
    expect((await editar(bot.id, { acesso: null })).status).toBe(200);
    expect(sessao(bot.id)).toBe('sessao-da-pasta-da-chave');

    // Em motor que guarda as conversas num lugar só, trocar o acesso do bot não perde a conversa.
    expect((await editar(doClaude.id, { acesso: 'chave' })).status).toBe(200);
    expect(sessao(doClaude.id)).toBe('sessao-de-Claude');
  });

  it('trocar o acesso de um bot do Codex esquece a sessão das tarefas dele', async () => {
    await guardarChave(MOTOR_CODEX, 'sk-proj-chave-de-teste-0123456789');
    await guardarChave(MOTOR_PADRAO);
    const novo = async (corpo: object) => EsquemaBot.parse(await (await criar({ motor: MOTOR_CODEX, ...corpo })).json());
    const bot = await novo({ nome: 'Troca' });
    const vizinho = await novo({ nome: 'Vizinho' });
    const comChave = await novo({ nome: 'Com chave', acesso: 'chave' });
    const doClaude = EsquemaBot.parse(await (await criar({ nome: 'Claude' })).json());
    const ambienteId = EsquemaAmbiente.parse(await (await ambiente.pedir('/v1/ambientes', { token, corpo: { nome: 'Site' } })).json()).id;
    // Uma tarefa de cada bot, parada no Backlog, com a conversa de uma tentativa anterior.
    const tarefaDe = new Map<string, string>();
    for (const item of [bot, vizinho, comChave, doClaude]) {
      const criada = await ambiente.pedir(`/v1/ambientes/${ambienteId}/tarefas`, { token, corpo: { botId: item.id, titulo: `Tarefa de ${item.nome}` } });
      tarefaDe.set(item.id, EsquemaTarefa.parse(await criada.json()).id);
    }
    const porSessoes = (): void => {
      for (const item of [bot, vizinho, comChave, doClaude]) {
        gravarSessaoMotor(ambiente.banco, item.id, `sessao-de-${item.nome}`);
        ambiente.banco.prepare('UPDATE tarefas SET sessao_motor = ? WHERE id = ?').run(`tarefa-de-${item.nome}`, tarefaDe.get(item.id)!);
      }
    };
    const sessaoDaTarefa = (botId: string) => obterTarefa(ambiente.banco, tarefaDe.get(botId)!)?.sessaoMotor;
    porSessoes();

    // A edição que não muda a pasta das conversas não mexe em nada.
    expect((await editar(bot.id, { acesso: 'assinatura' })).status).toBe(200);
    expect((await editar(bot.id, { nome: 'Troca 2' })).status).toBe(200);
    expect(sessaoDaTarefa(bot.id)).toBe('tarefa-de-Troca');

    // Se o último UPDATE falhar, nem o modo nem a sessão do bot podem mudar.
    const falharLimpeza = () =>
      ambiente.banco.exec("CREATE TEMP TRIGGER falha BEFORE UPDATE OF sessao_motor ON tarefas BEGIN SELECT RAISE(ABORT, 'falha local'); END");
    falharLimpeza();
    expect((await editar(bot.id, { acesso: 'chave' })).status).toBe(500);
    expect(obterBot(ambiente.banco, bot.id)).toMatchObject({ acesso: 'assinatura', sessaoMotor: 'sessao-de-Troca' });
    expect(sessaoDaTarefa(bot.id)).toBe('tarefa-de-Troca');
    ambiente.banco.exec('DROP TRIGGER falha');

    // O bot que passa da assinatura para a chave muda de pasta: a conversa dele e a das tarefas dele se perdem, e só as dele.
    expect(EsquemaBot.parse(await (await editar(bot.id, { acesso: 'chave' })).json()).acesso).toBe('chave');
    expect(obterBot(ambiente.banco, bot.id)?.sessaoMotor).toBeNull();
    expect(sessaoDaTarefa(bot.id)).toBeNull();
    expect([vizinho, comChave, doClaude].map((item) => sessaoDaTarefa(item.id))).toEqual([
      'tarefa-de-Vizinho',
      'tarefa-de-Com chave',
      'tarefa-de-Claude',
    ]);

    // A troca do acesso do motor leva as tarefas dos bots que o seguem, não as de quem tem o próprio acesso nem as de outro motor.
    porSessoes();
    falharLimpeza();
    expect((await ambiente.pedir(`/v1/motores/${MOTOR_CODEX}/acesso`, { token, metodo: 'PUT', corpo: { modo: 'chave' } })).status).toBe(500);
    expect(ambiente.acessos.acesso(MOTOR_CODEX)).toMatchObject({ modo: 'assinatura', chaveGuardada: true });
    expect(obterBot(ambiente.banco, vizinho.id)?.sessaoMotor).toBe('sessao-de-Vizinho');
    expect(sessaoDaTarefa(vizinho.id)).toBe('tarefa-de-Vizinho');
    ambiente.banco.exec('DROP TRIGGER falha');
    const doMotor = await ambiente.pedir(`/v1/motores/${MOTOR_CODEX}/acesso`, { token, metodo: 'PUT', corpo: { modo: 'chave' } });
    expect(doMotor.status).toBe(200);
    expect([bot, vizinho, comChave, doClaude].map((item) => sessaoDaTarefa(item.id))).toEqual([
      'tarefa-de-Troca',
      null,
      'tarefa-de-Com chave',
      'tarefa-de-Claude',
    ]);
    // Escolher de novo o acesso que já vale não muda a pasta, e as conversas ficam.
    porSessoes();
    expect((await ambiente.pedir(`/v1/motores/${MOTOR_CODEX}/acesso`, { token, metodo: 'PUT', corpo: { modo: 'chave' } })).status).toBe(200);
    expect(sessaoDaTarefa(vizinho.id)).toBe('tarefa-de-Vizinho');

    // Apagar a chave devolve o motor à assinatura: de novo, as tarefas de quem o segue.
    falharLimpeza();
    expect((await ambiente.pedir(`/v1/motores/${MOTOR_CODEX}/chave`, { token, metodo: 'DELETE' })).status).toBe(500);
    expect(ambiente.acessos.acesso(MOTOR_CODEX)).toMatchObject({ modo: 'chave', chaveGuardada: true });
    expect(obterBot(ambiente.banco, vizinho.id)?.sessaoMotor).toBe('sessao-de-Vizinho');
    expect(sessaoDaTarefa(vizinho.id)).toBe('tarefa-de-Vizinho');
    ambiente.banco.exec('DROP TRIGGER falha');
    const semChave = await ambiente.pedir(`/v1/motores/${MOTOR_CODEX}/chave`, { token, metodo: 'DELETE' });
    expect(EsquemaAcessoDoMotor.parse(await semChave.json())).toMatchObject({ modo: 'assinatura', chaveGuardada: false });
    expect([bot, vizinho, comChave, doClaude].map((item) => sessaoDaTarefa(item.id))).toEqual([
      'tarefa-de-Troca',
      null,
      'tarefa-de-Com chave',
      'tarefa-de-Claude',
    ]);

    // Em motor que guarda as conversas num lugar só, a troca do bot e a do motor não perdem a conversa das tarefas.
    expect((await editar(doClaude.id, { acesso: 'chave' })).status).toBe(200);
    expect((await ambiente.pedir(`/v1/motores/${MOTOR_PADRAO}/acesso`, { token, metodo: 'PUT', corpo: { modo: 'chave' } })).status).toBe(200);
    expect(sessaoDaTarefa(doClaude.id)).toBe('tarefa-de-Claude');
  });
});

describe('templates', () => {
  const listar = async () => EsquemaListaTemplates.parse(await (await ambiente.pedir('/v1/templates', { token })).json()).templates;

  it('o banco novo traz três templates, na ordem em que nasceram', async () => {
    const templates = await listar();
    expect(templates.map((template) => template.nome)).toEqual(['Programador', 'Revisor', 'Pesquisador']);
    for (const template of templates) expect(template.instrucoes.length).toBeGreaterThan(50);
  });

  it('cria, edita e apaga um template, e avisa os apps de cada mudança', async () => {
    const eventos: Evento[] = [];
    ambiente.barramento.assinar(undefined, (item) => eventos.push(item.evento));

    const criado = await ambiente.pedir('/v1/templates', { token, corpo: { nome: ' Testador ', instrucoes: 'Escreva o teste antes.' } });
    expect(criado.status).toBe(201);
    const template = EsquemaTemplate.parse(await criado.json());
    expect(template).toMatchObject({ nome: 'Testador', instrucoes: 'Escreva o teste antes.' });
    expect((await listar()).map((item) => item.nome)).toEqual(['Programador', 'Revisor', 'Pesquisador', 'Testador']);

    const editado = await ambiente.pedir(`/v1/templates/${template.id}`, { token, metodo: 'PATCH', corpo: { nome: 'Testador 2' } });
    expect(EsquemaTemplate.parse(await editado.json())).toMatchObject({ id: template.id, nome: 'Testador 2', instrucoes: 'Escreva o teste antes.' });

    const apagado = await ambiente.pedir(`/v1/templates/${template.id}`, { token, metodo: 'DELETE' });
    expect(apagado.status).toBe(204);
    expect((await listar()).map((item) => item.nome)).toEqual(['Programador', 'Revisor', 'Pesquisador']);

    expect(eventos.map((evento) => evento.tipo)).toEqual(['template_salvo', 'template_salvo', 'template_apagado']);
    expect(eventos.at(-1)).toEqual({ tipo: 'template_apagado', templateId: template.id });
    for (const evento of eventos) EsquemaEvento.parse(evento);
  });

  it('o template diz quem revisa a entrega: nenhuma revisão se nada é dito, e a edição só a troca quando a traz', async () => {
    const eventos: Evento[] = [];
    ambiente.barramento.assinar(undefined, (item) => eventos.push(item.evento));
    for (const template of await listar()) expect(template.revisao).toBe('nenhuma');

    const semDizer = await ambiente.pedir('/v1/templates', { token, corpo: { nome: 'Sem revisão', instrucoes: '' } });
    expect(EsquemaTemplate.parse(await semDizer.json()).revisao).toBe('nenhuma');
    const criado = await ambiente.pedir('/v1/templates', { token, corpo: { nome: 'Com revisão', instrucoes: 'Entregue o resumo.', revisao: 'juiz' } });
    expect(criado.status).toBe(201);
    const template = EsquemaTemplate.parse(await criado.json());
    expect(template.revisao).toBe('juiz');

    const renomeado = await ambiente.pedir(`/v1/templates/${template.id}`, { token, metodo: 'PATCH', corpo: { nome: 'Revisado' } });
    expect(EsquemaTemplate.parse(await renomeado.json())).toMatchObject({ nome: 'Revisado', instrucoes: 'Entregue o resumo.', revisao: 'juiz' });
    const desligado = await ambiente.pedir(`/v1/templates/${template.id}`, { token, metodo: 'PATCH', corpo: { revisao: 'nenhuma' } });
    expect(desligado.status).toBe(200);
    expect(EsquemaTemplate.parse(await desligado.json())).toMatchObject({ nome: 'Revisado', instrucoes: 'Entregue o resumo.', revisao: 'nenhuma' });
    // Os dois podem nascer no mesmo milissegundo, e aí a ordem entre eles é a do id: a comparação não depende dela.
    const osDois = (await listar()).map((item) => [item.nome, item.revisao]).slice(-2);
    expect(osDois.sort(([a = ''], [b = '']) => a.localeCompare(b))).toEqual([
      ['Revisado', 'nenhuma'],
      ['Sem revisão', 'nenhuma'],
    ]);

    // O que sai no aviso é o template como ficou, dentro do contrato.
    expect(eventos.map((evento) => (evento.tipo === 'template_salvo' ? evento.template.revisao : evento.tipo))).toEqual(['nenhuma', 'juiz', 'juiz', 'nenhuma']);
    for (const evento of eventos) expect(EsquemaEvento.parse(evento)).toEqual(evento);

    // Só as revisões que o contrato tem: o bot revisor ainda não existe.
    for (const revisao of ['pessoa', 'bot', '', null, 1]) {
      const recusa = await ambiente.pedir('/v1/templates', { token, corpo: { nome: 'X', instrucoes: '', revisao } });
      expect([JSON.stringify(revisao), recusa.status, await erroDe(recusa)]).toEqual([JSON.stringify(revisao), 400, 'dados_invalidos']);
      const naEdicao = await ambiente.pedir(`/v1/templates/${template.id}`, { token, metodo: 'PATCH', corpo: { revisao } });
      expect([JSON.stringify(revisao), naEdicao.status, await erroDe(naEdicao)]).toEqual([JSON.stringify(revisao), 400, 'dados_invalidos']);
    }
    expect(await listar()).toHaveLength(5);
  });

  it('os templates de fábrica são linhas como as outras: a pessoa edita e apaga', async () => {
    const [programador] = await listar();
    const editado = await ambiente.pedir(`/v1/templates/${programador!.id}`, { token, metodo: 'PATCH', corpo: { instrucoes: '' } });
    expect(EsquemaTemplate.parse(await editado.json())).toMatchObject({ nome: 'Programador', instrucoes: '' });
    expect((await ambiente.pedir(`/v1/templates/${programador!.id}`, { token, metodo: 'DELETE' })).status).toBe(204);
    expect((await listar()).map((item) => item.nome)).toEqual(['Revisor', 'Pesquisador']);
  });

  it('recusa template fora do contrato e responde 404 ao que não existe', async () => {
    const invalidos: unknown[] = [{ nome: '  ' }, { nome: 'x'.repeat(61) }, { nome: 'Ok', instrucoes: 'x'.repeat(8001) }, { instrucoes: 'sem nome' }];
    for (const corpo of invalidos) {
      const resposta = await ambiente.pedir('/v1/templates', { token, corpo });
      expect([resposta.status, await erroDe(resposta)]).toEqual([400, 'dados_invalidos']);
    }
    const [programador] = await listar();
    const vazia = await ambiente.pedir(`/v1/templates/${programador!.id}`, { token, metodo: 'PATCH', corpo: {} });
    expect([vazia.status, await erroDe(vazia)]).toEqual([400, 'dados_invalidos']);

    const edicao = await ambiente.pedir('/v1/templates/abcdefgh12345678', { token, metodo: 'PATCH', corpo: { nome: 'X' } });
    expect(edicao.status).toBe(404);
    const apagar = await ambiente.pedir('/v1/templates/abcdefgh12345678', { token, metodo: 'DELETE' });
    expect([apagar.status, await erroDe(apagar)]).toEqual([404, 'nao_encontrado']);
    expect(await listar()).toHaveLength(3);
  });

  it('o teto de templates do servidor responde 409, sem gravar nem avisar, e apagar um abre a vaga', async () => {
    const inserir = ambiente.banco.prepare("INSERT INTO templates (id, nome, instrucoes, criado_em, atualizado_em) VALUES (?, 'T', '', 1, 1)");
    // Os três de fábrica contam.
    for (let i = 3; i < LIMITES.templates; i += 1) inserir.run(`cheio${String(i).padStart(11, '0')}`);
    const eventos: Evento[] = [];
    ambiente.barramento.assinar(undefined, (item) => eventos.push(item.evento));

    const recusa = await ambiente.pedir('/v1/templates', { token, corpo: { nome: 'Um a mais', instrucoes: '' } });
    expect([recusa.status, await erroDe(recusa)]).toEqual([409, 'limite_de_templates']);
    expect(eventos).toEqual([]);
    expect(await listar()).toHaveLength(LIMITES.templates);
    // O teto é de criar: o que existe continua editável.
    expect((await ambiente.pedir('/v1/templates/tplrevisor000001', { token, metodo: 'PATCH', corpo: { nome: 'Revisor 2' } })).status).toBe(200);

    expect((await ambiente.pedir('/v1/templates/tplpesquisador01', { token, metodo: 'DELETE' })).status).toBe(204);
    expect((await ambiente.pedir('/v1/templates', { token, corpo: { nome: 'Agora cabe', instrucoes: '' } })).status).toBe(201);
    expect(await listar()).toHaveLength(LIMITES.templates);
  });
});

describe('ambientes (F8)', () => {
  const listar = async () => EsquemaListaAmbientes.parse(await (await ambiente.pedir('/v1/ambientes', { token })).json()).ambientes;

  it('cria, lista, edita e apaga um ambiente, e avisa os apps de cada mudança', async () => {
    const eventos: Evento[] = [];
    ambiente.barramento.assinar(undefined, (item) => eventos.push(item.evento));
    expect(await listar()).toEqual([]);

    const criado = await ambiente.pedir('/v1/ambientes', { token, corpo: { nome: ' Site ' } });
    expect(criado.status).toBe(201);
    const site = EsquemaAmbiente.parse(await criado.json());
    expect(site.nome).toBe('Site');
    const api = EsquemaAmbiente.parse(await (await ambiente.pedir('/v1/ambientes', { token, corpo: { nome: 'API' } })).json());
    // Criados no mesmo milissegundo, a ordem entre os dois é a do id: quem confere a ordem é `ambientes.test.ts`.
    expect((await listar()).map((item) => item.nome).sort()).toEqual(['API', 'Site']);

    const editado = await ambiente.pedir(`/v1/ambientes/${site.id}`, { token, metodo: 'PATCH', corpo: { nome: 'Site novo' } });
    expect(editado.status).toBe(200);
    // O id é o mesmo: a pasta do ambiente não muda com o nome.
    expect(EsquemaAmbiente.parse(await editado.json())).toMatchObject({ id: site.id, nome: 'Site novo', criadoEm: site.criadoEm });

    const apagado = await ambiente.pedir(`/v1/ambientes/${site.id}`, { token, metodo: 'DELETE' });
    expect(apagado.status).toBe(204);
    expect(await listar()).toEqual([api]);

    expect(eventos.map((evento) => evento.tipo)).toEqual(['ambiente_salvo', 'ambiente_salvo', 'ambiente_salvo', 'ambiente_apagado']);
    expect(eventos[0]).toEqual({ tipo: 'ambiente_salvo', ambiente: site });
    expect(eventos.at(-1)).toEqual({ tipo: 'ambiente_apagado', ambienteId: site.id });
    for (const evento of eventos) EsquemaEvento.parse(evento);
  });

  it('o corpo não escolhe a pasta: o ambiente só leva o nome, e o id é do servidor', async () => {
    const criado = await ambiente.pedir('/v1/ambientes', { token, corpo: { nome: 'Site', id: 'abcdefgh12345678', pasta: '/etc' } });
    expect(criado.status).toBe(201);
    const corpo = (await criado.json()) as Record<string, unknown>;
    expect(Object.keys(corpo).sort()).toEqual(['atualizadoEm', 'criadoEm', 'id', 'nome']);
    expect(corpo.id).not.toBe('abcdefgh12345678');
  });

  it('recusa ambiente fora do contrato e responde 404 ao que não existe', async () => {
    const invalidos: unknown[] = [{ nome: '  ' }, { nome: 'x'.repeat(LIMITES.nomeAmbiente + 1) }, { nome: 42 }, {}];
    for (const corpo of invalidos) {
      const resposta = await ambiente.pedir('/v1/ambientes', { token, corpo });
      expect([resposta.status, await erroDe(resposta)]).toEqual([400, 'dados_invalidos']);
    }
    const site = EsquemaAmbiente.parse(await (await ambiente.pedir('/v1/ambientes', { token, corpo: { nome: 'Site' } })).json());
    const vazia = await ambiente.pedir(`/v1/ambientes/${site.id}`, { token, metodo: 'PATCH', corpo: {} });
    expect([vazia.status, await erroDe(vazia)]).toEqual([400, 'dados_invalidos']);

    const edicao = await ambiente.pedir('/v1/ambientes/abcdefgh12345678', { token, metodo: 'PATCH', corpo: { nome: 'X' } });
    expect([edicao.status, await erroDe(edicao)]).toEqual([404, 'nao_encontrado']);
    const apagar = await ambiente.pedir('/v1/ambientes/abcdefgh12345678', { token, metodo: 'DELETE' });
    expect([apagar.status, await erroDe(apagar)]).toEqual([404, 'nao_encontrado']);
    expect(await listar()).toEqual([site]);
  });

  it('o teto de ambientes do servidor responde 409, sem gravar nem avisar, e apagar um abre a vaga', async () => {
    const inserir = ambiente.banco.prepare("INSERT INTO ambientes (id, nome, criado_em, atualizado_em) VALUES (?, 'A', 1, 1)");
    for (let i = 0; i < LIMITES.ambientes; i += 1) inserir.run(`cheio${String(i).padStart(11, '0')}`);
    const eventos: Evento[] = [];
    ambiente.barramento.assinar(undefined, (item) => eventos.push(item.evento));

    const recusa = await ambiente.pedir('/v1/ambientes', { token, corpo: { nome: 'Um a mais' } });
    expect([recusa.status, await erroDe(recusa)]).toEqual([409, 'limite_de_ambientes']);
    expect(eventos).toEqual([]);
    expect(await listar()).toHaveLength(LIMITES.ambientes);
    // O teto é de criar: o que existe continua editável.
    expect((await ambiente.pedir('/v1/ambientes/cheio00000000000', { token, metodo: 'PATCH', corpo: { nome: 'Outro nome' } })).status).toBe(200);

    expect((await ambiente.pedir('/v1/ambientes/cheio00000000001', { token, metodo: 'DELETE' })).status).toBe(204);
    expect((await ambiente.pedir('/v1/ambientes', { token, corpo: { nome: 'Agora cabe' } })).status).toBe(201);
    expect(await listar()).toHaveLength(LIMITES.ambientes);
  });
});

describe('tarefas (F8)', () => {
  const criarBot = async (nome = 'Scout'): Promise<string> => EsquemaBot.parse(await (await ambiente.pedir('/v1/bots', { token, corpo: { nome } })).json()).id;
  const criarAmbiente = async (nome = 'Site'): Promise<string> =>
    EsquemaAmbiente.parse(await (await ambiente.pedir('/v1/ambientes', { token, corpo: { nome } })).json()).id;
  const criarTarefa = async (ambienteId: string, corpo: Record<string, unknown>): Promise<Tarefa> => {
    const resposta = await ambiente.pedir(`/v1/ambientes/${ambienteId}/tarefas`, { token, corpo });
    expect(resposta.status).toBe(201);
    return EsquemaTarefa.parse(await resposta.json());
  };
  const listar = async (ambienteId: string, query = '') =>
    EsquemaListaTarefas.parse(await (await ambiente.pedir(`/v1/ambientes/${ambienteId}/tarefas${query}`, { token })).json()).tarefas;
  const obter = async (id: string): Promise<Tarefa> => EsquemaTarefa.parse(await (await ambiente.pedir(`/v1/tarefas/${id}`, { token })).json());
  /**
   * Um servidor com o motor dirigido, para a tarefa chegar a cada coluna como chega de verdade: a
   * que vai para Pronta roda, e o teste diz como o turno dela termina.
   */
  const comMotorDirigido = async () => {
    const dirigido = criarMotorDirigido();
    ambiente = montar({ motor: dirigido.motor });
    token = (await ambiente.parearAparelho()).token;
    const moverPara = async (id: string, para: 'pronta' | 'backlog'): Promise<Tarefa> => {
      const resposta = await ambiente.pedir(`/v1/tarefas/${id}/mover`, { token, corpo: { para } });
      expect(resposta.status).toBe(200);
      return EsquemaTarefa.parse(await resposta.json());
    };
    return {
      turnos: dirigido.turnos,
      /** Move para Pronta a tarefa de um bot livre, num ambiente livre: ela começa na hora. */
      rodar: async (id: string): Promise<Tarefa> => {
        const rodando = await moverPara(id, 'pronta');
        expect(rodando.coluna).toBe('rodando');
        return rodando;
      },
      /** Termina o turno mais recente e espera o servidor fechá-lo. */
      terminar: async (tarefa: Tarefa, estado: 'completa' | 'falhou'): Promise<void> => {
        dirigido.turnos.at(-1)!.terminar({ estado });
        await ambiente.esperarFimDoTurno(tarefa.botId);
      },
    };
  };
  const eventosDaTarefa = (): Evento[] => {
    const eventos: Evento[] = [];
    ambiente.barramento.assinar(undefined, (item) => eventos.push(item.evento));
    return eventos;
  };

  it('cria no Backlog com os padrões, lista, obtém e edita, e avisa os apps de cada mudança', async () => {
    const botId = await criarBot();
    const ambienteId = await criarAmbiente();
    const eventos = eventosDaTarefa();

    const tarefa = await criarTarefa(ambienteId, { botId, titulo: ' Trocar o rodapé ' });
    expect(tarefa).toMatchObject({
      ambienteId,
      botId,
      templateId: null,
      titulo: 'Trocar o rodapé',
      descricao: '',
      prioridade: 1,
      coluna: 'backlog',
      desfecho: null,
      tentativas: 0,
      prontaEm: null,
      arquivadaEm: null,
    });
    expect(await listar(ambienteId)).toEqual([tarefa]);
    expect(await obter(tarefa.id)).toEqual(tarefa);

    const editada = await ambiente.pedir(`/v1/tarefas/${tarefa.id}`, {
      token,
      metodo: 'PATCH',
      corpo: { descricao: 'No fim da página.', prioridade: 3, templateId: 'tplprogramador01' },
    });
    expect(editada.status).toBe(200);
    const depois = EsquemaTarefa.parse(await editada.json());
    expect(depois).toMatchObject({ id: tarefa.id, titulo: 'Trocar o rodapé', descricao: 'No fim da página.', prioridade: 3, templateId: 'tplprogramador01', coluna: 'backlog' });
    expect(await obter(tarefa.id)).toEqual(depois);

    expect(eventos).toEqual([
      { tipo: 'tarefa_salva', tarefa },
      { tipo: 'tarefa_salva', tarefa: depois },
    ]);
    for (const evento of eventos) EsquemaEvento.parse(evento);
    // Criar e editar não põem o bot para trabalhar.
    const bots = EsquemaListaBots.parse(await (await ambiente.pedir('/v1/bots', { token })).json()).bots;
    expect(bots.map((bot) => [bot.turnoAtivo, bot.tarefaAtiva])).toEqual([[false, null]]);
  });

  it('a sessão do motor da tarefa não sai em resposta nem em evento', async () => {
    const tarefa = await criarTarefa(await criarAmbiente(), { botId: await criarBot(), titulo: 'Tarefa' });
    ambiente.banco.prepare("UPDATE tarefas SET sessao_motor = 'sessao-secreta' WHERE id = ?").run(tarefa.id);
    const eventos = eventosDaTarefa();

    const respostas = [
      await ambiente.pedir(`/v1/tarefas/${tarefa.id}`, { token }),
      await ambiente.pedir(`/v1/ambientes/${tarefa.ambienteId}/tarefas`, { token }),
      await ambiente.pedir(`/v1/tarefas/${tarefa.id}`, { token, metodo: 'PATCH', corpo: { titulo: 'Outra' } }),
      await ambiente.pedir(`/v1/tarefas/${tarefa.id}/arquivar`, { token, metodo: 'POST' }),
      await ambiente.pedir(`/v1/tarefas/${tarefa.id}/passagens`, { token }),
    ];
    for (const resposta of respostas) {
      expect(resposta.status).toBe(200);
      expect(await resposta.text()).not.toMatch(/sessao/i);
    }
    expect(eventos).toHaveLength(2);
    expect(JSON.stringify(eventos)).not.toMatch(/sessao/i);
    const chaves = Object.keys((await (await ambiente.pedir(`/v1/tarefas/${tarefa.id}`, { token })).json()) as object).sort();
    expect(chaves).toEqual(Object.keys(EsquemaTarefa.shape).sort());
    expect(chaves).toContain('gasto');
    // A tarefa que nunca rodou sai com a conta inteira e nada medido: duração zero, e custo e tokens sem número.
    const crua = (await (await ambiente.pedir(`/v1/tarefas/${tarefa.id}`, { token })).json()) as { gasto: unknown };
    expect(crua.gasto).toEqual(GASTO_ZERADO);
  });

  it('recusa tarefa fora do contrato, de bot ou template que não existe, e em ambiente que não existe', async () => {
    const botId = await criarBot();
    const ambienteId = await criarAmbiente();
    const invalidos: unknown[] = [
      { botId, titulo: '  ' },
      { botId, titulo: 'x'.repeat(LIMITES.tituloTarefa + 1) },
      { botId, titulo: 'Ok', descricao: 'x'.repeat(LIMITES.descricaoTarefa + 1) },
      { botId, titulo: 'Ok', prioridade: LIMITES.prioridadeMaxima + 1 },
      { botId, titulo: 'Ok', prioridade: -1 },
      { botId, titulo: 'Ok', prioridade: 1.5 },
      { titulo: 'Sem bot' },
      { botId: '../../etc/passwd', titulo: 'Ok' },
      // O bot e o template têm de existir.
      { botId: 'botquenaoexiste1', titulo: 'Ok' },
      { botId, titulo: 'Ok', templateId: 'templatequenaoha' },
    ];
    for (const corpo of invalidos) {
      const resposta = await ambiente.pedir(`/v1/ambientes/${ambienteId}/tarefas`, { token, corpo });
      expect([JSON.stringify(corpo).slice(0, 60), resposta.status, await erroDe(resposta)]).toEqual([JSON.stringify(corpo).slice(0, 60), 400, 'dados_invalidos']);
    }
    expect(await listar(ambienteId)).toEqual([]);

    const semAmbiente = await ambiente.pedir('/v1/ambientes/abcdefgh12345678/tarefas', { token, corpo: { botId, titulo: 'Ok' } });
    expect([semAmbiente.status, await erroDe(semAmbiente)]).toEqual([404, 'nao_encontrado']);
    const listaSemAmbiente = await ambiente.pedir('/v1/ambientes/abcdefgh12345678/tarefas', { token });
    expect([listaSemAmbiente.status, await erroDe(listaSemAmbiente)]).toEqual([404, 'nao_encontrado']);

    for (const [metodo, caminho, corpo] of [
      ['GET', '/v1/tarefas/abcdefgh12345678', undefined],
      ['PATCH', '/v1/tarefas/abcdefgh12345678', { titulo: 'X' }],
      ['POST', '/v1/tarefas/abcdefgh12345678/mover', { para: 'pronta' }],
      ['POST', '/v1/tarefas/abcdefgh12345678/arquivar', undefined],
      ['GET', '/v1/tarefas/abcdefgh12345678/passagens', undefined],
      ['POST', '/v1/tarefas/abcdefgh12345678/parar', undefined],
      ['GET', '/v1/tarefas/abcdefgh12345678/mensagens', undefined],
    ] as const) {
      const resposta = await ambiente.pedir(caminho, { token, metodo, corpo });
      expect([metodo, caminho, resposta.status, await erroDe(resposta)]).toEqual([metodo, caminho, 404, 'nao_encontrado']);
    }

    const tarefa = await criarTarefa(ambienteId, { botId, titulo: 'Ok' });
    const edicoes: unknown[] = [{}, { titulo: '' }, { prioridade: 9 }, { botId: 'botquenaoexiste1' }, { templateId: 'templatequenaoha' }];
    for (const corpo of edicoes) {
      const resposta = await ambiente.pedir(`/v1/tarefas/${tarefa.id}`, { token, metodo: 'PATCH', corpo });
      expect([JSON.stringify(corpo), resposta.status, await erroDe(resposta)]).toEqual([JSON.stringify(corpo), 400, 'dados_invalidos']);
    }
    expect(await obter(tarefa.id)).toEqual(tarefa);
  });

  it('o teto de tarefas do ambiente responde 409', async () => {
    const botId = await criarBot();
    const ambienteId = await criarAmbiente();
    const inserir = ambiente.banco.prepare(
      "INSERT INTO tarefas (id, ambiente_id, bot_id, titulo, descricao, prioridade, coluna, criada_em, atualizada_em) VALUES (?, ?, ?, 'T', '', 1, 'backlog', 1, 1)",
    );
    for (let i = 0; i < LIMITES.tarefasAtivasPorAmbiente; i += 1) inserir.run(`cheia${String(i).padStart(11, '0')}`, ambienteId, botId);
    const eventos = eventosDaTarefa();
    const resposta = await ambiente.pedir(`/v1/ambientes/${ambienteId}/tarefas`, { token, corpo: { botId, titulo: 'Uma a mais' } });
    expect([resposta.status, await erroDe(resposta)]).toEqual([409, 'limite_de_tarefas']);
    expect(eventos).toEqual([]);
    expect(await listar(ambienteId)).toHaveLength(LIMITES.tarefasAtivasPorAmbiente);
  });

  it('mover para Pronta avisa os apps, grava a passagem e põe a tarefa para rodar; o pedido que não move só responde', async () => {
    const dirigido = await comMotorDirigido();
    const tarefa = await criarTarefa(await criarAmbiente(), { botId: await criarBot(), titulo: 'Tarefa' });
    const eventos = eventosDaTarefa();

    const parada = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo: { para: 'backlog' } });
    expect(parada.status).toBe(200);
    expect(EsquemaTarefa.parse(await parada.json())).toEqual(tarefa);
    expect(eventos).toEqual([]);
    expect(dirigido.turnos).toHaveLength(0);

    // A resposta traz a tarefa como a fila a deixou: com o bot e o ambiente livres, já em Rodando.
    const movida = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo: { para: 'pronta' } });
    expect(movida.status).toBe(200);
    const rodando = EsquemaTarefa.parse(await movida.json());
    expect(rodando).toMatchObject({ id: tarefa.id, coluna: 'rodando', tentativas: 1, desfecho: null });
    expect(rodando.prontaEm).toBeGreaterThanOrEqual(tarefa.criadaEm);
    expect(dirigido.turnos).toHaveLength(1);
    // Os apps veem os dois passos, na ordem: a tarefa em Pronta, pela pessoa, e depois em Rodando, pela fila.
    expect(eventos.map((evento) => evento.tipo)).toEqual(['tarefa_salva', 'tarefa_salva', 'bot_salvo', 'tarefa_turno_iniciado']);
    expect(eventos[0]).toMatchObject({ tarefa: { id: tarefa.id, coluna: 'pronta', tentativas: 0, prontaEm: rodando.prontaEm } });
    expect(eventos[1]).toEqual({ tipo: 'tarefa_salva', tarefa: rodando });
    for (const evento of eventos) expect(EsquemaEvento.parse(evento)).toEqual(evento);

    const resposta = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/passagens`, { token });
    expect(resposta.status).toBe(200);
    const passagens = EsquemaListaPassagens.parse(await resposta.json()).passagens;
    const mensagens = EsquemaListaMensagens.parse(await (await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mensagens`, { token })).json()).mensagens;
    expect(passagens.map((passagem) => [passagem.tarefaId, passagem.seq, passagem.de, passagem.para, passagem.causa, passagem.mensagemId])).toEqual([
      [tarefa.id, 1, null, 'backlog', 'criada', null],
      [tarefa.id, 2, 'backlog', 'pronta', 'pessoa', null],
      [tarefa.id, 3, 'pronta', 'rodando', 'fila', mensagens[1]!.id],
    ]);
  });

  it('a tarefa que espera em Pronta volta ao Backlog e sai da fila', async () => {
    const dirigido = await comMotorDirigido();
    const botId = await criarBot();
    const tarefa = await criarTarefa(await criarAmbiente(), { botId, titulo: 'Tarefa' });
    // Com o bot ocupado na conversa, a tarefa fica em Pronta.
    expect((await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto: 'oi' } })).status).toBe(201);
    const pronta = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo: { para: 'pronta' } });
    expect(EsquemaTarefa.parse(await pronta.json())).toMatchObject({ coluna: 'pronta', tentativas: 0 });

    const deVolta = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo: { para: 'backlog' } });
    expect(EsquemaTarefa.parse(await deVolta.json())).toMatchObject({ coluna: 'backlog', tentativas: 0 });
    // O bot fica livre, e ela não roda: saiu da fila.
    dirigido.turnos[0]!.terminar();
    await ambiente.esperarFimDoTurno(botId);
    expect(dirigido.turnos).toHaveLength(1);
    expect(await obter(tarefa.id)).toMatchObject({ coluna: 'backlog', tentativas: 0 });
  });

  it('mover só aceita as colunas da pessoa, e só de onde a tabela deixa', async () => {
    const dirigido = await comMotorDirigido();
    const tarefa = await criarTarefa(await criarAmbiente(), { botId: await criarBot(), titulo: 'Tarefa' });
    for (const corpo of [{ para: 'rodando' }, { para: 'falhou' }, { para: 'revisao' }, { para: 'arquivada' }, {}, { para: 1 }]) {
      const resposta = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo });
      expect([JSON.stringify(corpo), resposta.status, await erroDe(resposta)]).toEqual([JSON.stringify(corpo), 400, 'dados_invalidos']);
    }
    // Concluída é destino da pessoa só para a tarefa que espera por ela em Revisão.
    const semRevisao = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo: { para: 'concluida' } });
    expect([semRevisao.status, await erroDe(semRevisao)]).toEqual([409, 'movimento_invalido']);
    expect((await obter(tarefa.id)).coluna).toBe('backlog');

    // Rodando, a tarefa não se move.
    await dirigido.rodar(tarefa.id);
    const eventos = eventosDaTarefa();
    for (const para of ['backlog', 'pronta', 'concluida']) {
      const resposta = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo: { para } });
      expect([para, resposta.status, await erroDe(resposta)]).toEqual([para, 409, 'tarefa_rodando']);
    }
    expect((await obter(tarefa.id)).coluna).toBe('rodando');
    expect(eventos).toEqual([]);

    // De Falhou, a pessoa leva a tarefa de volta ao Backlog, com a tentativa e o desfecho à vista.
    await dirigido.terminar(tarefa, 'falhou');
    expect(await obter(tarefa.id)).toMatchObject({ coluna: 'falhou', desfecho: 'falhou', tentativas: 1 });
    const deVolta = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo: { para: 'backlog' } });
    expect(deVolta.status).toBe(200);
    expect(EsquemaTarefa.parse(await deVolta.json())).toMatchObject({ coluna: 'backlog', desfecho: 'falhou', tentativas: 1 });

    // De Concluída não há saída.
    await dirigido.rodar(tarefa.id);
    await dirigido.terminar(tarefa, 'completa');
    expect(await obter(tarefa.id)).toMatchObject({ coluna: 'concluida', desfecho: 'completa', tentativas: 2 });
    const depoisDoFim = eventos.length;
    for (const para of ['backlog', 'pronta']) {
      const resposta = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo: { para } });
      expect([para, resposta.status, await erroDe(resposta)]).toEqual([para, 409, 'movimento_invalido']);
    }
    // Pedir a coluna em que ela já está não muda nada, como nas outras.
    const repetida = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo: { para: 'concluida' } });
    expect(EsquemaTarefa.parse(await repetida.json())).toEqual(await obter(tarefa.id));
    expect(eventos).toHaveLength(depoisDoFim);
    expect(dirigido.turnos).toHaveLength(2);
  });

  it('a tarefa rodando não se edita nem se arquiva, e a que já rodou não troca de bot', async () => {
    const dirigido = await comMotorDirigido();
    const botId = await criarBot();
    const outroBot = await criarBot('Outro');
    const tarefa = await criarTarefa(await criarAmbiente(), { botId, titulo: 'Tarefa' });

    await dirigido.rodar(tarefa.id);
    const eventos = eventosDaTarefa();
    const edicao = await ambiente.pedir(`/v1/tarefas/${tarefa.id}`, { token, metodo: 'PATCH', corpo: { titulo: 'No meio do turno' } });
    expect([edicao.status, await erroDe(edicao)]).toEqual([409, 'tarefa_rodando']);
    const arquivar = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/arquivar`, { token, metodo: 'POST' });
    expect([arquivar.status, await erroDe(arquivar)]).toEqual([409, 'tarefa_rodando']);
    expect(eventos).toEqual([]);

    await dirigido.terminar(tarefa, 'falhou');
    const depoisDoFim = eventos.length;
    const troca = await ambiente.pedir(`/v1/tarefas/${tarefa.id}`, { token, metodo: 'PATCH', corpo: { botId: outroBot } });
    expect([troca.status, await erroDe(troca)]).toEqual([409, 'tarefa_ja_rodou']);
    expect(await obter(tarefa.id)).toMatchObject({ titulo: 'Tarefa', botId, coluna: 'falhou', arquivadaEm: null });
    expect(eventos).toHaveLength(depoisDoFim);

    // Antes da primeira tentativa, a troca vale.
    const nova = await criarTarefa(tarefa.ambienteId, { botId, titulo: 'Nova' });
    const trocada = await ambiente.pedir(`/v1/tarefas/${nova.id}`, { token, metodo: 'PATCH', corpo: { botId: outroBot } });
    expect(EsquemaTarefa.parse(await trocada.json()).botId).toBe(outroBot);
  });

  it('arquivar tira a tarefa da lista, que a traz de volta só a pedido', async () => {
    const dirigido = await comMotorDirigido();
    const botId = await criarBot();
    const ambienteId = await criarAmbiente();
    const fica = await criarTarefa(ambienteId, { botId, titulo: 'Fica' });
    const sai = await criarTarefa(ambienteId, { botId, titulo: 'Sai' });
    const eventos = eventosDaTarefa();

    const resposta = await ambiente.pedir(`/v1/tarefas/${sai.id}/arquivar`, { token, metodo: 'POST' });
    expect(resposta.status).toBe(200);
    const arquivada = EsquemaTarefa.parse(await resposta.json());
    expect(arquivada).toMatchObject({ id: sai.id, coluna: 'backlog' });
    expect(arquivada.arquivadaEm).not.toBeNull();
    expect(eventos).toEqual([{ tipo: 'tarefa_salva', tarefa: arquivada }]);

    expect(await listar(ambienteId)).toEqual([fica]);
    expect((await listar(ambienteId, '?arquivadas=1')).map((tarefa) => tarefa.id).sort()).toEqual([fica.id, sai.id].sort());
    // A arquivada continua ao alcance pelo id.
    expect(await obter(sai.id)).toEqual(arquivada);
    const outroValor = await ambiente.pedir(`/v1/ambientes/${ambienteId}/tarefas?arquivadas=sim`, { token });
    expect([outroValor.status, await erroDe(outroValor)]).toEqual([400, 'dados_invalidos']);

    // Arquivar de novo responde a mesma tarefa e não avisa; a arquivada não volta à fila.
    const deNovo = await ambiente.pedir(`/v1/tarefas/${sai.id}/arquivar`, { token, metodo: 'POST' });
    expect(EsquemaTarefa.parse(await deNovo.json())).toEqual(arquivada);
    const mover = await ambiente.pedir(`/v1/tarefas/${sai.id}/mover`, { token, corpo: { para: 'pronta' } });
    expect([mover.status, await erroDe(mover)]).toEqual([409, 'movimento_invalido']);
    // Nem muda: o que a arquivada guarda é o que ela tinha ao sair do quadro.
    const editar = await ambiente.pedir(`/v1/tarefas/${sai.id}`, { token, metodo: 'PATCH', corpo: { titulo: 'Outro título' } });
    expect([editar.status, await erroDe(editar)]).toEqual([409, 'tarefa_arquivada']);
    expect(await obter(sai.id)).toEqual(arquivada);
    expect(eventos).toHaveLength(1);

    // Em Pronta, a tarefa sai da fila antes de ser arquivada. Ela espera lá porque o bot dela conversa.
    expect((await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto: 'oi' } })).status).toBe(201);
    const pronta = await ambiente.pedir(`/v1/tarefas/${fica.id}/mover`, { token, corpo: { para: 'pronta' } });
    expect(EsquemaTarefa.parse(await pronta.json()).coluna).toBe('pronta');
    const naFila = await ambiente.pedir(`/v1/tarefas/${fica.id}/arquivar`, { token, metodo: 'POST' });
    expect([naFila.status, await erroDe(naFila)]).toEqual([409, 'movimento_invalido']);
    expect((await obter(fica.id)).arquivadaEm).toBeNull();
    expect(dirigido.turnos).toHaveLength(1);
  });

  it('pagina tarefas arquivadas em /v1/ambientes/:id/tarefas/arquivadas com cursor e validação de query', async () => {
    const botId = await criarBot();
    const ambienteId = await criarAmbiente();
    const ativa = await criarTarefa(ambienteId, { botId, titulo: 'Ativa' });
    const criadas = [
      await criarTarefa(ambienteId, { botId, titulo: 'Arq 1' }),
      await criarTarefa(ambienteId, { botId, titulo: 'Arq 2' }),
      await criarTarefa(ambienteId, { botId, titulo: 'Arq 3' }),
    ];
    for (const t of criadas) {
      expect((await ambiente.pedir(`/v1/tarefas/${t.id}/arquivar`, { token, metodo: 'POST' })).status).toBe(200);
    }

    const r1 = await ambiente.pedir(`/v1/ambientes/${ambienteId}/tarefas/arquivadas?limite=2`, { token });
    expect(r1.status).toBe(200);
    const p1 = EsquemaListaTarefasArquivadas.parse(await r1.json());
    expect(p1.tarefas).toHaveLength(2);
    expect(p1.temMais).toBe(true);
    expect(p1.tarefas.every((t) => t.id !== ativa.id && t.arquivadaEm !== null)).toBe(true);

    const ultima = p1.tarefas.at(-1)!;
    const r2 = await ambiente.pedir(`/v1/ambientes/${ambienteId}/tarefas/arquivadas?limite=2&antes=${ultima.arquivadaEm}-${ultima.id}`, { token });
    expect(r2.status).toBe(200);
    const p2 = EsquemaListaTarefasArquivadas.parse(await r2.json());
    expect(p2.tarefas).toHaveLength(1);
    expect(p2.temMais).toBe(false);
    expect([...p1.tarefas, ...p2.tarefas].map((t) => t.id).sort()).toEqual(criadas.map((t) => t.id).sort());

    // Ambiente desconhecido -> 404; cursor ou limite inválidos -> 400.
    expect((await ambiente.pedir('/v1/ambientes/ambquenaoha00001/tarefas/arquivadas', { token })).status).toBe(404);
    for (const ruim of ['antes=lixo', 'antes=01-abcdefgh12345678', 'limite=0', `limite=${LIMITES.arquivadasPorPagina + 1}`, 'limite=abc']) {
      const r = await ambiente.pedir(`/v1/ambientes/${ambienteId}/tarefas/arquivadas?${ruim}`, { token });
      expect([ruim, r.status, await erroDe(r)]).toEqual([ruim, 400, 'dados_invalidos']);
    }
  });

  it('o ambiente com tarefa não se apaga, nem com ela arquivada', async () => {
    const ambienteId = await criarAmbiente();
    const tarefa = await criarTarefa(ambienteId, { botId: await criarBot(), titulo: 'Tarefa' });
    const eventos = eventosDaTarefa();

    const comTarefa = await ambiente.pedir(`/v1/ambientes/${ambienteId}`, { token, metodo: 'DELETE' });
    expect([comTarefa.status, await erroDe(comTarefa)]).toEqual([409, 'ambiente_com_tarefas']);
    expect((await ambiente.pedir(`/v1/tarefas/${tarefa.id}/arquivar`, { token, metodo: 'POST' })).status).toBe(200);
    const comArquivada = await ambiente.pedir(`/v1/ambientes/${ambienteId}`, { token, metodo: 'DELETE' });
    expect([comArquivada.status, await erroDe(comArquivada)]).toEqual([409, 'ambiente_com_tarefas']);

    expect(eventos.map((evento) => evento.tipo)).toEqual(['tarefa_salva']);
    const ambientes = EsquemaListaAmbientes.parse(await (await ambiente.pedir('/v1/ambientes', { token })).json()).ambientes;
    expect(ambientes.map((item) => item.id)).toEqual([ambienteId]);
    expect(await obter(tarefa.id)).toMatchObject({ ambienteId });
  });

  it('apagar o template de uma tarefa viva é recusado; o de uma concluída ou arquivada sai, e a tarefa fica sem ele', async () => {
    const dirigido = await comMotorDirigido();
    const botId = await criarBot();
    const ambienteId = await criarAmbiente();
    const viva = await criarTarefa(ambienteId, { botId, titulo: 'Viva', templateId: 'tplrevisor000001' });
    const eventos = eventosDaTarefa();

    const recusa = await ambiente.pedir('/v1/templates/tplrevisor000001', { token, metodo: 'DELETE' });
    expect([recusa.status, await erroDe(recusa)]).toEqual([409, 'template_em_uso']);
    expect(eventos).toEqual([]);
    const templates = EsquemaListaTemplates.parse(await (await ambiente.pedir('/v1/templates', { token })).json()).templates;
    expect(templates.map((template) => template.id)).toContain('tplrevisor000001');
    expect((await obter(viva.id)).templateId).toBe('tplrevisor000001');
    // O template que nenhuma tarefa viva usa sai como antes.
    expect((await ambiente.pedir('/v1/templates/tplpesquisador01', { token, metodo: 'DELETE' })).status).toBe(204);

    // Rodando, a tarefa ainda é viva; concluída, não mais.
    await dirigido.rodar(viva.id);
    const rodando = await ambiente.pedir('/v1/templates/tplrevisor000001', { token, metodo: 'DELETE' });
    expect([rodando.status, await erroDe(rodando)]).toEqual([409, 'template_em_uso']);
    await dirigido.terminar(viva, 'completa');
    expect((await obter(viva.id)).coluna).toBe('concluida');
    const arquivada = await criarTarefa(ambienteId, { botId, titulo: 'Arquivada', templateId: 'tplrevisor000001' });
    expect((await ambiente.pedir(`/v1/tarefas/${arquivada.id}/arquivar`, { token, metodo: 'POST' })).status).toBe(200);
    expect((await ambiente.pedir('/v1/templates/tplrevisor000001', { token, metodo: 'DELETE' })).status).toBe(204);
    expect((await obter(viva.id)).templateId).toBeNull();
    expect((await obter(arquivada.id)).templateId).toBeNull();
  });
});

describe('mensagens de uma tarefa (F8)', () => {
  const criarBot = async (): Promise<string> => EsquemaBot.parse(await (await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Scout' } })).json()).id;
  const criarTarefa = async (botId: string, titulo = 'Tarefa'): Promise<Tarefa> => {
    const ambienteId = EsquemaAmbiente.parse(await (await ambiente.pedir('/v1/ambientes', { token, corpo: { nome: titulo } })).json()).id;
    return EsquemaTarefa.parse(await (await ambiente.pedir(`/v1/ambientes/${ambienteId}/tarefas`, { token, corpo: { botId, titulo } })).json());
  };
  const pagina = async (caminho: string) => {
    const resposta = await ambiente.pedir(caminho, { token });
    expect(resposta.status).toBe(200);
    return EsquemaListaMensagens.parse(await resposta.json());
  };

  it('a conversa do bot não traz as mensagens das tarefas dele', async () => {
    const botId = await criarBot();
    const tarefa = await criarTarefa(botId);
    const conversar = async (texto: string): Promise<void> => {
      expect((await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto } })).status).toBe(201);
      await ambiente.esperarFimDoTurno(botId);
    };
    // Uma conversa, a tarefa e outra conversa: as mensagens da tarefa caem no meio da ordem do bot.
    await conversar('antes');
    expect((await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo: { para: 'pronta' } })).status).toBe(200);
    await ambiente.esperarFimDoTurno(botId);
    await conversar('depois');

    const daConversa = await pagina(`/v1/bots/${botId}/mensagens`);
    expect(daConversa.mensagens.map((m) => [m.seq, m.papel, m.texto, m.tarefaId])).toEqual([
      [1, 'usuario', 'antes', null],
      [2, 'bot', 'Você disse: antes', null],
      [5, 'usuario', 'depois', null],
      [6, 'bot', 'Você disse: depois', null],
    ]);
    expect(daConversa.temMais).toBe(false);
    const daTarefa = await pagina(`/v1/tarefas/${tarefa.id}/mensagens`);
    expect(daTarefa.mensagens.map((m) => [m.seq, m.papel, m.texto, m.estado, m.tarefaId, m.botId])).toEqual([
      [3, 'usuario', 'Tarefa', 'completa', tarefa.id, botId],
      [4, 'bot', 'Você disse: Tarefa', 'completa', tarefa.id, botId],
    ]);
    expect(daTarefa.temMais).toBe(false);

    // As páginas de cada uma andam só por ela, pulando o que é da outra.
    const ultimaDaConversa = await pagina(`/v1/bots/${botId}/mensagens?limite=2`);
    expect([ultimaDaConversa.mensagens.map((m) => m.seq), ultimaDaConversa.temMais]).toEqual([[5, 6], true]);
    const anteriorDaConversa = await pagina(`/v1/bots/${botId}/mensagens?limite=2&antes=5`);
    expect([anteriorDaConversa.mensagens.map((m) => m.seq), anteriorDaConversa.temMais]).toEqual([[1, 2], false]);
    const ultimaDaTarefa = await pagina(`/v1/tarefas/${tarefa.id}/mensagens?limite=1`);
    expect([ultimaDaTarefa.mensagens.map((m) => m.seq), ultimaDaTarefa.temMais]).toEqual([[4], true]);
    const anteriorDaTarefa = await pagina(`/v1/tarefas/${tarefa.id}/mensagens?limite=1&antes=4`);
    expect([anteriorDaTarefa.mensagens.map((m) => m.seq), anteriorDaTarefa.temMais]).toEqual([[3], false]);

    // A página da tarefa recusa o que a da conversa recusa.
    for (const query of ['?limite=0', `?limite=${LIMITES.mensagensPorPagina + 1}`, '?antes=0', '?antes=abc']) {
      const resposta = await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mensagens${query}`, { token });
      expect([query, resposta.status, await erroDe(resposta)]).toEqual([query, 400, 'dados_invalidos']);
    }
  });

  it('a página da tarefa traz o texto parcial e os pedidos resolvidos', async () => {
    const dirigido = criarMotorDirigido();
    ambiente = montar({ motor: dirigido.motor });
    token = (await ambiente.parearAparelho()).token;
    const botId = await criarBot();
    const tarefa = await criarTarefa(botId);
    expect((await ambiente.pedir(`/v1/tarefas/${tarefa.id}/mover`, { token, corpo: { para: 'pronta' } })).status).toBe(200);
    const turno = dirigido.turnos[0]!;
    turno.falar('pela ');
    turno.falar('metade');

    const resposta = (await pagina(`/v1/tarefas/${tarefa.id}/mensagens`)).mensagens[1]!;
    // O banco ainda não tem o texto: a página o traz do turno em curso.
    expect(resposta).toMatchObject({ papel: 'bot', texto: 'pela metade', estado: 'em_andamento', tarefaId: tarefa.id });
    expect(ambiente.banco.prepare('SELECT texto FROM mensagens WHERE id = ?').get(resposta.id)).toEqual({ texto: '' });

    // Dois pedidos do turno da tarefa: um a pessoa decide, o outro fica esperando.
    const pedir = (resumo: string) => void ambiente.aprovacoes.pedir({ botId, mensagemId: resposta.id, ferramenta: 'Bash', resumo, tarefaId: tarefa.id });
    pedir('echo um');
    pedir('echo dois');
    // Cada pedido pelo resumo: os dois nascem no mesmo milissegundo, e a ordem da lista não é deste caso.
    const pendentes = EsquemaListaAprovacoes.parse(await (await ambiente.pedir('/v1/aprovacoes', { token })).json()).aprovacoes;
    expect(pendentes).toHaveLength(2);
    expect(Object.fromEntries(pendentes.map((aprovacao) => [aprovacao.resumo, [aprovacao.estado, aprovacao.tarefaId, aprovacao.botId]]))).toEqual({
      'echo um': ['pendente', tarefa.id, botId],
      'echo dois': ['pendente', tarefa.id, botId],
    });
    const aDecidir = pendentes.find((aprovacao) => aprovacao.resumo === 'echo um')!;
    const decidida = await ambiente.pedir(`/v1/aprovacoes/${aDecidir.id}`, { token, corpo: { decisao: 'negar' } });
    expect(EsquemaAprovacao.parse(await decidida.json())).toMatchObject({ estado: 'negada', tarefaId: tarefa.id });

    const daTarefa = await pagina(`/v1/tarefas/${tarefa.id}/mensagens`);
    expect(daTarefa.aprovacoes?.map((aprovacao) => [aprovacao.resumo, aprovacao.estado, aprovacao.tarefaId, aprovacao.mensagemId])).toEqual([
      ['echo um', 'negada', tarefa.id, resposta.id],
    ]);
    // A conversa do bot não traz as mensagens da tarefa nem os pedidos dela.
    expect(await pagina(`/v1/bots/${botId}/mensagens`)).toEqual({ mensagens: [], temMais: false, aprovacoes: [] });

    // O outro pedido, decidido, passa a vir também; e o texto do fim do turno é o do banco.
    const aAprovar = pendentes.find((aprovacao) => aprovacao.resumo === 'echo dois')!;
    expect((await ambiente.pedir(`/v1/aprovacoes/${aAprovar.id}`, { token, corpo: { decisao: 'aprovar' } })).status).toBe(200);
    turno.terminar();
    await ambiente.esperarFimDoTurno(botId);
    const noFim = await pagina(`/v1/tarefas/${tarefa.id}/mensagens`);
    expect(noFim.mensagens[1]).toMatchObject({ texto: 'pela metade', estado: 'completa' });
    expect(ambiente.banco.prepare('SELECT texto FROM mensagens WHERE id = ?').get(resposta.id)).toEqual({ texto: 'pela metade' });
    expect(noFim.aprovacoes).toHaveLength(2);
    expect(Object.fromEntries((noFim.aprovacoes ?? []).map((aprovacao) => [aprovacao.resumo, [aprovacao.estado, aprovacao.tarefaId]]))).toEqual({
      'echo um': ['negada', tarefa.id],
      'echo dois': ['aprovada', tarefa.id],
    });
  });
});

describe('conversa (F3)', () => {
  const criarBot = async (): Promise<string> => {
    const criado = await ambiente.pedir('/v1/bots', { token, corpo: { nome: 'Scout' } });
    return EsquemaBot.parse(await criado.json()).id;
  };

  it('roda um turno e guarda a pergunta e a resposta completas', async () => {
    const botId = await criarBot();
    const eventos: Evento[] = [];
    ambiente.barramento.assinar(undefined, (item) => eventos.push(item.evento));

    const resposta = await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto: '  olá mundo  ' } });
    expect(resposta.status).toBe(201);
    const turno = EsquemaRespostaTurno.parse(await resposta.json());
    expect(turno.usuario).toMatchObject({ papel: 'usuario', texto: 'olá mundo', estado: 'completa', seq: 1 });
    expect(turno.bot).toMatchObject({ papel: 'bot', texto: '', estado: 'em_andamento', seq: 2 });

    await ambiente.esperarFimDoTurno(botId);
    const lista = EsquemaListaMensagens.parse(await (await ambiente.pedir(`/v1/bots/${botId}/mensagens`, { token })).json());
    expect(lista.mensagens.map((m) => [m.papel, m.texto, m.estado])).toEqual([
      ['usuario', 'olá mundo', 'completa'],
      ['bot', 'Você disse: olá mundo', 'completa'],
    ]);
    expect(lista.temMais).toBe(false);

    expect(eventos.map((evento) => evento.tipo)).toEqual([
      'turno_iniciado',
      ...Array<string>(4).fill('texto'),
      'turno_terminado',
    ]);
    const trechos = eventos.flatMap((evento) => (evento.tipo === 'texto' ? [evento.trecho] : []));
    expect(trechos.join('')).toBe('Você disse: olá mundo');
    for (const evento of eventos) EsquemaEvento.parse(evento);
  });

  it('começa o turno com a sessão e as instruções de quando o corpo do pedido termina de chegar', async () => {
    // Um motor em que o teste decide quando o primeiro turno acaba; o segundo acaba na hora.
    const pedidos: PedidoMotor[] = [];
    let terminarOPrimeiro = (): void => {};
    const motor: Motor = (pedido) => {
      pedidos.push(pedido);
      if (pedidos.length > 1) {
        return { parar: () => {}, fim: Promise.resolve({ estado: 'completa', texto: 'segunda', sessao: pedido.sessao }) };
      }
      const fim = new Promise<ResultadoMotor>((ok) => {
        terminarOPrimeiro = () => ok({ estado: 'completa', texto: 'primeira', sessao: 'sessao-do-primeiro-turno' });
      });
      return { parar: () => {}, fim };
    };
    ambiente = montar({ motor });
    token = (await ambiente.parearAparelho()).token;
    const botId = await criarBot();
    expect((await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto: 'primeira' } })).status).toBe(201);

    // O segundo pedido chega com o corpo ainda a caminho, e a rota fica esperando por ele. Com o
    // tamanho declarado, como os apps mandam, o limite do corpo não o lê antes da rota.
    const bytes = new TextEncoder().encode(JSON.stringify({ texto: 'segunda' }));
    let enviarOCorpo = (): void => {};
    const corpo = new ReadableStream<Uint8Array>({
      start(controle) {
        enviarOCorpo = () => {
          controle.enqueue(bytes);
          controle.close();
        };
      },
    });
    const segundo = ambiente.app.request(`/v1/bots/${botId}/turnos`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'content-length': String(bytes.length), authorization: `Bearer ${token}` },
      body: corpo,
      duplex: 'half',
    } as RequestInit);
    await new Promise((ok) => setImmediate(ok));

    // Enquanto isso, o primeiro turno termina e grava a sessão do motor, e outro aparelho troca as instruções.
    terminarOPrimeiro();
    await ambiente.esperarFimDoTurno(botId);
    const editado = await ambiente.pedir(`/v1/bots/${botId}`, { metodo: 'PATCH', token, corpo: { instrucoes: 'Responda em inglês.' } });
    expect(editado.status).toBe(200);

    enviarOCorpo();
    expect((await segundo).status).toBe(201);
    expect(pedidos).toHaveLength(2);
    expect(pedidos[1]).toMatchObject({ texto: 'segunda', sessao: 'sessao-do-primeiro-turno', instrucoes: 'Responda em inglês.' });
    await ambiente.esperarFimDoTurno(botId);
  });

  it('recusa um segundo turno no mesmo bot enquanto o primeiro roda', async () => {
    ambiente = montar({ atrasoMs: 30 });
    token = (await ambiente.parearAparelho()).token;
    const botId = await criarBot();
    expect((await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto: 'um dois tres' } })).status).toBe(201);
    const segundo = await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto: 'outro' } });
    expect(segundo.status).toBe(409);
    expect(await erroDe(segundo)).toBe('turno_em_andamento');
    const lista = EsquemaListaBots.parse(await (await ambiente.pedir('/v1/bots', { token })).json());
    expect(lista.bots[0]?.turnoAtivo).toBe(true);
    await ambiente.esperarFimDoTurno(botId);
  });

  it('o app que não lê o fluxo não faz o servidor acumular eventos sem teto: recebe o aviso para buscar tudo de novo', async () => {
    ambiente = montar({ intervaloPingMs: 60_000, filaDeEventos: { itens: 5, caracteres: 1_000_000 } });
    token = (await ambiente.parearAparelho()).token;
    const botId = await criarBot();
    const fluxo = await ambiente.pedir('/v1/eventos', { token });
    expect(fluxo.status).toBe(200);

    // Ninguém lê o corpo da resposta: a escrita do servidor fica parada, e os eventos continuam saindo.
    const PUBLICADOS = 300;
    const trecho = 'palavra '.repeat(50);
    for (let i = 0; i < PUBLICADOS; i += 1) {
      ambiente.barramento.publicar({ tipo: 'texto', botId, mensagemId: botId, posicao: i, trecho });
    }
    await new Promise((ok) => setTimeout(ok, 30));
    ambiente.barramento.publicar({ tipo: 'turno_iniciado', botId, mensagemId: botId });
    const ultimoId = ambiente.barramento.cursor();

    // O app volta a ler.
    const leitor = fluxo.body!.getReader();
    const decodificador = new TextDecoder();
    let recebido = '';
    const prazo = Date.now() + 3000;
    while (!recebido.includes(`id: ${ultimoId}\n`) && Date.now() < prazo) {
      const parte = await leitor.read();
      if (parte.done) break;
      recebido += decodificador.decode(parte.value, { stream: true });
    }
    await leitor.cancel();

    const eventos = recebido
      .split('\n\n')
      .filter((bloco) => bloco.includes('event: evento'))
      .map((bloco) => ({
        id: /^id: (.+)$/m.exec(bloco)?.[1] ?? '',
        evento: EsquemaEvento.parse(JSON.parse(/^data: (.*)$/m.exec(bloco)?.[1] ?? 'null')),
      }));
    const tipos = eventos.map((item) => item.evento.tipo);
    // Poucos trechos chegaram antes de a escrita parar; o resto virou um aviso só, e não trezentos eventos.
    expect(tipos.filter((tipo) => tipo === 'ressincronizar')).toHaveLength(1);
    expect(tipos.filter((tipo) => tipo === 'texto').length).toBeLessThan(20);
    // O que veio depois do aviso chega, e o ponto de retomada do app fica no último evento.
    expect(eventos.at(-1)).toEqual({ id: ultimoId, evento: { tipo: 'turno_iniciado', botId, mensagemId: botId } });
    const numeros = eventos.map((item) => Number(item.id.split('-')[1]));
    expect([...numeros].sort((a, b) => a - b)).toEqual(numeros);
  });

  it('recusa turno novo com 503 depois de o servidor começar a sair', async () => {
    ambiente = montar({ atrasoMs: 30 });
    token = (await ambiente.parearAparelho()).token;
    const primeiro = await criarBot();
    const segundo = await criarBot();
    expect((await ambiente.pedir(`/v1/bots/${primeiro}/turnos`, { token, corpo: { texto: 'um dois tres' } })).status).toBe(201);
    const parada = ambiente.turnos.pararTodos();
    const recusado = await ambiente.pedir(`/v1/bots/${segundo}/turnos`, { token, corpo: { texto: 'oi' } });
    expect(recusado.status).toBe(503);
    expect(await erroDe(recusado)).toBe('servidor_encerrando');
    await parada;
    const mensagens = EsquemaListaMensagens.parse(await (await ambiente.pedir(`/v1/bots/${segundo}/mensagens`, { token })).json());
    expect(mensagens.mensagens).toEqual([]);
  });

  it('respeita o teto de turnos simultâneos do servidor', async () => {
    ambiente = montar({ atrasoMs: 30, limite: 1 });
    token = (await ambiente.parearAparelho()).token;
    const primeiro = await criarBot();
    const segundo = await criarBot();
    expect((await ambiente.pedir(`/v1/bots/${primeiro}/turnos`, { token, corpo: { texto: 'um dois' } })).status).toBe(201);
    const recusado = await ambiente.pedir(`/v1/bots/${segundo}/turnos`, { token, corpo: { texto: 'oi' } });
    expect(recusado.status).toBe(429);
    expect(await erroDe(recusado)).toBe('limite_de_turnos');
    await ambiente.esperarFimDoTurno(primeiro);
  });

  it('para um turno e guarda o que já tinha chegado', async () => {
    ambiente = montar({ atrasoMs: 25 });
    token = (await ambiente.parearAparelho()).token;
    const botId = await criarBot();
    await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto: 'a b c d e f g h i j' } });
    await new Promise((ok) => setTimeout(ok, 70));

    expect((await ambiente.pedir(`/v1/bots/${botId}/turnos/atual/parar`, { token, metodo: 'POST' })).status).toBe(204);
    await ambiente.esperarFimDoTurno(botId);

    const lista = EsquemaListaMensagens.parse(await (await ambiente.pedir(`/v1/bots/${botId}/mensagens`, { token })).json());
    const resposta = lista.mensagens[1];
    expect(resposta?.estado).toBe('parada');
    expect(resposta?.texto.startsWith('Você ')).toBe(true);
    expect(resposta?.texto).not.toBe('Você disse: a b c d e f g h i j');

    const semTurno = await ambiente.pedir(`/v1/bots/${botId}/turnos/atual/parar`, { token, metodo: 'POST' });
    expect(semTurno.status).toBe(409);
    expect(await erroDe(semTurno)).toBe('sem_turno_ativo');
  });

  it('mostra o que já chegou de uma resposta em andamento, com a posição de cada trecho', async () => {
    ambiente = montar({ atrasoMs: 25 });
    token = (await ambiente.parearAparelho()).token;
    const botId = await criarBot();
    const eventos: Evento[] = [];
    ambiente.barramento.assinar(undefined, (item) => eventos.push(item.evento));
    await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto: 'a b c d e f' } });
    await new Promise((ok) => setTimeout(ok, 90));

    const durante = EsquemaListaMensagens.parse(await (await ambiente.pedir(`/v1/bots/${botId}/mensagens`, { token })).json());
    const emAndamento = durante.mensagens[1];
    expect(emAndamento?.estado).toBe('em_andamento');
    const recebidoAteAqui = eventos.flatMap((evento) => (evento.tipo === 'texto' ? [evento.trecho] : [])).join('');
    expect(emAndamento?.texto).toBe(recebidoAteAqui);
    expect(recebidoAteAqui.length).toBeGreaterThan(0);

    await ambiente.esperarFimDoTurno(botId);
    let tamanho = 0;
    for (const evento of eventos) {
      if (evento.tipo !== 'texto') continue;
      expect(evento.posicao).toBe(tamanho);
      tamanho += evento.trecho.length;
    }
    expect(tamanho).toBe('Você disse: a b c d e f'.length);
    expect(ambiente.turnos.textoParcial(emAndamento?.id ?? '')).toBeUndefined();
  });

  it('pagina as mensagens da mais nova para a mais antiga', async () => {
    const botId = await criarBot();
    for (const texto of ['um', 'dois', 'tres']) {
      await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto } });
      await ambiente.esperarFimDoTurno(botId);
    }
    const pagina = async (query: string) =>
      EsquemaListaMensagens.parse(await (await ambiente.pedir(`/v1/bots/${botId}/mensagens${query}`, { token })).json());

    const recente = await pagina('?limite=2');
    expect(recente.mensagens.map((m) => m.seq)).toEqual([5, 6]);
    expect(recente.temMais).toBe(true);
    const anterior = await pagina('?limite=4&antes=5');
    expect(anterior.mensagens.map((m) => m.seq)).toEqual([1, 2, 3, 4]);
    expect(anterior.temMais).toBe(false);

    for (const query of ['?limite=0', '?limite=51', '?antes=abc', '?antes=-1']) {
      expect((await ambiente.pedir(`/v1/bots/${botId}/mensagens${query}`, { token })).status).toBe(400);
    }
  });

  it('recusa texto vazio e bot inexistente', async () => {
    const botId = await criarBot();
    expect((await ambiente.pedir(`/v1/bots/${botId}/turnos`, { token, corpo: { texto: '   ' } })).status).toBe(400);
    expect((await ambiente.pedir('/v1/bots/abcdefgh12345678/turnos', { token, corpo: { texto: 'oi' } })).status).toBe(404);
    expect((await ambiente.pedir('/v1/bots/abcdefgh12345678/mensagens', { token })).status).toBe(404);
  });
});

describe('fluxo de eventos pela rede', () => {
  it('corta o fluxo de um aparelho revogado no meio de um turno, sem esperar o silêncio', async () => {
    // Sinal de vida bem mais longo que o teste: se o fluxo fechar, foi pela conferência a cada evento.
    const lento = montar({ atrasoMs: 5, intervaloPingMs: 60_000 });
    const pareado = await lento.parearAparelho('Aparelho perdido');
    const outro = await lento.parearAparelho('Aparelho do dono');
    const servidor = serve({ fetch: lento.app.fetch, hostname: '127.0.0.1', port: 0 }) as Server;
    await new Promise<void>((pronto) => servidor.once('listening', () => pronto()));
    const base = `http://127.0.0.1:${(servidor.address() as AddressInfo).port}`;
    const comToken = (token: string) => ({ authorization: `Bearer ${token}`, 'content-type': 'application/json' });

    try {
      const abrir = async (token: string) => {
        const fluxo = await fetch(`${base}/v1/eventos`, { headers: comToken(token) });
        const leitor = fluxo.body!.getReader();
        const decodificador = new TextDecoder();
        const estado = { recebido: '', fechou: false };
        void (async () => {
          for (;;) {
            const { done, value } = await leitor.read();
            if (done) break;
            estado.recebido += decodificador.decode(value, { stream: true });
          }
          estado.fechou = true;
        })().catch(() => {
          estado.fechou = true;
        });
        return estado;
      };
      const esperar = async (condicao: () => boolean, limiteMs = 3000): Promise<boolean> => {
        const fim = Date.now() + limiteMs;
        while (!condicao() && Date.now() < fim) await new Promise((ok) => setTimeout(ok, 5));
        return condicao();
      };
      const trechos = (estado: { recebido: string }): number => estado.recebido.split('"tipo":"texto"').length - 1;

      const doPerdido = await abrir(pareado.token);
      const doDono = await abrir(outro.token);
      const criado = await fetch(`${base}/v1/bots`, { method: 'POST', headers: comToken(outro.token), body: JSON.stringify({ nome: 'Scout' }) });
      const botId = EsquemaBot.parse(await criado.json()).id;
      const longo = Array.from({ length: 600 }, (_, i) => `p${i}`).join(' ');
      await fetch(`${base}/v1/bots/${botId}/turnos`, { method: 'POST', headers: comToken(outro.token), body: JSON.stringify({ texto: longo }) });
      expect(await esperar(() => trechos(doPerdido) >= 5 && trechos(doDono) >= 5)).toBe(true);

      // A revogação pelo comando do servidor mexe só no banco: nenhum aviso passa pelo processo.
      expect(revogar(lento.banco, pareado.dispositivo.id)).toBe(true);
      expect(await esperar(() => doPerdido.fechou, 1000)).toBe(true);
      const noCorte = trechos(doPerdido);

      // O turno segue para quem continua pareado, e nada mais chega ao aparelho revogado.
      expect(lento.turnos.ativo(botId)).toBe(true);
      expect(await esperar(() => trechos(doDono) >= noCorte + 20)).toBe(true);
      expect(trechos(doPerdido)).toBe(noCorte);
      expect(doDono.fechou).toBe(false);
    } finally {
      await lento.turnos.pararTodos();
      servidor.closeAllConnections();
      await new Promise<void>((fim) => servidor.close(() => fim()));
    }
  });

  it('entrega os eventos de um turno e fecha quando o aparelho é revogado', async () => {
    const pareado = await ambiente.parearAparelho('Aparelho do fluxo');
    const servidor = serve({ fetch: ambiente.app.fetch, hostname: '127.0.0.1', port: 0 }) as Server;
    await new Promise<void>((pronto) => servidor.once('listening', () => pronto()));
    const base = `http://127.0.0.1:${(servidor.address() as AddressInfo).port}`;

    try {
      const fluxo = await fetch(`${base}/v1/eventos`, { headers: { authorization: `Bearer ${pareado.token}` } });
      expect(fluxo.status).toBe(200);
      expect(fluxo.headers.get('content-type')).toMatch(/^text\/event-stream/);
      const leitor = fluxo.body!.getReader();
      const decodificador = new TextDecoder();
      let recebido = '';
      const lerAte = async (marca: string): Promise<void> => {
        while (!recebido.includes(marca)) {
          const { done, value } = await leitor.read();
          if (done) throw new Error(`fluxo fechou antes de "${marca}"`);
          recebido += decodificador.decode(value, { stream: true });
        }
      };
      await lerAte('event: ping');
      // Sem Last-Event-ID, o primeiro sinal de vida traz o ponto de retomada.
      await lerAte(`id: ${ambiente.barramento.epoca}-0`);

      const criado = await fetch(`${base}/v1/bots`, {
        method: 'POST',
        headers: { authorization: `Bearer ${pareado.token}`, 'content-type': 'application/json' },
        body: JSON.stringify({ nome: 'Scout' }),
      });
      const botId = EsquemaBot.parse(await criado.json()).id;
      await fetch(`${base}/v1/bots/${botId}/turnos`, {
        method: 'POST',
        headers: { authorization: `Bearer ${pareado.token}`, 'content-type': 'application/json' },
        body: JSON.stringify({ texto: 'oi' }),
      });
      await lerAte('"turno_terminado"');

      const eventos = recebido
        .split('\n')
        .filter((linha) => linha.startsWith('data: {'))
        .map((linha) => EsquemaEvento.parse(JSON.parse(linha.slice(6))));
      expect(eventos.map((evento) => evento.tipo)).toEqual(['bot_salvo', 'turno_iniciado', 'texto', 'texto', 'texto', 'turno_terminado']);
      expect(recebido).toMatch(new RegExp(`id: ${ambiente.barramento.epoca}-\\d+`));

      // Revogado, o aparelho perde o fluxo no sinal de vida seguinte.
      revogar(ambiente.banco, pareado.dispositivo.id);
      let fechou = false;
      for (let i = 0; i < 50 && !fechou; i += 1) fechou = (await leitor.read()).done;
      expect(fechou).toBe(true);
    } finally {
      servidor.closeAllConnections();
      await new Promise<void>((fim) => servidor.close(() => fim()));
    }
  });
});

describe('endereço de aviso push', () => {
  it('a gravação que chega depois de o aparelho ser revogado é recusada e não tira o endereço do pareamento novo', async () => {
    const endereco = 'ExponentPushToken[atrasadoatrasadoatras]';
    const antigo = await ambiente.parearAparelho('Celular');
    // O pedido do pareamento antigo passa pela autenticação e fica esperando o corpo.
    const bytes = new TextEncoder().encode(JSON.stringify({ endereco }));
    let enviarOCorpo = (): void => {};
    const corpo = new ReadableStream<Uint8Array>({
      start(controle) {
        enviarOCorpo = () => {
          controle.enqueue(bytes);
          controle.close();
        };
      },
    });
    const atrasado = ambiente.app.request('/v1/dispositivo/aviso', {
      method: 'PUT',
      headers: { 'content-type': 'application/json', 'content-length': String(bytes.length), authorization: `Bearer ${antigo.token}` },
      body: corpo,
      duplex: 'half',
    } as RequestInit);
    await new Promise((ok) => setImmediate(ok));

    // Enquanto isso, o celular é despareado, pareia de novo e deixa o mesmo endereço.
    revogar(ambiente.banco, antigo.dispositivo.id);
    const novo = await ambiente.parearAparelho('Celular, de novo');
    expect((await ambiente.pedir('/v1/dispositivo/aviso', { metodo: 'PUT', token: novo.token, corpo: { endereco } })).status).toBe(204);

    enviarOCorpo();
    const resposta = await atrasado;
    expect(resposta.status).toBe(401);
    expect(await erroDe(resposta)).toBe('nao_autenticado');
    expect(enderecosDeAviso(ambiente.banco)).toEqual([{ dispositivoId: novo.dispositivo.id, endereco }]);
  });
});
