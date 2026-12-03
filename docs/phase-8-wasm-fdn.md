# Phase 8-C — FDN through the host-neutral WASM binding

This note specifies the FDN v1 surface added to the Phase 8 WASM wrapper. It
complements [Phase 8-B dice and portable state](phase-8-wasm-dice-state.md),
which documents the explicit ChaCha8 snapshot and standard-dice API. The
wrapper calls the existing core FDN parser, canonical formatter and evaluator;
it does not implement a second parser, evaluator, trace recorder, or RNG.

## JavaScript API

`js/index.mjs` exports `createFourFaamDiceEngine`,
`FourFaamWasmError`, and `toPortableSnapshot`; the declaration file is
`js/index.d.mts`. The host-neutral `FourFaamDiceEngine` instance provides:

- `roundExact(value, config?)`: exact `bigint` rational rounding (Phase 8-A).
- `createSnapshot(seed: Uint8Array, stream?: bigint)`,
  `validateSnapshot(snapshot)`, and
  `rollDice(snapshot, count: bigint, sides: bigint)`: explicit-state Phase 8-B
  snapshot and universal numeric-dice operations.
- `formatExpression(source: string): string`: parse and canonically format FDN
  v1 without consuming random state.
- `rollExpression(snapshot, source: string): ExpressionRoll`: evaluate FDN v1
  from the supplied snapshot, returning exact result, next snapshot, usage and
  a flat trace.

The FDN methods are synchronous once the engine instance has been created.
For example:

```js
const engine = await createFourFaamDiceEngine(wasmBytes);
const seed = Uint8Array.from({ length: 32 }, (_, index) => index);
const initial = engine.createSnapshot(seed);
const result = engine.rollExpression(initial, '4d6ro2kh3+1/3');
// result.value is { numerator: 43n, denominator: 3n }.
const continuation = engine.rollExpression(result.snapshot, '2d6');
// continuation.value is { numerator: 10n, denominator: 1n }.
```

`formatExpression` returns the core canonical spelling, not a rewritten
interpretation. FDN parse/evaluation rules and notation belong to the core and
are documented in the Phase 2 FDN grammar/evaluation notes and technical
specification v3. No profile, AST editing, arbitrary scripting, entropy, or
probability API is part of this binding.

At the typed JavaScript boundary, the primary exact rational is
`{ numerator: bigint, denominator: bigint }`; the returned snapshot is a
`RngSnapshot`; `budget_usage` and `trace_usage.entries` use `bigint`; and the
embedded flat trace uses `FdnEvaluationTrace`/`FdnTraceJsonValue`. Trace integer
fields are strings, not JavaScript numbers. A `FourFaamWasmError` has stable
`code` and `message` properties and an optional `span: SourceSpan` for parse
errors. Source-span offsets are safe JavaScript numbers because they are
bounded byte offsets, not arbitrary mathematical integer values.

## Strict ABI v1 operations

The transport is UTF-8 JSON with `abi_version: 1` and an operation-keyed strict
schema. Unknown and duplicate fields are rejected; an operation cannot accept
fields from another operation. The JavaScript adapter builds those requests,
checks response shapes, and converts wide values without passing them through
`Number`. FDN operations are:

```json
{"abi_version":1,"op":"format_expression","source":"  2d6 + 1 / 3  "}
```

A successful formatting result is
`{"abi_version":1,"ok":true,"result":{"canonical":"2d6+1/3"}}`.
Parsing errors use the common structured error envelope described below.

```json
{
  "abi_version":1,
  "op":"roll_expression",
  "snapshot":<Phase 7 RngSnapshot JSON DTO>,
  "source":"4d6ro2kh3+1/3"
}
```

The snapshot uses the unchanged Phase 7 Serde field names and integer schema:
`schema_version`, `rng_version`, `sampling_version`, `seed` (32 byte values),
`stream` and `word_position`. Wide snapshot counters are decimal strings in
the JSON DTO. The typed API also accepts a `RngSnapshot` with `Uint8Array` seed
and `bigint` counters. Snapshot version/range validation remains the core
Phase 7 validation; the wrapper does not reinterpret or migrate snapshots.

An FDN success response has the following outer shape (the embedded trace is
shown schematically):

```json
{
  "abi_version":1,
  "ok":true,
  "result":{
    "schema_version":1,
    "fdn_version":1,
    "value":{"numerator":"43","denominator":"3"},
    "snapshot":<Phase 7 RngSnapshot JSON DTO>,
    "budget_usage":{
      "work_units":"171","logical_draws":"6","raw_rng_calls":"6"
    },
    "trace_usage":{"entries":"39"},
    "trace":{
      "schema_version":"1","fdn_version":"1","root":"...",
      "final_value":{"numerator":"43","denominator":"3"},
      "entries":[{"sample":{"id":"...","sampled_value":"3", "...":"..."}}]
    }
  }
}
```

