# Phase 6: unified Rust request API

The Phase 6 API adds one small, statically dispatched route for common rolls while preserving each earlier explicit-RNG function and structured error contract. A request borrows reusable definitions, and its associated output and error types remain concrete. There is no request erasure, global RNG, dynamic dispatch, cloning of expressions/profile options, or reparsing during rolling.

## Explicit and stateful calls

```rust
use fourfaam_dice_engine::{DiceEngine, DiceRequest, Limits, RawU64Rng, roll, roll_with_limits};

struct Script([u64; 4], usize);
impl RawU64Rng for Script {
    fn next_raw_u64(&mut self) -> u64 {
        let word = self.0[self.1];
        self.1 += 1;
        word
    }
}

let mut functional_rng = Script([1, 2, 3, 4], 0);
let functional = roll(&mut functional_rng, DiceRequest::new(4, 6))?;

let mut engine = DiceEngine::new(Script([1, 2, 3, 4], 0));
let stateful = engine.roll(DiceRequest::new(4, 6))?;
assert_eq!(functional, stateful);

let mut bounded_rng = Script([1, 2, 3, 4], 0);
let bounded = roll_with_limits(
    &mut bounded_rng,
    DiceRequest::new(4, 6),
    Limits::default(),
)?;
assert_eq!(functional, bounded);
# Ok::<(), Box<dyn std::error::Error>>(())
```

The functional `roll` default and `DiceEngine::new` use the same default Phase 1 limits. `roll_with_limits` and `DiceEngine::with_limits` provide explicit global/engine policy. Existing calls such as `dice::roll_dice_with_limits`, `profile.roll_with_config`, and the engine's existing specific methods are unchanged and remain available.

Available core request builders are:

- `DiceRequest::new(count, sides)` for ordinary numeric dice.
- `NumericFacesRequest::new(count, &faces)` for validated ordered signed numeric faces.
- `WeightedFacesRequest::new(count, &faces)` for validated weighted, possibly symbolic payloads.
- `ExpressionRequest::new(&expression)` for an already-parsed reusable FDN AST (`expressions`).
- `StandardProfileRequest::new(&standard_profile, options)` for typed sampled 4Faam6 (`expressions`).
- `ProfileSampleRequest::new(&preflight)` for ordered sampling of any already validated generic profile (`expressions`).

Requests have `with_limits` builders. Expression and profile sampling requests additionally accept `with_config(EvaluationConfig)` to preserve FDN source/AST/dice, trace, and rounding settings. All inputs are borrowed; the requests do not clone face lists, expressions, profiles, or typed option lists. Results and errors are the existing concrete types, e.g. `NumericRoll`/`Error`, `EvaluationResult`/`EvaluationError`, `FourFaam6Result`/`FourFaam6Error`, and `ProfileSampled`/`ProfileSamplingError`.

## Resource policy

For each Phase 1 resource cap, global/engine limits, request-local limits, and (for FDN sampling) `EvaluationConfig.expression_limits.dice` intersect independently: the lower of two `Some` caps wins, a single `Some` remains active against `None`, and only two `None` caps disable that policy. This applies to work, logical draws, raw RNG calls, maximum die sides, and face-list length. The request config's other FDN fields—structural expression limits, trace cap, and rounding—are preserved.

For example, `Limits::unlimited()` disables engine/global ceilings, but cannot override a request's `.with_limits(...)` cap or an expression config's dice policy. A default FDN request also retains `EvaluationConfig::default()` policy. To disable eligible FDN policy caps for a trusted workload, explicitly supply `EvaluationConfig::with_limits(ExpressionLimits::unlimited())` and any other desired trace setting, as well as `Limits::unlimited()` globally. Checked arithmetic, representation limits, and fallible memory-safety checks are never disabled.

Static validation and provable minimum-budget checks continue to happen before RNG use wherever the canonical implementation guarantees it. Such errors do not advance the provider. Runtime failures may advance a BYOR provider; the API does not promise rollback. Rejection sampling and all accepted/rejected raw-word consumption are delegated unchanged to the versioned existing samplers.

## Expressions, typed and generic profiles

An `ExpressionRequest` refers to an immutable parsed or programmatically built `fdn::Expression`; it evaluates through `fdn::evaluate` and returns its full exact result and trace. The optional `EvaluationConfig` uses the ordinary FDN defaults when omitted.

A `StandardProfileRequest` delegates to `StandardProfile::roll_with_config`. Manual resolution remains a separate pure operation (`StandardProfile::resolve`); it receives raw `[Gold, White, Black, Red]` faces and never receives an RNG. Outcome tables and numerical helpers likewise remain pure and compose from the resolved typed tier, for example:

```rust
use fourfaam_dice_engine::fourfaam6::{OutcomeTable, StandardProfile, FourFaam6Options};

fn choose_custom_entry<'a>(
    table: &'a OutcomeTable<i128>,
    resolved: &fourfaam_dice_engine::fourfaam6::FourFaam6Result<'_, '_>,
) -> &'a i128 {
    table.get_index(resolved.tier_index)
}
```

For a generic FDN profile, the request only samples an existing `ProfilePreflight`, returning `ProfileSampled` with ordered raw values and canonical traces. Pure facts are a deliberately separate second stage, not hidden inside a self-borrowing owned result:

```rust
let sampled = engine.roll(ProfileSampleRequest::new(&preflight))?;
let bindings = sampled.bindings(&preflight)?;
let facts = preflight.reborrow().evaluate(&bindings)?;
```

The same `preflight.reborrow().evaluate(...)` route handles caller-supplied manual bindings without any RNG. Reusing the preflight/sample separation ensures the exact generic pure evaluator is shared across sampled and manual inputs.

## Feature availability

The request module, generic trait, ordinary numeric/custom/weighted requests, and explicit/stateful entry points are available in the minimal core. Expression, standard-profile, and generic-profile request types are compiled only under `expressions`, matching the existing FDN and 4Faam6 module gate. No dependencies or Cargo features were added or changed.
