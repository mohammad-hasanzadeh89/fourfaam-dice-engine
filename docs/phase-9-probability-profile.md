# Phase 9 — Exact finite profile probability base (P09-F2)

`probability::finite_profile` computes an exact finite PMF for a canonical,
validated profile over all ordered physical-face histories of its fixed sample
pools. Each history is evaluated by the existing pure profile evaluator; the
requested scalar outputs are projected into an owned ordered key. This is a
mathematical enumeration, not a roll or simulation: it consumes no RNG, has no
Monte Carlo or truncation fallback, and returns no partial PMF on error.

This guide describes the generic P09-F2 profile-analysis base only. It does not
claim P09-F2 acceptance, completion of Phase 9, or the forthcoming typed
4Faam6 adapter in P09-F3.

## Feature and public API

`finite_profile` is available only when both `probability` and `expressions`
are enabled. The crate defaults include `expressions` but not `probability`.
The focused API can be enabled with `--features probability,expressions`, or
with `--no-default-features --features probability,expressions`; the latter is
a feature configuration, not by itself evidence for every `no_std`, native, or
WASM target.

The public signature is:

```rust,ignore
fourfaam_dice_engine::probability::finite_profile(
    profile: &fourfaam_dice_engine::fdn::profile::Profile,
    inputs: &[fourfaam_dice_engine::fdn::profile::InputValue<'_>],
    outputs: &[fourfaam_dice_engine::fdn::profile::OutputId],
    preflight_limits: fourfaam_dice_engine::fdn::profile::PreflightLimits,
    limits: fourfaam_dice_engine::ProbabilityLimits,
    control: fourfaam_dice_engine::ProbabilityControl<'_>,
) -> Result<
    fourfaam_dice_engine::probability::FinitePmf<
        fourfaam_dice_engine::probability::ProfileOutcome,
    >,
    fourfaam_dice_engine::ProbabilityError,
>
```

A successful result exposes ascending deterministic rows through
`FinitePmf::rows()`, exact lookup through `mass_of(&outcome)`, checked-domain
failure mass through `failure_mass()`, and successful-call accounting through
`usage()`. Each `ProfileOutcome::values()` slice contains the selected scalar
components in the exact order requested. `ProfileOutcome` has no public
constructor; use returned outcomes as lookup keys or inspect their values.
Successful rows plus failure mass sum exactly to one. Validation, unsupported
queries, resource exhaustion, cancellation, timeout, arithmetic/preflight
failure, and allocation failure return `Err`, never a partial PMF or extra
failure mass.

## Inputs, sample histories, and output projection

The function revalidates the immutable profile and the supplied `inputs` with
the canonical profile preflight. Inputs are in profile declaration order and
must match their declared types and limits; integer-list inputs are borrowed.
Static facts and input-only checks are handled by that same preflight, not by a
separate probability interpretation of the profile.

Each profile sample declaration must already be one fixed, unmodified FDN dice
pool. Standard, percentile, Fate, and custom face definitions are enumerated
by their physical slots. Sample pools follow profile declaration order; dice
within a pool follow their left-to-right positions. Every die position is an
independent draw. A custom face list such as `[1, 1, 3]` has three equally
likely physical slots: the two slots containing `1` remain distinct histories
even though their values are equal. Equal projected outcomes are counted
multiple times and their exact masses are combined; they are never treated as
equally likely distinct face values. Negative and zero face values are valid
where the pool definition permits them; negative successful output values are
not probability failures.

`outputs` must contain one through eight IDs declared by this profile. IDs may
repeat; each repetition remains a separate key component. The projection
supports `Integer(i128)`, `Boolean`, and `OptionalInteger(Option<i128>)`
outputs only. An invalid ID or empty selection is an invalid-input error;
more than eight outputs and `IntegerList` or `OptionalIntegerRange` output
kinds are structured `Unsupported` errors. These restrictions apply to the
projected result key, not as a replacement profile type system. The complete
canonical profile is still preflighted and evaluated; selecting fewer outputs
does not skip other declared profile outputs or the raw sample-pool checks.
`ProfileScalar` orders its variants as `Integer`, `Boolean`, then
`OptionalInteger`, followed by each variant's Rust scalar ordering, which also
determines PMF row order.

