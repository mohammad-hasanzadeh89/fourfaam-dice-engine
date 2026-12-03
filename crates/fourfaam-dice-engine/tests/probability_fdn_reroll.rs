#![cfg(all(feature = "probability", feature = "expressions"))]

use std::ops::ControlFlow;

use fourfaam_dice_engine::BigInt;
use fourfaam_dice_engine::exact::{ExactRational, RoundingConfig};
use fourfaam_dice_engine::fdn::{
    Comparison, Condition, Expression, ExpressionBuilder, ExpressionLimits, FaceBound, FdnError,
    NonTerminatingModifier, PoolFaces, PoolModifier, RerollMode,
};
use fourfaam_dice_engine::probability::{
    ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError, ProbabilityLimits,
    ProbabilityResource, finite_expression,
};

fn q(numerator: impl Into<BigInt>, denominator: impl Into<BigInt>) -> ExactProbability {
    ExactProbability::new(numerator.into(), denominator.into())
}

fn pool(count: u64, faces: PoolFaces, modifiers: Vec<PoolModifier>) -> Expression {
    let mut builder = ExpressionBuilder::new();
    let root = builder.pool(count, faces, modifiers).unwrap();
    builder.build(root).unwrap()
}

fn analyze(expression: &Expression) -> FinitePmf<ExactRational> {
    analyze_with_limits(expression, ProbabilityLimits::default()).unwrap()
}

fn analyze_with_limits(
    expression: &Expression,
    limits: ProbabilityLimits,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    finite_expression(
        expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        limits,
        ProbabilityControl::new(),
    )
}

fn expectation(pmf: &FinitePmf<ExactRational>) -> ExactProbability {
    pmf.rows().fold(q(0, 1), |sum, (value, mass)| {
        sum + ExactProbability::from_integer(BigInt::from(value.numerator())) * mass
    })
}

#[test]
fn normative_recursive_and_once_only_d6_pools_match_range_and_expectation() {
    let recursive = analyze(&pool(
        4,
        PoolFaces::Standard { sides: 6 },
        vec![PoolModifier::Reroll {
            mode: RerollMode::Recursive,
            condition: Condition::equal(1),
        }],
    ));
    assert_eq!(recursive.rows().next().unwrap().0.numerator(), 8);
    assert_eq!(recursive.rows().next_back().unwrap().0.numerator(), 24);
    assert_eq!(expectation(&recursive), q(16, 1));
    assert_eq!(recursive.failure_mass(), &q(0, 1));

    let once = analyze(&pool(
        4,
        PoolFaces::Standard { sides: 6 },
        vec![PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition::equal(1),
        }],
    ));
    assert_eq!(once.rows().next().unwrap().0.numerator(), 4);
    assert_eq!(once.rows().next_back().unwrap().0.numerator(), 24);
    assert_eq!(expectation(&once), q(47, 3));
    assert_eq!(once.failure_mass(), &q(0, 1));
}

#[test]
fn duplicate_custom_faces_and_multiple_written_order_transforms_are_exact() {
    // Initial [-1,-1,0,2] is first bounded to [1,1,1,2]. `ro1` replaces
    // each matching die from the original unbounded face list; `ma0` then
    // bounds those replacements too. Immediately before `r0`, one die is -1
    // with mass 3/8 and 0 with mass 5/8. Recursive rerolling conditions the
    // original four physical slots on not matching zero: [-1,-1,2], giving a
    // final per-die distribution {-1:19/24, 2:5/24}. The terminal count is
    // therefore Binomial(2, 5/24), with no history enumeration in this oracle.
    let expression = pool(
        2,
        PoolFaces::Custom(vec![-1, -1, 0, 2]),
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(1)),
            PoolModifier::Reroll {
                mode: RerollMode::Once,
                condition: Condition::equal(1),
            },
            PoolModifier::FaceBound(FaceBound::Maximum(0)),
            PoolModifier::Reroll {
                mode: RerollMode::Recursive,
                condition: Condition::equal(0),
            },
            PoolModifier::CountSuccess(Condition::new(Comparison::GreaterOrEqual, 2)),
        ],
    );
    let pmf = analyze(&expression);
    assert_eq!(
        pmf.mass_of(&ExactRational::from_integer(0)),
        Some(&q(361, 576))
    );
    assert_eq!(
        pmf.mass_of(&ExactRational::from_integer(1)),
        Some(&q(190, 576))
    );
    assert_eq!(
        pmf.mass_of(&ExactRational::from_integer(2)),
        Some(&q(25, 576))
    );
    assert_eq!(pmf.failure_mass(), &q(0, 1));
}

#[test]
fn reroll_support_cap_counts_distinct_transformed_faces_before_terminal_count() {
    let expression = pool(
        1,
        PoolFaces::Custom(vec![-10, 0, 10]),
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(5)),
            PoolModifier::Reroll {
                mode: RerollMode::Once,
                condition: Condition::equal(10),
            },
            PoolModifier::CountSuccess(Condition::equal(0)),
        ],
    );

    // The bound first reduces the support to {5, 10}; rerolling 10 draws from
    // the original raw faces, growing the transformed support to
    // {-10, 0, 5, 10}. The independent expected count is one with probability
    // 1/3 (trigger) * 1/3 (replacement face 0) = 1/9.
    assert!(matches!(
        analyze_with_limits(
            &expression,
            ProbabilityLimits {
                max_distribution_entries: Some(3),
                ..ProbabilityLimits::default()
            },
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::DistributionEntries,
            limit: 3,
            attempted: 4,
        })
    ));

    let pmf = analyze_with_limits(
        &expression,
        ProbabilityLimits {
            max_distribution_entries: Some(4),
            ..ProbabilityLimits::default()
        },
    )
    .unwrap();
    assert_eq!(pmf.mass_of(&ExactRational::from_integer(0)), Some(&q(8, 9)));
    assert_eq!(pmf.mass_of(&ExactRational::from_integer(1)), Some(&q(1, 9)));
    assert_eq!(pmf.failure_mass(), &q(0, 1));
}

