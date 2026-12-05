// As tarefas no banco: o que a pessoa cria, edita, move e arquiva, o que o banco recusa sozinho e
// as gravações com que o servidor começa e fecha uma tentativa. Aqui nenhum turno roda: quem roda
// uma tarefa de ponta a ponta é `esteira.test.ts`.
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import {
  EsquemaPassagemDaTarefa,
  EsquemaTarefa,
  LIMITES,
  PRIORIDADE_PADRAO,
  type ColunaDaTarefa,
  type MovimentoDaTarefa,
  type TarefaEdicao,
  type TarefaEntrada,
} from '@awikabot/core';
import { criarAmbiente } from './ambientes';
import { abrirBanco, emTransacao, type Banco } from './banco';
import { criarBot } from './bots';
import { MOTOR_CODEX } from './catalogo';
import { inserirMensagem } from './conversa';
import {
  arquivarTarefa,
  AVISO_DE_NOVA_TENTATIVA,
  CAUSAS,
  criarTarefa,
  DESFECHOS,
  editarTarefa,
  esquecerSessoesDasTarefas,
  esquecerSessoesDasTarefasDoMotor,
  fecharTentativa,
  fimDaTentativa,
  haTarefaPronta,
  instrucoesDaTarefa,
  listarPassagens,
  listarTarefas,
  marcarRodando,
  marcarTarefasInterrompidas,
  moverTarefa,
  obterTarefa,
  proximasProntas,
  registrarPassagem,
  tarefaParaContrato,
  templateEmUso,
  textoDaTentativa,
  type RecusaDeTarefa,
  type ResultadoDeTarefa,
  type TarefaInterna,
} from './tarefas';
import { apagarTemplate, criarTemplate } from './templates';

let banco: Banco;
let ambienteId: string;
let botId: string;
beforeEach(() => {
  banco = abrirBanco(':memory:');
  ambienteId = criarAmbiente(banco, { nome: 'Site' }).id;
  botId = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null }).id;
});
afterEach(() => {
  banco.close();
});

const entrada = (extra: Partial<TarefaEntrada> = {}): TarefaEntrada => ({
  botId,
  templateId: null,
  titulo: 'Trocar o rodapé',
  descricao: '',
  prioridade: PRIORIDADE_PADRAO,
  ...extra,
});

function aceita(resultado: ResultadoDeTarefa): TarefaInterna {
  if (!resultado.ok) throw new Error(`recusada: ${resultado.motivo}`);
  return resultado.tarefa;
}

function recusada(resultado: ResultadoDeTarefa): RecusaDeTarefa | 'aceita' {
  return resultado.ok ? 'aceita' : resultado.motivo;
}

const criar = (extra: Partial<TarefaEntrada> = {}, agora = 1000): TarefaInterna => aceita(criarTarefa(banco, ambienteId, entrada(extra), agora));

/** Põe a tarefa numa coluna sem passar pelas regras: é como o servidor a deixa depois de um turno. */
function porNaColuna(id: string, coluna: ColunaDaTarefa, tentativas = 1): void {
  banco.prepare('UPDATE tarefas SET coluna = ?, pronta_em = COALESCE(pronta_em, 1), tentativas = ? WHERE id = ?').run(coluna, tentativas, id);
}

const colunaDe = (id: string): ColunaDaTarefa | undefined => obterTarefa(banco, id)?.coluna;

describe('vocabulário das tarefas', () => {
  it('todo desfecho e toda causa do servidor cabem no formato do contrato', () => {
    for (const desfecho of Object.values(DESFECHOS)) expect(EsquemaTarefa.shape.desfecho.safeParse(desfecho).success, desfecho).toBe(true);
    for (const causa of Object.values(CAUSAS)) expect(EsquemaPassagemDaTarefa.shape.causa.safeParse(causa).success, causa).toBe(true);
  });
});

