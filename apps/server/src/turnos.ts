import { mkdirSync } from 'node:fs';
import path from 'node:path';
import { confereSaida, type FormatoDaSkill, type Mensagem } from '@awikabot/core';
import type { GestorDeAprovacoes } from './aprovacoes';
import { emTransacao, type Banco } from './banco';
import { gravarSessaoMotor, obterBot, paraContrato, type BotInterno } from './bots';
import { memoriaDaRevisao } from './canais';
import { prepararSkill } from './profissoes';
import { concluirMensagem, gravarParcial, inserirMensagem } from './conversa';
import type { Barramento } from './eventos';
import type { Ganchos } from './gancho';
import { servicosAtivosDoBot } from './google';
import type { Motor, ResultadoMotor, TurnoEmCurso } from './motor';
import { fecharTentativa, fimDaTentativa, marcarRodando, tarefaParaContrato, tarefaPedeRevisao, type TarefaInterna } from './tarefas';

export type InicioDeTurno =
  | { ok: true; usuario: Mensagem; bot: Mensagem }
  | { ok: false; motivo: 'turno_em_andamento' | 'limite_de_turnos' | 'servidor_encerrando' };

/** O começo da tentativa de uma tarefa. `tarefa` já vem em Rodando, com a tentativa contada. */
export type InicioDeTarefa =
  | { ok: true; tarefa: TarefaInterna; usuario: Mensagem; bot: Mensagem }
  | { ok: false; motivo: 'servidor_encerrando' | 'turno_em_andamento' | 'ambiente_ocupado' | 'limite_de_turnos' };

/** O que a esteira entrega para uma tarefa rodar: tudo lido do banco no mesmo trecho síncrono da chamada. */
export interface PedidoDeTarefa {
  bot: BotInterno;
  tarefa: TarefaInterna;
  /** A pasta do ambiente, absoluta. */
  pasta: string;
  /** As instruções do bot e as do template. */
  instrucoes: string;
  texto: string;
}

/** O que liga os turnos às aprovações. Sem isto, o motor nega o que pediria aprovação. */
export interface LigacaoDeAprovacoes {
  ganchos: Ganchos;
  aprovacoes: GestorDeAprovacoes;
  /** Linha de comando do gancho e a porta em loopback onde o servidor o atende. */
  comando: string;
  porta: number;
}

/** De quanto em quanto tempo o texto de uma resposta em andamento vai para o banco. */
export const INTERVALO_GRAVACAO_PARCIAL_MS = 1000;

/** O que a pessoa lê na resposta de um turno cujo motor quebrou antes de começar. */
const MOTOR_NAO_INICIOU = 'O motor não conseguiu começar este turno.';

/** Quanto o servidor espera os turnos fecharem ao ser encerrado. Cabe no prazo de parada do contêiner. */
export const PRAZO_PARADA_MS = 5000;

/** A tarefa de que um turno é a tentativa; o turno da conversa do bot não tem tarefa. */
interface TarefaDoTurno {
  id: string;
  ambienteId: string;
}

/** Um turno em curso: o processo do motor, a resposta que ele escreve e de onde o turno veio. */
interface Ativo {
  turno: TurnoEmCurso;
  mensagemId: string;
  tarefa: (TarefaDoTurno & { tentativa: number }) | null;
}

/**
 * Uma vaga do limite guardada para um turno fora da conversa: o do juiz, que só gasta uma vaga do
 * limite, ou o de um bot revisor, que também ocupa o bot e, quando lê arquivos, a pasta do
 * ambiente. `parar` é como o servidor (ao sair) ou a pessoa (no "Parar" do bot) manda esse turno
 * parar; `devolvida` resolve quando a vaga volta.
 */
interface Reserva {
  parar: () => void;
  devolvida: Promise<void>;
  botId: string | null;
  ambienteId: string | null;
  tarefaId: string | null;
}

