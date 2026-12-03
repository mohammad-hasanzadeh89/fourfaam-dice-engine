#![cfg(all(feature = "probability", feature = "expressions"))]

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use fourfaam_dice_engine::RawU64Rng;
use fourfaam_dice_engine::exact::{ExactRational, RoundingConfig};
use fourfaam_dice_engine::fdn::{
    Comparison, Condition, EvaluationConfig, Expression, ExpressionBuilder, ExpressionLimits,
    FaceBound, PoolFaces, PoolModifier, evaluate,
};
use fourfaam_dice_engine::probability::{
    BigInt, ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError, ProbabilityLimits,
    ProbabilityResource, finite_expression,
};

fn q(numerator: impl Into<BigInt>, denominator: impl Into<BigInt>) -> ExactProbability {
    ExactProbability::new(numerator.into(), denominator.into())
}

fn make_pool(count: u64, faces: Vec<i128>, modifiers: Vec<PoolModifier>) -> Expression {
    let mut builder = ExpressionBuilder::new();
    let root = builder
        .pool(count, PoolFaces::Custom(faces), modifiers)
        .unwrap();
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

#[derive(Default)]
struct SequenceRng {
    words: Vec<u64>,
    next: usize,
}

impl RawU64Rng for SequenceRng {
    fn next_raw_u64(&mut self) -> u64 {
        let word = self.words[self.next];
        self.next += 1;
        word
    }
}

fn raw_word_for_face_index(index: usize, face_count: usize) -> u64 {
    let raw = (index as u128) * (1_u128 << u64::BITS) / face_count as u128;
    u64::try_from(raw).unwrap()
}

fn runtime_outcome(expression: &Expression, indices: &[usize], face_count: usize) -> Option<i128> {
    let mut rng = SequenceRng {
        words: indices
            .iter()
            .map(|index| raw_word_for_face_index(*index, face_count))
            .collect(),
        next: 0,
    };
    evaluate(expression, &mut rng, EvaluationConfig::default())
        .ok()
        .map(|result| {
            assert_eq!(result.value.denominator(), 1);
            result.value.numerator()
        })
}

fn reference_outcome(mut values: Vec<i128>, modifiers: &[PoolModifier]) -> Option<i128> {
    for modifier in modifiers {
        match modifier {
            PoolModifier::FaceBound(FaceBound::Minimum(minimum)) => {
                values
                    .iter_mut()
                    .for_each(|value| *value = (*value).max(*minimum));
            }
            PoolModifier::FaceBound(FaceBound::Maximum(maximum)) => {
                values
                    .iter_mut()
                    .for_each(|value| *value = (*value).min(*maximum));
            }
            PoolModifier::KeepHighest(requested)
            | PoolModifier::KeepLowest(requested)
            | PoolModifier::DropHighest(requested)
            | PoolModifier::DropLowest(requested) => {
                let requested = usize::try_from(*requested).unwrap();
                let highest = matches!(
                    modifier,
                    PoolModifier::KeepHighest(_) | PoolModifier::DropHighest(_)
                );
                let mut ranked: Vec<_> = (0..values.len()).collect();
                ranked.sort_by(|left, right| {
                    let order = if highest {
                        values[*right].cmp(&values[*left])
                    } else {
                        values[*left].cmp(&values[*right])
                    };
                    order.then_with(|| left.cmp(right))
                });
                let keep = matches!(
                    modifier,
                    PoolModifier::KeepHighest(_) | PoolModifier::KeepLowest(_)
                );
                let selected_count = if keep { requested } else { requested };
                let mut dropped = vec![false; values.len()];
                for (rank, position) in ranked.into_iter().enumerate() {
                    let selected = rank < selected_count;
                    dropped[position] = if keep { !selected } else { selected };
                }
                values = values
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, value)| (!dropped[index]).then_some(value))
                    .collect();
            }
            PoolModifier::CountSuccess(condition) | PoolModifier::CountFailure(condition) => {
                let count = values
                    .iter()
                    .filter(|value| condition.comparison.matches(**value, condition.value))
                    .count();
                return Some(i128::try_from(count).unwrap());
            }
            _ => panic!("test reference received unsupported modifier"),
        }
    }
    values
        .into_iter()
        .try_fold(0_i128, |sum, value| sum.checked_add(value))
}

