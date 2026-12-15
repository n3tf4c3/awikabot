import { serve } from '@hono/node-server';
import type { AddressInfo } from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, rmSync } from 'node:fs';
import { PassThrough } from 'node:stream';
import { describe, expect, it } from 'vitest';
import { MOTOR_PADRAO, normalizarCodigoPareamento, SERVICOS_GOOGLE } from '@awikabot/core';
import { abrirBanco } from './banco';
import { criarBot } from './bots';
import { criarCodigo, parear } from './dispositivos';
import { Barramento } from './eventos';
import { executarNoCanal } from './executor-isolado';
import { chamarGoogleNoServidor, criarAppDoGancho, Ganchos, TAMANHO_MAXIMO_PEDIDO_GOOGLE } from './gancho';
import { GestorIntegracaoGoogle } from './google';
import { lerEvento } from './isolamento';
import { DEFINICAO_FERRAMENTA_GOOGLE_MCP, executarMcpGoogle, NOME_FERRAMENTA_GOOGLE_MCP } from './mcp-google';
import type { Motor } from './motor';
import { linhas } from './motor-isolado';

function iniciarSessaoMcp(configuracao: { porta: number; token: string } | null) {
  const entrada = new PassThrough();
  const saida = new PassThrough();
  const respostas: Record<string, unknown>[] = [];
  const aguardando: ((msg: Record<string, unknown>) => void)[] = [];
  let resto = '';
  saida.setEncoding('utf8');
  saida.on('data', (trecho: string) => {
    const partes = (resto + trecho).split('\n');
    resto = partes.pop() ?? '';
    for (const parte of partes) {
      if (!parte.trim()) continue;
      const msg = JSON.parse(parte) as Record<string, unknown>;
      const proximo = aguardando.shift();
      if (proximo) proximo(msg);
      else respostas.push(msg);
    }
  });
  const proximaResposta = (): Promise<Record<string, unknown>> => {
    const pronta = respostas.shift();
    if (pronta) return Promise.resolve(pronta);
    return new Promise((ok) => aguardando.push(ok));
  };
  const enviar = (msg: unknown) => {
    entrada.write(`${JSON.stringify(msg)}\n`);
  };
  const loop = executarMcpGoogle({ configuracao, versao: '0.1.0-teste', stdin: entrada, stdout: saida, prazoMs: 5000 });
  const encerrar = async () => {
    entrada.end();
    await loop;
  };
  return { entrada, enviar, proximaResposta, encerrar };
}

