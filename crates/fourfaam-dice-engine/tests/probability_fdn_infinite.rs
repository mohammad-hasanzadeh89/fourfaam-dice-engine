#![cfg(all(feature = "probability", feature = "expressions"))]

use std::ops::ControlFlow;

use fourfaam_dice_engine::{
    BigInt, ExactProbability, ProbabilityControl, ProbabilityError, ProbabilityLimits,
    ProbabilityResource, RawU64Rng,
    fdn::{
        BinaryOperator, Comparison, Condition, Expression, ExpressionBuilder, ExpressionLimit,
        ExpressionLimits, ExpressionProblem, FdnError, NonTerminatingModifier, ParseErrorKind,
        PoolFaces, PoolModifier, ScalarNode, parse,
    },
    probability::{ExplodingStandardDie, finite_expression},
};

fn q(numerator: impl Into<BigInt>, denominator: impl Into<BigInt>) -> ExactProbability {
    ExactProbability::new(numerator.into(), denominator.into())
}

fn pool_expression(count: u64, faces: PoolFaces, modifiers: Vec<PoolModifier>) -> Expression {
    let mut builder = ExpressionBuilder::new();
    let root = builder.pool(count, faces, modifiers).unwrap();
    builder.build(root).unwrap()
}

fn unlimited_pool_expression(
    count: u64,
    faces: PoolFaces,
    modifiers: Vec<PoolModifier>,
) -> Expression {
    let mut builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
    let root = builder.pool(count, faces, modifiers).unwrap();
    builder.build(root).unwrap()
}

fn conditional_explosion(sides: u64, condition: Condition) -> Expression {
    pool_expression(
        1,
        PoolFaces::Standard { sides },
        vec![PoolModifier::Explode {
            condition: Some(condition),
            max_extra_rolls: None,
        }],
    )
}

fn analytical(expression: &Expression) -> ExplodingStandardDie {
    ExplodingStandardDie::from_expression(expression, ExpressionLimits::default()).unwrap()
}

fn assert_unsupported(expression: &Expression) {
    assert!(matches!(
        ExplodingStandardDie::from_expression(expression, ExpressionLimits::default()),
        Err(ProbabilityError::Unsupported {
            capability: "analytical FDN exploding die",
            ..
        })
    ));
}

#[test]
fn parsed_d6_infinite_slice_matches_independent_exact_reference_cases() {
    let expression = parse("1d6!").unwrap();
    let die = analytical(&expression);
    let limits = ProbabilityLimits::default();

    assert_eq!(die.sides(), 6);
    assert_eq!(die.range(), (1, None));
    assert_eq!(
        die.probability_of(1, limits, ProbabilityControl::new()),
        Ok(q(1, 6))
    );
    assert_eq!(
        die.probability_of(4, limits, ProbabilityControl::new()),
        Ok(q(1, 6))
    );
    assert_eq!(
        die.probability_of(9, limits, ProbabilityControl::new()),
        Ok(q(1, 36))
    );
    assert_eq!(
        die.probability_of(6, limits, ProbabilityControl::new()),
        Ok(q(0, 1))
    );
    assert_eq!(
        die.probability_of(12, limits, ProbabilityControl::new()),
        Ok(q(0, 1))
    );
    assert_eq!(
        die.cumulative_probability(6, limits, ProbabilityControl::new()),
        Ok(q(5, 6))
    );
    assert_eq!(
        die.cumulative_probability(7, limits, ProbabilityControl::new()),
        Ok(q(31, 36))
    );
    assert_eq!(
        die.cumulative_probability(12, limits, ProbabilityControl::new()),
        Ok(q(35, 36))
    );
    assert_eq!(
        die.expectation(limits, ProbabilityControl::new()),
        Ok(q(21, 5))
    );
}

