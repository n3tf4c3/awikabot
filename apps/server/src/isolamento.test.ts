import { chmodSync, linkSync, mkdirSync, mkdtempSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { MOTOR_PADRAO } from '@awikabot/core';
import { ambienteDoPodman, lerEnv } from './env';
import { Readable } from 'node:stream';
import { linhas } from './motor-isolado';
import { criarPlano, Decisao, Inicio, lerEvento, opcoesIsoladas } from './isolamento';
import { TAMANHO_MAXIMO_PEDIDO_GOOGLE } from './gancho';
import type { PedidoMotor } from './motor';

const imagem = 'sha256:' + 'a'.repeat(64);
const botId = '0000qa0000000001';
const tarefaId = '0000qa0000000002';
let dados: string;
let pedido: PedidoMotor;
const opcoes = () => ({ dados, imagem, rede: 'nenhuma' as const });
beforeEach(() => {
  dados = mkdtempSync(path.join(tmpdir(), 'isolamento-'));
  const pasta = path.join(dados, 'trabalho', botId);
  mkdirSync(pasta, { recursive: true });
  pedido = {
    motor: MOTOR_PADRAO, escopo: { botId, tarefaId: null }, instrucoes: 'instrucoes privadas', texto: 'pedido privado',
    pasta, modelo: null, esforco: null, sessao: null, aoTexto: () => {}, gancho: { comando: 'gancho', porta: 1234, token: 'token-do-gancho' },
    ajusteDeAmbiente: { definir: { ANTHROPIC_API_KEY: 'valor-do-teste' }, tirar: [] },
  };
});
afterEach(() => rmSync(dados, { force: true, recursive: true }));

describe('turnos em contêiner', () => {
  it('a renovação exige opção explícita, rede externa e assinatura fora dos dados', () => {
    const base = { AWIKA_ISOLAMENTO: 'podman', AWIKA_IMAGEM_MOTOR: imagem, AWIKA_ASSINATURAS: '/privada' };
    const ativo = { ...base, AWIKA_REDE_MOTOR: 'externa', AWIKA_RENOVAR_ASSINATURAS: 'sim' };
    expect(lerEnv(base).AWIKA_RENOVAR_ASSINATURAS).toBe('nao');
    expect(lerEnv(ativo).AWIKA_RENOVAR_ASSINATURAS).toBe('sim');
    for (const invalido of [
      { AWIKA_RENOVAR_ASSINATURAS: 'sim' }, { ...ativo, AWIKA_RENOVAR_ASSINATURAS: 'talvez' },
      { ...ativo, AWIKA_ASSINATURAS: undefined }, { ...ativo, AWIKA_REDE_MOTOR: 'nenhuma' },
    ]) expect(() => lerEnv(invalido)).toThrow(/AWIKA_RENOVAR_ASSINATURAS/);
  });

  it.runIf(process.platform === 'linux' && !!process.getuid?.())('manutenção monta só a pasta privada da CLI e turno só lê o arquivo', async () => {
    const { planoDeManutencao } = await import('./isolamento');
    const raiz = path.join(dados, 'assinaturas');
    const instancia = path.join(dados, 'instancia');
    const pasta = path.join(instancia, 'trabalho', botId);
    mkdirSync(pasta, { recursive: true });
    mkdirSync(raiz, { mode: 0o700 });
    const op = { dados: instancia, assinaturas: raiz, imagem, rede: 'externa' as const, renovar: true };
    for (const [motor, arquivo] of [
      ['claude-code', 'claude/.credentials.json'], ['codex', 'codex/auth.json'],
      ['antigravity', '.gemini/antigravity-cli/antigravity-oauth-token'],
    ] as const) {
      const perfil = path.dirname(path.join(raiz, arquivo));
      const login = path.join(raiz, arquivo);
      mkdirSync(perfil, { recursive: true, mode: 0o700 });
      writeFileSync(login, 'fictício', { mode: 0o600 });
      const args = planoDeManutencao(op, motor);
      expect(args.filter(a => a.startsWith('--mount='))).toEqual([
        `--mount=type=bind,src=${perfil},dst=/data/${path.dirname(arquivo)},bind-nonrecursive,rw`,
      ]);
      expect(args).toEqual(expect.arrayContaining(['--read-only', '--log-driver=none', '--cap-drop=ALL', '--security-opt=no-new-privileges']));
      expect(args.join(' ')).not.toContain(instancia);
      const turno = criarPlano(op, { ...pedido, pasta, motor, ajusteDeAmbiente: undefined });
      expect(turno.args.find(a => a.includes(raiz))).toMatch(/,ro$/);
      expect(() => planoDeManutencao({ ...op, renovar: false }, motor)).toThrow();
      expect(() => planoDeManutencao({ ...op, rede: 'nenhuma' }, motor)).toThrow();
      chmodSync(perfil, 0o755);
      expect(() => planoDeManutencao(op, motor)).toThrow();
      chmodSync(perfil, 0o700);
      chmodSync(login, 0o640);
      expect(() => planoDeManutencao(op, motor)).toThrow();
      chmodSync(login, 0o600);
      linkSync(login, login + '-link');
      expect(() => planoDeManutencao(op, motor)).toThrow();
    }
  });
  it('o Podman não herda login, chaves de motores ou configuração remota', () => {
    const env = ambienteDoPodman({
      HOME: dados, CONTAINER_HOST: 'outra-maquina', DOCKER_HOST: 'outro', PATH: 'outro',
      ANTHROPIC_API_KEY: 'teste', OPENAI_API_KEY: 'teste', GEMINI_API_KEY: 'teste', GOOGLE_API_KEY: 'teste',
      TUNNEL_TOKEN: 'teste', CODEX_HOME: 'outro', AWIKA_ASSINATURAS: '/privada',
    });
    expect(env).toEqual({ HOME: dados, PATH: '/usr/bin:/bin' });
  });

  it('o protocolo preserva UTF-8 entre partes e recusa uma linha truncada ou acima do teto', async () => {
    const bytes = Buffer.from('açúcar\nnoite\n');
    const partes = Readable.from([bytes.subarray(0, 2), bytes.subarray(2)]);
    const receber = async (r: Readable) => {
      const lidas = [];
      for await (const l of linhas(r)) lidas.push(l);
      return lidas;
    };
    expect(await receber(partes)).toEqual(['açúcar', 'noite']);
    await expect(receber(Readable.from(['resto']))).rejects.toThrow();
    await expect(receber(Readable.from(['a'.repeat(8 * 1024 * 1024 + 1), '\n']))).rejects.toThrow();
  });

  it('uma assinatura só monta o login do próprio motor, somente para leitura', () => {
    const semChave = { ...pedido, ajusteDeAmbiente: undefined };
    expect(() => criarPlano(opcoes(), semChave)).toThrow();
    mkdirSync(path.join(dados, 'claude'));
    writeFileSync(path.join(dados, 'claude', '.credentials.json'), '{}');
    const plano = criarPlano({ ...opcoes(), rede: 'externa' }, semChave);
    const montagens = plano.args.filter((a) => a.startsWith('--mount='));
    expect(montagens).toHaveLength(3);
    expect(montagens[0]).toMatch(/\.credentials\.json,bind-nonrecursive,ro$/);
    expect(plano.args).toContain('--network=slirp4netns:allow_host_loopback=false');
    expect(plano.inicio.chave).toBeUndefined();
    expect(() => criarPlano(opcoes(), { ...semChave, motor: 'codex' })).toThrow();
  });

  it('um revisor em tarefa tem o mesmo quadro, com a pasta do ambiente somente para leitura', () => {
    const pasta = path.join(dados, 'trabalho', 'amb-' + tarefaId);
    mkdirSync(pasta);
    const plano = criarPlano(opcoes(), { ...pedido, pasta, escopo: { botId, tarefaId, somenteLeitura: true } });
    expect(plano.args.find((a) => a.includes(pasta))).toMatch(/,ro$/);
    expect(() => criarPlano(opcoes(), { ...pedido, escopo: { botId, tarefaId: '../outro' }, pasta })).toThrow();
  });

  it('exige imagem imutável, motor real e configuração explícita de isolamento', () => {
    const env = { AWIKA_ISOLAMENTO: 'podman', AWIKA_IMAGEM_MOTOR: imagem, AWIKA_DADOS: dados };
    expect(lerEnv(env).AWIKA_REDE_MOTOR).toBe('nenhuma');
    for (const invalido of [{ AWIKA_IMAGEM_MOTOR: 'latest' }, { AWIKA_ISOLAMENTO: 'local' }, { AWIKA_REDE_MOTOR: 'host' }, { AWIKA_MOTOR: 'simulado' }]) {
      expect(() => lerEnv({ ...env, ...invalido })).toThrow();
    }
    expect(() => lerEnv({ AWIKA_ISOLAMENTO: 'podman' })).toThrow();
    expect(() => opcoesIsoladas(lerEnv(env), 'win32', 1000)).toThrow();
    expect(() => opcoesIsoladas(lerEnv(env), 'linux', 0)).toThrow();
  });

  it('só aceita uma raiz explícita de assinaturas com Podman e caminho absoluto', () => {
    const env = { AWIKA_ISOLAMENTO: 'podman', AWIKA_IMAGEM_MOTOR: imagem };
    expect(() => lerEnv({ AWIKA_ASSINATURAS: '/privada' })).toThrow(/AWIKA_ASSINATURAS/);
    for (const raiz of ['', '/', './perfil', '~/.codex', '/x,y', '/pasta com espaços']) {
      expect(() => lerEnv({ ...env, AWIKA_ASSINATURAS: raiz })).toThrow(/AWIKA_ASSINATURAS/);
    }
    expect(lerEnv({ ...env, AWIKA_ASSINATURAS: '/privada' }).AWIKA_ASSINATURAS).toBe('/privada');
  });

  it.each(['AWIKA_ASSINATURAS_CLAUDE', 'AWIKA_ASSINATURAS_CODEX', 'AWIKA_ASSINATURAS_ANTIGRAVITY'])(
    'valida %s só no Podman e não a entrega ao executor',
    (campo) => {
      const env = { AWIKA_ISOLAMENTO: 'podman', AWIKA_IMAGEM_MOTOR: imagem };
      expect(() => lerEnv({ [campo]: '/privada' })).toThrow(campo);
      expect(() => lerEnv({ ...env, [campo]: 'relativa' })).toThrow(campo);
      expect(lerEnv({ ...env, [campo]: '/privada' })).toHaveProperty(campo, '/privada');
      expect(ambienteDoPodman({ [campo]: '/privada' })).not.toHaveProperty(campo);
    },
  );

  it.runIf(process.platform === 'linux' && !!process.getuid?.())('usa o perfil específico sem recorrer a outra conta quando falta o login', () => {
    const raiz = path.join(dados, 'instancia');
    const pasta = path.join(raiz, 'trabalho', botId);
    const comum = path.join(dados, 'comum');
    const separada = path.join(dados, 'separada');
    mkdirSync(pasta, { recursive: true });
    mkdirSync(comum, { mode: 0o700 });
    mkdirSync(separada, { mode: 0o700 });
    const env = { AWIKA_ISOLAMENTO: 'podman', AWIKA_IMAGEM_MOTOR: imagem, AWIKA_DADOS: raiz, AWIKA_ASSINATURAS: comum };
    for (const [motor, campo, arquivo] of [
      ['claude-code', 'AWIKA_ASSINATURAS_CLAUDE', 'claude/.credentials.json'],
      ['codex', 'AWIKA_ASSINATURAS_CODEX', 'codex/auth.json'],
      ['antigravity', 'AWIKA_ASSINATURAS_ANTIGRAVITY', '.gemini/antigravity-cli/antigravity-oauth-token'],
    ] as const) {
      const carregar = (valor: string) => opcoesIsoladas(lerEnv({ ...env, [campo]: valor }), 'linux', process.getuid?.());
      expect(() => carregar(raiz)).toThrow(campo);
      const especifica = carregar(separada);
      const p = { ...pedido, pasta, motor, acesso: 'assinatura' as const, ajusteDeAmbiente: undefined };
      const login = path.join(separada, arquivo);
      mkdirSync(path.dirname(path.join(comum, arquivo)), { recursive: true });
      writeFileSync(path.join(comum, arquivo), 'outra-conta');
      expect(() => criarPlano(especifica, p)).toThrow();
      mkdirSync(path.dirname(login), { recursive: true });
      writeFileSync(login, 'conta-escolhida');
      const plano = criarPlano(especifica, p);
      expect(plano.args.filter((a) => a.includes(separada) || a.includes(comum))).toEqual([
        `--mount=type=bind,src=${login},dst=/data/${arquivo},bind-nonrecursive,ro`,
      ]);
      expect(JSON.stringify(plano.inicio)).not.toContain(separada);
      chmodSync(separada, 0o750);
      expect(() => criarPlano(especifica, p)).toThrow(campo);
      chmodSync(separada, 0o700);
    }
  });

  it.runIf(process.platform === 'linux')('reutiliza só o login ativo e aceita a troca do arquivo pela CLI', () => {
    const assinaturas = path.join(dados, 'assinaturas');
    const raiz = path.join(dados, 'instancia');
    const pasta = path.join(raiz, 'trabalho', botId);
    mkdirSync(pasta, { recursive: true });
    mkdirSync(assinaturas, { mode: 0o700 });
    const op = { ...opcoes(), assinaturas, dados: raiz };
    for (const [motor, diretorio, arquivo] of [
      ['claude-code', 'claude', '.credentials.json'], ['codex', 'codex', 'auth.json'],
      ['antigravity', '.gemini/antigravity-cli', 'antigravity-oauth-token'],
    ] as const) {
      const p = { ...pedido, pasta, motor, ajusteDeAmbiente: undefined };
      const login = path.join(assinaturas, diretorio, arquivo);
      mkdirSync(path.dirname(login), { recursive: true });
      mkdirSync(path.join(raiz, diretorio), { recursive: true });
      writeFileSync(path.join(raiz, diretorio, arquivo), 'ignorado');
      expect(() => criarPlano(op, p)).toThrow();
      writeFileSync(login, 'inicial');
      const montagens = () => criarPlano(op, p).args.filter((a) => a.startsWith('--mount=') && a.includes(assinaturas));
      expect(montagens()).toEqual([`--mount=type=bind,src=${login},dst=/data/${diretorio}/${arquivo},bind-nonrecursive,ro`]);
      writeFileSync(login + '.novo', 'renovado');
      renameSync(login + '.novo', login);
      expect(montagens()).toHaveLength(1);
      expect(JSON.stringify(criarPlano(op, p).inicio)).not.toContain(assinaturas);
      linkSync(login, login + '.link');
      expect(montagens).toThrow();
      rmSync(login + '.link');
    }
    const chave = path.join(raiz, 'acessos', 'codex');
    mkdirSync(chave, { recursive: true });
    writeFileSync(path.join(chave, 'auth.json'), '{}');
    const codex = { ...pedido, pasta, motor: 'codex', ajusteDeAmbiente: { definir: { CODEX_HOME: chave }, tirar: [] } };
    expect(criarPlano(op, codex).args.join(' ')).not.toContain(assinaturas);
    expect(criarPlano(op, { ...pedido, pasta }).args.join(' ')).not.toContain(assinaturas);
    chmodSync(assinaturas, 0o755);
    expect(() => criarPlano(op, { ...pedido, pasta, ajusteDeAmbiente: undefined })).toThrow(/AWIKA_ASSINATURAS/);
  });

  it.runIf(process.platform === 'linux' && !!process.getuid?.())('recusa raiz compartilhada, redirecionada ou sobreposta aos dados', () => {
    const raiz = path.join(dados, 'instancia');
    const privada = path.join(dados, 'privada');
    const link = path.join(dados, 'atalho');
    mkdirSync(raiz, { mode: 0o700 });
    mkdirSync(privada, { mode: 0o700 });
    symlinkSync(privada, link);
    const carregar = (assinaturas: string, uid = process.getuid?.()) => opcoesIsoladas(lerEnv({
      AWIKA_ISOLAMENTO: 'podman', AWIKA_IMAGEM_MOTOR: imagem, AWIKA_DADOS: raiz, AWIKA_ASSINATURAS: assinaturas,
    }), 'linux', uid);
    const dentro = path.join(raiz, 'trabalho');
    mkdirSync(dentro, { mode: 0o700 });
    expect(carregar(privada).assinaturas).toBe(privada);
    for (const pasta of [dados, raiz, dentro, link, path.join(dados, 'inexistente')]) {
      expect(() => carregar(pasta)).toThrow(/AWIKA_ASSINATURAS/);
    }
    expect(() => carregar(privada, 1 + (process.getuid?.() ?? 0))).toThrow(/AWIKA_ASSINATURAS/);
    chmodSync(privada, 0o750);
    expect(() => carregar(privada)).toThrow(/AWIKA_ASSINATURAS/);
  });

  it('só monta o trabalho e a sessão, sem colocar texto, ambiente ou credencial na linha de comando', () => {
    const plano = criarPlano(opcoes(), pedido);
    const args = plano.args.join(' ');
    expect(plano.args).toEqual(expect.arrayContaining(['--network=none', '--read-only', '--cap-drop=ALL', '--pid=private', '--pull=never', '--rm']));
    expect(args).not.toMatch(/instrucoes privadas|pedido privado|valor-do-teste|token-do-gancho|\.sock|privileged|\.db|especialistas/);
    expect(plano.args.filter((a) => a.startsWith('--mount='))).toHaveLength(2);
    expect(plano.inicio.chave).toBe('valor-do-teste');
    expect(JSON.stringify(plano.inicio)).not.toContain('token-do-gancho');
    expect(() => criarPlano(opcoes(), { ...pedido, motor: 'antigravity' })).toThrow();
    expect(() => criarPlano(opcoes(), { ...pedido, pasta: dados })).toThrow();
    expect(() => criarPlano(opcoes(), { ...pedido, pasta: path.join(dados, 'trabalho', 'outro') })).toThrow();
  });

  it('o Antigravity separa a chave da assinatura, monta só conversas e recusa outro acesso ou decisão', () => {
    const motor = 'antigravity';
    const cli = '.gemini/antigravity-cli';
    const perfil = path.join(dados, cli);
    mkdirSync(perfil, { recursive: true });
    writeFileSync(path.join(perfil, 'antigravity-oauth-token'), 'login-ficticio');
    writeFileSync(path.join(perfil, 'settings.json'), '{}');
    const p = { ...pedido, motor, ajusteDeAmbiente: undefined };
    const login = criarPlano(opcoes(), p);
    expect(login.inicio.chave).toBeUndefined();
    expect(login.args.filter((a) => a.startsWith('--mount='))).toHaveLength(3);
    expect(login.args.join(' ')).toContain('antigravity-oauth-token,bind-nonrecursive,ro');
    expect(login.args.join(' ')).not.toMatch(/login-ficticio|settings\.json/);
    expect(login.args.join(' ')).toContain(path.join('sessoes-isoladas', motor, 'assinatura', botId, 'conversa'));
    const ajusteDeAmbiente = { definir: { GEMINI_API_KEY: 'chave-ficticia' }, tirar: [] };
    const chave = criarPlano(opcoes(), { ...p, ajusteDeAmbiente, acesso: 'chave' });
    expect(chave.inicio.chave).toBe('chave-ficticia');
    expect(chave.args.join(' ')).not.toMatch(/chave-ficticia|oauth-token|GEMINI_API_KEY/);
    expect(chave.args.filter((a) => a.startsWith('--mount='))).toHaveLength(2);
    expect(chave.args.join(' ')).toContain(path.join('sessoes-isoladas', motor, 'chave', botId, 'conversa'));
    expect(chave.args.join(' ')).toContain('dst=/data/.gemini/antigravity-cli/conversations,bind-nonrecursive,rw');
    expect(() => criarPlano(opcoes(), { ...p, acesso: 'chave' })).toThrow();
    expect(() => criarPlano(opcoes(), { ...p, acesso: 'assinatura', ajusteDeAmbiente })).toThrow();
    expect(() => criarPlano(opcoes(), { ...pedido, motor })).toThrow();
    expect(() => criarPlano(opcoes(), { ...p, saida: { esquema: {} } })).toThrow();
    expect(Inicio.safeParse({ ...login.inicio, saida: { esquema: {} } }).success).toBe(false);
    expect(Inicio.safeParse({ ...chave.inicio, motor: 'codex' }).success).toBe(false);
  });

  it('uma tarefa não compartilha sessão com conversa, outro bot ou outra tarefa no ambiente', () => {
    const pasta = path.join(dados, 'trabalho', 'amb-' + botId);
    mkdirSync(pasta);
    const tarefa = { ...pedido, pasta, escopo: { botId, tarefaId } };
    const planos = [pedido, tarefa, { ...tarefa, escopo: { botId, tarefaId: botId } }, { ...tarefa, escopo: { botId: tarefaId, tarefaId } }];
    const sessoes = planos.map((p) => criarPlano(opcoes(), p).args.find((v) => v.includes('/data/claude/projects')));
    expect(new Set(sessoes).size).toBe(planos.length);
    const conversas = planos.map((p) => criarPlano(opcoes(), {
      ...p, motor: 'antigravity', ajusteDeAmbiente: { definir: { GEMINI_API_KEY: 'teste' }, tirar: [] },
    }).args.find((v) => v.includes('/antigravity-cli/conversations')));
    expect(new Set(conversas).size).toBe(planos.length);
    expect(criarPlano(opcoes(), tarefa).args).toContain(sessoes[1]);
    const revisor = criarPlano(opcoes(), { ...tarefa, escopo: undefined, saida: { esquema: {}, permitirLeitura: true } });
    expect(revisor.args.filter((a) => a.startsWith('--mount='))).toEqual([expect.stringMatching(/,ro$/)]);
    const juiz = criarPlano(opcoes(), { ...pedido, escopo: undefined, saida: { esquema: {} } });
    expect(juiz.args.some((a) => a.startsWith('--mount='))).toBe(false);
  });

  it('recusa o trabalho redirecionado, inclusive quando o nome do diretório é válido', () => {
    const pasta = path.join(dados, 'trabalho', 'amb-' + botId);
    symlinkSync(dados, pasta, 'junction');
    expect(() => criarPlano(opcoes(), { ...pedido, pasta, escopo: { botId, tarefaId } })).toThrow();
  });

  it('isola a autenticação do Codex e recusa pasta de chave diferente da esperada', () => {
    const pasta = path.join(dados, 'acessos', 'codex');
    const codex = { ...pedido, motor: 'codex', ajusteDeAmbiente: { definir: { CODEX_HOME: pasta }, tirar: [] } };
    expect(() => criarPlano(opcoes(), codex)).toThrow();
    mkdirSync(pasta, { recursive: true });
    writeFileSync(path.join(pasta, 'auth.json'), '{}');
    const plano = criarPlano(opcoes(), codex);
    expect(plano.args.filter((v) => v.includes('auth.json'))).toEqual([expect.stringMatching(/auth\.json,bind-nonrecursive,ro$/)]);
    expect(() => criarPlano(opcoes(), { ...codex, ajusteDeAmbiente: { definir: { CODEX_HOME: dados }, tirar: [] } })).toThrow();
  });

  it('transporta apenas motivos de acesso conhecidos do executor', () => {
    const fim = { estado: 'falhou', texto: 'Aviso', sessao: null, falha: 'login_claude' };
    expect(lerEvento(JSON.stringify({ fim }))).toEqual({ fim });
    expect(() => lerEvento(JSON.stringify({ fim: { ...fim, falha: 'qualquer' } }))).toThrow();
  });

  it('descarta evento inválido, decisão forjada e resultado sem estado', () => {
    for (const s of ['{}', 'ilegível', '{"decisao":"allow"}', '{"fim":{"texto":"abc"}}', '{"texto":"abc","fim":{}}']) {
      expect(() => lerEvento(s)).toThrow();
    }
  });

  it('valida o quadro tipado da ponte Google e recusa excesso de tamanho ou campos extras', () => {
    expect(lerEvento(JSON.stringify({ google: 1, corpo: '{"servico":"calendar"}' }))).toEqual({
      google: 1,
      corpo: '{"servico":"calendar"}',
    });
    expect(() => lerEvento(JSON.stringify({ google: 0, corpo: '{}' }))).toThrow();
    expect(() => lerEvento(JSON.stringify({ google: 1, corpo: '{}', extra: true }))).toThrow();
    expect(() => lerEvento(JSON.stringify({ google: 1, corpo: 'x'.repeat(TAMANHO_MAXIMO_PEDIDO_GOOGLE + 1) }))).toThrow();

    expect(Decisao.parse({ google: 1, status: 200, resposta: { ok: true, resumo: 'ok' } })).toEqual({
      google: 1,
      status: 200,
      resposta: { ok: true, resumo: 'ok' },
    });
    expect(Decisao.parse({ google: 2, status: 403, resposta: { ok: false, erro: 'permissao_negada' } })).toEqual({
      google: 2,
      status: 403,
      resposta: { ok: false, erro: 'permissao_negada' },
    });
    expect(() => Decisao.parse({ google: 1, status: 999, resposta: { ok: true, resumo: 'ok' } })).toThrow();
    expect(() => Decisao.parse({ google: 1, status: 200, resposta: { ok: true, resumo: 'ok', token: 'vazar' } })).toThrow();
  });

  it('propaga mcpGoogle apenas para turnos de bot e recusa em turnos de decisor', () => {
    const semGoogle = criarPlano(opcoes(), pedido);
    expect(semGoogle.inicio.mcpGoogle).toBeUndefined();

    const comGoogle = criarPlano(opcoes(), { ...pedido, mcpGoogle: true });
    expect(comGoogle.inicio.mcpGoogle).toBe(true);

    const decisor = criarPlano(opcoes(), { ...pedido, escopo: undefined, saida: { esquema: {} }, mcpGoogle: true });
    expect(decisor.inicio.mcpGoogle).toBeUndefined();

    expect(Inicio.safeParse({ ...comGoogle.inicio, saida: { esquema: {} } }).success).toBe(false);
  });
});
