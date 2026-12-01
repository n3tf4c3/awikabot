#!/bin/bash
# Prova visual do app de desktop no macOS, numa máquina macOS da CI (ver LEIAME.md).
#
#   bash scripts/macos/prova-visual.sh <pasta de saída> <pasta do pacote>
#
# Só roda na CI do GitHub: instala o pacote do empacotar.sh em /Applications, mexe nas Chaves, troca
# a aparência do sistema e sobe um servidor de teste em loopback. Segue até o fim mesmo quando um
# passo falha, para o relato dizer até onde cada coisa funciona. As conferências que não dependem
# de olhar a tela, como a sessão nas Chaves e os pedidos pendentes no servidor, reprovam a prova no
# fim; o resto se confere nas capturas.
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
ferramentas="$trabalho/ferramentas"
relato="$saida/relato.txt"
falhas=()

# Onde ficam os botões, contados na área de dentro da janela, que abre com 980 por 680 pontos: as
# mesmas coordenadas da prova visual do Windows. O y negativo conta do pé da área: o que fica preso
# embaixo continua no lugar se a janela abrir mais baixa.
novo_bot=(190 27)          # no alto da lateral
primeiro_bot=(120 70)      # as linhas da lista de bots
terceiro_bot=(120 138)
campo=(560 -27)            # o campo de mensagem
meio_da_conversa=(610 350)
carregar_anteriores=(610 88) # no alto da conversa, rolada até o começo
descer=(884 -86)           # no canto de baixo da conversa, acima do campo
parar=(938 -27)            # à direita do campo, no lugar do "Enviar"
desparear=(119 -27)        # no pé da lateral
tentar_desparear=(356 274) # abaixo do aviso do despareamento sem servidor

anota() { echo "$*" | tee -a "$relato"; }
# Uma conferência que reprova a prova: anota o que viu e guarda a falha.
confere() {
  local o_que="$1" esperado="$2" visto="$3"
  if [ "$visto" = "$esperado" ]; then
    anota "$o_que: $visto"
  else
    anota "$o_que: $visto (esperado: $esperado)"
    falhas+=("$o_que")
  fi
}
capturar() {
  if screencapture -x "$saida/$1" 2>>"$relato"; then anota "captura $1: ok"; else anota "captura $1: falhou"; fi
}
# O servidor de teste e os comandos dele, com as variáveis só para eles.
variaveis_do_servidor=(NODE_ENV=test AWIKA_HOST=127.0.0.1 AWIKA_PORTA=8790 AWIKA_PORTA_GANCHO=8791
  "AWIKA_DADOS=$trabalho/servidor" AWIKA_MOTOR=simulado AWIKA_AVISO_PUSH=desligado)
