#!/usr/bin/env bash
# Refaz as capturas do README (docs/img/) com o binário release, em pt-BR,
# tema claro, janela 1200×760. Precisa de X11, wmctrl e ImageMagick.
# Depois de rodar, OLHE cada imagem e embace dados pessoais (ver CLAUDE.md):
#   perf-net.png  → IPv4/IPv6     convert perf-net.png  -region 195x48+985+688  -blur 0x8 +region -strip perf-net.png
#   perf-disk.png → nº de série   convert perf-disk.png -region 125x22+1052+623 -blur 0x7 +region -strip perf-disk.png
set -uo pipefail
export DISPLAY="${DISPLAY:-:0}"
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
BIN=${BIN:-$ROOT/app/target/release/linux-task-manager}
OUT=$ROOT/docs/img
CFG=$(mktemp -d)
trap 'rm -rf "$CFG"' EXIT
mkdir -p "$CFG/linux-task-manager" "$OUT"
printf 'width = 1200\nheight = 760\ntheme = "light"\ntray = true\nlanguage = "pt-BR"\n' > "$CFG/linux-task-manager/settings.toml"
cd "$ROOT"

start() {
    XDG_CONFIG_HOME=$CFG CONTROL_PANEL_DEV=1 CONTROL_PANEL_PAGE=$1 "$BIN" >/dev/null 2>&1 &
    P=$!
    for _ in $(seq 40); do
        W=$(wmctrl -lp | awk -v p=$P '$3==p{print $1;exit}'); [ -n "$W" ] && break; sleep 0.2
    done
    # posição fixa: sombra da janela inteira na tela (cliques em coordenadas da página)
    wmctrl -i -r "$W" -e 0,100,80,-1,-1; wmctrl -i -a "$W"; sleep 4
    ext=$(xprop -id "$W" _GTK_FRAME_EXTENTS 2>/dev/null | sed -n 's/.*= //p' | tr -d ' ')
    IFS=, read -r EL _ ET _ <<<"${ext:-0,0,0,0}"
}
# clique em coordenadas da janela visível (sem a sombra)
click() { python3 -I tests/lib/x11_click.py "$W" $(($1 + EL)) $(($2 + ET)) 2>/dev/null; }
type_text() { for k in "$@"; do python3 -I tests/lib/x11_key.py "$k"; done; }
shot() {
    local geom win_w win_h ext left right top bottom cw ch
    geom=$(xwininfo -id "$W")
    win_w=$(awk '/Width:/{print $2; exit}' <<<"$geom")
    win_h=$(awk '/Height:/{print $2; exit}' <<<"$geom")
    ext=$(xprop -id "$W" _GTK_FRAME_EXTENTS 2>/dev/null | sed -n 's/.*= //p' | tr -d ' ')
    if [[ "$ext" =~ ^[0-9]+,[0-9]+,[0-9]+,[0-9]+$ ]]; then
        IFS=, read -r left right top bottom <<<"$ext"
    else
        left=0; right=0; top=0; bottom=0
    fi
    cw=$((win_w - left - right))
    ch=$((win_h - top - bottom))
    import -window "$W" -crop "${cw}x${ch}+${left}+${top}" +repage -strip "$OUT/$1.png"
    python3 - "$OUT/$1.png" <<'PY'
import math, sys
from PIL import Image

p = sys.argv[1]
im = Image.open(p).convert("RGBA")
w, h = im.size
px = im.load()
radius, center, sub, box = 11.8, 12.0, 16, 13
for x_sign, y_sign in ((1, 1), (-1, 1), (1, -1), (-1, -1)):
    ox = 0 if x_sign > 0 else w - 1
    oy = 0 if y_sign > 0 else h - 1
    bg = max(
        (px[ox + x_sign * 12, oy + y_sign * 2][:3],
         px[ox + x_sign * 2, oy + y_sign * 12][:3],
         px[ox + x_sign * 13, oy + y_sign * 2][:3],
         px[ox + x_sign * 2, oy + y_sign * 13][:3]),
        key=sum,
    )
    for j in range(box):
        for i in range(box):
            inside = 0
            for sy in range(sub):
                dy = center - (j + (sy + 0.5) / sub)
                for sx in range(sub):
                    dx = center - (i + (sx + 0.5) / sub)
                    if dx <= 0 or dy <= 0 or (dx * dx + dy * dy) <= radius * radius:
                        inside += 1
            cov = inside / (sub * sub)
            x, y = ox + x_sign * i, oy + y_sign * j
            if cov == 0.0:
                px[x, y] = (0, 0, 0, 0)
            elif cov < 1.0 or math.hypot(center - i, center - j) > 10.6:
                px[x, y] = (bg[0], bg[1], bg[2], round(cov * 255))
im.save(p, format="PNG", optimize=True)
PY
}
stop() { kill "$P" 2>/dev/null; wait "$P" 2>/dev/null; }

for p in processes startup services programs system; do start $p; shot $p; stop; done

# Logs: busca neutra (o journal tem MACs, usuário, comandos sudo)
start logs
click 800 70; sleep 0.5
type_text shift+s t a r t e d
sleep 2.5; shot logs; stop

# Conexões: só endereços locais (127.0.0.x), sem o IP da rede
start connections
click 800 70; sleep 0.5
type_text 1 2 7 period 0 period 0
sleep 2.5; shot connections; stop

# Desempenho: espera os gráficos encherem e clica em cada recurso da lista
# (centro y de cada item na janela 1200×760: CPU 117, Memória 188, Disco 0
# 259, Disco 1 330, Rede 401, GPU 472, Temperatura 543)
start performance; sleep 50
for pair in "perf-cpu 117" "perf-mem 188" "perf-disk 259" "perf-net 401" "perf-gpu 472" "perf-temp 543"; do
    set -- $pair
    click 440 "$2"; sleep 1.5; shot "$1"
done
stop
echo "Capturas em $OUT — confira e embace os dados pessoais antes do commit."
