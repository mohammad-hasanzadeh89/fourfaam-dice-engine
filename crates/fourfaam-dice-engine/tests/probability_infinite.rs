#![cfg(feature = "probability")]

use std::ops::ControlFlow;
use std::time::Duration;

use fourfaam_dice_engine::{
    BigInt, ExactProbability, ProbabilityControl, ProbabilityError, ProbabilityInvalidInput,
    ProbabilityLimits, ProbabilityProgress, ProbabilityResource, probability::ExplodingStandardDie,
};

fn die(sides: u64) -> ExplodingStandardDie {
    ExplodingStandardDie::new(sides).unwrap()
}

fn q(numerator: i64, denominator: i64) -> ExactProbability {
    ExactProbability::new(numerator.into(), denominator.into())
}

#[test]
fn d6_exact_pmf_holes_expectation_and_range_match_independent_references() {
    let exploding_d6 = die(6);
    assert_eq!(exploding_d6.sides(), 6);
    assert_eq!(exploding_d6.range(), (1, None));

    assert_eq!(
        exploding_d6.probability_of(4, ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(q(1, 6))
    );
    assert_eq!(
        exploding_d6.probability_of(9, ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(q(1, 36))
    );
    assert_eq!(
        exploding_d6.probability_of(17, ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(q(1, 216))
    );
    assert_eq!(
        exploding_d6.probability_of(6, ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(q(0, 1))
    );
    assert_eq!(
        exploding_d6.expectation(ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(q(21, 5))
    );

    // Independently enumerate the first non-explosion layer (1..=5) and the
    // following layer (7..=11), then add only listed successful outcomes.
    let explicit_prefix = [
        (1_u128, q(1, 6)),
        (2, q(1, 6)),
        (3, q(1, 6)),
        (4, q(1, 6)),
        (5, q(1, 6)),
        (7, q(1, 36)),
    ];
    for (bound, expected) in [(0, q(0, 1)), (5, q(5, 6)), (6, q(5, 6)), (7, q(31, 36))] {
        let prefix_mass = explicit_prefix
            .iter()
            .filter(|(outcome, _)| *outcome <= bound)
            .fold(q(0, 1), |sum, (_, mass)| sum + mass);
        assert_eq!(prefix_mass, expected);
        assert_eq!(
            exploding_d6.cumulative_probability(
                bound,
                ProbabilityLimits::default(),
                ProbabilityControl::new(),
            ),
            Ok(prefix_mass)
        );
    }
}

#[test]
fn d2_matches_the_geometric_tail_and_keeps_wide_exact_denominators() {
    let exploding_d2 = die(2);
    assert_eq!(
        exploding_d2.expectation(ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(q(3, 1))
    );
    assert_eq!(
        exploding_d2.probability_of(1, ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(q(1, 2))
    );
    assert_eq!(
        exploding_d2.probability_of(2, ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(q(0, 1))
    );
    assert_eq!(
        exploding_d2.probability_of(3, ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(q(1, 4))
    );
    assert_eq!(
        exploding_d2.probability_of(5, ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(q(1, 8))
    );

    // 301 is the 150th added 2-point explosion followed by a 1, so its
    // independently derived mass is 2^-151.
    let wide = exploding_d2
        .probability_of(301, ProbabilityLimits::default(), ProbabilityControl::new())
        .unwrap();
    assert_eq!(wide.numer(), &BigInt::from(1_u8));
    assert_eq!(wide.denom(), &(BigInt::from(1_u8) << 151_usize));
    assert!(wide.denom().bits() > 128);
}

#[test]
fn maximum_side_count_is_supported_for_small_queries_and_checked_expectation() {
    let sides = u64::MAX;
    let exploding = die(sides);
    assert_eq!(
        exploding.probability_of(1, ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(ExactProbability::new(
            BigInt::from(1_u8),
            BigInt::from(sides)
        ))
    );

    let numerator = u128::MAX - ((1_u128 << 64) - 1);
    let denominator = (1_u128 << 65) - 4;
    assert_eq!(
        exploding.expectation(ProbabilityLimits::default(), ProbabilityControl::new()),
        Ok(ExactProbability::new(
            BigInt::from(numerator),
            BigInt::from(denominator),
        ))
    );
}

#[test]
fn invalid_side_counts_and_support_holes_are_explicit() {
    for sides in [0, 1] {
        assert_eq!(
            ExplodingStandardDie::new(sides),
            Err(ProbabilityError::InvalidInput {
                field: "sides",
                reason: ProbabilityInvalidInput::MustBePositive,
            })
        );
    }

    let exploding_d6 = die(6);
    for hole in [0, 6, 12, 18] {
        assert_eq!(
            exploding_d6.probability_of(
                hole,
                ProbabilityLimits::default(),
                ProbabilityControl::new(),
            ),
            Ok(q(0, 1))
        );
    }
}

#[test]
fn zero_shortcuts_obey_integer_and_memory_budgets() {
    let exploding_d6 = die(6);
    let bit_limited = ProbabilityLimits {
        max_numerator_denominator_bits: Some(0),
        ..ProbabilityLimits::unlimited()
    };
    assert!(matches!(
        exploding_d6.probability_of(6, bit_limited, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntegerBits,
            limit: 0,
            attempted: 1,
        })
    ));
    assert!(matches!(
        exploding_d6.cumulative_probability(0, bit_limited, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntegerBits,
            limit: 0,
            attempted: 1,
        })
    ));

    let memory_limited = ProbabilityLimits {
        max_numerator_denominator_bits: Some(1),
        max_estimated_memory_bytes: Some(0),
        ..ProbabilityLimits::unlimited()
    };
    assert!(matches!(
        exploding_d6.probability_of(6, memory_limited, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::EstimatedMemoryBytes,
            limit: 0,
            ..
        })
    ));
    assert!(matches!(
        exploding_d6.cumulative_probability(0, memory_limited, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::EstimatedMemoryBytes,
            limit: 0,
            ..
        })
    ));

    let positive_budget = ProbabilityLimits {
        max_numerator_denominator_bits: Some(1),
        max_estimated_memory_bytes: Some(1_024),
        ..ProbabilityLimits::unlimited()
    };
    assert_eq!(
        exploding_d6.probability_of(6, positive_budget, ProbabilityControl::new()),
        Ok(q(0, 1))
    );
    assert_eq!(
        exploding_d6.cumulative_probability(0, positive_budget, ProbabilityControl::new()),
        Ok(q(0, 1))
    );
}

#[test]
fn huge_u128_queries_fail_by_checked_bit_budget_without_casting_or_iteration() {
    let exploding_d2 = die(2);
    for result in [
        exploding_d2.probability_of(
            u128::MAX,
            ProbabilityLimits::default(),
            ProbabilityControl::new(),
        ),
        exploding_d2.cumulative_probability(
            u128::MAX,
            ProbabilityLimits::default(),
            ProbabilityControl::new(),
        ),
    ] {
        assert!(matches!(
            result,
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::IntegerBits,
                limit: 65_536,
                ..
            })
        ));
    }

    let exploding_max_sides = die(u64::MAX);
    assert!(matches!(
        exploding_max_sides.probability_of(
            u128::MAX - 1,
            ProbabilityLimits::default(),
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntegerBits,
            limit: 65_536,
            ..
        })
    ));
    assert!(matches!(
        exploding_max_sides.cumulative_probability(
            u128::MAX,
            ProbabilityLimits::default(),
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntegerBits,
            limit: 65_536,
            ..
        })
    ));
}

#[test]
fn scalar_queries_check_integer_work_memory_cancellation_and_deadlines() {
    let exploding_d6 = die(6);

    let limits = ProbabilityLimits {
        max_numerator_denominator_bits: Some(2),
        ..ProbabilityLimits::unlimited()
    };
    assert!(matches!(
        exploding_d6.probability_of(1, limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntegerBits,
            limit: 2,
            ..
        })
    ));

    let limits = ProbabilityLimits {
        max_elementary_operations: Some(0),
        ..ProbabilityLimits::unlimited()
    };
    assert!(matches!(
        exploding_d6.probability_of(1, limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::ElementaryOperations,
            limit: 0,
            ..
        })
    ));

    let limits = ProbabilityLimits {
        max_estimated_memory_bytes: Some(0),
        ..ProbabilityLimits::unlimited()
    };
    assert!(matches!(
        exploding_d6.probability_of(1, limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::EstimatedMemoryBytes,
            limit: 0,
            ..
        })
    ));

    let mut callback = |progress: ProbabilityProgress| {
        if progress.checkpoint == 4 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    assert_eq!(
        exploding_d6.probability_of(
            17,
            ProbabilityLimits::default(),
            ProbabilityControl::new().with_progress(&mut callback),
        ),
        Err(ProbabilityError::Cancelled)
    );

    let limits = ProbabilityLimits {
        max_elapsed: Some(Duration::from_nanos(1)),
        ..ProbabilityLimits::default()
    };
    let mut ticks = [100_u64, 101].into_iter();
    let mut clock = || ticks.next();
    assert_eq!(
        exploding_d6.probability_of(
            17,
            limits,
            ProbabilityControl::new().with_monotonic_clock(&mut clock),
        ),
        Err(ProbabilityError::TimedOut)
    );

    assert!(matches!(
        exploding_d6.expectation(
            ProbabilityLimits {
                max_elapsed: Some(Duration::from_nanos(1)),
                ..ProbabilityLimits::default()
            },
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::Unsupported {
            capability: "timeout",
            ..
        })
    ));
}
