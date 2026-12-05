# Phase 7 foundation: Serde wire contracts

This note records the portable-state foundation delivered so far. It is an engine-owned Serde data model, not a persistence format or a claim that every later-phase DTO is already serializable. Serde remains optional (`serde` feature); the engine does not choose a codec, store data, compress it, or orchestrate replay. Applications choose and add their own format/codec. A Serde data model does not itself establish that a specific codec can deserialize every DTO: compatibility depends on the deserializer methods and data shapes used by each implementation. The repository's Serde integration tests use `serde_json`; no binary codec is tested or certified here. Equivalent typed values and validation semantics are the data-model contract where a codec supports the required operations; byte-for-byte identical output is not.

## Wire fields and canonical encodings

Field names below are stable schema names. Struct DTOs reject unknown fields. Sequence order is significant wherever listed. Serde's enum representation for the two unit enums is their variant name as a string.

| Type | Wire fields and representation | Reconstructed / checked data |
|---|---|---|
| `Seed256` | A sequence of exactly 32 unsigned byte values (`0..=255`), in seed byte order. | Length and byte range are checked. Raw seed bytes are not transformed. |
| `ExactRational` | Object `{ "numerator": "<signed decimal>", "denominator": "<unsigned decimal>" }`. Both wide components are strings, including for JSON. | Numerator syntax is canonical: `0` or an optional `-` followed by a nonzero-leading digit sequence; `+`, `-0`, leading zeroes, non-digits, and overflow are rejected. Denominator is a canonical unsigned decimal string, is positive, and must fit `u128`. The pair must already be reduced; zero is exactly `0/1`. Unknown fields and zero denominators are rejected. |
| `RoundingMode`, `RoundingConvention` | Unit-variant strings: `Down`, `Up`, `HalfDown`, `HalfUp`; and `Directional`, `Magnitude`, respectively. | Unknown variants are rejected by Serde. |
| `RoundingConfig` | Object fields `mode`, `convention`, `minimum_magnitude`. The optional minimum is `null` or a canonical unsigned decimal string fitting `u128`. | `None` stays `null`; `Some(0)` is distinct from `None`. It remains an application rounding policy, not an engine-global default. |
| `Limits` | Object fields `max_work_units`, `max_logical_draws`, `max_raw_rng_calls`, `max_die_sides`, `max_face_list_len`; all five fields are required and each is `null` or an unsigned `u64` Serde integer. | Explicit `null` (`None`) disables the corresponding operation-time policy cap; omission of any cap is a decode error. Mandatory checked arithmetic, representational, and memory-safety checks remain in force. |
| `BudgetUsage` | Object fields `work_units`, `logical_draws`, `raw_rng_calls`, represented as unsigned `u64` Serde integers. | Usage is the recorded counter state; it is not itself an operation limit. |
| `NumericFaces` | Object field `values`: ordered sequence of signed `i64` faces. | Must be nonempty; duplicate values remain separate physical faces. |
| `NumericRoll` | Object fields `sides` (`u64`) and `values` (ordered sequence of `u64`). `total` is not serialized. | Sides and values must be positive, values cannot exceed `sides`, and the values sequence cannot be empty. The checked `u128` total is recomputed. |
| `NumericFacesRoll` | Object fields `face_indices` (ordered zero-based positions encoded as `u64` Serde integers) and `values` (ordered signed `i64` values). `total` is not serialized. | Both sequences are nonempty and have equal length; the checked `i128` total is recomputed. Indices must be representable as `usize` on the decoding target and in the supported face range. |
| `WeightedFace<T>` | Object fields `value` and positive `weight` (`u64`). | Zero weight is rejected. `T` must provide its own Serde implementation and resource safeguards. |
| `WeightedFaces<T>` | Object field `faces`: ordered sequence of weighted faces. `total_weight` is not serialized. | Faces must be nonempty; each weight must be positive and the sum must fit `u64`. Total weight is recomputed. |
| `WeightedRoll` | Object field `face_indices`: ordered zero-based positions encoded as `u64` Serde integers. | Must be nonempty; each position must fit the portable face range and the decoding target's `usize`. The corresponding face definition is application data and is not embedded in this trace. |
| `RngSnapshot` (with `chacha8`) | Object fields `schema_version`, `rng_version`, `sampling_version` (`u16` Serde integers); `seed` (32-byte `Seed256` sequence); `stream` (canonical unsigned decimal string fitting `u64`); and `word_position` (canonical unsigned decimal string fitting `u128`). | See snapshot validation below. Snapshot fields belong to the engine-owned schema, not an upstream RNG representation. |

The `u64` fields described as Serde integers use Serde's unsigned-integer data model; the JSON codec writes JSON integer tokens. That is exact in JSON text and in Rust's Serde model, but is **not** safe to pass through JavaScript `Number` for values above `2^53 - 1`. Phase 8 must provide precision-preserving JS adapters (normally `bigint`) and JSON-compatible decimal-string conversion where needed. No JS/WASM adapter is delivered or claimed here. The rational, minimum-magnitude, and snapshot fields explicitly marked as decimal strings already preserve their full ranges in JSON `Value` and ordinary JSON text.

