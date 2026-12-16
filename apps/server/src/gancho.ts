import { readFileSync } from 'node:fs';
import { request } from 'node:http';
import { Hono } from 'hono';
import { ESPERA_APROVACAO_MS, EsquemaOperacaoGoogle, LIMITES } from '@awikabot/core';
import type { GestorDeAprovacoes } from './aprovacoes';
import type { AcessosDosMotores } from './acessos';
import type { Barramento } from './eventos';
import type { GestorIntegracaoGoogle } from './google';
import { novoToken } from './ids';
import {
  avaliarFerramenta,
  avaliarFerramentaDoDecisor,
  exigeTerminal,
  FERRAMENTA_BUSCA_MCP,
  FERRAMENTA_DA_RESPOSTA,
  FERRAMENTA_MCP_GOOGLE,
  TERMINAL_BLOQUEADO,
} from './politica';

export interface TurnoDeBot {
  funcao?: string;
  botId: string;
  mensagemId: string;
  /** Pasta de trabalho do turno, absoluta: a do bot, na conversa dele, ou a do ambiente, numa tarefa. */
  pasta: string;
  /** A tarefa de que o turno é a tentativa. O pedido de aprovação a leva; a conversa do bot não tem. */
  tarefaId?: string | null;
  /** True quando o bot tem ao menos um serviço Google liberado para usar o servidor MCP fechado. */
  googleHabilitado?: boolean;
}

/**
 * O turno de um decisor: não tem bot nem mensagem, e nada dele vai para um cartão. Quando
 * `pastaDeLeitura` vem preenchida (bot revisor com leitura no ambiente), o gancho deixa passar
 * também a leitura dentro dessa pasta.
 */
export interface TurnoDeDecisor {
  decisor: true;
  pastaDeLeitura: string | null;
}

export type TurnoRegistrado = TurnoDeBot | TurnoDeDecisor;

/** Liga cada turno em curso a um token que só o gancho daquele turno conhece. */
export class Ganchos {
  private readonly turnos = new Map<string, TurnoRegistrado>();
  private readonly cancelamentos = new Map<string, Set<() => void>>();
  private readonly acessos: AcessosDosMotores | undefined;

  constructor(acessos?: AcessosDosMotores) {
    this.acessos = acessos;
  }

  registrar(turno: TurnoDeBot): string {
    const token = novoToken();
    this.acessos?.registrarTurno(token);
    this.turnos.set(token, turno);
    return token;
  }

  /**
   * Um token para o turno de um decisor: sem pasta, só a entrega da resposta passa; com pasta, a
   * leitura dentro dela também passa. Nada vai para um cartão.
   */
  registrarDecisor(pastaDeLeitura: string | null = null): string {
    const token = novoToken();
    this.acessos?.registrarTurno(token);
    this.turnos.set(token, { decisor: true, pastaDeLeitura });
    return token;
  }

  /**
   * Registra uma limpeza para rodar imediatamente quando o turno encerrar (por exemplo, expirar uma
   * aprovação Google pendente para o cartão sair da tela na hora). Se o turno já encerrou, dispara
   * imediatamente.
   */
  aoRemover(token: string, fn: () => void): () => void {
    if (!this.turnos.has(token)) {
      try {
        fn();
      } catch {
        // Limpeza de turno encerrado nunca derruba o chamador.
      }
      return () => {};
    }
    let conjunto = this.cancelamentos.get(token);
    if (!conjunto) {
      conjunto = new Set();
      this.cancelamentos.set(token, conjunto);
    }
    conjunto.add(fn);
    return () => {
      const atual = this.cancelamentos.get(token);
      if (!atual) return;
      atual.delete(fn);
      if (atual.size === 0) this.cancelamentos.delete(token);
    };
  }