If the profile declares no sample pools, its sample-history product contains
one empty history. It can still evaluate valid typed inputs and deterministic
pure outputs; the exact history denominator is one.

### Small example

This one-die example projects a raw face from a custom pool with a duplicate
physical slot. It therefore yields `1` with mass `2/3` and `3` with mass
`1/3`:

```rust,ignore
use fourfaam_dice_engine::fdn::{parse, profile::{ProfileBuilder, PreflightLimits, ValueRef}};
use fourfaam_dice_engine::probability::{finite_profile, ProfileScalar};
use fourfaam_dice_engine::{ProbabilityControl, ProbabilityLimits};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut builder = ProfileBuilder::new("example", "duplicate-slot", 1)?;
    let sample = builder.add_sample("die", parse("1d[1,1,3]")?)?;
    let face = builder.add_output(
        "face",
        ValueRef::SampleIndex { sample, index: 0 },
    )?;
    let profile = builder.build()?;

    let pmf = finite_profile(
        &profile,
        &[],
        &[face],
        PreflightLimits::default(),
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )?;
    let rows: Vec<_> = pmf
        .rows()
        .map(|(outcome, mass)| (outcome.values().to_vec(), mass.to_string()))
        .collect();
    assert_eq!(
        rows,
        vec![
            (vec![ProfileScalar::Integer(1)], "2/3".to_owned()),
            (vec![ProfileScalar::Integer(3)], "1/3".to_owned()),
        ],
    );
    assert_eq!(pmf.failure_mass().to_string(), "0");
    Ok(())
}
```

## Validation and failure mass

The API validates the selected IDs and projection kinds, then performs one
canonical profile preflight before history-dependent storage or enumeration.
Profile-definition errors, input type/shape errors, statically knowable
input-only numerical errors, profile work-limit errors, and output-selection
errors remain structured errors. A failure proved before any sample history is
not assigned probability mass.

For every enumerated history, the analyzer binds the ordered raw face values
and applies the profile runtime's checked `i128` pool-prefix sum to each sample
pool, left to right. This prefix check runs for every pool even when no selected
output refers to that pool or sum. A checked prefix overflow marks that whole
history as failure before pure-output evaluation; it does not permit later
negative values to bring an overflowing prefix back into range.

The canonical pure profile evaluator then evaluates the declared outputs for
that history. A history-dependent checked pure-evaluation failure, including
arithmetic overflow, an out-of-range list index, missing optional integer,
inverted range, or ambiguous unique-frequency result, contributes exactly
that history's mass to `failure_mass()`. A failure that is instead statically
provable in preflight remains a `Profile` error. Profile work exhaustion,
analysis/resource errors, cancellation, allocation errors, and invariant
violations are not numerical outcomes and are never folded into failure mass.
The solver does not condition successful rows on success or renormalize them.

This failure mass is specifically the probability of checked profile-domain
failure across otherwise enumerated raw histories. It is not generic solver
failure and does not model runtime RNG/draw-budget, trace-limit, or execution
availability failures.

## Cardinality, limits, and shared accounting

The total number of ordered histories is the product of the physical face-slot
count for each individual sampled die. It is computed with checked `u64`
arithmetic before history storage or enumeration. A `u64` product overflow
returns `ArithmeticOverflow`; the exact count must also convert to the host's
`usize` for iteration, so a target whose `usize` cannot represent the count can
reject it with a structured arithmetic overflow. The bit length of the exact
cardinality is checked against the configured integer-bit limit. This count is
also the exact common denominator: each successful outcome and each failed
history is weighted by its history multiplicity over that cardinality. A
profile with no sample pools has cardinality and denominator `1`.

The `IntermediateStates` limit is checked against raw history cardinality
before enumeration, independently of the final distinct-result limit. Thus
repeated slots or many histories that collapse to a small number of projected
rows do not reduce enumeration work, intermediate-state preflight, or the
history-outcome storage requirement. For example, a single `[4, 4]` custom die
has two histories even when both project to the same outcome. The cardinality
check is not an estimate and cannot be disabled by `None`; checked arithmetic,
host representability, and allocation behavior still apply.

