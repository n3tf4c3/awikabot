// O desenho do ícone do awikabot: a letra a minúscula em azul, com dois olhos dentro, sobre um
// quadrado escuro de cantos arredondados. A haste da letra termina numa ponta, como a de um balão
// de conversa. O desenho é descrito por formas, não por imagem, para sair nítido em cada tamanho.
//
// Este módulo só desenha e escreve PNG. Quem grava os arquivos são os geradores, cada um ao lado
// do que gera:
//
//   apps/desktop/crates/app/recursos/gerar-icone.mjs   o .ico do app de desktop no Windows
//   apps/desktop/distribuicao/macos/gerar-icone.mjs    o .icns do app de desktop no macOS
//   apps/mobile/assets/gerar-icones.mjs                os PNG do app de celular
//
// Sem dependência: só o que o Node traz. Mudou o desenho, rode os três e versione o que saiu.
import { crc32, deflateSync } from 'node:zlib';

// Fundo do ícone adaptativo no Android, também declarado no app.json.
export const FUNDO = [0x1e, 0x1e, 0x1e];
const OLHOS = [0xf7, 0xfd, 0xff];
const BORDA = [0x32, 0x48, 0x68];
const TAMANHO_PEQUENO = 24;

// O ponto mais distante do centro é a ponta do balão, a 100 pontos na
// horizontal e 91 na vertical. O Android reserva um raio de 33/108 do lado.
// Arredondar a escala para baixo deixa espaço para a suavização do contorno.
export const ESCALA_NO_ANDROID = 0.57;
export const ESCALA_NA_BARRA = 1.1;

/** Distância com sinal até um retângulo de cantos arredondados, negativa por dentro. */
function retanguloArredondado(x, y, cx, cy, meiaLargura, meiaAltura, raio) {
  const dx = Math.abs(x - cx) - (meiaLargura - raio);
  const dy = Math.abs(y - cy) - (meiaAltura - raio);
  return Math.hypot(Math.max(dx, 0), Math.max(dy, 0)) + Math.min(Math.max(dx, dy), 0) - raio;
}

// A grade de 256 pontos é comum aos três geradores. Os olhos ficam mais largos
// nos tamanhos da bandeja e continuam separados pela faixa escura do visor.
function parteDaLetra(x, y, pequeno) {
  const dx = Math.abs(x - 117);
  const dy = Math.abs(y - 128);
  const raio = pequeno ? 12 : 9.5;
  if (retanguloArredondado(dx, dy, 23, 0, raio, pequeno ? 24 : 20, raio) <= 0) return 'olho';
  if (retanguloArredondado(dx, dy, 0, 0, 57, 49, 40) <= 0) return 'visor';
  if (dx * dx + dy * dy <= 91 * 91) return 'traco';
  // A haste arredonda no topo. Na base uma curva abre a ponta do balão.
  if (retanguloArredondado(x, y, 190, 128, 22, 91, 22) <= 0) return 'traco';
  if (x >= 168 && y >= 171 && y <= 219 && x <= 212 + 16 * ((y - 171) / 48) ** 2) return 'traco';
  return null;
}

function azul(x, y) {
  const t = Math.max(0, Math.min(1, (0.75 * y + 0.25 * x - 42) / 175));
  return [43 + 57 * (1 - 2 * t) ** 2, 235 - 128 * t, 255];
}

/** Coordenadas de 0 a 1. O quadro arredondado serve ao desktop e à abertura.
 * No celular o sistema recorta o quadro cheio ou recebe só a letra.
 * A barra do Mac e o ícone temático do Android usam a silhueta em uma cor.
 */
