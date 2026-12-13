import { lstatSync, mkdirSync, realpathSync } from 'node:fs';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { EsquemaBot, MOTOR_PADRAO } from '@awikabot/core';
import { z } from 'zod';
import { VARIAVEL_DA_CHAVE } from './acessos';
import { MOTOR_ANTIGRAVITY, MOTOR_CODEX } from './catalogo';
import { CAMPO_ASSINATURAS, type Env, type MotorReal } from './env';
import type { PedidoMotor } from './motor';

export interface Isolamento {
  dados: string;
  assinaturas?: string;
  porMotor?: Partial<Record<MotorReal, string>>;
  imagem: string;
  rede: Env['AWIKA_REDE_MOTOR'];
}

function conferirAssinaturas(raiz: string, dados: string, uid: number | undefined, campo = 'AWIKA_ASSINATURAS'): void {
  // Uma raiz separada não pode desaparecer com os dados do teste nem entrar no backup.
  // Revalidar também após a partida. A CLI pode renovar o arquivo entre dois turnos.
  try {
    const info = lstatSync(raiz);
    if (raiz !== dados && !raiz.startsWith(dados + '/') && !dados.startsWith(raiz + '/') &&
        raiz !== '/data' && !raiz.startsWith('/data/') && realpathSync(raiz) === raiz &&
        info.isDirectory() && info.uid === uid && (info.mode & 0o077) === 0) return;
  } catch {
    // Não expor caminho nem erro do sistema na mensagem.
  }
  throw new Error(campo + ' exige uma pasta privada da conta do servidor, separada de AWIKA_DADOS.');
}

export function raizDaAssinatura(opcoes: Pick<Isolamento, 'dados' | 'assinaturas' | 'porMotor'>, motor: MotorReal): string {
  return opcoes.porMotor?.[motor] ?? opcoes.assinaturas ?? opcoes.dados;
}

export function opcoesIsoladas(env: Env, plataforma: string, uid?: number): Isolamento {
  if (plataforma !== 'linux' || !uid || env.AWIKA_ISOLAMENTO !== 'podman' || !env.AWIKA_IMAGEM_MOTOR) {
    throw new Error('O isolamento exige Linux, Podman sem privilégios e a imagem local fixada.');
  }
  const dados = path.resolve(env.AWIKA_DADOS);
  if (!/^\/[a-zA-Z0-9._/-]+$/.test(dados) || dados === '/data' || dados.startsWith('/data/') || realpathSync(dados) !== dados) {
    throw new Error('O isolamento exige um diretório local próprio para os dados do servidor.');
  }
  const assinaturas = env.AWIKA_ASSINATURAS;
  if (assinaturas) conferirAssinaturas(assinaturas, dados, uid);
  const porMotor: Partial<Record<MotorReal, string>> = {};
  for (const motor of Object.keys(CAMPO_ASSINATURAS) as MotorReal[]) {
    const campo = CAMPO_ASSINATURAS[motor];
    const raiz = env[campo];
    if (raiz !== undefined) {
      conferirAssinaturas(raiz, dados, uid, campo);
      porMotor[motor] = raiz;
    }
  }
  return { dados, assinaturas, porMotor, imagem: env.AWIKA_IMAGEM_MOTOR, rede: env.AWIKA_REDE_MOTOR };
}

// Protocolo privado entre o servidor e uma imagem de confiança. O turno não recebe
// o token do gancho real, o endereço do servidor ou opções para o Podman.
export const Inicio = z.strictObject({
  motor: z.enum([MOTOR_PADRAO, MOTOR_CODEX, MOTOR_ANTIGRAVITY]),
  pasta: z.string(),
  texto: z.string(),
  instrucoes: z.string(),
  modelo: z.string().nullable(),
  esforco: z.string().nullable(),
  sessao: z.string().nullable(),
  saida: z.object({ esquema: z.record(z.string(), z.unknown()), permitirLeitura: z.boolean().optional() }).optional(),
  chave: z.string().trim().min(1).optional(),
}).refine((inicio) => !(inicio.motor === MOTOR_ANTIGRAVITY && inicio.saida) && !(inicio.motor === MOTOR_CODEX && inicio.chave));

