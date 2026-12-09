import type { Evento } from '@awikabot/core';
import type { Banco } from './banco';
import { tarefaParaContrato } from './tarefas';
import { dispararRotina, proximoHorarioDaAgenda, recalcularDistantes, registrarPerdida, rotinasVencidas } from './rotinas';

/**
 * A agenda das rotinas: um relógio só, até o próximo disparo de qualquer rotina ligada. Na hora,
 * cria a tarefa de cada rotina vencida em Pronta e chama a esteira, que a pega como pega qualquer
 * outra. A fila continua sem relógio (`docs/decisoes.md`): o relógio é daqui.
 */

/** O relógio da agenda. O de mentira dos testes anda só quando o teste manda. */
export interface RelogioDaAgenda {
  agora(): number;
  /** Chama `acao` depois de `ms`, e devolve como desmarcar. */
  programar(acao: () => void, ms: number): () => void;
}

export const relogioDoSistema: RelogioDaAgenda = {
  agora: () => Date.now(),
  programar: (acao, ms) => {
    const marcador = setTimeout(acao, ms);
    // A agenda não segura o processo: quem o segura é o servidor HTTP.
    marcador.unref();
    return () => clearTimeout(marcador);
  },
};

/**
 * A agenda acorda pelo menos a cada minuto, mesmo sem disparo à vista: um relógio de sistema
 * acertado depois da partida (a placa que volta de uma queda com a hora errada) é visto no minuto
 * seguinte, e não no fim de uma espera calculada com a hora velha.
 */
export const ESPERA_MAXIMA_MS = 60_000;

/**
 * O disparo que acorda atrasado mais que isto não cria tarefa: fica `perdida`, como o horário que
 * passou com o servidor fora. Só acontece com o processo suspenso ou o relógio adiantado de uma vez.
 */
export const TOLERANCIA_MS = 10 * 60_000;

export interface DependenciasDaAgenda {
  banco: Banco;
  relogio?: RelogioDaAgenda;
  publicar: (evento: Evento) => void;
  /** A esteira olha a fila: é o mesmo gatilho da tarefa que a pessoa põe em Pronta. */
  despachar: () => void;
}

export class Agenda {
  private readonly banco: Banco;
  private readonly relogio: RelogioDaAgenda;
  private readonly publicar: (evento: Evento) => void;
  private readonly despachar: () => void;
  private desmarcar: (() => void) | null = null;
  private ligada = false;

  constructor(deps: DependenciasDaAgenda) {
    this.banco = deps.banco;
    this.relogio = deps.relogio ?? relogioDoSistema;
    this.publicar = deps.publicar;
    this.despachar = deps.despachar;
  }

  /**
   * Começa a contar. O horário que passou com o servidor fora vira `perdida`, e nada roda na
   * partida: é a regra da etapa 4, de que depois de uma queda nada volta a rodar sozinho.
   */
  iniciar(): void {
    const agora = this.relogio.agora();
    for (const vencida of rotinasVencidas(this.banco, agora)) {
      const rotina = registrarPerdida(this.banco, vencida.id, agora);
      if (rotina) this.publicar({ tipo: 'rotina_salva', rotina });
    }
    this.ligada = true;
    this.programar();
  }

  /** A hora da agenda: as rotas calculam o próximo horário com ela. */
  agora(): number {
    return this.relogio.agora();
  }

  /** Uma rotina mudou: o próximo horário da agenda pode ser outro. */
  reprogramar(): void {
    if (this.ligada) this.programar();
  }

  parar(): void {
    this.ligada = false;
    this.desmarcar?.();
    this.desmarcar = null;
  }

  private programar(): void {
    this.desmarcar?.();
    this.desmarcar = null;
    const proximo = proximoHorarioDaAgenda(this.banco);
    const espera = proximo === null ? ESPERA_MAXIMA_MS : Math.min(Math.max(proximo - this.relogio.agora(), 0), ESPERA_MAXIMA_MS);
    this.desmarcar = this.relogio.programar(() => this.acordar(), espera);
  }

  /** Dispara o que venceu e marca o relógio para o horário seguinte. */
  acordar(): void {
    this.desmarcar = null;
    if (!this.ligada) return;
    try {
      const agora = this.relogio.agora();
      for (const rotina of recalcularDistantes(this.banco, agora)) this.publicar({ tipo: 'rotina_salva', rotina });
      let criou = false;
      for (const vencida of rotinasVencidas(this.banco, agora)) {
        if (vencida.proximoDisparo === null) continue;
        if (agora - vencida.proximoDisparo > TOLERANCIA_MS) {
          const rotina = registrarPerdida(this.banco, vencida.id, agora);
          if (rotina) this.publicar({ tipo: 'rotina_salva', rotina });
          continue;
        }
        const disparo = dispararRotina(this.banco, vencida.id, 'horario', vencida.proximoDisparo, agora);
        if (!disparo) continue;
        if (disparo.tarefa) {
          this.publicar({ tipo: 'tarefa_salva', tarefa: tarefaParaContrato(disparo.tarefa) });
          criou = true;
        }
        this.publicar({ tipo: 'rotina_salva', rotina: disparo.rotina });
      }
      // Depois dos avisos: quem ouve vê a tarefa em Pronta antes de a ver em Rodando.
      if (criou) this.despachar();
    } catch (erro) {
      // Sem o conteúdo: a mensagem do SQLite não leva dado do banco, mas a de outro erro poderia.
      console.error(`agenda: o disparo falhou (${erro instanceof Error ? erro.name : 'erro desconhecido'})`);
    } finally {
      if (this.ligada) this.programar();
    }
  }
}
