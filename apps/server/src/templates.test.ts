// Os templates no banco: os três de fábrica, e o banco de uma versão anterior que os ganha ao abrir.
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, rmSync } from 'node:fs';
import { afterAll, describe, expect, it } from 'vitest';
import { EsquemaTemplate, LIMITES } from '@awikabot/core';
import { abrirBanco, VERSAO_DO_ESQUEMA } from './banco';
import { criarBot, listarBots } from './bots';
import { MOTOR_ANTIGRAVITY, MOTOR_CODEX } from './catalogo';
import { apagarTemplate, criarTemplate, editarTemplate, limiteDeTemplatesAtingido, listarTemplates, obterTemplate } from './templates';

const pasta = mkdtempSync(path.join(os.tmpdir(), 'awikabot-templates-'));
afterAll(() => {
  rmSync(pasta, { recursive: true, force: true });
});

/** As sete migrações publicadas antes dos templates. */
const VERSAO_SEM_TEMPLATES = 7;

describe('templates de fábrica', () => {
  it('nascem três, dentro do contrato, com ids fixos e na ordem da migração', () => {
    const banco = abrirBanco(':memory:');
    const templates = listarTemplates(banco);
    expect(templates.map((template) => [template.id, template.nome])).toEqual([
      ['tplprogramador01', 'Programador'],
      ['tplrevisor000001', 'Revisor'],
      ['tplpesquisador01', 'Pesquisador'],
    ]);
    for (const template of templates) {
      expect(EsquemaTemplate.safeParse(template).success).toBe(true);
      expect(template.instrucoes.length).toBeLessThanOrEqual(LIMITES.instrucoes);
      expect(template.criadoEm).toBe(template.atualizadoEm);
      // Nenhum de fábrica pede revisão: quem a quer liga no template.
      expect(template.revisao).toBe('nenhuma');
    }
    banco.close();
  });

  it('o banco de uma versão anterior os ganha ao abrir, sem perder os bots, e só uma vez', () => {
    const arquivo = path.join(pasta, 'sem-templates.db');
    const antigo = abrirBanco(arquivo, VERSAO_SEM_TEMPLATES);
    antigo
      .prepare("INSERT INTO bots (id, nome, instrucoes, motor, criado_em, atualizado_em) VALUES ('abcdefgh12345678', 'Antigo', '', 'claude-code', 1, 1)")
      .run();
    expect(() => antigo.prepare('SELECT 1 FROM templates').get()).toThrow();
    antigo.close();

    const banco = abrirBanco(arquivo);
    expect((banco.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA);
    expect(listarBots(banco).map((bot) => bot.nome)).toEqual(['Antigo']);
    expect(listarTemplates(banco)).toHaveLength(3);
    // O que a pessoa apagou não volta na abertura seguinte: a migração roda uma vez só.
    expect(apagarTemplate(banco, 'tplrevisor000001')).toBe(true);
    banco.close();
    const deNovo = abrirBanco(arquivo);
    expect(listarTemplates(deNovo).map((template) => template.nome)).toEqual(['Programador', 'Pesquisador']);
    deNovo.close();
  });
});

describe('templates da pessoa', () => {
  it('cria, edita só o que a edição traz e apaga', () => {
    const banco = abrirBanco(':memory:');
    const criado = criarTemplate(banco, { nome: 'Testador', instrucoes: 'Escreva o teste antes.', revisao: 'nenhuma' }, 5_000_000_000_000);
    if (!criado.ok) throw new Error('esperava criar');
    expect(EsquemaTemplate.parse(criado.template)).toEqual(obterTemplate(banco, criado.template.id));
    // O mais novo vai para o fim da lista.
    expect(listarTemplates(banco).at(-1)?.id).toBe(criado.template.id);

    const editado = editarTemplate(banco, criado.template.id, { nome: 'Testador 2' }, 5_000_000_000_001);
    expect(editado).toEqual({
      ok: true,
      template: expect.objectContaining({
        nome: 'Testador 2',
        instrucoes: 'Escreva o teste antes.',
        criadoEm: 5_000_000_000_000,
        atualizadoEm: 5_000_000_000_001,
      }),
    });
    expect(editarTemplate(banco, criado.template.id, { instrucoes: '' })).toEqual({
      ok: true,
      template: expect.objectContaining({ nome: 'Testador 2', instrucoes: '' }),
    });

    expect(apagarTemplate(banco, criado.template.id)).toBe(true);
    expect(apagarTemplate(banco, criado.template.id)).toBe(false);
    expect(obterTemplate(banco, criado.template.id)).toBeNull();
    expect(editarTemplate(banco, criado.template.id, { nome: 'X' })).toEqual({ ok: false, motivo: 'nao_encontrado' });
    banco.close();
  });

  it('guarda quem revisa a entrega, e a edição só troca a revisão quando a traz', () => {
    const banco = abrirBanco(':memory:');
    const criado = criarTemplate(banco, { nome: 'Com revisão', instrucoes: 'Entregue o resumo.', revisao: 'juiz' }, 5_000_000_000_000);
    if (!criado.ok) throw new Error('esperava criar');
    expect(criado.template.revisao).toBe('juiz');
    expect(EsquemaTemplate.parse(criado.template)).toEqual(obterTemplate(banco, criado.template.id));
    expect(listarTemplates(banco).map((template) => template.revisao)).toEqual(['nenhuma', 'nenhuma', 'nenhuma', 'juiz']);

    // Mudar o nome não desliga a revisão.
    expect(editarTemplate(banco, criado.template.id, { nome: 'Outro nome' })).toEqual({
      ok: true,
      template: expect.objectContaining({ nome: 'Outro nome', instrucoes: 'Entregue o resumo.', revisao: 'juiz' }),
    });
    expect(editarTemplate(banco, criado.template.id, { revisao: 'nenhuma' })).toEqual({
      ok: true,
      template: expect.objectContaining({ nome: 'Outro nome', instrucoes: 'Entregue o resumo.', revisao: 'nenhuma' }),
    });
    expect(editarTemplate(banco, 'tplprogramador01', { revisao: 'juiz' })).toEqual({
      ok: true,
      template: expect.objectContaining({ nome: 'Programador', revisao: 'juiz' }),
    });
    expect(obterTemplate(banco, 'tplrevisor000001')?.revisao).toBe('nenhuma');
    banco.close();
  });

  it('revisão por bot exige bot existente com papel de decisão e recusa autorreferência e combinações inválidas', () => {
    const banco = abrirBanco(':memory:');
    const botClaude = criarBot(banco, { nome: 'Revisor Claude', instrucoes: '', modelo: null });
    const botCodex = criarBot(banco, { nome: 'Revisor Codex', instrucoes: '', modelo: null, motor: MOTOR_CODEX });
    const botAgy = criarBot(banco, { nome: 'Worker Agy', instrucoes: '', modelo: null, motor: MOTOR_ANTIGRAVITY });

    // Bot de Claude Code e Codex têm papel de decisão; Antigravity não.
    const criado = criarTemplate(banco, {
      nome: 'Revisado por bot',
      instrucoes: 'Entregue.',
      revisao: 'bot',
      revisorBotId: botClaude.id,
      revisorTemplateId: 'tplrevisor000001',
    });
    expect(criado).toEqual({
      ok: true,
      template: expect.objectContaining({
        revisao: 'bot',
        revisorBotId: botClaude.id,
        revisorTemplateId: 'tplrevisor000001',
      }),
    });
    if (!criado.ok) throw new Error('esperava criar');
    expect(EsquemaTemplate.parse(criado.template)).toEqual(obterTemplate(banco, criado.template.id));

    expect(
      criarTemplate(banco, { nome: 'Codex revisor', instrucoes: '', revisao: 'bot', revisorBotId: botCodex.id }),
    ).toEqual({
      ok: true,
      template: expect.objectContaining({ revisao: 'bot', revisorBotId: botCodex.id, revisorTemplateId: null }),
    });

    // Recusas na criação: sem bot, bot inexistente, motor sem decisão, template inexistente, revisor em 'nenhuma'/'juiz'.
    expect(criarTemplate(banco, { nome: 'Sem bot', instrucoes: '', revisao: 'bot' })).toEqual({ ok: false, motivo: 'dados_invalidos' });
    expect(
      criarTemplate(banco, { nome: 'Bot sumido', instrucoes: '', revisao: 'bot', revisorBotId: 'botquenaoha00001' }),
    ).toEqual({ ok: false, motivo: 'dados_invalidos' });
    expect(
      criarTemplate(banco, { nome: 'Motor sem decisão', instrucoes: '', revisao: 'bot', revisorBotId: botAgy.id }),
    ).toEqual({ ok: false, motivo: 'dados_invalidos' });
    expect(
      criarTemplate(banco, {
        nome: 'Template sumido',
        instrucoes: '',
        revisao: 'bot',
        revisorBotId: botClaude.id,
        revisorTemplateId: 'tplquenaoha00001',
      }),
    ).toEqual({ ok: false, motivo: 'dados_invalidos' });
    expect(
      criarTemplate(banco, { nome: 'Inconsistente', instrucoes: '', revisao: 'juiz', revisorBotId: botClaude.id }),
    ).toEqual({ ok: false, motivo: 'dados_invalidos' });

    // Edição: preservar revisor ao renomear, recusar autorreferência, recusar limpar bot mantendo 'bot'.
    expect(editarTemplate(banco, criado.template.id, { nome: 'Renomeado' })).toEqual({
      ok: true,
      template: expect.objectContaining({ nome: 'Renomeado', revisao: 'bot', revisorBotId: botClaude.id, revisorTemplateId: 'tplrevisor000001' }),
    });
    expect(editarTemplate(banco, criado.template.id, { revisorTemplateId: criado.template.id })).toEqual({
      ok: false,
      motivo: 'dados_invalidos',
    });
    expect(editarTemplate(banco, criado.template.id, { revisorBotId: null })).toEqual({ ok: false, motivo: 'dados_invalidos' });
    expect(editarTemplate(banco, criado.template.id, { revisorBotId: botAgy.id })).toEqual({ ok: false, motivo: 'dados_invalidos' });
    expect(editarTemplate(banco, criado.template.id, { revisorTemplateId: null })).toEqual({
      ok: true,
      template: expect.objectContaining({ revisao: 'bot', revisorBotId: botClaude.id, revisorTemplateId: null }),
    });

    // Compatibilidade com cliente antigo: mudar para 'nenhuma' ou 'juiz' sem mandar os campos do revisor limpa os dois.
    expect(editarTemplate(banco, criado.template.id, { revisao: 'nenhuma' })).toEqual({
      ok: true,
      template: expect.objectContaining({ revisao: 'nenhuma', revisorBotId: null, revisorTemplateId: null }),
    });
    // Mas mandar revisor explícito junto com outra revisão continua sendo recusado.
    expect(editarTemplate(banco, criado.template.id, { revisao: 'juiz', revisorBotId: botClaude.id })).toEqual({
      ok: false,
      motivo: 'dados_invalidos',
    });
    expect(editarTemplate(banco, criado.template.id, { revisao: 'bot' })).toEqual({ ok: false, motivo: 'dados_invalidos' });
    banco.close();
  });

  it('o servidor guarda até LIMITES.templates templates, com os de fábrica na conta, e apagar um abre a vaga', () => {
    const banco = abrirBanco(':memory:');
    expect(limiteDeTemplatesAtingido(banco)).toBe(false);
    const inserir = banco.prepare("INSERT INTO templates (id, nome, instrucoes, criado_em, atualizado_em) VALUES (?, 'T', '', 1, 1)");
    for (let i = listarTemplates(banco).length; i < LIMITES.templates - 1; i += 1) inserir.run(`cheio${String(i).padStart(11, '0')}`);
    expect(limiteDeTemplatesAtingido(banco)).toBe(false);
    const ultimo = criarTemplate(banco, { nome: 'O último que cabe', instrucoes: '', revisao: 'nenhuma' });
    if (!ultimo.ok) throw new Error('esperava criar');
    expect(listarTemplates(banco)).toHaveLength(LIMITES.templates);
    expect(limiteDeTemplatesAtingido(banco)).toBe(true);
    expect(apagarTemplate(banco, ultimo.template.id)).toBe(true);
    expect(limiteDeTemplatesAtingido(banco)).toBe(false);
    banco.close();
  });
});
