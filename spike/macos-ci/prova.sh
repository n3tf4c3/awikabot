#!/bin/bash
# Prova descartável: o app de desktop numa máquina macOS da CI (ver LEIAME.md).
#
#   bash spike/macos-ci/prova.sh <pasta de saída> <pasta do pacote>
#
# Só roda na CI do GitHub: instala o pacote do empacotar.sh em /Applications, mexe nas Chaves e
# sobe um servidor de teste em loopback. Segue até o fim mesmo quando um passo falha, para o
# relato dizer até onde cada coisa funciona.
set -u
if [ "${GITHUB_ACTIONS:-}" != "true" ] || [ "$(uname)" != "Darwin" ]; then
  echo "esta prova so roda numa maquina macOS da CI do GitHub" >&2
  exit 2
fi
saida="$1"
pacote="$2"
mkdir -p "$saida"
aqui="$(cd "$(dirname "$0")" && pwd)"
raiz="$(cd "$aqui/../.." && pwd)"
pacote_do_servidor="$raiz/apps/server/dist/server.mjs"
endereco="http://127.0.0.1:8790"
# O que a prova digita na conversa, e onde o app guarda o rascunho dela.
digitado="mensagem digitada na prova, com acentuação"
rascunhos="$HOME/Library/Application Support/com.awikabot.desktop/rascunhos.bin"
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

rm -rf "$trabalho" "$(dirname "$rascunhos")"
mkdir -p "$trabalho/servidor"

anota "sistema: macOS $(sw_vers -productVersion), $(uname -m)"
anota "--- desenho e permissoes"
swift "$aqui/metal.swift" 2>&1 | tee -a "$relato"
swift "$aqui/permissoes.swift" 2>&1 | tee -a "$relato"
system_profiler SPDisplaysDataType > "$saida/telas.txt" 2>&1
capturar 0-tela-antes.png