## Collection and input safety

The Serde schema caps are independent of configurable runtime `Limits`:

- A face-definition sequence contains at most `MAX_SERDE_FACE_ENTRIES = 100_000` entries.
- A roll-trace sequence contains at most `MAX_SERDE_ROLL_ENTRIES = 1_000_000` entries.
- A face index is encoded portably through `u64`, must be less than `100_000`, and must convert to `usize` on the decoding target.

The face cap applies to `NumericFaces.values` and `WeightedFaces.faces`; the roll cap applies to roll values and index lists. Encoders reject over-cap collections as well as decoders. Bounded decoding does not reserve based on an untrusted sequence size hint and retains no more than the cap. The extra element used to detect an over-cap sequence is decoded only to report the violation; it is not retained. The bound is on the outer collection only: generic payload deserializers remain responsible for their own allocation and recursion limits. Runtime `Limits`, including `Limits::unlimited()`, do not disable these wire-safety caps.

Deserialization rebuilds cached totals rather than trusting serialized totals, validates nonempty/positive/range constraints, rejects extra struct fields, and performs checked conversions and arithmetic. A decoding failure is an error, never a partial or silently truncated value.

## Snapshot validation and compatibility

The current built-in snapshot contract uses `SNAPSHOT_SCHEMA_VERSION = 1`, `RNG_CONTRACT_VERSION = 1`, and `DICE_SAMPLING_VERSION = 1`. The valid ChaCha8 word-position interval is `0 <= word_position < 2^68`; `stream` spans the full `u64` range. Deserialization validates all three versions and the position, and `ChaCha8Rng::restore` validates the typed snapshot again before reconstructing the generator. Unsupported schema, RNG, or sampling versions and impossible positions are explicit errors. They are never reinterpreted as a different contract. No historical snapshot migration is currently provided; a future compatible version needs an explicit compatibility/migration policy and tests.

A snapshot stores the seed, stream and word position sufficient for exact ChaCha8 continuation under the supported RNG implementation contract, alongside the associated sampling version. It is not a general replay record: the application remains responsible for preserving the operation sequence and any relevant dice/profile/configuration definitions. Exact continuation and independent-stream behavior are tested on the native target; this note does not claim an untested WASM or cross-platform verification matrix.

## Codec and web boundaries

Serde describes a value/data model, not universal codec support or a canonical byte representation. A codec may choose different physical bytes, map ordering, or framing; the engine does not make JSON object key order, whitespace, binary framing, compression, or persistence behavior part of the schema. In particular, JSON `serde_json` checks and Serde sequence visitors are not evidence that any binary codec can deserialize these DTOs. Check the chosen codec against the particular visitors and value types in use; the FDN profile and 4Faam6 notes record known method-level constraints. JSON-compatible wide integer encodings above are canonical decimal strings where the schema specifies strings; JSON consumers must not round them through floating-point values. The remaining `u64` Serde integer fields need the Phase 8 adapters described above. For JavaScript, exact wide values must be surfaced as `bigint` (or an explicitly documented decimal string when crossing JSON); seed bytes may be represented as byte arrays/hex by the adapter. Exact probabilities and later DTOs must retain numerator/denominator precision. These are Phase 8/9 adapter obligations, not behavior added by this foundation.

## Development dependency license evidence

Phase 7 enabled `alloc` and `derive` on the existing optional `serde` dependency and added pinned `serde_json = "=1.0.154"` as a dev-only dependency; this added `itoa`, `memchr`, and `zmij` lock entries, while `serde_core` was already locked. P07-A repair 1 did not change dependencies. The locked dev graph is:

| Package | Locked version | Declared license expression | Finding |
|---|---:|---|---|
| `serde_json` | 1.0.154 | `MIT OR Apache-2.0` | Permissive; use MIT terms. |
| `itoa` | 1.0.19 | `MIT OR Apache-2.0` | Permissive; use MIT terms. |
| `memchr` | 2.8.3 | `Unlicense OR MIT` | MIT is an available acceptable alternative; use MIT terms. |
| `serde_core` | 1.0.229 | `MIT OR Apache-2.0` | Permissive; use MIT terms. |
| `zmij` | 1.0.23 | `MIT` | Permissive. |

The locked dev-only graph was identified with `cargo tree --locked --offline --edges normal,dev -e normal,dev` and `cargo metadata --locked --offline --format-version 1`; license expressions and terms were checked by inspecting each locked crate's `Cargo.toml` declaration and packaged license files in the local Cargo registry. No automated license audit is claimed. This is scoped evidence for the dev-only codec graph, not a replacement for the complete direct/transitive dependency audit required at release.
