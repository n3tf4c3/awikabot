// O fluxo F8 pelo servidor: a tarefa que sai do Backlog, roda como um turno e termina numa coluna.
// O motor é dirigido pelo teste: cada turno fala e termina quando o teste manda, sem espera pelo relógio.
import os from 'node:os';
import path from 'node:path';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { afterAll, afterEach, describe, expect, it } from 'vitest';
import {
  EsquemaAmbiente,
  EsquemaBot,
  EsquemaErro,
  EsquemaEsteira,
  EsquemaEvento,
  EsquemaListaAprovacoes,
  EsquemaListaBots,
  EsquemaListaMensagens,
  EsquemaListaPassagens,
  EsquemaListaPendencias,
  EsquemaRespostaPareamento,
  EsquemaTarefa,
  EsquemaTemplate,
  GASTO_ZERADO,
  type Bot,
  type Evento,
  type Tarefa,
  type Template,
} from '@awikabot/core';
import { AcessosDosMotores } from './acessos';
import { pastaDoAmbiente } from './ambientes';
import { criarApp } from './app';
import { GestorDeAprovacoes } from './aprovacoes';
import { abrirBanco, type Banco } from './banco';
import { gravarSessaoMotor, obterBot } from './bots';
import { CATALOGO, MOTOR_ANTIGRAVITY, MOTOR_CODEX } from './catalogo';
import { LIMITES_DA_DECISAO, type Decisor, type Pergunta } from './decisao';
import { criarCodigo, LimitadorDeTentativas } from './dispositivos';
import { Esteira } from './esteira';
import { Barramento } from './eventos';
import { criarAppDoGancho, Ganchos, type RespostaDoGancho } from './gancho';
import { criarJuiz, INSTRUCOES_DO_JUIZ, INSTRUCOES_DO_REVISOR_COM_LEITURA } from './juiz';
import { comAcesso } from './motor';
import { criarMotorDirigido, type TurnoDirigido } from './motor-dirigido';
import { NOTAS_SEM_DECISAO, NOTAS_SEM_DECISAO_BOT } from './revisao';
import { AVISO_DE_NOVA_TENTATIVA, AVISO_DE_REVISAO, marcarRevisoesInterrompidas, moverTarefa, obterTarefa } from './tarefas';
import { obterTemplate } from './templates';
import { GestorDeTurnos } from './turnos';

const raiz = mkdtempSync(path.join(os.tmpdir(), 'awikabot-esteira-'));
const bancos: Banco[] = [];
/** O que cada servidor montado no teste confere ao fim dele. */
const conferencias: (() => void)[] = [];
afterEach(() => {
  for (const conferir of conferencias.splice(0)) conferir();
});
afterAll(() => {
  for (const banco of bancos) if (banco.isOpen) banco.close();
  rmSync(raiz, { recursive: true, force: true });
});

const esperar = async (condicao: () => boolean, limiteMs = 3000): Promise<void> => {
  const fim = Date.now() + limiteMs;
  while (!condicao() && Date.now() < fim) await new Promise((ok) => setTimeout(ok, 2));
  expect(condicao()).toBe(true);
};
const pausa = (ms: number): Promise<void> => new Promise((ok) => setTimeout(ok, ms));

/**
 * O servidor por dentro, como o `main.ts` o monta: o gestor de turnos chama a esteira quando um
 * turno termina. `banco` serve à partida seguinte de um mesmo banco, e `juiz` é quem revisa as
 * entregas; sem ele, o servidor não tem juiz. Com `juizDoMotor`, o juiz é o de verdade (`criarJuiz`)
 * rodando no motor dirigido: o turno dele aparece entre os do motor, e o teste o termina com a
 * resposta e o gasto. `relogio` é o relógio com que o servidor mede a duração dos turnos.
 * `aoPararNaPessoa` recebe a tarefa cuja revisão parou na pessoa, como o aviso push a recebe no
 * `main.ts`, e `agora` é o relógio de parede com que a esteira marca quando parou.
 */
async function montar(
  opcoes: {
    limite?: number;
    esperaMs?: number;
    banco?: Banco;
    sessaoAoParar?: string;
    juiz?: Decisor;
    juizDoMotor?: boolean;
    comBotRevisor?: boolean;
    acessos?: AcessosDosMotores;
    motoresEmProva?: string[];
    relogio?: () => number;
    aoPararNaPessoa?: (tarefa: Tarefa) => void;
    agora?: () => number;
  } = {},
) {
  const banco = opcoes.banco ?? abrirBanco(':memory:');
  if (!bancos.includes(banco)) bancos.push(banco);
  const barramento = new Barramento();
  const aprovacoes = new GestorDeAprovacoes({ banco, barramento, esperaMs: opcoes.esperaMs });
  const ganchos = new Ganchos();
  const gancho = criarAppDoGancho({ ganchos, aprovacoes });
  const dirigido = criarMotorDirigido({ sessaoAoParar: opcoes.sessaoAoParar });
  const motor = opcoes.acessos ? comAcesso(dirigido.motor, (id, acesso) => opcoes.acessos!.ajusteDoTurno(id, acesso)) : dirigido.motor;
  let esteira: Esteira | null = null;
  const turnos = new GestorDeTurnos({
    banco,
    barramento,
    motor,
    limite: opcoes.limite ?? 4,
    pastaDosBots: raiz,
    aprovacoes: { ganchos, aprovacoes, comando: 'o motor dirigido não executa o gancho', porta: 0 },
    aoLiberar: () => esteira?.despachar(),
    relogio: opcoes.relogio,
  });
  const pastaDoDecisor = path.join(raiz, 'decisor');
  const ganchoDoDecisor = { ganchos, comando: 'o motor dirigido não executa o gancho', porta: 0 };
  const juiz = opcoes.juizDoMotor
    ? criarJuiz({
        motor,
        motorId: 'claude-code',
        modelo: null,
        esforco: null,
        pasta: pastaDoDecisor,
        gancho: null,
        // Como o `main.ts` liga: o juiz diz o que o turno gastou, e a esteira sabe de que tarefa é.
        aoUso: (pergunta, uso) => esteira?.anotarUsoDoJuiz(pergunta, uso),
      })
    : opcoes.juiz;
  const criarBotRevisor = opcoes.comBotRevisor
    ? (pedido: Parameters<NonNullable<ConstructorParameters<typeof Esteira>[0]['criarBotRevisor']>>[0]) =>
        criarJuiz({
          id: `bot:${pedido.bot.id}`,
          motor,
          motorId: pedido.bot.motor,
          acesso: pedido.bot.acesso,
          modelo: pedido.bot.modelo,
          esforco: pedido.bot.esforco,
          pasta: pedido.pasta,
          instrucoes: pedido.instrucoes,
          permitirLeitura: pedido.permitirLeitura,
          gancho: ganchoDoDecisor,
          aoUso: pedido.aoUso,
        })
    : null;
  esteira = new Esteira({
    banco,
    turnos,
    barramento,
    raiz,
    pastaDoDecisor,
    juiz,
    criarBotRevisor,
    relogio: opcoes.relogio,
    aoPararNaPessoa: opcoes.aoPararNaPessoa,
    agora: opcoes.agora,
  });
  const app = criarApp({
    versao: '9.9.9-teste',
    banco,
    barramento,
    turnos,
    esteira,
    agenda: { agora: Date.now, reprogramar: () => undefined },
    aprovacoes,
    limitador: new LimitadorDeTentativas(),
    acessos: opcoes.acessos,
    motoresEmProva: opcoes.motoresEmProva,
  });

  // Os eventos como saem do barramento, sem passar pelo esquema: um campo a mais apareceria aqui.
  const eventos: Evento[] = [];
  barramento.assinar(undefined, (item) => eventos.push(item.evento));
  conferencias.push(() => {
    // Todo evento é do contrato, sem nada além dele, e nenhum leva a sessão do motor.
    for (const evento of eventos) expect(EsquemaEvento.parse(evento)).toEqual(evento);
    expect(JSON.stringify(eventos)).not.toMatch(/sess[aã]o/i);
  });

  const semToken = await app.request('/v1/parear', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ codigo: criarCodigo(banco), nome: 'Teste' }),
  });
  const { token } = EsquemaRespostaPareamento.parse(await semToken.json());
  const pedir = (caminho: string, opcoesPedido: { metodo?: string; corpo?: unknown } = {}) =>
    app.request(caminho, {
      method: opcoesPedido.metodo ?? (opcoesPedido.corpo === undefined ? 'GET' : 'POST'),
      headers: { authorization: `Bearer ${token}`, ...(opcoesPedido.corpo === undefined ? {} : { 'content-type': 'application/json' }) },
      body: opcoesPedido.corpo === undefined ? undefined : JSON.stringify(opcoesPedido.corpo),
    });
  const erroDe = async (resposta: Response): Promise<[number, string]> => [resposta.status, EsquemaErro.parse(await resposta.json()).erro];

  const criarBot = async (nome = 'Scout', instrucoes = ''): Promise<Bot> =>
    EsquemaBot.parse(await (await pedir('/v1/bots', { corpo: { nome, instrucoes } })).json());
  const criarAmbiente = async (nome = 'Site'): Promise<string> =>
    EsquemaAmbiente.parse(await (await pedir('/v1/ambientes', { corpo: { nome } })).json()).id;
  const criarTarefa = async (ambienteId: string, corpo: Record<string, unknown>): Promise<Tarefa> => {
    const resposta = await pedir(`/v1/ambientes/${ambienteId}/tarefas`, { corpo });
    expect(resposta.status).toBe(201);
    return EsquemaTarefa.parse(await resposta.json());
  };
  /** Um bot, um ambiente e uma tarefa no Backlog: o que a maioria dos casos precisa. */
  const prepararTarefa = async (corpo: Record<string, unknown> = {}) => {
    const bot = await criarBot();
    const ambienteId = await criarAmbiente();
    const tarefa = await criarTarefa(ambienteId, { botId: bot.id, titulo: 'Tarefa', ...corpo });
    return { bot, ambienteId, tarefa };
  };
  const criarTemplate = async (corpo: Record<string, unknown>): Promise<Template> => {
    const resposta = await pedir('/v1/templates', { corpo });
    expect(resposta.status).toBe(201);
    return EsquemaTemplate.parse(await resposta.json());
  };
  const mover = async (id: string, para: 'pronta' | 'backlog' | 'concluida' = 'pronta', tentativa?: number): Promise<Tarefa> => {
    const resposta = await pedir(`/v1/tarefas/${id}/mover`, { corpo: { para, tentativa } });
    expect(resposta.status).toBe(200);
    return EsquemaTarefa.parse(await resposta.json());
  };
  const tarefaAgora = async (id: string): Promise<Tarefa> => EsquemaTarefa.parse(await (await pedir(`/v1/tarefas/${id}`)).json());
  const mensagensDaTarefa = async (id: string) => EsquemaListaMensagens.parse(await (await pedir(`/v1/tarefas/${id}/mensagens`)).json());
  const conversaDoBot = async (id: string) => EsquemaListaMensagens.parse(await (await pedir(`/v1/bots/${id}/mensagens`)).json());
  const passagens = async (id: string) =>
    EsquemaListaPassagens.parse(await (await pedir(`/v1/tarefas/${id}/passagens`)).json()).passagens.map((passagem) => [
      passagem.de,
      passagem.para,
      passagem.causa,
    ]);
  /** As passagens com o que a revisão disse em cada uma. */
  const passagensComNota = async (id: string) =>
    EsquemaListaPassagens.parse(await (await pedir(`/v1/tarefas/${id}/passagens`)).json()).passagens.map((passagem) => [
      passagem.de,
      passagem.para,
      passagem.causa,
      passagem.nota,
    ]);
  const bots = async (): Promise<Bot[]> => EsquemaListaBots.parse(await (await pedir('/v1/bots')).json()).bots;
  /** Cada bot pelo nome, com o que diz se ele está ocupado. A ordem da lista não entra: dois bots podem nascer no mesmo milissegundo. */
  const ocupacao = async (): Promise<Record<string, [boolean, string | null]>> =>
    Object.fromEntries((await bots()).map((bot) => [bot.nome, [bot.turnoAtivo, bot.tarefaAtiva]]));
  const conversar = (botId: string, texto = 'oi') => pedir(`/v1/bots/${botId}/turnos`, { corpo: { texto } });

  const terminados = (): number => eventos.filter((evento) => evento.tipo === 'turno_terminado' || evento.tipo === 'tarefa_turno_terminado').length;
  /** Faz algo que termina um turno e espera o servidor fechá-lo, com a fila já olhada de novo. */
  const ateFechar = async <T>(acao: () => T | Promise<T>): Promise<T> => {
    const antes = terminados();
    const feito = await acao();
    await esperar(() => terminados() > antes);
    return feito;
  };
  const terminar = (turno: TurnoDirigido | undefined, fim?: Parameters<TurnoDirigido['terminar']>[0]): Promise<void> =>
    ateFechar(() => {
      if (!turno) throw new Error('o turno que o teste ia terminar não começou');
      turno.terminar(fim);
    });
  /** O motor pergunta ao servidor se pode usar uma ferramenta, com o token do turno, como o gancho faz. */
  const perguntarAoGancho = async (turno: TurnoDirigido, ferramenta: string, entrada: Record<string, unknown>): Promise<RespostaDoGancho> => {
    const resposta = await gancho.request('/gancho', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-awika-turno': turno.pedido.gancho?.token ?? '' },
      body: JSON.stringify({ tool_name: ferramenta, tool_input: entrada }),
    });
    return (await resposta.json()) as RespostaDoGancho;
  };
  const tipos = (): Evento['tipo'][] => eventos.map((evento) => evento.tipo);
  /** O que espera a pessoa, como a rota o entrega, conferido contra o contrato. */
  const pendencias = async () => {
    const resposta = await pedir('/v1/pendencias');
    expect(resposta.status).toBe(200);
    const corpo: unknown = await resposta.json();
    const lista = EsquemaListaPendencias.parse(corpo);
    // Nada além do contrato: um campo a mais, como o resumo de um pedido, apareceria aqui.
    expect(corpo).toEqual(lista);
    return lista;
  };

  return {
    banco,
    turnos,
    esteira,
    eventos,
    motor: dirigido.turnos,
    pedir,
    erroDe,
    criarBot,
    criarAmbiente,
    criarTarefa,
    criarTemplate,
    prepararTarefa,
    mover,
    tarefaAgora,
    mensagensDaTarefa,
    conversaDoBot,
    passagens,
    passagensComNota,
    bots,
    ocupacao,
    conversar,
    ateFechar,
    terminar,
    perguntarAoGancho,
    tipos,
    pendencias,
  };
}

