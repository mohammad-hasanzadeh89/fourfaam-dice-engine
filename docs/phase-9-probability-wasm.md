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

# Phase 9 H3 — finite FDN scalar and analytical exploding-die endpoints

H3 adds two ABI v1 operations to the Rust transport. Both decode the original
request bytes strictly and delegate to the canonical native probability APIs;
they do not draw from, read, or alter RNG state or a snapshot. These are exact
analysis operations, not runtime roll operations. They reuse H1's
`probability_version: 1`, optional `limits` rules and stable error envelope.
H1's five analysis limits and defaults apply; supplied canonical unsigned
`u64` decimal strings only tighten their respective defaults, including zero.
No `max_elapsed`, callback, clock or runtime `max_draws` field is accepted.
The fixed 65,536-byte transport buffers still apply: oversized requests use
`request_too_large`, and an oversized success response becomes
`resource_limit_exceeded` with no partial result.

Both request schemas require strict top-level JSON objects: unknown or
duplicate top-level fields, wrong JSON value kinds, and invalid `null` fields
are rejected with `invalid_request`. The `limits` object is strict as in H1.
The operation and version fields are `abi_version: 1`, the exact operation
name, and numeric `probability_version: 1`. ABI version errors, unsupported
probability versions, invalid requests/inputs, unsupported analyses, resource
exhaustion, and checked execution failures use the H1 error envelope and codes.

## `probability_finite_expression`

This operation accepts exactly one non-null input: `source` or `ast_json`.
`source` is FDN source text parsed with the native structural defaults: a
4,096-byte source cap, 1,024 structural nodes, and depth 64. Native
representation and input-safety checks also remain active. H3 validation
disables the runtime sampling-policy caps `max_work_units` (1,000,000),
`max_logical_draws` (10,000), and `max_raw_rng_calls` (100,000); those rolling
limits do not cap exact analysis. They are separate from the request's five
probability-analysis limits.

`ast_json` is a string containing opaque native Phase 7 AST JSON text, not an
AST object in the request; it is decoded using the native expression schema
and is capped at 32,768 UTF-8 bytes. These source/AST text caps are independent
of the overall request/response buffer cap. A source-byte, parser-allocation,
parser-representation, or retained native structural-limit failure returns
`resource_limit_exceeded`; malformed FDN syntax or semantics return
`invalid_probability_input`. An `ast_json` string over 32,768 bytes returns
`resource_limit_exceeded`. Once an in-cap `ast_json` string reaches native
expression-schema deserialization, any deserialization error—including native
validation, wire-representation, or allocation failures—is mapped to
`invalid_probability_input`. If AST deserialization succeeds but subsequent
H3 validation exceeds a retained native structural or representation limit,
the result is `resource_limit_exceeded`. The operation does not accept both
fields, neither field, or null in place of either.

A request may also include `rounding` and `limits`. If supplied, `rounding`
must be an object with exactly these required fields:

```json
{
  "mode": "HalfUp",
  "convention": "Magnitude",
  "minimum_magnitude": null
}
```

Enum values are case-sensitive native names: `mode` is `Down`, `Up`,
`HalfDown` or `HalfUp`; `convention` is `Directional` or `Magnitude`.
`minimum_magnitude` is required when the object is present and must be either
JSON null or a canonical unsigned `u128` decimal string (including `"0"`).
Unknown and duplicate fields, JSON numbers or other wrong JSON kinds, invalid
enum names, missing required fields, and null for `rounding` itself are
rejected with `invalid_request`. A noncanonical or out-of-range decimal string
for `minimum_magnitude` returns `invalid_probability_input`. If `rounding` is
omitted, the native `RoundingConfig::default()` applies: `HalfUp`, `Magnitude`,
and no minimum magnitude. This configuration governs FDN `round(...)`
evaluation; it does not implicitly round every final scalar outcome. This
generic FDN default is not the 4Faam6 profile rounding default.
The optional `limits` object has exactly the H1 five fields and semantics; it
controls analysis resources, not rolling.

Example request:

```json
{
  "abi_version": 1,
  "op": "probability_finite_expression",
  "probability_version": 1,
  "source": "round(1d4/2)",
  "rounding": {
    "mode": "Down",
    "convention": "Directional",
    "minimum_magnitude": null
  }
}
```

