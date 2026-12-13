import { LIMITES, revisaoCompleta, type Template, type TemplateEdicao, type TemplateEntrada } from '@awikabot/core';
import { emTransacao, type Banco } from './banco';
import { obterBot } from './bots';
import { motorDecide } from './catalogo';
import { novoId } from './ids';

/**
 * Os templates: o papel que um bot assume numa tarefa, dito em instruções. O template não escolhe
 * motor, modelo nem acesso de quem executa, que são do bot. Os três que nascem com o banco são
 * linhas como as outras: a pessoa edita e apaga. O template diz também se a entrega da tarefa passa
 * por revisão antes de dar por concluída (`revisao`), e, quando a revisão é por bot (`bot`), qual
 * bot revisa e qual template opcional ele segue; quem dispara a revisão e grava o resultado está em
 * `revisao.ts` e na esteira.
 */

interface LinhaTemplate {
  id: string;
  nome: string;
  instrucoes: string;
  revisao: string;
  revisor_bot_id: string | null;
  revisor_template_id: string | null;
  criado_em: number;
  atualizado_em: number;
}

const COLUNAS = 'id, nome, instrucoes, revisao, revisor_bot_id, revisor_template_id, criado_em, atualizado_em';

function deLinha(linha: LinhaTemplate): Template {
  return {
    id: linha.id,
    nome: linha.nome,
    instrucoes: linha.instrucoes,
    revisao: linha.revisao,
    revisorBotId: linha.revisor_bot_id,
    revisorTemplateId: linha.revisor_template_id,
    criadoEm: linha.criado_em,
    atualizadoEm: linha.atualizado_em,
  };
}

export type ResultadoDeTemplate =
  | { ok: true; template: Template }
  | { ok: false; motivo: 'nao_encontrado' | 'dados_invalidos' };

/** Sem os campos do revisor, como o esquema: a revisão sem bot não os leva. */
type OpcionaisDoRevisor = 'revisorBotId' | 'revisorTemplateId';
export type NovoTemplate = Omit<TemplateEntrada, OpcionaisDoRevisor> & Partial<Pick<TemplateEntrada, OpcionaisDoRevisor>>;

export function listarTemplates(banco: Banco): Template[] {
  const linhas = banco.prepare(`SELECT ${COLUNAS} FROM templates ORDER BY criado_em, id`).all() as unknown as LinhaTemplate[];
  return linhas.map(deLinha);
}

export function obterTemplate(banco: Banco, id: string): Template | null {
  const linha = banco.prepare(`SELECT ${COLUNAS} FROM templates WHERE id = ?`).get(id) as unknown as LinhaTemplate | undefined;
  return linha ? deLinha(linha) : null;
}

/**
 * O servidor já guarda `LIMITES.templates` templates, com os de fábrica na conta, e não cabe outro.
 * A rota pergunta antes de criar, no mesmo trecho síncrono da gravação. O teto é o que dá fim à
 * lista, que vai inteira numa resposta, com as instruções de cada um.
 */
export function limiteDeTemplatesAtingido(banco: Banco): boolean {
  const { total } = banco.prepare('SELECT COUNT(*) AS total FROM templates').get() as { total: number };
  return total >= LIMITES.templates;
}

/**
 * Confere a revisão e as referências dela dentro da transação: `revisaoCompleta`, o bot revisor
 * existente num motor com papel de decisão, e o template do revisor existente e diferente do
 * próprio template.
 */
function revisorValido(
  banco: Banco,
  dados: { id?: string; revisao: string; revisorBotId: string | null; revisorTemplateId: string | null },
): boolean {
  if (!revisaoCompleta(dados)) return false;
  if (dados.revisao !== 'bot') return true;
  if (dados.revisorBotId === null) return false;
  const bot = obterBot(banco, dados.revisorBotId);
  if (!bot || !motorDecide(bot.motor) || (bot.especialidade && bot.especialidade.funcao !== 'revisao')) return false;
  if (dados.revisorTemplateId !== null) {
    if (dados.id !== undefined && dados.revisorTemplateId === dados.id) return false;
    if (!obterTemplate(banco, dados.revisorTemplateId)) return false;
  }
  return true;
}

export function criarTemplate(banco: Banco, entrada: NovoTemplate, agora = Date.now()): ResultadoDeTemplate {
  return emTransacao(banco, () => {
    const revisorBotId = entrada.revisorBotId ?? null;
    const revisorTemplateId = entrada.revisorTemplateId ?? null;
    if (!revisorValido(banco, { revisao: entrada.revisao, revisorBotId, revisorTemplateId })) {
      return { ok: false, motivo: 'dados_invalidos' };
    }
    const template: Template = {
      id: novoId(),
      nome: entrada.nome,
      instrucoes: entrada.instrucoes,
      revisao: entrada.revisao,
      revisorBotId,
      revisorTemplateId,
      criadoEm: agora,
      atualizadoEm: agora,
    };
    banco
      .prepare(
        'INSERT INTO templates (id, nome, instrucoes, revisao, revisor_bot_id, revisor_template_id, criado_em, atualizado_em) VALUES (?, ?, ?, ?, ?, ?, ?, ?)',
      )
      .run(template.id, template.nome, template.instrucoes, template.revisao, template.revisorBotId, template.revisorTemplateId, agora, agora);
    return { ok: true, template };
  });
}

export function editarTemplate(banco: Banco, id: string, edicao: TemplateEdicao, agora = Date.now()): ResultadoDeTemplate {
  return emTransacao(banco, () => {
    const atual = obterTemplate(banco, id);
    if (!atual) return { ok: false, motivo: 'nao_encontrado' };
    const revisao = edicao.revisao ?? atual.revisao;
    // Um cliente antigo que tira a revisão por bot manda só `{ revisao: 'nenhuma' }` (ou `'juiz'`),
    // sem conhecer os campos do revisor: sair de `bot` limpa os dois quando a edição não os mandou.
    // Se a edição mandou um id explícito junto com outra revisão, continua sendo recusada abaixo.
    const saiuDeBot = edicao.revisao !== undefined && revisao !== 'bot';
    const revisorBotId = edicao.revisorBotId !== undefined ? edicao.revisorBotId : saiuDeBot ? null : atual.revisorBotId;
    const revisorTemplateId =
      edicao.revisorTemplateId !== undefined ? edicao.revisorTemplateId : saiuDeBot ? null : atual.revisorTemplateId;
    if (!revisorValido(banco, { id, revisao, revisorBotId, revisorTemplateId })) {
      return { ok: false, motivo: 'dados_invalidos' };
    }
    banco
      .prepare(
        'UPDATE templates SET nome = ?, instrucoes = ?, revisao = ?, revisor_bot_id = ?, revisor_template_id = ?, atualizado_em = ? WHERE id = ?',
      )
      .run(edicao.nome ?? atual.nome, edicao.instrucoes ?? atual.instrucoes, revisao, revisorBotId, revisorTemplateId, agora, id);
    return { ok: true, template: obterTemplate(banco, id)! };
  });
}

/** `false` se o template não existe. */
export function apagarTemplate(banco: Banco, id: string): boolean {
  return Number(banco.prepare('DELETE FROM templates WHERE id = ?').run(id).changes) > 0;
}
