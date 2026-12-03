# Phase 8-D — 4Faam6 through the WASM binding

The host-neutral WASM wrapper exposes the canonical standard 4Faam6 profile; it
adds no second resolver. The API types are declared in
[`index.d.mts`](../crates/fourfaam-dice-engine-wasm/js/index.d.mts), and the
P08-D wrapper and JS vectors are in
[`lib.rs`](../crates/fourfaam-dice-engine-wasm/src/lib.rs) and
[`node-smoke.mjs`](../crates/fourfaam-dice-engine-wasm/js/node-smoke.mjs).
The underlying ordered configuration and result contracts are described in the
[Phase 7 configuration](phase-7-fourfaam6-config-serde.md) and
[Phase 7 result snapshot](phase-7-fourfaam6-result-serde.md) notes.

## JavaScript API and inputs

`resolveFourFaam6(faces, configuration, percentages?)` resolves caller-supplied
faces without sampling. `faces` is an ordered four-element tuple of integer
Numbers in `1..=6`, in **Gold, White, Black, Red** order; it is not a named
object. `rollFourFaam6(snapshot, configuration, percentages?)` instead samples
the fixed standard 4d6 pool from an explicit `SnapshotInput` (typed snapshot or
Phase 7 portable snapshot), returning the next typed snapshot. Neither call
retains RNG state between requests. A manual resolution has no `snapshot`
property and its `details.sampling` is `null`; a
sampled resolution has both diagnostics and continuation state.

All six configuration keys are required: `target_difficulty`, `modifiers`,
`advantage_sources`, `independent_shifts`, `natural_criticals_enabled`, and
`combined_shift_limit`. The target, each ordered list value, and each supplied
shift-limit bound are `bigint` values in the signed i64 range. Each of the
three lists is independently limited to 256 entries. The cap itself is
optional, but the `combined_shift_limit` field is required: use `null`,
`{ kind: 'symmetric', maximum: bigint }` with a nonnegative maximum, or
`{ kind: 'asymmetric', lower: bigint, upper: bigint }` with bounds that contain
zero. The enabled flag is boolean. Unknown/missing configuration fields are
rejected.

`percentages` may be omitted to use the standard tables, but explicit `null` is
invalid. A supplied object has exactly `direct` and `saving_throw` arrays, each
with exactly eight `bigint` entries in the signed i128 range. Tables are
independent and both use the **final roller tier** index; saving-throw values
are not derived by inverting the direct table. Defaults, tier 1 through 8, are
`direct: [30, 45, 60, 75, 90, 100, 120, 150]` and
`saving_throw: [150, 120, 100, 90, 75, 60, 45, 30]`.

## Results and wire adaptation

The typed headline uses `tierNumber` (1–8) and zero-based `tierIndex` as
Numbers; `directPercentage` and `savingThrowPercentage` are `bigint`. The
`details` object follows `FourFaam6Details`: it retains typed enum strings,
booleans, and `null`, while all integer diagnostics are canonical decimal
strings, including faces, configuration values, result facts, versions,
indices, sampling counters, and integer fields in the embedded FDN trace. The
JS adapter validates the headline against `details`, rejects JSON Numbers in
diagnostics, and freezes the returned details graph.

This is a lossless web adaptation, not the native Phase 7 Serde diagnostic
snapshot encoding. In particular, WASM transforms integer JSON values in
`details` and the embedded trace to decimal strings, whereas native Serde keeps
some structural fields (such as face values, versions, and indices) as JSON
integers. Do not feed transformed WASM `details` back to the native
`FourFaam6ResultSnapshot` decoder or expect byte-identical JSON. The primary JS
headline remains typed separately from the decimal-string diagnostics.

ABI v1 uses strict `resolve_fourfaam6` and `roll_fourfaam6` request schemas;
unknown fields and unsupported versions are rejected. Wide wire inputs use
canonical signed decimal strings. The required configuration matches the Phase
7 schema, and a sampled request takes a Phase 7 snapshot. A successful response
contains the typed headline and details; rolling additionally contains the
next snapshot. Common structured errors include `invalid_request`,
`unsupported_version`, `invalid_snapshot`, `invalid_faces`,
`invalid_configuration`, `invalid_percentages`, `resource_limit_exceeded`, and
`internal_error`; WASM failures surface as `FourFaamWasmError`, and clients
should branch on error codes, not message text. Malformed typed JS arguments
can fail locally with `TypeError` or `RangeError`, and a failed operation
returns no result or next snapshot. The wrapper retains
the fixed 65,536-byte request/response transport bound. Configuration-list and
percentage-table limits are checked before serialization; the standard sampled
operation is fixed at four d6 and uses the existing checked sampling/profile
path.

## Deterministic evidence

The P08-D golden uses the raw seed bytes `00..1f`, stream zero, and the
independent Phase 1 ChaCha8 and multiply-high/rejection sampling references
([RNG vectors](phase-1-rng-vectors.md), [sampler contract](phase-1-sampling.md)).
Manual faces `[3, 2, 2, 5]` have ordered named diagnostics
`gold=3, white=2, black=2, red=5`, raw total 12, and no sampling snapshot. With
target difficulty 14 and empty source lists, the final roller tier is 4 (index
3); defaults select direct/save percentages `75n` and `90n`. The custom-table
fixture uses eight distinct values near each i128 bound and asserts that both
headlines select their independent entry at that same final tier. Rolling from
the seed snapshot produces the same four faces and outcome, records four
logical draws and ten trace entries, and returns word position 8. Rolling two
d6 from that returned state gives `[2, 6]` and position 12.

These golden expectations are encoded in the P08-D Rust wrapper test and Node
smoke fixture. The browser fixture checks the same outcome and diagnostic
values; for this repair it was served over loopback and executed in headless
Firefox. See the Phase 1 references above for independently recorded
RNG/sampling evidence.
