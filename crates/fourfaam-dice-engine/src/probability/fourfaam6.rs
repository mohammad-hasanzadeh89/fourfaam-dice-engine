//! Exact finite 4Faam6 statistics through the canonical standard FDN profile.
//!
//! This analyzer projects every ordered 4d6 history to natural critical event,
//! initial roller tier, and final roller tier. It is an exact finite analysis,
//! not a second 4Faam6 evaluator. Direct and saving-throw expectations are
//! signed percentage points over successful profile rows; failure mass remains
//! explicit and is not conditioned away or mapped through either table.

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::Zero;

#[cfg(feature = "serde")]
use num_traits::ToPrimitive;

use crate::fdn::profile::PreflightLimits;
use crate::fourfaam6::adapter::{FourFaam6Options, PreparedInputs, interpret_probability_codes};
use crate::fourfaam6::standard::{StandardOutput, StandardProfile};
use crate::fourfaam6::{NaturalCriticalEvent, OutcomePercentages, RollerTier};

use super::budget::{
    ProbabilityTracker, bigint_payload_estimate, rational_storage_estimate, vector_storage_estimate,
};
use super::fdn_profile::{ProfileOutcome, ProfileScalar, finite_profile_with_tracker};
use super::memory::{MemoryOwner, MemorySlot};
use super::{
    ExactProbability, ProbabilityControl, ProbabilityError, ProbabilityLimits, ProbabilityUsage,
    checked_add, checked_mul,
};

const NATURAL_EVENT_COUNT: usize = 3;
const ROLLER_TIER_COUNT: usize = 8;

/// Exact 4Faam6 probability statistics over all ordered canonical 4d6 histories.
///
/// Successful rows are indexed jointly by the profile's natural-critical event
/// and final roller tier. Natural criticals are independent of effective/final
/// critical tier; initial tier has a separate marginal. Explicit sample-
/// dependent profile failures are retained in [`failure_mass`](Self::failure_mass)
/// and are not included in or used to condition either expectation. Expected
/// values are exact signed percentage points: no division by 100 or rounding is
/// applied. Both independent numeric tables are indexed directly by the final
/// roller tier; the compatibility effect-tier inversion is never used.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FourFaam6Statistics {
    joint: [[ExactProbability; ROLLER_TIER_COUNT]; NATURAL_EVENT_COUNT],
    natural: [ExactProbability; NATURAL_EVENT_COUNT],
    initial: [ExactProbability; ROLLER_TIER_COUNT],
    final_tier: [ExactProbability; ROLLER_TIER_COUNT],
    failure: ExactProbability,
    expected_direct: BigRational,
    expected_saving_throw: BigRational,
    usage: ProbabilityUsage,
}

impl FourFaam6Statistics {
    /// Successful joint mass for a natural-critical event and final roller tier.
    #[must_use]
    pub fn joint_mass(
        &self,
        natural_event: NaturalCriticalEvent,
        final_roller_tier: RollerTier,
    ) -> &ExactProbability {
        &self.joint[natural_event_index(natural_event)][final_roller_tier.index().as_usize()]
    }

    /// Successful marginal mass for one natural-critical event.
    #[must_use]
    pub fn natural_mass(&self, natural_event: NaturalCriticalEvent) -> &ExactProbability {
        &self.natural[natural_event_index(natural_event)]
    }

    /// Successful marginal mass for one pre-shift initial roller tier.
    #[must_use]
    pub fn initial_tier_mass(&self, tier: RollerTier) -> &ExactProbability {
        &self.initial[tier.index().as_usize()]
    }

    /// Successful marginal mass for one post-shift final roller tier.
    #[must_use]
    pub fn final_tier_mass(&self, tier: RollerTier) -> &ExactProbability {
        &self.final_tier[tier.index().as_usize()]
    }

    /// Aggregate profile failure mass, kept separate from mapped success rows.
    #[must_use]
    pub const fn failure_mass(&self) -> &ExactProbability {
        &self.failure
    }

    /// Exact successful contribution to expected direct percentage points.
    #[must_use]
    pub const fn expected_direct_percentage(&self) -> &BigRational {
        &self.expected_direct
    }

    /// Exact successful contribution to expected saving-throw percentage points.
    #[must_use]
    pub const fn expected_saving_throw_percentage(&self) -> &BigRational {
        &self.expected_saving_throw
    }