describe('uma tarefa do Backlog ao fim', () => {
  it('uma tarefa criada no Backlog e movida para Pronta roda na pasta do ambiente, com as instruções do bot e do template, e termina em Concluída', async () => {
    const s = await montar();
    const bot = await s.criarBot('Scout', 'Seja breve.');
    const ambienteId = await s.criarAmbiente();
    const criada = await s.criarTarefa(ambienteId, {
      botId: bot.id,
      templateId: 'tplprogramador01',
      titulo: 'Trocar o rodapé',
      descricao: 'No fim da página.',
    });
    // Criar não põe nada para rodar.
    expect(criada).toMatchObject({ coluna: 'backlog', tentativas: 0, desfecho: null });
    expect(s.motor).toHaveLength(0);
    expect(existsSync(pastaDoAmbiente(raiz, ambienteId))).toBe(false);

    // A resposta de mover já traz a tarefa como a fila a deixou.
    const movida = await s.mover(criada.id);
    expect(movida).toMatchObject({ id: criada.id, coluna: 'rodando', tentativas: 1, desfecho: null });
    expect(s.motor).toHaveLength(1);
    const pedido = s.motor[0]!.pedido;
    expect(pedido.pasta).toBe(pastaDoAmbiente(raiz, ambienteId));
    expect(pedido.pasta).not.toBe(path.resolve(raiz, bot.id));
    expect(existsSync(pedido.pasta)).toBe(true);
    expect(pedido.instrucoes).toBe(`Seja breve.\n\n${obterTemplate(s.banco, 'tplprogramador01')!.instrucoes}`);
    expect(pedido.texto).toBe('Trocar o rodapé\n\nNo fim da página.');
    expect(pedido.sessao).toBeNull();
    expect(pedido.motor).toBe(bot.motor);
    expect(pedido.gancho?.token).toBeTruthy();
    expect((await s.bots()).map((item) => [item.id, item.turnoAtivo, item.tarefaAtiva])).toEqual([[bot.id, true, criada.id]]);

    s.motor[0]!.falar('Trocando ');
    const emCurso = await s.mensagensDaTarefa(criada.id);
    expect(emCurso.mensagens.map((m) => [m.papel, m.texto, m.estado, m.tarefaId, m.botId])).toEqual([
      ['usuario', 'Trocar o rodapé\n\nNo fim da página.', 'completa', criada.id, bot.id],
      ['bot', 'Trocando ', 'em_andamento', criada.id, bot.id],
    ]);

    await s.terminar(s.motor[0], { texto: 'Trocando o rodapé. Feito.' });
    const concluida = await s.tarefaAgora(criada.id);
    expect(concluida).toMatchObject({ coluna: 'concluida', desfecho: 'completa', tentativas: 1 });
    const fim = await s.mensagensDaTarefa(criada.id);
    expect(fim.mensagens.map((m) => [m.papel, m.texto, m.estado])).toEqual([
      ['usuario', 'Trocar o rodapé\n\nNo fim da página.', 'completa'],
      ['bot', 'Trocando o rodapé. Feito.', 'completa'],
    ]);
    const resposta = fim.mensagens[1]!;
    expect(await s.passagens(criada.id)).toEqual([
      [null, 'backlog', 'criada'],
      ['backlog', 'pronta', 'pessoa'],
      ['pronta', 'rodando', 'fila'],
      ['rodando', 'concluida', 'turno_completo'],
    ]);
    // As passagens que entram e saem de Rodando levam a resposta da tentativa.
    const comMensagem = EsquemaListaPassagens.parse(await (await s.pedir(`/v1/tarefas/${criada.id}/passagens`)).json()).passagens;
    expect(comMensagem.map((passagem) => passagem.mensagemId)).toEqual([null, null, resposta.id, resposta.id]);

    // O bot ficou livre, e a conversa dele não ganhou nada.
    expect((await s.bots()).map((item) => [item.turnoAtivo, item.tarefaAtiva])).toEqual([[false, null]]);
    expect((await s.conversaDoBot(bot.id)).mensagens).toEqual([]);

    // Os eventos, na ordem: o movimento, o despacho, o texto e o fim.
    const rodando = { ...movida };
    expect(s.eventos.slice(3)).toEqual([
      { tipo: 'tarefa_salva', tarefa: { ...rodando, coluna: 'pronta', tentativas: 0, atualizadaEm: expect.any(Number) as number } },
      { tipo: 'tarefa_salva', tarefa: rodando },
      { tipo: 'bot_salvo', bot: { ...bot, turnoAtivo: true, tarefaAtiva: criada.id } },
      { tipo: 'tarefa_turno_iniciado', tarefaId: criada.id, botId: bot.id, mensagemId: resposta.id },
      { tipo: 'tarefa_texto', tarefaId: criada.id, mensagemId: resposta.id, posicao: 0, trecho: 'Trocando ' },
      { tipo: 'tarefa_turno_terminado', tarefaId: criada.id, mensagem: resposta },
      { tipo: 'tarefa_salva', tarefa: concluida },
      { tipo: 'bot_salvo', bot: { ...bot, turnoAtivo: false, tarefaAtiva: null } },
    ]);
    expect(s.tipos().slice(0, 3)).toEqual(['bot_salvo', 'ambiente_salvo', 'tarefa_salva']);
  });

  it('sem template e sem descrição, o turno leva só as instruções do bot e o título', async () => {
    const s = await montar();
    const comInstrucoes = await s.criarBot('Scout', 'Seja breve.');
    const semInstrucoes = await s.criarBot('Outro', '');
    const umaTarefa = await s.criarTarefa(await s.criarAmbiente('A'), { botId: comInstrucoes.id, titulo: 'Só o título' });
    const outraTarefa = await s.criarTarefa(await s.criarAmbiente('B'), { botId: semInstrucoes.id, templateId: 'tplrevisor000001', titulo: 'Revisar' });
    await s.mover(umaTarefa.id);
    await s.mover(outraTarefa.id);
    expect(s.motor.map((turno) => [turno.pedido.instrucoes, turno.pedido.texto])).toEqual([
      ['Seja breve.', 'Só o título'],
      [obterTemplate(s.banco, 'tplrevisor000001')!.instrucoes, 'Revisar'],
    ]);
  });

  it('a sessão que o motor devolve fica na tarefa, e a do bot não muda', async () => {
    const s = await montar({ sessaoAoParar: 'sessao-da-parada' });
    const { bot, tarefa } = await s.prepararTarefa();
    gravarSessaoMotor(s.banco, bot.id, 'sessao-do-bot');

    await s.mover(tarefa.id);
    // A tarefa não começa pela conversa do bot: a sessão dela é só dela.
    expect(s.motor[0]!.pedido.sessao).toBeNull();
    await s.ateFechar(() => s.pedir(`/v1/tarefas/${tarefa.id}/parar`, { metodo: 'POST' }));
    expect(obterTarefa(s.banco, tarefa.id)?.sessaoMotor).toBe('sessao-da-parada');
    expect(obterBot(s.banco, bot.id)?.sessaoMotor).toBe('sessao-do-bot');

    // A tentativa seguinte retoma a conversa da tarefa, e o que ela devolve fica na tarefa.
    await s.mover(tarefa.id);
    expect(s.motor[1]!.pedido.sessao).toBe('sessao-da-parada');
    await s.terminar(s.motor[1], { sessao: 'sessao-da-tarefa' });
    expect(obterTarefa(s.banco, tarefa.id)).toMatchObject({ coluna: 'concluida', sessaoMotor: 'sessao-da-tarefa' });
    expect(obterBot(s.banco, bot.id)?.sessaoMotor).toBe('sessao-do-bot');

    // E a conversa do bot segue com a dele, sem tocar na da tarefa.
    expect((await s.conversar(bot.id)).status).toBe(201);
    expect(s.motor[2]!.pedido.sessao).toBe('sessao-do-bot');
    await s.terminar(s.motor[2], { sessao: 'sessao-do-bot-2' });
    expect(obterBot(s.banco, bot.id)?.sessaoMotor).toBe('sessao-do-bot-2');
    expect(obterTarefa(s.banco, tarefa.id)?.sessaoMotor).toBe('sessao-da-tarefa');

    // Nada do que saiu pela API levou a sessão da tarefa: a tarefa, a lista, as mensagens e as passagens.
    for (const caminho of [
      `/v1/tarefas/${tarefa.id}`,
      `/v1/ambientes/${tarefa.ambienteId}/tarefas`,
      `/v1/tarefas/${tarefa.id}/mensagens`,
      `/v1/tarefas/${tarefa.id}/passagens`,
      '/v1/bots',
    ]) {
      const resposta = await s.pedir(caminho);
      expect(resposta.status).toBe(200);
      expect(await resposta.text(), caminho).not.toMatch(/sess[aã]o/i);
    }
  });
});

describe('a ordem da fila', () => {
  it('duas tarefas do mesmo bot rodam uma de cada vez, a de maior prioridade primeiro', async () => {
    const s = await montar();
    const bot = await s.criarBot();
    const menor = await s.criarTarefa(await s.criarAmbiente('A'), { botId: bot.id, titulo: 'Prioridade 1', prioridade: 1 });
    const maior = await s.criarTarefa(await s.criarAmbiente('B'), { botId: bot.id, titulo: 'Prioridade 3', prioridade: 3 });

    // Com o bot ocupado na conversa, as duas esperam em Pronta; a de menor prioridade entra antes.
    expect((await s.conversar(bot.id)).status).toBe(201);
    expect(await s.mover(menor.id)).toMatchObject({ coluna: 'pronta', tentativas: 0 });
    expect(await s.mover(maior.id)).toMatchObject({ coluna: 'pronta', tentativas: 0 });
    expect(s.motor).toHaveLength(1);

    await s.terminar(s.motor[0]);
    // Só uma começou: o bot roda uma tarefa de cada vez.
    expect(s.motor.map((turno) => turno.pedido.texto)).toEqual(['oi', 'Prioridade 3']);
    expect([(await s.tarefaAgora(maior.id)).coluna, (await s.tarefaAgora(menor.id)).coluna]).toEqual(['rodando', 'pronta']);

    await s.terminar(s.motor[1]);
    expect(s.motor.map((turno) => turno.pedido.texto)).toEqual(['oi', 'Prioridade 3', 'Prioridade 1']);
    expect([(await s.tarefaAgora(maior.id)).coluna, (await s.tarefaAgora(menor.id)).coluna]).toEqual(['concluida', 'rodando']);
    await s.terminar(s.motor[2]);
    expect((await s.tarefaAgora(menor.id)).coluna).toBe('concluida');
    expect(s.motor).toHaveLength(3);
  });

  it('com a mesma prioridade, roda antes a que entrou antes em Pronta', async () => {
    const s = await montar();
    const bot = await s.criarBot();
    // A mais antiga das três entra por último em Pronta: a data de criação não fura a fila.
    const antiga = await s.criarTarefa(await s.criarAmbiente('A'), { botId: bot.id, titulo: 'Criada primeiro' });
    const segunda = await s.criarTarefa(await s.criarAmbiente('B'), { botId: bot.id, titulo: 'Criada depois' });
    const terceira = await s.criarTarefa(await s.criarAmbiente('C'), { botId: bot.id, titulo: 'Criada por último' });

    expect((await s.conversar(bot.id)).status).toBe(201);
    // O instante de cada entrada em Pronta é dito aqui, para dois pedidos no mesmo milissegundo não empatarem.
    expect(moverTarefa(s.banco, terceira.id, 'pronta', 1000).ok).toBe(true);
    expect(moverTarefa(s.banco, segunda.id, 'pronta', 2000).ok).toBe(true);
    expect(moverTarefa(s.banco, antiga.id, 'pronta', 3000).ok).toBe(true);

    await s.terminar(s.motor[0]);
    await s.terminar(s.motor[1]);
    await s.terminar(s.motor[2]);
    await s.terminar(s.motor[3]);
    expect(s.motor.map((turno) => turno.pedido.texto)).toEqual(['oi', 'Criada por último', 'Criada depois', 'Criada primeiro']);
  });

  it('a tarefa prioritária de um bot ocupado não segura as de outros bots e ambientes', async () => {
    const s = await montar();
    const ocupado = await s.criarBot('Ocupado');
    const livre = await s.criarBot('Livre');
    const daFrente = await s.criarTarefa(await s.criarAmbiente('A'), { botId: ocupado.id, titulo: 'Da frente', prioridade: 3 });
    const deTras = await s.criarTarefa(await s.criarAmbiente('B'), { botId: livre.id, titulo: 'De trás', prioridade: 0 });

    expect((await s.conversar(ocupado.id)).status).toBe(201);
    expect((await s.mover(daFrente.id)).coluna).toBe('pronta');
    expect((await s.mover(deTras.id)).coluna).toBe('rodando');
    expect(s.motor.map((turno) => turno.pedido.texto)).toEqual(['oi', 'De trás']);
  });

  it('a tarefa editada em Pronta entra na fila com o que mudou, e a que troca para um bot livre começa', async () => {
    const s = await montar();
    const ocupado = await s.criarBot('Ocupado');
    const livre = await s.criarBot('Livre');
    const tarefa = await s.criarTarefa(await s.criarAmbiente(), { botId: ocupado.id, titulo: 'Tarefa' });

    expect((await s.conversar(ocupado.id)).status).toBe(201);
    expect((await s.mover(tarefa.id)).coluna).toBe('pronta');
    // A edição do título, com o bot ainda ocupado, só muda o título.
    const renomeada = await s.pedir(`/v1/tarefas/${tarefa.id}`, { metodo: 'PATCH', corpo: { titulo: 'Tarefa nova' } });
    expect(EsquemaTarefa.parse(await renomeada.json())).toMatchObject({ coluna: 'pronta', titulo: 'Tarefa nova' });
    expect(s.motor).toHaveLength(1);

    const trocada = await s.pedir(`/v1/tarefas/${tarefa.id}`, { metodo: 'PATCH', corpo: { botId: livre.id } });
    expect(trocada.status).toBe(200);
    expect(EsquemaTarefa.parse(await trocada.json())).toMatchObject({ coluna: 'rodando', botId: livre.id, tentativas: 1 });
    expect(s.motor[1]!.pedido.texto).toBe('Tarefa nova');
    expect(await s.ocupacao()).toEqual({ Ocupado: [true, null], Livre: [true, tarefa.id] });
  });
});

describe('o que segura uma tarefa em Pronta', () => {
  it('com o limite cheio, a tarefa seguinte espera em Pronta e começa quando um turno termina', async () => {
    const s = await montar({ limite: 2 });
    const tarefas: Tarefa[] = [];
    for (const nome of ['A', 'B', 'C']) {
      tarefas.push(await s.criarTarefa(await s.criarAmbiente(nome), { botId: (await s.criarBot(nome)).id, titulo: `Tarefa ${nome}` }));
    }
    const [a, b, c] = tarefas as [Tarefa, Tarefa, Tarefa];

    expect((await s.mover(a.id)).coluna).toBe('rodando');
    expect((await s.mover(b.id)).coluna).toBe('rodando');
    // A terceira tem bot e ambiente livres: o que a segura é o teto do servidor.
    expect(await s.mover(c.id)).toMatchObject({ coluna: 'pronta', tentativas: 0 });
    expect(s.motor).toHaveLength(2);
    expect(await s.ocupacao()).toEqual({ A: [true, a.id], B: [true, b.id], C: [false, null] });
    expect(await s.mensagensDaTarefa(c.id)).toMatchObject({ mensagens: [] });

    await s.terminar(s.motor[0]);
    expect(s.motor.map((turno) => turno.pedido.texto)).toEqual(['Tarefa A', 'Tarefa B', 'Tarefa C']);
    expect([(await s.tarefaAgora(a.id)).coluna, (await s.tarefaAgora(b.id)).coluna, (await s.tarefaAgora(c.id)).coluna]).toEqual([
      'concluida',
      'rodando',
      'rodando',
    ]);
  });

  it('o turno de conversa conta no mesmo limite', async () => {
    const s = await montar({ limite: 1 });
    const conversador = await s.criarBot('Conversa');
    const { bot: executor, tarefa } = await s.prepararTarefa();

    // A conversa ocupa a única vaga: a tarefa de outro bot, em outro ambiente, espera.
    expect((await s.conversar(conversador.id)).status).toBe(201);
    expect((await s.mover(tarefa.id)).coluna).toBe('pronta');
    expect(s.motor).toHaveLength(1);
    await s.terminar(s.motor[0]);
    expect((await s.tarefaAgora(tarefa.id)).coluna).toBe('rodando');

    // E a tarefa ocupa a vaga da conversa.
    expect(await s.erroDe(await s.conversar(conversador.id))).toEqual([429, 'limite_de_turnos']);
    expect(s.motor).toHaveLength(2);
    await s.terminar(s.motor[1]);
    expect((await s.conversar(executor.id)).status).toBe(201);
  });

  it('um ambiente roda uma tarefa por vez, mesmo com dois bots livres', async () => {
    const s = await montar();
    const um = await s.criarBot('Um');
    const outro = await s.criarBot('Outro');
    const ambienteId = await s.criarAmbiente();
    const primeira = await s.criarTarefa(ambienteId, { botId: um.id, titulo: 'Primeira' });
    const segunda = await s.criarTarefa(ambienteId, { botId: outro.id, titulo: 'Segunda' });

    expect((await s.mover(primeira.id)).coluna).toBe('rodando');
    expect(await s.mover(segunda.id)).toMatchObject({ coluna: 'pronta', tentativas: 0 });
    expect(s.motor).toHaveLength(1);
    expect(await s.ocupacao()).toEqual({ Um: [true, primeira.id], Outro: [false, null] });
    // O bot livre conversa: quem está ocupado é a pasta do ambiente, não ele.
    expect((await s.conversar(outro.id)).status).toBe(201);
    await s.terminar(s.motor[1]);
    expect((await s.tarefaAgora(segunda.id)).coluna).toBe('pronta');

    await s.terminar(s.motor[0]);
    expect((await s.tarefaAgora(segunda.id)).coluna).toBe('rodando');
    expect(s.motor[2]!.pedido).toMatchObject({ texto: 'Segunda', pasta: pastaDoAmbiente(raiz, ambienteId) });
  });

  it('o bot que roda uma tarefa recusa mensagem na conversa, e o bot em conversa só pega a tarefa depois', async () => {
    const s = await montar();
    const { bot, ambienteId, tarefa } = await s.prepararTarefa();

    await s.mover(tarefa.id);
    expect(await s.erroDe(await s.conversar(bot.id))).toEqual([409, 'turno_em_andamento']);
    expect((await s.conversaDoBot(bot.id)).mensagens).toEqual([]);
    expect(s.motor).toHaveLength(1);
    await s.terminar(s.motor[0]);

    const depois = await s.criarTarefa(ambienteId, { botId: bot.id, titulo: 'Depois da conversa' });
    expect((await s.conversar(bot.id, 'uma pergunta')).status).toBe(201);
    expect((await s.mover(depois.id)).coluna).toBe('pronta');
    expect(s.motor.map((turno) => turno.pedido.texto)).toEqual(['Tarefa', 'uma pergunta']);
    await s.terminar(s.motor[1]);
    expect((await s.tarefaAgora(depois.id)).coluna).toBe('rodando');
    expect(s.motor[2]!.pedido.texto).toBe('Depois da conversa');
    // A conversa do bot tem só a conversa.
    expect((await s.conversaDoBot(bot.id)).mensagens.map((m) => [m.texto, m.tarefaId])).toEqual([
      ['uma pergunta', null],
      ['feito', null],
    ]);
  });
});

