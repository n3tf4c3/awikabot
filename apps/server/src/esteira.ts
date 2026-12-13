import path from 'node:path';
import { MOTOR_PADRAO, pendenciaDaTarefa, TIPOS_DE_PENDENCIA, type Esteira as EstadoDaEsteira, type Tarefa, type Template } from '@awikabot/core';
import { pastaDoAmbiente } from './ambientes';
import type { Banco } from './banco';
import { obterBot, type BotInterno } from './bots';
import { avancarCanais, haRepassePronto, papelNoCanal } from './canais';
import { motorDecide } from './catalogo';
import { ultimaRespostaDaTarefa } from './conversa';
import { subirEscada, type Decisor, type Pergunta } from './decisao';
import type { Barramento } from './eventos';
import { consultarLider } from './lider';
import type { UsoDoMotor } from './motor';
import { NOTAS_SEM_DECISAO, NOTAS_SEM_DECISAO_BOT, perguntaDaRevisao, semDecisao, vereditoDaEscada, type Veredito } from './revisao';
import {
  aplicarRevisao,
  haTarefaPronta,
  instrucoesDaTarefa,
  proximasProntas,
  tarefaParaContrato,
  tarefasEsperandoOJuiz,
  textoDaTentativa,
  type GastoDoTurno,
  type TarefaInterna,
} from './tarefas';
import { obterTemplate } from './templates';
import type { GestorDeTurnos } from './turnos';

/** O que a esteira entrega à fábrica que cria o decisor de um bot revisor. */
export interface PedidoDeBotRevisor {
  bot: BotInterno;
  /** As instruções do bot revisor e, se o template da tarefa escolher um, as do template dele. */
  instrucoes: string;
  /** `true` no motor que libera leitura sob gancho no turno de decisão (o Claude Code); `false` nos outros. */
  permitirLeitura: boolean;
  /** Pasta do ambiente (com leitura) ou pasta vazia do decisor (sem leitura). */
  pasta: string;
  aoUso: (pergunta: Pergunta, uso: UsoDoMotor) => void;
}

/**
 * A fila da esteira: põe para rodar as tarefas em Pronta, na ordem delas, enquanto houver bot,
 * ambiente e vaga no limite de turnos. Não tem relógio: só olha a fila quando algo muda, que é uma
 * tarefa entrar em Pronta ou ser editada lá, um turno terminar ou a pessoa retomar a esteira.
 *
 * Antes da fila, a esteira leva à revisão as tarefas em Revisão que esperam por ela (juiz do
 * servidor ou bot revisor escolhido no template). O turno do juiz ocupa só uma vaga do limite; o do
 * bot revisor ocupa a vaga, o próprio bot e, quando lê arquivos (Claude Code), a pasta do ambiente.
 * O resultado e o gasto entram na conta da tarefa numa gravação só, e a fila é olhada de novo.
 *
 * Depois de uma partida do servidor, nada começa sozinho: havendo tarefa em Pronta, a esteira
 * começa parada, e só a pessoa a retoma. O estado é só de memória, refeito a cada partida.
 *
 * A revisão que para na pessoa é dita a quem pediu para saber (`aoPararNaPessoa`): é de onde sai o
 * aviso de que uma tarefa espera a revisão dela.
 */
export class Esteira {
  private andando: boolean;
  /** Desde quando a esteira está parada à espera da pessoa; `null` enquanto anda. */
  private paradaEm: number | null;
  /** Uma rodada em curso: a fila é percorrida por uma chamada de cada vez. */
  private despachando = false;
  /** Pediram outra rodada durante esta: ela é feita em seguida, com a fila lida de novo. */
  private outraRodada = false;
  /** As tarefas cuja entrega está em revisão agora: nenhuma é perguntada duas vezes. */
  private readonly julgando = new Set<string>();
  // Uma revisão só por texto pode passar a pedir leitura depois de uma edição do template.
  // Na partida toda revisão interrompida vai à pessoa, então basta lembrar desta execução.
  private readonly ultimaTarefaPorAmbiente = new Map<string, string>();
  /**
   * O que o motor informou do turno da revisão, pela pergunta a que ele respondia. A pergunta é o
   * objeto que a esteira entregou ao decisor: é por ele que a conta acha a tarefa. O que ninguém vier
   * buscar some com a pergunta.
   */
  private readonly usosDoJuiz = new WeakMap<Pergunta, UsoDoMotor>();
  private readonly banco: Banco;
  private readonly turnos: GestorDeTurnos;
  private readonly barramento: Barramento;
  private readonly raiz: string;
  private readonly pastaDoDecisor: string;
  private readonly juiz: Decisor | null;
  private readonly criarBotRevisor: ((pedido: PedidoDeBotRevisor) => Decisor) | null;
  private readonly relogio: () => number;
  private readonly aoPararNaPessoa: ((tarefa: Tarefa) => void) | null;

