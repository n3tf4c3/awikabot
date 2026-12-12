import { pendenciaDaTarefa, TIPOS_DE_PENDENCIA, type Bot, type ListaPendencias, type Tarefa } from '@awikabot/core';
import type { EstadoAprovacoes } from './aprovacoes';

/**
 * Situação da busca de `GET /v1/pendencias`. `sem_rota` é o servidor anterior à rota: ele não diz
 * nada das tarefas nem da fila, e a lista fica só com os pedidos de aprovação.
 */
export type CargaDePendencias = 'carregando' | 'pronta' | 'falhou' | 'sem_rota';

/** Uma tarefa que espera a pessoa. O celular não tem quadro: guarda só os ids e o tipo, nunca o título. */
export interface PendenciaDeTarefa {
  readonly tipo: 'revisao' | 'falhou';
  readonly tarefaId: string;
  readonly botId: string;
  readonly ambienteId: string;
  /** Desde quando espera: o da lista do servidor; a tarefa que entra por evento conta da última mudança. */
  readonly desde: number;
}

/**
 * O que o celular sabe do que espera a pessoa, fora os pedidos de aprovação, que vêm do estado das
 * aprovações. A lista do servidor é a base, e os eventos a mantêm em dia sem buscar de novo.
 */
export interface EstadoPendencias {
  readonly tarefas: Readonly<Record<string, PendenciaDeTarefa>>;
  /** Desde quando a fila está parada; `null` com a fila andando ou sem saber. */
  readonly esteiraParadaDesde: number | null;
  /** A lista do servidor passou do teto e veio cortada. */
  readonly temMais: boolean;
  readonly carga: CargaDePendencias;
  /**
   * Sobe a cada evento que mexe na lista. Quem busca a lista guarda o valor antes do pedido: o que
   * um evento mudou depois disso vale mais que a resposta, que pode ter sido montada antes dele.
   */
  readonly revisao: number;
  /** A revisão em que um evento mexeu por último em cada tarefa, em cada ambiente e na fila. */
  readonly tarefasTocadas: Readonly<Record<string, number>>;
  readonly ambientesTocados: Readonly<Record<string, number>>;
  readonly esteiraTocada: number;
}

export const PENDENCIAS_VAZIAS: EstadoPendencias = {
  tarefas: {},
  esteiraParadaDesde: null,
  temMais: false,
  carga: 'carregando',
  revisao: 0,
  tarefasTocadas: {},
  ambientesTocados: {},
  esteiraTocada: 0,
};

/** Só as marcas mais novas que `revisao` ainda podem valer contra uma resposta: as outras saem. */
function semMarcasAte(marcas: Readonly<Record<string, number>>, revisao: number): Readonly<Record<string, number>> {
  const ficam = Object.entries(marcas).filter(([, marca]) => marca > revisao);
  return ficam.length === Object.keys(marcas).length ? marcas : Object.fromEntries(ficam);
}

/**
 * Aplica a lista de `GET /v1/pendencias`. `revisaoNoPedido` é a revisão que o app tinha ao pedi-la:
 * a tarefa, o ambiente ou a fila que um evento mudou depois disso ficam como o evento os deixou, e
 * do resto vale a lista. Tipo que o app não conhece é ignorado, como o contrato pede.
 */
export function aplicarListaDePendencias(estado: EstadoPendencias, lista: ListaPendencias, revisaoNoPedido: number): EstadoPendencias {
  const depois = (marca: number | undefined): boolean => marca !== undefined && marca > revisaoNoPedido;
  const tarefas: Record<string, PendenciaDeTarefa> = {};
  let esteiraParadaDesde: number | null = null;
  for (const pendencia of lista.pendencias) {
    if (pendencia.tipo === TIPOS_DE_PENDENCIA.esteiraParada) {
      esteiraParadaDesde = pendencia.desde;
      continue;
    }
    if (pendencia.tipo !== TIPOS_DE_PENDENCIA.revisao && pendencia.tipo !== TIPOS_DE_PENDENCIA.falhou) continue;
    const { tarefaId, botId, ambienteId } = pendencia;
    if (tarefaId === null || botId === null || ambienteId === null) continue;
    if (depois(estado.tarefasTocadas[tarefaId]) || depois(estado.ambientesTocados[ambienteId])) continue;
    tarefas[tarefaId] = { tipo: pendencia.tipo, tarefaId, botId, ambienteId, desde: pendencia.desde };
  }
  for (const local of Object.values(estado.tarefas)) {
    if (depois(estado.tarefasTocadas[local.tarefaId])) tarefas[local.tarefaId] = local;
  }
  return {
    ...estado,
    tarefas,
    esteiraParadaDesde: estado.esteiraTocada > revisaoNoPedido ? estado.esteiraParadaDesde : esteiraParadaDesde,
    temMais: lista.temMais,
    carga: 'pronta',
    tarefasTocadas: semMarcasAte(estado.tarefasTocadas, revisaoNoPedido),
    ambientesTocados: semMarcasAte(estado.ambientesTocados, revisaoNoPedido),
  };
}

