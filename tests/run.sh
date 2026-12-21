#!/usr/bin/env bash
# Suíte de testes do projeto. Roda antes de entregar o .deb (build-deb.sh).
# Uso: tests/run.sh [binário]   (padrão: app/target/release/linux-task-manager)
set -uo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN=${1:-$ROOT/app/target/release/linux-task-manager}
command -v cargo >/dev/null || source "$HOME/.cargo/env"
fail=0
step() { echo; echo "== $1"; shift; "$@" || { echo "!! falhou: $*"; fail=1; }; }

step "testes unitários e de integração (cargo test)" bash -c "cd '$ROOT/app' && cargo test --workspace --quiet"
step "logs: journal, syslog e dmesg reais" bash -c "cd '$ROOT/app' && cargo test -p linux-task-manager --quiet -- --ignored busca_no_journal_real"
step "conexões: /proc/net igual ao ss" bash -c "cd '$ROOT/app' && cargo test -p cp-core --quiet -- --ignored confere_com_ss_real"
step "clippy (avisos são erros)" bash -c "cd '$ROOT/app' && cargo clippy --workspace --all-targets --quiet -- -D warnings"
[ -x "$BIN" ] || (cd "$ROOT/app" && cargo build --release --workspace --quiet)
step "bandeja: fechar/minimizar normal/restaurar/sair" "$ROOT/tests/tray_cycle.sh" "$BIN"
step "layout: lateral não alarga a janela" "$ROOT/tests/layout.sh" "$BIN"
step "conexões: porta abre e fecha sem derrubar o app" "$ROOT/tests/connections.sh" "$BIN"

echo
[ $fail = 0 ] && echo "SUÍTE OK" || echo "SUÍTE FALHOU"
exit $fail
