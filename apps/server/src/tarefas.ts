import {
  LIMITES,
  type ColunaDaTarefa,
  type MovimentoDaTarefa,
  type PassagemDaTarefa,
  type Tarefa,
  type TarefaEdicao,
  type TarefaEntrada,
} from '@awikabot/core';
import { emTransacao, type Banco } from './banco';
import { novoId } from './ids';

/**
 * As tarefas da esteira: cada uma é de um ambiente, tem um bot que a executa e, se a pessoa quiser,
 * um template que diz o papel dele. A tarefa anda por colunas, e cada passagem fica gravada. Aqui
 * estão as regras do que a pessoa faz com uma tarefa parada (criar, editar, mover e arquivar) e as
 * gravações com que o servidor começa e fecha uma tentativa. Quem escolhe a tarefa que roda é a
 * esteira (`esteira.ts`), e quem roda o turno é o gestor de turnos (`turnos.ts`).
 */

/** Como terminou a última tentativa de uma tarefa. No contrato é texto: o vocabulário cresce. */
export const DESFECHOS = {
  completa: 'completa',
  falhou: 'falhou',
  parada: 'parada',
  aprovacaoExpirada: 'aprovacao_expirada',
  interrompida: 'interrompida',
} as const;
export type Desfecho = (typeof DESFECHOS)[keyof typeof DESFECHOS];

/** Por que uma tarefa passou de uma coluna a outra. No contrato é texto, como o desfecho. */
export const CAUSAS = {
  criada: 'criada',
  pessoa: 'pessoa',
  fila: 'fila',
  turnoCompleto: 'turno_completo',
  turnoFalhou: 'turno_falhou',
  turnoParado: 'turno_parado',
  aprovacaoExpirada: 'aprovacao_expirada',
  servidorEncerrando: 'servidor_encerrando',
  partida: 'partida',
} as const;
export type Causa = (typeof CAUSAS)[keyof typeof CAUSAS];

interface LinhaTarefa {
  id: string;
  ambiente_id: string;
  bot_id: string;
  template_id: string | null;
  titulo: string;
  descricao: string;
  prioridade: number;
  coluna: ColunaDaTarefa;
  desfecho: string | null;
  tentativas: number;
  sessao_motor: string | null;
  pronta_em: number | null;
  arquivada_em: number | null;
  criada_em: number;
  atualizada_em: number;
}

/** A tarefa como o servidor a guarda. `sessaoMotor` nunca sai pela API. */
export interface TarefaInterna extends Tarefa {
  /** A conversa da tarefa com o modelo. É dela, não do bot: a sessão do bot é a da conversa dele. */
  sessaoMotor: string | null;
}

const COLUNAS =
  'id, ambiente_id, bot_id, template_id, titulo, descricao, prioridade, coluna, desfecho, tentativas, sessao_motor, pronta_em, arquivada_em, criada_em, atualizada_em';

function deLinha(linha: LinhaTarefa): TarefaInterna {
  return {
    id: linha.id,
    ambienteId: linha.ambiente_id,
    botId: linha.bot_id,
    templateId: linha.template_id,
    titulo: linha.titulo,
    descricao: linha.descricao,
    prioridade: linha.prioridade,
    coluna: linha.coluna,
    desfecho: linha.desfecho,
    tentativas: linha.tentativas,
    sessaoMotor: linha.sessao_motor,
    prontaEm: linha.pronta_em,
    arquivadaEm: linha.arquivada_em,
    criadaEm: linha.criada_em,
    atualizadaEm: linha.atualizada_em,
  };
}

/** A tarefa como sai pela API e pelos eventos: sem a sessão do motor. */
export function tarefaParaContrato(tarefa: TarefaInterna): Tarefa {
  return {
    id: tarefa.id,
    ambienteId: tarefa.ambienteId,
    botId: tarefa.botId,
    templateId: tarefa.templateId,
    titulo: tarefa.titulo,
    descricao: tarefa.descricao,
    prioridade: tarefa.prioridade,
    coluna: tarefa.coluna,
    desfecho: tarefa.desfecho,
    tentativas: tarefa.tentativas,
    prontaEm: tarefa.prontaEm,
    arquivadaEm: tarefa.arquivadaEm,
    criadaEm: tarefa.criadaEm,
    atualizadaEm: tarefa.atualizadaEm,
  };
}

