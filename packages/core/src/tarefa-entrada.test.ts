import { describe, expect, it } from 'vitest';
import tabela from '../casos/tarefa-entrada.json';
import { EsquemaTarefaEntrada, LIMITES, PRIORIDADE_PADRAO } from './index';

/**
 * A tabela do formulário de tarefa contra o esquema do contrato. O app de desktop escreve a mesma
 * regra à mão (`apps/desktop/crates/cliente/src/formulario_tarefa.rs`) e testa contra esta mesma
 * tabela: um caso que passe aqui e falhe lá é a regra que divergiu.
 */

type Parte = string | { repete: string; vezes: number };
type Texto = string | Parte[];

/** Os campos que um caso pode trazer, no formulário e na entrada esperada. Ausente vale o padrão. */
interface Campos {
  titulo?: Texto;
  descricao?: Texto;
  botId?: string;
  templateId?: string | null;
  prioridade?: number;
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

/** O tamanho como o esquema conta: em caracteres Unicode. */
function caracteres(texto: string): number {
  return [...texto].length;
}

const padroes = tabela.padroes;
const casos = tabela.casos as Caso[];

/** O caso por extenso: o que falta nele é o do formulário como abre. */
function porExtenso(campos: Campos) {
  return {
    botId: campos.botId ?? padroes.botId,
    templateId: campos.templateId === undefined ? padroes.templateId : campos.templateId,
    titulo: montar(campos.titulo ?? ''),
    descricao: montar(campos.descricao ?? ''),
    prioridade: campos.prioridade ?? padroes.prioridade,
  };
}

describe('formulário de tarefa', () => {
  it('o formulário como abre é o padrão do esquema', () => {
    expect(padroes.prioridade).toBe(PRIORIDADE_PADRAO);
    expect(padroes.templateId).toBeNull();
    const lido = EsquemaTarefaEntrada.parse({ botId: padroes.botId, titulo: 'Fazer o site' });
    expect(lido).toEqual(porExtenso({ titulo: 'Fazer o site' }));
  });

  it('a tabela tem casos aceitos e recusados, dos dois lados de cada limite', () => {
    const aceitos = casos.filter((caso) => caso.entrada !== undefined).map((caso) => porExtenso(caso.entrada as Campos));
    const recusados = casos.filter((caso) => caso.erros !== undefined);
    expect(aceitos.length).toBeGreaterThanOrEqual(40);
    expect(recusados.length).toBeGreaterThanOrEqual(35);
    expect(aceitos.map((entrada) => caracteres(entrada.titulo))).toEqual(expect.arrayContaining([1, LIMITES.tituloTarefa]));
    expect(aceitos.map((entrada) => caracteres(entrada.descricao))).toEqual(expect.arrayContaining([0, LIMITES.descricaoTarefa]));
    expect(aceitos.map((entrada) => entrada.prioridade)).toEqual(expect.arrayContaining([0, LIMITES.prioridadeMaxima]));
    const digitados = recusados.map((caso) => porExtenso(caso));
    expect(digitados.map((campos) => caracteres(campos.titulo))).toContain(LIMITES.tituloTarefa + 1);
    expect(digitados.map((campos) => caracteres(campos.descricao))).toContain(LIMITES.descricaoTarefa + 1);
    expect(digitados.map((campos) => campos.prioridade)).toEqual(expect.arrayContaining([-1, LIMITES.prioridadeMaxima + 1]));
    // Cada campo aparece sozinho na lista de erros de algum caso.
    for (const campo of ['botId', 'descricao', 'prioridade', 'templateId', 'titulo']) {
      expect(recusados.some((caso) => caso.erros?.length === 1 && caso.erros[0] === campo)).toBe(true);
    }
  });

  it('os nomes dos casos não se repetem', () => {
    const nomes = casos.map((caso) => caso.caso);
    expect(new Set(nomes).size).toBe(nomes.length);
  });

  it.each(casos.map((caso) => [caso.caso, caso] as const))('%s', (_nome, caso) => {
    const lido = EsquemaTarefaEntrada.safeParse(porExtenso(caso));
    // Cada caso diz uma coisa só: a entrada que vai ao servidor, ou os campos com erro.
    expect(caso.entrada === undefined).toBe(caso.erros !== undefined);
    if (caso.entrada !== undefined) {
      expect(lido.success && lido.data).toEqual(porExtenso(caso.entrada));
    } else {
      expect(caso.erros?.length).toBeGreaterThan(0);
      const comErro = lido.success ? [] : [...new Set(lido.error.issues.map((problema) => String(problema.path[0])))].sort();
      expect(comErro).toEqual(caso.erros);
    }
  });

  // O formulário escolhe a prioridade numa lista de inteiros e nunca produz estes valores: por isso
  // ficam fora da tabela, que o app de desktop lê com um campo inteiro.
  it.each([0.5, 1.5, 2.999, Number.NaN, Number.POSITIVE_INFINITY, '1', null])('prioridade que não é um inteiro: %s', (prioridade) => {
    const lido = EsquemaTarefaEntrada.safeParse({ ...porExtenso({ titulo: 'Fazer o site' }), prioridade });
    expect(lido.success).toBe(false);
    expect(lido.success ? [] : lido.error.issues.map((problema) => problema.path[0])).toEqual(['prioridade']);
  });
});
