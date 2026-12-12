import { describe, expect, it } from 'vitest';
import type { Aprovacao, Bot, ListaPendencias, Pendencia, Tarefa } from '@awikabot/core';
import tabela from '../../../../packages/core/casos/pendencia-da-tarefa.json';
import { APROVACOES_VAZIAS, aplicarEventoDeAprovacao, type EstadoAprovacoes } from './aprovacoes';
import { criarArmazemDados } from './dados';
import {
  BOT_DESCONHECIDO,
  PENDENCIAS_VAZIAS,
  aplicarAmbienteApagado,
  aplicarEsteiraAndando,
  aplicarListaDePendencias,
  aplicarTarefaSalva,
  linhasDePendencias,
  situacaoDaLista,
  type EstadoPendencias,
} from './pendencias';

const BOT = 'bot0000000000001';
const OUTRO_BOT = 'bot0000000000002';
const AMBIENTE = 'amb0000000000001';
const OUTRO_AMBIENTE = 'amb0000000000002';

const id = (prefixo: string, n: number): string => `${prefixo}${String(n).padStart(16 - prefixo.length, '0')}`;

function bot(botId: string, nome: string): Bot {
  return { id: botId, nome, instrucoes: '', modelo: null, motor: 'claude-code', esforco: null, cor: null, acesso: null, criadoEm: 1, atualizadoEm: 1, turnoAtivo: false, tarefaAtiva: null };
}

const BOTS = [bot(BOT, 'Scout'), bot(OUTRO_BOT, 'Faxina')];

function tarefa(n: number, extra: Partial<Tarefa> = {}): Tarefa {
  return {
    id: id('tar', n),
    ambienteId: AMBIENTE,
    botId: BOT,
    templateId: null,
    titulo: `tarefa ${n}`,
    descricao: '',
    prioridade: 'normal',
    coluna: 'backlog',
    desfecho: null,
    tentativas: 0,
    gasto: { duracaoMs: 0, custoUsd: null, tokensEntrada: null, tokensSaida: null },
    prontaEm: null,
    arquivadaEm: null,
    criadaEm: n,
    atualizadaEm: n * 10,
    ...extra,
  } as Tarefa;
}

function pendenciaDeTarefa(tipo: 'revisao' | 'falhou', n: number, desde: number, ambienteId = AMBIENTE): Pendencia {
  return { tipo, desde, botId: BOT, tarefaId: id('tar', n), ambienteId, aprovacaoId: null };
}

const ESTEIRA_PARADA: Pendencia = { tipo: 'esteira_parada', desde: 5, botId: null, tarefaId: null, ambienteId: null, aprovacaoId: null };

const lista = (pendencias: Pendencia[], temMais = false): ListaPendencias => ({ pendencias, temMais });

function pedido(n: number, extra: Partial<Aprovacao> = {}): Aprovacao {
  return {
    id: id('apr', n),
    botId: BOT,
    mensagemId: id('msg', n),
    ferramenta: 'Bash',
    resumo: `comando ${n}`,
    estado: 'pendente',
    criadaEm: n,
    resolvidaEm: null,
    tarefaId: null,
    ...extra,
  };
}

function comPedidos(...pedidos: Aprovacao[]): EstadoAprovacoes {
  return pedidos.reduce((estado, aprovacao) => aplicarEventoDeAprovacao(estado, { tipo: 'aprovacao_pedida', aprovacao }), APROVACOES_VAZIAS);
}

const chaves = (estado: EstadoPendencias, aprovacoes = APROVACOES_VAZIAS): string[] =>
  linhasDePendencias(estado, aprovacoes, BOTS).map((linha) => linha.chave);

describe('a tarefa que espera a pessoa, pela tabela comum', () => {
  it.each(tabela.casos)('$caso', (caso) => {
    const salva = tarefa(1, { coluna: caso.coluna as Tarefa['coluna'], desfecho: caso.desfecho, arquivadaEm: caso.arquivada ? 99 : null });
    const estado = aplicarTarefaSalva(PENDENCIAS_VAZIAS, salva);
    expect(estado.tarefas[salva.id]?.tipo ?? null).toBe(caso.pendencia);
  });
});