/** `tarefa_salva`: a regra do contrato diz se a tarefa espera a pessoa. A que já esperava pelo mesmo motivo guarda o momento. */
export function aplicarTarefaSalva(estado: EstadoPendencias, tarefa: Tarefa): EstadoPendencias {
  const revisao = estado.revisao + 1;
  const tipo = pendenciaDaTarefa(tarefa);
  const tarefas = { ...estado.tarefas };
  if (tipo === null) delete tarefas[tarefa.id];
  else {
    const antes = estado.tarefas[tarefa.id];
    tarefas[tarefa.id] = {
      tipo,
      tarefaId: tarefa.id,
      botId: tarefa.botId,
      ambienteId: tarefa.ambienteId,
      desde: antes?.tipo === tipo ? antes.desde : tarefa.atualizadaEm,
    };
  }
  return { ...estado, tarefas, revisao, tarefasTocadas: { ...estado.tarefasTocadas, [tarefa.id]: revisao } };
}

/** `ambiente_apagado`: as tarefas dele deixam de existir. */
export function aplicarAmbienteApagado(estado: EstadoPendencias, ambienteId: string): EstadoPendencias {
  const revisao = estado.revisao + 1;
  const tarefas = Object.fromEntries(Object.entries(estado.tarefas).filter(([, tarefa]) => tarefa.ambienteId !== ambienteId));
  return { ...estado, tarefas, revisao, ambientesTocados: { ...estado.ambientesTocados, [ambienteId]: revisao } };
}

/**
 * `esteira_mudou` com a fila andando: ela deixa de esperar a pessoa. A fila que para não diz desde
 * quando: quem recebe o evento busca a lista de novo, e o estado não muda aqui.
 */
export function aplicarEsteiraAndando(estado: EstadoPendencias): EstadoPendencias {
  const revisao = estado.revisao + 1;
  return { ...estado, esteiraParadaDesde: null, revisao, esteiraTocada: revisao };
}

/** O nome que a linha mostra quando o bot não está na lista do app. */
export const BOT_DESCONHECIDO = 'Bot desconhecido';

/** Uma linha da tela "Precisa de você". */
export interface LinhaDePendencia {
  readonly chave: string;
  readonly tipo: 'aprovacao' | 'esteira_parada' | 'revisao' | 'falhou';
  readonly titulo: string;
  readonly detalhe: string;
  /** Aonde o toque leva: a conversa do bot, onde está o cartão. `null` no que só abre no desktop. */
  readonly botDaConversa: string | null;
}

function porDesde<T extends { desde: number; id: string }>(a: T, b: T): number {
  return a.desde - b.desde || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
}

/**
 * Tudo o que espera a pessoa, na ordem da rota do servidor: os pedidos de aprovação, a fila parada,
 * as tarefas em Revisão que esperam a pessoa e as tarefas em Falhou; em cada tipo, da que espera há
 * mais tempo em diante. Os pedidos vêm do estado das aprovações, que o fluxo de eventos mantém: um
 * pedido que chega com o app aberto entra na hora. Nenhuma linha leva o resumo do pedido nem o
 * título de uma tarefa, que o celular não tem; e nenhuma decide nada.
 */
export function linhasDePendencias(
  estado: EstadoPendencias,
  aprovacoes: EstadoAprovacoes,
  bots: readonly Bot[] | null,
): LinhaDePendencia[] {
  const nome = (botId: string): string => bots?.find((bot) => bot.id === botId)?.nome ?? BOT_DESCONHECIDO;
  const linhas: LinhaDePendencia[] = Object.values(aprovacoes.porId)
    .filter((aprovacao) => aprovacao.estado === 'pendente')
    .map((aprovacao) => ({ id: aprovacao.id, desde: aprovacao.criadaEm, aprovacao }))
    .sort(porDesde)
    .map(({ aprovacao }) => ({
      chave: `aprovacao:${aprovacao.id}`,
      tipo: 'aprovacao',
      titulo: `${nome(aprovacao.botId)} pede aprovação`,
      detalhe: aprovacao.tarefaId === null ? 'Na conversa do bot.' : 'Numa tarefa. O cartão está na conversa do bot.',
      botDaConversa: aprovacao.botId,
    }));
  if (estado.esteiraParadaDesde !== null) {
    linhas.push({
      chave: 'esteira_parada',
      tipo: 'esteira_parada',
      titulo: 'A fila está parada',
      detalhe: 'Nenhuma tarefa em Pronta começa até alguém retomar a fila, no desktop.',
      botDaConversa: null,
    });
  }
  for (const tipo of ['revisao', 'falhou'] as const) {
    const doTipo = Object.values(estado.tarefas)
      .filter((tarefa) => tarefa.tipo === tipo)
      .map((tarefa) => ({ id: tarefa.tarefaId, desde: tarefa.desde, tarefa }))
      .sort(porDesde);
    for (const { tarefa } of doTipo) {
      linhas.push({
        chave: `${tipo}:${tarefa.tarefaId}`,
        tipo,
        titulo: tipo === 'revisao' ? 'Uma tarefa espera a sua revisão' : 'Uma tarefa falhou',
        detalhe: `${nome(tarefa.botId)} · a tarefa abre no desktop`,
        botDaConversa: null,
      });
    }
  }
  return linhas;
}

/** Só falhas têm nova tentativa. Uma resposta truncada, mesmo bem-sucedida, não confirma uma lista vazia. */
export function situacaoDaLista(estado: EstadoPendencias, cargaDeAprovacoes: 'carregando' | 'pronta' | 'falhou') {
  return {
    carregando: estado.carga === 'carregando' || cargaDeAprovacoes === 'carregando',
    falhou: estado.carga === 'falhou' || cargaDeAprovacoes === 'falhou',
    truncada: estado.temMais,
    semRota: estado.carga === 'sem_rota',
  };
}
