# Phase 8 — native FDN AST through WASM

The WASM wrapper transports and evaluates the existing Phase 7 FDN expression
AST. It does not define another AST model, source notation, evaluator, trace
format, or probability interface. The native schema and its validation rules
are specified in [Phase 7 FDN expression Serde](phase-7-fdn-ast-serde.md).

## JavaScript API and opaque JSON text

The host-neutral `FourFaamDiceEngine` exposes these operations:

```ts
parseExpression(source: string): string;
validateExpressionAst(astJson: string): void;
rollExpressionAst(snapshot: SnapshotInput, astJson: string): ExpressionRoll;
```

`parseExpression` parses FDN v1 in the native engine and returns the native
Phase 7 AST as JSON **text**. Pass that exact string to the other AST methods;
do not `JSON.parse` it, edit it as a JavaScript object, or `JSON.stringify` it
again. In particular, native `u64` counts and sides are JSON integer tokens and
can exceed JavaScript's exact `Number` range. Parsing and re-encoding could
silently change them before the strict native decoder receives the AST.

```js
const astJson = engine.parseExpression('4d6ro2kh3+1/3');
engine.validateExpressionAst(astJson);
const initial = engine.createSnapshot(Uint8Array.from(
  { length: 32 }, (_, index) => index,
));
const astRoll = engine.rollExpressionAst(initial, astJson);
const textRoll = engine.rollExpression(initial, '4d6ro2kh3+1/3');
// For the same explicit snapshot, these complete typed results are equal.
```

Parsing and validation do not consume random state. `rollExpressionAst` uses the
same core FDN evaluator and explicit-snapshot semantics as `rollExpression`.
`ExpressionRoll` contains the exact rational result (with `bigint` numerator
and denominator), a returned snapshot, `bigint` budget counters, trace usage,
and the ordered FDN trace. The typed trace's wide integer values are decimal
strings, not JavaScript numbers. The browser smoke compares the full text and
AST results—including traces, counters and snapshots—and checks their
continuations from the returned snapshot.

## Constructing a native AST

A caller may construct a native AST directly, without first parsing FDN text.
Supply the existing Phase 7 Serde schema as JSON text and pass it unchanged:

```js
const nativeAstJson = `{
  "schema_version": 1,
  "fdn_version": 1,
  "root": 0,
  "entries": [
    {"node": {"id": 0, "kind": {"dice_pool": {
      "count": 1,
      "faces": {"standard": {"sides": 6}}
    }}}}
  ]
}`;
engine.validateExpressionAst(nativeAstJson);
const result = engine.rollExpressionAst(initial, nativeAstJson);
```

The envelope carries the AST schema version (`schema_version`) separately from
the FDN notation version (`fdn_version`), the root `u32` node ID, and one flat,
ordered `entries` array. Entries and node kinds use the schema's externally
tagged, one-key variants, such as `{"node": ...}` and
`{"dice_pool": ...}`; this is not a `type`-discriminator object. Node IDs are
contiguous postorder indices. Auxiliary custom-face, modifier, and function
argument entries follow their owning node in their required order. Signed
i128 values use canonical decimal strings, while u64 fields such as dice count
and standard sides use JSON integer tokens. For example, a full-u64 side count
is written as `"sides":18446744073709551615`, **not** as a quoted value.

The schema is strict: invalid versions, unknown fields or variants, invalid
references/order, malformed numeric encodings, and semantically invalid trees
are rejected by the native decoder/validator. AST JSON is not source text and
does not retain source spelling or whitespace. Consult the Phase 7 AST note for
the complete node, pool, modifier, auxiliary-entry, and validation contract;
clients should construct that schema rather than inventing a parallel object
model.

## Limits and structured errors

Limits are measured in UTF-8 bytes and are independent:

| Input/output | Limit |
|---|---:|
| FDN source passed to `parseExpression` (and text rolling) | 4,096 bytes |
| Native AST JSON text passed to validation/AST rolling, or returned by parsing | 32,768 bytes |
| Complete WASM request envelope | 65,536 bytes |
| Complete WASM response envelope | 65,536 bytes |

Source and AST string limits are checked before WASM marshalling. The wrapper's
full envelope cap still applies independently: JSON escaping and other request
fields can make a legal 32-KiB AST string exceed the request envelope, and a
large response can exceed the response cap. Inputs or outputs are not silently
truncated. Exceeding a source, AST, or envelope budget is reported as a
structured resource/request error rather than returning a partial AST, trace,
or snapshot.

Transport and core failures throw `FourFaamWasmError`, whose stable `code`
and `message` can be inspected. Relevant codes include `invalid_expression`
(for malformed or invalid AST/source), `resource_limit_exceeded`,
`invalid_request`, `invalid_snapshot`, `division_by_zero`, and
`arithmetic_overflow`; branch on the code, not message wording. Source parse
errors may include `span` with zero-based half-open UTF-8 byte offsets. AST
validation errors do not acquire a source span because there is no FDN source
text.

All rolling calls take explicit input state and return a next snapshot only on
success. A failed AST roll throws without returning a result or advanced
snapshot; the caller's snapshot remains available unchanged for retry. There is
no hidden RNG state. To continue, explicitly pass the successful result's
`snapshot` to the next text or AST roll. Reusing the same snapshot and AST is a
deterministic replay under the same ABI and engine versions.

This API is AST transport, validation, and evaluation only. It adds no
probability calculation; Phase 9 probability work remains a separate feature
using the canonical expression semantics.
