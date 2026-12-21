#!/usr/bin/env bash
# Página Conexões: uma porta aberta aparece na lista e, fechada, some, sem o
# app cair (remover linhas com o rodapé lendo a lista já derrubou o app).
# O app informa a lista com CONTROL_PANEL_CONN_PROBE=<porta>.
# Uso: tests/connections.sh <binário>
set -uo pipefail
BIN=$(realpath "${1:?uso: $0 <binário>}")
if [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
    echo "SKIP conexões: sem sessão gráfica"; exit 0
fi
CFG=$(mktemp -d); OUT=$(mktemp)
trap 'rm -rf "$CFG" "$OUT"; kill $app $srv 2>/dev/null' EXIT
mkdir -p "$CFG/linux-task-manager"
printf 'tray = false\n' > "$CFG/linux-task-manager/settings.toml"
PORT=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
# escuta por 5 s e fecha
python3 -c "import socket,time; s=socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind(('127.0.0.1', $PORT)); s.listen(); time.sleep(5)" &
srv=$!
sleep 0.5
XDG_CONFIG_HOME=$CFG CONTROL_PANEL_DEV=1 CONTROL_PANEL_PAGE=connections CONTROL_PANEL_CONN_PROBE=$PORT \
    stdbuf -oL "$BIN" >"$OUT" 2>&1 &
app=$!
fail=0
ok() { echo "  ok   $1"; }
ko() { echo "  FAIL $1"; fail=1; }
for _ in $(seq 40); do grep -q "port=$PORT present=true" "$OUT" && break; sleep 0.25; done
grep -q "port=$PORT present=true" "$OUT" && ok "porta $PORT em escuta aparece na lista" || ko "porta $PORT não apareceu"
wait $srv 2>/dev/null
for _ in $(seq 40); do tail -n1 "$OUT" | grep -q "port=$PORT present=false" && break; sleep 0.25; done
tail -n1 "$OUT" | grep -q "port=$PORT present=false" && ok "porta fechada some da lista" || ko "porta fechada continuou na lista"
kill -0 $app 2>/dev/null && ok "app continua rodando" || ko "app caiu"
grep -q panicked "$OUT" && { ko "pânico:"; grep -A2 panicked "$OUT" | sed 's/^/       /'; }
[ $fail = 0 ] && echo "conexões: OK" || echo "conexões: FALHOU"
exit $fail
