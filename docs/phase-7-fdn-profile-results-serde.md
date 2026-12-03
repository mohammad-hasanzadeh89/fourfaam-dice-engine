# Phase 7: FDN profile result Serde

This note documents the owned diagnostic snapshots for generic FDN profile evaluation and sampling results. It complements [the profile-definition Serde note](phase-7-fdn-profile-serde.md) and [the FDN trace Serde note](phase-7-fdn-trace-serde.md). Enable both the `serde` and `expressions` features. The engine defines format-independent Serde data; applications select a codec. Equivalent data across codecs is a semantic contract, not a byte-for-byte encoding contract. These snapshots are not a persistence manager, replay service, or live profile/evaluation object.

## Public snapshot types

- `fdn::profile::ProfileEvaluationSnapshot::capture(&evaluation)` copies the stable profile identity, derived slots, materialized outputs, and pure-evaluation work count from a borrowed `ProfileEvaluation`.
- `fdn::profile::ProfileSampledSnapshot::capture(&sampled)` copies the stable profile identity, ordered raw values, canonical FDN traces, and shared sampling/trace counters from a `ProfileSampled`.
- Both types implement Serde only with `serde` enabled, expose `validate_structure()`, and use `PROFILE_RESULTS_SCHEMA_VERSION = 1`.

Snapshots own their copied data. They do not contain the profile definition, evaluation inputs/bindings, a pointer to the source objects, or enough information to recreate a live `Profile`, `ProfileEvaluation`, or `ProfileSampled`. Capture and serialization validate the local structure; deserialization validates it again. Required fields cannot be omitted, duplicate fields and unknown fields are rejected, and unsupported result-schema versions fail explicitly rather than being reinterpreted.

## Versions and identity

Both top-level result forms have `schema_version: 1`. The nested `profile_identity` is caller-chosen data with the required fields `namespace`, `identifier`, and nonzero `version` (`u32`). Each identity part is 1–64 ASCII bytes, starts and ends with an ASCII alphanumeric, and otherwise contains only ASCII alphanumerics, `.`, `_`, or `-`.

The caller-owned identity version is not a result-schema version, a profile-IR version, or a content hash. A sampled snapshot's nested FDN traces independently carry their own `schema_version: 1` and `fdn_version: 1`; their flat trace wire shape and version rules are documented in the FDN trace note. A result snapshot does not contain `profile_ir_version` because it does not contain the profile definition.

## Evaluation snapshot shape and values

The `ProfileEvaluationSnapshot` object has exactly these required fields:

| Field | Meaning |
|---|---|
| `schema_version` | Engine-owned profile result schema version, currently `1` (`u16`). |
| `profile_identity` | Required caller identity described above. |
| `derived_values` | Derived declaration slots in order. An outer `null` means a lazy derived slot was not evaluated; a non-null entry is a tagged value. |
| `outputs` | Materialized output values in order. Each entry is a tagged value, not an outer nullable slot. |
| `work_units` | Retained pure profile-evaluation work count (`u64`). |

`ProfileValueSnapshot` uses a one-key, externally tagged object with a snake-case variant name. Its variants and JSON-compatible examples are:

| Variant | Shape |
|---|---|
| `Integer` | `{"integer":"-12"}` |
| `IntegerList` | `{"integer_list":["1","-2"]}` |
| `Boolean` | `{"boolean":true}` |
| `OptionalInteger` | `{"optional_integer":null}` or `{"optional_integer":"12"}` |
| `OptionalIntegerRange` | `{"optional_integer_range":null}` or `{"optional_integer_range":{"lower":"-2","upper":"4"}}` |

Signed `i128` data in value variants is represented as exact decimal strings in JSON-compatible formats; lists preserve order and ranges have required `lower` and `upper` decimal-string fields. The optional value itself is always present: `null` means a computed optional has no value. It is not interchangeable with an outer `null` derived slot, which means the lazy derived operation was not evaluated. An optional range, when present, is an inclusive validated signed range. `work_units` is a `u64` Serde integer field; the selected codec controls its external numeric representation.

## Sampled snapshot shape

The `ProfileSampledSnapshot` object has exactly these required fields:

| Field | Meaning |
|---|---|
| `schema_version` | Engine-owned profile result schema version, currently `1` (`u16`). |
| `profile_identity` | Required caller identity described above. |
| `raw_values` | Ordered arrays of raw signed face values, one array per sampled declaration; each `i128` uses an exact decimal string in JSON-compatible formats. |
| `traces` | One canonical `EvaluationTrace` per sampled declaration, in the same declaration order. Each nested trace has its own version envelope and a flat, ordered `entries` sequence. |
| `budget_usage` | Required shared FDN work, logical-draw, and raw-provider-call counters. |
| `trace_usage` | Required shared retained-trace-entry counter. |

