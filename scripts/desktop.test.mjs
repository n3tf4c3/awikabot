// node --test scripts/desktop.test.mjs. Os testes que escrevem usam um checkout descartável.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, linkSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import process from 'node:process';
import { test } from 'node:test';
import { pathToFileURL, URL } from 'node:url';

import { ESCALA_NA_BARRA, ESCALA_NO_ANDROID, desenhar, png } from './icone.mjs';

test('o ícone do Windows mantém dois olhos separados na bandeja e na barra de tarefas', () => {
  const ico = readFileSync(new URL('../apps/desktop/crates/app/recursos/awikabot.ico', import.meta.url));
  for (const lado of [16, 20, 24, 32, 40, 48]) {
    const entradas = Array.from({ length: ico.readUInt16LE(4) }, (_, i) => 6 + 16 * i);
    const entrada = entradas.find((i) => ico[i] === lado && ico[i + 1] === lado);
    assert.ok(entrada, `falta o ícone de ${lado} px`);
    // Nos tamanhos pequenos o .ico guarda um bitmap BGRA de baixo para cima.
    const meio = ico.readUInt32LE(entrada + 12) + 40 + (lado / 2 - 1) * lado * 4;
    const faixa = Array.from({ length: lado }, (_, x) => {
      const [b, g, r, a] = ico.subarray(meio + x * 4, meio + x * 4 + 4);
      return a > 192 && Math.min(r, g, b) > 170 ? 'o' : '.';
    }).join('');
    assert.match(faixa, /^\.+o+\.+o+\.+$/, `olhos em ${lado} px`);
  }
});

test('o desenho ampliado cabe na barra do Mac e no recorte adaptativo do Android', () => {
  const barra = desenhar(36, { quadro: 'nenhum', escala: ESCALA_NA_BARRA, umaCor: [0, 0, 0] });
  const arquivo = new URL('../apps/desktop/crates/app/recursos/barra-de-menus.png', import.meta.url);
  assert.deepEqual(readFileSync(arquivo), png(36, 36, barra));
  for (let i = 0; i < 36 * 36; i++) {
    if (barra[4 * i + 3]) assert.ok(i >= 36 && i < 35 * 36 && i % 36 !== 0 && i % 36 !== 35);
  }
  // A área segura tem 66 pontos de diâmetro em uma grade de 108.
  const lado = 432;
  const frente = desenhar(lado, { quadro: 'nenhum', escala: ESCALA_NO_ANDROID });
  let raio = 0;
  for (let i = 0; i < lado * lado; i++) {
    if (frente[4 * i + 3]) raio = Math.max(raio, Math.hypot(i % lado + 0.5 - lado / 2, Math.floor(i / lado) + 0.5 - lado / 2));
  }
  assert.ok(raio > 0 && raio <= lado * 33 / 108, `raio de ${raio} px`);
});

function preparar(t) {
  const raiz = mkdtempSync(join(tmpdir(), 'awikabot-cargo-'));
  t.after(() => rmSync(raiz, { recursive: true, force: true, maxRetries: 5 }));
  const desktop = join(raiz, 'apps', 'desktop');
  const debug = join(desktop, 'target', 'debug');
  const deps = join(debug, 'deps');
  const gravar = (arquivo, texto = 'teste', antigo = false) => {
    mkdirSync(dirname(arquivo), { recursive: true });
    writeFileSync(arquivo, texto);
    if (antigo) utimesSync(arquivo, 1, 1);
    return arquivo;
  };
  mkdirSync(join(raiz, 'scripts'));
  const copiar = (nome) => {
    const destino = join(raiz, 'scripts', nome);
    copyFileSync(new URL(nome, import.meta.url), destino);
    return destino;
  };
  gravar(join(desktop, 'Cargo.toml'), '[workspace.package]\nversion = "0.1.14"\n');
  gravar(join(desktop, '.cargo', 'config.toml'), '[target.x86_64-pc-windows-msvc]\nrustflags = ["-C", "target-feature=+crt-static"]\n');
  return { raiz, desktop, debug, deps, gravar, copiar };
}

