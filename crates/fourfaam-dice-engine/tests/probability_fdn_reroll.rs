#![cfg(all(feature = "probability", feature = "expressions"))]

use std::{collections::BTreeMap, ops::ControlFlow};

use fourfaam_dice_engine::BigInt;
use fourfaam_dice_engine::exact::{ExactRational, RoundingConfig};
use fourfaam_dice_engine::fdn::{
    Comparison, Condition, Expression, ExpressionBuilder, ExpressionLimits, FaceBound, FdnError,
    NonTerminatingModifier, PoolFaces, PoolModifier, RerollMode,
};
use fourfaam_dice_engine::probability::{
    ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError, ProbabilityLimits,
    ProbabilityProgress, ProbabilityResource, finite_expression,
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

#[derive(Clone, Copy)]
enum BruteRerollOrder {
    CreationId,
    RetainPositions,
}

struct BruteForceSumPmf {
    successful_weights: BTreeMap<i128, u64>,
    failure_weight: u64,
    denominator: u64,
}

struct BruteForceSumEnumerator<'a> {
    faces: &'a [i128],
    trigger: i128,
    order: BruteRerollOrder,
    face_count: u64,
    successful_weights: BTreeMap<i128, u64>,
    failure_weight: u64,
}

impl BruteForceSumEnumerator<'_> {
    fn enumerate_initial_faces(&mut self, initial: &mut [i128], index: usize) {
        if index < initial.len() {
            for &face in self.faces {
                initial[index] = face;
                self.enumerate_initial_faces(initial, index + 1);
            }
            return;
        }

        let trigger_slots = initial
            .iter()
            .enumerate()
            .filter_map(|(slot, &value)| (value == self.trigger).then_some(slot))
            .collect::<Vec<_>>();
        let weight_exponent = u32::try_from(initial.len() - trigger_slots.len()).unwrap();
        let path_weight = self.face_count.pow(weight_exponent);
        let mut replacement_values = vec![0_i128; trigger_slots.len()];
        self.enumerate_replacements(
            initial,
            &trigger_slots,
            &mut replacement_values,
            0,
            path_weight,
        );
    }

    fn enumerate_replacements(
        &mut self,
        initial: &[i128],
        trigger_slots: &[usize],
        replacement_values: &mut [i128],
        replacement_index: usize,
        path_weight: u64,
    ) {
        if replacement_index < replacement_values.len() {
            for &face in self.faces {
                replacement_values[replacement_index] = face;
                self.enumerate_replacements(
                    initial,
                    trigger_slots,
                    replacement_values,
                    replacement_index + 1,
                    path_weight,
                );
            }
            return;
        }

        let active = match self.order {
            BruteRerollOrder::CreationId => initial
                .iter()
                .copied()
                .filter(|value| *value != self.trigger)
                .chain(replacement_values.iter().copied())
                .collect::<Vec<_>>(),
            BruteRerollOrder::RetainPositions => {
                let mut values = initial.to_vec();
                for (&slot, replacement) in trigger_slots.iter().zip(replacement_values) {
                    values[slot] = *replacement;
                }
                values
            }
        };

        let mut sum = 0_i128;
        for value in active {
            let Some(next_sum) = sum.checked_add(value) else {
                self.failure_weight += path_weight;
                return;
            };
            sum = next_sum;
        }
        *self.successful_weights.entry(sum).or_default() += path_weight;
    }
}

/// Exhaustively enumerate each physical initial face and replacement face.
/// The common denominator is `face_count^(2 * dice_count)`; each path with k
/// triggers receives weight `face_count^(dice_count - k)`. This deliberately
/// models individual paths rather than using the production support reducer.
fn brute_force_once_reroll_sums(
    faces: &[i128],
    dice_count: usize,
    trigger: i128,
    order: BruteRerollOrder,
) -> BruteForceSumPmf {
    assert!(!faces.is_empty());
    let face_count = u64::try_from(faces.len()).unwrap();
    let exponent = u32::try_from(dice_count.checked_mul(2).unwrap()).unwrap();
    let denominator = face_count.pow(exponent);
    let mut enumerator = BruteForceSumEnumerator {
        faces,
        trigger,
        order,
        face_count,
        successful_weights: BTreeMap::new(),
        failure_weight: 0,
    };
    enumerator.enumerate_initial_faces(&mut vec![0_i128; dice_count], 0);

    let BruteForceSumEnumerator {
        successful_weights,
        failure_weight,
        ..
    } = enumerator;
    assert_eq!(
        successful_weights.values().copied().sum::<u64>() + failure_weight,
        denominator
    );
    BruteForceSumPmf {
        successful_weights,
        failure_weight,
        denominator,
    }
}

