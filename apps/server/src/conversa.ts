import type { ListaMensagens, Mensagem } from '@awikabot/core';
import type { Banco } from './banco';
import { novoId } from './ids';

interface LinhaMensagem {
  id: string;
  bot_id: string;
  seq: number;
  papel: Mensagem['papel'];
  texto: string;
  estado: Mensagem['estado'];
  criada_em: number;
  tarefa_id: string | null;
}

const COLUNAS = 'id, bot_id, seq, papel, texto, estado, criada_em, tarefa_id';

function deLinha(linha: LinhaMensagem): Mensagem {
  return {
    id: linha.id,
    botId: linha.bot_id,
    seq: linha.seq,
    papel: linha.papel,
    texto: linha.texto,
    estado: linha.estado,
    criadaEm: linha.criada_em,
    tarefaId: linha.tarefa_id,
  };
}

function pagina(linhas: LinhaMensagem[], limite: number): ListaMensagens {
  return {
    mensagens: linhas.slice(0, limite).reverse().map(deLinha),
    temMais: linhas.length > limite,
  };
}

/**
 * Página da conversa do bot, em ordem crescente. `antes` é o `seq` da mensagem mais antiga já
 * vista. As mensagens das tarefas que o bot executa ficam de fora: moram na mesma tabela, com a
 * ordem dele, mas são de outra conversa, e a página delas é a da tarefa.
 */
export function listarMensagens(banco: Banco, botId: string, antes: number | null, limite: number): ListaMensagens {
  const linhas = (
    antes === null
      ? banco
          .prepare(`SELECT ${COLUNAS} FROM mensagens WHERE bot_id = ? AND tarefa_id IS NULL ORDER BY seq DESC LIMIT ?`)
          .all(botId, limite + 1)
      : banco
          .prepare(`SELECT ${COLUNAS} FROM mensagens WHERE bot_id = ? AND tarefa_id IS NULL AND seq < ? ORDER BY seq DESC LIMIT ?`)
          .all(botId, antes, limite + 1)
  ) as unknown as LinhaMensagem[];
  return pagina(linhas, limite);
}

/** Página das mensagens de uma tarefa, como a da conversa do bot. A ordem é o `seq` do bot que a executa. */
export function listarMensagensDaTarefa(banco: Banco, tarefaId: string, antes: number | null, limite: number): ListaMensagens {
  const linhas = (
    antes === null
      ? banco.prepare(`SELECT ${COLUNAS} FROM mensagens WHERE tarefa_id = ? ORDER BY seq DESC LIMIT ?`).all(tarefaId, limite + 1)
      : banco
          .prepare(`SELECT ${COLUNAS} FROM mensagens WHERE tarefa_id = ? AND seq < ? ORDER BY seq DESC LIMIT ?`)
          .all(tarefaId, antes, limite + 1)
  ) as unknown as LinhaMensagem[];
  return pagina(linhas, limite);
}

/** O texto da última resposta do bot numa tarefa: é a entrega que a revisão julga. `null` se a tarefa nunca rodou. */
export function ultimaRespostaDaTarefa(banco: Banco, tarefaId: string): string | null {
  const linha = banco.prepare("SELECT texto FROM mensagens WHERE tarefa_id = ? AND papel = 'bot' ORDER BY seq DESC LIMIT 1").get(tarefaId) as
    | { texto: string }
    | undefined;
  return linha?.texto ?? null;
}

/** `tarefaId` é a tarefa de que a mensagem faz parte; sem ele, a mensagem é da conversa do bot. */
export function inserirMensagem(
  banco: Banco,
  dados: Pick<Mensagem, 'botId' | 'papel' | 'texto' | 'estado'> & { tarefaId?: string | null },
  agora = Date.now(),
): Mensagem {
  const linha = banco
    .prepare(
      `INSERT INTO mensagens (id, bot_id, seq, papel, texto, estado, criada_em, tarefa_id)
       VALUES (?, ?, (SELECT COALESCE(MAX(seq), 0) + 1 FROM mensagens WHERE bot_id = ?), ?, ?, ?, ?, ?)
       RETURNING ${COLUNAS}`,
    )
    .get(novoId(), dados.botId, dados.botId, dados.papel, dados.texto, dados.estado, agora, dados.tarefaId ?? null) as unknown as LinhaMensagem;
  return deLinha(linha);
}

export function concluirMensagem(banco: Banco, id: string, texto: string, estado: Mensagem['estado']): Mensagem {
  const linha = banco
    .prepare(`UPDATE mensagens SET texto = ?, estado = ? WHERE id = ? RETURNING ${COLUNAS}`)
    .get(texto, estado, id) as unknown as LinhaMensagem;
  return deLinha(linha);
}

/** Guarda o que já chegou de uma resposta em andamento, para sobrar algo se o servidor cair. */
export function gravarParcial(banco: Banco, id: string, texto: string): void {
  banco.prepare("UPDATE mensagens SET texto = ? WHERE id = ? AND estado = 'em_andamento'").run(texto, id);
}

/** Na partida do servidor: turno que ficou pela metade numa queda não vai terminar. Vale também para a resposta de uma tarefa. */
export function marcarInterrompidas(banco: Banco): number {
  const resultado = banco.prepare("UPDATE mensagens SET estado = 'falhou' WHERE estado = 'em_andamento'").run();
  return Number(resultado.changes);
}