/** Por que um pedido sobre uma tarefa foi recusado: é o código de erro que a API devolve. */
export type RecusaDeTarefa =
  | 'nao_encontrado'
  | 'dados_invalidos'
  | 'limite_de_tarefas'
  | 'tarefa_rodando'
  | 'tarefa_ja_rodou'
  | 'tarefa_arquivada'
  | 'movimento_invalido';

/** `mudou` é falso quando o pedido já estava atendido: não há o que gravar nem o que avisar. */
export type ResultadoDeTarefa = { ok: true; tarefa: TarefaInterna; mudou: boolean } | { ok: false; motivo: RecusaDeTarefa };

const recusa = (motivo: RecusaDeTarefa): ResultadoDeTarefa => ({ ok: false, motivo });

export function obterTarefa(banco: Banco, id: string): TarefaInterna | null {
  const linha = banco.prepare(`SELECT ${COLUNAS} FROM tarefas WHERE id = ?`).get(id) as unknown as LinhaTarefa | undefined;
  return linha ? deLinha(linha) : null;
}

/** As tarefas de um ambiente, da mais antiga para a mais nova. As arquivadas só vêm a pedido. */
export function listarTarefas(banco: Banco, ambienteId: string, opcoes: { arquivadas?: boolean } = {}): TarefaInterna[] {
  const filtro = opcoes.arquivadas ? '' : 'AND arquivada_em IS NULL';
  const linhas = banco
    .prepare(`SELECT ${COLUNAS} FROM tarefas WHERE ambiente_id = ? ${filtro} ORDER BY criada_em, id`)
    .all(ambienteId) as unknown as LinhaTarefa[];
  return linhas.map(deLinha);
}

const existe = (banco: Banco, tabela: 'ambientes' | 'bots' | 'templates', id: string): boolean =>
  banco.prepare(`SELECT 1 FROM ${tabela} WHERE id = ?`).get(id) !== undefined;

/**
 * Grava uma passagem de coluna, na ordem da tarefa. Roda dentro da transação que muda a coluna:
 * a tarefa nunca fica numa coluna sem a passagem que a levou lá.
 */
export function registrarPassagem(
  banco: Banco,
  dados: { tarefaId: string; de: ColunaDaTarefa | null; para: ColunaDaTarefa; causa: Causa; mensagemId?: string | null },
  agora = Date.now(),
): void {
  banco
    .prepare(
      `INSERT INTO tarefa_passagens (id, tarefa_id, seq, de, para, causa, mensagem_id, criada_em)
       VALUES (?, ?, (SELECT COALESCE(MAX(seq), 0) + 1 FROM tarefa_passagens WHERE tarefa_id = ?), ?, ?, ?, ?, ?)`,
    )
    .run(novoId(), dados.tarefaId, dados.tarefaId, dados.de, dados.para, dados.causa, dados.mensagemId ?? null, agora);
}

interface LinhaPassagem {
  id: string;
  tarefa_id: string;
  seq: number;
  de: ColunaDaTarefa | null;
  para: ColunaDaTarefa;
  causa: string;
  mensagem_id: string | null;
  criada_em: number;
}

/** As passagens de uma tarefa, da criação em diante. */
export function listarPassagens(banco: Banco, tarefaId: string): PassagemDaTarefa[] {
  const linhas = banco
    .prepare('SELECT id, tarefa_id, seq, de, para, causa, mensagem_id, criada_em FROM tarefa_passagens WHERE tarefa_id = ? ORDER BY seq')
    .all(tarefaId) as unknown as LinhaPassagem[];
  return linhas.map((linha) => ({
    id: linha.id,
    tarefaId: linha.tarefa_id,
    seq: linha.seq,
    de: linha.de,
    para: linha.para,
    causa: linha.causa,
    mensagemId: linha.mensagem_id,
    criadaEm: linha.criada_em,
  }));
}

/**
 * Cria a tarefa no Backlog, com a passagem da criação. O bot e o template vêm do app só como id:
 * um que não existe é dado inválido, não uma tarefa órfã. O teto conta as tarefas não arquivadas.
 */
