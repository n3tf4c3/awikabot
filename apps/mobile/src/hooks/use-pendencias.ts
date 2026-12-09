import { useState } from 'react';

import { linhasDePendencias, listaIncompleta, type LinhaDePendencia } from '@/lib/pendencias';
import { useDados, useSelecao } from '@/provedores/dados';

interface Pendencias {
  linhas: LinhaDePendencia[];
  /** `true` até a primeira resposta das duas buscas: a dos pedidos e a do que espera a pessoa. */
  carregando: boolean;
  /** Uma das buscas falhou, ou o servidor cortou a lista: pode faltar algo. */
  incompleta: boolean;
  /** O servidor é anterior à lista: só os pedidos de aprovação aparecem. */
  semRota: boolean;
  /** A pessoa puxou a lista para atualizar e as buscas ainda correm. */
  atualizando: boolean;
  atualizar(): void;
}

/**
 * O que espera a pessoa, em todos os bots. Os pedidos vêm do estado das aprovações, que os eventos
 * mantêm; as tarefas e a fila, da lista do servidor, também mantida pelos eventos (`dados.ts`).
 */
export function usePendencias(): Pendencias {
  const { operacoes } = useDados();
  const pendencias = useSelecao((estado) => estado.pendencias);
  const aprovacoes = useSelecao((estado) => estado.aprovacoes);
  const cargaDeAprovacoes = useSelecao((estado) => estado.cargaDeAprovacoes);
  const bots = useSelecao((estado) => estado.bots);
  const [atualizando, definirAtualizando] = useState(false);

  function atualizar(): void {
    definirAtualizando(true);
    // Quem mostra a falha é a própria lista, pelo aviso de lista incompleta.
    Promise.allSettled([operacoes.carregarPendencias(), operacoes.carregarAprovacoes()]).finally(() => definirAtualizando(false));
  }

  return {
    linhas: linhasDePendencias(pendencias, aprovacoes, bots),
    carregando: pendencias.carga === 'carregando' || cargaDeAprovacoes === 'carregando',
    incompleta: listaIncompleta(pendencias, cargaDeAprovacoes),
    semRota: pendencias.carga === 'sem_rota',
    atualizando,
    atualizar,
  };
}
