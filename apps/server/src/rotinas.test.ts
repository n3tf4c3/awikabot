// As rotinas pelo servidor: as rotas, a agenda com um relógio de mentira e a esteira que pega a
// tarefa do disparo. O motor é dirigido pelo teste: o turno da tarefa fica rodando até o teste mandar.
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, rmSync } from 'node:fs';
import { afterAll, afterEach, describe, expect, it } from 'vitest';
import {
  EsquemaAmbiente,
  EsquemaBot,
  EsquemaErro,
  EsquemaEvento,
  EsquemaExecucaoDeRotina,
  EsquemaListaExecucoes,
  EsquemaListaPassagens,
  EsquemaListaRotinas,
  EsquemaRespostaPareamento,
  EsquemaRotina,
  EsquemaTarefa,
  EsquemaTemplate,
  LIMITES,
  type Evento,
  type Rotina,
  type Tarefa,
} from '@awikabot/core';
import { Agenda, ESPERA_MAXIMA_MS, TOLERANCIA_MS, type RelogioDaAgenda } from './agenda';
import { criarApp } from './app';
import { GestorDeAprovacoes } from './aprovacoes';
import { abrirBanco, type Banco } from './banco';
import { criarCodigo, LimitadorDeTentativas } from './dispositivos';
import { Esteira } from './esteira';
import { Barramento } from './eventos';
import { criarMotorDirigido } from './motor-dirigido';
import { desligarTodas } from './rotinas';
import { criarTarefa, listarTarefas } from './tarefas';
import { GestorDeTurnos } from './turnos';

const raiz = mkdtempSync(path.join(os.tmpdir(), 'awikabot-rotinas-'));
const bancos: Banco[] = [];
const conferencias: (() => void)[] = [];
afterEach(() => {
  for (const conferir of conferencias.splice(0)) conferir();
});
afterAll(() => {
  for (const banco of bancos) if (banco.isOpen) banco.close();
  rmSync(raiz, { recursive: true, force: true });
});

const em = (iso: string): number => Date.parse(iso);
const HORA = 3_600_000;
const DIA = 24 * HORA;
/** Uma quarta, 08:00 em São Paulo. A rotina dos casos dispara às 09:00 de lá, 12:00 UTC. */
const INICIO = em('2026-12-09T11:00:00Z');
const NOVE_DA_MANHA = em('2026-12-09T12:00:00Z');

const esperar = async (condicao: () => boolean, limiteMs = 3000): Promise<void> => {
  const fim = Date.now() + limiteMs;
  while (!condicao() && Date.now() < fim) await new Promise((ok) => setTimeout(ok, 2));
  expect(condicao()).toBe(true);
};

/**
 * O relógio de mentira: só anda quando o teste manda. Como no Node, a espera de uma marcação conta
 * o tempo corrido, não a hora da parede: acertar a hora (`saltar`) não vence nem adia nenhuma.
 */
class RelogioDeMentira implements RelogioDaAgenda {
  private readonly marcados = new Set<{ quando: number; acao: () => void }>();
  /** O tempo corrido desde a partida, que é o que as esperas contam. */
  private corrido = 0;
  /** A hora da parede. */
  instante: number;

  constructor(instante: number) {
    this.instante = instante;
  }

  agora(): number {
    return this.instante;
  }

  programar(acao: () => void, ms: number): () => void {
    const marcado = { quando: this.corrido + ms, acao };
    this.marcados.add(marcado);
    return () => this.marcados.delete(marcado);
  }

  /** Deixa passar `ms`, chamando cada marcação que vence no caminho, no instante dela. */
  andarPor(ms: number): void {
    const fim = this.corrido + ms;
    for (;;) {
      const proxima = [...this.marcados].filter((marcado) => marcado.quando <= fim).sort((a, b) => a.quando - b.quando)[0];
      if (!proxima) break;
      this.marcados.delete(proxima);
      this.instante += proxima.quando - this.corrido;
      this.corrido = proxima.quando;
      proxima.acao();
    }
    this.instante += fim - this.corrido;
    this.corrido = fim;
  }

