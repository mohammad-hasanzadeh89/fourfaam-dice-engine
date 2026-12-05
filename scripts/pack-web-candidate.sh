#!/usr/bin/env bash
set -euo pipefail

usage() {
  printf 'Usage: %s [--public] <verified-stage-directory> <existing-artifact-base-directory>\n' "${0##*/}" >&2
}

fail() {
  printf 'pack-web-candidate: %s\n' "$*" >&2
  exit 1
}

public_mode=0
if [[ "${1:-}" == --public ]]; then
  public_mode=1
  shift
fi
if (( $# != 2 )); then
  usage
  exit 2
fi

stage_arg=$1
base_arg=$2
if [[ ! -d "$stage_arg" || -L "$stage_arg" ]]; then
  fail "stage must be an existing, non-symlink directory: $stage_arg"
fi
if ! stage_dir=$(cd -- "$stage_arg" && pwd -P); then
  fail "cannot resolve stage directory: $stage_arg"
fi
if [[ ! -d "$base_arg" || -L "$base_arg" ]]; then
  fail "artifact base must be an existing, non-symlink directory: $base_arg"
fi
if ! base_dir=$(cd -- "$base_arg" && pwd -P); then
  fail "cannot resolve artifact base directory: $base_arg"
fi

for required_command in node npm tar sha256sum cmp cp mkdir mktemp rm find dirname env chmod cat; do
  if ! command -v "$required_command" >/dev/null 2>&1; then
    fail "required local command not found: $required_command"
  fi
done

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
js_source="$project_root/crates/fourfaam-dice-engine-wasm/js"
notice_source="$project_root/docs/third-party-notices"
npm_source="$project_root/crates/fourfaam-dice-engine-wasm/npm"
core_manifest="$project_root/crates/fourfaam-dice-engine/Cargo.toml"
core_license="$project_root/crates/fourfaam-dice-engine/LICENSE"
license_source="$project_root/LICENSE"
workspace_manifest="$project_root/Cargo.toml"
notice_names=(
  autocfg-mit.txt
  num-rust-mit.txt
  unicode-ident-1.0.27.txt
  wasm-cargo-mit.txt
  rust-1.100.0-COPYRIGHT-library.html
  rust-1.100.0-Apache-2.0.txt
  rust-1.100.0-MIT.txt
  rust-1.100.0-Unicode-3.0.txt
  rust-1.100.0-LLVM-exception.txt
  rust-1.100.0-compiler-builtins-LICENSE.txt
  rust-1.100.0-provenance.txt
)
declare -A notice_hashes=(
  [autocfg-mit.txt]='2c76ce1dd90ff6c5b7a10ffeeeadf5fa9664d52db005725f00224e803f485032'
  [num-rust-mit.txt]='4828cd839169fcd104fc33f6fba51542b4e85e5e8053dfaa51cc2d5ab73188cd'
  [unicode-ident-1.0.27.txt]='7134bab8c05d4e365e70d20217318a9007625b5b9ec5a2cfcd403d69181fc0af'
  [wasm-cargo-mit.txt]='645c716adf9b37a46251a6e56caa5e0c1ae4e2ef74d8a509b0291d1f9ac5bc0e'
  [rust-1.100.0-COPYRIGHT-library.html]='626556344c12679d7cab2c1aa2ce80de01937b62c2c88c62f0650a469be18799'
  [rust-1.100.0-Apache-2.0.txt]='074e6e32c86a4c0ef8b3ed25b721ca23aca83df277cd88106ef7177c354615ff'
  [rust-1.100.0-MIT.txt]='b85dcd3e453d05982552c52b5fc9e0bdd6d23c6f8e844b984a88af32570b0cc0'
  [rust-1.100.0-Unicode-3.0.txt]='f5062c9a188d81dfe66b56db4182dcf9e4b17c0d9b0d311a8e20b3a1b075c443'
  [rust-1.100.0-LLVM-exception.txt]='e34c58338bd89d43e709e226610d8f32b3e3c47f4ad9a99a8dc1d4ac7842488e'
  [rust-1.100.0-compiler-builtins-LICENSE.txt]='ab6eec6caf0fa5775e411c7a8bc6a45c4ef2956b0980b157ab74fc5cd62a928b'
  [rust-1.100.0-provenance.txt]='7ed08ca488386ddffe03f4baf4b4bc97dd6df3db522f6dda9634e796f237f69d'
)
is_known_notice_name() {
  local candidate=$1 name
  for name in "${notice_names[@]}"; do
    [[ "$candidate" == "$name" ]] && return 0
  done
  return 1
}
for required_file in \
  "$js_source/index.mjs" \
  "$js_source/index.d.mts" \
  "$npm_source/package.json" \
  "$npm_source/package-lock.json" \
  "$npm_source/README.md" \
  "$license_source" \
  "$core_license" \
  "$core_manifest" \
  "$workspace_manifest"; do
  if [[ ! -f "$required_file" || ! -r "$required_file" || -L "$required_file" ]]; then
    fail "required repository file is missing, unreadable, or a symlink: $required_file"
  fi
done
cmp -- "$license_source" "$core_license" || fail 'root and core crate LICENSE bytes differ'
for notice_name in "${notice_names[@]}"; do
  required_file="$notice_source/$notice_name"
  if [[ ! -f "$required_file" || ! -r "$required_file" || -L "$required_file" ]]; then
    fail "required canonical third-party notice is missing, unreadable, or a symlink: $required_file"
  fi
done

umask 077
LC_ALL=C
export LC_ALL
artifact_dir=
work_dir=
keep_artifact=0
cleanup() {
  local status=$?
  trap - EXIT
  if [[ -n "$work_dir" && -d "$work_dir" && ! -L "$work_dir" ]]; then
    if [[ "$work_dir" == "$artifact_dir"/.work.* ]]; then
      if ! rm -rf -- "$work_dir"; then
        printf 'Warning: could not safely clean temporary work directory: %s\n' "$work_dir" >&2
        if (( status == 0 )); then status=1; fi
      fi
    fi
  fi
  if (( keep_artifact == 0 )) && [[ -n "$artifact_dir" && -d "$artifact_dir" && ! -L "$artifact_dir" ]]; then
    local prefix="${base_dir%/}/"
    local leaf
    if [[ "$base_dir" == / ]]; then prefix=/; fi
    if [[ "$artifact_dir" == "$prefix"* ]]; then
      leaf=${artifact_dir#"$prefix"}
      if { (( public_mode == 0 )) && [[ "$leaf" == fourfaam-npm-candidate.* ]]; } || \
         { (( public_mode == 1 )) && [[ "$leaf" == fourfaam-npm-public.* ]]; }; then
        if [[ "$leaf" != */* ]]; then
          if ! rm -rf -- "$artifact_dir"; then
            printf 'Warning: could not safely clean failed artifact directory: %s\n' "$artifact_dir" >&2
            if (( status == 0 )); then status=1; fi
          fi
        fi
      fi
    fi
  fi
  exit "$status"
}
trap cleanup EXIT

artifact_prefix=fourfaam-npm-candidate
if (( public_mode == 1 )); then artifact_prefix=fourfaam-npm-public; fi
artifact_template="${base_dir%/}/${artifact_prefix}.XXXXXXXX"
if [[ "$base_dir" == / ]]; then artifact_template="/${artifact_prefix}.XXXXXXXX"; fi
artifact_dir=$(mktemp -d -- "$artifact_template")
work_dir=$(mktemp -d -- "$artifact_dir/.work.XXXXXXXX")

# P10-C stages have a fixed payload and a fixed notice filename allowlist.
# Treat all manifest paths as data: only these known paths are opened or hashed.
for notice_name in "${notice_names[@]}"; do
  actual_line=$(sha256sum -- "$notice_source/$notice_name")
  actual_digest=${actual_line%% *}
  [[ "$actual_digest" == "${notice_hashes[$notice_name]}" ]] \
    || fail "canonical third-party notice has an unexpected SHA-256: $notice_name"
done
manifest_paths=(
  'LICENSE'
  'LOCAL-CANDIDATE.txt'
  'index.d.mts'
  'index.mjs'
  'fourfaam_dice_engine_wasm.wasm'
)
for notice_name in "${notice_names[@]}"; do
  manifest_paths+=("third-party-notices/$notice_name")
done
for relative_path in \
  'LICENSE' \
  'LOCAL-CANDIDATE.txt' \
  'index.d.mts' \
  'index.mjs' \
  'fourfaam_dice_engine_wasm.wasm' \
  'SHA256SUMS' \
  'third-party-notices'; do
  candidate="$stage_dir/$relative_path"
  if [[ ! -e "$candidate" || -L "$candidate" ]]; then
    fail "stage is missing a required non-symlink path: $relative_path"
  fi
done
if [[ ! -d "$stage_dir/third-party-notices" ]]; then
  fail 'third-party-notices must be a directory'
fi
for relative_path in \
  'LICENSE' \
  'LOCAL-CANDIDATE.txt' \
  'index.d.mts' \
  'index.mjs' \
  'fourfaam_dice_engine_wasm.wasm' \
  'SHA256SUMS'; do
  if [[ ! -f "$stage_dir/$relative_path" || ! -r "$stage_dir/$relative_path" ]]; then
    fail "stage path must be a readable regular file: $relative_path"
  fi
done
for notice_name in "${notice_names[@]}"; do
  path="$stage_dir/third-party-notices/$notice_name"
  if [[ ! -f "$path" || ! -r "$path" || -L "$path" ]]; then
    fail "stage is missing a known readable third-party notice: third-party-notices/$notice_name"
  fi
done

# Reject any extra path, symlink, device, or nested directory in the input
# stage. Inventory is NUL-delimited so path names cannot alter parsing.
find "$stage_dir" -mindepth 1 -print0 >"$work_dir/stage-paths.nul"
while IFS= read -r -d '' candidate; do
  [[ ! -L "$candidate" ]] || fail "stage contains a symlink: ${candidate#"$stage_dir"/}"
  relative_path=${candidate#"$stage_dir"/}
  case "$relative_path" in
    LICENSE|LOCAL-CANDIDATE.txt|index.d.mts|index.mjs|fourfaam_dice_engine_wasm.wasm|SHA256SUMS|third-party-notices)
      ;;
    third-party-notices/*)
      notice_name=${relative_path#third-party-notices/}
      is_known_notice_name "$notice_name" || fail "stage contains an unknown notice path: $relative_path"
      ;;
    *) fail "stage contains an unexpected path: $relative_path" ;;
  esac
  if [[ "$relative_path" == third-party-notices ]]; then
    [[ -d "$candidate" ]] || fail 'third-party-notices is not a directory'
  else
    [[ -f "$candidate" ]] || fail "stage payload is not a regular file: $relative_path"
  fi
done <"$work_dir/stage-paths.nul"

cat >"$work_dir/expected-candidate.txt" <<'STATUS'
LOCAL VALIDATION CANDIDATE ONLY — NOT AN AUTHORIZED PUBLIC RELEASE.
Project license: MIT; the approved complete LICENSE is included and hashed.
External release gates remain pending; this marker grants no additional rights.
STATUS
cmp -- "$work_dir/expected-candidate.txt" "$stage_dir/LOCAL-CANDIDATE.txt" \
  || fail 'stage candidate-status notice does not match the P10-C contract'

# Verify a closed, exact path set without passing the stage's path-controlled
# manifest to sha256sum --check. The digest is compared only to the literal
# known filename currently being visited.
declare -A manifest_seen=()
manifest_line_count=0
while IFS= read -r line || [[ -n "$line" ]]; do
  manifest_line_count=$((manifest_line_count + 1))
  if (( ${#line} < 67 )); then fail 'SHA256SUMS contains a malformed short line'; fi
  digest=${line:0:64}
  separator=${line:64:2}
  relative_path=${line:66}
  [[ "$digest" =~ ^[[:xdigit:]]{64}$ ]] || fail 'SHA256SUMS contains a malformed digest'
  [[ "$separator" == '  ' ]] || fail 'SHA256SUMS has a noncanonical separator'
  case "$relative_path" in
    LICENSE|LOCAL-CANDIDATE.txt|index.d.mts|index.mjs|fourfaam_dice_engine_wasm.wasm)
      ;;
    third-party-notices/*)
      notice_name=${relative_path#third-party-notices/}
      is_known_notice_name "$notice_name" || fail "SHA256SUMS contains an unapproved path: $relative_path"
      ;;
    *) fail "SHA256SUMS contains an unapproved path: $relative_path" ;;
  esac
  [[ -z "${manifest_seen[$relative_path]:-}" ]] || fail "SHA256SUMS repeats a path: $relative_path"
  manifest_seen[$relative_path]=1
  actual_line=$(sha256sum -- "$stage_dir/$relative_path")
  actual_digest=${actual_line%% *}
  [[ "$actual_digest" == "$digest" ]] || fail "SHA-256 mismatch for staged payload: $relative_path"
done <"$stage_dir/SHA256SUMS"
(( manifest_line_count == ${#manifest_paths[@]} )) || fail 'SHA256SUMS does not have the exact expected path count'
for relative_path in "${manifest_paths[@]}"; do
  [[ "${manifest_seen[$relative_path]:-}" == 1 ]] || fail "SHA256SUMS omits a known payload: $relative_path"
done

# Compare all staged non-WASM bytes to the canonical repository assets and
# notices before copying. The WASM is checked again by the packed consumer.
for source_name in index.mjs index.d.mts; do
  cmp -- "$js_source/$source_name" "$stage_dir/$source_name" \
    || fail "staged $source_name differs from the canonical web source"
done
for notice_name in "${notice_names[@]}"; do
  cmp -- "$notice_source/$notice_name" "$stage_dir/third-party-notices/$notice_name" \
    || fail "staged third-party notice differs: $notice_name"
done

package_dir="$work_dir/package"
mkdir -p -- "$package_dir/third-party-notices"
cp -- "$npm_source/package.json" "$package_dir/package.json"
cp -- "$stage_dir/LICENSE" "$package_dir/LICENSE"
cp -- "$npm_source/package-lock.json" "$package_dir/package-lock.json"
cp -- "$npm_source/README.md" "$package_dir/README.md"
if (( public_mode == 0 )); then
  cp -- "$stage_dir/LOCAL-CANDIDATE.txt" "$package_dir/LOCAL-CANDIDATE.txt"
fi
cp -- "$stage_dir/index.mjs" "$package_dir/index.mjs"
cp -- "$stage_dir/index.d.mts" "$package_dir/index.d.mts"
cp -- "$stage_dir/fourfaam_dice_engine_wasm.wasm" "$package_dir/fourfaam_dice_engine_wasm.wasm"
for notice_name in "${notice_names[@]}"; do
  cp -- "$stage_dir/third-party-notices/$notice_name" "$package_dir/third-party-notices/$notice_name"
done

# Check package and lock metadata before invoking npm. The lock remains local
# metadata; the files allowlist and npm pack both exclude it from the archive.
# No source-controlled npm config is copied into the pack directory.
node --input-type=module - "$package_dir" "$npm_source" "$workspace_manifest" "$public_mode" <<'NODE'
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

const [packageDir, npmSource, workspaceManifestPath, publicModeText] = process.argv.slice(2);
const publicMode = publicModeText === '1';
const sourceManifest = JSON.parse(await readFile(join(npmSource, 'package.json'), 'utf8'));
const lock = JSON.parse(await readFile(join(npmSource, 'package-lock.json'), 'utf8'));
const privateFiles = [
  'README.md', 'LICENSE', 'index.mjs', 'index.d.mts', 'fourfaam_dice_engine_wasm.wasm',
  'LOCAL-CANDIDATE.txt', 'third-party-notices/',
];
const publicFiles = [
  'README.md', 'LICENSE', 'index.mjs', 'index.d.mts', 'fourfaam_dice_engine_wasm.wasm',
  'third-party-notices/',
];
const expectedPrivate = {
  name: 'fourfaam-dice-engine',
  version: '0.1.0',
  private: true,
  description: 'Private local validation package for the 4Faam Dice Engine WebAssembly API',
  repository: { type: 'git', url: 'https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine' },
  homepage: 'https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine',
  bugs: { url: 'https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/issues' },
  keywords: ['dice', 'dice-engine', 'fourfaam', 'wasm', 'webassembly', 'typescript'],
  type: 'module',
  main: './index.mjs',
  types: './index.d.mts',
  license: 'MIT',
  exports: { '.': { types: './index.d.mts', import: './index.mjs' }, './wasm': './fourfaam_dice_engine_wasm.wasm' },
  files: privateFiles,
};
assert.deepEqual(sourceManifest, expectedPrivate, 'checked-in manifest is the exact private repository contract');
const expectedLock = {
  name: 'fourfaam-dice-engine', version: '0.1.0', lockfileVersion: 3, requires: true,
  packages: { '': { name: 'fourfaam-dice-engine', version: '0.1.0', license: 'MIT' } },
};
assert.deepEqual(lock, expectedLock, 'checked-in lock is the exact zero-dependency npm v3 contract');
assert.deepEqual(
  await readFile(join(packageDir, 'package-lock.json')),
  await readFile(join(npmSource, 'package-lock.json')),
  'local lock metadata is copied byte-for-byte before npm excludes it from the package',
);

const expectedManifest = structuredClone(expectedPrivate);
if (publicMode) {
  expectedManifest.private = false;
  expectedManifest.description = 'Deterministic dice and mathematical utility library powered by WebAssembly';
  expectedManifest.files = publicFiles;
  expectedManifest.repository.url = 'https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine';
}
const manifestPath = join(packageDir, 'package.json');
let packageManifest = JSON.parse(await readFile(manifestPath, 'utf8'));
assert.deepEqual(packageManifest, expectedPrivate, 'isolated package starts from the checked-in private manifest');
if (publicMode) {
  packageManifest = expectedManifest;
  await writeFile(manifestPath, `${JSON.stringify(packageManifest, null, 2)}\n`, { mode: 0o600 });
  const readmePath = join(packageDir, 'README.md');
  const readme = await readFile(readmePath, 'utf8');
  const lines = readme.split('\n');
  const statusLines = lines.filter((line) => line.startsWith('**Version 0.1.0 — private local validation candidate'));
  assert.equal(statusLines.length, 1, 'source README has one private-candidate status line to derive locally');
  assert.match(statusLines[0], /not an authorized public release/i);
  lines[lines.indexOf(statusLines[0])] = '**Version 0.1.0 — public packaging candidate.** No package is published by these scripts; public release still requires separate authorization.';
  const packagingLines = lines.filter((line) => line.startsWith('These scripts produce and audit a private local candidate;'));
  assert.equal(packagingLines.length, 1, 'source README has one private packaging description to derive locally');
  lines[lines.indexOf(packagingLines[0])] = 'By default these scripts produce a private local candidate; their explicit --public modes prepare and audit a public-release packaging candidate without publishing it. The packer checks the included project and third-party notices, package payload and consumer smoke test. Consult the release record for runtime evidence and remaining gates. The 64 KiB transport can reject results that exceed its fixed response capacity; no distribution is silently truncated.';
  await writeFile(readmePath, lines.join('\n'), { mode: 0o600 });
} else {
  assert.deepEqual(packageManifest, expectedPrivate);
  assert.match(await readFile(join(packageDir, 'README.md'), 'utf8'), /not an authorized public release/i);
}
assert.deepEqual(packageManifest, expectedManifest, 'mode-specific manifest is exact and has no undeclared fields');
const cargoLines = (await readFile(workspaceManifestPath, 'utf8')).split(/\r?\n/);
let inWorkspacePackage = false;
let cargoVersion;
for (const line of cargoLines) {
  if (line.startsWith('[')) {
    inWorkspacePackage = line === '[workspace.package]';
    continue;
  }
  if (inWorkspacePackage) {
    const version = line.match(/^version\\s*=\\s*"([^"]+)"\\s*$/);
    if (version) cargoVersion = version[1];
  }
}
assert.equal(cargoVersion, '0.1.0', 'npm and Cargo versions are synchronized');
console.error(`PASS ${publicMode ? 'public-derived' : 'private'} npm manifest, zero-dependency lock metadata, and Cargo version`);
NODE

# Isolate npm from inherited environment/configuration without reading any
# existing user data. Empty user/global config and a new private cache are
# explicit; npm is run only for local packing with scripts and offline mode.
user_config="$work_dir/empty-user.npmrc"
global_config="$work_dir/empty-global.npmrc"
: >"$user_config"
: >"$global_config"
chmod 600 "$user_config" "$global_config"
mkdir -m 700 -- "$work_dir/home" "$work_dir/cache"
pack_json="$work_dir/npm-pack.json"
pack_stderr="$work_dir/npm-pack.stderr"
(
  cd -- "$work_dir"
  env -i \
    "PATH=$PATH" \
    "HOME=$work_dir/home" \
    "npm_config_userconfig=$user_config" \
    "npm_config_globalconfig=$global_config" \
    "npm_config_cache=$work_dir/cache" \
    "npm_config_offline=true" \
    "npm_config_ignore_scripts=true" \
    npm --offline --ignore-scripts \
      --userconfig "$user_config" \
      --globalconfig "$global_config" \
      --cache "$work_dir/cache" \
      pack --json "$package_dir" --pack-destination "$artifact_dir" \
      >"$pack_json" 2>"$pack_stderr"
) || {
  cat -- "$pack_stderr" >&2
  fail 'offline npm pack failed'
}
if [[ -s "$pack_stderr" ]]; then cat -- "$pack_stderr" >&2; fi

archive="$artifact_dir/fourfaam-dice-engine-0.1.0.tgz"
[[ -f "$archive" && ! -L "$archive" ]] || fail 'npm did not create the expected local archive'
node --input-type=module - "$pack_json" <<'NODE'
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
const [jsonPath] = process.argv.slice(2);
const result = JSON.parse(await readFile(jsonPath, 'utf8'));
assert.equal(result.length, 1);
assert.equal(result[0].name, 'fourfaam-dice-engine');
assert.equal(result[0].version, '0.1.0');
assert.equal(result[0].filename, 'fourfaam-dice-engine-0.1.0.tgz');
assert.equal(result[0].files.some(({ path }) => path === 'package-lock.json'), false);
console.error('PASS npm pack metadata and lockfile exclusion');
NODE

# Validate every archive name against a fixed allowlist before extracting; the
# manifest is never used as an extraction list. package-lock and any unlisted
# material are forbidden.
archive_list="$work_dir/archive-paths.txt"
tar -tzf "$archive" >"$archive_list"
archive_type_list="$work_dir/archive-types.txt"
tar -tvzf "$archive" >"$archive_type_list"
expected_archive_files=(
  'package/package.json'
  'package/README.md'
  'package/LICENSE'
  'package/index.mjs'
  'package/index.d.mts'
  'package/fourfaam_dice_engine_wasm.wasm'
)
if (( public_mode == 0 )); then
  expected_archive_files+=('package/LOCAL-CANDIDATE.txt')
fi
for notice_name in "${notice_names[@]}"; do
  expected_archive_files+=("package/third-party-notices/$notice_name")
done
declare -A archive_seen=()
archive_entry_count=0
while IFS= read -r archive_entry || [[ -n "$archive_entry" ]]; do
  archive_entry_count=$((archive_entry_count + 1))
  case "$archive_entry" in
    package/|package/third-party-notices/)
      ;;
    package/package.json|package/README.md|package/LICENSE|package/index.mjs|package/index.d.mts|package/fourfaam_dice_engine_wasm.wasm)
      ;;
    package/LOCAL-CANDIDATE.txt)
      (( public_mode == 0 )) || fail 'public npm archive contains the private-candidate status marker'
      ;;
    package/third-party-notices/*)
      notice_name=${archive_entry#package/third-party-notices/}
      is_known_notice_name "$notice_name" || fail "npm archive contains an unknown notice path: $archive_entry"
      ;;
    *) fail "npm archive contains an unexpected path: $archive_entry" ;;
  esac
  [[ -z "${archive_seen[$archive_entry]:-}" ]] || fail "archive repeats a path: $archive_entry"
  archive_seen[$archive_entry]=1
done <"$archive_list"
(( archive_entry_count <= ${#expected_archive_files[@]} + 2 )) || fail 'archive has too many entries'
for archive_entry in "${expected_archive_files[@]}"; do
  [[ "${archive_seen[$archive_entry]:-}" == 1 ]] || fail "npm archive omits an expected file: $archive_entry"
done
[[ -z "${archive_seen[package/package-lock.json]:-}" ]] || fail 'npm package lock leaked into the archive'

# Verify archive entry types before extraction, rejecting symlinks, hard links,
# devices, and any type other than the two expected directories and regular files.
archive_type_entry_count=0
while IFS= read -r verbose_entry || [[ -n "$verbose_entry" ]]; do
  archive_type_entry_count=$((archive_type_entry_count + 1))
  archive_type=${verbose_entry:0:1}
  archive_entry=${verbose_entry##* }
  case "$archive_entry" in
    package/|package/third-party-notices/)
      [[ "$archive_type" == d ]] || fail "npm archive path is not a directory: $archive_entry"
      ;;
    package/package.json|package/README.md|package/LICENSE|package/index.mjs|package/index.d.mts|package/fourfaam_dice_engine_wasm.wasm)
      [[ "$archive_type" == - ]] || fail "npm archive path is not a regular file: $archive_entry"
      ;;
    package/LOCAL-CANDIDATE.txt)
      (( public_mode == 0 )) || fail 'public npm archive contains the private-candidate status marker'
      [[ "$archive_type" == - ]] || fail "npm archive path is not a regular file: $archive_entry"
      ;;
    package/third-party-notices/*)
      notice_name=${archive_entry#package/third-party-notices/}
      is_known_notice_name "$notice_name" || fail "npm archive contains an unknown typed notice path: $archive_entry"
      [[ "$archive_type" == - ]] || fail "npm archive path is not a regular file: $archive_entry"
      ;;
    *) fail "npm archive contains an unexpected typed path: $archive_entry" ;;
  esac
done <"$archive_type_list"
(( archive_type_entry_count == archive_entry_count )) || fail 'npm archive type listing differs from its path listing'

consumer_dir="$work_dir/consumer"
consumer_package="$consumer_dir/node_modules/fourfaam-dice-engine"
mkdir -p -- "$consumer_package"
tar -xzf "$archive" -C "$consumer_package" --strip-components=1
consumer_required_files=(package.json README.md LICENSE index.mjs index.d.mts fourfaam_dice_engine_wasm.wasm)
if (( public_mode == 0 )); then consumer_required_files+=(LOCAL-CANDIDATE.txt); fi
for relative_path in "${consumer_required_files[@]}"; do
  path="$consumer_package/$relative_path"
  [[ -f "$path" && ! -L "$path" ]] || fail "extracted archive path is not a regular file: $relative_path"
done
for notice_name in "${notice_names[@]}"; do
  path="$consumer_package/third-party-notices/$notice_name"
  [[ -f "$path" && ! -L "$path" ]] || fail "extracted archive notice is not a regular file: $notice_name"
done
[[ -d "$consumer_package/third-party-notices" && ! -L "$consumer_package/third-party-notices" ]] \
  || fail 'extracted third-party notice directory is missing or unsafe'
cmp -- "$package_dir/package.json" "$consumer_package/package.json" || fail 'packed mode-specific manifest bytes differ'
cmp -- "$package_dir/README.md" "$consumer_package/README.md" || fail 'packed mode-specific README bytes differ'
cmp -- "$license_source" "$stage_dir/LICENSE" || fail 'staged LICENSE differs from the canonical repository license'
cmp -- "$stage_dir/LICENSE" "$consumer_package/LICENSE" || fail 'packed LICENSE bytes differ'
if (( public_mode == 0 )); then
  cmp -- "$stage_dir/LOCAL-CANDIDATE.txt" "$consumer_package/LOCAL-CANDIDATE.txt" || fail 'packed candidate-status bytes differ'
else
  [[ ! -e "$consumer_package/LOCAL-CANDIDATE.txt" ]] || fail 'public consumer contains the private-candidate status marker'
fi
cmp -- "$js_source/index.mjs" "$consumer_package/index.mjs" || fail 'packed JS runtime bytes differ'
cmp -- "$js_source/index.d.mts" "$consumer_package/index.d.mts" || fail 'packed declaration bytes differ'
cmp -- "$stage_dir/fourfaam_dice_engine_wasm.wasm" "$consumer_package/fourfaam_dice_engine_wasm.wasm" || fail 'packed WASM bytes differ'
for notice_name in "${notice_names[@]}"; do
  cmp -- "$notice_source/$notice_name" "$consumer_package/third-party-notices/$notice_name" \
    || fail "packed third-party notice bytes differ: $notice_name"
done

cat >"$consumer_dir/smoke.mjs" <<'NODE'
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { createFourFaamDiceEngine } from 'fourfaam-dice-engine';

const wasmUrl = import.meta.resolve('fourfaam-dice-engine/wasm');
assert.ok(wasmUrl.startsWith('file:'), 'raw WASM subpath resolves to the packed local file');
const bytes = new Uint8Array(await readFile(fileURLToPath(wasmUrl)));
const compiled = await WebAssembly.compile(bytes);
assert.deepEqual(WebAssembly.Module.imports(compiled), [], 'packed WASM is import-free');
const raw = await WebAssembly.instantiate(compiled, {});
assert.equal(raw.exports.fourfaam_wasm_abi_version(), 1, 'raw WASM exposes ABI v1');
const engine = await createFourFaamDiceEngine(bytes);
assert.equal(engine.abiVersion, 1, 'packed ESM wrapper initializes the packed WASM');
assert.equal(
  engine.roundExact({ numerator: 9_007_199_254_740_993n, denominator: 1n }),
  9_007_199_254_740_993n,
  'packed API preserves exact bigint values',
);
console.error('PASS extracted npm consumer ESM import, raw WASM subpath, and ABI v1 smoke');
NODE
(
  cd -- "$consumer_dir"
  node smoke.mjs
)

if command -v tsc >/dev/null 2>&1; then
  cat >"$consumer_dir/type-smoke.mts" <<'TS'
import {
  createFourFaamDiceEngine,
  type ExactRational,
  type FourFaamDiceEngine,
} from 'fourfaam-dice-engine';

const value: ExactRational = { numerator: 1n, denominator: 2n };
const engine: Promise<FourFaamDiceEngine> = createFourFaamDiceEngine(new Uint8Array());
void value;
void engine;
TS
  (
    cd -- "$consumer_dir"
    tsc --noEmit --strict --target ES2022 --module NodeNext \
      --moduleResolution NodeNext --lib ES2022,DOM type-smoke.mts
  )
  printf 'PASS packed TypeScript consumer declarations\n' >&2
else
  printf 'SKIP TypeScript consumer smoke: tsc is unavailable\n' >&2
fi

keep_artifact=1
printf '%s\n' "$archive"