    /// Shared resource accounting for option preparation, canonical profile
    /// preflight/evaluation, PMF construction, and typed mapping.
    #[must_use]
    pub const fn usage(&self) -> ProbabilityUsage {
        self.usage
    }

    /// Check the canonical sufficient statistics before native serialization.
    #[cfg(feature = "serde")]
    pub(super) fn serde_parts(
        &self,
    ) -> (
        &[[ExactProbability; ROLLER_TIER_COUNT]; NATURAL_EVENT_COUNT],
        &[ExactProbability; ROLLER_TIER_COUNT],
        &ExactProbability,
        &BigRational,
        &BigRational,
        ProbabilityUsage,
    ) {
        (
            &self.joint,
            &self.initial,
            &self.failure,
            &self.expected_direct,
            &self.expected_saving_throw,
            self.usage,
        )
    }

    #[cfg(feature = "serde")]
    pub(super) fn validate_serde_state(&self) -> Result<(), &'static str> {
        let reconstructed = Self::from_serde_parts(
            self.joint.clone(),
            self.initial.clone(),
            self.failure.clone(),
            self.expected_direct.clone(),
            self.expected_saving_throw.clone(),
            self.usage,
        )?;
        if reconstructed.natural != self.natural || reconstructed.final_tier != self.final_tier {
            return Err("4Faam6 derived marginals do not match the joint masses");
        }
        Ok(())
    }

    /// Rebuild derived marginals from the concrete wire sufficient statistics.
    #[cfg(feature = "serde")]
    pub(super) fn from_serde_parts(
        joint: [[ExactProbability; ROLLER_TIER_COUNT]; NATURAL_EVENT_COUNT],
        initial: [ExactProbability; ROLLER_TIER_COUNT],
        failure: ExactProbability,
        expected_direct: BigRational,
        expected_saving_throw: BigRational,
        usage: ProbabilityUsage,
    ) -> Result<Self, &'static str> {
        const HISTORY_COUNT: u16 = 1296;

        let mut joint_counts = [[0_u16; ROLLER_TIER_COUNT]; NATURAL_EVENT_COUNT];
        let mut successful_count = 0_u16;
        for (natural_index, row) in joint.iter().enumerate() {
            for (tier_index, mass) in row.iter().enumerate() {
                let count = bounded_history_count(mass, HISTORY_COUNT)?;
                successful_count = successful_count
                    .checked_add(count)
                    .filter(|count| *count <= HISTORY_COUNT)
                    .ok_or("4Faam6 joint successful history count exceeds 1296")?;
                joint_counts[natural_index][tier_index] = count;
            }
        }
        let failure_count = bounded_history_count(&failure, HISTORY_COUNT)?;
        if successful_count.checked_add(failure_count) != Some(HISTORY_COUNT) {
            return Err("4Faam6 joint and failure history counts must total 1296");
        }

        let mut initial_count = 0_u16;
        for mass in &initial {
            initial_count = initial_count
                .checked_add(bounded_history_count(mass, HISTORY_COUNT)?)
                .filter(|count| *count <= HISTORY_COUNT)
                .ok_or("4Faam6 initial successful history count exceeds 1296")?;
        }
        if initial_count != successful_count {
            return Err("4Faam6 initial masses must equal the joint successful mass");
        }

        validate_expectation_lattice(&expected_direct, successful_count, HISTORY_COUNT)?;
        validate_expectation_lattice(&expected_saving_throw, successful_count, HISTORY_COUNT)?;

        let mut natural_counts = [0_u16; NATURAL_EVENT_COUNT];
        let mut final_counts = [0_u16; ROLLER_TIER_COUNT];
        for (natural_index, row) in joint_counts.iter().enumerate() {
            for (tier_index, count) in row.iter().copied().enumerate() {
                natural_counts[natural_index] = natural_counts[natural_index]
                    .checked_add(count)
                    .ok_or("4Faam6 natural marginal count overflow")?;
                final_counts[tier_index] = final_counts[tier_index]
                    .checked_add(count)
                    .ok_or("4Faam6 final-tier marginal count overflow")?;
            }
        }

        Ok(Self {
            joint,
            natural: natural_counts.map(history_count_mass),
            initial,
            final_tier: final_counts.map(history_count_mass),
            failure,
            expected_direct,
            expected_saving_throw,
            usage,
        })
    }
}

