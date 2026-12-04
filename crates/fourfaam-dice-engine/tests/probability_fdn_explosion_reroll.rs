#![cfg(all(feature = "probability", feature = "expressions"))]

use std::collections::{BTreeMap, BTreeSet};

use fourfaam_dice_engine::exact::{ExactRational, RoundingConfig};
use fourfaam_dice_engine::fdn::{
    Comparison, Condition, Expression, ExpressionBuilder, ExpressionLimits, FaceBound, PoolFaces,
    PoolModifier, RerollMode,
};
use fourfaam_dice_engine::probability::{
    BigInt, ExactProbability, FinitePmf, ProbabilityControl, ProbabilityLimits, finite_expression,
};

fn q(numerator: impl Into<BigInt>, denominator: impl Into<BigInt>) -> ExactProbability {
    ExactProbability::new(numerator.into(), denominator.into())
}

fn pool(faces: Vec<i128>, count: u64, modifiers: Vec<PoolModifier>) -> Expression {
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReplacementOrder {
    /// Runtime semantics: retain old survivors first, then append replacements
    /// in the trigger's creation order.
    OldSurvivorsThenReplacements,
    /// Deliberately incorrect comparator: replace matching values in place.
    InPlaceComparator,
}

#[derive(Clone, Copy, Debug)]
struct PhysicalDie {
    creation_id: usize,
    value: i128,
}

#[derive(Clone, Debug)]
struct PhysicalHistory {
    active: Vec<PhysicalDie>,
    next_creation_id: usize,
    probability: ExactProbability,
}

#[derive(Debug)]
struct OracleTable {
    rows: BTreeMap<i128, ExactProbability>,
    failure_mass: ExactProbability,
}

/// Test-only, RNG-free physical-slot enumerator for small bounded FDN pools.
/// Every `faces` element is visited as its own slot (including duplicates).
/// Once-only rerolls and bounded explosion extras are explicitly enumerated.
/// Recursive rerolls are instead collapsed by the exact geometric identity:
/// after a trigger, their final face is uniform over the raw physical slots
/// that do not match. This gives the complete infinite-history result without
/// using a recurrence borrowed from production or a finite history cutoff.
fn enumerate_physical_histories(
    faces: &[i128],
    initial_count: usize,
    modifiers: &[PoolModifier],
    replacement_order: ReplacementOrder,
) -> OracleTable {
    assert!(!faces.is_empty());
    let mut histories = vec![PhysicalHistory {
        active: Vec::new(),
        next_creation_id: 0,
        probability: q(1, 1),
    }];
    for _ in 0..initial_count {
        histories = draw_raw_faces(histories, faces, |history, value| {
            let creation_id = history.next_creation_id;
            history.next_creation_id = creation_id.checked_add(1).unwrap();
            history.active.push(PhysicalDie { creation_id, value });
        });
    }

    let mut terminal_count = None;
    for modifier in modifiers {
        match modifier {
            PoolModifier::FaceBound(bound) => {
                for history in &mut histories {
                    for die in &mut history.active {
                        die.value = match bound {
                            FaceBound::Minimum(minimum) if die.value < *minimum => *minimum,
                            FaceBound::Maximum(maximum) if die.value > *maximum => *maximum,
                            FaceBound::Minimum(_) | FaceBound::Maximum(_) => die.value,
                        };
                    }
                }
            }
            PoolModifier::KeepHighest(count)
            | PoolModifier::KeepLowest(count)
            | PoolModifier::DropHighest(count)
            | PoolModifier::DropLowest(count) => {
                for history in &mut histories {
                    select_physical_dice(history, modifier, *count);
                }
            }
            PoolModifier::Reroll { mode, condition } => {
                histories =
                    apply_physical_reroll(histories, faces, *mode, *condition, replacement_order);
            }
            PoolModifier::Explode {
                condition,
                max_extra_rolls: Some(maximum),
            } => {
                let trigger = condition.unwrap_or_else(|| {
                    Condition::equal(*faces.iter().max().expect("nonempty physical faces"))
                });
                histories = apply_bounded_explosion(histories, faces, trigger, *maximum);
            }
            PoolModifier::Explode {
                max_extra_rolls: None,
                ..
            } => panic!("the physical oracle only accepts bounded explosions"),
            PoolModifier::CountSuccess(condition) | PoolModifier::CountFailure(condition) => {
                assert!(terminal_count.replace(*condition).is_none());
            }
        }
    }

    let mut rows = BTreeMap::new();
    let mut failure_mass = q(0, 1);
    for history in histories {
        let outcome = if let Some(condition) = terminal_count {
            Some(
                i128::try_from(
                    history
                        .active
                        .iter()
                        .filter(|die| condition.comparison.matches(die.value, condition.value))
                        .count(),
                )
                .unwrap(),
            )
        } else {
            let mut sum = 0_i128;
            let mut successful = true;
            for die in &history.active {
                let Some(next) = sum.checked_add(die.value) else {
                    successful = false;
                    break;
                };
                sum = next;
            }
            successful.then_some(sum)
        };
        if let Some(outcome) = outcome {
            *rows.entry(outcome).or_insert_with(|| q(0, 1)) += history.probability;
        } else {
            failure_mass += history.probability;
        }
    }
    let total_mass = rows
        .values()
        .cloned()
        .fold(failure_mass.clone(), |sum, mass| sum + mass);
    assert_eq!(total_mass, q(1, 1));
    OracleTable { rows, failure_mass }
}

fn draw_raw_faces(
    histories: Vec<PhysicalHistory>,
    faces: &[i128],
    mut append: impl FnMut(&mut PhysicalHistory, i128),
) -> Vec<PhysicalHistory> {
    let draw_mass = q(1, u64::try_from(faces.len()).unwrap());
    let mut next = Vec::new();
    for history in histories {
        for &face in faces {
            let mut branch = history.clone();
            branch.probability *= &draw_mass;
            append(&mut branch, face);
            next.push(branch);
        }
    }
    next
}

fn apply_physical_reroll(
    histories: Vec<PhysicalHistory>,
    faces: &[i128],
    mode: RerollMode,
    condition: Condition,
    replacement_order: ReplacementOrder,
) -> Vec<PhysicalHistory> {
    let physical_count = u64::try_from(faces.len()).unwrap();
    let conditional_faces = if mode == RerollMode::Recursive {
        faces
            .iter()
            .copied()
            .filter(|value| !condition.comparison.matches(*value, condition.value))
            .collect::<Vec<_>>()
    } else {
        faces.to_vec()
    };
    assert!(mode != RerollMode::Recursive || !conditional_faces.is_empty());
    let draw_mass = q(
        1,
        if mode == RerollMode::Recursive {
            u64::try_from(conditional_faces.len()).unwrap()
        } else {
            physical_count
        },
    );
    let mut result = Vec::new();
    for history in histories {
        let target_positions = history
            .active
            .iter()
            .enumerate()
            .filter_map(|(position, die)| {
                condition
                    .comparison
                    .matches(die.value, condition.value)
                    .then_some(position)
            })
            .collect::<Vec<_>>();
        if target_positions.is_empty() {
            result.push(history);
            continue;
        }
        let target_set = target_positions.iter().copied().collect::<BTreeSet<_>>();
        let untouched = history
            .active
            .iter()
            .enumerate()
            .filter_map(|(position, die)| (!target_set.contains(&position)).then_some(*die))
            .collect::<Vec<_>>();
        let mut branches = vec![(history, Vec::<PhysicalDie>::new())];
        for &target_position in &target_positions {
            let mut next = Vec::new();
            for (branch, replacements) in branches {
                for &face in &conditional_faces {
                    let mut replacement_branch = branch.clone();
                    let mut branch_replacements = replacements.clone();
                    replacement_branch.probability *= &draw_mass;
                    let new_id = replacement_branch.next_creation_id;
                    replacement_branch.next_creation_id = new_id.checked_add(1).unwrap();
                    if replacement_order == ReplacementOrder::InPlaceComparator {
                        replacement_branch.active[target_position].value = face;
                    } else {
                        branch_replacements.push(PhysicalDie {
                            creation_id: new_id,
                            value: face,
                        });
                    }
                    next.push((replacement_branch, branch_replacements));
                }
            }
            branches = next;
        }
        for (mut branch, replacements) in branches {
            if replacement_order == ReplacementOrder::OldSurvivorsThenReplacements {
                branch.active = untouched.clone();
                branch.active.extend(replacements);
            }
            result.push(branch);
        }
    }
    result
}

fn select_physical_dice(history: &mut PhysicalHistory, modifier: &PoolModifier, count: u64) {
    let keep = matches!(
        modifier,
        PoolModifier::KeepHighest(_) | PoolModifier::KeepLowest(_)
    );
    let highest_first = matches!(
        modifier,
        PoolModifier::KeepHighest(_) | PoolModifier::DropHighest(_)
    );
    let count = usize::try_from(count).unwrap();
    assert!(count <= history.active.len());
    let selected_count = count;
    let mut ranked = (0..history.active.len()).collect::<Vec<_>>();
    ranked.sort_by(|&left, &right| {
        let left_die = history.active[left];
        let right_die = history.active[right];
        let value_order = if highest_first {
            right_die.value.cmp(&left_die.value)
        } else {
            left_die.value.cmp(&right_die.value)
        };
        value_order.then_with(|| left_die.creation_id.cmp(&right_die.creation_id))
    });
    let selected_ids = ranked
        .into_iter()
        .take(selected_count)
        .map(|position| history.active[position].creation_id)
        .collect::<BTreeSet<_>>();
    history.active.retain(|die| {
        let selected = selected_ids.contains(&die.creation_id);
        selected == keep
    });
}

fn apply_bounded_explosion(
    histories: Vec<PhysicalHistory>,
    faces: &[i128],
    trigger: Condition,
    maximum: u64,
) -> Vec<PhysicalHistory> {
    let mut result = Vec::new();
    for history in histories {
        // Freeze the stage roots before any extras are appended. Later stages
        // take a fresh snapshot and therefore include these extras.
        let roots = history.active.clone();
        let mut stage = vec![history];
        for root in roots {
            let mut next = Vec::new();
            for branch in stage {
                next.extend(explode_chain(
                    branch, root.value, trigger, maximum, 0, faces,
                ));
            }
            stage = next;
        }
        result.extend(stage);
    }
    result
}

fn explode_chain(
    history: PhysicalHistory,
    current_value: i128,
    trigger: Condition,
    maximum: u64,
    extras: u64,
    faces: &[i128],
) -> Vec<PhysicalHistory> {
    if extras >= maximum || !trigger.comparison.matches(current_value, trigger.value) {
        return vec![history];
    }
    let draw_mass = q(1, u64::try_from(faces.len()).unwrap());
    let mut result = Vec::new();
    for &face in faces {
        let mut branch = history.clone();
        branch.probability *= &draw_mass;
        let creation_id = branch.next_creation_id;
        branch.next_creation_id = creation_id.checked_add(1).unwrap();
        branch.active.push(PhysicalDie {
            creation_id,
            value: face,
        });
        result.extend(explode_chain(
            branch,
            face,
            trigger,
            maximum,
            extras.checked_add(1).unwrap(),
            faces,
        ));
    }
    result
}

fn assert_oracle_table(
    actual: &OracleTable,
    expected_rows: &[(i128, ExactProbability)],
    expected_failure: ExactProbability,
) {
    let expected = expected_rows.iter().cloned().collect::<BTreeMap<_, _>>();
    assert_eq!(actual.rows, expected);
    assert_eq!(actual.failure_mass, expected_failure);
}

fn assert_pmf_matches_oracle(pmf: &FinitePmf<ExactRational>, oracle: &OracleTable) {
    let actual = pmf
        .rows()
        .map(|(value, mass)| {
            assert_eq!(value.denominator(), 1);
            (value.numerator(), mass.clone())
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(actual, oracle.rows);
    assert_eq!(pmf.failure_mass(), &oracle.failure_mass);
}

#[test]
fn recursive_reroll_then_bounded_explosion_matches_duplicate_slot_hand_table() {
    let faces = vec![0, 0, 1, 1, 2];
    let modifiers = vec![
        PoolModifier::Reroll {
            mode: RerollMode::Recursive,
            condition: Condition::equal(0),
        },
        PoolModifier::Explode {
            condition: Some(Condition::equal(1)),
            max_extra_rolls: Some(1),
        },
    ];
    let expression = pool(faces.clone(), 1, modifiers.clone());
    let oracle = enumerate_physical_histories(
        &faces,
        1,
        &modifiers,
        ReplacementOrder::OldSurvivorsThenReplacements,
    );

    // Of five physical slots, two are matching zeros and three are nonmatching
    // slots [1, 1, 2]. Given a recursive trigger, each specific nonmatching
    // slot is the final draw with probability (1/5) * sum(k >= 0, (2/5)^k)
    // = 1/3, so the final replacement is 1 with probability 2/3 and 2 with
    // probability 1/3. This sums the infinite geometric history exactly, not
    // a capped enumeration.
    // Before exploding, the resulting masses are 2/3 on 1 and 1/3 on 2.
    // A value 1 gets one extra raw slot: duplicate zeros/ones contribute 2/5
    // each, and 2 contributes 1/5. The hand-derived sum table is below.
    assert_oracle_table(
        &oracle,
        &[(1, q(4, 15)), (2, q(3, 5)), (3, q(2, 15))],
        q(0, 1),
    );
    assert_pmf_matches_oracle(&analyze(&expression), &oracle);
}

#[test]
fn once_reroll_before_explosion_uses_raw_replacements_bounds_and_keep_drop_count() {
    let faces = vec![0, 1, 2, 2];
    let modifiers = vec![
        PoolModifier::FaceBound(FaceBound::Minimum(1)),
        PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition::equal(1),
        },
        PoolModifier::Explode {
            condition: Some(Condition::equal(0)),
            max_extra_rolls: Some(1),
        },
        PoolModifier::FaceBound(FaceBound::Maximum(1)),
        PoolModifier::KeepHighest(1),
        PoolModifier::CountFailure(Condition::equal(0)),
    ];
    let expression = pool(faces.clone(), 2, modifiers.clone());
    let oracle = enumerate_physical_histories(
        &faces,
        2,
        &modifiers,
        ReplacementOrder::OldSurvivorsThenReplacements,
    );
    // A selected zero is possible only when both initial slots are 0/1,
    // both once-only replacements draw raw 0, and both zero replacements
    // explode to raw 0: (2/4 * 1/4 * 1/4)^2 = 1/1024. In particular, raw 1
    // replacements still match the reroll condition but are not rerolled a
    // second time; raw 0 replacements bypass the earlier minimum bound and
    // trigger the following explosion before the maximum bound is applied.
    assert_oracle_table(&oracle, &[(0, q(1023, 1024)), (1, q(1, 1024))], q(0, 1));
    assert_pmf_matches_oracle(&analyze(&expression), &oracle);
}

#[test]
fn reroll_after_variable_explosion_replacement_survivors_enter_next_stage_snapshot() {
    let faces = vec![1, 2];
    let modifiers = vec![
        PoolModifier::Explode {
            condition: Some(Condition::equal(2)),
            max_extra_rolls: Some(1),
        },
        PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition::equal(1),
        },
        PoolModifier::Explode {
            condition: Some(Condition::equal(1)),
            max_extra_rolls: Some(1),
        },
        PoolModifier::DropLowest(1),
        PoolModifier::CountSuccess(Condition::new(Comparison::GreaterOrEqual, 2)),
    ];
    let expression = pool(faces.clone(), 1, modifiers.clone());
    let oracle = enumerate_physical_histories(
        &faces,
        1,
        &modifiers,
        ReplacementOrder::OldSurvivorsThenReplacements,
    );
    // The full stage-two snapshot includes a reroll replacement. For example,
    // initial 1, replacement 1, then stage-two extra 2 has mass 1/8 and leaves
    // a success after dropping the lowest value. Omitting replacement
    // survivors from the snapshot would lose this contribution.
    assert_oracle_table(
        &oracle,
        &[(0, q(3, 8)), (1, q(9, 16)), (2, q(1, 16))],
        q(0, 1),
    );
    assert_pmf_matches_oracle(&analyze(&expression), &oracle);
}

#[test]
fn old_survivors_and_trigger_order_beat_in_place_checked_prefix_comparator() {
    let maximum = i128::MAX;
    let minimum = i128::MIN;
    let faces = vec![maximum, minimum];
    let modifiers = vec![
        PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition::equal(minimum),
        },
        PoolModifier::Explode {
            condition: Some(Condition::equal(maximum)),
            max_extra_rolls: Some(1),
        },
    ];
    let expression = pool(faces.clone(), 3, modifiers.clone());
    // An initial [MIN, MAX, MIN] path with replacement targets at positions
    // 0 and 2 retains the old MAX survivor first, then appends replacement 0
    // and replacement 1 in that trigger order. The in-place comparator instead
    // leaves those replacements in their original positions; the exhaustive
    // checked-prefix tables quantify the resulting overflow difference.
    let ordered = enumerate_physical_histories(
        &faces,
        3,
        &modifiers,
        ReplacementOrder::OldSurvivorsThenReplacements,
    );
    let in_place =
        enumerate_physical_histories(&faces, 3, &modifiers, ReplacementOrder::InPlaceComparator);
    assert_oracle_table(&ordered, &[(maximum - 2, q(1, 32))], q(31, 32));
    assert_oracle_table(&in_place, &[(maximum - 2, q(9, 128))], q(119, 128));
    assert_ne!(ordered.failure_mass, in_place.failure_mass);
    assert_pmf_matches_oracle(&analyze(&expression), &ordered);
}

