import { DESFECHO_QUE_ESPERA_O_JUIZ, LIMITES, TIPOS_DE_PENDENCIA, type ListaPendencias, type Pendencia } from '@awikabot/core';
import type { Banco } from './banco';

interface LinhaDeAprovacao {
  id: string;
  bot_id: string;
  tarefa_id: string | null;
  ambiente_id: string | null;
  criada_em: number;
}

interface LinhaDeTarefa {
  id: string;
  ambiente_id: string;
  bot_id: string;
  desde: number;
}

/**
 * Desde quando a tarefa está como está: a última passagem dela. Toda mudança de coluna grava uma, e
 * a revisão que para na pessoa também. `atualizada_em` não serve, porque a edição da tarefa o muda.
 */
const DESDE = 'COALESCE((SELECT MAX(p.criada_em) FROM tarefa_passagens p WHERE p.tarefa_id = t.id), t.atualizada_em)';

/**
 * A mesma regra de `pendenciaDaTarefa`, do contrato, escrita em SQL: em Revisão, espera a pessoa a
 * tarefa cujo desfecho não é o de quem espera o juiz; em Falhou, toda tarefa; arquivada, nenhuma.
 * O teste confere as duas contra a mesma tabela (`packages/core/casos/pendencia-da-tarefa.json`).
 */
const FILTRO_DA_REVISAO = "t.coluna = 'revisao' AND (t.desfecho IS NULL OR t.desfecho <> ?) AND t.arquivada_em IS NULL";
const FILTRO_DE_FALHOU = "t.coluna = 'falhou' AND t.arquivada_em IS NULL";

/**
 * Tudo o que espera a pessoa, em todos os bots e ambientes: os pedidos de aprovação, a esteira
 * parada, as tarefas em Revisão que pararam nela e as tarefas em Falhou, nessa ordem, e em cada tipo
 * da que espera há mais tempo em diante.
 *
 * É uma leitura: cada pendência já tem dono no banco, ou na memória da esteira, e nada é gravado
 * aqui. A resposta leva só o tipo, o momento e os ids. O resumo do pedido e o título da tarefa não
 * saem por esta rota: quem decide lê o pedido inteiro no cartão, e a entrega, na tarefa.
 *
 * A lista tem teto. Os pedidos de aprovação vêm sempre todos, porque são poucos (um por turno em
 * curso) e são o que vence primeiro; o corte cai nas tarefas, as de Falhou antes, e `temMais` o diz.
 *
 * `esteiraParadaDesde` é o momento em que a esteira parou à espera da pessoa, ou `null` se ela anda.
 */
export function listarPendencias(banco: Banco, esteiraParadaDesde: number | null, limite: number = LIMITES.pendenciasNaLista): ListaPendencias {
  const pendencias: Pendencia[] = [];

  const aprovacoes = banco
    .prepare(
      `SELECT a.id, a.bot_id, a.tarefa_id, a.criada_em, t.ambiente_id
       FROM aprovacoes a LEFT JOIN tarefas t ON t.id = a.tarefa_id
       WHERE a.estado = 'pendente' ORDER BY a.criada_em, a.id`,
    )
    .all() as unknown as LinhaDeAprovacao[];
  for (const linha of aprovacoes) {
    pendencias.push({
      tipo: TIPOS_DE_PENDENCIA.aprovacao,
      desde: linha.criada_em,
      botId: linha.bot_id,
      tarefaId: linha.tarefa_id,
      ambienteId: linha.ambiente_id,
      aprovacaoId: linha.id,
    });
  }

  if (esteiraParadaDesde !== null) {
    pendencias.push({ tipo: TIPOS_DE_PENDENCIA.esteiraParada, desde: esteiraParadaDesde, botId: null, tarefaId: null, ambienteId: null, aprovacaoId: null });
  }

  let temMais = false;
  const juntar = (tipo: Pendencia['tipo'], filtro: string, parametros: string[]): void => {
    // Uma a mais que a vaga que sobra: é como a leitura sabe que cortou.
    const vagas = Math.max(0, limite - pendencias.length);
    const linhas = banco
      .prepare(`SELECT t.id, t.ambiente_id, t.bot_id, ${DESDE} AS desde FROM tarefas t WHERE ${filtro} ORDER BY desde, t.id LIMIT ?`)
      .all(...parametros, vagas + 1) as unknown as LinhaDeTarefa[];
    if (linhas.length > vagas) temMais = true;
    for (const linha of linhas.slice(0, vagas)) {
      pendencias.push({ tipo, desde: linha.desde, botId: linha.bot_id, tarefaId: linha.id, ambienteId: linha.ambiente_id, aprovacaoId: null });
    }
  };
  juntar(TIPOS_DE_PENDENCIA.revisao, FILTRO_DA_REVISAO, [DESFECHO_QUE_ESPERA_O_JUIZ]);
  juntar(TIPOS_DE_PENDENCIA.falhou, FILTRO_DE_FALHOU, []);

  return { pendencias, temMais };
}

/** A tarefa espera a pessoa em Revisão agora. É o que o aviso confere antes de sair. */
export function tarefaEsperaAPessoaNaRevisao(banco: Banco, tarefaId: string): boolean {
  return banco.prepare(`SELECT 1 FROM tarefas t WHERE t.id = ? AND ${FILTRO_DA_REVISAO}`).get(tarefaId, DESFECHO_QUE_ESPERA_O_JUIZ) !== undefined;
}