  /**
   * Criada na partida, depois de as tarefas que rodavam virarem falha e de as que esperavam revisão
   * passarem a esperar a pessoa. `raiz` é a pasta `trabalho`, onde mora a pasta de cada ambiente.
   * `juiz` revisa os templates com `revisao: 'juiz'`; `criarBotRevisor` cria o decisor para os
   * templates com `revisao: 'bot'`. Sem o decisor correspondente, a revisão vai à pessoa sem gastar
   * turno. `relogio` mede quanto a revisão durou, em milissegundos; o padrão é o do processo, que só
   * anda para a frente. `aoPararNaPessoa` é chamada com a tarefa cuja revisão acabou de parar na
   * pessoa, depois de a mudança ser gravada e avisada aos apps; a que já esperava a pessoa antes da
   * partida não passa por ela. `agora` é o relógio de parede, para o momento em que a esteira parou.
   */
  constructor(deps: {
    banco: Banco;
    turnos: GestorDeTurnos;
    barramento: Barramento;
    raiz: string;
    juiz?: Decisor | null;
    criarBotRevisor?: ((pedido: PedidoDeBotRevisor) => Decisor) | null;
    pastaDoDecisor?: string;
    relogio?: () => number;
    aoPararNaPessoa?: (tarefa: Tarefa) => void;
    agora?: () => number;
  }) {
    this.banco = deps.banco;
    this.turnos = deps.turnos;
    this.barramento = deps.barramento;
    this.raiz = deps.raiz;
    this.pastaDoDecisor = deps.pastaDoDecisor ?? path.join(deps.raiz, '..', 'decisor');
    this.juiz = deps.juiz ?? null;
    this.criarBotRevisor = deps.criarBotRevisor ?? null;
    this.relogio = deps.relogio ?? (() => performance.now());
    this.aoPararNaPessoa = deps.aoPararNaPessoa ?? null;
    // A tarefa que espera em Pronta foi posta lá antes desta partida: pode ser de antes de uma
    // queda, ou de um backup restaurado. Quem decide se ela roda agora é a pessoa.
    this.andando = !haTarefaPronta(this.banco) && !haRepassePronto(this.banco);
    this.paradaEm = this.andando ? null : (deps.agora ?? Date.now)();
  }

  estado(): EstadoDaEsteira {
    return { andando: this.andando };
  }

  /** O líder sugere a ordem, sem usar a pasta do ambiente, pedir aprovações ou enfileirar tarefas. */
  async sugerirEquipe(liderId: string, membros: string[], pedido: string, sinal: AbortSignal): Promise<string[] | null> {
    const criar = this.criarBotRevisor;
    if (!criar) return null;
    const decisor = (bot: BotInterno) => criar({
      bot,
      instrucoes: bot.instrucoes,
      permitirLeitura: false,
      pasta: this.pastaDoDecisor,
      // A sugestão antecede o pedido do canal. Nenhuma tarefa recebe esse gasto.
      aoUso: () => {},
    });
    return consultarLider(this.banco, this.turnos, decisor, liderId, membros, pedido, sinal);
  }

  /** Desde quando a esteira espera a pessoa para andar; `null` se ela anda. É uma das pendências. */
  paradaDesde(): number | null {
    return this.paradaEm;
  }