/** O que uma vaga reservada pode ocupar além de um lugar no limite de turnos. */
export interface OpcoesDeReserva {
  /** O bot revisor: enquanto revisa, não conversa nem roda outra tarefa. */
  botId?: string;
  /** O ambiente que o revisor está lendo: nenhuma tarefa grava nele enquanto a leitura dura. */
  ambienteId?: string;
  /** A tarefa cuja entrega o bot revisa, para o app mostrar em que o bot está ocupado. */
  tarefaId?: string;
}

/** De onde vem um turno e o que ele leva ao motor. */
interface Origem {
  bot: BotInterno;
  texto: string;
  /** Pasta de trabalho do turno, absoluta. */
  pasta: string;
  instrucoes: string;
  sessao: string | null;
  tarefa: TarefaDoTurno | null;
}

/**
 * Dono dos turnos em curso: um por bot, de conversa ou de tarefa, e um teto para o servidor inteiro.
 * O turno do juiz não é de bot nenhum, mas gasta o mesmo motor: entra na conta do teto por uma vaga
 * reservada.
 */
export class GestorDeTurnos {
  private readonly ativos = new Map<string, Ativo>();
  /** As vagas do limite reservadas por quem roda um turno fora daqui. */
  private readonly reservas = new Set<Reserva>();
  /** Fecho de cada turno em curso: resolve depois de a resposta estar gravada. */
  private readonly fechos = new Map<string, Promise<void>>();
  /** Texto já recebido de cada resposta em andamento, por id da mensagem. */
  private readonly parciais = new Map<string, string>();
  /** A gravação marcada para o texto que chegou e ainda não foi para o banco, por id da mensagem. */
  private readonly gravacoes = new Map<string, NodeJS.Timeout>();
  /** O servidor recebeu o pedido de parada: nenhum turno novo começa. */
  private encerrando = false;
  private readonly banco: Banco;
  private readonly motor: Motor;
  private readonly barramento: Barramento;
  private readonly limite: number;
  private readonly pastaDosBots: string;
  private readonly ligacao: LigacaoDeAprovacoes | null;
  private readonly intervaloGravacaoMs: number;
  private readonly aoLiberar: (() => void) | null;
  private readonly relogio: () => number;

  constructor(deps: {
    banco: Banco;
    motor: Motor;
    barramento: Barramento;
    limite: number;
    pastaDosBots: string;
    aprovacoes?: LigacaoDeAprovacoes;
    /** Menor nos testes. */
    intervaloGravacaoMs?: number;
    /**
     * Chamado quando um turno termina e solta o bot, o ambiente e a vaga do limite, e quando uma
     * vaga reservada volta: é quando a esteira procura a próxima tarefa. Com o servidor saindo, não
     * é chamado.
     */
    aoLiberar?: () => void;
    /**
     * O relógio que mede a duração de um turno de tarefa, em milissegundos. O padrão é o do processo,
     * que só anda para a frente: um acerto da hora do sistema no meio do turno não muda a conta.
     */
    relogio?: () => number;
  }) {
    this.banco = deps.banco;
    this.motor = deps.motor;
    this.barramento = deps.barramento;
    this.limite = deps.limite;
    this.pastaDosBots = deps.pastaDosBots;
    this.ligacao = deps.aprovacoes ?? null;
    this.intervaloGravacaoMs = deps.intervaloGravacaoMs ?? INTERVALO_GRAVACAO_PARCIAL_MS;
    this.aoLiberar = deps.aoLiberar ?? null;
    this.relogio = deps.relogio ?? (() => performance.now());
  }

  /** O servidor recebeu o pedido de parada. Quem espera um turno de fora confere antes de gravar o que ele devolveu. */
  saindo(): boolean {
    return this.encerrando;
  }

  /** Quantas vagas do limite estão em uso: os turnos dos bots e as reservadas. */
  private ocupadas(): number {
    return this.ativos.size + this.reservas.size;
  }

