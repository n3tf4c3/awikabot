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
import { criarMotorClaudeCode, prepararChamada } from './motor-claude-code';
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
