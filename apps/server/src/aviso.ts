import { ESPERA_APROVACAO_MS, type Aprovacao, type AprovacaoGoogle, type Tarefa } from '@awikabot/core';
import type { Banco } from './banco';
import { obterBot } from './bots';
import { enderecosDeAviso, esquecerEnderecoDeAviso } from './dispositivos';
import { tarefaEsperaAPessoaNaRevisao } from './pendencias';

/** Onde o serviço de push da Expo recebe os avisos, que ele entrega à Apple e ao Google. */
export const ENDERECO_DO_SERVICO_DA_EXPO = 'https://exp.host/--/api/v2/push/send';

/** O canal de avisos do Android que o app cria; um aviso sem canal cai no padrão, mais discreto. */
export const CANAL_DE_APROVACOES = 'aprovacoes';

/**
 * Por quanto tempo o serviço de push tenta entregar o aviso de uma revisão. A tarefa espera a pessoa
 * sem prazo; passado um dia, quem a mostra é a lista de pendências, com o app aberto.
 */
export const VALIDADE_DO_AVISO_DA_REVISAO_MS = 24 * 60 * 60_000;

/** Quanto o servidor espera o serviço de push responder. O aviso é melhor esforço: nada espera por ele. */
const PRAZO_DO_SERVICO_MS = 10_000;

/** O serviço da Expo aceita até cem avisos por pedido. */
const AVISOS_POR_PEDIDO = 100;

/** Quantos pedidos de aprovação são avisados ao mesmo tempo. Cada um manda os lotes dele em sequência. */
const ENVIOS_SIMULTANEOS = 2;

/**
 * Quantos pedidos esperam a vez de ser avisados. Passado disso, o aviso do pedido novo é descartado:
 * o pedido segue na lista de pendentes do app, que é o caminho de recuperação.
 */
const ESPERA_MAXIMA = 50;

/** Um aviso, na forma que o serviço da Expo recebe. */
export interface MensagemDeAviso {
  to: string;
  title: string;
  body: string;
  /** Só ids: o do bot, para o toque abrir a conversa dele, e o da tarefa, no aviso de uma revisão. */
  data: { botId: string; tarefaId?: string };
  sound: 'default';
  priority: 'high';
  channelId: string;
  /** Segundos: depois do prazo do pedido, o aviso não serve mais e não precisa chegar. */
  ttl: number;
}

/** O que muda de um aviso para outro: o resto é igual em todos. */
type TextoDoAviso = Pick<MensagemDeAviso, 'title' | 'body' | 'data' | 'ttl'>;

export type Buscar = (endereco: string, pedido: RequestInit) => Promise<Response>;

/**
 * Avisa os aparelhos pareados de que um bot pede aprovação, ou de que uma tarefa espera a revisão
 * da pessoa, pelo serviço de push da Expo, para o aviso chegar com o app fechado. O aviso vai a um
 * terceiro e aparece na tela de bloqueio: leva só o nome do bot e ids, para o toque abrir a
 * conversa. O pedido, a ferramenta e o comando ficam no servidor, e também o título da tarefa, a
 * entrega e o que o juiz disse; quem decide lê tudo no cartão ou na tarefa.
 *
 * É melhor esforço: uma falha do serviço não muda nada no pedido, que segue à espera no app.
 * O endereço que o serviço diz não existir mais é esquecido.
 *
 * Os avisos passam por uma fila só: no máximo `ENVIOS_SIMULTANEOS` saindo ao mesmo tempo e
 * `ESPERA_MAXIMA` esperando. Com o serviço lento, os avisos não abrem pedidos sem teto a ele; o do
 * pedido que venceu enquanto esperava não sai, porque já não há o que aprovar, nem o da tarefa que
 * deixou de esperar a pessoa.
 */
export class AvisoPush {
  private readonly banco: Banco;
  private readonly endereco: string;
  private readonly buscar: Buscar;
  private readonly prazoMs: number;
  private readonly agora: () => number;
  private readonly simultaneos: number;
  private readonly esperaMaxima: number;
  private emAndamento = 0;
  /** Quem espera a vez. Quem termina passa a vaga direto ao primeiro da fila. */
  private readonly esperando: (() => void)[] = [];

