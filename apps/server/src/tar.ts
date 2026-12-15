/**
 * Leitura e escrita estritas de arquivos `.tar` POSIX ustar (com suporte a cabeçalhos estendidos
 * PAX `x` e GNU LongName `L` na leitura, e PAX `x` automático na escrita para nomes longos ou
 * UTF-8). Rejeita links, dispositivos, FIFOs, arquivos esparsos, entradas duplicadas e trailers
 * truncados ou com lixo, no mesmo padrão de segurança de `deploy/backup-isolado.py`.
 */

const BLOCO = 512;

export class TarInvalido extends Error {
  constructor(mensagem: string) {
    super(mensagem);
    this.name = 'TarInvalido';
  }
}

export type EntradaTar =
  | { tipo: 'diretorio'; nome: string; modo: number; mtime: number }
  | { tipo: 'arquivo'; nome: string; modo: number; mtime: number; conteudo: Buffer };

function lerTextoNulo(buf: Buffer, inicio: number, tamanho: number): string {
  const fatia = buf.subarray(inicio, inicio + tamanho);
  const fim = fatia.indexOf(0);
  return (fim === -1 ? fatia : fatia.subarray(0, fim)).toString('utf8');
}

function lerOctal(buf: Buffer, inicio: number, tamanho: number, permitirVazio = false): number {
  // Base-256 (GNU/PAX) não é aceito para tamanhos negativos ou formatos fora do escopo.
  if ((buf[inicio] ?? 0) & 0x80) throw new TarInvalido('Formato numérico não suportado no cabeçalho do tar.');
  const texto = lerTextoNulo(buf, inicio, tamanho).trim();
  if (texto === '') {
    if (permitirVazio) return 0;
    throw new TarInvalido('Campo numérico ausente no cabeçalho do tar.');
  }
  if (!/^[0-7]+$/.test(texto)) throw new TarInvalido('Campo octal inválido no cabeçalho do tar.');
  const valor = Number.parseInt(texto, 8);
  if (!Number.isSafeInteger(valor) || valor < 0) throw new TarInvalido('Número fora do limite no cabeçalho do tar.');
  return valor;
}

function blocoZerado(buf: Buffer, inicio: number): boolean {
  for (let i = inicio; i < inicio + BLOCO; i += 1) {
    if (buf[i] !== 0) return false;
  }
  return true;
}

function conferirChecksum(cabecalho: Buffer): void {
  const esperado = lerOctal(cabecalho, 148, 8);
  let soma = 0;
  for (let i = 0; i < BLOCO; i += 1) {
    soma += i >= 148 && i < 156 ? 32 : cabecalho[i]!;
  }
  if (soma !== esperado) throw new TarInvalido('Soma de verificação do cabeçalho do tar inválida.');
}

function lerPax(conteudo: Buffer): Record<string, string> {
  const pares: Record<string, string> = {};
  let pos = 0;
  while (pos < conteudo.length) {
    const espaco = conteudo.indexOf(0x20, pos);
    if (espaco === -1) throw new TarInvalido('Cabeçalho PAX malformado.');
    const tamTexto = conteudo.subarray(pos, espaco).toString('ascii');
    if (!/^[1-9][0-9]*$/.test(tamTexto)) throw new TarInvalido('Tamanho PAX inválido.');
    const tamBytes = Number.parseInt(tamTexto, 10);
    if (tamBytes <= espaco - pos + 1 || pos + tamBytes > conteudo.length) {
      throw new TarInvalido('Registro PAX truncado.');
    }
    const fimRegistro = pos + tamBytes;
    if (conteudo[fimRegistro - 1] !== 0x0a) throw new TarInvalido('Registro PAX sem quebra de linha.');
    const corpo = conteudo.subarray(espaco + 1, fimRegistro - 1).toString('utf8');
    const igual = corpo.indexOf('=');
    if (igual <= 0) throw new TarInvalido('Par chave=valor PAX inválido.');
    pares[corpo.slice(0, igual)] = corpo.slice(igual + 1);
    pos = fimRegistro;
  }
  return pares;
}

function normalizarNome(bruto: string, ehDiretorio: boolean): string {
  let nome = bruto;
  if (ehDiretorio && nome.endsWith('/')) nome = nome.slice(0, -1);
  if (nome === '' || nome.startsWith('/') || nome.endsWith('/')) {
    throw new TarInvalido('Nome de entrada inválido no tar.');
  }
  return nome;
}