  remover(token: string): void {
    this.turnos.delete(token);
    this.acessos?.encerrarTurno(token);
    const ouvintes = this.cancelamentos.get(token);
    if (!ouvintes) return;
    this.cancelamentos.delete(token);
    for (const fn of ouvintes) {
      try {
        fn();
      } catch {
        // Uma limpeza com erro não impede as demais.
      }
    }
  }

  terminalBloqueado(): boolean {
    return this.acessos?.terminalBloqueado() ?? false;
  }

  reservarTerminal(token: string): boolean {
    return this.turnos.has(token) && (this.acessos?.reservarTerminal(token) ?? true);
  }

  obter(token: string): TurnoRegistrado | undefined {
    return this.turnos.get(token);
  }
}

export interface RespostaDoGancho {
  decisao: 'allow' | 'deny';
  motivo: string;
}

export type RespostaGoogleDoTurno = { ok: true; resumo: string } | { ok: false; erro: string };

/** Teto de entrada e saída no canal de turno para operações Google (em bytes UTF-8). */
export const TAMANHO_MAXIMO_PEDIDO_GOOGLE = 64 * 1024;
export const TAMANHO_MAXIMO_RESPOSTA_GOOGLE = 128 * 1024;

/**
 * Onde o gancho do motor pergunta se pode usar uma ferramenta (ou executar uma operação tipada no
 * conector isolado do Google). Este app escuta só em loopback, numa porta que não é publicada. O
 * token do turno deixa pedir uma aprovação; aprovar só quem tem token de aparelho, pela API.
 */
