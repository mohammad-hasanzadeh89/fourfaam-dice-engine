# Phase 4: typed Rust 4Faam6 adapter

The expressions-gated `fourfaam_dice_engine::fourfaam6` API is an ergonomic
adapter for the reusable, canonical `4faam.engine/4faam6@1` FDN profile. It
translates typed options into the profile's ordered `i128` inputs, delegates
sampling to the generic FDN profile sampler, and maps the pure evaluator's
outputs into typed Rust facts. It contains no second resolver, per-roll FDN
parser, inner RNG, global cache, or application/game-state rules.

## Reuse one validated standard profile

Construct `StandardProfile` once and use it for sampled rolls and manual
resolutions:

```rust,ignore
use fourfaam_dice_engine::fourfaam6::{
    CombinedShiftLimit, FourFaam6Options, standard_profile,
};
use fourfaam_dice_engine::rng::RawU64Rng;

fn encounter<R: RawU64Rng>(rng: &mut R) -> Result<(), Box<dyn std::error::Error>> {
    let profile = standard_profile()?; // validates and retains the one `4d6`
    let modifiers = [1_i64, -1];
    let advantage_sources = [1_i64, 1];
    let cap = CombinedShiftLimit::asymmetric(-1, 3)?;
    let options = FourFaam6Options::new(14)
        .with_modifiers(&modifiers)
        .with_advantage_sources(&advantage_sources)
        .with_combined_shift_limit(Some(cap));

    let sampled = profile.roll(options, rng)?;
    assert_eq!(sampled.profile_identity.version().get(), 1);
    let _raw_fdn_trace = sampled.trace();
    let _cumulative_sampling_budget = sampled.sampling_budget_usage();
    let _one_based_tier = sampled.final_roller_tier.number();
    let _zero_based_tier_index = sampled.tier_index.as_usize();
    Ok(())
}
```

The required TD is a signed `i64`; there is no implicit difficulty. The
standard defaults are empty ordinary/advantage/shift lists, natural criticals
enabled, and no combined shift cap. `roll` uses `EvaluationConfig::default()`;
`roll_with_config` opts into a caller-selected bounded FDN sampling policy.

Source values and shift bounds are signed `i64` and widen exactly to the
generic profile's checked signed `i128` values. Each ordered source list is
limited to 256 values. `roll` and `resolve` check every list's length before
allocating any widened list, so an over-limit list is rejected before RNG
consumption. Widening allocations use fallible reservation. The list length
bound also ensures the generic checked sums cannot overflow `i128` for valid
typed inputs.

`CombinedShiftLimit::symmetric(maximum)` accepts nonnegative `maximum`,
including zero, and represents `-maximum..=maximum`. Its asymmetric constructor
requires an ordered inclusive range containing zero, e.g. `-1..=3`. The type
keeps these validity conditions established before a roll begins. All shift
sources (the double-advantage state and independent shifts) remain ordered
inputs to the profile; only the profile computes their sums, cap, and final
tier.

## Sampled and manual APIs

`StandardProfile::roll(options, &mut rng)` samples the retained `4d6` once.
`roll_with_config(options, &mut rng, config)` exposes the FDN evaluation policy.
Both preflight typed source lengths and profile inputs before calling
`fdn::profile::sample`. Sampling uses the caller's `RawU64Rng`; it does not
construct another RNG. Static expression/configuration, profile, and option
failures leave the caller RNG untouched. Runtime-dependent failures follow the
canonical FDN BYOR behavior: already-consumed RNG state is not rolled back.

`StandardProfile::resolve([gold, white, black, red], options)` is RNG-free.
The array order is explicitly `[Gold, White, Black, Red]`, and the generic pure
profile evaluator validates the manual face count/range and computes all
outcomes. For example:

```rust,ignore
let manual = profile.resolve([4, 3, 2, 3], FourFaam6Options::new(14))?;
assert_eq!(manual.faces.gold, 4);
assert_eq!(manual.initial_tier.number(), 4);
assert_eq!(manual.trace(), None); // no random expression was sampled
```

`FourFaam6Error` preserves generic `ProfileError` and
`ProfileSamplingError` causes and distinguishes typed-list option errors from
impossible standard-output mapping invariants. Invalid manual faces are
reported by the same profile binding validation used in the generic API.

## Typed result facts

`FourFaam6Result` retains the source TD, all caller-ordered source lists,
natural-critical policy and typed shift cap. The named `FourFaam6Faces` fields
are `gold`, `white`, `black`, and `red`; `FaceRole` names each position.

Every §17.5 result fact is translated from a stable `StandardOutput` slot:

- Raw sum, ordinary modifier sum, uncapped advantage sum, capped
  [`AdvantageState`], advantage modifier/shift, total modifier and modified
  total.
- Optional `matching_face`, `NaturalCriticalEvent`, and optional orientation.
  A disabled critical policy leaves a matching face diagnostic but maps the
  event to `None` and returns the ordinary orientation.
- The initial tier, independent/combined/limited/applied shift stages, final
  roller tier/index, effective critical-tier flag, and final success.
- The standard compatibility harmful-effect tier and index, exposed as
  `compatibility_effect_tier` and `compatibility_effect_index`. These are
  separate from the final roller tier/index and never change table selection.

`RollerTier` is one-based and names the eight outcomes; its `index()` is a
zero-based `TierIndex`, and `outcome()` returns the corresponding `Outcome`.
The result's `initial_tier_index()` and `outcome()` are convenience accessors.
`AdvantageState`, `NaturalCriticalEvent`, and `FaceRole` prevent consumers from
having to interpret profile integer encodings.

Profile identity is available as `result.profile_identity`, including the
namespace, identifier and nonzero profile version. For sampled rolls,
`result.trace()` exposes the original canonical FDN `EvaluationTrace`,
`sampled_raw_faces()` exposes ordered raw FDN faces, and
`sampling_budget_usage()` / `sampling_trace_usage()` return cumulative sampler
accounting. `profile_sample()` exposes the complete generic sample for future
trace/binding consumers. These sampling-only methods return `None` for manual
results: no trace, sampling budget, or sampler-owned raw pool exists when the
caller supplied faces directly. Manual results still carry the same profile
identity and all pure output facts.

## Reuse in later phases

Phase 5 consumers can use the typed final `tier_index`, `RollerTier`/`Outcome`,
and compatibility effect tier/index to index their own outcome data without
re-running resolution. This phase intentionally does not define tables,
scaling or effect application. Phase 6 consumers can retain the immutable
`StandardProfile` and use the same generic preflight, sampled bindings, raw
trace, identity/version and pure outputs for independent bounded analysis; no
second 4Faam6 resolver is needed. The generic profile and sampler contracts are
documented in [the bundled profile guide](phase-4-fourfaam6-profile.md) and
[the profile sampling guide](phase-4-profile-sampling.md).
