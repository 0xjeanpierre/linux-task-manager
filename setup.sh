#!/usr/bin/env bash
# Instala (ou atualiza) o Linux Task Manager a partir do código-fonte:
#   curl -sS https://raw.githubusercontent.com/0xjeanpierre/linux-task-manager/main/setup.sh | bash
# Debian / Ubuntu 24.04+ / Linux Mint 22+. Pede a senha (sudo) para instalar
# as dependências e o pacote .deb gerado.
set -euo pipefail

REPO="https://github.com/0xjeanpierre/linux-task-manager.git"
BRANCH="${BRANCH:-main}"

say() { printf '\n\033[1;34m==>\033[0m %s\n' "$*"; }
die() { printf '\n\033[1;31mErro:\033[0m %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = Linux ] || die "só funciona no Linux."
command -v apt-get >/dev/null || die "precisa de um sistema com apt (Debian, Ubuntu, Mint)."
[ "$(id -u)" -ne 0 ] || die "rode como usuário comum (o script usa sudo quando precisa)."

# o sudo pede a senha direto no terminal, mesmo com o script vindo do curl
SUDO="sudo"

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

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
say "Baixando o código ($BRANCH)"
git clone -q --depth 1 --branch "$BRANCH" "$REPO" "$WORK/src"

say "Compilando (alguns minutos na primeira vez)"
cd "$WORK/src/app"
cargo build --release --workspace
cargo deb -p linux-task-manager --no-build

deb=$(ls -t target/debian/linux-task-manager_*.deb | head -n 1)
# o apt (usuário _apt) não lê arquivos de pastas privadas: copia para /tmp
cp "$deb" /tmp/
say "Instalando $(basename "$deb")"
$SUDO apt-get install --reinstall -y "/tmp/$(basename "$deb")"
rm -f "/tmp/$(basename "$deb")"

# reabre a versão nova se a antiga estava aberta
if pkill -f '^/usr/bin/linux-task-manager$' 2>/dev/null; then
    sleep 1
    setsid -f linux-task-manager >/dev/null 2>&1 || true
fi

say "Pronto! Abra pelo menu (Linux Task Manager) ou com: linux-task-manager"
echo "Para atualizar, rode o mesmo comando de novo. Para remover: sudo apt remove linux-task-manager"
