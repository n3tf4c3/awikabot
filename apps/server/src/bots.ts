import { MOTOR_PADRAO, type Bot, type Especialidade, type BotEdicao, type BotEntrada, type ModoDeAcesso, type ServicoGoogle } from '@awikabot/core';
import type { Banco } from './banco';
import { mapaServicosAtivosDosBots, servicosAtivosDoBot } from './google';
import { novoId } from './ids';

import { especialidade } from './profissoes';

interface LinhaBot {
  funcao: string | null;
  titulo: string;
  versao: number;
  proxima: string;
  id: string;
  nome: string;
  instrucoes: string;
  modelo: string | null;
  motor: string;
  esforco: string | null;
  cor: string | null;
  acesso: ModoDeAcesso | null;
  sessao_motor: string | null;
  criado_em: number;
  atualizado_em: number;
}

/** O bot como o servidor o guarda. `sessaoMotor` nunca sai pela API. */
export interface BotInterno {
  especialidade?: Especialidade;
  id: string;
  nome: string;
  instrucoes: string;
  modelo: string | null;
  /** Escolhido na criação e nunca mais mudado: a sessão que guarda a conversa é desse motor. */
  motor: string;
  esforco: string | null;
  /** `null` é a cor automática, que o app tira do id do bot. */
  cor: string | null;
  /** Como este bot roda o motor dele; `null` segue o acesso escolhido para o motor (`acessos.ts`). */
  acesso: ModoDeAcesso | null;
  sessaoMotor: string | null;
  servicosGoogle?: ServicoGoogle[];
  criadoEm: number;
  atualizadoEm: number;
}

const COLUNAS = 'id, nome, instrucoes, modelo, motor, esforco, cor, acesso, sessao_motor, criado_em, atualizado_em, p.funcao, p.titulo, p.versao, p.proxima';
const JUNCAO = 'FROM bots LEFT JOIN perfis_bot p ON p.bot_id = bots.id';

function deLinha(linha: LinhaBot, servicosGoogle?: ServicoGoogle[]): BotInterno {
  return {
    ...(linha.funcao ? { especialidade: especialidade(linha.funcao, linha.titulo, linha.proxima, linha.versao) } : {}),
    ...(servicosGoogle && servicosGoogle.length > 0 ? { servicosGoogle } : {}),
    id: linha.id,
    nome: linha.nome,
    instrucoes: linha.instrucoes,
    modelo: linha.modelo,
    motor: linha.motor,
    esforco: linha.esforco,
    cor: linha.cor,
    acesso: linha.acesso,
    sessaoMotor: linha.sessao_motor,
    criadoEm: linha.criado_em,
    atualizadoEm: linha.atualizado_em,
  };
}

/** `tarefaAtiva` é a tarefa que o bot roda, se o turno ativo dele é de uma tarefa. */
export function paraContrato(bot: BotInterno, turnoAtivo: boolean, tarefaAtiva: string | null = null): Bot {
  return {
    ...(bot.especialidade ? { especialidade: bot.especialidade } : {}),
    ...(bot.servicosGoogle && bot.servicosGoogle.length > 0 ? { servicosGoogle: bot.servicosGoogle } : {}),
    id: bot.id,
    nome: bot.nome,
    instrucoes: bot.instrucoes,
    modelo: bot.modelo,
    motor: bot.motor,
    esforco: bot.esforco,
    cor: bot.cor,
    acesso: bot.acesso,
    criadoEm: bot.criadoEm,
    atualizadoEm: bot.atualizadoEm,
    turnoAtivo,
    tarefaAtiva,
  };
}

export function listarBots(banco: Banco): BotInterno[] {
  const linhas = banco.prepare(`SELECT ${COLUNAS} ${JUNCAO} ORDER BY criado_em, id`).all() as unknown as LinhaBot[];
  const servicos = mapaServicosAtivosDosBots(banco);
  return linhas.map((linha) => deLinha(linha, servicos.get(linha.id)));
}

export function obterBot(banco: Banco, id: string): BotInterno | null {
  const linha = banco.prepare(`SELECT ${COLUNAS} ${JUNCAO} WHERE id = ?`).get(id) as unknown as LinhaBot | undefined;
  return linha ? deLinha(linha, servicosAtivosDoBot(banco, linha.id)) : null;
}

/** Sem motor, esforço, cor nem acesso, como o esquema: o motor padrão, o esforço padrão, a cor automática e o acesso do motor. */
type Opcionais = 'motor' | 'esforco' | 'cor' | 'acesso';
export type NovoBot = Omit<BotEntrada, Opcionais> & Partial<Pick<BotEntrada, Opcionais>>;

/** Quem chama confere antes que o motor e o esforço estão no catálogo, e que o acesso por chave tem chave. */
export function criarBot(banco: Banco, entrada: NovoBot, agora = Date.now()): BotInterno {
  const bot: BotInterno = {
    id: novoId(),
    nome: entrada.nome,
    instrucoes: entrada.instrucoes,
    modelo: entrada.modelo,
    motor: entrada.motor ?? MOTOR_PADRAO,
    esforco: entrada.esforco ?? null,
    cor: entrada.cor ?? null,
    acesso: entrada.acesso ?? null,
    sessaoMotor: null,
    criadoEm: agora,
    atualizadoEm: agora,
  };
  banco
    .prepare(
      'INSERT INTO bots (id, nome, instrucoes, modelo, motor, esforco, cor, acesso, criado_em, atualizado_em) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
    )
    .run(bot.id, bot.nome, bot.instrucoes, bot.modelo, bot.motor, bot.esforco, bot.cor, bot.acesso, agora, agora);
  return bot;
}

/**
 * O motor não está aqui: a edição nunca o muda. Quem chama confere o esforço contra o motor do bot
 * e o acesso contra a chave guardada, e esquece a sessão quando a troca de acesso a perde.
 */
export function editarBot(banco: Banco, id: string, edicao: BotEdicao, agora = Date.now()): BotInterno | null {
  const atual = obterBot(banco, id);
  if (!atual) return null;
  banco
    .prepare('UPDATE bots SET nome = ?, instrucoes = ?, modelo = ?, esforco = ?, cor = ?, acesso = ?, atualizado_em = ? WHERE id = ?')
    .run(
      edicao.nome ?? atual.nome,
      edicao.instrucoes ?? atual.instrucoes,
      edicao.modelo === undefined ? atual.modelo : edicao.modelo,
      edicao.esforco === undefined ? atual.esforco : edicao.esforco,
      edicao.cor === undefined ? atual.cor : edicao.cor,
      edicao.acesso === undefined ? atual.acesso : edicao.acesso,
      agora,
      id,
    );
  return obterBot(banco, id);
}

/**
 * Esquece a sessão dos bots de um motor que seguem o acesso dele: o turno seguinte de cada um
 * começa uma conversa nova com o modelo. Serve à troca de acesso do Codex, que muda a pasta onde
 * ele guarda as conversas. O bot com acesso próprio não muda de pasta com ela e fica como está.
 * As mensagens no banco ficam como estão.
 */
export function esquecerSessoesDoMotor(banco: Banco, motor: string): number {
  return Number(
    banco.prepare('UPDATE bots SET sessao_motor = NULL WHERE motor = ? AND acesso IS NULL AND sessao_motor IS NOT NULL').run(motor).changes,
  );
}

export function gravarSessaoMotor(banco: Banco, id: string, sessao: string | null): void {
  banco.prepare('UPDATE bots SET sessao_motor = ? WHERE id = ?').run(sessao, id);
}
