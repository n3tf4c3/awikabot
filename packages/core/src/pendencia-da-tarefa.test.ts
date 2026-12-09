import { describe, expect, it } from 'vitest';
import tabela from '../casos/pendencia-da-tarefa.json';
import {
  DESFECHO_QUE_ESPERA_O_JUIZ,
  EsquemaColunaDaTarefa,
  EsquemaListaPendencias,
  EsquemaPendencia,
  pendenciaDaTarefa,
  TIPOS_DE_PENDENCIA,
  type ColunaDaTarefa,
} from './index';

/**
 * A tabela de quando uma tarefa espera a pessoa contra a regra do contrato. O servidor escreve a
 * mesma regra em SQL (`apps/server/src/pendencias.ts`) e testa contra esta mesma tabela: um caso que
 * passe aqui e falhe lá é a regra que divergiu.
 */

interface Caso {
  caso: string;
  coluna: string;
  desfecho: string | null;
  arquivada: boolean;
  pendencia: string | null;
}

const casos = tabela.casos as Caso[];

describe('pendência de uma tarefa', () => {
  it.each(casos)('$caso', (caso) => {
    const coluna: ColunaDaTarefa = EsquemaColunaDaTarefa.parse(caso.coluna);
    expect(pendenciaDaTarefa({ coluna, desfecho: caso.desfecho, arquivadaEm: caso.arquivada ? 1 : null })).toBe(caso.pendencia);
  });

  it('a tabela cobre todas as colunas e os dois tipos de pendência que uma tarefa pode ser', () => {
    expect(new Set(casos.map((caso) => caso.coluna))).toEqual(new Set(EsquemaColunaDaTarefa.options));
    expect(new Set(casos.map((caso) => caso.pendencia))).toEqual(new Set([null, TIPOS_DE_PENDENCIA.revisao, TIPOS_DE_PENDENCIA.falhou]));
    expect(casos.some((caso) => caso.coluna === 'revisao' && caso.desfecho === DESFECHO_QUE_ESPERA_O_JUIZ)).toBe(true);
  });
});

describe('lista de pendências', () => {
  const pendencia = {
    tipo: TIPOS_DE_PENDENCIA.aprovacao,
    desde: 1,
    botId: 'abcdefgh12345678',
    tarefaId: null,
    ambienteId: null,
    aprovacaoId: 'abcdefgh12345679',
  };

  it('aceita um tipo que este cliente ainda não conhece, se tiver o formato de um rótulo', () => {
    expect(EsquemaPendencia.safeParse({ ...pendencia, tipo: 'rotina_perdida' }).success).toBe(true);
    expect(EsquemaPendencia.safeParse({ ...pendencia, tipo: 'Rotina Perdida' }).success).toBe(false);
  });

  it('a pendência não leva conteúdo: o resumo de um pedido e o título de uma tarefa não passam pelo esquema', () => {
    const lida = EsquemaListaPendencias.parse({ pendencias: [{ ...pendencia, resumo: 'rm -rf build', titulo: 'Tarefa' }], temMais: false });
    expect(lida).toEqual({ pendencias: [pendencia], temMais: false });
  });

  it('todo tipo conhecido tem o formato de um rótulo', () => {
    for (const tipo of Object.values(TIPOS_DE_PENDENCIA)) expect(EsquemaPendencia.safeParse({ ...pendencia, tipo }).success).toBe(true);
  });
});
