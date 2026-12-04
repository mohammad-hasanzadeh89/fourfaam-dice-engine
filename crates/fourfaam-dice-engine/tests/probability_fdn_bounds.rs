#![cfg(all(feature = "probability", feature = "expressions"))]

use std::ops::ControlFlow;

use fourfaam_dice_engine::exact::{ExactRational, RoundingConfig};
use fourfaam_dice_engine::fdn::{
    BinaryOperator, Condition, Expression, ExpressionBuilder, ExpressionLimits, FaceBound,
    PoolFaces, PoolModifier, RerollMode,
};
use fourfaam_dice_engine::probability::{
    BigInt, ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError, ProbabilityLimits,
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
    finite_expression(
        expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap()
}

fn expectation(pmf: &FinitePmf<ExactRational>) -> ExactProbability {
    pmf.rows().fold(q(0, 1), |sum, (value, mass)| {
        assert_eq!(value.denominator(), 1);
        sum + ExactProbability::from_integer(BigInt::from(value.numerator())) * mass
    })
}

fn assert_count_rows(pmf: &FinitePmf<ExactRational>, expected: &[(i128, ExactProbability)]) {
    let actual: Vec<_> = pmf
        .rows()
        .map(|(value, mass)| {
            assert_eq!(value.denominator(), 1);
            (value.numerator(), mass.clone())
        })
        .collect();
    assert_eq!(actual, expected);
}

#[test]
fn standard_count_support_and_expectation_match_binomial_reference() {
    for modifier in [
        PoolModifier::CountSuccess(Condition::new(
            fourfaam_dice_engine::fdn::Comparison::GreaterOrEqual,
            7,
        )),
        PoolModifier::CountFailure(Condition::new(
            fourfaam_dice_engine::fdn::Comparison::GreaterOrEqual,
            7,
        )),
    ] {
        let pmf = analyze(&pool(8, PoolFaces::Standard { sides: 10 }, vec![modifier]));
        let denominator = 390_625_u64;
        let expected = [
            (0, 6_561),
            (1, 34_992),
            (2, 81_648),
            (3, 108_864),
            (4, 90_720),
            (5, 48_384),
            (6, 16_128),
            (7, 3_072),
            (8, 256),
        ]
        .into_iter()
        .map(|(value, mass)| (value, q(mass, denominator)))
        .collect::<Vec<_>>();
        assert_count_rows(&pmf, &expected);
        assert_eq!(pmf.failure_mass(), &q(0, 1));
        assert_eq!(expectation(&pmf), q(16, 5));
    }
}

#[test]
fn ordered_bounds_apply_before_terminal_count_and_keep_physical_slots() {
    let minimum_then_maximum = analyze(&pool(
        1,
        PoolFaces::Custom(vec![1, 10]),
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(8)),
            PoolModifier::FaceBound(FaceBound::Maximum(5)),
        ],
    ));
    assert_eq!(
        minimum_then_maximum.rows().next().unwrap().0,
        &ExactRational::from_integer(5)
    );
    assert_eq!(minimum_then_maximum.rows().len(), 1);

    let maximum_then_minimum = analyze(&pool(
        1,
        PoolFaces::Custom(vec![1, 10]),
        vec![
            PoolModifier::FaceBound(FaceBound::Maximum(5)),
            PoolModifier::FaceBound(FaceBound::Minimum(8)),
        ],
    ));
    assert_eq!(
        maximum_then_minimum.rows().next().unwrap().0,
        &ExactRational::from_integer(8)
    );

    let counted_after_bounds = analyze(&pool(
        5,
        PoolFaces::Standard { sides: 10 },
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(7)),
            PoolModifier::CountSuccess(Condition::new(
                fourfaam_dice_engine::fdn::Comparison::GreaterOrEqual,
                8,
            )),
        ],
    ));
    // Values 1..=7 all become 7, so exactly three of ten slots match >= 8.
    let expected = [
        (0, 16_807),
        (1, 36_015),
        (2, 30_870),
        (3, 13_230),
        (4, 2_835),
        (5, 243),
    ]
    .into_iter()
    .map(|(value, mass)| (value, q(mass, 100_000)))
    .collect::<Vec<_>>();
    assert_count_rows(&counted_after_bounds, &expected);

    let duplicate_slots = analyze(&pool(
        2,
        PoolFaces::Custom(vec![4, 4, 0]),
        vec![PoolModifier::CountSuccess(Condition::equal(4))],
    ));
    assert_count_rows(
        &duplicate_slots,
        &[(0, q(1, 9)), (1, q(4, 9)), (2, q(4, 9))],
    );
    assert_eq!(expectation(&duplicate_slots), q(4, 3));
}

