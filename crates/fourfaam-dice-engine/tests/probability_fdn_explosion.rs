#![cfg(all(feature = "probability", feature = "expressions"))]

use std::{collections::BTreeMap, ops::ControlFlow};

use fourfaam_dice_engine::exact::{ExactRational, RoundingConfig};
use fourfaam_dice_engine::fdn::{
    Comparison, Condition, Expression, ExpressionBuilder, ExpressionLimits, FaceBound, PoolFaces,
    PoolModifier,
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

fn assert_integer_rows(pmf: &FinitePmf<ExactRational>, expected: &[(i128, ExactProbability)]) {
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
fn bare_explosion_uses_the_original_custom_max_and_physical_face_slots() {
    let pmf = analyze(&pool(
        1,
        PoolFaces::Custom(vec![1, 3, 3]),
        vec![PoolModifier::Explode {
            condition: None,
            max_extra_rolls: Some(1),
        }],
    ));

    // Of the three physical root slots, one is a non-trigger and two are
    // maximum-face triggers. Each triggered root gets exactly one extra draw.
    assert_integer_rows(&pmf, &[(1, q(1, 3)), (4, q(2, 9)), (6, q(4, 9))]);
    assert_eq!(pmf.failure_mass(), &q(0, 1));
}

#[test]
fn explicit_comparison_can_trigger_every_bounded_chain_and_zero_cap_adds_none() {
    let all_triggering = analyze(&pool(
        1,
        PoolFaces::Custom(vec![1, 2, 2]),
        vec![PoolModifier::Explode {
            condition: Some(Condition::new(Comparison::GreaterOrEqual, 1)),
            max_extra_rolls: Some(1),
        }],
    ));
    // Every original and every possible final extra meets >= 1. The final
    // extra is included even when it also matches; the bound then stops it.
    assert_integer_rows(&all_triggering, &[(2, q(1, 9)), (3, q(4, 9)), (4, q(4, 9))]);

    let no_extras = analyze(&pool(
        1,
        PoolFaces::Custom(vec![1, 2, 2]),
        vec![PoolModifier::Explode {
            condition: Some(Condition::new(Comparison::GreaterOrEqual, 1)),
            max_extra_rolls: Some(0),
        }],
    ));
    assert_integer_rows(&no_extras, &[(1, q(1, 3)), (2, q(2, 3))]);
}

#[test]
fn pre_bounds_do_not_change_extra_faces_but_post_bounds_do() {
    let pmf = analyze(&pool(
        1,
        PoolFaces::Custom(vec![1, 3]),
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(2)),
            PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(1),
            },
            PoolModifier::FaceBound(FaceBound::Maximum(2)),
        ],
    ));

    // The original 1 is raised to 2 before explosion and does not trigger on
    // the die definition's original maximum (3). A triggering original 3
    // creates an extra of 1 or 3 unaffected by the earlier mi; the later ma2
    // applies to both the root and extra.
    assert_integer_rows(&pmf, &[(2, q(1, 2)), (3, q(1, 4)), (4, q(1, 4))]);

    let original_maximum = analyze(&pool(
        1,
        PoolFaces::Custom(vec![1, 3]),
        vec![
            PoolModifier::FaceBound(FaceBound::Maximum(2)),
            PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(1),
            },
        ],
    ));
    // The pre-bound changes the current maximum to 2, but bare ! still tests
    // against the die definition's original maximum 3, so neither value rolls.
    assert_integer_rows(&original_maximum, &[(1, q(1, 2)), (2, q(1, 2))]);
}

#[test]
fn final_scalar_builder_releases_moved_raw_mass_at_the_two_thousand_byte_cap() {
    let expression = pool(
        1,
        PoolFaces::Custom(vec![1, 2]),
        vec![PoolModifier::Explode {
            condition: Some(Condition::new(Comparison::Equal, 2)),
            max_extra_rolls: Some(1),
        }],
    );
    let limits = ProbabilityLimits {
        max_estimated_memory_bytes: Some(2_000),
        ..ProbabilityLimits::default()
    };
    let pmf = finite_expression(
        &expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        limits,
        ProbabilityControl::new(),
    )
    .expect("moved raw masses must not remain charged beside their aggregates");

    // Independently enumerate the three equiprobable paths: root 1, and root
    // 2 followed by either physical extra face.
    assert_integer_rows(&pmf, &[(1, q(1, 2)), (3, q(1, 4)), (4, q(1, 4))]);
    assert_eq!(pmf.failure_mass(), &q(0, 1));
    assert!(pmf.usage().peak_estimated_memory_bytes <= 2_000);
}