describe('criar tarefa', () => {
  it('nasce no Backlog, sem tentativa nem desfecho, com a passagem da criação', () => {
    const template = criarTemplate(banco, { nome: 'Testador', instrucoes: 'Teste antes.' });
    const tarefa = criar({ templateId: template.id, descricao: 'No fim da página.', prioridade: 3 }, 5000);
    expect(tarefa).toMatchObject({
      ambienteId,
      botId,
      templateId: template.id,
      titulo: 'Trocar o rodapé',
      descricao: 'No fim da página.',
      prioridade: 3,
      coluna: 'backlog',
      desfecho: null,
      tentativas: 0,
      sessaoMotor: null,
      prontaEm: null,
      arquivadaEm: null,
      criadaEm: 5000,
      atualizadaEm: 5000,
    });
    expect(obterTarefa(banco, tarefa.id)).toEqual(tarefa);
    expect(listarPassagens(banco, tarefa.id)).toMatchObject([{ tarefaId: tarefa.id, seq: 1, de: null, para: 'backlog', causa: 'criada', mensagemId: null, criadaEm: 5000 }]);
  });

  it('a tarefa que sai pela API está no contrato e não leva a sessão do motor', () => {
    const tarefa = criar();
    banco.prepare("UPDATE tarefas SET sessao_motor = 'sessao-secreta' WHERE id = ?").run(tarefa.id);
    const interna = obterTarefa(banco, tarefa.id)!;
    expect(interna.sessaoMotor).toBe('sessao-secreta');
    const doContrato = tarefaParaContrato(interna);
    expect(EsquemaTarefa.parse(doContrato)).toEqual(doContrato);
    expect(Object.keys(doContrato)).not.toContain('sessaoMotor');
    expect(JSON.stringify(doContrato)).not.toContain('sessao-secreta');
  });

  it('recusa o ambiente, o bot e o template que não existem, sem gravar nada', () => {
    expect(recusada(criarTarefa(banco, 'ambientequenaoha', entrada()))).toBe('nao_encontrado');
    expect(recusada(criarTarefa(banco, ambienteId, entrada({ botId: 'botquenaoexiste1' })))).toBe('dados_invalidos');
    expect(recusada(criarTarefa(banco, ambienteId, entrada({ templateId: 'templatequenaoha' })))).toBe('dados_invalidos');
    expect(listarTarefas(banco, ambienteId, { arquivadas: true })).toEqual([]);
    expect(banco.prepare('SELECT COUNT(*) AS total FROM tarefa_passagens').get()).toEqual({ total: 0 });
    expect(banco.isTransaction).toBe(false);
  });

  it('lista as do ambiente, da mais antiga para a mais nova, e não as de outro', () => {
    const outro = criarAmbiente(banco, { nome: 'API' }).id;
    criar({ titulo: 'Segunda' }, 2000);
    criar({ titulo: 'Primeira' }, 1000);
    aceita(criarTarefa(banco, outro, entrada({ titulo: 'De outro' }), 1500));
    expect(listarTarefas(banco, ambienteId).map((tarefa) => tarefa.titulo)).toEqual(['Primeira', 'Segunda']);
    expect(listarTarefas(banco, outro).map((tarefa) => tarefa.titulo)).toEqual(['De outro']);
  });

  it('o teto conta as tarefas não arquivadas do ambiente, e só as dele', () => {
    const inserir = banco.prepare(
      "INSERT INTO tarefas (id, ambiente_id, bot_id, titulo, descricao, prioridade, coluna, criada_em, atualizada_em) VALUES (?, ?, ?, 'T', '', 1, 'backlog', 1, 1)",
    );
    for (let i = 0; i < LIMITES.tarefasAtivasPorAmbiente - 1; i += 1) inserir.run(`cheia${String(i).padStart(11, '0')}`, ambienteId, botId);
    const ultima = criar({ titulo: 'A última que cabe' });
    expect(recusada(criarTarefa(banco, ambienteId, entrada()))).toBe('limite_de_tarefas');
    // O ambiente cheio não fecha o outro.
    const outro = criarAmbiente(banco, { nome: 'API' }).id;
    expect(criarTarefa(banco, outro, entrada()).ok).toBe(true);
    // Arquivar abre a vaga.
    aceita(arquivarTarefa(banco, ultima.id));
    expect(criarTarefa(banco, ambienteId, entrada()).ok).toBe(true);
    expect(recusada(criarTarefa(banco, ambienteId, entrada()))).toBe('limite_de_tarefas');
  });
});

