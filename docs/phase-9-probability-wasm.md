# Phase 9 H1 — Rust WASM probability transport foundation

This slice adds one ABI v1 operation, `probability_standard_dice`, to the Rust
WASM transport. It delegates to the canonical native
`probability::standard_dice` solver with `ProbabilityControl::default()`; the
transport does not implement a second probability algorithm. It performs no
RNG draw, creates or reads no snapshot, and does not change any existing ABI
request or response shape.

This is a Rust transport foundation only. It adds no JavaScript/TypeScript
probability API, and no new Node.js or browser probability runtime-support claim
is made by this document.

## Request

The request is decoded strictly from its original UTF-8 bytes (not through a
JSON value round trip). Its exact schema is:

```json
{
  "abi_version": 1,
  "op": "probability_standard_dice",
  "probability_version": 1,
  "count": "2",
  "sides": "6",
  "limits": {
    "max_distribution_entries": "100000",
    "max_intermediate_states": "1000000",
    "max_elementary_operations": "10000000",
    "max_numerator_denominator_bits": "65536",
    "max_estimated_memory_bytes": "67108864"
  }
}
```

`limits` and each of its five fields are optional. Omitting `limits` or one
field uses that field's native `ProbabilityLimits::default()` value. A supplied
canonical unsigned decimal `u64` string can only tighten the native default:
the effective limit is the smaller value. Zero is valid and may reject the
analysis immediately. Null, JSON numbers, noncanonical strings, duplicate
fields and unknown fields are rejected. The five fields are the complete H1
limit surface: `max_elapsed` and callback/clock controls are not accepted.

`count` and `sides` are canonical unsigned decimal strings in the `u64` range.
The native standard-dice validation rejects zero count or sides. The ABI version
is 1 and the independent numeric `probability_version` is 1.

## Success response

Rows use the native PMF's ascending deterministic outcome order. Every integer
and every fraction component is a canonical decimal string; arbitrary-precision
fraction components are not narrowed to `i128` or `u128`.

```json
{
  "abi_version": 1,
  "ok": true,
  "result": {
    "probability_version": 1,
    "rows": [
      {"outcome": "2", "mass": {"numerator": "1", "denominator": "36"}},
      {"outcome": "3", "mass": {"numerator": "1", "denominator": "18"}}
    ],
    "failure_mass": {"numerator": "0", "denominator": "1"},
    "usage": {
      "peak_distribution_entries": "11",
      "peak_intermediate_states": "6",
      "elementary_operations": "...",
      "peak_estimated_memory_bytes": "..."
    }
  }
}
```

The example's rows are illustrative and abbreviated, not a complete `2d6` PMF.
The four usage fields are the native probability counters, encoded as decimal
strings. No native schema version or nested native Serde DTO is included.

Serialization traverses the owned PMF row view directly through the fixed
response writer. It does not first allocate/stage strings for every row. If a
valid full response cannot fit the existing 65,536-byte response buffer, the
transport replaces it with the existing ABI error envelope using
`resource_limit_exceeded`; it never publishes a truncated or partial PMF. This
transport-byte fallback is distinct from the five solver limits.

## Error codes

All errors use the existing `{ "abi_version": 1, "ok": false, "error": ... }`
ABI envelope. Stable codes for this operation are:

| Code | Meaning |
|---|---|
| `invalid_request` | Malformed strict schema, duplicate/unknown fields, null limit values, or fields of the wrong JSON type. |
| `unsupported_version` | ABI version is not 1. |
| `unsupported_probability_version` | Probability payload version is not 1. |
| `invalid_probability_input` | Noncanonical/out-of-range decimal input or native invalid dice (including zero count/sides). |
| `unsupported_probability_analysis` | Native probability API reports an unsupported exact capability. |
| `resource_limit_exceeded` | One of the five probability budgets, allocation, or the fixed response-byte capacity is exceeded. No partial result is returned. |
| `probability_execution_error` | Checked arithmetic or an internal analysis invariant fails. |
| `unknown_operation` | The ABI v1 dispatcher receives an operation name it does not implement. |

## Limits and safety boundary

The inherited provisional native defaults (technical spec v3 §8) are:

| Request field | Default maximum |
|---|---:|
| `max_distribution_entries` | 100,000 |
| `max_intermediate_states` | 1,000,000 |
| `max_elementary_operations` | 10,000,000 |
| `max_numerator_denominator_bits` | 65,536 bits |
| `max_estimated_memory_bytes` | 67,108,864 bytes (64 MiB) |