fn assert_matches_brute_force(pmf: &FinitePmf<ExactRational>, oracle: &BruteForceSumPmf) {
    assert_eq!(pmf.rows().count(), oracle.successful_weights.len());
    for (&sum, &weight) in &oracle.successful_weights {
        assert_eq!(
            pmf.mass_of(&ExactRational::from_integer(sum)),
            Some(&q(weight, oracle.denominator))
        );
    }
    assert_eq!(
        pmf.failure_mass(),
        &q(oracle.failure_weight, oracle.denominator)
    );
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
fn mixed_sign_wide_reroll_sum_matches_creation_id_brute_force_oracle() {
    let faces = [i128::MAX, i128::MIN];
    let trigger = i128::MIN;
    let ordered = brute_force_once_reroll_sums(&faces, 3, trigger, BruteRerollOrder::CreationId);
    // Runtime rerolls retain untouched original IDs first, then append each
    // replacement in trigger order. Exhaustive physical-slot enumeration gives
    // 8 successful paths and 56 checked-prefix failures out of 64.
    assert_eq!(ordered.denominator, 64);
    assert_eq!(
        ordered.successful_weights,
        BTreeMap::from([(i128::MAX - 1, 8)])
    );
    assert_eq!(ordered.failure_weight, 56);

    let retained =
        brute_force_once_reroll_sums(&faces, 3, trigger, BruteRerollOrder::RetainPositions);
    // Retaining positions is also the tempting IID-per-slot reduction here:
    // each final slot is MAX with probability 3/4 and MIN with probability
    // 1/4. It has a different prefix failure mass (46/64 = 23/32).
    assert_eq!(retained.denominator, 64);
    assert_eq!(
        retained.successful_weights,
        BTreeMap::from([(i128::MAX - 1, 18)])
    );
    assert_eq!(retained.failure_weight, 46);

    let expression = pool(
        3,
        PoolFaces::Custom(faces.to_vec()),
        vec![PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition::equal(trigger),
        }],
    );
    let pmf = analyze(&expression);
    let only_success = ExactRational::from_integer(i128::MAX - 1);
    assert_eq!(pmf.rows().count(), 1);
    assert_eq!(pmf.mass_of(&only_success), Some(&q(1, 8)));
    assert_eq!(pmf.failure_mass(), &q(7, 8));
}

#[test]
fn ordered_reroll_sum_exhaustion_is_a_structured_probability_budget_error() {
    let faces = [i128::MAX, i128::MIN, 0];
    let oracle = brute_force_once_reroll_sums(&faces, 3, i128::MIN, BruteRerollOrder::CreationId);
    assert_eq!(oracle.successful_weights.len(), 5);
    let expression = pool(
        3,
        PoolFaces::Custom(faces.to_vec()),
        vec![PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition::equal(i128::MIN),
        }],
    );
    let pmf = analyze(&expression);
    assert_matches_brute_force(&pmf, &oracle);

    // The raw and transformed face supports each contain three values. A cap
    // of three therefore passes those inputs but exhausts when the ordered
    // checked-sum distribution grows beyond them. Match the stable resource /
    // limit relationship, not an implementation-specific attempted count.
    assert!(matches!(
        finite_expression(
            &expression,
            ExpressionLimits::default(),
            RoundingConfig::default(),
            ProbabilityLimits {
                max_distribution_entries: Some(3),
                ..ProbabilityLimits::default()
            },
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::DistributionEntries,
            limit: 3,
            attempted,
        }) if attempted > 3
    ));
}

