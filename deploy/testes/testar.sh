#!/bin/sh
# Testa deploy/backup.sh, deploy/restaurar.sh e deploy/backup-diario.sh com um `docker` e um `age`
# de mentira, um defeito por vez.
#
#   sh deploy/testes/testar.sh
#
# Não usa Docker, chave nem volume de verdade: tudo acontece numa pasta temporária criada aqui e
# apagada no fim. Sai com 0 quando todos os casos passam. AWIKA_DEPLOY aponta outra pasta com os
# scripts, para rodar os mesmos casos contra uma versão anterior deles.
set -eu

aqui=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
scripts=${AWIKA_DEPLOY:-$aqui/..}

raiz=$(mktemp -d)
trap 'rm -rf "$raiz"' EXIT
mkdir "$raiz/bin" "$raiz/relogio-parado"
cp "$aqui/docker-de-mentira.sh" "$raiz/bin/docker"
chmod +x "$raiz/bin/docker"
# Um relógio que não anda, para duas execuções caírem no mesmo segundo.
printf '#!/bin/sh\necho 20260101T000000Z\n' >"$raiz/relogio-parado/date"
chmod +x "$raiz/relogio-parado/date"
PATH="$raiz/bin:$PATH"
export PATH
# Os scripts recebem um arquivo de compose qualquer: o docker de mentira não o lê.
export COMPOSE_FILE="$raiz/compose-de-mentira.yaml"

casos=0
falhas=0
conferir() {
  casos=$((casos + 1))
  if [ "$2" = sim ]; then
    echo "ok      $1"
  else
    falhas=$((falhas + 1))
    echo "FALHOU  $1"
    sed 's/^/        | /' "$raiz/saida"
  fi
}
se() {
  if "$@" >/dev/null 2>&1; then echo sim; else echo nao; fi
}
nao() {
  ! "$@"
}
# sim quando todas as condições recebidas são "sim".
todas() {
  for condicao in "$@"; do
    [ "$condicao" = sim ] || { echo nao; return; }
  done
  echo sim
}