#[cfg(feature = "serde")]
fn bounded_history_count(mass: &BigRational, history_count: u16) -> Result<u16, &'static str> {
    if mass.denom() <= &BigInt::from(0_u8) || mass.numer() < &BigInt::from(0_u8) {
        return Err("4Faam6 masses must be nonnegative fractions");
    }
    let scaled_numerator = mass.numer() * BigInt::from(history_count);
    let remainder = &scaled_numerator % mass.denom();
    if !remainder.is_zero() {
        return Err("4Faam6 masses must lie on the 1/1296 history lattice");
    }
    let count = (&scaled_numerator / mass.denom())
        .to_u16()
        .ok_or("4Faam6 mass exceeds its bounded physical history count")?;
    if count > history_count {
        return Err("4Faam6 mass exceeds its bounded physical history count");
    }
    Ok(count)
}

#[cfg(feature = "serde")]
fn history_count_mass(count: u16) -> BigRational {
    BigRational::new(BigInt::from(count), BigInt::from(1296_u16))
}

#[cfg(feature = "serde")]
fn validate_expectation_lattice(
    expectation: &BigRational,
    successful_count: u16,
    history_count: u16,
) -> Result<(), &'static str> {
    if expectation.denom() <= &BigInt::from(0_u8) {
        return Err("4Faam6 expectations must have a positive denominator");
    }
    let scaled_numerator = expectation.numer() * BigInt::from(history_count);
    let remainder = &scaled_numerator % expectation.denom();
    if !remainder.is_zero() {
        return Err("4Faam6 expectations must lie on the 1/1296 history lattice");
    }
    let scaled_total = &scaled_numerator / expectation.denom();
    let successful = BigInt::from(successful_count);
    let minimum = &successful * BigInt::from(i128::MIN);
    let maximum = successful * BigInt::from(i128::MAX);
    if scaled_total < minimum || scaled_total > maximum {
        return Err("4Faam6 expectation exceeds its successful-mass i128 bounds");
    }
    Ok(())
}

/// Compute exact 4Faam6 event/tier marginals and independent numeric table
/// expectations through the canonical standard profile.
///
/// All ordered physical 4d6 slots are retained, including duplicate faces.
/// Typed option validation/conversion, canonical profile preflight and
/// evaluation, PMF grouping, output interpretation, and exact mapping share a
/// single probability tracker and memory owner. Resource caps are deterministic
/// engine estimates, not process-wide RSS limits.
///
/// `percentages.direct()` and `percentages.saving_throw()` are each indexed by
/// the final roller tier. Their exact signed percentage-point contributions sum
/// over successful profile histories only; failure mass remains available
/// separately and no conditional renormalization is performed.
pub fn fourfaam6_statistics(
    profile: &StandardProfile,
    options: FourFaam6Options<'_>,
    percentages: &OutcomePercentages,
    limits: ProbabilityLimits,
    control: ProbabilityControl<'_>,
) -> Result<FourFaam6Statistics, ProbabilityError> {
    let mut tracker = ProbabilityTracker::new(limits, control)?;
    let mut owner = MemoryOwner::new();

    let prepared = PreparedInputs::new_probability(options, &mut owner, &mut tracker)?;
    tracker.checkpoint()?;
    tracker.charge_operations(1)?;
    let inputs = prepared
        .input_values(options)
        .map_err(ProbabilityError::FourFaam6)?;
    let outputs = [
        profile.output_id(StandardOutput::NaturalCritical),
        profile.output_id(StandardOutput::InitialTier),
        profile.output_id(StandardOutput::FinalRollerTier),
    ];
    let pmf = finite_profile_with_tracker(
        profile.profile(),
        &inputs,
        &outputs,
        PreflightLimits::default(),
        &mut tracker,
        &mut owner,
    )?;
    drop(prepared);
    for slot in [
        MemorySlot::FourFaam6Modifiers,
        MemorySlot::FourFaam6AdvantageSources,
        MemorySlot::FourFaam6IndependentShifts,
    ] {
        owner.replace(slot, 0, &mut tracker)?;
    }

    tracker.checkpoint()?;
    let stats_base = vector_storage_estimate::<FourFaam6Statistics>(1)?;
    owner.preflight(stats_base, &mut tracker)?;
    let mut statistics = FourFaam6Statistics {
        joint: core::array::from_fn(|_| core::array::from_fn(|_| ExactProbability::zero())),
        natural: core::array::from_fn(|_| ExactProbability::zero()),
        initial: core::array::from_fn(|_| ExactProbability::zero()),
        final_tier: core::array::from_fn(|_| ExactProbability::zero()),
        failure: ExactProbability::zero(),
        expected_direct: ExactProbability::zero(),
        expected_saving_throw: ExactProbability::zero(),
        usage: ProbabilityUsage::default(),
    };
    owner.replace(
        MemorySlot::FourFaam6Statistics,
        statistics_memory(&statistics)?,
        &mut tracker,
    )?;

    let failure_memory = rational_storage_estimate(
        pmf.failure_mass().numer().bits(),
        pmf.failure_mass().denom().bits(),
    )?;
    owner.preflight(failure_memory, &mut tracker)?;
    tracker.checkpoint()?;
    statistics.failure = pmf.failure_mass().clone();
    owner.replace(
        MemorySlot::FourFaam6Statistics,
        statistics_memory(&statistics)?,
        &mut tracker,
    )?;

    for (outcome, mass) in pmf.rows() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let (natural, initial, final_tier) = interpret_outcome(outcome)?;
        let natural_index = natural_event_index(natural);
        let tier_index = final_tier.index().as_usize();

        add_mass(
            &mut statistics,
            StatisticMass::Joint(natural_index, tier_index),
            mass,
            &mut owner,
            &mut tracker,
        )?;
        add_mass(
            &mut statistics,
            StatisticMass::Natural(natural_index),
            mass,
            &mut owner,
            &mut tracker,
        )?;
        add_mass(
            &mut statistics,
            StatisticMass::Initial(initial.index().as_usize()),
            mass,
            &mut owner,
            &mut tracker,
        )?;
        add_mass(
            &mut statistics,
            StatisticMass::Final(tier_index),
            mass,
            &mut owner,
            &mut tracker,
        )?;

        let direct_percent = *percentages.direct().get_tier(final_tier);
        accumulate_percentage(
            mass,
            direct_percent,
            true,
            &mut statistics,
            &mut owner,
            &mut tracker,
        )?;
        let saving_throw_percent = *percentages.saving_throw().get_tier(final_tier);
        accumulate_percentage(
            mass,
            saving_throw_percent,
            false,
            &mut statistics,
            &mut owner,
            &mut tracker,
        )?;
    }

    // This post-enumeration checkpoint is intentional: cancellation and elapsed
    // time limits remain active during PMF interpretation and exact mapping.
    tracker.checkpoint()?;
    drop(pmf);
    owner.replace(MemorySlot::PmfResult, 0, &mut tracker)?;
    statistics.usage = tracker.usage();
    Ok(statistics)
}

