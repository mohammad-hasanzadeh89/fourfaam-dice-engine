#!/usr/bin/env bash
set -euo pipefail

usage() {
  printf 'Usage: %s <release-wasm-file> <existing-base-directory>\n' "${0##*/}" >&2
}

if (( $# != 2 )); then
  usage
  exit 2
fi

wasm_arg=$1
base_arg=$2
case "$wasm_arg" in
  /*) wasm_file=$wasm_arg ;;
  *) wasm_file=$PWD/$wasm_arg ;;
esac
if [[ ! -f "$wasm_file" || ! -r "$wasm_file" ]]; then
  printf 'Release WASM must be an existing readable regular file: %s\n' "$wasm_arg" >&2
  exit 2
fi
if [[ ! -d "$base_arg" ]]; then
  printf 'Base directory must already exist: %s\n' "$base_arg" >&2
  exit 2
fi
if ! base_dir=$(cd -- "$base_arg" && pwd -P); then
  printf 'Cannot resolve base directory: %s\n' "$base_arg" >&2
  exit 2
fi

for required_command in node cp mkdir mktemp sha256sum sort rm cat dirname cmp; do
  if ! command -v "$required_command" >/dev/null 2>&1; then
    printf 'Required local command not found: %s\n' "$required_command" >&2
    exit 2
  fi
done

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
js_source="$project_root/crates/fourfaam-dice-engine-wasm/js"
notice_source="$project_root/docs/third-party-notices"
license_source="$project_root/LICENSE"
core_license="$project_root/crates/fourfaam-dice-engine/LICENSE"
for required_file in \
  "$js_source/index.mjs" \
  "$js_source/index.d.mts" \
  "$js_source/node-smoke.mjs" \
  "$license_source" \
  "$core_license"; do
  if [[ ! -f "$required_file" || ! -r "$required_file" || -L "$required_file" ]]; then
    printf 'Required local web asset is missing or unreadable: %s\n' "$required_file" >&2
    exit 2
  fi
done
cmp -- "$license_source" "$core_license" || {
  printf 'Root and core crate MIT licenses differ\n' >&2
  exit 1
}
if [[ ! -d "$notice_source" || ! -r "$notice_source" ]]; then
  printf 'Third-party notice directory is missing or unreadable: %s\n' "$notice_source" >&2
  exit 2
fi

umask 077
LC_ALL=C
export LC_ALL
stage_dir=
keep_stage=0
cleanup() {
  local status=$?
  trap - EXIT
  if (( keep_stage == 0 )) && [[ -n "$stage_dir" && -d "$stage_dir" && ! -L "$stage_dir" ]]; then
    local prefix="${base_dir%/}/"
    local leaf
    if [[ "$stage_dir" == "$prefix"* ]]; then
      leaf=${stage_dir#"$prefix"}
      if [[ "$leaf" == fourfaam-web-candidate.* && "$leaf" != */* ]]; then
        if ! rm -rf -- "$stage_dir"; then
          printf 'Warning: could not safely clean failed candidate directory: %s\n' "$stage_dir" >&2
          if (( status == 0 )); then status=1; fi
        fi
      fi
    fi
  fi
  exit "$status"
}
trap cleanup EXIT

# mktemp creates a new, private (mode 0700) direct child; it never reuses a
# caller-provided path. An empty prefix is intentional when base_dir is '/'.
stage_dir=$(mktemp -d -- "${base_dir%/}/fourfaam-web-candidate.XXXXXXXX")

mkdir -- "$stage_dir/third-party-notices"
cp -- "$js_source/index.mjs" "$stage_dir/index.mjs"
cp -- "$js_source/index.d.mts" "$stage_dir/index.d.mts"
cp -- "$license_source" "$stage_dir/LICENSE"
cp -- "$wasm_file" "$stage_dir/fourfaam_dice_engine_wasm.wasm"

# Keep the existing vendored third-party notices and stage the approved
# project LICENSE; do not create npm package metadata.
shopt -s nullglob dotglob
notice_paths=("$notice_source"/*)
shopt -u nullglob dotglob
notice_count=0
manifest_paths=(
  'LICENSE'
  'LOCAL-CANDIDATE.txt'
  'index.d.mts'
  'index.mjs'
  'fourfaam_dice_engine_wasm.wasm'
)
for notice_path in "${notice_paths[@]}"; do
  [[ -f "$notice_path" ]] || continue
  notice_name=${notice_path##*/}
  cp -- "$notice_path" "$stage_dir/third-party-notices/$notice_name"
  manifest_paths+=("third-party-notices/$notice_name")
  notice_count=$((notice_count + 1))
done
if (( notice_count == 0 )); then
  printf 'No existing third-party notice files were found in %s\n' "$notice_source" >&2
  exit 1
fi

cat >"$stage_dir/LOCAL-CANDIDATE.txt" <<'STATUS'
LOCAL VALIDATION CANDIDATE ONLY — NOT AN AUTHORIZED PUBLIC RELEASE.
Project license: MIT; the approved complete LICENSE is included and hashed.
External release gates remain pending; this marker grants no additional rights.
STATUS

# The Node smoke validates import-free WASM and the raw ABI v1 exports, and
# executes the existing public API tests against the staged WASM bytes.
node "$js_source/node-smoke.mjs" "$stage_dir/fourfaam_dice_engine_wasm.wasm" >&2

# node-smoke.mjs imports the source wrapper, so separately load the staged
# wrapper and instantiate it on the staged bytes before accepting the stage.
STAGED_CANDIDATE_DIR="$stage_dir" node --input-type=module >&2 <<'NODE'
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const candidateDir = process.env.STAGED_CANDIDATE_DIR;
assert.ok(candidateDir, 'staged candidate directory is provided');
const wasmPath = resolve(candidateDir, 'fourfaam_dice_engine_wasm.wasm');
const wasmBytes = await readFile(wasmPath);
const stagedModuleUrl = pathToFileURL(resolve(candidateDir, 'index.mjs')).href;
const { createFourFaamDiceEngine } = await import(stagedModuleUrl);
const compiled = await WebAssembly.compile(wasmBytes);
assert.deepEqual(WebAssembly.Module.imports(compiled), [], 'staged WASM is import-free');
const engine = await createFourFaamDiceEngine(wasmBytes);
assert.equal(engine.abiVersion, 1, 'staged wrapper bootstraps the staged WASM ABI v1');
console.error('PASS staged index.mjs bootstraps staged import-free ABI v1 WASM');
NODE

# Hash every payload file in bytewise path order. SHA256SUMS itself is excluded
# (a self-hash would be recursive); all paths are relative to the candidate.
(
  cd -- "$stage_dir"
  printf '%s\n' "${manifest_paths[@]}" | sort | while IFS= read -r relative_path; do
    sha256sum -- "$relative_path"
  done
) >"$stage_dir/SHA256SUMS"
(
  cd -- "$stage_dir"
  sha256sum --check SHA256SUMS
) >&2

keep_stage=1
printf '%s\n' "$stage_dir"