export function criarTarefa(banco: Banco, ambienteId: string, entrada: TarefaEntrada, agora = Date.now()): ResultadoDeTarefa {
  return emTransacao(banco, () => {
    if (!existe(banco, 'ambientes', ambienteId)) return recusa('nao_encontrado');
    if (!existe(banco, 'bots', entrada.botId)) return recusa('dados_invalidos');
    if (entrada.templateId !== null && !existe(banco, 'templates', entrada.templateId)) return recusa('dados_invalidos');
    const { total } = banco
      .prepare('SELECT COUNT(*) AS total FROM tarefas WHERE ambiente_id = ? AND arquivada_em IS NULL')
      .get(ambienteId) as { total: number };
    if (total >= LIMITES.tarefasAtivasPorAmbiente) return recusa('limite_de_tarefas');

    const id = novoId();
    banco
      .prepare(
        `INSERT INTO tarefas (id, ambiente_id, bot_id, template_id, titulo, descricao, prioridade, coluna, criada_em, atualizada_em)
         VALUES (?, ?, ?, ?, ?, ?, ?, 'backlog', ?, ?)`,
      )
      .run(id, ambienteId, entrada.botId, entrada.templateId, entrada.titulo, entrada.descricao, entrada.prioridade, agora, agora);
    registrarPassagem(banco, { tarefaId: id, de: null, para: 'backlog', causa: CAUSAS.criada }, agora);
    return { ok: true, tarefa: obterTarefa(banco, id)!, mudou: true };
  });
}

/**
 * Edita a tarefa que não está rodando: o turno em curso já levou o título, a descrição e as
 * instruções. O bot só troca antes da primeira tentativa, porque a ordem das mensagens da tarefa é
 * a do bot que a executa. O ambiente não se edita: a conversa da tarefa com o modelo é da pasta dele.
 * A arquivada não se edita: saiu do quadro, e o que ela guarda é o que tinha ao sair.
 */
export function editarTarefa(banco: Banco, id: string, edicao: TarefaEdicao, agora = Date.now()): ResultadoDeTarefa {
  return emTransacao(banco, () => {
    const atual = obterTarefa(banco, id);
    if (!atual) return recusa('nao_encontrado');
    if (atual.coluna === 'rodando') return recusa('tarefa_rodando');
    if (atual.arquivadaEm !== null) return recusa('tarefa_arquivada');
    const botId = edicao.botId ?? atual.botId;
    const templateId = edicao.templateId === undefined ? atual.templateId : edicao.templateId;
    if (botId !== atual.botId && !existe(banco, 'bots', botId)) return recusa('dados_invalidos');
    if (templateId !== null && templateId !== atual.templateId && !existe(banco, 'templates', templateId)) return recusa('dados_invalidos');
    if (botId !== atual.botId && atual.tentativas > 0) return recusa('tarefa_ja_rodou');

    banco
      .prepare('UPDATE tarefas SET titulo = ?, descricao = ?, prioridade = ?, bot_id = ?, template_id = ?, atualizada_em = ? WHERE id = ?')
      .run(edicao.titulo ?? atual.titulo, edicao.descricao ?? atual.descricao, edicao.prioridade ?? atual.prioridade, botId, templateId, agora, id);
    return { ok: true, tarefa: obterTarefa(banco, id)!, mudou: true };
  });
}

/**
 * Para onde a pessoa move uma tarefa, a partir de cada coluna. `rodando`, `falhou` e `concluida`
 * nunca são destino dela: quem leva a tarefa a essas colunas é o servidor, pelo turno. De
 * `concluida` não há saída, e de `revisao`, que nada grava ainda, também não.
 */
const MOVIMENTOS_DA_PESSOA: Record<ColunaDaTarefa, readonly MovimentoDaTarefa['para'][]> = {
  backlog: ['pronta'],
  pronta: ['backlog'],
  falhou: ['pronta', 'backlog'],
  rodando: [],
  revisao: [],
  concluida: [],
};