export function criarAppDoGancho(deps: {
  ganchos: Ganchos;
  aprovacoes: GestorDeAprovacoes | null;
  google?: GestorIntegracaoGoogle | null;
  barramento?: Barramento | null;
  prazoAprovacaoGoogleMs?: number;
}): Hono {
  const app = new Hono();

  app.post('/gancho', async (c) => {
    const token = c.req.header('x-awika-turno') ?? '';
    const turno = deps.ganchos.obter(token);
    if (!turno) return c.json<RespostaDoGancho>({ decisao: 'deny', motivo: 'turno desconhecido' }, 401);

    let pedido: Record<string, unknown>;
    try {
      const lido: unknown = await c.req.json();
      if (typeof lido !== 'object' || lido === null) throw new Error('corpo não é objeto');
      pedido = lido as Record<string, unknown>;
    } catch {
      return c.json<RespostaDoGancho>({ decisao: 'deny', motivo: 'pedido ilegível' }, 400);
    }
    if (deps.ganchos.obter(token) !== turno) return c.json<RespostaDoGancho>({ decisao: 'deny', motivo: 'turno encerrado' }, 401);
    const ferramenta = typeof pedido.tool_name === 'string' && pedido.tool_name.length <= LIMITES.ferramenta ? pedido.tool_name : '';
    if (ferramenta === '') return c.json<RespostaDoGancho>({ decisao: 'deny', motivo: 'ferramenta sem nome' }, 400);
    const entrada =
      typeof pedido.tool_input === 'object' && pedido.tool_input !== null ? (pedido.tool_input as Record<string, unknown>) : {};

    if ('decisor' in turno) {
      // O turno de um decisor nunca chega à pessoa nem às aprovações.
      const veredito = avaliarFerramentaDoDecisor(ferramenta, entrada, turno.pastaDeLeitura);
      const motivoPermitido = ferramenta === FERRAMENTA_DA_RESPOSTA ? 'entrega da resposta' : 'leitura dentro da pasta do ambiente';
      return c.json<RespostaDoGancho>(
        veredito.acao === 'permitir' ? { decisao: 'allow', motivo: motivoPermitido } : { decisao: 'deny', motivo: veredito.motivo },
      );
    }

    const veredito = avaliarFerramenta(ferramenta, entrada, turno.pasta, turno.funcao, turno.googleHabilitado === true);
    if (veredito.acao === 'permitir') {
      const motivo =
        ferramenta === FERRAMENTA_MCP_GOOGLE
          ? 'conector Google do bot'
          : ferramenta === FERRAMENTA_BUSCA_MCP
            ? 'descoberta de ferramenta do conector Google'
            : 'leitura dentro da pasta do bot';
      return c.json<RespostaDoGancho>({ decisao: 'allow', motivo });
    }
    if (veredito.acao === 'negar') return c.json<RespostaDoGancho>({ decisao: 'deny', motivo: veredito.motivo });
    const terminal = exigeTerminal(ferramenta);
    if (terminal && deps.ganchos.terminalBloqueado()) return c.json<RespostaDoGancho>({ decisao: 'deny', motivo: TERMINAL_BLOQUEADO });
    if (deps.aprovacoes === null) return c.json<RespostaDoGancho>({ decisao: 'deny', motivo: 'sem pedidos de aprovação neste processo' });

    const decisao = await deps.aprovacoes.pedir({
      botId: turno.botId,
      mensagemId: turno.mensagemId,
      ferramenta,
      resumo: veredito.resumo,
      tarefaId: turno.tarefaId ?? null,
    });
    if (deps.ganchos.obter(token) !== turno) return c.json<RespostaDoGancho>({ decisao: 'deny', motivo: 'turno encerrado' });
    if (decisao === 'aprovar' && terminal && !deps.ganchos.reservarTerminal(token)) {
      return c.json<RespostaDoGancho>({ decisao: 'deny', motivo: TERMINAL_BLOQUEADO });
    }
    return c.json<RespostaDoGancho>(
      decisao === 'aprovar'
        ? { decisao: 'allow', motivo: 'aprovado pela pessoa' }
        : { decisao: 'deny', motivo: 'negado pela pessoa, ou sem resposta a tempo' },
    );
  });

  /**
   * Ponte segura de um turno autenticado para o conector isolado do Google.
   *
   * Fronteiras de segurança:
   * - `botId` vem exclusivamente do token do turno (nunca do corpo), impedindo herança na delegação;
   * - turnos de decisor (juiz/bot revisor) são sempre recusados;
   * - nenhum token OAuth nem resposta bruta do provedor sai daqui (só um resumo fechado e sanitizado);
   * - qualquer operação de escrita ignora `aprovacaoId` vindo do turno, cria um pedido pendente,
   *   publica o evento/aviso para a pessoa decidir por aparelho pareado, bloqueia até a decisão e
   *   consome a aprovação atomicamente uma única vez (cancelando se o turno encerrar antes).
   */
  app.post('/google/executar', async (c) => {
    const token = c.req.header('x-awika-turno') ?? '';
    const turno = deps.ganchos.obter(token);
    if (!turno) return c.json<RespostaGoogleDoTurno>({ ok: false, erro: 'turno_desconhecido' }, 401);
    if ('decisor' in turno) return c.json<RespostaGoogleDoTurno>({ ok: false, erro: 'decisor_sem_google' }, 403);
    if (!deps.google) return c.json<RespostaGoogleDoTurno>({ ok: false, erro: 'integracao_indisponivel' }, 404);

    let bruto: unknown;
    try {
      const texto = await c.req.text();
      if (Buffer.byteLength(texto, 'utf8') > TAMANHO_MAXIMO_PEDIDO_GOOGLE) {
        return c.json<RespostaGoogleDoTurno>({ ok: false, erro: 'pedido_grande_demais' }, 413);
      }
      bruto = JSON.parse(texto);
    } catch {
      return c.json<RespostaGoogleDoTurno>({ ok: false, erro: 'json_invalido' }, 400);
    }
    const validado = EsquemaOperacaoGoogle.safeParse(bruto);
    if (!validado.success) return c.json<RespostaGoogleDoTurno>({ ok: false, erro: 'dados_invalidos' }, 400);
    if (deps.ganchos.obter(token) !== turno) return c.json<RespostaGoogleDoTurno>({ ok: false, erro: 'turno_encerrado' }, 401);

    // Nunca aceita `aprovacaoId` vindo do turno: escrita sempre passa por aprovação humana fresca.
    const pedido = { ...validado.data, aprovacaoId: undefined };

    if (pedido.modo === 'leitura') {
      const execucao = await deps.google.executarOperacao(turno.botId, pedido);
      if (!execucao.ok) return c.json<RespostaGoogleDoTurno>({ ok: false, erro: execucao.erro }, 403);
      return c.json<RespostaGoogleDoTurno>({ ok: true, resumo: execucao.resultado.resumo });
    }

    const pedidoAprovacao = await deps.google.executarOperacao(turno.botId, pedido);
    if (!pedidoAprovacao.ok) return c.json<RespostaGoogleDoTurno>({ ok: false, erro: pedidoAprovacao.erro }, 403);
    const aprovacao = pedidoAprovacao.resultado.aprovacao;
    if (!aprovacao) return c.json<RespostaGoogleDoTurno>({ ok: false, erro: 'aprovacao_invalida' }, 500);

    deps.barramento?.publicar({ tipo: 'google_aprovacao_pedida', aprovacao });

    let encerradoPeloTurno = false;
    const desregistrar = deps.ganchos.aoRemover(token, () => {
      encerradoPeloTurno = true;
      const expirada = deps.google?.expirarAprovacaoPendente(aprovacao.id);
      if (expirada) deps.barramento?.publicar({ tipo: 'google_aprovacao_resolvida', aprovacao: expirada });
    });
    let decisao: 'aprovada' | 'negada' | 'expirada';
    try {
      decisao = await deps.google.aguardarDecisao(aprovacao.id, deps.prazoAprovacaoGoogleMs ?? ESPERA_APROVACAO_MS);
    } finally {
      desregistrar();
    }
    if (encerradoPeloTurno || deps.ganchos.obter(token) !== turno) {
      if (!encerradoPeloTurno) {
        const expirada = deps.google.expirarAprovacaoPendente(aprovacao.id);
        if (expirada) deps.barramento?.publicar({ tipo: 'google_aprovacao_resolvida', aprovacao: expirada });
      }
      return c.json<RespostaGoogleDoTurno>({ ok: false, erro: 'turno_encerrado' }, 401);
    }
    if (decisao !== 'aprovada') {
      if (decisao === 'expirada') {
        deps.barramento?.publicar({ tipo: 'google_aprovacao_resolvida', aprovacao: { ...aprovacao, estado: 'expirada' } });
      }
      return c.json<RespostaGoogleDoTurno>({ ok: false, erro: decisao === 'negada' ? 'aprovacao_negada' : 'aprovacao_expirada' }, 403);
    }

    const execucao = await deps.google.executarOperacao(turno.botId, { ...pedido, aprovacaoId: aprovacao.id });
    if (!execucao.ok) return c.json<RespostaGoogleDoTurno>({ ok: false, erro: execucao.erro }, 403);
    return c.json<RespostaGoogleDoTurno>({ ok: true, resumo: execucao.resultado.resumo });
  });

  return app;
}

