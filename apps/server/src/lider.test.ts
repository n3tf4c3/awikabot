import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { LIMITES } from '@awikabot/core';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { abrirBanco } from './banco';
import { criarBot, gravarSessaoMotor, obterBot } from './bots';
import { MOTOR_ANTIGRAVITY, MOTOR_CODEX } from './catalogo';
import { EsquemaPergunta, lerResposta, type Decisor } from './decisao';
import { Esteira } from './esteira';
import { Barramento } from './eventos';
import { criarJuiz } from './juiz';
import { criarMotorDirigido } from './motor-dirigido';
import { gravarPerfil } from './profissoes';
import { GestorDeTurnos } from './turnos';

function montar(decisor?: Decisor) {
  const raiz = mkdtempSync(path.join(tmpdir(), 'awikabot-lider-'));
  onTestFinished(() => rmSync(raiz, { recursive: true, force: true }));
  const banco = abrirBanco(':memory:');
  onTestFinished(() => banco.close());
  const barramento = new Barramento();
  const dirigido = criarMotorDirigido();
  const turnos = new GestorDeTurnos({ banco, barramento, motor: dirigido.motor, limite: 1, pastaDosBots: raiz });
  onTestFinished(() => turnos.pararTodos());
  const esteira = new Esteira({
    banco, barramento, turnos, raiz, pastaDoDecisor: path.join(raiz, 'decisor'),
    criarBotRevisor: ({ bot, pasta, permitirLeitura, instrucoes }) =>
      decisor ?? criarJuiz({
        motor: dirigido.motor, motorId: bot.motor, acesso: bot.acesso, esforco: bot.esforco, modelo: bot.modelo,
        pasta, permitirLeitura, instrucoes, gancho: null,
      }),
  });
  const lider = criarBot(banco, { nome: 'Coordenação', instrucoes: 'Priorize texto curto.', modelo: null });
  const redator = criarBot(banco, { nome: 'Redação', instrucoes: 'Contexto próprio da redação.', modelo: null, motor: MOTOR_CODEX });
  const membros = [lider.id, redator.id];
  const controle = new AbortController();
  const pedir = () => esteira.sugerirEquipe(lider.id, membros, 'Prepare a nota.', controle.signal);
  return { banco, raiz, turnos, esteira, dirigido, lider, redator, membros, controle, pedir };
}