The arguments govern different policy layers:

- `PreflightLimits` caps canonical profile validation/evaluation shape: by
  default at most 65,536 total sample values, 65,536 aggregate input-list
  values, and 1,000,000 profile work units. The effective profile work
  allowance is also bounded by the immutable profile's own limits. Profiles
  built with `ProfileLimits::default()` have stricter defaults: 4,096 total
  sample values, 4,096 aggregate input-list values, and 100,000 work units.
  Per-call preflight limits cannot raise those profile limits or the v1 hard
  ceilings.
- `ProbabilityLimits` caps analysis work. Defaults are 100,000 distinct
  distribution entries, 1,000,000 intermediate states, 10,000,000 elementary
  operations, 65,536 bits per probability numerator/denominator, and 64 MiB
  estimated engine-owned working memory; the deadline is disabled by default.
  Each cap is configurable independently, or disabled with `None` /
  `ProbabilityLimits::unlimited()`. These are provisional policy values, not
  performance guarantees.

One operation-local probability tracker is shared from canonical profile
preflight through cardinality calculation, ordered history enumeration,
per-history canonical evaluation, outcome sorting/grouping, and final PMF
construction. The private profile meter charges canonical profile work and
tracks its temporary buffers against that same operation's limits; it does not
restart counters for each history. `ProbabilityUsage` reports peak entry and
state counts, cumulative elementary work, and peak estimated memory for a
successful call. An error returns no final usage object, although a progress
callback may already have received snapshots.

Memory accounting estimates simultaneously live engine-owned storage,
including profile preflight/evaluation buffers, sample axes and odometer, raw
face bindings, successful per-history outcomes, sorting/PMF builder storage,
and exact mass payloads. It is a conservative engine estimate, not RSS or a
hard process/allocator cap; allocator metadata/over-allocation and all internal
BigInt allocation behavior cannot be bounded by it. Engine-owned vectors use
fallible reservations. An allocator failure in a canonical profile-owned
buffer is reported as a profile allocation error; a probability budget rejection
at that same reservation checkpoint remains a probability resource error.
Allocations owned directly by the probability analyzer report probability
allocation errors.

`ProbabilityControl::with_progress` supplies synchronous cooperative progress
and cancellation; returning `ControlFlow::Break(())` stops at a checkpoint.
A configured elapsed-time limit requires a caller-supplied monotonic clock; a
missing or unavailable clock returns `Unsupported` rather than consulting an
implicit OS clock. The engine starts no thread or async runtime. Long-running
WASM cancellation therefore depends on application arrangement (for example,
a worker); this API does not claim that a main-thread synchronous call can
service cancellation messages.

## Scope and implementation boundary

`finite_profile` enumerates all histories of fixed, unmodified sample pools and
runs the canonical typed profile evaluator. It is not the generic finite FDN
expression analyzer, does not support modifier-bearing profile sample pools,
and does not introduce arbitrary profile scripting or user-defined code. It
has no RNG call, Monte Carlo estimate, runtime draw/raw-call budget, runtime
trace cap, history truncation, or partial-result fallback.

This generic scalar PMF is a base for later work, not the typed 4Faam6
probability API. P09-F3 is the separate planned adapter and independent
4Faam6 joint/marginal verification. Likewise, `FinitePmf<ProfileOutcome>` is
the Rust probability result surface; it does not define a Serde schema or
JavaScript/TypeScript probability transport. Existing profile-definition or
profile-result serialization is separate from serialization of this PMF.

## Focused verification

The profile probability tests cover ordered raw positions, duplicate custom
slots, projection ordering and repeated IDs, the empty product, checked
prefix/pure numerical failure mass, static preflight errors, unsupported
projection types, cardinality/state versus distinct-entry limits, and
cooperative cancellation. Run them with:

```sh
cargo test --locked --offline --no-default-features -p fourfaam-dice-engine \
  --features probability,expressions --test probability_fdn_profile
```

This focused host test is not a benchmark, browser/WASM runtime test, proof of
all target support, or completion of the Phase 9 release gates in technical
spec v3 §14.3.
