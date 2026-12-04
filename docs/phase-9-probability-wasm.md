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
