#!/usr/bin/env bash
# Instala (ou atualiza) o Linux Task Manager a partir do pacote .deb pronto.
#
#   curl -sS https://raw.githubusercontent.com/0xjeanpierre/linux-task-manager/main/setup.sh | bash
#
# Para compilar manualmente a partir do código-fonte, siga a seção "Compilar" no README.md.
# Debian / Ubuntu 24.04+ / Linux Mint 22+ (amd64). Pede a senha (sudo) para instalar.
set -euo pipefail

RAW="https://raw.githubusercontent.com/0xjeanpierre/linux-task-manager"
BRANCH="${BRANCH:-main}"

usage() {
    cat <<'EOF'
Uso: setup.sh [-h|--help]

Baixa o pacote .deb pronto do Linux Task Manager, confere o SHA-256 e instala (ou atualiza).
Para compilar manualmente a partir do código-fonte, consulte a seção "Compilar" do README.md.
EOF
}

for a in "$@"; do
    case "$a" in
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "opção desconhecida: $a (este script apenas baixa e instala o .deb pronto; para compilar manualmente, veja a seção Compilar no README.md)" >&2
            exit 2
            ;;
    esac
done

say() { printf '\n\033[1;34m==>\033[0m %s\n' "$*"; }
die() { printf '\n\033[1;31mErro:\033[0m %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = Linux ] || die "só funciona no Linux."
command -v apt-get >/dev/null || die "precisa de um sistema com apt (Debian, Ubuntu, Mint)."
[ "$(id -u)" -ne 0 ] || die "rode como usuário comum (o script usa sudo quando precisa)."
[ "$(dpkg --print-architecture)" = amd64 ] || die "o pacote pronto é só para amd64; para outras arquiteturas, compile manualmente conforme o README.md."
command -v curl >/dev/null || die "precisa do curl."
command -v sha256sum >/dev/null || die "precisa do sha256sum."

# o sudo pede a senha direto no terminal, mesmo com o script vindo do curl
SUDO="sudo"
WORK=$(mktemp -d)
TMP_DEB=""
cleanup() {
    rm -rf "$WORK"
    [ -n "$TMP_DEB" ] && rm -f "$TMP_DEB"
}
trap cleanup EXIT

say "Baixando o pacote ($BRANCH)"
curl -fsSL "$RAW/$BRANCH/packages/SHA256SUMS" -o "$WORK/SHA256SUMS" || die "não deu para baixar a lista de hashes."
deb=$(awk '/linux-task-manager_.*_amd64\.deb$/ {print $2; exit}' "$WORK/SHA256SUMS")
case "$deb" in
    ""|*/*|.*) die "nenhum pacote válido listado em SHA256SUMS." ;;
esac

curl -fSL --progress-bar "$RAW/$BRANCH/packages/$deb" -o "$WORK/$deb" || die "não deu para baixar $deb."

say "Conferindo o SHA-256"
(cd "$WORK" && awk -v f="$deb" '$2 == f' SHA256SUMS | sha256sum -c -) || die "o hash não confere; o download pode estar corrompido."

# o apt (usuário _apt) não lê arquivos de pastas privadas: copia para /tmp
TMP_DEB="/tmp/$deb"
install -m 644 "$WORK/$deb" "$TMP_DEB"

say "Instalando $deb"
$SUDO apt-get install --reinstall -y "$TMP_DEB"
rm -f "$TMP_DEB"
TMP_DEB=""

if pkill -f '^/usr/bin/linux-task-manager$' 2>/dev/null; then
    sleep 1
    setsid -f linux-task-manager >/dev/null 2>&1 || true
fi

say "Pronto! Abra pelo menu (Linux Task Manager) ou com: linux-task-manager"
echo "Para atualizar, rode o mesmo comando de novo. Para remover: sudo apt remove linux-task-manager"
