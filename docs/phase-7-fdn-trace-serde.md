# FDN evaluation trace Serde format

This note documents the optional Serde support for FDN evaluation configuration and detailed evaluation traces. It covers the trace/configuration subset of Phase 7; it is not a persistence, snapshot, or replay service.

## Enabling and using Serde

`serde` support is optional. Enable both `serde` and `expressions` to serialize or deserialize `fdn::EvaluationConfig`, `fdn::EvaluationTrace`, and `fdn::EvaluationResult` (for example, with Cargo features `serde,expressions`). The engine defines Serde data models; an application chooses and adds a codec. This does not certify a particular codec: each deserializer must support the methods and data shapes used by the trace/configuration visitors. The repository's trace tests use `serde_json`, not a binary-codec matrix. Data-model equivalence is semantic, not byte-for-byte across codecs. The engine does not prescribe JSON, manage files/databases, or orchestrate persistence/replay.

`EvaluationConfig` has no trace-schema envelope. Its required fields are `expression_limits`, `rounding`, and `max_trace_entries`. Rounding modes are `down`, `up`, `half_down`, and `half_up`; conventions are `directional` and `magnitude`. Wide exact integer fields are encoded as decimal strings in JSON-compatible representations. Optional values are represented as `null`, but nullable fields are required to be present: omitting `max_trace_entries`, `rounding.minimum_magnitude`, or the configured expression-limit options is invalid. `null` disables that optional policy as defined by the corresponding API; it does not disable representational, arithmetic, allocation-failure, or hard wire-safety checks.

`max_trace_entries` is the evaluator's configurable policy limit. Independently, Serde trace input and output have the hard `MAX_SERDE_TRACE_UNITS = 1_000_000` safety bound. That bound is not configurable, does not depend on expression limits, and is a count of retained logical trace records/references, not a byte or process-memory guarantee.

## Versioned trace envelope and wire shape

`EvaluationTrace` carries `schema_version` and `fdn_version`, followed by `root`, `final_value`, and `entries`. `EvaluationResult` carries the same two versions, the exact `value`, a trace body (`root`, `final_value`, `entries`), `budget_usage`, and `trace_usage`. Schema version is `1`; FDN notation version is `1`. Unknown versions are rejected explicitly; data is not silently reinterpreted or migrated. Rational numerators and denominators use canonical, reduced decimal-string fields in JSON-compatible formats, preserving the full integer range.

The `entries` value is one flat, ordered sequence. Each entry is an externally tagged, one-key object. For example, a scalar operation might contain:

```json
{
  "node": {
    "node": 0,
    "operation": {"integer": {"value": "2"}},
    "value": {"numerator": "2", "denominator": "1"},
    "reference_count": 0
  }
}
```

Trace entry variants are `node`, `node_reference`, `pool`, `sample`, `modifier`, `modifier_snapshot`, `modifier_identity`, and `final_snapshot`. Operation, modifier, and face-bound variants use the same externally tagged form; unit variants may be represented as their variant string by the selected codec. Variant payloads reject unknown fields. The flat entries encode operation references, pool records, samples, modifiers, snapshots, and identities as ordered records rather than nested trace vectors. This lets the decoder apply one aggregate cap instead of multiplying independent nested-vector caps. The selected codec may have its own additional input-size or nesting limits.

Nullable trace fields are also required to be present. Examples include `sample.parent_id`, `modifier.scalar_result`, and the optional condition/extra-roll count on an explosion modifier. Their `null` values are meaningful and are not interchangeable with omission. The serializer preserves sample IDs, parent/root lineage, physical face indices (including duplicate custom faces), exact sampled/current values, active-pool snapshots, modifier order, exact rational values, and the original counter values.

Deserialization does not trust a sequence size hint to reserve memory: the flat sequence grows fallibly and is capped while read. The cap applies to the whole trace, and structural validation checks its counted logical units. Variant records and their fields are decoded directly through externally tagged enum variants and strict typed payloads. In particular, the format does not use internally tagged `type` enums that first collect arbitrary non-tag field values before validating their types. Malformed large values in a wrong-typed field therefore fail at typed field decoding rather than being buffered as an untyped tagged payload. This is a bounded allocation policy, not a promise of a hard byte-level or process-wide memory cap for every possible codec.

## Validation and counter scope

Deserialization validates supported schema/notation versions, canonical exact rationals, flat-record order and counts, node IDs and references, owner relationships, pool and modifier structure, sample identity/lineage, local result/final-value agreement, and minimum consistency of usage counters. `EvaluationTrace::validate_structure` performs these structural checks explicitly. Structural validation does **not** evaluate expression operators from the trace or check that a random source produced the listed samples.

When the immutable input expression is available, `validate_against_expression` adds a diagnostic cross-check: it compares traced node operations/references with AST nodes, pool face shape and modifiers with the expression, initial sample counts, and sampled values/face positions with the expression's exact face definitions. This is still not evaluator replay: it does not rerun modifiers/arithmetic or reproduce RNG calls, and cannot prove that a particular RNG generated the trace. Stored traces and their counters are unauthenticated input; applications that need authenticity must provide their own integrity/authentication mechanism.

A result's trace is local to that result. In ordered multi-expression evaluation, `trace_usage` and `budget_usage` may be cumulative across the batch and can therefore exceed the local trace's logical units or local sample count. Validation requires these counters to cover the local retained trace/samples, but does not require equality. A lower counter is structurally inconsistent; a larger counter is accepted to accommodate cumulative scope. The structural check cannot establish that a supplied larger value corresponds to real work or an actual batch.

## Compatibility note

The flat sequence and aggregate cap are stable design choices for this schema. The one-key externally tagged wire shape is deliberately used so variants can be decoded directly under strict field validation. Since this format is unreleased, clients must not rely on an earlier internally tagged candidate shape. A future intentional incompatible wire change requires an explicit schema-version policy rather than silent reinterpretation.
