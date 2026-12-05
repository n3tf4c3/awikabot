import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';

// Os scripts do host (`deploy/backup.sh` e `deploy/restaurar.sh`) são shell e não têm workspace
// próprio: o teste deles, com um `docker` de mentira, roda daqui para entrar em `pnpm test` e na CI.
// Sem um `sh` no PATH, como num Windows sem as ferramentas do Git, o caso é pulado.
// O prazo é folgado de propósito: no Windows cada caso abre dezenas de processos, e os 63 casos
// levaram de 170 a 195 segundos num computador ocupado. Com o prazo de 180 segundos o teste falhava
// pelo relógio, com todos os casos passando.
it('os scripts de backup e de restauração do host passam nos casos de deploy/testes/testar.sh', { timeout: 600_000 }, (contexto) => {
  const roteiro = fileURLToPath(new URL('../../../deploy/testes/testar.sh', import.meta.url));
  const execucao = spawnSync('sh', [roteiro], { encoding: 'utf8' });
  if (execucao.error && (execucao.error as NodeJS.ErrnoException).code === 'ENOENT') {
    contexto.skip();
    return;
  }
  const saida = `${execucao.stdout}${execucao.stderr}`;
  expect(saida).toMatch(/^Passaram os \d+ casos\.$/m);
  expect(saida).not.toContain('FALHOU');
  expect(execucao.status).toBe(0);
});

// O código chega ao host por `git archive`, que copia o modo gravado no índice. O agendamento e
// quem opera o host chamam estes scripts direto, sem `sh` na frente: sem o bit de execução no Git,
// a troca de versão os deixa parados com "Permission denied". Foi o que parou o backup diário do
// host em 04/12 e 05/12/2026, depois de uma troca de versão. O teste pergunta ao índice, e não ao
// disco, porque no Windows o disco não guarda esse bit.
it.each(['deploy/backup.sh', 'deploy/restaurar.sh', 'deploy/backup-diario.sh'])(
  '%s é executável no índice do Git, para chegar executável ao host',
  (caminho) => {
    const raiz = fileURLToPath(new URL('../../../', import.meta.url));
    const consulta = spawnSync('git', ['ls-files', '--stage', '--', caminho], { cwd: raiz, encoding: 'utf8' });
    expect(consulta.status).toBe(0);
    expect(consulta.stdout.split(' ')[0]).toBe('100755');
  },
);