describe('mover tarefa', () => {
  type Linha = [de: ColunaDaTarefa, para: MovimentoDaTarefa['para'], esperado: 'move' | 'fica' | RecusaDeTarefa];
  // A tabela de transições da pessoa, uma linha por caso. `fica` é o pedido que já estava atendido.
  const TABELA: Linha[] = [
    ['backlog', 'pronta', 'move'],
    ['backlog', 'backlog', 'fica'],
    ['pronta', 'backlog', 'move'],
    ['pronta', 'pronta', 'fica'],
    ['falhou', 'pronta', 'move'],
    ['falhou', 'backlog', 'move'],
    ['rodando', 'backlog', 'tarefa_rodando'],
    ['rodando', 'pronta', 'tarefa_rodando'],
    ['concluida', 'backlog', 'movimento_invalido'],
    ['concluida', 'pronta', 'movimento_invalido'],
    ['revisao', 'backlog', 'movimento_invalido'],
    ['revisao', 'pronta', 'movimento_invalido'],
  ];

  it.each(TABELA)('de %s para %s: %s', (de, para, esperado) => {
    const tarefa = criar();
    if (de !== 'backlog') porNaColuna(tarefa.id, de);
    const passagensAntes = listarPassagens(banco, tarefa.id).length;
    const resultado = moverTarefa(banco, tarefa.id, para, 9000);

    if (esperado === 'move') {
      expect(resultado).toMatchObject({ ok: true, mudou: true, tarefa: { coluna: para, atualizadaEm: 9000 } });
      expect(colunaDe(tarefa.id)).toBe(para);
      expect(listarPassagens(banco, tarefa.id).at(-1)).toMatchObject({ de, para, causa: 'pessoa', mensagemId: null, criadaEm: 9000 });
      expect(listarPassagens(banco, tarefa.id)).toHaveLength(passagensAntes + 1);
    } else {
      if (esperado === 'fica') expect(resultado).toMatchObject({ ok: true, mudou: false, tarefa: { coluna: de } });
      else expect(recusada(resultado)).toBe(esperado);
      // Nada andou: nem a coluna, nem a data, nem as passagens.
      expect(colunaDe(tarefa.id)).toBe(de);
      expect(obterTarefa(banco, tarefa.id)?.atualizadaEm).toBe(1000);
      expect(listarPassagens(banco, tarefa.id)).toHaveLength(passagensAntes);
    }
    expect(banco.isTransaction).toBe(false);
  });

  it.each<[ColunaDaTarefa, MovimentoDaTarefa['para']]>([
    ['backlog', 'pronta'],
    ['backlog', 'backlog'],
    ['falhou', 'pronta'],
    ['concluida', 'backlog'],
  ])('a arquivada em %s não vai para %s', (de, para) => {
    const tarefa = criar();
    if (de !== 'backlog') porNaColuna(tarefa.id, de);
    aceita(arquivarTarefa(banco, tarefa.id));
    expect(recusada(moverTarefa(banco, tarefa.id, para))).toBe('movimento_invalido');
    expect(colunaDe(tarefa.id)).toBe(de);
  });

  it('a tarefa que não existe responde não encontrado', () => {
    expect(recusada(moverTarefa(banco, 'tarefaquenaoha01', 'pronta'))).toBe('nao_encontrado');
  });

  it('grava cada passagem, em ordem, dentro do contrato', () => {
    const tarefa = criar({}, 1000);
    aceita(moverTarefa(banco, tarefa.id, 'pronta', 2000));
    aceita(moverTarefa(banco, tarefa.id, 'pronta', 2500));
    aceita(moverTarefa(banco, tarefa.id, 'backlog', 3000));
    aceita(moverTarefa(banco, tarefa.id, 'pronta', 4000));
    const passagens = listarPassagens(banco, tarefa.id);
    expect(passagens.map((passagem) => [passagem.seq, passagem.de, passagem.para, passagem.causa, passagem.criadaEm])).toEqual([
      [1, null, 'backlog', 'criada', 1000],
      [2, 'backlog', 'pronta', 'pessoa', 2000],
      [3, 'pronta', 'backlog', 'pessoa', 3000],
      [4, 'backlog', 'pronta', 'pessoa', 4000],
    ]);
    for (const passagem of passagens) expect(EsquemaPassagemDaTarefa.parse(passagem)).toEqual(passagem);
    expect(new Set(passagens.map((passagem) => passagem.id)).size).toBe(4);
    // As passagens de uma tarefa não entram na conta de outra.
    const outra = criar();
    aceita(moverTarefa(banco, outra.id, 'pronta'));
    expect(listarPassagens(banco, outra.id).map((passagem) => passagem.seq)).toEqual([1, 2]);
    expect(listarPassagens(banco, tarefa.id)).toHaveLength(4);
  });

  it('entrar em Pronta marca quando entrou, e mandar de novo leva a tarefa para o fim', () => {
    const tarefa = criar({}, 1000);
    expect(aceita(moverTarefa(banco, tarefa.id, 'pronta', 2000)).prontaEm).toBe(2000);
    // De volta ao Backlog, a data fica: é só história até a tarefa entrar em Pronta de novo.
    expect(aceita(moverTarefa(banco, tarefa.id, 'backlog', 3000)).prontaEm).toBe(2000);
    expect(aceita(moverTarefa(banco, tarefa.id, 'pronta', 4000)).prontaEm).toBe(4000);
    // O pedido que não move não mexe na data: não fura nem perde a vez.
    expect(aceita(moverTarefa(banco, tarefa.id, 'pronta', 5000)).prontaEm).toBe(4000);

    porNaColuna(tarefa.id, 'falhou');
    banco.prepare("UPDATE tarefas SET desfecho = 'parada' WHERE id = ?").run(tarefa.id);
    const deNovo = aceita(moverTarefa(banco, tarefa.id, 'pronta', 6000));
    // O desfecho da tentativa anterior fica à vista até a seguinte começar.
    expect(deNovo).toMatchObject({ coluna: 'pronta', prontaEm: 6000, desfecho: 'parada', tentativas: 1 });
  });
});

describe('arquivar tarefa', () => {
  it.each<[ColunaDaTarefa, 'arquiva' | RecusaDeTarefa]>([
    ['backlog', 'arquiva'],
    ['falhou', 'arquiva'],
    ['concluida', 'arquiva'],
    ['pronta', 'movimento_invalido'],
    ['rodando', 'tarefa_rodando'],
    ['revisao', 'movimento_invalido'],
  ])('em %s: %s', (coluna, esperado) => {
    const tarefa = criar();
    if (coluna !== 'backlog') porNaColuna(tarefa.id, coluna);
    const resultado = arquivarTarefa(banco, tarefa.id, 7000);
    if (esperado === 'arquiva') {
      // A coluna não muda, e por isso não há passagem.
      expect(resultado).toMatchObject({ ok: true, mudou: true, tarefa: { coluna, arquivadaEm: 7000, atualizadaEm: 7000 } });
      expect(listarPassagens(banco, tarefa.id)).toHaveLength(1);
    } else {
      expect(recusada(resultado)).toBe(esperado);
      expect(obterTarefa(banco, tarefa.id)?.arquivadaEm).toBeNull();
    }
  });

  it('a arquivada sai da lista, volta só a pedido, e arquivar de novo não muda nada', () => {
    const fica = criar({ titulo: 'Fica' }, 1000);
    const sai = criar({ titulo: 'Sai' }, 2000);
    aceita(arquivarTarefa(banco, sai.id, 7000));
    expect(listarTarefas(banco, ambienteId).map((tarefa) => tarefa.id)).toEqual([fica.id]);
    expect(listarTarefas(banco, ambienteId, { arquivadas: true }).map((tarefa) => tarefa.id)).toEqual([fica.id, sai.id]);
    expect(arquivarTarefa(banco, sai.id, 8000)).toMatchObject({ ok: true, mudou: false, tarefa: { arquivadaEm: 7000, atualizadaEm: 7000 } });
    expect(recusada(arquivarTarefa(banco, 'tarefaquenaoha01'))).toBe('nao_encontrado');
  });
});