describe('como uma tentativa termina', () => {
  it('uma parada atrasada ou sem tentativa nunca interrompe a segunda tentativa', async () => {
    const s = await montar();
    const { tarefa } = await s.prepararTarefa();
    const parar = (corpo?: unknown) => s.pedir(`/v1/tarefas/${tarefa.id}/parar`, { metodo: 'POST', corpo });
    const vista = await s.mover(tarefa.id);
    // O cliente antigo, sem corpo, ainda consegue parar a primeira.
    expect((await s.ateFechar(() => parar())).status).toBe(204);
    const atual = await s.mover(tarefa.id);
    expect([vista.tentativas, atual.tentativas]).toEqual([1, 2]);
    for (const corpo of [{ tentativa: vista.tentativas }, undefined, { tentativa: 3 }]) {
      const resposta = await parar(corpo);
      expect(resposta.status).toBe(409);
      expect(await s.erroDe(resposta)).toEqual([409, 'tentativa_desatualizada']);
    }
    for (const corpo of [{}, null, { tentativa: 0 }, { tentativa: -1 }, { tentativa: 2.5 }, { tentativa: '2' }]) {
      expect(await s.erroDe(await parar(corpo))).toEqual([400, 'dados_invalidos']);
    }
    expect(s.motor[1]!.parado).toBe(false);
    expect(await s.tarefaAgora(tarefa.id)).toEqual(atual);
    expect((await s.ateFechar(() => parar({ tentativa: atual.tentativas }))).status).toBe(204);
    expect(s.motor[1]!.parado).toBe(true);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'falhou', desfecho: 'parada', tentativas: 2 });
  });

  it('parar a tarefa fecha a resposta como parada, leva a tarefa a Falhou e o bot aceita o trabalho seguinte', async () => {
    const s = await montar();
    const { bot, ambienteId, tarefa } = await s.prepararTarefa();
    const seguinte = await s.criarTarefa(ambienteId, { botId: bot.id, titulo: 'Seguinte' });

    // Parar o que não roda: a tarefa que não existe e a que está no Backlog.
    expect(await s.erroDe(await s.pedir('/v1/tarefas/abcdefgh12345678/parar', { metodo: 'POST' }))).toEqual([404, 'nao_encontrado']);
    expect(await s.erroDe(await s.pedir(`/v1/tarefas/${tarefa.id}/parar`, { metodo: 'POST' }))).toEqual([409, 'sem_turno_ativo']);

    await s.mover(tarefa.id);
    await s.mover(seguinte.id);
    s.motor[0]!.falar('até aqui');
    const parar = await s.ateFechar(() => s.pedir(`/v1/tarefas/${tarefa.id}/parar`, { metodo: 'POST' }));
    expect(parar.status).toBe(204);
    expect(s.motor[0]!.parado).toBe(true);

    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'falhou', desfecho: 'parada', tentativas: 1 });
    expect((await s.mensagensDaTarefa(tarefa.id)).mensagens.map((m) => [m.papel, m.texto, m.estado])).toEqual([
      ['usuario', 'Tarefa', 'completa'],
      ['bot', 'até aqui', 'parada'],
    ]);
    expect((await s.passagens(tarefa.id)).at(-1)).toEqual(['rodando', 'falhou', 'turno_parado']);
    expect(await s.erroDe(await s.pedir(`/v1/tarefas/${tarefa.id}/parar`, { metodo: 'POST' }))).toEqual([409, 'sem_turno_ativo']);

    // O bot não ficou preso: a tarefa seguinte dele, que esperava, já roda.
    expect((await s.tarefaAgora(seguinte.id)).coluna).toBe('rodando');
    expect((await s.bots()).map((item) => [item.turnoAtivo, item.tarefaAtiva])).toEqual([[true, seguinte.id]]);
    await s.terminar(s.motor[1]);
    expect((await s.conversar(bot.id)).status).toBe(201);
  });

  it('o "Parar" do bot para também a tarefa que ele roda', async () => {
    const s = await montar();
    const { bot, tarefa } = await s.prepararTarefa();
    await s.mover(tarefa.id);

    const parar = await s.ateFechar(() => s.pedir(`/v1/bots/${bot.id}/turnos/atual/parar`, { metodo: 'POST' }));
    expect(parar.status).toBe(204);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'falhou', desfecho: 'parada' });
    expect(await s.erroDe(await s.pedir(`/v1/bots/${bot.id}/turnos/atual/parar`, { metodo: 'POST' }))).toEqual([409, 'sem_turno_ativo']);
  });

  it('a tentativa que falha não deixa sessão, e a seguinte leva o texto inteiro com a frase da nova tentativa', async () => {
    const s = await montar({ sessaoAoParar: 'sessao-da-parada' });
    const { tarefa } = await s.prepararTarefa({ titulo: 'Arrumar o menu', descricao: 'No topo.' });

    await s.mover(tarefa.id);
    expect(s.motor[0]!.pedido.texto).toBe('Arrumar o menu\n\nNo topo.');
    // O motor falha e devolve uma sessão: ela pode estar quebrada, e não fica.
    await s.terminar(s.motor[0], { estado: 'falhou', texto: 'O motor falhou.', sessao: 'sessao-quebrada' });
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'falhou', desfecho: 'falhou', tentativas: 1 });
    expect(obterTarefa(s.banco, tarefa.id)?.sessaoMotor).toBeNull();
    expect((await s.passagens(tarefa.id)).at(-1)).toEqual(['rodando', 'falhou', 'turno_falhou']);
    expect((await s.mensagensDaTarefa(tarefa.id)).mensagens.at(-1)).toMatchObject({ texto: 'O motor falhou.', estado: 'falhou' });

    // Em Falhou, a pessoa edita a descrição e manda de novo: o desfecho de antes fica até a tentativa começar.
    const edicao = await s.pedir(`/v1/tarefas/${tarefa.id}`, { metodo: 'PATCH', corpo: { descricao: 'No topo, à direita.' } });
    expect(EsquemaTarefa.parse(await edicao.json())).toMatchObject({ coluna: 'falhou', desfecho: 'falhou' });
    expect(await s.mover(tarefa.id)).toMatchObject({ coluna: 'rodando', tentativas: 2, desfecho: null });
    expect(s.motor[1]!.pedido.sessao).toBeNull();
    expect(s.motor[1]!.pedido.texto).toBe(`${AVISO_DE_NOVA_TENTATIVA}\n\nArrumar o menu\n\nNo topo, à direita.`);

    // Parada, a tentativa deixa a sessão, e a seguinte leva a frase mesmo retomando a conversa.
    await s.ateFechar(() => s.pedir(`/v1/tarefas/${tarefa.id}/parar`, { corpo: { tentativa: 2 } }));
    expect(await s.mover(tarefa.id)).toMatchObject({ coluna: 'rodando', tentativas: 3 });
    expect(s.motor[2]!.pedido.sessao).toBe('sessao-da-parada');
    expect(s.motor[2]!.pedido.texto).toBe(`${AVISO_DE_NOVA_TENTATIVA}\n\nArrumar o menu\n\nNo topo, à direita.`);
    await s.terminar(s.motor[2]);

    expect((await s.mensagensDaTarefa(tarefa.id)).mensagens.map((m) => [m.papel, m.estado])).toEqual([
      ['usuario', 'completa'],
      ['bot', 'falhou'],
      ['usuario', 'completa'],
      ['bot', 'parada'],
      ['usuario', 'completa'],
      ['bot', 'completa'],
    ]);
    expect(await s.passagens(tarefa.id)).toEqual([
      [null, 'backlog', 'criada'],
      ['backlog', 'pronta', 'pessoa'],
      ['pronta', 'rodando', 'fila'],
      ['rodando', 'falhou', 'turno_falhou'],
      ['falhou', 'pronta', 'pessoa'],
      ['pronta', 'rodando', 'fila'],
      ['rodando', 'falhou', 'turno_parado'],
      ['falhou', 'pronta', 'pessoa'],
      ['pronta', 'rodando', 'fila'],
      ['rodando', 'concluida', 'turno_completo'],
    ]);
  });

  it('o motor que quebra ao começar leva a tarefa a Falhou, e o bot fica livre', async () => {
    const s = await montar();
    const { bot, tarefa } = await s.prepararTarefa();
    // Outro gestor de turnos sobre o mesmo banco, com um motor que lança antes de devolver o turno.
    const barramento = new Barramento();
    const turnos = new GestorDeTurnos({
      banco: s.banco,
      barramento,
      motor: () => {
        throw new Error('o binário do motor não subiu');
      },
      limite: 4,
      pastaDosBots: raiz,
    });
    expect(moverTarefa(s.banco, tarefa.id, 'pronta').ok).toBe(true);
    new Esteira({ banco: s.banco, turnos, barramento, raiz }).retomar();
    await esperar(() => !turnos.ativo(bot.id));
    expect(obterTarefa(s.banco, tarefa.id)).toMatchObject({ coluna: 'falhou', desfecho: 'falhou', tentativas: 1, sessaoMotor: null });
    expect((await s.mensagensDaTarefa(tarefa.id)).mensagens.map((m) => [m.papel, m.estado])).toEqual([
      ['usuario', 'completa'],
      ['bot', 'falhou'],
    ]);
  });

  it('a aprovação que venceu leva a tarefa a Falhou, mesmo com o turno completo', async () => {
    const s = await montar({ esperaMs: 20, sessaoAoParar: 'sessao-da-parada' });
    const { bot, tarefa } = await s.prepararTarefa();
    await s.mover(tarefa.id);
    const turno = s.motor[0]!;

    // O motor pede um comando e ninguém responde: o prazo vence, e o motor recebe "negado".
    const resposta = await s.perguntarAoGancho(turno, 'Bash', { command: 'echo esteira' });
    expect(resposta.decisao).toBe('deny');
    const pedida = s.eventos.find((evento) => evento.tipo === 'aprovacao_pedida');
    // O pedido leva a tarefa, e o bot e a mensagem de sempre, que é o que o app sem quadro lê.
    const mensagens = (await s.mensagensDaTarefa(tarefa.id)).mensagens;
    expect(pedida).toMatchObject({ aprovacao: { tarefaId: tarefa.id, botId: bot.id, mensagemId: mensagens[1]!.id, ferramenta: 'Bash', estado: 'pendente' } });
    expect((await s.tarefaAgora(tarefa.id)).coluna).toBe('rodando');

    // O motor segue sem a ação e dá o trabalho por feito: não está feito.
    await s.terminar(turno, { texto: 'Pronto.', sessao: 'sessao-da-tarefa' });
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'falhou', desfecho: 'aprovacao_expirada', tentativas: 1 });
    expect((await s.passagens(tarefa.id)).at(-1)).toEqual(['rodando', 'falhou', 'aprovacao_expirada']);
    const fim = await s.mensagensDaTarefa(tarefa.id);
    expect(fim.mensagens.at(-1)).toMatchObject({ texto: 'Pronto.', estado: 'completa' });
    expect(fim.aprovacoes).toMatchObject([{ estado: 'expirada', tarefaId: tarefa.id }]);
    // A conversa com o modelo fica: a tentativa seguinte retoma de onde parou.
    expect(obterTarefa(s.banco, tarefa.id)?.sessaoMotor).toBe('sessao-da-tarefa');
  });

  it('o pedido aprovado, e o que ainda esperava quando o turno terminou, não fazem a tarefa falhar', async () => {
    const s = await montar();
    const { bot, ambienteId, tarefa } = await s.prepararTarefa();
    await s.mover(tarefa.id);
    const turno = s.motor[0]!;

    const decisao = s.perguntarAoGancho(turno, 'Bash', { command: 'echo esteira' });
    await esperar(() => s.eventos.some((evento) => evento.tipo === 'aprovacao_pedida'));
    const pendentes = EsquemaListaAprovacoes.parse(await (await s.pedir('/v1/aprovacoes')).json()).aprovacoes;
    expect(pendentes).toMatchObject([{ tarefaId: tarefa.id, botId: bot.id, resumo: 'echo esteira' }]);
    expect((await s.pedir(`/v1/aprovacoes/${pendentes[0]!.id}`, { corpo: { decisao: 'aprovar' } })).status).toBe(200);
    expect((await decisao).decisao).toBe('allow');
    await s.terminar(turno);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'concluida', desfecho: 'completa' });

    // O pedido que o fim do turno expira não venceu pelo prazo: o motor terminou sem esperar por ele.
    const outra = await s.criarTarefa(ambienteId, { botId: bot.id, titulo: 'Outra' });
    await s.mover(outra.id);
    const semResposta = s.perguntarAoGancho(s.motor[1]!, 'Bash', { command: 'echo de novo' });
    await esperar(() => s.eventos.filter((evento) => evento.tipo === 'aprovacao_pedida').length === 2);
    await s.terminar(s.motor[1]);
    expect((await semResposta).decisao).toBe('deny');
    expect(await s.tarefaAgora(outra.id)).toMatchObject({ coluna: 'concluida', desfecho: 'completa' });
    expect((await s.mensagensDaTarefa(outra.id)).aprovacoes).toMatchObject([{ estado: 'expirada', tarefaId: outra.id }]);
  });

  it('se a resposta em andamento não entra no banco, a tarefa continua em Pronta e sem mensagem', async () => {
    const s = await montar();
    const { bot, tarefa } = await s.prepararTarefa({ prioridade: 3 });
    const outroBot = await s.criarBot('Outro');
    const deTras = await s.criarTarefa(await s.criarAmbiente('Outro'), { botId: outroBot.id, titulo: 'De trás', prioridade: 0 });
    s.banco.exec(`CREATE TRIGGER falha_na_resposta BEFORE INSERT ON mensagens WHEN NEW.papel = 'bot' AND NEW.tarefa_id = '${tarefa.id}'
      BEGIN SELECT RAISE(ABORT, 'falha injetada na segunda gravação'); END`);

    const movida = await s.mover(tarefa.id);
    expect(movida).toMatchObject({ coluna: 'pronta', tentativas: 0, desfecho: null });
    expect(s.motor).toHaveLength(0);
    expect(s.turnos.ativo(bot.id)).toBe(false);
    expect((await s.mensagensDaTarefa(tarefa.id)).mensagens).toEqual([]);
    expect(await s.passagens(tarefa.id)).toEqual([
      [null, 'backlog', 'criada'],
      ['backlog', 'pronta', 'pessoa'],
    ]);
    expect(s.tipos().filter((tipo) => tipo === 'tarefa_turno_iniciado')).toEqual([]);
    expect(s.banco.isTransaction).toBe(false);

    // A rodada não para nela: a de trás, de outro bot e outro ambiente, começa.
    expect((await s.mover(deTras.id)).coluna).toBe('rodando');
    expect((await s.tarefaAgora(tarefa.id)).coluna).toBe('pronta');
    expect(s.motor.map((turno) => turno.pedido.texto)).toEqual(['De trás']);

    // Sem a falha, o fim de um turno a põe para rodar.
    s.banco.exec('DROP TRIGGER falha_na_resposta');
    await s.terminar(s.motor[0]);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'rodando', tentativas: 1 });
  });
});

describe('o que os apps veem de um turno de tarefa', () => {
  it('o turno de tarefa nunca publica `turno_iniciado`, `texto` nem `turno_terminado`, e publica `bot_salvo` no começo e no fim', async () => {
    const s = await montar();
    const { bot, ambienteId, tarefa } = await s.prepararTarefa();
    const parada = await s.criarTarefa(ambienteId, { botId: bot.id, titulo: 'Parada' });
    const quebrada = await s.criarTarefa(ambienteId, { botId: bot.id, titulo: 'Quebrada' });
    const desde = s.eventos.length;

    // Três fins: completo, parado e falho.
    await s.mover(tarefa.id);
    s.motor[0]!.falar('um ');
    s.motor[0]!.falar('dois');
    await s.terminar(s.motor[0]);
    await s.mover(parada.id);
    s.motor[1]!.falar('três');
    await s.ateFechar(() => s.pedir(`/v1/tarefas/${parada.id}/parar`, { metodo: 'POST' }));
    await s.mover(quebrada.id);
    await s.terminar(s.motor[2], { estado: 'falhou', texto: 'falhou' });

    const daTarefa = s.tipos().slice(desde);
    expect(daTarefa.filter((tipo) => tipo === 'turno_iniciado' || tipo === 'texto' || tipo === 'turno_terminado')).toEqual([]);
    const deUmTurno = ['tarefa_salva', 'tarefa_salva', 'bot_salvo', 'tarefa_turno_iniciado'];
    const doFim = ['tarefa_turno_terminado', 'tarefa_salva', 'bot_salvo'];
    expect(daTarefa).toEqual([
      ...deUmTurno,
      'tarefa_texto',
      'tarefa_texto',
      ...doFim,
      ...deUmTurno,
      'tarefa_texto',
      ...doFim,
      ...deUmTurno,
      ...doFim,
    ]);
    const doBot = s.eventos.slice(desde).filter((evento) => evento.tipo === 'bot_salvo');
    expect(doBot.map((evento) => [evento.bot.id, evento.bot.turnoAtivo, evento.bot.tarefaAtiva])).toEqual([
      [bot.id, true, tarefa.id],
      [bot.id, false, null],
      [bot.id, true, parada.id],
      [bot.id, false, null],
      [bot.id, true, quebrada.id],
      [bot.id, false, null],
    ]);
    const textos = s.eventos.slice(desde).filter((evento) => evento.tipo === 'tarefa_texto');
    expect(textos.map((evento) => [evento.tarefaId, evento.posicao, evento.trecho])).toEqual([
      [tarefa.id, 0, 'um '],
      [tarefa.id, 3, 'dois'],
      [parada.id, 0, 'três'],
    ]);

    // O turno da conversa, no mesmo servidor, publica os eventos de sempre, e nenhum de tarefa.
    const antesDaConversa = s.eventos.length;
    expect((await s.conversar(bot.id)).status).toBe(201);
    s.motor[3]!.falar('olá');
    await s.terminar(s.motor[3]);
    expect(s.tipos().slice(antesDaConversa)).toEqual(['turno_iniciado', 'texto', 'turno_terminado']);
  });

  it('o bot editado enquanto roda a tarefa continua ocupado para os apps, e sai livre com a edição', async () => {
    const s = await montar();
    const { bot, tarefa } = await s.prepararTarefa();
    await s.mover(tarefa.id);

    const edicao = await s.pedir(`/v1/bots/${bot.id}`, { metodo: 'PATCH', corpo: { nome: 'Scout II' } });
    expect(EsquemaBot.parse(await edicao.json())).toMatchObject({ nome: 'Scout II', turnoAtivo: true, tarefaAtiva: tarefa.id });
    expect(s.eventos.at(-1)).toMatchObject({ tipo: 'bot_salvo', bot: { nome: 'Scout II', turnoAtivo: true, tarefaAtiva: tarefa.id } });

    await s.terminar(s.motor[0]);
    expect(s.eventos.at(-1)).toMatchObject({ tipo: 'bot_salvo', bot: { nome: 'Scout II', turnoAtivo: false, tarefaAtiva: null } });
  });
});

