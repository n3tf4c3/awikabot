import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';
import { normalizarCodigoPareamento } from '@awikabot/core';
import { criarAmbiente } from './ambientes';
import { abrirBanco, EsquemaMaisNovo, VERSAO_DO_ESQUEMA } from './banco';
import { criarBot } from './bots';
import { inserirMensagem } from './conversa';
import { criarCodigo, parear } from './dispositivos';
import { codificarProjetoClaude, MigracaoRecusada, migrarBackupCompose, validarPastaDeDadosIsolada } from './migrar-isolado';
import { criarTarefa } from './tarefas';
import { escreverTar, lerTar, type EntradaTar } from './tar';

const pasta = mkdtempSync(path.join(os.tmpdir(), 'awikabot-migrar-'));
afterAll(() => {
  rmSync(pasta, { recursive: true, force: true, maxRetries: 5 });
});

function sha256(bytes: Buffer): string {
  return createHash('sha256').update(bytes).digest('hex');
}

function gravarTarComSha(arquivo: string, entradas: EntradaTar[]): string {
  mkdirSync(path.dirname(arquivo), { recursive: true });
  const bytes = escreverTar(entradas);
  writeFileSync(arquivo, bytes);
  const hash = sha256(bytes);
  writeFileSync(`${arquivo}.sha256`, `${hash}  ${path.basename(arquivo)}\n`, 'ascii');
  return hash;
}