#[test]
fn reroll_support_cap_aggregates_duplicate_raw_physical_slots() {
    let expression = pool(
        1,
        PoolFaces::Custom(vec![0, 0, 1, 1]),
        vec![
            PoolModifier::Reroll {
                mode: RerollMode::Once,
                condition: Condition::equal(0),
            },
            PoolModifier::CountSuccess(Condition::equal(0)),
        ],
    );

    // Four physical slots aggregate to the two distinct raw faces {0, 1}.
    // The zero trigger has probability 1/2, and its replacement is zero with
    // probability 1/2, so the final count is one with probability 1/4.
    let pmf = analyze_with_limits(
        &expression,
        ProbabilityLimits {
            max_distribution_entries: Some(2),
            ..ProbabilityLimits::default()
        },
    )
    .unwrap();
    assert_eq!(pmf.mass_of(&ExactRational::from_integer(0)), Some(&q(3, 4)));
    assert_eq!(pmf.mass_of(&ExactRational::from_integer(1)), Some(&q(1, 4)));
    assert_eq!(pmf.failure_mass(), &q(0, 1));
}

#[test]
fn unreachable_recursive_trigger_is_a_noop_but_trigger_without_survivor_is_invalid() {
    let unreachable = pool(
        1,
        PoolFaces::Custom(vec![1]),
        vec![
            PoolModifier::FaceBound(FaceBound::Maximum(0)),
            PoolModifier::Reroll {
                mode: RerollMode::Recursive,
                condition: Condition::equal(1),
            },
        ],
    );
    let pmf = analyze(&unreachable);
    assert_eq!(
        pmf.rows().next().unwrap().0,
        &ExactRational::from_integer(0)
    );
    assert_eq!(pmf.failure_mass(), &q(0, 1));

    let mut builder = ExpressionBuilder::new();
    assert!(matches!(
        builder.pool(
            1,
            PoolFaces::Custom(vec![1]),
            vec![PoolModifier::Reroll {
                mode: RerollMode::Recursive,
                condition: Condition::equal(1),
            }],
        ),
        Err(FdnError::InvalidExpression {
            problem: fourfaam_dice_engine::fdn::ExpressionProblem::ProvenNonTermination {
                modifier: NonTerminatingModifier::RecursiveReroll,
                ..
            },
            ..
        })
    ));
}

#[test]
fn nonnegative_reroll_sum_retains_checked_overflow_as_failure_mass() {
    let pmf = analyze(&pool(
        2,
        PoolFaces::Custom(vec![0, i128::MAX]),
        vec![PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition::equal(0),
        }],
    ));
    // A once-only die has weights {0:1, MAX:3} over denominator 4. The
    // all-MAX pair overflows, while the two other sums succeed.
    assert_eq!(
        pmf.mass_of(&ExactRational::from_integer(0)),
        Some(&q(1, 16))
    );
    assert_eq!(
        pmf.mass_of(&ExactRational::from_integer(i128::MAX)),
        Some(&q(6, 16))
    );
    assert_eq!(pmf.failure_mass(), &q(9, 16));
}

#[test]
fn mixed_sign_wide_reroll_sum_refuses_creation_order_iid_reduction() {
    let expression = pool(
        3,
        PoolFaces::Custom(vec![i128::MAX, -i128::MAX, 0]),
        vec![PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition::equal(0),
        }],
    );
    assert!(matches!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            ProbabilityLimits::default(),
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::Unsupported {
            capability: "order-sensitive FDN reroll sums",
            ..
        })
    ));
}

#[test]
fn reroll_selection_composition_has_a_specific_unsupported_boundary() {
    let expression = pool(
        2,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::Reroll {
                mode: RerollMode::Once,
                condition: Condition::equal(1),
            },
            PoolModifier::KeepHighest(1),
        ],
    );
    assert!(matches!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            ProbabilityLimits::default(),
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::Unsupported {
            capability: "FDN reroll with selection or explosion",
            ..
        })
    ));
}

#[test]
fn reroll_analysis_uses_shared_state_memory_work_and_cancellation_limits() {
    let expression = pool(
        4,
        PoolFaces::Standard { sides: 6 },
        vec![PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition::equal(1),
        }],
    );

    let limits = ProbabilityLimits {
        max_elementary_operations: Some(0),
        ..ProbabilityLimits::default()
    };
    assert!(matches!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            limits,
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::ElementaryOperations,
            ..
        })
    ));

    let limits = ProbabilityLimits {
        max_intermediate_states: Some(1),
        ..ProbabilityLimits::default()
    };
    assert!(matches!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            limits,
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntermediateStates,
            ..
        })
    ));

    let limits = ProbabilityLimits {
        max_estimated_memory_bytes: Some(0),
        ..ProbabilityLimits::default()
    };
    assert!(matches!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            limits,
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::EstimatedMemoryBytes,
            ..
        })
    ));

    let mut checkpoints = 0;
    let mut cancel_after_progress = |_progress| {
        checkpoints += 1;
        if checkpoints >= 12 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let control = ProbabilityControl::new().with_progress(&mut cancel_after_progress);
    assert!(matches!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            ProbabilityLimits::default(),
            control,
        ),
        Err(ProbabilityError::Cancelled)
    ));
    assert!(checkpoints >= 12);
}