#[test]
fn ordered_reroll_final_pmf_memory_cap_includes_live_frontier() {
    const FACE_COUNT: usize = 128;
    const POOL_COUNT: usize = 2;

    let mut faces = (-63_i128..=62).collect::<Vec<_>>();
    faces.extend([i128::MIN, i128::MAX]);
    assert_eq!(faces.len(), FACE_COUNT);
    let expression = pool(
        u64::try_from(POOL_COUNT).unwrap(),
        PoolFaces::Custom(faces.clone()),
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(i128::MIN + 1)),
            PoolModifier::Reroll {
                mode: RerollMode::Recursive,
                condition: Condition::equal(i128::MIN),
            },
        ],
    );

    // The bound makes the recursive MIN trigger unreachable, but the mixed
    // sign support still requires ordered-prefix analysis. There are 128^2
    // ordered frontier rows; the output PMF builder also retains its raw rows.
    // Derive a cap from target layouts: it is above the standalone raw-PMF and
    // ordered-frontier estimates, but below their simultaneous storage estimate.
    let state_count = FACE_COUNT.checked_mul(FACE_COUNT).unwrap();
    let denominator_bits = usize::BITS - state_count.leading_zeros();
    let rational_storage = u64::try_from(core::mem::size_of::<ExactProbability>())
        .unwrap()
        .checked_add(2) // payload for the unit numerator
        .and_then(|bytes| {
            bytes.checked_add(
                u64::from(denominator_bits.div_ceil(8))
                    .checked_mul(2)
                    .unwrap(),
            )
        })
        .unwrap();
    let raw_pmf_row =
        u64::try_from(core::mem::size_of::<(Option<i128>, ExactProbability)>()).unwrap();
    let frontier_row = u64::try_from(core::mem::size_of::<(Vec<i128>, BigInt)>())
        .unwrap()
        .checked_add(
            u64::try_from(
                POOL_COUNT
                    .checked_mul(core::mem::size_of::<i128>())
                    .unwrap(),
            )
            .unwrap(),
        )
        .and_then(|bytes| bytes.checked_add(2)) // one-bit state weight payload
        .unwrap();
    let cap_per_state = raw_pmf_row
        .checked_add(rational_storage)
        .and_then(|bytes| bytes.checked_add(frontier_row / 2))
        .unwrap();
    let memory_cap = u64::try_from(state_count)
        .unwrap()
        .checked_mul(cap_per_state)
        .unwrap();
    // Keep both the exact and capped runs within the same deterministic work envelope.
    let work_limits = ProbabilityLimits {
        max_intermediate_states: Some(20_000),
        max_elementary_operations: Some(10_000_000),
        ..ProbabilityLimits::default()
    };

    let exact = analyze_with_limits(
        &expression,
        ProbabilityLimits {
            max_estimated_memory_bytes: None,
            ..work_limits
        },
    )
    .unwrap();
    let mut expected = BTreeMap::<i128, u64>::new();
    let mut failure_weight = 0_u64;
    for &left in &faces {
        let left = left.max(i128::MIN + 1);
        for &right in &faces {
            let right = right.max(i128::MIN + 1);
            if let Some(sum) = left.checked_add(right) {
                *expected.entry(sum).or_default() += 1;
            } else {
                failure_weight += 1;
            }
        }
    }
    let denominator = u64::try_from(state_count).unwrap();
    assert_eq!(exact.rows().count(), expected.len());
    for (sum, weight) in expected {
        assert_eq!(
            exact.mass_of(&ExactRational::from_integer(sum)),
            Some(&q(weight, denominator))
        );
    }
    assert_eq!(exact.failure_mass(), &q(failure_weight, denominator));

    let capped = analyze_with_limits(
        &expression,
        ProbabilityLimits {
            max_estimated_memory_bytes: Some(memory_cap),
            ..work_limits
        },
    );
    assert!(
        matches!(
            &capped,
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit,
                attempted,
            }) if *limit == memory_cap && *attempted > memory_cap
        ),
        "memory cap {memory_cap} should reject overlapping ordered storage; observed result: {}",
        match &capped {
            Ok(pmf) => format!(
                "success with peak {} bytes",
                pmf.usage().peak_estimated_memory_bytes
            ),
            Err(error) => format!("{error:?}"),
        }
    );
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
    let mut cancel_after_progress = |_progress: ProbabilityProgress| {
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
