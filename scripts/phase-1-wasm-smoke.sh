#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
export CARGO_NET_OFFLINE=true

if ! rustup target list --installed | grep -Fxq 'wasm32-unknown-unknown'; then
  echo 'wasm32-unknown-unknown is not installed; install it explicitly before running this smoke test.' >&2
  exit 2
fi
command -v node >/dev/null || { echo 'Node.js is required to execute the bare WASM module.' >&2; exit 2; }

tmp_dir="$(mktemp -d)"
trap 'rm -rf -- "$tmp_dir"' EXIT
native_report="$tmp_dir/native-report.txt"

cargo run --quiet --locked --package fourfaam-dice-engine --example phase_1_wasm_smoke >"$native_report"
cargo rustc --quiet --locked --package fourfaam-dice-engine \
  --example phase_1_wasm_smoke \
  --target wasm32-unknown-unknown \
  --release \
  -- \
  -C panic=abort \
  -C link-arg=--no-entry \
  -C link-arg=--export=phase1_wasm_smoke_report_len \
  -C link-arg=--export=phase1_wasm_smoke_report_byte

wasm_module='target/wasm32-unknown-unknown/release/examples/phase_1_wasm_smoke.wasm'
if [[ ! -f "$wasm_module" ]]; then
  echo "expected WASM artifact was not produced: $wasm_module" >&2
  exit 1
fi
node scripts/phase-1-wasm-smoke.mjs "$native_report" "$wasm_module"