const cliGoogle = '/data/.gemini/antigravity-cli';
const destinoDaSessao = {
  [MOTOR_PADRAO]: '/data/claude/projects',
  [MOTOR_CODEX]: '/data/codex/sessions',
  [MOTOR_ANTIGRAVITY]: cliGoogle + '/conversations',
};

const uso = z.number().nonnegative().nullable();
const Evento = z.union([
  z.strictObject({ pronto: z.literal(1) }),
  z.strictObject({ texto: z.string() }),
  z.strictObject({ consulta: z.number().int().positive(), corpo: z.string() }),
  z.strictObject({ fim: z.strictObject({
    estado: z.enum(['completa', 'parada', 'falhou']), texto: z.string(), sessao: z.string().nullable(),
    falha: z.enum(['login_claude', 'chave_claude']).optional(),
    estruturada: z.unknown().optional(),
    uso: z.object({ custoUsd: uso, tokensEntrada: uso, tokensSaida: uso }).optional(),
  }) }),
]);

export function lerEvento(linha: string) {
  return Evento.parse(JSON.parse(linha));
}

export const Decisao = z.strictObject({
  consulta: z.number().int().positive(), decisao: z.enum(['allow', 'deny']), motivo: z.string(),
});

function recusar(): never {
  throw new Error('O motor isolado não dispõe de uma montagem segura ou de acesso compatível.');
}

// A raiz é do operador. Dentro dela só se criam diretórios de nomes gerados
// pelo servidor, um por vez, conferindo cada ancestral antes de descer.
function diretorio(raiz: string, partes: string[], criar = false): string {
  let pasta = raiz;
  for (const nome of partes) {
    pasta = path.join(pasta, nome);
    if (criar && !lstatSync(pasta, { throwIfNoEntry: false })) mkdirSync(pasta, { mode: 0o700 });
    if (!lstatSync(pasta).isDirectory() || realpathSync(pasta) !== pasta) recusar();
  }
  return pasta;
}

