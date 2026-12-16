#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh
case "$#:${1-}" in
    0:) ;;
    1:--release)
        npm run version:release
        export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}"
        # Avoid shipping absolute checkout and dependency-cache paths.
        source scripts/release-env.sh
        ;;
    *) echo "Usage: $0 [--release]" >&2; exit 2 ;;
esac
npm ci --cache .cache/npm --prefer-offline --no-audit --no-fund
npm run check
npm run build
cargo build --locked --release

# A per-checkout shortcut. Registering it with the desktop is optional.
python3 - <<'PY'
from pathlib import Path
root = Path.cwd()
def argument(path):
    value = str(path).replace('%', '%%')
    for ch in ('\\','"','`','$'):
        value = value.replace(ch, '\\'+ch)
    return '"' + value.replace('\\','\\\\') + '"'
shortcut = root / 'vortaLLum.desktop'
icon = str(root / 'assets/logo.png').replace('\\','\\\\')
shortcut.write_text(f"""[Desktop Entry]
Type=Application
Name=vortaLLum
Comment=Local GGUF models and project assistant
Comment[ru]=Локальные модели GGUF и помощник для работы с проектами
Exec={argument(root / 'vortallum.sh')}
Icon={icon}
Terminal=false
StartupNotify=true
Categories=Development;
""",encoding="utf-8")
shortcut.chmod(0o755)
PY