/**
 * Move a tarefa entre o Backlog e a Pronta, ou de volta de Falhou, e grava a passagem. Mover para
 * a coluna em que ela já está não muda nada. Entrar em Pronta marca `prontaEm`, o desempate da
 * fila: quem espera há mais tempo roda antes, e a tarefa que falhou e é mandada de novo vai para o
 * fim. O desfecho da tentativa anterior fica até a seguinte começar.
 */
export function moverTarefa(banco: Banco, id: string, para: MovimentoDaTarefa['para'], agora = Date.now()): ResultadoDeTarefa {
  return emTransacao(banco, () => {
    const atual = obterTarefa(banco, id);
    if (!atual) return recusa('nao_encontrado');
    if (atual.coluna === 'rodando') return recusa('tarefa_rodando');
    // A arquivada saiu do quadro: não anda mais, nem para a coluna em que está.
    if (atual.arquivadaEm !== null) return recusa('movimento_invalido');
    if (atual.coluna === para) return { ok: true, tarefa: atual, mudou: false };
    if (!MOVIMENTOS_DA_PESSOA[atual.coluna].includes(para)) return recusa('movimento_invalido');

    banco
      .prepare('UPDATE tarefas SET coluna = ?, pronta_em = ?, atualizada_em = ? WHERE id = ?')
      .run(para, para === 'pronta' ? agora : atual.prontaEm, agora, id);
    registrarPassagem(banco, { tarefaId: id, de: atual.coluna, para, causa: CAUSAS.pessoa }, agora);
    return { ok: true, tarefa: obterTarefa(banco, id)!, mudou: true };
  });
}

/** As colunas de que a pessoa arquiva. A Pronta está na fila: sai dela antes, pelo Backlog. */
const ARQUIVAVEIS: readonly ColunaDaTarefa[] = ['backlog', 'falhou', 'concluida'];

/**
 * Arquiva a tarefa: ela sai das listas e da conta do teto, e fica no banco com o histórico. A
 * coluna não muda, então não há passagem. Tarefa não se apaga, e não há como desarquivar.
 */
export function arquivarTarefa(banco: Banco, id: string, agora = Date.now()): ResultadoDeTarefa {
  return emTransacao(banco, () => {
    const atual = obterTarefa(banco, id);
    if (!atual) return recusa('nao_encontrado');
    if (atual.coluna === 'rodando') return recusa('tarefa_rodando');
    if (atual.arquivadaEm !== null) return { ok: true, tarefa: atual, mudou: false };
    if (!ARQUIVAVEIS.includes(atual.coluna)) return recusa('movimento_invalido');

    banco.prepare('UPDATE tarefas SET arquivada_em = ?, atualizada_em = ? WHERE id = ?').run(agora, agora, id);
    return { ok: true, tarefa: obterTarefa(banco, id)!, mudou: true };
  });
}

/**
 * A fila: as tarefas em Pronta, na ordem em que a esteira as tenta. Primeiro a de maior prioridade;
 * com a mesma, a que espera há mais tempo em Pronta. A data de criação não entra: uma tarefa velha
 * do Backlog furaria a fila.
 */
export function proximasProntas(banco: Banco): TarefaInterna[] {
  const linhas = banco
    .prepare(`SELECT ${COLUNAS} FROM tarefas WHERE coluna = 'pronta' AND arquivada_em IS NULL ORDER BY prioridade DESC, pronta_em, id`)
    .all() as unknown as LinhaTarefa[];
  return linhas.map(deLinha);
}

/** Há tarefa esperando na fila. É o que a partida do servidor pergunta para saber se a esteira começa parada. */
export function haTarefaPronta(banco: Banco): boolean {
  return banco.prepare("SELECT 1 FROM tarefas WHERE coluna = 'pronta' AND arquivada_em IS NULL LIMIT 1").get() !== undefined;
}

/**
 * A tarefa sai da fila e começa uma tentativa. Roda dentro da transação que grava a pergunta e a
 * resposta em andamento, sem abrir a dela. Só vale para a tarefa que ainda está em Pronta: se outro
 * pedido a moveu ou arquivou no meio, lança, e a transação desfaz as mensagens. Os índices únicos
 * recusam aqui a segunda tarefa rodando do mesmo ambiente ou do mesmo bot.
 */