#[test]
fn count_conditions_match_directly_for_zero_all_fate_and_percentile() {
    let no_matches = analyze(&pool(
        4,
        PoolFaces::Standard { sides: 10 },
        vec![PoolModifier::CountSuccess(Condition::new(
            fourfaam_dice_engine::fdn::Comparison::Greater,
            10,
        ))],
    ));
    assert_count_rows(&no_matches, &[(0, q(1, 1))]);

    let all_match = analyze(&pool(
        4,
        PoolFaces::Standard { sides: 10 },
        vec![PoolModifier::CountFailure(Condition::new(
            fourfaam_dice_engine::fdn::Comparison::GreaterOrEqual,
            1,
        ))],
    ));
    assert_count_rows(&all_match, &[(4, q(1, 1))]);

    let fate = analyze(&pool(
        3,
        PoolFaces::Fate,
        vec![PoolModifier::CountFailure(Condition::equal(0))],
    ));
    assert_count_rows(
        &fate,
        &[(0, q(8, 27)), (1, q(12, 27)), (2, q(6, 27)), (3, q(1, 27))],
    );

    let percentile = analyze(&pool(
        2,
        PoolFaces::Percentile,
        vec![PoolModifier::CountSuccess(Condition::new(
            fourfaam_dice_engine::fdn::Comparison::GreaterOrEqual,
            96,
        ))],
    ));
    assert_count_rows(
        &percentile,
        &[
            (0, q(9_025, 10_000)),
            (1, q(950, 10_000)),
            (2, q(25, 10_000)),
        ],
    );
}

#[test]
fn bounds_preserve_failure_mass_for_reachable_checked_sum_overflow() {
    let pmf = analyze(&pool(
        2,
        PoolFaces::Custom(vec![0, i128::MAX]),
        vec![PoolModifier::FaceBound(FaceBound::Minimum(1))],
    ));
    // The bound turns [0, MAX] into [1, MAX]: only 1+1 succeeds, while
    // either order of 1+MAX and MAX+MAX is an explicit checked-sum failure.
    assert_count_rows(&pmf, &[(2, q(1, 4))]);
    assert_eq!(pmf.failure_mass(), &q(3, 4));
}

#[test]
fn unsupported_suffixes_are_rejected_after_supported_modifiers_and_across_pools() {
    let same_pool = pool(
        2,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(2)),
            PoolModifier::KeepHighest(1),
            PoolModifier::Reroll {
                mode: RerollMode::Once,
                condition: Condition::equal(1),
            },
            PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(1),
            },
        ],
    );
    assert!(matches!(
        finite_expression(
            &same_pool,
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

    let mut builder = ExpressionBuilder::new();
    let left = builder
        .pool(
            2,
            PoolFaces::Standard { sides: 6 },
            vec![PoolModifier::CountSuccess(Condition::equal(6))],
        )
        .unwrap();
    let right = builder
        .pool(
            2,
            PoolFaces::Standard { sides: 6 },
            vec![
                PoolModifier::KeepHighest(1),
                PoolModifier::Reroll {
                    mode: RerollMode::Once,
                    condition: Condition::equal(1),
                },
                PoolModifier::Explode {
                    condition: None,
                    max_extra_rolls: Some(1),
                },
            ],
        )
        .unwrap();
    let root = builder.binary(BinaryOperator::Add, left, right).unwrap();
    let mixed = builder.build(root).unwrap();
    assert!(matches!(
        finite_expression(
            &mixed,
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

    let unbounded = pool(
        2,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(1)),
            PoolModifier::Explode {
                condition: None,
                max_extra_rolls: None,
            },
        ],
    );
    assert!(matches!(
        finite_expression(
            &unbounded,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            ProbabilityLimits::default(),
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::Unsupported {
            capability: "unbounded exploding FDN pools",
            ..
        })
    ));
}

#[test]
fn count_budget_memory_and_cancellation_outcomes_are_deterministic() {
    let expression = pool(
        8,
        PoolFaces::Standard { sides: 10 },
        vec![PoolModifier::CountSuccess(Condition::new(
            fourfaam_dice_engine::fdn::Comparison::GreaterOrEqual,
            7,
        ))],
    );
    let baseline = analyze(&expression);

    let operation_limit = baseline.usage().elementary_operations - 1;
    let limits = ProbabilityLimits {
        max_elementary_operations: Some(operation_limit),
        ..ProbabilityLimits::default()
    };
    let operation_failure = finite_expression(
        &expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        limits,
        ProbabilityControl::new(),
    );
    assert!(matches!(
        operation_failure,
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::ElementaryOperations,
            ..
        })
    ));

    let memory_limit = baseline
        .usage()
        .peak_estimated_memory_bytes
        .saturating_sub(1);
    let limits = ProbabilityLimits {
        max_estimated_memory_bytes: Some(memory_limit),
        ..ProbabilityLimits::default()
    };
    let first = finite_expression(
        &expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        limits,
        ProbabilityControl::new(),
    );
    let second = finite_expression(
        &expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        limits,
        ProbabilityControl::new(),
    );
    assert_eq!(first, second);
    assert!(matches!(
        first,
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::EstimatedMemoryBytes,
            ..
        })
    ));

    let mut checkpoints = 0_u64;
    let mut cancel = |_progress| {
        checkpoints += 1;
        if checkpoints == 4 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let cancelled = finite_expression(
        &expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        ProbabilityLimits::default(),
        ProbabilityControl::new().with_progress(&mut cancel),
    );
    assert_eq!(cancelled, Err(ProbabilityError::Cancelled));
    assert_eq!(checkpoints, 4);
}