export function corDoPonto(x, y, tamanho, { quadro = 'arredondado', escala = 1, umaCor = null } = {}) {
  const pequeno = tamanho <= TAMANHO_PEQUENO;
  const u = 128 + ((x - 0.5) * 256) / escala;
  const v = 128 + ((y - 0.5) * 256) / escala;
  const parte = parteDaLetra(u, v, pequeno);
  if (parte === 'olho') return umaCor ?? OLHOS;
  if (parte === 'traco') return umaCor ?? azul(u, v);
  if (quadro === 'nenhum' && (umaCor || parte !== 'visor')) return null;
  if (parte === 'visor') return [7, 17 + 16 * (1 - y), 40 + 18 * (1 - y)];
  if (quadro === 'arredondado') {
    const borda = retanguloArredondado(x, y, 0.5, 0.5, 0.47, 0.47, 0.22);
    if (borda > 0) return null;
    if (!pequeno && borda > -0.007) return BORDA;
  }
  const luz = (1 - y) * (1 - 0.58 * x);
  return [9 + 13 * luz, 16 + 30 * luz, 36 + 39 * luz];
}

/** Desenha num quadrado de `tamanho` pixels: RGBA, de cima para baixo, com as bordas suavizadas. */
export function desenhar(tamanho, opcoes = {}) {
  const amostras = tamanho >= 128 ? 4 : 8;
  const pixels = Buffer.alloc(tamanho * tamanho * 4);
  for (let linha = 0; linha < tamanho; linha++) {
    for (let coluna = 0; coluna < tamanho; coluna++) {
      let [r, g, b, cobertos] = [0, 0, 0, 0];
      for (let sy = 0; sy < amostras; sy++) {
        for (let sx = 0; sx < amostras; sx++) {
          const cor = corDoPonto((coluna + (sx + 0.5) / amostras) / tamanho, (linha + (sy + 0.5) / amostras) / tamanho, tamanho, opcoes);
          if (cor === null) continue;
          r += cor[0];
          g += cor[1];
          b += cor[2];
          cobertos += 1;
        }
      }
      const onde = (linha * tamanho + coluna) * 4;
      if (cobertos > 0) {
        pixels[onde] = Math.round(r / cobertos);
        pixels[onde + 1] = Math.round(g / cobertos);
        pixels[onde + 2] = Math.round(b / cobertos);
        pixels[onde + 3] = Math.round((255 * cobertos) / (amostras * amostras));
      }
    }
  }
  return pixels;
}

/**
 * Escreve um PNG a partir de pixels RGBA. Com `semTransparencia`, o arquivo sai sem o canal alfa,
 * que é como a loja da Apple pede o ícone; os pixels têm de estar todos cobertos.
 */
export function png(largura, altura, pixels, { semTransparencia = false } = {}) {
  const pedaco = (tipo, dados) => {
    const corpo = Buffer.concat([Buffer.from(tipo, 'ascii'), dados]);
    const saida = Buffer.alloc(corpo.length + 8);
    saida.writeUInt32BE(dados.length, 0);
    corpo.copy(saida, 4);
    saida.writeUInt32BE(crc32(corpo), corpo.length + 4);
    return saida;
  };
  const canais = semTransparencia ? 3 : 4;
  const cabecalho = Buffer.alloc(13);
  cabecalho.writeUInt32BE(largura, 0);
  cabecalho.writeUInt32BE(altura, 4);
  cabecalho.set([8, semTransparencia ? 2 : 6, 0, 0, 0], 8); // 8 bits por canal, RGB ou RGBA
  const linhas = Buffer.alloc((largura * canais + 1) * altura);
  for (let linha = 0; linha < altura; linha++) {
    const para = linha * (largura * canais + 1) + 1;
    if (!semTransparencia) {
      pixels.copy(linhas, para, linha * largura * 4, (linha + 1) * largura * 4);
      continue;
    }
    for (let coluna = 0; coluna < largura; coluna++) {
      const de = (linha * largura + coluna) * 4;
      if (pixels[de + 3] !== 255) throw new Error('png sem transparência: há pixel que não está todo coberto');
      pixels.copy(linhas, para + coluna * 3, de, de + 3);
    }
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    pedaco('IHDR', cabecalho),
    pedaco('IDAT', deflateSync(linhas, { level: 9 })),
    pedaco('IEND', Buffer.alloc(0)),
  ]);
}
