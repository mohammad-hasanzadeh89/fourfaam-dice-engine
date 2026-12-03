# Phase 7: FDN expression Serde contract

`Expression` implements Serde only with the optional crate `serde` feature (and the existing `expressions` feature). This is an engine-owned, format-independent AST schema; it is not FDN source text, a persistence system, or a replay record. The FDN notation version and this AST wire-schema version are independent. Schema changes that alter field names, entry variant names, encodings, ordering, or validation rules require an explicit schema-version policy; unknown fields and unknown enum variants are rejected. No migration from another version is performed.

## Envelope and ordered flat entries

The envelope has exactly these fields:

```json
{
  "schema_version": 1,
  "fdn_version": 1,
  "root": 2,
  "entries": []
}
```

`schema_version` is the expression wire schema (`FDN_AST_SCHEMA_VERSION = 1`); `fdn_version` is the FDN notation version; `root` is a `NodeId` encoded as a `u32` integer. `entries` is one flat, ordered sequence of externally tagged enum values. There is no `type` discriminator field. For example, each entry is encoded as one of:

```json
{"node":{"id":0,"kind":{"integer":{"value":"7"}}}}
{"custom_face":{"owner":1,"position":0,"value":"-5"}}
{"modifier":{"owner":1,"position":0,"modifier":{"keep_highest":{"count":2}}}}
{"argument":{"owner":2,"position":0,"child":1}}
```

Node IDs are their exact scalar-node postorder indexes. The `kind` value is also externally tagged, with variants `integer`, `dice_pool`, `unary`, `binary`, and `function_call`; unary and binary operators are explicit typed values and carry explicit child IDs. Function calls carry a typed function and are followed by ordered argument entries. The entry and node-kind variants each have a single variant-name key whose value contains that variant's typed fields.

A node entry is followed by all its auxiliary entries before the next node entry. Node IDs must be contiguous and in postorder. Auxiliary owner references and positions must match their enclosing node and contiguous zero-based ordering. The expression tree edges retain the exact semantic grouping of operators (for example, `a-(b-c)` has a different child graph from `(a-b)-c`); redundant source parentheses are not separate semantic AST nodes and original source spelling/whitespace is not retained. Explicit unary nodes are never normalized to signed literals.

Pool face shapes are externally tagged: `standard` carries `sides` (for example, `{"standard":{"sides":6}}`), while the unit variants serialize as the strings `"percentile"`, `"fate"`, and `"custom"`. Pool modifiers are externally tagged variant objects and encode all v1 selection, reroll, explosion, face-bound, and terminal-count variants. Face bounds likewise use variant-name keys such as `{"minimum":{"value":"-5"}}`. Unit enums such as reroll mode and comparison/operator names use their lowercase string names. In an `explode` modifier, both `condition` and `max_extra_rolls` are required fields: each is either `null` or its typed value. Explicit `null` retains the AST meaning of no trigger override or unbounded extra rolls; omitting either field is a decode error. The decoder does not parse FDN text or infer a parser-only shortcut: it reconstructs the complete typed tree, including valid programmatic trees that have no equivalent notation text.

## Exact numeric encodings

All `i128` AST data (integer nodes, custom faces, comparison operands and face bounds) uses the foundation's canonical signed decimal string adapter. Its grammar is `0` or an optional `-` followed by decimal digits, with no `+`, leading zeroes, `-0`, non-decimal spelling, or out-of-range value. This preserves the complete signed `i128` domain in JSON and `serde_json::Value` without a floating-point conversion. `u64` counts, sides, limits, and sequence positions use Serde's unsigned-integer data model and JSON integer tokens; do not route them through JavaScript `Number` when values may exceed `2^53-1`. Node IDs and `u32` child references are unsigned integer tokens. Enum names and field names shown above are stable and case-sensitive.

## Validation and resource policy

The single hard Serde AST policy is `MAX_SERDE_AST_UNITS = 1_000_000`, exported under `fdn` when Serde is enabled. Every scalar node, custom-face entry, pool-modifier entry, and function-argument entry consumes one unit. All these structures share the one bounded flat sequence; no nested input-controlled AST vectors exist. Decoding uses the crate's bounded sequence visitor: it does not reserve based on an untrusted size hint, retains at most the cap, and rejects an over-cap sequence. Encoders reject over-cap expressions too. Each per-node reconstruction vector is created only after the flat input has been bounded and can collectively contain no more entries than that same cap. The AST schema is shallow and flat; input cannot select recursive AST nesting.

All four wire enums (entries, node kinds, modifiers, and face bounds) use externally tagged Serde representation. Each variant is decoded directly into its typed fields; Serde does not first buffer arbitrary variant-map values as generic `Content`. Thus, for example, a deeply nested sequence where a numeric node ID is required is rejected as a type error at that field rather than traversed as a generic payload. The flat-unit cap still bounds the AST's aggregate node/auxiliary-entry storage. This cap is independent of `ExpressionLimits` and `Limits`, cannot be disabled, and is intentionally larger than default policy caps so expressions using permitted custom face lists and valid programmatically constructed trees can be represented. It is a hard AST storage/processing bound, not a promise that a codec's enclosing document has an overall byte cap.

Deserialization checks the schema and FDN versions, node/auxiliary identities and ordering, face/modifier structure, then reconstructs through `ExpressionBuilder` and its normal validation path using policy caps disabled. Thus configurable policy limits do not silently become part of the expression's semantic identity. Mandatory AST representation, checked arithmetic, semantic validation (including modifier order and termination), acyclic single-use references, complete reachability, and root constraints still apply. Applications can revalidate a decoded expression under their desired `ExpressionLimits` before evaluation; evaluation itself also validates before consuming RNG. Unsupported schemas/notation versions, malformed references, invalid modifiers, unreachable or multiply used nodes, and invalid roots are decode errors, not ignored data.

`NodeId` has an independent Serde representation as a `u32` integer. Deserializing an identity alone does not establish that it belongs to any expression. Trace or other enclosing data must validate identities against its owning expression, in addition to validating any trace-specific invariants. `ExpressionLimits` is serialized as a strict-field object matching its Rust fields, including nested `dice: Limits`. Every optional cap (`max_source_bytes`, `max_nodes`, `max_depth`, and the five nested `Limits` caps) is required to be present and is either explicit `null` or a nonnegative integer; omission is a decode error. Explicit `null` disables only that policy cap. Policy values are application data and do not weaken the mandatory AST wire cap.

## Feature and compatibility boundaries

With `serde` but without `expressions`, `Expression` and this AST schema are unavailable while foundation Serde types remain usable. Without `serde`, the AST and parser/evaluator APIs remain usable and acquire no Serde dependency at call sites. Serde data formats need semantic equivalence, not identical physical bytes. JSON object key order, whitespace, binary framing, compression, and persistence are not contractual. The AST schema does not record an RNG state, evaluation result, trace, embedded profile identity, source text, or replay operation sequence; enclosing versioned DTOs remain responsible for their own identities and validation.
