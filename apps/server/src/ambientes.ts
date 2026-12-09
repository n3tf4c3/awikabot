import path from 'node:path';
import { EsquemaAmbiente, LIMITES, type Ambiente, type AmbienteEdicao, type AmbienteEntrada } from '@awikabot/core';
import { emTransacao, type Banco } from './banco';
import { novoId } from './ids';

/**
 * Os ambientes: cada um é uma pasta de trabalho no servidor e as tarefas que rodam nela, uma por
 * vez. O banco guarda só o id e o nome; a pasta sai do id, e o servidor nunca a apaga.
 */

interface LinhaAmbiente {
  id: string;
  nome: string;
  criado_em: number;
  atualizado_em: number;
}

const COLUNAS = 'id, nome, criado_em, atualizado_em';

function deLinha(linha: LinhaAmbiente): Ambiente {
  return { id: linha.id, nome: linha.nome, criadoEm: linha.criado_em, atualizadoEm: linha.atualizado_em };
}

/** O prefixo impede que a pasta de um ambiente coincida com a de um bot, que é o id dele, sem mais nada. */
const PREFIXO_DA_PASTA = 'amb-';

/**
 * A pasta de trabalho de um ambiente, dentro de `raiz`, que é a mesma `trabalho/` dos bots: o
 * backup e a restauração já a levam. Só o id entra no caminho, e só no formato dos ids que o
 * servidor gera; o nome do ambiente e qualquer outro texto do app nunca entram. Lança se o id não
 * tem esse formato: um caminho montado com outra coisa sairia da raiz.
 */
export function pastaDoAmbiente(raiz: string, ambienteId: string): string {
  // O formato é o do contrato: a regra do id não é escrita de novo aqui.
  if (!EsquemaAmbiente.shape.id.safeParse(ambienteId).success) throw new Error('ambientes: id de ambiente fora do formato');
  return path.resolve(raiz, `${PREFIXO_DA_PASTA}${ambienteId}`);
}

/** Do mais antigo para o mais novo. */
export function listarAmbientes(banco: Banco): Ambiente[] {
  const linhas = banco.prepare(`SELECT ${COLUNAS} FROM ambientes ORDER BY criado_em, id`).all() as unknown as LinhaAmbiente[];
  return linhas.map(deLinha);
}

export function obterAmbiente(banco: Banco, id: string): Ambiente | null {
  const linha = banco.prepare(`SELECT ${COLUNAS} FROM ambientes WHERE id = ?`).get(id) as unknown as LinhaAmbiente | undefined;
  return linha ? deLinha(linha) : null;
}

/**
 * O servidor já guarda `LIMITES.ambientes` ambientes, e não cabe outro. A rota pergunta antes de
 * criar, no mesmo trecho síncrono da gravação. O teto é o que dá fim à lista, que vai inteira numa
 * resposta, e à conta de tarefas vivas, que tem teto por ambiente.
 */
export function limiteDeAmbientesAtingido(banco: Banco): boolean {
  const { total } = banco.prepare('SELECT COUNT(*) AS total FROM ambientes').get() as { total: number };
  return total >= LIMITES.ambientes;
}

/** A pasta não nasce aqui: só no primeiro turno de uma tarefa do ambiente. */
export function criarAmbiente(banco: Banco, entrada: AmbienteEntrada, agora = Date.now()): Ambiente {
  const ambiente: Ambiente = { id: novoId(), nome: entrada.nome, criadoEm: agora, atualizadoEm: agora };
  banco.prepare('INSERT INTO ambientes (id, nome, criado_em, atualizado_em) VALUES (?, ?, ?, ?)').run(ambiente.id, ambiente.nome, agora, agora);
  return ambiente;
}

/** O nome é tudo o que se edita: o id, e com ele a pasta, não muda nunca. */
export function editarAmbiente(banco: Banco, id: string, edicao: AmbienteEdicao, agora = Date.now()): Ambiente | null {
  const mudou = Number(banco.prepare('UPDATE ambientes SET nome = ?, atualizado_em = ? WHERE id = ?').run(edicao.nome, agora, id).changes) > 0;
  return mudou ? obterAmbiente(banco, id) : null;
}

/**
 * Só o ambiente sem tarefa nenhuma se apaga, e as arquivadas contam: tarefa não se apaga, e a
 * arquivada continua no banco, com o histórico dela, apontando para o ambiente. A rotina que cria
 * tarefas nele também o segura. A pasta fica no disco.
 */
export function apagarAmbiente(banco: Banco, id: string): 'apagado' | 'nao_encontrado' | 'ambiente_com_tarefas' | 'ambiente_com_rotinas' {
  return emTransacao(banco, () => {
    if (!obterAmbiente(banco, id)) return 'nao_encontrado';
    if (banco.prepare('SELECT 1 FROM tarefas WHERE ambiente_id = ? LIMIT 1').get(id)) return 'ambiente_com_tarefas';
    if (banco.prepare('SELECT 1 FROM rotinas WHERE ambiente_id = ? LIMIT 1').get(id)) return 'ambiente_com_rotinas';
    banco.prepare('DELETE FROM ambientes WHERE id = ?').run(id);
    return 'apagado';
  });
}
