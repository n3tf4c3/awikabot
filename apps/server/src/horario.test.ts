// O próximo disparo de uma rotina, por tabela de casos. Os instantes estão em UTC; o comentário de
// cada caso diz a hora na parede do fuso. Em 2026, Nova York salta das 02:00 para as 03:00 em 8 de
// março (às 07:00 UTC) e volta das 02:00 para a 01:00 em 1º de novembro (às 06:00 UTC). São Paulo
// não tem horário de verão desde 2019; Kolkata é UTC+5:30. 9 de dezembro de 2026 é uma quarta.
import { describe, expect, it } from 'vitest';
import { fusoCanonico, fusoValido, instanteDaParede, proximoDisparo, type Horario } from './horario';

const em = (iso: string): number => Date.parse(iso);

interface Caso {
  caso: string;
  horario: Partial<Horario> & Pick<Horario, 'frequencia' | 'fuso'>;
  depois: string;
  esperado: string | null;
}

const CASOS: Caso[] = [
  { caso: 'todo dia, mais tarde no mesmo dia', horario: { frequencia: 'todo_dia', hora: 9, fuso: 'America/Sao_Paulo' }, depois: '2026-12-09T11:00:00Z', esperado: '2026-12-09T12:00:00Z' },
  { caso: 'todo dia, no horário exato: o seguinte', horario: { frequencia: 'todo_dia', hora: 9, fuso: 'America/Sao_Paulo' }, depois: '2026-12-09T12:00:00Z', esperado: '2026-12-10T12:00:00Z' },
  // 22:00 do dia 9 em São Paulo já é dia 10 em UTC; o disparo das 23:30 ainda é do dia 9 na parede.
  { caso: 'virada do dia: UTC já virou, a parede não', horario: { frequencia: 'todo_dia', hora: 23, minuto: 30, fuso: 'America/Sao_Paulo' }, depois: '2026-12-10T01:00:00Z', esperado: '2026-12-10T02:30:00Z' },
  // 05:00 do dia 10 em Tóquio ainda é dia 9 em UTC; o disparo das 07:00 é do dia 10 na parede.
  { caso: 'virada do dia: a parede já virou, UTC não', horario: { frequencia: 'todo_dia', hora: 7, fuso: 'Asia/Tokyo' }, depois: '2026-12-09T20:00:00Z', esperado: '2026-12-09T22:00:00Z' },
  { caso: 'virada do ano', horario: { frequencia: 'todo_dia', hora: 0, fuso: 'UTC' }, depois: '2026-12-31T23:59:00Z', esperado: '2027-01-01T00:00:00Z' },
  { caso: 'ano bissexto', horario: { frequencia: 'todo_dia', hora: 12, fuso: 'UTC' }, depois: '2028-02-28T13:00:00Z', esperado: '2028-02-29T12:00:00Z' },
  // Sábado 08:30 em Tóquio, que em UTC ainda é sexta: o próximo dia útil da parede é segunda.
  { caso: 'dias úteis: do sábado da parede para segunda', horario: { frequencia: 'dias_uteis', hora: 8, fuso: 'Asia/Tokyo' }, depois: '2026-12-11T23:30:00Z', esperado: '2026-12-13T23:00:00Z' },
  { caso: 'dias úteis: numa quarta, no mesmo dia', horario: { frequencia: 'dias_uteis', hora: 18, fuso: 'UTC' }, depois: '2026-12-09T10:00:00Z', esperado: '2026-12-09T18:00:00Z' },
  // Sexta 22:00 em São Paulo é sábado 01:00 em UTC: o disparo das 23:00 de sexta ainda vale.
  { caso: 'dias úteis: sexta na parede, sábado em UTC', horario: { frequencia: 'dias_uteis', hora: 23, fuso: 'America/Sao_Paulo' }, depois: '2026-12-12T01:00:00Z', esperado: '2026-12-12T02:00:00Z' },
  { caso: 'toda semana: a segunda seguinte', horario: { frequencia: 'toda_semana', diaDaSemana: 1, hora: 10, minuto: 15, fuso: 'Europe/Lisbon' }, depois: '2026-12-09T12:00:00Z', esperado: '2026-12-14T10:15:00Z' },
  { caso: 'toda semana: no mesmo dia, mais tarde', horario: { frequencia: 'toda_semana', diaDaSemana: 3, hora: 10, minuto: 15, fuso: 'Europe/Lisbon' }, depois: '2026-12-09T10:00:00Z', esperado: '2026-12-09T10:15:00Z' },
  { caso: 'toda semana: no mesmo dia, já passou', horario: { frequencia: 'toda_semana', diaDaSemana: 3, hora: 10, minuto: 15, fuso: 'Europe/Lisbon' }, depois: '2026-12-09T10:15:00Z', esperado: '2026-12-16T10:15:00Z' },
  // 02:30 não existe em 8 de março em Nova York: dispara às 03:30 da parede, com o deslocamento de antes.
  { caso: 'salto do horário de verão: a hora que não existe', horario: { frequencia: 'todo_dia', hora: 2, minuto: 30, fuso: 'America/New_York' }, depois: '2026-03-08T05:00:00Z', esperado: '2026-03-08T07:30:00Z' },
  { caso: 'salto do horário de verão: o dia seguinte já no deslocamento novo', horario: { frequencia: 'todo_dia', hora: 2, minuto: 30, fuso: 'America/New_York' }, depois: '2026-03-08T08:00:00Z', esperado: '2026-03-09T06:30:00Z' },
  { caso: 'salto do horário de verão: as 09:00 do dia do salto', horario: { frequencia: 'todo_dia', hora: 9, fuso: 'America/New_York' }, depois: '2026-03-07T15:00:00Z', esperado: '2026-03-08T13:00:00Z' },
  // 01:30 acontece duas vezes em 1º de novembro: dispara na primeira, e a segunda não conta.
  { caso: 'volta do horário de verão: a primeira das duas', horario: { frequencia: 'todo_dia', hora: 1, minuto: 30, fuso: 'America/New_York' }, depois: '2026-11-01T04:00:00Z', esperado: '2026-11-01T05:30:00Z' },
  { caso: 'volta do horário de verão: a segunda não dispara de novo', horario: { frequencia: 'todo_dia', hora: 1, minuto: 30, fuso: 'America/New_York' }, depois: '2026-11-01T05:30:00Z', esperado: '2026-11-02T06:30:00Z' },
  { caso: 'de hora em hora: a hora seguinte', horario: { frequencia: 'de_hora_em_hora', minuto: 15, fuso: 'UTC' }, depois: '2026-12-09T10:15:00Z', esperado: '2026-12-09T11:15:00Z' },
  { caso: 'de hora em hora: um milissegundo antes', horario: { frequencia: 'de_hora_em_hora', minuto: 15, fuso: 'UTC' }, depois: '2026-12-09T10:14:59.999Z', esperado: '2026-12-09T10:15:00Z' },
  { caso: 'de hora em hora: a hora é ignorada', horario: { frequencia: 'de_hora_em_hora', hora: 20, minuto: 15, fuso: 'UTC' }, depois: '2026-12-09T10:20:00Z', esperado: '2026-12-09T11:15:00Z' },
  // O minuto é o da parede: em Kolkata, o minuto 0 é o minuto 30 de UTC.
  { caso: 'de hora em hora: fuso de meia hora', horario: { frequencia: 'de_hora_em_hora', minuto: 0, fuso: 'Asia/Kolkata' }, depois: '2026-12-09T10:00:00Z', esperado: '2026-12-09T10:30:00Z' },
  // A 01:30 que se repete dispara de novo: é outra hora de verdade.
  { caso: 'de hora em hora: a hora repetida dispara duas vezes', horario: { frequencia: 'de_hora_em_hora', minuto: 30, fuso: 'America/New_York' }, depois: '2026-11-01T05:30:00Z', esperado: '2026-11-01T06:30:00Z' },
  // Das 01:30 EST, a hora de verdade seguinte é 03:30 EDT: nenhuma hora de verdade fica sem disparo.
  { caso: 'de hora em hora: no salto, a hora de verdade seguinte', horario: { frequencia: 'de_hora_em_hora', minuto: 30, fuso: 'America/New_York' }, depois: '2026-03-08T06:30:00Z', esperado: '2026-03-08T07:30:00Z' },
  { caso: 'frequência que este servidor não conhece', horario: { frequencia: 'cron', fuso: 'UTC' }, depois: '2026-12-09T10:00:00Z', esperado: null },
];