  /** Deixa passar o tempo até a parede mostrar `ate`. */
  andar(ate: number): void {
    this.andarPor(ate - this.instante);
  }

  /** Muda a hora da parede sem passar tempo: um relógio acertado, ou um processo que volta de uma suspensão. */
  saltar(ate: number): void {
    this.instante = ate;
  }

  espera(): number {
    return Math.min(...[...this.marcados].map((m) => m.quando - this.corrido));
  }

  marcacoes(): number {
    return this.marcados.size;
  }
}

/** O servidor como o `main.ts` o monta, com a agenda no relógio de mentira. `banco` serve à partida seguinte. */
async function montar(opcoes: { banco?: Banco; instante?: number; iniciar?: boolean } = {}) {
  const banco = opcoes.banco ?? abrirBanco(':memory:');
  if (!bancos.includes(banco)) bancos.push(banco);
  const barramento = new Barramento();
  const dirigido = criarMotorDirigido();
  let esteira: Esteira | null = null;
  const turnos = new GestorDeTurnos({ banco, barramento, motor: dirigido.motor, limite: 4, pastaDosBots: raiz, aoLiberar: () => esteira?.despachar() });
  esteira = new Esteira({ banco, turnos, barramento, raiz });
  const daAgenda = esteira;
  const relogio = new RelogioDeMentira(opcoes.instante ?? INICIO);
  const agenda = new Agenda({ banco, relogio, publicar: (evento) => barramento.publicar(evento), despachar: () => daAgenda.despachar() });
  const eventos: Evento[] = [];
  barramento.assinar(undefined, (item) => eventos.push(item.evento));
  if (opcoes.iniciar !== false) agenda.iniciar();
  const app = criarApp({
    versao: '9.9.9-teste',
    banco,
    barramento,
    turnos,
    esteira,
    agenda,
    aprovacoes: new GestorDeAprovacoes({ banco, barramento }),
    limitador: new LimitadorDeTentativas(),
  });
  conferencias.push(() => {
    agenda.parar();
    for (const evento of eventos) expect(EsquemaEvento.parse(evento)).toEqual(evento);
  });

  const pareado = await app.request('/v1/parear', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ codigo: criarCodigo(banco), nome: 'Teste' }),
  });
  const { token } = EsquemaRespostaPareamento.parse(await pareado.json());
  const pedir = (caminho: string, opcoesPedido: { metodo?: string; corpo?: unknown } = {}) =>
    app.request(caminho, {
      method: opcoesPedido.metodo ?? (opcoesPedido.corpo === undefined ? 'GET' : 'POST'),
      headers: { authorization: `Bearer ${token}`, ...(opcoesPedido.corpo === undefined ? {} : { 'content-type': 'application/json' }) },
      body: opcoesPedido.corpo === undefined ? undefined : JSON.stringify(opcoesPedido.corpo),
    });
  const erroDe = async (resposta: Response): Promise<[number, string]> => [resposta.status, EsquemaErro.parse(await resposta.json()).erro];

  const bot = EsquemaBot.parse(await (await pedir('/v1/bots', { corpo: { nome: 'Scout', instrucoes: '' } })).json());
  const ambienteId = EsquemaAmbiente.parse(await (await pedir('/v1/ambientes', { corpo: { nome: 'Site' } })).json()).id;

  /** O corpo de uma rotina que dispara todo dia às 09:00 de São Paulo. */
  const corpoDaRotina = (mais: Record<string, unknown> = {}) => ({
    ambienteId,
    botId: bot.id,
    titulo: 'Conferir o site',
    descricao: 'Abra a página inicial.',
    frequencia: 'todo_dia',
    hora: 9,
    minuto: 0,
    fuso: 'America/Sao_Paulo',
    ...mais,
  });
  const criarRotina = async (mais: Record<string, unknown> = {}): Promise<Rotina> => {
    const resposta = await pedir('/v1/rotinas', { corpo: corpoDaRotina(mais) });
    expect(resposta.status).toBe(201);
    return EsquemaRotina.parse(await resposta.json());
  };
  const editar = async (id: string, corpo: Record<string, unknown>): Promise<Rotina> => {
    const resposta = await pedir(`/v1/rotinas/${id}`, { metodo: 'PATCH', corpo });
    expect(resposta.status).toBe(200);
    return EsquemaRotina.parse(await resposta.json());
  };
  const ligar = (id: string): Promise<Rotina> => editar(id, { ligada: true });
  const rotinas = async (): Promise<Rotina[]> => EsquemaListaRotinas.parse(await (await pedir('/v1/rotinas')).json()).rotinas;
  const execucoes = async (id: string) => EsquemaListaExecucoes.parse(await (await pedir(`/v1/rotinas/${id}/execucoes`)).json()).execucoes;
  const tarefas = (): Tarefa[] => listarTarefas(banco, ambienteId, { arquivadas: true }).map((tarefa) => EsquemaTarefa.parse(tarefa));
  const passagens = async (id: string) =>
    EsquemaListaPassagens.parse(await (await pedir(`/v1/tarefas/${id}/passagens`)).json()).passagens.map((passagem) => [passagem.de, passagem.para, passagem.causa]);

  return { banco, relogio, agenda, eventos, dirigido, pedir, erroDe, bot, ambienteId, corpoDaRotina, criarRotina, editar, ligar, rotinas, execucoes, tarefas, passagens };
}

