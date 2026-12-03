#![cfg(feature = "probability")]

use std::ops::ControlFlow;
use std::time::Duration;

use fourfaam_dice_engine::{
    BigInt, ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError,
    ProbabilityInvalidInput, ProbabilityLimits, ProbabilityProgress, ProbabilityResource,
};

fn q(numerator: i64, denominator: i64) -> ExactProbability {
    ExactProbability::new(numerator.into(), denominator.into())
}

#[test]
fn public_limits_errors_and_finite_pmf_contract_are_available() {
    let limits = ProbabilityLimits::default();
    assert_eq!(limits.max_distribution_entries, Some(100_000));
    assert_eq!(limits.max_intermediate_states, Some(1_000_000));
    assert_eq!(limits.max_elementary_operations, Some(10_000_000));
    assert_eq!(limits.max_numerator_denominator_bits, Some(65_536));
    assert_eq!(limits.max_estimated_memory_bytes, Some(64 * 1024 * 1024));
    assert_eq!(limits.max_elapsed, None);
    assert_eq!(ProbabilityLimits::unlimited().max_distribution_entries, None);

    let pmf = FinitePmf::try_new(
        [(2, q(1, 4)), (1, q(1, 2)), (2, q(1, 4))],
        q(0, 1),
        limits,
        ProbabilityControl::new(),
    )
    .unwrap();
    let rows: Vec<_> = pmf
        .rows()
        .map(|(outcome, mass)| (*outcome, mass.clone()))
        .collect();
    assert_eq!(rows, [(1, q(1, 2)), (2, q(1, 2))]);
    assert_eq!(pmf.failure_mass(), &q(0, 1));
    assert_eq!(pmf.mass_of(&2), Some(&q(1, 2)));
    assert!(pmf.usage().elementary_operations > 0);

    assert_eq!(
        FinitePmf::<i32>::try_new(
            [(0, q(1, 2))],
            q(0, 1),
            limits,
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::InvalidInput {
            field: "total_mass",
            reason: ProbabilityInvalidInput::TotalMassMustEqualOne,
        })
    );
}

#[test]
fn public_big_rational_alias_preserves_exact_values_beyond_u128() {
    let denominator = BigInt::from(1_u8) << 192_usize;
    let first = ExactProbability::new(denominator.clone() - BigInt::from(1_u8), denominator.clone());
    let second = ExactProbability::new(BigInt::from(1_u8), denominator);
    let pmf = FinitePmf::try_new(
        [(0, first.clone()), (1, second.clone())],
        q(0, 1),
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    assert_eq!(pmf.mass_of(&0), Some(&first));
    assert_eq!(pmf.mass_of(&1), Some(&second));
    assert!(pmf.mass_of(&0).unwrap().denom().bits() > 128);
}

#[test]
fn each_public_budget_is_independent_and_exact_at_its_limit() {
    let rows = [(0, q(1, 2)), (1, q(1, 2))];
    let mut limits = ProbabilityLimits::unlimited();
    limits.max_distribution_entries = Some(2);
    limits.max_intermediate_states = Some(2);
    let pmf = FinitePmf::try_new(
        rows.clone(),
        q(0, 1),
        limits,
        ProbabilityControl::new(),
    )
    .unwrap();
    assert_eq!(pmf.rows().len(), 2);
    assert_eq!(pmf.usage().peak_distribution_entries, 2);
    assert_eq!(pmf.usage().peak_intermediate_states, 2);

    limits.max_distribution_entries = Some(1);
    limits.max_intermediate_states = Some(2);
    assert!(matches!(
        FinitePmf::try_new(rows.clone(), q(0, 1), limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::DistributionEntries,
            limit: 1,
            attempted: 2,
        })
    ));

    limits.max_distribution_entries = Some(2);
    limits.max_intermediate_states = Some(1);
    assert!(matches!(
        FinitePmf::try_new(rows.clone(), q(0, 1), limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntermediateStates,
            limit: 1,
            attempted: 2,
        })
    ));
}

#[test]
fn progress_can_cancel_and_deadlines_use_only_the_supplied_clock() {
    let mut seen = 0;
    let mut on_progress = |progress: ProbabilityProgress| {
        seen += 1;
        if progress.checkpoint == 2 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let control = ProbabilityControl::new().with_progress(&mut on_progress);
    assert_eq!(
        FinitePmf::try_new(
            [(0, q(1, 2)), (1, q(1, 2))],
            q(0, 1),
            ProbabilityLimits::default(),
            control,
        ),
        Err(ProbabilityError::Cancelled)
    );
    assert_eq!(seen, 2);

    let mut limits = ProbabilityLimits::default();
    limits.max_elapsed = Some(Duration::from_nanos(10));
    assert!(matches!(
        FinitePmf::<i32>::try_new([], q(1, 1), limits, ProbabilityControl::new()),
        Err(ProbabilityError::Unsupported {
            capability: "timeout",
            ..
        })
    ));

    let mut ticks = [50_u64, 59, 60].into_iter();
    let mut clock = || ticks.next();
    let control = ProbabilityControl::new().with_monotonic_clock(&mut clock);
    assert_eq!(
        FinitePmf::try_new([(1, q(1, 1))], q(0, 1), limits, control),
        Err(ProbabilityError::TimedOut)
    );
}
