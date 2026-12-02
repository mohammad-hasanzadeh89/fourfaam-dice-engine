#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
missing=0
for cmd in git rustc cargo rustup pi python3 node npm; do
  if command -v "$cmd" >/dev/null 2>&1; then
    printf '%-10s %s\n' "$cmd" "$(command -v "$cmd")"
  else
    printf 'MISSING: %s\n' "$cmd" >&2
    missing=1
  fi
done
(( missing == 0 )) || exit 1
rustc --version
cargo --version
pi --version
node --version
npm --version
rustup target list --installed
if grep -q '__LUNA_MODEL_ID__' .pi/agents/fourfaam-*.md; then
  echo 'Agent model not pinned. Run scripts/configure-agents.sh first.' >&2
  exit 2
fi
(cd docs/specs && sha256sum -c SHA256SUMS)
cargo metadata --no-deps --format-version 1 >/dev/null
printf '\nPreflight passed. This is not a check of Pi model access, isolation or implemented dice functionality.\n'