fn interpret_outcome(
    outcome: &ProfileOutcome,
) -> Result<(NaturalCriticalEvent, RollerTier, RollerTier), ProbabilityError> {
    let values = outcome.values();
    let [
        ProfileScalar::Integer(natural),
        ProfileScalar::Integer(initial),
        ProfileScalar::Integer(final_tier),
    ] = values
    else {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "4Faam6 projection did not contain three integer outputs",
        });
    };
    interpret_probability_codes(*natural, *initial, *final_tier)
        .map_err(ProbabilityError::FourFaam6)
}

fn natural_event_index(event: NaturalCriticalEvent) -> usize {
    match event {
        NaturalCriticalEvent::None => 0,
        NaturalCriticalEvent::Failure => 1,
        NaturalCriticalEvent::Success => 2,
    }
}

enum StatisticMass {
    Joint(usize, usize),
    Natural(usize),
    Initial(usize),
    Final(usize),
}

fn add_mass(
    statistics: &mut FourFaam6Statistics,
    destination: StatisticMass,
    mass: &ExactProbability,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let destination = match destination {
        StatisticMass::Joint(natural, tier) => &mut statistics.joint[natural][tier],
        StatisticMass::Natural(natural) => &mut statistics.natural[natural],
        StatisticMass::Initial(tier) => &mut statistics.initial[tier],
        StatisticMass::Final(tier) => &mut statistics.final_tier[tier],
    };
    *destination = checked_add(destination, mass, tracker)?;
    owner.replace(
        MemorySlot::FourFaam6Statistics,
        statistics_memory(statistics)?,
        tracker,
    )
}

