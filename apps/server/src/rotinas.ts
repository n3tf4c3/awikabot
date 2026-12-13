import {
  horarioCompleto,
  LIMITES,
  ORIGENS_DE_EXECUCAO,
  RESULTADOS_DE_EXECUCAO,
  type ExecucaoDeRotina,
  type Rotina,
  type RotinaEdicao,
  type RotinaEntrada,
} from '@awikabot/core';
import { emTransacao, type Banco } from './banco';
import { obterBot } from './bots';
import { canalCheio, delegarPorFuncao, vincularRotinaAoCanal } from './canais';
import { fusoCanonico, proximoDisparo, type Horario } from './horario';
import { novoId } from './ids';
import { CAUSAS, obterTarefa, registrarPassagem, type TarefaInterna } from './tarefas';

/**
 * As rotinas: um horário e o molde de uma tarefa. Cada disparo cria a tarefa em Pronta, e dali ela
 * segue a esteira como qualquer outra. Aqui ficam as gravações: a rotina, o disparo e o histórico.
 * Quem guarda o relógio e chama o disparo na hora é a agenda (`agenda.ts`).
 */

/** Por que um disparo não criou a tarefa. No contrato é texto, como a causa da passagem. */
export const CAUSAS_DE_PULO = {
  /** A tarefa do disparo anterior ainda está em Pronta, Rodando ou Revisão: a rotina não se acumula. */
  anteriorViva: 'anterior_viva',
  /** O ambiente já guarda o teto de tarefas não arquivadas. */
  limiteDeTarefas: 'limite_de_tarefas',
  delegacaoIndisponivel: 'delegacao_indisponivel',
  limiteDePedidos: 'limite_de_pedidos',
} as const;

interface LinhaRotina {
  id: string;
  ambiente_id: string;
  bot_id: string;
  template_id: string | null;
  titulo: string;
  descricao: string;
  prioridade: number;
  frequencia: string;
  hora: number;
  minuto: number;
  dia_da_semana: number | null;
  fuso: string;
  ligada: number;
  proximo_disparo: number | null;
  criada_em: number;
  atualizada_em: number;
}

const COLUNAS =
  'id, ambiente_id, bot_id, template_id, titulo, descricao, prioridade, frequencia, hora, minuto, dia_da_semana, fuso, ligada, proximo_disparo, criada_em, atualizada_em';

function deLinha(linha: LinhaRotina): Rotina {
  return {
    id: linha.id,
    ambienteId: linha.ambiente_id,
    botId: linha.bot_id,
    templateId: linha.template_id,
    titulo: linha.titulo,
    descricao: linha.descricao,
    prioridade: linha.prioridade,
    frequencia: linha.frequencia,
    hora: linha.hora,
    minuto: linha.minuto,
    diaDaSemana: linha.dia_da_semana,
    fuso: linha.fuso,
    ligada: linha.ligada === 1,
    proximoDisparo: linha.proximo_disparo,
    criadaEm: linha.criada_em,
    atualizadaEm: linha.atualizada_em,
  };
}

interface LinhaExecucao {
  id: string;
  rotina_id: string;
  momento: number;
  origem: string;
  resultado: string;
  causa: string | null;
  tarefa_id: string | null;
  criada_em: number;
}

function execucaoDeLinha(linha: LinhaExecucao): ExecucaoDeRotina {
  return {
    id: linha.id,
    rotinaId: linha.rotina_id,
    momento: linha.momento,
    origem: linha.origem,
    resultado: linha.resultado,
    causa: linha.causa,
    tarefaId: linha.tarefa_id,
    criadaEm: linha.criada_em,
  };
}

/** Por que um pedido sobre uma rotina foi recusado: é o código de erro que a API devolve. */
export type RecusaDeRotina = 'nao_encontrado' | 'dados_invalidos' | 'delegacao_indisponivel';

export type ResultadoDeRotina = { ok: true; rotina: Rotina } | { ok: false; motivo: RecusaDeRotina };

const recusa = (motivo: RecusaDeRotina): ResultadoDeRotina => ({ ok: false, motivo });

export function obterRotina(banco: Banco, id: string): Rotina | null {
  const linha = banco.prepare(`SELECT ${COLUNAS} FROM rotinas WHERE id = ?`).get(id) as unknown as LinhaRotina | undefined;
  return linha ? deLinha(linha) : null;
}

