#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
if [[ $# != 1 || ! "$1" =~ ^[a-zA-Z0-9._-]+/[a-zA-Z0-9._:/@+-]+$ ]]; then
  echo 'Usage: bash scripts/configure-agents.sh provider/exact-luna-model-id' >&2
  exit 2
fi
python3 - "$1" <<'PYCODE'
from pathlib import Path
import re, sys
model = sys.argv[1]
for path in sorted(Path('.pi/agents').glob('fourfaam-*.md')):
    source = path.read_text()
    new, n = re.subn(r'^model: .*$', f'model: "{model}"', source, count=1, flags=re.M)
    if n != 1:
        raise SystemExit(f'Missing model field: {path}')
    path.write_text(new)
    print(f'{path}: {model}, max thinking')
PYCODE
