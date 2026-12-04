#!/usr/bin/env bash
# Teste de layout: em cada página e largura de janela, com a lateral aberta
# ou só com ícones, a página recebe pelo menos a largura mínima dela (nada
# é empurrado para fora da janela). O app informa as medidas com
# CONTROL_PANEL_LAYOUT_CHECK=1. Também confere que a lateral abre completa
# quando há espaço.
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
for page in processes performance startup services logs programs system; do
    for width in 760 1000 1400; do
        for sb in false true; do
            line=$(check "$page" "$sb" "$width")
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