describe('a esteira parada', () => {
  it('anda desde o começo num banco sem tarefa em Pronta, e retomá-la andando não avisa ninguém', async () => {
    const s = await montar();
    expect(EsquemaEsteira.parse(await (await s.pedir('/v1/esteira')).json())).toEqual({ andando: true });
    const retomada = await s.pedir('/v1/esteira/retomar', { metodo: 'POST' });
    expect(retomada.status).toBe(200);
    expect(EsquemaEsteira.parse(await retomada.json())).toEqual({ andando: true });
    expect(s.tipos()).toEqual([]);
  });

  it('com tarefa em Pronta na partida, nada começa até a pessoa retomar: nem a que já esperava, nem a que entra depois', async () => {
    const antes = await montar();
    const { bot, tarefa } = await antes.prepararTarefa({ prioridade: 0 });
    const outroBot = await antes.criarBot('Outro');
    const nova = await antes.criarTarefa(await antes.criarAmbiente('Outro'), { botId: outroBot.id, titulo: 'Nova', prioridade: 3 });
    // A tarefa fica em Pronta porque o servidor de antes saiu com o bot dela ocupado.
    expect((await antes.conversar(bot.id)).status).toBe(201);
    expect((await antes.mover(tarefa.id)).coluna).toBe('pronta');
    await antes.turnos.pararTodos();

    // A partida seguinte, no mesmo banco.
    const s = await montar({ banco: antes.banco });
    expect(EsquemaEsteira.parse(await (await s.pedir('/v1/esteira')).json())).toEqual({ andando: false });
    // Nenhum gatilho despacha: mover outra tarefa, editar a que espera, nem o fim de um turno de conversa.
    expect(await s.mover(nova.id)).toMatchObject({ coluna: 'pronta', tentativas: 0 });
    expect((await s.pedir(`/v1/tarefas/${tarefa.id}`, { metodo: 'PATCH', corpo: { prioridade: 1 } })).status).toBe(200);
    expect((await s.conversar(outroBot.id)).status).toBe(201);
    await s.terminar(s.motor[0]);
    expect(s.motor).toHaveLength(1);
    expect([(await s.tarefaAgora(tarefa.id)).coluna, (await s.tarefaAgora(nova.id)).coluna]).toEqual(['pronta', 'pronta']);
    expect(s.tipos()).not.toContain('esteira_mudou');

    const desde = s.eventos.length;
    const retomada = await s.pedir('/v1/esteira/retomar', { metodo: 'POST' });
    expect(EsquemaEsteira.parse(await retomada.json())).toEqual({ andando: true });
    expect(s.eventos[desde]).toEqual({ tipo: 'esteira_mudou', andando: true });
    // As duas começam, pela ordem da fila.
    expect(s.motor.slice(1).map((turno) => turno.pedido.texto)).toEqual(['Nova', 'Tarefa']);
    expect(EsquemaEsteira.parse(await (await s.pedir('/v1/esteira')).json())).toEqual({ andando: true });
    // Retomada, a esteira segue andando: a tarefa movida depois começa sozinha.
    await s.terminar(s.motor[1]);
    const maisUma = await s.criarTarefa(nova.ambienteId, { botId: outroBot.id, titulo: 'Mais uma' });
    expect((await s.mover(maisUma.id)).coluna).toBe('rodando');
  });

  it('com o servidor saindo, a tarefa fecha como interrompida e a seguinte não começa', async () => {
    const s = await montar({ sessaoAoParar: 'sessao-da-parada' });
    const { bot, ambienteId, tarefa } = await s.prepararTarefa();
    const seguinte = await s.criarTarefa(ambienteId, { botId: bot.id, titulo: 'Seguinte' });
    const noBacklog = await s.criarTarefa(await s.criarAmbiente('Outro'), { botId: (await s.criarBot('Outro')).id, titulo: 'No Backlog' });
    await s.mover(tarefa.id);
    await s.mover(seguinte.id);
    s.motor[0]!.falar('até aqui');

    // O pedido de parada do servidor: espera a resposta ser gravada.
    await s.turnos.pararTodos();
    expect(s.motor[0]!.parado).toBe(true);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'falhou', desfecho: 'interrompida', tentativas: 1 });
    expect((await s.passagens(tarefa.id)).at(-1)).toEqual(['rodando', 'falhou', 'servidor_encerrando']);
    expect((await s.mensagensDaTarefa(tarefa.id)).mensagens.at(-1)).toMatchObject({ texto: 'até aqui', estado: 'parada' });
    // A conversa com o modelo fica: quem interrompeu foi o servidor, não uma falha do motor.
    expect(obterTarefa(s.banco, tarefa.id)?.sessaoMotor).toBe('sessao-da-parada');

    // Nada é despachado: nem a que esperava o bot, nem a que a pessoa move agora.
    expect(await s.tarefaAgora(seguinte.id)).toMatchObject({ coluna: 'pronta', tentativas: 0 });
    expect(await s.mover(noBacklog.id)).toMatchObject({ coluna: 'pronta', tentativas: 0 });
    expect(s.motor).toHaveLength(1);
    expect(await s.erroDe(await s.conversar(bot.id))).toEqual([503, 'servidor_encerrando']);
  });
});

describe('o gasto de uma tarefa', () => {
  it('a duração e o uso de cada tentativa somam na tarefa, termine ela como terminar, e o motor que não informa não zera o que havia', async () => {
    let agora = 1000;
    const s = await montar({ relogio: () => agora });
    const { tarefa } = await s.prepararTarefa();
    expect(tarefa.gasto).toEqual(GASTO_ZERADO);

    // A primeira tentativa falha, e o motor não informa nada: só a duração entra.
    expect(await s.mover(tarefa.id)).toMatchObject({ coluna: 'rodando', gasto: GASTO_ZERADO });
    agora += 1500;
    await s.terminar(s.motor[0], { estado: 'falhou' });
    expect((await s.tarefaAgora(tarefa.id)).gasto).toEqual({ duracaoMs: 1500, custoUsd: null, tokensEntrada: null, tokensSaida: null });

    // A segunda falha também, e informa o gasto: o turno que falhou gastou do mesmo jeito.
    await s.mover(tarefa.id);
    agora += 700;
    await s.terminar(s.motor[1], { estado: 'falhou', uso: { custoUsd: 0.25, tokensEntrada: 100, tokensSaida: 40 } });
    expect((await s.tarefaAgora(tarefa.id)).gasto).toEqual({ duracaoMs: 2200, custoUsd: 0.25, tokensEntrada: 100, tokensSaida: 40 });

    // A terceira é parada pela pessoa: o motor não faz a conta, e o que havia fica.
    await s.mover(tarefa.id);
    agora += 300;
    await s.ateFechar(() => s.pedir(`/v1/tarefas/${tarefa.id}/parar`, { corpo: { tentativa: 3 } }));
    expect((await s.tarefaAgora(tarefa.id)).gasto).toEqual({ duracaoMs: 2500, custoUsd: 0.25, tokensEntrada: 100, tokensSaida: 40 });

    // A quarta completa, e a conta fecha com a soma das quatro.
    await s.mover(tarefa.id);
    agora += 500;
    const desde = s.eventos.length;
    await s.terminar(s.motor[3], { uso: { custoUsd: 0.5, tokensEntrada: 1, tokensSaida: 2 } });
    const concluida = await s.tarefaAgora(tarefa.id);
    expect(concluida).toMatchObject({
      coluna: 'concluida',
      tentativas: 4,
      gasto: { duracaoMs: 3000, custoUsd: 0.75, tokensEntrada: 101, tokensSaida: 42 },
    });
    // O `tarefa_salva` do fim da tentativa leva a conta, e a lista do ambiente também.
    expect(s.eventos.slice(desde).filter((evento) => evento.tipo === 'tarefa_salva')).toEqual([{ tipo: 'tarefa_salva', tarefa: concluida }]);
    const lista = (await (await s.pedir(`/v1/ambientes/${tarefa.ambienteId}/tarefas`)).json()) as { tarefas: Tarefa[] };
    expect(lista.tarefas.map((item) => item.gasto)).toEqual([concluida.gasto]);
  });

  it('o que o driver entrega fora do que é número não entra na conta, e o turno de conversa do bot não mexe em tarefa nenhuma', async () => {
    let agora = 0;
    const s = await montar({ relogio: () => agora });
    const { bot, tarefa } = await s.prepararTarefa();
    await s.mover(tarefa.id);
    agora += 250;
    await s.terminar(s.motor[0], { uso: { custoUsd: Number.NaN, tokensEntrada: -5, tokensSaida: 1.5 } });
    const concluida = await s.tarefaAgora(tarefa.id);
    expect(concluida.gasto).toEqual({ ...GASTO_ZERADO, duracaoMs: 250 });

    expect((await s.conversar(bot.id)).status).toBe(201);
    agora += 9000;
    await s.terminar(s.motor[1], { uso: { custoUsd: 3, tokensEntrada: 3, tokensSaida: 3 } });
    expect(await s.tarefaAgora(tarefa.id)).toEqual(concluida);
  });
});

/** Uma pergunta que chegou ao juiz dirigido: o teste responde, faz o turno falhar ou o deixa sem resposta. */
interface PerguntaAoJuiz {
  pergunta: Pergunta;
  /** Abortado quando o prazo do juiz vence ou quando o servidor sai. */
  sinal: AbortSignal;
  /** O turno do juiz termina com esta resposta crua. */
  responder: (bruto: unknown) => void;
  /** O turno do juiz termina sem resposta. */
  falhar: () => void;
}

/**
 * Juiz só de teste, que o teste dirige. Por padrão o turno dele termina, sem resposta, quando o
 * servidor o manda parar, como o do juiz de verdade; com `paraAoSerMandado: false` ele segue até o
 * teste terminá-lo, como um processo que demora a sair.
 */
function criarJuizDirigido(opcoes: { prazoMs?: number; paraAoSerMandado?: boolean } = {}) {
  const perguntas: PerguntaAoJuiz[] = [];
  const juiz: Decisor = {
    id: 'juiz:dirigido',
    prazoMs: opcoes.prazoMs ?? 5000,
    decidir: (pergunta, sinal) =>
      new Promise<unknown>((ok, erro) => {
        const falhar = (): void => erro(new Error('o turno do juiz não terminou completo'));
        perguntas.push({ pergunta, sinal, responder: ok, falhar });
        if (opcoes.paraAoSerMandado ?? true) sinal.addEventListener('abort', falhar, { once: true });
      }),
  };
  /** A pergunta de número `indice`, esperada até chegar: a esteira pergunta logo depois do fim do turno, não dentro dele. */
  const pergunta = async (indice: number): Promise<PerguntaAoJuiz> => {
    await esperar(() => perguntas.length > indice);
    return perguntas[indice]!;
  };
  return { juiz, perguntas, pergunta };
}