describe('servidor MCP stdio fechado para Google (mcp-google)', () => {
  it('negocia protocolo, expõe somente google_executar sem aprovacaoId e recusa entradas inválidas', async () => {
    const mcp = iniciarSessaoMcp(null);
    try {
      mcp.enviar({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2024-11-05' } });
      expect(await mcp.proximaResposta()).toEqual({
        jsonrpc: '2.0',
        id: 1,
        result: {
          protocolVersion: '2024-11-05',
          capabilities: { tools: {} },
          serverInfo: { name: 'awikabot-google', version: '0.1.0-teste' },
        },
      });

      // Notificação não produz resposta.
      mcp.enviar({ jsonrpc: '2.0', method: 'notifications/initialized' });
      mcp.enviar({ jsonrpc: '2.0', id: 2, method: 'ping' });
      expect(await mcp.proximaResposta()).toEqual({ jsonrpc: '2.0', id: 2, result: {} });

      mcp.enviar({ jsonrpc: '2.0', id: 3, method: 'tools/list' });
      const lista = await mcp.proximaResposta();
      const ferramentas = (lista.result as { tools: (typeof DEFINICAO_FERRAMENTA_GOOGLE_MCP)[] }).tools;
      expect(ferramentas).toHaveLength(1);
      expect(ferramentas[0]?.name).toBe(NOME_FERRAMENTA_GOOGLE_MCP);
      expect(ferramentas[0]?.inputSchema.properties.servico.enum).toEqual([...SERVICOS_GOOGLE]);
      expect('aprovacaoId' in ferramentas[0]!.inputSchema.properties).toBe(false);
      expect(ferramentas[0]?.inputSchema.additionalProperties).toBe(false);

      // Método desconhecido -> -32601.
      mcp.enviar({ jsonrpc: '2.0', id: 4, method: 'resources/list' });
      expect(await mcp.proximaResposta()).toMatchObject({ jsonrpc: '2.0', id: 4, error: { code: -32601 } });

      // Ferramenta desconhecida -> -32602.
      mcp.enviar({ jsonrpc: '2.0', id: 5, method: 'tools/call', params: { name: 'bash', arguments: {} } });
      expect(await mcp.proximaResposta()).toMatchObject({ jsonrpc: '2.0', id: 5, error: { code: -32602 } });

      // Tentativa de passar aprovacaoId forjado ou operação incompatível com serviço/modo -> isError: true.
      mcp.enviar({
        jsonrpc: '2.0',
        id: 6,
        method: 'tools/call',
        params: {
          name: NOME_FERRAMENTA_GOOGLE_MCP,
          arguments: {
            servico: 'gmail',
            modo: 'escrita',
            operacao: 'enviar',
            destino: 'a@exemplo.test',
            resumoAcao: 'Forjado',
            aprovacaoId: 'aprovforjada0001',
          },
        },
      });
      expect(await mcp.proximaResposta()).toEqual({
        jsonrpc: '2.0',
        id: 6,
        result: { content: [{ type: 'text', text: 'Erro: dados_invalidos' }], isError: true },
      });

      mcp.enviar({
        jsonrpc: '2.0',
        id: 7,
        method: 'tools/call',
        params: {
          name: NOME_FERRAMENTA_GOOGLE_MCP,
          arguments: { servico: 'calendar', modo: 'leitura', operacao: 'enviar', destino: 'primary' },
        },
      });
      expect(await mcp.proximaResposta()).toEqual({
        jsonrpc: '2.0',
        id: 7,
        result: { content: [{ type: 'text', text: 'Erro: dados_invalidos' }], isError: true },
      });

      // Sem configuração do gancho -> falha fechado.
      mcp.enviar({
        jsonrpc: '2.0',
        id: 8,
        method: 'tools/call',
        params: {
          name: NOME_FERRAMENTA_GOOGLE_MCP,
          arguments: { servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'primary' },
        },
      });
      expect(await mcp.proximaResposta()).toEqual({
        jsonrpc: '2.0',
        id: 8,
        result: { content: [{ type: 'text', text: 'Erro: gancho_sem_configuracao' }], isError: true },
      });

      // JSON malformado -> -32700; linha > 64 KiB -> -32600.
      mcp.entrada.write('nao-json\n');
      expect(await mcp.proximaResposta()).toMatchObject({ jsonrpc: '2.0', id: null, error: { code: -32700 } });

      mcp.entrada.write(`${'x'.repeat(TAMANHO_MAXIMO_PEDIDO_GOOGLE + 16)}\n`);
      expect(await mcp.proximaResposta()).toMatchObject({ jsonrpc: '2.0', id: null, error: { code: -32600 } });
    } finally {
      await mcp.encerrar();
    }
  });

  it('roda dentro do canal isolado do Podman (leitura, escrita aprovada pela pessoa e recusa de decisor) sem expor tokens', async () => {
    const raiz = mkdtempSync(path.join(os.tmpdir(), 'awika-mcp-google-'));
    const banco = abrirBanco(path.join(raiz, 'awikabot.db'));
    const ganchos = new Ganchos();
    const barramento = new Barramento();
    const chamadasExternas: string[] = [];

    const google = new GestorIntegracaoGoogle({
      banco,
      pastaCredenciais: path.join(raiz, 'acessos', 'google'),
      clientId: 'cid-mcp',
      fetchFn: async () =>
        new Response(
          JSON.stringify({
            access_token: 'token-teste-0000',
            refresh_token: 'refresh-teste-0000',
            expires_in: 3600,
            token_type: 'Bearer',
            scope: 'https://www.googleapis.com/auth/calendar.readonly https://www.googleapis.com/auth/gmail.send',
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        ),
      conector: {
        async executar({ operacao, destino }) {
          chamadasExternas.push(`${operacao}:${destino}`);
          return { resumo: `MCP OK ${operacao} (${destino})` };
        },
      },
    });

    const appGancho = criarAppDoGancho({ ganchos, aprovacoes: null, google, barramento, prazoAprovacaoGoogleMs: 5000 });
    const servidorHost = serve({ fetch: appGancho.fetch, hostname: '127.0.0.1', port: 0 });
    await new Promise<void>((pronto) => servidorHost.once('listening', pronto));
    const portaHost = (servidorHost.address() as AddressInfo).port;

    try {
      const bot = criarBot(banco, { nome: 'BotMcp', instrucoes: '', modelo: null, motor: MOTOR_PADRAO, esforco: null });
      const pareado = parear(banco, normalizarCodigoPareamento(criarCodigo(banco))!, 'Desktop')!;
      const inicio = google.iniciarOAuth({
        servicos: [
          { servico: 'calendar', leitura: true, escrita: false },
          { servico: 'gmail', leitura: false, escrita: true },
        ],
        redirectUri: 'http://127.0.0.1:43212/cb',
      });
      if (!inicio.ok) throw new Error(inicio.erro);
      expect((await google.concluirOAuth({ codigo: 'ok', estado: inicio.dados.estado })).ok).toBe(true);
      google.atualizarPermissoesDoBot(bot.id, [
        { servico: 'calendar', leitura: true, escrita: false },
        { servico: 'gmail', leitura: false, escrita: true },
      ]);

      const tokenHost = ganchos.registrar({ botId: bot.id, mensagemId: 'm1', pasta: raiz });
      const tokenDecisor = ganchos.registrarDecisor(null);

      const rodarNoContener = async (tokenReal: string, executar: (ganchoInterno: { porta: number; token: string }) => Promise<void>) => {
        const paraExec = new PassThrough();
        const doExec = new PassThrough();
        const motorFalso: Motor = (pedido) => ({
          parar: () => {},
          fim: (async () => {
            await executar(pedido.gancho!);
            return { estado: 'completa', texto: 'ok', sessao: null };
          })(),
        });
        const loop = executarNoCanal({ stdin: paraExec, stdout: doExec, criar: () => motorFalso, comando: 'gancho' });
        for await (const linha of linhas(doExec)) {
          const ev = lerEvento(linha);
          if ('pronto' in ev) {
            paraExec.write(
              JSON.stringify({ motor: MOTOR_PADRAO, pasta: raiz, texto: 't', instrucoes: '', modelo: null, esforco: null, sessao: null }) + '\n',
            );
          } else if ('google' in ev) {
            void chamarGoogleNoServidor({ porta: portaHost, token: tokenReal }, ev.corpo).then((ret) => {
              if (!paraExec.destroyed) paraExec.write(JSON.stringify({ google: ev.google, status: ret.status, resposta: ret.resposta }) + '\n');
            });
          } else if ('fim' in ev) {
            break;
          }
        }
        paraExec.end();
        await loop;
      };

      // 1. Bot autorizado dentro do contêiner isolado usando mcp-google.
      await rodarNoContener(tokenHost, async (ganchoInterno) => {
        const mcp = iniciarSessaoMcp(ganchoInterno);
        try {
          mcp.enviar({
            jsonrpc: '2.0',
            id: 'r1',
            method: 'tools/call',
            params: {
              name: NOME_FERRAMENTA_GOOGLE_MCP,
              arguments: { servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'primary' },
            },
          });
          const resLeitura = await mcp.proximaResposta();
          expect(resLeitura).toEqual({
            jsonrpc: '2.0',
            id: 'r1',
            result: { content: [{ type: 'text', text: 'MCP OK listar_eventos (primary)' }], isError: false },
          });
          expect(JSON.stringify(resLeitura)).not.toContain('token-teste-0000');

          // Escrita bloqueia aguardando aprovação humana; ping continua respondendo durante a espera.
          mcp.enviar({
            jsonrpc: '2.0',
            id: 'w1',
            method: 'tools/call',
            params: {
              name: NOME_FERRAMENTA_GOOGLE_MCP,
              arguments: {
                servico: 'gmail',
                modo: 'escrita',
                operacao: 'enviar',
                destino: 'equipe@exemplo.test',
                resumoAcao: 'Enviar resumo via MCP',
              },
            },
          });
          await new Promise((ok) => setTimeout(ok, 30));
          const pendente = google.listarAprovacoesPendentes()[0]!;
          expect(pendente.resumo).toBe('Enviar resumo via MCP');

          mcp.enviar({ jsonrpc: '2.0', id: 'p1', method: 'ping' });
          expect(await mcp.proximaResposta()).toEqual({ jsonrpc: '2.0', id: 'p1', result: {} });

          google.decidirAprovacao(pendente.id, 'aprovar', pareado.dispositivo.id);
          expect(await mcp.proximaResposta()).toEqual({
            jsonrpc: '2.0',
            id: 'w1',
            result: { content: [{ type: 'text', text: 'MCP OK enviar (equipe@exemplo.test)' }], isError: false },
          });
        } finally {
          await mcp.encerrar();
        }
      });
      expect(chamadasExternas).toEqual(['listar_eventos:primary', 'enviar:equipe@exemplo.test']);

      // 2. Decisor dentro do contêiner recebe erro fechado decisor_sem_google.
      await rodarNoContener(tokenDecisor, async (ganchoInterno) => {
        const mcp = iniciarSessaoMcp(ganchoInterno);
        try {
          mcp.enviar({
            jsonrpc: '2.0',
            id: 'd1',
            method: 'tools/call',
            params: {
              name: NOME_FERRAMENTA_GOOGLE_MCP,
              arguments: { servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'primary' },
            },
          });
          expect(await mcp.proximaResposta()).toEqual({
            jsonrpc: '2.0',
            id: 'd1',
            result: { content: [{ type: 'text', text: 'Erro: decisor_sem_google' }], isError: true },
          });
        } finally {
          await mcp.encerrar();
        }
      });

      google.encerrar();
    } finally {
      servidorHost.close();
      banco.close();
      rmSync(raiz, { recursive: true, force: true });
    }
  });
});
