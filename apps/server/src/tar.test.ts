import { describe, expect, it } from 'vitest';
import { escreverTar, lerTar, TarInvalido, type EntradaTar } from './tar';

describe('tar POSIX ustar + PAX', () => {
  it('grava e lê diretórios, arquivos ASCII, UTF-8 e caminhos com mais de 100 bytes', () => {
    const caminhoLongo =
      'sessoes-isoladas/claude-code/assinatura/aaaaaaaaaaaaaaaa/bbbbbbbbbbbbbbbb/-var-lib-awikabot-dados-trabalho-amb-cccccccccccccccc/12345678-1234-1234-1234-1234567890ab.jsonl';
    expect(Buffer.byteLength(caminhoLongo, 'utf8')).toBeGreaterThan(100);

    const entradas: EntradaTar[] = [
      { tipo: 'arquivo', nome: 'awikabot.db', modo: 0o600, mtime: 1_700_000_000, conteudo: Buffer.from('SQLite-ficticio') },
      { tipo: 'diretorio', nome: 'trabalho', modo: 0o700, mtime: 1_700_000_001 },
      { tipo: 'arquivo', nome: 'trabalho/ação do bot.md', modo: 0o600, mtime: 1_700_000_002, conteudo: Buffer.from('olá mundo\n', 'utf8') },
      { tipo: 'arquivo', nome: caminhoLongo, modo: 0o600, mtime: 1_700_000_003, conteudo: Buffer.from('{"ok":true}\n') },
    ];

    const tar = escreverTar(entradas);
    // Termina com pelo menos 1024 bytes zero (dois blocos).
    expect(tar.subarray(tar.length - 1024).every((b) => b === 0)).toBe(true);

    const lidas = lerTar(tar);
    expect(lidas).toEqual(entradas);
  });

  it('lê cabeçalho GNU LongName (tipo L) produzido pelo GNU tar', () => {
    const nomeLongo = 'claude/projects/-data-trabalho-amb-1234567890abcdef/12345678-1234-1234-1234-1234567890ab.jsonl';
    const base = escreverTar([{ tipo: 'arquivo', nome: 'curto.txt', modo: 0o600, mtime: 100, conteudo: Buffer.from('abc') }]);

    // Monta um cabeçalho tipo 'L' manualmente antes do arquivo regular.
    const nomeBytes = Buffer.from(`${nomeLongo}\0`, 'utf8');
    const cabecalhoL = Buffer.alloc(512);
    cabecalhoL.write('././@LongLink', 0, 'ascii');
    cabecalhoL.write('0000600\0', 100, 'ascii');
    cabecalhoL.write('0000000\0', 108, 'ascii');
    cabecalhoL.write('0000000\0', 116, 'ascii');
    cabecalhoL.write(`${nomeBytes.length.toString(8).padStart(11, '0')}\0`, 124, 'ascii');
    cabecalhoL.write('00000000000\0', 136, 'ascii');
    cabecalhoL.fill(32, 148, 156);
    cabecalhoL[156] = 'L'.charCodeAt(0);
    cabecalhoL.write('ustar\0', 257, 'ascii');
    cabecalhoL.write('00', 263, 'ascii');
    let soma = 0;
    for (let i = 0; i < 512; i += 1) soma += cabecalhoL[i]!;
    cabecalhoL.write(`${soma.toString(8).padStart(6, '0')}\0 `, 148, 'ascii');

    const dadosL = Buffer.alloc(Math.ceil(nomeBytes.length / 512) * 512);
    nomeBytes.copy(dadosL);

    const combinado = Buffer.concat([cabecalhoL, dadosL, base]);
    const lidas = lerTar(combinado);
    expect(lidas).toHaveLength(1);
    expect(lidas[0]?.nome).toBe(nomeLongo);
  });

  it('recusa tar truncado, trailer com lixo, checksum inválido e symlink', () => {
    const bom = escreverTar([{ tipo: 'arquivo', nome: 'a.txt', modo: 0o600, mtime: 10, conteudo: Buffer.from('ok') }]);

    // Truncado (sem os 1024 bytes zero do fim)
    expect(() => lerTar(bom.subarray(0, bom.length - 512))).toThrow(TarInvalido);

    // Lixo após os blocos zero
    const comLixo = Buffer.concat([bom, Buffer.alloc(512, 1)]);
    expect(() => lerTar(comLixo)).toThrow(TarInvalido);

    // Checksum adulterado
    const adulterado = Buffer.from(bom);
    adulterado[0] = 'z'.charCodeAt(0);
    expect(() => lerTar(adulterado)).toThrow(TarInvalido);

    // Symlink (tipo '2') com checksum recalculado
    const link = Buffer.from(bom);
    link[156] = '2'.charCodeAt(0);
    link.write('../fora', 157, 'ascii');
    link.fill(32, 148, 156);
    let soma = 0;
    for (let i = 0; i < 512; i += 1) soma += link[i]!;
    link.write(`${soma.toString(8).padStart(6, '0')}\0 `, 148, 'ascii');
    expect(() => lerTar(link)).toThrow(TarInvalido);
  });

  it('recusa entradas duplicadas na leitura e na escrita', () => {
    expect(() =>
      escreverTar([
        { tipo: 'arquivo', nome: 'dup.txt', modo: 0o600, mtime: 1, conteudo: Buffer.from('1') },
        { tipo: 'arquivo', nome: 'dup.txt', modo: 0o600, mtime: 1, conteudo: Buffer.from('2') },
      ]),
    ).toThrow(TarInvalido);
  });
});
