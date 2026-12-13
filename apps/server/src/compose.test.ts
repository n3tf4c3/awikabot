import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

// O servidor lê o juiz do ambiente (`env.ts`), mas o contêiner só recebe o que o compose repassa:
// o arquivo de `--env-file` e o `deploy/.env` servem ao compose, não ao serviço. Este teste só
// confere o que está escrito no arquivo; quem prova que o Docker repassa é `docker compose config`.
const linhas = readFileSync(fileURLToPath(new URL('../../../deploy/compose.yaml', import.meta.url)), 'utf8').split('\n');

/** As linhas de um serviço: do nome dele até o próximo nome no mesmo recuo. */
function servico(nome: string): string[] {
  const inicio = linhas.indexOf(`  ${nome}:`);
  if (inicio < 0) throw new Error(`o compose não tem o serviço ${nome}`);
  const resto = linhas.slice(inicio + 1);
  const fim = resto.findIndex((linha) => /^ {0,2}[^\s#]/.test(linha));
  return fim < 0 ? resto : resto.slice(0, fim);
}

/** Os itens da lista `environment` de um serviço, como estão escritos. */
function ambiente(nome: string): string[] {
  const doServico = servico(nome);
  const inicio = doServico.indexOf('    environment:');
  if (inicio < 0) return [];
  const itens: string[] = [];
  for (const linha of doServico.slice(inicio + 1)) {
    const item = /^ {6}- (.+)$/.exec(linha);
    if (item === null) break;
    itens.push(item[1]!.trim());
  }
  return itens;
}

describe('compose do servidor', () => {
  it('repassa ao servidor a política do terminal e as três variáveis do juiz, só pelo nome', () => {
    expect(ambiente('server')).toEqual(['AWIKA_JUIZ_MOTOR', 'AWIKA_JUIZ_MODELO', 'AWIKA_JUIZ_ESFORCO', 'AWIKA_TERMINAL']);
  });

  it('não entrega ao servidor o token do túnel, que mora no mesmo arquivo de ambiente', () => {
    expect(servico('server').join('\n')).not.toContain('TUNEL');
    expect(servico('tunel').join('\n')).toContain('TUNNEL_TOKEN: ${AWIKA_TUNEL_TOKEN:-}');
  });
});