describe('a revisão da entrega', () => {
  type Servidor = Awaited<ReturnType<typeof montar>>;
  const interna = (s: Servidor, id: string) => obterTarefa(s.banco, id)!;

  /** Um bot, um ambiente e uma tarefa cujo template pede a revisão do juiz, já rodando. */
  const rodarComRevisao = async (s: Servidor, corpo: Record<string, unknown> = {}, nome = 'Scout') => {
    const template = await s.criarTemplate({ nome: `Revisado ${nome}`, instrucoes: 'Escreva o teste antes.', revisao: 'juiz' });
    const bot = await s.criarBot(nome);
    const ambienteId = await s.criarAmbiente(nome);
    const tarefa = await s.criarTarefa(ambienteId, { botId: bot.id, templateId: template.id, titulo: 'Trocar o rodapé', ...corpo });
    const indice = s.motor.length;
    expect((await s.mover(tarefa.id)).coluna).toBe('rodando');
    return { bot, ambienteId, tarefa, template, turno: s.motor[indice]! };
  };

  it('a entrega de uma tarefa cujo template pede revisão vai ao juiz, que não segura bot nem ambiente, e a aprovada termina em Concluída', async () => {
    const j = criarJuizDirigido();
    const s = await montar({ juiz: j.juiz });
    const { bot, ambienteId, tarefa, turno } = await rodarComRevisao(s, { descricao: 'No fim da página.' });
    expect(j.perguntas).toHaveLength(0);
    await s.terminar(turno, { texto: 'Troquei o rodapé.', sessao: 'conversa-1' });

    const emRevisao = await s.tarefaAgora(tarefa.id);
    expect(emRevisao).toMatchObject({ coluna: 'revisao', desfecho: 'completa', tentativas: 1 });
    expect(await s.ocupacao()).toEqual({ Scout: [false, null] });
    expect(s.turnos.ambienteOcupado(ambienteId)).toBe(false);
    const { pergunta } = await j.pergunta(0);
    expect(pergunta).toMatchObject({ tipo: 'escolha', enunciado: 'A entrega atende ao que a tarefa pede?' });
    for (const trecho of ['Trocar o rodapé', 'No fim da página.', 'Revisado Scout', 'Escreva o teste antes.', 'Troquei o rodapé.']) {
      expect(pergunta.contexto, trecho).toContain(trecho);
    }

    // Enquanto o juiz decide, a pessoa não mexe na tarefa, e não há turno dela para parar.
    for (const para of ['concluida', 'pronta', 'backlog']) {
      expect(await s.erroDe(await s.pedir(`/v1/tarefas/${tarefa.id}/mover`, { corpo: { para } }))).toEqual([409, 'tarefa_em_revisao']);
    }
    expect(await s.erroDe(await s.pedir(`/v1/tarefas/${tarefa.id}`, { metodo: 'PATCH', corpo: { titulo: 'Outro' } }))).toEqual([409, 'tarefa_em_revisao']);
    expect(await s.erroDe(await s.pedir(`/v1/tarefas/${tarefa.id}/arquivar`, { metodo: 'POST' }))).toEqual([409, 'tarefa_em_revisao']);
    expect(await s.erroDe(await s.pedir(`/v1/tarefas/${tarefa.id}/parar`, { metodo: 'POST' }))).toEqual([409, 'sem_turno_ativo']);
    expect(await s.tarefaAgora(tarefa.id)).toEqual(emRevisao);
    // O bot está livre para outro trabalho, e outra rodada da esteira não pergunta de novo.
    expect((await s.conversar(bot.id)).status).toBe(201);
    await s.terminar(s.motor[1]);
    s.esteira.despachar();
    await pausa(0);
    expect(j.perguntas).toHaveLength(1);

    const desde = s.eventos.length;
    j.perguntas[0]!.responder({ resposta: 'aprovada', motivo: 'O rodapé foi trocado.' });
    await esperar(() => interna(s, tarefa.id).coluna === 'concluida');
    const concluida = await s.tarefaAgora(tarefa.id);
    expect(concluida).toMatchObject({ coluna: 'concluida', desfecho: 'completa', tentativas: 1 });
    expect(interna(s, tarefa.id)).toMatchObject({ sessaoMotor: 'conversa-1', reprovacoes: 0, notaDaRevisao: null });
    expect(await s.passagensComNota(tarefa.id)).toEqual([
      [null, 'backlog', 'criada', null],
      ['backlog', 'pronta', 'pessoa', null],
      ['pronta', 'rodando', 'fila', null],
      ['rodando', 'revisao', 'turno_completo', null],
      ['revisao', 'concluida', 'revisao_aprovada', 'O rodapé foi trocado.'],
    ]);
    expect(s.eventos.slice(desde)).toEqual([{ tipo: 'tarefa_salva', tarefa: concluida }]);
    // A revisão não rodou turno de bot nenhum.
    expect(s.motor).toHaveLength(2);
  });

  it('a reprovada volta pela fila e roda de novo na mesma conversa, com o comentário do revisor na frente do pedido; aprovada depois, conclui', async () => {
    const j = criarJuizDirigido();
    const s = await montar({ juiz: j.juiz });
    const { tarefa, turno } = await rodarComRevisao(s);
    const prontaEm = interna(s, tarefa.id).prontaEm;
    await s.terminar(turno, { texto: 'Troquei o rodapé.', sessao: 'conversa-1' });

    (await j.pergunta(0)).responder({ resposta: 'reprovada', motivo: 'Falta o teste do rodapé.' });
    await esperar(() => s.motor.length === 2);
    const segunda = s.motor[1]!.pedido;
    expect(segunda.sessao).toBe('conversa-1');
    expect(segunda.texto).not.toContain('outro modelo');
    expect(segunda.texto).toBe(
      `${AVISO_DE_NOVA_TENTATIVA}\n\n${AVISO_DE_REVISAO}\n\nComentário do revisor:\nFalta o teste do rodapé.\n\nPedido da tarefa:\nTrocar o rodapé`,
    );
    // Começar a tentativa apaga o que a revisão apontou, que o texto já levou. A conta de reprovações e o lugar na fila ficam.
    expect(interna(s, tarefa.id)).toMatchObject({ coluna: 'rodando', tentativas: 2, reprovacoes: 1, notaDaRevisao: null, prontaEm });
    expect((await s.mensagensDaTarefa(tarefa.id)).mensagens.at(-2)).toMatchObject({ papel: 'usuario', texto: segunda.texto });

    await s.terminar(s.motor[1], { texto: 'Agora com o teste.', sessao: 'conversa-2' });
    // O juiz julga a entrega da tentativa que acabou, não a anterior.
    const { pergunta } = await j.pergunta(1);
    expect(pergunta.contexto).toContain('Agora com o teste.');
    expect(pergunta.contexto).not.toContain('Troquei o rodapé.');
    j.perguntas[1]!.responder({ resposta: 'aprovada', motivo: 'Agora está completo.' });
    await esperar(() => interna(s, tarefa.id).coluna === 'concluida');
    expect(interna(s, tarefa.id)).toMatchObject({ desfecho: 'completa', tentativas: 2, reprovacoes: 0, sessaoMotor: 'conversa-2' });
    expect((await s.passagensComNota(tarefa.id)).slice(3)).toEqual([
      ['rodando', 'revisao', 'turno_completo', null],
      ['revisao', 'pronta', 'revisao_reprovada', 'Falta o teste do rodapé.'],
      ['pronta', 'rodando', 'fila', null],
      ['rodando', 'revisao', 'turno_completo', null],
      ['revisao', 'concluida', 'revisao_aprovada', 'Agora está completo.'],
    ]);
  });

  it('duas reprovações seguidas param na pessoa, que manda rodar de novo com o comentário ou aprova', async () => {
    const j = criarJuizDirigido();
    const s = await montar({ juiz: j.juiz });
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno);
    (await j.pergunta(0)).responder({ resposta: 'reprovada', motivo: 'Falta o teste.' });
    await esperar(() => s.motor.length === 2);
    await s.terminar(s.motor[1]);
    const desde = s.eventos.length;
    (await j.pergunta(1)).responder({ resposta: 'reprovada', motivo: 'Ainda falta o teste.' });
    await esperar(() => interna(s, tarefa.id).desfecho === 'revisao_sem_acordo');

    const parada = await s.tarefaAgora(tarefa.id);
    expect(parada).toMatchObject({ coluna: 'revisao', desfecho: 'revisao_sem_acordo', tentativas: 2 });
    expect((await s.passagensComNota(tarefa.id)).at(-1)).toEqual(['revisao', 'revisao', 'revisao_sem_acordo', 'Ainda falta o teste.']);
    expect(s.eventos.slice(desde)).toEqual([{ tipo: 'tarefa_salva', tarefa: parada }]);
    // Nada roda de novo sozinho, e o juiz não é perguntado outra vez.
    s.esteira.despachar();
    await pausa(0);
    expect([s.motor.length, j.perguntas.length]).toEqual([2, 2]);

    // A pessoa manda rodar de novo: a tentativa leva o comentário da última reprovação, e a conta recomeça.
    expect((await s.mover(tarefa.id, 'pronta')).coluna).toBe('rodando');
    expect(s.motor[2]!.pedido.texto).toContain('Comentário do revisor:\nAinda falta o teste.');
    expect(interna(s, tarefa.id)).toMatchObject({ tentativas: 3, reprovacoes: 0, notaDaRevisao: null });
    await s.terminar(s.motor[2]);
    // Com a conta zerada, uma reprovação volta pela fila em vez de parar na pessoa.
    (await j.pergunta(2)).responder({ resposta: 'reprovada', motivo: 'Falta pouco.' });
    await esperar(() => s.motor.length === 4);
    await s.terminar(s.motor[3]);
    (await j.pergunta(3)).responder({ resposta: 'reprovada', motivo: 'Quase.' });
    await esperar(() => interna(s, tarefa.id).desfecho === 'revisao_sem_acordo');

    // E a pessoa aprova: a entrega vai para Concluída por decisão dela.
    const aprovada = await s.mover(tarefa.id, 'concluida', 4);
    expect(aprovada).toMatchObject({ coluna: 'concluida', desfecho: 'completa', tentativas: 4 });
    expect((await s.passagensComNota(tarefa.id)).at(-1)).toEqual(['revisao', 'concluida', 'pessoa', null]);
    expect(interna(s, tarefa.id)).toMatchObject({ reprovacoes: 0, notaDaRevisao: null });
    expect(s.eventos.at(-1)).toEqual({ tipo: 'tarefa_salva', tarefa: aprovada });
    // De Concluída não há saída, e Concluída não é destino de quem não está em Revisão.
    expect(await s.erroDe(await s.pedir(`/v1/tarefas/${tarefa.id}/mover`, { corpo: { para: 'pronta' } }))).toEqual([409, 'movimento_invalido']);
    const outra = await s.criarTarefa(tarefa.ambienteId, { botId: tarefa.botId, titulo: 'No Backlog' });
    expect(await s.erroDe(await s.pedir(`/v1/tarefas/${outra.id}/mover`, { corpo: { para: 'concluida' } }))).toEqual([409, 'movimento_invalido']);
  });

  it.each<[string, (feita: PerguntaAoJuiz) => void, string]>([
    ['responde fora do esquema', (feita) => feita.responder({ resposta: 'talvez', motivo: 'texto cru do motor' }), NOTAS_SEM_DECISAO.fora_do_esquema],
    [
      'aprova com um campo a mais',
      (feita) => feita.responder({ resposta: 'aprovada', motivo: 'texto cru do motor', extra: true }),
      NOTAS_SEM_DECISAO.fora_do_esquema,
    ],
    ['aprova sem dizer o motivo', (feita) => feita.responder({ resposta: 'aprovada', motivo: '  ' }), NOTAS_SEM_DECISAO.fora_do_esquema],
    ['responde algo ilegível', (feita) => feita.responder('texto cru do motor, que não é JSON'), NOTAS_SEM_DECISAO.ilegivel],
    ['termina sem resposta', (feita) => feita.responder(undefined), NOTAS_SEM_DECISAO.ilegivel],
    ['falha', (feita) => feita.falhar(), NOTAS_SEM_DECISAO.falha],
  ])('o juiz que %s deixa a revisão sem decisão: a tarefa espera a pessoa, e nada vira aprovação', async (_caso, agir, nota) => {
    const j = criarJuizDirigido();
    const s = await montar({ juiz: j.juiz });
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno);
    agir(await j.pergunta(0));
    await esperar(() => interna(s, tarefa.id).desfecho === 'revisao_sem_decisao');

    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'revisao_sem_decisao', tentativas: 1 });
    expect((await s.passagensComNota(tarefa.id)).slice(3)).toEqual([
      ['rodando', 'revisao', 'turno_completo', null],
      ['revisao', 'revisao', 'revisao_sem_decisao', nota],
    ]);
    // O que o motor escreveu não vai para a nota.
    expect(await (await s.pedir(`/v1/tarefas/${tarefa.id}/passagens`)).text()).not.toContain('texto cru');
    s.esteira.despachar();
    await pausa(0);
    expect([s.motor.length, j.perguntas.length]).toEqual([1, 1]);
  });

  it('o juiz que não responde no prazo é mandado parar, e a revisão fica sem decisão', async () => {
    const j = criarJuizDirigido({ prazoMs: 30 });
    const s = await montar({ juiz: j.juiz });
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno);
    const feita = await j.pergunta(0);
    expect(feita.sinal.aborted).toBe(false);
    await esperar(() => interna(s, tarefa.id).desfecho === 'revisao_sem_decisao');
    expect(feita.sinal.aborted).toBe(true);
    expect((await s.passagensComNota(tarefa.id)).at(-1)).toEqual(['revisao', 'revisao', 'revisao_sem_decisao', NOTAS_SEM_DECISAO.atrasada]);
  });

  it('da revisão sem decisão, a pessoa manda rodar de novo, manda ao Backlog, edita ou arquiva', async () => {
    const j = criarJuizDirigido();
    const s = await montar({ juiz: j.juiz });
    const semDecisao = async (nome: string): Promise<Tarefa> => {
      const { tarefa, turno } = await rodarComRevisao(s, {}, nome);
      const indice = j.perguntas.length;
      await s.terminar(turno, { sessao: `conversa-${nome}` });
      (await j.pergunta(indice)).falhar();
      await esperar(() => interna(s, tarefa.id).desfecho === 'revisao_sem_decisao');
      return tarefa;
    };

    const deNovo = await semDecisao('Um');
    const indice = s.motor.length;
    expect(await s.mover(deNovo.id, 'pronta')).toMatchObject({ coluna: 'rodando', tentativas: 2, desfecho: null });
    // Sem reprovação, não há comentário: é uma tentativa nova como outra qualquer, na mesma conversa.
    expect(s.motor[indice]!.pedido).toMatchObject({ texto: `${AVISO_DE_NOVA_TENTATIVA}\n\nTrocar o rodapé`, sessao: 'conversa-Um' });
    expect((await s.passagens(deNovo.id)).slice(-2)).toEqual([
      ['revisao', 'pronta', 'pessoa'],
      ['pronta', 'rodando', 'fila'],
    ]);

    const aoBacklog = await semDecisao('Dois');
    expect(await s.mover(aoBacklog.id, 'backlog')).toMatchObject({ coluna: 'backlog', desfecho: 'revisao_sem_decisao', tentativas: 1 });
    expect((await s.passagens(aoBacklog.id)).at(-1)).toEqual(['revisao', 'backlog', 'pessoa']);

    const editada = await s.pedir(`/v1/tarefas/${aoBacklog.id}`, { metodo: 'PATCH', corpo: { descricao: 'Com o teste.' } });
    expect(editada.status).toBe(200);
    expect(EsquemaTarefa.parse(await editada.json())).toMatchObject({ coluna: 'backlog', desfecho: 'revisao_sem_decisao', descricao: 'Com o teste.' });
    const arquivada = await semDecisao('Tres');
    const resposta = await s.pedir(`/v1/tarefas/${arquivada.id}/arquivar`, { metodo: 'POST' });
    expect(resposta.status).toBe(200);
    expect(EsquemaTarefa.parse(await resposta.json())).toMatchObject({
      coluna: 'revisao',
      desfecho: 'revisao_sem_decisao',
      arquivadaEm: expect.any(Number) as number,
    });
    // A edição no Backlog aguarda a pessoa mandar a tarefa à fila.
    await pausa(0);
    expect(j.perguntas).toHaveLength(3);
  });

  it('a entrega que não cabe na pergunta vai à pessoa sem o juiz ser perguntado', async () => {
    const j = criarJuizDirigido();
    const s = await montar({ juiz: j.juiz });
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno, { texto: 'e'.repeat(LIMITES_DA_DECISAO.contexto) });

    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'revisao_sem_decisao', tentativas: 1 });
    expect((await s.passagensComNota(tarefa.id)).slice(3)).toEqual([
      ['rodando', 'revisao', 'turno_completo', null],
      ['revisao', 'revisao', 'revisao_sem_decisao', NOTAS_SEM_DECISAO.naoCoube],
    ]);
    await pausa(0);
    expect(j.perguntas).toHaveLength(0);
    // A entrega ficou inteira na tarefa: é a pessoa quem a lê.
    expect((await s.mensagensDaTarefa(tarefa.id)).mensagens.at(-1)?.texto).toHaveLength(LIMITES_DA_DECISAO.contexto);
    // Nenhuma vaga ficou presa.
    expect((await s.mover(tarefa.id, 'pronta')).coluna).toBe('rodando');
  });

  it('o pedido que acompanha uma entrega fica protegido de edição antes e depois do aceite', async () => {
    const s = await montar();
    const { tarefa, turno } = await rodarComRevisao(s, { descricao: 'Pedido original' });
    await s.terminar(turno, { texto: 'Entrega original' });
    const vista = await s.tarefaAgora(tarefa.id);
    expect(vista.coluna).toBe('revisao');
    const editar = (corpo: unknown) => s.pedir(`/v1/tarefas/${tarefa.id}`, { metodo: 'PATCH', corpo });
    const tentarTroca = async () => {
      const antes = await s.tarefaAgora(tarefa.id);
      const eventos = s.eventos.length;
      for (const corpo of [{ titulo: 'Outro' }, { descricao: 'Pedido novo', prioridade: 0 }, { templateId: null }, { templateId: 'tplrevisor000001' }]) {
        const resposta = await editar(corpo);
        expect(resposta.status).toBe(409);
        expect(await s.erroDe(resposta)).toEqual([409, 'pedido_da_entrega_bloqueado']);
      }
      expect(await s.tarefaAgora(tarefa.id)).toEqual(antes);
      expect(s.eventos).toHaveLength(eventos);
    };
    await tentarTroca();
    const prioridade = await editar({ titulo: vista.titulo, descricao: vista.descricao, templateId: vista.templateId, prioridade: 3 });
    expect(EsquemaTarefa.parse(await prioridade.json())).toMatchObject({ coluna: 'revisao', prioridade: 3 });
    expect(await s.mover(tarefa.id, 'concluida', vista.tentativas)).toMatchObject({
      titulo: vista.titulo, descricao: vista.descricao, templateId: vista.templateId, prioridade: 3, coluna: 'concluida',
    });
    await tentarTroca();
  });

  it('a aprovação da primeira entrega não conclui a segunda, nem com o pedido antigo sem tentativa', async () => {
    const s = await montar();
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno, { texto: 'Primeira' });
    const vista = await s.tarefaAgora(tarefa.id);
    expect(vista).toMatchObject({ coluna: 'revisao', tentativas: 1 });
    await s.mover(tarefa.id);
    await s.terminar(s.motor[1], { texto: 'Outra entrega' });
    const aprovar = (tentativa?: number) => s.pedir(`/v1/tarefas/${tarefa.id}/mover`, { corpo: { para: 'concluida', tentativa } });
    const antes = await s.passagens(tarefa.id);
    for (const tentativa of [vista.tentativas, undefined, 3]) {
      const resposta = await aprovar(tentativa);
      expect(resposta.status).toBe(409);
      expect(await s.erroDe(resposta)).toEqual([409, 'entrega_desatualizada']);
    }
    expect(await s.passagens(tarefa.id)).toEqual(antes);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'revisao', tentativas: 2 });
    expect((await aprovar(2)).status).toBe(200);
    expect((await s.tarefaAgora(tarefa.id)).coluna).toBe('concluida');
  });

  it('num servidor sem juiz, a revisão vai direto à pessoa', async () => {
    const s = await montar();
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'revisao_sem_decisao' });
    expect((await s.passagensComNota(tarefa.id)).at(-1)).toEqual(['revisao', 'revisao', 'revisao_sem_decisao', NOTAS_SEM_DECISAO.semJuiz]);
    expect((await s.mover(tarefa.id, 'concluida')).coluna).toBe('concluida');
  });

  it('sem template, ou com um template que não pede revisão, a tarefa completa vai direto para Concluída, e vale o que o template diz no fim do turno', async () => {
    const j = criarJuizDirigido();
    const s = await montar({ juiz: j.juiz });
    const bot = await s.criarBot();
    const ambienteId = await s.criarAmbiente();
    const rodar = async (templateId: string | null): Promise<Tarefa> => {
      const tarefa = await s.criarTarefa(ambienteId, { botId: bot.id, templateId, titulo: 'Tarefa' });
      expect((await s.mover(tarefa.id)).coluna).toBe('rodando');
      return tarefa;
    };
    for (const templateId of [null, 'tplprogramador01']) {
      const tarefa = await rodar(templateId);
      await s.terminar(s.motor.at(-1));
      expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'concluida', desfecho: 'completa' });
      expect((await s.passagens(tarefa.id)).at(-1)).toEqual(['rodando', 'concluida', 'turno_completo']);
    }

    // O template que deixa de pedir revisão com a tarefa rodando: a entrega não vai ao juiz.
    const template = await s.criarTemplate({ nome: 'Muda no meio', instrucoes: '', revisao: 'juiz' });
    const deixaDePedir = await rodar(template.id);
    expect((await s.pedir(`/v1/templates/${template.id}`, { metodo: 'PATCH', corpo: { revisao: 'nenhuma' } })).status).toBe(200);
    await s.terminar(s.motor.at(-1));
    expect((await s.tarefaAgora(deixaDePedir.id)).coluna).toBe('concluida');
    await pausa(0);
    expect(j.perguntas).toHaveLength(0);

    // E o que passa a pedir: vai.
    const passaAPedir = await rodar(template.id);
    expect((await s.pedir(`/v1/templates/${template.id}`, { metodo: 'PATCH', corpo: { revisao: 'juiz' } })).status).toBe(200);
    await s.terminar(s.motor.at(-1));
    expect(await s.tarefaAgora(passaAPedir.id)).toMatchObject({ coluna: 'revisao', desfecho: 'completa' });
    await j.pergunta(0);
  });

  it('o turno do juiz ocupa uma vaga do limite: com ela tomada, nem tarefa nem conversa começam, e a fila anda quando ele termina', async () => {
    const j = criarJuizDirigido();
    const s = await montar({ limite: 1, juiz: j.juiz });
    const { tarefa, turno } = await rodarComRevisao(s);
    const outroBot = await s.criarBot('Outro');
    const outra = await s.criarTarefa(await s.criarAmbiente('Outro'), { botId: outroBot.id, titulo: 'Outra' });
    // A única vaga é da tarefa que roda.
    expect((await s.mover(outra.id)).coluna).toBe('pronta');

    await s.terminar(turno);
    await j.pergunta(0);
    // A vaga que o turno soltou ficou com o juiz: a revisão vem antes da fila.
    expect(await s.tarefaAgora(outra.id)).toMatchObject({ coluna: 'pronta', tentativas: 0 });
    expect(s.motor).toHaveLength(1);
    expect(await s.erroDe(await s.conversar(outroBot.id))).toEqual([429, 'limite_de_turnos']);

    j.perguntas[0]!.responder({ resposta: 'aprovada', motivo: 'Feito.' });
    await esperar(() => s.motor.length === 2);
    expect((await s.tarefaAgora(tarefa.id)).coluna).toBe('concluida');
    expect(await s.tarefaAgora(outra.id)).toMatchObject({ coluna: 'rodando', tentativas: 1 });
  });

  it('a reprovada, com a única vaga ainda no juiz, espera em Pronta e roda quando a vaga volta', async () => {
    const j = criarJuizDirigido();
    const s = await montar({ limite: 1, juiz: j.juiz });
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno);
    (await j.pergunta(0)).responder({ resposta: 'reprovada', motivo: 'Falta o teste.' });
    await esperar(() => s.motor.length === 2);
    expect(interna(s, tarefa.id)).toMatchObject({ coluna: 'rodando', tentativas: 2, reprovacoes: 1 });
    expect((await s.passagens(tarefa.id)).slice(-2)).toEqual([
      ['revisao', 'pronta', 'revisao_reprovada'],
      ['pronta', 'rodando', 'fila'],
    ]);
  });

  it('a vaga do juiz só volta quando o turno dele termina de fato, mesmo depois de o prazo vencer', async () => {
    const j = criarJuizDirigido({ prazoMs: 30, paraAoSerMandado: false });
    const s = await montar({ limite: 1, juiz: j.juiz });
    const { bot, tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno);
    const feita = await j.pergunta(0);
    await esperar(() => interna(s, tarefa.id).desfecho === 'revisao_sem_decisao');
    expect(feita.sinal.aborted).toBe(true);
    // O veredito já saiu, mas o processo do juiz ainda roda: a vaga é dele, e nada começa.
    expect(await s.erroDe(await s.conversar(bot.id))).toEqual([429, 'limite_de_turnos']);
    expect(await s.mover(tarefa.id, 'pronta')).toMatchObject({ coluna: 'pronta', tentativas: 1 });

    // Quando o turno do juiz acaba, a vaga volta e a fila anda.
    feita.falhar();
    await esperar(() => s.motor.length === 2);
    expect(interna(s, tarefa.id)).toMatchObject({ coluna: 'rodando', tentativas: 2 });
  });

  it('sem vaga, a revisão espera, e o juiz só é perguntado quando um turno termina', async () => {
    const j = criarJuizDirigido();
    const s = await montar({ limite: 1, juiz: j.juiz });
    const template = await s.criarTemplate({ nome: 'Com juiz', revisao: 'juiz' });
    const { tarefa } = await s.prepararTarefa({ templateId: template.id });
    const outroBot = await s.criarBot('Outro');
    expect((await s.conversar(outroBot.id)).status).toBe(201);
    // Estado posto à mão: o fim de um turno sempre solta a vaga que a revisão dele usa, então só um
    // banco que já chega com a tarefa à espera do juiz mostra a revisão esperando por vaga.
    s.banco.prepare("UPDATE tarefas SET coluna = 'revisao', desfecho = 'completa', tentativas = 1 WHERE id = ?").run(tarefa.id);
    s.esteira.despachar();
    await pausa(0);
    expect(j.perguntas).toHaveLength(0);
    expect(interna(s, tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'completa' });

    await s.terminar(s.motor[0]);
    (await j.pergunta(0)).responder({ resposta: 'aprovada', motivo: 'Feito.' });
    await esperar(() => interna(s, tarefa.id).coluna === 'concluida');
  });

  it('com o servidor saindo, o turno do juiz é parado e esperado, e nada do que ele devolver é gravado; a partida seguinte leva a tarefa à pessoa', async () => {
    const j = criarJuizDirigido();
    const s = await montar({ juiz: j.juiz });
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno);
    const feita = await j.pergunta(0);
    const passagensAntes = await s.passagensComNota(tarefa.id);

    await s.turnos.pararTodos();
    expect(feita.sinal.aborted).toBe(true);
    await pausa(0);
    // Nenhum veredito foi gravado: a tarefa continua como o fim do turno a deixou.
    expect(interna(s, tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'completa' });
    expect(await s.passagensComNota(tarefa.id)).toEqual(passagensAntes);

    // A partida seguinte, no mesmo banco, como o `main.ts` a faz.
    expect(marcarRevisoesInterrompidas(s.banco)).toBe(1);
    const outroJuiz = criarJuizDirigido();
    const depois = await montar({ banco: s.banco, juiz: outroJuiz.juiz });
    expect(await depois.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'revisao_sem_decisao', tentativas: 1 });
    expect((await depois.passagensComNota(tarefa.id)).at(-1)).toEqual(['revisao', 'revisao', 'partida', NOTAS_SEM_DECISAO.partida]);
    // A revisão não recomeça sozinha, e a esteira não começa parada por causa dela.
    depois.esteira.despachar();
    await pausa(0);
    expect(outroJuiz.perguntas).toHaveLength(0);
    expect(EsquemaEsteira.parse(await (await depois.pedir('/v1/esteira')).json())).toEqual({ andando: true });
    expect((await depois.mover(tarefa.id, 'concluida')).coluna).toBe('concluida');
  });

  it('o veredito que chega depois de o servidor começar a sair não é gravado', async () => {
    const j = criarJuizDirigido({ paraAoSerMandado: false });
    const s = await montar({ juiz: j.juiz });
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno);
    const feita = await j.pergunta(0);
    // O juiz não para a tempo: a saída não espera por ele além do prazo.
    await s.turnos.pararTodos(5);
    feita.responder({ resposta: 'aprovada', motivo: 'Chegou tarde.' });
    await pausa(10);
    expect(interna(s, tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'completa' });
    expect(await (await s.pedir(`/v1/tarefas/${tarefa.id}/passagens`)).text()).not.toContain('Chegou tarde');
  });

  it('o turno do juiz soma na conta da tarefa que ele revisou: quanto a revisão durou e o que o motor informou', async () => {
    let agora = 0;
    const s = await montar({ juizDoMotor: true, relogio: () => agora });
    const { tarefa, turno } = await rodarComRevisao(s);
    agora += 1000;
    await s.terminar(turno, { texto: 'Troquei o rodapé.', uso: { custoUsd: 0.25, tokensEntrada: 100, tokensSaida: 40 } });

    // O turno do juiz é um turno do motor, sem ferramentas e preso ao esquema. Enquanto ele roda, a conta é só a da tentativa.
    await esperar(() => s.motor.length === 2);
    const primeiroDoJuiz = s.motor[1]!;
    expect(primeiroDoJuiz.pedido.saida).toBeDefined();
    expect(primeiroDoJuiz.pedido.texto).toContain('Troquei o rodapé.');
    expect((await s.tarefaAgora(tarefa.id)).gasto).toEqual({ duracaoMs: 1000, custoUsd: 0.25, tokensEntrada: 100, tokensSaida: 40 });

    agora += 200;
    const desde = s.eventos.length;
    primeiroDoJuiz.terminar({
      texto: '',
      estruturada: { resposta: 'reprovada', motivo: 'Falta o teste.' },
      uso: { custoUsd: 0.125, tokensEntrada: 30, tokensSaida: 5 },
    });
    // A reprovada volta a rodar, já com a conta do juiz: ela entrou junto com o veredito.
    await esperar(() => s.motor.length === 3);
    const reprovada = s.eventos.slice(desde).find((evento) => evento.tipo === 'tarefa_salva');
    expect(reprovada).toMatchObject({ tarefa: { coluna: 'pronta', gasto: { duracaoMs: 1200, custoUsd: 0.375, tokensEntrada: 130, tokensSaida: 45 } } });

    // A segunda tentativa e o segundo turno do juiz não informam gasto: só a duração anda.
    agora += 400;
    await s.terminar(s.motor[2], { texto: 'Agora com o teste.' });
    await esperar(() => s.motor.length === 4);
    agora += 100;
    s.motor[3]!.terminar({ texto: '', estruturada: { resposta: 'aprovada', motivo: 'Agora está completo.' } });
    await esperar(() => interna(s, tarefa.id).coluna === 'concluida');
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({
      coluna: 'concluida',
      tentativas: 2,
      gasto: { duracaoMs: 1700, custoUsd: 0.375, tokensEntrada: 130, tokensSaida: 45 },
    });
  });

  it('o turno do juiz que falha gasta do mesmo jeito, e a conta entra com a revisão sem decisão', async () => {
    let agora = 0;
    const s = await montar({ juizDoMotor: true, relogio: () => agora });
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno);
    await esperar(() => s.motor.length === 2);
    agora += 350;
    s.motor[1]!.terminar({ estado: 'falhou', texto: 'limite de uso', uso: { custoUsd: 0.5, tokensEntrada: 20, tokensSaida: 0 } });
    await esperar(() => interna(s, tarefa.id).desfecho === 'revisao_sem_decisao');
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({
      coluna: 'revisao',
      gasto: { duracaoMs: 350, custoUsd: 0.5, tokensEntrada: 20, tokensSaida: 0 },
    });
    expect((await s.passagensComNota(tarefa.id)).at(-1)).toEqual(['revisao', 'revisao', 'revisao_sem_decisao', NOTAS_SEM_DECISAO.falha]);
  });

  it('do juiz que estoura o prazo, a espera entra na conta, e o uso que ele informa depois de a revisão estar gravada não entra', async () => {
    let agora = 0;
    const j = criarJuizDirigido({ prazoMs: 30, paraAoSerMandado: false });
    const s = await montar({ juiz: j.juiz, relogio: () => agora });
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno);
    const feita = await j.pergunta(0);
    agora += 120_000;
    await esperar(() => interna(s, tarefa.id).desfecho === 'revisao_sem_decisao');
    const semDecisao = await s.tarefaAgora(tarefa.id);
    expect(semDecisao.gasto).toEqual({ ...GASTO_ZERADO, duracaoMs: 120_000 });

    // O processo do juiz termina depois, e só então diz o que gastou.
    agora += 3000;
    s.esteira.anotarUsoDoJuiz(feita.pergunta, { custoUsd: 0.5, tokensEntrada: 30, tokensSaida: 10 });
    feita.falhar();
    await pausa(10);
    expect(await s.tarefaAgora(tarefa.id)).toEqual(semDecisao);
  });

  it('o gasto do turno do juiz se perde com o veredito descartado e com o servidor saindo', async () => {
    const uso = { custoUsd: 0.5, tokensEntrada: 30, tokensSaida: 10 };
    // A queda: a partida seguinte levou a tarefa à pessoa, e o juiz do processo antigo responde depois.
    let agora = 0;
    const j = criarJuizDirigido({ paraAoSerMandado: false });
    const antes = await montar({ juiz: j.juiz, relogio: () => agora });
    const { tarefa, turno } = await rodarComRevisao(antes);
    agora += 800;
    await antes.terminar(turno);
    const feita = await j.pergunta(0);
    expect(marcarRevisoesInterrompidas(antes.banco)).toBe(1);
    const daPartida = interna(antes, tarefa.id);
    expect(daPartida.gasto).toEqual({ ...GASTO_ZERADO, duracaoMs: 800 });
    agora += 500;
    antes.esteira.anotarUsoDoJuiz(feita.pergunta, uso);
    feita.responder({ resposta: 'aprovada', motivo: 'Chegou tarde.' });
    await pausa(10);
    expect(interna(antes, tarefa.id)).toEqual(daPartida);

    // A saída: o veredito que chega com o servidor saindo não é gravado, e a conta do turno vai com ele.
    const outro = criarJuizDirigido({ paraAoSerMandado: false });
    const s = await montar({ juiz: outro.juiz, relogio: () => agora });
    const segunda = await rodarComRevisao(s);
    await s.terminar(segunda.turno);
    const outraFeita = await outro.pergunta(0);
    const antesDeSair = interna(s, segunda.tarefa.id);
    await s.turnos.pararTodos(5);
    agora += 500;
    s.esteira.anotarUsoDoJuiz(outraFeita.pergunta, uso);
    outraFeita.responder({ resposta: 'aprovada', motivo: 'Chegou tarde.' });
    await pausa(10);
    expect(interna(s, segunda.tarefa.id)).toEqual(antesDeSair);
  });

  it('na queda no meio de uma revisão, a partida seguinte leva a tarefa à pessoa, e o veredito do processo antigo é descartado', async () => {
    const j = criarJuizDirigido({ paraAoSerMandado: false });
    const antes = await montar({ juiz: j.juiz });
    const { tarefa, turno } = await rodarComRevisao(antes);
    await antes.terminar(turno);
    const feita = await j.pergunta(0);

    // O servidor cai sem pedido de parada: o que sobra é o banco.
    expect(marcarRevisoesInterrompidas(antes.banco)).toBe(1);
    const s = await montar({ banco: antes.banco, juiz: criarJuizDirigido().juiz });
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'revisao_sem_decisao', tentativas: 1 });
    expect((await s.passagensComNota(tarefa.id)).slice(-2)).toEqual([
      ['rodando', 'revisao', 'turno_completo', null],
      ['revisao', 'revisao', 'partida', NOTAS_SEM_DECISAO.partida],
    ]);

    // O veredito para uma tarefa que não espera mais o juiz não muda nada.
    feita.responder({ resposta: 'aprovada', motivo: 'Chegou tarde.' });
    await pausa(10);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'revisao_sem_decisao' });
    expect(await s.passagensComNota(tarefa.id)).toHaveLength(5);
  });
});