  /**
   * Guarda uma vaga do limite para um turno de revisão (juiz ou bot revisor) e devolve a função que
   * a solta; `null` se não há vaga, se o bot ou o ambiente já estão ocupados, ou se o servidor está
   * saindo. A vaga conta como a de um turno: enquanto ela não volta, `iniciar` e `iniciarDaTarefa` a
   * veem ocupada. `parar` é chamado se o servidor sair ou a pessoa mandar parar o bot antes de a
   * vaga voltar, e a saída espera a devolução junto com os turnos. Quando ocupa um bot, avisa o app
   * em `bot_salvo` na entrada e na saída. Devolver chama `aoLiberar`; devolver duas vezes não faz nada.
   */
  reservarVaga(parar: () => void, opcoes: OpcoesDeReserva = {}): (() => void) | null {
    if (this.encerrando) return null;
    const botId = opcoes.botId ?? null;
    const ambienteId = opcoes.ambienteId ?? null;
    const tarefaId = opcoes.tarefaId ?? null;
    if (botId !== null && this.ativo(botId)) return null;
    if (ambienteId !== null && this.ambienteOcupado(ambienteId)) return null;
    if (this.ocupadas() >= this.limite) return null;
    let soltar = (): void => {};
    const reserva: Reserva = {
      parar,
      devolvida: new Promise<void>((ok) => {
        soltar = ok;
      }),
      botId,
      ambienteId,
      tarefaId,
    };
    this.reservas.add(reserva);
    if (botId !== null && this.banco.isOpen) {
      const bot = obterBot(this.banco, botId);
      if (bot) this.barramento.publicar({ tipo: 'bot_salvo', bot: paraContrato(bot, true, tarefaId) });
    }
    return () => {
      if (!this.reservas.delete(reserva)) return;
      soltar();
      if (botId !== null && !this.encerrando && this.banco.isOpen) {
        const bot = obterBot(this.banco, botId);
        if (bot) this.barramento.publicar({ tipo: 'bot_salvo', bot: paraContrato(bot, false) });
      }
      if (!this.encerrando) this.aoLiberar?.();
    };
  }

  /** O bot está ocupado: num turno da conversa dele, numa tarefa ou revisando uma entrega. */
  ativo(botId: string): boolean {
    if (this.ativos.has(botId)) return true;
    for (const reserva of this.reservas) if (reserva.botId === botId) return true;
    return false;
  }

  /** A tarefa que o bot roda ou revisa; `null` se ele está livre ou se o turno é da conversa. */
  tarefaAtiva(botId: string): string | null {
    const ativo = this.ativos.get(botId);
    if (ativo) return ativo.tarefa?.id ?? null;
    for (const reserva of this.reservas) if (reserva.botId === botId) return reserva.tarefaId;
    return null;
  }

  /** Há uma tarefa do ambiente rodando ou um bot revisor lendo a pasta dele: ela é de um turno por vez. */
  ambienteOcupado(ambienteId: string): boolean {
    for (const ativo of this.ativos.values()) if (ativo.tarefa?.ambienteId === ambienteId) return true;
    for (const reserva of this.reservas) if (reserva.ambienteId === ambienteId) return true;
    return false;
  }

  /** O que já chegou de uma resposta em andamento; `undefined` se ela não está em curso. */
  textoParcial(mensagemId: string): string | undefined {
    return this.parciais.get(mensagemId);
  }

  iniciar(bot: BotInterno, texto: string): InicioDeTurno {
    // Um turno aceito depois do pedido de parada ficaria fora dos que o servidor espera fechar.
    if (this.encerrando) return { ok: false, motivo: 'servidor_encerrando' };
    if (this.ativo(bot.id)) return { ok: false, motivo: 'turno_em_andamento' };
    if (this.ocupadas() >= this.limite) return { ok: false, motivo: 'limite_de_turnos' };

    // A pasta leva só o id gerado pelo servidor: nada vindo do app entra no caminho.
    const pasta = path.resolve(this.pastaDosBots, bot.id);
    const { usuario, resposta } = this.comecar({ bot, texto, pasta, instrucoes: bot.instrucoes, sessao: bot.sessaoMotor, tarefa: null });
    return { ok: true, usuario, bot: resposta };
  }