describe('a lista do servidor', () => {
  it('entra inteira quando nada mudou durante o pedido, e o tipo desconhecido fica de fora', () => {
    const estado = aplicarListaDePendencias(
      PENDENCIAS_VAZIAS,
      lista([
        ESTEIRA_PARADA,
        pendenciaDeTarefa('revisao', 1, 30),
        pendenciaDeTarefa('falhou', 2, 20),
        { tipo: 'um_tipo_novo', desde: 1, botId: BOT, tarefaId: id('tar', 3), ambienteId: AMBIENTE, aprovacaoId: null },
      ]),
      0,
    );
    expect(estado.carga).toBe('pronta');
    expect(estado.esteiraParadaDesde).toBe(5);
    expect(chaves(estado)).toEqual(['esteira_parada', `revisao:${id('tar', 1)}`, `falhou:${id('tar', 2)}`]);
  });

  it('troca o que o app tinha: a tarefa que saiu da lista sai do app', () => {
    const antes = aplicarListaDePendencias(PENDENCIAS_VAZIAS, lista([pendenciaDeTarefa('falhou', 1, 10), ESTEIRA_PARADA]), 0);
    const depois = aplicarListaDePendencias(antes, lista([pendenciaDeTarefa('revisao', 2, 20)]), antes.revisao);
    expect(chaves(depois)).toEqual([`revisao:${id('tar', 2)}`]);
    expect(depois.esteiraParadaDesde).toBeNull();
  });

  it('não desfaz o que um evento mudou durante o pedido', () => {
    const noPedido = PENDENCIAS_VAZIAS.revisao;
    // Durante o pedido: a tarefa 1 foi devolvida ao Backlog, a 2 falhou, o ambiente 2 foi apagado e a fila voltou a andar.
    let estado = aplicarTarefaSalva(PENDENCIAS_VAZIAS, tarefa(1, { coluna: 'backlog', desfecho: 'falhou' }));
    estado = aplicarTarefaSalva(estado, tarefa(2, { coluna: 'falhou', desfecho: 'falhou', atualizadaEm: 77 }));
    estado = aplicarAmbienteApagado(estado, OUTRO_AMBIENTE);
    estado = aplicarEsteiraAndando(estado);
    // A resposta foi montada antes de tudo isso.
    estado = aplicarListaDePendencias(
      estado,
      lista([ESTEIRA_PARADA, pendenciaDeTarefa('falhou', 1, 10), pendenciaDeTarefa('revisao', 3, 30, OUTRO_AMBIENTE), pendenciaDeTarefa('revisao', 4, 40)]),
      noPedido,
    );
    expect(chaves(estado)).toEqual([`revisao:${id('tar', 4)}`, `falhou:${id('tar', 2)}`]);
    expect(estado.tarefas[id('tar', 2)]?.desde).toBe(77);
    expect(estado.esteiraParadaDesde).toBeNull();
    // A lista seguinte, pedida depois dos eventos, manda em tudo de novo.
    const seguinte = aplicarListaDePendencias(estado, lista([pendenciaDeTarefa('falhou', 1, 10)]), estado.revisao);
    expect(chaves(seguinte)).toEqual([`falhou:${id('tar', 1)}`]);
    expect(seguinte.tarefasTocadas).toEqual({});
    expect(seguinte.ambientesTocados).toEqual({});
  });

  it('a falha e o servidor sem a rota ficam marcados no armazém, sem apagar o que já havia', () => {
    const armazem = criarArmazemDados();
    armazem.despachar({ tipo: 'pendencias_carregadas', lista: lista([pendenciaDeTarefa('falhou', 1, 10)]), revisao: 0 });
    armazem.despachar({ tipo: 'pendencias_falharam' });
    expect(armazem.estado().pendencias.carga).toBe('falhou');
    expect(Object.keys(armazem.estado().pendencias.tarefas)).toEqual([id('tar', 1)]);
    armazem.despachar({ tipo: 'pendencias_sem_rota' });
    expect(armazem.estado().pendencias.carga).toBe('sem_rota');
  });
});