describe('a rotina pelas rotas', () => {
  it('nasce desligada e sem próximo horário; ligar calcula o próximo, e desligar o tira', async () => {
    const s = await montar();
    const rotina = await s.criarRotina();
    expect(rotina).toMatchObject({ ligada: false, proximoDisparo: null, frequencia: 'todo_dia', hora: 9, minuto: 0, diaDaSemana: null, prioridade: 1, templateId: null });
    expect(await s.rotinas()).toEqual([rotina]);

    const ligada = await s.ligar(rotina.id);
    expect(ligada).toMatchObject({ ligada: true, proximoDisparo: NOVE_DA_MANHA });
    // Mudar o horário de uma ligada calcula o próximo de novo; mudar o título, não.
    expect((await s.editar(rotina.id, { hora: 7 })).proximoDisparo).toBe(em('2026-12-10T10:00:00Z'));
    expect((await s.editar(rotina.id, { titulo: 'Outro título' })).proximoDisparo).toBe(em('2026-12-10T10:00:00Z'));
    const desligada = await s.editar(rotina.id, { ligada: false });
    expect(desligada).toMatchObject({ ligada: false, proximoDisparo: null });

    const salvas = s.eventos.filter((evento) => evento.tipo === 'rotina_salva');
    expect(salvas.map((evento) => evento.tipo === 'rotina_salva' && [evento.rotina.ligada, evento.rotina.proximoDisparo])).toEqual([
      [false, null],
      [true, NOVE_DA_MANHA],
      [true, em('2026-12-10T10:00:00Z')],
      [true, em('2026-12-10T10:00:00Z')],
      [false, null],
    ]);
  });

  it('recusa o horário que não fecha, o fuso que o servidor não conhece e o que não existe', async () => {
    const s = await montar();
    const recusas: [string, Record<string, unknown>][] = [
      ['fuso desconhecido', { fuso: 'Marte/Olimpo' }],
      ['fuso fora do formato', { fuso: '../etc' }],
      ['toda semana sem o dia', { frequencia: 'toda_semana' }],
      ['dia da semana em todo dia', { diaDaSemana: 2 }],
      ['hora 24', { hora: 24 }],
      ['minuto 60', { minuto: 60 }],
      ['frequência desconhecida', { frequencia: 'cron' }],
      ['ambiente que não existe', { ambienteId: 'abcdefgh12345678' }],
      ['bot que não existe', { botId: 'abcdefgh12345678' }],
      ['template que não existe', { templateId: 'abcdefgh12345678' }],
      ['título vazio', { titulo: '  ' }],
    ];
    for (const [caso, mais] of recusas) {
      expect(await s.erroDe(await s.pedir('/v1/rotinas', { corpo: s.corpoDaRotina(mais) })), caso).toEqual([400, 'dados_invalidos']);
    }
    expect(await s.rotinas()).toEqual([]);

    const semanal = await s.criarRotina({ frequencia: 'toda_semana', diaDaSemana: 1 });
    // A edição que deixa o horário pela metade é recusada; a que muda os dois juntos passa.
    expect(await s.erroDe(await s.pedir(`/v1/rotinas/${semanal.id}`, { metodo: 'PATCH', corpo: { frequencia: 'todo_dia' } }))).toEqual([400, 'dados_invalidos']);
    expect(await s.erroDe(await s.pedir(`/v1/rotinas/${semanal.id}`, { metodo: 'PATCH', corpo: { fuso: 'Marte/Olimpo' } }))).toEqual([400, 'dados_invalidos']);
    expect(await s.erroDe(await s.pedir(`/v1/rotinas/${semanal.id}`, { metodo: 'PATCH', corpo: {} }))).toEqual([400, 'dados_invalidos']);
    expect(await s.erroDe(await s.pedir('/v1/rotinas/abcdefgh12345678', { metodo: 'PATCH', corpo: { ligada: true } }))).toEqual([404, 'nao_encontrado']);
    expect(await s.editar(semanal.id, { frequencia: 'todo_dia', diaDaSemana: null })).toMatchObject({ frequencia: 'todo_dia', diaDaSemana: null });
  });

  it('grava o fuso como o Intl o escreve, e confere a rotina antes do fuso (achado 78)', async () => {
    const s = await montar();
    // Duas grafias do mesmo fuso viram o mesmo nome, na criação e na edição.
    const rotina = await s.criarRotina({ fuso: 'america/sao_paulo' });
    expect(rotina.fuso).toBe('America/Sao_Paulo');
    expect((await s.editar(rotina.id, { fuso: 'ASIA/TOKYO' })).fuso).toBe('Asia/Tokyo');
    expect((await s.rotinas()).map((r) => r.fuso)).toEqual(['Asia/Tokyo']);
    // A edição de uma rotina que não existe é 404 antes de o fuso ser lido, conhecido ou não.
    for (const fuso of ['Marte/Olimpo', 'america/sao_paulo']) {
      expect(await s.erroDe(await s.pedir('/v1/rotinas/abcdefgh12345678', { metodo: 'PATCH', corpo: { fuso } })), fuso).toEqual([404, 'nao_encontrado']);
    }
  });

  it('para no teto de rotinas do servidor', async () => {
    const s = await montar();
    for (let i = 0; i < LIMITES.rotinas; i += 1) await s.criarRotina({ titulo: `Rotina ${i}` });
    expect(await s.erroDe(await s.pedir('/v1/rotinas', { corpo: s.corpoDaRotina() }))).toEqual([409, 'limite_de_rotinas']);
    expect(await s.rotinas()).toHaveLength(LIMITES.rotinas);
  });

  it('apagar tira a rotina e o histórico, e a tarefa que ela criou fica sem a referência', async () => {
    const s = await montar();
    const rotina = await s.criarRotina();
    expect((await s.pedir(`/v1/rotinas/${rotina.id}/rodar`, { metodo: 'POST' })).status).toBe(201);
    const [tarefa] = s.tarefas();
    expect(tarefa?.rotinaId).toBe(rotina.id);

    expect((await s.pedir(`/v1/rotinas/${rotina.id}`, { metodo: 'DELETE' })).status).toBe(204);
    expect(s.eventos.at(-1)).toEqual({ tipo: 'rotina_apagada', rotinaId: rotina.id });
    expect(await s.rotinas()).toEqual([]);
    expect(await s.erroDe(await s.pedir(`/v1/rotinas/${rotina.id}/execucoes`))).toEqual([404, 'nao_encontrado']);
    expect(s.banco.prepare('SELECT COUNT(*) AS total FROM rotina_execucoes').get()).toEqual({ total: 0 });
    expect(s.tarefas().map((t) => [t.id, t.rotinaId])).toEqual([[tarefa!.id, null]]);
    expect(await s.erroDe(await s.pedir(`/v1/rotinas/${rotina.id}`, { metodo: 'DELETE' }))).toEqual([404, 'nao_encontrado']);
  });

  it('segura o ambiente e o template que usa: apagar um deles é recusado enquanto a rotina existe', async () => {
    const s = await montar();
    const template = EsquemaTemplate.parse(await (await s.pedir('/v1/templates', { corpo: { nome: 'Vigia' } })).json());
    const outroAmbiente = EsquemaAmbiente.parse(await (await s.pedir('/v1/ambientes', { corpo: { nome: 'Vazio' } })).json()).id;
    const rotina = await s.criarRotina({ ambienteId: outroAmbiente, templateId: template.id });

    expect(await s.erroDe(await s.pedir(`/v1/ambientes/${outroAmbiente}`, { metodo: 'DELETE' }))).toEqual([409, 'ambiente_com_rotinas']);
    expect(await s.erroDe(await s.pedir(`/v1/templates/${template.id}`, { metodo: 'DELETE' }))).toEqual([409, 'template_em_uso']);

    expect((await s.pedir(`/v1/rotinas/${rotina.id}`, { metodo: 'DELETE' })).status).toBe(204);
    expect((await s.pedir(`/v1/ambientes/${outroAmbiente}`, { metodo: 'DELETE' })).status).toBe(204);
    expect((await s.pedir(`/v1/templates/${template.id}`, { metodo: 'DELETE' })).status).toBe(204);
  });
});

