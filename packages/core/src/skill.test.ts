import { describe, expect, it } from 'vitest';
import { confereSaida, lerSkill } from './skill';

describe('saída de uma skill', () => {
  it('mantém texto livre e só interpreta a diretiva em linha própria', () => {
    expect(lerSkill('Explique @saida sem mudar a resposta.')).toEqual({ instrucoes: 'Explique @saida sem mudar a resposta.', formatos: {} });
  });

  it('separa o prefixo da avulsa do canal e permite uma escolha na conversa', () => {
    const perfil = lerSkill('Some.\r\n@saida tarefa TOTAL-{inteiro}\r\n @saida canal SALDO-{inteiro}\n@saida conversa SIM|NAO')!;
    expect(perfil.instrucoes).toBe('Some.');
    const { tarefa, canal, conversa } = perfil.formatos;
    expect(confereSaida(tarefa!, ' TOTAL-16\n')).toBe(true);
    expect(confereSaida(canal!, 'TOTAL-16')).toBe(false);
    expect(confereSaida(canal!, 'SALDO--8')).toBe(true);
    expect(confereSaida(conversa!, 'SIM')).toBe(true);
    expect(confereSaida(conversa!, 'sim')).toBe(false);
    expect(confereSaida(conversa!, 'SIM\nNAO')).toBe(false);
    for (const valor of ['', '16', 'TOTAL-', 'TOTAL-1.6', 'TOTAL-12\nmais', 'TOTAL- 4', 'TOTAL-16.', '**TOTAL-16**']) {
      expect(confereSaida(tarefa!, valor), valor).toBe(false);
    }
  });

  it('aceita os limites e recusa declaração repetida, ambígua ou executável', () => {
    const opcoes = Array.from({ length: 12 }, (_, i) => String(i)).join('|');
    expect(lerSkill('@saida canal ' + opcoes)).not.toBeNull();
    expect(lerSkill('@saida tarefa ' + 'A'.repeat(48) + '{inteiro}')).not.toBeNull();
    for (const linha of ['@saida', '@saída tarefa A', '@saida outra A', '@saida canal a b', '@saida tarefa a\na\n@saida tarefa b',
      '@saida canal SIM|SIM', '@saida canal A||B', '@saida tarefa [0-9]+', '@saida tarefa A{inteiro}B', '@saida canal ' + opcoes + '|12',
      '@saida tarefa ' + 'A'.repeat(49) + '{inteiro}']) expect(lerSkill(linha), linha).toBeNull();
  });
});
