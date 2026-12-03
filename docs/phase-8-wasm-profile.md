# Phase 8: browser/WASM FDN profiles

The WASM wrapper exposes the generic Phase 7 profile operations
`evaluateProfile(profileJson, inputs, bindings)` and
`rollProfile(snapshot, profileJson, inputs)`. The profile definition is the
unchanged native Phase 7 JSON serialization described in
[Phase 7 profile Serde](phase-7-fdn-profile-serde.md); this is transport support
for that definition, not a new profile format or evaluator.

## Use

Load the same bare-WASM artifact used by Node and provide the native definition
as text:

```js
import { createFourFaamDiceEngine } from './index.mjs';

const wasmBytes = await (await fetch('/artifact.wasm')).arrayBuffer();
const engine = await createFourFaamDiceEngine(wasmBytes);
const profileJson = await (await fetch('/native-profile.json')).text();
const seed = Uint8Array.from({ length: 32 }, (_, index) => index);
const start = engine.createSnapshot(seed);
const inputs = [{ integer: -(1n << 127n) }];

const sampled = engine.rollProfile(start, profileJson, inputs);
const manual = engine.evaluateProfile(
  profileJson,
  inputs,
  sampled.sampling.raw_values,
);
// Compare manual.evaluation and sampled.evaluation semantically.
```

Keep the native definition as JSON text: do not `JSON.parse` and re-`JSON.stringify`
it in JavaScript. The Rust transport deserializes the original text directly,
which preserves exact native integer tokens (including full-width `u64` fields)
and rejects duplicate fields. A JS parse/re-encode can round wide numbers and
silently erase duplicate object keys before the native strict decoder sees
those bytes. The browser fixture deliberately exercises this path with the
same ordered `2d6` then `1d4` definition as the Node fixture.

Both operations follow declaration order. Supply one input object per input
declaration, with exactly one external tag matching its declared type:
`integer`, `integer_list`, `boolean`, `optional_integer`, or
`optional_integer_range`. Signed `i128` values are `bigint` (including
`-(1n << 127n)`); list elements and range bounds are also `bigint`. Nullable
variants are explicit values, not omitted fields: use e.g.
`{ optional_integer: null }` or `{ optional_integer_range: null }` when absent.
For `evaluateProfile`, `bindings` has one ordered list per sample declaration,
in that same declaration order. `rollProfile` instead samples those declared
pools from its explicit snapshot and returns their ordered raw values.

## JavaScript diagnostics and state

The wrapper's types are in `crates/fourfaam-dice-engine-wasm/js/index.d.mts`.
Profile evaluations expose `ProfileEvaluationResult`; samples expose
`ProfileRollResult`, including typed evaluation and sampling snapshots, FDN
traces and the next RNG snapshot. Exact integers and work/draw/trace counters
in the typed results are `bigint`. The result `schema_version` is numeric `1`,
and the caller-owned identity `version` is a safe numeric `u32`. FDN trace
integer tokens (including versions and structural IDs) are canonical decimal
strings, as documented by `FdnEvaluationTrace`; they are not JavaScript
`Number`s. Nullable and not-yet-evaluated derived values remain distinct.

The web result is a lossless, typed JavaScript diagnostic adaptation, not
native-result JSON interchange: for example, the wrapper changes integer
counters and trace integers into `bigint`/decimal strings. Use the native
Phase 7 definition as input, but do not serialize the web result as though it
were the native Serde snapshot wire format.

There is no implicit RNG. `evaluateProfile` consumes supplied bindings without
sampling; every `rollProfile` call requires a caller-supplied snapshot and
returns its continuation snapshot. No state is retained between calls. A
failed call throws an error (normally `FourFaamWasmError` for a transport/core
failure) and returns no result or next snapshot; the caller's supplied snapshot
is not advanced or mutated. An application can explicitly create initial state
with `createSnapshot` or opt into the separate entropy helper, but profile
rolling never acquires ambient entropy on its own.

## Web resource limits

The web policy is stricter than several native profile hard ceilings. Limits
below come from the WASM transport and its calls into the Rust FDN/profile
engine; the immutable definition's own lower limits also apply.

| Resource | Web limit |
|---|---:|
| UTF-8 request and response envelope | 65,536 bytes each |
| `profileJson` text, before envelope encoding | 32,768 UTF-8 bytes |
| Ordered inputs / sample declarations | 64 inputs / 32 samples |
| Aggregate input-list / manual-binding / sampled values | 256 values each |
| Profile preflight and pure-evaluation work | 100,000 units |
| Evaluation diagnostic-copy budget | 8,192 units |
| Profile sampling FDN logical draws / trace entries | 256 / 4,096 |

The 8,192 evaluation diagnostic budget charges one unit per derived/output
slot and reserves 256 units per list-valued slot. The core profile result
snapshot also has its independent 1,000,000-unit safety ceiling. FDN sampling
uses one shared budget across the profile's ordered sample declarations: its
default work and raw-provider-call caps are 1,000,000 and 100,000 respectively,
while the web layer lowers shared logical draws to 256 and trace entries to
4,096. Core arithmetic, `i128` checks and the profile definition's own limits
remain in force.

The text limit is not a guarantee that every legal text fits in a request: JSON
string escaping and the other envelope fields can make the complete request
exceed 65,536 bytes. Likewise, a large diagnostic/trace response can exceed the
65,536-byte response buffer. These are separate envelope limits; neither input
nor output is silently truncated.