describe('editar tarefa', () => {
  it('muda só o que a edição traz, em qualquer coluna menos Rodando', () => {
    const template = criarTemplate(banco, { nome: 'Testador', instrucoes: '' });
    const tarefa = criar({ descricao: 'Antes', templateId: template.id }, 1000);
    expect(aceita(editarTarefa(banco, tarefa.id, { prioridade: 3 }, 2000))).toMatchObject({
      titulo: 'Trocar o rodapé',
      descricao: 'Antes',
      prioridade: 3,
      templateId: template.id,
      botId,
      criadaEm: 1000,
      atualizadaEm: 2000,
    });
    expect(aceita(editarTarefa(banco, tarefa.id, { titulo: 'Novo', descricao: '' }))).toMatchObject({ titulo: 'Novo', descricao: '', prioridade: 3 });
    // Nulo tira o template; ausente não mexe nele.
    expect(aceita(editarTarefa(banco, tarefa.id, { templateId: null })).templateId).toBeNull();
    expect(aceita(editarTarefa(banco, tarefa.id, { templateId: template.id })).templateId).toBe(template.id);
    expect(aceita(editarTarefa(banco, tarefa.id, { prioridade: 0 }))).toMatchObject({ prioridade: 0, templateId: template.id });

    for (const coluna of ['pronta', 'falhou', 'concluida'] as const) {
      porNaColuna(tarefa.id, coluna);
      expect(aceita(editarTarefa(banco, tarefa.id, { descricao: coluna }))).toMatchObject({ coluna, descricao: coluna });
    }
    // A edição não move a tarefa nem grava passagem.
    expect(listarPassagens(banco, tarefa.id)).toHaveLength(1);

    porNaColuna(tarefa.id, 'rodando');
    expect(recusada(editarTarefa(banco, tarefa.id, { descricao: 'no meio do turno' }))).toBe('tarefa_rodando');
    expect(obterTarefa(banco, tarefa.id)?.descricao).toBe('concluida');
  });

  it('o bot só troca antes da primeira tentativa', () => {
    const outro = criarBot(banco, { nome: 'Outro', instrucoes: '', modelo: null }).id;
    const tarefa = criar();
    expect(aceita(editarTarefa(banco, tarefa.id, { botId: outro })).botId).toBe(outro);
    expect(aceita(editarTarefa(banco, tarefa.id, { botId })).botId).toBe(botId);

    porNaColuna(tarefa.id, 'falhou', 1);
    expect(recusada(editarTarefa(banco, tarefa.id, { botId: outro }))).toBe('tarefa_ja_rodou');
    expect(obterTarefa(banco, tarefa.id)?.botId).toBe(botId);
    // Dizer o bot que ela já tem não é troca, e o resto da edição vale.
    expect(aceita(editarTarefa(banco, tarefa.id, { botId, titulo: 'De novo' }))).toMatchObject({ botId, titulo: 'De novo' });
  });

  it('recusa o bot e o template que não existem, e a tarefa que não existe', () => {
    const tarefa = criar();
    expect(recusada(editarTarefa(banco, tarefa.id, { botId: 'botquenaoexiste1' }))).toBe('dados_invalidos');
    expect(recusada(editarTarefa(banco, tarefa.id, { templateId: 'templatequenaoha' }))).toBe('dados_invalidos');
    expect(recusada(editarTarefa(banco, 'tarefaquenaoha01', { titulo: 'X' }))).toBe('nao_encontrado');
    expect(obterTarefa(banco, tarefa.id)).toEqual(tarefa);
    expect(banco.isTransaction).toBe(false);
  });

  it('a tarefa arquivada não se edita, em nenhuma das colunas de que se arquiva', () => {
    const outro = criarBot(banco, { nome: 'Outro', instrucoes: '', modelo: null }).id;
    for (const coluna of ['backlog', 'falhou', 'concluida'] as const) {
      const tarefa = criar({ titulo: `Em ${coluna}` });
      if (coluna !== 'backlog') porNaColuna(tarefa.id, coluna);
      const arquivada = aceita(arquivarTarefa(banco, tarefa.id, 3000));
      const edicoes: TarefaEdicao[] = [{ titulo: 'Outro' }, { descricao: 'Outra' }, { prioridade: 0 }, { templateId: 'tplrevisor000001' }, { botId: outro }];
      for (const edicao of edicoes) expect(recusada(editarTarefa(banco, tarefa.id, edicao, 4000))).toBe('tarefa_arquivada');
      expect(obterTarefa(banco, tarefa.id)).toEqual(arquivada);
    }
    expect(banco.isTransaction).toBe(false);
  });
});

