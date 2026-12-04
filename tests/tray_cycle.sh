#!/usr/bin/env bash
# Teste de integração da bandeja (precisa de sessão X11 + host de bandeja):
# fechar esconde a janela (minimizar é normal); Activate/"Mostrar" traz de volta;
# "Sair" encerra; o ícone publica a miniatura (IconPixmap 32×32).
# Uso: tests/tray_cycle.sh <binário>
set -uo pipefail
BIN=$(realpath "${1:?uso: $0 <binário>}")
HERE=$(cd "$(dirname "$0")" && pwd)
TITLE="Linux Task Manager"

if [ "${XDG_SESSION_TYPE:-}" != x11 ] || [ -z "${DISPLAY:-}" ]; then
    echo "SKIP tray_cycle: precisa de sessão X11"; exit 0
fi
for c in wmctrl busctl python3; do
    command -v "$c" >/dev/null || { echo "SKIP tray_cycle: falta $c"; exit 0; }
done
if ! busctl --user status org.kde.StatusNotifierWatcher >/dev/null 2>&1; then
    echo "SKIP tray_cycle: sem host de bandeja (StatusNotifierWatcher)"; exit 0
fi

CFG=$(mktemp -d)
trap 'kill "$PID" 2>/dev/null; rm -rf "$CFG"' EXIT
mkdir -p "$CFG/linux-task-manager"
printf 'tray = true\ntray_resource = "cpu"\n' > "$CFG/linux-task-manager/settings.toml"

fail=0
ok()   { echo "  ok   $1"; }
bad()  { echo "  FAIL $1"; fail=1; }
# espera até a condição valer (máx. ~5 s)
until_() { for _ in $(seq 50); do eval "$1" && return 0; sleep 0.1; done; return 1; }
# só janelas do processo testado (outra instância do app pode estar aberta)
win_id()  { wmctrl -lp | awk -v p="$PID" '$3 == p && /'"$TITLE"'/ {print $1; exit}'; }
visible() { [ -n "$(win_id)" ]; }
item()    { busctl --user list | awk -v p="$PID" '$1 ~ "^org.kde.StatusNotifierItem-"p"-" {print $1; exit}'; }
sni()     { busctl --user call "$(item)" /StatusNotifierItem org.kde.StatusNotifierItem "$@"; }

XDG_CONFIG_HOME=$CFG CONTROL_PANEL_DEV=1 "$BIN" >"$CFG/log" 2>&1 &
PID=$!

until_ visible && ok "janela abriu" || bad "janela não abriu"
until_ '[ -n "$(item)" ]' && ok "ícone registrado na bandeja" || bad "ícone não registrado"
until_ 'busctl --user get-property "$(item)" /StatusNotifierItem org.kde.StatusNotifierItem IconPixmap 2>/dev/null | grep -q "^a(iiay) 1 32 32 4096"' \
    && ok "miniatura 32×32 publicada" || bad "miniatura ausente"

wmctrl -i -c "$(win_id)"
until_ '! visible' && ok "fechar esconde a janela" || bad "fechar não escondeu"
kill -0 "$PID" 2>/dev/null && ok "app continua rodando" || bad "app encerrou ao fechar"

sni Activate ii 0 0 >/dev/null
until_ visible && ok "clique no ícone mostra a janela" || bad "Activate não mostrou a janela"

# Minimizar (–) é o comportamento normal: vai para a barra de tarefas, não para a bandeja
sleep 0.5
W=$(win_id)
python3 -I "$HERE/lib/x11_iconify.py" "$W"
until_ 'xprop -id "$W" _NET_WM_STATE | grep -q _NET_WM_STATE_HIDDEN' && ok "minimizar: janela minimizada" || bad "minimizar: janela não minimizou"
sleep 1
visible && ok "minimizar: continua na barra de tarefas (não vai para a bandeja)" || bad "minimizar: janela foi escondida na bandeja"
wmctrl -i -a "$W"
until_ '! xprop -id "$W" _NET_WM_STATE | grep -q _NET_WM_STATE_HIDDEN' && ok "minimizar: restaura pela barra de tarefas" || bad "minimizar: não restaurou"

