# Phase 8 — FDN metadata through WASM

`describeExpressionAst(astJson)` and `expressionVocabulary()` expose read-only
metadata projected from the canonical FDN engine. They do not sample, accept an
RNG snapshot, or consume random state. The browser smoke exercises both calls.

## Native AST versus description

`parseExpression(source)` returns the Phase 7 AST as opaque JSON text. Pass that
exact string to `describeExpressionAst`; do not `JSON.parse`, edit, or
`JSON.stringify` it again. The native v1 AST has `schema_version`,
`fdn_version`, `root`, and one flat, ordered `entries` array of externally
tagged values. For example, a standard-dice node is shaped like:

```json
{"schema_version":1,"fdn_version":1,"root":0,"entries":[{"node":{"id":0,"kind":{"dice_pool":{"count":1,"faces":{"standard":{"sides":18446744073709551615}}}}}}]}
```

The full-u64 `sides` value is an unquoted JSON integer token. The native AST
schema and ordering rules are defined in [Phase 7 FDN expression Serde](phase-7-fdn-ast-serde.md).

The description is a separate, web-only diagnostic projection, not native AST
interchange data and **not suitable for AST round-trip or reconstruction**. Its
v1 shape is `{ fdn_version, root, measurements, nodes }`. `fdn_version`,
`root`, node `id`s, child `node` references, and function `argument_index` values
are safe JavaScript Numbers. `measurements` fields are `bigint` (except
`maximum_logical_draws`, which may be `null`). Node `kind`, `children`, `data`,
and `details` retain typed structure and order. Exact payload values and IDs in
`data` and `details` are canonical decimal strings; ordered auxiliary records
use tags such as `custom_face`, `modifier`, and `argument`. These diagnostics
are derived from the core description and native AST serializer, not a second
JavaScript AST model.

`expressionVocabulary()` returns `{ fdn_version, entries }` in canonical engine
order. Each entry supplies its token and category, operand types and
cardinalities, min/max arity, precedence, aliases, contextual flag, and
explanation. The categories and exact entry order below are the FDN v1 list
from the canonical engine; repeated tokens are separate contextual/signature
entries, not duplicates to merge:

| Order | Token | Category |
|---:|---|---|
| 1 | `uint` | `literal` |
| 2 | `signed_int` | `literal` |
| 3 | `d` | `dice_pool` |
| 4 | `%` | `face_definition` |
| 5 | `F` | `face_definition` |
| 6 | `[` | `face_definition` |
| 7 | `]` | `delimiter` |
| 8 | `,` | `delimiter` |
| 9 | `kh` | `selection` |
| 10 | `kl` | `selection` |
| 11 | `dh` | `selection` |
| 12 | `dl` | `selection` |
| 13 | `r` | `reroll` |
| 14 | `ro` | `reroll` |
| 15 | `!` | `explosion` |
| 16 | `mi` | `face_bound` |
| 17 | `ma` | `face_bound` |
| 18 | `cs` | `counting` |
| 19 | `cf` | `counting` |
| 20 | `=` | `comparison` |
| 21 | `!=` | `comparison` |
| 22 | `condition` | `comparison` |
| 23 | `bare_count` | `count_shorthand` |
| 24 | `>` | `comparison` |
| 25 | `>=` | `comparison` |
| 26 | `<` | `comparison` |
| 27 | `<=` | `comparison` |
| 28 | `+` (unary) | `arithmetic` |
| 29 | `-` (unary) | `arithmetic` |
| 30 | `+` (binary) | `arithmetic` |
| 31 | `-` (binary) | `arithmetic` |
| 32 | `*` | `arithmetic` |
| 33 | `/` | `arithmetic` |
| 34 | `%` (remainder) | `arithmetic` |
| 35 | `(` | `delimiter` |
| 36 | `)` | `delimiter` |
| 37 | `{` | `delimiter` |
| 38 | `}` | `delimiter` |
| 39 | `min` | `function` |
| 40 | `max` | `function` |
| 41 | `clamp` | `function` |
| 42 | `abs` | `function` |
| 43 | `floor` | `function` |
| 44 | `ceil` | `function` |
| 45 | `trunc` | `function` |
| 46 | `round` | `function` |
| 47 | `ASCII whitespace` | `whitespace` |

For example, `!` reports `condition` and `unsigned_integer` operands, both
`optional`, with arity 0–2; `[` reports a `signed_integer` operand with
`one_or_more` cardinality and arity 1–unbounded (`max_arity: null`). Use the
returned signatures rather than reconstructing grammar rules in a host.

## Limits and errors

Limits are measured in UTF-8 bytes and apply independently:

| Resource | Limit |
|---|---:|
| Native AST JSON text accepted by metadata/AST calls or returned by parsing | 32,768 bytes |
| Complete WASM request envelope | 65,536 bytes |
| Complete WASM response envelope | 65,536 bytes |

A legal 32-KiB AST string may exceed the request-envelope cap after JSON
escaping and envelope fields. Oversize AST input, an encoded AST request that
exceeds the buffer, or an oversized metadata/AST response fails with structured
`FourFaamWasmError` code `resource_limit_exceeded`; results are never silently
truncated. Invalid native ASTs use the normal structured expression error.
For all native AST fields, tags, numeric encodings, and validation rules, see
the Phase 7 contract linked above.