#[test]
fn explicit_maximum_conditions_are_classified_in_constant_time_at_full_width() {
    let maximum = i128::from(u64::MAX);
    let cases = [
        Condition::new(Comparison::Equal, maximum),
        Condition::new(Comparison::GreaterOrEqual, maximum),
        Condition::new(Comparison::Greater, maximum - 1),
    ];
    for condition in cases {
        let expression = unlimited_pool_expression(
            1,
            PoolFaces::Standard { sides: u64::MAX },
            vec![PoolModifier::Explode {
                condition: Some(condition),
                max_extra_rolls: None,
            }],
        );
        assert_eq!(analytical(&expression).sides(), u64::MAX);
    }

    let d2 = conditional_explosion(2, Condition::new(Comparison::NotEqual, 1));
    assert_eq!(analytical(&d2).sides(), 2);
    assert_eq!(
        analytical(&d2).probability_of(3, ProbabilityLimits::default(), ProbabilityControl::new(),),
        Ok(q(1, 4))
    );

    // These individually valid conditions are not maximum-only on the given
    // physical face domain and are not simplified into an equivalent trigger.
    for condition in [
        Condition::new(Comparison::NotEqual, 1), // matches 2..=6 on d6
        Condition::new(Comparison::GreaterOrEqual, 5), // matches 5 and 6
        Condition::new(Comparison::Equal, 5),    // nonmaximum, even though useful
        Condition::new(Comparison::Less, 1),     // no matching physical faces
        Condition::new(Comparison::LessOrEqual, 0), // no matching physical faces
    ] {
        assert_unsupported(&conditional_explosion(6, condition));
    }
}

#[test]
fn only_the_valid_single_unbounded_standard_maximum_pool_shape_is_supported() {
    for expression in [
        pool_expression(
            1,
            PoolFaces::Standard { sides: 6 },
            vec![PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(3),
            }],
        ),
        pool_expression(
            2,
            PoolFaces::Standard { sides: 6 },
            vec![PoolModifier::Explode {
                condition: None,
                max_extra_rolls: None,
            }],
        ),
        pool_expression(
            1,
            PoolFaces::Standard { sides: 6 },
            vec![
                PoolModifier::Explode {
                    condition: None,
                    max_extra_rolls: None,
                },
                PoolModifier::Explode {
                    condition: None,
                    max_extra_rolls: Some(1),
                },
            ],
        ),
        pool_expression(
            1,
            PoolFaces::Standard { sides: 6 },
            vec![
                PoolModifier::Explode {
                    condition: None,
                    max_extra_rolls: None,
                },
                PoolModifier::Explode {
                    condition: Some(Condition::equal(6)),
                    max_extra_rolls: None,
                },
            ],
        ),
        pool_expression(
            1,
            PoolFaces::Standard { sides: 6 },
            vec![
                PoolModifier::Explode {
                    condition: None,
                    max_extra_rolls: None,
                },
                PoolModifier::FaceBound(fourfaam_dice_engine::fdn::FaceBound::Maximum(5)),
            ],
        ),
        pool_expression(
            1,
            PoolFaces::Standard { sides: 6 },
            vec![
                PoolModifier::Explode {
                    condition: None,
                    max_extra_rolls: None,
                },
                PoolModifier::CountSuccess(Condition::new(Comparison::GreaterOrEqual, 4)),
            ],
        ),
        pool_expression(
            1,
            PoolFaces::Standard { sides: 6 },
            vec![
                PoolModifier::Explode {
                    condition: None,
                    max_extra_rolls: None,
                },
                PoolModifier::Reroll {
                    mode: fourfaam_dice_engine::fdn::RerollMode::Once,
                    condition: Condition::equal(1),
                },
            ],
        ),
        pool_expression(
            1,
            PoolFaces::Percentile,
            vec![PoolModifier::Explode {
                condition: None,
                max_extra_rolls: None,
            }],
        ),
        pool_expression(
            1,
            PoolFaces::Fate,
            vec![PoolModifier::Explode {
                condition: None,
                max_extra_rolls: None,
            }],
        ),
        pool_expression(
            1,
            PoolFaces::Custom(vec![1, 2, 6]),
            vec![PoolModifier::Explode {
                condition: None,
                max_extra_rolls: None,
            }],
        ),
    ] {
        assert_unsupported(&expression);
    }

    let mut builder = ExpressionBuilder::new();
    let pool = builder
        .pool(
            1,
            PoolFaces::Standard { sides: 6 },
            vec![PoolModifier::Explode {
                condition: None,
                max_extra_rolls: None,
            }],
        )
        .unwrap();
    let zero = builder.integer(0).unwrap();
    let root = builder.binary(BinaryOperator::Add, pool, zero).unwrap();
    assert_unsupported(&builder.build(root).unwrap());
}

