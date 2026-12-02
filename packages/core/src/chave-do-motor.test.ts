import { describe, expect, it } from 'vitest';
import tabela from '../casos/chave-do-motor.json';
import { EsquemaChaveDoMotor, LIMITES } from './index';

/**
 * A tabela da chave de API contra o esquema do contrato. O app de desktop escreve a mesma regra à mão
 * (`apps/desktop/crates/cliente/src/chave_do_motor.rs`) e testa contra esta mesma tabela: um caso
 * que passe aqui e falhe lá é a regra que divergiu.
 */

type Parte = string | { repete: string; vezes: number };
type Texto = string | Parte[];

function montar(texto: Texto): string {
  if (typeof texto === 'string') return texto;
  return texto.map((parte) => (typeof parte === 'string' ? parte : parte.repete.repeat(parte.vezes))).join('');
}

describe('chave de API do motor', () => {
  it('a tabela tem casos aceitos e recusados, dos dois lados de cada limite', () => {
    const aceitos = tabela.casos.filter((caso) => 'chave' in caso).map((caso) => montar((caso as { chave: Texto }).chave));
    const recusados = tabela.casos.filter((caso) => 'recusada' in caso);
    expect(aceitos.length).toBeGreaterThanOrEqual(10);
    expect(recusados.length).toBeGreaterThanOrEqual(20);
    expect(aceitos.map((chave) => chave.length)).toEqual(expect.arrayContaining([8, LIMITES.chaveDeApi]));
  });

  it.each(tabela.casos.map((caso) => [caso.caso, caso] as const))('%s', (_nome, caso) => {
    const lido = EsquemaChaveDoMotor.safeParse({ chave: montar(caso.entrada as Texto) });
    const esperado = caso as { chave?: Texto; recusada?: boolean };
    // Cada caso diz uma coisa só: a chave que vai ao servidor, ou a recusa.
    expect(esperado.chave === undefined).toBe(esperado.recusada === true);
    if (esperado.chave === undefined) {
      expect(lido.success).toBe(false);
    } else {
      expect(lido.success && lido.data.chave).toBe(montar(esperado.chave));
    }
  });
});