fn assert_matches_ordered_slots(
    face_values: &[i128],
    count: usize,
    modifiers: Vec<PoolModifier>,
) -> FinitePmf<ExactRational> {
    let expression = make_pool(count as u64, face_values.to_vec(), modifiers.clone());
    let pmf = analyze(&expression);
    let denominator = face_values.len().pow(count as u32);
    let mut expected = BTreeMap::<i128, u64>::new();
    let mut failures = 0_u64;
    let mut indices = vec![0; count];
    let mut histories = 1_usize;
    for _ in 0..count {
        histories = histories.checked_mul(face_values.len()).unwrap();
    }
    for history in 0..histories {
        let mut encoded = history;
        for index in &mut indices {
            *index = encoded % face_values.len();
            encoded /= face_values.len();
        }
        let values = indices.iter().map(|index| face_values[*index]).collect();
        let reference = reference_outcome(values, &modifiers);
        assert_eq!(
            runtime_outcome(&expression, &indices, face_values.len()),
            reference
        );
        if let Some(outcome) = reference {
            *expected.entry(outcome).or_default() += 1;
        } else {
            failures += 1;
        }
    }
    let actual: Vec<_> = pmf
        .rows()
        .map(|(outcome, mass)| (outcome.numerator(), mass.clone()))
        .collect();
    let expected: Vec<_> = expected
        .into_iter()
        .map(|(outcome, histories)| (outcome, q(histories, denominator)))
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(pmf.failure_mass(), &q(failures, denominator));
    pmf
}

fn expectation(pmf: &FinitePmf<ExactRational>) -> ExactProbability {
    pmf.rows().fold(q(0, 1), |sum, (value, mass)| {
        assert_eq!(value.denominator(), 1);
        sum + ExactProbability::from_integer(BigInt::from(value.numerator())) * mass
    })
}

#[test]
fn normative_keep_highest_and_keep_lowest_expectations_match() {
    let high = analyze(&make_pool(
        4,
        (1..=6).map(i128::from).collect(),
        vec![PoolModifier::KeepHighest(3)],
    ));
    let low = analyze(&make_pool(
        4,
        (1..=6).map(i128::from).collect(),
        vec![PoolModifier::KeepLowest(3)],
    ));
    assert_eq!(expectation(&high), q(15_869, 1_296));
    assert_eq!(expectation(&low), q(11_347, 1_296));
    assert_eq!(high.failure_mass(), &q(0, 1));
    assert_eq!(low.failure_mass(), &q(0, 1));
    assert_eq!(
        high.rows().next().unwrap().0,
        &ExactRational::from_integer(3)
    );
    assert_eq!(
        high.rows().next_back().unwrap().0,
        &ExactRational::from_integer(18)
    );
}

#[test]
fn all_selection_kinds_compose_with_bounds_counts_and_tied_custom_faces() {
    let condition = Condition::new(Comparison::GreaterOrEqual, 2);
    for selection in [
        PoolModifier::KeepHighest(2),
        PoolModifier::KeepLowest(2),
        PoolModifier::DropHighest(1),
        PoolModifier::DropLowest(1),
    ] {
        let count_modifier = if matches!(
            selection,
            PoolModifier::KeepHighest(_) | PoolModifier::DropLowest(_)
        ) {
            PoolModifier::CountSuccess(condition)
        } else {
            PoolModifier::CountFailure(condition)
        };
        let modifiers = vec![
            PoolModifier::FaceBound(FaceBound::Minimum(0)),
            selection,
            PoolModifier::FaceBound(FaceBound::Maximum(3)),
            count_modifier,
        ];
        let pmf = assert_matches_ordered_slots(&[3, 3, 1, -2], 4, modifiers);
        assert_eq!(pmf.failure_mass(), &q(0, 1));
    }
}

#[test]
fn composed_keep_drop_bounds_sum_matches_ordered_slots_and_runtime() {
    let pmf = assert_matches_ordered_slots(
        &[4, 1, 1, -2],
        4,
        vec![
            PoolModifier::FaceBound(FaceBound::Maximum(3)),
            PoolModifier::KeepHighest(3),
            PoolModifier::FaceBound(FaceBound::Minimum(1)),
            PoolModifier::DropLowest(1),
        ],
    );
    assert_eq!(pmf.failure_mass(), &q(0, 1));
}

#[test]
fn order_sensitive_checked_prefix_overflow_is_preserved_as_failure_mass() {
    let pmf = assert_matches_ordered_slots(
        &[i128::MAX, 1, -1, -2],
        4,
        vec![PoolModifier::KeepHighest(3)],
    );
    assert!(pmf.failure_mass() > &q(0, 1));
    assert!(pmf.failure_mass() < &q(1, 1));
}