  constructor(deps: {
    banco: Banco;
    endereco?: string;
    buscar?: Buscar;
    prazoMs?: number;
    /** Relógio, para o teste vencer um pedido que espera na fila. */
    agora?: () => number;
    simultaneos?: number;
    esperaMaxima?: number;
  }) {
    this.banco = deps.banco;
    this.endereco = deps.endereco ?? ENDERECO_DO_SERVICO_DA_EXPO;
    this.buscar = deps.buscar ?? ((endereco, pedido) => fetch(endereco, pedido));
    this.prazoMs = deps.prazoMs ?? PRAZO_DO_SERVICO_MS;
    this.agora = deps.agora ?? Date.now;
    this.simultaneos = deps.simultaneos ?? ENVIOS_SIMULTANEOS;
    this.esperaMaxima = deps.esperaMaxima ?? ESPERA_MAXIMA;
  }

  /** Nunca rejeita. Devolve quantos avisos o serviço aceitou, para o teste e o log. */
  async avisarPedido(aprovacao: Aprovacao | AprovacaoGoogle): Promise<number> {
    return this.avisar(
      aprovacao.botId,
      (nome) => ({
        title: `${nome} pede aprovação`,
        body: 'Abra o awikabot para ver o pedido e decidir.',
        data: { botId: aprovacao.botId },
        ttl: Math.floor(ESPERA_APROVACAO_MS / 1000),
      }),
      // O pedido que venceu enquanto esperava a vez já não tem o que aprovar.
      (esperou) => !esperou || this.agora() < aprovacao.criadaEm + ESPERA_APROVACAO_MS,
    );
  }

  /**
   * Avisa que a revisão de uma tarefa parou na pessoa. Como o do pedido: nunca rejeita, e leva só o
   * nome do bot que a executou e os ids do bot e da tarefa. O título da tarefa, a entrega e o que o
   * juiz disse não saem do servidor.
   */
  async avisarRevisao(tarefa: Pick<Tarefa, 'id' | 'botId'>): Promise<number> {
    return this.avisar(
      tarefa.botId,
      (nome) => ({
        title: `${nome} espera a sua revisão`,
        body: 'Abra o awikabot para ver a entrega e decidir.',
        data: { botId: tarefa.botId, tarefaId: tarefa.id },
        ttl: Math.floor(VALIDADE_DO_AVISO_DA_REVISAO_MS / 1000),
      }),
      // A tarefa que a pessoa já moveu ou arquivou, ou que nem chegou a ser gravada, não espera ninguém.
      () => tarefaEsperaAPessoaNaRevisao(this.banco, tarefa.id),
    );
  }

  /** A fila comum aos avisos: espera a vez, confere se o aviso ainda vale e o manda. */
  private async avisar(botId: string, texto: (nomeDoBot: string) => TextoDoAviso, aindaVale: (esperou: boolean) => boolean): Promise<number> {
    const vez = await this.vez();
    if (vez === 'fila_cheia') {
      console.error('aviso push: a fila de avisos está cheia; um aviso foi descartado');
      return 0;
    }
    try {
      // Com o servidor saindo, o banco pode já ter fechado: nada mais sai.
      if (!this.banco.isOpen || !aindaVale(vez === 'esperou')) return 0;
      return await this.avisarAgora(botId, texto);
    } finally {
      this.liberar();
    }
  }

  /** Ocupa uma vaga: na hora, depois de esperar na fila, ou nenhuma, com a fila cheia. */
  private async vez(): Promise<'na_hora' | 'esperou' | 'fila_cheia'> {
    if (this.emAndamento < this.simultaneos) {
      this.emAndamento += 1;
      return 'na_hora';
    }
    if (this.esperando.length >= this.esperaMaxima) return 'fila_cheia';
    // A vaga chega já ocupada: quem a libera não a devolve à contagem.
    await new Promise<void>((vez) => this.esperando.push(vez));
    return 'esperou';
  }

