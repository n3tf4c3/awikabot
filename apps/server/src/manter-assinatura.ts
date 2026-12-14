import { spawn, spawnSync } from 'node:child_process';
import { lstatSync } from 'node:fs';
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
  if (motor === MOTOR_PADRAO) {
    const r = spawnSync('claude', ['--setting-sources=user', 'auth', 'status', '--json'], {
      ...opcoes, stdio: ['ignore', 'pipe', 'ignore'], encoding: 'utf8',
    });
    if (r.error || (r.status !== 0 && r.status !== 1)) return 'indisponivel';
    const estado = estadoDoClaude(JSON.parse(r.stdout), Date.now());
    return r.status === 0 || estado === 'recusado' ? estado : 'indisponivel';
  }
  if (motor === MOTOR_ANTIGRAVITY) {
    const r = spawnSync('agy', ['models'], { ...opcoes, stdio: 'ignore' });
    return r.status === 0 ? 'ok' : 'indisponivel';
  }
  return 'indisponivel';
}