servidor() { env "${variaveis_do_servidor[@]}" node "$pacote_do_servidor" "$@"; }
# O env passa a vez ao node: o número do processo é o do servidor, e parar é matá-lo. Numa função
# em segundo plano, o número seria o de uma cópia do shell, e o servidor continuaria no ar.
subir_servidor() {
  env "${variaveis_do_servidor[@]}" node "$pacote_do_servidor" >> "$saida/servidor.log" 2>&1 &
  pid_do_servidor=$!
  for _ in $(seq 1 40); do curl -fs "$endereco/healthz" > /dev/null && break; sleep 0.25; done
  anota "saude do servidor: $(curl -s "$endereco/healthz")"
}
parar_servidor() {
  kill "$pid_do_servidor" 2> /dev/null
  wait "$pid_do_servidor" 2> /dev/null
  for _ in $(seq 1 20); do curl -fs "$endereco/healthz" > /dev/null || break; sleep 0.25; done
}
codigo() { servidor parear | grep -oE '[A-Z2-7]{4}-[A-Z2-7]{4}-[A-Z2-7]{4}' | head -1; }
ativos() { servidor dispositivos | grep -c '  ativo  '; }
# Pedidos ao servidor como outro aparelho faria. O token fica só na variável: nunca é impresso.
pedir() {
  local cabecalhos=(-H 'content-type: application/json')
  if [ -n "${3:-}" ]; then cabecalhos+=(-H "authorization: Bearer $3"); fi
  curl -s -X POST "${cabecalhos[@]}" -d "$2" "$endereco$1"
}
consultar() { curl -s -H "authorization: Bearer $token_de_fora" "$endereco$1"; }
pendentes() { consultar /v1/aprovacoes | jq '.aprovacoes | length'; }
# Espera o bot terminar a resposta, como outro aparelho veria pela lista de bots.
esperar_turno() {
  for _ in $(seq 1 80); do
    [ "$(consultar /v1/bots | jq -r --arg id "$1" '.bots[] | select(.id == $id) | .turnoAtivo')" = "false" ] && return 0
    sleep 0.25
  done
  anota "o bot $1 nao terminou a resposta"
}
# O app na frente, pelo LaunchServices: sem Apple Events, que pediriam permissão.
na_frente() { lsappinfo info -only name "$(lsappinfo front)" 2>&1; }
teclas() { "$ferramentas/teclas" "$pid_do_app" "$@" 2>&1 | tee -a "$relato"; }
clicar() { "$ferramentas/clique" "$pid_do_app" "$@" 2>&1 | tee -a "$relato"; }
janelas() { "$ferramentas/janelas" 2>&1 | tee -a "$relato"; }
menu() { "$ferramentas/menu" "$pid_do_app" "$@" 2>&1 | tee -a "$relato"; }
abrir_app() {
  open "$app"
  sleep "${1:-8}"
  pid_do_app="$(pgrep -x awikabot | head -1)"
}
na_chaves() { security find-generic-password -s awikabot -a "$1" > /dev/null 2>&1 && echo sim || echo nao; }
# A aparência do sistema, que o app segue. Gravar a preferência não basta: quem troca é o System
# Events. O pedido tem prazo, para uma permissão negada não segurar a prova.
aparencia() {
  local escura=false
  [ "$1" = escura ] && escura=true
  osascript -e "tell application \"System Events\" to tell appearance preferences to set dark mode to $escura" \
    > /dev/null 2>> "$relato" &
  local pedido=$!
  for _ in $(seq 1 40); do kill -0 "$pedido" 2> /dev/null || break; sleep 0.25; done
  if kill -0 "$pedido" 2> /dev/null; then
    kill "$pedido" 2> /dev/null
    anota "aparencia: o System Events nao respondeu em 10 segundos"
  fi
  anota "aparencia do sistema pedida: $1; agora: $(defaults read -g AppleInterfaceStyle 2> /dev/null || echo clara)"
}

rm -rf "$trabalho" "$(dirname "$rascunhos")"
mkdir -p "$trabalho/servidor" "$ferramentas"
# Na tela de 1024 por 768 da CI, o Dock encolhe a janela do app e fica sob os cliques do pé dela.
# Durante a prova ele se esconde e não volta quando o mouse chega ao pé da tela.
defaults write com.apple.dock autohide -bool true
defaults write com.apple.dock autohide-delay -float 1000
killall Dock 2> /dev/null
sleep 2

anota "sistema: macOS $(sw_vers -productVersion), $(uname -m)"
anota "--- desenho e permissoes"
swift "$aqui/metal.swift" 2>&1 | tee -a "$relato"
swift "$aqui/permissoes.swift" 2>&1 | tee -a "$relato"
system_profiler SPDisplaysDataType > "$saida/telas.txt" 2>&1
# As ferramentas da prova, compiladas uma vez.
for ferramenta in teclas clique janelas menu; do
  swiftc -O "$aqui/$ferramenta.swift" -o "$ferramentas/$ferramenta" 2>> "$relato" || anota "a ferramenta $ferramenta nao compilou"
done
capturar 00-tela-antes.png

anota "--- instalar o pacote, como uma pessoa: o app do .dmg para /Applications"
dmg="$(ls "$pacote"/*.dmg | head -1)"
anota "dmg: $(basename "$dmg")"
confere "assinatura do dmg" confere "$(codesign --verify "$dmg" > /dev/null 2>&1 && echo confere || echo 'nao confere')"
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
subir_servidor
# Outro aparelho pareia e cria o primeiro bot.
token_de_fora="$(pedir /v1/parear "{\"codigo\":\"$(codigo)\",\"nome\":\"Outro aparelho da prova\"}" | jq -r .token)"
bot="$(pedir /v1/bots '{"nome":"Scout"}' "$token_de_fora" | jq -r .id)"
anota "bot criado pelo outro aparelho: ${bot:-nenhum}"

