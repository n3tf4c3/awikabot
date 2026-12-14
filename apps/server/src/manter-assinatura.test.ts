import { EventEmitter } from 'node:events';
import { PassThrough } from 'node:stream';
import { afterEach, expect, it, vi } from 'vitest';
import { INTERVALO_CODEX, manterAssinatura } from './manter-assinatura';

const cli = vi.hoisted(() => ({ spawnSync: vi.fn(), spawn: vi.fn(), stat: vi.fn() }));
vi.mock('node:child_process', () => ({ spawn: cli.spawn, spawnSync: cli.spawnSync }));
vi.mock('node:fs', async original => ({ ...await original<typeof import('node:fs')>(), lstatSync: cli.stat }));
afterEach(() => { vi.resetAllMocks(); });

it('o Claude 2.1.330 recebe a opção global antes de auth e só devolve uma classe de estado', async () => {
  cli.spawnSync.mockReturnValue({ status: 0, stdout: JSON.stringify({ loggedIn: true, authMethod: 'claude.ai', email: 'privado' }) });
  expect(await manterAssinatura('claude-code', {})).toBe('ok');
  expect(cli.spawnSync).toHaveBeenCalledExactlyOnceWith('claude', ['--setting-sources=user', 'auth', 'status', '--json'],
    expect.objectContaining({ stdio: ['ignore', 'pipe', 'ignore'], timeout: 25_000 }));
});

it('o Antigravity consulta apenas os modelos e um erro não pede nova autorização', async () => {
  cli.spawnSync.mockReturnValue({ status: 1, stderr: 'privado' });
  expect(await manterAssinatura('antigravity', {})).toBe('indisponivel');
  expect(cli.spawnSync).toHaveBeenCalledExactlyOnceWith('agy', ['models'], expect.objectContaining({ stdio: 'ignore' }));
});

it.each([
  [0, false, { result: { account: { type: 'chatgpt', email: 'privado' } } }, 'ok'],
  [INTERVALO_CODEX, true, { result: { account: { type: 'chatgpt' } } }, 'ok'],
  [INTERVALO_CODEX, true, { result: { account: null } }, 'recusado'],
  [INTERVALO_CODEX, true, { error: { message: 'privado' } }, 'indisponivel'],
] as const)('Codex com idade %i, refreshToken %s e resposta %o', async (idade, renovar, resposta, classe) => {
  cli.stat.mockReturnValue({ mtimeMs: Date.now() - idade });
  const filho = Object.assign(new EventEmitter(), { stdout: new PassThrough(), stdin: new PassThrough() });
  cli.spawn.mockReturnValue(filho);
  const enviados: unknown[] = [];
  filho.stdin.on('data', linha => {
    const evento = JSON.parse(linha.toString());
    enviados.push(evento);
    if (evento.id === 1) filho.stdout.write('{"id":1,"result":{}}\n');
    if (evento.id === 2) filho.stdout.write(JSON.stringify({ id: 2, ...resposta }) + '\n');
  });
  filho.stdin.once('end', () => filho.emit('close', 0));
  expect(await manterAssinatura('codex', {})).toBe(classe);
  expect(enviados).toEqual([
    expect.objectContaining({ method: 'initialize' }),
    { method: 'initialized', params: {} },
    { id: 2, method: 'account/read', params: { refreshToken: renovar } },
  ]);
});