#[test]
fn empty_active_selection_modifier_dispatch_is_budgeted_and_cancellable() {
    let one_modifier = make_pool(1, vec![1], vec![PoolModifier::KeepHighest(0)]);
    let many_modifiers = make_pool(1, vec![1], vec![PoolModifier::KeepHighest(0); 1_000]);
    let small = analyze(&one_modifier);
    let large = analyze(&many_modifiers);
    assert_eq!(small.rows().count(), 1);
    assert_eq!(large.rows().count(), 1);
    assert_eq!(
        small.rows().next().unwrap().0,
        large.rows().next().unwrap().0
    );
    assert_eq!(small.failure_mass(), large.failure_mass());
    assert!(large.usage().elementary_operations > small.usage().elementary_operations);

    let limits = ProbabilityLimits {
        max_elementary_operations: Some(small.usage().elementary_operations),
        ..ProbabilityLimits::default()
    };
    assert!(matches!(
        finite_expression(
            &many_modifiers,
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

    let mut checkpoints = 0;
    let mut cancel = |_progress| {
        checkpoints += 1;
        if checkpoints == 20 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    assert_eq!(
        finite_expression(
            &many_modifiers,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            ProbabilityLimits::default(),
            ProbabilityControl::new().with_progress(&mut cancel),
        ),
        Err(ProbabilityError::Cancelled)
    );
    assert_eq!(checkpoints, 20);
}

#[test]
fn ordered_frontier_uses_physical_multiplicity_width_for_bit_preflight() {
    let expression = make_pool(
        4,
        vec![i128::MAX, 1, -1, -2],
        vec![PoolModifier::KeepHighest(3)],
    );
    let default = analyze(&expression);
    assert_eq!(default.failure_mass(), &q(107, 256));

    for bit_limit in [17, 9] {
        let pmf = finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            ProbabilityLimits {
                max_numerator_denominator_bits: Some(bit_limit),
                ..ProbabilityLimits::default()
            },
            ProbabilityControl::new(),
        )
        .unwrap();
        assert_eq!(
            pmf.rows()
                .map(|(outcome, mass)| (outcome.numerator(), mass.clone()))
                .collect::<Vec<_>>(),
            default
                .rows()
                .map(|(outcome, mass)| (outcome.numerator(), mass.clone()))
                .collect::<Vec<_>>()
        );
        assert_eq!(pmf.failure_mass(), &q(107, 256));
    }

    assert!(matches!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            ProbabilityLimits {
                max_numerator_denominator_bits: Some(8),
                ..ProbabilityLimits::default()
            },
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntegerBits,
            limit: 8,
            attempted: 9,
        })
    ));
}

#[test]
fn keep_and_count_histogram_path_does_not_visit_raw_draw_histories() {
    let expression = make_pool(
        4,
        (1..=6).map(i128::from).collect(),
        vec![PoolModifier::KeepHighest(3)],
    );
    let pmf = analyze(&expression);
    assert!(pmf.usage().peak_intermediate_states < 6_u64.pow(4));

    let count_expression = make_pool(
        8,
        (1..=10).map(i128::from).collect(),
        vec![
            PoolModifier::KeepHighest(5),
            PoolModifier::CountSuccess(Condition::new(Comparison::GreaterOrEqual, 7)),
        ],
    );
    let counted = analyze(&count_expression);
    assert!(counted.usage().peak_intermediate_states < 10_u64.pow(8));
    assert_eq!(counted.failure_mass(), &q(0, 1));
}

#[test]
fn selection_analysis_shares_work_memory_and_cancellation_limits() {
    let expression = make_pool(
        4,
        (1..=6).map(i128::from).collect(),
        vec![PoolModifier::KeepHighest(3)],
    );
    let baseline = analyze(&expression);
    let operation_limits = ProbabilityLimits {
        max_elementary_operations: Some(baseline.usage().elementary_operations - 1),
        ..ProbabilityLimits::default()
    };
    assert!(matches!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            operation_limits,
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::ElementaryOperations,
            ..
        })
    ));

    let memory_limits = ProbabilityLimits {
        max_estimated_memory_bytes: Some(
            baseline
                .usage()
                .peak_estimated_memory_bytes
                .saturating_sub(1),
        ),
        ..ProbabilityLimits::default()
    };
    assert!(matches!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            memory_limits,
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::EstimatedMemoryBytes,
            ..
        })
    ));

    let mut calls = 0;
    let mut cancel = |_progress| {
        calls += 1;
        if calls == 4 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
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
    assert_eq!(calls, 4);
}