  /**
   * Começa a tentativa de uma tarefa: o turno roda na pasta do ambiente, com a sessão da tarefa, e
   * ocupa o bot como um turno da conversa dele. Pode lançar, se a gravação do começo não entra: a
   * tarefa fica em Pronta, sem mensagem.
   */
  iniciarDaTarefa(pedido: PedidoDeTarefa): InicioDeTarefa {
    const { bot, tarefa } = pedido;
    if (this.encerrando) return { ok: false, motivo: 'servidor_encerrando' };
    if (this.ativo(bot.id)) return { ok: false, motivo: 'turno_em_andamento' };
    // A pasta do ambiente é de um turno por vez, mesmo com outro bot livre.
    if (this.ambienteOcupado(tarefa.ambienteId)) return { ok: false, motivo: 'ambiente_ocupado' };
    // O teto é um só: o turno de conversa, o de tarefa e o da revisão ocupam a mesma vaga.
    if (this.ocupadas() >= this.limite) return { ok: false, motivo: 'limite_de_turnos' };

    const comeco = this.comecar({
      bot,
      texto: pedido.texto,
      pasta: pedido.pasta,
      instrucoes: pedido.instrucoes,
      // A conversa da tarefa com o modelo é dela: a sessão do bot não é lida nem gravada.
      sessao: tarefa.sessaoMotor,
      tarefa: { id: tarefa.id, ambienteId: tarefa.ambienteId },
    });
    return { ok: true, tarefa: comeco.tarefa ?? tarefa, usuario: comeco.usuario, bot: comeco.resposta };
  }

