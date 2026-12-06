import type { Motor, PedidoMotor, ResultadoMotor, UsoDoMotor } from './motor';

/** Um turno do motor dirigido: fica em curso até o teste dizer como termina. */
export interface TurnoDirigido {
  /** O que o servidor entregou ao motor para este turno. */
  pedido: PedidoMotor;
  /** O motor escreve um trecho da resposta. */
  falar: (trecho: string) => void;
  /**
   * O turno termina. Sem `sessao`, o motor devolve a que recebeu; sem `uso`, não informa gasto
   * nenhum. `estruturada` é a resposta de um turno de decisão, como o motor a entregaria.
   */
  terminar: (fim?: { estado?: ResultadoMotor['estado']; texto?: string; sessao?: string | null; uso?: UsoDoMotor; estruturada?: unknown }) => void;
  /** O servidor pediu a parada deste turno. */
  parado: boolean;
  terminado: boolean;
}

/**
 * Motor só de teste, que o teste dirige: cada turno fala quando mandam e termina quando mandam, de
 * modo que nenhum teste espera pelo relógio. A parada termina o turno na hora, como `parada`, com o
 * texto que o motor já tinha falado e a sessão `sessaoAoParar`.
 */
export function criarMotorDirigido(opcoes: { sessaoAoParar?: string | null } = {}): { motor: Motor; turnos: TurnoDirigido[] } {
  const turnos: TurnoDirigido[] = [];
  const motor: Motor = (pedido) => {
    let resolver: (resultado: ResultadoMotor) => void = () => {};
    const fim = new Promise<ResultadoMotor>((ok) => {
      resolver = ok;
    });
    let falado = '';
    const turno: TurnoDirigido = {
      pedido,
      falar: (trecho) => {
        falado += trecho;
        pedido.aoTexto(trecho);
      },
      terminar: (como = {}) => {
        turno.terminado = true;
        resolver({
          estado: como.estado ?? 'completa',
          texto: como.texto ?? (falado === '' ? 'feito' : falado),
          sessao: como.sessao === undefined ? pedido.sessao : como.sessao,
          ...(como.uso ? { uso: como.uso } : {}),
          ...('estruturada' in como ? { estruturada: como.estruturada } : {}),
        });
      },
      parado: false,
      terminado: false,
    };
    turnos.push(turno);
    return {
      fim,
      parar: () => {
        turno.parado = true;
        turno.terminado = true;
        resolver({ estado: 'parada', texto: falado, sessao: opcoes.sessaoAoParar === undefined ? pedido.sessao : opcoes.sessaoAoParar });
      },
    };
  };
  return { motor, turnos };
}
