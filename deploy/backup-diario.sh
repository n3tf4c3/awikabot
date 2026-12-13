#!/bin/sh
# Backup diário do awikabot, cifrado, rodado no host do servidor por um agendamento.
#
#   deploy/backup-diario.sh [--batimento <arquivo>] <pasta> <destinatários> <instância>=<origem>...
#   Origem do Compose é o arquivo de ambiente. No servidor Linux direto, use podman:/caminho/dos/dados.
#
# Para cada instância, roda o backup.sh no projeto do Compose `awikabot-<instância>`, com o arquivo
# de ambiente dela, e cifra o arquivo com age para as chaves públicas do arquivo <destinatários>.
# Em <pasta>/<instância> fica, para cada dia:
#   - o .tar e o .tar.sha256 que o backup.sh gravou, que o restaurar.sh usa como estão;
#   - o .tar.age e o .tar.age.sha256, que saem do host.
# Ficam os MANTER (14) dias mais recentes de cada instância; os mais antigos saem inteiros.
#
# O cifrado só ganha o nome final depois de conferido: começa pelo cabeçalho do age e traz uma
# entrada para cada chave pública. Decifrar não é possível aqui, porque a chave privada não mora
# no host: conferir decifrando é um ensaio à parte, com a chave guardada fora dele.
#
# Uma instância que falha não impede as outras, e o código de saída diz se alguma falhou. Duas
# execuções ao mesmo tempo não acontecem: a segunda vê a marca da primeira e para.
#
# Com --batimento, uma execução em que nenhuma instância falhou grava no <arquivo> o momento em que
# terminou (segundos desde 1970). Quem vigia o host confere a idade dele: sem um batimento novo, a
# rotina falhou ou nem rodou. Uma execução com falha não toca no arquivo.
set -eu

