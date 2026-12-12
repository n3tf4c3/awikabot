import { spawnSync } from 'node:child_process';
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';

it.each(['../', '../../../'])('o Vitest em %s limpa a suíte pulada pelo filtro e preserva o arquivo vizinho', (base) => {
  const raiz = mkdtempSync(path.join(tmpdir(), 'awikabot-filtro-'));
  try {
    writeFileSync(path.join(raiz, 'awikabot-vizinho'), 'preservar');
    const vitest = fileURLToPath(new URL('./vitest.mjs', import.meta.resolve('vitest/package.json')));
    const arquivo = path.join(raiz, 'resultado.json');
    // A expressão nunca casa. A coleta cria as pastas, mas nenhum afterAll roda.
    const args = [vitest, 'run', 'src/banco.test.ts', 'src/backup.test.ts', '-t', '(?!)', '--reporter=json', '--outputFile', arquivo];
    const resultado = spawnSync(process.execPath, args, {
      cwd: fileURLToPath(new URL(base, import.meta.url)),
      env: { ...process.env, TMPDIR: raiz, TEMP: raiz, TMP: raiz },
      encoding: 'utf8',
      timeout: 30_000,
    });
    expect(resultado.error).toBeUndefined();
    expect(resultado.status, resultado.stderr || resultado.stdout).toBe(0);
    const relatorio = JSON.parse(readFileSync(arquivo, 'utf8'));
    expect(relatorio.numTotalTests).toBeGreaterThan(0);
    expect(relatorio.numPendingTests).toBe(relatorio.numTotalTests);
    expect(readdirSync(raiz).filter((nome) => nome.startsWith('awika'))).toEqual(['awikabot-vizinho']);
    expect(readFileSync(path.join(raiz, 'awikabot-vizinho'), 'utf8')).toBe('preservar');
  } finally {
    rmSync(raiz, { recursive: true, force: true, maxRetries: 5 });
  }
}, 40_000);
