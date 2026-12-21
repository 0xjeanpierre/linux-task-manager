#!/usr/bin/env bash
# Teste de layout: em cada página e largura de janela, com a lateral aberta
# ou só com ícones, a página recebe pelo menos a largura mínima dela (nada
# é empurrado para fora da janela). O app informa as medidas com
# CONTROL_PANEL_LAYOUT_CHECK=1. Também confere que a lateral abre completa
# quando há espaço e que o ícone do app, o ☰ e os ícones das páginas ficam
# numa coluna só, no mesmo lugar com a lateral recolhida ou expandida.
# Uso: tests/layout.sh <binário>
set -uo pipefail
BIN=$(realpath "${1:?uso: $0 <binário>}")
if [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
    echo "SKIP layout: sem sessão gráfica"; exit 0
fi
CFG=$(mktemp -d)
trap 'rm -rf "$CFG"' EXIT
mkdir -p "$CFG/linux-task-manager"
fail=0
check() { # página, lateral, largura
    printf 'sidebar = %s\nwidth = %s\nheight = 500\ntray = false\n' "$2" "$3" > "$CFG/linux-task-manager/settings.toml"
    XDG_CONFIG_HOME=$CFG CONTROL_PANEL_DEV=1 CONTROL_PANEL_LAYOUT_CHECK=1 CONTROL_PANEL_PAGE=$1 \
        timeout 4 "$BIN" 2>/dev/null | grep -m1 '^layout '
}
for page in processes performance startup services logs connections programs system; do
    for width in 760 1000 1400; do
        rail_x=
        for sb in false true; do
            line=$(check "$page" "$sb" "$width")
            icons=$(sed -n 's/.*icons=\([0-9,-]*\).*/\1/p' <<<"$line")
            IFS=, read -r app_x burger_x page_x <<<"$icons"
            if [ -z "$page_x" ] || [ "$page_x" -lt 0 ]; then
                echo "  FAIL $page ${width}px lateral=$sb: app não informou a posição dos ícones"; fail=1
            elif [ $(( (app_x - page_x) ** 2 )) -gt 4 ] || [ $(( (burger_x - page_x) ** 2 )) -gt 4 ]; then
                echo "  FAIL $page ${width}px lateral=$sb: ícones fora da coluna (app=$app_x ☰=$burger_x página=$page_x)"; fail=1
            elif [ "$sb" = false ]; then
                rail_x=$page_x
            elif [ -n "$rail_x" ] && [ "$rail_x" != "$page_x" ]; then
                echo "  FAIL $page ${width}px: ícone muda de lugar ao expandir ($rail_x → $page_x)"; fail=1
            fi
            content=$(sed -n 's/.*content=\([0-9]*\).*/\1/p' <<<"$line")
            min=$(sed -n 's/.*min=\([0-9]*\).*/\1/p' <<<"$line")
            mode=$(sed -n 's/.*sidebar=\([a-z]*\).*/\1/p' <<<"$line")
            if [ -z "$content" ]; then
                echo "  FAIL $page ${width}px lateral=$sb: app não informou o layout"; fail=1
            elif [ "$content" -lt "$min" ]; then
                echo "  FAIL $page ${width}px lateral=$sb: página com ${content}px, precisa de ${min}px (cortada)"; fail=1
            else
                echo "  ok   $page ${width}px lateral=$sb: ${content}px ≥ ${min}px ($mode)"
            fi
            # com 1400px há espaço: lateral aberta tem que ficar completa
            if [ "$width" = 1400 ] && [ "$sb" = true ] && [ -n "$mode" ] && [ "$mode" != full ]; then
                echo "  FAIL $page 1400px: lateral deveria estar completa (está $mode)"; fail=1
            fi
        done
    done
done
[ $fail = 0 ] && echo "layout: OK" || echo "layout: FALHOU"
exit $fail