fn accumulate_percentage(
    mass: &ExactProbability,
    percentage: i128,
    direct: bool,
    statistics: &mut FourFaam6Statistics,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    if percentage == 0 || mass.is_zero() {
        return Ok(());
    }

    tracker.checkpoint()?;
    tracker.charge_operations(1)?;
    let percentage_bits = 128 - percentage.unsigned_abs().leading_zeros();
    let factor_memory = rational_storage_estimate(u64::from(percentage_bits), 1)?;
    owner.replace(MemorySlot::ProducerRow, factor_memory, tracker)?;
    owner.preflight(factor_memory, tracker)?;
    tracker.checkpoint()?;
    let factor = ExactProbability::from_integer(BigInt::from(percentage));
    tracker.check_rational(&factor)?;
    let contribution = checked_mul(mass, &factor, tracker)?;
    drop(factor);
    let contribution_memory =
        rational_storage_estimate(contribution.numer().bits(), contribution.denom().bits())?;
    owner.replace(MemorySlot::ProducerRow, contribution_memory, tracker)?;

    let expectation = if direct {
        &mut statistics.expected_direct
    } else {
        &mut statistics.expected_saving_throw
    };
    *expectation = checked_add(expectation, &contribution, tracker)?;
    drop(contribution);
    owner.replace(MemorySlot::ProducerRow, 0, tracker)?;
    owner.replace(
        MemorySlot::FourFaam6Statistics,
        statistics_memory(statistics)?,
        tracker,
    )
}

