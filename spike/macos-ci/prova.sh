#!/bin/bash
# Prova descartável: o app de desktop numa máquina macOS da CI (ver LEIAME.md).
#
#   bash spike/macos-ci/prova.sh <pasta de saída>
#
# Só roda na CI do GitHub: monta um .app de teste na pasta temporária da execução, mexe nas
# Chaves e sobe um servidor de teste em loopback. Segue até o fim mesmo quando um passo falha,
# para o relato dizer até onde cada coisa funciona.
set -u
if [ "${GITHUB_ACTIONS:-}" != "true" ] || [ "$(uname)" != "Darwin" ]; then
  echo "esta prova so roda numa maquina macOS da CI do GitHub" >&2
  exit 2
fi
saida="$1"
mkdir -p "$saida"
aqui="$(cd "$(dirname "$0")" && pwd)"
raiz="$(cd "$aqui/../.." && pwd)"
exe="$raiz/apps/desktop/target/release/awikabot"
pacote_do_servidor="$raiz/apps/server/dist/server.mjs"
endereco="http://127.0.0.1:8790"
trabalho="$RUNNER_TEMP/awikabot-prova"
relato="$saida/relato.txt"

anota() { echo "$*" | tee -a "$relato"; }
capturar() {
  if screencapture -x "$saida/$1" 2>>"$relato"; then anota "captura $1: ok"; else anota "captura $1: falhou"; fi
}
# O servidor de teste e os comandos dele, com as variáveis só para eles.
servidor() {
  env NODE_ENV=test AWIKA_HOST=127.0.0.1 AWIKA_PORTA=8790 AWIKA_PORTA_GANCHO=8791 \
    AWIKA_DADOS="$trabalho/servidor" AWIKA_MOTOR=simulado AWIKA_AVISO_PUSH=desligado \
    node "$pacote_do_servidor" "$@"
}
codigo() { servidor parear | grep -oE '[A-Z2-7]{4}-[A-Z2-7]{4}-[A-Z2-7]{4}' | head -1; }
ativos() { servidor dispositivos | grep -c '  ativo  '; }
# Um pedido ao servidor como outro aparelho faria.
pedir() {
  local cabecalhos=(-H 'content-type: application/json')
  if [ -n "${3:-}" ]; then cabecalhos+=(-H "authorization: Bearer $3"); fi
  curl -s -X POST "${cabecalhos[@]}" -d "$2" "$endereco$1"
}
# O app na frente, pelo LaunchServices: sem Apple Events, que pediriam permissão.
na_frente() { lsappinfo info -only name "$(lsappinfo front)" 2>&1; }

rm -rf "$trabalho"
mkdir -p "$trabalho/servidor"

anota "sistema: macOS $(sw_vers -productVersion), $(uname -m)"
anota "--- desenho e permissoes"
swift "$aqui/metal.swift" 2>&1 | tee -a "$relato"
swift "$aqui/permissoes.swift" 2>&1 | tee -a "$relato"
system_profiler SPDisplaysDataType > "$saida/telas.txt" 2>&1
capturar 0-tela-antes.png

anota "--- .app de teste, com assinatura ad hoc"
versao="$(grep -m1 '^version' "$raiz/apps/desktop/Cargo.toml" | cut -d'"' -f2)"
app="$trabalho/awikabot.app"
mkdir -p "$app/Contents/MacOS"
cp "$exe" "$app/Contents/MacOS/awikabot"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>com.awikabot.desktop</string>
  <key>CFBundleName</key><string>awikabot</string>
  <key>CFBundleExecutable</key><string>awikabot</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$versao</string>
  <key>CFBundleVersion</key><string>$versao</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
codesign --force --sign - "$app" 2>&1 | tee -a "$relato"
codesign --display --verbose=2 "$app" 2>&1 | grep -E '^(Identifier|Signature|TeamIdentifier|Format)' | tee -a "$relato"

anota "--- servidor de teste, em loopback"
servidor > "$saida/servidor.log" 2>&1 &
pid_do_servidor=$!
for _ in $(seq 1 40); do curl -fs "$endereco/healthz" > /dev/null && break; sleep 0.25; done
anota "saude do servidor: $(curl -s "$endereco/healthz")"
# Outro aparelho pareia e cria o bot da conversa. O token fica só na variável: nunca é impresso.
token_de_fora="$(pedir /v1/parear "{\"codigo\":\"$(codigo)\",\"nome\":\"Outro aparelho da prova\"}" | jq -r .token)"
bot="$(pedir /v1/bots '{"nome":"Scout"}' "$token_de_fora" | jq -r .id)"
anota "bot criado pelo outro aparelho: ${bot:-nenhum}"

anota "--- abrir o app"
open --stdout "$saida/app.log" --stderr "$saida/app-erros.log" "$app"
sleep 10
pid_do_app="$(pgrep -x awikabot | head -1)"
anota "processo do app: ${pid_do_app:-nenhum}"
anota "na frente: $(na_frente)"
swift "$aqui/janelas.swift" 2>&1 | tee -a "$relato"
capturar 1-aberto.png

if [ -n "$pid_do_app" ]; then
  anota "--- parear pelo teclado"
  swift "$aqui/teclas.swift" "$pid_do_app" "$endereco" "<tab>" "$(codigo)" "<enter>" 2>&1 | tee -a "$relato"
  sleep 5
  capturar 2-pareado.png
  if security find-generic-password -s awikabot -a sessao > /dev/null 2>&1; then
    anota "sessao nas Chaves: sim"
  else
    anota "sessao nas Chaves: nao"
  fi
  anota "aparelhos ativos no servidor: $(ativos)"

  anota "--- digitar na conversa"
  swift "$aqui/teclas.swift" "$pid_do_app" "mensagem digitada na prova, com acentuação" 2>&1 | tee -a "$relato"
  sleep 2
  capturar 3-campo.png

  anota "--- aviso do sistema com o app fora da frente"
  open -a Finder
  sleep 2
  anota "na frente: $(na_frente)"
  pedir "/v1/bots/$bot/turnos" '{"texto":"!comando ls -la /dados"}' "$token_de_fora" > /dev/null
  sleep 6
  capturar 4-aviso.png

  anota "--- de volta ao app"
  open "$app"
  sleep 3
  anota "na frente: $(na_frente)"
  capturar 5-de-volta.png
  swift "$aqui/janelas.swift" 2>&1 | tee -a "$relato"

  kill -TERM "$pid_do_app" 2> /dev/null
  sleep 2
  anota "app encerrado: $(pgrep -x awikabot > /dev/null && echo nao || echo sim)"
fi

kill "$pid_do_servidor" 2> /dev/null
security delete-generic-password -s awikabot -a sessao > /dev/null 2>&1
anota "--- fim"
