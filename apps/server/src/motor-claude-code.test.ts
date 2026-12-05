// O driver do Claude Code contra um `claude` de mentira: o que acontece quando o processo não
// atende o pedido de parada.
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';
import { abrirBanco } from './banco';
import { criarBot } from './bots';
import { listarMensagens } from './conversa';
import { Barramento } from './eventos';
import { avisoDeBotSemChave, comAcesso, type PedidoMotor } from './motor';
import { criarMotorClaudeCode, prepararChamada, usoDoResultado } from './motor-claude-code';
import { GestorDeTurnos } from './turnos';

const CLAUDE = fileURLToPath(new URL('./claude-de-mentira.ts', import.meta.url));
const raiz = mkdtempSync(path.join(os.tmpdir(), 'awika-claude-'));

const vivo = (pid: number): boolean => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

/** Os processos que o `claude` de mentira deixou, para o teste conferir e, no fim, não deixar nada para trás. */
const deixados: number[] = [];
afterAll(() => {
  for (const pid of deixados) if (vivo(pid)) process.kill(pid, 'SIGKILL');
  rmSync(raiz, { recursive: true, force: true });
});

const esperar = async (condicao: () => boolean, limiteMs = 5000): Promise<void> => {
  const fim = Date.now() + limiteMs;
  while (!condicao() && Date.now() < fim) await new Promise((ok) => setTimeout(ok, 10));
  expect(condicao()).toBe(true);
};

describe('acesso escolhido no turno do Claude Code', () => {
  const pedido: Pick<PedidoMotor, 'instrucoes' | 'modelo' | 'esforco' | 'sessao' | 'gancho' | 'saida' | 'ajusteDeAmbiente'> = {
    instrucoes: '',
    modelo: null,
    esforco: null,
    sessao: null,
    gancho: null,
  };
  const partida = { ambiente: { HOME: '/casa', ANTHROPIC_API_KEY: 'chave-do-ambiente' }, ganchoGerenciado: true };

  it('a chave guardada chega ao processo em ANTHROPIC_API_KEY, sem ir para a linha de comando', () => {
    const { args, ambiente } = prepararChamada({ ...pedido, ajusteDeAmbiente: { definir: { ANTHROPIC_API_KEY: 'chave-guardada' }, tirar: [] } }, partida);
    expect(ambiente).toEqual({ HOME: '/casa', ANTHROPIC_API_KEY: 'chave-guardada' });
    expect(args.join(' ')).not.toContain('chave-guardada');
    // O ambiente da partida não muda: o turno seguinte começa dele de novo.
    expect(partida.ambiente.ANTHROPIC_API_KEY).toBe('chave-do-ambiente');
  });

  it('com a assinatura escolhida, a chave do ambiente da partida não chega; sem escolha, chega como antes', () => {
    expect(prepararChamada({ ...pedido, ajusteDeAmbiente: { definir: {}, tirar: ['ANTHROPIC_API_KEY'] } }, partida).ambiente).toEqual({ HOME: '/casa' });
    expect(prepararChamada(pedido, partida).ambiente).toEqual(partida.ambiente);
  });

  it('o motor com acesso leva a cada pedido o ajuste do motor do pedido', () => {
    const vistos: { motor: string; ajuste: PedidoMotor['ajusteDeAmbiente'] }[] = [];
    const motor = comAcesso(
      (recebido) => {
        vistos.push({ motor: recebido.motor, ajuste: recebido.ajusteDeAmbiente });
        return { parar: () => {}, fim: Promise.resolve({ estado: 'completa', texto: '', sessao: null }) };
      },
      (id) => (id === 'codex' ? { definir: { CODEX_HOME: '/acessos/codex' }, tirar: [] } : undefined),
    );
    const base = { pasta: '/bot', texto: 'oi', instrucoes: '', modelo: null, esforco: null, sessao: null, gancho: null, aoTexto: () => {} };
    motor({ ...base, motor: 'codex' });
    motor({ ...base, motor: 'claude-code' });
    expect(vistos).toEqual([
      { motor: 'codex', ajuste: { definir: { CODEX_HOME: '/acessos/codex' }, tirar: [] } },
      { motor: 'claude-code', ajuste: undefined },
    ]);
  });

  it('o motor com acesso pergunta pelo acesso do bot, e o do juiz, que não tem bot, vai como nulo', () => {
    const perguntas: [string, string | null][] = [];
    const motor = comAcesso(
      () => ({ parar: () => {}, fim: Promise.resolve({ estado: 'completa', texto: '', sessao: null }) }),
      (id, acesso) => {
        perguntas.push([id, acesso]);
        return undefined;
      },
    );
    const base = { motor: 'claude-code', pasta: '/bot', texto: 'oi', instrucoes: '', modelo: null, esforco: null, sessao: null, gancho: null, aoTexto: () => {} };
    motor({ ...base, acesso: 'chave' });
    motor({ ...base, acesso: null });
    motor(base);
    expect(perguntas).toEqual([
      ['claude-code', 'chave'],
      ['claude-code', null],
      ['claude-code', null],
    ]);
  });

  it('o bot da chave sem chave guardada não sobe o motor: o turno falha com o aviso, e a sessão fica', async () => {
    let subiu = 0;
    const trechos: string[] = [];
    const motor = comAcesso(
      () => {
        subiu += 1;
        return { parar: () => {}, fim: Promise.resolve({ estado: 'completa', texto: '', sessao: null }) };
      },
      () => 'sem_chave',
    );
    const turno = motor({
      motor: 'codex',
      acesso: 'chave',
      pasta: '/bot',
      texto: 'oi',
      instrucoes: '',
      modelo: null,
      esforco: null,
      sessao: 'sessao-de-antes',
      gancho: null,
      aoTexto: (trecho) => trechos.push(trecho),
    });
    turno.parar();
    const fim = await turno.fim;
    expect(subiu).toBe(0);
    expect(fim).toEqual({ estado: 'falhou', texto: avisoDeBotSemChave('codex'), sessao: 'sessao-de-antes' });
    expect(trechos).toEqual([avisoDeBotSemChave('codex')]);
    expect(fim.texto).toContain('chave de API');
  });
});

