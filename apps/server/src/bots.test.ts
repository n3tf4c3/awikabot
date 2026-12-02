// O bot de antes do motor por bot: o banco de uma versão anterior, aberto por esta, e o catálogo.
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, rmSync } from 'node:fs';
import { afterAll, describe, expect, it } from 'vitest';
import { EsquemaBot, EsquemaCatalogo, MOTOR_PADRAO } from '@awikabot/core';
import { abrirBanco, VERSAO_DO_ESQUEMA } from './banco';
import { criarBot, editarBot, esquecerSessoesDoMotor, gravarSessaoMotor, listarBots, obterBot, paraContrato } from './bots';
import { CATALOGO, esforcoValido, MOTOR_ANTIGRAVITY, MOTOR_CODEX, motorDoCatalogo, motorParaCriarBot } from './catalogo';
import { Barramento } from './eventos';
import type { Motor, PedidoMotor } from './motor';
import { GestorDeTurnos } from './turnos';

const pasta = mkdtempSync(path.join(os.tmpdir(), 'awikabot-bots-'));
afterAll(() => {
  rmSync(pasta, { recursive: true, force: true });
});

/** As duas migrações publicadas antes do motor por bot. */
const VERSAO_SEM_MOTOR = 2;

describe('bot criado antes do motor por bot', () => {
  it('continua igual depois da migração, no motor padrão e com o esforço padrão', async () => {
    const arquivo = path.join(pasta, 'antigo.db');
    const antigo = abrirBanco(arquivo, VERSAO_SEM_MOTOR);
    // Como a versão anterior gravava: sem as colunas novas.
    antigo
      .prepare('INSERT INTO bots (id, nome, instrucoes, modelo, sessao_motor, criado_em, atualizado_em) VALUES (?, ?, ?, ?, ?, ?, ?)')
      .run('abcdefgh12345678', 'Antigo', 'Seja breve.', 'sonnet', 'sessao-antiga', 10, 20);
    antigo.close();

    const banco = abrirBanco(arquivo);
    expect((banco.prepare('PRAGMA user_version').get() as { user_version: number }).user_version).toBe(VERSAO_DO_ESQUEMA);
    const bot = obterBot(banco, 'abcdefgh12345678');
    expect(bot).toEqual({
      id: 'abcdefgh12345678',
      nome: 'Antigo',
      instrucoes: 'Seja breve.',
      modelo: 'sonnet',
      motor: MOTOR_PADRAO,
      esforco: null,
      cor: null,
      acesso: null,
      sessaoMotor: 'sessao-antiga',
      criadoEm: 10,
      atualizadoEm: 20,
    });
    expect(EsquemaBot.parse(paraContrato(bot!, false))).toEqual({
      id: 'abcdefgh12345678',
      nome: 'Antigo',
      instrucoes: 'Seja breve.',
      modelo: 'sonnet',
      motor: MOTOR_PADRAO,
      esforco: null,
      cor: null,
      acesso: null,
      criadoEm: 10,
      atualizadoEm: 20,
      turnoAtivo: false,
      tarefaAtiva: null,
    });

    // O turno dele leva ao motor o que levava antes: o mesmo modelo, a mesma sessão, nenhum esforço.
    const pedidos: PedidoMotor[] = [];
    const motor: Motor = (pedido) => {
      pedidos.push(pedido);
      return { parar: () => {}, fim: Promise.resolve({ estado: 'completa', texto: 'ok', sessao: pedido.sessao }) };
    };
    const turnos = new GestorDeTurnos({ banco, barramento: new Barramento(), motor, limite: 1, pastaDosBots: pasta });
    expect(turnos.iniciar(bot!, 'oi').ok).toBe(true);
    expect(pedidos[0]).toMatchObject({ modelo: 'sonnet', esforco: null, sessao: 'sessao-antiga', instrucoes: 'Seja breve.' });
    while (turnos.ativo(bot!.id)) await new Promise((ok) => setTimeout(ok, 5));
    banco.close();
  });
});

