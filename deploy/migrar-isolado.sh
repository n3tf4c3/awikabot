#!/bin/sh
# Converte um backup .tar do Docker Compose em um backup .tar (+ .sha256) pronto para
# `deploy/restaurar.sh --isolado <dados> <saida.tar>`.
#
#   deploy/migrar-isolado.sh <backup-compose.tar> <saida-isolado.tar> --dados=<AWIKA_DADOS> \
#     [--acesso-claude=assinatura|chave] [--acesso-codex=assinatura|chave] [--permitir-sessoes-ausentes]
#
# Não altera o backup original, não mexe em pastas ativas e recusa qualquer arquivo de login ou
# chave de API. Requer o bundle compilado (`pnpm server:build`) e Node 24 no PATH.
set -eu

aqui=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
servidor="$aqui/../apps/server/dist/server.mjs"
if [ ! -f "$servidor" ]; then
  echo "Gere o servidor antes com pnpm server:build ($servidor ausente)." >&2
  exit 1
fi
exec node "$servidor" migrar-compose-para-isolado "$@"
