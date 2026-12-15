import { serve } from '@hono/node-server';
import type { AddressInfo } from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, rmSync } from 'node:fs';
import { PassThrough } from 'node:stream';
import { describe, expect, it } from 'vitest';
import { MOTOR_PADRAO, normalizarCodigoPareamento } from '@awikabot/core';
import { abrirBanco } from './banco';
import { criarBot } from './bots';
import { criarCodigo, parear } from './dispositivos';
import { Barramento } from './eventos';
import { executarIsolado, executarNoCanal } from './executor-isolado';
import { chamarGoogleNoServidor, criarAppDoGancho, executarGancho, Ganchos, TAMANHO_MAXIMO_PEDIDO_GOOGLE } from './gancho';
import { GestorIntegracaoGoogle } from './google';
import { lerEvento } from './isolamento';
import type { Motor } from './motor';
import { linhas } from './motor-isolado';

describe('executor isolado (ponte /gancho e /google/executar)', () => {
  it('recusa rodar executarIsolado fora do contêiner (UID 10001 / PID 1)', async () => {
    await expect(executarIsolado(() => () => ({ fim: Promise.resolve({ estado: 'completa', texto: '', sessao: null }), parar: () => {} }), 'gancho'))
      .rejects.toThrow(/fora do contêiner/);
  });

  it('isola o token real do host, repassa leitura e escrita Google com aprovação humana e recusa decisor ou excesso', async () => {
    const raiz = mkdtempSync(path.join(os.tmpdir(), 'awika-exec-isolado-'));
    const banco = abrirBanco(path.join(raiz, 'awikabot.db'));
    const ganchos = new Ganchos();
    const barramento = new Barramento();
    const chamadasExternas: string[] = [];

    const fetchMock: typeof fetch = async (entrada) => {
      const url = typeof entrada === 'string' ? entrada : entrada instanceof URL ? entrada.toString() : entrada.url;
      if (url === 'https://oauth2.googleapis.com/token') {
        return new Response(
          JSON.stringify({
            access_token: 'token-teste-0000',
            refresh_token: 'refresh-teste-0000',
            expires_in: 3600,
            token_type: 'Bearer',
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
      clientId: 'cid-iso',
      clientSecret: 'csec-iso',
      fetchFn: fetchMock,
      conector: {
        async executar({ operacao, destino }) {
          chamadasExternas.push(`${operacao}:${destino}`);
          return { resumo: `Executado ${operacao} (${destino})` };
        },
      },
    });

    const appGancho = criarAppDoGancho({ ganchos, aprovacoes: null, google, barramento, prazoAprovacaoGoogleMs: 5000 });
    const servidorHost = serve({ fetch: appGancho.fetch, hostname: '127.0.0.1', port: 0 });
    await new Promise<void>((pronto) => servidorHost.once('listening', pronto));
    const portaHost = (servidorHost.address() as AddressInfo).port;

    try {
      const bot = criarBot(banco, { nome: 'Bot Isolado', instrucoes: '', modelo: null, motor: MOTOR_PADRAO, esforco: null });
      const pareado = parear(banco, normalizarCodigoPareamento(criarCodigo(banco))!, 'Desktop')!;

      const inicioOauth = google.iniciarOAuth({
        servicos: [
          { servico: 'calendar', leitura: true, escrita: false },
          { servico: 'gmail', leitura: false, escrita: true },
        ],
        redirectUri: 'http://127.0.0.1:43211/cb',
      });
      if (!inicioOauth.ok) throw new Error('falha no oauth');
      const concluido = await google.concluirOAuth({ codigo: 'codigo-ok', estado: inicioOauth.dados.estado });
      expect(concluido.ok).toBe(true);
      google.atualizarPermissoesDoBot(bot.id, [
        { servico: 'calendar', leitura: true, escrita: false },
        { servico: 'gmail', leitura: false, escrita: true },
      ]);

      const tokenRealHost = ganchos.registrar({ botId: bot.id, mensagemId: 'msg-1', pasta: raiz });
      const tokenDecisorHost = ganchos.registrarDecisor(null);

      // Helper que conecta o canal stdin/stdout do executor ao servidor de gancho real no host.
      const rodarTurnoNoCanal = async (
        tokenHost: string,
        aoRodarMotor: (ganchoInterno: { porta: number; token: string }) => Promise<string>,
      ) => {
        const paraExecutor = new PassThrough();
        const doExecutor = new PassThrough();
        const framesDoExecutor: unknown[] = [];

        const criarMotorFalso = (): Motor => (pedido) => ({
          parar: () => {},
          fim: (async () => {
            if (!pedido.gancho) throw new Error('sem gancho interno');
            // O contêiner recebe apenas o token efêmero local, nunca o token real do host.
            expect(pedido.gancho.token).not.toBe(tokenHost);
            expect(pedido.gancho.porta).not.toBe(portaHost);
            const texto = await aoRodarMotor(pedido.gancho);
            return { estado: 'completa', texto, sessao: null };
          })(),
        });

        const loopExecutor = executarNoCanal({
          stdin: paraExecutor,
          stdout: doExecutor,
          criar: () => criarMotorFalso(),
          comando: 'gancho',
        });

        let textoFinal = '';
        for await (const linha of linhas(doExecutor)) {
          const evento = lerEvento(linha);
          framesDoExecutor.push(evento);
          if ('pronto' in evento) {
            paraExecutor.write(
              JSON.stringify({
                motor: MOTOR_PADRAO,
                pasta: raiz,
                texto: 'executar',
                instrucoes: '',
                modelo: null,
                esforco: null,
                sessao: null,
              }) + '\n',
            );
          } else if ('consulta' in evento) {
            let saida = '';
            await executarGancho(
              { porta: portaHost, token: tokenHost },
              { lerEntrada: () => evento.corpo, escrever: (s) => { saida = s; } },
            );
            const h = JSON.parse(saida).hookSpecificOutput;
            paraExecutor.write(
              JSON.stringify({ consulta: evento.consulta, decisao: h.permissionDecision === 'allow' ? 'allow' : 'deny', motivo: String(h.permissionDecisionReason) }) + '\n',
            );
          } else if ('google' in evento) {
            void chamarGoogleNoServidor({ porta: portaHost, token: tokenHost }, evento.corpo).then((ret) => {
              if (!paraExecutor.destroyed) {
                paraExecutor.write(JSON.stringify({ google: evento.google, status: ret.status, resposta: ret.resposta }) + '\n');
              }
            });
          } else if ('fim' in evento) {
            textoFinal = evento.fim.texto;
            break;
          }
        }
        paraExecutor.end();
        await loopExecutor;
        return { textoFinal, framesDoExecutor };
      };

      // 1. Turno de bot: recusa token errado/rota errada/corpo > 64 KiB, permite leitura e exige aprovação na escrita.
      const resBot = await rodarTurnoNoCanal(tokenRealHost, async (ganchoInterno) => {
        const tokenErrado = await fetch(`http://127.0.0.1:${ganchoInterno.porta}/google/executar`, {
          method: 'POST',
          headers: { 'content-type': 'application/json', 'x-awika-turno': 'errado' },
          body: '{}',
        });
        expect(tokenErrado.status).toBe(403);

        const rotaErrada = await fetch(`http://127.0.0.1:${ganchoInterno.porta}/outro`, {
          method: 'POST',
          headers: { 'content-type': 'application/json', 'x-awika-turno': ganchoInterno.token },
          body: '{}',
        });
        expect(rotaErrada.status).toBe(403);

        const grande = await fetch(`http://127.0.0.1:${ganchoInterno.porta}/google/executar`, {
          method: 'POST',
          headers: { 'content-type': 'application/json', 'x-awika-turno': ganchoInterno.token },
          body: 'x'.repeat(TAMANHO_MAXIMO_PEDIDO_GOOGLE + 10),
        });
        expect(grande.status).toBe(413);
        expect(await grande.json()).toEqual({ ok: false, erro: 'pedido_grande_demais' });

        // Leitura autorizada passa pelo canal isolado e nunca vaza tokens OAuth.
        const leitura = await chamarGoogleNoServidor(
          ganchoInterno,
          JSON.stringify({ servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'primary' }),
        );
        expect(leitura).toEqual({ status: 200, resposta: { ok: true, resumo: 'Executado listar_eventos (primary)' } });
        expect(JSON.stringify(leitura)).not.toContain('token-teste-0000');

        // Escrita com aprovacaoId forjado pelo contêiner ainda exige aprovação humana real no host.
        const escritaPendente = chamarGoogleNoServidor(
          ganchoInterno,
          JSON.stringify({
            servico: 'gmail',
            modo: 'escrita',
            operacao: 'enviar',
            destino: 'equipe@exemplo.test',
            resumoAcao: 'Enviar relatório',
            aprovacaoId: 'aprovforjada0001',
          }),
        );
        await new Promise((ok) => setTimeout(ok, 30));
        const pendente = google.listarAprovacoesPendentes()[0]!;
        expect(pendente.id).not.toBe('aprovforjada0001');
        expect(chamadasExternas).toEqual(['listar_eventos:primary']);

        google.decidirAprovacao(pendente.id, 'aprovar', pareado.dispositivo.id);
        const escrita = await escritaPendente;
        expect(escrita).toEqual({ status: 200, resposta: { ok: true, resumo: 'Executado enviar (equipe@exemplo.test)' } });
        return 'turno-ok';
      });
      expect(resBot.textoFinal).toBe('turno-ok');
      expect(chamadasExternas).toEqual(['listar_eventos:primary', 'enviar:equipe@exemplo.test']);

      // 2. Turno de decisor no contêiner não pode usar /google/executar.
      const resDecisor = await rodarTurnoNoCanal(tokenDecisorHost, async (ganchoInterno) => {
        const negado = await chamarGoogleNoServidor(
          ganchoInterno,
          JSON.stringify({ servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'primary' }),
        );
        expect(negado).toEqual({ status: 403, resposta: { ok: false, erro: 'decisor_sem_google' } });
        return 'decisor-negado';
      });
      expect(resDecisor.textoFinal).toBe('decisor-negado');

      google.encerrar();
    } finally {
      servidorHost.close();
      banco.close();
      rmSync(raiz, { recursive: true, force: true });
    }
  });
});
