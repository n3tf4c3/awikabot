import { EsquemaConfiguracaoDoCanal, EsquemaConsultaAoLider, LIMITES } from '@awikabot/core';
import type { Banco } from './banco';
import { obterBot, type BotInterno } from './bots';
import { agendaForaDoInicio } from './canais';
import { motorDecide } from './catalogo';
import { EsquemaPergunta, perguntarA, type Decisor } from './decisao';
import type { GestorDeTurnos } from './turnos';

// A pessoa espera na tela e pode montar a equipe à mão se o líder demorar.
const PRAZO_DO_LIDER_MS = 20_000;

/**
 * A sugestão é uma única pergunta fechada. O nome, o identificador e a função de cada colega vão ao
 * motor do líder. Nem a conversa nem as instruções privadas dos outros bots saem nesse turno.
 */
export async function consultarLider(
  banco: Banco,
  turnos: GestorDeTurnos,
  criarDecisor: (bot: BotInterno) => Decisor,
  liderId: string,
  membros: string[],
  pedido: string,
  sinal: AbortSignal,
): Promise<string[] | null> {
  if (sinal.aborted || turnos.saindo() || turnos.ativo(liderId)) return null;
  const consulta = EsquemaConsultaAoLider.safeParse({ texto: pedido });
  if (!consulta.success || !EsquemaConfiguracaoDoCanal.safeParse({ membros, liderId }).success) return null;
  const equipe = [];
  let lider: BotInterno | undefined;
  for (const id of membros) {
    const bot = obterBot(banco, id);
    if (!bot) return null;
    if (id === liderId) lider = bot;
    equipe.push({ id, nome: bot.nome, ...(bot.especialidade && { funcao: bot.especialidade.funcao }) });
  }
  if (!lider || !motorDecide(lider.motor)) return null;
  const pergunta = EsquemaPergunta.safeParse({
    tipo: 'equipe',
    membros,
    enunciado: [
      'Quem deve atender o pedido do canal? Indique a menor equipe suficiente, na ordem dos repasses.',
      `Escolha até ${LIMITES.etapasDoCanal} membros. Prefira um único bot para uma tarefa simples.`,
      'Para pedidos manuais, escolha quem faz o trabalho. Omita o agendador, que só inicia uma sequência.',
      'Se faltar informação ou não houver um responsável adequado, devolva uma lista vazia.',
      'A pessoa vai conferir a sugestão. Não execute a tarefa nem autorize ações.',
    ].join(' '),
    contexto: JSON.stringify({ pedido: consulta.data.texto, liderId, equipe }),
  });
  if (!pergunta.success) return null;
  const decisor = criarDecisor(lider);
  const controle = new AbortController();
  const parada = AbortSignal.any([sinal, controle.signal]);
  const soltar = turnos.reservarVaga(() => controle.abort(), { botId: liderId });
  if (!soltar) return null;

  // O prazo da pergunta pode vencer antes de o processo encerrar. Só o turno devolve a vaga.
  const degrau: Decisor = {
    id: decisor.id,
    prazoMs: Math.min(PRAZO_DO_LIDER_MS, decisor.prazoMs),
    async decidir(feita, prazo) {
      try {
        if (parada.aborted) return null;
        return await decisor.decidir(feita, AbortSignal.any([parada, prazo]));
      } finally {
        soltar();
      }
    },
  };
  const resultado = await perguntarA(degrau, pergunta.data);
  if (parada.aborted || !('resposta' in resultado)) return null;
  const { resposta } = resultado;
  // A sugestão precisa ser aplicável com as funções atuais, inclusive se mudaram durante a consulta.
  if (!Array.isArray(resposta) || resposta.length === 0 || agendaForaDoInicio(banco, resposta)) return null;
  return resposta;
}
