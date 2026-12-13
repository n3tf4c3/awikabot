import { describe, expect, it } from 'vitest';
import {
  EsquemaConfiguracaoDoCanal, EsquemaDelegacao, EsquemaEnvioAoCanal, EsquemaSugestaoDoCanal, EsquemaParadaDoCanal, LIMITES,
} from './index';

const ids = Array.from({ length: LIMITES.membrosDoCanal + 1 }, (_, i) => i.toString().padStart(16, '0'));
const membros = ids.slice(0, LIMITES.membrosDoCanal);
const ordem = membros.slice(0, LIMITES.etapasDoCanal);
const pedido = { chave: 'ensaio-01', texto: '  Rever a nota. ', ordem };

describe('o contrato de canais', () => {
  it('a prévia pede apenas o id ou a função e o envio pode vincular a função escolhida', () => {
    const inicio = ids[0];
    const funcao = 'revisao';
    expect(EsquemaDelegacao.parse({ inicio })).toEqual({ inicio });
    expect(EsquemaDelegacao.parse({ funcao })).toEqual({ funcao });
    for (const entrada of [{}, { inicio, funcao }, { funcao: 'outra' }, { funcao, texto: 'pessoal' }]) {
      expect(EsquemaDelegacao.safeParse(entrada).success).toBe(false);
    }
    expect(EsquemaEnvioAoCanal.parse({ ...pedido, funcaoInicial: funcao }).funcaoInicial).toBe(funcao);
    expect(EsquemaEnvioAoCanal.safeParse({ ...pedido, funcaoInicial: '' }).success).toBe(false);
  });

  it('aceita o limite de membros, com ou sem líder, e recusa um líder de fora', () => {
    for (const liderId of [null, membros.at(-1)]) expect(EsquemaConfiguracaoDoCanal.safeParse({ membros, liderId }).success).toBe(true);
    for (const equipe of [[], ids, [ids[0], ids[0]]]) {
      expect(EsquemaConfiguracaoDoCanal.safeParse({ membros: equipe, liderId: null }).success).toBe(false);
    }
    expect(EsquemaConfiguracaoDoCanal.safeParse({ membros, liderId: ids.at(-1) }).success).toBe(false);
  });

  it('normaliza o pedido e rejeita chave ausente, texto vazio, excesso e campos de autorização', () => {
    expect(EsquemaEnvioAoCanal.parse(pedido)).toEqual({ ...pedido, texto: 'Rever a nota.' });
    const texto = 'x'.repeat(LIMITES.pedidoDoCanal);
    expect(EsquemaEnvioAoCanal.safeParse({ ...pedido, texto }).success).toBe(true);
    for (const alteracao of [{ chave: undefined }, { chave: '/' }, { texto: ' ' }, { texto: texto + 'x' }, { aprovar: true }]) {
      expect(EsquemaEnvioAoCanal.safeParse({ ...pedido, ...alteracao }).success).toBe(false);
    }
  });

  it('a sugestão e o envio têm o mesmo teto e não permitem ciclos', () => {
    for (const lista of [ordem, [ids[0]], [], ids.slice(0, LIMITES.etapasDoCanal + 1), [ids[0], ids[1], ids[0]], ['invalido']]) {
      const aceita = lista === ordem || (lista.length === 1 && lista[0] === ids[0]);
      expect(EsquemaSugestaoDoCanal.safeParse({ ordem: lista }).success).toBe(aceita);
      expect(EsquemaEnvioAoCanal.safeParse({ ...pedido, ordem: lista }).success).toBe(aceita);
    }
  });

  it('a parada identifica pedido, etapa e tentativa, inclusive uma etapa ainda na fila', () => {
    const etapa = { pedidoId: ids[0], tarefaId: ids[1] };
    expect(EsquemaParadaDoCanal.safeParse(etapa).success).toBe(false);
    for (const tentativa of [0, 1]) expect(EsquemaParadaDoCanal.safeParse({ ...etapa, tentativa }).success).toBe(true);
    expect(EsquemaParadaDoCanal.safeParse({ ...etapa, tentativa: -1 }).success).toBe(false);
  });
});
