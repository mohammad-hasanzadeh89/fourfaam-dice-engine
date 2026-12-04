# Exact 4Faam6 probability statistics

`probability::fourfaam6_statistics` analyzes the bundled `StandardProfile` by
using the canonical FDN profile preflight and pure evaluator. It does not
reimplement the 4Faam6 rules. Enable both `probability` and `expressions`; the
API uses exact arbitrary-precision rationals and does not require `std` or
Serde.

```rust,ignore
use fourfaam_dice_engine::fourfaam6::{
    FourFaam6Options, NaturalCriticalEvent, OutcomePercentages, RollerTier,
    standard_profile,
};
use fourfaam_dice_engine::probability::{
    fourfaam6_statistics, ProbabilityControl, ProbabilityLimits,
};

let profile = standard_profile()?;
let percentages = OutcomePercentages::default();
let stats = fourfaam6_statistics(
    &profile,
    FourFaam6Options::new(14),
    &percentages,
    ProbabilityLimits::default(),
    ProbabilityControl::new(),
)?;
let critical_success = stats.joint_mass(
    NaturalCriticalEvent::Success,
    RollerTier::CriticalSuccess,
);
let direct_percentage_points = stats.expected_direct_percentage();
# Ok::<(), Box<dyn core::error::Error>>(())
```

## Reported values

The solver enumerates every ordered physical `[Gold, White, Black, Red]` face
history of the standard `4d6` sample, preserving equal-valued duplicate slots
as distinct equally likely histories. Successful mass is grouped by the
projection `[NaturalCriticalEvent, InitialTier, FinalRollerTier]`.

* `joint_mass(event, tier)` is indexed by the **natural** event and final roller
tier. Natural-event mass is not inferred from effective/final critical tier.
* `natural_mass(event)` marginalizes over final roller tier.
* `initial_tier_mass(tier)` and `final_tier_mass(tier)` are separate marginals.
* `failure_mass()` reports canonical sample-dependent profile failures
  separately. It is not a table row and does not condition or renormalize the
  successful distribution.
* `expected_direct_percentage()` and
  `expected_saving_throw_percentage()` are exact signed **percentage-point**
  contributions from successful histories. They do not divide by 100 or round;
  they are not conditional on success.

Both percentage tables are independently indexed by the final roller tier,
including a custom saving-throw table. No compatibility effect-tier inversion
is applied. The expectations therefore include the actual signed integer value
from each supplied table directly.

## Limits and resource accounting

One `ProbabilityTracker` and `MemoryOwner` covers typed option-list validation,
conversion and actual vector capacities; canonical profile preflight and its
metered allocations; ordered history enumeration; PMF grouping; and typed
mapping/marginal/expectation arithmetic. Cancellation, elapsed-time checks,
integer-bit limits, operation limits, state/entry limits, and memory limits
remain active after enumeration during mapping. Invalid typed options and
adapter output codes are reported as `ProbabilityError::FourFaam6`; canonical
profile, budget, cancellation, timeout, arithmetic, and allocation errors keep
their structured probability/profile variants.

Memory figures are conservative engine estimates, not process-wide RSS limits
or allocator guarantees. Known vectors are charged at actual capacity, with old
and requested capacities preflighted as overlapping during growth. Retained
statistics include inline result storage plus twice the payload bytes of each
BigInt as capacity slack. Shared exact rational addition budgets four estimated
result copies for transient arithmetic scratch; multiplication budgets three.
Percentage factors and mapped contributions are charged while live alongside
the PMF and statistics. These bounded scratch multipliers are policy estimates,
not hard upper bounds on dependency internals or allocator metadata.

`ProbabilityLimits::default()` is provisional. Use stricter limits for
untrusted workloads or `ProbabilityLimits::unlimited()` only for trusted,
controlled inputs. This finite 4d6 solver always considers exactly 1,296 raw
histories; increasing limits does not change semantics or use approximation.