/** As rotinas, da mais antiga para a mais nova. */
export function listarRotinas(banco: Banco): Rotina[] {
  const linhas = banco.prepare(`SELECT ${COLUNAS} FROM rotinas ORDER BY criada_em, id`).all() as unknown as LinhaRotina[];
  return linhas.map(deLinha);
}

/** O servidor já guarda o teto de rotinas. A rota pergunta no mesmo trecho síncrono da gravação. */
export function limiteDeRotinasAtingido(banco: Banco): boolean {
  const { total } = banco.prepare('SELECT COUNT(*) AS total FROM rotinas').get() as { total: number };
  return total >= LIMITES.rotinas;
}

const existe = (banco: Banco, tabela: 'ambientes' | 'bots' | 'templates', id: string): boolean =>
  banco.prepare(`SELECT 1 FROM ${tabela} WHERE id = ?`).get(id) !== undefined;

/**
 * Cria a rotina, desligada e sem próximo horário. O ambiente, o bot e o template vêm do app só como
 * id: um que não existe é dado inválido. O fuso tem de ser um que o `Intl` deste processo conhece:
 * é ele que calcula o horário. Grava-se o nome como o `Intl` o escreve (`fusoCanonico`).
 */
export function criarRotina(banco: Banco, entrada: RotinaEntrada, agora = Date.now()): ResultadoDeRotina {
  const fuso = fusoCanonico(entrada.fuso);
  if (fuso === null) return recusa('dados_invalidos');
  return emTransacao(banco, () => {
    if (!existe(banco, 'ambientes', entrada.ambienteId) || !existe(banco, 'bots', entrada.botId)) return recusa('dados_invalidos');
    if (entrada.templateId !== null && !existe(banco, 'templates', entrada.templateId)) return recusa('dados_invalidos');
    const id = novoId();
    banco
      .prepare(
        `INSERT INTO rotinas (id, ambiente_id, bot_id, template_id, titulo, descricao, prioridade, frequencia, hora, minuto, dia_da_semana, fuso, ligada, proximo_disparo, criada_em, atualizada_em)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, NULL, ?, ?)`,
      )
      .run(
        id,
        entrada.ambienteId,
        entrada.botId,
        entrada.templateId,
        entrada.titulo,
        entrada.descricao,
        entrada.prioridade,
        entrada.frequencia,
        entrada.hora,
        entrada.minuto,
        entrada.diaDaSemana,
        fuso,
        agora,
        agora,
      );
    return { ok: true, rotina: obterRotina(banco, id)! };
  });
}

/** Só a escolha explícita do Agendador com repasse liga a rotina à equipe. */
function planoDaAgenda(banco: Banco, r: Rotina) {
  const perfil = obterBot(banco, r.botId)?.especialidade;
  if (perfil?.funcao !== 'agenda') return null;
  const texto = [r.titulo, r.descricao].filter(Boolean).join('\n\n');
  if (!perfil.proxima || r.templateId || texto.length > LIMITES.pedidoDoCanal) return false;
  const plano = delegarPorFuncao(banco, r.ambienteId, r.botId);
  return 'erro' in plano ? false : { texto, ordem: plano.ordem };
}

const CAMPOS_DO_HORARIO = ['frequencia', 'hora', 'minuto', 'diaDaSemana', 'fuso', 'ligada'] as const;

/**
 * Edita a rotina, ligar e desligar inclusive. O horário que resulta da edição tem de fechar, como
 * na criação. Mudou o horário, ou ligou: o próximo disparo é calculado de novo, a partir de agora.
 * Desligou: a rotina fica sem próximo disparo.
 */