export function marcarRodando(banco: Banco, id: string, mensagemId: string, agora = Date.now()): TarefaInterna {
  const mudou = banco
    .prepare(
      `UPDATE tarefas SET coluna = 'rodando', desfecho = NULL, tentativas = tentativas + 1, atualizada_em = ?
       WHERE id = ? AND coluna = 'pronta' AND arquivada_em IS NULL`,
    )
    .run(agora, id).changes;
  if (Number(mudou) !== 1) throw new Error('tarefas: a tarefa não está mais em Pronta');
  registrarPassagem(banco, { tarefaId: id, de: 'pronta', para: 'rodando', causa: CAUSAS.fila, mensagemId }, agora);
  return obterTarefa(banco, id)!;
}

/** Como uma tentativa termina: a coluna, o desfecho, a causa da passagem e se a conversa com o modelo fica. */
export interface FimDaTentativa {
  coluna: Extract<ColunaDaTarefa, 'concluida' | 'falhou'>;
  desfecho: Desfecho;
  causa: Causa;
  /** A sessão que o motor devolveu fica na tarefa, e a tentativa seguinte retoma a conversa. */
  guardaSessao: boolean;
}

/**
 * Para onde a tarefa vai quando o turno dela termina.
 * - O servidor saindo vem antes de tudo: o turno foi parado por ele, não pela pessoa nem pelo motor.
 * - O turno que falhou não deixa sessão: a que ele devolve pode estar quebrada, e a tarefa falharia
 *   para sempre em cima dela. Vale também com o servidor saindo: o desfecho é o da saída, e a
 *   sessão do turno que falhou não fica.
 * - O pedido de aprovação que venceu sem resposta é falha, mesmo com o turno completo: o motor
 *   recebeu "negado", seguiu sem a ação e deu o trabalho por feito.
 */
export function fimDaTentativa(
  estado: 'completa' | 'parada' | 'falhou',
  contexto: { servidorSaindo: boolean; aprovacaoVencida: boolean },
): FimDaTentativa {
  if (contexto.servidorSaindo) {
    return { coluna: 'falhou', desfecho: DESFECHOS.interrompida, causa: CAUSAS.servidorEncerrando, guardaSessao: estado !== 'falhou' };
  }
  if (estado === 'falhou') return { coluna: 'falhou', desfecho: DESFECHOS.falhou, causa: CAUSAS.turnoFalhou, guardaSessao: false };
  if (estado === 'parada') return { coluna: 'falhou', desfecho: DESFECHOS.parada, causa: CAUSAS.turnoParado, guardaSessao: true };
  if (contexto.aprovacaoVencida) {
    return { coluna: 'falhou', desfecho: DESFECHOS.aprovacaoExpirada, causa: CAUSAS.aprovacaoExpirada, guardaSessao: true };
  }
  return { coluna: 'concluida', desfecho: DESFECHOS.completa, causa: CAUSAS.turnoCompleto, guardaSessao: true };
}

/**
 * Fecha a tentativa em curso: a tarefa sai de Rodando, com o desfecho, a sessão e a passagem. Roda
 * dentro da transação que fecha a resposta, sem abrir a dela. Ninguém mais tira uma tarefa de
 * Rodando; se ela não estiver lá, nada muda, e a resposta fecha do mesmo jeito.
 */
export function fecharTentativa(
  banco: Banco,
  dados: { tarefaId: string; fim: FimDaTentativa; sessao: string | null; mensagemId: string },
  agora = Date.now(),
): TarefaInterna | null {
  const mudou = banco
    .prepare("UPDATE tarefas SET coluna = ?, desfecho = ?, sessao_motor = ?, atualizada_em = ? WHERE id = ? AND coluna = 'rodando'")
    .run(dados.fim.coluna, dados.fim.desfecho, dados.fim.guardaSessao ? dados.sessao : null, agora, dados.tarefaId).changes;
  if (Number(mudou) === 1) {
    registrarPassagem(
      banco,
      { tarefaId: dados.tarefaId, de: 'rodando', para: dados.fim.coluna, causa: dados.fim.causa, mensagemId: dados.mensagemId },
      agora,
    );
  }
  return obterTarefa(banco, dados.tarefaId);
}

