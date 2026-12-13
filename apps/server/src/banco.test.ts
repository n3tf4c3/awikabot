import os from 'node:os';
import { EsquemaTarefa, EsquemaTemplate, GASTO_ZERADO } from '@awikabot/core';
import path from 'node:path';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { afterAll, describe, expect, it } from 'vitest';
import { criarAmbiente } from './ambientes';
import { GestorDeAprovacoes } from './aprovacoes';
import { abrirBanco, emTransacao, EsquemaIncompleto, EsquemaMaisNovo, VERSAO_DO_ESQUEMA } from './banco';
import { criarBot } from './bots';
import { inserirMensagem, listarMensagens, listarMensagensDaTarefa } from './conversa';
import { Barramento } from './eventos';
import {
  aplicarRevisao,
  criarTarefa,
  fecharTentativa,
  fimDaTentativa,
  listarPassagens,
  listarTarefas,
  obterTarefa,
  proximasProntas,
  tarefaParaContrato,
  tarefaPedeRevisao,
} from './tarefas';
import { editarTemplate, listarTemplates } from './templates';

const pasta = mkdtempSync(path.join(os.tmpdir(), 'awikabot-banco-'));
afterAll(() => {
  rmSync(pasta, { recursive: true, force: true, maxRetries: 5 });
});

/** O passo do plano do SQLite que toca a tabela de aprovações. */
function planoDasResolvidas(banco: ReturnType<typeof abrirBanco>, mensagemIds: string[]): string[] {
  const marcas = mensagemIds.map(() => '?').join(', ');
  const passos = banco
    .prepare(`EXPLAIN QUERY PLAN SELECT id FROM aprovacoes WHERE mensagem_id IN (${marcas}) AND estado <> 'pendente' ORDER BY criada_em, id`)
    .all(...mensagemIds) as { detail: string }[];
  return passos.map((passo) => passo.detail);
}