  /** A pessoa manda a esteira andar de novo. Chamar com ela já andando só olha a fila. */
  retomar(): EstadoDaEsteira {
    if (!this.andando) {
      this.andando = true;
      this.paradaEm = null;
      this.barramento.publicar({ tipo: 'esteira_mudou', andando: true });
    }
    this.despachar();
    return this.estado();
  }

  /**
   * O juiz diz o que o turno dele gastou, com a pergunta a que respondia (a opção `aoUso` de
   * `criarJuiz`). Fica guardado até o resultado dessa revisão ser gravado. O que chega depois disso,
   * como o do turno que estourou o prazo e só então terminou, não entra em conta nenhuma.
   */
  anotarUsoDoJuiz(pergunta: Pergunta, uso: UsoDoMotor): void {
    this.usosDoJuiz.set(pergunta, uso);
  }

  /**
   * Percorre a fila e começa o que dá para começar. É síncrono de ponta a ponta: a tarefa, o bot e
   * o template são lidos e o turno começa sem espera no meio, então nenhum outro pedido se encaixa
   * entre a leitura e o começo. Parada, a esteira não despacha nada. A revisão é a exceção à
   * sincronia: a pergunta sai aqui, e a resposta do juiz chega depois, em `julgar`.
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
    // Com o servidor saindo, nada começa: nem tentativa, nem revisão.
    if (this.turnos.saindo()) return;
    const pastasEmEspera = new Set<string>();
    this.revisar(pastasEmEspera);
    for (const tarefa of avancarCanais(this.banco)) {
      this.barramento.publicar({ tipo: 'tarefa_salva', tarefa: tarefaParaContrato(tarefa) });
    }
    for (const tarefa of proximasProntas(this.banco)) {
      // A de bot ocupado e a de ambiente ocupado esperam sem segurar as de trás, que são de outro
      // bot e de outro ambiente.
      if (pastasEmEspera.has(tarefa.ambienteId) || this.turnos.ativo(tarefa.botId) || this.turnos.ambienteOcupado(tarefa.ambienteId)) continue;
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
          instrucoes: instrucoesDaTarefa(bot.instrucoes, template?.instrucoes ?? papelNoCanal(this.banco, tarefa.id)),
          // A tarefa foi lida antes de o começo apagar o que a revisão apontou: o texto ainda o leva.
          texto: textoDaTentativa(tarefa),
        });
        motivo = inicio.ok ? null : inicio.motivo;
        if (inicio.ok) this.ultimaTarefaPorAmbiente.set(tarefa.ambienteId, tarefa.id);
      } catch (erro) {
        // O começo não entrou no banco: a tarefa continua em Pronta, sem mensagem, e a fila segue.
        console.error(`esteira: a tarefa não começou: ${erro instanceof Error ? erro.message : 'erro desconhecido'}`);
        continue;
      }
      // Sem vaga, ou com o servidor saindo, nenhuma das seguintes começaria.
      if (motivo === 'limite_de_turnos' || motivo === 'servidor_encerrando') return;
    }
  }

  /**
   * Leva à revisão (juiz ou bot revisor) as tarefas em Revisão que esperam por ela, enquanto houver
   * vaga. A que não cabe na pergunta, ou sem decisor disponível, vai à pessoa na hora, sem gastar
   * turno. A revisão por bot espera se o bot revisor ou (com leitura) a pasta do ambiente estiverem
   * ocupados, sem segurar as outras revisões atrás dela.
   */
  private revisar(pastasEmEspera: Set<string>): void {
    for (const tarefa of tarefasEsperandoOJuiz(this.banco)) {
      if (this.julgando.has(tarefa.id)) continue;
      const template = tarefa.templateId === null ? null : obterTemplate(this.banco, tarefa.templateId);
      if (template?.revisao !== 'bot' && template?.revisao !== 'juiz') {
        this.gravar(tarefa.id, semDecisao(NOTAS_SEM_DECISAO.desligada));
        continue;
      }
      const porBot = template.revisao === 'bot';
      const pergunta = this.perguntaDe(tarefa, template);
      if (pergunta === null) {
        this.gravar(tarefa.id, semDecisao(porBot ? NOTAS_SEM_DECISAO_BOT.naoCoube : NOTAS_SEM_DECISAO.naoCoube));
        continue;
      }

      if (porBot) {
        const bot = template.revisorBotId === null ? null : obterBot(this.banco, template.revisorBotId);
        if (!bot || (bot.especialidade && bot.especialidade.funcao !== 'revisao')
          || !motorDecide(bot.motor) || this.criarBotRevisor === null) {
          this.gravar(tarefa.id, semDecisao(NOTAS_SEM_DECISAO_BOT.semRevisor));
          continue;
        }
        // Só o Claude Code tem ferramentas de leitura sob gancho no turno de decisão; o Codex julga só pelo texto.
        const permitirLeitura = bot.motor === MOTOR_PADRAO;
        if (permitirLeitura) {
          if (this.ultimaTarefaPorAmbiente.get(tarefa.ambienteId) !== tarefa.id) {
            this.gravar(tarefa.id, semDecisao(NOTAS_SEM_DECISAO_BOT.pastaAlterada));
            continue;
          }
          // Desde a entrega até a reserva do revisor, nenhuma outra tarefa muda estes arquivos.
          pastasEmEspera.add(tarefa.ambienteId);
        }
        if (this.turnos.ativo(bot.id) || (permitirLeitura && this.turnos.ambienteOcupado(tarefa.ambienteId))) continue;
        const templateDoRevisor = template.revisorTemplateId === null ? null : obterTemplate(this.banco, template.revisorTemplateId);
        const decisor = this.criarBotRevisor({
          bot,
          instrucoes: instrucoesDaTarefa(bot.instrucoes, templateDoRevisor?.instrucoes ?? null),
          permitirLeitura,
          pasta: permitirLeitura ? pastaDoAmbiente(this.raiz, tarefa.ambienteId) : this.pastaDoDecisor,
          aoUso: (feita, uso) => this.anotarUsoDoJuiz(feita, uso),
        });
        const controle = new AbortController();
        const vaga = this.turnos.reservarVaga(() => controle.abort(), {
          botId: bot.id,
          ...(permitirLeitura ? { ambienteId: tarefa.ambienteId } : {}),
          tarefaId: tarefa.id,
        });
        if (vaga === null) return;
        this.julgando.add(tarefa.id);
        this.julgar(tarefa.id, pergunta, decisor, 'bot', controle.signal, vaga).catch((erro: unknown) => {
          console.error(`esteira: a revisão quebrou: ${erro instanceof Error ? erro.message : 'erro desconhecido'}`);
        });
        continue;
      }

      if (this.juiz === null) {
        this.gravar(tarefa.id, semDecisao(NOTAS_SEM_DECISAO.semJuiz));
        continue;
      }
      const controle = new AbortController();
      // Sem vaga, esta e as seguintes esperam a rodada que vem quando um turno terminar.
      const vaga = this.turnos.reservarVaga(() => controle.abort());
      if (vaga === null) return;
      this.julgando.add(tarefa.id);
      this.julgar(tarefa.id, pergunta, this.juiz, 'juiz', controle.signal, vaga).catch((erro: unknown) => {
        console.error(`esteira: a revisão quebrou: ${erro instanceof Error ? erro.message : 'erro desconhecido'}`);
      });
    }
  }

