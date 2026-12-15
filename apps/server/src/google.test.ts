import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import {
  EsquemaAprovacaoGoogle,
  EsquemaBot,
  EsquemaDesconexaoGoogle,
  EsquemaIntegracaoGoogle,
  EsquemaListaAprovacoesGoogle,
  EsquemaPermissoesGoogleDoBot,
  EsquemaRespostaInicioOAuthGoogle,
  EsquemaResultadoOperacaoGoogle,
  normalizarCodigoPareamento,
} from '@awikabot/core';
import { AcessosDosMotores } from './acessos';
import { criarApp } from './app';
import { GestorDeAprovacoes } from './aprovacoes';
import { abrirBanco, VERSAO_DO_ESQUEMA } from './banco';
import { criarBot } from './bots';
import { CATALOGO } from './catalogo';
import { criarCodigo, LimitadorDeTentativas, parear } from './dispositivos';
import { Esteira } from './esteira';
import { Barramento } from './eventos';
import { CATALOGO_SERVICOS_GOOGLE, expirarAprovacoesGoogleNaPartida, GestorIntegracaoGoogle, type ConectorGoogle, type PedidoConectorGoogle } from './google';
import { criarMotorSimulado } from './motor-simulado';
import { GestorDeTurnos } from './turnos';

const pasta = mkdtempSync(path.join(os.tmpdir(), 'awikabot-google-'));
afterAll(() => {
  rmSync(pasta, { recursive: true, force: true, maxRetries: 5 });
});

let contador = 0;

