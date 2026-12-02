import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { EsquemaListaAcessos, MOTOR_PADRAO } from '@awikabot/core';
import { AcessosDosMotores } from './acessos';
import { CATALOGO, MOTOR_ANTIGRAVITY, MOTOR_CODEX } from './catalogo';
import { ajustarAmbiente } from './motor';

const raiz = mkdtempSync(path.join(os.tmpdir(), 'awikabot-acessos-'));
afterAll(() => {
  rmSync(raiz, { recursive: true, force: true });
});

/**
 * Um `codex login --with-api-key` de mentira: lê a chave da entrada padrão e grava o login por chave
 * em `CODEX_HOME`, como o de verdade. Anota os argumentos, para o teste conferir que a chave não vai
 * neles. `FALSO_LOGIN=falha` sai com erro sem gravar nada.
 */
const loginDeMentira = path.join(raiz, 'codex-login-de-mentira.mjs');
writeFileSync(
  loginDeMentira,
  `import { appendFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
appendFileSync(process.env.FALSO_REGISTRO, JSON.stringify({ argumentos: process.argv.slice(2), chaveNoAmbiente: 'OPENAI_API_KEY' in process.env || 'CODEX_API_KEY' in process.env }) + '\\n');
let chave = '';
process.stdin.on('data', (pedaco) => { chave += pedaco; });
process.stdin.on('end', () => {
  if (process.env.FALSO_LOGIN === 'falha') process.exit(1);
  writeFileSync(path.join(process.env.CODEX_HOME, 'auth.json'), JSON.stringify({ auth_mode: 'apikey', OPENAI_API_KEY: chave.trim() }));
});
`,
);

let rodada = 0;
/** Um servidor com a pasta do usuário dos motores, o Codex na pasta de sempre e a pasta dos acessos. */
function montar(opcoes: { loginDaConta?: boolean; loginDoCodex?: 'falha' } = {}) {
  rodada += 1;
  const base = path.join(raiz, `rodada-${rodada}`);
  const casa = path.join(base, 'casa');
  const casaDoCodex = path.join(casa, 'codex');
  mkdirSync(casaDoCodex, { recursive: true });
  const registro = path.join(base, 'registro-do-login.txt');
  writeFileSync(registro, '');
  if (opcoes.loginDaConta) {
    mkdirSync(path.join(casa, '.claude'), { recursive: true });
    writeFileSync(path.join(casa, '.claude', '.credentials.json'), '{"conta":"de mentira"}');
    writeFileSync(path.join(casaDoCodex, 'auth.json'), JSON.stringify({ auth_mode: 'chatgpt', OPENAI_API_KEY: null, tokens: { id_token: 'x' } }));
  }
  const ambienteDoCodex: Record<string, string> = {
    HOME: casa,
    CODEX_HOME: casaDoCodex,
    FALSO_REGISTRO: registro,
    // Uma chave do Codex posta no ambiente do servidor não chega ao login por chave.
    OPENAI_API_KEY: 'chave-do-ambiente-do-servidor',
  };
  if (opcoes.loginDoCodex) ambienteDoCodex.FALSO_LOGIN = opcoes.loginDoCodex;
  const acessos = new AcessosDosMotores({
    pasta: path.join(base, 'acessos'),
    catalogo: CATALOGO,
    ambientes: { [MOTOR_PADRAO]: { HOME: casa }, [MOTOR_CODEX]: ambienteDoCodex, [MOTOR_ANTIGRAVITY]: { HOME: casa } },
    codex: { binario: process.execPath, prefixo: [loginDeMentira] },
  });
  return { acessos, base, casaDoCodex, registro, pasta: path.join(base, 'acessos') };
}

const CHAVE = 'sk-ant-chave-de-teste-0123456789';

