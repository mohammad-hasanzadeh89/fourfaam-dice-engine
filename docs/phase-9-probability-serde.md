# Phase 9 G1 — Native probability Serde

This note specifies the format-independent, version-1 native interchange implemented by `probability,serde`. It complements the Phase 7 Serde contracts without changing them. The engine defines Serde data models only: it does not select JSON or another codec, provide persistence, or promise byte-identical output between formats. Production code has no JSON dependency or format-specific DOM/transport.

## Wire forms

The schema version is the Serde `u16` integer `1`. A finite PMF, `ProbabilityLimits`, and `ProbabilityUsage` each carry their own required `schema_version` field. In a PMF the nested `usage` object is independently versioned too. A fraction is intentionally an unversioned field value; its adapter shape is the reusable exact-fraction shape below. All six custom struct visitors accept either a named map or a positional sequence in the corresponding `SerializeStruct` field order (including nested rows, fractions, usage, and duration). Positional forms have exact bounded arity; truncated and extra sequences are rejected.

```text
FinitePmf<T> = {
  schema_version: 1,
  rows: [{ outcome: T, mass: ExactFraction }, ...],
  failure_mass: ExactFraction,
  usage: ProbabilityUsage
}
ExactFraction = { numerator: signed-decimal-string,
                  denominator: positive-unsigned-decimal-string }
```

Rows are encoded in strict ascending outcome order. Every row outcome is unique and every successful mass is positive. Failure mass is nonnegative, and successful plus failure mass must equal exactly one. Empty rows with failure mass one are valid. Decoding never reorders or merges rows, drops a payload, or normalizes a fraction. It rejects a noncanonical input before reconstruction, then revalidates the ordered rows with the shared checked `FinitePmf::try_new` constructor.

`ProbabilityLimits` has the required fields `max_distribution_entries`, `max_intermediate_states`, `max_elementary_operations`, `max_numerator_denominator_bits`, `max_estimated_memory_bytes`, and `max_elapsed`. Every nullable policy cap is explicitly present as `null` (`None`) or a canonical unsigned decimal string (`Some(u64)`). This preserves `Some(0)` distinctly from `None` and preserves all of `u64` in JSON-compatible formats. `max_elapsed` is required and is either `null` or `{ seconds: u64-decimal-string, nanoseconds: u64-decimal-string }`; nanoseconds must be below 1,000,000,000. Seconds retain the complete `Duration` `u64` range.

`ProbabilityUsage` has required decimal-string `u64` fields `peak_distribution_entries`, `peak_intermediate_states`, `elementary_operations`, and `peak_estimated_memory_bytes`. These counters are exact diagnostics, not Serde integer tokens or policy inputs.

The public field adapter is `probability::serde_fraction::{serialize, deserialize}`. Apply it to a foreign `BigRational`/`ExactProbability` field with `#[serde(with = "fourfaam_dice_engine::probability::serde_fraction")]`. Numerator strings use canonical signed base ten (`0`, or an optional `-` and nonzero-leading digits); denominator strings use canonical unsigned base ten and must be positive. `+`, `-0`, leading zeroes, non-decimal characters, denominator zero/negative, and non-reduced pairs are rejected. Zero is exactly `0/1`. The adapter rejects invalid raw `BigRational::new_raw` values on serialization rather than normalizing them. It does not impose a schema version when used by itself.

All named-map forms reject unknown, duplicate, and missing fields. Positional struct sequences reject missing and extra elements. Versions other than 1 are errors in either form. Required nullable fields accept `null` but not omission. Decimal quantities must be strings; ordinary numeric JSON numbers are rejected for fractions, limits, usage, and duration components. Outcome `T` is governed by its own Serde implementation.

## Wire limits and reconstruction

These safety caps are separate from configurable operation-time `ProbabilityLimits` and cannot be disabled by encoded usage or by a caller's `unlimited()` policy:

| Wire validation | Bound |
|---|---:|
| PMF successful rows | 100,000 |
| Absolute numerator or denominator bit length | 65,536 bits each |
| Decimal characters in one fraction component | 19,730 |
| Combined fraction decimal characters per PMF or standalone fraction | 8 MiB |
| Euclidean reduction-check iterations per fraction | at most `2 * 65,536 + 1` |

