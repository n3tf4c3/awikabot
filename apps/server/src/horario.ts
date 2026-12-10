// O horário de uma rotina: de uma predefinição, uma hora e um minuto num fuso da IANA, o próximo
// instante em que ela dispara. Só aritmética, com o `Intl` do processo: sem relógio, sem banco.

const MINUTO_MS = 60_000;
const HORA_MS = 60 * MINUTO_MS;
const DIA_MS = 24 * HORA_MS;

/** O que o cálculo lê de uma rotina. */
export interface Horario {
  frequencia: string;
  hora: number;
  minuto: number;
  /** De 0, domingo, a 6, sábado. Só em `toda_semana`. */
  diaDaSemana: number | null;
  fuso: string;
}

const formatadores = new Map<string, Intl.DateTimeFormat>();

function formatador(fuso: string): Intl.DateTimeFormat {
  let existente = formatadores.get(fuso);
  if (!existente) {
    existente = new Intl.DateTimeFormat('en-US', {
      timeZone: fuso,
      hourCycle: 'h23',
      year: 'numeric',
      month: 'numeric',
      day: 'numeric',
      hour: 'numeric',
      minute: 'numeric',
      second: 'numeric',
    });
    formatadores.set(fuso, existente);
  }
  return existente;
}

/**
 * O nome do fuso como o `Intl` deste processo o escreve, ou `null` se ele não o conhece. O `Intl`
 * aceita o nome sem diferença de maiúsculas, então a rota grava este nome, e não o que chegou: o
 * cache dos formatadores só vê nomes gravados, e cada grafia nova de um aparelho não o faz crescer
 * (achado 78). A conferência não passa pelo cache.
 */
export function fusoCanonico(fuso: string): string | null {
  try {
    return new Intl.DateTimeFormat('en-US', { timeZone: fuso }).resolvedOptions().timeZone;
  } catch {
    return null;
  }
}

/** Um fuso que o `Intl` deste processo conhece. */
export function fusoValido(fuso: string): boolean {
  return fusoCanonico(fuso) !== null;
}

/**
 * A hora de parede do instante no fuso, escrita como se fosse UTC: `Date.UTC` dos números que um
 * relógio na parede do lugar mostra. A diferença para o instante é o deslocamento do fuso.
 */
function paredeDe(instante: number, fuso: string): number {
  const partes: Record<string, number> = {};
  for (const parte of formatador(fuso).formatToParts(new Date(instante))) {
    if (parte.type !== 'literal') partes[parte.type] = Number(parte.value);
  }
  return Date.UTC(partes.year ?? 1970, (partes.month ?? 1) - 1, partes.day ?? 1, partes.hour ?? 0, partes.minute ?? 0, partes.second ?? 0);
}

/** O deslocamento do fuso no instante, em milissegundos: positivo a leste de Greenwich. */
function deslocamento(instante: number, fuso: string): number {
  const inteiro = Math.floor(instante / 1000) * 1000;
  return paredeDe(inteiro, fuso) - inteiro;
}

/**
 * O instante em que a parede do fuso mostra `parede`. Na hora que se repete, quando o relógio
 * volta, é a primeira das duas. Na hora que não existe, quando o relógio salta, é o instante com o
 * deslocamento de antes do salto: 02:30 num salto das 02:00 para as 03:00 vira 03:30.
 */
export function instanteDaParede(parede: number, fuso: string): number {
  const antes = parede - deslocamento(parede - DIA_MS, fuso);
  const depois = parede - deslocamento(parede + DIA_MS, fuso);
  const validos = [antes, depois].filter((instante) => paredeDe(instante, fuso) === parede);
  return validos.length > 0 ? Math.min(...validos) : antes;
}

function diaVale(horario: Horario, diaDaSemana: number): boolean {
  switch (horario.frequencia) {
    case 'todo_dia':
      return true;
    case 'dias_uteis':
      return diaDaSemana >= 1 && diaDaSemana <= 5;
    case 'toda_semana':
      return diaDaSemana === horario.diaDaSemana;
    default:
      return false;
  }
}

/**
 * O primeiro instante depois de `depois` (estritamente) em que a rotina dispara; `null` se a
 * frequência não é uma que este servidor conhece. De hora em hora, é a cada hora de verdade, no
 * minuto escolhido da parede: no dia em que o relógio volta, a hora repetida dispara duas vezes, e
 * no dia em que ele salta nenhuma hora de verdade fica sem disparo.
 */
export function proximoDisparo(horario: Horario, depois: number): number | null {
  if (horario.frequencia === 'de_hora_em_hora') {
    // Cada minuto inteiro depois de `depois`, por até duas horas: uma delas tem o minuto escolhido,
    // também nos fusos de meia hora e no dia em que o relógio muda.
    const primeiro = Math.floor(depois / MINUTO_MS) * MINUTO_MS + MINUTO_MS;
    for (let instante = primeiro; instante <= primeiro + 2 * HORA_MS; instante += MINUTO_MS) {
      if (new Date(paredeDe(instante, horario.fuso)).getUTCMinutes() === horario.minuto) return instante;
    }
    return null;
  }

  // O dia da parede em que `depois` cai, e os seguintes: a semana inteira, com folga para o salto.
  const hoje = new Date(paredeDe(depois, horario.fuso));
  for (let dias = 0; dias <= 8; dias += 1) {
    const parede = Date.UTC(hoje.getUTCFullYear(), hoje.getUTCMonth(), hoje.getUTCDate() + dias, horario.hora, horario.minuto);
    if (!diaVale(horario, new Date(parede).getUTCDay())) continue;
    const instante = instanteDaParede(parede, horario.fuso);
    if (instante > depois) return instante;
  }
  return null;
}
