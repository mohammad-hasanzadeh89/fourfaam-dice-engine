# Restricted FDN rule profiles (profile IR v1)

`fdn::profile` is a small generic typed-definition layer for reusable pure rules. It is not a second dice roller and does not include the reserved `4faam6@1` standard profile. The profile owns immutable typed inputs, ordered role-addressable fixed-pool FDN declarations, earlier-only pure derived operations, and named typed outputs. Only the sample declarations describe dice; a caller evaluates those expressions elsewhere and binds their raw ordered values. Profile evaluation accepts no RNG and cannot resample.

This split lets a future typed adapter reject every knowable option and aggregate-shape error before sampling, then pass the sampled sequences through the same validated pure path used for manual resolution.

## Definition and stable identity

Build a `ProfileBuilder` with a caller-owned namespace, profile identifier, nonzero definition version, and optional stricter `ProfileLimits`. These identity fields and the ordered definition are stable data; slot IDs are positional within the definition, never process counters or hash-map keys. Input, sample, derived, and output declarations retain order. The public immutable accessors expose the complete typed representation for a later official serializer; this module deliberately provides no serialization adapter.

Slot names are ASCII identifiers (`[A-Za-z][A-Za-z0-9_]*`, at most 64 bytes). Namespace and profile identifiers are at most 64 ASCII alphanumeric/period/underscore/hyphen bytes, begin and end with an alphanumeric byte. Profile version zero is rejected. There are no implicit input defaults: every declared input is supplied in exact schema order, using an empty list or `None` explicitly where appropriate.

```rust
# fn example() -> Result<(), fourfaam_dice_engine::fdn::profile::ProfileError> {
use fourfaam_dice_engine::fdn::{parse, profile};
use profile::{
    InputType, InputValue, PreflightLimits, ProfileBuilder, PureOperation,
    SampleBinding, ValueRef,
};

let mut builder = ProfileBuilder::new("example.rules", "check", 1)?;
let td = builder.add_input("td", InputType::Integer)?;
let modifiers = builder.add_input("modifiers", InputType::IntegerList { max_len: 16 })?;
let dice = builder.add_sample("faces", parse("4d6").expect("valid FDN"))?;
let raw_total = builder.add_derived("raw_total", PureOperation::Sum {
    values: ValueRef::SampleList(dice),
})?;
let modifier_total = builder.add_derived("modifier_total", PureOperation::Sum {
    values: ValueRef::Input(modifiers),
})?;
let modified_total = builder.add_derived("modified_total", PureOperation::Add {
    left: ValueRef::Derived(raw_total),
    right: ValueRef::Derived(modifier_total),
})?;
let success = builder.add_derived("success", PureOperation::Compare {
    left: ValueRef::Derived(modified_total),
    comparison: profile::IntegerComparison::GreaterOrEqual,
    right: ValueRef::Input(td),
})?;
builder.add_output("raw_total", ValueRef::Derived(raw_total))?;
builder.add_output("modified_total", ValueRef::Derived(modified_total))?;
builder.add_output("success", ValueRef::Derived(success))?;
let definition = builder.build()?;

let modifiers_value = [2, -1];
let inputs = [
    InputValue::Integer(14),
    InputValue::IntegerList(&modifiers_value),
];
// This no-RNG step is reusable by a caller before it samples any declaration.
let plan = definition.preflight(&inputs, PreflightLimits::default())?;
assert_eq!(plan.sample_value_count(), 4);
let raw_faces = [4, 3, 2, 3];
let bindings = [SampleBinding::new(&raw_faces)];
let facts = plan.evaluate(&bindings)?;
assert_eq!(facts.outputs().len(), 3);
# Ok(())
# }
```