describe('o gasto que o Claude Code informa no fim do turno', () => {
  /** O fim de um turno como o stream-json o descreve: o custo no evento e os tokens em `usage`. */
  const resultado = { type: 'result', subtype: 'success', is_error: false, result: 'feito', session_id: 's', duration_ms: 1200, num_turns: 2 };

  it('lê o custo e os tokens, e soma à entrada os tokens gravados em cache e os lidos dele', () => {
    expect(
      usoDoResultado({
        ...resultado,
        total_cost_usd: 0.0421,
        usage: { input_tokens: 12, cache_creation_input_tokens: 300, cache_read_input_tokens: 4000, output_tokens: 85, service_tier: 'standard' },
      }),
    ).toEqual({ custoUsd: 0.0421, tokensEntrada: 4312, tokensSaida: 85 });
    // Sem os campos de cache, a entrada é só a que o evento diz.
    expect(usoDoResultado({ ...resultado, total_cost_usd: 0, usage: { input_tokens: 7, output_tokens: 0 } })).toEqual({
      custoUsd: 0,
      tokensEntrada: 7,
      tokensSaida: 0,
    });
    expect(usoDoResultado({ ...resultado, usage: { input_tokens: 7, cache_read_input_tokens: null, output_tokens: 3 } })).toEqual({
      custoUsd: null,
      tokensEntrada: 7,
      tokensSaida: 3,
    });
  });

  it('cada campo é lido sozinho: o que falta, ou não é número que sirva, fica nulo sem tirar os outros', () => {
    expect(usoDoResultado({ ...resultado, total_cost_usd: 0.5 })).toEqual({ custoUsd: 0.5, tokensEntrada: null, tokensSaida: null });
    expect(usoDoResultado({ ...resultado, usage: { output_tokens: 9 } })).toEqual({ custoUsd: null, tokensEntrada: null, tokensSaida: 9 });
    expect(usoDoResultado({ ...resultado, total_cost_usd: '0.5', usage: { input_tokens: 3, output_tokens: '9' } })).toEqual({
      custoUsd: null,
      tokensEntrada: 3,
      tokensSaida: null,
    });
    // O campo de cache que veio e não é um inteiro não negativo deixa a entrada sem número: a soma sem ele diria menos.
    for (const emCache of [-1, 1.5, '40', Number.NaN, {}]) {
      expect(usoDoResultado({ ...resultado, total_cost_usd: 1, usage: { input_tokens: 3, cache_read_input_tokens: emCache, output_tokens: 2 } }), String(emCache)).toEqual({
        custoUsd: 1,
        tokensEntrada: null,
        tokensSaida: 2,
      });
    }
  });

  it('sem nada que se aproveite, o turno não informa gasto', () => {
    expect(usoDoResultado(resultado)).toBeNull();
    expect(usoDoResultado({ ...resultado, usage: null })).toBeNull();
    expect(usoDoResultado({ ...resultado, usage: 'muito' })).toBeNull();
    for (const invalido of [-0.01, Number.NaN, Number.POSITIVE_INFINITY, '1', null, true, [1]]) {
      const lido = usoDoResultado({ ...resultado, total_cost_usd: invalido, usage: { input_tokens: invalido, output_tokens: invalido } });
      expect(lido, String(invalido)).toBeNull();
    }
    // Token não vem em fração nem acima do que um inteiro guarda sem perder.
    expect(usoDoResultado({ ...resultado, usage: { input_tokens: 1.5, output_tokens: 2 ** 60 } })).toBeNull();
  });

  /** Um turno pelo driver, com o `claude` de mentira pondo no evento `result` os campos dados. */
  const rodar = async (aMais: Record<string, unknown> | null) => {
    const motor = criarMotorClaudeCode({
      binario: process.execPath,
      prefixo: [CLAUDE],
      ambiente: { ...process.env, ...(aMais ? { CLAUDE_DE_MENTIRA_RESULTADO: JSON.stringify(aMais) } : {}) } as Record<string, string>,
      ganchoGerenciado: false,
    });
    return motor({ motor: 'claude-code', pasta: raiz, texto: 'oi', instrucoes: '', modelo: null, esforco: null, sessao: null, gancho: null, aoTexto: () => {} }).fim;
  };

  it('o driver entrega o gasto com o resultado do turno, e não inventa um quando o motor não o informa', async () => {
    const comGasto = await rodar({ total_cost_usd: 0.0125, usage: { input_tokens: 10, cache_creation_input_tokens: 5, cache_read_input_tokens: 20, output_tokens: 4 } });
    expect(comGasto).toEqual({ estado: 'completa', texto: 'sem esquema', sessao: 'sessao-de-mentira', uso: { custoUsd: 0.0125, tokensEntrada: 35, tokensSaida: 4 } });

    const semGasto = await rodar(null);
    expect(semGasto).toEqual({ estado: 'completa', texto: 'sem esquema', sessao: 'sessao-de-mentira' });
    expect('uso' in semGasto).toBe(false);

    const invalido = await rodar({ total_cost_usd: -3, usage: { input_tokens: 'dez', output_tokens: -1 } });
    expect('uso' in invalido).toBe(false);

    // O turno que termina com erro gastou do mesmo jeito.
    const comErro = await rodar({ is_error: true, total_cost_usd: 0.5, usage: { input_tokens: 1, output_tokens: 1 } });
    expect(comErro).toMatchObject({ estado: 'falhou', uso: { custoUsd: 0.5, tokensEntrada: 1, tokensSaida: 1 } });
  });
});

