import { LIMITES } from '@awikabot/core';
import { EsquemaPergunta, type Pergunta, type ResultadoDaEscada, type SemDecisao } from './decisao';

/**
 * A revisão da entrega de uma tarefa, na parte que não toca em banco nem em motor: a pergunta que o
 * servidor faz ao juiz e a leitura do que a escada devolveu. Quem dispara a revisão e grava o
 * resultado é a esteira (`esteira.ts`, `aplicarRevisao` em `tarefas.ts`).
 *
 * A revisão é uma pergunta fechada, como qualquer decisão (`decisao.ts`): o juiz julga só pelo texto,
 * sem ferramentas. Nada aqui aprova uma ação de um bot; o que a revisão decide é se a tarefa vai
 * para Concluída ou volta a rodar.
 */

/** Quantas reprovações seguidas do juiz levam a tarefa à pessoa, em vez de a mandarem rodar de novo. */
export const REPROVACOES_ATE_A_PESSOA = 2;

/** As duas respostas que a pergunta admite, na ordem em que o juiz as lê. */
export const RESPOSTAS_DA_REVISAO = { aprovada: 'aprovada', reprovada: 'reprovada' } as const;

export const ENUNCIADO_DA_REVISAO = 'A entrega atende ao que a tarefa pede?';

/** O que o juiz recebe para julgar: o pedido, o papel de quem executou e a resposta dele. */
export interface MaterialDaRevisao {
  titulo: string;
  descricao: string;
  /** O template da tarefa, se ela ainda tem um. */
  template: { nome: string; instrucoes: string } | null;
  /** O texto da resposta do bot na tentativa que acabou. */
  entrega: string;
}

function contextoDaRevisao(material: MaterialDaRevisao): string {
  const partes = [`Título da tarefa:\n${material.titulo}`];
  if (material.descricao.trim() !== '') partes.push(`Descrição da tarefa:\n${material.descricao}`);
  if (material.template) {
    partes.push(`Papel de quem executou (template "${material.template.nome}"):\n${material.template.instrucoes}`);
  }
  partes.push(`Entrega (a resposta de quem executou a tarefa):\n${material.entrega}`);
  return partes.join('\n\n');
}

/**
 * A pergunta da revisão, ou `null` se ela não cabe nos limites da decisão. O texto nunca é cortado
 * para caber: o juiz julgaria uma entrega que não é a que foi feita. Quem recebe `null` leva a
 * decisão à pessoa sem perguntar ao juiz.
 */
export function perguntaDaRevisao(material: MaterialDaRevisao): Pergunta | null {
  const pergunta = EsquemaPergunta.safeParse({
    tipo: 'escolha',
    enunciado: ENUNCIADO_DA_REVISAO,
    contexto: contextoDaRevisao(material),
    opcoes: [
      { id: RESPOSTAS_DA_REVISAO.aprovada, texto: 'A entrega atende ao que a tarefa pede.' },
      {
        id: RESPOSTAS_DA_REVISAO.reprovada,
        texto: 'A entrega não atende ao que a tarefa pede. O motivo tem de apontar o que falta ou o que está errado.',
      },
    ],
  });
  return pergunta.success ? pergunta.data : null;
}

/**
 * O que a revisão concluiu. `nota` é o que fica na passagem da tarefa: o motivo do juiz, quando ele
 * decidiu, ou uma frase fixa do servidor, quando não houve decisão.
 */
export interface Veredito {
  tipo: 'aprovada' | 'reprovada' | 'sem_decisao';
  nota: string;
}

/**
 * Por que a revisão ficou sem decisão, dito à pessoa. São frases do servidor: o que o motor
 * escreveu numa resposta ilegível ou fora do esquema nunca vai para a nota.
 */
export const NOTAS_SEM_DECISAO = {
  fora_do_esquema: 'O juiz respondeu fora do que a pergunta admite.',
  ilegivel: 'A resposta do juiz não pôde ser lida.',
  atrasada: 'O juiz não respondeu dentro do prazo.',
  falha: 'O turno do juiz falhou.',
  naoCoube: 'A tarefa e a entrega não cabem na pergunta que o servidor faz ao juiz.',
  semJuiz: 'Nenhum juiz respondeu à revisão.',
  desligada: 'A revisão foi desligada enquanto a entrega esperava. Confira a entrega.',
  partida: 'O servidor reiniciou antes de o juiz decidir.',
} as const satisfies Record<SemDecisao | 'naoCoube' | 'semJuiz' | 'desligada' | 'partida', string>;

/**
 * O mesmo para a revisão por bot: frases fixas do servidor, nunca o texto cru de uma resposta
 * ilegível ou fora do esquema.
 */
export const NOTAS_SEM_DECISAO_BOT = {
  fora_do_esquema: 'O bot revisor respondeu fora do que a pergunta admite.',
  ilegivel: 'A resposta do bot revisor não pôde ser lida.',
  atrasada: 'O bot revisor não respondeu dentro do prazo.',
  falha: 'O turno do bot revisor falhou.',
  parada: 'O turno do bot revisor foi parado.',
  naoCoube: 'A tarefa e a entrega não cabem na pergunta que o servidor faz ao bot revisor.',
  semRevisor: 'O bot revisor escolhido no template não está disponível para revisar.',
  pastaAlterada: 'Outra tarefa usou a pasta antes da revisão. Confira a entrega.',
  partida: 'O servidor reiniciou antes de o bot revisor decidir.',
} as const satisfies Record<SemDecisao | 'parada' | 'naoCoube' | 'semRevisor' | 'pastaAlterada' | 'partida', string>;

export const semDecisao = (nota: string): Veredito => ({ tipo: 'sem_decisao', nota });

/**
 * O motivo do juiz como nota: dentro do limite do contrato e sem meia letra. O motivo chega cortado
 * por contagem de unidades (`lerResposta`), e o corte pode cair no meio de um caractere de duas
 * unidades; a metade que sobra não é texto válido, e um app que confere o texto recusaria a
 * passagem inteira.
 */
export function notaDoJuiz(motivo: string): string {
  let nota = motivo.trim().slice(0, LIMITES.notaDaPassagem);
  const ultima = nota.charCodeAt(nota.length - 1);
  if (ultima >= 0xd800 && ultima <= 0xdbff) nota = nota.slice(0, -1);
  return nota.toWellFormed();
}

/**
 * Lê o resultado da escada. Só a resposta `aprovada` aprova e só a `reprovada` reprova; tudo o mais
 * (nenhum decisor decidiu, ou um valor que a pergunta não tem) fica sem decisão e vai à pessoa.
 */
export function vereditoDaEscada(resultado: ResultadoDaEscada, quem: 'juiz' | 'bot' = 'juiz'): Veredito {
  const notas = quem === 'bot' ? NOTAS_SEM_DECISAO_BOT : NOTAS_SEM_DECISAO;
  if (resultado.quem === 'pessoa') {
    const ultima = resultado.tentativas.at(-1);
    return semDecisao(ultima ? notas[ultima.razao] : quem === 'bot' ? NOTAS_SEM_DECISAO_BOT.semRevisor : NOTAS_SEM_DECISAO.semJuiz);
  }
  const { resposta, motivo } = resultado.decisao;
  if (resposta === RESPOSTAS_DA_REVISAO.aprovada) return { tipo: 'aprovada', nota: notaDoJuiz(motivo) };
  if (resposta === RESPOSTAS_DA_REVISAO.reprovada) return { tipo: 'reprovada', nota: notaDoJuiz(motivo) };
  return semDecisao(notas.fora_do_esquema);
}