`budget_usage` contains the required `work_units`, `logical_draws`, and `raw_rng_calls` fields; `trace_usage` contains the required `entries` field. They are `u64` Serde integer fields (not decimal-string wrappers); the selected codec controls their external numeric representation. For example, the current JSON-compatible wire emits these counters as JSON numbers. A consumer that needs exact `u64` values in a number-limited host representation should use a lossless parser or another suitable codec.

Trace entry variants use the FDN trace codec's one-key externally tagged wire (for example, `{"node":{...}}`, `{"pool":{...}}`, `{"sample":{...}}`, and `{"final_snapshot":{...}}`). Operation, pool-face, and modifier variants follow the documented FDN trace rules as well. A sample trace records physical face indices, sample lineage, exact sampled/current values, active-pool snapshots, and the pool result; the result snapshot retains the trace rather than translating or recomputing it.

## Validation and counter scope

A sampled snapshot must have matching raw-pool and trace counts. Each retained trace must be structurally valid and contain exactly one fixed-pool scalar node with a sum reduction and no modifiers. Its initial samples and final active values must agree element-by-element with the retained raw values. Validation computes their signed `i128` sum in original pool order with checked addition; overflow is an error. The computed integer total must equal the trace pool scalar result, node value, and final value. Logical draws must equal the total retained raw-value count, and `trace_usage.entries` must equal the sum of retained trace units. These equalities apply because profile sampling stores every fixed declared pool and its complete trace.

No equality between `raw_rng_calls` and logical draws is required: unbiased range reduction can call the provider multiple times for one accepted logical draw when candidate words are rejected. The counters are not evidence of RNG replay. `work_units` and provider-call counts are retained as reported counters; they cannot be independently recomputed from a result snapshot without the original definition and execution.

Structural validation is diagnostic, not proof of provenance. The snapshot does not contain the immutable profile definition, so its identity cannot establish which face definitions or operations produced these values. The nested FDN trace validator checks its local shape, ownership, face-index/value rules where available, result agreement, and counter consistency; when the immutable expression is separately available, trace `validate_against_expression` adds a diagnostic comparison. Neither form reruns the evaluator or proves that a specific RNG generated the samples. Snapshots are unauthenticated input; authenticity and tamper detection require an application-provided mechanism.

Evaluation snapshots similarly preserve the supplied identity, ordered computed/unevaluated derived slots, outputs, and reported work count. They do not prove that the absent profile definition or inputs produce those values.

## Resource bounds

The profile result Serde safety limit is `MAX_SERDE_PROFILE_RESULT_UNITS = 1,000,000` aggregate retained units, independent of runtime policy. Evaluation snapshots charge one unit for each derived slot (including an unevaluated slot) and output slot, plus every integer-list element. Sampled snapshots charge one unit for each raw-value pool and trace, each raw face value, and every logical unit in every nested trace. Nested flat traces also retain their independent `MAX_SERDE_TRACE_UNITS = 1,000,000` safety ceiling. These are aggregate record/value limits, not byte or process-memory guarantees. The decoders do not trust sequence size hints for reservation, grow bounded collections fallibly, and apply remaining aggregate headroom while reading nested collections; the serializer applies the same snapshot ceiling.

Profile and per-call policies can be stricter than their fixed v1 hard ceilings. `ProfileLimits::default()` and the hard ceilings are:

| Policy | Builder default | Hard ceiling |
|---|---:|---:|
| Inputs | 32 | 64 |
| Sample declarations | 8 | 32 |
| Derived operations | 256 | 1,024 |
| Outputs | 64 | 128 |
| Values in one list | 1,024 | 4,096 |
| Total fixed sampled values | 4,096 | 65,536 |
| Aggregate input-list values | 4,096 | 65,536 |
| Pure profile work units | 100,000 | 1,000,000 |

`PreflightLimits::default()` uses the hard ceilings for total sample values, aggregate input-list values, and profile pure-work units; the immutable profile's own lower limits still apply. The FDN expression evaluation's `EvaluationConfig`/expression limits are separate again. Disabling an eligible runtime policy never disables checked arithmetic, allocation safety, or these Serde safety caps.

## Verification

`tests/serde_fdn_profile_results.rs` checks the emitted exact wire for two ordered sample expressions, round trips, lazy and nullable value distinctions, exact signed decimal strings, malformed versions/fields/counts, resource bounds, and usage mismatches. It also checks that a locally coherent trace cannot make a false raw-value total valid, that signed-sum overflow is rejected, and that inflated logical-draw or trace counters are rejected while a real rejection-sampling case (`raw_rng_calls > logical_draws`) remains valid.
