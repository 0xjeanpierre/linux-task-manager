#!/usr/bin/env bash
# Gera o pacote .deb em app/target/debian/ (testes → build release → cargo deb).
# Requisitos: Rust (rustup), cargo-deb (cargo install cargo-deb) e as libs de
# desenvolvimento: sudo apt install libgtk-4-dev libadwaita-1-dev pkg-config build-essential
set -euo pipefail
cd "$(dirname "$0")/.."
command -v cargo >/dev/null || source "$HOME/.cargo/env"

cargo build --release --workspace
# suíte completa (tests/ na raiz): o .deb só sai se tudo passar
../tests/run.sh "$PWD/target/release/linux-task-manager"
cargo deb -p linux-task-manager --no-build

deb=$(ls -t target/debian/linux-task-manager_*.deb | head -n 1)
echo
echo "Pacote: $deb ($(du -h "$deb" | cut -f1))"
dpkg-deb --field "$deb" Package Version Architecture Depends Installed-Size
if command -v lintian >/dev/null; then
    lintian --info "$deb" || true
else
    echo "(lintian não está instalado; para checar o pacote: sudo apt install lintian)"
fi
echo
echo "Para instalar: cp $PWD/$deb /tmp/ && sudo apt install --reinstall /tmp/$(basename "$deb")"
