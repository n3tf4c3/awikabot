import type { ModoDeAcesso } from '@awikabot/core';

/** Como um driver lança o servidor MCP stdio fechado do conector Google (`mcp-google`). */
export interface ComandoMcpGoogle {
  command: string;
  args: readonly string[];
}

/** O que o servidor entrega a um motor para rodar um turno. */
export interface PedidoMotor {
  /** Identidade interna da sessão isolada. Decisores não têm sessão persistente. */
  escopo?: { botId: string; tarefaId: string | null; somenteLeitura?: boolean };
  /** O motor gravado no bot, que escolhe o driver. */
  motor: string;
  /**
   * O acesso gravado no bot. Sem ele, ou com `null`, o turno segue o acesso escolhido para o motor:
   * é o caso do bot que não escolheu e o do juiz.
   */
  acesso?: ModoDeAcesso | null;
  /** Pasta de trabalho do bot. */
  pasta: string;
  texto: string;
  /** Somente na entrada dos motores reais. Nunca vai no histórico público nem nos argumentos. */
  contextoPrivado?: string;
  instrucoes: string;
  modelo: string | null;
  /** Esforço do motor; `null` é o padrão dele. */
  esforco: string | null;
  /** Sessão do motor a retomar, para o bot lembrar da conversa. */
  sessao: string | null;
  /**
   * Como o motor pergunta ao servidor se pode usar uma ferramenta. Com `null`, o motor
   * nega tudo o que pediria aprovação.
   */
  gancho: Gancho | null;
  aoTexto: (trecho: string) => void;
  /**
   * Turno de decisão (juiz ou bot revisor): resposta final presa a este esquema (JSON Schema). Sem
   * `permitirLeitura`, o turno roda sem ferramentas; com ela, o driver que a suporta (Claude Code)
   * libera só leitura dentro da pasta do turno, ainda sob o gancho. O driver devolve a resposta
   * crua em `estruturada`; quem confere contra o esquema é quem perguntou.
   */
  saida?: { esquema: Record<string, unknown>; permitirLeitura?: boolean };
  /**
   * Habilita o servidor MCP stdio fechado do conector Google (`mcp-google`) neste turno.
   * Só vale em turnos de bot com ao menos um serviço Google liberado; nunca em turnos de decisor.
   */
  mcpGoogle?: boolean;
  /**
   * O acesso escolhido para o motor (`acessos.ts`), aplicado sobre o ambiente que o driver recebeu
   * na partida. Sem ele, o motor roda com esse ambiente como está.
   */
  ajusteDeAmbiente?: AjusteDeAmbiente;
}

/** O que muda no ambiente do processo do motor num turno: variáveis postas e variáveis tiradas. */
export interface AjusteDeAmbiente {
  definir: Readonly<Record<string, string>>;
  tirar: readonly string[];
}

/** O ambiente do processo do motor com o ajuste do turno. O ambiente recebido não muda. */
export function ajustarAmbiente(base: Readonly<Record<string, string>>, ajuste: AjusteDeAmbiente | undefined): Record<string, string> {
  const ambiente = { ...base };
  if (!ajuste) return ambiente;
  // No Windows nomes de ambiente são insensíveis à caixa. Remova também variantes
  // de uma variável que será substituída antes de entregar o mapa ao processo.
  const trocar = new Set([...ajuste.tirar, ...Object.keys(ajuste.definir)].map((nome) => nome.toUpperCase()));
  for (const nome of Object.keys(ambiente)) if (trocar.has(nome.toUpperCase())) delete ambiente[nome];
  return { ...ambiente, ...ajuste.definir };
}

/**
 * O ajuste de um turno: o do acesso que vale para ele, nenhum (o ambiente da partida), ou
 * `sem_chave`, quando o bot pede a chave de API e não há chave guardada para o motor dele.
 */
export type AjusteDoTurno = AjusteDeAmbiente | undefined | 'sem_chave';

/** O que a conversa mostra quando o bot roda pela chave de API e a chave do motor dele não está guardada. */
export function avisoDeBotSemChave(motor: string): string {
  return `Este bot roda pela chave de API, e não há chave guardada para o motor "${motor}". Guarde a chave do motor ou troque o acesso do bot.`;
}

/**
 * Um motor que leva a cada turno o ajuste de ambiente do acesso que vale para ele: o do bot, se ele
 * escolheu um, ou o do motor. Os turnos dos bots e os do juiz passam por ele: ninguém monta o pedido
 * sem o acesso. O bot que pede a chave sem chave guardada não roda pela assinatura no lugar dela:
 * o turno falha, com a resposta dizendo por quê, e nada sobe.
 */