anota "--- instalar o pacote, como uma pessoa: o app do .dmg para /Applications"
dmg="$(ls "$pacote"/*.dmg | head -1)"
anota "dmg: $(basename "$dmg")"
montado="$trabalho/volume"
mkdir -p "$montado"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$montado" "$dmg"
ls "$montado" | sed 's/^/no dmg: /' | tee -a "$relato"
app="/Applications/awikabot.app"
rm -rf "$app"
cp -R "$montado/awikabot.app" "$app"
hdiutil detach -quiet "$montado"
codesign --display --verbose=2 "$app" 2>&1 | grep -E '^(Identifier|Signature|TeamIdentifier|Format|Runtime)' | tee -a "$relato"
anota "arquiteturas: $(lipo -archs "$app/Contents/MacOS/awikabot")"
anota "versao no Info.plist: $(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")"
anota "Gatekeeper: $(spctl --assess --type execute "$app" 2>&1 | tr '\n' ' ')"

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
  swift "$aqui/teclas.swift" "$pid_do_app" "$digitado" 2>&1 | tee -a "$relato"
  sleep 2
  capturar 3-campo.png

  anota "--- aviso do sistema com o app fora da frente"
  open -a Finder
  sleep 2
  anota "na frente: $(na_frente)"
  pedir "/v1/bots/$bot/turnos" '{"texto":"!comando ls -la /dados"}' "$token_de_fora" > /dev/null
  sleep 6
  capturar 4-aviso.png
  # O que o macOS registrou do aviso: o pedido de permissão, a entrega ou a recusa.
  log show --last 3m --style compact \
    --predicate 'process == "awikabot" OR process == "usernoted" OR subsystem == "com.apple.UserNotifications"' \
    2> /dev/null | tail -80 > "$saida/avisos.log"

  anota "--- de volta ao app"
  open "$app"
  sleep 3
  anota "na frente: $(na_frente)"
  capturar 5-de-volta.png
  swift "$aqui/janelas.swift" 2>&1 | tee -a "$relato"

  anota "--- Command+W: a janela sai da tela, e o app continua"
  swift "$aqui/teclas.swift" "$pid_do_app" "<cmd-w>" 2>&1 | tee -a "$relato"
  sleep 2
  anota "app aberto: $(pgrep -x awikabot > /dev/null && echo sim || echo nao)"
  swift "$aqui/janelas.swift" 2>&1 | tee -a "$relato"
  capturar 6-janela-fechada.png

  anota "--- o menu do icone na barra de menus"
  menu() { swift "$aqui/menu.swift" "$pid_do_app" "$@" 2>&1 | tee -a "$relato"; }
  menu itens
  capturar 7-menu-do-icone.png
  menu escolher "Abrir o awikabot"
  sleep 2
  swift "$aqui/janelas.swift" 2>&1 | tee -a "$relato"
  capturar 8-aberta-pelo-menu.png

  anota "--- reabrir pelo Dock, com a janela fora da tela"
  swift "$aqui/teclas.swift" "$pid_do_app" "<cmd-w>" 2>&1 | tee -a "$relato"
  sleep 2
  open "$app"
  sleep 3
  swift "$aqui/janelas.swift" 2>&1 | tee -a "$relato"
  capturar 9-reaberta-pelo-dock.png

  anota "--- Abrir ao entrar no Mac, pelo menu do icone"
  menu escolher "Abrir ao entrar no Mac"
  sleep 4
  capturar 10-abrir-ao-entrar.png
  menu itens
  capturar 11-menu-com-a-marca.png
  sudo sfltool dumpbtm 2> /dev/null | grep -i -B2 -A6 'com.awikabot.desktop' | head -20 > "$saida/itens-de-login.txt"
  anota "item de login registrado: $(grep -qi 'com.awikabot.desktop' "$saida/itens-de-login.txt" && echo sim || echo nao)"
  # E desliga de novo, para o item não ficar na máquina da CI.
  menu escolher "Abrir ao entrar no Mac"
  sleep 2
  menu itens
  swift "$aqui/teclas.swift" 0 "<esc>" > /dev/null 2>&1

  anota "--- Sair pelo menu do icone"
  menu escolher "Sair"
  sleep 3
  anota "app encerrado pelo Sair do menu: $(pgrep -x awikabot > /dev/null && echo nao || echo sim)"

  anota "--- rascunho guardado no disco, cifrado"
  if [ -f "$rascunhos" ]; then
    anota "arquivo de rascunhos: sim, $(wc -c < "$rascunhos" | tr -d ' ') bytes"
    anota "comeca pela marca do formato: $([ "$(head -c 21 "$rascunhos")" = "awikabot-rascunhos-1:" ] && echo sim || echo nao)"
    anota "texto digitado as claras no arquivo: $(grep -qaF 'mensagem digitada' "$rascunhos" && echo sim || echo nao)"
    anota "id do bot as claras no arquivo: $(grep -qaF "$bot" "$rascunhos" && echo sim || echo nao)"
  else
    anota "arquivo de rascunhos: nao"
  fi
  # Sem -w: só confere que o item existe, sem ler a chave.
  anota "chave dos rascunhos nas Chaves: $(security find-generic-password -s awikabot -a rascunhos > /dev/null 2>&1 && echo sim || echo nao)"

  anota "--- o rascunho de volta ao abrir o app"
  open "$app"
  sleep 8
  pid_do_app="$(pgrep -x awikabot | head -1)"
  printf '' | pbcopy
  # O campo da conversa tem o foco: seleciona tudo e copia, como uma pessoa faria.
  swift "$aqui/teclas.swift" "$pid_do_app" "<cmd-a>" "<cmd-c>" 2>&1 | tee -a "$relato"
  sleep 1
  copiado="$(LANG=en_US.UTF-8 pbpaste)"
  anota "rascunho de volta no campo: $([ "$copiado" = "$digitado" ] && echo sim || echo "nao (${#copiado} caracteres copiados)")"
  capturar 12-rascunho-de-volta.png

  anota "--- a recusa do token pelo servidor apaga o rascunho"
  servidor revogar-todos 2>&1 | tail -1 | tee -a "$relato"
  for _ in $(seq 1 30); do [ -f "$rascunhos" ] || break; sleep 1; done
  anota "arquivo de rascunhos depois da recusa: $([ -f "$rascunhos" ] && echo ficou || echo apagado)"
  anota "sessao nas Chaves depois da recusa: $(security find-generic-password -s awikabot -a sessao > /dev/null 2>&1 && echo sim || echo nao)"
  capturar 13-token-recusado.png

  anota "--- Command+Q"
  if ! pgrep -x awikabot > /dev/null; then
    open "$app"
    sleep 8
  fi
  pid_do_app="$(pgrep -x awikabot | head -1)"
  swift "$aqui/teclas.swift" "$pid_do_app" "<cmd-q>" 2>&1 | tee -a "$relato"
  sleep 3
  anota "app encerrado pelo Command+Q: $(pgrep -x awikabot > /dev/null && echo nao || echo sim)"
  pkill -x awikabot 2> /dev/null
fi

kill "$pid_do_servidor" 2> /dev/null
security delete-generic-password -s awikabot -a sessao > /dev/null 2>&1
security delete-generic-password -s awikabot -a rascunhos > /dev/null 2>&1
rm -rf "$HOME/Library/Application Support/com.awikabot.desktop"
anota "--- fim"