/**
 * Quanto o gancho espera o servidor. O servidor responde em até `ESPERA_APROVACAO_MS`; se ele
 * travar, o gancho nega por conta própria antes de o motor cortá-lo, porque um gancho cortado
 * por tempo não bloqueia a ferramenta.
 */
export const PRAZO_DO_PEDIDO_MS = ESPERA_APROVACAO_MS + 30_000;

/**
 * O lado do gancho que o Claude Code executa antes de cada ferramenta (`PreToolUse`):
 * repassa o pedido ao servidor e espera a resposta. Qualquer falha nega, inclusive o silêncio.
 */
export async function executarGancho(
  configuracao: { porta: number; token: string } | null,
  opcoes: { prazoMs?: number; escrever?: (saida: string) => void; lerEntrada?: () => string } = {},
): Promise<void> {
  const escrever = opcoes.escrever ?? ((saida: string) => process.stdout.write(saida));
  let respondido = false;
  const responder = (decisao: 'allow' | 'deny', motivo: string): void => {
    // Uma resposta só: a que chegar depois do prazo, ou depois de um erro, não troca a decisão.
    if (respondido) return;
    respondido = true;
    escrever(
      JSON.stringify({
        hookSpecificOutput: { hookEventName: 'PreToolUse', permissionDecision: decisao, permissionDecisionReason: motivo },
      }),
    );
  };

  if (configuracao === null) {
    responder('deny', 'gancho sem configuração');
    return;
  }
  const { porta, token } = configuracao;

  let entrada = '{}';
  try {
    entrada = (opcoes.lerEntrada ?? (() => readFileSync(0, 'utf8')))() || '{}';
  } catch {
    // Sem entrada, o servidor recebe um pedido vazio e nega.
  }

  await new Promise<void>((fim) => {
    // `node:http` não tem limite de espera por padrão; a pessoa pode levar minutos para responder.
    const pedido = request(
      {
        host: '127.0.0.1',
        port: porta,
        path: '/gancho',
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-awika-turno': token },
      },
      (resposta) => {
        let corpo = '';
        resposta.setEncoding('utf8');
        resposta.on('data', (parte: string) => {
          corpo += parte;
        });
        resposta.on('end', () => {
          try {
            const lido = JSON.parse(corpo) as Partial<RespostaDoGancho>;
            responder(lido.decisao === 'allow' ? 'allow' : 'deny', typeof lido.motivo === 'string' ? lido.motivo : '');
          } catch {
            responder('deny', 'resposta ilegível do servidor');
          }
          fim();
        });
      },
    );
    const relogio = setTimeout(() => {
      responder('deny', 'servidor de aprovação não respondeu a tempo');
      pedido.destroy();
      fim();
    }, opcoes.prazoMs ?? PRAZO_DO_PEDIDO_MS);
    pedido.on('error', () => {
      responder('deny', 'servidor de aprovação fora do ar');
      fim();
    });
    pedido.on('close', () => clearTimeout(relogio));
    pedido.end(entrada);
  });
}

