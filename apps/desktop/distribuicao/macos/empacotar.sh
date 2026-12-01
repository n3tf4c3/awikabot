#!/bin/bash
# Monta o pacote do app de desktop para macOS: o awikabot.app universal (arm64 e x86_64), com o
# Info.plist, o ícone e as licenças, e um .dmg com ele. Roda num Mac ou numa máquina macOS da CI.
#
#   bash apps/desktop/distribuicao/macos/empacotar.sh [pasta de saída]
#
# Sem a conta de desenvolvedor da Apple, a assinatura é ad hoc: o pacote serve para testar, e o
# macOS o bloqueia quando ele vem da internet. Não é publicável (PLANO.md, "Passo 5: plano do
# macOS").
#
# Como no compilar.ps1 do Windows, os caminhos da máquina (Cargo, rustup e repositório) são
# trocados por nomes neutros, e o script confere antes de entregar: a versão e o identificador no
# Info.plist, as duas arquiteturas no executável, a assinatura, e nenhum caminho da máquina dentro
# do executável. Nada é sobrescrito: se a pasta daquela versão e daquele commit já existe, o
# script para.
set -euo pipefail
if [ "$(uname)" != "Darwin" ]; then
  echo "o pacote do macOS so se monta num macOS" >&2
  exit 2
fi
aqui="$(cd "$(dirname "$0")" && pwd)"
desktop="$(cd "$aqui/../.." && pwd)"
raiz="$(cd "$desktop/../.." && pwd)"
identificador="com.awikabot.desktop"
alvos=(aarch64-apple-darwin x86_64-apple-darwin)
falhar() { echo "$*" >&2; exit 1; }

versao="$(cd "$desktop" && cargo metadata --format-version 1 --no-deps --locked |
  jq -r '.packages[] | select(.name == "awikabot-desktop") | .version')"
commit="$(git -C "$raiz" rev-parse HEAD)"
com_mudancas=false
if [ -n "$(git -C "$raiz" status --porcelain)" ]; then com_mudancas=true; fi
sufixo=""
if $com_mudancas; then sufixo="-com-mudancas"; fi
saida="${1:-$desktop/target/distribuicao/pacotes}"
pasta="$saida/$versao-${commit:0:7}$sufixo-macos"
[ -e "$pasta" ] && falhar "a pasta $pasta ja existe; apague-a ou gere o pacote de outro commit"

# Os caminhos desta máquina, trocados por nomes neutros dentro do executável.
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"
opcoes=("--remap-path-prefix=$cargo_home=/cargo" "--remap-path-prefix=$rustup_home=/rustup" "--remap-path-prefix=$raiz=/awikabot")
# A pasta de build fica num lugar neutro, igual em qualquer máquina: a biblioteca de shaders de
# Metal que a GPUI compila guarda o caminho dos arquivos dela, e o compilador de Metal não passa
# pela troca de caminhos do Rust.
alvo_do_cargo="/tmp/awikabot-distribuicao"
mkdir -p "$alvo_do_cargo"
[ -O "$alvo_do_cargo" ] || falhar "a pasta $alvo_do_cargo e de outro usuario"

echo "compilando o awikabot $versao a partir de ${commit:0:7}, para ${alvos[*]}..."
(cd "$desktop" && rustup target add "${alvos[@]}" > /dev/null)
for alvo in "${alvos[@]}"; do
  # Separadas por este caractere, as opções podem ter espaço no caminho. Sem os símbolos de
  # depuração: no macOS o linker grava neles o caminho de cada arquivo objeto, que a troca de
  # caminhos do compilador não alcança.
  (cd "$desktop" && IFS=$'\x1f' && CARGO_ENCODED_RUSTFLAGS="${opcoes[*]}" CARGO_TARGET_DIR="$alvo_do_cargo" \
    CARGO_PROFILE_RELEASE_STRIP=debuginfo MACOSX_DEPLOYMENT_TARGET=13.0 \
    cargo build --release --locked -p awikabot-desktop --target "$alvo")
done

mkdir -p "$pasta"
app="$pasta/awikabot.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
executavel="$app/Contents/MacOS/awikabot"
lipo -create -output "$executavel" \
  "$alvo_do_cargo/aarch64-apple-darwin/release/awikabot" "$alvo_do_cargo/x86_64-apple-darwin/release/awikabot"