function criarCenarioCompose(nome: string) {
  const dir = path.join(pasta, nome);
  mkdirSync(dir, { recursive: true });
  const dbPath = path.join(dir, 'awikabot.db');
  const banco = abrirBanco(dbPath);
  try {
    parear(banco, normalizarCodigoPareamento(criarCodigo(banco)), 'Desktop');
    const botClaude = criarBot(banco, { nome: 'ClaudeBot', instrucoes: '', modelo: null, motor: 'claude-code' });
    const botClaudeChave = criarBot(banco, { nome: 'ClaudeKey', instrucoes: '', modelo: null, motor: 'claude-code', acesso: 'chave' });
    const botCodex = criarBot(banco, { nome: 'CodexBot', instrucoes: '', modelo: null, motor: 'codex' });
    const ambiente = criarAmbiente(banco, { nome: 'Projeto' });
    const tarefaClaude = criarTarefa(banco, ambiente.id, {
      botId: botClaude.id,
      templateId: null,
      titulo: 'Tarefa Claude',
      descricao: '',
      prioridade: 1,
    });
    const tarefaCodex = criarTarefa(banco, ambiente.id, {
      botId: botCodex.id,
      templateId: null,
      titulo: 'Tarefa Codex',
      descricao: '',
      prioridade: 1,
    });
    if (!tarefaClaude.ok || !tarefaCodex.ok) throw new Error('falha ao montar tarefas do teste');

    const sessaoConvClaude = '11111111-1111-1111-1111-111111111111';
    const sessaoConvClaudeChave = '22222222-2222-2222-2222-222222222222';
    const sessaoConvCodex = '33333333-3333-3333-3333-333333333333';
    const sessaoTarefaClaude = '44444444-4444-4444-4444-444444444444';
    const sessaoTarefaCodex = '55555555-5555-5555-5555-555555555555';

    banco.prepare('UPDATE bots SET sessao_motor = ? WHERE id = ?').run(sessaoConvClaude, botClaude.id);
    banco.prepare('UPDATE bots SET sessao_motor = ? WHERE id = ?').run(sessaoConvClaudeChave, botClaudeChave.id);
    banco.prepare('UPDATE bots SET sessao_motor = ? WHERE id = ?').run(sessaoConvCodex, botCodex.id);
    banco.prepare('UPDATE tarefas SET sessao_motor = ? WHERE id = ?').run(sessaoTarefaClaude, tarefaClaude.tarefa.id);
    banco.prepare('UPDATE tarefas SET sessao_motor = ? WHERE id = ?').run(sessaoTarefaCodex, tarefaCodex.tarefa.id);

    inserirMensagem(banco, { botId: botClaude.id, papel: 'usuario', texto: 'oi', estado: 'completa' });
    inserirMensagem(banco, { botId: botClaude.id, papel: 'bot', texto: 'olá', estado: 'completa' });

    const ids = {
      botClaude: botClaude.id,
      botClaudeChave: botClaudeChave.id,
      botCodex: botCodex.id,
      ambiente: ambiente.id,
      tarefaClaude: tarefaClaude.tarefa.id,
      tarefaCodex: tarefaCodex.tarefa.id,
      sessaoConvClaude,
      sessaoConvClaudeChave,
      sessaoConvCodex,
      sessaoTarefaClaude,
      sessaoTarefaCodex,
    };
    banco.close();

    const dbBytes = readFileSync(dbPath);
    const slugConvClaude = codificarProjetoClaude(`/data/trabalho/${ids.botClaude}`);
    const slugConvClaudeChave = codificarProjetoClaude(`/data/trabalho/${ids.botClaudeChave}`);
    const slugTarefaClaude = codificarProjetoClaude(`/data/trabalho/amb-${ids.ambiente}`);

    const entradas: EntradaTar[] = [
      { tipo: 'arquivo', nome: 'awikabot.db', modo: 0o600, mtime: 100, conteudo: dbBytes },
      { tipo: 'diretorio', nome: 'trabalho', modo: 0o700, mtime: 100 },
      { tipo: 'diretorio', nome: `trabalho/amb-${ids.ambiente}`, modo: 0o700, mtime: 100 },
      {
        tipo: 'arquivo',
        nome: `trabalho/amb-${ids.ambiente}/anotação.md`,
        modo: 0o600,
        mtime: 101,
        conteudo: Buffer.from('# nota do ambiente\n', 'utf8'),
      },
      { tipo: 'diretorio', nome: 'claude', modo: 0o700, mtime: 100 },
      { tipo: 'diretorio', nome: 'claude/projects', modo: 0o700, mtime: 100 },
      { tipo: 'diretorio', nome: `claude/projects/${slugConvClaude}`, modo: 0o700, mtime: 100 },
      {
        tipo: 'arquivo',
        nome: `claude/projects/${slugConvClaude}/${sessaoConvClaude}.jsonl`,
        modo: 0o600,
        mtime: 102,
        conteudo: Buffer.from('{"etiqueta":"conv-claude"}\n'),
      },
      {
        tipo: 'arquivo',
        nome: `claude/projects/${slugConvClaude}/${sessaoConvClaude}/subagents/a.jsonl`,
        modo: 0o600,
        mtime: 102,
        conteudo: Buffer.from('{"sub":1}\n'),
      },
      { tipo: 'diretorio', nome: `claude/projects/${slugConvClaudeChave}`, modo: 0o700, mtime: 100 },
      {
        tipo: 'arquivo',
        nome: `claude/projects/${slugConvClaudeChave}/${sessaoConvClaudeChave}.jsonl`,
        modo: 0o600,
        mtime: 103,
        conteudo: Buffer.from('{"etiqueta":"conv-claude-chave"}\n'),
      },
      { tipo: 'diretorio', nome: `claude/projects/${slugTarefaClaude}`, modo: 0o700, mtime: 100 },
      {
        tipo: 'arquivo',
        nome: `claude/projects/${slugTarefaClaude}/${sessaoTarefaClaude}.jsonl`,
        modo: 0o600,
        mtime: 104,
        conteudo: Buffer.from('{"etiqueta":"tarefa-claude"}\n'),
      },
      // Turno do juiz / órfão sem referência no banco: deve ficar de fora e ser contabilizado.
      {
        tipo: 'arquivo',
        nome: 'claude/projects/-data-decisor/99999999-9999-9999-9999-999999999999.jsonl',
        modo: 0o600,
        mtime: 105,
        conteudo: Buffer.from('{"juiz":true}\n'),
      },
      { tipo: 'diretorio', nome: 'codex', modo: 0o700, mtime: 100 },
      { tipo: 'diretorio', nome: 'codex/sessions', modo: 0o700, mtime: 100 },
      { tipo: 'diretorio', nome: 'codex/sessions/2026/12/14', modo: 0o700, mtime: 100 },
      {
        tipo: 'arquivo',
        nome: `codex/sessions/2026/12/14/rollout-2026-12-14T10-00-00-${sessaoConvCodex}.jsonl`,
        modo: 0o600,
        mtime: 106,
        conteudo: Buffer.from('{"etiqueta":"conv-codex"}\n'),
      },
      {
        tipo: 'arquivo',
        nome: `codex/sessions/2026/12/14/rollout-2026-12-14T10-05-00-${sessaoTarefaCodex}.jsonl`,
        modo: 0o600,
        mtime: 107,
        conteudo: Buffer.from('{"etiqueta":"tarefa-codex"}\n'),
      },
      {
        tipo: 'arquivo',
        nome: 'codex/sessions/2026/12/14/rollout-2026-12-14T10-09-00-00000000-0000-0000-0000-000000000000.jsonl',
        modo: 0o600,
        mtime: 108,
        conteudo: Buffer.from('{"orfao":true}\n'),
      },
    ];

    const origemTar = path.join(dir, 'compose.tar');
    gravarTarComSha(origemTar, entradas);
    return { dir, origemTar, dbBytes, ids, entradas };
  } finally {
    if (banco.isOpen) banco.close();
  }
}

