# Phase 8-B — deterministic dice and portable WASM state

This slice adds explicit-state ChaCha8 snapshot creation, validation/round-trip,
and universal standard-dice rolling to the existing host-neutral WASM ABI v1.
It does not add entropy, a global/stateful engine RNG, FDN, custom or weighted
dice, other random helpers, math/profile bindings, or probability methods.

## JavaScript API

`js/index.mjs` remains host-neutral ESM. Each API call submits an explicit
snapshot; the wrapper does not retain RNG state between requests or instances.
A failed call returns an error and no next snapshot. Requests restore a local
ChaCha8 instance from the supplied snapshot, so callers may reuse an unchanged
snapshot to replay an operation independently.

```ts
const seed = Uint8Array.from({ length: 32 }, (_, i) => i);
const snapshot = engine.createSnapshot(seed); // stream defaults to 0n
const roll = engine.rollDice(snapshot, 4n, 6n);
// roll.values: bigint[] = [3n, 2n, 2n, 5n]
// roll.total: 12n; roll.snapshot.word_position: 8n
const continuation = engine.rollDice(roll.snapshot, 2n, 6n);
// continuation.values: bigint[] = [2n, 6n]
```

The snapshot object's field names match the Phase 7 native Serde DTO:
`schema_version`, `rng_version`, `sampling_version`, `seed`, `stream`, and
`word_position`. At the typed JS API boundary `seed` is a `Uint8Array`, versions
are small `number` values, and stream/position are `bigint`. The same methods
accept `PortableRngSnapshot`, the Phase 7 JSON-compatible form with `seed` as
32 unsigned byte values and `stream` / `word_position` as canonical decimal
strings. `toPortableSnapshot` converts typed state to that JSON-compatible
shape. No changes were made to the core Serde contract.

`createSnapshot(seed, stream = 0n)` requires exactly 32 raw bytes and a bigint
stream in `0..=u64::MAX`. `validateSnapshot(snapshot)` sends the imported portable
snapshot through the core `RngSnapshot` Serde decoder and validation, then
returns typed state. `rollDice(snapshot, count, sides)` requires bigint inputs,
`1 <= count <= 1024`, and `1 <= sides <= u64::MAX`. Values, total, next snapshot,
and all three recorded `BudgetUsage` counters are surfaced as bigint (with the
same snapshot field names as above).

## ABI v1 request and response schemas

Every request has `abi_version: 1` and an operation-keyed strict schema; unknown
fields are rejected. Wide values cross JSON only as canonical decimal strings.
The existing `round_exact` request/response remains flat and unchanged.

- `create_snapshot`: `{"abi_version":1,"op":"create_snapshot","seed":[32 byte values],"stream":"0"}`. The stream field is required on the wire; the JS helper supplies `"0"` when omitted.
- `validate_snapshot`: `{"abi_version":1,"op":"validate_snapshot","snapshot":<Phase 7 RngSnapshot>}`.
- `roll_dice`: `{"abi_version":1,"op":"roll_dice","snapshot":<Phase 7 RngSnapshot>,"count":"4","sides":"6"}`.

Snapshot success responses contain `result.snapshot` serialized directly by the
core Phase 7 schema. A dice response contains ordered canonical decimal
`result.values`, decimal `result.total`, the next `result.snapshot`, and
`result.usage` fields `work_units`, `logical_draws`, and `raw_rng_calls` as
canonical decimal strings. Seed bytes and the three u16 versions keep the core
schema's existing sequence/integer representation. The host checks response
shapes and converts these values without parsing wide integers through
JavaScript `Number`.

Stable structured failures include `invalid_request`, `unsupported_version`,
`unknown_operation`, `invalid_snapshot`, `invalid_dice_request`, and
`resource_limit_exceeded`. Core default work and raw-call caps remain active;
the wrapper also applies a 1024 logical-draw ceiling. A statically excessive
count is rejected before sampling. The fixed 65,536-byte request/response
transport remains in force, and response JSON is encoded directly through a
writer bounded by the response buffer. There is no truncation fallback to a
partial result: an encoding failure becomes the existing bounded
`internal_error` response. The 1024-die trace and its decimal encodings fit
within the fixed response capacity; later operations must retain that bound or
add an explicit resource cap before allocating their results.

## Determinism evidence and boundary

The seed bytes `00..1f` and ChaCha8 stream-zero raw words are independently
recorded in [the Phase 1 RNG vectors](phase-1-rng-vectors.md). Applying the
frozen v1 multiply-high/rejection sampler in [the Phase 1 sampling contract](phase-1-sampling.md)
produces four d6 values `[3, 2, 2, 5]`, then `[2, 6]` from the returned
position-8 snapshot. The high stream `0xfedcba9876543210` has separate
independent ChaCha8 raw vectors and yields `[4, 6, 5, 4]` for the same seed and
four d6. Rust wrapper tests and Node smoke assert these golden values,
continuation, same-seed/different-stream behavior, max valid snapshot position,
full-u64 sides, wide totals, and exact typed counters.

A failing operation never returns an advanced snapshot. The caller still owns
the snapshot and may retry it; no hidden/global RNG is consumed. This provides
explicit snapshot-level error isolation, not cancellation or transactional
rollback of future operations with other externally visible effects. The Node
WASM smoke verifies this slice. The loader is host-neutral, but this initial
P08-B task does not claim that a real browser runtime was exercised.
