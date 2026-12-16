import { EventEmitter } from 'node:events';
import { existsSync, writeFileSync } from 'node:fs';
import { PassThrough } from 'node:stream';
import { afterEach, expect, it, vi } from 'vitest';
import { diagnosticarDebugDoClaude, INTERVALO_CODEX, manterAssinatura } from './manter-assinatura';

const cli = vi.hoisted(() => ({ spawnSync: vi.fn(), spawn: vi.fn(), stat: vi.fn() }));
vi.mock('node:child_process', () => ({ spawn: cli.spawn, spawnSync: cli.spawnSync }));
vi.mock('node:fs', async original => ({ ...await original<typeof import('node:fs')>(), lstatSync: cli.stat }));
afterEach(() => { vi.resetAllMocks(); });

function extrairDebugFile(args: string[]): string {
  const flag = args.find(a => a.startsWith('--debug-file='));
  expect(flag).toBeDefined();
  return flag!.slice('--debug-file='.length);
}

it('o Claude 2.1.330 recebe as opções globais antes de auth e só devolve uma classe de estado', async () => {
  cli.stat.mockReturnValue({ ino: 10n, ctimeNs: 1n, mtimeNs: 1n, size: 200n });
  cli.spawnSync.mockReturnValue({ status: 0, stdout: JSON.stringify({ loggedIn: true, authMethod: 'claude.ai', email: 'privado' }) });
  expect(await manterAssinatura('claude-code', {})).toBe('ok');
  expect(cli.spawnSync).toHaveBeenCalledTimes(1);
  const [bin, args, opts] = cli.spawnSync.mock.calls[0]!;
  expect(bin).toBe('claude');
  expect(args.slice(1)).toEqual(['--setting-sources=user', 'auth', 'status', '--json']);
  expect(extrairDebugFile(args)).toContain('awika-claude-auth-');
  expect(opts).toEqual(expect.objectContaining({ stdio: ['ignore', 'pipe', 'ignore'], timeout: 25_000 }));
});

it('diagnosticarDebugDoClaude separa falha de refresh, perfil 401 e erros não bloqueantes', () => {
  expect(diagnosticarDebugDoClaude('2026-12-16 [ERROR] OAuth refresh failed (expected): Request failed with status code 403')).toBe('refresh_falhou');
  expect(diagnosticarDebugDoClaude('2026-12-16 [ERROR] "AxiosError: [url=https://platform.claude.com/v1/oauth/token,status=500] AxiosError: Request failed with status code 500"')).toBe('refresh_falhou');
  expect(diagnosticarDebugDoClaude('2026-12-16 [ERROR] OAuth refresh failed (expected): getaddrinfo EAI_AGAIN platform.claude.com')).toBe('refresh_falhou');
  expect(diagnosticarDebugDoClaude('2026-12-16 [ERROR] Failed to fetch oauth profile from OAuth token: [REDACTED] Request failed with status code 401')).toBe('perfil_nao_autorizado');
  expect(diagnosticarDebugDoClaude('2026-12-16 [ERROR] Failed to fetch oauth profile from OAuth token: [REDACTED] Request failed with status code 403')).toBe('ok');
  expect(diagnosticarDebugDoClaude('2026-12-16 [ERROR] "AxiosError: [url=https://api.anthropic.com/api/oauth/profile,status=500]"')).toBe('ok');
  expect(diagnosticarDebugDoClaude('2026-12-16 [ERROR] Failed to fetch oauth profile from OAuth token: [REDACTED] getaddrinfo EAI_AGAIN api.anthropic.com')).toBe('ok');
  expect(diagnosticarDebugDoClaude('')).toBe('ok');
});