  /** Grava a pergunta e a resposta em andamento, sobe o motor e registra o turno. Quem chama já conferiu as recusas. */
  private comecar(origem: Origem): { usuario: Mensagem; resposta: Mensagem; tarefa: TarefaInterna | null } {
    const { bot, texto, pasta } = origem;
    const tarefaId = origem.tarefa?.id ?? null;
    mkdirSync(pasta, { recursive: true });

    // A mensagem da pessoa e a resposta em andamento entram juntas: se a segunda não entra, a
    // primeira não fica sozinha na conversa. Numa tarefa, a saída da fila entra com elas: a tarefa
    // nunca fica em Rodando sem resposta, nem com resposta fora de Rodando.
    const { usuario, resposta, tarefa } = emTransacao(this.banco, () => {
      const pergunta = inserirMensagem(this.banco, { botId: bot.id, papel: 'usuario', texto, estado: 'completa', tarefaId });
      const emAndamento = inserirMensagem(this.banco, { botId: bot.id, papel: 'bot', texto: '', estado: 'em_andamento', tarefaId });
      return {
        usuario: pergunta,
        resposta: emAndamento,
        tarefa: tarefaId === null ? null : marcarRodando(this.banco, tarefaId, emAndamento.id),
      };
    });

    const ligacao = this.ligacao;
    const funcao = bot.especialidade?.funcao;
    const mcpGoogle = servicosAtivosDoBot(this.banco, bot.id).length > 0;
    const token =
      ligacao?.ganchos.registrar({
        ...(funcao && { funcao }),
        botId: bot.id,
        mensagemId: resposta.id,
        pasta,
        tarefaId,
        ...(mcpGoogle && { googleHabilitado: true }),
      }) ?? null;

    this.parciais.set(resposta.id, '');
    // A duração do turno é do servidor: começa aqui, antes de o motor subir, e termina quando o
    // resultado dele chega. Vale para todo motor, informe ele o gasto ou não.
    const inicio = this.relogio();
    let turno: TurnoEmCurso;
    let formato: FormatoDaSkill | undefined;
    try {
      // Uma retomada já inclui o contexto da sessão. Alterar o perfil descarta as sessões no mesmo commit.
      const sessao = funcao === 'revisao' && tarefaId ? null : origem.sessao;
      const local = funcao === 'agenda' && tarefa?.canal;
      const recebido = tarefaId && funcao === 'revisao' ? memoriaDaRevisao(this.banco, tarefaId) : null;
      const uso = tarefa?.canal ? 'canal' : tarefaId ? 'tarefa' : 'conversa';
      const skill = !local && funcao ? prepararSkill(this.banco, bot.id, uso, recebido, Boolean(sessao)) : undefined;
      const contexto = skill?.contexto;
      formato = skill?.formato;
      // Um perfil antigo com uma diretiva inválida continua editável, mas não gasta um turno.
      turno = skill === null ? {
        parar: () => {},
        fim: Promise.resolve({
          estado: 'falhou', falha: 'formato_skill', sessao: null,
          texto: 'Confira as linhas @saida no SKILL.md do bot antes de tentar novamente.',
        }),
      } : local ? {
        parar: () => {},
        fim: Promise.resolve({
          estado: 'completa', texto: 'Etapa da agenda liberada.',
          sessao: null, uso: { tokensEntrada: 0, tokensSaida: 0, custoUsd: 0 },
        }),
      } : this.motor({
        escopo: { botId: bot.id, tarefaId, somenteLeitura: funcao === 'revisao' },
        ...(contexto && { contextoPrivado: contexto }),
        motor: bot.motor,
        acesso: bot.acesso,
        pasta,
        texto,
        instrucoes: origem.instrucoes,
        modelo: bot.modelo,
        esforco: bot.esforco,
        // A revisão termina aqui. Uma tentativa posterior não herda o trecho compartilhado.
        sessao,
        gancho: ligacao && token ? { comando: ligacao.comando, porta: ligacao.porta, token } : null,
        ...(mcpGoogle && { mcpGoogle: true }),
        aoTexto: (trecho) => {
          const anterior = this.parciais.get(resposta.id) ?? '';
          this.parciais.set(resposta.id, anterior + trecho);
          this.marcarGravacao(resposta.id);
          // O texto de uma tarefa tem evento próprio: no de sempre, um app que não conhece tarefas o
          // tomaria por texto da conversa do bot.
          this.barramento.publicar(
            tarefaId === null
              ? { tipo: 'texto', botId: bot.id, mensagemId: resposta.id, posicao: anterior.length, trecho }
              : { tipo: 'tarefa_texto', tarefaId, mensagemId: resposta.id, posicao: anterior.length, trecho },
          );
        },
      });
    } catch (erro) {
      // Um driver que quebra antes de devolver o turno deixaria a resposta em andamento para sempre,
      // com o token do gancho valendo. O turno fecha como falha, pelo mesmo caminho dos outros.
      console.error(`turnos: o motor não iniciou: ${erro instanceof Error ? erro.message : 'erro desconhecido'}`);
      turno = { parar: () => {}, fim: Promise.resolve({ estado: 'falhou', texto: MOTOR_NAO_INICIOU, sessao: origem.sessao }) };
    }
    this.ativos.set(bot.id, {
      turno,
      mensagemId: resposta.id,
      tarefa: tarefa && { id: tarefa.id, ambienteId: tarefa.ambienteId, tentativa: tarefa.tentativas },
    });
    if (tarefa === null) {
      this.barramento.publicar({ tipo: 'turno_iniciado', botId: bot.id, mensagemId: resposta.id });
    } else {
      // O `bot_salvo` é o que diz a um app sem quadro que o bot ficou ocupado: ele troca "Enviar" por "Parar".
      this.barramento.publicar({ tipo: 'tarefa_salva', tarefa: tarefaParaContrato(tarefa) });
      this.barramento.publicar({ tipo: 'bot_salvo', bot: paraContrato(bot, true, tarefa.id) });
      this.barramento.publicar({ tipo: 'tarefa_turno_iniciado', tarefaId: tarefa.id, botId: bot.id, mensagemId: resposta.id });
    }
    this.fechos.set(
      bot.id,
      turno.fim.then((resultado) => {
        this.concluir(bot.id, resposta.id, token, origem.tarefa, resultado, this.relogio() - inicio, formato);
      }),
    );

    return { usuario, resposta, tarefa };
  }