volume=0
usar_volume() {
  FALSO_DADOS=$dados
  FALSO_REGISTRO="$raiz/registro-$volume"
  : >"$FALSO_REGISTRO"
  export FALSO_DADOS FALSO_REGISTRO
}
# Um volume com um bot e uma conversa do Claude Code; sem conversa do Codex, que é a pasta ausente.
novo_volume() {
  volume=$((volume + 1))
  dados="$raiz/dados-$volume"
  destino="$raiz/destino-$volume"
  mkdir -p "$dados/trabalho/bot1" "$dados/claude/projects/p1" "$destino"
  echo "arquivo do bot $volume" >"$dados/trabalho/bot1/notas.txt"
  echo "conversa do bot" >"$dados/claude/projects/p1/conversa.jsonl"
  usar_volume
}
fazer_backup() {
  estado=0
  FALSO_FALHA=$1 sh "$scripts/backup.sh" "$destino" </dev/null >"$raiz/saida" 2>&1 || estado=$?
}
vazio() {
  [ -z "$(ls -A "$1")" ]
}
sem_copia_no_volume() {
  [ ! -d "$dados/backup" ] || vazio "$dados/backup"
}
# A pasta tem um arquivo de backup e o .sha256 dele, e mais nada; e os dois conferem.
um_backup_bom_em() {
  [ "$(ls -A "$1" | wc -l)" -eq 2 ] && (cd "$1" && sha256sum -c ./*.sha256 >/dev/null 2>&1)
}

echo "== backup.sh"

novo_volume
fazer_backup ''
tar_bom=$(ls "$destino"/*.tar 2>/dev/null | head -n 1)
conferir "sem defeito: sai com 0 e grava o arquivo e o .sha256, que confere" "$(todas "$(se [ "$estado" -eq 0 ])" "$(se um_backup_bom_em "$destino")")"
tar -tf "$tar_bom" >"$raiz/lista" 2>/dev/null || true
conferir "sem defeito: o arquivo traz o banco, o bot e a conversa" \
  "$(todas "$(se grep -qxF awikabot.db "$raiz/lista")" "$(se grep -qxF trabalho/bot1/notas.txt "$raiz/lista")" "$(se grep -qxF claude/projects/p1/conversa.jsonl "$raiz/lista")")"
conferir "sem defeito: o banco de dentro do arquivo é a cópia do servidor" "$(se [ "$(tar -xOf "$tar_bom" awikabot.db)" = "banco de mentira" ])"
conferir "sem defeito: a cópia do banco não fica no volume" "$(se sem_copia_no_volume)"
mkdir "$raiz/bom"
cp "$tar_bom" "$tar_bom.sha256" "$raiz/bom/"
tar_bom="$raiz/bom/$(basename "$tar_bom")"

# Fora do banco, o volume guarda as chaves de API (acessos/) e o login de cada motor. Nada disso
# entra no arquivo, nem pelo nome nem pelos bytes. A conversa do Codex, vizinha do login dele, entra:
# é ela que mostra que o backup leu o volume de verdade.
novo_volume
mkdir -p "$dados/acessos/codex" "$dados/codex/sessions/2026"
echo "chave-de-api-de-mentira" >"$dados/acessos/chave-claude-code"
echo "login-por-chave-de-mentira" >"$dados/acessos/codex/auth.json"
echo "login-de-mentira-do-claude-code" >"$dados/claude/.credentials.json"
echo "login-de-mentira-do-codex" >"$dados/codex/auth.json"
echo "conversa do codex" >"$dados/codex/sessions/2026/conversa.jsonl"
fazer_backup ''
tar_do_volume_com_segredos=$(ls "$destino"/*.tar 2>/dev/null | head -n 1)
tar -tf "$tar_do_volume_com_segredos" >"$raiz/lista" 2>/dev/null || true
backup_do_volume_com_segredos=$(todas "$(se [ "$estado" -eq 0 ])" "$(se um_backup_bom_em "$destino")" "$(se grep -qxF codex/sessions/2026/conversa.jsonl "$raiz/lista")")
conferir "volume com chaves de API em acessos/: o backup sai sem nenhuma entrada de acessos/ e sem os bytes das chaves" \
  "$(todas "$backup_do_volume_com_segredos" "$(se nao grep -q '^acessos' "$raiz/lista")" \
    "$(se nao grep -qaF -e chave-de-api-de-mentira -e login-por-chave-de-mentira "$tar_do_volume_com_segredos")")"
conferir "volume com o login dos motores: o backup sai sem claude/.credentials.json, sem codex/auth.json e sem os bytes deles" \
  "$(todas "$backup_do_volume_com_segredos" "$(se nao grep -qF -e .credentials.json -e auth.json "$raiz/lista")" \
    "$(se nao grep -qaF -e login-de-mentira-do-claude-code -e login-de-mentira-do-codex "$tar_do_volume_com_segredos")")"

novo_volume
fazer_backup arquivo-mudou
conferir "arquivo de bot muda durante a leitura: grava o backup e avisa" \
  "$(todas "$(se [ "$estado" -eq 0 ])" "$(se um_backup_bom_em "$destino")" "$(se grep -q '^aviso:' "$raiz/saida")")"

# Cada defeito, com o trecho da mensagem que mostra qual conferência o pegou.
while IFS='|' read -r defeito mensagem; do
  novo_volume
  fazer_backup "$defeito"
  conferir "$defeito: sai com erro, sem arquivo nem .sha256 no destino e sem cópia no volume" \
    "$(todas "$(se [ "$estado" -ne 0 ])" "$(se vazio "$destino")" "$(se sem_copia_no_volume)")"
  conferir "$defeito: diz \"$mensagem\" e que nenhum backup foi gravado" \
    "$(todas "$(se grep -qF "$mensagem" "$raiz/saida")" "$(se grep -qF 'nenhum backup foi gravado' "$raiz/saida")")"
done <<'DEFEITOS'
copia-do-banco|o servidor não copiou o banco
sem-sha256|o servidor não informou o sha256 da cópia do banco
consulta|a consulta às pastas do volume falhou
consulta-pela-metade|a consulta às pastas do volume voltou incompleta
empacotador-nao-roda|o empacotamento não chegou ao fim
tar-falha|o tar falhou com código 2
fluxo-cortado|o arquivo gerado não
sem-banco|o arquivo gerado não traz awikabot.db
banco-trocado|o banco de dentro do arquivo não é a cópia que o servidor conferiu
sem-pasta-esperada|o arquivo gerado não traz trabalho
DEFEITOS

echo "== backup.sh, duas execuções no mesmo segundo"

# A primeira execução fica parada no empacotamento, já com a cópia do banco no volume, enquanto a
# segunda roda inteira. Depois a primeira é solta.
duas_execucoes() {
  destino_da_primeira=$1
  destino_da_segunda=$2
  libera="$raiz/libera-$volume"
  (
    estado=0
    PATH="$raiz/relogio-parado:$PATH" FALSO_PAUSA=$libera FALSO_FALHA='' sh "$scripts/backup.sh" "$destino_da_primeira" </dev/null >"$raiz/saida-da-primeira" 2>&1 || estado=$?
    echo "$estado" >"$raiz/estado-da-primeira"
  ) &
  voltas=0
  while ! grep -q '^exec empacotar$' "$FALSO_REGISTRO" && [ "$voltas" -lt 200 ]; do
    sleep 0.1
    voltas=$((voltas + 1))
  done
  estado_da_segunda=0
  PATH="$raiz/relogio-parado:$PATH" FALSO_FALHA='' sh "$scripts/backup.sh" "$destino_da_segunda" </dev/null >"$raiz/saida-da-segunda" 2>&1 || estado_da_segunda=$?
  : >"$libera"
  wait
  estado_da_primeira=$(cat "$raiz/estado-da-primeira")
  cat "$raiz/saida-da-primeira" "$raiz/saida-da-segunda" >"$raiz/saida"
}

novo_volume
mkdir "$destino-b"
duas_execucoes "$destino" "$destino-b"
conferir "destinos diferentes: as duas gravam o backup, cada uma com a sua cópia do banco" \
  "$(todas "$(se [ "$estado_da_primeira" -eq 0 ])" "$(se [ "$estado_da_segunda" -eq 0 ])" "$(se um_backup_bom_em "$destino")" "$(se um_backup_bom_em "$destino-b")")"
conferir "destinos diferentes: nenhuma cópia do banco fica no volume" "$(se sem_copia_no_volume)"

novo_volume
duas_execucoes "$destino" "$destino"
conferir "mesmo destino: a que termina primeiro grava o backup, e a outra para sem trocar nem apagar o dela" \
  "$(todas "$(se [ "$estado_da_segunda" -eq 0 ])" "$(se [ "$estado_da_primeira" -ne 0 ])" "$(se um_backup_bom_em "$destino")" "$(se grep -qF 'já existe um backup com este nome' "$raiz/saida-da-primeira")")"
conferir "mesmo destino: nenhuma cópia do banco fica no volume" "$(se sem_copia_no_volume)"

echo "== restaurar.sh"

# Um volume novo, sem dados, para receber um backup.
novo_destino_de_restauracao() {
  volume=$((volume + 1))
  dados="$raiz/dados-$volume"
  mkdir -p "$dados"
  usar_volume
}
restaurar() {
  estado=0
  FALSO_FALHA=$1 sh "$scripts/restaurar.sh" "${2:-$tar_bom}" </dev/null >"$raiz/saida" 2>&1 || estado=$?
}
linha_de() {
  grep -n "^$1\$" "$FALSO_REGISTRO" | head -n 1 | cut -d: -f1
}
# A ordem que protege o volume: extrair à parte, conferir o banco, revogar e desligar as rotinas
# ainda à parte, e só então pôr no lugar.
na_ordem() {
  [ "$(linha_de 'run extrair')" -lt "$(linha_de 'run conferir-banco')" ] \
    && [ "$(linha_de 'run conferir-banco')" -lt "$(linha_de 'run revogar-todos em=pasta-a-parte banco=sim')" ] \
    && [ "$(linha_de 'run revogar-todos em=pasta-a-parte banco=sim')" -lt "$(linha_de 'run desligar-rotinas em=pasta-a-parte banco=sim')" ] \
    && [ "$(linha_de 'run desligar-rotinas em=pasta-a-parte banco=sim')" -lt "$(linha_de 'run promover')" ]
}
restaurado() {
  [ "$(cat "$dados/awikabot.db")" = "banco de mentira" ] && [ -f "$dados/trabalho/bot1/notas.txt" ] && [ -f "$dados/claude/projects/p1/conversa.jsonl" ]
}
sem_pasta_a_parte() {
  [ -z "$(ls -A "$dados" | grep '^\.restaurando-' || true)" ]
}
# Nada do backup chegou ao lugar, e a pasta à parte não ficou.
volume_como_estava() {
  [ ! -e "$dados/awikabot.db" ] && [ ! -e "$dados/trabalho/bot1/notas.txt" ] && [ ! -e "$dados/claude/projects/p1" ] && sem_pasta_a_parte
}
volume_nao_foi_aberto() {
  nao grep -q '^run' "$FALSO_REGISTRO"
}

novo_destino_de_restauracao
restaurar ''
conferir "sem defeito: sai com 0, o volume recebe o banco, o bot e a conversa, e a pasta à parte e a trava não ficam" \
  "$(todas "$(se [ "$estado" -eq 0 ])" "$(se restaurado)" "$(se sem_pasta_a_parte)" "$(se [ ! -e "$dados/.trava-de-mentira" ])")"
conferir "sem defeito: extrai à parte, confere o banco, revoga os aparelhos e só então põe no lugar, e diz isso" \
  "$(todas "$(se na_ordem)" "$(se grep -q 'foram revogados' "$raiz/saida")")"

# O volume já tem o login do motor, que não vem no backup e tem de ficar.
novo_destino_de_restauracao
mkdir -p "$dados/claude"
echo "login do motor" >"$dados/claude/.credentials.json"
restaurar extracao-interrompida
conferir "a extração falha no meio: sai com erro, nada chega ao lugar e o login do motor fica" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se volume_como_estava)" "$(se [ "$(cat "$dados/claude/.credentials.json")" = "login do motor" ])")"
restaurar ''
conferir "depois da extração que falhou, a mesma restauração passa no mesmo volume" \
  "$(todas "$(se [ "$estado" -eq 0 ])" "$(se restaurado)" "$(se [ "$(cat "$dados/claude/.credentials.json")" = "login do motor" ])")"

novo_destino_de_restauracao
restaurar banco-corrompido
conferir "o banco extraído não passa na conferência: sai com erro e nada chega ao lugar" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se volume_como_estava)" "$(se nao grep -q '^run promover$' "$FALSO_REGISTRO")")"

novo_destino_de_restauracao
restaurar revogar
conferir "a revogação falha: sai com erro, o banco não chega ao lugar e não diz \"Restaurado\"" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se volume_como_estava)" "$(se grep -q 'revogar os aparelhos' "$raiz/saida")" "$(se nao grep -q '^Restaurado' "$raiz/saida")")"

novo_destino_de_restauracao
restaurar desligar-rotinas
conferir "desligar as rotinas falha: sai com erro, o banco não chega ao lugar e não diz \"Restaurado\"" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se volume_como_estava)" "$(se grep -q 'desligar as rotinas' "$raiz/saida")" "$(se nao grep -q '^Restaurado' "$raiz/saida")")"

novo_destino_de_restauracao
restaurar promocao-em-conflito
conferir "um item aparece no volume na hora da troca: desfaz o que já tinha ido e não põe o banco" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se [ ! -e "$dados/awikabot.db" ])" "$(se [ ! -e "$dados/claude/projects/p1" ])" "$(se [ "$(cat "$dados/trabalho/bot1")" = "de outra origem" ])" "$(se sem_pasta_a_parte)")"

# Um segundo backup, de outro volume, com outro conteúdo.
novo_volume
fazer_backup ''
outro_tar=$(ls "$destino"/*.tar | head -n 1)

mkdir "$raiz/trocado"
cp "$tar_bom" "$tar_bom.sha256" "$raiz/trocado/"
cp "$outro_tar" "$raiz/trocado/escolhido.tar"
cp "$tar_bom.sha256" "$raiz/trocado/escolhido.tar.sha256"
novo_destino_de_restauracao
restaurar '' "$raiz/trocado/escolhido.tar"
conferir ".sha256 que confere outro arquivo da mesma pasta: recusa antes de abrir o volume" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se grep -q 'não confere com o .sha256' "$raiz/saida")" "$(se volume_nao_foi_aberto)" "$(se vazio "$dados")")"

mkdir "$raiz/renomeado"
cp "$tar_bom" "$raiz/renomeado/outro-nome.tar"
cp "$tar_bom.sha256" "$raiz/renomeado/outro-nome.tar.sha256"
novo_destino_de_restauracao
restaurar '' "$raiz/renomeado/outro-nome.tar"
conferir "backup renomeado junto com o .sha256: confere pelos bytes e restaura" "$(todas "$(se [ "$estado" -eq 0 ])" "$(se restaurado)")"

mkdir "$raiz/duas-linhas"
cp "$tar_bom" "$raiz/duas-linhas/a.tar"
cat "$tar_bom.sha256" "$tar_bom.sha256" >"$raiz/duas-linhas/a.tar.sha256"
novo_destino_de_restauracao
restaurar '' "$raiz/duas-linhas/a.tar"
conferir ".sha256 com mais de uma linha: recusa antes de abrir o volume" "$(todas "$(se [ "$estado" -ne 0 ])" "$(se volume_nao_foi_aberto)")"

mkdir "$raiz/cortado"
head -c 1300 "$tar_bom" >"$raiz/cortado/no-meio.tar"
head -c 2048 "$tar_bom" >"$raiz/cortado/no-limite.tar"
for cortado in no-meio no-limite; do
  novo_destino_de_restauracao
  restaurar '' "$raiz/cortado/$cortado.tar"
  conferir "arquivo cortado ($cortado de um membro): recusa na listagem, antes de abrir o volume" \
    "$(todas "$(se [ "$estado" -ne 0 ])" "$(se volume_nao_foi_aberto)" "$(se vazio "$dados")")"
done

# Um arquivo com o que o backup.sh nunca põe nele: as chaves de API e o login de um motor. Primeiro
# o mesmo conteúdo do backup bom, empacotado de novo aqui, que tem de restaurar: é o que mostra que a
# recusa dos seguintes vem da entrada a mais, e não do jeito de empacotar.
mkdir -p "$raiz/intruso/conteudo" "$raiz/intruso/arquivos"
tar -C "$raiz/intruso/conteudo" -xf "$tar_bom"
tar -C "$raiz/intruso/conteudo" -cf "$raiz/intruso/arquivos/so-o-do-backup.tar" awikabot.db trabalho claude/projects
novo_destino_de_restauracao
restaurar '' "$raiz/intruso/arquivos/so-o-do-backup.tar"
conferir "arquivo empacotado de novo, só com o que o backup traz: restaura" "$(todas "$(se [ "$estado" -eq 0 ])" "$(se restaurado)")"

mkdir -p "$raiz/intruso/conteudo/acessos/codex" "$raiz/intruso/conteudo/codex"
echo "chave-de-api-de-mentira" >"$raiz/intruso/conteudo/acessos/chave-claude-code"
echo "login-por-chave-de-mentira" >"$raiz/intruso/conteudo/acessos/codex/auth.json"
echo "login-de-mentira-do-claude-code" >"$raiz/intruso/conteudo/claude/.credentials.json"
echo "login-de-mentira-do-codex" >"$raiz/intruso/conteudo/codex/auth.json"
while IFS='|' read -r intruso o_que; do
  tar -C "$raiz/intruso/conteudo" -cf "$raiz/intruso/arquivos/com-intruso.tar" awikabot.db trabalho claude/projects "$intruso"
  novo_destino_de_restauracao
  restaurar '' "$raiz/intruso/arquivos/com-intruso.tar"
  conferir "arquivo que traz $o_que ($intruso): recusa inteiro, antes de abrir o volume, e nada chega a ele" \
    "$(todas "$(se [ "$estado" -ne 0 ])" "$(se grep -qF 'entradas que um backup do awikabot não tem' "$raiz/saida")" "$(se volume_nao_foi_aberto)" "$(se vazio "$dados")")"
done <<'INTRUSOS'
acessos|as chaves de API
acessos/chave-claude-code|uma chave de API
acessos/codex/auth.json|o login do Codex pela chave
claude/.credentials.json|o login do Claude Code
codex/auth.json|o login do Codex
INTRUSOS

# As chaves de API que já estão no volume não vêm no backup e têm de ficar como estavam.
novo_destino_de_restauracao
mkdir -p "$dados/acessos"
echo "chave que já estava no volume" >"$dados/acessos/chave-claude-code"
restaurar ''
conferir "o volume já tem chaves de API em acessos/: a restauração passa e não mexe nelas" \
  "$(todas "$(se [ "$estado" -eq 0 ])" "$(se restaurado)" "$(se [ "$(cat "$dados/acessos/chave-claude-code")" = "chave que já estava no volume" ])")"

novo_destino_de_restauracao
FALSO_NO_AR=1
export FALSO_NO_AR
restaurar ''
unset FALSO_NO_AR
conferir "servidor no ar: recusa sem tocar no volume" "$(todas "$(se [ "$estado" -ne 0 ])" "$(se vazio "$dados")")"

novo_destino_de_restauracao
echo "banco que já estava lá" >"$dados/awikabot.db"
restaurar ''
conferir "volume com dados: recusa, não troca o banco, não extrai nem revoga nada" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se [ "$(cat "$dados/awikabot.db")" = "banco que já estava lá" ])" "$(se nao grep -q 'revogar-todos\|desligar-rotinas\|run extrair\|run tar' "$FALSO_REGISTRO")" "$(se sem_pasta_a_parte)")"

novo_destino_de_restauracao
restaurar trava
conferir "a trava do volume não pode ser tomada: recusa sem conferir o volume, extrair nem pôr nada no lugar" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se grep -qF 'não foi possível travar o volume' "$raiz/saida")" "$(se nao grep -q '^run conferir-volume$\|^run extrair$\|^run promover$' "$FALSO_REGISTRO")" "$(se vazio "$dados")")"

echo "== restaurar.sh, duas execuções no mesmo volume"

esperar_a_extracao() {
  voltas=0
  while ! grep -q '^run extrair$' "$FALSO_REGISTRO" && [ "$voltas" -lt 200 ]; do
    sleep 0.1
    voltas=$((voltas + 1))
  done
}

# A primeira fica parada na extração, já com o volume conferido como livre, enquanto a segunda tenta
# pôr outro backup no mesmo volume. Sem a trava, as duas passam pela conferência e cada item vai para
# o lugar vindo de uma cópia. Depois a primeira é solta.
novo_destino_de_restauracao
libera="$raiz/libera-restauracao-$volume"
(
  estado=0
  FALSO_PAUSA=$libera FALSO_FALHA='' sh "$scripts/restaurar.sh" "$tar_bom" </dev/null >"$raiz/saida-da-primeira" 2>&1 || estado=$?
  echo "$estado" >"$raiz/estado-da-primeira"
) &
esperar_a_extracao
estado_da_segunda=0
FALSO_FALHA='' sh "$scripts/restaurar.sh" "$outro_tar" </dev/null >"$raiz/saida-da-segunda" 2>&1 || estado_da_segunda=$?
: >"$libera"
wait
estado_da_primeira=$(cat "$raiz/estado-da-primeira")
cat "$raiz/saida-da-primeira" "$raiz/saida-da-segunda" >"$raiz/saida"
conferir "a segunda restauração no mesmo volume é recusada enquanto a primeira roda, sem extrair nem pôr nada no lugar" \
  "$(todas "$(se [ "$estado_da_segunda" -ne 0 ])" "$(se grep -qF 'outra restauração está rodando neste volume' "$raiz/saida-da-segunda")" "$(se [ "$(grep -c '^run extrair$' "$FALSO_REGISTRO")" -eq 1 ])" "$(se [ "$(grep -c '^run promover$' "$FALSO_REGISTRO")" -eq 1 ])")"
conferir "a primeira termina, tudo o que está no volume vem do backup dela, e a trava se solta" \
  "$(todas "$(se [ "$estado_da_primeira" -eq 0 ])" "$(se restaurado)" "$(se [ "$(cat "$dados/trabalho/bot1/notas.txt")" = "arquivo do bot 1" ])" "$(se sem_pasta_a_parte)" "$(se [ ! -e "$dados/.trava-de-mentira" ])")"

# Morta à força no meio, a restauração não roda o próprio encerramento; a trava se solta assim mesmo,
# porque a entrada do contêiner que a segura se fecha com ela.
novo_destino_de_restauracao
libera="$raiz/libera-restauracao-$volume"
FALSO_PAUSA=$libera FALSO_FALHA='' sh "$scripts/restaurar.sh" "$tar_bom" </dev/null >"$raiz/saida-da-morta" 2>&1 &
morta=$!
esperar_a_extracao
kill -9 "$morta" 2>/dev/null || true
wait "$morta" 2>/dev/null || true
voltas=0
while [ -e "$dados/.trava-de-mentira" ] && [ "$voltas" -lt 100 ]; do
  sleep 0.1
  voltas=$((voltas + 1))
done
trava_solta=$(se [ ! -e "$dados/.trava-de-mentira" ])
# A extração da execução morta termina sozinha, na pasta à parte dela, que fica como sobra.
: >"$libera"
sobra_extraida() {
  [ -n "$(ls "$dados"/.restaurando-*/trabalho/bot1/notas.txt 2>/dev/null)" ] && [ -n "$(ls "$dados"/.restaurando-*/claude/projects/p1/conversa.jsonl 2>/dev/null)" ]
}
voltas=0
while ! sobra_extraida && [ "$voltas" -lt 100 ]; do
  sleep 0.1
  voltas=$((voltas + 1))
