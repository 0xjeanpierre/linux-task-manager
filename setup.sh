#!/usr/bin/env bash
# Instala (ou atualiza) o Linux Task Manager.
#
#   Pacote pronto (padrão): baixa o .deb do repositório, confere o SHA-256 e instala
#     curl -sS https://raw.githubusercontent.com/0xjeanpierre/linux-task-manager/main/setup.sh | bash
#
#   Do código-fonte: instala as dependências e o Rust, compila e instala
#     curl -sS https://raw.githubusercontent.com/0xjeanpierre/linux-task-manager/main/setup.sh | bash -s -- --source
#
# Debian / Ubuntu 24.04+ / Linux Mint 22+. Pede a senha (sudo) para instalar.
set -euo pipefail

REPO="https://github.com/0xjeanpierre/linux-task-manager.git"
RAW="https://raw.githubusercontent.com/0xjeanpierre/linux-task-manager"
BRANCH="${BRANCH:-main}"
MODE=deb
for a in "$@"; do
    case "$a" in
        --source) MODE=source ;;
        --deb) MODE=deb ;;
        *) echo "opção desconhecida: $a (use --source ou --deb)" >&2; exit 2 ;;
    esac
done

say() { printf '\n\033[1;34m==>\033[0m %s\n' "$*"; }
die() { printf '\n\033[1;31mErro:\033[0m %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = Linux ] || die "só funciona no Linux."
command -v apt-get >/dev/null || die "precisa de um sistema com apt (Debian, Ubuntu, Mint)."
[ "$(id -u)" -ne 0 ] || die "rode como usuário comum (o script usa sudo quando precisa)."

# o sudo pede a senha direto no terminal, mesmo com o script vindo do curl
SUDO="sudo"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

# instala um .deb local e reabre o app se ele estava aberto
install_deb() {
    # o apt (usuário _apt) não lê arquivos de pastas privadas: copia para /tmp
    cp "$1" /tmp/
    say "Instalando $(basename "$1")"
    $SUDO apt-get install --reinstall -y "/tmp/$(basename "$1")"
    rm -f "/tmp/$(basename "$1")"
    if pkill -f '^/usr/bin/linux-task-manager$' 2>/dev/null; then
        sleep 1
        setsid -f linux-task-manager >/dev/null 2>&1 || true
    fi
    say "Pronto! Abra pelo menu (Linux Task Manager) ou com: linux-task-manager"
    echo "Para atualizar, rode o mesmo comando de novo. Para remover: sudo apt remove linux-task-manager"
}

if [ "$MODE" = deb ]; then
    [ "$(dpkg --print-architecture)" = amd64 ] || die "o pacote pronto é só para amd64; use --source para compilar."
    command -v curl >/dev/null || die "precisa do curl."
    say "Baixando o pacote ($BRANCH)"
    curl -fsSL "$RAW/$BRANCH/packages/SHA256SUMS" -o "$WORK/SHA256SUMS" || die "não deu para baixar a lista de hashes."
    deb=$(awk '/linux-task-manager_.*_amd64\.deb$/ {print $2; exit}' "$WORK/SHA256SUMS")
    [ -n "$deb" ] || die "nenhum pacote listado em SHA256SUMS."
    curl -fSL --progress-bar "$RAW/$BRANCH/packages/$deb" -o "$WORK/$deb" || die "não deu para baixar $deb."
    say "Conferindo o SHA-256"
    (cd "$WORK" && grep " $deb\$" SHA256SUMS | sha256sum -c -) || die "o hash não confere; o download pode estar corrompido."
    install_deb "$WORK/$deb"
    exit 0
fi

say "Instalando dependências de compilação (apt)"
$SUDO apt-get update -qq
$SUDO apt-get install -y -qq git curl build-essential pkg-config libgtk-4-dev libadwaita-1-dev

pkg-config --atleast-version=4.14 gtk4 || die "precisa do GTK 4.14 ou mais novo (Ubuntu 24.04 / Mint 22)."
pkg-config --atleast-version=1.5 libadwaita-1 || die "precisa da libadwaita 1.5 ou mais nova."

if ! command -v cargo >/dev/null; then
    [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
fi
if ! command -v cargo >/dev/null; then
    say "Instalando o Rust (rustup)"
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    . "$HOME/.cargo/env"
fi
if ! cargo deb --version >/dev/null 2>&1; then
    say "Instalando o cargo-deb (só na primeira vez; leva alguns minutos)"
    cargo install --locked cargo-deb
fi

say "Baixando o código ($BRANCH)"
git clone -q --depth 1 --branch "$BRANCH" "$REPO" "$WORK/src"

say "Compilando (alguns minutos na primeira vez)"
cd "$WORK/src/app"
cargo build --release --workspace
cargo deb -p linux-task-manager --no-build

deb=$(ls -t target/debian/linux-task-manager_*.deb | head -n 1)
install_deb "$deb"