export function editarRotina(banco: Banco, id: string, edicao: RotinaEdicao, agora = Date.now()): ResultadoDeRotina {
  return emTransacao(banco, () => {
    const atual = obterRotina(banco, id);
    if (!atual) return recusa('nao_encontrado');
    // O fuso só se confere com a rotina achada, e grava-se o nome como o `Intl` o escreve.
    const fuso = edicao.fuso === undefined ? atual.fuso : fusoCanonico(edicao.fuso);
    if (fuso === null) return recusa('dados_invalidos');
    const nova: Rotina = {
      ...atual,
      ambienteId: edicao.ambienteId ?? atual.ambienteId,
      botId: edicao.botId ?? atual.botId,
      templateId: edicao.templateId === undefined ? atual.templateId : edicao.templateId,
      titulo: edicao.titulo ?? atual.titulo,
      descricao: edicao.descricao ?? atual.descricao,
      prioridade: edicao.prioridade ?? atual.prioridade,
      frequencia: edicao.frequencia ?? atual.frequencia,
      hora: edicao.hora ?? atual.hora,
      minuto: edicao.minuto ?? atual.minuto,
      diaDaSemana: edicao.diaDaSemana === undefined ? atual.diaDaSemana : edicao.diaDaSemana,
      fuso,
      ligada: edicao.ligada ?? atual.ligada,
    };
    if (!horarioCompleto(nova)) return recusa('dados_invalidos');
    if (nova.ambienteId !== atual.ambienteId && !existe(banco, 'ambientes', nova.ambienteId)) return recusa('dados_invalidos');
    if (nova.botId !== atual.botId && !existe(banco, 'bots', nova.botId)) return recusa('dados_invalidos');
    if (nova.templateId !== null && nova.templateId !== atual.templateId && !existe(banco, 'templates', nova.templateId)) {
      return recusa('dados_invalidos');
    }

    const plano = nova.ligada ? planoDaAgenda(banco, nova) : null;
    if (plano === false) return recusa('delegacao_indisponivel');
    const ordem = plano ? JSON.stringify(plano.ordem) : null;
    if (nova.ligada && atual.ligada && banco.prepare('SELECT ordem_canal FROM rotinas WHERE id = ?').get(id)?.ordem_canal !== ordem) {
      return recusa('delegacao_indisponivel');
    }
    const horarioMudou = CAMPOS_DO_HORARIO.some((campo) => nova[campo] !== atual[campo]);
    let proximo = atual.proximoDisparo;
    if (!nova.ligada) proximo = null;
    else if (horarioMudou || proximo === null) proximo = proximoDisparo(nova, agora);
    // Uma frequência que este servidor não calcula não liga: a rotina ficaria ligada sem nunca disparar.
    if (nova.ligada && proximo === null) return recusa('dados_invalidos');
    banco.prepare('UPDATE rotinas SET ordem_canal = ? WHERE id = ?').run(ordem, id);

    banco
      .prepare(
        `UPDATE rotinas SET ambiente_id = ?, bot_id = ?, template_id = ?, titulo = ?, descricao = ?, prioridade = ?, frequencia = ?, hora = ?,
         minuto = ?, dia_da_semana = ?, fuso = ?, ligada = ?, proximo_disparo = ?, atualizada_em = MAX(atualizada_em + 1, ?) WHERE id = ?`,
      )
      .run(
        nova.ambienteId,
        nova.botId,
        nova.templateId,
        nova.titulo,
        nova.descricao,
        nova.prioridade,
        nova.frequencia,
        nova.hora,
        nova.minuto,
        nova.diaDaSemana,
        nova.fuso,
        nova.ligada ? 1 : 0,
        proximo,
        agora,
        id,
      );
    return { ok: true, rotina: obterRotina(banco, id)! };
  });
}

/** Apaga a rotina e o histórico dela. As tarefas que ela criou ficam, sem a referência. */
export function apagarRotina(banco: Banco, id: string): boolean {
  return banco.prepare('DELETE FROM rotinas WHERE id = ?').run(id).changes > 0;
}

/** Desliga todas as rotinas. É o que a restauração roda no banco extraído, antes de ele ir para o lugar. */
export function desligarTodas(banco: Banco, agora = Date.now()): number {
  return Number(banco.prepare('UPDATE rotinas SET ligada = 0, proximo_disparo = NULL, atualizada_em = MAX(atualizada_em + 1, ?) WHERE ligada = 1').run(agora).changes);
}

/** As execuções de uma rotina, da mais nova para a mais antiga. */
export function listarExecucoes(banco: Banco, rotinaId: string): ExecucaoDeRotina[] {
  const linhas = banco
    .prepare(
      'SELECT id, rotina_id, momento, origem, resultado, causa, tarefa_id, criada_em FROM rotina_execucoes WHERE rotina_id = ? ORDER BY criada_em DESC, id DESC LIMIT ?',
    )
    .all(rotinaId, LIMITES.execucoesPorRotina) as unknown as LinhaExecucao[];
  return linhas.map(execucaoDeLinha);
}

