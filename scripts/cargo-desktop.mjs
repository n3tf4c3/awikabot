import { spawnSync } from 'node:child_process';
import { warn } from 'node:console';
import { join } from 'node:path';
import process from 'node:process';
import { fileURLToPath, URL } from 'node:url';

const desktop = fileURLToPath(new URL('../apps/desktop', import.meta.url));
const target = join(desktop, 'target');
const opcoes = {
  run: ['-p', 'awikabot-desktop', '--locked'],
  build: ['-p', 'awikabot-desktop', '--locked'],
  check: ['--workspace', '--all-targets', '--locked'],
  fmt: ['--all', '--check'],
  clippy: ['--workspace', '--all-targets', '--locked', '--', '-D', 'warnings'],
  test: ['--workspace', '--locked'],
};

export function comando(acao, ambiente = process.env, plataforma = process.platform) {
  if (!Object.hasOwn(opcoes, acao)) throw new Error('Comando do desktop desconhecido');
  // O diretório de partida decide qual .cargo/config.toml e rust-toolchain.toml entram.
  // O cliente de teste embute o caminho do servidor deste checkout.
  const env = { ...ambiente };
  for (const nome of Object.keys(env)) {
    // No Windows as chaves podem vir também em minúsculas. Flags do ambiente
    // têm precedência sobre as da configuração que incorpora o runtime.
    if (/^(CARGO_TARGET_DIR|CARGO_BUILD_BUILD_DIR)$/i.test(nome) ||
        (plataforma === 'win32' && /^(RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS)$/i.test(nome))) {
      delete env[nome];
    }
  }
  env.CARGO_TARGET_DIR = target;
  env.CARGO_BUILD_BUILD_DIR = target;
  return { args: [acao, ...opcoes[acao]], cwd: desktop, env };
}

if (import.meta.main) {
  const acao = process.argv[2];
  const { args, cwd, env } = comando(acao);
  const extras = process.argv.slice(3);
  if (extras.some((a) => /^--(target-dir|manifest-path|config)(=|$)/.test(a))) {
    throw new Error('Use a configuração e o destino do desktop deste checkout');
  }
  const resultado = spawnSync('cargo', [...args, ...extras], { cwd, env, stdio: 'inherit' });
  if (resultado.error) throw resultado.error;
  process.exitCode = resultado.status ?? 1;
  if (resultado.status === 0 && acao === 'test' && process.platform === 'win32') {
    const script = fileURLToPath(new URL('./limpar-cache-desktop.ps1', import.meta.url));
    const resumo = spawnSync('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script, '-Resumo'],
      { stdio: 'inherit' });
    if (resumo.status !== 0) warn('Não foi possível conferir o cache do desktop.');
  }
}
