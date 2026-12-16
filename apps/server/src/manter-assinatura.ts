import { spawn, spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { lstatSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { MOTOR_PADRAO } from '@awikabot/core';
import { z } from 'zod';
import { MOTOR_ANTIGRAVITY, MOTOR_CODEX } from './catalogo';
import type { MotorReal } from './env';

/** Protocolo privado. Só esse valor sai do contêiner de manutenção. */
export const Consulta = z.enum(['ok', 'expirando', 'vencido', 'recusado', 'indisponivel']);
export type Consulta = z.infer<typeof Consulta>;

const statusClaude = z.object({
  loggedIn: z.boolean(), authMethod: z.string().optional(), loginExpiresAt: z.string().nullish(),
});

export function estadoDoClaude(resposta: unknown, agora: number): Consulta {
  const status = statusClaude.safeParse(resposta);
  if (!status.success) return 'indisponivel';
  if (!status.data.loggedIn) return 'recusado';
  if (status.data.authMethod !== 'claude.ai') return 'indisponivel';
  const limite = status.data.loginExpiresAt;
  if (!limite) return 'ok';
  const prazo = Date.parse(limite) - agora;
  if (!Number.isFinite(prazo)) return 'indisponivel';
  if (prazo <= 0) return 'vencido';
  return prazo <= 10 * 86_400_000 ? 'expirando' : 'ok';
}

export type DiagnosticoDebugClaude = 'ok' | 'refresh_falhou' | 'perfil_nao_autorizado';

/**
 * O `claude 2.1.330 auth status --json` ainda devolve `loggedIn: true` e código 0 mesmo quando a
 * renovação OAuth falha (inclusive após zerar `.credentials.json` num `invalid_grant`) ou quando
 * `/api/oauth/profile` devolve 401. Classificamos apenas o sinal estrutural no log temporário,
 * sem nunca expor nem ler o conteúdo da credencial.
 */
export function diagnosticarDebugDoClaude(log: string): DiagnosticoDebugClaude {
  if (/OAuth refresh failed/i.test(log) || /\[ERROR\][^\n]*\/v1\/oauth\/token\b/i.test(log)) {
    return 'refresh_falhou';
  }
  if (/Failed to fetch oauth profile from OAuth token:.*status code 401\b/i.test(log)) {
    return 'perfil_nao_autorizado';
  }
  return 'ok';
}

function versaoCredencialClaude(env: Record<string, string>): string | undefined {
  try {
    const pasta = env.CLAUDE_CONFIG_DIR || '/data/claude';
    const info = lstatSync(path.join(pasta, '.credentials.json'), { bigint: true });
    return `${info.ino}:${info.ctimeNs}:${info.mtimeNs}:${info.size}`;
  } catch {
    return undefined;
  }
}

function lerJsonSeguro(texto: string): unknown {
  try {
    return JSON.parse(texto);
  } catch {
    return null;
  }
}

function consultarClaude(
  env: Record<string, string>,
  opcoes: { cwd: string; env: Record<string, string>; timeout: number; killSignal: 'SIGKILL'; maxBuffer: number },
): Consulta {
  const arquivoDebug = path.join(tmpdir(), `awika-claude-auth-${randomUUID()}.log`);
  const antes = versaoCredencialClaude(env);
  let logDebug = '';
  try {
    const r = spawnSync('claude', [`--debug-file=${arquivoDebug}`, '--setting-sources=user', 'auth', 'status', '--json'], {
      ...opcoes, stdio: ['ignore', 'pipe', 'ignore'], encoding: 'utf8',
    });
    if (r.error || (r.status !== 0 && r.status !== 1)) return 'indisponivel';
    const estado = estadoDoClaude(lerJsonSeguro(r.stdout), Date.now());
    if (r.status === 1) return estado === 'recusado' ? 'recusado' : 'indisponivel';
    if (estado === 'recusado' || estado === 'indisponivel') return estado;

    try {
      logDebug = readFileSync(arquivoDebug, 'utf8');
    } catch {
      logDebug = '';
    }
    const diagnostico = diagnosticarDebugDoClaude(logDebug);
    const depois = versaoCredencialClaude(env);

    // Se `.credentials.json` mudou durante a consulta (renovado ou zerado após invalid_grant),
    // uma segunda leitura imediata confirma o estado pós-escrita sem abrir o arquivo.
    if (antes !== undefined && depois !== antes) {
      const r2 = spawnSync('claude', ['--setting-sources=user', 'auth', 'status', '--json'], {
        ...opcoes, timeout: 10_000, stdio: ['ignore', 'pipe', 'ignore'], encoding: 'utf8',
      });
      if (r2.error || (r2.status !== 0 && r2.status !== 1)) return 'indisponivel';
      const estado2 = estadoDoClaude(lerJsonSeguro(r2.stdout), Date.now());
      if (r2.status === 1) return estado2 === 'recusado' ? 'recusado' : 'indisponivel';
      if (diagnostico === 'refresh_falhou') return 'indisponivel';
      if (diagnostico === 'perfil_nao_autorizado') return 'recusado';
      return estado2;
    }

    if (diagnostico === 'refresh_falhou') return 'indisponivel';
    if (diagnostico === 'perfil_nao_autorizado') return 'recusado';
    return estado;
  } finally {
    try {
      rmSync(arquivoDebug, { force: true });
    } catch {
      // Arquivo temporário já removido ou não criado.
    }
  }
}

// A operação account/read pertence ao app-server oficial. Nenhum thread ou turno.
export const INTERVALO_CODEX = 12 * 60 * 60_000;

async function consultarCodex(env: Record<string, string>): Promise<Consulta> {
  // Reiniciar o servidor logo após uma rotação não deve forçar outra.
  const idade = Date.now() - lstatSync('/data/codex/auth.json').mtimeMs;
  const filho = spawn('codex', ['app-server', '--listen=stdio://'], {
    cwd: '/tmp', env, stdio: ['pipe', 'pipe', 'ignore'], timeout: 25_000, killSignal: 'SIGKILL',
  });
  filho.stdin.on('error', () => {});
  const saiu = new Promise<void>(resolver => {
    filho.once('error', () => resolver());
    filho.once('close', () => resolver());
  });
  const enviar = (mensagem: unknown) => filho.stdin.write(JSON.stringify(mensagem) + '\n');
  try {
    enviar({ id: 1, method: 'initialize', params: { clientInfo: { name: 'awikabot', version: '0' } } });
    let iniciou = false;
    for await (const linha of createInterface({ input: filho.stdout })) {
      const evento = JSON.parse(linha);
      if (evento.id === 1 && !iniciou) {
        if (!evento.result || evento.error) break;
        iniciou = true;
        enviar({ method: 'initialized', params: {} });
        enviar({ id: 2, method: 'account/read', params: { refreshToken: idade >= INTERVALO_CODEX } });
      } else if (evento.id === 2 && iniciou) {
        if (evento.error) return 'indisponivel';
        const conta = evento.result?.account;
        if (conta === null) return 'recusado';
        return conta?.type === 'chatgpt' ? 'ok' : 'indisponivel';
      }
    }
    return 'indisponivel';
  } finally {
    filho.stdin.end();
    await saiu;
  }
}

/** Apenas na imagem, com a pasta de uma CLI e sem entrada do bot ou perfil do host. */
export async function manterAssinatura(motor: MotorReal, env: Record<string, string>): Promise<Consulta> {
  if (motor === MOTOR_CODEX) return consultarCodex(env);
  const opcoes = { cwd: '/tmp', env, timeout: 25_000, killSignal: 'SIGKILL' as const, maxBuffer: 512 * 1024 };
  if (motor === MOTOR_PADRAO) return consultarClaude(env, opcoes);
  if (motor === MOTOR_ANTIGRAVITY) {
    const r = spawnSync('agy', ['models'], { ...opcoes, stdio: 'ignore' });
    return r.status === 0 ? 'ok' : 'indisponivel';
  }
  return 'indisponivel';
}
