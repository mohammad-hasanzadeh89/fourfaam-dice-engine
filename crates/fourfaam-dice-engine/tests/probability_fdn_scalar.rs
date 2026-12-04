#![cfg(all(feature = "probability", feature = "expressions"))]

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use fourfaam_dice_engine::exact::{
    ExactRational, RoundingConfig, RoundingConvention, RoundingMode,
};
use fourfaam_dice_engine::fdn::{
    BinaryOperator, Expression, ExpressionBuilder, ExpressionLimits, Function, PoolFaces,
    PoolModifier, RerollMode, UnaryOperator,
};
use fourfaam_dice_engine::probability::{
    BigInt, ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError, ProbabilityLimits,
    ProbabilityProgress, ProbabilityResource, finite_expression,
};

fn q(numerator: impl Into<BigInt>, denominator: impl Into<BigInt>) -> ExactProbability {
    ExactProbability::new(numerator.into(), denominator.into())
}

fn pool_expression(count: u64, faces: PoolFaces) -> Expression {
    let mut builder = ExpressionBuilder::new();
    let root = builder.pool(count, faces, Vec::new()).unwrap();
    builder.build(root).unwrap()
}

fn binary_pools(
    left_count: u64,
    left_faces: PoolFaces,
    operator: BinaryOperator,
    right_count: u64,
    right_faces: PoolFaces,
) -> Expression {
    let mut builder = ExpressionBuilder::new();
    let left = builder.pool(left_count, left_faces, Vec::new()).unwrap();
    let right = builder.pool(right_count, right_faces, Vec::new()).unwrap();
    let root = builder.binary(operator, left, right).unwrap();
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

fn counts_for_pool(faces: &[i128], count: usize) -> BTreeMap<i128, u64> {
    fn recurse(faces: &[i128], remaining: usize, sum: i128, rows: &mut BTreeMap<i128, u64>) {
        if remaining == 0 {
            *rows.entry(sum).or_default() += 1;
            return;
        }
        for face in faces {
            recurse(faces, remaining - 1, sum + face, rows);
        }
    }
    let mut result = BTreeMap::new();
    recurse(faces, count, 0, &mut result);
    result
}

fn combine_counts(
    left: &BTreeMap<i128, u64>,
    right: &BTreeMap<i128, u64>,
    subtract: bool,
) -> BTreeMap<i128, u64> {
    let mut result = BTreeMap::new();
    for (left_value, left_count) in left {
        for (right_value, right_count) in right {
            let value = if subtract {
                left_value - right_value
            } else {
                left_value + right_value
            };
            *result.entry(value).or_default() += left_count * right_count;
        }
    }
    result
}

fn assert_integer_counts(
    actual: &FinitePmf<ExactRational>,
    expected: &BTreeMap<i128, u64>,
    denominator: u64,
) {
    let rows: Vec<_> = actual
        .rows()
        .map(|(value, mass)| {
            assert_eq!(value.denominator(), 1);
            (value.numerator(), mass.clone())
        })
        .collect();
    let expected_rows: Vec<_> = expected
        .iter()
        .map(|(&value, &count)| (value, q(count, denominator)))
        .collect();
    assert_eq!(rows, expected_rows);
}

#[test]
fn reference_vectors_two_d10_plus_two_d4_and_d100_minus_d8_match_histories() {
    let d10 = counts_for_pool(&(1..=10).map(i128::from).collect::<Vec<_>>(), 2);
    let d4 = counts_for_pool(&(1..=4).map(i128::from).collect::<Vec<_>>(), 2);
    let sum = analyze(&binary_pools(
        2,
        PoolFaces::Standard { sides: 10 },
        BinaryOperator::Add,
        2,
        PoolFaces::Standard { sides: 4 },
    ));
    assert_integer_counts(&sum, &combine_counts(&d10, &d4, false), 1_600);
    assert_eq!(
        sum.rows().next().unwrap().0,
        &ExactRational::from_integer(4)
    );
    assert_eq!(
        sum.rows().next_back().unwrap().0,
        &ExactRational::from_integer(28)
    );

    let d100 = counts_for_pool(&(1..=100).map(i128::from).collect::<Vec<_>>(), 1);
    let d8 = counts_for_pool(&(1..=8).map(i128::from).collect::<Vec<_>>(), 1);
    let difference = analyze(&binary_pools(
        1,
        PoolFaces::Standard { sides: 100 },
        BinaryOperator::Subtract,
        1,
        PoolFaces::Standard { sides: 8 },
    ));
    assert_integer_counts(&difference, &combine_counts(&d100, &d8, true), 800);
    assert_eq!(
        difference.rows().next().unwrap().0,
        &ExactRational::from_integer(-7)
    );
    assert_eq!(
        difference.rows().next_back().unwrap().0,
        &ExactRational::from_integer(99)
    );
}

#[test]
fn fate_duplicate_custom_faces_percentile_and_ten_d10_match_exact_references() {
    let fate = analyze(&pool_expression(2, PoolFaces::Fate));
    let fate_counts = counts_for_pool(&[-1, 0, 1], 2);
    assert_integer_counts(&fate, &fate_counts, 9);

    let custom = analyze(&pool_expression(2, PoolFaces::Custom(vec![-1, -1, 2])));
    let custom_counts = counts_for_pool(&[-1, -1, 2], 2);
    assert_integer_counts(&custom, &custom_counts, 9);
    assert_eq!(
        custom.mass_of(&ExactRational::from_integer(-2)),
        Some(&q(4, 9))
    );

    let percentile = analyze(&pool_expression(1, PoolFaces::Percentile));
    assert_eq!(percentile.rows().len(), 100);
    assert_eq!(
        percentile.mass_of(&ExactRational::from_integer(1)),
        Some(&q(1, 100))
    );
    assert_eq!(
        percentile.mass_of(&ExactRational::from_integer(100)),
        Some(&q(1, 100))
    );

    fn choose(n: u32, k: u32) -> u128 {
        let k = k.min(n - k);
        (1..=k).fold(1_u128, |value, step| {
            value * u128::from(n - k + step) / u128::from(step)
        })
    }
    let ten_d10 = analyze(&pool_expression(10, PoolFaces::Standard { sides: 10 }));
    assert_eq!(
        ten_d10.rows().next().unwrap().0,
        &ExactRational::from_integer(10)
    );
    assert_eq!(
        ten_d10.rows().next_back().unwrap().0,
        &ExactRational::from_integer(100)
    );
    let denominator = 10_u128.pow(10);
    for sum in 10_u32..=100 {
        let shifted = sum - 10;
        let mut coefficient = 0_i128;
        for j in 0..=shifted / 10 {
            let term = choose(10, j) * choose(sum - 1 - 10 * j, 9);
            if j % 2 == 0 {
                coefficient += i128::try_from(term).unwrap();
            } else {
                coefficient -= i128::try_from(term).unwrap();
            }
        }
        assert_eq!(
            ten_d10.mass_of(&ExactRational::from_integer(i128::from(sum))),
            Some(&q(coefficient, denominator)),
            "sum {sum}"
        );
    }
    assert_eq!(
        ten_d10.mass_of(&ExactRational::from_integer(55)),
        Some(&q(432_457_640_u128, denominator))
    );
}

#[test]
fn reachable_pool_sum_overflow_is_failure_mass_instead_of_u128_success() {
    let expression = pool_expression(2, PoolFaces::Custom(vec![i128::MAX, 0]));
    let pmf = analyze(&expression);
    assert_eq!(
        pmf.mass_of(&ExactRational::from_integer(i128::MAX)),
        Some(&q(1, 2))
    );
    assert_eq!(pmf.mass_of(&ExactRational::from_integer(0)), Some(&q(1, 4)));
    assert_eq!(pmf.failure_mass(), &q(1, 4));
}

#[test]
fn scalar_failures_propagate_without_renormalizing_and_all_failure_is_valid() {
    let mut builder = ExpressionBuilder::new();
    let one = builder.integer(1).unwrap();
    let d2 = builder
        .pool(1, PoolFaces::Standard { sides: 2 }, Vec::new())
        .unwrap();
    let denominator = builder.binary(BinaryOperator::Subtract, d2, one).unwrap();
    let numerator = builder.integer(1).unwrap();
    let root = builder
        .binary(BinaryOperator::Divide, numerator, denominator)
        .unwrap();
    let expression = builder.build(root).unwrap();
    let pmf = analyze(&expression);
    assert_eq!(pmf.rows().count(), 1);
    assert_eq!(pmf.mass_of(&ExactRational::from_integer(1)), Some(&q(1, 2)));
    assert_eq!(pmf.failure_mass(), &q(1, 2));

    let mut builder = ExpressionBuilder::new();
    let numerator = builder.integer(1).unwrap();
    let d1 = builder
        .pool(1, PoolFaces::Standard { sides: 1 }, Vec::new())
        .unwrap();
    let zero = builder.integer(1).unwrap();
    let denominator = builder.binary(BinaryOperator::Subtract, d1, zero).unwrap();
    let root = builder
        .binary(BinaryOperator::Divide, numerator, denominator)
        .unwrap();
    let all_failure = analyze(&builder.build(root).unwrap());
    assert_eq!(all_failure.rows().count(), 0);
    assert_eq!(all_failure.failure_mass(), &q(1, 1));

    let mut builder = ExpressionBuilder::new();
    let numerator = builder.integer(1).unwrap();
    let d2 = builder
        .pool(1, PoolFaces::Standard { sides: 2 }, Vec::new())
        .unwrap();
    let one = builder.integer(1).unwrap();
    let denominator = builder.binary(BinaryOperator::Subtract, d2, one).unwrap();
    let failing_child = builder
        .binary(BinaryOperator::Divide, numerator, denominator)
        .unwrap();
    let independent = builder
        .pool(1, PoolFaces::Standard { sides: 2 }, Vec::new())
        .unwrap();
    let root = builder
        .binary(BinaryOperator::Add, failing_child, independent)
        .unwrap();
    let propagated = analyze(&builder.build(root).unwrap());
    assert_eq!(
        propagated.mass_of(&ExactRational::from_integer(2)),
        Some(&q(1, 4))
    );
    assert_eq!(
        propagated.mass_of(&ExactRational::from_integer(3)),
        Some(&q(1, 4))
    );
    assert_eq!(propagated.failure_mass(), &q(1, 2));
}

#[test]
fn empty_scalar_support_short_circuits_large_sibling_in_either_operand_order() {
    let failing_faces = PoolFaces::Custom(vec![i128::MAX]);
    for failure_is_left in [true, false] {
        let expression = if failure_is_left {
            binary_pools(
                2,
                failing_faces.clone(),
                BinaryOperator::Add,
                1,
                PoolFaces::Standard { sides: 20_000 },
            )
        } else {
            binary_pools(
                1,
                PoolFaces::Standard { sides: 20_000 },
                BinaryOperator::Add,
                2,
                failing_faces.clone(),
            )
        };
        let expected = analyze(&expression);
        assert_eq!(expected.rows().count(), 0);
        assert_eq!(expected.failure_mass(), &q(1, 1));

        // The cap is exactly the successful eager-child and failure-only
        // builder work observed above. A large but mathematically irrelevant
        // sibling must not consume extra scalar-composition operations.
        let limits = ProbabilityLimits {
            max_elementary_operations: Some(expected.usage().elementary_operations),
            ..ProbabilityLimits::default()
        };
        let capped = finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            limits,
            ProbabilityControl::new(),
        );
        assert_eq!(capped, Ok(expected));
    }
}

