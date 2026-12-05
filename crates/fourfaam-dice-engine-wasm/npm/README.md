# Private npm package candidate — local validation only

This directory defines the private npm wrapper for the `fourfaam-dice-engine`
0.1.0 WASM/ESM package. The package is licensed under MIT; the complete
approved license text and copyright notice are included as `LICENSE`. This is
a local validation candidate, **not an authorized public release**. Other
release gates remain pending. `private: true` remains an additional guard
against accidental npm publication; it does not change the MIT license terms
or authorize publication.

The manifest is versioned to match the Rust crate. It has no JavaScript
dependencies, exposes the ESM API from `index.mjs` with TypeScript declarations
from `index.d.mts`, and exposes the raw module at
`fourfaam-dice-engine/wasm`. The included third-party notice files must be
retained alongside their applicable materials.

## Build and pack locally

First build the release WASM artifact for `wasm32-unknown-unknown`, then create a
fresh stage with the repository script. For example, from the repository root
with `wasm32-unknown-unknown` installed and an existing private temporary
directory at `$TMPDIR`:

```sh
cargo build --locked --offline --release \
  -p fourfaam-dice-engine-wasm --target wasm32-unknown-unknown
stage=$(scripts/stage-web-candidate.sh \
  target/wasm32-unknown-unknown/release/fourfaam_dice_engine_wasm.wasm \
  "$TMPDIR")
scripts/pack-web-candidate.sh "$stage" "$TMPDIR"
```

The packer revalidates the staged candidate and its SHA-256 manifest, then
packs only the explicit local payload (including `LICENSE`) with scripts
disabled and offline npm settings in a fresh local private artifact directory.
It never installs dependencies or contacts a registry. It prints the path to a
fresh local `.tgz`; it does not publish. The lockfile is for repository
metadata and is intentionally not part of the packed payload (npm excludes
`package-lock.json` from packages).

## Consume and smoke-test the packed files without installing

Extract the local tarball directly into a temporary consumer's package path;
this avoids registry access and does not run an installer:

```sh
mkdir -p "$TMPDIR/consumer/node_modules/fourfaam-dice-engine"
tar -xzf /path/to/fourfaam-dice-engine-0.1.0.tgz \
  -C "$TMPDIR/consumer/node_modules/fourfaam-dice-engine" \
  --strip-components=1
cat >"$TMPDIR/consumer/smoke.mjs" <<'JS'
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { createFourFaamDiceEngine } from 'fourfaam-dice-engine';

const rawWasmUrl = import.meta.resolve('fourfaam-dice-engine/wasm');
const wasmBytes = new Uint8Array(await readFile(fileURLToPath(rawWasmUrl)));
const wasmModule = await WebAssembly.compile(wasmBytes);
assert.deepEqual(WebAssembly.Module.imports(wasmModule), []);
const engine = await createFourFaamDiceEngine(wasmBytes);
assert.equal(engine.abiVersion, 1);
assert.equal(engine.roundExact({ numerator: 9_007_199_254_740_993n, denominator: 1n }),
  9_007_199_254_740_993n);
JS
(cd "$TMPDIR/consumer" && node smoke.mjs)
```

The packer performs an equivalent smoke test against the extracted package. If
`tsc` is already available locally, it also checks a strict TypeScript consumer
against the shipped declarations; no compiler is downloaded or installed.
Node, npm, TypeScript (if present), and WebAssembly runtime support are local
validation tools, not claims about the final supported-platform matrix.
Consult the project release-validation record for open release gates.

## License and contributions

The package's project code is licensed under the MIT License, Copyright (c)
2026 Mohammad Hasanzadeh; the complete text is shipped as `LICENSE` and
referenced by the npm manifest. Contributions accepted into this project are
licensed under these same MIT terms; contributors should submit only material
they have the right to contribute. No separate contributor license agreement
or additional ownership claim is made here.

## Warranty, Liability and Support

Fourfaam Dice Engine is an independently developed open-source software project distributed under the MIT License.

The software is provided on an "AS IS" and "AS AVAILABLE" basis.

- No warranty, guarantee of correctness, or fitness for any particular purpose is provided. No guarantee of reliability is provided.
- No commitment is made to ongoing development, maintenance, technical support, security updates, bug fixes, or backward compatibility.
- The maintainer may modify, discontinue, archive, or cease maintaining the project at any time.
- Users are responsible for independently evaluating, testing, validating, and determining the suitability of the software for their intended applications. Users are also responsible for complying with applicable regulations.
- The software has not been certified for safety-critical, regulated, financial, gambling, medical, or other high-risk applications.
- No service-level agreement or contractual support arrangement is provided.
- Contributions, issue reports, and feature requests may be accepted or declined at the maintainer's discretion.

Nothing in this notice modifies the permissions granted by the MIT License or excludes liability that cannot lawfully be excluded.

All disclaimers in this notice apply only to the extent permitted by applicable law.

See the LICENSE file for the applicable licensing terms.