describe('o que o banco recusa sozinho', () => {
  const inserir = (id: string, extra: { ambiente?: string; bot?: string; coluna?: string; prontaEm?: number | null; prioridade?: number } = {}) =>
    banco
      .prepare(
        "INSERT INTO tarefas (id, ambiente_id, bot_id, titulo, descricao, prioridade, coluna, pronta_em, criada_em, atualizada_em) VALUES (?, ?, ?, 'T', '', ?, ?, ?, 1, 1)",
      )
      .run(id, extra.ambiente ?? ambienteId, extra.bot ?? botId, extra.prioridade ?? 1, extra.coluna ?? 'backlog', extra.prontaEm ?? null);

  it('uma tarefa rodando por ambiente e uma por bot, e nenhuma trava entre ambientes e bots diferentes', () => {
    const outroAmbiente = criarAmbiente(banco, { nome: 'API' }).id;
    const outroBot = criarBot(banco, { nome: 'Outro', instrucoes: '', modelo: null }).id;
    inserir('rodando000000001', { coluna: 'rodando' });
    // Mesmo ambiente, outro bot.
    expect(() => inserir('rodando000000002', { coluna: 'rodando', bot: outroBot })).toThrow(/UNIQUE constraint failed: tarefas\.ambiente_id/);
    // Mesmo bot, outro ambiente.
    expect(() => inserir('rodando000000003', { coluna: 'rodando', ambiente: outroAmbiente })).toThrow(/UNIQUE constraint failed: tarefas\.bot_id/);
    // Outro ambiente e outro bot rodam ao mesmo tempo.
    inserir('rodando000000004', { coluna: 'rodando', ambiente: outroAmbiente, bot: outroBot });
    // A trava é só de quem roda: parada, a tarefa do mesmo ambiente e do mesmo bot entra.
    inserir('parada0000000001');
    inserir('parada0000000002', { coluna: 'pronta', prontaEm: 5 });
    expect(() => banco.prepare("UPDATE tarefas SET coluna = 'rodando' WHERE id = 'parada0000000002'").run()).toThrow(/UNIQUE constraint failed/);
    // Quando a primeira sai de Rodando, a vaga abre.
    banco.prepare("UPDATE tarefas SET coluna = 'concluida' WHERE id = 'rodando000000001'").run();
    banco.prepare("UPDATE tarefas SET coluna = 'rodando' WHERE id = 'parada0000000002'").run();
  });

  it('a coluna desconhecida, a Pronta sem a data de entrada e a prioridade negativa', () => {
    expect(() => inserir('invalida00000001', { coluna: 'arquivada' })).toThrow(/CHECK constraint failed/);
    expect(() => inserir('invalida00000002', { coluna: 'pronta', prontaEm: null })).toThrow(/CHECK constraint failed/);
    expect(() => inserir('invalida00000003', { prioridade: -1 })).toThrow(/CHECK constraint failed/);
    // A coluna de revisão já cabe no banco, para a etapa que a usa não recriar a tabela.
    inserir('valida0000000001', { coluna: 'revisao' });
    inserir('valida0000000002', { coluna: 'pronta', prontaEm: 0 });
    expect(colunaDe('valida0000000001')).toBe('revisao');
  });

  it('a tarefa de um ambiente ou de um bot que não existe, e a passagem de uma tarefa que não existe', () => {
    expect(() => inserir('orfa000000000001', { ambiente: 'ambientequenaoha' })).toThrow(/FOREIGN KEY constraint failed/);
    expect(() => inserir('orfa000000000002', { bot: 'botquenaoexiste1' })).toThrow(/FOREIGN KEY constraint failed/);
    expect(() => registrarPassagem(banco, { tarefaId: 'tarefaquenaoha01', de: null, para: 'backlog', causa: CAUSAS.criada })).toThrow(
      /FOREIGN KEY constraint failed/,
    );
    // Duas passagens da mesma tarefa nunca ficam com a mesma ordem.
    const tarefa = criar();
    expect(() =>
      banco
        .prepare("INSERT INTO tarefa_passagens (id, tarefa_id, seq, de, para, causa, criada_em) VALUES ('passagem00000001', ?, 1, NULL, 'backlog', 'criada', 1)")
        .run(tarefa.id),
    ).toThrow(/UNIQUE constraint failed/);
  });
});

describe('template em uso', () => {
  it('a tarefa viva segura o template; a concluída e a arquivada, não, e ficam sem ele quando é apagado', () => {
    const template = criarTemplate(banco, { nome: 'Testador', instrucoes: '' });
    expect(templateEmUso(banco, template.id)).toBe(false);
    const viva = criar({ templateId: template.id });
    const concluida = criar({ templateId: template.id });
    const arquivada = criar({ templateId: template.id });
    porNaColuna(concluida.id, 'concluida');
    aceita(arquivarTarefa(banco, arquivada.id));

    for (const coluna of ['backlog', 'pronta', 'rodando', 'falhou', 'revisao'] as const) {
      porNaColuna(viva.id, coluna);
      expect(templateEmUso(banco, template.id), coluna).toBe(true);
    }
    // Outro template não é o desta tarefa.
    expect(templateEmUso(banco, 'tplrevisor000001')).toBe(false);

    porNaColuna(viva.id, 'concluida');
    expect(templateEmUso(banco, template.id)).toBe(false);
    expect(apagarTemplate(banco, template.id)).toBe(true);
    // A referência some com o template; as tarefas ficam.
    for (const id of [viva.id, concluida.id, arquivada.id]) expect(obterTarefa(banco, id)).toMatchObject({ id, templateId: null });
  });

  it('sem a conferência, o banco apagaria o template de uma tarefa viva: quem o segura é a regra, não a chave estrangeira', () => {
    const template = criarTemplate(banco, { nome: 'Testador', instrucoes: '' });
    const viva = criar({ templateId: template.id });
    expect(templateEmUso(banco, template.id)).toBe(true);
    expect(apagarTemplate(banco, template.id)).toBe(true);
    expect(obterTarefa(banco, viva.id)?.templateId).toBeNull();
  });
});