describe('acesso dos motores', () => {
  it('lista os motores de agente do catálogo, pela assinatura, sem chave e sem mexer no ambiente', () => {
    const { acessos } = montar({ loginDaConta: true });
    const lista = EsquemaListaAcessos.parse({ acessos: acessos.listar() });
    expect(lista.acessos.map((acesso) => [acesso.motor, acesso.modo, acesso.chaveGuardada])).toEqual([
      [MOTOR_PADRAO, 'assinatura', false],
      [MOTOR_CODEX, 'assinatura', false],
      [MOTOR_ANTIGRAVITY, 'assinatura', false],
    ]);
    expect(lista.acessos.find((acesso) => acesso.motor === MOTOR_ANTIGRAVITY)?.pronto).toBe(false);
    // Nada escolhido: o motor roda com o ambiente da partida, como antes desta escolha existir.
    for (const motor of [MOTOR_PADRAO, MOTOR_CODEX, MOTOR_ANTIGRAVITY]) expect(acessos.ajusteDoTurno(motor)).toBeUndefined();
  });

  it('diz se o login da conta existe, sem lê-lo; o do Antigravity o servidor não sabe conferir', () => {
    const comLogin = montar({ loginDaConta: true }).acessos.listar();
    const semLogin = montar().acessos.listar();
    const assinatura = (lista: typeof comLogin, motor: string) => lista.find((acesso) => acesso.motor === motor)?.assinatura;
    if (process.platform !== 'darwin') {
      expect(assinatura(comLogin, MOTOR_PADRAO)).toBe('conectada');
      expect(assinatura(semLogin, MOTOR_PADRAO)).toBe('ausente');
    }
    expect(assinatura(comLogin, MOTOR_CODEX)).toBe('conectada');
    expect(assinatura(semLogin, MOTOR_CODEX)).toBe('ausente');
    expect(assinatura(comLogin, MOTOR_ANTIGRAVITY)).toBe('desconhecida');
  });

  it('a chave só vale como modo depois de guardada, e guardá-la não troca o modo', async () => {
    const { acessos, pasta } = montar();
    expect(acessos.escolher(MOTOR_PADRAO, 'chave')).toBe('sem_chave');
    const guardado = await acessos.guardarChave(MOTOR_PADRAO, CHAVE);
    expect(guardado).toMatchObject({ motor: MOTOR_PADRAO, modo: 'assinatura', chaveGuardada: true });
    expect(JSON.stringify(guardado)).not.toContain(CHAVE);
    const arquivo = path.join(pasta, `chave-${MOTOR_PADRAO}`);
    expect(readFileSync(arquivo, 'utf8').trim()).toBe(CHAVE);
    if (process.platform !== 'win32') expect(statSync(arquivo).mode & 0o777).toBe(0o600);
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO)).toBeUndefined();
  });

  it('com a chave escolhida, ela chega ao processo; com a assinatura escolhida, a variável sai', async () => {
    const { acessos } = montar();
    await acessos.guardarChave(MOTOR_PADRAO, CHAVE);
    expect(acessos.escolher(MOTOR_PADRAO, 'chave')).toMatchObject({ acesso: { modo: 'chave' }, mudou: true });
    const ambienteDaPartida = { HOME: '/casa', ANTHROPIC_API_KEY: 'chave-do-ambiente-do-servidor' };
    expect(ajustarAmbiente(ambienteDaPartida, acessos.ajusteDoTurno(MOTOR_PADRAO))).toEqual({ HOME: '/casa', ANTHROPIC_API_KEY: CHAVE });

    expect(acessos.escolher(MOTOR_PADRAO, 'assinatura')).toMatchObject({ acesso: { modo: 'assinatura', chaveGuardada: true }, mudou: true });
    expect(ajustarAmbiente(ambienteDaPartida, acessos.ajusteDoTurno(MOTOR_PADRAO))).toEqual({ HOME: '/casa' });
    // A escolha do mesmo modo de novo não muda nada.
    expect(acessos.escolher(MOTOR_PADRAO, 'assinatura')).toMatchObject({ mudou: false });
  });

  it('a chave do Antigravity vai em GEMINI_API_KEY, e a de um motor não chega ao outro', async () => {
    const { acessos } = montar();
    await acessos.guardarChave(MOTOR_ANTIGRAVITY, 'AIza-chave-do-gemini-de-teste');
    acessos.escolher(MOTOR_ANTIGRAVITY, 'chave');
    expect(acessos.ajusteDoTurno(MOTOR_ANTIGRAVITY)).toEqual({ definir: { GEMINI_API_KEY: 'AIza-chave-do-gemini-de-teste' }, tirar: [] });
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO)).toBeUndefined();
  });

  it('apagar a chave em uso volta o motor para a assinatura', async () => {
    const { acessos, pasta } = montar();
    await acessos.guardarChave(MOTOR_PADRAO, CHAVE);
    acessos.escolher(MOTOR_PADRAO, 'chave');
    expect(acessos.apagarChave(MOTOR_PADRAO)).toMatchObject({ acesso: { modo: 'assinatura', chaveGuardada: false }, mudou: true });
    expect(existsSync(path.join(pasta, `chave-${MOTOR_PADRAO}`))).toBe(false);
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO)).toEqual({ definir: {}, tirar: ['ANTHROPIC_API_KEY'] });
  });

  it('a chave escolhida que sumiu do disco não vale: o motor roda pela assinatura, e a lista diz isso', async () => {
    const { acessos, pasta } = montar();
    await acessos.guardarChave(MOTOR_PADRAO, CHAVE);
    acessos.escolher(MOTOR_PADRAO, 'chave');
    rmSync(path.join(pasta, `chave-${MOTOR_PADRAO}`));
    expect(acessos.acesso(MOTOR_PADRAO)).toMatchObject({ modo: 'assinatura', chaveGuardada: false });
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO)).toEqual({ definir: {}, tirar: ['ANTHROPIC_API_KEY'] });
  });

  it('o Codex com chave roda noutra pasta, com o login por chave gravado pelo próprio Codex; o da conta fica intacto', async () => {
    const { acessos, casaDoCodex, registro, pasta } = montar({ loginDaConta: true });
    const loginDaConta = readFileSync(path.join(casaDoCodex, 'auth.json'), 'utf8');
    const guardado = await acessos.guardarChave(MOTOR_CODEX, 'sk-proj-chave-de-teste-0123456789');
    expect(guardado).toMatchObject({ motor: MOTOR_CODEX, chaveGuardada: true, assinatura: 'conectada' });
    // A chave foi pela entrada padrão, nunca pela linha de comando, e a do ambiente do servidor não chegou.
    expect(JSON.parse(readFileSync(registro, 'utf8'))).toEqual({ argumentos: ['login', '--with-api-key'], chaveNoAmbiente: false });
    expect(readFileSync(path.join(casaDoCodex, 'auth.json'), 'utf8')).toBe(loginDaConta);

    acessos.escolher(MOTOR_CODEX, 'chave');
    expect(acessos.ajusteDoTurno(MOTOR_CODEX)).toEqual({
      definir: { CODEX_HOME: path.join(pasta, 'codex') },
      tirar: ['CODEX_API_KEY', 'OPENAI_API_KEY'],
    });
    acessos.escolher(MOTOR_CODEX, 'assinatura');
    expect(acessos.ajusteDoTurno(MOTOR_CODEX)).toEqual({ definir: {}, tirar: ['CODEX_API_KEY', 'OPENAI_API_KEY'] });
  });

  it('o login por chave do Codex que falha não guarda nada', async () => {
    const { acessos, pasta } = montar({ loginDoCodex: 'falha' });
    expect(await acessos.guardarChave(MOTOR_CODEX, 'sk-proj-chave-de-teste-0123456789')).toBe('falhou');
    expect(acessos.acesso(MOTOR_CODEX)).toMatchObject({ chaveGuardada: false });
    expect(existsSync(path.join(pasta, 'codex', 'auth.json'))).toBe(false);
  });

  it('motor fora do catálogo, ou que não é de agente, não existe aqui', async () => {
    const { acessos, pasta } = montar();
    expect(acessos.escolher('../fora', 'assinatura')).toBe('nao_encontrado');
    expect(await acessos.guardarChave('nao-existe', CHAVE)).toBe('nao_encontrado');
    expect(acessos.apagarChave('nao-existe')).toBe('nao_encontrado');
    expect(existsSync(pasta)).toBe(false);
  });

  it('um arquivo de modos estragado vale como nada escolhido', () => {
    const { acessos, pasta } = montar();
    mkdirSync(pasta, { recursive: true });
    writeFileSync(path.join(pasta, 'modos.json'), '{ isto não é json');
    expect(acessos.acesso(MOTOR_PADRAO)).toMatchObject({ modo: 'assinatura' });
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO)).toBeUndefined();
    writeFileSync(path.join(pasta, 'modos.json'), JSON.stringify({ [MOTOR_PADRAO]: 'outra-coisa' }));
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO)).toBeUndefined();
  });
});