function montar(opcoes: {
  clientId?: string | null;
  clientSecret?: string | null;
  escoposNoToken?: string;
  falharRevogacao?: boolean;
  agoraInicial?: number;
  respostaConector?: (pedido: PedidoConectorGoogle) => Promise<{ resumo: string }>;
} = {}) {
  contador += 1;
  const dir = path.join(pasta, `caso-${contador}`);
  const pastaAcessos = path.join(dir, 'acessos');
  const pastaGoogle = path.join(pastaAcessos, 'google');
  const banco = abrirBanco(path.join(dir, 'awikabot.db'));
  const barramento = new Barramento();
  let relogio = opcoes.agoraInicial ?? 1_700_000_000_000;
  let chamadasExternas = 0;
  let renovacoes = 0;
  const pedidosRecebidos: PedidoConectorGoogle[] = [];

  const escoposPadrao = CATALOGO_SERVICOS_GOOGLE.flatMap((s) => [s.escopoLeitura, s.escopoEscrita]).join(' ');

  const fetchMock: typeof fetch = async (entrada, init) => {
    const url = String(entrada);
    if (url.includes('/token')) {
      const params = new URLSearchParams(String(init?.body ?? ''));
      if (params.get('grant_type') === 'refresh_token') {
        renovacoes += 1;
        return new Response(
          JSON.stringify({
            access_token: `access-token-renovado-${renovacoes}`,
            expires_in: 3600,
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        );
      }
      return new Response(
        JSON.stringify({
          access_token: 'access-token-secreto-teste-1234',
          refresh_token: 'refresh-token-secreto-teste-5678',
          expires_in: 3600,
          scope: opcoes.escoposNoToken ?? escoposPadrao,
          account_label: 'conta-teste@exemplo.invalid',
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      );
    }
    if (url.includes('/revoke')) {
      return new Response('', { status: opcoes.falharRevogacao ? 500 : 200 });
    }
    return new Response('{}', { status: 404 });
  };

  const conector: ConectorGoogle = {
    async executar(pedido) {
      chamadasExternas += 1;
      pedidosRecebidos.push(pedido);
      if (opcoes.respostaConector) return opcoes.respostaConector(pedido);
      return { resumo: `${pedido.servico}.${pedido.operacao} concluída em ${pedido.destino}.` };
    },
  };

  const google = new GestorIntegracaoGoogle({
    banco,
    pastaCredenciais: pastaGoogle,
    clientId: opcoes.clientId === undefined ? 'client-id-ficticio' : opcoes.clientId,
    clientSecret: opcoes.clientSecret === undefined ? 'client-secret-ficticio' : opcoes.clientSecret,
    endpointAutorizacao: 'https://accounts.google.com/o/oauth2/v2/auth',
    endpointToken: 'https://oauth2.googleapis.com/token',
    endpointRevogacao: 'https://oauth2.googleapis.com/revoke',
    fetchFn: fetchMock,
    conector,
    agora: () => relogio,
  });

  const acessos = new AcessosDosMotores({
    pasta: pastaAcessos,
    catalogo: CATALOGO,
    ambientes: { 'claude-code': {}, codex: {}, antigravity: {} },
    codex: { binario: process.execPath },
  });

  let esteira: Esteira | null = null;
  const turnos = new GestorDeTurnos({
    banco,
    barramento,
    aoLiberar: () => esteira?.despachar(),
    motor: criarMotorSimulado({ atrasoMs: 1 }),
    limite: 4,
    pastaDosBots: dir,
  });
  esteira = new Esteira({ banco, turnos, barramento, raiz: dir });
  const aprovacoes = new GestorDeAprovacoes({ banco, barramento });

  const app = criarApp({
    versao: '0.1.19-teste',
    banco,
    barramento,
    turnos,
    esteira,
    agenda: { agora: () => relogio, reprogramar: () => undefined },
    aprovacoes,
    limitador: new LimitadorDeTentativas(),
    acessos,
    google,
  });

  const eventos: unknown[] = [];
  barramento.assinar(undefined, (item) => {
    eventos.push(item.evento);
  });

  const aparelho = parear(banco, normalizarCodigoPareamento(criarCodigo(banco)), 'Desktop')!;
  const pedir = (caminho: string, init: { metodo?: string; corpo?: unknown; token?: string | null } = {}) => {
    const cabecalhos: Record<string, string> = {};
    const tok = init.token === undefined ? aparelho.token : init.token;
    if (tok) cabecalhos.authorization = `Bearer ${tok}`;
    if (init.corpo !== undefined) cabecalhos['content-type'] = 'application/json';
    return app.request(caminho, {
      method: init.metodo ?? 'GET',
      headers: cabecalhos,
      body: init.corpo === undefined ? undefined : JSON.stringify(init.corpo),
    });
  };

  return {
    dir,
    pastaGoogle,
    banco,
    google,
    acessos,
    app,
    eventos,
    pedir,
    avancarRelogio: (ms: number) => {
      relogio += ms;
    },
    chamadasExternas: () => chamadasExternas,
    renovacoes: () => renovacoes,
    pedidosRecebidos,
    fechar: () => {
      if (banco.isOpen) banco.close();
    },
  };
}

describe('integração com serviços do Google (plano de controle e conector isolado)', () => {
  it('conecta com PKCE, guarda tokens fora do banco/backup, respeita consentimento parcial e desconecta revogando', async () => {
    // Consentimento parcial: o usuário pediu Agenda (leitura+escrita) e Gmail (leitura),
    // mas no Google autorizou apenas calendar.readonly.
    const ctx = montar({
      escoposNoToken: 'https://www.googleapis.com/auth/calendar.readonly',
    });
    try {
      const inicial = EsquemaIntegracaoGoogle.parse(await (await ctx.pedir('/v1/integracoes/google')).json());
      expect(inicial.conectada).toBe(false);
      expect(inicial.oauthConfigurado).toBe(true);
      expect(inicial.servicosConectados).toBe(0);
      expect(inicial.servicos).toHaveLength(6);

      // Redirect fora de https / loopback é recusado.
      const redirectRuim = await ctx.pedir('/v1/integracoes/google/oauth/iniciar', {
        metodo: 'POST',
        corpo: {
          servicos: [{ servico: 'calendar', leitura: true, escrita: false }],
          redirectUri: 'http://ataque.exemplo/cb',
        },
      });
      expect(redirectRuim.status).toBe(400);

      // Início OAuth válido com PKCE S256.
      const resInicio = await ctx.pedir('/v1/integracoes/google/oauth/iniciar', {
        metodo: 'POST',
        corpo: {
          servicos: [
            { servico: 'calendar', leitura: true, escrita: true },
            { servico: 'gmail', leitura: true, escrita: false },
          ],
          redirectUri: 'http://127.0.0.1:43210/callback',
        },
      });
      expect(resInicio.status).toBe(201);
      const inicio = EsquemaRespostaInicioOAuthGoogle.parse(await resInicio.json());
      expect(inicio.urlAutorizacao).toContain('code_challenge_method=S256');
      expect(inicio.urlAutorizacao).toContain('include_granted_scopes=false');
      expect(inicio.escoposSolicitados).toHaveLength(3);

      // Conclusão OAuth: grava tokens em acessos/google/tokens.json, nunca no SQLite.
      const resConclusao = await ctx.pedir('/v1/integracoes/google/oauth/concluir', {
        metodo: 'POST',
        corpo: { codigo: 'codigo-oauth-ficticio', estado: inicio.estado },
      });
      expect(resConclusao.status).toBe(200);
      const textoConclusao = await resConclusao.text();
      expect(textoConclusao).not.toContain('access-token-secreto');
      expect(textoConclusao).not.toContain('refresh-token-secreto');
      const conectada = EsquemaIntegracaoGoogle.parse(JSON.parse(textoConclusao));
      expect(conectada.conectada).toBe(true);
      expect(conectada.servicosConectados).toBe(1);
      expect(conectada.servicos.find((s) => s.servico === 'calendar')).toMatchObject({
        leituraConcedida: true,
        escritaConcedida: false,
      });
      expect(conectada.servicos.find((s) => s.servico === 'gmail')).toMatchObject({
        leituraConcedida: false,
        escritaConcedida: false,
      });

      // Tokens moram fora do banco e bloqueiam terminal em modo local.
      const arquivoTokens = path.join(ctx.pastaGoogle, 'tokens.json');
      expect(existsSync(arquivoTokens)).toBe(true);
      expect(ctx.acessos.terminalBloqueado()).toBe(true);
      const bancoBruto = readFileSync(path.join(ctx.dir, 'awikabot.db'));
      expect(bancoBruto.includes(Buffer.from('access-token-secreto'))).toBe(false);
      expect(bancoBruto.includes(Buffer.from('refresh-token-secreto'))).toBe(false);

      // Reuso do mesmo estado OAuth é recusado.
      const reuso = await ctx.pedir('/v1/integracoes/google/oauth/concluir', {
        metodo: 'POST',
        corpo: { codigo: 'codigo-oauth-ficticio', estado: inicio.estado },
      });
      expect(reuso.status).toBe(400);

      // Bot nasce com tudo desligado; habilitamos Agenda (leitura+escrita) e Gmail (leitura).
      const agendador = criarBot(ctx.banco, { nome: 'Agendador', instrucoes: '', modelo: null });
      const padrao = EsquemaPermissoesGoogleDoBot.parse(
        await (await ctx.pedir(`/v1/bots/${agendador.id}/integracoes/google`)).json(),
      );
      expect(padrao.permissoes.every((p) => !p.leitura && !p.escrita)).toBe(true);

      await ctx.pedir(`/v1/bots/${agendador.id}/integracoes/google`, {
        metodo: 'PUT',
        corpo: {
          permissoes: [
            { servico: 'calendar', leitura: true, escrita: true },
            { servico: 'gmail', leitura: true, escrita: false },
          ],
        },
      });

      // Leitura da Agenda passa; escrita na Agenda e leitura do Gmail falham por consentimento parcial.
      const lerAgenda = await ctx.pedir(`/v1/bots/${agendador.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: { servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'primary' },
      });
      expect(lerAgenda.status).toBe(200);
      expect(EsquemaResultadoOperacaoGoogle.parse(await lerAgenda.json()).estado).toBe('executada');

      const editarAgenda = await ctx.pedir(`/v1/bots/${agendador.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: {
          servico: 'calendar',
          modo: 'escrita',
          operacao: 'editar_evento',
          destino: 'primary',
          resumoAcao: 'Mover reunião para 15h',
        },
      });
      expect(editarAgenda.status).toBe(403);
      expect(((await editarAgenda.json()) as { erro: string }).erro).toBe('escopo_google_insuficiente');

      const lerGmail = await ctx.pedir(`/v1/bots/${agendador.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: { servico: 'gmail', modo: 'leitura', operacao: 'listar', destino: 'is:unread' },
      });
      expect(lerGmail.status).toBe(403);
      expect(((await lerGmail.json()) as { erro: string }).erro).toBe('escopo_google_insuficiente');

      // Desconectar apaga tokens locais e impede qualquer uso subsequente.
      const resDesc = await ctx.pedir('/v1/integracoes/google', { metodo: 'DELETE' });
      expect(resDesc.status).toBe(200);
      expect(EsquemaDesconexaoGoogle.parse(await resDesc.json())).toMatchObject({
        desconectada: true,
        revogacaoRemota: true,
      });
      expect(existsSync(arquivoTokens)).toBe(false);

      const aposDesconectar = await ctx.pedir(`/v1/bots/${agendador.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: { servico: 'calendar', modo: 'leitura', operacao: 'listar_eventos', destino: 'primary' },
      });
      expect(aposDesconectar.status).toBe(409);
      expect(((await aposDesconectar.json()) as { erro: string }).erro).toBe('conta_desconectada');
    } finally {
      ctx.fechar();
    }
  });

  it('separa permissões por bot sem herança em delegação e exige aprovação única para ações externas', async () => {
    const ctx = montar();
    try {
      // Conecta com todos os escopos.
      const inicio = EsquemaRespostaInicioOAuthGoogle.parse(
        await (
          await ctx.pedir('/v1/integracoes/google/oauth/iniciar', {
            metodo: 'POST',
            corpo: {
              servicos: [{ servico: 'calendar', leitura: true, escrita: true }],
              redirectUri: 'http://localhost:43210/cb',
            },
          })
        ).json(),
      );
      expect(
        (
          await ctx.pedir('/v1/integracoes/google/oauth/concluir', {
            metodo: 'POST',
            corpo: { codigo: 'ok-code', estado: inicio.estado },
          })
        ).status,
      ).toBe(200);

      const agendador = criarBot(ctx.banco, { nome: 'Agendador', instrucoes: '', modelo: null });
      const executor = criarBot(ctx.banco, { nome: 'Executor', instrucoes: '', modelo: null });

      // Agendador só lê Agenda; Executor lê e escreve Agenda.
      await ctx.pedir(`/v1/bots/${agendador.id}/integracoes/google`, {
        metodo: 'PUT',
        corpo: { permissoes: [{ servico: 'calendar', leitura: true, escrita: false }] },
      });
      await ctx.pedir(`/v1/bots/${executor.id}/integracoes/google`, {
        metodo: 'PUT',
        corpo: { permissoes: [{ servico: 'calendar', leitura: true, escrita: true }] },
      });

      // Lista de bots exibe quais serviços cada bot pode usar.
      const listaBots = (await (await ctx.pedir('/v1/bots')).json()) as { bots: unknown[] };
      const bots = listaBots.bots.map((b) => EsquemaBot.parse(b));
      expect(bots.find((b) => b.id === agendador.id)?.servicosGoogle).toEqual(['calendar']);
      expect(bots.find((b) => b.id === executor.id)?.servicosGoogle).toEqual(['calendar']);

      // Agendador não pode editar evento nem ler Gmail.
      expect(
        (
          await ctx.pedir(`/v1/bots/${agendador.id}/integracoes/google/executar`, {
            metodo: 'POST',
            corpo: { servico: 'calendar', modo: 'escrita', operacao: 'editar_evento', destino: 'primary', resumoAcao: 'Alterar' },
          })
        ).status,
      ).toBe(403);
      expect(
        (
          await ctx.pedir(`/v1/bots/${agendador.id}/integracoes/google/executar`, {
            metodo: 'POST',
            corpo: { servico: 'gmail', modo: 'leitura', operacao: 'listar', destino: 'in:inbox' },
          })
        ).status,
      ).toBe(403);

      // Executor tenta ação externa sem aprovação -> gera pedido pendente (202) sem chamar o Google.
      const antesChamadas = ctx.chamadasExternas();
      const pedirEscrita = await ctx.pedir(`/v1/bots/${executor.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: {
          servico: 'calendar',
          modo: 'escrita',
          operacao: 'editar_evento',
          destino: 'evento-42',
          resumoAcao: 'Alterar horário do evento 42 para 16h',
        },
      });
      expect(pedirEscrita.status).toBe(202);
      const pendente = EsquemaResultadoOperacaoGoogle.parse(await pedirEscrita.json());
      expect(pendente.estado).toBe('aguardando_aprovacao');
      const aprovacaoId = pendente.aprovacao!.id;
      expect(ctx.chamadasExternas()).toBe(antesChamadas);

      // Lista pendentes e aprova pelo aparelho pareado.
      const listaAprov = EsquemaListaAprovacoesGoogle.parse(
        await (await ctx.pedir('/v1/integracoes/google/aprovacoes')).json(),
      );
      expect(listaAprov.aprovacoes.map((a) => a.id)).toEqual([aprovacaoId]);

      const decidir = await ctx.pedir(`/v1/integracoes/google/aprovacoes/${aprovacaoId}`, {
        metodo: 'POST',
        corpo: { decisao: 'aprovar' },
      });
      expect(decidir.status).toBe(200);
      expect(EsquemaAprovacaoGoogle.parse(await decidir.json()).estado).toBe('aprovada');
      expect(ctx.eventos).toContainEqual(expect.objectContaining({ tipo: 'google_aprovacao_pedida', aprovacao: expect.objectContaining({ id: aprovacaoId }) }));
      expect(ctx.eventos).toContainEqual(expect.objectContaining({ tipo: 'google_aprovacao_resolvida', aprovacao: expect.objectContaining({ id: aprovacaoId, estado: 'aprovada' }) }));

      // Outro bot (mesmo recebendo o id) e destino trocado não podem usar a aprovação do Executor.
      const outroBot = await ctx.pedir(`/v1/bots/${agendador.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: {
          servico: 'calendar',
          modo: 'escrita',
          operacao: 'editar_evento',
          destino: 'evento-42',
          aprovacaoId,
        },
      });
      expect(outroBot.status).toBe(403);
      const trocaDestino = await ctx.pedir(`/v1/bots/${executor.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: {
          servico: 'calendar',
          modo: 'escrita',
          operacao: 'editar_evento',
          destino: 'evento-99',
          aprovacaoId,
        },
      });
      expect(trocaDestino.status).toBe(403);
      expect(ctx.chamadasExternas()).toBe(antesChamadas);

      // Executor executa com a aprovação exata -> sucesso (1 chamada externa).
      const executou = await ctx.pedir(`/v1/bots/${executor.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: {
          servico: 'calendar',
          modo: 'escrita',
          operacao: 'editar_evento',
          destino: 'evento-42',
          aprovacaoId,
        },
      });
      expect(executou.status).toBe(200);
      expect(ctx.chamadasExternas()).toBe(antesChamadas + 1);

      // Reuso da mesma aprovação única é bloqueado.
      const repetir = await ctx.pedir(`/v1/bots/${executor.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: {
          servico: 'calendar',
          modo: 'escrita',
          operacao: 'editar_evento',
          destino: 'evento-42',
          aprovacaoId,
        },
      });
      expect(repetir.status).toBe(403);
      expect(ctx.chamadasExternas()).toBe(antesChamadas + 1);

      // Negação explícita impede execução e não pode ser revertida.
      const pedirNegar = EsquemaResultadoOperacaoGoogle.parse(
        await (
          await ctx.pedir(`/v1/bots/${executor.id}/integracoes/google/executar`, {
            metodo: 'POST',
            corpo: {
              servico: 'calendar',
              modo: 'escrita',
              operacao: 'criar_evento',
              destino: 'primary',
              resumoAcao: 'Criar evento de teste',
            },
          })
        ).json(),
      );
      const negado = await ctx.pedir(`/v1/integracoes/google/aprovacoes/${pedirNegar.aprovacao!.id}`, {
        metodo: 'POST',
        corpo: { decisao: 'negar' },
      });
      expect(negado.status).toBe(200);
      expect(EsquemaAprovacaoGoogle.parse(await negado.json()).estado).toBe('negada');
      expect(
        (
          await ctx.pedir(`/v1/bots/${executor.id}/integracoes/google/executar`, {
            metodo: 'POST',
            corpo: {
              servico: 'calendar',
              modo: 'escrita',
              operacao: 'criar_evento',
              destino: 'primary',
              aprovacaoId: pedirNegar.aprovacao!.id,
            },
          })
        ).status,
      ).toBe(403);
    } finally {
      ctx.fechar();
    }
  });

  it('renova token vencido, bloqueia vazamento de token na resposta e trata restauração sem tokens e falha remota no revoke', async () => {
    let vazar = false;
    const ctx = montar({
      falharRevogacao: true,
      respostaConector: async (pedido) => ({
        resumo: vazar ? `erro com ${pedido.accessToken}` : 'ok-limpo',
      }),
    });
    try {
      const inicio = EsquemaRespostaInicioOAuthGoogle.parse(
        await (
          await ctx.pedir('/v1/integracoes/google/oauth/iniciar', {
            metodo: 'POST',
            corpo: { servicos: [{ servico: 'drive', leitura: true, escrita: true }], redirectUri: 'http://127.0.0.1:9000/cb' },
          })
        ).json(),
      );
      await ctx.pedir('/v1/integracoes/google/oauth/concluir', {
        metodo: 'POST',
        corpo: { codigo: 'code-1', estado: inicio.estado },
      });

      const bot = criarBot(ctx.banco, { nome: 'DriveBot', instrucoes: '', modelo: null });
      await ctx.pedir(`/v1/bots/${bot.id}/integracoes/google`, {
        metodo: 'PUT',
        corpo: { permissoes: [{ servico: 'drive', leitura: true, escrita: true }] },
      });

      // Avança 2 horas -> força renovação automática via refresh_token.
      ctx.avancarRelogio(2 * 60 * 60_000);
      const resRenovado = await ctx.pedir(`/v1/bots/${bot.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: { servico: 'drive', modo: 'leitura', operacao: 'listar', destino: 'root' },
      });
      expect(resRenovado.status).toBe(200);
      expect(ctx.renovacoes()).toBe(1);

      // Se o provedor ecoar o accessToken na resposta, o servidor bloqueia.
      vazar = true;
      const vazou = await ctx.pedir(`/v1/bots/${bot.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: { servico: 'drive', modo: 'leitura', operacao: 'listar', destino: 'root' },
      });
      expect(vazou.status).toBe(502);
      expect(await vazou.text()).not.toContain('access-token-renovado');
      vazar = false;

      // Cria aprovação pendente e desconecta com endpoint remoto fora do ar -> ainda desconecta localmente e expira a aprovação.
      const pendente = await ctx.pedir(`/v1/bots/${bot.id}/integracoes/google/executar`, {
        metodo: 'POST',
        corpo: { servico: 'drive', modo: 'escrita', operacao: 'compartilhar', destino: 'arq-1', resumoAcao: 'Compartilhar arq-1' },
      });
      expect(pendente.status).toBe(202);

      const desc = EsquemaDesconexaoGoogle.parse(
        await (await ctx.pedir('/v1/integracoes/google', { metodo: 'DELETE' })).json(),
      );
      expect(desc).toEqual({ desconectada: true, revogacaoRemota: false, aprovacoesExpiradas: 1 });
      expect(ctx.eventos).toContainEqual(expect.objectContaining({ tipo: 'google_aprovacao_resolvida', aprovacao: expect.objectContaining({ estado: 'expirada' }) }));

      // Simula restauração de backup (banco diz conectada=1, mas acessos/google/tokens.json não veio no backup).
      ctx.banco
        .prepare("UPDATE integracao_google SET conectada = 1, escopos_concedidos = '[\"https://www.googleapis.com/auth/drive.readonly\"]' WHERE id = 1")
        .run();
      const estadoPosRestore = EsquemaIntegracaoGoogle.parse(await (await ctx.pedir('/v1/integracoes/google')).json());
      expect(estadoPosRestore.conectada).toBe(false);
      expect(
        (
          await ctx.pedir(`/v1/bots/${bot.id}/integracoes/google/executar`, {
            metodo: 'POST',
            corpo: { servico: 'drive', modo: 'leitura', operacao: 'listar', destino: 'root' },
          })
        ).status,
      ).toBe(409);
    } finally {
      ctx.fechar();
    }
  });

  it('migra um banco da versão 17 para a versão atual criando as tabelas do Google sem perder dados', () => {
    const arquivo = path.join(pasta, 'migracao-17-18.db');
    const antigo = abrirBanco(arquivo, 17);
    antigo
      .prepare("INSERT INTO bots (id, nome, instrucoes, motor, criado_em, atualizado_em) VALUES ('botantigo0000001', 'Antigo', '', 'claude-code', 1, 1)")
      .run();
    antigo.close();

    const migrado = abrirBanco(arquivo);
    try {
      expect((migrado.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA);
      expect(migrado.prepare('SELECT nome FROM bots WHERE id = ?').get('botantigo0000001')).toEqual({ nome: 'Antigo' });
      expect(migrado.prepare('SELECT COUNT(*) AS n FROM integracao_google').get()).toEqual({ n: 0 });
    } finally {
      migrado.close();
    }
  });

  it('conector padrão executa todas as leituras e escritas tipadas nos 6 serviços com validação estrita', async () => {
    const banco = abrirBanco(':memory:');
    const dados = mkdtempSync(path.join(pasta, 'conector-padrao-'));
    const chamadas: { metodo: string; url: string; auth: string | null; redirect: string | undefined; corpo: unknown }[] = [];
    let retornarGrande = false;

    const fetchMock: typeof fetch = async (input, init) => {
      const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url;
      if (url === 'https://oauth2.googleapis.com/token') {
        const escopos = [
          'https://www.googleapis.com/auth/gmail.readonly',
          'https://www.googleapis.com/auth/gmail.send',
          'https://www.googleapis.com/auth/calendar.readonly',
          'https://www.googleapis.com/auth/calendar.events',
          'https://www.googleapis.com/auth/drive.readonly',
          'https://www.googleapis.com/auth/drive.file',
          'https://www.googleapis.com/auth/documents.readonly',
          'https://www.googleapis.com/auth/documents',
          'https://www.googleapis.com/auth/presentations.readonly',
          'https://www.googleapis.com/auth/presentations',
          'https://www.googleapis.com/auth/spreadsheets.readonly',
          'https://www.googleapis.com/auth/spreadsheets',
        ].join(' ');
        return new Response(
          JSON.stringify({ access_token: 'token-teste-0000', refresh_token: 'refresh-teste-0000', expires_in: 3600, scope: escopos }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        );
      }
      const headers = new Headers(init?.headers);
      const corpo = typeof init?.body === 'string' ? JSON.parse(init.body) : undefined;
      chamadas.push({
        metodo: init?.method ?? 'GET',
        url,
        auth: headers.get('authorization'),
        redirect: init?.redirect,
        corpo,
      });
      if (retornarGrande) {
        return new Response('x'.repeat(70_000), { status: 200, headers: { 'Content-Type': 'application/json' } });
      }
      if (url.includes('/calendar/v3/') && (init?.method ?? 'GET') === 'GET') {
        return new Response(JSON.stringify({ items: [{ id: 'ev1' }, { id: 'ev2' }] }), { status: 200 });
      }
      if (url.includes('/gmail/v1/users/me/messages?')) {
        return new Response(JSON.stringify({ messages: [{ id: 'm1' }] }), { status: 200 });
      }
      if (url.includes('/drive/v3/files?')) {
        return new Response(JSON.stringify({ files: [{ id: 'f1' }, { id: 'f2' }, { id: 'f3' }] }), { status: 200 });
      }
      if (url.includes('/docs.googleapis.com/v1/documents/') && (init?.method ?? 'GET') === 'GET') {
        return new Response(JSON.stringify({ title: 'Ata Semanal' }), { status: 200 });
      }
      if (url.includes('/slides.googleapis.com/v1/presentations/') && (init?.method ?? 'GET') === 'GET') {
        return new Response(JSON.stringify({ title: 'Resumo Q4' }), { status: 200 });
      }
      if (url.includes('/sheets.googleapis.com/v4/spreadsheets/') && (init?.method ?? 'GET') === 'GET') {
        return new Response(JSON.stringify({ properties: { title: 'Orçamento' } }), { status: 200 });
      }
      return new Response(JSON.stringify({ ok: true }), { status: 200 });
    };

    try {
      const gestor = new GestorIntegracaoGoogle({
        banco,
        pastaCredenciais: dados,
        clientId: 'cliente-padrao',
        fetchFn: fetchMock,
      });
      const inicio = gestor.iniciarOAuth({
        servicos: [
          { servico: 'gmail', leitura: true, escrita: true },
          { servico: 'calendar', leitura: true, escrita: true },
          { servico: 'drive', leitura: true, escrita: true },
          { servico: 'docs', leitura: true, escrita: true },
          { servico: 'slides', leitura: true, escrita: true },
          { servico: 'sheets', leitura: true, escrita: true },
        ],
        redirectUri: 'http://127.0.0.1:43210/cb',
      });
      if (!inicio.ok) throw new Error(inicio.erro);
      const concluido = await gestor.concluirOAuth({ codigo: 'cod-ok', estado: inicio.dados.estado });
      expect(concluido.ok).toBe(true);

      const bot = criarBot(banco, { nome: 'Conector', instrucoes: '', modelo: null });
      const codParear = normalizarCodigoPareamento(criarCodigo(banco))!;
      const pareado = parear(banco, codParear, 'Aparelho conector');
      if (!pareado) throw new Error('falha ao parear');
      const dispositivoId = pareado.dispositivo.id;
      gestor.atualizarPermissoesDoBot(bot.id, [
        { servico: 'gmail', leitura: true, escrita: true },
        { servico: 'calendar', leitura: true, escrita: true },
        { servico: 'drive', leitura: true, escrita: true },
        { servico: 'docs', leitura: true, escrita: true },
        { servico: 'slides', leitura: true, escrita: true },
        { servico: 'sheets', leitura: true, escrita: true },
      ]);

      // 1. Todas as 6 operações de leitura.
      const leituras = [
        { servico: 'gmail' as const, operacao: 'listar', destino: 'is:unread', trecho: '1 mensagem(ns)' },
        { servico: 'calendar' as const, operacao: 'listar_eventos', destino: 'primary', trecho: '2 evento(s)' },
        { servico: 'drive' as const, operacao: 'listar', destino: 'root', trecho: '3 arquivo(s)' },
        { servico: 'docs' as const, operacao: 'ler', destino: 'doc_123', trecho: 'Ata Semanal' },
        { servico: 'slides' as const, operacao: 'ler', destino: 'pres_123', trecho: 'Resumo Q4' },
        { servico: 'sheets' as const, operacao: 'ler', destino: 'plan_123', trecho: 'Orçamento' },
      ];
      for (const l of leituras) {
        const res = await gestor.executarOperacao(bot.id, { servico: l.servico, modo: 'leitura', operacao: l.operacao, destino: l.destino });
        expect(res.ok).toBe(true);
        if (res.ok) expect(res.resultado.resumo).toContain(l.trecho);
      }

      // 2. Todas as 7 operações de escrita (cada uma atrás de aprovação única).
      const aprovarEExecutar = async (
        servico: 'gmail' | 'calendar' | 'drive' | 'docs' | 'slides' | 'sheets',
        operacao: string,
        destino: string,
        parametros: { chave: string; valor: string }[],
      ) => {
        const ped = await gestor.executarOperacao(bot.id, {
          servico,
          modo: 'escrita',
          operacao,
          destino,
          resumoAcao: `Executar ${servico}.${operacao}`,
          parametros,
        });
        expect(ped.ok).toBe(true);
        if (!ped.ok || !ped.resultado.aprovacao) throw new Error('esperava aprovação');
        const dec = gestor.decidirAprovacao(ped.resultado.aprovacao.id, 'aprovar', dispositivoId);
        expect(typeof dec === 'object' && dec.estado).toBe('aprovada');
        return gestor.executarOperacao(bot.id, {
          servico,
          modo: 'escrita',
          operacao,
          destino,
          aprovacaoId: ped.resultado.aprovacao.id,
          parametros,
        });
      };

      const rGmail = await aprovarEExecutar('gmail', 'enviar', 'equipe@exemplo.test', [
        { chave: 'assunto', valor: 'Relatório semanal' },
        { chave: 'corpo', valor: 'Tudo concluído.' },
      ]);
      expect(rGmail.ok && rGmail.resultado.resumo).toBe('Gmail: mensagem enviada para equipe@exemplo.test.');
      const chamadaGmail = chamadas.at(-1)!;
      expect(chamadaGmail.metodo).toBe('POST');
      expect(chamadaGmail.url).toBe('https://gmail.googleapis.com/gmail/v1/users/me/messages/send');
      const mime = Buffer.from((chamadaGmail.corpo as { raw: string }).raw, 'base64url').toString('utf8');
      expect(mime).toContain('To: equipe@exemplo.test\r\n');
      expect(mime).toContain('Tudo concluído.');

      const rCriarEv = await aprovarEExecutar('calendar', 'criar_evento', 'primary', [
        { chave: 'titulo', valor: 'Revisão' },
        { chave: 'inicio', valor: '2026-12-15T14:00:00Z' },
        { chave: 'fim', valor: '2026-12-15T15:00:00Z' },
        { chave: 'descricao', valor: 'Alinhamento' },
      ]);
      expect(rCriarEv.ok && rCriarEv.resultado.resumo).toContain('Revisão');
      expect(chamadas.at(-1)?.metodo).toBe('POST');

      const rEditarEv = await aprovarEExecutar('calendar', 'editar_evento', 'primary', [
        { chave: 'eventoId', valor: 'ev-99' },
        { chave: 'inicio', valor: '2026-12-16' },
      ]);
      expect(rEditarEv.ok && rEditarEv.resultado.resumo).toBe('Google Agenda: evento atualizado.');
      expect(chamadas.at(-1)?.metodo).toBe('PATCH');
      expect(chamadas.at(-1)?.url).toContain('/events/ev-99');

      const rDrive = await aprovarEExecutar('drive', 'compartilhar', 'arq_42', [
        { chave: 'email', valor: 'revisor@exemplo.test' },
        { chave: 'papel', valor: 'reader' },
      ]);
      expect(rDrive.ok && rDrive.resultado.resumo).toBe('Google Drive: permissão (reader) concedida a revisor@exemplo.test.');

      const rDocs = await aprovarEExecutar('docs', 'editar', 'doc_123', [{ chave: 'texto', valor: 'Nova seção.' }]);
      expect(rDocs.ok && rDocs.resultado.resumo).toBe('Google Docs: trecho inserido no documento.');
      expect(chamadas.at(-1)?.url).toContain(':batchUpdate');

      const rSlides = await aprovarEExecutar('slides', 'editar', 'pres_123', [
        { chave: 'objetoId', valor: 'caixa_1' },
        { chave: 'texto', valor: 'Slide final' },
      ]);
      expect(rSlides.ok && rSlides.resultado.resumo).toBe('Google Slides: texto inserido na apresentação.');

      const rSheets = await aprovarEExecutar('sheets', 'editar', 'plan_123', [
        { chave: 'faixa', valor: 'Resumo!A1:B2' },
        { chave: 'valores', valor: '[["Item",10],["Total",20]]' },
      ]);
      expect(rSheets.ok && rSheets.resultado.resumo).toBe('Google Sheets: faixa "Resumo!A1:B2" atualizada (2 linha(s)).');
      expect(chamadas.at(-1)?.metodo).toBe('PUT');

      // Todas as chamadas usaram Bearer e redirect: 'error'.
      expect(chamadas.every((c) => c.auth === 'Bearer token-teste-0000' && c.redirect === 'error')).toBe(true);

      // 3. Recusas de segurança: CRLF no assunto, papel owner no Drive, path traversal e resposta grande.
      const totalAntesRecusas = chamadas.length;
      const crlf = await aprovarEExecutar('gmail', 'enviar', 'equipe@exemplo.test', [
        { chave: 'assunto', valor: 'Oi\r\nBcc: invasor@exemplo.test' },
        { chave: 'corpo', valor: 'corpo' },
      ]);
      expect(crlf).toEqual({ ok: false, erro: 'operacao_invalida' });

      const ownerDrive = await aprovarEExecutar('drive', 'compartilhar', 'arq_42', [
        { chave: 'email', valor: 'alguem@exemplo.test' },
        { chave: 'papel', valor: 'owner' },
      ]);
      expect(ownerDrive).toEqual({ ok: false, erro: 'operacao_invalida' });

      const traversal = await gestor.executarOperacao(bot.id, {
        servico: 'docs',
        modo: 'leitura',
        operacao: 'ler',
        destino: '../segredo',
      });
      expect(traversal).toEqual({ ok: false, erro: 'operacao_invalida' });
      expect(chamadas.length).toBe(totalAntesRecusas);

      retornarGrande = true;
      const grande = await gestor.executarOperacao(bot.id, {
        servico: 'drive',
        modo: 'leitura',
        operacao: 'listar',
        destino: 'root',
      });
      expect(grande).toEqual({ ok: false, erro: 'provedor_indisponivel' });
    } finally {
      banco.close();
    }
  });

  it('na partida do servidor, expira aprovações Google pendentes e aprovadas não consumidas sem tocar nas demais', async () => {
    const dir = mkdtempSync(path.join(pasta, 'partida-'));
    const banco = abrirBanco(path.join(dir, 'awikabot.db'));
    try {
      const bot = criarBot(banco, { nome: 'BotPartida', instrucoes: '', modelo: null });
      const pareado = parear(banco, normalizarCodigoPareamento(criarCodigo(banco))!, 'Desktop')!;
      let chamadas = 0;
      const gestor = new GestorIntegracaoGoogle({
        banco,
        pastaCredenciais: path.join(dir, 'acessos', 'google'),
        clientId: 'cid-partida',
        fetchFn: async () =>
          new Response(
            JSON.stringify({
              access_token: 'token-teste-0000',
              refresh_token: 'refresh-teste-0000',
              expires_in: 3600,
              token_type: 'Bearer',
              scope: 'https://www.googleapis.com/auth/gmail.send',
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        conector: {
          async executar() {
            chamadas += 1;
            return { resumo: 'OK' };
          },
        },
      });
      const inicio = gestor.iniciarOAuth({
        servicos: [{ servico: 'gmail', leitura: false, escrita: true }],
        redirectUri: 'http://127.0.0.1:43210/cb',
      });
      if (!inicio.ok) throw new Error(inicio.erro);
      expect((await gestor.concluirOAuth({ codigo: 'ok', estado: inicio.dados.estado })).ok).toBe(true);
      gestor.atualizarPermissoesDoBot(bot.id, [{ servico: 'gmail', leitura: false, escrita: true }]);

      const p1 = await gestor.executarOperacao(bot.id, {
        servico: 'gmail',
        modo: 'escrita',
        operacao: 'enviar',
        destino: 'um@exemplo.test',
        resumoAcao: 'Pendente antes da queda',
      });
      const p2 = await gestor.executarOperacao(bot.id, {
        servico: 'gmail',
        modo: 'escrita',
        operacao: 'enviar',
        destino: 'dois@exemplo.test',
        resumoAcao: 'Aprovada não consumida antes da queda',
      });
      const p3 = await gestor.executarOperacao(bot.id, {
        servico: 'gmail',
        modo: 'escrita',
        operacao: 'enviar',
        destino: 'tres@exemplo.test',
        resumoAcao: 'Negada antes da queda',
      });
      if (!p1.ok || !p2.ok || !p3.ok) throw new Error('falha ao criar aprovações');
      const idPendente = p1.resultado.aprovacao!.id;
      const idAprovada = p2.resultado.aprovacao!.id;
      const idNegada = p3.resultado.aprovacao!.id;

      expect(gestor.decidirAprovacao(idAprovada, 'aprovar', pareado.dispositivo.id)).toMatchObject({ estado: 'aprovada' });
      expect(gestor.decidirAprovacao(idNegada, 'negar', pareado.dispositivo.id)).toMatchObject({ estado: 'negada' });

      // Simula reinício do servidor: pendente e aprovada não consumida viram expirada; negada permanece negada.
      expect(expirarAprovacoesGoogleNaPartida(banco)).toBe(2);
      expect(gestor.listarAprovacoesPendentes()).toHaveLength(0);

      const estados = new Map(
        (banco.prepare('SELECT id, estado FROM google_aprovacoes').all() as unknown as { id: string; estado: string }[]).map((r) => [r.id, r.estado]),
      );
      expect(estados.get(idPendente)).toBe('expirada');
      expect(estados.get(idAprovada)).toBe('expirada');
      expect(estados.get(idNegada)).toBe('negada');

      // Reaproveitar aprovação pré-queda é recusado sem chamar o conector.
      const reuso = await gestor.executarOperacao(bot.id, {
        servico: 'gmail',
        modo: 'escrita',
        operacao: 'enviar',
        destino: 'dois@exemplo.test',
        aprovacaoId: idAprovada,
      });
      expect(reuso).toEqual({ ok: false, erro: 'aprovacao_invalida' });
      expect(chamadas).toBe(0);
    } finally {
      banco.close();
    }
  });
});