The sample declaration keeps the existing validated FDN `Expression` by value and exposes it by borrow, along with its name, expected list type, pool shape, face definition, and exact raw-value count. Profile v1 accepts only an expression containing exactly one unmodified `DicePool` node: standard `NdS`, percentile, Fate, or ordered custom numeric faces. Expressions with scalar arithmetic, multiple pools, or any pool modifier (including keep/drop, reroll, explosion, count, or face bounds) cannot be role-addressed and are rejected. This restriction is intentional; a future sampler may invoke the existing FDN evaluator once per declaration, in declaration order, then bind those produced raw pool values here.

Each `ValueRef::SampleIndex` and `ValueRef::SampleList` is reusable. Re-reading a sample has no consumption or reset semantics; it returns the same explicitly bound value. Ordered custom face definitions, including repeated physical entries, remain present in the retained FDN expression. Bindings carry raw numeric values rather than face-position indices, and manual validation checks physical membership (a custom value must occur at least once in its declared face list).

## Typed IR and evaluation semantics

`PureOperation` is a closed enum, not a callback or scripting facility. Profile construction validates every reference, its type, every earlier-only derived dependency, list shape, and operation-specific parameters. Supported operations are:

- Whole-list sums and fixed list indices, including fixed sampled-face indices.
- Checked signed `i128` add, subtract, multiply, signum and absolute value.
- Equality/inequality and ordered comparisons, inclusive-range comparison, integer clamp, and optional inclusive-range clamp.
- Boolean not/and/or. Boolean and/or are eager; use a decision or optional fallback for a lazy guard.
- Optional integer present inspection, extraction, and total fallback. Extraction is fallible when absent; optional fallback evaluates its fallback only when absent.
- Ordered finite decisions with an explicit mandatory fallback. Conditions are checked in order; only the selected branch result is evaluated.
- Unique-frequency detection at a caller-declared positive threshold. It returns no value if no value qualifies and reports ambiguity if multiple distinct values qualify.
- First maximal element among explicit candidate list indices in the supplied priority order. Equal maxima keep the first candidate; the result is that candidate's original list index or `None` for an empty candidate sequence.

All branch/result types must agree. Decision conditions must be Boolean. Fixed indices and priority candidates must be within the statically declared maximum list shape. Dynamic input lists can be shorter than their schema cap; an absent runtime index produces a structured error. Inverted dynamic bounds are errors. Optional ranges with `must_contain_zero: true` are checked during preflight, before any external RNG call; use that input type for a shift limit. A range with `None` applies no clamp.

The evaluator uses a fallibly allocated explicit work stack, not recursive Rust calls. It demand-evaluates derived slots, caches each value once, and skips unused/unselected derivations. This is important: an unselected decision arm containing an overflow or optional extraction failure cannot fail a roll. Every requested output is evaluated in declaration order. An unrequested derived fact may remain unevaluated; `ProfileEvaluation::derived_value` reports this as `None`. To expose all desired intermediate facts, declare them as outputs. The profile layer has no 4Faam-specific callbacks or hidden semantic operations.

Integer-list inputs and raw sample sequences are borrowed from the caller. Evaluation neither clones nor owns those lists. Sums are linear in list length; maximum selection is linear in candidate count; unique-frequency detection uses bounded quadratic comparisons. Each visited value/comparison, fixed operation, selected decision condition, and manually checked physical face consumes work units. Exhaustion returns `ProfileError::WorkLimit`; there is no truncation or approximation.

Preflight uses a bounded iterative abstract-demand pass over declared outputs. It follows eager dependencies and lazy edges only when their conditions/optional values are known from inputs or already-known derived values. Known eager operations use the evaluator's shared operation implementation, so required input-only overflows, absent extractions, and other knowable pure failures are rejected before sampling. Derived dependencies are visited once and shared costs are counted once. Unknown sample-dependent values are not replaced with dummy values: an unknown decision guard defers its result arms and later ordered cases; an unknown optional value defers its fallback. Independent demanded outputs and eager dependencies are still analyzed. For work budgeting, preflight includes the unavoidable per-face binding checks and costs proved mandatory for requested outputs (including declared list-scan lengths where applicable); this is a conservative lower bound, not an execution or a change to `ProfileEvaluation::work_units()`. It does not prove failures whose outcome depends on sampled faces, such as a sample-dependent overflow, optional extraction, frequency ambiguity, or which lazy arm is selected. Those remain runtime errors. Actual evaluation performs and reports its own full work accounting, including data-dependent custom-face comparisons and any selected lazy work.

