#!/usr/bin/env bash
# Roda a versão de desenvolvimento. CONTROL_PANEL_DEV=1 deixa abrir uma
# segunda janela mesmo com a versão instalada aberta.
#   scripts/run-dev.sh                       # abre na última página usada
#   CONTROL_PANEL_PAGE=services scripts/run-dev.sh
# Páginas: processes, performance, startup, services, programs, system
set -euo pipefail
cd "$(dirname "$0")/.."
command -v cargo >/dev/null || source "$HOME/.cargo/env"
CONTROL_PANEL_DEV=1 exec cargo run -p linux-task-manager -- "$@"
