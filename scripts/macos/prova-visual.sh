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
primeiro_bot=(120 85)      # as linhas da lista de bots
terceiro_bot=(120 185)
campo=(560 -37)            # o campo de mensagem
meio_da_conversa=(610 350)
carregar_anteriores=(610 116) # no alto da conversa, rolada até o começo
descer=(884 -93)           # no canto de baixo da conversa, acima do campo
parar=(925 -37)            # à direita do campo, no lugar do "Enviar"
desparear=(119 -27)        # no pé da lateral
motores=(119 -65)          # acima do "Desparear"
tentar_desparear=(358 294) # abaixo do aviso do despareamento sem servidor; medido no macOS em 20/12 (subtítulo em duas linhas)
# A lista "Precisa de você", medida no Windows em 09/12: a entrada fica presa acima da seção
# "Ambientes", contada do pé; as linhas, de 66 pontos com 8 entre elas, começam abaixo do cabeçalho.
precisa_de_voce=(120 -228)
primeira_pendencia=(576 148)
entre_pendencias=74
# O quadro de tarefas, com as mesmas coordenadas da prova do Windows. Com um ambiente só, ele é a
# única linha da seção "Ambientes", entre a lista de bots e o rodapé da lateral.
quarto_bot=(120 235)
novo_ambiente=(169 498)      # o botão da seção; com um ambiente na lista ele sobe quatro pontos, e o clique ainda o pega
primeiro_ambiente=(60 530)   # a linha do ambiente
cabecalho_templates=(632 27) # os botões do cabeçalho do quadro
cabecalho_arquivadas=(728 27)
nova_tarefa=(920 27)
tarefa_bot_arquivo=(380 380)      # no formulário de tarefa: a terceira opção da lista de bots,
tarefa_template_revisor=(519 466) # o terceiro template,
tarefa_prioridade_alta=(421 552)  # a prioridade "Alta"
salvar_tarefa=(286 616)
parar_do_cartao=(610 185)    # o botão do primeiro cartão da coluna Rodando, com o selo de espera
cartao_rodando=(610 125)     # o título do mesmo cartão
abrir_tarefa_do_bot=(893 129) # na conversa de um bot sem mensagens, que roda uma tarefa: a linha da tarefa fica no alto
voltar_ao_quadro=(286 82)    # na tarefa aberta
arquivar_do_cartao=(899 182) # o botão do primeiro cartão da coluna Concluída
primeira_arquivada=(500 127) # a primeira linha da lista de arquivadas
cabecalho_rotinas=(547 27)   # à esquerda do "Templates", no cabeçalho do quadro
nova_rotina=(841 82)         # na tela de rotinas
primeira_rotina=(304 152)    # o título da primeira linha da lista de rotinas
ligar_primeira_rotina=(919 161) # e o "Ligar" dela, no fim da linha
rodar_rotina=(767 112)       # no formulário da rotina que existe, ao lado do estado dela; medido no Windows em 09/12
novo_template=(831 82)       # na tela de templates
template_pelo_bot=(478 401)  # no formulário de template: a terceira opção ("Pelo bot"),
nome_do_template=(350 134)   # o campo "Nome", onde Enter salva mesmo com o formulário rolado,
salvar_template=(286 500)    # e o "Salvar", abaixo da lista "Revisão" e da frase dela; medido no Windows em 05/12 e 11/12
fechar_templates=(932 82)
# A tela "Integrações Google": os dois cliques no topo (antes da rolagem) ficam 17 pontos mais
# baixos no macOS porque o texto de abertura quebra em três linhas (medido no macOS em 20/12); os
# demais ficam presos ao fim da rolagem, nas mesmas coordenadas do Windows.
google_cabecalho=(743 42)
motores_google=(741 27)
google_oauth_gmail_escrita=(831 427)
google_oauth_agenda_leitura=(759 465)
google_preparar_oauth=(365 246)
google_cancelar_oauth=(447 238)
google_bot_gmail_escrita=(831 403)
google_bot_agenda_leitura=(759 441)
google_salvar_permissoes=(355 636)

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
  "AWIKA_DADOS=$trabalho/servidor" AWIKA_MOTOR=simulado AWIKA_AVISO_PUSH=desligado
  AWIKA_GOOGLE_CLIENT_ID=cliente-google-prova-visual)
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
# Tarefas do quadro, como outro aparelho as poria no servidor: nascem no Backlog e vão para Pronta.
nova_tarefa_no_servidor() { pedir "/v1/ambientes/$1/tarefas" "{\"botId\":\"$2\",\"titulo\":\"$3\"}" "$token_de_fora" | jq -r .id; }
mover_tarefa() { pedir "/v1/tarefas/$1/mover" "{\"para\":\"$2\"}" "$token_de_fora" > /dev/null; }
arquivar_tarefa() { curl -s -X POST -H "authorization: Bearer $token_de_fora" "$endereco/v1/tarefas/$1/arquivar" > /dev/null; }
# Espera a tarefa chegar a uma coluna, como outro aparelho a veria: só o servidor diz que chegou.
esperar_coluna() {
  for _ in $(seq 1 80); do
    [ "$(consultar "/v1/tarefas/$1" | jq -r .coluna)" = "$2" ] && return 0
    sleep 0.25
  done
  anota "a tarefa $1 nao chegou a coluna $2"
  falhas+=("tarefa na coluna $2")
}
pedidos_da_tarefa() { consultar /v1/aprovacoes | jq --arg id "$1" '[.aprovacoes[] | select(.tarefaId == $id)] | length'; }
esperar_pedidos_da_tarefa() {
  for _ in $(seq 1 80); do
    [ "$(pedidos_da_tarefa "$1")" = "$2" ] && return 0
    sleep 0.25
  done
  anota "a tarefa $1 nao ficou com $2 pedido(s) pendente(s)"
  falhas+=("pedidos pendentes da tarefa")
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

  anota "--- o quadro de tarefas: o ambiente criado pelo formulario da lateral"
  capturar 30-lateral-com-a-secao-de-ambientes.png
  clicar "${novo_ambiente[@]}"
  sleep 1
  teclas "Obras do site"
  capturar 31-formulario-de-ambiente.png
  teclas "<enter>"
  sleep 2
  ambiente="$(consultar /v1/ambientes | jq -r '.ambientes[0].id')"
  confere "ambientes no servidor" 1 "$(consultar /v1/ambientes | jq '.ambientes | length')"
  confere "nome do ambiente criado pelo formulario" "Obras do site" "$(consultar /v1/ambientes | jq -r '.ambientes[0].nome')"
  capturar 32-quadro-vazio.png

  anota "--- a tarefa do formulario: titulo comprido, bot, template e prioridade escolhidos nas listas"
  titulo_longo="Revisar o contrato do servidor e do app para a tela do quadro, conferindo cada rota nova, cada limite e cada aprovação"
  clicar "${nova_tarefa[@]}"
  sleep 1
  # Na descrição, Enter quebra a linha.
  teclas "$titulo_longo" "<tab>" "Ler os esquemas em packages/core e comparar com o que o desktop envia." "<enter>" "Anotar o que divergir, sem mexer no código."
  clicar "${tarefa_bot_arquivo[@]}"
  clicar "${tarefa_template_revisor[@]}"
  clicar "${tarefa_prioridade_alta[@]}"
  capturar 33-formulario-de-tarefa.png
  clicar "${salvar_tarefa[@]}"
  sleep 2
  tarefas="$(consultar "/v1/ambientes/$ambiente/tarefas")"
  confere "tarefas do ambiente" 1 "$(echo "$tarefas" | jq '.tarefas | length')"
  confere "titulo da tarefa do formulario" "$titulo_longo" "$(echo "$tarefas" | jq -r '.tarefas[0].titulo')"
  confere "bot da tarefa do formulario" "$arquivo" "$(echo "$tarefas" | jq -r '.tarefas[0].botId')"
  confere "template da tarefa do formulario" tplrevisor000001 "$(echo "$tarefas" | jq -r '.tarefas[0].templateId')"
  confere "prioridade da tarefa do formulario" 2 "$(echo "$tarefas" | jq -r '.tarefas[0].prioridade')"
  confere "coluna da tarefa do formulario" backlog "$(echo "$tarefas" | jq -r '.tarefas[0].coluna')"
  capturar 34-quadro-com-a-tarefa-nova.png

  anota "--- outro aparelho poe tarefas para rodar, e o quadro as mostra mudando de coluna"
  # A primeira pede aprovação e é parada pelo botão do cartão: vai para Falhou.
  t4="$(nova_tarefa_no_servidor "$ambiente" "$bot" '!comando date')"
  mover_tarefa "$t4" pronta
  esperar_coluna "$t4" rodando
  esperar_pedidos_da_tarefa "$t4" 1
  sleep 1
  capturar 35-cartao-com-o-selo-de-espera-de-aprovacao.png
  clicar "${parar_do_cartao[@]}"
  esperar_coluna "$t4" falhou
  confere "desfecho da tarefa parada pelo cartao" parada "$(consultar "/v1/tarefas/$t4" | jq -r .desfecho)"
  # A segunda conclui sozinha.
  t3="$(nova_tarefa_no_servidor "$ambiente" "$bot" 'Resumir as últimas mudanças do ambiente')"
  mover_tarefa "$t3" pronta
  esperar_coluna "$t3" concluida
  # A terceira, de um bot novo, pede aprovação e fica esperando; a quarta, do mesmo bot, espera a vez em Pronta.
  relator="$(pedir /v1/bots '{"nome":"Relator"}' "$token_de_fora" | jq -r .id)"
  t2="$(nova_tarefa_no_servidor "$ambiente" "$relator" '!comando ls -la /dados')"
  mover_tarefa "$t2" pronta
  esperar_coluna "$t2" rodando
  esperar_pedidos_da_tarefa "$t2" 1
  t5="$(nova_tarefa_no_servidor "$ambiente" "$relator" 'Conferir as mensagens de erro do formulario')"
  mover_tarefa "$t5" pronta
  esperar_coluna "$t5" pronta
  sleep 1
  capturar 36-quadro-com-as-cinco-colunas.png

  anota "--- a conversa do bot que roda a tarefa leva a ela, e o teclado aprova"
  clicar "${quarto_bot[@]}"
  sleep 1.5
  capturar 37-conversa-do-bot-com-a-tarefa.png
  clicar "${abrir_tarefa_do_bot[@]}"
  sleep 1.5
  capturar 38-tarefa-aberta-com-o-pedido.png
  # Do campo ao "Aprovar" do cartão da tarefa.
  teclas "<tab>"
  sleep 0.5
  capturar 39-teclado-no-aprovar-da-tarefa.png
  teclas "<espaco>"
  esperar_coluna "$t2" concluida
  esperar_coluna "$t5" concluida # a que esperava a vez roda quando o bot fica livre
  sleep 1.5
  capturar 40-tarefa-aprovada-pelo-teclado.png
  confere "pedidos da tarefa depois do Espaco" 0 "$(pedidos_da_tarefa "$t2")"
  clicar "${voltar_ao_quadro[@]}"
  sleep 1
  capturar 41-quadro-depois-de-aprovar.png

  anota "--- arquivar pelo cartao, a lista de arquivadas e uma arquivada aberta"
  clicar "${arquivar_do_cartao[@]}"
  sleep 1.5
  pagina_arquivadas="$(consultar "/v1/ambientes/$ambiente/tarefas/arquivadas")"
  arquivadas="$(jq -r '[.tarefas[].id] | join(" ")' <<<"$pagina_arquivadas")"
  confere "tarefa arquivada pelo botao do cartao" "$t5" "$arquivadas"
  confere "primeira pagina sem mais arquivadas" false "$(jq -r .temMais <<<"$pagina_arquivadas")"
  capturar 42-quadro-depois-de-arquivar.png
  clicar "${cabecalho_arquivadas[@]}"
  sleep 1
  capturar 43-lista-de-arquivadas.png
  clicar "${primeira_arquivada[@]}"
  sleep 1.5
  capturar 44-arquivada-aberta.png
  # Esc fecha a arquivada, depois a lista.
  teclas "<esc>"
  sleep 0.5
  teclas "<esc>"
  sleep 0.5
  # Mais 50 arquivadas para ver a paginação ("Carregar mais") no pé da lista.
  for i in $(seq 1 50); do
    extra="$(nova_tarefa_no_servidor "$ambiente" "$bot" "Arquivo historico $i")"
    arquivar_tarefa "$extra"
  done
  pagina1="$(consultar "/v1/ambientes/$ambiente/tarefas/arquivadas")"
  cursor="$(jq -r '.tarefas[-1] | "\(.arquivadaEm)-\(.id)"' <<<"$pagina1")"
  pagina2="$(consultar "/v1/ambientes/$ambiente/tarefas/arquivadas?antes=$cursor")"
  confere "primeira pagina de arquivadas cheia" "50 true" "$(jq -r '"\(.tarefas | length) \(.temMais)"' <<<"$pagina1")"
  confere "segunda pagina de arquivadas com a mais antiga" "1 $t5 false" "$(jq -r '"\(.tarefas | length) \(.tarefas[0].id) \(.temMais)"' <<<"$pagina2")"
  clicar "${cabecalho_arquivadas[@]}"
  sleep 1.2
  clicar rolar "${meio_da_conversa[@]}" -45
  sleep 1
  capturar 44b-arquivadas-com-carregar-mais.png
  teclas "<esc>"
  sleep 0.5

  anota "--- templates: a lista, o formulario e os templates novos"
  clicar "${cabecalho_templates[@]}"
  sleep 1
  capturar 45-templates.png
  clicar "${novo_template[@]}"
  sleep 1
  # Nas instruções, Enter quebra a linha.
  teclas "Documentador" "<tab>" "Escreva o que mudou, em português claro." "<enter>" "Não mude nenhum arquivo de código."
  capturar 46-formulario-de-template.png
  clicar "${salvar_template[@]}"
  sleep 1.5
  confere "templates no servidor, com os tres de fabrica" 4 "$(consultar /v1/templates | jq '.templates | length')"
  confere "template criado pelo formulario" 1 "$(consultar /v1/templates | jq '[.templates[] | select(.nome == "Documentador")] | length')"
  capturar 47-template-criado.png
  clicar "${novo_template[@]}"
  sleep 1
  teclas "Revisado por bot" "<tab>" "Revise a entrega antes de concluir."
  clicar "${template_pelo_bot[@]}"
  sleep 0.8
  capturar 47c-formulario-de-template-por-bot.png
  clicar "${nome_do_template[@]}"
  teclas "<enter>"
  sleep 1.5
  confere "templates no servidor com o bot revisor" 5 "$(consultar /v1/templates | jq '.templates | length')"
  confere "template com revisao por bot no servidor" "bot $bot" "$(consultar /v1/templates | jq -r '[.templates[] | select(.nome == "Revisado por bot")][0] | "\(.revisao) \(.revisorBotId)"')"
  capturar 47d-template-por-bot-criado.png
  clicar "${fechar_templates[@]}"
  sleep 1

  anota "--- rotinas: a lista, o formulario, ligar, rodar agora e o historico"
  clicar "${cabecalho_rotinas[@]}"
  sleep 1
  capturar 58-rotinas-vazia.png
  clicar "${nova_rotina[@]}"
  sleep 1
  teclas "Conferir o site"
  capturar 59-formulario-de-rotina-com-o-aviso-do-acesso.png
  # Enter no título salva.
  teclas "<enter>"
  sleep 1.5
  confere "rotina criada pelo formulario, desligada" "Conferir o site false" "$(consultar /v1/rotinas | jq -r '.rotinas[0] | "\(.titulo) \(.ligada)"')"
  anota "fuso da rotina nova: $(consultar /v1/rotinas | jq -r '.rotinas[0].fuso')"
  clicar "${ligar_primeira_rotina[@]}"
  sleep 1.5
  confere "rotina ligada pelo botao da linha" true "$(consultar /v1/rotinas | jq -r '.rotinas[0].ligada')"
  capturar 60-rotina-ligada.png
  rotina="$(consultar /v1/rotinas | jq -r '.rotinas[0].id')"
  clicar "${primeira_rotina[@]}"
  sleep 1.5
  clicar "${rodar_rotina[@]}"
  sleep 2
  confere "rodar agora no historico da rotina" "agora criada" "$(consultar "/v1/rotinas/$rotina/execucoes" | jq -r '.execucoes[0] | "\(.origem) \(.resultado)"')"
  # A tarefa da rotina roda e termina antes dos passos seguintes.
  esperar_coluna "$(consultar "/v1/rotinas/$rotina/execucoes" | jq -r '.execucoes[0].tarefaId')" concluida
  capturar 61-rotina-aberta-depois-de-rodar.png
  clicar rolar "${meio_da_conversa[@]}" -20
  sleep 1
  capturar 62-historico-da-rotina.png
  # Esc fecha o formulário; desligada, a rotina não dispara durante a prova; Esc fecha a tela.
  teclas "<esc>"
  sleep 0.5
  clicar "${ligar_primeira_rotina[@]}"
  sleep 1.5
  confere "rotina desligada pelo botao da linha" false "$(consultar /v1/rotinas | jq -r '.rotinas[0].ligada')"
  teclas "<esc>"
  sleep 0.6
  # Uma última tarefa pede aprovação e fica esperando, para a prova do tema claro ter um cartão.
  t6="$(nova_tarefa_no_servidor "$ambiente" "$relator" '!comando date')"
  mover_tarefa "$t6" pronta
  esperar_coluna "$t6" rodando
  esperar_pedidos_da_tarefa "$t6" 1

  anota "--- a lista \"Precisa de voce\" e o clique na linha do pedido da tarefa"
  pendencias="$(consultar /v1/pendencias)"
  anota "pendencias no servidor: $(jq -r '[.pendencias[].tipo] | join(", ")' <<<"$pendencias")"
  linha_do_pedido="$(jq -r --arg t "$t6" '[.pendencias[] | .tarefaId] | index($t) // -1' <<<"$pendencias")"
  confere "o pedido da ultima tarefa na lista do servidor" aprovacao "$(jq -r --arg t "$t6" '[.pendencias[] | select(.tarefaId == $t) | .tipo][0]' <<<"$pendencias")"
  clicar "${precisa_de_voce[@]}"
  sleep 1
  capturar 47a-precisa-de-voce.png
  clicar "${primeira_pendencia[0]}" "$((primeira_pendencia[1] + linha_do_pedido * entre_pendencias))"
  sleep 1.5
  capturar 47b-pedido-aberto-pela-lista.png
  confere "pedidos da tarefa depois do clique na lista, que so leva" 1 "$(pedidos_da_tarefa "$t6")"
  teclas "<esc>"
  sleep 0.5

  anota "--- integracoes Google: previa OAuth PKCE, permissoes por bot e selo no cabecalho"
  clicar "${primeiro_bot[@]}"
  sleep 1.2
  clicar "${google_cabecalho[@]}"
  sleep 1.2
  capturar 65-integracoes-google.png
  clicar "${google_oauth_gmail_escrita[@]}"
  clicar "${google_oauth_agenda_leitura[@]}"
  clicar rolar "${meio_da_conversa[@]}" -40
  sleep 0.8
  capturar 66-google-previa-escopos.png
  clicar "${google_preparar_oauth[@]}"
  sleep 1.2
  clicar rolar "${meio_da_conversa[@]}" -40
  sleep 0.8
  capturar 67-google-oauth-pendente.png
  clicar "${google_cancelar_oauth[@]}"
  sleep 0.6
  clicar rolar "${meio_da_conversa[@]}" -40
  sleep 0.6
  clicar "${google_bot_gmail_escrita[@]}"
  clicar "${google_bot_agenda_leitura[@]}"
  clicar "${google_salvar_permissoes[@]}"
  sleep 1.2
  perm_scout="$(consultar "/v1/bots/$bot/integracoes/google")"
  perm_arquivo="$(consultar "/v1/bots/$arquivo/integracoes/google")"
  confere "permissoes Google salvas no Scout" "false true true false" "$(jq -r '[(.permissoes[] | select(.servico == "gmail") | .leitura, .escrita), (.permissoes[] | select(.servico == "calendar") | .leitura, .escrita)] | map(tostring) | join(" ")' <<<"$perm_scout")"
  confere "permissoes Google zeradas em outro bot" 0 "$(jq '[.permissoes[] | select(.leitura or .escrita)] | length' <<<"$perm_arquivo")"
  confere "servicosGoogle apenas no Scout" "gmail,calendar|null" "$(consultar /v1/bots | jq -r --arg s "$bot" --arg a "$arquivo" '((.bots[] | select(.id == $s) | (.servicosGoogle // []) | join(",")) + "|" + ((.bots[] | select(.id == $a) | .servicosGoogle) // "null" | tostring))')"
  capturar 68-google-permissoes-salvas.png
  teclas "<esc>"
  sleep 0.6
  capturar 69-cabecalho-com-servicos-google.png

  anota "--- o rascunho, na conversa do primeiro bot, que o app abre ao abrir"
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
  clicar "${motores[@]}"
  sleep 1
  clicar "${motores_google[@]}"
  sleep 1.2
  capturar 14e-integracoes-google-no-tema-claro.png
  clicar rolar "${meio_da_conversa[@]}" -40
  sleep 0.8
  capturar 14f-permissoes-google-no-tema-claro.png
  teclas "<esc>"
  sleep 0.5

  anota "--- o quadro no tema claro: as colunas, a tarefa com o pedido, os templates e o formulario"
  clicar "${primeiro_ambiente[@]}"
  sleep 1.5
  capturar 48-quadro-no-tema-claro.png
  clicar "${cartao_rodando[@]}"
  sleep 1.5
  capturar 49-tarefa-no-tema-claro.png
  # Do campo ao "Aprovar" do cartão da tarefa.
  teclas "<tab>"
  sleep 0.5
  capturar 50-teclado-no-aprovar-no-tema-claro.png
  teclas "<esc>"
  sleep 0.6
  clicar "${cabecalho_templates[@]}"
  sleep 1
  capturar 51-templates-no-tema-claro.png
  teclas "<esc>"
  sleep 0.6
  clicar "${cabecalho_rotinas[@]}"
  sleep 1
  capturar 63-rotinas-no-tema-claro.png
  teclas "<esc>"
  sleep 0.6
  clicar "${nova_tarefa[@]}"
  sleep 1
  capturar 52-formulario-de-tarefa-no-tema-claro.png
  teclas "<esc>"
  sleep 0.5
  confere "pedidos pendentes da ultima tarefa, que a prova nao decidiu" 1 "$(pedidos_da_tarefa "$t6")"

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