Decimal byte capacity is charged before lexical parsing and before `BigInt` parsing. Each parsed component is checked for its actual bit length before the bounded Euclidean reduction test. The decimal limits bound BigInt conversion input and the gcd test has a deterministic iteration ceiling; arithmetic is never performed on an unchecked raw ratio. The standalone adapter creates its own 8 MiB fraction budget. A PMF shares one budget across every successful and failure fraction.

The row visitor ignores sequence size hints and grows its row vector fallibly one element at a time. At the row cap it probes for one more item with a rejecting `DeserializeSeed`; if present, the seed returns the cap error before invoking any method on that element's deserializer. The shared bounded-vector helper uses the same early-reject probe. No reservation is based on an untrusted size hint. The serializer checks caps in a streaming validation pass and emits rows directly; it does not build an unbounded temporary list. Fractions and decimal values are likewise emitted without building decimal-string collections.

After wire grammar/order checks, PMF reconstruction uses `FinitePmf::try_new` with `ProbabilityLimits::default()` and a fresh `ProbabilityControl`. Those fixed native limits—including entry, intermediate-state, elementary-operation, integer-bit, and estimated-memory policies—are independent of any metadata in the payload. This intentionally means a payload within the outer wire grammar can still be rejected if the common PMF constructor's bounded validation work is exhausted. Reconstruction also checks exact total mass. The decoded usage is then retained only for lossless diagnostic round-trip; the one basic consistency rule enforced is that its distribution peak cannot be smaller than the encoded PMF row count. No other usage counter affects parsing, allocation, or validation.

## Resource and portability contract

The implementation is available only when both `probability` and the existing optional `serde` capability are active. It uses `alloc`, Serde's data model, and the existing exact integer/rational dependencies; it has no `expressions` requirement and serializes no callback, clock provider, or other `ProbabilityControl` state. The API bounds `FinitePmf<T>` serialization by `T: Ord + Serialize` and deserialization by `T: Ord + Deserialize<'de>`.

The wire bounds constrain the PMF outer row count, fraction digits/bits, and engine-owned fraction scratch, not arbitrary generic outcome payloads. A custom `T` deserializer or `Ord` implementation may allocate, recurse, panic, or take arbitrary time; the engine cannot place an allocator/RSS or latency bound on caller code or on format-specific buffers. Serde formats may allocate input strings (for example escaped text) before calling the visitor, and output formats may buffer serialized bytes. Therefore the 8 MiB figure is a bound on accepted fraction decimal data, not a process-wide memory bound. The common PMF constructor's estimated-memory policy is also an engine estimate, not allocator accounting or a hard RSS guarantee. Output formats still need to support the selected `T` and exact decimal strings; failure is reported through their Serde error channel. The positional-struct regression tests use `serde_json` arrays to exercise Serde's sequence visitor path; they are not a claim that a particular binary codec or transport is supported.

The crate-internal helpers intentionally prepared for G2 are in `probability::serde_probability` (the module itself stays private):

- `MAX_SERDE_PROBABILITY_ROWS`, `MAX_SERDE_PROBABILITY_MEMBER_BITS`, `MAX_SERDE_PROBABILITY_COMPONENT_DECIMAL_BYTES`, and `MAX_SERDE_PROBABILITY_DECIMAL_BYTES` expose the policy constants within the crate.
- `DecimalByteBudget::new`, `DecimalByteBudget::charge`, and `DecimalByteBudget::used` provide a shared checked aggregate decimal-byte budget.
- `FractionSeed { budget: &mut DecimalByteBudget }` is a `DeserializeSeed` for the canonical, reduced exact-fraction map; use one budget across a DTO's fraction fields.
- `deserialize_required_option` is the required-nullable field helper; omission remains the surrounding struct visitor's missing-field error.
- `deserialize_bounded_vec(deserializer, maximum)` decodes a bounded sequence without trusting `size_hint`, reserving incrementally and rejecting an excess item before invoking its value deserializer.

These helpers do not define G2 DTOs or analytical/profile codecs. No JS/TS transport is added in G1.