describe('aprovações resolvidas de uma página do histórico', () => {
  it('a consulta vai direto às mensagens da página, sem percorrer as aprovações das outras conversas', () => {
    const banco = abrirBanco(':memory:');
    try {
      const plano = planoDasResolvidas(banco, ['a', 'b', 'c']);
      expect(plano.some((passo) => /^SEARCH aprovacoes USING INDEX aprovacoes_por_mensagem \(mensagem_id=\?\)$/.test(passo))).toBe(true);
      expect(plano.some((passo) => passo.startsWith('SCAN aprovacoes'))).toBe(false);
    } finally {
      banco.close();
    }
  });

  it('o banco da versão anterior ganha o índice ao abrir, sem perder nada, e a consulta devolve o mesmo', () => {
    const arquivo = path.join(pasta, 'sem-indice.db');
    const VERSAO_SEM_O_INDICE = 3;
    using antigo = abrirBanco(arquivo, VERSAO_SEM_O_INDICE);
    // Como aquela versão gravava um bot: sem as colunas que vieram depois dela.
    const gravarBot = antigo.prepare(
      "INSERT INTO bots (id, nome, instrucoes, modelo, motor, esforco, criado_em, atualizado_em) VALUES (?, ?, '', NULL, 'claude-code', NULL, 1, 1)",
    );
    gravarBot.run('botdaversao00001', 'Scout');
    gravarBot.run('botdaversao00002', 'Outro');
    const bot = { id: 'botdaversao00001' };
    const outro = { id: 'botdaversao00002' };
    // E uma mensagem: `inserirMensagem` é a de agora, que grava a coluna da tarefa, e aquela versão não a tinha.
    const gravarMensagem = antigo.prepare(
      "INSERT INTO mensagens (id, bot_id, seq, papel, texto, estado, criada_em) VALUES (?, ?, 1, 'bot', ?, 'completa', 5)",
    );
    const resposta = { id: 'mensagem00000031' };
    const deOutro = { id: 'mensagem00000032' };
    gravarMensagem.run(resposta.id, bot.id, 'a');
    gravarMensagem.run(deOutro.id, outro.id, 'b');
    const gravar = antigo.prepare(
      "INSERT INTO aprovacoes (id, bot_id, mensagem_id, ferramenta, resumo, estado, criada_em, resolvida_em) VALUES (?, ?, ?, 'Bash', ?, ?, ?, ?)",
    );
    gravar.run('aprovacao0000001', bot.id, resposta.id, 'echo um', 'aprovada', 10, 11);
    gravar.run('aprovacao0000002', bot.id, resposta.id, 'echo dois', 'negada', 20, 21);
    gravar.run('aprovacao0000003', outro.id, deOutro.id, 'echo de outro', 'aprovada', 30, 31);
    expect(planoDasResolvidas(antigo, [resposta.id]).some((passo) => passo.startsWith('SCAN aprovacoes'))).toBe(true);
    antigo.close();

    const banco = abrirBanco(arquivo);
    try {
      expect((banco.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA);
      expect(VERSAO_DO_ESQUEMA).toBeGreaterThan(VERSAO_SEM_O_INDICE);
      expect(planoDasResolvidas(banco, [resposta.id]).some((passo) => passo.startsWith('SCAN aprovacoes'))).toBe(false);
      const aprovacoes = new GestorDeAprovacoes({ banco, barramento: new Barramento() });
      expect(aprovacoes.resolvidasDasMensagens([resposta.id]).map((a) => [a.id, a.estado, a.resumo])).toEqual([
        ['aprovacao0000001', 'aprovada', 'echo um'],
        ['aprovacao0000002', 'negada', 'echo dois'],
      ]);
    } finally {
      banco.close();
    }
  });
});

describe('banco de antes da esteira', () => {
  it('ganha as tabelas da esteira e a coluna da tarefa ao abrir, sem perder bots, mensagens, aprovações nem templates', () => {
    const arquivo = path.join(pasta, 'sem-esteira.db');
    const VERSAO_SEM_A_ESTEIRA = 8;
    using antigo = abrirBanco(arquivo, VERSAO_SEM_A_ESTEIRA);
    const tabelas = (banco: ReturnType<typeof abrirBanco>): string[] =>
      (banco.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name").all() as { name: string }[]).map((linha) => linha.name);
    expect(tabelas(antigo)).not.toContain('ambientes');
    expect(tabelas(antigo)).not.toContain('tarefas');
    expect(tabelas(antigo)).not.toContain('tarefa_passagens');
    // Como aquela versão gravava: sem nada do que veio depois dela.
    antigo.exec(`
      INSERT INTO bots (id, nome, instrucoes, modelo, sessao_motor, motor, esforco, acesso, criado_em, atualizado_em)
        VALUES ('botdaversao00007', 'Scout', 'Seja breve.', NULL, 'sessao-antiga', 'claude-code', NULL, NULL, 1, 2);
      INSERT INTO mensagens (id, bot_id, seq, papel, texto, estado, criada_em) VALUES
        ('mensagem00000001', 'botdaversao00007', 1, 'usuario', 'oi', 'completa', 10),
        ('mensagem00000002', 'botdaversao00007', 2, 'bot', 'olá', 'completa', 11);
      INSERT INTO aprovacoes (id, bot_id, mensagem_id, ferramenta, resumo, estado, criada_em, resolvida_em)
        VALUES ('aprovacao0000007', 'botdaversao00007', 'mensagem00000002', 'Bash', 'echo um', 'aprovada', 12, 13);
      UPDATE templates SET nome = 'Revisor da casa' WHERE id = 'tplrevisor000001';
      DELETE FROM templates WHERE id = 'tplpesquisador01';
    `);
    const linhas = (banco: ReturnType<typeof abrirBanco>): Record<string, unknown>[][] =>
      ['bots', 'mensagens', 'aprovacoes', 'templates'].map(
        (tabela) => banco.prepare(`SELECT * FROM ${tabela} ORDER BY id`).all() as Record<string, unknown>[],
      );
    const [bots, mensagens, aprovacoes, templates] = linhas(antigo);
    expect(mensagens).toHaveLength(2);
    expect(aprovacoes).toHaveLength(1);
    for (const linha of [...mensagens!, ...aprovacoes!]) expect(linha).not.toHaveProperty('tarefa_id');
    antigo.close();

    const banco = abrirBanco(arquivo);
    try {
      expect(VERSAO_DO_ESQUEMA).toBeGreaterThan(VERSAO_SEM_A_ESTEIRA);
      expect((banco.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA);
      // Cada linha de antes continua igual, e as mensagens e os pedidos ganham a tarefa, vazia: são da conversa do bot.
      const daConversa = (linha: Record<string, unknown>): Record<string, unknown> => ({ ...linha, tarefa_id: null });
      // Os templates ganham depois a escolha da revisão e os campos do bot revisor.
      const semRevisao = (linha: Record<string, unknown>): Record<string, unknown> => ({
        ...linha,
        revisao: 'nenhuma',
        revisor_bot_id: null,
        revisor_template_id: null,
      });
      expect(linhas(banco)).toEqual([bots, mensagens!.map(daConversa), aprovacoes!.map(daConversa), templates!.map(semRevisao)]);
      expect(listarMensagens(banco, 'botdaversao00007', null, 10).mensagens.map((m) => [m.id, m.tarefaId])).toEqual([
        ['mensagem00000001', null],
        ['mensagem00000002', null],
      ]);
      expect(new GestorDeAprovacoes({ banco, barramento: new Barramento() }).resolvidasDasMensagens(['mensagem00000002'])).toMatchObject([
        { id: 'aprovacao0000007', tarefaId: null },
      ]);
      // A migração não refaz os templates que a pessoa apagou.
      expect((banco.prepare('SELECT id FROM templates ORDER BY id').all() as { id: string }[]).map((linha) => linha.id)).toEqual([
        'tplprogramador01',
        'tplrevisor000001',
      ]);
      expect(tabelas(banco)).toEqual(expect.arrayContaining(['ambientes', 'tarefas', 'tarefa_passagens']));
      for (const tabela of ['ambientes', 'tarefas', 'tarefa_passagens']) {
        expect(banco.prepare(`SELECT COUNT(*) AS total FROM ${tabela}`).get(), tabela).toEqual({ total: 0 });
      }

      // O bot de antes já serve a uma tarefa, e as chaves estrangeiras valem neste arquivo.
      const ambiente = criarAmbiente(banco, { nome: 'Site' });
      const criada = criarTarefa(banco, ambiente.id, {
        botId: 'botdaversao00007',
        templateId: 'tplrevisor000001',
        titulo: 'Tarefa',
        descricao: '',
        prioridade: 1,
      });
      expect(criada).toMatchObject({ ok: true, tarefa: { coluna: 'backlog', botId: 'botdaversao00007', templateId: 'tplrevisor000001' } });
      expect(() =>
        banco
          .prepare(
            "INSERT INTO tarefas (id, ambiente_id, bot_id, titulo, descricao, prioridade, coluna, criada_em, atualizada_em) VALUES ('orfa000000000001', 'ambientequenaoha', 'botdaversao00007', 'T', '', 1, 'backlog', 1, 1)",
          )
          .run(),
      ).toThrow(/FOREIGN KEY constraint failed/);
      // A mensagem de uma tarefa que não existe também não entra.
      expect(() =>
        banco
          .prepare(
            "INSERT INTO mensagens (id, bot_id, seq, papel, texto, estado, criada_em, tarefa_id) VALUES ('mensagem00000009', 'botdaversao00007', 9, 'bot', '', 'completa', 1, 'tarefaquenaoha01')",
          )
          .run(),
      ).toThrow(/FOREIGN KEY constraint failed/);
    } finally {
      banco.close();
    }

    // Abrir de novo não migra de novo.
    const deNovo = abrirBanco(arquivo);
    try {
      expect(deNovo.prepare('SELECT COUNT(*) AS total FROM tarefas').get()).toEqual({ total: 1 });
      expect(deNovo.prepare('SELECT COUNT(*) AS total FROM tarefa_passagens').get()).toEqual({ total: 1 });
    } finally {
      deNovo.close();
    }
  });
});

describe('consultas da esteira', () => {
  const plano = (banco: ReturnType<typeof abrirBanco>, consulta: string, ...valores: (string | number)[]): string[] =>
    (banco.prepare(`EXPLAIN QUERY PLAN ${consulta}`).all(...valores) as { detail: string }[]).map((passo) => passo.detail);

  it('a fila sai do índice dela, já na ordem, sem percorrer as outras tarefas nem ordenar à parte', () => {
    const banco = abrirBanco(':memory:');
    try {
      // A mesma consulta de `proximasProntas`.
      const passos = plano(
        banco,
        "SELECT id FROM tarefas WHERE coluna = 'pronta' AND arquivada_em IS NULL ORDER BY prioridade DESC, pronta_em, id",
      );
      expect(passos).toEqual(['SCAN tarefas USING INDEX tarefas_da_fila']);

      // E a ordem que ela devolve: a prioridade, depois quem entrou antes em Pronta, depois o id.
      const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
      const ambiente = criarAmbiente(banco, { nome: 'Site' });
      const gravar = banco.prepare(
        "INSERT INTO tarefas (id, ambiente_id, bot_id, titulo, descricao, prioridade, coluna, pronta_em, arquivada_em, criada_em, atualizada_em) VALUES (?, ?, ?, 'T', '', ?, ?, ?, ?, ?, 1)",
      );
      gravar.run('tarefa0000000001', ambiente.id, bot.id, 1, 'pronta', 100, null, 1);
      gravar.run('tarefa0000000002', ambiente.id, bot.id, 5, 'pronta', 300, null, 2);
      gravar.run('tarefa0000000003', ambiente.id, bot.id, 5, 'pronta', 200, null, 9);
      gravar.run('tarefa0000000005', ambiente.id, bot.id, 5, 'pronta', 200, null, 3);
      gravar.run('tarefa0000000004', ambiente.id, bot.id, 5, 'pronta', 200, null, 4);
      // Fora da fila: a do Backlog, mesmo com a maior prioridade, e a que foi arquivada.
      gravar.run('tarefa0000000006', ambiente.id, bot.id, 9, 'backlog', null, null, 0);
      gravar.run('tarefa0000000007', ambiente.id, bot.id, 9, 'falhou', 50, 60, 0);
      expect(proximasProntas(banco).map((tarefa) => tarefa.id)).toEqual([
        'tarefa0000000003',
        'tarefa0000000004',
        'tarefa0000000005',
        'tarefa0000000002',
        'tarefa0000000001',
      ]);
    } finally {
      banco.close();
    }
  });

  it('a página de mensagens de uma tarefa vai direto às mensagens dela, sem percorrer a conversa do bot', () => {
    const banco = abrirBanco(':memory:');
    try {
      // As mesmas consultas de `listarMensagensDaTarefa`, sem e com o ponto de onde continuar.
      expect(plano(banco, 'SELECT id FROM mensagens WHERE tarefa_id = ? ORDER BY seq DESC LIMIT ?', 'a', 3)).toEqual([
        'SEARCH mensagens USING INDEX mensagens_por_tarefa (tarefa_id=?)',
      ]);
      expect(plano(banco, 'SELECT id FROM mensagens WHERE tarefa_id = ? AND seq < ? ORDER BY seq DESC LIMIT ?', 'a', 9, 3)).toEqual([
        'SEARCH mensagens USING INDEX mensagens_por_tarefa (tarefa_id=? AND seq<?)',
      ]);

      // E o que elas devolvem: as mensagens da tarefa na ordem do bot, com buracos, em páginas.
      const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
      const ambiente = criarAmbiente(banco, { nome: 'Site' });
      const criada = criarTarefa(banco, ambiente.id, { botId: bot.id, templateId: null, titulo: 'Tarefa', descricao: '', prioridade: 1 });
      if (!criada.ok) throw new Error('a tarefa do teste não foi criada');
      const tarefaId = criada.tarefa.id;
      const nova = (texto: string, daTarefa: boolean) =>
        inserirMensagem(banco, { botId: bot.id, papel: 'usuario', texto, estado: 'completa', tarefaId: daTarefa ? tarefaId : null });
      nova('conversa 1', false);
      nova('tarefa 1', true);
      nova('conversa 2', false);
      nova('tarefa 2', true);
      nova('tarefa 3', true);
      const ultima = listarMensagensDaTarefa(banco, tarefaId, null, 2);
      expect(ultima.mensagens.map((m) => [m.seq, m.texto, m.tarefaId])).toEqual([
        [4, 'tarefa 2', tarefaId],
        [5, 'tarefa 3', tarefaId],
      ]);
      expect(ultima.temMais).toBe(true);
      const anterior = listarMensagensDaTarefa(banco, tarefaId, 4, 2);
      expect(anterior.mensagens.map((m) => [m.seq, m.texto])).toEqual([[2, 'tarefa 1']]);
      expect(anterior.temMais).toBe(false);
      // A conversa do bot fica com as dela, e só com elas.
      expect(listarMensagens(banco, bot.id, null, 10).mensagens.map((m) => [m.seq, m.texto, m.tarefaId])).toEqual([
        [1, 'conversa 1', null],
        [3, 'conversa 2', null],
      ]);
      expect(listarMensagens(banco, bot.id, 3, 10).mensagens.map((m) => m.texto)).toEqual(['conversa 1']);
    } finally {
      banco.close();
    }
  });
});

describe('banco de um esquema mais novo que o servidor', () => {
  it('é recusado na abertura, sem diário, sem migração e sem gravar nada no arquivo', () => {
    const arquivo = path.join(pasta, 'mais-novo.db');
    // Um banco gravado por uma versão futura do servidor, em modo de diário comum: ligar o WAL
    // mudaria o cabeçalho do arquivo.
    using futuro = new DatabaseSync(arquivo);
    futuro.exec(`CREATE TABLE coisa_do_futuro (id TEXT PRIMARY KEY) STRICT; PRAGMA user_version = ${VERSAO_DO_ESQUEMA + 1};`);
    futuro.close();
    const antes = readFileSync(arquivo);

    expect(() => abrirBanco(arquivo)).toThrow(EsquemaMaisNovo);
    expect(readFileSync(arquivo).equals(antes)).toBe(true);
    expect(existsSync(`${arquivo}-wal`)).toBe(false);

    // O arquivo continua fechado para quem vier depois: a recusa não deixou conexão aberta.
    const depois = new DatabaseSync(arquivo);
    try {
      expect((depois.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA + 1);
      expect((depois.prepare('PRAGMA journal_mode').get() as { journal_mode: string }).journal_mode).toBe('delete');
    } finally {
      depois.close();
    }
  });

  it('o banco da versão atual e o de uma anterior abrem normalmente', () => {
    const arquivo = path.join(pasta, 'versao-atual.db');
    abrirBanco(arquivo, VERSAO_DO_ESQUEMA - 1).close();
    abrirBanco(arquivo).close();
    const banco = abrirBanco(arquivo);
    try {
      expect((banco.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA);
    } finally {
      banco.close();
    }
  });
});

describe('banco da versão atual a que falta um objeto do esquema', () => {
  it.each<[string, string, string[]]>([
    ['uma tabela', 'DROP TABLE codigos_pareamento', ['codigos_pareamento']],
    ['um índice', 'DROP INDEX aprovacoes_por_mensagem', ['aprovacoes_por_mensagem']],
    ['a tabela dos ambientes', 'DROP TABLE ambientes', ['ambientes']],
    // Sem a tabela das tarefas, faltam com ela os índices dela.
    [
      'a tabela das tarefas',
      'DROP TABLE tarefas',
      [
        'tarefas',
        'tarefas_por_ambiente',
        'tarefas_da_fila',
        'tarefa_rodando_por_ambiente',
        'tarefa_rodando_por_bot',
        'tarefas_por_rotina',
        'tarefas_arquivadas_por_ambiente',
      ],
    ],
    ['a tabela das passagens', 'DROP TABLE tarefa_passagens', ['tarefa_passagens']],
    ['o índice das tarefas do ambiente', 'DROP INDEX tarefas_por_ambiente', ['tarefas_por_ambiente']],
    ['o índice da fila', 'DROP INDEX tarefas_da_fila', ['tarefas_da_fila']],
    ['a trava de uma tarefa rodando por ambiente', 'DROP INDEX tarefa_rodando_por_ambiente', ['tarefa_rodando_por_ambiente']],
    ['a trava de uma tarefa rodando por bot', 'DROP INDEX tarefa_rodando_por_bot', ['tarefa_rodando_por_bot']],
    ['o índice das mensagens de uma tarefa', 'DROP INDEX mensagens_por_tarefa', ['mensagens_por_tarefa']],
    ['a tabela das rotinas', 'DROP TABLE rotina_execucoes; DROP TABLE rotinas', ['rotinas', 'rotina_execucoes', 'execucoes_por_rotina']],
    // Sem a tabela das execuções, falta junto o índice dela.
    ['a tabela das execuções', 'DROP TABLE rotina_execucoes', ['rotina_execucoes', 'execucoes_por_rotina']],
    ['o índice do histórico de uma rotina', 'DROP INDEX execucoes_por_rotina', ['execucoes_por_rotina']],
    ['o índice das tarefas de uma rotina', 'DROP INDEX tarefas_por_rotina', ['tarefas_por_rotina']],
    ['o índice das tarefas arquivadas', 'DROP INDEX tarefas_arquivadas_por_ambiente', ['tarefas_arquivadas_por_ambiente']],
    ['os perfis dos bots', 'DROP TABLE perfis_bot', ['perfis_bot']],
    ['a equipe do canal', 'DROP TABLE canais', ['canais']],
    ['as etapas do canal', 'DROP TABLE etapas_canal', ['etapas_canal']],
    ['os fluxos do canal', 'DROP TABLE fluxos_canal', ['fluxos_canal']],
    ['os pedidos do canal', 'DROP TABLE pedidos_canal', ['pedidos_canal', 'pedidos_por_canal', 'repasses_pendentes']],
    ['o índice de repasses', 'DROP INDEX repasses_pendentes', ['repasses_pendentes']],
  ])('sem %s, é recusado na abertura e diz o que falta', (_tipo, remover, nomes) => {
    const arquivo = path.join(pasta, `sem-${nomes[0]}.db`);
    using banco = abrirBanco(arquivo);
    banco.exec(remover);
    banco.close();

    let recusa: unknown;
    try {
      abrirBanco(arquivo).close();
    } catch (erro) {
      recusa = erro;
    }
    expect(recusa).toBeInstanceOf(EsquemaIncompleto);
    expect((recusa as EsquemaIncompleto).faltam).toEqual(nomes);

    // A recusa não deixa conexão aberta: o arquivo pode ser apagado ou trocado por um backup.
    rmSync(arquivo);
    rmSync(`${arquivo}-wal`, { force: true });
    rmSync(`${arquivo}-shm`, { force: true });
    expect(existsSync(arquivo)).toBe(false);
  });

  it('um banco de versão anterior ganha os objetos que faltam pelas migrações e abre', () => {
    const arquivo = path.join(pasta, 'anterior-completo.db');
    abrirBanco(arquivo, 1).close();
    const banco = abrirBanco(arquivo);
    banco.close();
  });
});

describe('emTransacao', () => {
  it('grava tudo ou nada, e deixa o banco pronto para a transação seguinte', () => {
    const banco = abrirBanco(':memory:');
    try {
      const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
      const contar = (): number => Number((banco.prepare('SELECT COUNT(*) AS total FROM mensagens').get() as { total: number }).total);
      expect(() =>
        emTransacao(banco, () => {
          inserirMensagem(banco, { botId: bot.id, papel: 'usuario', texto: 'a', estado: 'completa' });
          throw new Error('falha no meio');
        }),
      ).toThrow('falha no meio');
      expect(contar()).toBe(0);
      expect(banco.isTransaction).toBe(false);

      expect(emTransacao(banco, () => inserirMensagem(banco, { botId: bot.id, papel: 'usuario', texto: 'b', estado: 'completa' }).seq)).toBe(1);
      expect(contar()).toBe(1);
    } finally {
      banco.close();
    }
  });
});

describe('banco de antes da revisão', () => {
  it('ganha as colunas da revisão ao abrir, sem recriar tabela e sem perder templates, tarefas nem passagens', () => {
    const arquivo = path.join(pasta, 'sem-revisao.db');
    const VERSAO_SEM_A_REVISAO = 10;
    using antigo = abrirBanco(arquivo, VERSAO_SEM_A_REVISAO);
    const colunas = (banco: ReturnType<typeof abrirBanco>, tabela: string): string[] =>
      (banco.prepare(`PRAGMA table_info(${tabela})`).all() as { name: string }[]).map((coluna) => coluna.name);
    /**
     * Onde cada tabela e cada índice mora no arquivo. Uma tabela recriada ganharia outra página, e os
     * índices dela também. O índice das tarefas de uma rotina nasce depois, com a migração das
     * rotinas, e fica fora da conta, aqui e nos casos abaixo.
     */
    const raizes = (banco: ReturnType<typeof abrirBanco>): unknown[] =>
      banco
        .prepare(
          "SELECT name, rootpage FROM sqlite_schema WHERE tbl_name IN ('templates', 'tarefas', 'tarefa_passagens') AND name NOT IN ('tarefas_por_rotina', 'tarefas_arquivadas_por_ambiente') ORDER BY name",
        )
        .all();
    expect(colunas(antigo, 'templates')).not.toContain('revisao');
    expect(colunas(antigo, 'tarefas')).not.toContain('reprovacoes');
    expect(colunas(antigo, 'tarefas')).not.toContain('nota_da_revisao');
    expect(colunas(antigo, 'tarefa_passagens')).not.toContain('nota');

    // Como aquela versão gravava: um template da pessoa, um de fábrica editado, e tarefas em várias colunas.
    antigo.exec(`
      INSERT INTO bots (id, nome, instrucoes, modelo, sessao_motor, motor, esforco, acesso, criado_em, atualizado_em)
        VALUES ('botdaversao00010', 'Scout', '', NULL, NULL, 'claude-code', NULL, NULL, 1, 2);
      INSERT INTO templates (id, nome, instrucoes, criado_em, atualizado_em) VALUES ('tpldapessoa00001', 'Testador', 'Teste antes.', 3, 4);
      UPDATE templates SET nome = 'Revisor da casa' WHERE id = 'tplrevisor000001';
      INSERT INTO ambientes (id, nome, criado_em, atualizado_em) VALUES ('ambiente00000010', 'Site', 5, 5);
      INSERT INTO tarefas (id, ambiente_id, bot_id, template_id, titulo, descricao, prioridade, coluna, desfecho, tentativas, sessao_motor, pronta_em, arquivada_em, criada_em, atualizada_em) VALUES
        ('tarefa0000000001', 'ambiente00000010', 'botdaversao00010', 'tpldapessoa00001', 'No Backlog', 'Descrição', 1, 'backlog', NULL, 0, NULL, NULL, NULL, 10, 10),
        ('tarefa0000000002', 'ambiente00000010', 'botdaversao00010', 'tplrevisor000001', 'Concluída', '', 2, 'concluida', 'completa', 1, 'conversa-antiga', 11, NULL, 10, 20),
        ('tarefa0000000003', 'ambiente00000010', 'botdaversao00010', NULL, 'Falhou e foi arquivada', '', 0, 'falhou', 'parada', 2, NULL, 12, 30, 10, 30),
        ('tarefa0000000004', 'ambiente00000010', 'botdaversao00010', NULL, 'Na fila', '', 3, 'pronta', NULL, 0, NULL, 13, NULL, 10, 13);
      INSERT INTO mensagens (id, bot_id, seq, papel, texto, estado, criada_em, tarefa_id)
        VALUES ('mensagem00000010', 'botdaversao00010', 1, 'bot', 'feito', 'completa', 15, 'tarefa0000000002');
      INSERT INTO tarefa_passagens (id, tarefa_id, seq, de, para, causa, mensagem_id, criada_em) VALUES
        ('passagem00000001', 'tarefa0000000002', 1, NULL, 'backlog', 'criada', NULL, 10),
        ('passagem00000002', 'tarefa0000000002', 2, 'backlog', 'pronta', 'pessoa', NULL, 11),
        ('passagem00000003', 'tarefa0000000002', 3, 'pronta', 'rodando', 'fila', 'mensagem00000010', 12),
        ('passagem00000004', 'tarefa0000000002', 4, 'rodando', 'concluida', 'turno_completo', 'mensagem00000010', 20);
    `);
    const TABELAS = ['bots', 'templates', 'ambientes', 'tarefas', 'mensagens', 'tarefa_passagens'] as const;
    const linhas = (banco: ReturnType<typeof abrirBanco>): Record<string, unknown>[][] =>
      TABELAS.map((tabela) => banco.prepare(`SELECT * FROM ${tabela} ORDER BY id`).all() as Record<string, unknown>[]);
    const [bots, templates, ambientes, tarefas, mensagens, passagens] = linhas(antigo);
    expect([templates!.length, tarefas!.length, passagens!.length]).toEqual([4, 4, 4]);
    const raizesAntes = raizes(antigo);
    expect(raizesAntes.length).toBeGreaterThan(6);
    antigo.close();

    const banco = abrirBanco(arquivo);
    try {
      expect(VERSAO_DO_ESQUEMA).toBeGreaterThan(VERSAO_SEM_A_REVISAO);
      expect((banco.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA);
      // Cada linha de antes continua igual, com as colunas novas no valor de quem nunca passou por revisão.
      expect(linhas(banco)).toEqual([
        bots,
        // As colunas do bot revisor vieram depois, na migração 14.
        templates!.map((linha) => ({ ...linha, revisao: 'nenhuma', revisor_bot_id: null, revisor_template_id: null })),
        ambientes,
        // As colunas do gasto e a da rotina vieram depois, com as migrações seguintes.
        tarefas!.map((linha) => ({
          ...linha,
          reprovacoes: 0,
          nota_da_revisao: null,
          duracao_ms: 0,
          custo_usd: null,
          tokens_entrada: null,
          tokens_saida: null,
          rotina_id: null,
        })),
        mensagens,
        passagens!.map((linha) => ({ ...linha, nota: null })),
      ]);
      // As tabelas não foram recriadas: cada uma, e cada índice dela, continua na mesma página do arquivo.
      expect(raizes(banco)).toEqual(raizesAntes);
      expect(colunas(banco, 'templates')).toContain('revisao');
      const daRevisao = colunas(banco, 'tarefas').indexOf('reprovacoes');
      expect(colunas(banco, 'tarefas').slice(daRevisao, daRevisao + 2)).toEqual(['reprovacoes', 'nota_da_revisao']);
      expect(colunas(banco, 'tarefa_passagens').at(-1)).toBe('nota');

      // O que o servidor lê do banco migrado está no contrato de agora.
      expect(listarTemplates(banco).map((template) => [template.id, template.nome, template.revisao])).toEqual([
        ['tpldapessoa00001', 'Testador', 'nenhuma'],
        ['tplprogramador01', 'Programador', 'nenhuma'],
        ['tplrevisor000001', 'Revisor da casa', 'nenhuma'],
        ['tplpesquisador01', 'Pesquisador', 'nenhuma'],
      ]);
      for (const template of listarTemplates(banco)) expect(EsquemaTemplate.parse(template)).toEqual(template);
      expect(obterTarefa(banco, 'tarefa0000000002')).toMatchObject({ coluna: 'concluida', sessaoMotor: 'conversa-antiga', reprovacoes: 0, notaDaRevisao: null });
      expect(listarPassagens(banco, 'tarefa0000000002').map((passagem) => [passagem.seq, passagem.causa, passagem.nota])).toEqual([
        [1, 'criada', null],
        [2, 'pessoa', null],
        [3, 'fila', null],
        [4, 'turno_completo', null],
      ]);
      expect(proximasProntas(banco).map((tarefa) => tarefa.id)).toEqual(['tarefa0000000004']);

      // Nenhuma tarefa de antes passa a pedir revisão sozinha; o template de antes aceita a escolha nova.
      for (const { id } of tarefas as { id: string }[]) expect(tarefaPedeRevisao(banco, id), id).toBe(false);
      expect(editarTemplate(banco, 'tpldapessoa00001', { revisao: 'juiz' })).toEqual({
        ok: true,
        template: expect.objectContaining({ nome: 'Testador', instrucoes: 'Teste antes.', revisao: 'juiz' }),
      });
      expect(tarefaPedeRevisao(banco, 'tarefa0000000001')).toBe(true);
      // As travas das tabelas continuam valendo neste arquivo.
      expect(() => banco.prepare("UPDATE tarefas SET coluna = 'arquivada' WHERE id = 'tarefa0000000001'").run()).toThrow(/CHECK constraint failed/);
      expect(() => banco.prepare("UPDATE tarefas SET pronta_em = NULL WHERE id = 'tarefa0000000004'").run()).toThrow(/CHECK constraint failed/);
      expect(() => banco.prepare("UPDATE tarefa_passagens SET seq = 1 WHERE id = 'passagem00000002'").run()).toThrow(/UNIQUE constraint failed/);
      expect(() =>
        banco
          .prepare(
            "INSERT INTO tarefa_passagens (id, tarefa_id, seq, de, para, causa, nota, criada_em) VALUES ('passagem00000009', 'tarefaquenaoha01', 1, 'revisao', 'revisao', 'partida', 'nota', 1)",
          )
          .run(),
      ).toThrow(/FOREIGN KEY constraint failed/);
    } finally {
      banco.close();
    }

    // Abrir de novo não migra de novo: a escolha gravada fica.
    const deNovo = abrirBanco(arquivo);
    try {
      expect(deNovo.prepare("SELECT revisao FROM templates WHERE id = 'tpldapessoa00001'").get()).toEqual({ revisao: 'juiz' });
      expect(deNovo.prepare('SELECT COUNT(*) AS total FROM tarefa_passagens').get()).toEqual({ total: 4 });
    } finally {
      deNovo.close();
    }
  });
});

describe('banco de antes do gasto', () => {
  it('ganha as colunas do gasto ao abrir, sem recriar tabela e sem perder tarefas nem passagens, e a conta de cada tarefa começa do zero', () => {
    const arquivo = path.join(pasta, 'sem-gasto.db');
    const VERSAO_SEM_O_GASTO = 11;
    using antigo = abrirBanco(arquivo, VERSAO_SEM_O_GASTO);
    const colunas = (banco: ReturnType<typeof abrirBanco>): string[] =>
      (banco.prepare('PRAGMA table_info(tarefas)').all() as { name: string }[]).map((coluna) => coluna.name);
    const raizes = (banco: ReturnType<typeof abrirBanco>): unknown[] =>
      banco
        .prepare(
          "SELECT name, rootpage FROM sqlite_schema WHERE tbl_name IN ('tarefas', 'tarefa_passagens') AND name NOT IN ('tarefas_por_rotina', 'tarefas_arquivadas_por_ambiente') ORDER BY name",
        )
        .all();
    const NOVAS = ['duracao_ms', 'custo_usd', 'tokens_entrada', 'tokens_saida'];
    for (const coluna of NOVAS) expect(colunas(antigo)).not.toContain(coluna);

    // Como aquela versão gravava: tarefas em várias colunas, uma que já rodou duas vezes, uma rodando,
    // uma reprovada pelo juiz e uma que espera a pessoa em Revisão.
    antigo.exec(`
      INSERT INTO bots (id, nome, instrucoes, modelo, sessao_motor, motor, esforco, acesso, criado_em, atualizado_em)
        VALUES ('botdaversao00011', 'Scout', '', NULL, NULL, 'claude-code', NULL, NULL, 1, 2);
      INSERT INTO templates (id, nome, instrucoes, revisao, criado_em, atualizado_em) VALUES ('tplcomrevisao001', 'Revisado', '', 'juiz', 3, 4);
      INSERT INTO ambientes (id, nome, criado_em, atualizado_em) VALUES ('ambiente00000011', 'Site', 5, 5), ('ambiente00000012', 'Loja', 5, 5);
      INSERT INTO tarefas (id, ambiente_id, bot_id, template_id, titulo, descricao, prioridade, coluna, desfecho, tentativas, sessao_motor, reprovacoes, nota_da_revisao, pronta_em, arquivada_em, criada_em, atualizada_em) VALUES
        ('tarefa0000000011', 'ambiente00000011', 'botdaversao00011', NULL, 'No Backlog', '', 1, 'backlog', NULL, 0, NULL, 0, NULL, NULL, NULL, 10, 10),
        ('tarefa0000000012', 'ambiente00000011', 'botdaversao00011', NULL, 'Concluída na segunda', '', 2, 'concluida', 'completa', 2, 'conversa-antiga', 0, NULL, 11, NULL, 10, 20),
        ('tarefa0000000013', 'ambiente00000011', 'botdaversao00011', 'tplcomrevisao001', 'Reprovada, na fila', '', 0, 'pronta', 'completa', 1, 'conversa-2', 1, 'Falta o teste.', 12, NULL, 10, 30),
        ('tarefa0000000014', 'ambiente00000011', 'botdaversao00011', 'tplcomrevisao001', 'Espera a pessoa', '', 3, 'revisao', 'revisao_sem_acordo', 2, 'conversa-3', 2, 'Ainda falta.', 13, NULL, 10, 40),
        ('tarefa0000000015', 'ambiente00000012', 'botdaversao00011', NULL, 'Rodando', '', 1, 'rodando', NULL, 1, NULL, 0, NULL, 14, NULL, 10, 50),
        ('tarefa0000000016', 'ambiente00000012', 'botdaversao00011', 'tplcomrevisao001', 'Espera o juiz', '', 1, 'revisao', 'completa', 1, 'conversa-4', 0, NULL, 15, NULL, 10, 60);
      INSERT INTO mensagens (id, bot_id, seq, papel, texto, estado, criada_em, tarefa_id) VALUES
        ('mensagem00000011', 'botdaversao00011', 1, 'bot', '', 'em_andamento', 15, 'tarefa0000000015');
      INSERT INTO tarefa_passagens (id, tarefa_id, seq, de, para, causa, mensagem_id, nota, criada_em) VALUES
        ('passagem00000011', 'tarefa0000000014', 1, NULL, 'backlog', 'criada', NULL, NULL, 10),
        ('passagem00000012', 'tarefa0000000014', 2, 'revisao', 'revisao', 'revisao_sem_acordo', NULL, 'Ainda falta.', 40);
    `);
    const TABELAS = ['bots', 'templates', 'ambientes', 'tarefas', 'mensagens', 'tarefa_passagens'] as const;
    const linhas = (banco: ReturnType<typeof abrirBanco>): Record<string, unknown>[][] =>
      TABELAS.map((tabela) => banco.prepare(`SELECT * FROM ${tabela} ORDER BY id`).all() as Record<string, unknown>[]);
    const [bots, templates, ambientes, tarefas, mensagens, passagens] = linhas(antigo);
    expect([tarefas!.length, passagens!.length]).toEqual([6, 2]);
    const raizesAntes = raizes(antigo);
    expect(raizesAntes.length).toBeGreaterThan(4);
    antigo.close();

    const banco = abrirBanco(arquivo);
    try {
      expect(VERSAO_DO_ESQUEMA).toBeGreaterThan(VERSAO_SEM_O_GASTO);
      expect((banco.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA);
      // Cada linha de antes continua igual; a tarefa ganha a conta de quem ainda não foi medido:
      // duração zero, e custo e tokens sem número, mesmo a que já rodou.
      expect(linhas(banco)).toEqual([
        bots,
        // As colunas do bot revisor vieram depois, na migração 14.
        templates!.map((linha) => ({ ...linha, revisor_bot_id: null, revisor_template_id: null })),
        ambientes,
        // A coluna da rotina veio depois, com a migração seguinte.
        tarefas!.map((linha) => ({ ...linha, duracao_ms: 0, custo_usd: null, tokens_entrada: null, tokens_saida: null, rotina_id: null })),
        mensagens,
        passagens,
      ]);
      expect(raizes(banco)).toEqual(raizesAntes);
      const doGasto = colunas(banco).indexOf(NOVAS[0]!);
      expect(colunas(banco).slice(doGasto, doGasto + 4)).toEqual(NOVAS);

      // O que o servidor lê do banco migrado está no contrato de agora.
      const lidas = [...listarTarefas(banco, 'ambiente00000011'), ...listarTarefas(banco, 'ambiente00000012')];
      expect(lidas).toHaveLength(6);
      for (const tarefa of lidas) {
        expect(tarefa.gasto, tarefa.titulo).toEqual(GASTO_ZERADO);
        const noContrato = tarefaParaContrato(tarefa);
        expect(EsquemaTarefa.parse(noContrato)).toEqual(noContrato);
      }
      expect(obterTarefa(banco, 'tarefa0000000014')).toMatchObject({ tentativas: 2, reprovacoes: 2, notaDaRevisao: 'Ainda falta.', sessaoMotor: 'conversa-3' });
      expect(proximasProntas(banco).map((tarefa) => tarefa.id)).toEqual(['tarefa0000000013']);

      // A conta anda daqui em diante: a tarefa que rodava fecha a tentativa com o gasto, e a que esperava o juiz soma o dele.
      const fim = fimDaTentativa('completa', { servidorSaindo: false, aprovacaoVencida: false, pedeRevisao: false });
      const gasto = { duracaoMs: 1500, uso: { custoUsd: 0.25, tokensEntrada: 100, tokensSaida: 40 } };
      expect(fecharTentativa(banco, { tarefaId: 'tarefa0000000015', fim, sessao: 's', mensagemId: 'mensagem00000011', gasto })?.gasto).toEqual({
        duracaoMs: 1500,
        custoUsd: 0.25,
        tokensEntrada: 100,
        tokensSaida: 40,
      });
      expect(aplicarRevisao(banco, 'tarefa0000000016', { tipo: 'aprovada', nota: 'Certo.' }, { duracaoMs: 300, uso: null })?.gasto).toEqual({
        ...GASTO_ZERADO,
        duracaoMs: 300,
      });

      // As travas da tabela continuam valendo neste arquivo, e as colunas novas têm tipo.
      expect(() => banco.prepare("UPDATE tarefas SET coluna = 'arquivada' WHERE id = 'tarefa0000000011'").run()).toThrow(/CHECK constraint failed/);
      expect(() => banco.prepare("UPDATE tarefas SET pronta_em = NULL WHERE id = 'tarefa0000000013'").run()).toThrow(/CHECK constraint failed/);
      expect(() => banco.prepare("UPDATE tarefas SET duracao_ms = NULL WHERE id = 'tarefa0000000011'").run()).toThrow(/NOT NULL constraint failed/);
      expect(() => banco.prepare("UPDATE tarefas SET tokens_saida = 'muitos' WHERE id = 'tarefa0000000011'").run()).toThrow(/cannot store TEXT value/);
      expect(() => banco.prepare("UPDATE tarefas SET custo_usd = 'caro' WHERE id = 'tarefa0000000011'").run()).toThrow(/cannot store TEXT value/);
    } finally {
      banco.close();
    }

    // Abrir de novo não migra de novo: a conta gravada fica.
    const deNovo = abrirBanco(arquivo);
    try {
      expect(deNovo.prepare("SELECT duracao_ms, custo_usd, tokens_entrada, tokens_saida FROM tarefas WHERE id = 'tarefa0000000015'").get()).toEqual({
        duracao_ms: 1500,
        custo_usd: 0.25,
        tokens_entrada: 100,
        tokens_saida: 40,
      });
    } finally {
      deNovo.close();
    }
  });
});

describe('banco de antes das rotinas', () => {
  it('ganha as tabelas das rotinas e a coluna da rotina na tarefa, sem recriar a tabela das tarefas, e a tarefa de antes não é de rotina nenhuma', () => {
    const arquivo = path.join(pasta, 'sem-rotinas.db');
    const VERSAO_SEM_AS_ROTINAS = 12;
    using antigo = abrirBanco(arquivo, VERSAO_SEM_AS_ROTINAS);
    const raizes = (banco: ReturnType<typeof abrirBanco>): unknown[] =>
      banco
        .prepare(
          "SELECT name, rootpage FROM sqlite_schema WHERE tbl_name IN ('tarefas', 'tarefa_passagens') AND name NOT IN ('tarefas_por_rotina', 'tarefas_arquivadas_por_ambiente') ORDER BY name",
        )
        .all();
    antigo.exec(`
      INSERT INTO bots (id, nome, instrucoes, modelo, sessao_motor, motor, esforco, acesso, criado_em, atualizado_em)
        VALUES ('botdaversao00012', 'Scout', '', NULL, NULL, 'claude-code', NULL, NULL, 1, 2);
      INSERT INTO ambientes (id, nome, criado_em, atualizado_em) VALUES ('ambiente00000021', 'Site', 5, 5);
      INSERT INTO tarefas (id, ambiente_id, bot_id, template_id, titulo, descricao, prioridade, coluna, pronta_em, criada_em, atualizada_em) VALUES
        ('tarefa0000000021', 'ambiente00000021', 'botdaversao00012', NULL, 'Na fila', '', 1, 'pronta', 12, 10, 12);
    `);
    const tarefasAntes = antigo.prepare('SELECT * FROM tarefas ORDER BY id').all();
    const raizesAntes = raizes(antigo);
    antigo.close();

    const banco = abrirBanco(arquivo);
    try {
      expect((banco.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA);
      expect(banco.prepare('SELECT * FROM tarefas ORDER BY id').all()).toEqual(tarefasAntes.map((linha) => ({ ...linha, rotina_id: null })));
      expect(raizes(banco)).toEqual(raizesAntes);
      expect(banco.prepare('SELECT COUNT(*) AS total FROM rotinas').get()).toEqual({ total: 0 });
      expect(obterTarefa(banco, 'tarefa0000000021')?.rotinaId).toBeNull();
      const noContrato = tarefaParaContrato(obterTarefa(banco, 'tarefa0000000021')!);
      expect(EsquemaTarefa.parse(noContrato)).toEqual(noContrato);

      // As travas da tabela nova: a rotina ligada sempre sabe o próximo horário, e o horário fica no relógio.
      const inserir = (ligada: number, proximo: number | null, hora = 9): void => {
        banco
          .prepare(
            `INSERT INTO rotinas (id, ambiente_id, bot_id, template_id, titulo, descricao, prioridade, frequencia, hora, minuto, dia_da_semana, fuso, ligada, proximo_disparo, criada_em, atualizada_em)
             VALUES (?, 'ambiente00000021', 'botdaversao00012', NULL, 'Rotina', '', 1, 'todo_dia', ?, 0, NULL, 'UTC', ?, ?, 1, 1)`,
          )
          .run(`rotina${String(ligada)}${String(hora).padStart(2, '0')}000000000`.slice(0, 16), hora, ligada, proximo);
      };
      expect(() => inserir(1, null)).toThrow(/CHECK constraint failed/);
      expect(() => inserir(0, null, 24)).toThrow(/CHECK constraint failed/);
      expect(() => inserir(1, 1000)).not.toThrow();
    } finally {
      banco.close();
    }
  });
});

describe('banco de antes do bot revisor', () => {
  it('ganha as colunas do bot revisor em templates sem recriar a tabela, preserva os templates de antes e aplica as chaves estrangeiras', () => {
    const arquivo = path.join(pasta, 'sem-bot-revisor.db');
    const VERSAO_SEM_BOT_REVISOR = 13;
    using antigo = abrirBanco(arquivo, VERSAO_SEM_BOT_REVISOR);
    const raizes = (banco: ReturnType<typeof abrirBanco>): unknown[] =>
      banco.prepare("SELECT name, rootpage FROM sqlite_schema WHERE tbl_name = 'templates' ORDER BY name").all();
    antigo.exec(`
      INSERT INTO bots (id, nome, instrucoes, modelo, sessao_motor, motor, esforco, acesso, criado_em, atualizado_em)
        VALUES ('botdaversao00013', 'Revisor', '', NULL, NULL, 'claude-code', NULL, NULL, 1, 2);
      INSERT INTO templates (id, nome, instrucoes, revisao, criado_em, atualizado_em)
        VALUES ('tpldaversao00013', 'Revisado', 'Confira.', 'juiz', 3, 4);
    `);
    const templatesAntes = antigo.prepare('SELECT * FROM templates ORDER BY id').all();
    const raizesAntes = raizes(antigo);
    antigo.close();

    const banco = abrirBanco(arquivo);
    try {
      expect((banco.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA);
      expect(banco.prepare('SELECT * FROM templates ORDER BY id').all()).toEqual(
        templatesAntes.map((linha) => ({ ...linha, revisor_bot_id: null, revisor_template_id: null })),
      );
      expect(raizes(banco)).toEqual(raizesAntes);
      for (const template of listarTemplates(banco)) expect(EsquemaTemplate.parse(template)).toEqual(template);

      expect(
        editarTemplate(banco, 'tpldaversao00013', {
          revisao: 'bot',
          revisorBotId: 'botdaversao00013',
          revisorTemplateId: 'tplrevisor000001',
        }),
      ).toEqual({
        ok: true,
        template: expect.objectContaining({
          revisao: 'bot',
          revisorBotId: 'botdaversao00013',
          revisorTemplateId: 'tplrevisor000001',
        }),
      });
      // As chaves estrangeiras das colunas novas recusam bot ou template que não existe.
      expect(() =>
        banco.prepare("UPDATE templates SET revisor_bot_id = 'botquenaoha00001' WHERE id = 'tpldaversao00013'").run(),
      ).toThrow(/FOREIGN KEY constraint failed/);
      expect(() =>
        banco.prepare("UPDATE templates SET revisor_template_id = 'tplquenaoha00001' WHERE id = 'tpldaversao00013'").run(),
      ).toThrow(/FOREIGN KEY constraint failed/);
    } finally {
      banco.close();
    }
  });
});

describe('banco de antes da paginação de arquivadas', () => {
  it('cria o índice parcial de arquivadas sem recriar tarefas e o plano de consulta o usa sem ordenação temporária', () => {
    const arquivo = path.join(pasta, 'sem-indice-arquivadas.db');
    const VERSAO_SEM_INDICE_ARQUIVADAS = 14;
    using antigo = abrirBanco(arquivo, VERSAO_SEM_INDICE_ARQUIVADAS);
    const raizes = (banco: ReturnType<typeof abrirBanco>): unknown[] =>
      banco.prepare("SELECT name, rootpage FROM sqlite_schema WHERE tbl_name = 'tarefas' AND name <> 'tarefas_arquivadas_por_ambiente' ORDER BY name").all();
    antigo.exec(`
      INSERT INTO bots (id, nome, instrucoes, modelo, sessao_motor, motor, esforco, acesso, criado_em, atualizado_em)
        VALUES ('botdaversao00014', 'Scout', '', NULL, NULL, 'claude-code', NULL, NULL, 1, 2);
      INSERT INTO ambientes (id, nome, criado_em, atualizado_em) VALUES ('ambiente00000014', 'Site', 5, 5);
      INSERT INTO tarefas (id, ambiente_id, bot_id, template_id, titulo, descricao, prioridade, coluna, arquivada_em, criada_em, atualizada_em) VALUES
        ('tarefa0000000041', 'ambiente00000014', 'botdaversao00014', NULL, 'Ativa', '', 1, 'backlog', NULL, 10, 10),
        ('tarefa0000000042', 'ambiente00000014', 'botdaversao00014', NULL, 'Arquivada 1', '', 1, 'concluida', 100, 10, 100),
        ('tarefa0000000043', 'ambiente00000014', 'botdaversao00014', NULL, 'Arquivada 2', '', 1, 'falhou', 200, 11, 200);
    `);
    const raizesAntes = raizes(antigo);
    antigo.close();

    const banco = abrirBanco(arquivo);
    try {
      expect((banco.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA);
      expect(raizes(banco)).toEqual(raizesAntes);
      const planoInicial = (
        banco
          .prepare(
            `EXPLAIN QUERY PLAN
             SELECT id FROM tarefas
             WHERE ambiente_id = ? AND arquivada_em IS NOT NULL
             ORDER BY arquivada_em DESC, id DESC LIMIT 51`,
          )
          .all('ambiente00000014') as { detail: string }[]
      )
        .map((linha) => linha.detail)
        .join(' | ');
      expect(planoInicial).toContain('tarefas_arquivadas_por_ambiente');
      expect(planoInicial).not.toContain('TEMP B-TREE');

      const planoComCursor = (
        banco
          .prepare(
            `EXPLAIN QUERY PLAN
             SELECT id FROM tarefas
             WHERE ambiente_id = ? AND arquivada_em IS NOT NULL AND (arquivada_em, id) < (?, ?)
             ORDER BY arquivada_em DESC, id DESC LIMIT 51`,
          )
          .all('ambiente00000014', 200, 'tarefa0000000043') as { detail: string }[]
      )
        .map((linha) => linha.detail)
        .join(' | ');
      expect(planoComCursor).toContain('tarefas_arquivadas_por_ambiente');
      expect(planoComCursor).not.toContain('TEMP B-TREE');
    } finally {
      banco.close();
    }
  });
});
