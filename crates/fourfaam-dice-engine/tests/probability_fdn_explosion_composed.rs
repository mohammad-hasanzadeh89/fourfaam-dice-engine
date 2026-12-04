#![cfg(all(feature = "probability", feature = "expressions"))]

use std::collections::BTreeMap;

use fourfaam_dice_engine::exact::{ExactRational, RoundingConfig};
use fourfaam_dice_engine::fdn::{
    Comparison, Condition, Expression, ExpressionBuilder, ExpressionLimits, FaceBound, PoolFaces,
    PoolModifier,
};
use fourfaam_dice_engine::probability::{
    BigInt, ExactProbability, FinitePmf, ProbabilityControl, ProbabilityLimits, finite_expression,
};

fn q(numerator: impl Into<BigInt>, denominator: impl Into<BigInt>) -> ExactProbability {
    ExactProbability::new(numerator.into(), denominator.into())
}

fn pool(count: usize, faces: Vec<i128>, modifiers: Vec<PoolModifier>) -> Expression {
    let mut builder = ExpressionBuilder::new();
    let root = builder
        .pool(
            u64::try_from(count).unwrap(),
            PoolFaces::Custom(faces),
            modifiers,
        )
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SelectionKind {
    KeepHighest,
    KeepLowest,
    DropHighest,
    DropLowest,
}

impl SelectionKind {
    const fn is_keep(self) -> bool {
        matches!(self, Self::KeepHighest | Self::KeepLowest)
    }

    const fn highest_first(self) -> bool {
        matches!(self, Self::KeepHighest | Self::DropHighest)
    }

    fn modifier(self, count: u64) -> PoolModifier {
        match self {
            Self::KeepHighest => PoolModifier::KeepHighest(count),
            Self::KeepLowest => PoolModifier::KeepLowest(count),
            Self::DropHighest => PoolModifier::DropHighest(count),
            Self::DropLowest => PoolModifier::DropLowest(count),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SelectionPoint {
    BeforeFirstExplosion,
    BetweenExplosions,
    AfterLastExplosion,
}

#[derive(Clone, Copy)]
struct SelectionPlan {
    point: SelectionPoint,
    kind: SelectionKind,
    count: u64,
}

#[derive(Clone, Copy)]
enum TerminalCount {
    Success(Condition),
    Failure(Condition),
}

#[derive(Clone, Copy)]
struct PhysicalDie {
    creation_order: usize,
    initial_slot: Option<usize>,
    value: i128,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct PhysicalWeights {
    rows: BTreeMap<i128, u64>,
    failure_weight: u64,
    denominator: u64,
}

/// Independent RNG-free physical-slot oracle for at most two bounded
/// explosion stages (one extra roll per root in each stage). It enumerates a
/// common full set of possible face slots and lets unused slots supply the
/// multiplicity for paths that do not draw them. Duplicate entries in `faces`
/// are visited separately, so they remain distinct equiprobable physical slots.
///
/// Slot layout is initial roots, first-stage extras by initial root, then
/// second-stage extras by position in that stage's root snapshot. The second
/// stage snapshots every active value after the first stage, including its
/// extras. Samples are reduced in creation order using explicit checked prefix
/// additions; this oracle does not call the runtime evaluator or probability
/// recurrence.
fn enumerate_physical_slots(
    faces: &[i128],
    initial_count: usize,
    first_trigger: Condition,
    second_trigger: Option<Condition>,
    selection: Option<SelectionPlan>,
    bound_between: Option<FaceBound>,
    terminal_count: Option<TerminalCount>,
) -> PhysicalWeights {
    assert!(!faces.is_empty());
    assert!(initial_count > 0);
    assert!(selection.is_none_or(|plan| {
        plan.point != SelectionPoint::BetweenExplosions || second_trigger.is_some()
    }));
    assert!(bound_between.is_none() || second_trigger.is_some());
    assert!(
        terminal_count.is_none()
            || selection.is_none_or(|plan| { plan.point == SelectionPoint::AfterLastExplosion })
    );

    let possible_slots = initial_count
        .checked_mul(if second_trigger.is_some() { 4 } else { 2 })
        .unwrap();
    let face_count = u64::try_from(faces.len()).unwrap();
    let denominator = face_count
        .checked_pow(u32::try_from(possible_slots).unwrap())
        .unwrap();
    let mut result = PhysicalWeights {
        rows: BTreeMap::new(),
        failure_weight: 0,
        denominator,
    };
    let mut assignment = Vec::with_capacity(possible_slots);
    enumerate_slot_assignments(faces, possible_slots, &mut assignment, &mut |slots| {
        let mut next_creation = initial_count;
        let mut active: Vec<_> = (0..initial_count)
            .map(|initial_slot| PhysicalDie {
                creation_order: initial_slot,
                initial_slot: Some(initial_slot),
                value: slots[initial_slot],
            })
            .collect();

        if let Some(plan) = selection
            && plan.point == SelectionPoint::BeforeFirstExplosion
        {
            select_physical_dice(&mut active, plan);
        }

        let first_stage_roots = active.clone();
        for root in first_stage_roots {
            if first_trigger
                .comparison
                .matches(root.value, first_trigger.value)
            {
                let initial_slot = root.initial_slot.unwrap();
                active.push(PhysicalDie {
                    creation_order: next_creation,
                    initial_slot: None,
                    value: slots[initial_count + initial_slot],
                });
                next_creation += 1;
            }
        }

        if let Some(plan) = selection
            && plan.point == SelectionPoint::BetweenExplosions
        {
            select_physical_dice(&mut active, plan);
        }
        if let Some(bound) = bound_between {
            for die in &mut active {
                die.value = match bound {
                    FaceBound::Minimum(minimum) if die.value < minimum => minimum,
                    FaceBound::Maximum(maximum) if die.value > maximum => maximum,
                    FaceBound::Minimum(_) | FaceBound::Maximum(_) => die.value,
                };
            }
        }

        if let Some(trigger) = second_trigger {
            let second_stage_roots = active.clone();
            for (root_position, root) in second_stage_roots.into_iter().enumerate() {
                if trigger.comparison.matches(root.value, trigger.value) {
                    active.push(PhysicalDie {
                        creation_order: next_creation,
                        initial_slot: None,
                        value: slots[2 * initial_count + root_position],
                    });
                    next_creation += 1;
                }
            }
        }

        if let Some(plan) = selection
            && plan.point == SelectionPoint::AfterLastExplosion
        {
            select_physical_dice(&mut active, plan);
        }

        let scalar = match terminal_count {
            Some(TerminalCount::Success(condition)) => active
                .iter()
                .filter(|die| condition.comparison.matches(die.value, condition.value))
                .count() as i128,
            Some(TerminalCount::Failure(condition)) => active
                .iter()
                .filter(|die| condition.comparison.matches(die.value, condition.value))
                .count() as i128,
            None => {
                let mut sum = 0_i128;
                for die in active {
                    let Some(next) = sum.checked_add(die.value) else {
                        result.failure_weight += 1;
                        return;
                    };
                    sum = next;
                }
                sum
            }
        };
        *result.rows.entry(scalar).or_default() += 1;
    });

    assert_eq!(
        result.rows.values().copied().sum::<u64>() + result.failure_weight,
        denominator
    );
    result
}

fn enumerate_slot_assignments(
    faces: &[i128],
    possible_slots: usize,
    assignment: &mut Vec<i128>,
    record: &mut impl FnMut(&[i128]),
) {
    if assignment.len() == possible_slots {
        record(assignment);
        return;
    }
    for &face in faces {
        assignment.push(face);
        enumerate_slot_assignments(faces, possible_slots, assignment, record);
        assignment.pop();
    }
}

fn select_physical_dice(active: &mut Vec<PhysicalDie>, plan: SelectionPlan) {
    let count = usize::try_from(plan.count).unwrap();
    assert!(count <= active.len());
    let mut ranked: Vec<_> = (0..active.len()).collect();
    ranked.sort_by(|&left, &right| {
        let value_order = if plan.kind.highest_first() {
            active[right].value.cmp(&active[left].value)
        } else {
            active[left].value.cmp(&active[right].value)
        };
        value_order.then_with(|| {
            active[left]
                .creation_order
                .cmp(&active[right].creation_order)
        })
    });
    let selected: Vec<_> = ranked
        .into_iter()
        .take(count)
        .map(|position| active[position].creation_order)
        .collect();
    active.retain(|die| {
        let chosen = selected.contains(&die.creation_order);
        chosen == plan.kind.is_keep()
    });
}

fn assert_weight_table(
    weights: &PhysicalWeights,
    expected_rows: &[(i128, u64)],
    expected_failure: u64,
    expected_denominator: u64,
) {
    assert_eq!(weights.denominator, expected_denominator);
    let expected_map: BTreeMap<_, _> = expected_rows.iter().copied().collect();
    assert_eq!(weights.rows, expected_map);
    assert_eq!(weights.failure_weight, expected_failure);
    assert_eq!(
        weights.rows.values().copied().sum::<u64>() + weights.failure_weight,
        weights.denominator
    );
}

fn assert_pmf_matches_physical_weights(pmf: &FinitePmf<ExactRational>, weights: &PhysicalWeights) {
    let actual: Vec<_> = pmf
        .rows()
        .map(|(value, mass)| {
            assert_eq!(value.denominator(), 1);
            (value.numerator(), mass.clone())
        })
        .collect();
    let expected: Vec<_> = weights
        .rows
        .iter()
        .map(|(&value, &weight)| (value, q(weight, weights.denominator)))
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(
        pmf.failure_mass(),
        &q(weights.failure_weight, weights.denominator)
    );
}

#[test]
fn second_stage_roots_snapshot_the_whole_current_active_pool() {
    let trigger = Condition::equal(2);
    let expression = pool(
        1,
        vec![1, 2],
        vec![
            PoolModifier::Explode {
                condition: Some(trigger),
                max_extra_rolls: Some(1),
            },
            PoolModifier::Explode {
                condition: Some(trigger),
                max_extra_rolls: Some(1),
            },
        ],
    );
    let pmf = analyze(&expression);

    let weights = enumerate_physical_slots(&[1, 2], 1, trigger, Some(trigger), None, None, None);
    // Four equiprobable physical slots are sufficient: the original root, its
    // first-stage extra, and one possible second-stage extra for each root in
    // the second-stage snapshot. Root 1 occupies eight of the 16 paths. From
    // root 2, first extra 1 contributes totals 4/5 twice each; first extra 2
    // contributes totals 6/7/8 with weights 1/2/1.
    assert_weight_table(
        &weights,
        &[(1, 8), (4, 2), (5, 2), (6, 1), (7, 2), (8, 1)],
        0,
        16,
    );
    assert_pmf_matches_physical_weights(&pmf, &weights);
}

#[test]
fn selection_before_and_after_two_bounded_stages_supports_all_four_forms() {
    let trigger_one = Condition::equal(1);
    let trigger_two = Condition::equal(2);
    let before_expected = [
        (
            SelectionKind::KeepHighest,
            [(0, 64), (1, 48), (2, 72), (3, 48), (4, 24)],
        ),
        (
            SelectionKind::KeepLowest,
            [(0, 192), (1, 16), (2, 24), (3, 16), (4, 8)],
        ),
        (
            SelectionKind::DropHighest,
            [(0, 192), (1, 16), (2, 24), (3, 16), (4, 8)],
        ),
        (
            SelectionKind::DropLowest,
            [(0, 64), (1, 48), (2, 72), (3, 48), (4, 24)],
        ),
    ];
    for (kind, expected) in before_expected {
        let selection = SelectionPlan {
            point: SelectionPoint::BeforeFirstExplosion,
            kind,
            count: 1,
        };
        let expression = pool(
            2,
            vec![0, 1],
            vec![
                kind.modifier(1),
                PoolModifier::Explode {
                    condition: Some(trigger_one),
                    max_extra_rolls: Some(1),
                },
                PoolModifier::Explode {
                    condition: Some(trigger_one),
                    max_extra_rolls: Some(1),
                },
            ],
        );
        let pmf = analyze(&expression);
        let weights = enumerate_physical_slots(
            &[0, 1],
            2,
            trigger_one,
            Some(trigger_one),
            Some(selection),
            None,
            None,
        );
        let expected_rows: Vec<_> = expected.into_iter().collect();
        assert_weight_table(&weights, &expected_rows, 0, 256);
        assert_pmf_matches_physical_weights(&pmf, &weights);
    }

    let after_expected = [
        (SelectionKind::KeepHighest, vec![(1, 8), (2, 8)]),
        (SelectionKind::KeepLowest, vec![(1, 15), (2, 1)]),
        (
            SelectionKind::DropHighest,
            vec![(0, 8), (2, 2), (3, 2), (4, 1), (5, 2), (6, 1)],
        ),
        (
            SelectionKind::DropLowest,
            vec![(0, 8), (3, 2), (4, 2), (5, 1), (6, 3)],
        ),
    ];
    for (kind, expected) in after_expected {
        let selection = SelectionPlan {
            point: SelectionPoint::AfterLastExplosion,
            kind,
            count: 1,
        };
        let expression = pool(
            1,
            vec![1, 2],
            vec![
                PoolModifier::Explode {
                    condition: Some(trigger_two),
                    max_extra_rolls: Some(1),
                },
                PoolModifier::Explode {
                    condition: Some(trigger_two),
                    max_extra_rolls: Some(1),
                },
                kind.modifier(1),
            ],
        );
        let pmf = analyze(&expression);
        let weights = enumerate_physical_slots(
            &[1, 2],
            1,
            trigger_two,
            Some(trigger_two),
            Some(selection),
            None,
            None,
        );
        assert_weight_table(&weights, &expected, 0, 16);
        assert_pmf_matches_physical_weights(&pmf, &weights);
    }
}

#[test]
fn earliest_creation_ties_and_stable_retention_control_checked_prefixes() {
    let maximum = i128::MAX;
    let faces = vec![maximum, 1, -1];
    let trigger = Condition::equal(maximum);

    let keep = SelectionPlan {
        point: SelectionPoint::AfterLastExplosion,
        kind: SelectionKind::KeepHighest,
        count: 3,
    };
    let keep_expression = pool(
        3,
        faces.clone(),
        vec![
            PoolModifier::Explode {
                condition: Some(trigger),
                max_extra_rolls: Some(1),
            },
            PoolModifier::KeepHighest(3),
        ],
    );
    let keep_pmf = analyze(&keep_expression);
    let keep_weights = enumerate_physical_slots(&faces, 3, trigger, None, Some(keep), None, None);
    // For roots [-1, MAX, 1] and the MAX root's extra -1, the tied -1 values
    // are separated by MAX and 1. Keeping the earliest tie preserves
    // [-1, MAX, 1], whose checked prefixes succeed at MAX. Keeping the later
    // tie would retain [MAX, 1, -1] and fail at the second value. The three
    // unused candidate extra slots give this physical path weight 9/729.
    assert_weight_table(
        &keep_weights,
        &[
            (-3, 27),
            (-1, 81),
            (1, 81),
            (3, 27),
            (maximum - 2, 27),
            (maximum, 63),
        ],
        423,
        729,
    );
    assert_pmf_matches_physical_weights(&keep_pmf, &keep_weights);

    let drop = SelectionPlan {
        point: SelectionPoint::AfterLastExplosion,
        kind: SelectionKind::DropHighest,
        count: 1,
    };
    let drop_expression = pool(
        3,
        faces.clone(),
        vec![
            PoolModifier::Explode {
                condition: Some(trigger),
                max_extra_rolls: Some(1),
            },
            PoolModifier::DropHighest(1),
        ],
    );
    let drop_pmf = analyze(&drop_expression);
    let drop_weights = enumerate_physical_slots(&faces, 3, trigger, None, Some(drop), None, None);
    // For roots [MAX, 1, -1] and a MAX extra, dropping the earliest tied
    // maximum retains [1, -1, MAX] and succeeds. Dropping the later maximum
    // would leave [MAX, 1, -1] and make the checked prefix overflow.
    assert_weight_table(
        &drop_weights,
        &[
            (-3, 27),
            (-2, 108),
            (-1, 81),
            (0, 81),
            (1, 81),
            (2, 27),
            (3, 27),
            (maximum - 3, 9),
            (maximum - 2, 27),
            (maximum - 1, 18),
            (maximum, 54),
        ],
        189,
        729,
    );
    assert_pmf_matches_physical_weights(&drop_pmf, &drop_weights);
}

#[test]
fn bounds_between_stages_feed_terminal_success_and_failure_counts() {
    let first_trigger = Condition::equal(3);
    let second_trigger = Condition::equal(2);
    let success = Condition::new(Comparison::GreaterOrEqual, 2);
    let failure = Condition::new(Comparison::Less, 2);

    for (modifier, terminal, expected) in [
        (
            PoolModifier::CountSuccess(success),
            TerminalCount::Success(success),
            [(0, 8), (1, 2), (2, 3), (3, 2), (4, 1)].as_slice(),
        ),
        (
            PoolModifier::CountFailure(failure),
            TerminalCount::Failure(failure),
            [(0, 1), (1, 12), (2, 3)].as_slice(),
        ),
    ] {
        let expression = pool(
            1,
            vec![1, 3],
            vec![
                PoolModifier::Explode {
                    condition: Some(first_trigger),
                    max_extra_rolls: Some(1),
                },
                PoolModifier::FaceBound(FaceBound::Maximum(2)),
                PoolModifier::Explode {
                    condition: Some(second_trigger),
                    max_extra_rolls: Some(1),
                },
                modifier,
            ],
        );
        let pmf = analyze(&expression);
        let weights = enumerate_physical_slots(
            &[1, 3],
            1,
            first_trigger,
            Some(second_trigger),
            None,
            Some(FaceBound::Maximum(2)),
            Some(terminal),
        );
        assert_weight_table(&weights, expected, 0, 16);
        assert_pmf_matches_physical_weights(&pmf, &weights);
    }
}

#[test]
fn empty_selection_stays_empty_when_followed_by_repeated_explosions() {
    let trigger = Condition::equal(2);
    let expression = pool(
        1,
        vec![1, 2],
        vec![
            PoolModifier::KeepHighest(0),
            PoolModifier::Explode {
                condition: Some(trigger),
                max_extra_rolls: Some(1),
            },
            PoolModifier::Explode {
                condition: Some(trigger),
                max_extra_rolls: Some(1),
            },
        ],
    );
    let pmf = analyze(&expression);
    assert_eq!(
        pmf.rows().collect::<Vec<_>>(),
        [(&ExactRational::ZERO, &q(1, 1))]
    );
    assert_eq!(pmf.failure_mass(), &q(0, 1));
}

#[test]
fn duplicate_raw_triggers_inherit_into_later_stage_and_unreachable_large_cap_is_finite() {
    let trigger = Condition::equal(1);
    let repeated_faces = vec![1, 1, 2];
    let repeated = pool(
        1,
        repeated_faces.clone(),
        vec![
            PoolModifier::Explode {
                condition: Some(trigger),
                max_extra_rolls: Some(1),
            },
            PoolModifier::Explode {
                condition: Some(trigger),
                max_extra_rolls: Some(1),
            },
        ],
    );
    let repeated_pmf = analyze(&repeated);
    let repeated_weights =
        enumerate_physical_slots(&repeated_faces, 1, trigger, Some(trigger), None, None, None);
    // The two physical `1` slots remain separate. A first-stage extra of 1
    // becomes an independent second-stage root and can trigger its own extra.
    assert_weight_table(
        &repeated_weights,
        &[(2, 27), (4, 28), (5, 22), (6, 4)],
        0,
        81,
    );
    assert_pmf_matches_physical_weights(&repeated_pmf, &repeated_weights);

    let unreachable_trigger = Condition::equal(99);
    let large_cap = pool(
        2,
        vec![0, 0, 1],
        vec![PoolModifier::Explode {
            condition: Some(unreachable_trigger),
            max_extra_rolls: Some(u64::MAX),
        }],
    );
    let large_cap_pmf = analyze(&large_cap);
    // No physical face slot can trigger, so the very large explicit cap is
    // unreachable and the two initial roots retain their ordinary 3^2 law.
    let large_cap_weights =
        enumerate_physical_slots(&[0, 0, 1], 2, unreachable_trigger, None, None, None, None);
    assert_weight_table(
        &large_cap_weights,
        &[(0, 36), (1, 36), (2, 9)],
        0,
        3_u64.pow(4),
    );
    assert_pmf_matches_physical_weights(&large_cap_pmf, &large_cap_weights);
}

#[test]
fn discarded_explosion_history_keeps_mass_across_different_draw_counts() {
    let trigger = Condition::equal(1);
    let selection = SelectionPlan {
        point: SelectionPoint::AfterLastExplosion,
        kind: SelectionKind::KeepHighest,
        count: 1,
    };
    let expression = pool(
        2,
        vec![0, 1],
        vec![
            PoolModifier::Explode {
                condition: Some(trigger),
                max_extra_rolls: Some(1),
            },
            PoolModifier::KeepHighest(1),
        ],
    );
    let pmf = analyze(&expression);
    let weights = enumerate_physical_slots(&[0, 1], 2, trigger, None, Some(selection), None, None);
    // Four physical slots (two roots and at most one extra per root) give a
    // common denominator 16. Histories [0,1] draw one extra, while [1,1]
    // draws two; both selection paths expose the same visible value 1. Their
    // masses add (8/16) rather than being renormalized or collapsed to 1/2.
    assert_weight_table(&weights, &[(0, 4), (1, 12)], 0, 16);
    assert_pmf_matches_physical_weights(&pmf, &weights);
}

#[test]
fn two_stage_chain_append_order_preserves_checked_prefix_failure_mass() {
    let maximum = i128::MAX;
    let trigger = Condition::equal(maximum);
    let expression = pool(
        1,
        vec![maximum, -1, 1],
        vec![
            PoolModifier::Explode {
                condition: Some(trigger),
                max_extra_rolls: Some(1),
            },
            PoolModifier::Explode {
                condition: Some(trigger),
                max_extra_rolls: Some(1),
            },
        ],
    );
    let pmf = analyze(&expression);
    let weights = enumerate_physical_slots(
        &[maximum, -1, 1],
        1,
        trigger,
        Some(trigger),
        None,
        None,
        None,
    );
    // Root MAX -> first-stage extra -1 -> second-stage extra 1 is appended
    // after the full stage-one pool, yielding [MAX, -1, 1] and a successful
    // MAX prefix. Interleaving the second-stage child before the first-stage
    // extra would instead overflow at MAX + 1. All four potential physical
    // slots have 3 faces, giving explicit checked failure mass 21/81.
    assert_weight_table(
        &weights,
        &[(-1, 27), (1, 27), (maximum - 2, 3), (maximum, 3)],
        21,
        81,
    );
    assert_pmf_matches_physical_weights(&pmf, &weights);
}
