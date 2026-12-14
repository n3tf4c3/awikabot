import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { MOTOR_PADRAO, type AcessoDoMotor } from '@awikabot/core';
import { MOTOR_ANTIGRAVITY, MOTOR_CODEX } from './catalogo';
import type { MotorReal } from './env';
import { perfilDoMotor, planoDeManutencao, raizDaAssinatura, type Isolamento } from './isolamento';
import { Consulta, INTERVALO_CODEX } from './manter-assinatura';
import type { Motor, PedidoMotor, ResultadoMotor, TurnoEmCurso } from './motor';

type Estado = AcessoDoMotor['estadoLogin'];
type Registro = {
  versao: string;
  consulta: Consulta;
  evidencia?: 'usado' | 'recusado';
  proxima: number;
};
const minuto = 60_000;
const intervalo = { [MOTOR_PADRAO]: 2 * minuto, [MOTOR_CODEX]: INTERVALO_CODEX, [MOTOR_ANTIGRAVITY]: 10 * minuto };

function conhecido(motor: string): motor is MotorReal {
  return Object.hasOwn(intervalo, motor);
}

function falhar(pedido: PedidoMotor, recusado: boolean): ResultadoMotor {
  const texto = recusado
    ? 'O motor não reconheceu o login salvo. Confira a assinatura no servidor. Não envie códigos pelo chat.'
    : 'Não foi possível conferir a assinatura no servidor. Confira a rede e o perfil do motor e tente novamente em um minuto.';
  pedido.aoTexto(texto);
  return { estado: 'falhou', texto, sessao: pedido.sessao,
    ...(recusado && pedido.motor === MOTOR_PADRAO && { falha: 'login_claude' as const }) };
}

/** Uma instância por servidor. Compartilha a consulta, nunca o pedido do bot.
 * A manutenção só começa no primeiro uso após o intervalo, com o motor ocioso. */
export class Assinaturas {
  private readonly registros = new Map<MotorReal, Registro>();
  private readonly consultas = new Map<MotorReal, Promise<Registro>>();
  private readonly ativos = new Map<MotorReal, number>();

  private readonly versao: (motor: MotorReal) => string | undefined;
  private readonly consultar: (motor: MotorReal) => Promise<Consulta>;
  private readonly agora: () => number;

  constructor(versao: Assinaturas['versao'], consultar: Assinaturas['consultar'], agora: () => number = Date.now) {
    this.versao = versao;
    this.consultar = consultar;
    this.agora = agora;
  }

  estado(motor: string): Estado {
    if (!conhecido(motor)) return;
    if (this.consultas.has(motor)) return 'verificando';
    const registro = this.registros.get(motor);
    try {
      if (!registro || registro.versao !== this.versao(motor)) return;
    } catch {
      return 'indisponivel';
    }
    if (registro.consulta !== 'ok') {
      if (registro.consulta === 'expirando' && registro.evidencia === 'recusado') return 'recusado';
      return registro.consulta;
    }
    return registro.evidencia;
  }

  private async conferir(motor: MotorReal, anterior?: Registro): Promise<Registro> {
    let consulta: Consulta;
    try {
      consulta = await this.consultar(motor);
    } catch {
      consulta = 'indisponivel';
    }
    const versao = this.versao(motor);
    if (!versao) throw new Error('Perfil ausente');
    const erro = consulta === 'indisponivel' || consulta === 'recusado';
    const registro: Registro = {
      versao, consulta, proxima: this.agora() + (erro ? minuto : intervalo[motor]),
      evidencia: anterior?.versao === versao ? anterior.evidencia : undefined,
    };
    this.registros.set(motor, registro);
    return registro;
  }

  private preparar(motor: MotorReal): Promise<Registro> | undefined {
    const emCurso = this.consultas.get(motor);
    if (emCurso) return emCurso;
    const versao = this.versao(motor);
    if (!versao) return;
    const anterior = this.registros.get(motor);
    const ocupado = this.ativos.get(motor);
    if (anterior?.versao === versao && (ocupado || this.agora() < anterior.proxima)) return Promise.resolve(anterior);
    if (ocupado) throw new Error('Perfil trocado durante o uso');
    const tarefa = this.conferir(motor, anterior).finally(() => this.consultas.delete(motor));
    this.consultas.set(motor, tarefa);
    return tarefa;
  }

  proteger(executar: Motor): Motor {
    return pedido => {
      const motor = pedido.motor;
      if (!conhecido(motor) || pedido.acesso === 'chave' || Object.keys(pedido.ajusteDeAmbiente?.definir ?? {}).length) {
        return executar(pedido);
      }
      let consulta: Promise<Registro> | undefined;
      try {
        consulta = this.preparar(motor);
      } catch {
        return { fim: Promise.resolve(falhar(pedido, false)), parar: () => {} };
      }
      if (!consulta) return executar(pedido);
      const cancelamento = Promise.withResolvers<null>();
      let parado = false;
      let turno: TurnoEmCurso | undefined;
      const fim = (async (): Promise<ResultadoMotor> => {
        const registro = await Promise.race([consulta.catch(() => undefined), cancelamento.promise]);
        if (parado || registro === null) return { estado: 'parada', texto: '', sessao: pedido.sessao };
        if (!registro || registro.consulta === 'indisponivel') return falhar(pedido, false);
        if (registro.consulta === 'recusado') return falhar(pedido, true);
        this.ativos.set(motor, (this.ativos.get(motor) ?? 0) + 1);
        try {
          if (registro.versao !== this.versao(motor)) return falhar(pedido, false);
          turno = executar(pedido);
          const resultado = await turno.fim;
          if (resultado.estado === 'completa') registro.evidencia = 'usado';
          if (resultado.falha === 'login_claude' || resultado.loginRecusado) {
            registro.evidencia = 'recusado';
            registro.proxima = Math.min(registro.proxima, this.agora() + minuto);
          }
          return resultado;
        } catch {
          return falhar(pedido, false);
        } finally {
          this.ativos.set(motor, this.ativos.get(motor)! - 1);
        }
      })();
      return { fim, parar: () => {
        if (parado) return;
        parado = true;
        cancelamento.resolve(null);
        turno?.parar();
      } };
    };
  }
}

export function assinaturasIsoladas(opcoes: Isolamento, ambiente: Record<string, string>) {
  return new Assinaturas(
    motor => raizDaAssinatura(opcoes, motor) === opcoes.dados ? undefined : perfilDoMotor(opcoes, motor).versao,
    async motor => {
      const { stdout } = await promisify(execFile)('/usr/bin/podman', planoDeManutencao(opcoes, motor), {
        env: ambiente, cwd: '/', timeout: 50_000, maxBuffer: 4096, encoding: 'utf8',
      });
      return Consulta.parse(stdout.trim());
    },
  );
}