fn statistics_memory(statistics: &FourFaam6Statistics) -> Result<u64, ProbabilityError> {
    let mut bytes = vector_storage_estimate::<FourFaam6Statistics>(1)?;
    for rational in statistics
        .joint
        .iter()
        .flatten()
        .chain(statistics.natural.iter())
        .chain(statistics.initial.iter())
        .chain(statistics.final_tier.iter())
        .chain([
            &statistics.failure,
            &statistics.expected_direct,
            &statistics.expected_saving_throw,
        ])
    {
        let payload = bigint_payload_estimate(rational.numer().bits())?
            .checked_add(bigint_payload_estimate(rational.denom().bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating 4Faam6 statistics rational payload",
            })?;
        bytes = bytes
            .checked_add(payload)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating 4Faam6 statistics memory",
            })?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use core::ops::ControlFlow;

    use num_bigint::BigInt;
    use num_rational::BigRational;
    use num_traits::Zero;

    use super::*;
    use crate::fourfaam6::{OutcomeTable, standard_profile};
    use crate::probability::{ProbabilityError, ProbabilityLimits, ProbabilityResource};

    fn options() -> FourFaam6Options<'static> {
        FourFaam6Options::new(14)
    }

    fn solve(
        limits: ProbabilityLimits,
        control: super::super::ProbabilityControl<'_>,
        percentages: &OutcomePercentages,
    ) -> Result<FourFaam6Statistics, ProbabilityError> {
        let profile = standard_profile().unwrap();
        fourfaam6_statistics(&profile, options(), percentages, limits, control)
    }

    #[test]
    fn full_ordered_history_distribution_and_default_expectations_are_exact() {
        let percentages = OutcomePercentages::default();
        let statistics = solve(
            ProbabilityLimits::unlimited(),
            super::super::ProbabilityControl::new(),
            &percentages,
        )
        .unwrap();

        assert_eq!(*statistics.failure_mass(), BigRational::zero());
        let mut successful_mass = BigRational::zero();
        for natural_row in &statistics.joint {
            for mass in natural_row {
                successful_mass += mass;
            }
        }
        assert_eq!(successful_mass, BigRational::from_integer(BigInt::from(1)));

        let mut direct = BigRational::zero();
        let mut saving_throw = BigRational::zero();
        for tier in all_tiers() {
            let mass = statistics.final_tier_mass(tier);
            direct += mass * BigInt::from(*percentages.direct().get_tier(tier));
            saving_throw += mass * BigInt::from(*percentages.saving_throw().get_tier(tier));
        }
        assert_eq!(*statistics.expected_direct_percentage(), direct);
        assert_eq!(*statistics.expected_saving_throw_percentage(), saving_throw);
        assert!(statistics.usage().elementary_operations > 0);
        assert!(statistics.usage().peak_intermediate_states >= 1296);
    }

    #[test]
    fn independent_asymmetric_tables_use_final_tier_and_preserve_signed_i128_extremes() {
        let direct_values = [i128::MIN, -17, -3, 0, 5, 23, 71, i128::MAX];
        let save_values = [i128::MAX, 39, 11, -7, 0, -21, -81, i128::MIN];
        let percentages = OutcomePercentages::new(
            OutcomeTable::new(direct_values),
            OutcomeTable::new(save_values),
        );
        let statistics = solve(
            ProbabilityLimits::unlimited(),
            super::super::ProbabilityControl::new(),
            &percentages,
        )
        .unwrap();

        let mut direct = BigRational::zero();
        let mut save = BigRational::zero();
        for tier in all_tiers() {
            let mass = statistics.final_tier_mass(tier);
            direct += mass * BigInt::from(*percentages.direct().get_tier(tier));
            save += mass * BigInt::from(*percentages.saving_throw().get_tier(tier));
        }
        assert_eq!(*statistics.expected_direct_percentage(), direct);
        assert_eq!(*statistics.expected_saving_throw_percentage(), save);
        assert_ne!(direct, save);
        for event in [
            NaturalCriticalEvent::None,
            NaturalCriticalEvent::Failure,
            NaturalCriticalEvent::Success,
        ] {
            let mut joint_marginal = BigRational::zero();
            for tier in all_tiers() {
                joint_marginal += statistics.joint_mass(event, tier);
            }
            assert_eq!(statistics.natural_mass(event), &joint_marginal);
        }
    }

    #[test]
    fn reported_runtime_memory_peak_is_an_exact_reusable_boundary() {
        let percentages = OutcomePercentages::default();
        let baseline = solve(
            ProbabilityLimits::unlimited(),
            super::super::ProbabilityControl::new(),
            &percentages,
        )
        .unwrap();
        let peak = baseline.usage().peak_estimated_memory_bytes;
        let mut exact = ProbabilityLimits::unlimited();
        exact.max_estimated_memory_bytes = Some(peak);
        let at_limit = solve(exact, super::super::ProbabilityControl::new(), &percentages).unwrap();
        assert_eq!(at_limit.usage().peak_estimated_memory_bytes, peak);

        exact.max_estimated_memory_bytes = Some(peak - 1);
        assert!(matches!(
            solve(
                exact,
                super::super::ProbabilityControl::new(),
                &percentages
            ),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit,
                attempted,
            }) if limit == peak - 1 && attempted == peak
        ));
    }

    #[test]
    fn cancellation_and_operation_budget_continue_into_typed_mapping() {
        let percentages = OutcomePercentages::default();
        let mapping_start = f2_operation_boundary();
        let profile = standard_profile().unwrap();
        let mut callback = |progress: super::super::ProbabilityProgress| {
            if progress.usage.peak_distribution_entries > 0
                && progress.usage.elementary_operations > mapping_start
            {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let cancelled = fourfaam6_statistics(
            &profile,
            options(),
            &percentages,
            ProbabilityLimits::unlimited(),
            super::super::ProbabilityControl::new().with_progress(&mut callback),
        );
        assert!(matches!(cancelled, Err(ProbabilityError::Cancelled)));

        let mut capped = ProbabilityLimits::unlimited();
        capped.max_elementary_operations = Some(mapping_start);
        assert!(matches!(
            solve(
                capped,
                super::super::ProbabilityControl::new(),
                &percentages
            ),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::ElementaryOperations,
                limit,
                attempted,
            }) if limit == mapping_start && attempted == mapping_start + 1
        ));
    }

    fn f2_operation_boundary() -> u64 {
        let profile = standard_profile().unwrap();
        let control = super::super::ProbabilityControl::new();
        let mut tracker = ProbabilityTracker::new(ProbabilityLimits::unlimited(), control).unwrap();
        let mut owner = MemoryOwner::new();
        let prepared =
            PreparedInputs::new_probability(options(), &mut owner, &mut tracker).unwrap();
        tracker.checkpoint().unwrap();
        tracker.charge_operations(1).unwrap();
        let inputs = prepared.input_values(options()).unwrap();
        let outputs = [
            profile.output_id(StandardOutput::NaturalCritical),
            profile.output_id(StandardOutput::InitialTier),
            profile.output_id(StandardOutput::FinalRollerTier),
        ];
        let pmf = finite_profile_with_tracker(
            profile.profile(),
            &inputs,
            &outputs,
            PreflightLimits::default(),
            &mut tracker,
            &mut owner,
        )
        .unwrap();
        let operations = tracker.usage().elementary_operations;
        drop(pmf);
        operations
    }

    fn all_tiers() -> [RollerTier; 8] {
        [
            RollerTier::CriticalFailure,
            RollerTier::NegativeFailure,
            RollerTier::NeutralFailure,
            RollerTier::PositiveFailure,
            RollerTier::NegativeSuccess,
            RollerTier::NeutralSuccess,
            RollerTier::PositiveSuccess,
            RollerTier::CriticalSuccess,
        ]
    }
}