describe('a tentativa de uma tarefa', () => {
  /** A resposta em andamento de um turno da tarefa, como o gestor de turnos a grava. */
  const resposta = (tarefaId: string, dono = botId): string =>
    inserirMensagem(banco, { botId: dono, papel: 'bot', texto: '', estado: 'em_andamento', tarefaId }).id;
  const pronta = (extra: Partial<TarefaEntrada> = {}, noAmbiente = ambienteId): TarefaInterna => {
    const tarefa = aceita(criarTarefa(banco, noAmbiente, entrada(extra), 1000));
    return aceita(moverTarefa(banco, tarefa.id, 'pronta', 2000));
  };
  const porSessao = (id: string, sessao: string | null): void => {
    banco.prepare('UPDATE tarefas SET sessao_motor = ? WHERE id = ?').run(sessao, id);
  };
  const ultimaPassagem = (id: string) => {
    const passagem = listarPassagens(banco, id).at(-1)!;
    return [passagem.de, passagem.para, passagem.causa, passagem.mensagemId];
  };

  it('a fila só tem as tarefas em Pronta, e a que começa a rodar sai dela', () => {
    expect(haTarefaPronta(banco)).toBe(false);
    const noBacklog = criar();
    expect([haTarefaPronta(banco), proximasProntas(banco)]).toEqual([false, []]);
    const tarefa = pronta();
    expect(haTarefaPronta(banco)).toBe(true);
    expect(proximasProntas(banco).map((item) => item.id)).toEqual([tarefa.id]);

    marcarRodando(banco, tarefa.id, resposta(tarefa.id), 3000);
    expect([haTarefaPronta(banco), proximasProntas(banco)]).toEqual([false, []]);
    expect(colunaDe(noBacklog.id)).toBe('backlog');
  });

  it('começar leva a tarefa de Pronta a Rodando, conta a tentativa, limpa o desfecho e grava a passagem com a resposta', () => {
    const tarefa = pronta();
    banco.prepare("UPDATE tarefas SET desfecho = 'falhou', tentativas = 2 WHERE id = ?").run(tarefa.id);
    porSessao(tarefa.id, 'sessao-de-antes');
    const mensagemId = resposta(tarefa.id);

    const rodando = marcarRodando(banco, tarefa.id, mensagemId, 3000);
    expect(rodando).toMatchObject({ id: tarefa.id, coluna: 'rodando', tentativas: 3, desfecho: null, prontaEm: 2000, atualizadaEm: 3000 });
    // A conversa com o modelo é a da tentativa anterior: começar não mexe nela.
    expect(rodando.sessaoMotor).toBe('sessao-de-antes');
    expect(ultimaPassagem(tarefa.id)).toEqual(['pronta', 'rodando', CAUSAS.fila, mensagemId]);
    for (const passagem of listarPassagens(banco, tarefa.id)) EsquemaPassagemDaTarefa.parse(passagem);
  });

  it('só começa a tarefa que ainda está em Pronta, e a recusa desfaz as mensagens do turno', () => {
    const noBacklog = criar();
    const rodando = pronta();
    marcarRodando(banco, rodando.id, resposta(rodando.id));
    const mensagens = (): number => (banco.prepare('SELECT COUNT(*) AS n FROM mensagens').get() as { n: number }).n;
    const antes = mensagens();

    for (const id of [noBacklog.id, rodando.id, 'tarefaquenaoha01']) {
      expect(() => emTransacao(banco, () => marcarRodando(banco, id, resposta(noBacklog.id))), id).toThrow('tarefas: a tarefa não está mais em Pronta');
    }
    // A segunda tarefa do mesmo bot, ou do mesmo ambiente, é recusada pelo banco.
    const outroAmbiente = criarAmbiente(banco, { nome: 'API' }).id;
    const outroBot = criarBot(banco, { nome: 'Outro', instrucoes: '', modelo: null }).id;
    const doMesmoBot = pronta({}, outroAmbiente);
    const doMesmoAmbiente = pronta({ botId: outroBot });
    expect(() => emTransacao(banco, () => marcarRodando(banco, doMesmoBot.id, resposta(doMesmoBot.id)))).toThrow(/UNIQUE constraint failed: tarefas\.bot_id/);
    expect(() => emTransacao(banco, () => marcarRodando(banco, doMesmoAmbiente.id, resposta(doMesmoAmbiente.id, outroBot)))).toThrow(
      /UNIQUE constraint failed: tarefas\.ambiente_id/,
    );
    expect(mensagens()).toBe(antes);
    expect([noBacklog, doMesmoBot, doMesmoAmbiente].map((tarefa) => [colunaDe(tarefa.id), obterTarefa(banco, tarefa.id)?.tentativas])).toEqual([
      ['backlog', 0],
      ['pronta', 0],
      ['pronta', 0],
    ]);
    expect(listarPassagens(banco, doMesmoBot.id).map((passagem) => passagem.para)).toEqual(['backlog', 'pronta']);
  });

  // A tabela do fim de uma tentativa: o estado do turno, se o servidor saía e se um pedido venceu sem resposta.
  it.each([
    ['completa', false, false, 'concluida', 'completa', 'turno_completo', true],
    ['completa', false, true, 'falhou', 'aprovacao_expirada', 'aprovacao_expirada', true],
    ['parada', false, false, 'falhou', 'parada', 'turno_parado', true],
    ['parada', false, true, 'falhou', 'parada', 'turno_parado', true],
    ['falhou', false, false, 'falhou', 'falhou', 'turno_falhou', false],
    ['falhou', false, true, 'falhou', 'falhou', 'turno_falhou', false],
    ['completa', true, false, 'falhou', 'interrompida', 'servidor_encerrando', true],
    ['completa', true, true, 'falhou', 'interrompida', 'servidor_encerrando', true],
    ['parada', true, false, 'falhou', 'interrompida', 'servidor_encerrando', true],
    ['parada', true, true, 'falhou', 'interrompida', 'servidor_encerrando', true],
    // Com o servidor saindo, o desfecho é o da saída; a sessão do turno que falhou não fica, como fora dela.
    ['falhou', true, false, 'falhou', 'interrompida', 'servidor_encerrando', false],
    ['falhou', true, true, 'falhou', 'interrompida', 'servidor_encerrando', false],
  ] as const)(
    'o turno %s, com o servidor saindo (%s) e um pedido vencido (%s), leva a %s com o desfecho %s',
    (estado, servidorSaindo, aprovacaoVencida, coluna, desfecho, causa, guardaSessao) => {
      const fim = fimDaTentativa(estado, { servidorSaindo, aprovacaoVencida });
      expect(fim).toEqual({ coluna, desfecho, causa, guardaSessao });

      // E gravado: a coluna, o desfecho, a sessão que fica e a passagem ligada à resposta.
      const tarefa = pronta();
      porSessao(tarefa.id, 'sessao-de-antes');
      const mensagemId = resposta(tarefa.id);
      marcarRodando(banco, tarefa.id, mensagemId, 3000);
      const fechada = fecharTentativa(banco, { tarefaId: tarefa.id, fim, sessao: 'sessao-do-turno', mensagemId }, 4000);
      expect(fechada).toMatchObject({ coluna, desfecho, tentativas: 1, atualizadaEm: 4000, sessaoMotor: guardaSessao ? 'sessao-do-turno' : null });
      expect(ultimaPassagem(tarefa.id)).toEqual(['rodando', coluna, causa, mensagemId]);
      expect(EsquemaTarefa.parse(tarefaParaContrato(fechada!))).not.toHaveProperty('sessaoMotor');
    },
  );

  it('o motor que termina sem sessão deixa a tarefa sem ela, e fechar a que não roda não muda nada', () => {
    const tarefa = pronta();
    porSessao(tarefa.id, 'sessao-de-antes');
    const mensagemId = resposta(tarefa.id);
    const completa = fimDaTentativa('completa', { servidorSaindo: false, aprovacaoVencida: false });

    // Em Pronta, ninguém a fecha.
    const antes = obterTarefa(banco, tarefa.id);
    expect(fecharTentativa(banco, { tarefaId: tarefa.id, fim: completa, sessao: 'outra', mensagemId }, 4000)).toEqual(antes);
    expect(listarPassagens(banco, tarefa.id)).toHaveLength(2);
    expect(fecharTentativa(banco, { tarefaId: 'tarefaquenaoha01', fim: completa, sessao: null, mensagemId })).toBeNull();

    marcarRodando(banco, tarefa.id, mensagemId, 3000);
    expect(fecharTentativa(banco, { tarefaId: tarefa.id, fim: completa, sessao: null, mensagemId }, 4000)).toMatchObject({
      coluna: 'concluida',
      sessaoMotor: null,
    });
    // Fechada, não fecha de novo.
    const falha = fimDaTentativa('falhou', { servidorSaindo: false, aprovacaoVencida: false });
    expect(fecharTentativa(banco, { tarefaId: tarefa.id, fim: falha, sessao: 'x', mensagemId }, 5000)).toMatchObject({
      coluna: 'concluida',
      desfecho: 'completa',
      atualizadaEm: 4000,
    });
    expect(listarPassagens(banco, tarefa.id)).toHaveLength(4);
  });

  it('na partida, a tarefa que rodava vira falha da tentativa, com a sessão de antes, e as outras ficam como estavam', () => {
    const outroAmbiente = criarAmbiente(banco, { nome: 'API' }).id;
    const outroBot = criarBot(banco, { nome: 'Outro', instrucoes: '', modelo: null }).id;
    const terceiroAmbiente = criarAmbiente(banco, { nome: 'Docs' }).id;
    const comResposta = pronta();
    porSessao(comResposta.id, 'sessao-de-antes');
    inserirMensagem(banco, { botId, papel: 'usuario', texto: 'pergunta', estado: 'completa', tarefaId: comResposta.id });
    const pelaMetade = resposta(comResposta.id);
    marcarRodando(banco, comResposta.id, pelaMetade, 3000);
    // Uma que rodava sem mensagem nenhuma: um banco mexido à mão não derruba a partida.
    const semMensagem = pronta({ botId: outroBot }, outroAmbiente);
    porNaColuna(semMensagem.id, 'rodando');
    const naFila = pronta({}, terceiroAmbiente);
    const noBacklog = criar();
    const concluida = criar({}, 1000);
    porNaColuna(concluida.id, 'concluida');
    const intocadas = () => [naFila, noBacklog, concluida].map((tarefa) => obterTarefa(banco, tarefa.id));
    const antes = intocadas();

    expect(marcarTarefasInterrompidas(banco, 9000)).toBe(2);
    expect(obterTarefa(banco, comResposta.id)).toMatchObject({
      coluna: 'falhou',
      desfecho: DESFECHOS.interrompida,
      tentativas: 1,
      sessaoMotor: 'sessao-de-antes',
      atualizadaEm: 9000,
    });
    expect(ultimaPassagem(comResposta.id)).toEqual(['rodando', 'falhou', CAUSAS.partida, pelaMetade]);
    expect(obterTarefa(banco, semMensagem.id)).toMatchObject({ coluna: 'falhou', desfecho: DESFECHOS.interrompida, sessaoMotor: null });
    expect(ultimaPassagem(semMensagem.id)).toEqual(['rodando', 'falhou', CAUSAS.partida, null]);
    // Nada volta para a fila nem sai dela.
    expect(intocadas()).toEqual(antes);
    expect(proximasProntas(banco).map((tarefa) => tarefa.id)).toEqual([naFila.id]);

    // Outra partida não acha mais nada.
    const passagens = listarPassagens(banco, comResposta.id).length;
    expect(marcarTarefasInterrompidas(banco, 9999)).toBe(0);
    expect(listarPassagens(banco, comResposta.id)).toHaveLength(passagens);
    expect(obterTarefa(banco, comResposta.id)?.atualizadaEm).toBe(9000);
    expect(banco.isTransaction).toBe(false);
  });

  it('o texto da tentativa é o título e a descrição, e da segunda em diante leva o aviso na frente', () => {
    expect(textoDaTentativa({ titulo: 'Trocar o rodapé', descricao: '', tentativas: 0 })).toBe('Trocar o rodapé');
    expect(textoDaTentativa({ titulo: 'Trocar o rodapé', descricao: '  \n ', tentativas: 0 })).toBe('Trocar o rodapé');
    expect(textoDaTentativa({ titulo: 'Trocar o rodapé', descricao: 'O novo está no ticket 12.', tentativas: 0 })).toBe(
      'Trocar o rodapé\n\nO novo está no ticket 12.',
    );
    for (const tentativas of [1, 2, 7]) {
      expect(textoDaTentativa({ titulo: 'Trocar o rodapé', descricao: '', tentativas })).toBe(`${AVISO_DE_NOVA_TENTATIVA}\n\nTrocar o rodapé`);
    }
    expect(textoDaTentativa({ titulo: 'T', descricao: 'D', tentativas: 1 })).toBe(`${AVISO_DE_NOVA_TENTATIVA}\n\nT\n\nD`);
    // O maior texto que uma tarefa gera cabe numa mensagem.
    const maior = textoDaTentativa({ titulo: 'x'.repeat(LIMITES.tituloTarefa), descricao: 'y'.repeat(LIMITES.descricaoTarefa), tentativas: 1 });
    expect([...maior].length).toBeLessThanOrEqual(LIMITES.texto);
  });

  it('as instruções do turno são as do bot e as do template, sem as vazias', () => {
    expect(instrucoesDaTarefa('Do bot.', 'Do template.')).toBe('Do bot.\n\nDo template.');
    expect(instrucoesDaTarefa('Do bot.', null)).toBe('Do bot.');
    expect(instrucoesDaTarefa('Do bot.', '   ')).toBe('Do bot.');
    expect(instrucoesDaTarefa('', 'Do template.')).toBe('Do template.');
    expect(instrucoesDaTarefa(' \n', null)).toBe('');
  });

  it('esquecer as sessões das tarefas de um bot, ou dos bots que seguem o acesso de um motor, não toca nas outras', () => {
    const doCodex = criarBot(banco, { nome: 'Codex', instrucoes: '', modelo: null, motor: MOTOR_CODEX }).id;
    const doCodexComChave = criarBot(banco, { nome: 'Com chave', instrucoes: '', modelo: null, motor: MOTOR_CODEX, acesso: 'chave' }).id;
    const tarefas = [botId, botId, doCodex, doCodexComChave].map((dono) => criar({ botId: dono }));
    const sessoes = () => tarefas.map((tarefa) => obterTarefa(banco, tarefa.id)?.sessaoMotor);
    const repor = (): void => tarefas.forEach((tarefa, i) => porSessao(tarefa.id, i === 1 ? null : `sessao-${i}`));

    repor();
    expect(esquecerSessoesDasTarefas(banco, botId)).toBe(1);
    expect(sessoes()).toEqual([null, null, 'sessao-2', 'sessao-3']);
    expect(esquecerSessoesDasTarefas(banco, 'botquenaoexiste1')).toBe(0);

    repor();
    expect(esquecerSessoesDasTarefasDoMotor(banco, MOTOR_CODEX)).toBe(1);
    expect(sessoes()).toEqual(['sessao-0', null, null, 'sessao-3']);
    // As colunas ficam: só a conversa com o modelo recomeça.
    expect(tarefas.map((tarefa) => colunaDe(tarefa.id))).toEqual(['backlog', 'backlog', 'backlog', 'backlog']);
  });
});