/** O que um driver pergunta ao servidor: uma ferramenta, no vocabulário da política (`politica.ts`). */
export interface ConsultaDeFerramenta {
  ferramenta: string;
  entrada: Record<string, unknown>;
}

/**
 * Um driver que recebe o pedido de aprovação pelo protocolo do motor (o Codex e o Antigravity)
 * pergunta ao servidor pelo mesmo caminho do gancho do Claude Code: a mesma política e o mesmo
 * cartão. Sem gancho, ou com qualquer falha, nega.
 */
export async function consultarServidor(gancho: { porta: number; token: string } | null, consulta: ConsultaDeFerramenta): Promise<boolean> {
  if (gancho === null) return false;
  let saida = '';
  await executarGancho(
    { porta: gancho.porta, token: gancho.token },
    {
      lerEntrada: () => JSON.stringify({ hook_event_name: 'PreToolUse', tool_name: consulta.ferramenta, tool_input: consulta.entrada }),
      escrever: (texto) => {
        saida += texto;
      },
    },
  );
  try {
    const lido = JSON.parse(saida) as { hookSpecificOutput?: { permissionDecision?: unknown } };
    return lido.hookSpecificOutput?.permissionDecision === 'allow';
  } catch {
    return false;
  }
}

/**
 * Chama `POST /google/executar` no servidor do gancho em loopback. Usado pelo subcomando
 * `google-executar` (local ou dentro do contêiner) e pelo repasse do `motor-isolado.ts` no host.
 * Falha sempre fechado e nunca deixa passar campos fora do formato `{ ok, resumo | erro }`.
 */
