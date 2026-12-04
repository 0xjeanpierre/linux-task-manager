#!/usr/bin/env bash
# Publica o .deb no repositório: gera o pacote (build-deb.sh já roda a suíte
# tests/), copia para packages/, grava packages/SHA256SUMS e atualiza a
# tabela de download do README (entre <!-- deb:begin --> e <!-- deb:end -->).
# Depois é só fazer commit e push.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
RAW="https://raw.githubusercontent.com/0xjeanpierre/linux-task-manager/main"

"$ROOT/app/scripts/build-deb.sh"

src=$(ls -t "$ROOT"/app/target/debian/linux-task-manager_*.deb | head -n 1)
name=$(basename "$src")
mkdir -p "$ROOT/packages"
rm -f "$ROOT"/packages/linux-task-manager_*.deb
cp "$src" "$ROOT/packages/$name"
cd "$ROOT/packages"
sha256sum "$name" > SHA256SUMS

size=$(du -h "$name" | cut -f1)
version=$(dpkg-deb --field "$name" Version)
md5=$(md5sum "$name" | cut -d' ' -f1)
sha1=$(sha1sum "$name" | cut -d' ' -f1)
sha256=$(sha256sum "$name" | cut -d' ' -f1)

table=$(cat <<EOF
<!-- deb:begin -->
| Pacote | Versão | Tamanho |
|---|---|---|
| [\`$name\`]($RAW/packages/$name) | $version | $size |

| Hash | Valor |
|---|---|
| MD5 | \`$md5\` |
| SHA-1 | \`$sha1\` |
| SHA-256 | \`$sha256\` |
<!-- deb:end -->
EOF
)
python3 - "$ROOT/README.md" "$table" <<'PY'
import sys, re
path, table = sys.argv[1], sys.argv[2]
s = open(path).read()
new, n = re.subn(r"<!-- deb:begin -->.*?<!-- deb:end -->", lambda m: table, s, flags=re.S)
if n != 1:
    sys.exit("README sem o bloco <!-- deb:begin --> … <!-- deb:end -->")
open(path, "w").write(new)
PY
echo
echo "Publicado em packages/$name ($size)"
echo "SHA-256 $sha256"
echo "Agora: git add packages README.md && git commit && git push"