/**
 * Na partida do servidor: a tarefa que rodava numa queda não vai terminar. Vira falha da tentativa,
 * com a passagem ligada à resposta que ficou pela metade, e a sessão fica a de antes: o que o turno
 * cortado teria devolvido se perdeu com o processo. Nada é posto para rodar de novo.
 */
export function marcarTarefasInterrompidas(banco: Banco, agora = Date.now()): number {
  return emTransacao(banco, () => {
    const rodando = banco.prepare("SELECT id FROM tarefas WHERE coluna = 'rodando'").all() as { id: string }[];
    for (const { id } of rodando) {
      const ultima = banco.prepare('SELECT id FROM mensagens WHERE tarefa_id = ? ORDER BY seq DESC LIMIT 1').get(id) as { id: string } | undefined;
      banco.prepare("UPDATE tarefas SET coluna = 'falhou', desfecho = ?, atualizada_em = ? WHERE id = ?").run(DESFECHOS.interrompida, agora, id);
      registrarPassagem(banco, { tarefaId: id, de: 'rodando', para: 'falhou', causa: CAUSAS.partida, mensagemId: ultima?.id ?? null }, agora);
    }
    return rodando.length;
  });
}

/** O que a tentativa seguinte lê antes do texto da tarefa: a pasta do ambiente guarda o que a anterior fez. */
export const AVISO_DE_NOVA_TENTATIVA =
  'Nova tentativa desta tarefa. O que a tentativa anterior deixou na pasta de trabalho continua lá: confira antes de refazer.';

/**
 * O texto que vai ao motor numa tentativa: o título e, se houver, a descrição. `tentativas` é o
 * número de tentativas já feitas, como a tarefa está antes de esta começar. Da segunda em diante o
 * texto leva o aviso na frente, com ou sem sessão, e a descrição é a de agora, que a pessoa pode
 * ter editado em Falhou.
 */
export function textoDaTentativa(tarefa: Pick<Tarefa, 'titulo' | 'descricao' | 'tentativas'>): string {
  const pedido = tarefa.descricao.trim() === '' ? tarefa.titulo : `${tarefa.titulo}\n\n${tarefa.descricao}`;
  return tarefa.tentativas === 0 ? pedido : `${AVISO_DE_NOVA_TENTATIVA}\n\n${pedido}`;
}

/** As instruções do turno de uma tarefa: as do bot e, depois de uma linha em branco, as do template. As vazias saem. */
export function instrucoesDaTarefa(doBot: string, doTemplate: string | null): string {
  return [doBot, doTemplate ?? ''].filter((parte) => parte.trim() !== '').join('\n\n');
}

/**
 * Esquece a sessão das tarefas de um bot: a tentativa seguinte de cada uma começa uma conversa nova
 * com o modelo. Serve à troca de acesso de um bot do Codex, que muda a pasta onde ele guarda as
 * conversas. As mensagens ficam como estão.
 */
export function esquecerSessoesDasTarefas(banco: Banco, botId: string): number {
  return Number(banco.prepare('UPDATE tarefas SET sessao_motor = NULL WHERE bot_id = ? AND sessao_motor IS NOT NULL').run(botId).changes);
}

/** O mesmo, para as tarefas dos bots de um motor que seguem o acesso dele, como `esquecerSessoesDoMotor` faz com os bots. */
export function esquecerSessoesDasTarefasDoMotor(banco: Banco, motor: string): number {
  return Number(
    banco
      .prepare(
        'UPDATE tarefas SET sessao_motor = NULL WHERE sessao_motor IS NOT NULL AND bot_id IN (SELECT id FROM bots WHERE motor = ? AND acesso IS NULL)',
      )
      .run(motor).changes,
  );
}

/**
 * Há tarefa viva com este template: não arquivada e fora de Concluída. Enquanto houver, o template
 * não se apaga, porque a tentativa seguinte dela rodaria sem o papel que a pessoa escolheu. Nas
 * concluídas e nas arquivadas, apagar o template só tira a referência.
 */
export function templateEmUso(banco: Banco, templateId: string): boolean {
  return (
    banco.prepare("SELECT 1 FROM tarefas WHERE template_id = ? AND arquivada_em IS NULL AND coluna <> 'concluida' LIMIT 1").get(templateId) !==
    undefined
  );
}