#[test]
fn nonempty_scalar_preflight_precharges_and_checkpoints_before_row_inspection() {
    let expression = binary_pools(
        1,
        PoolFaces::Standard { sides: 2 },
        BinaryOperator::Add,
        1,
        PoolFaces::Standard { sides: 2 },
    );
    let single_pool_operations = analyze(&pool_expression(1, PoolFaces::Standard { sides: 2 }))
        .usage()
        .elementary_operations;
    let before_preflight = single_pool_operations * 2 + 2; // two pools plus root validation/visit
    let combination_count = 4_u64;
    let scan_rows = 4_u64;
    let preflight_operations = before_preflight + combination_count * 2 + scan_rows;

    let limits = ProbabilityLimits {
        max_elementary_operations: Some(preflight_operations - 1),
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
            attempted,
            ..
        }) if attempted == preflight_operations
    ));

    let mut observed_operations = None;
    let mut callback = |progress: ProbabilityProgress| {
        if progress.usage.elementary_operations >= preflight_operations {
            observed_operations = Some(progress.usage.elementary_operations);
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
        ProbabilityControl::new().with_progress(&mut callback),
    );
    assert_eq!(cancelled, Err(ProbabilityError::Cancelled));
    assert_eq!(observed_operations, Some(preflight_operations));
}