#[test]
fn valid_zero_active_reroll_and_explosion_composition_is_a_noop() {
    let zero_faces = vec![1, 2];
    let zero_modifiers = vec![
        PoolModifier::KeepHighest(0),
        PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition::equal(1),
        },
        PoolModifier::Explode {
            condition: Some(Condition::equal(2)),
            max_extra_rolls: Some(1),
        },
    ];
    let zero_expression = pool(zero_faces.clone(), 1, zero_modifiers.clone());
    let zero_oracle = enumerate_physical_histories(
        &zero_faces,
        1,
        &zero_modifiers,
        ReplacementOrder::OldSurvivorsThenReplacements,
    );
    assert_oracle_table(&zero_oracle, &[(0, q(1, 1))], q(0, 1));
    assert_pmf_matches_oracle(&analyze(&zero_expression), &zero_oracle);
}

#[test]
fn unreachable_reroll_and_explosion_triggers_are_exact_noops() {
    let unreachable_faces = vec![1, 2];
    let unreachable_modifiers = vec![
        PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition::equal(99),
        },
        PoolModifier::Explode {
            condition: Some(Condition::equal(98)),
            max_extra_rolls: Some(1),
        },
    ];
    let unreachable_expression = pool(unreachable_faces.clone(), 1, unreachable_modifiers.clone());
    let unreachable_oracle = enumerate_physical_histories(
        &unreachable_faces,
        1,
        &unreachable_modifiers,
        ReplacementOrder::OldSurvivorsThenReplacements,
    );
    assert_oracle_table(&unreachable_oracle, &[(1, q(1, 2)), (2, q(1, 2))], q(0, 1));
    assert_pmf_matches_oracle(&analyze(&unreachable_expression), &unreachable_oracle);
}