done
restaurar ''
conferir "uma restauração morta à força solta a trava, e a seguinte passa no mesmo volume e avisa da sobra" \
  "$(todas "$trava_solta" "$(se [ "$estado" -eq 0 ])" "$(se restaurado)" "$(se grep -qF 'sobra de uma restauração interrompida' "$raiz/saida")")"

echo "== backup-diario.sh"

cp "$aqui/age-de-mentira.sh" "$raiz/bin/age"
chmod +x "$raiz/bin/age"
printf '# chaves públicas de mentira\nage1primeirachavedementira\nage1segundachavedementira\n' >"$raiz/destinatarios.txt"
printf 'AWIKA_TAG=teste\n' >"$raiz/uma.env"
printf 'AWIKA_TAG=teste\n' >"$raiz/outra.env"

diario() {
  estado=0
  set -- "$backups" "${destinatarios:-$raiz/destinatarios.txt}" "$@"
  [ -z "${batimento:-}" ] || set -- --batimento "$batimento" "$@"
  sh "$scripts/backup-diario.sh" "$@" </dev/null >"$raiz/saida" 2>&1 || estado=$?
}
# O batimento tem uma linha só, com um momento (segundos desde 1970) entre os dois dados.
batimento_entre() {
  [ "$(wc -l <"$batimento")" -eq 1 ] || return 1
  sinal=$(cat "$batimento")
  case $sinal in '' | *[!0-9]*) return 1 ;; esac
  [ "$sinal" -ge "$1" ] && [ "$sinal" -le "$2" ]
}
# O dia mais novo da pasta de uma instância está completo: o tar e o cifrado, cada um com o
# .sha256 que confere; o cifrado com o cabeçalho do age, as duas chaves e o tar dentro.
dia_completo_em() {
  cifrado=$(ls "$1"/*.tar.age 2>/dev/null | sort | tail -n 1)
  [ -n "$cifrado" ] || return 1
  tar_do_dia=${cifrado%.age}
  (cd "$1" && sha256sum -c "$(basename "$tar_do_dia").sha256" >/dev/null 2>&1 && sha256sum -c "$(basename "$cifrado").sha256" >/dev/null 2>&1) &&
    [ "$(head -n 1 "$cifrado")" = "age-encryption.org/v1" ] && [ "$(grep -c '^-> X25519 ' "$cifrado")" -eq 2 ] &&
    tail -c "$(wc -c <"$tar_do_dia")" "$cifrado" | cmp -s - "$tar_do_dia"
}
# Nenhuma marca de execução nem cifrado pela metade ficou para trás.
sem_sobra_em() {
  [ ! -e "$1/.rodando" ] && ! ls -A "$1"/* 2>/dev/null | grep -q '\.parcial$'
}
sem_cifrado_em() {
  [ -z "$(ls "$1"/*.age 2>/dev/null)" ]
}

novo_volume
backups="$raiz/backups-1"
diario "uma=$raiz/uma.env" "outra=$raiz/outra.env"
conferir "sem defeito, duas instâncias: sai com 0, e cada uma tem o dia completo, cifrado e conferido" \
  "$(todas "$(se [ "$estado" -eq 0 ])" "$(se dia_completo_em "$backups/uma")" "$(se dia_completo_em "$backups/outra")" "$(se sem_sobra_em "$backups")")"
conferir "sem defeito: cada instância vai ao projeto do Compose dela, com o arquivo de ambiente dela" \
  "$(todas "$(se grep -qxF "projeto awikabot-uma ambiente $raiz/uma.env" "$FALSO_REGISTRO")" "$(se grep -qxF "projeto awikabot-outra ambiente $raiz/outra.env" "$FALSO_REGISTRO")")"

novo_volume
backups="$raiz/backups-batimento"
batimento="$raiz/batimentos/awikabot-backup"
comeco=$(date +%s)
diario "uma=$raiz/uma.env" "outra=$raiz/outra.env"
fim=$(date +%s)
conferir "com --batimento e sem falha: grava no arquivo o momento do fim, sem deixar o provisório" \
  "$(todas "$(se [ "$estado" -eq 0 ])" "$(se dia_completo_em "$backups/outra")" "$(se batimento_entre "$comeco" "$fim")" "$(se [ ! -e "$batimento.parcial" ])")"
# Cada caso numa pasta de backups própria: o nome do backup tem o segundo, e dois backups da mesma
# instância no mesmo segundo colidem, o que numa máquina rápida falharia o caso pelo motivo errado.
echo 1000 >"$batimento"
novo_volume
backups="$raiz/backups-batimento-falha"
FALSO_FALHA=copia-do-banco
export FALSO_FALHA
diario "uma=$raiz/uma.env"
unset FALSO_FALHA
conferir "com --batimento e uma instância com falha: sai com erro e não toca no batimento" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se batimento_entre 1000 1000)" "$(se [ ! -e "$batimento.parcial" ])")"
novo_volume
backups="$raiz/backups-batimento-parcial"
diario "outra=$raiz/nao-existe.env" "uma=$raiz/uma.env"
conferir "com --batimento, uma instância falha e a outra não: a outra sai completa, e o batimento continua o de antes" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se dia_completo_em "$backups/uma")" "$(se batimento_entre 1000 1000)")"
novo_volume
backups="$raiz/backups-batimento-sem-arquivo"
echo "um arquivo comum" >"$raiz/arquivo-comum"
batimento="$raiz/arquivo-comum/awikabot-backup"
diario "uma=$raiz/uma.env"
conferir "batimento que não dá para gravar: sai com erro, mas o backup do dia fica completo" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se grep -qF 'não deu para gravar o batimento' "$raiz/saida")" "$(se dia_completo_em "$backups/uma")")"
batimento=
estado=0
sh "$scripts/backup-diario.sh" --batimento </dev/null >"$raiz/saida" 2>&1 || estado=$?
conferir "--batimento sem o arquivo: mostra o uso e não faz nada" "$(se [ "$estado" -eq 64 ])"

for defeito in falha cabecalho menos-chaves; do
  novo_volume
  backups="$raiz/backups-$defeito"
  FALSO_AGE=$defeito
  export FALSO_AGE
  diario "uma=$raiz/uma.env"
  unset FALSO_AGE
  conferir "age com defeito ($defeito): sai com erro, guarda o tar conferido e não deixa cifrado nem sobra" \
    "$(todas "$(se [ "$estado" -ne 0 ])" "$(se sem_cifrado_em "$backups/uma")" "$(se um_backup_bom_em "$backups/uma")" "$(se sem_sobra_em "$backups")")"
done

novo_volume
backups="$raiz/backups-backup-falha"
FALSO_FALHA=copia-do-banco
export FALSO_FALHA
diario "uma=$raiz/uma.env"
unset FALSO_FALHA
conferir "o backup.sh falha: sai com erro e não cifra nada" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se vazio "$backups/uma")" "$(se grep -qF 'nada foi cifrado' "$raiz/saida")" "$(se sem_sobra_em "$backups")")"

novo_volume
backups="$raiz/backups-uma-falha"
diario "outra=$raiz/nao-existe.env" "../fora=$raiz/uma.env" "uma=$raiz/uma.env"
conferir "instância sem arquivo de ambiente ou com nome inválido: as outras seguem, e a saída diz que houve falha" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se dia_completo_em "$backups/uma")" "$(se [ ! -e "$backups/outra" ])" "$(se [ ! -e "$raiz/fora" ])" "$(se grep -qF '2 instância(s) com falha' "$raiz/saida")")"

# Quinze dias guardados de antes: com o de hoje são dezesseis, e os dois mais antigos saem inteiros.
novo_volume
backups="$raiz/backups-rodar"
mkdir -p "$backups/uma"
for dia in 01 02 03 04 05 06 07 08 09 10 11 12 13 14 15; do
  for sufixo in tar tar.sha256 tar.age tar.age.sha256; do
    echo "dia $dia" >"$backups/uma/awikabot-202501${dia}T000000Z.$sufixo"
  done
done
diario "uma=$raiz/uma.env"
conferir "ficam os 14 dias mais recentes, e os mais antigos saem com tudo o que tinham" \
  "$(todas "$(se [ "$estado" -eq 0 ])" "$(se [ "$(ls "$backups/uma" | grep -c '\.tar$')" -eq 14 ])" "$(se [ "$(ls "$backups/uma" | grep -c '\.tar\.age$')" -eq 14 ])" \
    "$(se [ -z "$(ls "$backups/uma" | grep -e '20250101' -e '20250102')" ])" "$(se [ -e "$backups/uma/awikabot-20250103T000000Z.tar.age" ])" "$(se dia_completo_em "$backups/uma")")"

novo_volume
backups="$raiz/backups-marca"
mkdir -p "$backups/.rodando"
echo $$ >"$backups/.rodando/pid"
diario "uma=$raiz/uma.env"
conferir "outra execução rodando: para sem fazer backup e sem tirar a marca dela" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se grep -qF 'outro backup diário está rodando' "$raiz/saida")" "$(se [ ! -e "$backups/uma" ])" "$(se [ -e "$backups/.rodando/pid" ])")"
sh -c 'exit 0' &
morto=$!
wait "$morto" || true
echo "$morto" >"$backups/.rodando/pid"
diario "uma=$raiz/uma.env"
conferir "marca de uma execução que morreu: é tomada, o backup sai e a marca vai embora no fim" \
  "$(todas "$(se [ "$estado" -eq 0 ])" "$(se dia_completo_em "$backups/uma")" "$(se sem_sobra_em "$backups")")"

novo_volume
backups="$raiz/backups-sem-chaves"
printf '# nenhuma chave aqui\n' >"$raiz/sem-chaves.txt"
destinatarios="$raiz/sem-chaves.txt"
diario "uma=$raiz/uma.env"
unset destinatarios
conferir "arquivo de chaves públicas sem chave do age: para antes de fazer qualquer backup" \
  "$(todas "$(se [ "$estado" -ne 0 ])" "$(se [ ! -e "$backups" ])" "$(se nao grep -q '^exec' "$FALSO_REGISTRO")")"

echo
if [ "$falhas" -eq 0 ]; then
  echo "Passaram os $casos casos."
else
  echo "Falharam $falhas de $casos casos."
  exit 1
fi