it('quando o Claude falha ao renovar sem alterar o arquivo, devolve indisponivel e apaga o log temporário', async () => {
  cli.stat.mockReturnValue({ ino: 10n, ctimeNs: 1n, mtimeNs: 1n, size: 200n });
  let arquivoDebug = '';
  cli.spawnSync.mockImplementation((_bin: string, args: string[]) => {
    arquivoDebug = extrairDebugFile(args);
    writeFileSync(arquivoDebug, '2026-12-16 [ERROR] OAuth refresh failed (expected): Request failed with status code 500\n');
    return { status: 0, stdout: JSON.stringify({ loggedIn: true, authMethod: 'claude.ai' }) };
  });
  expect(await manterAssinatura('claude-code', {})).toBe('indisponivel');
  expect(cli.spawnSync).toHaveBeenCalledTimes(1);
  expect(existsSync(arquivoDebug)).toBe(false);
});

it('quando o Claude zera a credencial num invalid_grant mas ainda responde loggedIn true, reconfirma e devolve recusado', async () => {
  cli.stat
    .mockReturnValueOnce({ ino: 10n, ctimeNs: 1n, mtimeNs: 1n, size: 200n })
    .mockReturnValueOnce({ ino: 11n, ctimeNs: 2n, mtimeNs: 2n, size: 120n });
  let arquivoDebug = '';
  cli.spawnSync
    .mockImplementationOnce((_bin: string, args: string[]) => {
      arquivoDebug = extrairDebugFile(args);
      writeFileSync(arquivoDebug, '2026-12-16 [ERROR] OAuth refresh failed (expected): Request failed with status code 400\n');
      return { status: 0, stdout: JSON.stringify({ loggedIn: true, authMethod: 'claude.ai' }) };
    })
    .mockReturnValueOnce({ status: 1, stdout: JSON.stringify({ loggedIn: false, authMethod: 'none' }) });
  expect(await manterAssinatura('claude-code', {})).toBe('recusado');
  expect(cli.spawnSync).toHaveBeenCalledTimes(2);
  expect(cli.spawnSync.mock.calls[1]![1]).toEqual(['--setting-sources=user', 'auth', 'status', '--json']);
  expect(existsSync(arquivoDebug)).toBe(false);
});

it('quando o Claude renova o arquivo com sucesso, reconfirma e devolve ok', async () => {
  cli.stat
    .mockReturnValueOnce({ ino: 10n, ctimeNs: 1n, mtimeNs: 1n, size: 200n })
    .mockReturnValueOnce({ ino: 11n, ctimeNs: 2n, mtimeNs: 2n, size: 210n });
  cli.spawnSync
    .mockReturnValueOnce({ status: 0, stdout: JSON.stringify({ loggedIn: true, authMethod: 'claude.ai' }) })
    .mockReturnValueOnce({ status: 0, stdout: JSON.stringify({ loggedIn: true, authMethod: 'claude.ai' }) });
  expect(await manterAssinatura('claude-code', {})).toBe('ok');
  expect(cli.spawnSync).toHaveBeenCalledTimes(2);
});

it('quando o perfil OAuth do Claude devolve 401 sem expiração local, devolve recusado', async () => {
  cli.stat.mockReturnValue({ ino: 10n, ctimeNs: 1n, mtimeNs: 1n, size: 200n });
  cli.spawnSync.mockImplementation((_bin: string, args: string[]) => {
    writeFileSync(extrairDebugFile(args), '2026-12-16 [ERROR] Failed to fetch oauth profile from OAuth token: [REDACTED] Request failed with status code 401\n');
    return { status: 0, stdout: JSON.stringify({ loggedIn: true, authMethod: 'claude.ai' }) };
  });
  expect(await manterAssinatura('claude-code', {})).toBe('recusado');
  expect(cli.spawnSync).toHaveBeenCalledTimes(1);
});

it('saída inválida do Claude não derruba o processo e devolve indisponivel', async () => {
  cli.stat.mockReturnValue({ ino: 10n, ctimeNs: 1n, mtimeNs: 1n, size: 200n });
  cli.spawnSync.mockReturnValue({ status: 0, stdout: 'nao-e-json' });
  expect(await manterAssinatura('claude-code', {})).toBe('indisponivel');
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
