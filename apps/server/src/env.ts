import path from 'node:path';
import { EsquemaBotEntrada, MOTOR_PADRAO } from '@awikabot/core';
import { z } from 'zod';
import { esforcoValido, motorDoCatalogo } from './catalogo';

/** Um valor opcional do ambiente: vazio, ou só com espaços, é o mesmo que não informado. */
const opcional = z
  .string()
  .default('')
  .transform((valor) => (valor.trim() === '' ? null : valor.trim()));

function avisoPushValido(valor: string): boolean {
  if (valor === 'expo' || valor === 'desligado') return true;
  try {
    const endereco = new URL(valor);
    if (endereco.username !== '' || endereco.password !== '') return false;
    if (endereco.protocol === 'https:') return true;
    return endereco.protocol === 'http:' && ['127.0.0.1', 'localhost', '[::1]'].includes(endereco.hostname);
  } catch {
    return false;
  }
}

const pastaDeAssinaturas = z.string().regex(/^\/[a-zA-Z0-9._/-]+$/).optional();
export const CAMPO_ASSINATURAS = {
  'claude-code': 'AWIKA_ASSINATURAS_CLAUDE',
  codex: 'AWIKA_ASSINATURAS_CODEX',
  antigravity: 'AWIKA_ASSINATURAS_ANTIGRAVITY',
} as const satisfies Record<MotorReal, string>;