# "Sair" no menu do ícone (id do item lido do próprio menu)
menu=$(busctl --user call "$(item)" /MenuBar com.canonical.dbusmenu GetLayout iias -- 0 -1 0 2>/dev/null)
quit_id=$(grep -oP '\(ia\{sv\}av\) \K\d+(?= [^(]*"label" s "(Sair|Quit)")' <<<"$menu" | head -1)
if [ -n "$quit_id" ]; then
    busctl --user call "$(item)" /MenuBar com.canonical.dbusmenu Event isvu -- "$quit_id" clicked s "" 0 >/dev/null
    until_ '! kill -0 $PID 2>/dev/null' && ok "Sair encerra o app" || bad "Sair não encerrou"
else
    bad "item Sair não encontrado no menu"
fi

# "Fechar para a bandeja": padrão ligado (sem preferências salvas) e desligado
launch() {
    rm -rf "$CFG/linux-task-manager"; mkdir -p "$CFG/linux-task-manager"
    [ -n "$1" ] && printf '%s\n' "$1" > "$CFG/linux-task-manager/settings.toml"
    XDG_CONFIG_HOME=$CFG CONTROL_PANEL_DEV=1 "$BIN" >"$CFG/log" 2>&1 &
    PID=$!
    until_ visible
}
launch ""
wmctrl -i -c "$(win_id)"
until_ '! visible' && kill -0 "$PID" 2>/dev/null && ok "padrão: X vai para a bandeja" || bad "padrão: X não minimizou"
kill "$PID" 2>/dev/null; wait "$PID" 2>/dev/null
launch "tray = false"
until_ '[ -n "$(item)" ]' && ok "desmarcado: ícone continua na bandeja" || bad "desmarcado: sem ícone na bandeja"
wmctrl -i -c "$(win_id)"
until_ '! kill -0 $PID 2>/dev/null' && ok "desmarcado: X fecha o app" || bad "desmarcado: X não fechou"

# Alternar a opção com o app aberto (ação win.tray exportada pelo GTK no D-Bus)
bus_of()  { busctl --user list | awk -v p="$PID" '$2 == p && $1 ~ /^:/ {print $1}'; }
set_opt() {
    for b in $(bus_of); do
        busctl --user call "$b" /io/github/jpos/LinuxTaskManager/window/1 org.gtk.Actions \
            SetState 'sva{sv}' tray b "$1" 0 >/dev/null 2>&1 && return 0
    done; return 1
}
opt_state() {
    for b in $(bus_of); do
        busctl --user call "$b" /io/github/jpos/LinuxTaskManager/window/1 org.gtk.Actions \
            Describe s tray 2>/dev/null | awk '{print $NF}' && return 0
    done
}
saved() { grep -q "^tray = $1" "$CFG/linux-task-manager/settings.toml"; }

launch "tray = true"
set_opt false || bad "ação win.tray não encontrada no D-Bus"
until_ '[ "$(opt_state)" = false ]' && ok "desmarcar: opção fica desmarcada" || bad "desmarcar: opção continua marcada"
until_ 'saved false' && ok "desmarcar: preferência salva" || bad "desmarcar: preferência não salva"
sleep 0.5; [ -n "$(item)" ] && ok "desmarcar: ícone continua na bandeja" || bad "desmarcar: ícone sumiu"
wmctrl -i -c "$(win_id)"
until_ '! kill -0 $PID 2>/dev/null' && ok "desmarcar: X fecha o app" || bad "desmarcar: X não fechou"

launch "tray = false"
set_opt true
until_ '[ "$(opt_state)" = true ]' && ok "marcar: opção fica marcada" || bad "marcar: opção desmarcada"
until_ 'saved true' && ok "marcar: preferência salva" || bad "marcar: preferência não salva"
until_ '[ -n "$(item)" ]' && ok "marcar: ícone na bandeja" || bad "marcar: sem ícone"
wmctrl -i -c "$(win_id)"
until_ '! visible' && kill -0 "$PID" 2>/dev/null && ok "marcar: X vai para a bandeja" || bad "marcar: X fechou o app"
kill "$PID" 2>/dev/null; wait "$PID" 2>/dev/null

# Ctrl+Q encerra mesmo com "Fechar para a bandeja" ligado
launch "tray = true"
wmctrl -i -a "$(win_id)"; sleep 0.5
python3 -I "$HERE/lib/x11_key.py" ctrl+q
until_ '! kill -0 $PID 2>/dev/null' && ok "Ctrl+Q encerra o app" || bad "Ctrl+Q não encerrou"

[ $fail = 0 ] && echo "tray_cycle: OK" || { echo "tray_cycle: FALHOU (log: $(cat "$CFG/log"))"; }
exit $fail