#[test]
fn nested_independent_subtraction_division_abs_min_and_add_match_oracle() {
    let mut builder = ExpressionBuilder::new();
    let d2a = builder
        .pool(1, PoolFaces::Standard { sides: 2 }, Vec::new())
        .unwrap();
    let d3a = builder
        .pool(1, PoolFaces::Standard { sides: 3 }, Vec::new())
        .unwrap();
    let difference = builder.binary(BinaryOperator::Subtract, d2a, d3a).unwrap();
    let two = builder.integer(2).unwrap();
    let quotient = builder
        .binary(BinaryOperator::Divide, difference, two)
        .unwrap();
    let absolute = builder.function(Function::Abs, vec![quotient]).unwrap();
    let d2b = builder
        .pool(1, PoolFaces::Standard { sides: 2 }, Vec::new())
        .unwrap();
    let d3b = builder
        .pool(1, PoolFaces::Standard { sides: 3 }, Vec::new())
        .unwrap();
    let minimum = builder.function(Function::Min, vec![d2b, d3b]).unwrap();
    let root = builder
        .binary(BinaryOperator::Add, absolute, minimum)
        .unwrap();
    let pmf = analyze(&builder.build(root).unwrap());

    let mut oracle: BTreeMap<ExactRational, u64> = BTreeMap::new();
    for a in 1_i128..=2 {
        for b in 1_i128..=3 {
            for c in 1_i128..=2 {
                for d in 1_i128..=3 {
                    let absolute = ExactRational::new((a - b).abs(), 2).unwrap();
                    let value = absolute
                        .checked_add(ExactRational::from_integer(c.min(d)))
                        .unwrap();
                    *oracle.entry(value).or_default() += 1;
                }
            }
        }
    }
    let actual: Vec<_> = pmf
        .rows()
        .map(|(value, mass)| (*value, mass.clone()))
        .collect();
    let expected: Vec<_> = oracle
        .into_iter()
        .map(|(value, count)| (value, q(count, 36)))
        .collect();
    assert_eq!(actual, expected);
}

