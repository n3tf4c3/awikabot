import { describe, expect, it, vi } from 'vitest';
import type { PedidoMotor } from './motor';
import { criarMotorSimulado, USO_SIMULADO } from './motor-simulado';

function pedido(texto: string, aoTexto: (trecho: string) => void): PedidoMotor {
  return { motor: 'claude-code', pasta: '.', texto, instrucoes: '', modelo: null, esforco: null, sessao: null, gancho: null, aoTexto };
}

const pausa = (ms: number): Promise<'no ar'> => new Promise((ok) => setTimeout(() => ok('no ar'), ms));

describe('a fala do motor simulado', () => {
  it('sem marca, devolve o texto recebido e termina completo, com o gasto', async () => {
    const trechos: string[] = [];
    const turno = criarMotorSimulado({ atrasoMs: 1 })(pedido('olá mundo', (trecho) => trechos.push(trecho)));
    expect(await turno.fim).toMatchObject({ estado: 'completa', texto: 'Você disse: olá mundo', uso: USO_SIMULADO });
    expect(trechos.join('')).toBe('Você disse: olá mundo');
  });

  it('"!demora <fala>" diz a fala e não termina: o turno fica no ar até ser parado, e fecha como parado, com o que foi dito e sem gasto', async () => {
    const trechos: string[] = [];
    const turno = criarMotorSimulado({ atrasoMs: 1 })(pedido('!demora um instante', (trecho) => trechos.push(trecho)));
    await vi.waitFor(() => expect(trechos.join('')).toBe('um instante'));
    // Dita a fala, o turno não fecha sozinho: sem a marca, ele já teria terminado neste intervalo.
    expect(await Promise.race([turno.fim, pausa(60)])).toBe('no ar');
    turno.parar();
    const resultado = await turno.fim;
    expect(resultado).toMatchObject({ estado: 'parada', texto: 'um instante' });
    expect(resultado.uso).toBeUndefined();
  });

  it('a marca vale no começo de uma linha, como na descrição de uma tarefa, e não no meio de uma', async () => {
    const daTarefa: string[] = [];
    const tarefa = criarMotorSimulado({ atrasoMs: 1 })(pedido('Tarefa longa\n\n!demora um instante', (trecho) => daTarefa.push(trecho)));
    await vi.waitFor(() => expect(daTarefa.join('')).toBe('um instante'));
    expect(await Promise.race([tarefa.fim, pausa(60)])).toBe('no ar');
    tarefa.parar();
    expect(await tarefa.fim).toMatchObject({ estado: 'parada', texto: 'um instante' });

    const noMeio = criarMotorSimulado({ atrasoMs: 1 })(pedido('diga !demora um instante', () => {}));
    expect(await noMeio.fim).toMatchObject({ estado: 'completa', texto: 'Você disse: diga !demora um instante' });
  });
});
