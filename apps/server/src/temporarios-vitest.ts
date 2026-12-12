import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import type { TestProject } from 'vitest/node';

// Os módulos são importados mesmo quando o filtro pula a suíte inteira e seu afterAll.
// O processo principal recolhe só a pasta desta execução, depois que os workers encerram.
export default function prepararTemporarios(projeto: TestProject) {
  const raiz = mkdtempSync(path.join(tmpdir(), 'awikabot-vitest-'));
  projeto.config.env = { ...projeto.config.env, TMPDIR: raiz.split(path.sep).join('/'), TMP: raiz, TEMP: raiz };
  return () => rmSync(raiz, { recursive: true, force: true, maxRetries: 5 });
}