describe('migração de backup do Compose para o formato isolado', () => {
  it('codifica caminhos de projeto do Claude e valida AWIKA_DADOS de destino', () => {
    expect(codificarProjetoClaude('/var/lib/awika_prod/dados/trabalho/amb-abc123')).toBe(
      '-var-lib-awika-prod-dados-trabalho-amb-abc123',
    );
    expect(validarPastaDeDadosIsolada('/var/lib/awikabot/dados/')).toBe('/var/lib/awikabot/dados');
    for (const ruim of ['', 'relativo', '/', '/data', '/data/sub', '/var//dados', '/var/../etc', '/var/com espaço']) {
      expect(() => validarPastaDeDadosIsolada(ruim)).toThrow(MigracaoRecusada);
    }
  });

  it('converte sessões de conversa e tarefa (Claude e Codex), preserva hashes e ajusta o slug do Claude ao novo caminho', () => {
    const cenario = criarCenarioCompose('completo');
    const destinoTar = path.join(cenario.dir, 'isolado.tar');
    const destinoDados = '/srv/awika_svc/dados';

    const resumo = migrarBackupCompose({
      origem: cenario.origemTar,
      destino: destinoTar,
      pastaDadosDestino: destinoDados,
    });

    expect(resumo).toMatchObject({
      arquivo: destinoTar,
      sha256Arquivo: `${destinoTar}.sha256`,
      versaoDoEsquema: VERSAO_DO_ESQUEMA,
      bots: 3,
      mensagens: 2,
      aparelhosAtivos: 1,
      referenciasConversa: 3,
      referenciasTarefa: 2,
      sessoesMigradas: { claude: 3, codex: 2 },
      sessoesAusentes: 0,
      arquivosNaoAtribuidos: { claude: 1, codex: 1 },
      arquivosTrabalho: 1,
      bancoSha256: sha256(cenario.dbBytes),
    });

    // Confere .sha256 gerado ao lado do tar.
    const bytesSaida = readFileSync(destinoTar);
    expect(sha256(bytesSaida)).toBe(resumo.tarSha256);
    expect(readFileSync(`${destinoTar}.sha256`, 'utf8')).toBe(`${resumo.tarSha256}  isolado.tar\n`);

    const lidas = lerTar(bytesSaida);
    const mapa = new Map(lidas.map((e) => [e.nome, e]));

    // Todo diretório pai aparece antes de cada filho (requisito de deploy/backup-isolado.py).
    const vistos = new Set<string>();
    for (const item of lidas) {
      const pai = item.nome.includes('/') ? item.nome.slice(0, item.nome.lastIndexOf('/')) : '';
      if (pai) expect(vistos.has(pai)).toBe(true);
      vistos.add(item.nome);
    }

    const { ids } = cenario;
    const slugNovoConvClaude = codificarProjetoClaude(`${destinoDados}/trabalho/${ids.botClaude}`);
    const slugNovoConvChave = codificarProjetoClaude(`${destinoDados}/trabalho/${ids.botClaudeChave}`);
    const slugNovoTarefa = codificarProjetoClaude(`${destinoDados}/trabalho/amb-${ids.ambiente}`);

    const arqConvClaude = mapa.get(
      `sessoes-isoladas/claude-code/assinatura/${ids.botClaude}/conversa/${slugNovoConvClaude}/${ids.sessaoConvClaude}.jsonl`,
    );
    const arqSubagente = mapa.get(
      `sessoes-isoladas/claude-code/assinatura/${ids.botClaude}/conversa/${slugNovoConvClaude}/${ids.sessaoConvClaude}/subagents/a.jsonl`,
    );
    const arqConvChave = mapa.get(
      `sessoes-isoladas/claude-code/chave/${ids.botClaudeChave}/conversa/${slugNovoConvChave}/${ids.sessaoConvClaudeChave}.jsonl`,
    );
    const arqTarefaClaude = mapa.get(
      `sessoes-isoladas/claude-code/assinatura/${ids.botClaude}/${ids.tarefaClaude}/${slugNovoTarefa}/${ids.sessaoTarefaClaude}.jsonl`,
    );
    const arqConvCodex = mapa.get(
      `sessoes-isoladas/codex/assinatura/${ids.botCodex}/conversa/2026/12/14/rollout-2026-12-14T10-00-00-${ids.sessaoConvCodex}.jsonl`,
    );
    const arqTarefaCodex = mapa.get(
      `sessoes-isoladas/codex/assinatura/${ids.botCodex}/${ids.tarefaCodex}/2026/12/14/rollout-2026-12-14T10-05-00-${ids.sessaoTarefaCodex}.jsonl`,
    );
    const arqTrabalho = mapa.get(`trabalho/amb-${ids.ambiente}/anotação.md`);

    expect(arqConvClaude?.tipo === 'arquivo' && arqConvClaude.conteudo.toString()).toBe('{"etiqueta":"conv-claude"}\n');
    expect(arqSubagente?.tipo === 'arquivo' && arqSubagente.conteudo.toString()).toBe('{"sub":1}\n');
    expect(arqConvChave?.tipo === 'arquivo' && arqConvChave.conteudo.toString()).toBe('{"etiqueta":"conv-claude-chave"}\n');
    expect(arqTarefaClaude?.tipo === 'arquivo' && arqTarefaClaude.conteudo.toString()).toBe('{"etiqueta":"tarefa-claude"}\n');
    expect(arqConvCodex?.tipo === 'arquivo' && arqConvCodex.conteudo.toString()).toBe('{"etiqueta":"conv-codex"}\n');
    expect(arqTarefaCodex?.tipo === 'arquivo' && arqTarefaCodex.conteudo.toString()).toBe('{"etiqueta":"tarefa-codex"}\n');
    expect(arqTrabalho?.tipo === 'arquivo' && arqTrabalho.conteudo.toString('utf8')).toBe('# nota do ambiente\n');

    // Órfãos / juiz não entram em sessoes-isoladas/.
    expect([...mapa.keys()].some((k) => k.includes('99999999') || k.includes('00000000'))).toBe(false);
  });

  it('respeita acessoPadrao customizado para bots com acesso herdado', () => {
    const cenario = criarCenarioCompose('acesso-padrao');
    const destinoTar = path.join(cenario.dir, 'isolado-chave.tar');

    migrarBackupCompose({
      origem: cenario.origemTar,
      destino: destinoTar,
      pastaDadosDestino: '/srv/awika/dados',
      acessoPadrao: { codex: 'chave' },
    });

    const nomes = lerTar(readFileSync(destinoTar)).map((e) => e.nome);
    expect(nomes.some((n) => n.startsWith(`sessoes-isoladas/codex/chave/${cenario.ids.botCodex}/conversa/`))).toBe(true);
    expect(nomes.some((n) => n.startsWith(`sessoes-isoladas/claude-code/assinatura/${cenario.ids.botClaude}/conversa/`))).toBe(true);
  });

  it('recusa backup com credencial, destino existente, sha256 divergente, turno em andamento ou sessão ausente', () => {
    const cenario = criarCenarioCompose('recusas');
    const destino = path.join(cenario.dir, 'saida.tar');

    // 1. Destino já existe -> recusa sem tocar
    writeFileSync(destino, 'existente');
    expect(() => migrarBackupCompose({ origem: cenario.origemTar, destino, pastaDadosDestino: '/srv/dados' })).toThrow(MigracaoRecusada);
    expect(readFileSync(destino, 'utf8')).toBe('existente');
    rmSync(destino);

    // 2. SHA-256 inválido
    const shaOriginal = readFileSync(`${cenario.origemTar}.sha256`, 'utf8');
    writeFileSync(`${cenario.origemTar}.sha256`, `${'0'.repeat(64)}  compose.tar\n`);
    expect(() => migrarBackupCompose({ origem: cenario.origemTar, destino, pastaDadosDestino: '/srv/dados' })).toThrow(MigracaoRecusada);
    expect(existsSync(destino)).toBe(false);
    writeFileSync(`${cenario.origemTar}.sha256`, shaOriginal);

    // 3. Backup contendo credencial (ex.: claude/.credentials.json, codex/auth.json, acessos/, .gemini)
    for (const intruso of [
      'claude/.credentials.json',
      'codex/auth.json',
      'acessos/claude-code',
      'trabalho/.gemini/token',
      'trabalho/antigravity-oauth-token',
    ]) {
      const ruim = path.join(cenario.dir, `ruim-${intruso.replace(/[^a-z0-9]/gi, '_')}.tar`);
      gravarTarComSha(ruim, [
        ...cenario.entradas,
        { tipo: 'arquivo', nome: intruso, modo: 0o600, mtime: 1, conteudo: Buffer.from('segredo') },
      ]);
      expect(() => migrarBackupCompose({ origem: ruim, destino, pastaDadosDestino: '/srv/dados' })).toThrow(MigracaoRecusada);
      expect(existsSync(destino)).toBe(false);
    }

    // 4. Sessão referenciada no banco ausente no tar -> recusa por padrão, aceita só com opt-in
    const semSessao = path.join(cenario.dir, 'sem-sessao.tar');
    gravarTarComSha(
      semSessao,
      cenario.entradas.filter((e) => !e.nome.includes(cenario.ids.sessaoConvCodex)),
    );
    expect(() => migrarBackupCompose({ origem: semSessao, destino, pastaDadosDestino: '/srv/dados' })).toThrow(MigracaoRecusada);
    expect(existsSync(destino)).toBe(false);

    const parcial = migrarBackupCompose({
      origem: semSessao,
      destino,
      pastaDadosDestino: '/srv/dados',
      permitirSessoesAusentes: true,
    });
    expect(parcial.sessoesAusentes).toBe(1);
    expect(parcial.sessoesMigradas).toEqual({ claude: 3, codex: 1 });
  });

  it('recusa banco com turno em andamento ou esquema mais novo', () => {
    const dir = path.join(pasta, 'banco-estados');
    mkdirSync(dir, { recursive: true });
    const dbPath = path.join(dir, 'awikabot.db');
    const banco = abrirBanco(dbPath);
    const bot = criarBot(banco, { nome: 'Bot', instrucoes: '', modelo: null });
    inserirMensagem(banco, { botId: bot.id, papel: 'bot', texto: 'parcial', estado: 'em_andamento' });
    banco.close();

    const tarAndamento = path.join(dir, 'andamento.tar');
    gravarTarComSha(tarAndamento, [{ tipo: 'arquivo', nome: 'awikabot.db', modo: 0o600, mtime: 1, conteudo: readFileSync(dbPath) }]);
    expect(() =>
      migrarBackupCompose({ origem: tarAndamento, destino: path.join(dir, 'out1.tar'), pastaDadosDestino: '/srv/dados' }),
    ).toThrow(MigracaoRecusada);

    // Esquema mais novo
    const dbFuturo = path.join(dir, 'futuro.db');
    const b2 = abrirBanco(dbFuturo);
    b2.close();
    const raw = new DatabaseSync(dbFuturo);
    raw.exec(`PRAGMA user_version = ${VERSAO_DO_ESQUEMA + 1}`);
    raw.close();

    const tarFuturo = path.join(dir, 'futuro.tar');
    gravarTarComSha(tarFuturo, [{ tipo: 'arquivo', nome: 'awikabot.db', modo: 0o600, mtime: 1, conteudo: readFileSync(dbFuturo) }]);
    expect(() =>
      migrarBackupCompose({ origem: tarFuturo, destino: path.join(dir, 'out2.tar'), pastaDadosDestino: '/srv/dados' }),
    ).toThrow(EsquemaMaisNovo);
  });

  it('funciona via subcomando CLI sem vazar nomes de bots ou conteúdo de conversa', () => {
    const servidor = fileURLToPath(new URL('../dist/server.mjs', import.meta.url));
    if (!existsSync(servidor)) {
      const cwd = fileURLToPath(new URL('../', import.meta.url));
      const build = spawnSync(process.execPath, ['build.mjs'], { cwd, encoding: 'utf8' });
      expect(build.status, build.stderr).toBe(0);
    }

    const cenario = criarCenarioCompose('cli');
    const destino = path.join(cenario.dir, 'cli-isolado.tar');

    // Uso inválido -> código 64
    const invalido = spawnSync(process.execPath, [servidor, 'migrar-compose-para-isolado', cenario.origemTar], {
      encoding: 'utf8',
    });
    expect(invalido.status).toBe(64);

    // Execução válida
    const ok = spawnSync(
      process.execPath,
      [servidor, 'migrar-compose-para-isolado', cenario.origemTar, destino, '--dados=/var/lib/awikabot/dados'],
      { encoding: 'utf8' },
    );
    expect(ok.status, ok.stderr).toBe(0);
    expect(ok.stdout).toContain('Backup isolado migrado em');
    expect(ok.stdout).toContain('sessões migradas: 3 Claude Code, 2 Codex');
    expect(ok.stdout).toContain('sh deploy/restaurar.sh --isolado /var/lib/awikabot/dados');
    // Nunca imprime nomes de bots ou conteúdo de conversa na saída.
    expect(ok.stdout).not.toContain('ClaudeBot');
    expect(ok.stdout).not.toContain('CodexBot');
    expect(ok.stdout).not.toContain('conv-claude');
    expect(existsSync(destino)).toBe(true);
    expect(existsSync(`${destino}.sha256`)).toBe(true);

    // Repetir no mesmo destino -> recusa com código 1
    const repetido = spawnSync(
      process.execPath,
      [servidor, 'migrar-compose-para-isolado', cenario.origemTar, destino, '--dados=/var/lib/awikabot/dados'],
      { encoding: 'utf8' },
    );
    expect(repetido.status).toBe(1);
  });
});