describe('motor e esforço gravados', () => {
  it('o motor fica o da criação e a edição muda só o esforço', () => {
    const banco = abrirBanco(':memory:');
    const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null, motor: 'claude-code', esforco: 'high' });
    expect(obterBot(banco, bot.id)).toMatchObject({ motor: 'claude-code', esforco: 'high' });
    expect(editarBot(banco, bot.id, { esforco: null })).toMatchObject({ motor: 'claude-code', esforco: null });
    expect(editarBot(banco, bot.id, { nome: 'Outro' })).toMatchObject({ esforco: null });
    expect(listarBots(banco).map((item) => item.motor)).toEqual(['claude-code']);
    banco.close();
  });

  it('sem motor nem esforço na entrada, grava os padrões', () => {
    const banco = abrirBanco(':memory:');
    expect(criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null })).toMatchObject({ motor: MOTOR_PADRAO, esforco: null, acesso: null });
    banco.close();
  });
});

describe('acesso gravado no bot', () => {
  /** As seis migrações publicadas antes do acesso por bot. */
  const VERSAO_SEM_ACESSO = 6;

  it('o bot de antes fica sem escolha, e o turno dele não leva acesso nenhum ao motor', async () => {
    const arquivo = path.join(pasta, 'sem-acesso.db');
    const antigo = abrirBanco(arquivo, VERSAO_SEM_ACESSO);
    antigo
      .prepare('INSERT INTO bots (id, nome, instrucoes, modelo, motor, esforco, sessao_motor, criado_em, atualizado_em) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)')
      .run('abcdefgh12345678', 'Antigo', '', null, MOTOR_CODEX, 'high', 'sessao-antiga', 10, 20);
    antigo.close();

    const banco = abrirBanco(arquivo);
    const bot = obterBot(banco, 'abcdefgh12345678');
    expect(bot).toMatchObject({ motor: MOTOR_CODEX, esforco: 'high', acesso: null, sessaoMotor: 'sessao-antiga' });
    const pedidos: PedidoMotor[] = [];
    const motor: Motor = (pedido) => {
      pedidos.push(pedido);
      return { parar: () => {}, fim: Promise.resolve({ estado: 'completa', texto: 'ok', sessao: pedido.sessao }) };
    };
    const turnos = new GestorDeTurnos({ banco, barramento: new Barramento(), motor, limite: 1, pastaDosBots: pasta });
    expect(turnos.iniciar(bot!, 'oi').ok).toBe(true);
    expect(pedidos[0]).toMatchObject({ motor: MOTOR_CODEX, acesso: null, sessao: 'sessao-antiga' });
    while (turnos.ativo(bot!.id)) await new Promise((ok) => setTimeout(ok, 5));
    banco.close();
  });

  it('a criação e a edição gravam o acesso, a edição que não fala dele o mantém, e o turno o leva ao motor', async () => {
    const banco = abrirBanco(':memory:');
    const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null, acesso: 'chave' });
    expect(obterBot(banco, bot.id)).toMatchObject({ acesso: 'chave' });
    expect(editarBot(banco, bot.id, { nome: 'Outro' })).toMatchObject({ acesso: 'chave' });
    expect(editarBot(banco, bot.id, { acesso: 'assinatura' })).toMatchObject({ nome: 'Outro', acesso: 'assinatura' });
    expect(EsquemaBot.parse(paraContrato(obterBot(banco, bot.id)!, false)).acesso).toBe('assinatura');

    const pedidos: PedidoMotor[] = [];
    const motor: Motor = (pedido) => {
      pedidos.push(pedido);
      return { parar: () => {}, fim: Promise.resolve({ estado: 'completa', texto: 'ok', sessao: pedido.sessao }) };
    };
    const turnos = new GestorDeTurnos({ banco, barramento: new Barramento(), motor, limite: 1, pastaDosBots: pasta });
    expect(turnos.iniciar(obterBot(banco, bot.id)!, 'oi').ok).toBe(true);
    expect(pedidos[0]?.acesso).toBe('assinatura');
    while (turnos.ativo(bot.id)) await new Promise((ok) => setTimeout(ok, 5));

    expect(editarBot(banco, bot.id, { acesso: null })).toMatchObject({ acesso: null });
    banco.close();
  });

  it('o banco recusa um acesso que não é a assinatura nem a chave', () => {
    const banco = abrirBanco(':memory:');
    const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
    expect(() => banco.prepare("UPDATE bots SET acesso = 'gratis' WHERE id = ?").run(bot.id)).toThrow(/CHECK/);
    banco.close();
  });

  it('a troca de acesso do motor esquece só a sessão dos bots que o seguem', () => {
    const banco = abrirBanco(':memory:');
    const novo = (nome: string, motor: string, acesso?: 'assinatura' | 'chave') => {
      const bot = criarBot(banco, { nome, instrucoes: '', modelo: null, motor, acesso });
      gravarSessaoMotor(banco, bot.id, `sessao-de-${nome}`);
      return bot.id;
    };
    const segue = novo('segue', MOTOR_CODEX);
    const proprio = novo('proprio', MOTOR_CODEX, 'assinatura');
    const deOutroMotor = novo('claude', MOTOR_PADRAO);
    expect(esquecerSessoesDoMotor(banco, MOTOR_CODEX)).toBe(1);
    expect([segue, proprio, deOutroMotor].map((id) => obterBot(banco, id)?.sessaoMotor)).toEqual([null, 'sessao-de-proprio', 'sessao-de-claude']);
    banco.close();
  });
});

