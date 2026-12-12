import { describe, expect, it } from 'vitest';
import tabela from '../casos/template-entrada.json';
import { EsquemaTemplateEntrada, LIMITES, REVISOES_DE_TEMPLATE } from './index';

/**
 * A tabela do formulário de template contra o esquema do contrato. O app de desktop escreve a mesma
 * regra à mão (`apps/desktop/crates/cliente/src/formulario_tarefa.rs`) e testa contra esta mesma
 * tabela: um caso que passe aqui e falhe lá é a regra que divergiu.
 */

type Parte = string | { repete: string; vezes: number };
type Texto = string | Parte[];

/** Os campos que um caso pode trazer, no formulário e na entrada esperada. Ausente vale o padrão. */
interface Campos {
  nome?: Texto;
  instrucoes?: Texto;
  revisao?: string;
  revisorBotId?: string | null;
  revisorTemplateId?: string | null;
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

function caracteres(texto: string): number {
  return [...texto].length;
}

const padroes = tabela.padroes;
const casos = tabela.casos as Caso[];

/** O caso por extenso: o que falta nele é o do formulário como abre. */
function porExtenso(campos: Campos) {
  return {
    nome: montar(campos.nome ?? padroes.nome),
    instrucoes: montar(campos.instrucoes ?? padroes.instrucoes),
    revisao: campos.revisao ?? padroes.revisao,
    revisorBotId: campos.revisorBotId === undefined ? padroes.revisorBotId : campos.revisorBotId,
    revisorTemplateId: campos.revisorTemplateId === undefined ? padroes.revisorTemplateId : campos.revisorTemplateId,
  };
}

describe('formulário de template', () => {
  it('o formulário como abre é o padrão do esquema', () => {
    expect(padroes.instrucoes).toBe('');
    expect(padroes.revisao).toBe('nenhuma');
    expect(padroes.revisorBotId).toBeNull();
    expect(padroes.revisorTemplateId).toBeNull();
    expect(EsquemaTemplateEntrada.parse({ nome: padroes.nome })).toEqual(porExtenso({}));
  });

  it('a tabela cobre cada revisão, os dois lados de cada limite e cada campo sozinho com erro', () => {
    const aceitos = casos.filter((caso) => caso.entrada !== undefined).map((caso) => porExtenso(caso.entrada as Campos));
    const recusados = casos.filter((caso) => caso.erros !== undefined);
    expect(new Set(aceitos.map((entrada) => entrada.revisao))).toEqual(new Set(REVISOES_DE_TEMPLATE));
    expect(aceitos.map((entrada) => caracteres(entrada.nome))).toEqual(expect.arrayContaining([1, LIMITES.nomeTemplate]));
    expect(aceitos.map((entrada) => caracteres(entrada.instrucoes))).toEqual(expect.arrayContaining([0, LIMITES.instrucoes]));
    const digitados = recusados.map((caso) => porExtenso(caso));
    expect(digitados.map((campos) => caracteres(campos.nome))).toContain(LIMITES.nomeTemplate + 1);
    expect(digitados.map((campos) => caracteres(campos.instrucoes))).toContain(LIMITES.instrucoes + 1);
    for (const campo of ['instrucoes', 'nome', 'revisao', 'revisorBotId', 'revisorTemplateId']) {
      expect(recusados.some((caso) => caso.erros?.length === 1 && caso.erros[0] === campo), campo).toBe(true);
    }
  });

  it('os nomes dos casos não se repetem', () => {
    const nomes = casos.map((caso) => caso.caso);
    expect(new Set(nomes).size).toBe(nomes.length);
  });

  it.each(casos.map((caso) => [caso.caso, caso] as const))('%s', (_nome, caso) => {
    const lido = EsquemaTemplateEntrada.safeParse(porExtenso(caso));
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