These are per-operation deterministic engine limits and estimated memory
accounting, not process-wide RSS or allocator hard caps. H1 adds no timeout,
clock, cancellation callback, async/threading requirement, or cooperative
progress hook. Calls remain synchronous at the WASM transport boundary.

The request/response transport remains fixed at 65,536 bytes. Request overflow
uses the existing `request_too_large` envelope; successful probability output
overflow uses `resource_limit_exceeded` as described above.

# Phase 9 H2 — universal numeric probability extensions

H2 adds three independent ABI v1 operations to the Rust transport. Each request
uses the same strict original-byte decoding, ABI/probability versions, optional
`limits` object, exact PMF response envelope, error codes, fixed buffers and
streaming row serialization described above for H1. The new operations call the
canonical native `probability::numeric_faces`,
`probability::weighted_numeric_dice`, or
`probability::weighted_face_positions` solvers. No RNG is used, no runtime roll
policy is applied, duplicate input slots are retained until the native solver,
and no JavaScript/TypeScript API is added.

## Requests and face intake

`probability_numeric_faces` and `probability_weighted_numeric_dice` require a
canonical unsigned decimal `u64` `count` string. `count` must be positive under
the native solver contract. `probability_weighted_face_positions` has no
`count` field; supplying one is an unknown-field error. Every operation requires
`faces` as a nonempty ordered JSON array with at most 1,024 slots. The 1,024
entry cap is a transport intake bound, independent of probability and roll
limits. It is enforced incrementally without trusting JSON sequence length
hints. An excess 1,025th entry is rejected before that entry is deserialized;
cap overflow is `resource_limit_exceeded`, and an empty array is
`invalid_probability_input`.

Numeric custom-face slots are canonical signed `i64` decimal strings (`0`,
positive canonical decimal, or negative canonical decimal; `+`, `-0`, leading
zeroes and out-of-range values are rejected):

```json
{
  "abi_version": 1,
  "op": "probability_numeric_faces",
  "probability_version": 1,
  "count": "2",
  "faces": ["-1", "-1", "2"]
}
```

The weighted operations require every slot to be an object with exactly two
string fields, `value` and `weight`; positional array/struct entries are not
accepted. Values use the same canonical signed `i64` syntax. Weights are
canonical positive unsigned decimal `u64` strings. The native
`WeightedFaces::new` constructor checks the sum of all weights for `u64`
overflow; a maximum individual weight is valid, while an overflowing total is
`invalid_probability_input`.

```json
{
  "abi_version": 1,
  "op": "probability_weighted_numeric_dice",
  "probability_version": 1,
  "count": "2",
  "faces": [
    {"value": "2", "weight": "1"},
    {"value": "2", "weight": "2"},
    {"value": "-1", "weight": "1"}
  ]
}
```

The same weighted `faces` shape is used for `probability_weighted_face_positions`,
with `op` set to that name and no `count` field. Position outcomes are canonical
unsigned decimal zero-based physical indexes. Equal payloads therefore retain
separate rows/positions and their individual weight masses. Numeric sum outcomes
are canonical signed decimal `i128` strings, allowing sums outside `i64`.

The optional `limits` object and its five non-time `max_*` fields have the H1
semantics and defaults; supplied canonical unsigned decimal strings only tighten
the corresponding native default, including zero. Duplicate or unknown fields,
null limit values, positional top-level requests/limits, wrong JSON value kinds,
and malformed weighted entry objects are `invalid_request`. Noncanonical or
out-of-range count/value/weight strings, zero weights, empty faces, and
nonrepresentable total weight are `invalid_probability_input`.

## Responses and compatibility

All three success responses keep the H1 `result` shape:
`probability_version`, ordered `rows` of `{outcome,mass}`, `failure_mass`, and
the four decimal-string `usage` counters. Fractions remain canonical arbitrary-
precision numerator/positive denominator strings. Signed sums and zero-based
indexes are encoded as decimal strings. The transport serializes each native
PMF row view directly into the fixed response writer; it does not stage a second
list of row strings and never returns a truncated PMF. A response exceeding the
65,536-byte buffer uses `resource_limit_exceeded` with no partial result.

The H1 request, H1 response and legacy non-probability response envelopes and
codes are unchanged. H2 is still a Rust-only binding slice: it makes no JS,
Node.js, browser-runtime, or process-wide memory-bound claim.