test('o comando usa a pasta do desktop e isola o target do checkout', async (t) => {
  const { desktop, copiar } = preparar(t);
  const { comando } = await import(pathToFileURL(copiar('cargo-desktop.mjs')));
  for (const acao of ['build', 'run', 'fmt', 'clippy', 'test', 'check']) {
    const { args, cwd, env } = comando(acao, { CARGO_TARGET_DIR: 'outra', CARGO_BUILD_BUILD_DIR: 'outra' });
    assert.equal(cwd, desktop);
    assert.equal(env.CARGO_TARGET_DIR, join(desktop, 'target'));
    assert.equal(env.CARGO_BUILD_BUILD_DIR, env.CARGO_TARGET_DIR);
    assert.equal(args[0], acao);
    if (acao !== 'fmt') assert.ok(args.includes('--locked'));
    if (acao === 'clippy') assert.deepEqual(args.slice(-3), ['--', '-D', 'warnings']);
  }
  const ambiente = { RUSTFLAGS: '-C opt-level=1', cargo_encoded_rustflags: 'outra', PATH: 'preservado' };
  const { env } = comando('build', ambiente, 'win32');
  assert.equal(env.RUSTFLAGS, undefined);
  assert.equal(env.cargo_encoded_rustflags, undefined);
  assert.equal(env.PATH, ambiente.PATH);
  assert.equal(comando('build', ambiente, 'darwin').env.RUSTFLAGS, ambiente.RUSTFLAGS);
  assert.throws(() => comando('clean'));
});

function comandoDeLimpeza(raiz, copiar) {
  const script = copiar('limpar-cache-desktop.ps1');
  return (...args) => {
    const r = spawnSync('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script, ...args],
      { cwd: raiz, encoding: 'utf8', timeout: 30000 });
    assert.ifError(r.error);
    return { status: r.status, texto: r.stdout + r.stderr };
  };
}

function cenario(t) {
  const { raiz, debug, deps, gravar, copiar } = preparar(t);
  const executar = comandoDeLimpeza(raiz, copiar);
  gravar(join(debug, '..', 'CACHEDIR.TAG'), 'Signature: 8a477f597d28d172789f06886806bc55\n');
  gravar(join(debug, '.cargo-build-lock'), '');
  const crt = ['-C', 'target-feature=+crt-static'];
  function criar(id, pacote, tipo, nome, ext, { flags = crt, perfil = 1, cliente, recente = false } = {}) {
    const hash = id.repeat(16);
    const pasta = join(debug, '.fingerprint', pacote + '-' + hash);
    const marca = { rustc: 123, profile: perfil, target: 42, features: '[]', path: 12, config: 456, compile_kind: 0,
      rustflags: flags, deps: cliente ? [[42, 'awikabot_cliente', false, cliente]] : [] };
    gravar(join(pasta, tipo + '.json'), JSON.stringify(marca));
    gravar(join(pasta, tipo), hash);
    const base = nome + '-' + hash;
    return ext.map((sufixo) => gravar(join(deps, base + '.' + sufixo), 'conteudo', !recente));
  }
  const lib = (id, versao) => {
    const arquivos = criar(id, 'awikabot-cliente', 'lib-awikabot_cliente', 'libawikabot_cliente', ['rlib', 'rmeta']);
    gravar(join(deps, 'awikabot_cliente-' + id.repeat(16) + '.d'), '# env-dep:CARGO_PKG_VERSION=' + versao + '\n');
    return arquivos;
  };
  const teste = (id, cliente, recente) => criar(id, 'awikabot-cliente', 'test-integration-test-contrato',
    'contrato', ['exe', 'pdb'], { cliente, recente });
  const dep = (id, flags, perfil) => criar(id, 'serde', 'lib-serde', 'libserde', ['rlib', 'rmeta'], { flags, perfil });
  const antigos = [...lib('1', '0.1.13'), ...teste('2', '1229782938247303441'), ...dep('3', [])];
  const protegidos = [
    ...lib('4', '0.1.14'), ...teste('5', '4919131752989213764'), ...dep('6'),
    ...teste('7', '1229782938247303441', true), ...teste('8', '888'), ...dep('9', [], 2),
    gravar(join(debug, 'awikabot.exe')), gravar(join(debug, 'awikabot.pdb')),
    gravar(join(debug, 'incremental', 'sessao', 'objeto.o')), gravar(join(debug, '..', 'distribuicao', 'pacotes', 'instalador.exe')),
    gravar(join(deps, 'avulso-1111111111111111.exe'), 'avulso', true),
  ];
  return { executar, antigos, protegidos, raiz, debug, deps, gravar };
}