  /** Para o que o bot estiver rodando: o turno da conversa dele, a tarefa ou uma revisão. */
  parar(botId: string): boolean {
    const ativo = this.ativos.get(botId);
    if (ativo) {
      ativo.turno.parar();
      return true;
    }
    for (const reserva of this.reservas) {
      if (reserva.botId === botId) {
        reserva.parar();
        return true;
      }
    }
    return false;
  }

  /** Só para a tentativa vista pela pessoa. O fim do turno é que leva a tarefa a Falhou. */
  pararTarefa(tarefaId: string, tentativa: number): 'sem_turno_ativo' | 'tentativa_desatualizada' | null {
    for (const ativo of this.ativos.values()) {
      if (ativo.tarefa?.id === tarefaId) {
        if (ativo.tarefa.tentativa !== tentativa) return 'tentativa_desatualizada';
        ativo.turno.parar();
        return null;
      }
    }
    return 'sem_turno_ativo';
  }

  /**
   * Marca a gravação do que chegou de uma resposta, para daqui a um intervalo. Numa queda, o que
   * sobra é o que já foi para o banco: no máximo um intervalo se perde, mesmo que o motor se cale
   * depois de um trecho. Com uma gravação já marcada, não marca outra; sem texto novo, nenhuma roda.
   */
  private marcarGravacao(mensagemId: string): void {
    if (this.gravacoes.has(mensagemId)) return;
    const relogio = setTimeout(() => {
      this.gravacoes.delete(mensagemId);
      this.gravarOQueChegou(mensagemId);
    }, this.intervaloGravacaoMs);
    this.gravacoes.set(mensagemId, relogio);
  }

  /** Com o banco já fechado, como no fim de uma parada, não há onde gravar: o relógio não derruba o processo. */
  private gravarOQueChegou(mensagemId: string): void {
    const parcial = this.parciais.get(mensagemId);
    if (parcial !== undefined && this.banco.isOpen) gravarParcial(this.banco, mensagemId, parcial);
  }

  /**
   * Para todos os turnos e espera cada resposta ser gravada, até o prazo. Do turno que não fechar
   * a tempo, o texto que já chegou vai para o banco, e a partida seguinte marca a resposta como
   * falha. Depois desta chamada o gestor não aceita turno novo: ela é o pedido de parada do servidor.
   * Os turnos das vagas reservadas param e são esperados do mesmo jeito: o do juiz não fica rodando
   * depois de o servidor sair.
   */
  async pararTodos(prazoMs = PRAZO_PARADA_MS): Promise<void> {
    // Antes de qualquer espera: daqui em diante, `iniciar` recusa, também para o pedido que já lia o corpo.
    this.encerrando = true;
    const fechos = [...this.fechos.values(), ...[...this.reservas].map((reserva) => reserva.devolvida)];
    for (const ativo of this.ativos.values()) ativo.turno.parar();
    for (const reserva of [...this.reservas]) reserva.parar();
    let relogio: NodeJS.Timeout | undefined;
    const prazo = new Promise<void>((ok) => {
      relogio = setTimeout(ok, prazoMs);
    });
    await Promise.race([Promise.all(fechos), prazo]);
    clearTimeout(relogio);
    // Quem chama fecha o banco em seguida: o que ainda esperava a gravação marcada vai agora.
    for (const [mensagemId, marcada] of this.gravacoes) {
      clearTimeout(marcada);
      this.gravarOQueChegou(mensagemId);
    }
    this.gravacoes.clear();
  }