describe('o próximo disparo de uma rotina', () => {
  it.each(CASOS)('$caso', ({ horario, depois, esperado }) => {
    const completo: Horario = { hora: 0, minuto: 0, diaDaSemana: null, ...horario };
    const proximo = proximoDisparo(completo, em(depois));
    expect(proximo === null ? null : new Date(proximo).toISOString()).toBe(esperado === null ? null : new Date(esperado).toISOString());
  });

  it('é sempre depois do instante dado, num ano de disparos seguidos, e cada um cai no minuto da parede', () => {
    for (const fuso of ['America/Sao_Paulo', 'America/New_York', 'Asia/Kolkata', 'Australia/Lord_Howe', 'Europe/Lisbon']) {
      const horario: Horario = { frequencia: 'todo_dia', hora: 2, minuto: 15, diaDaSemana: null, fuso };
      let instante = em('2026-01-01T00:00:00Z');
      for (let dia = 0; dia < 366; dia += 1) {
        const proximo = proximoDisparo(horario, instante);
        expect(proximo, `${fuso}, depois de ${new Date(instante).toISOString()}`).not.toBeNull();
        expect(proximo!).toBeGreaterThan(instante);
        // Um disparo por dia: nunca mais de 25 horas e meia, nem menos de 22 e meia, entre dois.
        if (dia > 0) expect(Math.abs(proximo! - instante - 24 * 3_600_000)).toBeLessThanOrEqual(90 * 60_000);
        instante = proximo!;
      }
    }
  });
});

describe('a hora de parede num fuso', () => {
  it('é o instante em que o relógio do lugar mostra aquela hora', () => {
    expect(new Date(instanteDaParede(Date.UTC(2026, 11, 9, 9, 0), 'America/Sao_Paulo')).toISOString()).toBe('2026-12-09T12:00:00.000Z');
    expect(new Date(instanteDaParede(Date.UTC(2026, 6, 1, 9, 0), 'America/New_York')).toISOString()).toBe('2026-07-01T13:00:00.000Z');
  });
});

describe('o fuso de uma rotina', () => {
  it.each([
    ['America/Sao_Paulo', true],
    ['UTC', true],
    ['Asia/Kolkata', true],
    ['Marte/Olimpo', false],
    ['America/Sao_Paulo/', false],
    ['', false],
  ])('%s é conhecido: %s', (fuso, conhecido) => {
    expect(fusoValido(fuso)).toBe(conhecido);
  });

  it.each([
    ['America/Sao_Paulo', 'America/Sao_Paulo'],
    ['america/sao_paulo', 'America/Sao_Paulo'],
    ['AMERICA/SAO_PAULO', 'America/Sao_Paulo'],
    ['utc', 'UTC'],
    ['Marte/Olimpo', null],
  ])('%s se escreve %s', (fuso, nome) => {
    expect(fusoCanonico(fuso)).toBe(nome);
  });
});
