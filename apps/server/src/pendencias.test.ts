// A lista do que espera a pessoa, lida direto do banco. Aqui nenhum turno roda: quem leva uma
// tarefa de verdade até a Revisão e até Falhou, e confere a rota, é `esteira.test.ts`.
import { beforeEach, describe, expect, it } from 'vitest';
import { EsquemaListaPendencias, TIPOS_DE_PENDENCIA, pendenciaDaTarefa, type ColunaDaTarefa } from '@awikabot/core';
import tabela from '../../../packages/core/casos/pendencia-da-tarefa.json';
import { criarAmbiente } from './ambientes';
import { abrirBanco, type Banco } from './banco';
import { criarBot } from './bots';
import { inserirMensagem } from './conversa';
import { listarPendencias, tarefaEsperaAPessoaNaRevisao } from './pendencias';
import { registrarPassagem } from './tarefas';

interface Caso {
  caso: string;
  coluna: ColunaDaTarefa;
  desfecho: string | null;
  arquivada: boolean;
  pendencia: string | null;
}

let banco: Banco;
let ambienteId: string;
let botId: string;
let serie = 0;

beforeEach(() => {
  banco = abrirBanco(':memory:');
  ambienteId = criarAmbiente(banco, { nome: 'Site' }).id;
  botId = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null }).id;
  serie = 0;
});

/** Uma tarefa gravada como o teste manda, sem passar pela esteira: é o estado que a leitura encontra. */
function gravarTarefa(dados: {
  coluna: ColunaDaTarefa;
  desfecho?: string | null;
  arquivada?: boolean;
  ambiente?: string;
  bot?: string;
  atualizadaEm?: number;
  /** O momento da passagem que levou a tarefa ao estado dela; sem ele, a tarefa não tem passagem. */
  passagemEm?: number;
}): string {
  serie += 1;
  const id = `tarefa${String(serie).padStart(10, '0')}`;
  banco
    .prepare(
      `INSERT INTO tarefas (id, ambiente_id, bot_id, titulo, descricao, prioridade, coluna, desfecho, pronta_em, arquivada_em, criada_em, atualizada_em)
       VALUES (?, ?, ?, 'Título que não sai na lista', 'Descrição que não sai na lista', 1, ?, ?, ?, ?, 1, ?)`,
    )
    .run(
      id,
      dados.ambiente ?? ambienteId,
      dados.bot ?? botId,
      dados.coluna,
      dados.desfecho ?? null,
      dados.coluna === 'pronta' ? 1 : null,
      dados.arquivada ? 5 : null,
      dados.atualizadaEm ?? 1,
    );
  if (dados.passagemEm !== undefined) {
    registrarPassagem(banco, { tarefaId: id, de: 'rodando', para: dados.coluna, causa: 'turno_falhou', mensagemId: null }, dados.passagemEm);
  }
  return id;
}

function gravarPedido(dados: { criadaEm: number; tarefaId?: string | null; estado?: string }): string {
  serie += 1;
  const id = `pedido${String(serie).padStart(10, '0')}`;
  const mensagem = inserirMensagem(banco, { botId, papel: 'bot', texto: '', estado: 'em_andamento', tarefaId: dados.tarefaId ?? null });
  banco
    .prepare(
      `INSERT INTO aprovacoes (id, bot_id, mensagem_id, ferramenta, resumo, estado, criada_em, tarefa_id)
       VALUES (?, ?, ?, 'Bash', 'cat /data/segredo', ?, ?, ?)`,
    )
    .run(id, botId, mensagem.id, dados.estado ?? 'pendente', dados.criadaEm, dados.tarefaId ?? null);
  return id;
}

describe('a regra de quando uma tarefa espera a pessoa', () => {
  it.each(tabela.casos as Caso[])('$caso', (caso) => {
    const id = gravarTarefa({ coluna: caso.coluna, desfecho: caso.desfecho, arquivada: caso.arquivada });
    const lista = listarPendencias(banco, null);
    // A leitura do banco diz o mesmo que a tabela, e o mesmo que a regra do contrato.
    expect(lista.pendencias.map((pendencia) => [pendencia.tipo, pendencia.tarefaId])).toEqual(caso.pendencia === null ? [] : [[caso.pendencia, id]]);
    expect(pendenciaDaTarefa({ coluna: caso.coluna, desfecho: caso.desfecho, arquivadaEm: caso.arquivada ? 5 : null })).toBe(caso.pendencia);
    expect(tarefaEsperaAPessoaNaRevisao(banco, id)).toBe(caso.pendencia === TIPOS_DE_PENDENCIA.revisao);
  });
});

