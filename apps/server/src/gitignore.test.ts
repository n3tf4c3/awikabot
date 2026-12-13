import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

// O repositório é público: segredo que entra num commit vaza. Quem decide o que fica de fora é o
// próprio Git, então o teste pergunta a ele, pelas regras do `.gitignore`, sem olhar o índice.
const raiz = fileURLToPath(new URL('../../../', import.meta.url));

function ignorado(caminho: string): boolean {
  const resultado = spawnSync('git', ['check-ignore', '--no-index', '--quiet', caminho], { cwd: raiz });
  if (resultado.status !== 0 && resultado.status !== 1) throw new Error(`git check-ignore falhou para ${caminho}`);
  return resultado.status === 0;
}

describe('.gitignore', () => {
  it.each([
    ['o ambiente do compose, com o token do túnel e a chave do Gemini', 'deploy/.env'],
    ['as variantes do arquivo de ambiente', 'deploy/.env.local'],
    ['o compose do ensaio de um motor em prova', 'deploy/compose.prova.yaml'],
    ['o perfil do Antigravity', 'dados/.gemini/antigravity-cli/settings.json'],
    ['o login do Antigravity', 'dados/antigravity-oauth-token'],
    ['a chave do Antigravity', 'dados/acessos/chave-antigravity'],
    ['os relatórios de auditoria e de release', 'relatorios/seguranca.md'],
  ])('deixa fora do Git %s', (_caso, caminho) => {
    expect(ignorado(caminho)).toBe(true);
  });

  it.each([
    ['o compose do servidor', 'deploy/compose.yaml'],
    ['o exemplo de ambiente', '.env.example'],
  ])('mantém no Git %s', (_caso, caminho) => {
    expect(ignorado(caminho)).toBe(false);
  });
});
