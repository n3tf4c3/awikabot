import { describe, expect, it } from 'vitest';
import tabela from '../casos/rotina-entrada.json';
import { EsquemaRotinaEntrada, FREQUENCIAS_DE_ROTINA, LIMITES, PRIORIDADE_PADRAO } from './index';

/**
 * A tabela do formulário de rotina contra o esquema do contrato. O app de desktop, quando tiver o
 * formulário, escreve a mesma regra à mão e testa contra esta mesma tabela: um caso que passe aqui e
 * falhe lá é a regra que divergiu.
 */

type Parte = string | { repete: string; vezes: number };
type Texto = string | Parte[];

/** Os campos que um caso pode trazer, no formulário e na entrada esperada. Ausente vale o padrão. */
interface Campos {
  ambienteId?: string;
  botId?: string;
  templateId?: string | null;
  titulo?: Texto;
  descricao?: Texto;
  prioridade?: number;
  frequencia?: string;
  hora?: number;
  minuto?: number;
  diaDaSemana?: number | null;
  fuso?: Texto;
}

interface Caso extends Campos {
  caso: string;
  entrada?: Campos;
  erros?: string[];
}

function montar(texto: Texto): string {
  if (typeof texto === 'string') return texto;
  return texto.map((parte) => (typeof parte === 'string' ? parte : parte.repete.repeat(parte.vezes))).join('');
}

const padroes = tabela.padroes;
const casos = tabela.casos as Caso[];

/** O caso por extenso: o que falta nele é o do formulário como abre. */
function porExtenso(campos: Campos) {
  return {
    ambienteId: campos.ambienteId ?? padroes.ambienteId,
    botId: campos.botId ?? padroes.botId,
    templateId: campos.templateId === undefined ? padroes.templateId : campos.templateId,
    titulo: montar(campos.titulo ?? padroes.titulo),
    descricao: montar(campos.descricao ?? padroes.descricao),
    prioridade: campos.prioridade ?? padroes.prioridade,
    frequencia: campos.frequencia ?? padroes.frequencia,
    hora: campos.hora ?? padroes.hora,
    minuto: campos.minuto ?? padroes.minuto,
    diaDaSemana: campos.diaDaSemana === undefined ? padroes.diaDaSemana : campos.diaDaSemana,
    fuso: montar(campos.fuso ?? padroes.fuso),
  };
}

describe('formulário de rotina', () => {
  it('o formulário como abre usa os padrões do esquema onde ele tem padrão', () => {
    expect(padroes.prioridade).toBe(PRIORIDADE_PADRAO);
    expect(padroes.templateId).toBeNull();
    expect(padroes.diaDaSemana).toBeNull();
    expect(padroes.descricao).toBe('');
  });

  it('a tabela cobre cada frequência, os dois lados de cada limite e cada campo sozinho com erro', () => {
    const aceitos = casos.filter((caso) => caso.entrada !== undefined).map((caso) => porExtenso(caso.entrada as Campos));
    const recusados = casos.filter((caso) => caso.erros !== undefined);
    expect(new Set(aceitos.map((entrada) => entrada.frequencia))).toEqual(new Set(FREQUENCIAS_DE_ROTINA));
    expect(aceitos.map((entrada) => entrada.hora)).toEqual(expect.arrayContaining([0, 23]));
    expect(aceitos.map((entrada) => entrada.minuto)).toEqual(expect.arrayContaining([0, 59]));
    expect(aceitos.map((entrada) => entrada.diaDaSemana)).toEqual(expect.arrayContaining([0, 6]));
    expect(aceitos.map((entrada) => entrada.fuso.length)).toContain(LIMITES.fuso);
    const digitados = recusados.map((caso) => porExtenso(caso));
    expect(digitados.map((campos) => campos.fuso.length)).toContain(LIMITES.fuso + 1);
    expect(digitados.map((campos) => campos.hora)).toEqual(expect.arrayContaining([-1, 24]));
    expect(digitados.map((campos) => campos.minuto)).toEqual(expect.arrayContaining([-1, 60]));
    expect(digitados.map((campos) => campos.diaDaSemana)).toEqual(expect.arrayContaining([-1, 7]));
    for (const campo of ['ambienteId', 'botId', 'descricao', 'diaDaSemana', 'frequencia', 'fuso', 'hora', 'minuto', 'prioridade', 'templateId', 'titulo']) {
      expect(recusados.some((caso) => caso.erros?.length === 1 && caso.erros[0] === campo), campo).toBe(true);
    }
  });

  it('os nomes dos casos não se repetem', () => {
    const nomes = casos.map((caso) => caso.caso);
    expect(new Set(nomes).size).toBe(nomes.length);
  });

  it.each(casos.map((caso) => [caso.caso, caso] as const))('%s', (_nome, caso) => {
    const lido = EsquemaRotinaEntrada.safeParse(porExtenso(caso));
    expect(caso.entrada === undefined).toBe(caso.erros !== undefined);
    if (caso.entrada !== undefined) {
      expect(lido.success && lido.data).toEqual(porExtenso(caso.entrada));
    } else {
      expect(caso.erros?.length).toBeGreaterThan(0);
      const comErro = lido.success ? [] : [...new Set(lido.error.issues.map((problema) => String(problema.path[0])))].sort();
      expect(comErro).toEqual(caso.erros);
    }
  });
});
