// Os ambientes no banco, e a pasta de trabalho de cada um, que sai do id e de mais nada.
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { EsquemaAmbiente, LIMITES } from '@awikabot/core';
import { apagarAmbiente, criarAmbiente, editarAmbiente, limiteDeAmbientesAtingido, listarAmbientes, obterAmbiente, pastaDoAmbiente } from './ambientes';
import { abrirBanco } from './banco';
import { criarBot } from './bots';
import { novoId } from './ids';
import { arquivarTarefa, criarTarefa } from './tarefas';

describe('ambientes da pessoa', () => {
  it('cria, lista do mais antigo para o mais novo, edita o nome e apaga', () => {
    const banco = abrirBanco(':memory:');
    try {
      expect(listarAmbientes(banco)).toEqual([]);
      const site = criarAmbiente(banco, { nome: 'Site' }, 5_000_000_000_000);
      const api = criarAmbiente(banco, { nome: 'API' }, 5_000_000_000_001);
      expect(EsquemaAmbiente.parse(site)).toEqual(obterAmbiente(banco, site.id));
      expect(site).toMatchObject({ nome: 'Site', criadoEm: 5_000_000_000_000, atualizadoEm: 5_000_000_000_000 });
      expect(listarAmbientes(banco).map((ambiente) => ambiente.nome)).toEqual(['Site', 'API']);

      const editado = editarAmbiente(banco, site.id, { nome: 'Site novo' }, 5_000_000_000_002);
      // O id não muda com o nome: a pasta do ambiente continua a mesma.
      expect(editado).toEqual({ id: site.id, nome: 'Site novo', criadoEm: 5_000_000_000_000, atualizadoEm: 5_000_000_000_002 });
      expect(obterAmbiente(banco, api.id)?.nome).toBe('API');

      expect(apagarAmbiente(banco, site.id)).toBe('apagado');
      expect(apagarAmbiente(banco, site.id)).toBe('nao_encontrado');
      expect(obterAmbiente(banco, site.id)).toBeNull();
      expect(editarAmbiente(banco, site.id, { nome: 'X' })).toBeNull();
      expect(listarAmbientes(banco).map((ambiente) => ambiente.nome)).toEqual(['API']);
    } finally {
      banco.close();
    }
  });

  it('o ambiente com tarefa não se apaga, nem com ela arquivada', () => {
    const banco = abrirBanco(':memory:');
    try {
      const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
      const ambiente = criarAmbiente(banco, { nome: 'Site' });
      const vazio = criarAmbiente(banco, { nome: 'Vazio' });
      const criada = criarTarefa(banco, ambiente.id, { botId: bot.id, templateId: null, titulo: 'Tarefa', descricao: '', prioridade: 1 });
      if (!criada.ok) throw new Error(criada.motivo);

      expect(apagarAmbiente(banco, ambiente.id)).toBe('ambiente_com_tarefas');
      expect(obterAmbiente(banco, ambiente.id)).not.toBeNull();
      expect(arquivarTarefa(banco, criada.tarefa.id).ok).toBe(true);
      expect(apagarAmbiente(banco, ambiente.id)).toBe('ambiente_com_tarefas');
      expect(obterAmbiente(banco, ambiente.id)).not.toBeNull();
      // A tarefa de um ambiente não prende o outro.
      expect(apagarAmbiente(banco, vazio.id)).toBe('apagado');
      expect(banco.isTransaction).toBe(false);
    } finally {
      banco.close();
    }
  });

  it('o servidor guarda até LIMITES.ambientes ambientes, e apagar um abre a vaga', () => {
    const banco = abrirBanco(':memory:');
    try {
      expect(limiteDeAmbientesAtingido(banco)).toBe(false);
      const inserir = banco.prepare("INSERT INTO ambientes (id, nome, criado_em, atualizado_em) VALUES (?, 'A', 1, 1)");
      for (let i = 0; i < LIMITES.ambientes - 1; i += 1) inserir.run(`cheio${String(i).padStart(11, '0')}`);
      expect(limiteDeAmbientesAtingido(banco)).toBe(false);
      const ultimo = criarAmbiente(banco, { nome: 'O último que cabe' });
      expect(listarAmbientes(banco)).toHaveLength(LIMITES.ambientes);
      expect(limiteDeAmbientesAtingido(banco)).toBe(true);
      expect(apagarAmbiente(banco, ultimo.id)).toBe('apagado');
      expect(limiteDeAmbientesAtingido(banco)).toBe(false);
    } finally {
      banco.close();
    }
  });
});

describe('pasta do ambiente', () => {
  const raiz = path.resolve('dados-de-teste', 'trabalho');

  it('sai do id e de mais nada: fica dentro da raiz, com o prefixo, e não muda com o nome', () => {
    const banco = abrirBanco(':memory:');
    try {
      // Um nome que, se entrasse no caminho, sairia da raiz.
      const ambiente = criarAmbiente(banco, { nome: '../../etc/passwd' });
      const pasta = pastaDoAmbiente(raiz, ambiente.id);
      expect(pasta).toBe(path.join(raiz, `amb-${ambiente.id}`));
      expect(path.dirname(pasta)).toBe(raiz);
      expect(pasta).not.toContain('etc');

      const editado = editarAmbiente(banco, ambiente.id, { nome: 'C:\\Windows' });
      expect(pastaDoAmbiente(raiz, editado!.id)).toBe(pasta);
      // Dois ambientes com o mesmo nome têm pastas diferentes.
      const outro = criarAmbiente(banco, { nome: 'C:\\Windows' });
      expect(pastaDoAmbiente(raiz, outro.id)).not.toBe(pasta);
    } finally {
      banco.close();
    }
  });

  it('nunca coincide com a pasta de um bot, que é o id dele sem prefixo', () => {
    const id = novoId();
    expect(pastaDoAmbiente(raiz, id)).not.toBe(path.resolve(raiz, id));
    expect(path.basename(pastaDoAmbiente(raiz, id))).toHaveLength(id.length + 4);
  });

  it.each([
    ['um caminho para fora da raiz', '../../../etc'],
    ['um id com barra', 'abcdefgh/2345678'],
    ['um id com barra invertida', 'abcdefgh\\2345678'],
    ['um id com ponto', 'abcdefgh.2345678'],
    ['um id com maiúscula', 'ABCDEFGH12345678'],
    ['um id curto', 'abc'],
    ['um id longo', 'abcdefgh123456789'],
    ['um id com quebra de linha no fim', 'abcdefgh12345678\n'],
    ['um caminho absoluto', '/etc/passwd'],
    ['um texto vazio', ''],
  ])('recusa %s', (_caso, id) => {
    expect(() => pastaDoAmbiente(raiz, id)).toThrow('id de ambiente fora do formato');
  });
});