#[test]
fn terminal_success_count_counts_individual_root_and_extra_dice() {
    let pmf = analyze(&pool(
        1,
        PoolFaces::Custom(vec![1, 2]),
        vec![
            PoolModifier::Explode {
                condition: Some(Condition::new(Comparison::GreaterOrEqual, 2)),
                max_extra_rolls: Some(1),
            },
            PoolModifier::CountSuccess(Condition::new(Comparison::GreaterOrEqual, 2)),
        ],
    ));

    // A chain sum is never counted as one die: [2, 1] has one success, and
    // [2, 2] has two.
    assert_integer_rows(&pmf, &[(0, q(1, 2)), (1, q(1, 4)), (2, q(1, 4))]);
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SlotEnumeration {
    successful_weights: BTreeMap<i128, u64>,
    failure_weight: u64,
    denominator: u64,
}

fn record_checked_sum(
    values: impl IntoIterator<Item = i128>,
    weight: u64,
    result: &mut SlotEnumeration,
) {
    let mut sum = 0_i128;
    for value in values {
        let Some(next) = sum.checked_add(value) else {
            result.failure_weight += weight;
            return;
        };
        sum = next;
    }
    *result.successful_weights.entry(sum).or_default() += weight;
}

/// Enumerate two original physical slots and at most one extra per chain.
/// Missing draws are represented by their multiplicity in `path_weight`, so
/// every path has the common four-draw denominator.
fn enumerate_physical_slots(
    faces: &[i128],
    trigger: Condition,
    roots_first: bool,
) -> SlotEnumeration {
    let face_count = u64::try_from(faces.len()).unwrap();
    let denominator = face_count.pow(4);
    let mut result = SlotEnumeration {
        successful_weights: BTreeMap::new(),
        failure_weight: 0,
        denominator,
    };

    for &first_root in faces {
        for &second_root in faces {
            let first_triggers = trigger.comparison.matches(first_root, trigger.value);
            let second_triggers = trigger.comparison.matches(second_root, trigger.value);
            let first_extras: Vec<_> = if first_triggers {
                faces.iter().copied().map(Some).collect()
            } else {
                vec![None]
            };
            let second_extras: Vec<_> = if second_triggers {
                faces.iter().copied().map(Some).collect()
            } else {
                vec![None]
            };
            let missing_draws = 2 - usize::from(first_triggers) - usize::from(second_triggers);
            let path_weight = face_count.pow(u32::try_from(missing_draws).unwrap());

            for &first_extra in &first_extras {
                for &second_extra in &second_extras {
                    let ordered_slots = if roots_first {
                        [
                            Some(first_root),
                            Some(second_root),
                            first_extra,
                            second_extra,
                        ]
                    } else {
                        [
                            Some(first_root),
                            first_extra,
                            Some(second_root),
                            second_extra,
                        ]
                    };
                    record_checked_sum(
                        ordered_slots.into_iter().flatten(),
                        path_weight,
                        &mut result,
                    );
                }
            }
        }
    }

    assert_eq!(
        result.successful_weights.values().copied().sum::<u64>() + result.failure_weight,
        denominator
    );
    result
}

#[test]
fn physical_slot_oracle_preserves_roots_first_order_at_i128_prefix_extremes() {
    let faces = [i128::MAX, 1, -1];
    let trigger = Condition::new(Comparison::GreaterOrEqual, 1);
    let expected = enumerate_physical_slots(&faces, trigger, true);
    let chain_interleaved = enumerate_physical_slots(&faces, trigger, false);

    assert_eq!(expected.denominator, 81);
    assert_eq!(expected.failure_weight, 38);
    assert_eq!(
        expected.successful_weights,
        BTreeMap::from([
            (-2, 9),
            (-1, 6),
            (0, 1),
            (1, 6),
            (2, 2),
            (4, 1),
            (i128::MAX - 2, 6),
            (i128::MAX, 12),
        ])
    );
    // For roots [MAX, 1] and extras [-1, -1], roots-first overflows at
    // MAX + 1. Interleaving computes MAX, -1, 1, -1 and succeeds instead.
    assert_ne!(expected, chain_interleaved);

    let pmf = analyze(&pool(
        2,
        PoolFaces::Custom(faces.to_vec()),
        vec![PoolModifier::Explode {
            condition: Some(trigger),
            max_extra_rolls: Some(1),
        }],
    ));
    let rows: Vec<_> = pmf
        .rows()
        .map(|(value, mass)| {
            assert_eq!(value.denominator(), 1);
            (value.numerator(), mass.clone())
        })
        .collect();
    let expected_rows: Vec<_> = expected
        .successful_weights
        .iter()
        .map(|(&value, &weight)| (value, q(weight, expected.denominator)))
        .collect();
    assert_eq!(rows, expected_rows);
    assert_eq!(
        pmf.failure_mass(),
        &q(expected.failure_weight, expected.denominator)
    );
}

#[test]
fn bounded_explosion_analysis_honors_cancellation_and_work_budgets() {
    let expression = pool(
        2,
        PoolFaces::Custom(vec![1, 2, 2]),
        vec![PoolModifier::Explode {
            condition: Some(Condition::new(Comparison::GreaterOrEqual, 2)),
            max_extra_rolls: Some(1),
        }],
    );

    let mut cancel = |_progress| ControlFlow::Break(());
    assert_eq!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            ProbabilityLimits::default(),
            ProbabilityControl::new().with_progress(&mut cancel),
        ),
        Err(ProbabilityError::Cancelled)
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
            limit: 0,
            ..
        })
    ));
}
