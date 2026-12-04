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

fn raw(numerator: i64, denominator: i64) -> ExactProbability {
    ExactProbability::new_raw(numerator.into(), denominator.into())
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
    assert_eq!(
        ProbabilityLimits::unlimited().max_distribution_entries,
        None
    );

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
        FinitePmf::<i32>::try_new([(0, q(1, 2))], q(0, 1), limits, ProbabilityControl::new(),),
        Err(ProbabilityError::InvalidInput {
            field: "total_mass",
            reason: ProbabilityInvalidInput::TotalMassMustEqualOne,
        })
    );
}

#[test]
fn public_big_rational_alias_preserves_exact_values_beyond_u128() {
    let denominator = BigInt::from(1_u8) << 192_usize;
    let first = ExactProbability::new(
        denominator.clone() - BigInt::from(1_u8),
        denominator.clone(),
    );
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
fn raw_public_rationals_reject_zero_denominators_and_retain_only_canonical_values() {
    for invalid in [raw(1, 0), raw(-1, 0), raw(0, 0)] {
        assert_eq!(
            FinitePmf::<i32>::try_new(
                [],
                invalid,
                ProbabilityLimits::unlimited(),
                ProbabilityControl::new(),
            ),
            Err(ProbabilityError::InvalidInput {
                field: "failure_mass",
                reason: ProbabilityInvalidInput::ZeroDenominator,
            })
        );
    }

    for invalid in [raw(1, 0), raw(-1, 0), raw(0, 0)] {
        assert_eq!(
            FinitePmf::try_new(
                [(0, invalid)],
                q(0, 1),
                ProbabilityLimits::unlimited(),
                ProbabilityControl::new(),
            ),
            Err(ProbabilityError::InvalidInput {
                field: "successful_mass",
                reason: ProbabilityInvalidInput::ZeroDenominator,
            })
        );
    }

    let pmf = FinitePmf::try_new(
        [(0, raw(-1, -2)), (1, raw(0, -5))],
        raw(-2, -4),
        ProbabilityLimits::unlimited(),
        ProbabilityControl::new(),
    )
    .unwrap();
    assert_eq!(pmf.mass_of(&0), Some(&q(1, 2)));
    assert_eq!(pmf.mass_of(&1), None);
    assert_eq!(
        pmf.rows()
            .map(|(outcome, mass)| (*outcome, mass.clone()))
            .collect::<Vec<_>>(),
        [(0, q(1, 2))]
    );
    assert_eq!(pmf.failure_mass(), &q(1, 2));
}

#[test]
fn same_denominator_duplicates_use_true_sum_width_at_the_exact_bit_cap() {
    let rows = [(7, q(1, 2)), (7, q(1, 2))];
    let mut limits = ProbabilityLimits::unlimited();
    limits.max_numerator_denominator_bits = Some(2);
    let pmf = FinitePmf::try_new(rows, q(0, 1), limits, ProbabilityControl::new()).unwrap();
    assert_eq!(pmf.mass_of(&7), Some(&q(1, 1)));

    let thirds = FinitePmf::try_new(
        [(7, q(1, 3)), (7, q(2, 3))],
        q(0, 1),
        limits,
        ProbabilityControl::new(),
    )
    .unwrap();
    assert_eq!(thirds.mass_of(&7), Some(&q(1, 1)));

    limits.max_numerator_denominator_bits = Some(1);
    assert!(matches!(
        FinitePmf::try_new(
            [(7, q(1, 2)), (7, q(1, 2))],
            q(0, 1),
            limits,
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntegerBits,
            limit: 1,
            attempted: 2,
        })
    ));
}