/** Lê e valida um arquivo `.tar` inteiro. Só aceita diretórios e arquivos regulares. */
export function lerTar(arquivo: Buffer): EntradaTar[] {
  if (arquivo.length < BLOCO * 2 || arquivo.length % BLOCO !== 0) {
    throw new TarInvalido('Arquivo tar truncado ou desalinhado.');
  }
  const entradas: EntradaTar[] = [];
  const vistos = new Set<string>();
  let pos = 0;
  let paxProximo: Record<string, string> | null = null;
  let nomeLongoGnu: string | null = null;
  let terminou = false;

  while (pos < arquivo.length) {
    if (blocoZerado(arquivo, pos)) {
      // Exige ao menos dois blocos zerados (1024 bytes) e nenhum byte não-zero depois.
      if (pos + BLOCO * 2 > arquivo.length || !blocoZerado(arquivo, pos + BLOCO)) {
        throw new TarInvalido('Marca de fim do tar ausente ou incompleta.');
      }
      for (let i = pos + BLOCO * 2; i < arquivo.length; i += 1) {
        if (arquivo[i] !== 0) throw new TarInvalido('Dados inesperados após a marca de fim do tar.');
      }
      terminou = true;
      break;
    }

    const cabecalho = arquivo.subarray(pos, pos + BLOCO);
    conferirChecksum(cabecalho);
    pos += BLOCO;

    const tipoByte = cabecalho[156]!;
    const tipo = tipoByte === 0 ? '0' : String.fromCharCode(tipoByte);
    const tamanhoHeader = lerOctal(cabecalho, 124, 12);
    const modo = lerOctal(cabecalho, 100, 8, true);
    const mtime = lerOctal(cabecalho, 136, 12, true);
    const linkname = lerTextoNulo(cabecalho, 157, 100);
    const magic = lerTextoNulo(cabecalho, 257, 6);
    const prefixo = magic === 'ustar' ? lerTextoNulo(cabecalho, 345, 155) : '';
    const nomeBase = lerTextoNulo(cabecalho, 0, 100);
    const nomeHeader = prefixo ? `${prefixo}/${nomeBase}` : nomeBase;

    const tamanho =
      paxProximo?.size !== undefined && (tipo === '0' || tipo === '5')
        ? Number.parseInt(paxProximo.size, 10)
        : tamanhoHeader;
    if (!Number.isSafeInteger(tamanho) || tamanho < 0) {
      throw new TarInvalido('Tamanho inválido no cabeçalho do tar.');
    }
    const blocosDados = Math.ceil(tamanho / BLOCO) * BLOCO;
    if (pos + blocosDados > arquivo.length) {
      throw new TarInvalido('Conteúdo de entrada truncado no tar.');
    }
    const dados = arquivo.subarray(pos, pos + tamanho);
    pos += blocosDados;

    if (tipo === 'x') {
      paxProximo = lerPax(dados);
      if ('linkpath' in paxProximo || 'GNU.sparse.major' in paxProximo || 'GNU.sparse.name' in paxProximo) {
        throw new TarInvalido('Cabeçalho PAX com link ou arquivo esparso não permitido.');
      }
      continue;
    }
    if (tipo === 'g') {
      const globalPax = lerPax(dados);
      if ('linkpath' in globalPax) throw new TarInvalido('Cabeçalho PAX global com link não permitido.');
      continue;
    }
    if (tipo === 'L') {
      // GNU LongName: termina com byte NUL.
      const fim = dados.indexOf(0);
      nomeLongoGnu = (fim === -1 ? dados : dados.subarray(0, fim)).toString('utf8');
      continue;
    }

    if (tipo !== '0' && tipo !== '5') {
      throw new TarInvalido('Tipo de entrada não permitido no tar.');
    }
    if (linkname !== '') {
      throw new TarInvalido('Entrada com destino de link não permitida no tar.');
    }

    const ehDiretorio = tipo === '5';
    if (ehDiretorio && tamanho !== 0) {
      throw new TarInvalido('Diretório com conteúdo no tar.');
    }

    const nomeBruto = paxProximo?.path ?? nomeLongoGnu ?? nomeHeader;
    paxProximo = null;
    nomeLongoGnu = null;

    const nome = normalizarNome(nomeBruto, ehDiretorio);
    if (vistos.has(nome)) {
      throw new TarInvalido('Entrada repetida no tar.');
    }
    vistos.add(nome);

    if (ehDiretorio) {
      entradas.push({ tipo: 'diretorio', nome, modo, mtime });
    } else {
      entradas.push({ tipo: 'arquivo', nome, modo, mtime, conteudo: Buffer.from(dados) });
    }
  }

  if (!terminou) throw new TarInvalido('Arquivo tar sem marca de fim.');
  return entradas;
}

