// Gera os ícones do app de desktop no macOS, a partir do desenho de `scripts/icone.mjs`, o mesmo
// dos ícones do Windows e do celular:
//
// - `awikabot.icns`, versionado ao lado deste script, o ícone do app;
// - `apps/desktop/crates/app/recursos/barra-de-menus.png`, o ícone na barra de menus: só a letra,
//   numa tinta, que o macOS pinta na cor da barra. Vai dentro do executável.
//
//   node apps/desktop/distribuicao/macos/gerar-icone.mjs            regrava os dois
//   node apps/desktop/distribuicao/macos/gerar-icone.mjs amostra.png  grava também a imagem de 1024
//
// No macOS o ícone de app não vai até a borda: o quadrado ocupa 824 de 1024 pontos, no meio, e a
// sobra fica transparente, como nos ícones do sistema. O desenho é o do desktop, com os cantos
// arredondados e o fio da borda, só que menor dentro da imagem.
//
// Sem dependência: só o que o Node traz. Mudou o desenho, rode de novo e versione o .icns.
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { ESCALA_NA_BARRA, desenhar, png } from '../../../../scripts/icone.mjs';

// A parte da imagem que o desenho ocupa. Pela grade dos ícones de app do macOS, o quadrado tem 824
// de 1024 pontos; no desenho do desktop ele ocupa 0,94 do lado, e o resto é a borda transparente.
const OCUPADO = 824 / 1024 / 0.94;

// Cada imagem do .icns: o tipo, que diz o tamanho e a densidade, e o lado em pixels.
const IMAGENS = [
  ['icp4', 16],
  ['icp5', 32],
  ['ic11', 32], // 16 em tela de alta densidade
  ['ic12', 64], // 32 em tela de alta densidade
  ['ic07', 128],
  ['ic13', 256], // 128 em tela de alta densidade
  ['ic08', 256],
  ['ic14', 512], // 256 em tela de alta densidade
  ['ic09', 512],
  ['ic10', 1024], // 512 em tela de alta densidade
];

/** O ícone num quadrado de `tamanho` pixels, com o desenho no meio e a margem transparente. */
function iconeDoMac(tamanho) {
  const lado = Math.round(tamanho * OCUPADO);
  const desenho = desenhar(lado);
  const margem = Math.floor((tamanho - lado) / 2);
  const pixels = Buffer.alloc(tamanho * tamanho * 4);
  for (let linha = 0; linha < lado; linha++) {
    desenho.copy(pixels, ((margem + linha) * tamanho + margem) * 4, linha * lado * 4, (linha + 1) * lado * 4);
  }
  return pixels;
}

/** O .icns: o cabeçalho com o tamanho total e cada imagem como PNG, com o tipo e o tamanho dela. */
function icns(imagens) {
  const entradas = imagens.map(({ tipo, dados }) => {
    const cabecalho = Buffer.alloc(8);
    cabecalho.write(tipo, 0, 'ascii');
    cabecalho.writeUInt32BE(dados.length + 8, 4);
    return Buffer.concat([cabecalho, dados]);
  });
  const cabecalho = Buffer.alloc(8);
  cabecalho.write('icns', 0, 'ascii');
  cabecalho.writeUInt32BE(8 + entradas.reduce((soma, entrada) => soma + entrada.length, 0), 4);
  return Buffer.concat([cabecalho, ...entradas]);
}

const pasta = dirname(fileURLToPath(import.meta.url));
const porTamanho = new Map();
const imagens = IMAGENS.map(([tipo, tamanho]) => {
  if (!porTamanho.has(tamanho)) porTamanho.set(tamanho, png(tamanho, tamanho, iconeDoMac(tamanho)));
  return { tipo, dados: porTamanho.get(tamanho) };
});
writeFileSync(join(pasta, 'awikabot.icns'), icns(imagens));
console.log(`awikabot.icns gravado, com ${IMAGENS.length} imagens`);

// O ícone na barra de menus tem 18 pontos; a imagem tem o dobro, para as telas de alta
// densidade. Só a letra, maior que no ícone do app, preta e com transparência: o macOS usa só a
// transparência e pinta na cor da barra.
const LADO_NA_BARRA = 36;
const naBarra = desenhar(LADO_NA_BARRA, { quadro: 'nenhum', escala: ESCALA_NA_BARRA, umaCor: [0, 0, 0] });
const destinoDaBarra = join(pasta, '..', '..', 'crates', 'app', 'recursos', 'barra-de-menus.png');
writeFileSync(destinoDaBarra, png(LADO_NA_BARRA, LADO_NA_BARRA, naBarra));
console.log('barra-de-menus.png gravado');
if (process.argv[2]) {
  writeFileSync(process.argv[2], porTamanho.get(1024));
  console.log(`amostra gravada em ${process.argv[2]}`);
}