The success `result` follows H1's PMF shape: `probability_version`, ordered
`rows`, explicit `failure_mass`, and the four decimal-string `usage` counters.
Each row's scalar `outcome` is a rational object with canonical signed
`i128` numerator and positive `u128` denominator decimal strings; unlike H1's
integer outcomes, it is not a single decimal string. Each row's `mass` and
`failure_mass` are exact canonical arbitrary-precision fractions with decimal
string numerator and positive denominator. Rows are in ascending rational
value order. For example, the rows for `1d4/2` are:

```json
[
  {"outcome":{"numerator":"1","denominator":"2"},"mass":{"numerator":"1","denominator":"4"}},
  {"outcome":{"numerator":"1","denominator":"1"},"mass":{"numerator":"1","denominator":"4"}},
  {"outcome":{"numerator":"3","denominator":"2"},"mass":{"numerator":"1","denominator":"4"}},
  {"outcome":{"numerator":"2","denominator":"1"},"mass":{"numerator":"1","denominator":"4"}}
]
```

The exact failure mass is a separate result, not silently discarded or
renormalized into successful rows; it can be positive, and an all-failure
analysis can have no rows. It represents reachable sample-dependent checked
numeric failures (for example division by zero or arithmetic overflow), not
invalid input, unsupported analysis, or analysis-budget exhaustion. Those
latter conditions return errors instead. Finite analysis uses the native
validated expression and exact scalar evaluator. Unsupported valid FDN
compositions return `unsupported_probability_analysis`; in particular an
unbounded exploding pool cannot be represented as a finite PMF and is not
truncated here. This API makes no claim that every syntactically valid FDN
composition has a finite-analysis implementation.

## `probability_exploding_die`

This operation takes exactly one non-null input: `sides`, `source`, or
`ast_json`. `sides` is a canonical unsigned `u64` decimal string and must be
at least 2. `source` uses the FDN parser and source cap described above;
`ast_json` uses the strict native Phase 7 decoder, AST-text cap, and error
mapping described above. For either path, native expression validation
retains structural defaults while runtime sampling-policy caps remain disabled
as described above.
If an expression is supplied, the native analytical recognizer accepts only a
validated single standard die (one pool, count one, more than one side)
with exactly one unbounded maximum-face explosion. The default `!` trigger, or
an explicit trigger proven equivalent to the maximum physical face, is
accepted. Finite explosions, multiple dice, multiple modifiers, custom/Fate/
percentile faces, a non-maximum trigger, and other expression shapes are
unsupported; they are not simplified, approximated or treated as a finite
PMF. Invalid or nonterminating expressions remain invalid inputs rather than
unsupported valid analyses.

The required `query` is exactly one of `probability_of`,
`cumulative_probability` or `expectation`. The first two require a non-null
`outcome` canonical unsigned `u128` decimal string (zero is valid);
`expectation` forbids the `outcome` field entirely. Query names, input
alternatives, and outcome rules are strict: for example, `outcome: null` is
not omission.

For `s` sides, the analytic die has minimum outcome 1 and unbounded maximum.
Its response `range` is therefore `{"minimum":"1","maximum":null}`; the
range is not clipped to a runtime roll budget or to `u128`. The requested
`probability_of` and inclusive `cumulative_probability` values, and the
`expectation`, are returned as exact fractions in `value`; the response has no
PMF rows, failure mass or usage field. For `x = k*s + r`, where
`0 <= r < s`, the point mass is zero when `r = 0`, and otherwise is
`1 / s^(k+1)`. Thus the distribution has holes at positive multiples of `s`.
The inclusive CDF is zero at `x = 0`; for positive `x`, it is
`1 - 1/s^k` when `r = 0`, and `1 - (s-r)/s^(k+1)` when `r > 0`. Its exact
expectation is `s*(s+1)/(2*(s-1))`.

Example `probability_of` request and response for outcome 4 on a d6:

```json
{"abi_version":1,"op":"probability_exploding_die","probability_version":1,"sides":"6","query":"probability_of","outcome":"4"}
```

```json
{"abi_version":1,"ok":true,"result":{"probability_version":1,"range":{"minimum":"1","maximum":null},"value":{"numerator":"1","denominator":"6"}}}
```

The direct `sides` input supports the full `u64` range subject to `sides >= 2`;
query outcomes support the full `u128` range. Exact query work is subject to
the H1 analysis limits and can return `resource_limit_exceeded`; there is no
finite-support cutoff. Each analytic query uses no RNG or runtime roll budget.

H3 remains a Rust transport slice. It adds no JavaScript/TypeScript API and
makes no Node.js, browser-runtime, or broader runtime-support claim.