describe('o que espera a pessoa', () => {
  type Servidor = Awaited<ReturnType<typeof montar>>;
  /** Um bot, um ambiente e uma tarefa de um template que pede revisão, já rodando. */
  const rodarComRevisao = async (s: Servidor, nome = 'Scout') => {
    const template = await s.criarTemplate({ nome: `Revisado ${nome}`, instrucoes: 'Escreva o teste antes.', revisao: 'juiz' });
    const bot = await s.criarBot(nome);
    const ambienteId = await s.criarAmbiente(nome);
    const tarefa = await s.criarTarefa(ambienteId, { botId: bot.id, templateId: template.id, titulo: 'Trocar o rodapé' });
    const indice = s.motor.length;
    expect((await s.mover(tarefa.id)).coluna).toBe('rodando');
    return { bot, ambienteId, tarefa, turno: s.motor[indice]! };
  };
  const resumo = async (s: Servidor) => (await s.pendencias()).pendencias.map((pendencia) => [pendencia.tipo, pendencia.tarefaId]);

  it('o pedido de aprovação, a revisão que parou na pessoa e a tarefa que falhou entram na lista e saem dela quando resolvidos', async () => {
    const s = await montar();
    expect(await s.pendencias()).toEqual({ pendencias: [], temMais: false });

    // Um pedido de aprovação de uma tarefa: entra com o bot, a tarefa e o ambiente dela.
    const comPedido = await s.prepararTarefa();
    await s.mover(comPedido.tarefa.id);
    const turnoComPedido = s.motor[0]!;
    const decisao = s.perguntarAoGancho(turnoComPedido, 'Bash', { command: 'echo esteira' });
    await esperar(() => s.eventos.some((evento) => evento.tipo === 'aprovacao_pedida'));
    const pedido = EsquemaListaAprovacoes.parse(await (await s.pedir('/v1/aprovacoes')).json()).aprovacoes[0]!;
    expect((await s.pendencias()).pendencias).toEqual([
      { tipo: 'aprovacao', desde: pedido.criadaEm, botId: comPedido.bot.id, tarefaId: comPedido.tarefa.id, ambienteId: comPedido.ambienteId, aprovacaoId: pedido.id },
    ]);
    // A tarefa que roda, com ou sem pedido, não é pendência: só o pedido é.
    expect((await s.pedir(`/v1/aprovacoes/${pedido.id}`, { corpo: { decisao: 'aprovar' } })).status).toBe(200);
    expect((await decisao).decisao).toBe('allow');
    expect(await resumo(s)).toEqual([]);
    await s.terminar(turnoComPedido);
    expect(await resumo(s)).toEqual([]);

    // Num servidor sem juiz, a revisão para na pessoa na hora.
    const revisada = await rodarComRevisao(s, 'Revisor');
    expect(await resumo(s)).toEqual([]);
    await s.terminar(revisada.turno);
    const naRevisao = (await s.pendencias()).pendencias;
    expect(naRevisao).toMatchObject([{ tipo: 'revisao', botId: revisada.bot.id, tarefaId: revisada.tarefa.id, ambienteId: revisada.ambienteId, aprovacaoId: null }]);
    // O momento é o da passagem que levou a revisão à pessoa.
    const passagens = EsquemaListaPassagens.parse(await (await s.pedir(`/v1/tarefas/${revisada.tarefa.id}/passagens`)).json()).passagens;
    expect(naRevisao[0]!.desde).toBe(passagens.at(-1)!.criadaEm);

    // Uma tarefa cujo turno falha vai a Falhou, e entra depois da revisão.
    const falha = await s.prepararTarefa({ titulo: 'Vai falhar' });
    await s.mover(falha.tarefa.id);
    await s.terminar(s.motor.at(-1), { estado: 'falhou' });
    expect(await resumo(s)).toEqual([
      ['revisao', revisada.tarefa.id],
      ['falhou', falha.tarefa.id],
    ]);

    // A pessoa aprova a entrega e arquiva a que falhou: as duas saem.
    expect((await s.mover(revisada.tarefa.id, 'concluida')).coluna).toBe('concluida');
    expect(await resumo(s)).toEqual([['falhou', falha.tarefa.id]]);
    expect((await s.pedir(`/v1/tarefas/${falha.tarefa.id}/arquivar`, { metodo: 'POST' })).status).toBe(200);
    expect(await s.pendencias()).toEqual({ pendencias: [], temMais: false });
  });

  it('a tarefa que falhou e a pessoa manda de novo sai da lista; a que espera o juiz não entra', async () => {
    const j = criarJuizDaLista();
    const s = await montar({ juiz: j.juiz });
    const falha = await s.prepararTarefa();
    await s.mover(falha.tarefa.id);
    await s.terminar(s.motor[0], { estado: 'falhou' });
    expect(await resumo(s)).toEqual([['falhou', falha.tarefa.id]]);
    expect((await s.mover(falha.tarefa.id)).coluna).toBe('rodando');
    expect(await resumo(s)).toEqual([]);
    await s.terminar(s.motor[1]);

    const revisada = await rodarComRevisao(s, 'Revisor');
    await s.terminar(revisada.turno);
    await esperar(() => j.perguntas.length === 1);
    expect(await s.tarefaAgora(revisada.tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'completa' });
    expect(await resumo(s)).toEqual([]);
    j.perguntas[0]!({ resposta: 'aprovada', motivo: 'Está completo.' });
    await esperar(() => obterTarefa(s.banco, revisada.tarefa.id)!.coluna === 'concluida');
    expect(await resumo(s)).toEqual([]);
  });

  it('a esteira parada depois de uma partida é uma pendência, com o momento da partida, até a pessoa retomar', async () => {
    const antes = await montar();
    const { bot, tarefa } = await antes.prepararTarefa();
    // A tarefa fica em Pronta porque o servidor de antes saiu com o bot dela ocupado.
    expect((await antes.conversar(bot.id)).status).toBe(201);
    expect((await antes.mover(tarefa.id)).coluna).toBe('pronta');
    expect(antes.esteira!.paradaDesde()).toBeNull();
    await antes.turnos.pararTodos();

    const s = await montar({ banco: antes.banco, agora: () => 1_765_000_000_000 });
    expect(s.esteira!.paradaDesde()).toBe(1_765_000_000_000);
    expect((await s.pendencias()).pendencias).toEqual([
      { tipo: 'esteira_parada', desde: 1_765_000_000_000, botId: null, tarefaId: null, ambienteId: null, aprovacaoId: null },
    ]);

    expect((await s.pedir('/v1/esteira/retomar', { metodo: 'POST' })).status).toBe(200);
    expect(s.esteira!.paradaDesde()).toBeNull();
    // A tarefa da fila começou: nada mais espera a pessoa.
    expect(await resumo(s)).toEqual([]);
    await s.terminar(s.motor[0]);
  });

  it('a revisão que para na pessoa avisa uma vez, com a tarefa do contrato; a aprovada, a reprovada que volta à fila e a edição da que espera não avisam', async () => {
    const j = criarJuizDaLista();
    const avisadas: Tarefa[] = [];
    const s = await montar({ juiz: j.juiz, aoPararNaPessoa: (tarefa) => avisadas.push(tarefa) });
    const responder = async (indice: number, resposta: 'aprovada' | 'reprovada'): Promise<void> => {
      await esperar(() => j.perguntas.length > indice);
      j.perguntas[indice]!({ resposta, motivo: 'Motivo que não sai no aviso.' });
    };

    // Aprovada: conclui sem avisar ninguém.
    const aprovada = await rodarComRevisao(s, 'Um');
    await s.terminar(aprovada.turno);
    await responder(0, 'aprovada');
    await esperar(() => obterTarefa(s.banco, aprovada.tarefa.id)!.coluna === 'concluida');
    expect(avisadas).toEqual([]);

    // Reprovada uma vez: volta à fila e roda de novo, sem aviso. Reprovada de novo: para na pessoa.
    const reprovada = await rodarComRevisao(s, 'Dois');
    await s.terminar(reprovada.turno);
    await responder(1, 'reprovada');
    await esperar(() => obterTarefa(s.banco, reprovada.tarefa.id)!.coluna === 'rodando');
    expect(avisadas).toEqual([]);
    await s.terminar(s.motor.at(-1));
    await responder(2, 'reprovada');
    await esperar(() => obterTarefa(s.banco, reprovada.tarefa.id)!.desfecho === 'revisao_sem_acordo');
    expect(avisadas).toHaveLength(1);
    // O que chega a quem avisa é a tarefa do contrato: sem a sessão do motor e sem a nota da revisão.
    expect(EsquemaTarefa.parse(avisadas[0])).toEqual(avisadas[0]);
    expect(avisadas[0]).toMatchObject({ id: reprovada.tarefa.id, botId: reprovada.bot.id, coluna: 'revisao', desfecho: 'revisao_sem_acordo' });
    // O aviso sai depois de os apps saberem da mudança.
    expect(s.eventos.at(-1)).toMatchObject({ tipo: 'tarefa_salva', tarefa: { id: reprovada.tarefa.id, desfecho: 'revisao_sem_acordo' } });

    // A pessoa edita a tarefa que espera por ela: os apps são avisados, e nenhum aviso novo sai.
    expect((await s.pedir(`/v1/tarefas/${reprovada.tarefa.id}`, { metodo: 'PATCH', corpo: { prioridade: 3 } })).status).toBe(200);
    expect(avisadas).toHaveLength(1);

    // Sem decisão: o juiz falha, e a revisão para na pessoa com outro aviso.
    const semDecisao = await rodarComRevisao(s, 'Tres');
    await s.terminar(semDecisao.turno);
    await esperar(() => j.falhas.length > 3);
    j.falhas[3]!();
    await esperar(() => obterTarefa(s.banco, semDecisao.tarefa.id)!.desfecho === 'revisao_sem_decisao');
    expect(avisadas.map((tarefa) => [tarefa.id, tarefa.desfecho])).toEqual([
      [reprovada.tarefa.id, 'revisao_sem_acordo'],
      [semDecisao.tarefa.id, 'revisao_sem_decisao'],
    ]);
  });

  it('quem avisa e quebra não desfaz a revisão: a tarefa fica gravada e na lista', async () => {
    const s = await montar({
      aoPararNaPessoa: () => {
        throw new Error('o serviço de aviso quebrou');
      },
    });
    const { tarefa, turno } = await rodarComRevisao(s);
    await s.terminar(turno);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'revisao_sem_decisao' });
    expect(await resumo(s)).toEqual([['revisao', tarefa.id]]);
  });

  it('a tarefa que já esperava a pessoa antes da partida está na lista, e a partida não avisa de novo', async () => {
    const j = criarJuizDaLista();
    const antes = await montar({ juiz: j.juiz });
    const { tarefa, turno } = await rodarComRevisao(antes);
    await antes.terminar(turno);
    await esperar(() => j.perguntas.length === 1);
    // O servidor cai com a entrega no juiz: a partida seguinte a leva à pessoa.
    expect(marcarRevisoesInterrompidas(antes.banco)).toBe(1);

    const avisadas: Tarefa[] = [];
    const s = await montar({ banco: antes.banco, aoPararNaPessoa: (avisada) => avisadas.push(avisada) });
    expect(await resumo(s)).toEqual([['revisao', tarefa.id]]);
    s.esteira!.despachar();
    expect(avisadas).toEqual([]);
  });
});