function registrarExecucao(
  banco: Banco,
  dados: { rotinaId: string; momento: number; origem: string; resultado: string; causa: string | null; tarefaId: string | null },
  agora: number,
): ExecucaoDeRotina {
  const id = novoId();
  banco
    .prepare('INSERT INTO rotina_execucoes (id, rotina_id, momento, origem, resultado, causa, tarefa_id, criada_em) VALUES (?, ?, ?, ?, ?, ?, ?, ?)')
    .run(id, dados.rotinaId, dados.momento, dados.origem, dados.resultado, dados.causa, dados.tarefaId, agora);
  // O histórico guarda as últimas: as mais antigas saem na mesma gravação.
  banco
    .prepare(
      `DELETE FROM rotina_execucoes WHERE rotina_id = ? AND id NOT IN (
         SELECT id FROM rotina_execucoes WHERE rotina_id = ? ORDER BY criada_em DESC, id DESC LIMIT ?)`,
    )
    .run(dados.rotinaId, dados.rotinaId, LIMITES.execucoesPorRotina);
  return { id, ...dados, criadaEm: agora };
}

/** O que um disparo deixou: o registro, a tarefa que nasceu, se nasceu, e a rotina como ficou. */
export interface Disparo {
  execucao: ExecucaoDeRotina;
  tarefa: TarefaInterna | null;
  rotina: Rotina;
}

/**
 * Um disparo: cria a tarefa da rotina em Pronta, com a passagem que a pôs lá, ou registra por que
 * não criou. `horario` é o disparo da agenda, no horário `momento`, e leva o próximo horário para
 * depois de `agora`; `agora` é o "rodar agora" da pessoa, que não mexe no próximo horário e vale
 * também com a rotina desligada. `null` se a rotina não existe mais.
 */
export function dispararRotina(banco: Banco, rotinaId: string, origem: 'horario' | 'agora', momento: number, agora = Date.now()): Disparo | null {
  return emTransacao(banco, () => {
    const rotina = obterRotina(banco, rotinaId);
    if (!rotina) return null;

    let causa: string | null = null;
    const viva = banco
      .prepare(`SELECT 1 FROM tarefas t WHERE t.rotina_id = ? AND (
        (t.arquivada_em IS NULL AND t.coluna IN ('pronta', 'rodando', 'revisao'))
        OR EXISTS (SELECT 1 FROM pedidos_canal p WHERE p.aguarda = t.id AND p.parado = 0 AND t.coluna = 'concluida')
      ) LIMIT 1`)
      .get(rotina.id);
    if (viva !== undefined) causa = CAUSAS_DE_PULO.anteriorViva;
    else {
      const { total } = banco
        .prepare('SELECT COUNT(*) AS total FROM tarefas WHERE ambiente_id = ? AND arquivada_em IS NULL')
        .get(rotina.ambienteId) as { total: number };
      if (total >= LIMITES.tarefasAtivasPorAmbiente) causa = CAUSAS_DE_PULO.limiteDeTarefas;
    }

    const plano = planoDaAgenda(banco, rotina);
    const autorizada = banco.prepare('SELECT ordem_canal FROM rotinas WHERE id = ?').get(rotina.id)?.ordem_canal;
    if (!causa && (plano === false || (rotina.ligada && autorizada !== (plano ? JSON.stringify(plano.ordem) : null)))) {
      causa = CAUSAS_DE_PULO.delegacaoIndisponivel;
    }
    if (!causa && plano && canalCheio(banco, rotina.ambienteId)) causa = CAUSAS_DE_PULO.limiteDePedidos;
    let tarefa: TarefaInterna | null = null;
    if (causa === null) {
      const id = novoId();
      banco
        .prepare(
          `INSERT INTO tarefas (id, ambiente_id, bot_id, template_id, titulo, descricao, prioridade, coluna, pronta_em, rotina_id, criada_em, atualizada_em)
           VALUES (?, ?, ?, ?, ?, ?, ?, 'pronta', ?, ?, ?, ?)`,
        )
        .run(id, rotina.ambienteId, rotina.botId, rotina.templateId, rotina.titulo, rotina.descricao, rotina.prioridade, agora, rotina.id, agora, agora);
      registrarPassagem(banco, { tarefaId: id, de: null, para: 'pronta', causa: CAUSAS.rotina }, agora);
      if (plano) vincularRotinaAoCanal(banco, rotina.ambienteId, plano.ordem, plano.texto, id, agora);
      tarefa = obterTarefa(banco, id);
    }

    const execucao = registrarExecucao(
      banco,
      {
        rotinaId: rotina.id,
        momento,
        origem: origem === 'agora' ? ORIGENS_DE_EXECUCAO.agora : ORIGENS_DE_EXECUCAO.horario,
        resultado: tarefa ? RESULTADOS_DE_EXECUCAO.criada : RESULTADOS_DE_EXECUCAO.pulada,
        causa,
        tarefaId: tarefa?.id ?? null,
      },
      agora,
    );
    // O desktop usa a versão para renovar o histórico aberto, inclusive com dois disparos no mesmo ms.
    if (origem === 'horario') avancar(banco, rotina, agora);
    else banco.prepare('UPDATE rotinas SET atualizada_em = MAX(atualizada_em + 1, ?) WHERE id = ?').run(agora, rotina.id);
    return { execucao, tarefa, rotina: obterRotina(banco, rotina.id)! };
  });
}