describe('sugestão do líder do canal', () => {
  it('consulta o líder em uma única vaga, sem sessão nem arquivos, e devolve a ordem sem executar', async () => {
    const { banco, raiz, turnos, dirigido, lider, redator, membros, pedir } = montar();
    gravarSessaoMotor(banco, lider.id, 'conversa-do-lider');
    const sugestao = pedir();
    expect(turnos.ativo(lider.id)).toBe(true);
    expect(turnos.tarefaAtiva(lider.id)).toBeNull();
    expect(turnos.ativo(redator.id)).toBe(false);
    await expect(pedir()).resolves.toBeNull();
    const turno = dirigido.turnos[0]!;
    expect(turno.pedido.sessao).toBeNull();
    expect(turno.pedido.pasta).toBe(path.join(raiz, 'decisor'));
    expect(turno.pedido.saida?.permitirLeitura).toBeFalsy();
    expect(turno.pedido.saida?.esquema).toMatchObject({
      properties: { resposta: { type: 'array', items: { type: 'string', enum: membros } } },
    });
    expect(turno.pedido.instrucoes).toContain(lider.instrucoes);
    expect(turno.pedido.texto).toContain('Prepare a nota.');
    expect(turno.pedido.texto).toContain(redator.nome);
    expect(turno.pedido.texto).not.toContain(redator.instrucoes);
    const ordem = [redator.id, lider.id];
    turno.terminar({ estruturada: { resposta: ordem, motivo: 'Redigir e conferir.' }, sessao: 'nova' });
    await expect(sugestao).resolves.toEqual(ordem);
    expect(turnos.ativo(lider.id)).toBe(false);
    expect(obterBot(banco, lider.id)?.sessaoMotor).toBe('conversa-do-lider');
    expect(dirigido.turnos).toHaveLength(1);
    expect(banco.prepare('SELECT COUNT(*) AS n FROM tarefas').get()).toMatchObject({ n: 0 });
    expect(banco.prepare('SELECT COUNT(*) AS n FROM mensagens').get()).toMatchObject({ n: 0 });
  });

  it('só sugere o Agendador no início de uma sequência com destinatário', async () => {
    const { banco, dirigido, lider, redator, pedir } = montar();
    gravarPerfil(banco, lider.id, { funcao: 'agenda', titulo: 'Agenda', proxima: 'redacao', skill: 'Agendar', memoria: '', versao: 0 });
    const sugerir = async (resposta: string[]) => {
      const sugestao = pedir();
      await Promise.resolve();
      dirigido.turnos.at(-1)!.terminar({ estruturada: { resposta, motivo: 'Equipe sugerida.' } });
      return sugestao;
    };
    await expect(sugerir([lider.id])).resolves.toBeNull();
    await expect(sugerir([redator.id, lider.id])).resolves.toBeNull();
    await expect(sugerir([lider.id, redator.id])).resolves.toEqual([lider.id, redator.id]);
    await expect(sugerir([redator.id])).resolves.toEqual([redator.id]);
    expect(banco.prepare('SELECT COUNT(*) AS n FROM tarefas').get()).toMatchObject({ n: 0 });
  });

  it('aceita o limite de participantes e só uma sequência finita de membros distintos', () => {
    const membros = Array.from({ length: LIMITES.membrosDoCanal }, (_, i) => String(i).padStart(16, '0'));
    const pergunta = EsquemaPergunta.parse({ tipo: 'equipe', membros, enunciado: 'Quem participa?' });
    const ler = (resposta: unknown) => lerResposta(pergunta, { resposta, motivo: 'ordem da equipe' });
    expect(ler(membros.slice(0, LIMITES.etapasDoCanal)).ok).toBe(true);
    expect(ler(membros.slice(0, 1)).ok).toBe(true);
    expect(ler(membros.slice(0, LIMITES.etapasDoCanal + 1)).ok).toBe(false);
    expect(ler([membros[0], membros[0]]).ok).toBe(false);
    expect(ler(['membroausente001']).ok).toBe(false);
    expect(ler('aprovada').ok).toBe(false);
  });

  it('sem vaga, equipe válida ou motor de decisão, deixa a escolha com a pessoa', async () => {
    const { banco, turnos, esteira, dirigido, lider, redator, membros, controle, pedir } = montar();
    const soltar = turnos.reservarVaga(() => {});
    await expect(pedir()).resolves.toBeNull();
    soltar!();
    const outro = criarBot(banco, { nome: 'Outro', instrucoes: '', modelo: null, motor: MOTOR_ANTIGRAVITY });
    await expect(esteira.sugerirEquipe(outro.id, [outro.id], 'Nota', controle.signal)).resolves.toBeNull();
    await expect(esteira.sugerirEquipe(lider.id, [redator.id], 'Nota', controle.signal)).resolves.toBeNull();
    await expect(esteira.sugerirEquipe(lider.id, [...membros, 'membroausente001'], 'Nota', controle.signal)).resolves.toBeNull();
    controle.abort();
    await expect(pedir()).resolves.toBeNull();
    expect(dirigido.turnos).toHaveLength(0);
    expect(turnos.ativo(lider.id)).toBe(false);
  });

  it('devolve a escolha à pessoa quando o líder se abstém, responde fora do esquema ou falha', async () => {
    const { lider, turnos, pedir, dirigido } = montar();
    for (const resposta of [[], ['membroausente001'], 'aprovada', null]) {
      const resultado = pedir();
      await Promise.resolve();
      const turno = dirigido.turnos.at(-1)!;
      expect(turno.terminado).toBe(false);
      if (resposta === null) turno.terminar({ estado: 'falhou' });
      else turno.terminar({ estruturada: { resposta, motivo: 'Sem equipe.' } });
      await expect(resultado).resolves.toBeNull();
      expect(turnos.ativo(lider.id)).toBe(false);
    }
  });

  it.each(['pessoa', 'aparelho', 'servidor'])('aborta por solicitação de %s e libera o líder', async (origem) => {
    const { turnos, lider, pedir, dirigido, controle } = montar();
    const resultado = pedir();
    await Promise.resolve();
    expect(dirigido.turnos).toHaveLength(1);
    if (origem === 'pessoa') expect(turnos.parar(lider.id)).toBe(true);
    else if (origem === 'aparelho') controle.abort();
    else await turnos.pararTodos();
    await expect(resultado).resolves.toBeNull();
    expect(dirigido.turnos[0]!.parado).toBe(true);
    expect(turnos.ativo(lider.id)).toBe(false);
  });

  it('não usa a resposta tardia nem devolve a vaga antes de o motor encerrar', async () => {
    vi.useFakeTimers();
    try {
      const fim = Promise.withResolvers<unknown>();
      const abortado = vi.fn();
      const { turnos, lider, membros, pedir } = montar({
        id: 'demorado', prazoMs: 10,
        decidir: (_pergunta, sinal) => {
          sinal.addEventListener('abort', abortado);
          return fim.promise;
        },
      });
      const resultado = pedir();
      await vi.advanceTimersByTimeAsync(11);
      await expect(resultado).resolves.toBeNull();
      expect(abortado).toHaveBeenCalledOnce();
      expect(turnos.ativo(lider.id)).toBe(true);
      fim.resolve({ resposta: membros, motivo: 'tarde' });
      await fim.promise;
      expect(turnos.ativo(lider.id)).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });
});