  /** A pergunta da revisão de uma tarefa: o pedido, o papel do template e a última resposta do bot nela. */
  private perguntaDe(tarefa: TarefaInterna, template: Template | null): Pergunta | null {
    return perguntaDaRevisao({
      titulo: tarefa.titulo,
      descricao: tarefa.descricao,
      template: template ? { nome: template.nome, instrucoes: template.instrucoes } : null,
      entrega: ultimaRespostaDaTarefa(this.banco, tarefa.id) ?? '',
    });
  }

  /**
   * Pergunta ao decisor (juiz ou bot revisor) e grava o que ele decidiu. `parada` é o sinal de
   * parada (servidor saindo ou a pessoa parando o bot revisor): com o servidor saindo nada é
   * gravado e a partida seguinte leva a tarefa à pessoa; se a pessoa parou o bot revisor, a tarefa
   * fica em Revisão esperando por ela. A vaga só volta depois de o turno do decisor acabar de fato.
   *
   * A revisão entra na conta da tarefa junto com o veredito: a duração, do pedido ao decisor até a
   * gravação, e o que o motor informou do turno dele, se já chegou. Com o servidor saindo nada é
   * gravado, e a conta desse turno se perde com o veredito.
   */
  private async julgar(
    tarefaId: string,
    pergunta: Pergunta,
    juiz: Decisor,
    quem: 'juiz' | 'bot',
    parada: AbortSignal,
    vaga: () => void,
  ): Promise<void> {
    let turnoDoJuiz: Promise<unknown> = Promise.resolve();
    /** A pergunta como chegou ao decisor: é com ela que ele diz o que o turno gastou. */
    const entregue: { pergunta: Pergunta | null } = { pergunta: null };
    const degrau: Decisor = {
      id: juiz.id,
      prazoMs: juiz.prazoMs,
      decidir: (feita, prazo) => {
        entregue.pergunta = feita;
        const resposta = juiz.decidir(feita, AbortSignal.any([prazo, parada]));
        turnoDoJuiz = resposta.catch(() => undefined);
        return resposta;
      },
    };
    const inicio = this.relogio();
    try {
      let veredito = vereditoDaEscada(await subirEscada([degrau], pergunta), quem);
      if (quem === 'bot' && parada.aborted && !this.turnos.saindo() && veredito.tipo === 'sem_decisao') {
        veredito = semDecisao(NOTAS_SEM_DECISAO_BOT.parada);
      }
      if (!this.turnos.saindo()) {
        const uso = entregue.pergunta === null ? null : (this.usosDoJuiz.get(entregue.pergunta) ?? null);
        this.gravar(tarefaId, veredito, { duracaoMs: this.relogio() - inicio, uso });
      }
      this.julgando.delete(tarefaId);
    } catch (erro) {
      // O veredito não entrou no banco, e a tarefa continua à espera da revisão. Ela fica marcada como
      // em julgamento até a partida seguinte, que a leva à pessoa: perguntar de novo a cada rodada
      // gastaria uso da conta do motor sem fim.
      console.error(`esteira: a revisão não foi gravada: ${erro instanceof Error ? erro.message : 'erro desconhecido'}`);
    }
    try {
      // A reprovada voltou para a fila: se houver vaga além da da revisão, ela já pode rodar.
      if (!this.turnos.saindo()) this.despachar();
      await turnoDoJuiz;
    } finally {
      vaga();
    }
    if (!this.turnos.saindo()) this.despachar();
  }