The result-envelope `schema_version` and `fdn_version` are small JSON integers;
exact primary rational fields, snapshot counters, usage counters and trace
usage cross JSON as decimal strings. The adapter exposes the primary rational
and counters as `bigint` and returns a typed snapshot. It validates that the
rational is canonical and agrees with the trace's final rational, validates
trace version/entry shapes, rejects any JSON `Number` nested in the trace, and
freezes the returned trace graph.

The trace is the Phase 7 flat, ordered, externally tagged record format. Each
entry is a one-key object. The allowed record variants are `node`,
`node_reference`, `pool`, `sample`, `modifier`, `modifier_snapshot`,
`modifier_identity`, and `final_snapshot`. Their order, identity/reference
fields, face/sample data, modifier snapshots, and nullable fields retain the
core trace semantics. Every integer in the embedded WASM `trace`—including
trace schema/FDN versions, IDs, counts, face bounds and sampled values—is
converted to a canonical base-10 JSON string. Strings, booleans and `null`
remain their JSON types; no integer is coerced to an IEEE-754 value.

This is a lossless web adaptation of the Phase 7 trace DTO, not byte-identical
native JSON. Direct native Serde serialization follows the Phase 7 field-level
encodings (for example, wide exact integer values use decimal strings while
structural fields retain their native integer encoding); the WASM adapter
recursively converts every remaining JSON integer token—including structural
IDs and trace versions—to a decimal string, then places the trace alongside
wrapper-specific result, snapshot and usage fields. Consumers should use the
versioned schema and types above, not compare native and web JSON byte-for-byte.
The flat record/variant contract itself is documented in
[the Phase 7 trace note](phase-7-fdn-trace-serde.md).

Strict operation errors use `{"abi_version":1,"ok":false,"error":...}`.
Relevant stable codes include `invalid_request`, `unsupported_version`,
`unknown_operation`, `invalid_snapshot`, `invalid_expression`,
`invalid_dice_request`, `resource_limit_exceeded`, `division_by_zero`, and
`arithmetic_overflow`; clients should branch on codes, not message prose. A
parse error includes `span: {start_byte, end_byte}`. Both offsets are zero-based
UTF-8 byte positions and define a half-open interval `[start_byte, end_byte)`
in the original source. They are not Unicode scalar indexes or JavaScript
UTF-16 code-unit offsets. For example, `formatExpression("1 + 💩")` reports
`invalid_expression` with span `{start_byte: 4, end_byte: 8}`. The diagnostic
message does not echo the offending source. Evaluation failures may not have a
source span; the API does not promise that every semantic/runtime error has a
location.

## Resource limits

Each WASM instance owns fixed, non-overlapping 65,536-byte request and response
regions. Every request is capped at 65,536 UTF-8 bytes and every encoded
response at 65,536 bytes. Exceeding the request cap produces
`request_too_large`; if an otherwise successful FDN result cannot fit in the
response region, the wrapper returns `resource_limit_exceeded`, not a partial
trace or next snapshot. There is no truncation fallback.

FDN parsing/evaluation begins with the core `ExpressionLimits::default()` and
`Limits::default()` bounds. The web policy is stricter for expression work:

| Resource | FDN web limit |
|---|---:|
| FDN source | 4,096 UTF-8 bytes |
| expression structural nodes | 1,024 |
| expression depth | 64, in addition to the parser's hard nesting/representation checks |
| logical dice draws | 256 (web override) |
| trace entries | 4,096 (web override) |
| deterministic work units | 1,000,000 (core default) |
| raw RNG calls, including rejected candidates | 100,000 (core default) |
| die sides | `u64::MAX` (core default) |

Source length is counted in UTF-8 bytes before tokenization, not JavaScript
string length. Before JSON serialization, both JavaScript FDN methods require a
primitive string, check its UTF-16 code-unit length in constant time, then
measure UTF-8 bytes only after that bounded check. Sources over 4,096 UTF-8
bytes fail at the host with `FourFaamWasmError` code
`resource_limit_exceeded` and no span because the parser did not run. The raw
WASM/core source check is unchanged, and in-range parser errors retain their
UTF-8 byte spans. Formatting uses the core parser defaults too; FDN source
parsing therefore observes the source/structure bounds. The transport byte cap
is independent of these expression limits and can reject a serialized request
before parsing. `rollDice` separately permits at most 1,024 dice and full-u64
sides as documented in the Phase 8-B note. The wrapper's response-byte cap
still applies to its result.

