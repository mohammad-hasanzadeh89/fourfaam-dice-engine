# Fourfaam Dice Engine — JavaScript / TypeScript

Deterministic dice, exact FDN arithmetic, 4Faam6 rule resolution and probability analysis powered by the Rust engine through WebAssembly. ESM API, TypeScript declarations, explicit RNG snapshots and no third-party JavaScript dependencies.

[Source and documentation](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine) · [Release verification](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/blob/main/docs/release-validation.md)

**Version 0.1.0 — local-validation candidate.** The checked-in package and ordinary pack output are private local-validation material and **not an authorized public release**. A separately derived `--public` tarball is prepared only through the owner-authorized workflow; that preparation does not itself authorize a release. See the release-verification record for gate status; registry publication remains separate and actual publication is owner-only under separate authorization.

## Installation

For either a private local candidate or a public-mode tarball prepared by the owner-authorized workflow, install the archive in a consumer project:

```sh
npm install --offline --ignore-scripts --no-audit --no-fund /path/to/fourfaam-dice-engine-0.1.0.tgz
```

This installs the supplied local file in offline mode, disables package scripts, audit and funding requests, and does not contact a registry. Only after explicit owner authorization and an actual npm registry release, consumers can use `npm install fourfaam-dice-engine@0.1.0`. Registry installation is conditional on that separate release.

## Node.js quick start (ESM)

```js
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { createFourFaamDiceEngine } from 'fourfaam-dice-engine';

const wasmUrl = import.meta.resolve('fourfaam-dice-engine/wasm');
const wasmBytes = new Uint8Array(await readFile(fileURLToPath(wasmUrl)));
const engine = await createFourFaamDiceEngine(wasmBytes);

const seed = Uint8Array.from({ length: 32 }, (_, i) => i);
const initial = engine.createSnapshot(seed);
const dice = engine.rollDice(initial, 4n, 6n);
assert.deepEqual(dice.values, [3n, 2n, 2n, 5n]);
assert.equal(dice.total, 12n);
console.log(dice.values, dice.total); // [3n, 2n, 2n, 5n], 12n

// Reusing the immutable input snapshot reproduces the same roll and next state.
const replayedDice = engine.rollDice(initial, 4n, 6n);
assert.deepEqual(replayedDice.values, dice.values);
assert.equal(replayedDice.total, dice.total);
assert.deepEqual(replayedDice.snapshot, dice.snapshot);

const result = engine.rollExpression(dice.snapshot, '4d6kh3');
console.log(result.value); // exact numerator and denominator (bigint)
const replayedExpression = engine.rollExpression(dice.snapshot, '4d6kh3');
assert.deepEqual(replayedExpression.value, result.value);
assert.deepEqual(replayedExpression.snapshot, result.snapshot);

const pmf = engine.probabilityStandardDice(2n, 6n);
console.log(pmf.rows); // exact masses, no RNG consumed
```

The initial snapshot is immutable input; pass the returned snapshot to continue the sequence. Reuse an earlier snapshot to replay an operation. Exact rational results use `bigint` numerators and denominators.

## Browser use

Load the shipped raw WASM module as an ArrayBuffer or byte array, then pass it to `createFourFaamDiceEngine`. A bundler or static server must make the module available at a URL. See the [transport documentation](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/blob/main/docs/phase-8-wasm-transport.md) and [probability API documentation](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/blob/main/docs/phase-9-probability-wasm.md). The package exposes `fourfaam-dice-engine/wasm` for the raw module.

## Local build and verification

From the repository root, with the WASM target installed and locked dependencies cached, build and pack the default private candidate:

```sh
cargo build --locked --offline --release -p fourfaam-dice-engine-wasm --target wasm32-unknown-unknown
base=$(mktemp -d)
stage=$(scripts/stage-web-candidate.sh target/wasm32-unknown-unknown/release/fourfaam_dice_engine_wasm.wasm "$base")
archive=$(scripts/pack-web-candidate.sh "$stage" "$base")
scripts/audit-web-candidate.sh "$archive"
scripts/check-readme-examples.sh "$archive"
```

The README example guard compiles and executes all six fenced Rust programs from the root and core READMEs. It then installs the supplied tarball into a fresh scripts-disabled, offline npm consumer and executes this README's Node.js quick start against the installed package, including deterministic replay assertions.

With owner authorization, local public-mode candidate preparation may use the same verified stage above; it does not publish or authorize a release. Only actual registry publication is owner-only. Using the public-mode pack/audit interface, the commands are:

```sh
archive=$(scripts/pack-web-candidate.sh --public "$stage" "$base")
scripts/audit-web-candidate.sh --public "$archive"
scripts/check-readme-examples.sh --public "$archive"
```

The public-mode tarball is still installed from its local file with the same `npm install --offline --ignore-scripts --no-audit --no-fund /path/to/fourfaam-dice-engine-0.1.0.tgz` command above. These checks do not read registry credentials, write to a registry, or publish. Consult the release record for runtime evidence and remaining gates. The 64 KiB transport can reject results that exceed its fixed response capacity; no distribution is silently truncated.

## License and contributions

MIT; see the included `LICENSE` and applicable `third-party-notices/`. Contributions accepted into this project are licensed under these same MIT terms; submit only material you have the right to contribute. No separate contributor license agreement or additional ownership claim is made here.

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