describe('motor do Claude Code', () => {
  it('o processo que ignora a parada é morto no prazo, com o que abriu, e o turno fecha com o que chegou', async () => {
    const registro = path.join(raiz, 'registro.json');
    const motor = criarMotorClaudeCode({
      binario: process.execPath,
      prefixo: [CLAUDE],
      ambiente: { ...process.env, CLAUDE_DE_MENTIRA_TEIMOSO: '1', CLAUDE_DE_MENTIRA_REGISTRO: registro } as Record<string, string>,
      ganchoGerenciado: false,
      prazoDaParadaMs: 300,
    });
    const banco = abrirBanco(':memory:');
    const barramento = new Barramento();
    const turnos = new GestorDeTurnos({ banco, barramento, motor, limite: 1, pastaDosBots: raiz });
    const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });

    // A parada é pedida quando o primeiro trecho chega: o processo já está de pé e ignorando o sinal.
    barramento.assinar(undefined, ({ evento }) => {
      if (evento.tipo === 'texto') turnos.parar(bot.id);
    });
    expect(turnos.iniciar(bot, 'oi').ok).toBe(true);
    await esperar(() => !turnos.ativo(bot.id));

    // A vaga voltou, e a resposta ficou com o que tinha chegado, como parada.
    const resposta = listarMensagens(banco, bot.id, null, 10).mensagens.at(-1);
    expect(resposta).toMatchObject({ papel: 'bot', estado: 'parada', texto: 'até aqui' });
    const outro = criarBot(banco, { nome: 'Outro', instrucoes: '', modelo: null });
    expect(turnos.ativo(outro.id)).toBe(false);

    // Nem o processo do motor nem o que ele abriu ficaram vivos.
    const { claude, neto } = JSON.parse(readFileSync(registro, 'utf8')) as { claude: number; neto: number };
    deixados.push(claude, neto);
    await esperar(() => !vivo(claude) && !vivo(neto));
    banco.close();
  });
});