describe('a lista do que espera a pessoa', () => {
  it('num servidor sem nada esperando, a lista vem vazia', () => {
    gravarTarefa({ coluna: 'backlog' });
    gravarPedido({ criadaEm: 10, estado: 'aprovada' });
    expect(listarPendencias(banco, null)).toEqual({ pendencias: [], temMais: false });
  });

  it('traz os pedidos, a esteira parada, as revisões e as falhas, nessa ordem, cada tipo da que espera há mais tempo em diante', () => {
    const outroAmbiente = criarAmbiente(banco, { nome: 'Outro' }).id;
    const outroBot = criarBot(banco, { nome: 'Outro', instrucoes: '', modelo: null }).id;
    const falhaNova = gravarTarefa({ coluna: 'falhou', desfecho: 'falhou', passagemEm: 900 });
    const falhaVelha = gravarTarefa({ coluna: 'falhou', desfecho: 'parada', passagemEm: 100, ambiente: outroAmbiente, bot: outroBot });
    const revisaoNova = gravarTarefa({ coluna: 'revisao', desfecho: 'revisao_sem_acordo', passagemEm: 800 });
    const revisaoVelha = gravarTarefa({ coluna: 'revisao', desfecho: 'revisao_sem_decisao', passagemEm: 200 });
    const rodando = gravarTarefa({ coluna: 'rodando', ambiente: outroAmbiente, bot: outroBot });
    const pedidoDaTarefa = gravarPedido({ criadaEm: 700, tarefaId: rodando });
    const pedidoDaConversa = gravarPedido({ criadaEm: 300 });
    gravarPedido({ criadaEm: 50, estado: 'expirada' });

    const lista = listarPendencias(banco, 600);
    expect(EsquemaListaPendencias.parse(lista)).toEqual(lista);
    expect(lista).toEqual({
      temMais: false,
      pendencias: [
        { tipo: 'aprovacao', desde: 300, botId, tarefaId: null, ambienteId: null, aprovacaoId: pedidoDaConversa },
        { tipo: 'aprovacao', desde: 700, botId, tarefaId: rodando, ambienteId: outroAmbiente, aprovacaoId: pedidoDaTarefa },
        { tipo: 'esteira_parada', desde: 600, botId: null, tarefaId: null, ambienteId: null, aprovacaoId: null },
        { tipo: 'revisao', desde: 200, botId, tarefaId: revisaoVelha, ambienteId, aprovacaoId: null },
        { tipo: 'revisao', desde: 800, botId, tarefaId: revisaoNova, ambienteId, aprovacaoId: null },
        { tipo: 'falhou', desde: 100, botId: outroBot, tarefaId: falhaVelha, ambienteId: outroAmbiente, aprovacaoId: null },
        { tipo: 'falhou', desde: 900, botId, tarefaId: falhaNova, ambienteId, aprovacaoId: null },
      ],
    });
  });

  it('o momento é o da passagem que deixou a tarefa como está; a edição depois disso não o muda', () => {
    const id = gravarTarefa({ coluna: 'falhou', desfecho: 'falhou', passagemEm: 400, atualizadaEm: 9000 });
    expect(listarPendencias(banco, null).pendencias).toEqual([expect.objectContaining({ tarefaId: id, desde: 400 })]);
    // Só a tarefa sem passagem nenhuma, que o servidor não cria, cai no momento da última gravação.
    const semPassagem = gravarTarefa({ coluna: 'falhou', desfecho: 'falhou', atualizadaEm: 7000 });
    expect(listarPendencias(banco, null).pendencias.find((pendencia) => pendencia.tarefaId === semPassagem)?.desde).toBe(7000);
  });

  it('não leva o resumo do pedido, o título nem a descrição da tarefa', () => {
    const tarefa = gravarTarefa({ coluna: 'revisao', desfecho: 'revisao_sem_decisao', passagemEm: 1 });
    gravarPedido({ criadaEm: 2, tarefaId: tarefa });
    const texto = JSON.stringify(listarPendencias(banco, 3));
    for (const conteudo of ['segredo', 'Bash', 'Título', 'Descrição']) expect(texto).not.toContain(conteudo);
  });

  it('passando do teto, corta nas tarefas e diz que há mais; os pedidos vêm sempre todos', () => {
    for (let i = 0; i < 3; i += 1) gravarPedido({ criadaEm: 10 + i });
    const revisoes = [1, 2, 3].map((quando) => gravarTarefa({ coluna: 'revisao', desfecho: 'revisao_sem_decisao', passagemEm: quando }));
    const falhas = [4, 5].map((quando) => gravarTarefa({ coluna: 'falhou', desfecho: 'falhou', passagemEm: quando }));
    const tipos = (limite: number) => listarPendencias(banco, null, limite).pendencias.map((pendencia) => pendencia.tipo);

    // Cabe tudo: oito pendências num teto de oito.
    expect(listarPendencias(banco, null, 8)).toMatchObject({ temMais: false });
    expect(tipos(8)).toEqual(['aprovacao', 'aprovacao', 'aprovacao', 'revisao', 'revisao', 'revisao', 'falhou', 'falhou']);
    // Uma a menos: quem sai é a falha mais nova.
    const sete = listarPendencias(banco, null, 7);
    expect(sete.temMais).toBe(true);
    expect(sete.pendencias.map((pendencia) => pendencia.tarefaId).filter(Boolean)).toEqual([...revisoes, falhas[0]]);
    // O corte no meio das revisões deixa as falhas todas de fora.
    expect(tipos(5)).toEqual(['aprovacao', 'aprovacao', 'aprovacao', 'revisao', 'revisao']);
    expect(listarPendencias(banco, null, 5).temMais).toBe(true);
    // Um teto menor que os pedidos não corta pedido.
    expect(tipos(2)).toEqual(['aprovacao', 'aprovacao', 'aprovacao']);
    expect(listarPendencias(banco, null, 2).temMais).toBe(true);
  });
});
