import { LIMITES, type Template, type TemplateEdicao, type TemplateEntrada } from '@awikabot/core';
import type { Banco } from './banco';
import { novoId } from './ids';

/**
 * Os templates: o papel que um bot assume numa tarefa, dito em instruções. O template não escolhe
 * motor, modelo nem acesso, que são do bot. Os três que nascem com o banco são linhas como as
 * outras: a pessoa edita e apaga. O template diz também se a entrega da tarefa passa por revisão
 * antes de dar por concluída (`revisao`); quem revisa e o que acontece depois está em `revisao.ts` e
 * na esteira.
 */

interface LinhaTemplate {
  id: string;
  nome: string;
  instrucoes: string;
  revisao: string;
  criado_em: number;
  atualizado_em: number;
}

const COLUNAS = 'id, nome, instrucoes, revisao, criado_em, atualizado_em';

function deLinha(linha: LinhaTemplate): Template {
  return {
    id: linha.id,
    nome: linha.nome,
    instrucoes: linha.instrucoes,
    revisao: linha.revisao,
    criadoEm: linha.criado_em,
    atualizadoEm: linha.atualizado_em,
  };
}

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

export function criarTemplate(banco: Banco, entrada: TemplateEntrada, agora = Date.now()): Template {
  const template: Template = {
    id: novoId(),
    nome: entrada.nome,
    instrucoes: entrada.instrucoes,
    revisao: entrada.revisao,
    criadoEm: agora,
    atualizadoEm: agora,
  };
  banco
    .prepare('INSERT INTO templates (id, nome, instrucoes, revisao, criado_em, atualizado_em) VALUES (?, ?, ?, ?, ?, ?)')
    .run(template.id, template.nome, template.instrucoes, template.revisao, agora, agora);
  return template;
}

export function editarTemplate(banco: Banco, id: string, edicao: TemplateEdicao, agora = Date.now()): Template | null {
  const atual = obterTemplate(banco, id);
  if (!atual) return null;
  banco
    .prepare('UPDATE templates SET nome = ?, instrucoes = ?, revisao = ?, atualizado_em = ? WHERE id = ?')
    .run(edicao.nome ?? atual.nome, edicao.instrucoes ?? atual.instrucoes, edicao.revisao ?? atual.revisao, agora, id);
  return obterTemplate(banco, id);
}

/** `false` se o template não existe. */
export function apagarTemplate(banco: Banco, id: string): boolean {
  return Number(banco.prepare('DELETE FROM templates WHERE id = ?').run(id).changes) > 0;
}
