# Phase 4: bundled declarative 4Faam6 profile

The expressions-gated `fourfaam_dice_engine::fourfaam6` module exposes the
canonical FDN rule profile `fourfaam.engine/4faam6@1`. It is compiled typed IR
built with the generic `fdn::profile::ProfileBuilder` and `PureOperation`; it is
not a second resolver, a text-based rules script, or a sampler. All 4Faam6
arithmetic, critical selection, orientation, decisions, shifts, and derived
facts pass through the common generic profile evaluator.

Construct a [`StandardProfile`](../crates/fourfaam-dice-engine/src/fourfaam6/standard.rs)
once and retain it for reuse:

```rust,ignore
use fourfaam_dice_engine::fdn::profile::{
    InputValue, PreflightLimits, SampleBinding,
};
use fourfaam_dice_engine::fourfaam6::{standard_profile, StandardOutput};

let profile = standard_profile()?; // validates/parses the one embedded `4d6`
let modifiers: [i128; 0] = [];
let advantage_sources: [i128; 0] = [];
let independent_shifts: [i128; 0] = [];
let inputs = [
    InputValue::Integer(14),
    InputValue::IntegerList(&modifiers),
    InputValue::IntegerList(&advantage_sources),
    InputValue::IntegerList(&independent_shifts),
    InputValue::Boolean(true),
    InputValue::OptionalIntegerRange(None),
];
let plan = profile.preflight(&inputs, PreflightLimits::default())?;
// A future typed adapter samples the declared expression once after preflight.
let raw_faces = [4_i128, 3, 2, 3];
let bindings = [SampleBinding::new(&raw_faces)];
let result = plan.evaluate(&bindings)?;
let final_tier = result
    .output(profile.output_id(StandardOutput::FinalRollerTier))
    .expect("declared output");
# Ok::<(), fourfaam_dice_engine::fdn::profile::ProfileError>(())
```

`standard_profile()` creates one reusable profile instance. It parses `4d6`
once during that construction and retains the validated FDN expression. Reusing
that instance for preflight/evaluation does not parse the expression again.
Callers must supply every input; no input defaults are implicit. Use empty
slices for absent source lists and `None` for an unlimited combined-shift range.
The profile itself is RNG-free. Manual raw-face values and externally sampled
values use the same validated `SampleBinding` evaluation path.

## Stable ordered input schema

Inputs are required in exactly this order, with the following generic typed IR
value types:

| Position | Name | Type and contract |
|---:|---|---|
| 0 | `td` | Signed `i128` target difficulty. |
| 1 | `modifiers` | Ordered signed `i128` list, at most 256 values. |
| 2 | `advantage_sources` | Ordered signed `i128` list, at most 256 values. |
| 3 | `independent_shifts` | Ordered signed `i128` list, at most 256 values. |
| 4 | `natural_criticals_enabled` | Boolean critical policy. |
| 5 | `combined_shift_limit` | Optional inclusive signed `i128` range; a present range must be ordered and contain zero. `None` means unlimited. |

The three source-list lengths are independent, with a combined input-list cap
of 1,024 values. Profile preflight validates exact count/order, runtime types,
per-list and aggregate bounds, range constraints and fixed sample shape before
an adapter should request random values. The limits are part of this bundled
profile and cannot be raised through a preflight call. `PreflightLimits` may
further lower aggregate-list, sample-value, and work limits. The profile's
maximum evaluator budget is 100,000 work units per evaluation; evaluation
performs no sampling or approximation and reports budget exhaustion explicitly.

Preflight/evaluation returns the generic structured `ProfileError` for a wrong
input count/type, a per-list or aggregate overrun, an invalid optional range,
wrong sample-binding count/length or physical face, checked `i128` arithmetic
overflow, work exhaustion, or allocation failure. Call preflight before asking
an external sampler for values so all option/shape errors are rejected first.

## Fixed sample declaration

There is one ordered sample declaration, named `faces`, whose retained FDN
expression is exactly `4d6` and whose required binding length is four. The
sequence order is always `[Gold, White, Black, Red]`; each physical face must
be in `1..=6`. Red participates in the raw sum and matching-face detection but
is never an orientation candidate. A single reusable `StandardProfile`
instance contains this already-parsed validated expression.

## Stable ordered output schema

Outputs are declared in the following order. The public `StandardOutput` enum
provides the corresponding slot identifier through `StandardProfile::output_id`
without exposing or requiring callers to construct raw positional IDs. All
outputs are materialized by the generic profile evaluator.