describe('os eventos', () => {
  it('a tarefa que continua esperando pelo mesmo motivo guarda o momento; a que muda de motivo conta de novo', () => {
    let estado = aplicarListaDePendencias(PENDENCIAS_VAZIAS, lista([pendenciaDeTarefa('revisao', 1, 15)]), 0);
    estado = aplicarTarefaSalva(estado, tarefa(1, { coluna: 'revisao', desfecho: 'revisao_sem_acordo', atualizadaEm: 90, titulo: 'editada' }));
    expect(estado.tarefas[id('tar', 1)]?.desde).toBe(15);
    estado = aplicarTarefaSalva(estado, tarefa(1, { coluna: 'falhou', desfecho: 'falhou', atualizadaEm: 95 }));
    expect(estado.tarefas[id('tar', 1)]).toMatchObject({ tipo: 'falhou', desde: 95 });
  });

  it('chegam pelo armazém: tarefa_salva, ambiente_apagado e esteira_mudou', () => {
    const armazem = criarArmazemDados();
    armazem.despachar({ tipo: 'pendencias_carregadas', lista: lista([ESTEIRA_PARADA]), revisao: 0 });
    armazem.despachar({ tipo: 'evento', evento: { tipo: 'tarefa_salva', tarefa: tarefa(1, { coluna: 'falhou', desfecho: 'falhou' }) } });
    armazem.despachar({ tipo: 'evento', evento: { tipo: 'tarefa_salva', tarefa: tarefa(2, { coluna: 'revisao', desfecho: 'revisao_sem_decisao', ambienteId: OUTRO_AMBIENTE }) } });
    expect(chaves(armazem.estado().pendencias)).toEqual(['esteira_parada', `revisao:${id('tar', 2)}`, `falhou:${id('tar', 1)}`]);

    // A fila que para não muda nada aqui: quem recebe o evento busca a lista de novo.
    const antes = armazem.estado();
    armazem.despachar({ tipo: 'evento', evento: { tipo: 'esteira_mudou', andando: false } });
    expect(armazem.estado()).toBe(antes);

    armazem.despachar({ tipo: 'evento', evento: { tipo: 'esteira_mudou', andando: true } });
    armazem.despachar({ tipo: 'evento', evento: { tipo: 'ambiente_apagado', ambienteId: OUTRO_AMBIENTE } });
    expect(chaves(armazem.estado().pendencias)).toEqual([`falhou:${id('tar', 1)}`]);
    armazem.despachar({ tipo: 'evento', evento: { tipo: 'tarefa_salva', tarefa: tarefa(1, { coluna: 'falhou', desfecho: 'falhou', arquivadaEm: 100 }) } });
    expect(chaves(armazem.estado().pendencias)).toEqual([]);
  });
});

describe('as linhas', () => {
  it('pedidos primeiro, do mais antigo; a fila; Revisão; Falhou; e só o pedido leva à conversa', () => {
    const estado = aplicarListaDePendencias(
      PENDENCIAS_VAZIAS,
      lista([pendenciaDeTarefa('falhou', 1, 10), ESTEIRA_PARADA, pendenciaDeTarefa('revisao', 3, 30), pendenciaDeTarefa('revisao', 2, 20)]),
      0,
    );
    const aprovacoes = comPedidos(
      pedido(9, { botId: OUTRO_BOT, tarefaId: id('tar', 1) }),
      pedido(8),
      pedido(7, { estado: 'aprovada', resolvidaEm: 8 }),
      pedido(6, { botId: 'bot0000000000099' }),
    );
    const linhas = linhasDePendencias(estado, aprovacoes, BOTS);
    expect(linhas.map((linha) => [linha.tipo, linha.titulo, linha.detalhe, linha.botDaConversa])).toEqual([
      ['aprovacao', `${BOT_DESCONHECIDO} pede aprovação`, 'Na conversa do bot.', 'bot0000000000099'],
      ['aprovacao', 'Scout pede aprovação', 'Na conversa do bot.', BOT],
      ['aprovacao', 'Faxina pede aprovação', 'Numa tarefa. O cartão está na conversa do bot.', OUTRO_BOT],
      ['esteira_parada', 'A fila está parada', 'Nenhuma tarefa em Pronta começa até alguém retomar a fila, no desktop.', null],
      ['revisao', 'Uma tarefa espera a sua revisão', 'Scout · a tarefa abre no desktop', null],
      ['revisao', 'Uma tarefa espera a sua revisão', 'Scout · a tarefa abre no desktop', null],
      ['falhou', 'Uma tarefa falhou', 'Scout · a tarefa abre no desktop', null],
    ]);
    expect(linhas.slice(4, 6).map((linha) => linha.chave)).toEqual([`revisao:${id('tar', 2)}`, `revisao:${id('tar', 3)}`]);
    // Nenhuma linha leva o resumo do pedido.
    expect(JSON.stringify(linhas)).not.toContain('comando');
  });

  it('a lista incompleta: busca que falhou, dos pedidos ou das tarefas, e lista cortada pelo servidor', () => {
    const pronta = aplicarListaDePendencias(PENDENCIAS_VAZIAS, lista([]), 0);
    expect(situacaoDaLista(pronta, 'pronta').falhou).toBe(false);
    expect(situacaoDaLista(pronta, 'falhou').falhou).toBe(true);
    expect(situacaoDaLista({ ...pronta, carga: 'falhou' }, 'pronta').falhou).toBe(true);
    expect(situacaoDaLista(aplicarListaDePendencias(PENDENCIAS_VAZIAS, lista([], true), 0), 'pronta')).toMatchObject({ falhou: false, truncada: true });
    // O servidor sem a rota não é falha: a tela diz isso de outro jeito.
    expect(situacaoDaLista({ ...pronta, carga: 'sem_rota' }, 'pronta').falhou).toBe(false);
  });
});
