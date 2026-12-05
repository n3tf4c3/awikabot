// Os templates no banco: os três de fábrica, e o banco de uma versão anterior que os ganha ao abrir.
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, rmSync } from 'node:fs';
import { afterAll, describe, expect, it } from 'vitest';
import { EsquemaTemplate, LIMITES } from '@awikabot/core';
import { abrirBanco, VERSAO_DO_ESQUEMA } from './banco';
import { listarBots } from './bots';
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
    expect(EsquemaTemplate.parse(criado)).toEqual(obterTemplate(banco, criado.id));
    // O mais novo vai para o fim da lista.
    expect(listarTemplates(banco).at(-1)?.id).toBe(criado.id);

    const editado = editarTemplate(banco, criado.id, { nome: 'Testador 2' }, 5_000_000_000_001);
    expect(editado).toMatchObject({ nome: 'Testador 2', instrucoes: 'Escreva o teste antes.', criadoEm: 5_000_000_000_000, atualizadoEm: 5_000_000_000_001 });
    expect(editarTemplate(banco, criado.id, { instrucoes: '' })).toMatchObject({ nome: 'Testador 2', instrucoes: '' });

    expect(apagarTemplate(banco, criado.id)).toBe(true);
    expect(apagarTemplate(banco, criado.id)).toBe(false);
    expect(obterTemplate(banco, criado.id)).toBeNull();
    expect(editarTemplate(banco, criado.id, { nome: 'X' })).toBeNull();
    banco.close();
  });

  it('guarda quem revisa a entrega, e a edição só troca a revisão quando a traz', () => {
    const banco = abrirBanco(':memory:');
    const criado = criarTemplate(banco, { nome: 'Com revisão', instrucoes: 'Entregue o resumo.', revisao: 'juiz' }, 5_000_000_000_000);
    expect(criado.revisao).toBe('juiz');
    expect(EsquemaTemplate.parse(criado)).toEqual(obterTemplate(banco, criado.id));
    expect(listarTemplates(banco).map((template) => template.revisao)).toEqual(['nenhuma', 'nenhuma', 'nenhuma', 'juiz']);

    // Mudar o nome não desliga a revisão.
    expect(editarTemplate(banco, criado.id, { nome: 'Outro nome' })).toMatchObject({ nome: 'Outro nome', instrucoes: 'Entregue o resumo.', revisao: 'juiz' });
    expect(editarTemplate(banco, criado.id, { revisao: 'nenhuma' })).toMatchObject({ nome: 'Outro nome', instrucoes: 'Entregue o resumo.', revisao: 'nenhuma' });
    expect(editarTemplate(banco, 'tplprogramador01', { revisao: 'juiz' })).toMatchObject({ nome: 'Programador', revisao: 'juiz' });
    expect(obterTemplate(banco, 'tplrevisor000001')?.revisao).toBe('nenhuma');
    banco.close();
  });

  it('o servidor guarda até LIMITES.templates templates, com os de fábrica na conta, e apagar um abre a vaga', () => {
    const banco = abrirBanco(':memory:');
    expect(limiteDeTemplatesAtingido(banco)).toBe(false);
    const inserir = banco.prepare("INSERT INTO templates (id, nome, instrucoes, criado_em, atualizado_em) VALUES (?, 'T', '', 1, 1)");
    for (let i = listarTemplates(banco).length; i < LIMITES.templates - 1; i += 1) inserir.run(`cheio${String(i).padStart(11, '0')}`);
    expect(limiteDeTemplatesAtingido(banco)).toBe(false);
    const ultimo = criarTemplate(banco, { nome: 'O último que cabe', instrucoes: '', revisao: 'nenhuma' });
    expect(listarTemplates(banco)).toHaveLength(LIMITES.templates);
    expect(limiteDeTemplatesAtingido(banco)).toBe(true);
    expect(apagarTemplate(banco, ultimo.id)).toBe(true);
    expect(limiteDeTemplatesAtingido(banco)).toBe(false);
    banco.close();
  });
});