A statically excessive expression or resource requirement fails before a
successful result is produced. Runtime limits and checked arithmetic remain
active even when deterministic calls are repeated; no cap is silently raised,
work omitted, trace shortened, or value approximated.

## Explicit state, replay and failure scope

There is no retained RNG in the JS module, Rust wrapper, or engine instance.
Each `rollExpression(snapshot, source)` validates/restores a local ChaCha8
instance from the supplied immutable snapshot, parses/evaluates the expression,
and returns a new snapshot only on success. Formatting and parsing alone do not
consume random state. Supplying the same snapshot, source and supported ABI
contract replays the same evaluation; continuing requires explicitly passing
the successful returned snapshot to the next call. The `rollExpression` call
parses before snapshot restoration, so malformed source is diagnosed without
restoring/consuming RNG.

On any failed request, the response has an error and no `result` or next
snapshot. The caller still owns its input snapshot and may retry it; no hidden
state has advanced. This is snapshot-level failure isolation, not a promise of
core transactional rollback, cancellation, or rollback of unrelated host-side
effects. A core runtime failure may have advanced the call-local RNG before
returning its error, but that local state is discarded and is not exposed as a
next snapshot.

## Deterministic goldens

The fixtures use raw seed bytes `00..1f` and stream zero from the independent
[Phase 1 ChaCha8 vectors](phase-1-rng-vectors.md), then the frozen unbiased
multiply-high/rejection sampler in [the Phase 1 sampling contract](phase-1-sampling.md).
The standalone Phase 8-B vector is `4d6` → `[3,2,2,5]`, total `12`, snapshot
word position `8`; from that returned snapshot `2d6` → `[2,6]`, total `8`,
position `12`.

For the FDN golden, `4d6ro2kh3+1/3` samples `[3,2,2,5,2,6]` in that exact
order. The first four are initial d6s and the last two replace the two values
equal to 2. `kh3` retains `[3,5,6]`, whose sum is 14; exact `+1/3` produces
`43/3`. The successful result has six logical draws, six raw RNG calls and
word position 12 (the core-reported work usage is 171 for this fixed
expression). Rolling `2d6` from its returned snapshot samples `[4,6]`, gives
`10/1`, and leaves position 16. The Rust wrapper golden in
`crates/fourfaam-dice-engine-wasm/src/lib.rs` checks the FDN result, trace
final value, draw count, snapshot position and deterministic replay against
these independently sourced d6 values. The Node and browser smoke fixtures
check the ordered sample values, continuation, exact rational and a wide-side
trace value.

For precision, the trace of `d18446744073709551615` retains the side count as
the decimal string `18446744073709551615` and its sampled face value as
`7686257455104398656`. The primary FDN value is a `bigint`; the corresponding
trace integer remains a decimal string. This is derived from the first
independent stream-zero raw word and the Phase 1 sampler, not from converting a
floating-point value.

## Verification status and limitations

The Node fixture runs the bare WASM artifact in Node, inspects the import-free
memory ABI and checks the public JS API, including the FDN golden, precision,
UTF-8 parse span, replay after failure, and ABI/dice resource boundaries. The
browser fixture is a separate harness page: it preserves exact-rounding checks,
checks the same deterministic output summary as Node, and submits it to the
harness `/report` endpoint. A browser result is only established when that page
is actually served and executed in a browser.

For this P08-C repair, these checks completed:

- `cargo build --locked --offline --release -p fourfaam-dice-engine-wasm --target wasm32-unknown-unknown` — pass.
- `node crates/fourfaam-dice-engine-wasm/js/node-smoke.mjs target/wasm32-unknown-unknown/release/fourfaam_dice_engine_wasm.wasm` — pass.
- `python3 -c 'from pathlib import Path; text=Path("crates/fourfaam-dice-engine-wasm/js/browser-smoke.html").read_text(); marker="<script type="+chr(34)+"module"+chr(34)+">"; print(text.split(marker, 1)[1].split("</script>", 1)[0])' | node --input-type=module --check` — pass; this is only a syntax check, not browser execution.
- `cargo fmt --all -- --check` and `git diff --check` — pass.

The browser fixture was updated but not executed in a browser; no
browser-runtime parity claim is made here. A TypeScript compiler was not
visible in the worker environment, so `type-smoke.mts` is a compile-time
fixture but was not run here. Native wrapper tests, browser execution,
TypeScript compilation, and strict wrapper Clippy remain coordinator gates;
this note does not claim their success.