const windows = { skip: process.platform !== 'win32' };
const objeto = (base, id = 'a') => base + '.' + id.repeat(25) + '.1in4l24.rcgu.o';

test('objetos do app exigem um executável e símbolos mais novos e ficam restritos a deps', windows, (t) => {
  const { executar, antigos, protegidos, debug, deps, gravar } = cenario(t);
  const nome = objeto('awikabot');
  const alvo = gravar(join(deps, nome), 'objeto', true);
  const dezDiasAtras = new Date(Date.now() - 10 * 86400000);
  utimesSync(alvo, dezDiasAtras, dezDiasAtras);
  for (const ext of ['exe', 'pdb']) linkSync(join(debug, 'awikabot.' + ext), join(deps, 'awikabot.' + ext));
  protegidos.push(
    gravar(join(deps, 'awikabot.d'), join(deps, 'awikabot.exe') + ': src/main.rs\n'),
    gravar(join(deps, 'awikabot.outro.rcgu.o'), 'outro', true),
    gravar(join(deps, nome + '.bak'), 'copia', true),
    gravar(join(deps, 'awikabot.o'), 'outro', true),
    ...['build', 'incremental', 'deps/subpasta'].map((p) => gravar(join(debug, p, nome), 'protegido', true)),
  );
  const prazoMaior = executar('-Dias', '14');
  assert.equal(prazoMaior.status, 0, prazoMaior.texto);
  assert.ok(!prazoMaior.texto.includes(nome));
  for (const args of [[], ['-Resumo'], ['-Limpar', '-WhatIf'], ['-Limpar']]) {
    const r = executar(...args);
    assert.equal(r.status, 0, r.texto);
    assert.ok(r.texto.includes((antigos.length + 1) + ' arquivos candidatos'), r.texto);
    assert.equal(r.texto.includes(nome), !args.includes('-Resumo'));
    if (!args.includes('-Resumo')) assert.match(r.texto, /rcgu\.o anterior ao executavel/);
    assert.equal(existsSync(alvo), !args.includes('-Limpar') || args.includes('-WhatIf'));
    assert.ok(protegidos.every(existsSync));
  }
  assert.match(executar('-Limpar').texto, /0 arquivos candidatos/);
});

test('preserva objetos de grupos recentes, com links, alvos desconhecidos ou sem prova de sobra', windows, (t) => {
  const { executar, protegidos, raiz, deps, gravar } = cenario(t);
  function grupo(id, nome = 'fluxo') {
    const base = nome + '-' + id.repeat(16);
    const arquivo = gravar(join(deps, objeto(base)), 'objeto', true);
    protegidos.push(arquivo);
    const d = gravar(join(deps, base + '.d'), base + '.exe: fonte.rs\n');
    const exe = gravar(join(deps, base + '.exe'));
    const pdb = gravar(join(deps, base + '.pdb'));
    return { base, arquivo, d, exe, pdb };
  }
  const recente = grupo('1');
  protegidos.push(gravar(join(deps, objeto(recente.base, 'b'))));
  const link = grupo('2');
  linkSync(link.arquivo, join(raiz, 'vizinho'));
  protegidos.push(gravar(join(deps, objeto(link.base, 'b')), 'outro', true));
  grupo('3', 'terceiro');
  rmSync(grupo('4').d);
  rmSync(grupo('5').pdb);
  utimesSync(grupo('6').exe, 1, 1);
  gravar(grupo('7').d, 'outro.exe: fonte.rs\n');
  const usado = grupo('8');
  gravar(usado.d, usado.base + '.exe: ' + objeto(usado.base) + '\n');
  const semSaida = grupo('9');
  rmSync(semSaida.exe);
  rmSync(semSaida.pdb);
  const r = executar('-Limpar');
  assert.equal(r.status, 0, r.texto);
  assert.doesNotMatch(r.texto, /rcgu\.o/);
  assert.ok(protegidos.every(existsSync));
});

