#!/usr/bin/env bash
set -euo pipefail

fail() { printf 'audit-web-candidate: %s\n' "$*" >&2; exit 1; }
public_mode=0
if [[ "${1:-}" == --public ]]; then
  public_mode=1
  shift
fi
if (( $# != 1 )); then
  printf 'Usage: %s [--public] <fourfaam-dice-engine-0.1.0.tgz>\n' "${0##*/}" >&2
  exit 2
fi
archive_arg=$1
for tool in node npm python3 stat cp mkdir mktemp rm chmod env dirname cmp; do
  command -v "$tool" >/dev/null 2>&1 || fail "required local command not found: $tool"
done

case "$archive_arg" in /*) input=$archive_arg ;; *) input=$PWD/$archive_arg ;; esac
[[ "${input##*/}" == fourfaam-dice-engine-0.1.0.tgz ]] || fail 'archive filename must be exactly fourfaam-dice-engine-0.1.0.tgz'
[[ -f "$input" && -r "$input" && ! -L "$input" ]] || fail 'input must be a readable regular local archive, not a symlink'
parent=$(cd -- "${input%/*}" && pwd -P) || fail 'cannot resolve archive parent'
input=$parent/fourfaam-dice-engine-0.1.0.tgz
script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
project_root=$(cd -- "$script_dir/.." && pwd -P)
license_source="$project_root/LICENSE"
core_license="$project_root/crates/fourfaam-dice-engine/LICENSE"
notice_source="$project_root/docs/third-party-notices"
npm_source="$project_root/crates/fourfaam-dice-engine-wasm/npm"
js_source="$project_root/crates/fourfaam-dice-engine-wasm/js"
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
# The exact mode-specific set is required, including every approved notice.
python3 - "$archive" "$work/archive-manifest.json" "$license_source" "$notice_source" "$public_mode" <<'PY'
import hashlib, json, os, sys, tarfile
archive, manifest_out, license_path, notice_dir, public_mode_text = sys.argv[1:]
public_mode = public_mode_text == "1"
notice_hashes = {
    "autocfg-mit.txt": "2c76ce1dd90ff6c5b7a10ffeeeadf5fa9664d52db005725f00224e803f485032",
    "num-rust-mit.txt": "4828cd839169fcd104fc33f6fba51542b4e85e5e8053dfaa51cc2d5ab73188cd",
    "unicode-ident-1.0.27.txt": "7134bab8c05d4e365e70d20217318a9007625b5b9ec5a2cfcd403d69181fc0af",
    "wasm-cargo-mit.txt": "645c716adf9b37a46251a6e56caa5e0c1ae4e2ef74d8a509b0291d1f9ac5bc0e",
    "rust-1.100.0-COPYRIGHT-library.html": "626556344c12679d7cab2c1aa2ce80de01937b62c2c88c62f0650a469be18799",
    "rust-1.100.0-Apache-2.0.txt": "074e6e32c86a4c0ef8b3ed25b721ca23aca83df277cd88106ef7177c354615ff",
    "rust-1.100.0-MIT.txt": "b85dcd3e453d05982552c52b5fc9e0bdd6d23c6f8e844b984a88af32570b0cc0",
    "rust-1.100.0-Unicode-3.0.txt": "f5062c9a188d81dfe66b56db4182dcf9e4b17c0d9b0d311a8e20b3a1b075c443",
    "rust-1.100.0-LLVM-exception.txt": "e34c58338bd89d43e709e226610d8f32b3e3c47f4ad9a99a8dc1d4ac7842488e",
    "rust-1.100.0-compiler-builtins-LICENSE.txt": "ab6eec6caf0fa5775e411c7a8bc6a45c4ef2956b0980b157ab74fc5cd62a928b",
    "rust-1.100.0-provenance.txt": "7ed08ca488386ddffe03f4baf4b4bc97dd6df3db522f6dda9634e796f237f69d",
}
with open(license_path, "rb") as source:
    approved_license = source.read()
notice_bytes = {}
for name, digest in notice_hashes.items():
    path = os.path.join(notice_dir, name)
    with open(path, "rb") as source:
        content = source.read()
    if hashlib.sha256(content).hexdigest() != digest:
        raise SystemExit(f"audit-web-candidate: canonical third-party notice hash changed: {name}")
    notice_bytes[name] = content
base_files = {
    "package/package.json", "package/README.md", "package/LICENSE",
    "package/index.mjs", "package/index.d.mts", "package/fourfaam_dice_engine_wasm.wasm",
}
if not public_mode:
    base_files.add("package/LOCAL-CANDIDATE.txt")
expected_files = base_files | {"package/third-party-notices/" + name for name in notice_hashes}
expected_dirs = {"package", "package/third-party-notices"}
max_file, max_total, max_members = 64 * 1024 * 1024, 128 * 1024 * 1024, 128
seen, files, directories, total, manifest = set(), set(), set(), 0, None
try:
    with tarfile.open(archive, mode="r|gz") as tf:
        for count, member in enumerate(tf, 1):
            if count > max_members:
                raise ValueError("too many archive members")
            name = member.name
            directory_name = name.endswith("/")
            canonical = name[:-1] if directory_name else name
            if name.startswith("/") or "\\" in name or any(p in ("", ".", "..") for p in canonical.split("/")):
                raise ValueError(f"unsafe archive path: {name!r}")
            if canonical in seen:
                raise ValueError(f"duplicate archive path: {name!r}")
            seen.add(canonical)
            if member.isdir():
                if not directory_name or canonical not in expected_dirs:
                    raise ValueError(f"unexpected directory: {name!r}")
                directories.add(canonical)
                continue
            if directory_name or not member.isreg():
                raise ValueError(f"non-regular archive member: {name!r}")
            if member.size < 0 or member.size > max_file:
                raise ValueError(f"invalid or oversized archive member: {name!r}")
            total += member.size
            if total > max_total:
                raise ValueError("expanded archive exceeds 128 MiB")
            if canonical not in expected_files:
                raise ValueError(f"unexpected package file (including bundled/dependency content): {name!r}")
            files.add(canonical)
            source = tf.extractfile(member)
            if source is None:
                raise ValueError(f"cannot read archive member: {name!r}")
            if canonical == "package/LICENSE" and source.read(max_file + 1) != approved_license:
                raise ValueError("package/LICENSE differs byte-for-byte from the approved repository LICENSE")
            if canonical == "package/LOCAL-CANDIDATE.txt":
                approved_status = ("LOCAL VALIDATION CANDIDATE ONLY — NOT AN AUTHORIZED PUBLIC RELEASE.\n"
                    "Project license: MIT; the approved complete LICENSE is included and hashed.\n"
                    "External release gates remain pending; this marker grants no additional rights.\n").encode("utf-8")
                if source.read(max_file + 1) != approved_status:
                    raise ValueError("private candidate status marker differs from its strict contract")
            if canonical.startswith("package/third-party-notices/"):
                notice_name = canonical.removeprefix("package/third-party-notices/")
                if source.read(max_file + 1) != notice_bytes[notice_name]:
                    raise ValueError(f"third-party notice differs byte-for-byte from its approved source: {notice_name}")
            if canonical == "package/package.json":
                manifest_bytes = source.read(max_file + 1)
                if len(manifest_bytes) > max_file:
                    raise ValueError("package manifest is oversized")
                manifest = json.loads(manifest_bytes)
    if files != expected_files:
        raise ValueError(f"archive file set differs from exact {('public' if public_mode else 'private')} contract: missing={sorted(expected_files-files)!r}")
    if directories != expected_dirs:
        raise ValueError(f"archive directory set differs from exact contract: {sorted(directories)!r}")
    if manifest is None:
        raise ValueError("archive has no package/package.json")
    with open(manifest_out, "w", encoding="utf-8") as out:
        json.dump(manifest, out)
except Exception as exc:
    print(f"audit-web-candidate: invalid or unsafe npm archive: {exc}", file=sys.stderr)
    sys.exit(1)
PY

node --input-type=module - "$work/archive-manifest.json" "$npm_source" "$work/expected-readme.md" "$public_mode" <<'NODE'
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
const [archiveManifestPath, npmSource, expectedReadmePath, publicModeText] = process.argv.slice(2);
const publicMode = publicModeText === '1';
const manifest = JSON.parse(await readFile(archiveManifestPath, 'utf8'));
const expectedPrivate = {
  name: 'fourfaam-dice-engine', version: '0.1.0', private: true,
  description: 'Private local validation package for the 4Faam Dice Engine WebAssembly API',
  repository: { type: 'git', url: 'https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine' },
  homepage: 'https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine',
  bugs: { url: 'https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/issues' },
  keywords: ['dice', 'dice-engine', 'fourfaam', 'wasm', 'webassembly', 'typescript'],
  type: 'module', main: './index.mjs', types: './index.d.mts', license: 'MIT',
  exports: { '.': { types: './index.d.mts', import: './index.mjs' }, './wasm': './fourfaam_dice_engine_wasm.wasm' },
  files: ['README.md', 'LICENSE', 'index.mjs', 'index.d.mts', 'fourfaam_dice_engine_wasm.wasm', 'LOCAL-CANDIDATE.txt', 'third-party-notices/'],
};
const repositoryManifest = JSON.parse(await readFile(join(npmSource, 'package.json'), 'utf8'));
assert.deepEqual(repositoryManifest, expectedPrivate, 'repository remains the exact private npm manifest');
const expected = structuredClone(expectedPrivate);
if (publicMode) {
  expected.private = false;
  expected.description = 'Deterministic dice and mathematical utility library powered by WebAssembly';
  expected.files = ['README.md', 'LICENSE', 'index.mjs', 'index.d.mts', 'fourfaam_dice_engine_wasm.wasm', 'third-party-notices/'];
}
assert.deepEqual(manifest, expected, `archive has the exact ${publicMode ? 'public' : 'private'} manifest`);
const expectedLock = {
  name: 'fourfaam-dice-engine', version: '0.1.0', lockfileVersion: 3, requires: true,
  packages: { '': { name: 'fourfaam-dice-engine', version: '0.1.0', license: 'MIT' } },
};
assert.deepEqual(JSON.parse(await readFile(join(npmSource, 'package-lock.json'), 'utf8')), expectedLock,
  'repository lockfile remains exact, npm v3 and dependency-free');
let readme = await readFile(join(npmSource, 'README.md'), 'utf8');
if (!publicMode) assert.match(readme, /not an authorized public release/i, 'private README explicitly disclaims public release authority');
if (publicMode) {
  const lines = readme.split('\n');
  const statusLines = lines.filter((line) => line.startsWith('**Version 0.1.0 — private local validation candidate'));
  assert.equal(statusLines.length, 1);
  assert.match(statusLines[0], /not an authorized public release/i);
  lines[lines.indexOf(statusLines[0])] = '**Version 0.1.0 — public packaging candidate.** No package is published by these scripts; public release still requires separate authorization.';
  const packagingLines = lines.filter((line) => line.startsWith('These scripts produce and audit a private local candidate;'));
  assert.equal(packagingLines.length, 1);
  lines[lines.indexOf(packagingLines[0])] = 'By default these scripts produce a private local candidate; their explicit --public modes prepare and audit a public-release packaging candidate without publishing it. The packer checks the included project and third-party notices, package payload and consumer smoke test. Consult the release record for runtime evidence and remaining gates. The 64 KiB transport can reject results that exceed its fixed response capacity; no distribution is silently truncated.';
  readme = lines.join('\n');
}
await writeFile(expectedReadmePath, readme, { mode: 0o600 });
console.error(`PASS ${publicMode ? 'public' : 'private'} archive manifest, repo/homepage/bugs/keywords, and exact mode contract`);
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
if (( public_mode == 1 )); then
  [[ ! -e "$consumer/node_modules/fourfaam-dice-engine/LOCAL-CANDIDATE.txt" ]] \
    || fail 'public installed package contains the private-candidate status marker'
else
  [[ -f "$consumer/node_modules/fourfaam-dice-engine/LOCAL-CANDIDATE.txt" && ! -L "$consumer/node_modules/fourfaam-dice-engine/LOCAL-CANDIDATE.txt" ]] \
    || fail 'private installed package is missing its candidate status marker'
fi
if ! (cd -- "$consumer" && run_npm ls --all --json >"$work/tree.json" 2>"$work/ls.err"); then
  cat -- "$work/tree.json" "$work/ls.err" >&2
  fail 'npm ls --all --json reported an invalid or incomplete graph'
fi
cat -- "$work/ls.err" >&2

cmp -- "$work/expected-readme.md" "$consumer/node_modules/fourfaam-dice-engine/README.md" \
  || fail 'installed package README differs from the exact mode-specific README'
cmp -- "$js_source/index.mjs" "$consumer/node_modules/fourfaam-dice-engine/index.mjs" \
  || fail 'installed package ESM differs from the canonical repository runtime'
cmp -- "$js_source/index.d.mts" "$consumer/node_modules/fourfaam-dice-engine/index.d.mts" \
  || fail 'installed package declarations differ from the canonical repository declarations'
node --input-type=module - "$work/archive-manifest.json" "$installed" "$lock" "$work/tree.json" "$public_mode" "$consumer/node_modules/fourfaam-dice-engine" "$notice_source" <<'NODE'
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
const parse = async (path) => JSON.parse(await readFile(path, 'utf8'));
const [archivePath, installedPath, lockPath, treePath, publicModeText, packageDir, noticeDir] = process.argv.slice(2);
const publicMode = publicModeText === '1';
const archived = await parse(archivePath), installed = await parse(installedPath);
const lock = await parse(lockPath), tree = await parse(treePath);
const candidate = 'fourfaam-dice-engine';
assert.equal(installed.private, !publicMode, 'installed package private status matches the selected explicit mode');
assert.equal(installed.license, 'MIT', 'installed root package metadata declares MIT');
for (const field of ['dependencies', 'devDependencies', 'peerDependencies', 'optionalDependencies',
  'bundledDependencies', 'bundleDependencies', 'peerDependenciesMeta']) {
  assert.equal(Object.hasOwn(installed, field), false, `installed manifest has no ${field}`);
}
assert.deepEqual(installed, archived, 'npm installed the audited manifest unchanged');
for (const name of [
  'autocfg-mit.txt', 'num-rust-mit.txt', 'unicode-ident-1.0.27.txt', 'wasm-cargo-mit.txt',
  'rust-1.100.0-COPYRIGHT-library.html', 'rust-1.100.0-Apache-2.0.txt', 'rust-1.100.0-MIT.txt',
  'rust-1.100.0-Unicode-3.0.txt', 'rust-1.100.0-LLVM-exception.txt',
  'rust-1.100.0-compiler-builtins-LICENSE.txt', 'rust-1.100.0-provenance.txt',
]) {
  assert.deepEqual(await readFile(join(packageDir, 'third-party-notices', name)),
    await readFile(join(noticeDir, name)), `installed notice ${name} retains canonical bytes and provenance`);
}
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
console.log(`PASS ${publicMode ? 'public' : 'private'} npm ls --all --json and v3 lock: one local MIT package node, zero JS dependency packages.`);
console.log('PASS installed package declares MIT and its LICENSE bytes match the approved repository LICENSE.');
console.log('npm dependency-license audit: zero third-party npm dependency packages/licenses to review; metadata and byte checks are not legal review or public-release authorization.');
NODE