describe('catálogo', () => {
  it('passa no esquema do contrato, com o Claude Code e o Codex prontos e o Antigravity ainda não', () => {
    expect(EsquemaCatalogo.parse(CATALOGO)).toEqual(CATALOGO);
    expect(motorParaCriarBot(MOTOR_PADRAO)?.nome).toBe('Claude Code');
    expect(CATALOGO.motores.map((motor) => [motor.id, motor.pronto])).toEqual([
      [MOTOR_PADRAO, true],
      [MOTOR_CODEX, true],
      [MOTOR_ANTIGRAVITY, false],
    ]);
    // Não pronto, o Antigravity só aceita bot num servidor que o põe em prova.
    expect(motorParaCriarBot(MOTOR_ANTIGRAVITY)).toBeNull();
    expect(motorParaCriarBot(MOTOR_ANTIGRAVITY, CATALOGO, [MOTOR_ANTIGRAVITY])?.nome).toBe('Antigravity');
  });

  it('cria bot num motor não pronto só no servidor que o põe em prova', () => {
    const catalogo = { motores: CATALOGO.motores.map((motor) => (motor.id === MOTOR_CODEX ? { ...motor, pronto: false } : motor)) };
    expect(motorParaCriarBot(MOTOR_CODEX)?.nome).toBe('Codex');
    expect(motorParaCriarBot(MOTOR_CODEX, catalogo)).toBeNull();
    expect(motorParaCriarBot(MOTOR_CODEX, catalogo, [MOTOR_CODEX])?.nome).toBe('Codex');
    expect(motorParaCriarBot('desconhecido', CATALOGO, ['desconhecido'])).toBeNull();
  });

  it('não deixa criar bot em motor desconhecido, não pronto ou que não é agente', () => {
    const base = motorDoCatalogo(MOTOR_PADRAO)!;
    const catalogo = {
      motores: [
        { ...base, id: 'em-prova', pronto: false },
        { ...base, id: 'juiz', familia: 'decisor' as const },
      ],
    };
    expect(motorParaCriarBot('desconhecido')).toBeNull();
    expect(motorParaCriarBot('em-prova', catalogo)).toBeNull();
    expect(motorParaCriarBot('juiz', catalogo)).toBeNull();
  });

  it('o esforço vale se for o padrão ou se o motor o lista', () => {
    const motor = motorDoCatalogo(MOTOR_PADRAO)!;
    expect(motor.esforcos.map((esforco) => esforco.id)).toEqual(['low', 'medium', 'high', 'xhigh', 'max']);
    expect(esforcoValido(motor, null)).toBe(true);
    expect(esforcoValido(motor, 'max')).toBe(true);
    expect(esforcoValido(motor, 'turbo')).toBe(false);
    expect(esforcoValido({ ...motor, esforcos: [] }, 'high')).toBe(false);
  });
});
