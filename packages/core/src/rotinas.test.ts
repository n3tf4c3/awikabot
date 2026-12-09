import { describe, expect, it } from 'vitest';
import { EsquemaEvento, EsquemaExecucaoDeRotina, EsquemaRotina, EsquemaRotinaEdicao, horarioCompleto } from './index';

const id = 'abcdefgh12345678';

const rotina = {
  id,
  ambienteId: id,
  botId: id,
  templateId: null,
  titulo: 'Conferir o site',
  descricao: '',
  prioridade: 1,
  frequencia: 'todo_dia',
  hora: 9,
  minuto: 0,
  diaDaSemana: null,
  fuso: 'America/Sao_Paulo',
  ligada: true,
  proximoDisparo: 1_796_817_600_000,
  criadaEm: 1,
  atualizadaEm: 2,
};

describe('rotinas', () => {
  it('a rotina que o servidor devolve aceita uma frequência que o cliente não conhece', () => {
    expect(EsquemaRotina.parse(rotina)).toEqual(rotina);
    expect(EsquemaRotina.parse({ ...rotina, frequencia: 'cada_quinze_dias' }).frequencia).toBe('cada_quinze_dias');
    expect(EsquemaRotina.parse({ ...rotina, ligada: false, proximoDisparo: null }).proximoDisparo).toBeNull();
  });

  it('a execução aceita um resultado, uma origem e uma causa que o cliente não conhece', () => {
    const execucao = { id, rotinaId: id, momento: 5, origem: 'gatilho', resultado: 'adiada', causa: 'fila_cheia', tarefaId: null, criadaEm: 6 };
    expect(EsquemaExecucaoDeRotina.parse(execucao)).toEqual(execucao);
    expect(EsquemaExecucaoDeRotina.safeParse({ ...execucao, resultado: 'Criada' }).success).toBe(false);
  });

  it('a edição vazia é recusada; ligar sozinho é uma edição', () => {
    expect(EsquemaRotinaEdicao.safeParse({}).success).toBe(false);
    expect(EsquemaRotinaEdicao.parse({ ligada: true })).toEqual({ ligada: true });
    expect(EsquemaRotinaEdicao.parse({ templateId: null, diaDaSemana: null })).toEqual({ templateId: null, diaDaSemana: null });
  });

  it('o horário fecha quando o dia da semana vem só, e sempre, em toda_semana', () => {
    expect(horarioCompleto({ frequencia: 'toda_semana', diaDaSemana: 0 })).toBe(true);
    expect(horarioCompleto({ frequencia: 'toda_semana', diaDaSemana: null })).toBe(false);
    expect(horarioCompleto({ frequencia: 'todo_dia', diaDaSemana: null })).toBe(true);
    expect(horarioCompleto({ frequencia: 'dias_uteis', diaDaSemana: 3 })).toBe(false);
  });

  it('os eventos da rotina são do contrato', () => {
    expect(EsquemaEvento.parse({ tipo: 'rotina_salva', rotina })).toEqual({ tipo: 'rotina_salva', rotina });
    expect(EsquemaEvento.parse({ tipo: 'rotina_apagada', rotinaId: id })).toEqual({ tipo: 'rotina_apagada', rotinaId: id });
  });
});