## Preflight, shape, and manual bindings

`Profile::preflight(inputs, per_call_limits)` checks exact input count and order, runtime types, per-input and aggregate list lengths, optional range constraints, declared aggregate sample count, required input-only failures, and a conservative lower bound on evaluation work. The bound includes mandatory raw-face validation and work that the demand analysis can prove necessary; it caches shared derived dependencies rather than charging them repeatedly. Unknown sampled values propagate conservatively, and unknown lazy conditions defer their conditional edges rather than speculatively evaluating them. The bound is not a prediction of final runtime usage: selected sample-dependent work and extra custom-face membership comparisons are charged during evaluation, whose reported `work_units()` remains unchanged. Arithmetic or other failures that require actual sample values remain runtime errors. It returns a `ProfilePreflight` carrying the validated borrowed inputs, declared sample shape, and effective work budget. A P04-B caller should do this before invoking any RNG, then check its own collective engine limits against `sample_value_count()` and evaluate each declaration once in order.

`ProfilePreflight::evaluate` takes exactly one `SampleBinding` per declaration, in declaration order. Every sequence length must equal its pool's fixed die count. Every integer is checked against that pool's physical range or membership without RNG: standard values are `1..=sides`, percentile values `1..=100`, Fate values are `-1, 0, 1`, and custom values must be listed faces. A sparse custom domain such as `[1, 4, 9]` rejects `2`; no min/max approximation is used. Bindings are borrowed and validated separately per pool. Wrong binding count, pool length, or any physical face is an error before pure outputs are returned.

`Profile::evaluate` is a convenience for callers that already have typed inputs and raw values. It executes the same preflight and pure path, but callers that will sample must explicitly retain the earlier preflight token and perform it first. No API in this module creates or advances an RNG.

## Resource ceilings and errors

Safe `ProfileLimits::default()` caps a definition at 32 input slots, 8 sample declarations, 256 derived operations, 64 outputs, list length 1,024, 4,096 aggregate sample values, 4,096 aggregate input-list values, and 100,000 evaluator work units. Stable v1 hard ceilings are 64 inputs, 32 samples, 1,024 derived slots, 128 outputs, list length 4,096, 65,536 aggregate sample values, 65,536 aggregate input-list values, and 1,000,000 work units. `ProfileLimits` and `PreflightLimits` can lower these caps but reject attempts to raise the hard ceilings. Definition vectors and evaluation caches/stacks use fallible reservation; large input/sample lists remain borrowed. Profile expression ASTs have already passed the existing FDN expression limits before being accepted.

Errors are structured `ProfileError` values: definition/name/reference/type/limit failures, preflight input and range failures, sample count/length/face-membership failures, checked arithmetic or dynamic-range failures, absent optional extraction, ambiguous frequency, work exhaustion, and allocation failures. A profile identity and its version remain inspectable on successful evaluation; no built-in profile identity is reserved or emitted in this prerequisite.

## Scope and verification

This module does not define or bundle the canonical `4faam6@1` profile, add an alternative resolver, sample dice, define outcome tables, analyze probability, serialize data, or model game-owned rule semantics. Later integration should express every requested standard intermediate as ordinary typed derived slots/outputs and invoke this same binding/evaluation path for both sampled and manual raw faces.

The generic tests cover ordered independent samples, repeated binding references, borrowed raw values, all required reusable operator families, branch laziness, checked overflow, exact input and output types, invalid references/definitions/limits, aggregate preflight rejection, and standard/percentile/Fate/sparse-custom manual face validation.