describe('o disparo pela agenda', () => {
  it('uma falha no lote preserva o despacho das demais e espera antes de repetir', async () => {
    const s = await montar();
    for (const minuto of [0, 1, 2]) await s.ligar((await s.criarRotina({ minuto, titulo: 'R' + minuto })).id);
    s.banco.exec("CREATE TEMP TRIGGER falha BEFORE INSERT ON tarefas WHEN NEW.titulo = 'R1' BEGIN SELECT RAISE(ABORT, 'falha local'); END");
    s.relogio.saltar(NOVE_DA_MANHA + 120_000);
    s.agenda.acordar();
    expect(s.tarefas().map((t) => t.titulo).sort()).toEqual(['R0', 'R2']);
    expect(s.dirigido.turnos).toHaveLength(1);
    const espera = s.relogio.espera();
    expect(espera).toBeGreaterThan(0);
    expect(espera).toBeLessThanOrEqual(ESPERA_MAXIMA_MS);
    s.banco.exec('DROP TRIGGER falha');
    s.relogio.andarPor(espera);
    expect(s.tarefas().map((t) => t.titulo).sort()).toEqual(['R0', 'R1', 'R2']);
  });

  it('no horário, cria a tarefa em Pronta, com a rotina, e a esteira a pega', async () => {
    const s = await montar();
    const rotina = await s.ligar((await s.criarRotina()).id);

    s.relogio.andar(NOVE_DA_MANHA - 1);
    expect(s.tarefas()).toEqual([]);
    s.relogio.andar(NOVE_DA_MANHA);
    await esperar(() => s.dirigido.turnos.length === 1);

    const [tarefa] = s.tarefas();
    expect(tarefa).toMatchObject({ rotinaId: rotina.id, titulo: 'Conferir o site', descricao: 'Abra a página inicial.', botId: s.bot.id, coluna: 'rodando' });
    expect(await s.passagens(tarefa!.id)).toEqual([
      [null, 'pronta', 'rotina'],
      ['pronta', 'rodando', 'fila'],
    ]);
    // Quem ouve vê a tarefa em Pronta antes de a ver em Rodando.
    const daTarefa = s.eventos.filter((evento) => evento.tipo === 'tarefa_salva').map((evento) => evento.tipo === 'tarefa_salva' && evento.tarefa.coluna);
    expect(daTarefa.slice(0, 2)).toEqual(['pronta', 'rodando']);

    expect(await s.execucoes(rotina.id)).toEqual([
      expect.objectContaining({ momento: NOVE_DA_MANHA, origem: 'horario', resultado: 'criada', causa: null, tarefaId: tarefa!.id }),
    ]);
    expect((await s.rotinas())[0]?.proximoDisparo).toBe(NOVE_DA_MANHA + DIA);
  });

  it('com a tarefa anterior viva, o disparo é pulada; com ela concluída, volta a criar', async () => {
    const s = await montar();
    const rotina = await s.ligar((await s.criarRotina()).id);
    s.relogio.andar(NOVE_DA_MANHA);
    await esperar(() => s.dirigido.turnos.length === 1);

    s.relogio.andar(NOVE_DA_MANHA + DIA);
    expect(s.tarefas()).toHaveLength(1);
    expect((await s.execucoes(rotina.id))[0]).toMatchObject({ momento: NOVE_DA_MANHA + DIA, origem: 'horario', resultado: 'pulada', causa: 'anterior_viva', tarefaId: null });

    // O turno termina completo, e a tarefa sem template conclui: o disparo seguinte cria outra.
    s.dirigido.turnos[0]!.terminar();
    await esperar(() => s.tarefas()[0]?.coluna === 'concluida');
    s.relogio.andar(NOVE_DA_MANHA + 2 * DIA);
    await esperar(() => s.dirigido.turnos.length === 2);
    expect(s.tarefas().map((tarefa) => tarefa.coluna)).toEqual(['concluida', 'rodando']);
    expect((await s.execucoes(rotina.id)).map((execucao) => execucao.resultado)).toEqual(['criada', 'pulada', 'criada']);
  });

  it('com a esteira parada, a tarefa do disparo espera em Pronta, e o disparo seguinte pula', async () => {
    // Um banco com tarefa em Pronta: a esteira nasce parada, como depois de uma queda.
    const banco = abrirBanco(':memory:');
    const antes = await montar({ banco });
    const manual = criarTarefa(banco, antes.ambienteId, { botId: antes.bot.id, templateId: null, titulo: 'Manual', descricao: '', prioridade: 1 });
    expect(manual.ok).toBe(true);
    banco.prepare("UPDATE tarefas SET coluna = 'pronta', pronta_em = 1 WHERE ambiente_id = ?").run(antes.ambienteId);
    antes.agenda.parar();

    const s = await montar({ banco });
    const rotina = await s.ligar((await s.criarRotina()).id);
    s.relogio.andar(NOVE_DA_MANHA);
    expect(s.tarefas().map((tarefa) => tarefa.coluna)).toEqual(['pronta']);
    s.relogio.andar(NOVE_DA_MANHA + DIA);
    expect(s.tarefas()).toHaveLength(1);
    expect(s.dirigido.turnos).toEqual([]);
    expect((await s.execucoes(rotina.id)).map((execucao) => [execucao.resultado, execucao.causa])).toEqual([
      ['pulada', 'anterior_viva'],
      ['criada', null],
    ]);
  });

  it('a rotina desligada não dispara', async () => {
    const s = await montar();
    const rotina = await s.criarRotina();
    await s.ligar(rotina.id);
    await s.editar(rotina.id, { ligada: false });
    s.relogio.andar(NOVE_DA_MANHA + 3 * DIA);
    expect(s.tarefas()).toEqual([]);
    expect(await s.execucoes(rotina.id)).toEqual([]);
  });

  it('o horário que passou com o servidor fora vira perdida, e nada roda na partida', async () => {
    const banco = abrirBanco(':memory:');
    const antes = await montar({ banco });
    const rotina = await antes.ligar((await antes.criarRotina()).id);
    antes.agenda.parar();

    // O servidor volta dois dias e meio depois: perdeu os horários de quarta, quinta e sexta.
    const volta = NOVE_DA_MANHA + 2 * DIA + 6 * HORA;
    const depois = await montar({ banco, instante: volta });
    expect(depois.dirigido.turnos).toEqual([]);
    expect(depois.tarefas()).toEqual([]);
    expect(await depois.execucoes(rotina.id)).toEqual([
      expect.objectContaining({ momento: NOVE_DA_MANHA, origem: 'horario', resultado: 'perdida', causa: null, tarefaId: null }),
    ]);
    const [agora] = await depois.rotinas();
    expect(agora).toMatchObject({ ligada: true, proximoDisparo: NOVE_DA_MANHA + 3 * DIA });

    // E o horário seguinte dispara normalmente.
    depois.relogio.andar(NOVE_DA_MANHA + 3 * DIA);
    await esperar(() => depois.dirigido.turnos.length === 1);
  });

  it('o disparo que acorda atrasado além da tolerância vira perdida', async () => {
    const s = await montar();
    const rotina = await s.ligar((await s.criarRotina()).id);
    // O processo ficou suspenso das 08:00 até depois das 09:00 mais a tolerância.
    s.relogio.saltar(NOVE_DA_MANHA + TOLERANCIA_MS + 1 - ESPERA_MAXIMA_MS);
    s.relogio.andarPor(ESPERA_MAXIMA_MS);
    expect(s.tarefas()).toEqual([]);
    expect((await s.execucoes(rotina.id))[0]).toMatchObject({ resultado: 'perdida', momento: NOVE_DA_MANHA });
    expect((await s.rotinas())[0]?.proximoDisparo).toBe(NOVE_DA_MANHA + DIA);
  });

  it('o disparo que acorda um pouco atrasado, dentro da tolerância, cria a tarefa', async () => {
    const s = await montar();
    const rotina = await s.ligar((await s.criarRotina()).id);
    s.relogio.saltar(NOVE_DA_MANHA + TOLERANCIA_MS - ESPERA_MAXIMA_MS);
    s.relogio.andarPor(ESPERA_MAXIMA_MS);
    await esperar(() => s.dirigido.turnos.length === 1);
    expect((await s.execucoes(rotina.id))[0]).toMatchObject({ resultado: 'criada', momento: NOVE_DA_MANHA });
  });

  it('com o relógio do sistema de volta ao passado, o próximo horário é calculado de novo', async () => {
    const s = await montar();
    const rotina = await s.ligar((await s.criarRotina()).id);
    // O relógio volta trinta dias: sem o recálculo, a rotina esperaria trinta dias.
    s.relogio.saltar(INICIO - 30 * DIA);
    s.relogio.andarPor(ESPERA_MAXIMA_MS);
    const [depois] = await s.rotinas();
    expect(depois?.proximoDisparo).toBe(NOVE_DA_MANHA - 30 * DIA);
    expect(await s.execucoes(rotina.id)).toEqual([]);
  });

  it('a agenda nunca dorme mais que a espera máxima, e para de marcar quando para', async () => {
    const s = await montar();
    expect(s.relogio.marcacoes()).toBe(1);
    s.relogio.andar(INICIO + 10 * ESPERA_MAXIMA_MS);
    expect(s.relogio.marcacoes()).toBe(1);
    s.agenda.parar();
    expect(s.relogio.marcacoes()).toBe(0);
  });
});