function montagem(origem: string, destino: string, leitura: boolean): string {
  if (/[,\r\n"\0]/.test(origem)) recusar();
  return `--mount=type=bind,src=${origem},dst=${destino},bind-nonrecursive,${leitura ? 'ro' : 'rw'}`;
}

function login(dados: string, partes: string[], nome: string, destino: string): string {
  const arquivo = path.join(diretorio(dados, partes), nome);
  const info = lstatSync(arquivo);
  if (!info.isFile() || info.nlink !== 1 || realpathSync(arquivo) !== arquivo) recusar();
  return montagem(arquivo, destino, true);
}

export function criarPlano(opcoes: Isolamento, pedido: PedidoMotor) {
  const { dados, rede, imagem } = opcoes;
  const { motor, texto, modelo, esforco, instrucoes, saida, escopo } = pedido;
  if (motor !== MOTOR_PADRAO && motor !== MOTOR_CODEX && motor !== MOTOR_ANTIGRAVITY) recusar();
  if (motor === MOTOR_ANTIGRAVITY && saida) recusar();
  const nome = 'awika-turno-' + randomUUID();
  const args = [
    '--remote=false', 'run', '--name=' + nome, '--rm', '--interactive', '--pull=never',
    '--userns=keep-id:uid=10001,gid=10001', '--user=10001:10001', '--pid=private', '--ipc=private',
    '--cap-drop=ALL', '--security-opt=no-new-privileges', '--read-only', '--image-volume=ignore',
    '--http-proxy=false', '--no-healthcheck', '--log-driver=none', '--pids-limit=256', '--memory=1024m',
    '--timeout=3600', '--network=' + (rede === 'externa' ? 'slirp4netns:allow_host_loopback=false' : 'none'),
    '--tmpfs=/data:rw,nosuid,nodev,mode=1777', '--tmpfs=/data/claude:rw,nosuid,nodev,mode=1777',
    '--tmpfs=/data/codex:rw,nosuid,nodev,mode=1777', '--tmpfs=/tmp:rw,nosuid,nodev,mode=1777',
  ];
  if (motor === MOTOR_ANTIGRAVITY) {
    // O agy e o gancho precisam escrever ajustes sem persistir a configuração da conta.
    args.push('--tmpfs=/data/.gemini:rw,nosuid,nodev,mode=1777', '--tmpfs=' + cliGoogle + ':rw,nosuid,nodev,mode=1777');
  }
  // Só o acesso do motor escolhido. Um ajuste incompatível nunca vira assinatura.
  const definir = pedido.ajusteDeAmbiente?.definir;
  const variavel = VARIAVEL_DA_CHAVE[motor];
  if (Object.keys(definir ?? {}).some((k) => k !== (variavel ?? 'CODEX_HOME'))) recusar();
  const chave = variavel && definir?.[variavel];
  if (chave !== undefined && !chave.trim()) recusar();
  const codex = motor === MOTOR_CODEX && definir?.CODEX_HOME !== undefined;
  if ((pedido.acesso === 'chave' && !chave && !codex) || (pedido.acesso === 'assinatura' && (chave || codex))) recusar();
  if (codex && definir?.CODEX_HOME !== path.join(dados, 'acessos', 'codex')) recusar();
  if (codex) {
    args.push(login(dados, ['acessos', 'codex'], 'auth.json', '/data/codex/auth.json'));
  } else if (!chave) {
    const raiz = raizDaAssinatura(opcoes, motor);
    if (opcoes.porMotor?.[motor] || opcoes.assinaturas) {
      conferirAssinaturas(raiz, dados, process.getuid?.(), opcoes.porMotor?.[motor] ? CAMPO_ASSINATURAS[motor] : undefined);
    }
    if (motor === MOTOR_ANTIGRAVITY) {
      // Apenas a CLI oficial usa a credencial nativa. O servidor não lê o conteúdo.
      const nome = 'antigravity-oauth-token';
      args.push(login(raiz, ['.gemini', 'antigravity-cli'], nome, cliGoogle + '/' + nome));
    } else if (motor === MOTOR_CODEX) {
      args.push(login(raiz, ['codex'], 'auth.json', '/data/codex/auth.json'));
    } else {
      args.push(login(raiz, ['claude'], '.credentials.json', '/data/claude/.credentials.json'));
    }
  }

  // Mesmos caminhos para o gancho do servidor e a CLI. O juiz sem leitura
  // trabalha num tmpfs vazio. A pasta de um ambiente só entra numa tarefa ou revisão.
  let pasta = '/tmp';
  if (!saida || saida.permitirLeitura) {
    const nomeDaPasta = path.basename(pedido.pasta);
    const ambiente = !!saida || !!escopo?.tarefaId;
    const id = ambiente && nomeDaPasta.startsWith('amb-') ? nomeDaPasta.slice(4) : nomeDaPasta;
    if (!EsquemaBot.shape.id.safeParse(id).success || nomeDaPasta !== (ambiente ? 'amb-' + id : escopo?.botId)) recusar();
    pasta = diretorio(dados, ['trabalho', nomeDaPasta]);
    if (pasta !== pedido.pasta) recusar();
    args.push(montagem(pasta, pasta, !!saida || !!escopo?.somenteLeitura));
  }
  if (!saida) {
    if (!escopo || !EsquemaBot.shape.id.safeParse(escopo.botId).success ||
        (escopo.tarefaId !== null && !EsquemaBot.shape.id.safeParse(escopo.tarefaId).success)) recusar();
    const sessao = diretorio(dados, [
      'sessoes-isoladas', motor, chave || codex ? 'chave' : 'assinatura', escopo.botId, escopo.tarefaId ?? 'conversa',
    ], true);
    args.push(montagem(sessao, destinoDaSessao[motor], false));
  }
  args.push('--entrypoint=/usr/local/bin/node', imagem, '/app/server.mjs', 'turno-isolado');
  const inicio = Inicio.parse({ motor, texto, instrucoes, modelo, esforco, sessao: saida ? null : pedido.sessao, pasta, saida, chave });
  return { args, inicio, nome };
}