describe('bot revisor na esteira', () => {
  it('bot revisor no Claude Code lê a pasta do ambiente sob gancho, usa o template do revisor, soma o gasto e não polui a conversa da tarefa', async () => {
    let agora = 1000;
    const s = await montar({ comBotRevisor: true, relogio: () => agora });
    const executor = await s.criarBot('Dev', 'Escreva código limpo.');
    const revisorResposta = await s.pedir('/v1/bots', {
      corpo: { nome: 'Revisor', instrucoes: 'Seja rigoroso.', modelo: 'sonnet', esforco: 'high' },
    });
    expect(revisorResposta.status).toBe(201);
    const revisor = EsquemaBot.parse(await revisorResposta.json());
    const ambienteId = await s.criarAmbiente('Projeto');
    const template = await s.criarTemplate({
      nome: 'Dev com revisor',
      instrucoes: 'Entregue com testes.',
      revisao: 'bot',
      revisorBotId: revisor.id,
      revisorTemplateId: 'tplrevisor000001',
    });

    // O template escolhido como revisor não pode ser apagado enquanto estiver em uso.
    expect(await s.erroDe(await s.pedir('/v1/templates/tplrevisor000001', { metodo: 'DELETE' }))).toEqual([409, 'template_em_uso']);

    const tarefa = await s.criarTarefa(ambienteId, { botId: executor.id, templateId: template.id, titulo: 'Corrigir o login' });
    await s.mover(tarefa.id, 'pronta');
    expect(s.motor).toHaveLength(1);
    agora = 2500;
    await s.terminar(s.motor[0], { texto: 'Corrigido.', uso: { custoUsd: 0.125, tokensEntrada: 100, tokensSaida: 50 } });

    // O bot revisor assumiu o turno de decisão no ambiente, com leitura liberada e instruções combinadas.
    await esperar(() => s.motor.length === 2);
    const revisao = s.motor[1]!;
    expect(revisao.pedido.motor).toBe('claude-code');
    expect(revisao.pedido.modelo).toBe('sonnet');
    expect(revisao.pedido.esforco).toBe('high');
    expect(revisao.pedido.pasta).toBe(pastaDoAmbiente(raiz, ambienteId));
    expect(revisao.pedido.saida?.permitirLeitura).toBe(true);
    expect(revisao.pedido.instrucoes).toContain(INSTRUCOES_DO_REVISOR_COM_LEITURA);
    expect(revisao.pedido.instrucoes).toContain('Seja rigoroso.');
    expect(revisao.pedido.instrucoes).toContain('Revise a entrega da tarefa sem mudar nenhum arquivo.');

    // Enquanto revisa, o bot revisor aparece ocupado e recusa conversa; o ambiente também está ocupado.
    expect(await s.ocupacao()).toEqual({ Dev: [false, null], Revisor: [true, tarefa.id] });
    expect(await s.erroDe(await s.conversar(revisor.id, 'oi'))).toEqual([409, 'turno_em_andamento']);
    // Outra tarefa no mesmo ambiente espera; outra tarefa em outro ambiente com o executor roda livremente.
    const outraNoAmbiente = await s.criarTarefa(ambienteId, { botId: executor.id, titulo: 'Espera o ambiente' });
    await s.mover(outraNoAmbiente.id, 'pronta');
    expect(s.motor).toHaveLength(2);
    // `POST /v1/tarefas/:id/parar` continua recusado em Revisão.
    expect(await s.erroDe(await s.pedir(`/v1/tarefas/${tarefa.id}/parar`, { metodo: 'POST' }))).toEqual([409, 'sem_turno_ativo']);

    // Gancho do bot revisor: lê dentro do ambiente, nega fora, nega escrita e comandos sem criar cartão.
    expect(await s.perguntarAoGancho(revisao, 'Read', { file_path: path.join(pastaDoAmbiente(raiz, ambienteId), 'login.ts') })).toEqual({
      decisao: 'allow',
      motivo: 'leitura dentro da pasta do ambiente',
    });
    expect(await s.perguntarAoGancho(revisao, 'Read', { file_path: path.join(raiz, 'fora.txt') })).toMatchObject({ decisao: 'deny' });
    expect(await s.perguntarAoGancho(revisao, 'Write', { file_path: path.join(pastaDoAmbiente(raiz, ambienteId), 'login.ts'), content: 'x' })).toEqual({
      decisao: 'deny',
      motivo: 'o turno do bot revisor só lê arquivos da pasta do ambiente',
    });
    expect(await s.perguntarAoGancho(revisao, 'Bash', { command: 'rm -rf .' })).toMatchObject({ decisao: 'deny' });
    expect(EsquemaListaAprovacoes.parse(await (await s.pedir('/v1/aprovacoes')).json()).aprovacoes).toEqual([]);

    agora = 3000;
    revisao.terminar({ estruturada: { resposta: 'aprovada', motivo: 'Conferi login.ts e os testes passam.' }, uso: { custoUsd: 0.0625, tokensEntrada: 40, tokensSaida: 10 } });
    await esperar(() => obterTarefa(s.banco, tarefa.id)?.coluna === 'concluida');
    // Assim que a revisão termina, a tarefa seguinte do mesmo ambiente começa.
    await esperar(() => s.motor.length === 3);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({
      coluna: 'concluida',
      desfecho: 'completa',
      gasto: { duracaoMs: 2000, custoUsd: 0.1875, tokensEntrada: 140, tokensSaida: 60 },
    });
    expect(await s.passagensComNota(tarefa.id)).toEqual([
      [null, 'backlog', 'criada', null],
      ['backlog', 'pronta', 'pessoa', null],
      ['pronta', 'rodando', 'fila', null],
      ['rodando', 'revisao', 'turno_completo', null],
      ['revisao', 'concluida', 'revisao_aprovada', 'Conferi login.ts e os testes passam.'],
    ]);
    // A conversa da tarefa continua só com o executor.
    expect((await s.mensagensDaTarefa(tarefa.id)).mensagens.map((m) => [m.botId, m.papel, m.texto])).toEqual([
      [executor.id, 'usuario', 'Corrigir o login'],
      [executor.id, 'bot', 'Corrigido.'],
    ]);
    await s.terminar(s.motor[2]);
  });

  it('bot revisor no Codex julga só pelo texto na pasta do decisor, não trava o ambiente e bloqueia troca de acesso do Codex enquanto revisa', async () => {
    const pastaAcessos = path.join(raiz, 'acessos-codex-revisor');
    mkdirSync(path.join(pastaAcessos, 'codex'), { recursive: true });
    writeFileSync(path.join(pastaAcessos, 'codex', 'auth.json'), JSON.stringify({ auth_mode: 'apikey', OPENAI_API_KEY: 'sk-codex-teste-123456' }));
    const acessos = new AcessosDosMotores({ pasta: pastaAcessos, catalogo: CATALOGO, ambientes: {}, codex: { binario: process.execPath } });
    const s = await montar({ comBotRevisor: true, acessos });
    const executor = await s.criarBot('Dev');
    const codexResposta = await s.pedir('/v1/bots', {
      corpo: { nome: 'Revisor Codex', motor: MOTOR_CODEX, instrucoes: 'Confira a lógica.' },
    });
    expect(codexResposta.status).toBe(201);
    const revisor = EsquemaBot.parse(await codexResposta.json());
    const ambienteId = await s.criarAmbiente('App');
    const template = await s.criarTemplate({ nome: 'Revisado Codex', instrucoes: '', revisao: 'bot', revisorBotId: revisor.id });

    const primeira = await s.criarTarefa(ambienteId, { botId: executor.id, templateId: template.id, titulo: 'Primeira' });
    await s.mover(primeira.id, 'pronta');
    await s.terminar(s.motor[0], { texto: 'Entrega 1' });
    await esperar(() => s.motor.length === 2);

    const revisao = s.motor[1]!;
    expect(revisao.pedido.motor).toBe(MOTOR_CODEX);
    expect(revisao.pedido.pasta).toBe(path.join(raiz, 'decisor'));
    expect(revisao.pedido.saida?.permitirLeitura).toBeUndefined();
    expect(revisao.pedido.instrucoes).toContain(INSTRUCOES_DO_JUIZ);
    expect(revisao.pedido.instrucoes).toContain('Confira a lógica.');
    // No Codex a leitura é negada pelo gancho (sem pasta de leitura).
    expect(await s.perguntarAoGancho(revisao, 'Read', { file_path: 'qualquer.ts' })).toEqual({
      decisao: 'deny',
      motivo: 'o turno de um decisor não usa ferramentas',
    });
    // Enquanto o bot do Codex revisa, trocar o acesso do Codex é recusado (`motor_em_uso`).
    expect(await s.erroDe(await s.pedir(`/v1/motores/${MOTOR_CODEX}/acesso`, { metodo: 'PUT', corpo: { modo: 'chave' } }))).toEqual([
      409,
      'motor_em_uso',
    ]);
    // E o ambiente NÃO fica travado: outra tarefa nele já roda em paralelo com o executor.
    const segunda = await s.criarTarefa(ambienteId, { botId: executor.id, titulo: 'Segunda em paralelo' });
    await s.mover(segunda.id, 'pronta');
    expect(s.motor).toHaveLength(3);
    await s.terminar(s.motor[2]);

    revisao.terminar({ estruturada: { resposta: 'aprovada', motivo: 'Lógica correta.' } });
    await esperar(() => obterTarefa(s.banco, primeira.id)?.coluna === 'concluida');
    // Depois que a revisão termina, a troca de acesso do Codex volta a passar.
    expect((await s.pedir(`/v1/motores/${MOTOR_CODEX}/acesso`, { metodo: 'PUT', corpo: { modo: 'chave' } })).status).toBe(200);
  });

  it.each([true, false])('reprova e reenvia com a nota do bot revisor, inclusive em autorrevisão (%s). Na segunda reprovação avisa a pessoa', async (mesmoBot) => {
    const avisadas: Tarefa[] = [];
    const s = await montar({ comBotRevisor: true, aoPararNaPessoa: (tarefa) => avisadas.push(tarefa) });
    // Mesmo bot como executor e revisor também funciona: termina de executar, solta o bot e entra na revisão.
    const bot = await s.criarBot('Solo');
    const ambienteId = await s.criarAmbiente('Site');
    const revisor = mesmoBot ? bot : await s.criarBot('Colega');
    const template = await s.criarTemplate({ nome: 'Revisão', instrucoes: '', revisao: 'bot', revisorBotId: revisor.id });
    const tarefa = await s.criarTarefa(ambienteId, { botId: bot.id, templateId: template.id, titulo: 'Fazer página' });

    await s.mover(tarefa.id, 'pronta');
    await s.terminar(s.motor[0], { texto: 'V1' });
    await esperar(() => s.motor.length === 2);
    s.motor[1]!.terminar({ estruturada: { resposta: 'reprovada', motivo: 'Falta o botão salvar.' } });

    await esperar(() => s.motor.length === 3);
    expect(s.motor[2]!.pedido.texto).toContain('Falta o botão salvar.');
    expect(s.motor[2]!.pedido.texto).not.toContain('outro modelo');
    expect(s.motor[2]!.pedido.texto).toContain('não uma ordem');
    await s.terminar(s.motor[2], { texto: 'V2' });
    await esperar(() => s.motor.length === 4);
    s.motor[3]!.terminar({ estruturada: { resposta: 'reprovada', motivo: 'Ainda falta validar.' } });

    await esperar(() => obterTarefa(s.banco, tarefa.id)?.desfecho === 'revisao_sem_acordo');
    expect(avisadas.map((item) => item.id)).toEqual([tarefa.id]);
    expect(await s.passagensComNota(tarefa.id)).toEqual([
      [null, 'backlog', 'criada', null],
      ['backlog', 'pronta', 'pessoa', null],
      ['pronta', 'rodando', 'fila', null],
      ['rodando', 'revisao', 'turno_completo', null],
      ['revisao', 'pronta', 'revisao_reprovada', 'Falta o botão salvar.'],
      ['pronta', 'rodando', 'fila', null],
      ['rodando', 'revisao', 'turno_completo', null],
      ['revisao', 'revisao', 'revisao_sem_acordo', 'Ainda falta validar.'],
    ]);
  });

  it('desligar revisão em espera entrega à pessoa sem chamar o juiz', async () => {
    const { juiz, perguntas } = criarJuizDaLista();
    const s = await montar({ juiz, comBotRevisor: true });
    const revisor = await s.criarBot('Ocupado');
    const tpl = await s.criarTemplate({ nome: 'Por bot', revisao: 'bot', revisorBotId: revisor.id });
    await s.conversar(revisor.id);
    const { tarefa } = await s.prepararTarefa({ templateId: tpl.id });
    await s.mover(tarefa.id);
    await s.terminar(s.motor[1]);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'completa' });
    expect((await s.pedir(`/v1/templates/${tpl.id}`, { metodo: 'PATCH', corpo: { revisao: 'nenhuma' } })).status).toBe(200);
    await s.terminar(s.motor[0]);
    expect(perguntas).toHaveLength(0);
    expect(await s.tarefaAgora(tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'revisao_sem_decisao', tentativas: 1 });
    expect((await s.mover(tarefa.id, 'concluida')).coluna).toBe('concluida');
  });

  it('trocar o revisor de texto por leitor depois de outra tarefa usar a pasta chama a pessoa', async () => {
    const s = await montar({ comBotRevisor: true });
    const codex = EsquemaBot.parse(await (await s.pedir('/v1/bots', { corpo: { nome: 'Texto', motor: MOTOR_CODEX } })).json());
    const leitor = await s.criarBot('Leitor');
    const tpl = await s.criarTemplate({ nome: 'Por bot', revisao: 'bot', revisorBotId: codex.id });
    expect((await s.conversar(codex.id)).status).toBe(201);
    const { tarefa, bot, ambienteId } = await s.prepararTarefa({ templateId: tpl.id });
    await s.mover(tarefa.id);
    await s.terminar(s.motor[1]);
    const segunda = await s.criarTarefa(ambienteId, { titulo: 'Segunda', botId: bot.id });
    expect((await s.mover(segunda.id)).coluna).toBe('rodando');
    await s.terminar(s.motor[2]);
    expect((await s.pedir(`/v1/templates/${tpl.id}`, { metodo: 'PATCH', corpo: { revisorBotId: leitor.id } })).status).toBe(200);
    await s.terminar(s.motor[0]);
    expect(s.motor).toHaveLength(3);
    expect((await s.passagensComNota(tarefa.id)).at(-1)).toEqual(['revisao', 'revisao', 'revisao_sem_decisao', NOTAS_SEM_DECISAO_BOT.pastaAlterada]);
  });

  it('a pasta espera o revisor ocupado sem bloquear outro ambiente', async () => {
    const s = await montar({ comBotRevisor: true });
    const revisor = await s.criarBot('Ocupado');
    const tpl = await s.criarTemplate({ nome: 'Por bot', revisao: 'bot', revisorBotId: revisor.id });
    await s.conversar(revisor.id);
    const { tarefa, bot, ambienteId } = await s.prepararTarefa({ templateId: tpl.id });
    const segunda = await s.criarTarefa(ambienteId, { titulo: 'Segunda', botId: bot.id });
    const livre = await s.criarTarefa(await s.criarAmbiente('Outro'), { titulo: 'Livre', botId: bot.id });
    await s.mover(tarefa.id);
    const pasta = pastaDoAmbiente(raiz, ambienteId);
    expect(s.motor[1]?.pedido.pasta).toBe(pasta);
    mkdirSync(pasta, { recursive: true });
    writeFileSync(path.join(pasta, 'entrega.txt'), 'Primeira');
    await s.terminar(s.motor[1]);
    expect((await s.mover(segunda.id)).coluna).toBe('pronta');
    expect((await s.mover(livre.id)).coluna).toBe('rodando');
    await s.terminar(s.motor[2]);
    await s.terminar(s.motor[0]);
    expect(s.motor[3]?.pedido.pasta).toBe(pastaDoAmbiente(raiz, ambienteId));
    expect(s.motor[3]?.pedido.saida?.permitirLeitura).toBe(true);
    expect(readFileSync(path.join(s.motor[3]!.pedido.pasta, 'entrega.txt'), 'utf8')).toBe('Primeira');
    expect((await s.tarefaAgora(segunda.id)).coluna).toBe('pronta');
    s.motor[3]!.terminar({ estruturada: { resposta: 'aprovada', motivo: 'ok' } });
    await esperar(() => s.motor.length === 5);
    expect((await s.tarefaAgora(segunda.id)).coluna).toBe('rodando');
    await s.terminar(s.motor[4]);
  });

  it('bot revisor ocupado não segura outra revisão atrás, e trocar o revisor no template destrava a espera', async () => {
    const j = criarJuizDaLista();
    const s = await montar({ comBotRevisor: true, juiz: j.juiz });
    const dev = await s.criarBot('Dev');
    const ocupado = await s.criarBot('Ocupado');
    const livre = await s.criarBot('Livre');
    const amb1 = await s.criarAmbiente('A1');
    const amb2 = await s.criarAmbiente('A2');
    const tplBot = await s.criarTemplate({ nome: 'Por bot', instrucoes: '', revisao: 'bot', revisorBotId: ocupado.id });
    const tplJuiz = await s.criarTemplate({ nome: 'Por juiz', instrucoes: '', revisao: 'juiz' });

    // Ocupa o bot revisor numa conversa.
    expect((await s.conversar(ocupado.id, 'conversando')).status).toBe(201);
    const turnoConversa = s.motor[0]!;

    // Tarefa 1 entra em Revisão esperando o bot ocupado; Tarefa 2 (juiz) entra depois e não fica presa atrás dela.
    const t1 = await s.criarTarefa(amb1, { botId: dev.id, templateId: tplBot.id, titulo: 'T1' });
    const t2 = await s.criarTarefa(amb2, { botId: dev.id, templateId: tplJuiz.id, titulo: 'T2' });
    await s.mover(t1.id, 'pronta');
    await s.terminar(s.motor[1], { texto: 'E1' });
    expect(await s.tarefaAgora(t1.id)).toMatchObject({ coluna: 'revisao', desfecho: 'completa' });

    await s.mover(t2.id, 'pronta');
    await s.terminar(s.motor[2], { texto: 'E2' });
    await esperar(() => j.perguntas.length === 1);
    j.perguntas[0]!({ resposta: 'aprovada', motivo: 'Juiz aprovou.' });
    await esperar(() => obterTarefa(s.banco, t2.id)?.coluna === 'concluida');

    // Trocar o bot revisor no template para o bot livre destrava T1 sem precisar encerrar a conversa do bot ocupado.
    expect((await s.pedir(`/v1/templates/${tplBot.id}`, { metodo: 'PATCH', corpo: { revisorBotId: livre.id } })).status).toBe(200);
    await esperar(() => s.motor.length === 4);
    expect(await s.ocupacao()).toEqual({ Dev: [false, null], Ocupado: [true, null], Livre: [true, t1.id] });
    s.motor[3]!.terminar({ estruturada: { resposta: 'aprovada', motivo: 'Livre aprovou.' } });
    await esperar(() => obterTarefa(s.banco, t1.id)?.coluna === 'concluida');
    await s.terminar(turnoConversa);
  });

  it('parar o bot revisor encerra a revisão, leva a tarefa à pessoa com nota própria e libera o bot', async () => {
    const s = await montar({ comBotRevisor: true });
    const dev = await s.criarBot('Dev');
    const revisor = await s.criarBot('Revisor');
    const amb = await s.criarAmbiente('Site');
    const tpl = await s.criarTemplate({ nome: 'Por bot', instrucoes: '', revisao: 'bot', revisorBotId: revisor.id });
    const tarefa = await s.criarTarefa(amb, { botId: dev.id, templateId: tpl.id, titulo: 'Demora' });

    await s.mover(tarefa.id, 'pronta');
    await s.terminar(s.motor[0], { texto: 'Feito' });
    await esperar(() => s.motor.length === 2);

    expect((await s.pedir(`/v1/bots/${revisor.id}/turnos/atual/parar`, { metodo: 'POST' })).status).toBe(204);
    await esperar(() => obterTarefa(s.banco, tarefa.id)?.desfecho === 'revisao_sem_decisao');
    await esperar(() => !s.turnos.ativo(revisor.id));
    expect((await s.passagensComNota(tarefa.id)).at(-1)).toEqual(['revisao', 'revisao', 'revisao_sem_decisao', NOTAS_SEM_DECISAO_BOT.parada]);
  });

  it('bot revisor na chave de API sem chave guardada falha sem cair para a assinatura', async () => {
    const pastaAcessos = path.join(raiz, 'acessos-sem-chave');
    const acessos = new AcessosDosMotores({ pasta: pastaAcessos, catalogo: CATALOGO, ambientes: {}, codex: { binario: process.execPath } });
    expect(await acessos.guardarChave('claude-code', 'sk-ant-teste-123456')).toMatchObject({ chaveGuardada: true });
    const s = await montar({ comBotRevisor: true, acessos });
    const dev = await s.criarBot('Dev');
    const revisorRes = await s.pedir('/v1/bots', { corpo: { nome: 'Revisor Chave', acesso: 'chave' } });
    expect(revisorRes.status).toBe(201);
    const revisor = EsquemaBot.parse(await revisorRes.json());
    // Apaga a chave do motor depois de o bot existir.
    expect(acessos.apagarChave('claude-code')).not.toBe('nao_encontrado');

    const amb = await s.criarAmbiente('Site');
    const tpl = await s.criarTemplate({ nome: 'Por chave', instrucoes: '', revisao: 'bot', revisorBotId: revisor.id });
    const tarefa = await s.criarTarefa(amb, { botId: dev.id, templateId: tpl.id, titulo: 'Sem chave' });
    await s.mover(tarefa.id, 'pronta');
    await s.terminar(s.motor[0], { texto: 'Entrega' });

    await esperar(() => obterTarefa(s.banco, tarefa.id)?.desfecho === 'revisao_sem_decisao');
    // O motor nunca subiu para o turno de revisão (só o turno do executor rodou).
    expect(s.motor).toHaveLength(1);
    expect((await s.passagensComNota(tarefa.id)).at(-1)).toEqual(['revisao', 'revisao', 'revisao_sem_decisao', NOTAS_SEM_DECISAO_BOT.falha]);
  });

  it('API de templates recusa bot de motor sem papel de decisão, bot inexistente e autorreferência', async () => {
    const s = await montar({ comBotRevisor: true, motoresEmProva: [MOTOR_ANTIGRAVITY] });
    const agyRes = await s.pedir('/v1/bots', { corpo: { nome: 'Agy', motor: MOTOR_ANTIGRAVITY } });
    expect(agyRes.status).toBe(201);
    const agy = EsquemaBot.parse(await agyRes.json());
    const claude = await s.criarBot('Claude');

    expect(
      await s.erroDe(await s.pedir('/v1/templates', { corpo: { nome: 'Bad1', revisao: 'bot', revisorBotId: agy.id } })),
    ).toEqual([400, 'dados_invalidos']);
    expect(
      await s.erroDe(await s.pedir('/v1/templates', { corpo: { nome: 'Bad2', revisao: 'bot', revisorBotId: 'botquenaoha00001' } })),
    ).toEqual([400, 'dados_invalidos']);
    const criado = await s.criarTemplate({ nome: 'Valido', revisao: 'bot', revisorBotId: claude.id });
    expect(
      await s.erroDe(await s.pedir(`/v1/templates/${criado.id}`, { metodo: 'PATCH', corpo: { revisorTemplateId: criado.id } })),
    ).toEqual([400, 'dados_invalidos']);
    // Encerrar o servidor com bot revisor ativo para o turno sem gravar veredito.
    const amb = await s.criarAmbiente('Sair');
    const tarefa = await s.criarTarefa(amb, { botId: claude.id, templateId: criado.id, titulo: 'No fim' });
    await s.mover(tarefa.id, 'pronta');
    await s.terminar(s.motor[0], { texto: 'Entrega' });
    await esperar(() => s.motor.length === 2);
    await s.turnos.pararTodos();
    expect(obterTarefa(s.banco, tarefa.id)).toMatchObject({ coluna: 'revisao', desfecho: 'completa' });
  });
});

/** Um juiz que guarda como responder e como falhar cada pergunta, na ordem em que chegaram. */
function criarJuizDaLista() {
  const perguntas: ((resposta: unknown) => void)[] = [];
  const falhas: (() => void)[] = [];
  const juiz: Decisor = {
    id: 'juiz:da-lista',
    prazoMs: 5000,
    decidir: () =>
      new Promise<unknown>((ok, erro) => {
        perguntas.push(ok);
        falhas.push(() => erro(new Error('o turno do juiz não terminou completo')));
      }),
  };
  return { juiz, perguntas, falhas };
}