  /**
   * Grava o veredito, com o gasto do turno do juiz se houve um, e avisa os apps. Se a tarefa não
   * espera mais o juiz, o veredito é descartado, o gasto vai com ele e nada sai.
   */
  private gravar(tarefaId: string, veredito: Veredito, gasto: GastoDoTurno | null = null): void {
    const salva = aplicarRevisao(this.banco, tarefaId, veredito, gasto);
    if (!salva) return;
    if (veredito.tipo === 'sem_decisao') console.warn(`esteira: revisão sem decisão: ${veredito.nota}`);
    const tarefa = tarefaParaContrato(salva);
    this.barramento.publicar({ tipo: 'tarefa_salva', tarefa });
    // A revisão parou na pessoa: sem decisão do juiz, ou reprovada vezes demais. A aprovada e a
    // reprovada que volta à fila não esperam ninguém.
    if (this.aoPararNaPessoa && pendenciaDaTarefa(tarefa) === TIPOS_DE_PENDENCIA.revisao) {
      try {
        this.aoPararNaPessoa(tarefa);
      } catch (erro) {
        // O aviso é melhor esforço: a tarefa já está gravada e na lista de pendências.
        console.error(`esteira: o aviso da revisão falhou: ${erro instanceof Error ? erro.name : 'erro desconhecido'}`);
      }
    }
  }
}