#[test]
fn expression_validation_precedes_shape_classification_and_rejects_d1_explosion() {
    let unsupported_shape = pool_expression(
        2,
        PoolFaces::Standard { sides: 6 },
        vec![PoolModifier::Explode {
            condition: None,
            max_extra_rolls: None,
        }],
    );
    let limits = ExpressionLimits {
        max_nodes: Some(1),
        ..ExpressionLimits::default()
    };
    assert!(matches!(
        ExplodingStandardDie::from_expression(&unsupported_shape, limits),
        Err(ProbabilityError::Expression(
            FdnError::ExpressionLimitExceeded {
                resource: ExpressionLimit::Nodes,
                limit: 1,
                attempted: 2,
            }
        ))
    ));
    assert_unsupported(&unsupported_shape);

    // A one-sided maximum trigger is provably nonterminating and is rejected
    // by canonical FDN validation before the analytical shape classifier can
    // run. Safe constructors/deserialization never produce such an Expression.
    assert!(matches!(
        parse("1d1!").unwrap_err().kind(),
        ParseErrorKind::Ast(FdnError::InvalidExpression {
            problem: ExpressionProblem::ProvenNonTermination {
                modifier: NonTerminatingModifier::UnboundedExplosion,
                ..
            },
            ..
        })
    ));
}

#[test]
fn finite_expression_remains_separate_and_rejects_the_infinite_distribution() {
    let expression = parse("1d6!").unwrap();
    assert_eq!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            fourfaam_dice_engine::exact::RoundingConfig::default(),
            ProbabilityLimits::default(),
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::Unsupported {
            capability: "unbounded exploding FDN pools",
            reason: "a finite PMF cannot represent infinite support",
        })
    );
    assert_eq!(analytical(&expression).range(), (1, None));
}

#[test]
fn query_limits_and_controls_are_delegated_per_operation_without_rng() {
    struct CountingRng(u64);
    impl RawU64Rng for CountingRng {
        fn next_raw_u64(&mut self) -> u64 {
            self.0 += 1;
            7
        }
    }

    let expression = parse("1d6!").unwrap();
    let die = analytical(&expression);
    let mut rng = CountingRng(0);
    let before = rng.0;

    assert!(matches!(
        die.expectation(
            ProbabilityLimits {
                max_elementary_operations: Some(0),
                ..ProbabilityLimits::unlimited()
            },
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::ElementaryOperations,
            limit: 0,
            ..
        })
    ));

    let mut checkpoints = 0;
    let mut cancel = |_| {
        checkpoints += 1;
        ControlFlow::Break(())
    };
    assert_eq!(
        die.probability_of(
            1,
            ProbabilityLimits::default(),
            ProbabilityControl::new().with_progress(&mut cancel),
        ),
        Err(ProbabilityError::Cancelled)
    );
    assert_eq!(checkpoints, 1);
    assert_eq!(rng.0, before);
    assert_eq!(rng.next_raw_u64(), 7);
    assert_eq!(rng.0, 1);
}

#[test]
fn checked_infinite_expression_is_still_the_existing_typed_fdn_pool() {
    let expression = parse("1d6!").unwrap();
    assert!(matches!(
        expression.node(expression.root()),
        Some(ScalarNode::DicePool(_))
    ));
    assert_eq!(analytical(&expression).sides(), 6);
}