const EsquemaEnv = z
  .object({
    NODE_ENV: z.enum(['development', 'test', 'production']).default('development'),
    // Padrão em loopback: só a imagem do contêiner abre para a rede dele.
    AWIKA_HOST: z.string().min(1).default('127.0.0.1'),
    AWIKA_PORTA: z.coerce.number().int().min(1).max(65535).default(8790),
    // Onde o gancho do motor pergunta se pode usar uma ferramenta. Sempre em loopback; nunca publicar.
    AWIKA_PORTA_GANCHO: z.coerce.number().int().min(1).max(65535).default(8791),
    /** Pasta do banco e das pastas de trabalho dos bots. */
    AWIKA_DADOS: z.string().min(1).default('./dados'),
    /**
     * `claude-code`: cada bot roda no motor gravado nele. `simulado`: todos rodam no motor de teste.
     * O nome do valor padrão é de antes do motor por bot, e fica para não mudar a configuração de quem já roda.
     */
    AWIKA_MOTOR: z.enum(['claude-code', 'simulado']).default('claude-code'),
    // Mesmo em "aprovacao", uma chave de motor no servidor bloqueia o terminal.
    AWIKA_TERMINAL: z.enum(['aprovacao', 'bloqueado']).default('aprovacao'),
    AWIKA_ISOLAMENTO: z.enum(['local', 'podman']).default('local'),
    // Só as assinaturas das CLIs. Sessões, perfis e chaves de API continuam em AWIKA_DADOS.
    AWIKA_ASSINATURAS: pastaDeAssinaturas,
    AWIKA_RENOVAR_ASSINATURAS: z.enum(['nao', 'sim']).default('nao'),
    [CAMPO_ASSINATURAS['claude-code']]: pastaDeAssinaturas,
    [CAMPO_ASSINATURAS.codex]: pastaDeAssinaturas,
    [CAMPO_ASSINATURAS.antigravity]: pastaDeAssinaturas,
    AWIKA_IMAGEM_MOTOR: z.string().regex(/^sha256:[a-f0-9]{64}$/).optional(),
    AWIKA_REDE_MOTOR: z.enum(['nenhuma', 'externa']).default('nenhuma'),
    AWIKA_CLAUDE_BIN: z.string().min(1).default('claude'),
    AWIKA_CODEX_BIN: z.string().min(1).default('codex'),
    AWIKA_AGY_BIN: z.string().min(1).default('agy'),
    /**
     * Motores do catálogo ainda não prontos em que este servidor aceita criar bot, separados por
     * vírgula. Serve ao runbook de um motor novo; o catálogo continua dizendo que ele não está pronto.
     */
    AWIKA_MOTORES_EM_PROVA: z
      .string()
      .default('')
      .transform((lista) => lista.split(',').map((nome) => nome.trim()).filter((nome) => nome !== ''))
      .pipe(z.array(z.string().regex(/^[a-z][a-z0-9-]{0,39}$/))),
    AWIKA_TURNOS_SIMULTANEOS: z.coerce.number().int().min(1).max(16).default(4),
    /**
     * Por onde o gancho de aprovação e a configuração entram no motor. `gerenciado`: pela
     * configuração gerenciada do Claude Code e do Codex, que a imagem instala e o bot não alcança.
     * `opcao`: pela linha de comando.
     */
    AWIKA_GANCHO: z.enum(['opcao', 'gerenciado']).default('opcao'),
    /**
     * Para onde vão os avisos push de pedido de aprovação. `expo`: o serviço de push da Expo, que os
     * entrega à Apple e ao Google. `desligado`: nenhum aviso sai do servidor. Um endereço serve a um
     * serviço de mentira, como o do `pnpm verificar`: só `https://`, ou `http://` em loopback.
     */
    AWIKA_AVISO_PUSH: z.string().default('expo').refine(avisoPushValido),
    /**
     * O juiz que revisa a entrega das tarefas: o motor em que o turno dele roda, o modelo e o
     * esforço. O motor tem de ter o papel de decisão no catálogo. Sem modelo ou sem esforço, vale o
     * padrão do motor. O acesso é o escolhido para o motor, como no comando `julgar`.
     */
    AWIKA_JUIZ_MOTOR: z.string().min(1).default(MOTOR_PADRAO),
    AWIKA_JUIZ_MODELO: opcional.pipe(EsquemaBotEntrada.shape.modelo.unwrap()),
    AWIKA_JUIZ_ESFORCO: opcional,
    /** Credenciais do cliente OAuth Google do servidor (nunca repassadas aos processos dos motores). */
    AWIKA_GOOGLE_CLIENT_ID: opcional,
    AWIKA_GOOGLE_CLIENT_SECRET: opcional,
  })
  // O motor simulado só existe para teste; em produção ele derruba a partida.
  .refine((env) => (env.AWIKA_ISOLAMENTO === 'podman') === !!env.AWIKA_IMAGEM_MOTOR, { path: ['AWIKA_IMAGEM_MOTOR'] })
  .refine((env) => env.AWIKA_ISOLAMENTO === 'local' || env.AWIKA_MOTOR !== 'simulado', { path: ['AWIKA_MOTOR'] })
  .refine((env) => env.AWIKA_ISOLAMENTO === 'podman' || env.AWIKA_REDE_MOTOR === 'nenhuma', { path: ['AWIKA_REDE_MOTOR'] })
  .superRefine((env, ctx) => {
    if (env.AWIKA_RENOVAR_ASSINATURAS === 'sim' &&
        (env.AWIKA_ISOLAMENTO !== 'podman' || env.AWIKA_REDE_MOTOR !== 'externa' ||
         !(env.AWIKA_ASSINATURAS || Object.values(CAMPO_ASSINATURAS).some(campo => env[campo])))) {
      ctx.addIssue({ code: 'custom', path: ['AWIKA_RENOVAR_ASSINATURAS'], message: 'Requer Podman, rede externa e perfil separado' });
    }
    if (env.AWIKA_ISOLAMENTO !== 'podman') {
      for (const campo of ['AWIKA_ASSINATURAS', ...Object.values(CAMPO_ASSINATURAS)] as const) {
        if (env[campo] !== undefined) ctx.addIssue({ code: 'custom', path: [campo], message: 'Requer Podman' });
      }
    }
  })
  .refine((env) => !(env.NODE_ENV === 'production' && env.AWIKA_MOTOR === 'simulado'), { path: ['AWIKA_MOTOR'] })
  .refine((env) => env.AWIKA_PORTA !== env.AWIKA_PORTA_GANCHO, { path: ['AWIKA_PORTA_GANCHO'] })
  // Só um motor que o catálogo conhece pode estar em prova.
  .refine((env) => env.AWIKA_MOTORES_EM_PROVA.every((motor) => motorDoCatalogo(motor) !== null), { path: ['AWIKA_MOTORES_EM_PROVA'] })
  // O juiz só roda num motor que o catálogo dá por capaz de decidir, e num esforço que esse motor tem.
  .refine((env) => motorDoCatalogo(env.AWIKA_JUIZ_MOTOR)?.papeis.includes('decisao') === true, { path: ['AWIKA_JUIZ_MOTOR'] })
  .refine(
    (env) => {
      const motor = motorDoCatalogo(env.AWIKA_JUIZ_MOTOR);
      // Com o motor recusado, o erro é dele: o esforço não tem contra o que ser conferido.
      return motor === null || esforcoValido(motor, env.AWIKA_JUIZ_ESFORCO);
    },
    { path: ['AWIKA_JUIZ_ESFORCO'] },
  );

export type Env = z.infer<typeof EsquemaEnv>;

/** Somente o que o Podman local precisa. Nem o login do motor nem o token do túnel. */
export function ambienteDoPodman(origem: Record<string, string | undefined>): Record<string, string> {
  const ambiente: Record<string, string> = { PATH: '/usr/bin:/bin' };
  for (const nome of ['HOME', 'USER', 'LOGNAME', 'TMPDIR', 'XDG_RUNTIME_DIR', 'DBUS_SESSION_BUS_ADDRESS', 'CONTAINERS_CONF', 'CONTAINERS_STORAGE_CONF']) {
    if (origem[nome]) ambiente[nome] = origem[nome];
  }
  return ambiente;
}