export async function chamarGoogleNoServidor(
  configuracao: { porta: number; token: string } | null,
  corpo: string,
  opcoes: { prazoMs?: number } = {},
): Promise<{ status: number; resposta: RespostaGoogleDoTurno }> {
  if (configuracao === null) {
    return { status: 401, resposta: { ok: false, erro: 'gancho_sem_configuracao' } };
  }
  if (Buffer.byteLength(corpo, 'utf8') > TAMANHO_MAXIMO_PEDIDO_GOOGLE) {
    return { status: 413, resposta: { ok: false, erro: 'pedido_grande_demais' } };
  }

  return await new Promise<{ status: number; resposta: RespostaGoogleDoTurno }>((fim) => {
    let concluido = false;
    const encerrar = (status: number, resposta: RespostaGoogleDoTurno): void => {
      if (concluido) return;
      concluido = true;
      fim({ status, resposta });
    };

    const pedido = request(
      {
        host: '127.0.0.1',
        port: configuracao.porta,
        path: '/google/executar',
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-awika-turno': configuracao.token },
      },
      (resposta) => {
        const codigo = typeof resposta.statusCode === 'number' && resposta.statusCode >= 200 && resposta.statusCode <= 599
          ? resposta.statusCode
          : 502;
        const partes: Buffer[] = [];
        let bytes = 0;
        resposta.on('data', (parte: Buffer | string) => {
          const bloco = Buffer.isBuffer(parte) ? parte : Buffer.from(parte, 'utf8');
          bytes += bloco.length;
          if (bytes > TAMANHO_MAXIMO_RESPOSTA_GOOGLE) {
            encerrar(502, { ok: false, erro: 'resposta_grande_demais' });
            pedido.destroy();
            return;
          }
          partes.push(bloco);
        });
        resposta.on('end', () => {
          try {
            const lido = JSON.parse(Buffer.concat(partes).toString('utf8')) as Record<string, unknown>;
            if (lido && typeof lido === 'object') {
              if (lido.ok === true && typeof lido.resumo === 'string') {
                encerrar(codigo, { ok: true, resumo: lido.resumo });
                return;
              }
              if (lido.ok === false && typeof lido.erro === 'string' && lido.erro.length > 0) {
                encerrar(codigo, { ok: false, erro: lido.erro });
                return;
              }
            }
          } catch {
            // Resposta ilegível cai abaixo como falha fechada.
          }
          encerrar(502, { ok: false, erro: 'resposta_invalida' });
        });
      },
    );

    const relogio = setTimeout(() => {
      encerrar(504, { ok: false, erro: 'servidor_google_sem_resposta' });
      pedido.destroy();
    }, opcoes.prazoMs ?? PRAZO_DO_PEDIDO_MS);
    pedido.on('error', () => {
      encerrar(502, { ok: false, erro: 'servidor_google_indisponivel' });
    });
    pedido.on('close', () => clearTimeout(relogio));
    pedido.end(corpo);
  });
}

/**
 * Subcomando `google-executar`: lê a operação JSON pela entrada padrão, encaminha ao canal do
 * gancho em loopback e imprime apenas `{ ok, resumo | erro }` na saída padrão.
 */
export async function executarGoogleCli(
  configuracao: { porta: number; token: string } | null,
  opcoes: { prazoMs?: number; escrever?: (saida: string) => void; lerEntrada?: () => string } = {},
): Promise<boolean> {
  const escrever = opcoes.escrever ?? ((saida: string) => process.stdout.write(saida));
  let entrada = '';
  try {
    entrada = (opcoes.lerEntrada ?? (() => readFileSync(0, 'utf8')))();
  } catch {
    escrever(`${JSON.stringify({ ok: false, erro: 'entrada_indisponivel' })}\n`);
    return false;
  }
  const { resposta } = await chamarGoogleNoServidor(configuracao, entrada, { prazoMs: opcoes.prazoMs });
  escrever(`${JSON.stringify(resposta)}\n`);
  return resposta.ok;
}