sed -e "s/@VERSAO@/$versao/g" "$aqui/Info.plist" > "$app/Contents/Info.plist"
cp "$aqui/awikabot.icns" "$app/Contents/Resources/awikabot.icns"
cp "$raiz/LICENSE" "$app/Contents/Resources/LICENSE.txt"
# Uma licença fora da lista das aceitas para o pacote, como no Windows.
licencas="$(node "$desktop/distribuicao/licencas-de-terceiros.mjs" "$app/Contents/Resources/LICENCAS-DE-TERCEIROS.txt" aarch64-apple-darwin)" ||
  falhar "a lista de licencas de terceiros recusou o pacote"
echo "licencas de terceiros: $(printf '%s\n' "$licencas" | tail -1)"
# Assinatura ad hoc, com o runtime endurecido que a notarização vai pedir.
codesign --force --options runtime --sign - "$app"

# As conferências, antes de entregar.
plutil -lint "$app/Contents/Info.plist" > /dev/null || falhar "o Info.plist nao se le"
lido() { /usr/libexec/PlistBuddy -c "Print :$1" "$app/Contents/Info.plist"; }
[ "$(lido CFBundleIdentifier)" = "$identificador" ] || falhar "o identificador do pacote nao e $identificador"
[ "$(lido CFBundleShortVersionString)" = "$versao" ] || falhar "a versao no Info.plist nao e a do Cargo.toml ($versao)"
arquiteturas="$(lipo -archs "$executavel")"
for arquitetura in arm64 x86_64; do
  [[ " $arquiteturas " == *" $arquitetura "* ]] || falhar "o executavel nao tem $arquitetura ($arquiteturas)"
done
codesign --verify --strict "$app" || falhar "a assinatura do pacote nao confere"
for caminho in "$cargo_home" "$rustup_home" "$raiz" "$HOME"; do
  if LC_ALL=C grep -qaF "$caminho" "$executavel"; then
    # Os trechos que o contêm dizem de onde ele veio.
    strings -a "$executavel" | grep -F "$caminho" | head -5 | sed 's/^/  trecho: /' >&2
    falhar "um caminho desta maquina ficou dentro do executavel: $caminho"
  fi
done
# O Cargo leu a pasta enquanto compilava: o pacote só leva este commit se ele e a pasta continuam
# os do começo.
[ "$(git -C "$raiz" rev-parse HEAD)" = "$commit" ] || falhar "o commit mudou durante a compilacao"
if ! $com_mudancas && [ -n "$(git -C "$raiz" status --porcelain)" ]; then falhar "a pasta mudou durante a compilacao"; fi

# O .dmg: o app e um atalho para a pasta Aplicativos, para arrastar.
volume="$pasta/volume"
mkdir "$volume"
cp -R "$app" "$volume/"
ln -s /Applications "$volume/Applications"
dmg="$pasta/awikabot-$versao-macos-universal.dmg"
hdiutil create -quiet -volname "awikabot $versao" -srcfolder "$volume" -fs HFS+ -format UDZO "$dmg"
rm -rf "$volume"
# A imagem também vai assinada: o atualizador do app só a abre depois de conferir quem a assinou.
codesign --force --sign - "$dmg"
codesign --verify "$dmg" || falhar "a assinatura da imagem nao confere"

sha256="$(shasum -a 256 "$dmg" | cut -d' ' -f1)"
jq -n --arg versao "$versao" --arg commit "$commit" --argjson com_mudancas "$com_mudancas" \
  --arg dmg "$(basename "$dmg")" --argjson tamanho "$(stat -f %z "$dmg")" --arg sha256 "$sha256" \
  --arg identificador "$identificador" --arg arquiteturas "$arquiteturas" \
  '{versao: $versao, commit: $commit, com_mudancas: $com_mudancas, identificador: $identificador,
    arquiteturas: ($arquiteturas | split(" ")), dmg: $dmg, tamanho: $tamanho, sha256: $sha256,
    assinado: false, notarizado: false}' > "$pasta/build-info.json"

echo "pacote: $pasta"
echo "dmg: $(basename "$dmg"), $(stat -f %z "$dmg") bytes, sha256 $sha256"
echo "arquiteturas: $arquiteturas"
echo "SEM ASSINATURA DA APPLE: serve para testar, nao para publicar"