uso="uso: $0 [--batimento <arquivo>] <pasta> <destinatários> <instância>=<arquivo de ambiente ou podman:/dados>..."
batimento=
if [ "${1:-}" = --batimento ]; then
  [ $# -ge 2 ] && [ -n "$2" ] || { echo "$uso" >&2; exit 64; }
  batimento=$2
  shift 2
fi
[ $# -ge 3 ] || { echo "$uso" >&2; exit 64; }
pasta=$1
destinatarios=$2
shift 2
aqui=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
manter=${MANTER:-14}

umask 077
[ -r "$destinatarios" ] || { echo "não dá para ler as chaves públicas em $destinatarios" >&2; exit 1; }
chaves=$(grep -c '^age1' "$destinatarios" || true)
[ "$chaves" -gt 0 ] || { echo "nenhuma chave pública do age (age1...) em $destinatarios" >&2; exit 1; }
mkdir -p "$pasta"

# A marca de execução em andamento é uma pasta, que nasce inteira ou falha, com o número do
# processo dentro. A de uma execução que morreu sem limpar é tomada; a de uma que roda, não.
marca="$pasta/.rodando"
if ! mkdir "$marca" 2>/dev/null; then
  dono=$(cat "$marca/pid" 2>/dev/null || true)
  if [ -n "$dono" ] && kill -0 "$dono" 2>/dev/null; then
    echo "outro backup diário está rodando (processo $dono)" >&2
    exit 1
  fi
  rm -rf "$marca"
  mkdir "$marca" || { echo "não dá para marcar a execução em $pasta" >&2; exit 1; }
fi
echo $$ >"$marca/pid"
provisorio=
trap 'rm -rf "$marca"; [ -z "$provisorio" ] || rm -f "$provisorio"' EXIT

# O cabeçalho do age, que vem em texto antes dos dados cifrados: a primeira linha diz o formato, e
# cada chave pública ganha uma entrada "-> X25519". As linhas acabam na do "---".
cifrado_confere() {
  primeira=$(head -n 1 "$1")
  [ "$primeira" = "age-encryption.org/v1" ] || return 1
  entradas=$(head -c 65536 "$1" | awk '/^--- /{exit} /^-> X25519 /{n++} END{print n+0}')
  [ "$entradas" -eq "$chaves" ]
}

# Tira os dias mais antigos que os MANTER mais recentes de uma instância. O dia é o carimbo do
# nome; cada um sai com tudo o que tem.
rodar() {
  ls "$1" | sed -n 's/^\(awikabot-[0-9]\{8\}T[0-9]\{6\}Z\)\.tar$/\1/p' | sort -r | tail -n +"$((manter + 1))" | while read -r dia; do
    rm -f "$1/$dia.tar" "$1/$dia.tar.sha256" "$1/$dia.tar.age" "$1/$dia.tar.age.sha256"
  done
}

copiar_instancia() {
  case $ambiente in
    podman:/*) sh "$aqui/backup.sh" --isolado "${ambiente#podman:}" "$destino" ;;
    *) COMPOSE_PROJECT_NAME="awikabot-$nome" COMPOSE_ENV_FILES="$ambiente" sh "$aqui/backup.sh" "$destino" ;;
  esac
}

falhas=0
for instancia in "$@"; do
  nome=${instancia%%=*}
  ambiente=${instancia#*=}
  case $nome in
    '' | *[!a-z0-9-]*)
      echo "instância com nome inválido: $instancia" >&2
      falhas=$((falhas + 1))
      continue
      ;;
  esac
  case $ambiente in
    podman:/*) origem=${ambiente#podman:} ;;
    podman:*) origem= ;;
    *) origem=$ambiente ;;
  esac
  if [ "$ambiente" = "$instancia" ] || [ ! -r "$origem" ]; then
    echo "$nome: não dá para ler o arquivo de ambiente" >&2
    falhas=$((falhas + 1))
    continue
  fi
  destino="$pasta/$nome"
  mkdir -p "$destino"
  echo "== $nome, $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  antes=$(ls "$destino" | grep -c '\.tar$' || true)
  if ! copiar_instancia </dev/null; then
    echo "$nome: o backup falhou; nada foi cifrado" >&2
    falhas=$((falhas + 1))
    continue
  fi
  # O arquivo que o backup.sh acabou de gravar é o mais novo da pasta.
  arquivo=$(ls "$destino" | grep '^awikabot-[0-9]\{8\}T[0-9]\{6\}Z\.tar$' | sort | tail -n 1)
  depois=$(ls "$destino" | grep -c '\.tar$' || true)
  if [ -z "$arquivo" ] || [ "$depois" -ne $((antes + 1)) ]; then
    echo "$nome: o backup não deixou um arquivo novo" >&2
    falhas=$((falhas + 1))
    continue
  fi
  if ! (cd "$destino" && sha256sum -c "$arquivo.sha256" >/dev/null 2>&1); then
    echo "$nome: o arquivo não confere com o .sha256 dele; nada foi cifrado" >&2
    falhas=$((falhas + 1))
    continue
  fi
  provisorio="$destino/.$arquivo.age.parcial"
  if ! age -R "$destinatarios" -o "$provisorio" "$destino/$arquivo"; then
    echo "$nome: o age não cifrou o arquivo" >&2
    rm -f "$provisorio"
    falhas=$((falhas + 1))
    continue
  fi
  if ! cifrado_confere "$provisorio"; then
    echo "$nome: o arquivo cifrado não tem o cabeçalho do age com as $chaves chaves públicas" >&2
    rm -f "$provisorio"
    falhas=$((falhas + 1))
    continue
  fi
  printf '%s  %s\n' "$(sha256sum "$provisorio" | cut -c1-64)" "$arquivo.age" >"$destino/$arquivo.age.sha256"
  mv "$provisorio" "$destino/$arquivo.age"
  provisorio=
  echo "$nome: cifrado em $destino/$arquivo.age"
  rodar "$destino"
done

if [ "$falhas" -gt 0 ]; then
  echo "backup diário: $falhas instância(s) com falha" >&2
  exit 1
fi
echo "backup diário: tudo gravado e cifrado"

# O batimento troca de nome só depois de escrito: quem o lê nunca vê um arquivo pela metade.
if [ -n "$batimento" ]; then
  provisorio="$batimento.parcial"
  if ! { mkdir -p "$(dirname -- "$batimento")" && date +%s >"$provisorio" && mv -f "$provisorio" "$batimento"; }; then
    echo "backup diário: não deu para gravar o batimento em $batimento" >&2
    exit 1
  fi
  provisorio=
  echo "backup diário: batimento gravado em $batimento"
fi