#[test]
fn each_public_budget_is_independent_and_exact_at_its_limit() {
    let rows = [(0, q(1, 2)), (1, q(1, 2))];
    let mut limits = ProbabilityLimits::unlimited();
    limits.max_distribution_entries = Some(2);
    limits.max_intermediate_states = Some(2);
    let pmf = FinitePmf::try_new(rows.clone(), q(0, 1), limits, ProbabilityControl::new()).unwrap();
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
fn sort_comparisons_are_charged_and_checkpointed_for_cancel_and_deadline() {
    const ROWS: usize = 256;
    let input = || {
        (0..ROWS)
            .rev()
            .map(|outcome| (outcome as i32, q(1, ROWS as i64)))
            .collect::<Vec<_>>()
    };
    let sort_checkpoint = 2 * ROWS as u64 + 3;
    let mut last_input_count = 0;
    let mut callback = |progress: ProbabilityProgress| {
        last_input_count = progress.usage.peak_intermediate_states;
        if progress.checkpoint == sort_checkpoint {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let control = ProbabilityControl::new().with_progress(&mut callback);
    assert_eq!(
        FinitePmf::try_new(input(), q(0, 1), ProbabilityLimits::unlimited(), control,),
        Err(ProbabilityError::Cancelled)
    );
    assert_eq!(last_input_count, ROWS as u64);

    let limits = ProbabilityLimits {
        max_elapsed: Some(Duration::from_nanos(1)),
        ..ProbabilityLimits::unlimited()
    };
    let mut clock_calls = 0_u64;
    let timeout_read = sort_checkpoint + 1; // initial clock read plus this checkpoint
    let mut clock = || {
        clock_calls += 1;
        Some(if clock_calls >= timeout_read { 1 } else { 0 })
    };
    let control = ProbabilityControl::new().with_monotonic_clock(&mut clock);
    assert_eq!(
        FinitePmf::try_new(input(), q(0, 1), limits, control),
        Err(ProbabilityError::TimedOut)
    );
}

#[test]
fn vector_memory_preflight_includes_actual_capacities_and_both_live_buffers() {
    let single = FinitePmf::try_new(
        [(0_i32, q(1, 1))],
        q(0, 1),
        ProbabilityLimits::unlimited(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let row_bytes = std::mem::size_of::<(i32, ExactProbability)>() as u64;
    assert!(single.usage().peak_estimated_memory_bytes >= row_bytes * 8);

    let duplicate_rows = [(0_i32, q(1, 4)), (0_i32, q(1, 4)), (1_i32, q(1, 2))];
    let duplicate = FinitePmf::try_new(
        duplicate_rows,
        q(0, 1),
        ProbabilityLimits::unlimited(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let measured_peak = duplicate.usage().peak_estimated_memory_bytes;
    let mut limits = ProbabilityLimits::unlimited();
    limits.max_estimated_memory_bytes = Some(measured_peak);
    assert!(
        FinitePmf::try_new(
            [(0_i32, q(1, 4)), (0_i32, q(1, 4)), (1_i32, q(1, 2))],
            q(0, 1),
            limits,
            ProbabilityControl::new(),
        )
        .is_ok()
    );
    limits.max_estimated_memory_bytes = Some(measured_peak - 1);
    assert!(matches!(
        FinitePmf::try_new(
            [(0_i32, q(1, 4)), (0_i32, q(1, 4)), (1_i32, q(1, 2))],
            q(0, 1),
            limits,
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::EstimatedMemoryBytes,
            limit,
            attempted,
        }) if attempted == limit + 1
    ));
}

#[test]
fn builder_live_memory_tracks_zero_duplicate_and_growing_distinct_rows() {
    fn build(limits: ProbabilityLimits) -> Result<FinitePmf<i32>, ProbabilityError> {
        FinitePmf::try_new(
            [
                (0, q(0, 1)),
                (1, q(1, 16)),
                (1, q(1, 16)),
                (2, q(1, 8)),
                (3, q(1, 4)),
                (4, q(1, 4)),
                (5, q(1, 4)),
            ],
            q(0, 1),
            limits,
            ProbabilityControl::new(),
        )
    }

    let pmf = build(ProbabilityLimits::unlimited()).unwrap();
    assert_eq!(
        pmf.rows()
            .map(|(value, mass)| (*value, mass.clone()))
            .collect::<Vec<_>>(),
        [
            (1, q(1, 8)),
            (2, q(1, 8)),
            (3, q(1, 4)),
            (4, q(1, 4)),
            (5, q(1, 4)),
        ]
    );
    let peak = pmf.usage().peak_estimated_memory_bytes;
    assert!(
        build(ProbabilityLimits {
            max_estimated_memory_bytes: Some(peak),
            ..ProbabilityLimits::unlimited()
        })
        .is_ok()
    );
    assert!(matches!(
        build(ProbabilityLimits {
            max_estimated_memory_bytes: Some(peak - 1),
            ..ProbabilityLimits::unlimited()
        }),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::EstimatedMemoryBytes,
            limit,
            attempted,
        }) if limit == peak - 1 && attempted == peak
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

    let limits = ProbabilityLimits {
        max_elapsed: Some(Duration::from_nanos(10)),
        ..ProbabilityLimits::default()
    };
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
