#!/bin/sh
# Um `age` de mentira, para testar deploy/backup-diario.sh sem chave nenhuma. Só é usado por
# deploy/testes/testar.sh, que o põe no PATH com o nome `age`.
#
# Atende ao que o backup diário pede: age -R <destinatários> -o <saída> <entrada>. Escreve o
# cabeçalho do age, com uma entrada "-> X25519" para cada chave pública do arquivo, e depois o
# conteúdo da entrada, que não é cifrado. FALSO_AGE escolhe um defeito: "falha" sai com erro sem
# gravar nada, "cabecalho" troca a primeira linha, "menos-chaves" deixa uma chave de fora.
set -eu

destinatarios=
saida=
entrada=
while [ $# -gt 0 ]; do
  case $1 in
    -R) destinatarios=$2; shift 2 ;;
    -o) saida=$2; shift 2 ;;
    *) entrada=$1; shift ;;
  esac
done
[ -n "$destinatarios" ] && [ -n "$saida" ] && [ -n "$entrada" ] || { echo "age de mentira: uso inesperado" >&2; exit 2; }

defeito=${FALSO_AGE:-}
[ "$defeito" != falha ] || { echo "age de mentira: falha pedida" >&2; exit 1; }
{
  if [ "$defeito" = cabecalho ]; then echo "isto-nao-e-age"; else echo "age-encryption.org/v1"; fi
  pular=0
  [ "$defeito" != menos-chaves ] || pular=1
  grep '^age1' "$destinatarios" | tail -n +"$((pular + 1))" | while read -r chave; do
    echo "-> X25519 $(printf '%s' "$chave" | cut -c5-16)"
    echo "Y2hhdmUgZW52b2x2aWRhIGRlIG1lbnRpcmE"
  done
  echo "--- bWFjIGRlIG1lbnRpcmE"
  cat "$entrada"
} >"$saida"