| Position | Output name / selector | Value type and encoding |
|---:|---|---|
| 0 | `faces` / `Faces` | Borrowed ordered integer list `[G, W, B, R]`. |
| 1 | `gold` / `Gold` | Gold raw face, integer. |
| 2 | `white` / `White` | White raw face, integer. |
| 3 | `black` / `Black` | Black raw face, integer. |
| 4 | `red` / `Red` | Red raw face, integer. |
| 5 | `td` / `TargetDifficulty` | Supplied target difficulty, integer. |
| 6 | `modifiers` / `Modifiers` | Borrowed original ordinary modifier list. |
| 7 | `advantage_sources` / `AdvantageSources` | Borrowed original eligible advantage source list. |
| 8 | `independent_shifts` / `IndependentShifts` | Borrowed original independent tier-shift list. |
| 9 | `natural_criticals_enabled` / `NaturalCriticalEnabled` | Supplied Boolean policy. |
| 10 | `combined_shift_limit` / `CombinedShiftLimit` | Supplied optional inclusive range. |
| 11 | `raw_total` / `RawTotal` | Sum of all four faces, integer. |
| 12 | `net_modifier` / `NetModifier` | Sum of ordinary modifiers, integer. |
| 13 | `raw_advantage` / `RawAdvantage` | Uncapped sum of advantage sources, integer. |
| 14 | `advantage_state` / `AdvantageState` | Advantage after the fixed `-2..=2` cap, integer. |
| 15 | `advantage_modifier` / `AdvantageModifier` | `-2`, `0`, or `2`, integer. |
| 16 | `advantage_shift` / `AdvantageShift` | Double-state shift `-1`, `0`, or `1`, integer. |
| 17 | `total_modifier` / `TotalModifier` | Ordinary plus advantage modifier, integer. |
| 18 | `modified_total` / `ModifiedTotal` | Raw total plus total modifier, integer. |
| 19 | `matching_face` / `MatchingFace` | Optional integer face occurring at least three times; retained even if natural criticals are disabled. |
| 20 | `natural_critical` / `NaturalCritical` | Integer event code: `-1` natural critical failure, `0` no natural event (including disabled policy), `1` natural critical success. |
| 21 | `orientation_role` / `OrientationRole` | Optional integer role: `0` Gold, `1` White, `2` Black. `None` for an active natural critical. |
| 22 | `initial_tier` / `InitialTier` | One-based roller tier before combined shift, integer. |
| 23 | `independent_shift` / `IndependentShift` | Sum of independent shift values, integer. |
| 24 | `combined_shift` / `CombinedShift` | Advantage shift plus independent shift, before optional limit, integer. |
| 25 | `limited_shift` / `LimitedShift` | Combined shift after optional range, integer. |
| 26 | `applied_shift` / `AppliedShift` | Actual final minus initial tier after the final `1..=8` clamp, integer. |
| 27 | `final_roller_tier` / `FinalRollerTier` | One-based final roller tier, integer. |
| 28 | `tier_index` / `TierIndex` | Zero-based roller-tier index, integer. |
| 29 | `effective_critical_tier` / `EffectiveCriticalTier` | Boolean: final tier is 1 or 8, regardless of whether it was natural. |
| 30 | `final_success` / `FinalSuccess` | Boolean: final roller tier is at least 5. |
| 31 | `harmful_effect_tier` / `HarmfulEffectTier` | Standard compatibility inversion `9 - final roller tier`, one-based integer. |
| 32 | `harmful_effect_index` / `HarmfulEffectIndex` | Zero-based compatibility index `harmful effect tier - 1`. |

The result preserves natural-critical event/policy and effective final critical
tier separately. Harmful-effect tier/index are compatibility facts only; they
do not replace or mutate roller tier/index and do not select an effect table.
No effect tables, typed convenience result adapter, random runner, probability
analysis, serialization, or application-owned rules are part of this profile.

## Verification

`tests/fourfaam6_profile.rs` imports the independent plain-Rust oracle from
`tests/support/fourfaam6_reference.rs`. It compares every ordered face tuple
(1,296) in each of 18 fixture scenarios, including both critical policies,
multiple TDs and ordinary modifiers, all five advantage states, cancellation,
positive/negative and asymmetric shifts, combined-cap ordering, and the full
set of 33 output values. The scenarios explicitly cover matching-face and
orientation facts, all shift stages, final tier/index, critical distinctions,
and harmful compatibility tier/index.
