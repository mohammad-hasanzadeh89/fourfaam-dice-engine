#!/usr/bin/env bash
set -euo pipefail

fail() { printf 'audit-web-candidate: %s\n' "$*" >&2; exit 1; }
if (( $# != 1 )); then
  printf 'Usage: %s <fourfaam-dice-engine-0.1.0.tgz>\n' "${0##*/}" >&2
  exit 2
fi
for tool in node npm python3 stat cp mkdir mktemp rm chmod env dirname cmp; do
  command -v "$tool" >/dev/null 2>&1 || fail "required local command not found: $tool"
done

case "$1" in /*) input=$1 ;; *) input=$PWD/$1 ;; esac
[[ "${input##*/}" == fourfaam-dice-engine-0.1.0.tgz ]] || fail 'archive filename must be exactly fourfaam-dice-engine-0.1.0.tgz'
[[ -f "$input" && -r "$input" && ! -L "$input" ]] || fail 'input must be a readable regular local archive, not a symlink'
parent=$(cd -- "${input%/*}" && pwd -P) || fail 'cannot resolve archive parent'
input=$parent/fourfaam-dice-engine-0.1.0.tgz
script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
license_source="$project_root/LICENSE"
core_license="$project_root/crates/fourfaam-dice-engine/LICENSE"
[[ -f "$license_source" && -r "$license_source" && ! -L "$license_source" ]] || fail 'canonical repository LICENSE is missing, unreadable, or a symlink'
[[ -f "$core_license" && -r "$core_license" && ! -L "$core_license" ]] || fail 'core crate LICENSE is missing, unreadable, or a symlink'
cmp -- "$license_source" "$core_license" || fail 'root and core crate LICENSE bytes differ'
size=$(stat -c '%s' -- "$input") || fail 'cannot read archive size'
[[ "$size" =~ ^[0-9]+$ ]] && (( size <= 67108864 )) || fail 'archive must be no larger than 64 MiB'

umask 077
work=$(mktemp -d -- "${TMPDIR:-/tmp}/fourfaam-npm-audit.XXXXXXXX") || fail 'cannot create private audit directory'
cleanup() {
  status=$?
  trap - EXIT
  if [[ -d "$work" && ! -L "$work" && "${work##*/}" == fourfaam-npm-audit.* ]]; then
    rm -rf -- "$work" || { printf 'audit-web-candidate: failed to remove private audit directory\n' >&2; (( status != 0 )) || status=1; }
  fi
  exit "$status"
}
trap cleanup EXIT
archive=$work/fourfaam-dice-engine-0.1.0.tgz
cp -- "$input" "$archive" || fail 'cannot snapshot candidate archive'

# Inspect the tar stream without extracting or running any archive content.
# Directories are optional; files are constrained to the candidate layout.
python3 - "$archive" "$work/archive-manifest.json" "$license_source" <<'PY'
import json, sys, tarfile
archive, manifest_out, canonical_license = sys.argv[1:]
with open(canonical_license, "rb") as source:
    approved_license = source.read()
max_file, max_total, max_members = 64 * 1024 * 1024, 128 * 1024 * 1024, 128
seen, total, manifest, license_seen = set(), 0, None, False
try:
    with tarfile.open(archive, mode="r|gz") as tf:
        for count, member in enumerate(tf, 1):
            if count > max_members:
                raise ValueError("too many archive members")
            name = member.name
            if name.startswith("/") or "\\" in name or any(p in ("", ".", "..") for p in name.rstrip("/").split("/")):
                raise ValueError(f"unsafe archive path: {name!r}")
            canonical = name.rstrip("/")
            if name.endswith("/") and not member.isdir():
                raise ValueError(f"regular file has a directory path: {name!r}")
            if canonical in seen:
                raise ValueError(f"duplicate archive path: {name!r}")
            seen.add(canonical)
            if member.isdir():
                if canonical not in ("package", "package/third-party-notices"):
                    raise ValueError(f"unexpected directory: {name!r}")
                continue
            if not member.isreg():
                raise ValueError(f"non-regular archive member: {name!r}")
            if member.size < 0 or member.size > max_file:
                raise ValueError(f"invalid or oversized archive member: {name!r}")
            total += member.size
            if total > max_total:
                raise ValueError("expanded archive exceeds 128 MiB")
            allowed = {
                "package/package.json", "package/README.md", "package/LICENSE",
                "package/LOCAL-CANDIDATE.txt", "package/index.mjs", "package/index.d.mts",
                "package/fourfaam_dice_engine_wasm.wasm",
            }
            notice_prefix = "package/third-party-notices/"
            notice_name = canonical.removeprefix(notice_prefix)
            notice = canonical.startswith(notice_prefix) and notice_name not in ("", ".", "..") and "/" not in notice_name and notice_name.isprintable()
            if canonical not in allowed and not notice:
                raise ValueError(f"unexpected package file (including bundled/dependency content): {name!r}")
            if canonical == "package/LICENSE":
                source = tf.extractfile(member)
                if source is None or source.read(max_file + 1) != approved_license:
                    raise ValueError("package/LICENSE differs byte-for-byte from the approved repository LICENSE")
                license_seen = True
            if canonical == "package/package.json":
                source = tf.extractfile(member)
                if source is None:
                    raise ValueError("cannot read package manifest")
                manifest_bytes = source.read(max_file + 1)
                if len(manifest_bytes) > max_file:
                    raise ValueError("package manifest is oversized")
                manifest = json.loads(manifest_bytes)
    if manifest is None:
        raise ValueError("archive has no package/package.json")
    if not license_seen:
        raise ValueError("archive has no canonical package/LICENSE")
    with open(manifest_out, "w", encoding="utf-8") as out:
        json.dump(manifest, out)
except Exception as exc:
    print(f"audit-web-candidate: invalid or unsafe npm archive: {exc}", file=sys.stderr)
    sys.exit(1)
PY

node --input-type=module - "$work/archive-manifest.json" <<'NODE'
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
const manifest = JSON.parse(await readFile(process.argv[2], 'utf8'));
const check = (pkg, where) => {
  assert.equal(pkg.name, 'fourfaam-dice-engine', `${where}: exact package name`);
  assert.equal(pkg.version, '0.1.0', `${where}: exact package version`);
  assert.equal(pkg.private, true, `${where}: package remains private`);
  assert.equal(pkg.license, 'MIT', `${where}: project package metadata declares MIT`);
  for (const field of ['dependencies', 'devDependencies', 'peerDependencies', 'optionalDependencies',
    'bundledDependencies', 'bundleDependencies', 'peerDependenciesMeta']) {
    assert.equal(Object.hasOwn(pkg, field), false, `${where}: no ${field}`);
  }
};
check(manifest, 'archive manifest');
console.error('PASS archive metadata: private 0.1.0 package, MIT, no dependency/bundle declarations');
NODE

consumer=$work/consumer
mkdir -m 700 -- "$consumer" "$work/home" "$work/cache" "$work/tmp"
user_config=$work/empty-user.npmrc
global_config=$work/empty-global.npmrc
: >"$user_config"; : >"$global_config"
chmod 600 "$user_config" "$global_config"
node --input-type=module - "$consumer/package.json" <<'NODE'
import { writeFile } from 'node:fs/promises';
await writeFile(process.argv[2], JSON.stringify({
  name: 'fourfaam-local-license-audit-consumer', version: '1.0.0', private: true,
  dependencies: { 'fourfaam-dice-engine': 'file:./candidate.tgz' },
}, null, 2) + '\n', { mode: 0o600 });
NODE
cp -- "$archive" "$consumer/candidate.tgz"
npm_bin=$(command -v npm)
run_npm() {
  env -i "PATH=$PATH" "HOME=$work/home" "TMPDIR=$work/tmp" \
    "npm_config_userconfig=$user_config" "npm_config_globalconfig=$global_config" \
    "npm_config_cache=$work/cache" npm_config_offline=true npm_config_ignore_scripts=true \
    npm_config_audit=false npm_config_fund=false npm_config_update_notifier=false CI=true \
    "$npm_bin" --offline --ignore-scripts --no-audit --no-fund \
      --userconfig "$user_config" --globalconfig "$global_config" --cache "$work/cache" "$@"
}
if ! (cd -- "$consumer" && run_npm install >"$work/install.out" 2>"$work/install.err"); then
  cat -- "$work/install.out" "$work/install.err" >&2
  fail 'isolated offline scripts-disabled npm install failed'
fi
cat -- "$work/install.out" "$work/install.err" >&2
installed=$consumer/node_modules/fourfaam-dice-engine/package.json
installed_license=$consumer/node_modules/fourfaam-dice-engine/LICENSE
lock=$consumer/package-lock.json
[[ -f "$installed" && ! -L "$installed" && -f "$installed_license" && ! -L "$installed_license" && -f "$lock" && ! -L "$lock" ]] || fail 'npm install did not produce the package manifest, LICENSE, and consumer lock'
cmp -- "$license_source" "$installed_license" || fail 'installed package LICENSE bytes differ from the approved repository LICENSE'
if ! (cd -- "$consumer" && run_npm ls --all --json >"$work/tree.json" 2>"$work/ls.err"); then
  cat -- "$work/tree.json" "$work/ls.err" >&2
  fail 'npm ls --all --json reported an invalid or incomplete graph'
fi
cat -- "$work/ls.err" >&2

node --input-type=module - "$work/archive-manifest.json" "$installed" "$lock" "$work/tree.json" <<'NODE'
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
const parse = async (path) => JSON.parse(await readFile(path, 'utf8'));
const [archivePath, installedPath, lockPath, treePath] = process.argv.slice(2);
const archived = await parse(archivePath), installed = await parse(installedPath);
const lock = await parse(lockPath), tree = await parse(treePath);
const candidate = 'fourfaam-dice-engine';
for (const [pkg, where] of [[installed, 'installed manifest']]) {
  assert.equal(pkg.name, candidate, `${where}: exact name`);
  assert.equal(pkg.version, '0.1.0', `${where}: exact version`);
  assert.equal(pkg.private, true, `${where}: private`);
  assert.equal(pkg.license, 'MIT', `${where}: installed root package metadata declares MIT`);
  for (const field of ['dependencies', 'devDependencies', 'peerDependencies', 'optionalDependencies',
    'bundledDependencies', 'bundleDependencies', 'peerDependenciesMeta']) {
    assert.equal(Object.hasOwn(pkg, field), false, `${where}: no ${field}`);
  }
}
assert.deepEqual(installed, archived, 'npm installed the audited manifest unchanged');
assert.equal(lock.name, 'fourfaam-local-license-audit-consumer');
assert.equal(lock.version, '1.0.0');
assert.equal(lock.lockfileVersion, 3, 'consumer lockfile is npm v3');
assert.equal(Object.hasOwn(lock, 'dependencies'), false, 'v3 lock uses packages, not legacy dependencies');
assert.deepEqual(Object.keys(lock.packages).sort(), ['', `node_modules/${candidate}`], 'lock contains only consumer and candidate');
assert.deepEqual(Object.keys(lock.packages[''].dependencies ?? {}), [candidate], 'root declares only candidate');
for (const field of ['devDependencies', 'optionalDependencies', 'peerDependencies', 'bundledDependencies']) {
  assert.equal(Object.hasOwn(lock.packages[''], field), false, `lock root has no ${field}`);
}
const locked = lock.packages[`node_modules/${candidate}`];
assert.equal(locked.version, '0.1.0');
assert.equal(locked.license, 'MIT', 'consumer lock preserves the candidate MIT metadata');
for (const field of ['dependencies', 'optionalDependencies', 'peerDependencies', 'devDependencies', 'bundledDependencies']) {
  assert.equal(Object.hasOwn(locked, field), false, `lock candidate has no ${field}`);
}
assert.equal(tree.name, 'fourfaam-local-license-audit-consumer');
assert.deepEqual(Object.keys(tree.dependencies ?? {}), [candidate], 'npm ls has only candidate package');
const node = tree.dependencies[candidate];
assert.equal(node.version, '0.1.0');
assert.equal(node.invalid, undefined);
assert.equal(node.missing, undefined);
assert.deepEqual(Object.keys(node.dependencies ?? {}), [], 'installed candidate has no transitive packages');
assert.deepEqual(tree.problems ?? [], [], 'npm ls reports no missing, invalid, or extraneous nodes');
console.log('PASS npm ls --all --json and v3 lock: one local MIT package node, zero JS dependency packages.');
console.log('PASS installed package declares MIT and its LICENSE bytes match the approved repository LICENSE.');
console.log('npm dependency-license audit: zero third-party npm dependency packages/licenses to review; metadata and byte checks are not legal review or public-release authorization.');
NODE