  private liberar(): void {
    const proximo = this.esperando.shift();
    if (proximo) proximo();
    else this.emAndamento -= 1;
  }

  private async avisarAgora(botId: string, texto: (nomeDoBot: string) => TextoDoAviso): Promise<number> {
    const destinos = enderecosDeAviso(this.banco);
    if (destinos.length === 0) return 0;
    const doAviso = texto(obterBot(this.banco, botId)?.nome ?? 'Um bot');
    // O canal é o mesmo nos dois avisos: é o único que o app cria, e um canal que ele não conhece
    // cairia no padrão do Android, mais discreto.
    const mensagem = (destino: { endereco: string }): MensagemDeAviso => ({
      to: destino.endereco,
      title: doAviso.title,
      body: doAviso.body,
      data: doAviso.data,
      sound: 'default',
      priority: 'high',
      channelId: CANAL_DE_APROVACOES,
      ttl: doAviso.ttl,
    });
    let aceitos = 0;
    for (let inicio = 0; inicio < destinos.length; inicio += AVISOS_POR_PEDIDO) {
      // Com o servidor saindo, o banco pode já ter fechado: os lotes que faltam não saem.
      if (!this.banco.isOpen) break;
      // Cada lote confere de novo quem ainda vale: o aparelho revogado enquanto o lote anterior ia
      // ao serviço não recebe, e o endereço que mudou de aparelho não vai ao antigo.
      const ativos = new Set(enderecosDeAviso(this.banco).map((destino) => `${destino.dispositivoId} ${destino.endereco}`));
      const doLote = destinos
        .slice(inicio, inicio + AVISOS_POR_PEDIDO)
        .filter((destino) => ativos.has(`${destino.dispositivoId} ${destino.endereco}`));
      if (doLote.length === 0) continue;
      aceitos += await this.enviar(doLote.map(mensagem), doLote);
    }
    return aceitos;
  }

  private async enviar(lote: MensagemDeAviso[], destinos: { dispositivoId: string; endereco: string }[]): Promise<number> {
    let resposta: Response;
    try {
      resposta = await this.buscar(this.endereco, {
        method: 'POST',
        headers: { accept: 'application/json', 'content-type': 'application/json' },
        body: JSON.stringify(lote),
        signal: AbortSignal.timeout(this.prazoMs),
      });
    } catch (erro) {
      // Sem o endereço de aviso nem o conteúdo no log: só a classe do erro.
      console.error(`aviso push: o serviço não respondeu (${erro instanceof Error ? erro.name : 'erro desconhecido'})`);
      return 0;
    }
    if (!resposta.ok) {
      console.error(`aviso push: o serviço recusou o pedido (status ${resposta.status})`);
      return 0;
    }
    let corpo: unknown;
    try {
      corpo = await resposta.json();
    } catch {
      console.error('aviso push: a resposta do serviço não é JSON');
      return 0;
    }
    const recibos = (corpo as { data?: unknown } | null)?.data;
    if (!Array.isArray(recibos)) return 0;
    let aceitos = 0;
    recibos.forEach((recibo: unknown, indice) => {
      const destino = destinos[indice];
      if (!destino || typeof recibo !== 'object' || recibo === null) return;
      const { status, details } = recibo as { status?: unknown; details?: { error?: unknown } };
      if (status === 'ok') {
        aceitos += 1;
      } else if (details?.error === 'DeviceNotRegistered') {
        // O app foi desinstalado ou o aparelho não recebe mais: o endereço não serve para nada.
        // Com o servidor saindo, o banco pode já ter fechado: fica para o próximo aviso.
        if (this.banco.isOpen) esquecerEnderecoDeAviso(this.banco, destino.dispositivoId, destino.endereco);
      } else {
        console.error(`aviso push: um aviso foi recusado (${typeof details?.error === 'string' ? details.error : 'sem motivo'})`);
      }
    });
    return aceitos;
  }
}