/** Leva o próximo horário da rotina ligada para depois de `agora`, sem disparar o que ficou para trás. */
function avancar(banco: Banco, rotina: Rotina, agora: number): void {
  if (!rotina.ligada) return;
  const proximo = proximoDisparo(rotina satisfies Horario, agora);
  // Sem próximo horário, a rotina não fica ligada: o `CHECK` da tabela não deixaria, e ela nunca dispararia.
  if (proximo === null) banco.prepare('UPDATE rotinas SET ligada = 0, proximo_disparo = NULL, atualizada_em = MAX(atualizada_em + 1, ?) WHERE id = ?').run(agora, rotina.id);
  else banco.prepare('UPDATE rotinas SET proximo_disparo = ?, atualizada_em = MAX(atualizada_em + 1, ?) WHERE id = ?').run(proximo, agora, rotina.id);
}

/**
 * O horário da rotina passou sem disparo: o servidor estava fora, ou o relógio pulou. Fica no
 * histórico como `perdida`, nada roda, e o próximo horário vai para depois de `agora`.
 */
export function registrarPerdida(banco: Banco, rotinaId: string, agora = Date.now()): Rotina | null {
  return emTransacao(banco, () => {
    const rotina = obterRotina(banco, rotinaId);
    if (!rotina || !rotina.ligada || rotina.proximoDisparo === null) return null;
    registrarExecucao(
      banco,
      {
        rotinaId: rotina.id,
        momento: rotina.proximoDisparo,
        origem: ORIGENS_DE_EXECUCAO.horario,
        resultado: RESULTADOS_DE_EXECUCAO.perdida,
        causa: null,
        tarefaId: null,
      },
      agora,
    );
    avancar(banco, rotina, agora);
    return obterRotina(banco, rotina.id);
  });
}

/** O horário que um relógio de volta ao passado deixou longe demais: a rotina mais espaçada dispara uma vez por semana. */
export const HORIZONTE_MS = 8 * 24 * 60 * 60_000;

/**
 * Calcula de novo, sem registro, o próximo horário da rotina ligada que ficou além do horizonte:
 * o relógio do sistema voltou. Sem isso, ela esperaria o tempo que o relógio voltou.
 */
export function recalcularDistantes(banco: Banco, agora = Date.now()): Rotina[] {
  const linhas = banco
    .prepare(`SELECT ${COLUNAS} FROM rotinas WHERE ligada = 1 AND proximo_disparo > ?`)
    .all(agora + HORIZONTE_MS) as unknown as LinhaRotina[];
  const recalculadas: Rotina[] = [];
  for (const rotina of linhas.map(deLinha)) {
    emTransacao(banco, () => avancar(banco, rotina, agora));
    const depois = obterRotina(banco, rotina.id);
    if (depois) recalculadas.push(depois);
  }
  return recalculadas;
}

/** As rotinas ligadas cujo horário chegou, da que venceu primeiro em diante. */
export function rotinasVencidas(banco: Banco, agora: number): Rotina[] {
  const linhas = banco
    .prepare(`SELECT ${COLUNAS} FROM rotinas WHERE ligada = 1 AND proximo_disparo <= ? ORDER BY proximo_disparo, id`)
    .all(agora) as unknown as LinhaRotina[];
  return linhas.map(deLinha);
}

/** O horário mais próximo entre as rotinas ligadas; `null` sem nenhuma ligada. */
export function proximoHorarioDaAgenda(banco: Banco): number | null {
  const { proximo } = banco.prepare('SELECT MIN(proximo_disparo) AS proximo FROM rotinas WHERE ligada = 1').get() as { proximo: number | null };
  return proximo;
}
