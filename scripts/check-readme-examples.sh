#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat >&2 <<USAGE
Usage: ${0##*/} [--public] <fourfaam-dice-engine-0.1.0.tgz>

The default expects the private local candidate; --public expects an owner-prepared
public-mode tarball. The tarball is installed from its local path in an isolated,
offline npm consumer. No registry command is run.
USAGE
}

fail() {
  printf 'check-readme-examples: %s\n' "$*" >&2
  exit 1
}

mode=private
if (( $# > 0 )) && [[ "$1" == --public ]]; then
  mode=public
  shift
fi
if (( $# != 1 )); then
  usage
  exit 2
fi

for required_command in cargo node npm python3 stat cmp mkdir mktemp rm chmod env dirname; do
  command -v "$required_command" >/dev/null 2>&1 || fail "required local command not found: $required_command"
done

case "$1" in
  /*) archive_arg=$1 ;;
  *) archive_arg=$PWD/$1 ;;
esac
[[ "${archive_arg##*/}" == fourfaam-dice-engine-0.1.0.tgz ]] \
  || fail 'archive filename must be exactly fourfaam-dice-engine-0.1.0.tgz'
[[ -f "$archive_arg" && -r "$archive_arg" && ! -L "$archive_arg" ]] \
  || fail 'candidate must be a readable regular local archive, not a symlink'
archive_parent=$(cd -- "${archive_arg%/*}" && pwd -P) || fail 'cannot resolve archive parent'
archive=$archive_parent/fourfaam-dice-engine-0.1.0.tgz

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
root_readme=$project_root/README.md
core_readme=$project_root/crates/fourfaam-dice-engine/README.md
npm_readme=$project_root/crates/fourfaam-dice-engine-wasm/npm/README.md
core_manifest=$project_root/crates/fourfaam-dice-engine/Cargo.toml
license=$project_root/LICENSE
core_license=$project_root/crates/fourfaam-dice-engine/LICENSE
notices=$project_root/docs/third-party-notices
for source in "$root_readme" "$core_readme" "$npm_readme" "$core_manifest" "$license" "$core_license"; do
  [[ -f "$source" && -r "$source" && ! -L "$source" ]] || fail "required readable non-symlink source is missing: $source"
done
cmp -- "$license" "$core_license" || fail 'root and core crate LICENSE bytes differ'
[[ -d "$notices" && ! -L "$notices" ]] || fail 'canonical third-party notice directory is missing or a symlink'

umask 077
scratch_parent=${TMPDIR:-/tmp}
[[ -d "$scratch_parent" && ! -L "$scratch_parent" ]] || fail 'TMPDIR must be an existing non-symlink directory'
work=$(mktemp -d -- "${scratch_parent%/}/fourfaam-readme-examples.XXXXXXXX") \
  || fail 'cannot create fresh private temporary directory'
cleanup() {
  local status=$?
  trap - EXIT
  if [[ -d "$work" && ! -L "$work" && "${work##*/}" == fourfaam-readme-examples.* ]]; then
    rm -rf -- "$work" || {
      printf 'check-readme-examples: failed to remove temporary directory: %s\n' "$work" >&2
      (( status != 0 )) || status=1
    }
  fi
  exit "$status"
}
trap cleanup EXIT

check_archive_size() {
  local path=$1 label=$2 size
  size=$(stat -c '%s' -- "$path") || fail "cannot read $label archive size"
  [[ "$size" =~ ^[0-9]+$ ]] && (( size <= 67108864 )) \
    || fail "$label archive must be no larger than 64 MiB"
}

# Snapshot the caller-owned input once, privately, before validation. All later
# inspection and installation use these bytes rather than rereading the path.
check_archive_size "$archive" 'original candidate'
validated_archive=$work/fourfaam-dice-engine-0.1.0.tgz
cp -- "$archive" "$validated_archive" || fail 'cannot snapshot candidate archive'
chmod 600 -- "$validated_archive" || fail 'cannot secure candidate archive snapshot'
[[ -f "$validated_archive" && ! -L "$validated_archive" ]] \
  || fail 'candidate snapshot is not a regular non-symlink archive'
check_archive_size "$validated_archive" 'candidate snapshot'

examples_dir=$work/examples
cargo_dir=$work/rust-consumer
mkdir -m 700 -- "$examples_dir" "$cargo_dir" "$cargo_dir/src" "$cargo_dir/src/bin"

# Extract the literal fenced blocks in the READMEs. The tested snippets are not
# copied into this script; a changed/missing block causes the guard to fail.
python3 - "$root_readme" "$core_readme" "$npm_readme" "$examples_dir" <<'PY'
import re
import sys
from pathlib import Path

root_readme, core_readme, npm_readme, out_dir = map(Path, sys.argv[1:])

def fenced(path: Path, language: str):
    lines = path.read_text(encoding="utf-8").splitlines()
    found = []
    opening = None
    body = []
    for number, line in enumerate(lines, 1):
        if opening is None:
            match = re.match(r"^(`{3,}|~{3,})(.*)$", line)
            if match:
                fence, info = match.groups()
                opening = (fence[0], len(fence), number)
                body = []
                label = info.strip().split(None, 1)[0] if info.strip() else ""
                opening = (*opening, label)
        else:
            fence_char, fence_length, start_line, label = opening
            if re.fullmatch(re.escape(fence_char) + r"{" + str(fence_length) + r",}[ \t]*", line):
                if label == language:
                    found.append("\n".join(body) + "\n")
                opening = None
                body = []
            else:
                body.append(line)
    if opening is not None:
        raise SystemExit(f"{path}:{opening[2]}: unterminated fenced block")
    return found

out_dir.mkdir(parents=True, exist_ok=True)
for prefix, readme in (("root", root_readme), ("core", core_readme)):
    blocks = fenced(readme, "rust")
    if len(blocks) != 3:
        raise SystemExit(f"{readme}: expected exactly three executable ```rust blocks; found {len(blocks)}")
    for index, code in enumerate(blocks, 1):
        if "fn main" not in code:
            raise SystemExit(f"{readme}: Rust block {index} is not a standalone main program")
        (out_dir / f"{prefix}-{index}.rs").write_text(code, encoding="utf-8")

js_blocks = fenced(npm_readme, "js")
if len(js_blocks) != 1:
    raise SystemExit(f"{npm_readme}: expected exactly one executable ```js block; found {len(js_blocks)}")
(out_dir / "npm-quick-start.mjs").write_text(js_blocks[0], encoding="utf-8")
print("Extracted 6 Rust programs and the npm README Node.js quick start directly from fenced README blocks.")
PY

# Build a temporary consumer manifest that points to the checked-out core crate.
# Generate its lockfile in offline mode, then compile and run only with --locked
# and --offline. The target directory is also fresh and private.
python3 - "$core_manifest" "$cargo_dir/Cargo.toml" "$examples_dir" <<'PY'
import json
import sys
from pathlib import Path

core_manifest, manifest_path, examples_dir = map(Path, sys.argv[1:])
core_dir = core_manifest.parent.resolve()
lines = [
    '[package]',
    'name = "fourfaam-readme-examples"',
    'version = "0.0.0"',
    'edition = "2024"',
    '',
    '[dependencies]',
    f'fourfaam-dice-engine = {{ path = {json.dumps(str(core_dir))}, features = ["probability"] }}',
    '',
]
for prefix in ("root", "core"):
    for index in range(1, 4):
        name = f"{prefix}-{index}"
        source = (examples_dir / f"{name}.rs").resolve()
        lines.extend((
            '[[bin]]',
            f'name = {json.dumps(name)}',
            f'path = {json.dumps(str(source))}',
            '',
        ))
manifest_path.write_text("\n".join(lines), encoding="utf-8")
PY

export CARGO_TARGET_DIR=$work/cargo-target
cargo generate-lockfile --offline --manifest-path "$cargo_dir/Cargo.toml"
cargo build --bins --locked --offline --manifest-path "$cargo_dir/Cargo.toml"
for example in root-1 root-2 root-3 core-1 core-2 core-3; do
  printf 'Running Rust README example: %s\n' "$example"
  cargo run --quiet --bin "$example" --locked --offline --manifest-path "$cargo_dir/Cargo.toml"
done

# Inspect the supplied archive without extracting archive-controlled paths or
# invoking its package scripts. This verifies the actual installed package has
# no registry dependencies and contains the approved README, project license,
# and each repository notice before npm is asked to install it.
python3 - "$validated_archive" "$mode" "$npm_readme" "$license" "$notices" "$work/archive-manifest.json" <<'PY'
import json
import sys
import tarfile
from pathlib import Path

archive, mode, readme_path, license_path, notices_dir, manifest_path = sys.argv[1:]
readme_path, license_path, notices_dir, manifest_path = map(Path, (readme_path, license_path, notices_dir, manifest_path))
with readme_path.open('rb') as f:
    approved_readme = f.read()
with license_path.open('rb') as f:
    approved_license = f.read()
notice_bytes = {}
for path in notices_dir.iterdir():
    if path.is_file() and not path.is_symlink():
        notice_bytes[path.name] = path.read_bytes()
if not notice_bytes:
    raise SystemExit('canonical notice directory contains no regular files')

allowed_files = {
    'package/package.json', 'package/README.md', 'package/LICENSE',
    'package/LOCAL-CANDIDATE.txt', 'package/index.mjs', 'package/index.d.mts',
    'package/fourfaam_dice_engine_wasm.wasm',
}
notice_prefix = 'package/third-party-notices/'
seen, file_data, total, manifest = set(), {}, 0, None
max_file, max_total, max_members = 64 * 1024 * 1024, 128 * 1024 * 1024, 128
try:
    with tarfile.open(archive, mode='r|gz') as tf:
        for count, member in enumerate(tf, 1):
            if count > max_members:
                raise ValueError('too many archive members')
            name = member.name
            if name.startswith('/') or '\\' in name:
                raise ValueError(f'unsafe archive path: {name!r}')
            canonical = name.rstrip('/')
            parts = canonical.split('/')
            if any(part in ('', '.', '..') for part in parts):
                raise ValueError(f'unsafe archive path: {name!r}')
            if canonical in seen:
                raise ValueError(f'duplicate archive path: {name!r}')
            seen.add(canonical)
            if member.isdir():
                if canonical not in ('package', 'package/third-party-notices'):
                    raise ValueError(f'unexpected directory: {name!r}')
                continue
            if not member.isreg():
                raise ValueError(f'non-regular archive member: {name!r}')
            if member.size < 0 or member.size > max_file:
                raise ValueError(f'invalid or oversized archive member: {name!r}')
            total += member.size
            if total > max_total:
                raise ValueError('expanded archive exceeds 128 MiB')
            notice_name = canonical.removeprefix(notice_prefix)
            is_notice = canonical.startswith(notice_prefix) and notice_name in notice_bytes
            if canonical not in allowed_files and not is_notice:
                raise ValueError(f'unexpected package file: {name!r}')
            source = tf.extractfile(member)
            if source is None:
                raise ValueError(f'cannot read archive file: {name!r}')
            payload = source.read(max_file + 1)
            if len(payload) != member.size:
                raise ValueError(f'archive member size mismatch: {name!r}')
            if canonical == 'package/package.json':
                manifest = json.loads(payload)
            elif canonical == 'package/README.md':
                if payload != approved_readme:
                    raise ValueError('packed README differs byte-for-byte from the source README')
            elif canonical == 'package/LICENSE':
                if payload != approved_license:
                    raise ValueError('packed LICENSE differs byte-for-byte from the approved root LICENSE')
            elif is_notice:
                if payload != notice_bytes[notice_name]:
                    raise ValueError(f'packed third-party notice differs: {notice_name}')
            file_data[canonical] = payload
except Exception as exc:
    print(f'check-readme-examples: invalid or unsafe npm archive: {exc}', file=sys.stderr)
    sys.exit(1)

required = {
    'package/package.json', 'package/README.md', 'package/LICENSE',
    'package/index.mjs', 'package/index.d.mts', 'package/fourfaam_dice_engine_wasm.wasm',
}
if not required.issubset(file_data):
    raise SystemExit(f'archive omits required package paths: {sorted(required - file_data.keys())}')
if not set(f'package/third-party-notices/{name}' for name in notice_bytes).issubset(file_data):
    raise SystemExit('archive omits one or more canonical third-party notices')
if mode == 'private' and 'package/LOCAL-CANDIDATE.txt' not in file_data:
    raise SystemExit('private archive omits LOCAL-CANDIDATE.txt')
if manifest is None:
    raise SystemExit('archive has no package/package.json')
if manifest.get('name') != 'fourfaam-dice-engine' or manifest.get('version') != '0.1.0':
    raise SystemExit('archive metadata has an unexpected npm package name or version')
if manifest.get('type') != 'module' or manifest.get('license') != 'MIT':
    raise SystemExit('archive must be an MIT-licensed ESM package')
if manifest.get('exports', {}).get('./wasm') != './fourfaam_dice_engine_wasm.wasm':
    raise SystemExit('archive does not export its raw WASM subpath as documented')
if mode == 'private' and manifest.get('private') is not True:
    raise SystemExit('private mode requires package metadata private: true')
if mode == 'public' and manifest.get('private') is True:
    raise SystemExit('public mode cannot install package metadata private: true')
for field in (
    'dependencies', 'devDependencies', 'peerDependencies', 'optionalDependencies',
    'bundledDependencies', 'bundleDependencies', 'peerDependenciesMeta', 'scripts',
):
    if field in manifest:
        raise SystemExit(f'archive metadata unexpectedly declares {field}')

manifest_path.write_text(json.dumps(manifest), encoding='utf-8')
print(f'Validated {mode} tarball metadata and exact README, MIT LICENSE, and third-party notices.')
PY

# Make a new consumer and install only the supplied local tarball. npm receives
# a clean environment, empty user/global config, a fresh cache, offline mode,
# and scripts-disabled flags; no registry credentials are read or registry is
# contacted. The README program is then executed from this installed package.
consumer=$work/npm-consumer
mkdir -m 700 -- "$consumer" "$work/npm-home" "$work/npm-cache" "$work/npm-tmp"
user_config=$work/empty-user.npmrc
global_config=$work/empty-global.npmrc
: >"$user_config"
: >"$global_config"
chmod 600 "$user_config" "$global_config"
# Recheck both the caller's original and the validated private snapshot before
# copying. npm installs only the exact snapshot whose contents passed above.
check_archive_size "$archive" 'original candidate'
check_archive_size "$validated_archive" 'validated snapshot'
cp -- "$validated_archive" "$consumer/candidate.tgz"
node_bin=$(command -v node)
npm_bin=$(command -v npm)
node_clean() {
  env -i "PATH=$PATH" "HOME=$work/npm-home" "TMPDIR=$work/npm-tmp" \
    "NODE_PATH=" "$node_bin" "$@"
}
npm_clean() {
  env -i "PATH=$PATH" "HOME=$work/npm-home" "TMPDIR=$work/npm-tmp" \
    "npm_config_userconfig=$user_config" "npm_config_globalconfig=$global_config" \
    "npm_config_cache=$work/npm-cache" npm_config_offline=true \
    npm_config_ignore_scripts=true npm_config_audit=false npm_config_fund=false \
    npm_config_update_notifier=false CI=true \
    "$npm_bin" --offline --ignore-scripts --no-audit --no-fund \
      --userconfig "$user_config" --globalconfig "$global_config" \
      --cache "$work/npm-cache" "$@"
}
node_clean --input-type=module - "$consumer/package.json" <<'NODE'
import { writeFile } from 'node:fs/promises';
await writeFile(process.argv[2], JSON.stringify({
  name: 'fourfaam-readme-examples-consumer',
  version: '1.0.0',
  private: true,
  dependencies: { 'fourfaam-dice-engine': 'file:./candidate.tgz' },
}, null, 2) + '\n', { mode: 0o600 });
NODE
if ! (cd -- "$consumer" && npm_clean install); then
  fail 'isolated offline scripts-disabled installation of the local candidate failed'
fi
installed=$consumer/node_modules/fourfaam-dice-engine/package.json
[[ -f "$installed" && ! -L "$installed" ]] || fail 'npm did not install the candidate package'
node_clean --input-type=module - "$work/archive-manifest.json" "$installed" "$consumer/node_modules" "$consumer/package-lock.json" <<'NODE'
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
const [archiveManifestPath, installedManifestPath, modulesPath, lockPath] = process.argv.slice(2);
const expected = JSON.parse(await readFile(archiveManifestPath, 'utf8'));
const installed = JSON.parse(await readFile(installedManifestPath, 'utf8'));
const lock = JSON.parse(await readFile(lockPath, 'utf8'));
assert.deepEqual(installed, expected, 'npm installed the audited tarball manifest unchanged');
assert.deepEqual((await readdir(modulesPath)).filter(name => !name.startsWith('.')),
  ['fourfaam-dice-engine'], 'consumer has only the documented package');
assert.deepEqual(Object.keys(lock.packages).sort(), ['', 'node_modules/fourfaam-dice-engine'],
  'consumer lock contains only the root and local package');
console.log('PASS isolated npm install: one local package, no dependency packages.');
NODE
cp -- "$examples_dir/npm-quick-start.mjs" "$consumer/readme-quick-start.mjs"
printf 'Executing Node.js README quick start from the installed %s tarball.\n' "$mode"
(cd -- "$consumer" && node_clean "$consumer/readme-quick-start.mjs")
printf 'PASS all six Rust README programs and the installed npm README quick start (%s mode).\n' "$mode"