#[test]
fn scalar_operators_functions_and_rounding_reuse_runtime_checked_helpers() {
    let binary_vectors = [
        (BinaryOperator::Add, 7, 2, ExactRational::from_integer(9)),
        (
            BinaryOperator::Subtract,
            7,
            2,
            ExactRational::from_integer(5),
        ),
        (
            BinaryOperator::Multiply,
            7,
            2,
            ExactRational::from_integer(14),
        ),
        (
            BinaryOperator::Divide,
            7,
            2,
            ExactRational::new(7, 2).unwrap(),
        ),
        (
            BinaryOperator::Remainder,
            -7,
            2,
            ExactRational::from_integer(-1),
        ),
    ];
    for (operator, left, right, expected) in binary_vectors {
        let mut builder = ExpressionBuilder::new();
        let left = builder.integer(left).unwrap();
        let right = builder.integer(right).unwrap();
        let root = builder.binary(operator, left, right).unwrap();
        let pmf = analyze(&builder.build(root).unwrap());
        assert_eq!(pmf.mass_of(&expected), Some(&q(1, 1)));
    }

    let mut builder = ExpressionBuilder::new();
    let integer = builder.integer(3).unwrap();
    let negated = builder.unary(UnaryOperator::Minus, integer).unwrap();
    let root = builder.unary(UnaryOperator::Plus, negated).unwrap();
    assert_eq!(
        analyze(&builder.build(root).unwrap())
            .rows()
            .next()
            .unwrap()
            .0
            .numerator(),
        -3
    );

    let mut builder = ExpressionBuilder::new();
    let a = builder.integer(7).unwrap();
    let b = builder.integer(2).unwrap();
    let fraction = builder.binary(BinaryOperator::Divide, a, b).unwrap();
    let floor = builder.function(Function::Floor, vec![fraction]).unwrap();
    assert_eq!(
        analyze(&builder.build(floor).unwrap())
            .rows()
            .next()
            .unwrap()
            .0
            .numerator(),
        3
    );

    for (function, arguments, expected) in [
        (Function::Min, vec![2, 3], 2),
        (Function::Max, vec![2, 3], 3),
        (Function::Clamp, vec![4, 1, 3], 3),
        (Function::Abs, vec![-4], 4),
        (Function::Ceil, vec![3], 3),
        (Function::Trunc, vec![3], 3),
    ] {
        let mut builder = ExpressionBuilder::new();
        let nodes = arguments
            .into_iter()
            .map(|value| builder.integer(value).unwrap())
            .collect();
        let root = builder.function(function, nodes).unwrap();
        let pmf = analyze(&builder.build(root).unwrap());
        assert_eq!(
            pmf.mass_of(&ExactRational::from_integer(expected)),
            Some(&q(1, 1))
        );
    }

    let make_round_expression = || {
        let mut builder = ExpressionBuilder::new();
        let d2 = builder
            .pool(1, PoolFaces::Standard { sides: 2 }, Vec::new())
            .unwrap();
        let two = builder.integer(2).unwrap();
        let half_or_one = builder.binary(BinaryOperator::Divide, d2, two).unwrap();
        let root = builder
            .function(Function::Round, vec![half_or_one])
            .unwrap();
        builder.build(root).unwrap()
    };
    let expression = make_round_expression();
    let half_down = finite_expression(
        &expression,
        ExpressionLimits::default(),
        RoundingConfig {
            mode: RoundingMode::HalfDown,
            convention: RoundingConvention::Magnitude,
            minimum_magnitude: None,
        },
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    assert_eq!(
        half_down.mass_of(&ExactRational::from_integer(0)),
        Some(&q(1, 2))
    );
    assert_eq!(
        half_down.mass_of(&ExactRational::from_integer(1)),
        Some(&q(1, 2))
    );

    let half_up_with_minimum = finite_expression(
        &expression,
        ExpressionLimits::default(),
        RoundingConfig {
            mode: RoundingMode::HalfUp,
            convention: RoundingConvention::Magnitude,
            minimum_magnitude: Some(1),
        },
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    assert_eq!(half_up_with_minimum.rows().count(), 1);
    assert_eq!(
        half_up_with_minimum.mass_of(&ExactRational::from_integer(1)),
        Some(&q(1, 1))
    );

    let mut builder = ExpressionBuilder::new();
    let negative_five = builder.integer(-5).unwrap();
    let two = builder.integer(2).unwrap();
    let fraction = builder
        .binary(BinaryOperator::Divide, negative_five, two)
        .unwrap();
    let ceiling = builder.function(Function::Ceil, vec![fraction]).unwrap();
    assert_eq!(
        analyze(&builder.build(ceiling).unwrap())
            .rows()
            .next()
            .unwrap()
            .0
            .numerator(),
        -2
    );

    let mut builder = ExpressionBuilder::new();
    let negative_five = builder.integer(-5).unwrap();
    let two = builder.integer(2).unwrap();
    let fraction = builder
        .binary(BinaryOperator::Divide, negative_five, two)
        .unwrap();
    let truncation = builder.function(Function::Trunc, vec![fraction]).unwrap();
    assert_eq!(
        analyze(&builder.build(truncation).unwrap())
            .rows()
            .next()
            .unwrap()
            .0
            .numerator(),
        -2
    );

    let mut builder = ExpressionBuilder::new();
    let value = builder.integer(0).unwrap();
    let lower = builder
        .pool(1, PoolFaces::Standard { sides: 2 }, Vec::new())
        .unwrap();
    let upper = builder
        .pool(1, PoolFaces::Standard { sides: 2 }, Vec::new())
        .unwrap();
    let root = builder
        .function(Function::Clamp, vec![value, lower, upper])
        .unwrap();
    let clamp = analyze(&builder.build(root).unwrap());
    assert_eq!(
        clamp.mass_of(&ExactRational::from_integer(1)),
        Some(&q(1, 2))
    );
    assert_eq!(
        clamp.mass_of(&ExactRational::from_integer(2)),
        Some(&q(1, 4))
    );
    assert_eq!(clamp.failure_mass(), &q(1, 4));
}

#[test]
fn modifiers_validation_causes_and_probability_limits_remain_distinct() {
    let mut builder = ExpressionBuilder::new();
    let pool = builder
        .pool(
            2,
            PoolFaces::Standard { sides: 6 },
            vec![
                PoolModifier::KeepHighest(1),
                PoolModifier::Reroll {
                    mode: RerollMode::Once,
                    condition: fourfaam_dice_engine::fdn::Condition::equal(1),
                },
                PoolModifier::Explode {
                    condition: None,
                    max_extra_rolls: Some(1),
                },
            ],
        )
        .unwrap();
    let expression = builder.build(pool).unwrap();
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

    let mut builder = ExpressionBuilder::new();
    let pool = builder
        .pool(
            1,
            PoolFaces::Standard { sides: 6 },
            vec![PoolModifier::Explode {
                condition: Some(fourfaam_dice_engine::fdn::Condition::equal(99)),
                max_extra_rolls: None,
            }],
        )
        .unwrap();
    let unbounded = builder.build(pool).unwrap();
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

    let mut builder = ExpressionBuilder::new();
    let root = builder.integer(9).unwrap();
    let expression = builder.build(root).unwrap();
    let tight_expression_limits = ExpressionLimits {
        max_nodes: Some(0),
        ..ExpressionLimits::unlimited()
    };
    assert!(matches!(
        finite_expression(
            &expression,
            tight_expression_limits,
            RoundingConfig::default(),
            ProbabilityLimits::default(),
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::Expression(_))
    ));

    let modifier_expression = {
        let mut builder = ExpressionBuilder::new();
        let pool = builder
            .pool(
                2,
                PoolFaces::Standard { sides: 6 },
                vec![
                    PoolModifier::Explode {
                        condition: None,
                        max_extra_rolls: Some(1),
                    },
                    PoolModifier::Reroll {
                        mode: RerollMode::Once,
                        condition: fourfaam_dice_engine::fdn::Condition::equal(1),
                    },
                ],
            )
            .unwrap();
        builder.build(pool).unwrap()
    };
    let unsupported = finite_expression(
        &modifier_expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    );
    assert!(matches!(
        unsupported,
        Err(ProbabilityError::Unsupported {
            capability: "FDN reroll with selection or explosion",
            ..
        })
    ));
}

#[test]
fn huge_deterministic_custom_pool_and_analysis_budget_cancellation_are_deterministic() {
    let mut builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
    let deterministic_count = u64::MAX - 4;
    let root = builder
        .pool(
            deterministic_count,
            PoolFaces::Custom(vec![7, 7]),
            Vec::new(),
        )
        .unwrap();
    let expression = builder.build(root).unwrap();
    let pmf = finite_expression(
        &expression,
        ExpressionLimits::unlimited(),
        RoundingConfig::default(),
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let expected = i128::from(deterministic_count) * 7;
    assert_eq!(
        pmf.rows().next().unwrap().0,
        &ExactRational::from_integer(expected)
    );
    assert_eq!(pmf.failure_mass(), &q(0, 1));

    let mut builder = ExpressionBuilder::new();
    let root = builder
        .pool(2, PoolFaces::Standard { sides: 6 }, Vec::new())
        .unwrap();
    let expression = builder.build(root).unwrap();
    let limits = ProbabilityLimits {
        max_elementary_operations: Some(0),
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
            resource: ProbabilityResource::ElementaryOperations,
            ..
        })
    ));

    let mut callback = |_progress| ControlFlow::Break(());
    let cancelled = finite_expression(
        &expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        ProbabilityLimits::default(),
        ProbabilityControl::new().with_progress(&mut callback),
    );
    assert_eq!(cancelled, Err(ProbabilityError::Cancelled));

    let unconstrained = analyze(&expression);
    let memory_limit = unconstrained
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
}

#[test]
fn node_slot_memory_is_preflighted_even_for_a_zero_memory_cap() {
    let mut builder = ExpressionBuilder::new();
    let root = builder.integer(9).unwrap();
    let expression = builder.build(root).unwrap();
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
            limit: 0,
            attempted,
        }) if attempted > 0
    ));
}

#[test]
fn large_deterministic_expression_uses_incremental_memory_accounting() {
    let node_count = 9_999;
    let mut builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
    let mut root = builder.integer(17).unwrap();
    for _ in 1..node_count {
        root = builder.unary(UnaryOperator::Plus, root).unwrap();
    }
    let expression = builder.build(root).unwrap();
    let pmf = finite_expression(
        &expression,
        ExpressionLimits::unlimited(),
        RoundingConfig::default(),
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();

    assert_eq!(pmf.rows().count(), 1);
    assert_eq!(
        pmf.rows().next().unwrap().0,
        &ExactRational::from_integer(17)
    );
    assert_eq!(pmf.failure_mass(), &q(0, 1));
    assert!(pmf.usage().peak_estimated_memory_bytes > node_count as u64);
    assert!(pmf.usage().elementary_operations < (node_count as u64) * 20);
}
