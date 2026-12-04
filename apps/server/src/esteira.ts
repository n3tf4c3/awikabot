import type { Esteira as EstadoDaEsteira } from '@awikabot/core';
import { pastaDoAmbiente } from './ambientes';
import type { Banco } from './banco';
import { obterBot } from './bots';
import type { Barramento } from './eventos';
import { haTarefaPronta, instrucoesDaTarefa, proximasProntas, textoDaTentativa } from './tarefas';
import { obterTemplate } from './templates';
import type { GestorDeTurnos } from './turnos';

/**
 * A fila da esteira: põe para rodar as tarefas em Pronta, na ordem delas, enquanto houver bot,
 * ambiente e vaga no limite de turnos. Não tem relógio: só olha a fila quando algo muda, que é uma
 * tarefa entrar em Pronta ou ser editada lá, um turno terminar ou a pessoa retomar a esteira.
 *
 * Depois de uma partida do servidor, nada começa sozinho: havendo tarefa em Pronta, a esteira
 * começa parada, e só a pessoa a retoma. O estado é só de memória, refeito a cada partida.
 */
export class Esteira {
  private andando: boolean;
  /** Uma rodada em curso: a fila é percorrida por uma chamada de cada vez. */
  private despachando = false;
  /** Pediram outra rodada durante esta: ela é feita em seguida, com a fila lida de novo. */
  private outraRodada = false;
  private readonly banco: Banco;
  private readonly turnos: GestorDeTurnos;
  private readonly barramento: Barramento;
  private readonly raiz: string;

  /**
   * Criada na partida, depois de as tarefas que rodavam virarem falha. `raiz` é a pasta `trabalho`,
   * onde mora a pasta de cada ambiente.
   */
  constructor(deps: { banco: Banco; turnos: GestorDeTurnos; barramento: Barramento; raiz: string }) {
    this.banco = deps.banco;
    this.turnos = deps.turnos;
    this.barramento = deps.barramento;
    this.raiz = deps.raiz;
    // A tarefa que espera em Pronta foi posta lá antes desta partida: pode ser de antes de uma
    // queda, ou de um backup restaurado. Quem decide se ela roda agora é a pessoa.
    this.andando = !haTarefaPronta(this.banco);
  }

  estado(): EstadoDaEsteira {
    return { andando: this.andando };
  }

  /** A pessoa manda a esteira andar de novo. Chamar com ela já andando só olha a fila. */
  retomar(): EstadoDaEsteira {
    if (!this.andando) {
      this.andando = true;
      this.barramento.publicar({ tipo: 'esteira_mudou', andando: true });
    }
    this.despachar();
    return this.estado();
  }

  /**
   * Percorre a fila e começa o que dá para começar. É síncrono de ponta a ponta: a tarefa, o bot e
   * o template são lidos e o turno começa sem espera no meio, então nenhum outro pedido se encaixa
   * entre a leitura e o começo. Parada, a esteira não despacha nada.
   */
  despachar(): void {
    if (!this.andando) return;
    if (this.despachando) {
      this.outraRodada = true;
      return;
    }
    this.despachando = true;
    try {
      do {
        this.outraRodada = false;
        this.rodada();
      } while (this.outraRodada);
    } finally {
      this.despachando = false;
    }
  }

  private rodada(): void {
    for (const tarefa of proximasProntas(this.banco)) {
      // A de bot ocupado e a de ambiente ocupado esperam sem segurar as de trás, que são de outro
      // bot e de outro ambiente.
      if (this.turnos.ativo(tarefa.botId) || this.turnos.ambienteOcupado(tarefa.ambienteId)) continue;
      const bot = obterBot(this.banco, tarefa.botId);
      if (!bot) continue;
      const template = tarefa.templateId === null ? null : obterTemplate(this.banco, tarefa.templateId);
      let motivo: string | null;
      try {
        const inicio = this.turnos.iniciarDaTarefa({
          bot,
          tarefa,
          // A pasta sai do id do ambiente, que o servidor gerou: nada vindo do app entra no caminho.
          pasta: pastaDoAmbiente(this.raiz, tarefa.ambienteId),
          instrucoes: instrucoesDaTarefa(bot.instrucoes, template?.instrucoes ?? null),
          texto: textoDaTentativa(tarefa),
        });
        motivo = inicio.ok ? null : inicio.motivo;
      } catch (erro) {
        // O começo não entrou no banco: a tarefa continua em Pronta, sem mensagem, e a fila segue.
        console.error(`esteira: a tarefa não começou: ${erro instanceof Error ? erro.message : 'erro desconhecido'}`);
        continue;
      }
      // Sem vaga, ou com o servidor saindo, nenhuma das seguintes começaria.
      if (motivo === 'limite_de_turnos' || motivo === 'servidor_encerrando') return;
    }
  }
}