test('diagnóstico, simulação e limpeza preservam a versão atual, perfis diferentes, recentes e desconhecidos', windows, (t) => {
  const { executar, antigos, protegidos } = cenario(t);
  for (const opcoes of [[], ['-Limpar', '-WhatIf'], ['-Limpar']]) {
    const { status, texto } = executar(...opcoes);
    assert.equal(status, 0, texto);
    assert.match(texto, /6 arquivos candidatos/);
    assert.ok(protegidos.every(existsSync));
    assert.ok(antigos.every((a) => existsSync(a) === (opcoes.length !== 1)));
  }
  assert.match(executar().texto, /0 arquivos candidatos/);
});

test('uma junção em deps interrompe a limpeza antes de tocar no destino', windows, (t) => {
  const { executar, deps, raiz, antigos } = cenario(t);
  const fora = join(raiz, 'vizinha');
  renameSync(deps, fora);
  symlinkSync(fora, deps, 'junction');
  const r = executar('-Limpar');
  assert.notEqual(r.status, 0);
  assert.match(r.texto, /redirecionad/i);
  assert.ok(antigos.every(existsSync));
});

test('um arquivo com outro link fica protegido', windows, (t) => {
  const { executar, antigos, raiz } = cenario(t);
  linkSync(antigos[0], join(raiz, 'vizinho'));
  const r = executar('-Limpar');
  assert.equal(r.status, 0, r.texto);
  assert.ok(existsSync(antigos[0]));
  assert.ok(existsSync(antigos[1]));
});

test('sem a marca de cache, sem o par atual ou com resumo, a limpeza é recusada ou preserva o grupo', windows, (t) => {
  const { executar, antigos, protegidos, debug, gravar } = cenario(t);
  assert.notEqual(executar('-Resumo', '-Limpar').status, 0);
  assert.ok(antigos.every(existsSync));
  // Sem os símbolos atuais, o executável antigo e seus símbolos ficam juntos.
  rmSync(protegidos[3]);
  const r = executar('-Limpar');
  assert.equal(r.status, 0, r.texto);
  assert.ok(existsSync(antigos[2]) && existsSync(antigos[3]));
  gravar(join(debug, '..', 'CACHEDIR.TAG'), 'outra pasta');
  const recusa = executar('-Limpar');
  assert.notEqual(recusa.status, 0);
  assert.match(recusa.texto, /assinatura de cache/);
});

test('falha real do linker deixa objetos que só entram depois do prazo e com o diagnóstico do Cargo', windows, async (t) => {
  const { raiz, desktop, deps, debug, gravar, copiar } = preparar(t);
  const executar = comandoDeLimpeza(raiz, copiar);
  const { comando } = await import(pathToFileURL(copiar('cargo-desktop.mjs')));
  const { env } = comando('test');
  copyFileSync(new URL('../apps/desktop/rust-toolchain.toml', import.meta.url), join(desktop, 'rust-toolchain.toml'));
  gravar(join(desktop, 'Cargo.toml'), '[workspace]\n[workspace.package]\nversion = "0.1.14"\n' +
    '[package]\nname = "awikabot-desktop"\nversion.workspace = true\nedition = "2024"\n' +
    '[[bin]]\nname = "awikabot"\npath = "src/main.rs"\n');
  gravar(join(desktop, 'src/main.rs'), 'fn main() {}');
  const falha = spawnSync('cargo', ['test', '--offline', '--no-run'], {
    cwd: desktop, encoding: 'utf8', timeout: 60000,
    env: { ...env, CARGO_INCREMENTAL: '1', CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER: 'linker-inexistente.exe' },
  });
  assert.ifError(falha.error);
  assert.notEqual(falha.status, 0);
  assert.match(falha.stderr, /linker-inexistente\.exe.*not found/);
  const objetos = readdirSync(deps).filter((n) => n.endsWith('.rcgu.o')).map((n) => join(deps, n));
  assert.ok(objetos.length);
  const limpar = () => {
    const r = executar('-Limpar');
    assert.equal(r.status, 0, r.texto);
    return r.texto;
  };
  assert.match(limpar(), /0 arquivos candidatos/);
  // O rustc pode ligar os objetos ao incremental. Simula sobras que já perderam esse vínculo.
  for (const arquivo of objetos) {
    const conteudo = readFileSync(arquivo);
    rmSync(arquivo);
    gravar(arquivo, conteudo, true);
  }
  const marcas = join(debug, '.fingerprint');
  const registro = readdirSync(marcas, { recursive: true }).find((n) => n.endsWith('output-test-bin-awikabot'));
  assert.ok(registro);
  const diagnostico = join(marcas, registro);
  const original = readFileSync(diagnostico);
  gravar(diagnostico, JSON.stringify({ level: 'error', message: 'outro erro' }));
  assert.match(limpar(), /0 arquivos candidatos/);
  assert.ok(objetos.every(existsSync));
  gravar(diagnostico, original);
  assert.match(limpar(), /rcgu\.o de falha de link/);
  assert.ok(objetos.every((arquivo) => !existsSync(arquivo)));
  assert.ok(existsSync(diagnostico));
});