describe('acesso do bot sobre o do motor', () => {
  it('o bot sem escolha segue o motor; o que escolheu roda com o dele, com a chave guardada para o motor', async () => {
    const { acessos } = montar();
    await acessos.guardarChave(MOTOR_PADRAO, CHAVE);
    // Motor sem escolha nenhuma: o bot sem escolha roda com o ambiente da partida, como sempre.
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO, null)).toBeUndefined();
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO, 'chave')).toEqual({ definir: { ANTHROPIC_API_KEY: CHAVE }, tirar: [] });
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO, 'assinatura')).toEqual({ definir: {}, tirar: ['ANTHROPIC_API_KEY'] });

    // Motor na chave: o bot da assinatura não leva a chave.
    acessos.escolher(MOTOR_PADRAO, 'chave');
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO, null)).toEqual({ definir: { ANTHROPIC_API_KEY: CHAVE }, tirar: [] });
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO, 'assinatura')).toEqual({ definir: {}, tirar: ['ANTHROPIC_API_KEY'] });
    // A escolha do bot não muda a do motor.
    expect(acessos.acesso(MOTOR_PADRAO)).toMatchObject({ modo: 'chave' });
  });

  it('o bot que pede a chave sem chave guardada não recebe o ajuste da assinatura: recebe sem_chave', async () => {
    const { acessos } = montar();
    for (const motor of [MOTOR_PADRAO, MOTOR_CODEX, MOTOR_ANTIGRAVITY]) expect(acessos.ajusteDoTurno(motor, 'chave')).toBe('sem_chave');
    // A chave de um motor não serve ao bot de outro.
    await acessos.guardarChave(MOTOR_ANTIGRAVITY, 'AIza-chave-do-gemini-de-teste');
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO, 'chave')).toBe('sem_chave');
    // O motor que perdeu a chave escolhida volta para a assinatura; o bot que a pede, não.
    await acessos.guardarChave(MOTOR_PADRAO, CHAVE);
    acessos.escolher(MOTOR_PADRAO, 'chave');
    acessos.apagarChave(MOTOR_PADRAO);
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO, null)).toEqual({ definir: {}, tirar: ['ANTHROPIC_API_KEY'] });
    expect(acessos.ajusteDoTurno(MOTOR_PADRAO, 'chave')).toBe('sem_chave');
  });

  it('no Codex, o bot da chave roda na pasta da chave com o motor na assinatura, e o da assinatura na de sempre com o motor na chave', async () => {
    const { acessos, pasta } = montar({ loginDaConta: true });
    await acessos.guardarChave(MOTOR_CODEX, 'sk-proj-chave-de-teste-0123456789');
    const pelaChave = { definir: { CODEX_HOME: path.join(pasta, 'codex') }, tirar: ['CODEX_API_KEY', 'OPENAI_API_KEY'] };
    const pelaAssinatura = { definir: {}, tirar: ['CODEX_API_KEY', 'OPENAI_API_KEY'] };
    expect(acessos.ajusteDoTurno(MOTOR_CODEX, 'chave')).toEqual(pelaChave);
    acessos.escolher(MOTOR_CODEX, 'chave');
    expect(acessos.ajusteDoTurno(MOTOR_CODEX, 'assinatura')).toEqual(pelaAssinatura);
    expect(acessos.ajusteDoTurno(MOTOR_CODEX, null)).toEqual(pelaChave);
  });

  it('o acesso que vale para o bot é o dele, ou o do motor', async () => {
    const { acessos } = montar();
    expect(acessos.acessoEfetivo(MOTOR_CODEX, null)).toBe('assinatura');
    expect(acessos.acessoEfetivo(MOTOR_CODEX, 'assinatura')).toBe('assinatura');
    // O bot que pede a chave conta como chave mesmo sem ela: a conversa dele ficou na pasta da chave.
    expect(acessos.acessoEfetivo(MOTOR_CODEX, 'chave')).toBe('chave');
    await acessos.guardarChave(MOTOR_CODEX, 'sk-proj-chave-de-teste-0123456789');
    acessos.escolher(MOTOR_CODEX, 'chave');
    expect(acessos.acessoEfetivo(MOTOR_CODEX, null)).toBe('chave');
    expect(acessos.acessoEfetivo(MOTOR_CODEX, 'assinatura')).toBe('assinatura');
    expect(acessos.acessoEfetivo('nao-existe', 'chave')).toBeNull();
  });
});