function escreverOctal(buf: Buffer, inicio: number, tamanho: number, valor: number): void {
  const octal = Math.max(0, Math.floor(valor)).toString(8);
  if (octal.length > tamanho - 1) throw new TarInvalido('Valor excede o campo octal do tar.');
  const texto = octal.padStart(tamanho - 1, '0');
  buf.write(texto, inicio, tamanho - 1, 'ascii');
  buf[inicio + tamanho - 1] = 0;
}

function montarCabecalho(opcoes: {
  nome: string;
  modo: number;
  tamanho: number;
  mtime: number;
  tipo: '0' | '5' | 'x';
}): Buffer {
  const cabecalho = Buffer.alloc(BLOCO);
  const nomeBytes = Buffer.from(opcoes.nome, 'utf8');
  if (nomeBytes.length > 100) throw new TarInvalido('Nome do cabeçalho ustar excede 100 bytes.');
  nomeBytes.copy(cabecalho, 0);
  escreverOctal(cabecalho, 100, 8, opcoes.modo & 0o7777);
  escreverOctal(cabecalho, 108, 8, 0);
  escreverOctal(cabecalho, 116, 8, 0);
  escreverOctal(cabecalho, 124, 12, opcoes.tamanho);
  escreverOctal(cabecalho, 136, 12, opcoes.mtime);
  // Campo de checksum preenchido com espaços durante o cálculo.
  cabecalho.fill(32, 148, 156);
  cabecalho[156] = opcoes.tipo.charCodeAt(0);
  cabecalho.write('ustar\0', 257, 6, 'ascii');
  cabecalho.write('00', 263, 2, 'ascii');
  escreverOctal(cabecalho, 329, 8, 0);
  escreverOctal(cabecalho, 337, 8, 0);

  let soma = 0;
  for (let i = 0; i < BLOCO; i += 1) soma += cabecalho[i]!;
  const checksum = soma.toString(8).padStart(6, '0');
  cabecalho.write(checksum, 148, 6, 'ascii');
  cabecalho[154] = 0;
  cabecalho[155] = 32;
  return cabecalho;
}

function registroPax(chave: string, valor: string): Buffer {
  const sufixo = Buffer.from(` ${chave}=${valor}\n`, 'utf8');
  let total = sufixo.length + 1;
  while (true) {
    const prefixo = Buffer.from(String(total), 'ascii');
    const calculado = prefixo.length + sufixo.length;
    if (calculado === total) return Buffer.concat([prefixo, sufixo]);
    total = calculado;
  }
}

function preencherBloco(dados: Buffer): Buffer {
  const resto = dados.length % BLOCO;
  if (resto === 0) return dados;
  return Buffer.concat([dados, Buffer.alloc(BLOCO - resto)]);
}

function ehAsciiSimples(texto: string): boolean {
  for (let i = 0; i < texto.length; i += 1) {
    const codigo = texto.charCodeAt(i);
    if (codigo < 0x20 || codigo > 0x7e) return false;
  }
  return true;
}

/** Grava um arquivo `.tar` POSIX ustar (com cabeçalho PAX quando necessário) e trailer de 1024 bytes zero. */
export function escreverTar(entradas: readonly EntradaTar[]): Buffer {
  const partes: Buffer[] = [];
  const vistos = new Set<string>();

  for (let indice = 0; indice < entradas.length; indice += 1) {
    const entrada = entradas[indice]!;
    const ehDir = entrada.tipo === 'diretorio';
    const nome = normalizarNome(entrada.nome, ehDir);
    if (vistos.has(nome)) throw new TarInvalido('Entrada duplicada na escrita do tar.');
    vistos.add(nome);

    const precisaPax = Buffer.byteLength(nome, 'utf8') > 100 || !ehAsciiSimples(nome);
    if (precisaPax) {
      const corpoPax = registroPax('path', nome);
      const nomePax = `PaxHeaders.0/e${indice}`;
      partes.push(montarCabecalho({ nome: nomePax, modo: 0o600, tamanho: corpoPax.length, mtime: 0, tipo: 'x' }));
      partes.push(preencherBloco(corpoPax));
    }

    const nomeCabecalho = precisaPax ? `e${indice}` : nome;
    if (ehDir) {
      partes.push(montarCabecalho({ nome: nomeCabecalho, modo: entrada.modo, tamanho: 0, mtime: entrada.mtime, tipo: '5' }));
    } else {
      partes.push(
        montarCabecalho({ nome: nomeCabecalho, modo: entrada.modo, tamanho: entrada.conteudo.length, mtime: entrada.mtime, tipo: '0' }),
      );
      if (entrada.conteudo.length > 0) partes.push(preencherBloco(entrada.conteudo));
    }
  }

  // Dois blocos zerados (1024 bytes) exigidos pelo POSIX e por `deploy/backup-isolado.py`.
  partes.push(Buffer.alloc(BLOCO * 2));
  return Buffer.concat(partes);
}