test('o comando compila duas versões em uma cópia descartável e a limpeza mantém a atual', windows, (t) => {
  const { raiz, desktop, deps, debug, gravar, copiar } = preparar(t);
  const cargo = copiar('cargo-desktop.mjs');
  const limpeza = copiar('limpar-cache-desktop.ps1');
  copyFileSync(new URL('../apps/desktop/rust-toolchain.toml', import.meta.url), join(desktop, 'rust-toolchain.toml'));
  gravar(join(desktop, 'Cargo.toml'), '[workspace]\nmembers = ["cliente"]\nresolver = "3"\n[workspace.package]\nversion = "0.1.13"\n');
  gravar(join(desktop, 'cliente/Cargo.toml'), '[package]\nname = "awikabot-cliente"\nversion.workspace = true\nedition = "2024"\n');
  gravar(join(desktop, 'cliente/src/lib.rs'), 'pub const V: &str = env!("CARGO_PKG_VERSION");');
  gravar(join(desktop, 'cliente/tests/contrato.rs'), '#[test] fn versao() { assert!(!awikabot_cliente::V.is_empty()); }');
  const rodar = (programa, args, cwd = raiz) => {
    const r = spawnSync(programa, args, { cwd, encoding: 'utf8', timeout: 60000, env: { ...process.env, CARGO_NET_OFFLINE: 'true' } });
    assert.ifError(r.error);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    return r.stdout;
  };
  const compilar = () => {
    rodar('cargo', ['generate-lockfile', '--offline'], desktop);
    rodar(process.execPath, [cargo, 'test']);
    return readdirSync(deps).filter((n) => /^contrato-.*\.exe$/.test(n));
  };
  const [anterior] = compilar();
  assert.ok(anterior);
  for (const arquivo of readdirSync(deps)) utimesSync(join(deps, arquivo), 1, 1);
  const manifesto = join(desktop, 'Cargo.toml');
  gravar(manifesto, readFileSync(manifesto, 'utf8').replace('0.1.13', '0.1.14'));
  const atual = compilar().find((n) => n !== anterior);
  assert.ok(atual);
  const sobra = gravar(join(deps, objeto(atual.slice(0, -4))), 'objeto', true);
  const cache = join(debug, 'incremental');
  const antes = readdirSync(cache, { recursive: true }).sort();
  const log = rodar('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', limpeza, '-Limpar']);
  assert.ok(!existsSync(join(deps, anterior)), log);
  assert.ok(!existsSync(sobra), log);
  assert.ok(existsSync(join(deps, atual)));
  const saida = rodar(process.execPath, [cargo, 'test', '--no-run', '--message-format=json']);
  const artefatos = saida.split(/\r?\n/).filter((linha) => linha.startsWith('{')).map((linha) => JSON.parse(linha))
    .filter((evento) => evento.reason === 'compiler-artifact');
  assert.ok(artefatos.some((a) => a.target.name === 'contrato'));
  assert.ok(artefatos.every((a) => a.fresh), saida);
  assert.deepEqual(readdirSync(cache, { recursive: true }).sort(), antes);
});