  private concluir(
    botId: string,
    mensagemId: string,
    token: string | null,
    tarefa: TarefaDoTurno | null,
    resultado: ResultadoMotor,
    duracaoMs: number,
    formato: FormatoDaSkill | undefined,
  ): void {
    this.ativos.delete(botId);
    this.fechos.delete(botId);
    this.parciais.delete(mensagemId);
    // A gravação marcada não roda mais: a resposta vai inteira para o banco logo abaixo.
    clearTimeout(this.gravacoes.get(mensagemId));
    this.gravacoes.delete(mensagemId);
    // Antes de expirar o que sobrou: o pedido que já consta como vencido venceu pelo prazo, com o
    // turno em curso. O que o fim do turno expira logo abaixo não conta.
    const aprovacaoVencida = tarefa !== null && (this.ligacao?.aprovacoes.algumVencido(mensagemId) ?? false);
    if (this.ligacao && token) {
      // O token deixa de valer com o turno, e o que ainda esperava resposta não vai mais rodar.
      this.ligacao.ganchos.remover(token);
      this.ligacao.aprovacoes.expirarDaMensagem(mensagemId);
    }
    if (formato && resultado.estado === 'completa' && !aprovacaoVencida && !this.encerrando) {
      if (confereSaida(formato, resultado.texto)) {
        resultado = { ...resultado, texto: resultado.texto.trim() };
      } else {
        const aviso = 'Resposta fora do formato da skill. Confira a regra @saida no SKILL.md e tente novamente.';
        resultado = { ...resultado, estado: 'falhou', falha: 'formato_skill', sessao: null,
          texto: resultado.texto.trim() ? aviso + '\n\n' + resultado.texto : aviso };
      }
    }
    if (tarefa === null) {
      gravarSessaoMotor(this.banco, botId, resultado.sessao);
      const mensagem = concluirMensagem(this.banco, mensagemId, resultado.texto, resultado.estado);
      this.barramento.publicar({ tipo: 'turno_terminado', botId, mensagem });
    } else {
      this.concluirDaTarefa(botId, mensagemId, tarefa, resultado, aprovacaoVencida, duracaoMs);
    }
    // O estado já está limpo: quem é chamado aqui pode começar outro turno.
    if (!this.encerrando) this.aoLiberar?.();
  }

  /**
   * O fim da tentativa de uma tarefa. A resposta, a sessão da tarefa, a coluna, o desfecho, a
   * passagem e o gasto do turno entram numa gravação só: a tarefa não sai de Rodando com a resposta
   * em andamento, nem com a conta por fazer. O gasto soma em toda tentativa, termine ela como
   * terminar. A sessão do bot fica como estava.
   */
  private concluirDaTarefa(
    botId: string,
    mensagemId: string,
    tarefa: TarefaDoTurno,
    resultado: ResultadoMotor,
    aprovacaoVencida: boolean,
    duracaoMs: number,
  ): void {
    const fim = fimDaTentativa(resultado.estado, {
      falha: resultado.falha,
      servidorSaindo: this.encerrando,
      aprovacaoVencida,
      pedeRevisao: tarefaPedeRevisao(this.banco, tarefa.id),
    });
    const { mensagem, salva } = emTransacao(this.banco, () => ({
      mensagem: concluirMensagem(this.banco, mensagemId, resultado.texto, resultado.estado),
      salva: fecharTentativa(this.banco, {
        tarefaId: tarefa.id,
        fim,
        sessao: resultado.sessao,
        mensagemId,
        gasto: { duracaoMs, uso: resultado.uso ?? null },
      }),
    }));
    this.barramento.publicar({ tipo: 'tarefa_turno_terminado', tarefaId: tarefa.id, mensagem });
    if (salva) this.barramento.publicar({ tipo: 'tarefa_salva', tarefa: tarefaParaContrato(salva) });
    // O bot é lido de novo: a pessoa pode tê-lo editado enquanto a tarefa rodava.
    const bot = obterBot(this.banco, botId);
    if (bot) this.barramento.publicar({ tipo: 'bot_salvo', bot: paraContrato(bot, false) });
  }
}