/** Leva só os nomes das variáveis recusadas, nunca os valores. */
export class EnvInvalida extends Error {
  readonly campos: string[];

  constructor(campos: string[]) {
    super(`Variáveis de ambiente inválidas: ${campos.join(', ')}`);
    this.name = 'EnvInvalida';
    this.campos = campos;
  }
}

/**
 * O que o motor precisa herdar do servidor para rodar: sistema, idioma, proxy e as variáveis
 * do próprio motor (`ANTHROPIC_` e `CLAUDE_` para o Claude Code; `CODEX_` e `OPENAI_` para o
 * Codex; `GEMINI_`, `GOOGLE_` e `AGY_` para o Antigravity). Nada mais passa, para que um segredo posto no ambiente do servidor não chegue aos bots
 * sem alguém decidir isso aqui, nem o de um motor aos bots do outro.
 */
const NOMES_DO_MOTOR = new Set([
  'PATH', 'HOME', 'USER', 'LOGNAME', 'SHELL', 'LANG', 'LANGUAGE', 'TZ', 'TERM', 'TMPDIR', 'TEMP', 'TMP',
  'DISABLE_AUTOUPDATER', 'HTTP_PROXY', 'HTTPS_PROXY', 'NO_PROXY', 'NODE_EXTRA_CA_CERTS', 'SSL_CERT_FILE', 'SSL_CERT_DIR',
  // Windows, para o servidor em desenvolvimento.
  'SYSTEMROOT', 'WINDIR', 'USERPROFILE', 'APPDATA', 'LOCALAPPDATA', 'PATHEXT', 'COMSPEC', 'HOMEDRIVE', 'HOMEPATH',
  'PROGRAMFILES', 'PROGRAMDATA',
]);
const PREFIXOS_DE_CADA_MOTOR = {
  'claude-code': ['ANTHROPIC_', 'CLAUDE_'],
  codex: ['CODEX_', 'OPENAI_'],
  antigravity: ['GEMINI_', 'GOOGLE_', 'AGY_'],
} as const;
const PREFIXOS_DE_TODOS = ['LC_'];

export type MotorReal = keyof typeof PREFIXOS_DE_CADA_MOTOR;

export function ambienteDoMotor(origem: Record<string, string | undefined>, motor: MotorReal = 'claude-code'): Record<string, string> {
  const prefixos = [...PREFIXOS_DE_TODOS, ...PREFIXOS_DE_CADA_MOTOR[motor]];
  const saida: Record<string, string> = {};
  for (const [nome, valor] of Object.entries(origem)) {
    if (valor === undefined) continue;
    const maiusculo = nome.toUpperCase();
    if (NOMES_DO_MOTOR.has(maiusculo) || prefixos.some((prefixo) => maiusculo.startsWith(prefixo))) saida[nome] = valor;
  }
  return saida;
}

const EsquemaEnvDoGancho = z.object({
  AWIKA_PORTA_GANCHO: z.coerce.number().int().min(1).max(65535),
  AWIKA_TURNO_TOKEN: z.string().min(1),
});

/**
 * O que o gancho recebe do servidor, pelo ambiente do motor: a porta em loopback e o token do
 * turno. Com qualquer coisa fora do lugar devolve `null`, e o gancho nega.
 */
export function lerEnvDoGancho(origem: Record<string, string | undefined>): { porta: number; token: string } | null {
  const lido = EsquemaEnvDoGancho.safeParse(origem);
  return lido.success ? { porta: lido.data.AWIKA_PORTA_GANCHO, token: lido.data.AWIKA_TURNO_TOKEN } : null;
}

/**
 * A pasta de trabalho do bot, que o driver do Antigravity entrega ao gancho dele pelo ambiente do
 * motor. Só vale um caminho completo; com qualquer outra coisa devolve `null`, e o gancho não mexe
 * na linha do comando.
 */
export function lerPastaDoBot(origem: Record<string, string | undefined>): string | null {
  const pasta = origem.AWIKA_PASTA_DO_BOT;
  return typeof pasta === 'string' && pasta !== '' && path.isAbsolute(pasta) ? pasta : null;
}

/**
 * Sinaliza ao gancho `PreToolUse` do Antigravity que o servidor MCP fechado do conector Google está
 * ativo neste turno. Com qualquer outro valor (ou ausente), a ferramenta MCP do Google é negada.
 */
export function lerGoogleMcpAtivo(origem: Record<string, string | undefined>): boolean {
  return origem.AWIKA_GOOGLE_MCP === '1';
}

export function lerEnv(origem: Record<string, string | undefined>): Env {
  const resultado = EsquemaEnv.safeParse(origem);
  if (!resultado.success) {
    const campos = [...new Set(resultado.error.issues.map((problema) => String(problema.path[0] ?? '?')))];
    throw new EnvInvalida(campos);
  }
  return resultado.data;
}