describe('rodar agora', () => {
  it('com a rotina desligada, cria a tarefa e não liga a rotina nem muda o próximo horário', async () => {
    const s = await montar();
    const rotina = await s.criarRotina();
    const resposta = await s.pedir(`/v1/rotinas/${rotina.id}/rodar`, { metodo: 'POST' });
    expect(resposta.status).toBe(201);
    const execucao = EsquemaExecucaoDeRotina.parse(await resposta.json());
    await esperar(() => s.dirigido.turnos.length === 1);
    const [tarefa] = s.tarefas();
    expect(execucao).toMatchObject({ momento: INICIO, origem: 'agora', resultado: 'criada', causa: null, tarefaId: tarefa!.id });
    expect((await s.rotinas())[0]).toMatchObject({ ligada: false, proximoDisparo: null });

    // A regra de não acumular vale também aqui: a resposta diz que pulou e por quê.
    const pulada = EsquemaExecucaoDeRotina.parse(await (await s.pedir(`/v1/rotinas/${rotina.id}/rodar`, { metodo: 'POST' })).json());
    expect(pulada).toMatchObject({ origem: 'agora', resultado: 'pulada', causa: 'anterior_viva', tarefaId: null });
    const versoes = s.eventos.filter((e) => e.tipo === 'rotina_salva').map((e) => e.rotina.atualizadaEm);
    expect(versoes).toEqual([rotina.atualizadaEm, rotina.atualizadaEm + 1, rotina.atualizadaEm + 2]);
    expect((await s.rotinas())[0]).toMatchObject({ atualizadaEm: versoes.at(-1), ligada: false, proximoDisparo: null });
    expect(s.tarefas()).toHaveLength(1);
    expect(await s.erroDe(await s.pedir('/v1/rotinas/abcdefgh12345678/rodar', { metodo: 'POST' }))).toEqual([404, 'nao_encontrado']);
  });

  it('com o ambiente no teto de tarefas, pula', async () => {
    const s = await montar();
    for (let i = 0; i < LIMITES.tarefasAtivasPorAmbiente; i += 1) {
      expect(criarTarefa(s.banco, s.ambienteId, { botId: s.bot.id, templateId: null, titulo: `T${i}`, descricao: '', prioridade: 1 }).ok).toBe(true);
    }
    const rotina = await s.criarRotina();
    const execucao = EsquemaExecucaoDeRotina.parse(await (await s.pedir(`/v1/rotinas/${rotina.id}/rodar`, { metodo: 'POST' })).json());
    expect(execucao).toMatchObject({ resultado: 'pulada', causa: 'limite_de_tarefas', tarefaId: null });
  });

  it('o histórico guarda as últimas execuções, da mais nova para a mais antiga', async () => {
    const s = await montar();
    const rotina = await s.criarRotina();
    for (let i = 0; i <= LIMITES.execucoesPorRotina; i += 1) {
      s.relogio.saltar(INICIO + i);
      expect((await s.pedir(`/v1/rotinas/${rotina.id}/rodar`, { metodo: 'POST' })).status).toBe(201);
    }
    const lista = await s.execucoes(rotina.id);
    expect(lista).toHaveLength(LIMITES.execucoesPorRotina);
    expect(lista[0]?.momento).toBe(INICIO + LIMITES.execucoesPorRotina);
    // A primeira, a única que criou tarefa, saiu do histórico; a tarefa fica.
    expect(lista.at(-1)?.momento).toBe(INICIO + 1);
    expect(lista.every((execucao) => execucao.resultado === 'pulada')).toBe(true);
    expect(s.tarefas()).toHaveLength(1);
  });
});

describe('a restauração', () => {
  it('desliga todas as rotinas, sem tocar nas desligadas', async () => {
    const s = await montar();
    const uma = await s.ligar((await s.criarRotina()).id);
    const outra = await s.ligar((await s.criarRotina({ hora: 18 })).id);
    const desligada = await s.criarRotina({ hora: 20 });
    expect(desligarTodas(s.banco, INICIO + 5)).toBe(2);
    const depois = await s.rotinas();
    // As três nasceram no mesmo instante: a ordem entre elas é a do id, que é sorteado.
    expect(Object.fromEntries(depois.map((rotina) => [rotina.id, [rotina.ligada, rotina.proximoDisparo]]))).toEqual({
      [uma.id]: [false, null],
      [outra.id]: [false, null],
      [desligada.id]: [false, null],
    });
    expect(depois.find((rotina) => rotina.id === desligada.id)?.atualizadaEm).toBe(desligada.atualizadaEm);
  });
});