anota "--- abrir o app, no tema escuro"
aparencia escura
open --stdout "$saida/app.log" --stderr "$saida/app-erros.log" "$app"
sleep 10
pid_do_app="$(pgrep -x awikabot | head -1)"
anota "processo do app: ${pid_do_app:-nenhum}"
anota "na frente: $(na_frente)"
janelas
capturar 01-pareamento.png

if [ -n "$pid_do_app" ]; then
  anota "--- parear pelo teclado"
  teclas "$endereco" "<tab>" "$(codigo)"
  capturar 02-preenchido.png
  teclas "<enter>"
  sleep 5
  capturar 03-pareado.png
  confere "sessao nas Chaves" sim "$(na_chaves sessao)"
  confere "aparelhos ativos no servidor" 2 "$(ativos)"

  anota "--- bot criado pelo formulario"
  clicar "${novo_bot[@]}"
  sleep 1
  # Nas instruções, Enter quebra a linha; o Tab seguinte volta ao nome, onde Enter salva.
  teclas "Atlas" "<tab>" "<tab>" "Responda curto, em português." "<enter>" "Antes de qualquer ação no servidor, explique o que vai fazer."
  capturar 04-formulario.png
  teclas "<tab>" "<enter>"
  sleep 2
  capturar 05-bot-criado.png
  confere "bots no servidor" 2 "$(consultar /v1/bots | jq '.bots | length')"

  anota "--- cartao de aprovacao: aprovar pelo teclado"
  teclas '!comando ls -la /dados' "<enter>"
  sleep 3
  confere "pedidos pendentes com o cartao na tela" 1 "$(pendentes)"
  # Do campo de mensagem ao "Aprovar" do cartão.
  teclas "<tab>"
  sleep 0.5
  capturar 06-teclado-no-aprovar.png
  teclas "<espaco>"
  sleep 2
  capturar 07-aprovado.png
  confere "pedidos pendentes depois de aprovar" 0 "$(pendentes)"

  anota "--- mensagem longa colada no campo, resposta chegando e parar"
  frase="Uma mensagem longa, com acentuação e várias palavras, para a resposta ainda estar chegando quando o botão de parar for apertado, até o fim. "
  longo=""
  for _ in $(seq 1 14); do longo+="$frase"; done
  printf '%s' "$longo" | LANG=en_US.UTF-8 pbcopy
  teclas "<cmd-v>"
  sleep 1.5
  capturar 08-mensagem-longa-no-campo.png
  teclas "<enter>"
  sleep 0.7
  capturar 09-respondendo.png
  clicar "${parar[@]}"
  sleep 1.5
  capturar 10-resposta-parada.png

  anota "--- aviso do sistema com o app fora da frente"
  open -a Finder
  sleep 2
  anota "na frente: $(na_frente)"
  pedir "/v1/bots/$bot/turnos" '{"texto":"!comando cat /dados/segredo-da-prova.txt"}' "$token_de_fora" > /dev/null
  sleep 6
  capturar 11-aviso.png
  # O que o macOS registrou do aviso: o pedido de permissão, a entrega ou a recusa.
  log show --last 3m --style compact \
    --predicate 'process == "awikabot" OR process == "usernoted" OR subsystem == "com.apple.UserNotifications"' \
    2> /dev/null | tail -80 > "$saida/avisos.log"
  anota "algum registro do aviso mostra o conteudo do pedido: $(grep -qF 'segredo-da-prova' "$saida/avisos.log" && echo sim || echo nao)"

  anota "--- de volta ao app, e o pedido que chegou com ele fora da frente"
  open "$app"
  sleep 3
  anota "na frente: $(na_frente)"
  capturar 12-de-volta.png
  janelas
  clicar "${primeiro_bot[@]}"
  sleep 1.5
  capturar 13-pedido-que-chegou-fora-da-frente.png

  anota "--- cartao de aprovacao: negar pelo teclado"
  clicar "${campo[@]}"
  # Do campo ao "Aprovar", e dele ao "Negar".
  teclas "<tab>" "<tab>"
  sleep 0.5
  capturar 14-teclado-no-negar.png
  teclas "<espaco>"
  sleep 2
  capturar 15-negado.png
  confere "pedidos pendentes depois de negar" 0 "$(pendentes)"

  anota "--- conversa longa: as mensagens anteriores e o botao de descer"
  # 26 turnos são 52 mensagens, duas a mais do que cabe numa página.
  arquivo="$(pedir /v1/bots '{"nome":"Arquivo"}' "$token_de_fora" | jq -r .id)"
  for n in $(seq 1 26); do
    pedir "/v1/bots/$arquivo/turnos" "{\"texto\":\"mensagem $n da conversa longa\"}" "$token_de_fora" > /dev/null
    esperar_turno "$arquivo"
  done
  clicar "${terceiro_bot[@]}"
  sleep 1.5
  capturar 16-conversa-longa-no-fim.png
  clicar rolar "${meio_da_conversa[@]}" 60
  sleep 1
  capturar 17-no-comeco.png
  clicar "${carregar_anteriores[@]}"
  sleep 1.5
  capturar 18-anteriores-carregadas.png
  # A leitura fica onde estava; acima dela, agora, o começo da conversa.
  clicar rolar "${meio_da_conversa[@]}" 20
  sleep 1
  capturar 18b-comeco-da-conversa.png
  # Com a pessoa lendo lá em cima, chega mais uma resposta: a leitura fica onde estava.
  pedir "/v1/bots/$arquivo/turnos" '{"texto":"mais uma, com a pessoa lendo o começo"}' "$token_de_fora" > /dev/null
  esperar_turno "$arquivo"
  sleep 1
  capturar 19-novas-mensagens-sem-puxar-a-leitura.png
  clicar "${descer[@]}"
  sleep 1
  capturar 20-de-volta-ao-fim.png

  anota "--- o rascunho, na conversa do primeiro bot, que o app abre ao abrir"
  clicar "${primeiro_bot[@]}"
  sleep 1.5
  clicar "${campo[@]}"
  teclas "$digitado"
  sleep 2
  capturar 21-rascunho-no-campo.png

  anota "--- Command+W: a janela sai da tela, e o app continua"
  teclas "<cmd-w>"
  sleep 2
  confere "app aberto depois do Command+W" sim "$(pgrep -x awikabot > /dev/null && echo sim || echo nao)"
  janelas
  capturar 22-janela-fechada.png

  anota "--- o menu do icone na barra de menus"
  menu itens
  capturar 23-menu-do-icone.png
  menu escolher "Abrir o awikabot"
  sleep 2
  janelas
  capturar 24-aberta-pelo-menu.png

  anota "--- reabrir pelo Dock, com a janela fora da tela"
  teclas "<cmd-w>"
  sleep 2
  open "$app"
  sleep 3
  janelas
  capturar 25-reaberta-pelo-dock.png

  anota "--- Abrir ao entrar no Mac, pelo menu do icone"
  menu escolher "Abrir ao entrar no Mac"
  sleep 4
  capturar 26-abrir-ao-entrar.png
  menu itens
  capturar 27-menu-com-a-marca.png
  sudo sfltool dumpbtm 2> /dev/null | grep -i -B2 -A6 'com.awikabot.desktop' | head -20 > "$saida/itens-de-login.txt"
  confere "item de login registrado" sim "$(grep -qi 'com.awikabot.desktop' "$saida/itens-de-login.txt" && echo sim || echo nao)"
  # E desliga de novo, para o item não ficar na máquina da CI.
  menu escolher "Abrir ao entrar no Mac"
  sleep 2
  menu itens
  "$ferramentas/teclas" 0 "<esc>" > /dev/null 2>&1

  anota "--- Sair pelo menu do icone"
  menu escolher "Sair"
  sleep 3
  confere "app encerrado pelo Sair do menu" sim "$(pgrep -x awikabot > /dev/null && echo nao || echo sim)"

  anota "--- rascunho guardado no disco, cifrado"
  confere "arquivo de rascunhos" sim "$([ -f "$rascunhos" ] && echo sim || echo nao)"
  if [ -f "$rascunhos" ]; then
    anota "tamanho do arquivo: $(wc -c < "$rascunhos" | tr -d ' ') bytes"
    confere "comeca pela marca do formato" sim "$([ "$(head -c 21 "$rascunhos")" = "awikabot-rascunhos-1:" ] && echo sim || echo nao)"
    confere "texto digitado as claras no arquivo" nao "$(grep -qaF 'mensagem digitada' "$rascunhos" && echo sim || echo nao)"
    confere "id do bot as claras no arquivo" nao "$(grep -qaF "$bot" "$rascunhos" && echo sim || echo nao)"
  fi
  # Só confere que o item existe, sem ler a chave.
  confere "chave dos rascunhos nas Chaves" sim "$(na_chaves rascunhos)"

  anota "--- o rascunho de volta ao abrir o app, agora no tema claro"
  aparencia clara
  abrir_app 8
  printf '' | pbcopy
  # O campo da conversa tem o foco: seleciona tudo e copia, como uma pessoa faria.
  teclas "<cmd-a>" "<cmd-c>"
  sleep 1
  copiado="$(LANG=en_US.UTF-8 pbpaste)"
  confere "rascunho de volta no campo" sim "$([ "$copiado" = "$digitado" ] && echo sim || echo "nao, ${#copiado} caracteres copiados")"
  capturar 28-rascunho-de-volta-no-tema-claro.png
  clicar "${novo_bot[@]}"
  sleep 1
  capturar 29-formulario-no-tema-claro.png
  teclas "<esc>"
  sleep 0.5

  anota "--- a recusa do token pelo servidor apaga o rascunho"
  servidor revogar-todos 2>&1 | tail -1 | tee -a "$relato"
  for _ in $(seq 1 30); do [ -f "$rascunhos" ] || break; sleep 1; done
  confere "arquivo de rascunhos depois da recusa" apagado "$([ -f "$rascunhos" ] && echo ficou || echo apagado)"
  confere "sessao nas Chaves depois da recusa" nao "$(na_chaves sessao)"
  capturar 30-token-recusado.png

  anota "--- Command+Q"
  teclas "<cmd-q>"
  sleep 3
  confere "app encerrado pelo Command+Q" sim "$(pgrep -x awikabot > /dev/null && echo nao || echo sim)"

  anota "--- parear de novo, no tema claro"
  abrir_app 8
  # Seleciona o que já estiver em cada campo antes de digitar.
  teclas "<cmd-a>" "$endereco" "<tab>" "<cmd-a>" "$(codigo)" "<enter>"
  sleep 5
  capturar 31-pareado-de-novo-no-tema-claro.png
  confere "sessao nas Chaves depois de parear de novo" sim "$(na_chaves sessao)"

  anota "--- desparear com o servidor fora do ar: a tela diz que o acesso pode continuar"
  anota "aparelhos ativos no servidor antes de desparear: $(ativos)"
  parar_servidor
  confere "servidor fora do ar" sim "$(curl -fs "$endereco/healthz" > /dev/null 2>&1 && echo nao || echo sim)"
  clicar "${desparear[@]}"
  sleep 4
  capturar 32-despareado-sem-servidor.png
  confere "sessao nas Chaves depois de desparear" nao "$(na_chaves sessao)"

  anota "--- o servidor volta, e Tentar de novo termina o despareamento"
  subir_servidor
  # O servidor não soube do despareamento: o aparelho continua ativo até o "Tentar de novo".
  confere "aparelhos ativos com o servidor de volta, antes de tentar de novo" 1 "$(ativos)"
  clicar "${tentar_desparear[@]}"
  sleep 2
  capturar 33-despareamento-confirmado.png
  # Depois da recusa de todos, o app era o único aparelho ativo.
  confere "aparelhos ativos no servidor depois de tentar de novo" 0 "$(ativos)"
  confere "app aberto no fim" sim "$(pgrep -x awikabot > /dev/null && echo sim || echo nao)"
  pkill -x awikabot 2> /dev/null
else
  falhas+=("o app nao abriu")
fi

parar_servidor
security delete-generic-password -s awikabot -a sessao > /dev/null 2>&1
security delete-generic-password -s awikabot -a rascunhos > /dev/null 2>&1
rm -rf "$HOME/Library/Application Support/com.awikabot.desktop"
defaults delete com.apple.dock autohide-delay 2> /dev/null
defaults write com.apple.dock autohide -bool false
killall Dock 2> /dev/null
anota "--- fim"
if [ "${#falhas[@]}" -gt 0 ]; then
  anota "conferencias que falharam: ${#falhas[@]}"
  for falha in "${falhas[@]}"; do anota "  - $falha"; done
  exit 1
fi
anota "todas as conferencias passaram"