export function comAcesso(motor: Motor, ajusteDoTurno: (motor: string, acesso: ModoDeAcesso | null) => AjusteDoTurno): Motor {
  return (pedido) => {
    const ajuste = ajusteDoTurno(pedido.motor, pedido.acesso ?? null);
    if (ajuste === 'sem_chave') {
      const texto = avisoDeBotSemChave(pedido.motor);
      pedido.aoTexto(texto);
      return { parar: () => {}, fim: Promise.resolve({ estado: 'falhou', texto, sessao: pedido.sessao }) };
    }
    return motor({ ...pedido, ajusteDeAmbiente: ajuste });
  };
}

export interface Gancho {
  /** Linha de comando que o motor executa antes de cada ferramenta. */
  comando: string;
  /** Porta, em loopback, onde o servidor atende o gancho. */
  porta: number;
  /** Identifica o turno. Dá direito a pedir aprovação, não a aprovar. */
  token: string;
}

/**
 * O que um turno gastou, como o motor informou no fim dele. Cada campo é `null` quando o motor não o
 * informa. O custo é a conta do próprio motor, em dólares: numa assinatura é uma estimativa dele, não
 * um valor cobrado. Os tokens de entrada são tudo o que o turno mandou ao modelo, com os lidos e os
 * gravados em cache dentro, num número só.
 */
export interface UsoDoMotor {
  custoUsd: number | null;
  tokensEntrada: number | null;
  tokensSaida: number | null;
}

/** Um custo que o motor informou: número finito e não negativo. Qualquer outra coisa é `null`. */
export function custoInformado(valor: unknown): number | null {
  return typeof valor === 'number' && Number.isFinite(valor) && valor >= 0 ? valor : null;
}

/** Uma contagem de tokens que o motor informou: inteiro não negativo. Qualquer outra coisa é `null`. */
export function tokensInformados(valor: unknown): number | null {
  return typeof valor === 'number' && Number.isSafeInteger(valor) && valor >= 0 ? valor : null;
}

/**
 * O uso de um turno como ele entra na conta de uma tarefa: cada campo conferido de novo, venha de
 * que driver vier, e `null` se nenhum sobrou. Quem soma não confia no que não conferiu.
 */
export function usoConferido(uso: UsoDoMotor | null | undefined): UsoDoMotor | null {
  if (!uso) return null;
  const conferido = {
    custoUsd: custoInformado(uso.custoUsd),
    tokensEntrada: tokensInformados(uso.tokensEntrada),
    tokensSaida: tokensInformados(uso.tokensSaida),
  };
  return conferido.custoUsd === null && conferido.tokensEntrada === null && conferido.tokensSaida === null ? null : conferido;
}

export interface ResultadoMotor {
  /** Sinal interno dos drivers para a tela de acesso, sem texto do provedor. */
  loginRecusado?: true;
  /** Motivo público e fechado, sem diagnósticos da CLI. */
  falha?: 'login_claude' | 'chave_claude' | 'formato_skill';
  estado: 'completa' | 'parada' | 'falhou';
  texto: string;
  sessao: string | null;
  /** Num turno de decisão, a resposta final como o motor a entregou: objeto, texto ou nada. */
  estruturada?: unknown;
  /** O que o turno gastou, se o motor informou alguma coisa. Sem o campo, nada foi informado. */
  uso?: UsoDoMotor;
}

export interface TurnoEmCurso {
  parar: () => void;
  /** Sempre resolve, nunca rejeita. */
  fim: Promise<ResultadoMotor>;
}

export type Motor = (pedido: PedidoMotor) => TurnoEmCurso;

/**
 * Um motor que entrega cada turno ao driver do motor do bot. Um bot cujo motor este servidor não
 * sabe rodar recebe uma resposta que diz isso, marcada como falha; nada roda.
 */
export function despacharPorMotor(motores: Readonly<Record<string, Motor>>): Motor {
  return (pedido) => {
    const motor = Object.hasOwn(motores, pedido.motor) ? motores[pedido.motor] : undefined;
    if (motor) return motor(pedido.contextoPrivado
      ? { ...pedido, texto: pedido.contextoPrivado + '\n\nPedido atual\n' + pedido.texto }
      : pedido);
    const texto = `Este servidor não roda o motor "${pedido.motor}".`;
    pedido.aoTexto(texto);
    return { parar: () => {}, fim: Promise.resolve({ estado: 'falhou', texto, sessao: pedido.sessao }) };
  };
}
