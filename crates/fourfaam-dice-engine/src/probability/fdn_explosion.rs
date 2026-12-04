//! Exact ordered-frontier analysis for one bounded explosion in an FDN pool.
//!
//! Initial roots retain written order. Each complete chain is appended in root
//! order, and explosion samples always use the original physical face slots.
//! Ordered histories are retained through scoring because checked prefix sums
//! can fail depending on creation order.

use alloc::vec::Vec;
use core::{cmp::Ordering, mem};
use num_traits::{One, Zero};

use crate::exact::ExactRational;
use crate::fdn::{Condition, DicePool, FaceBound, NodeId, PoolFaces, PoolModifier};

use super::budget::{bigint_payload_estimate, vector_storage_estimate};
use super::fdn_reroll::{add_bigints, multiply_bigints, weighted_support_memory};
use super::fdn_reroll_ordered::integer_power;
use super::{
    BigInt, ExactProbability, FinitePmf, ProbabilityError, ProbabilityTracker, fallible_sort_by,
    fallible_sort_by_checked, fdn_finite::integer_pool_support_to_scalar,
};

type WeightedFaces = Vec<(i128, BigInt)>;

#[derive(Default)]
struct OrderedState {
    values: Vec<i128>,
    weight: BigInt,
    /// Whether this state's current root chain still needs another sample.
    pending: bool,
}

/// Determine whether the sole bounded explosion is mathematically a no-op.
///
/// This check is intentionally done before building a physical-face table or
/// any powers/frontiers. It covers N=0 and triggers unreachable after bounds
/// preceding the explosion, including very large standard dice.
pub(super) fn is_noop(
    pool: &DicePool,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<bool, ProbabilityError> {
    let (explosion_index, condition, maximum) = sole_explosion(pool, tracker)?;
    if maximum == 0 {
        return Ok(true);
    }
    let trigger = match condition {
        Some(condition) => condition,
        None => Condition::equal(original_max_face(&pool.faces, tracker)?),
    };
    match &pool.faces {
        PoolFaces::Standard { sides } => {
            let (mut minimum, mut maximum) = (1_i128, i128::from(*sides));
            for modifier in &pool.modifiers[..explosion_index] {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                apply_bound_to_endpoints(&mut minimum, &mut maximum, modifier);
            }
            Ok(!condition_reachable_between(minimum, maximum, trigger))
        }
        PoolFaces::Percentile => {
            let (mut minimum, mut maximum) = (1_i128, 100_i128);
            for modifier in &pool.modifiers[..explosion_index] {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                apply_bound_to_endpoints(&mut minimum, &mut maximum, modifier);
            }
            Ok(!condition_reachable_between(minimum, maximum, trigger))
        }
        PoolFaces::Fate => {
            for face in [-1_i128, 0, 1] {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                if trigger.comparison.matches(
                    current_root_value(face, &pool.modifiers[..explosion_index], tracker)?,
                    trigger.value,
                ) {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        PoolFaces::Custom(values) => {
            for face in values {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                if trigger.comparison.matches(
                    current_root_value(*face, &pool.modifiers[..explosion_index], tracker)?,
                    trigger.value,
                ) {
                    return Ok(false);
                }
            }
            Ok(true)
        }
    }
}

/// Analyze a validated pool with exactly one bounded explosion and bounds or a
/// terminal count. Unsupported modifier compositions are rejected by the
/// whole-expression preflight in `fdn_finite` before this function is entered.
pub(super) fn analyze_pool(
    pool: &DicePool,
    _node: NodeId,
    slots_memory: u64,
    retained_pmf_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let external_memory = slots_memory.checked_add(retained_pmf_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "counting retained FDN explosion inputs",
        },
    )?;
    tracker.replace_live_memory_floor(external_memory)?;
    let (explosion_index, condition, maximum) = sole_explosion(pool, tracker)?;
    if maximum == 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "no-op bounded explosion reached the ordered explosion analyzer",
        });
    }
    let trigger = match condition {
        Some(condition) => condition,
        None => Condition::equal(original_max_face(&pool.faces, tracker)?),
    };

    let physical_count = pool
        .faces
        .face_count()
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "converting FDN explosion physical face count",
        })?;
    let physical_count_usize =
        usize::try_from(physical_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting FDN explosion physical face count to usize",
        })?;
    let raw_faces = collect_physical_faces(&pool.faces, physical_count_usize, tracker)?;
    let raw_memory = weighted_support_memory(&raw_faces, raw_faces.capacity(), tracker)?;

    let initial_faces =
        transform_initial_support(&raw_faces, &pool.modifiers[..explosion_index], tracker)?;
    let initial_memory =
        weighted_support_memory(&initial_faces, initial_faces.capacity(), tracker)?;
    tracker.replace_live_memory_floor(external_memory)?;
    tracker.observe_live_memory(raw_memory.checked_add(initial_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN explosion initial and raw face supports",
        },
    )?)?;

    let initial_count =
        usize::try_from(pool.count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting FDN explosion initial pool count",
        })?;
    // Preflight even a single ordered state before a user-sized root loop. The
    // vector is grown incrementally; no pool-count-sized allocation is made.
    tracker.preflight_working_memory(vector_storage_estimate::<i128>(initial_count)?)?;
    let initial_persistent_memory = external_memory
        .checked_add(raw_memory)
        .and_then(|bytes| bytes.checked_add(initial_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "retaining FDN explosion initial product inputs",
        })?;
    let mut states = initial_product(
        &initial_faces,
        pool.count,
        initial_persistent_memory,
        tracker,
    )?;
    drop(initial_faces);
    let mut state_memory = ordered_states_memory(&states, tracker)?;
    tracker.replace_live_memory_floor(external_memory)?;
    tracker.observe_live_memory(raw_memory.checked_add(state_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating initial FDN explosion frontier",
        },
    )?)?;

    for root_index in 0..initial_count {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        for state in &mut states {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let root =
                *state
                    .values
                    .get(root_index)
                    .ok_or(ProbabilityError::AnalysisInvariant {
                        description: "FDN explosion root index is outside the initial pool",
                    })?;
            state.pending = trigger.comparison.matches(root, trigger.value);
        }
        sort_and_aggregate(&mut states, tracker)?;
        tracker.check_distribution_entries(states.len())?;
        state_memory = ordered_states_memory(&states, tracker)?;
        observe_frontiers(raw_memory, state_memory, 0, tracker)?;

        let mut extras_rolled = 0_u64;
        loop {
            let pending_count = states.iter().try_fold(0_usize, |count, state| {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                count.checked_add(usize::from(state.pending)).ok_or(
                    ProbabilityError::ArithmeticOverflow {
                        operation: "counting pending FDN explosion chains",
                    },
                )
            })?;
            if pending_count == 0 {
                break;
            }
            if extras_rolled >= maximum {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "bounded FDN explosion frontier exceeded its extra-roll limit",
                });
            }
            extras_rolled =
                extras_rolled
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "counting FDN bounded explosion rolls",
                    })?;
            states = expand_one_chain_level(
                states,
                pending_count,
                &raw_faces,
                trigger,
                extras_rolled,
                maximum,
                external_memory.checked_add(raw_memory).ok_or(
                    ProbabilityError::ArithmeticOverflow {
                        operation: "retaining FDN explosion expansion inputs",
                    },
                )?,
                tracker,
            )?;
            // The helper returns with external + raw as its floor. Restore the
            // analyzer's external-only floor before observing raw + frontier,
            // so the still-live raw support is counted exactly once.
            tracker.replace_live_memory_floor(external_memory)?;
            state_memory = ordered_states_memory(&states, tracker)?;
            observe_frontiers(raw_memory, state_memory, 0, tracker)?;
        }
    }

    // All chains are complete. Bounds after the explosion apply to every root
    // and extra, but never affect trigger tests or sampled raw extras.
    for modifier in &pool.modifiers[explosion_index + 1..] {
        let PoolModifier::FaceBound(bound) = modifier else {
            if matches!(
                modifier,
                PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_)
            ) {
                continue;
            }
            return Err(ProbabilityError::AnalysisInvariant {
                description: "unsupported modifier reached bounded FDN explosion scoring",
            });
        };
        for state in &mut states {
            for value in &mut state.values {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                *value = apply_face_bound(*value, *bound);
            }
        }
    }
    state_memory = ordered_states_memory(&states, tracker)?;
    observe_frontiers(raw_memory, state_memory, 0, tracker)?;

    let count_condition = pool.modifiers.last().and_then(|modifier| match modifier {
        PoolModifier::CountSuccess(condition) | PoolModifier::CountFailure(condition) => {
            Some(*condition)
        }
        _ => None,
    });
    let rows_memory_floor = external_memory
        .checked_add(raw_memory)
        .and_then(|bytes| bytes.checked_add(state_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "retaining FDN explosion scoring frontier",
        })?;
    tracker.replace_live_memory_floor(rows_memory_floor)?;

    let face_base = BigInt::from(physical_count);
    let mut next_index = 0_usize;
    let mut current_length = None;
    let mut current_denominator = BigInt::one();
    let support = FinitePmf::try_new_generated_with_tracker(
        move |tracker| {
            let Some(state) = states.get(next_index) else {
                return Ok(None);
            };
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            if current_length != Some(state.values.len()) {
                let exponent = u64::try_from(state.values.len()).map_err(|_| {
                    ProbabilityError::ArithmeticOverflow {
                        operation: "converting FDN explosion history length",
                    }
                })?;
                current_denominator = integer_power(&face_base, exponent, tracker)?;
                current_length = Some(state.values.len());
                tracker
                    .observe_live_memory(bigint_payload_estimate(current_denominator.bits())?)?;
            }
            let outcome = if let Some(condition) = count_condition {
                let mut count = 0_u64;
                for value in &state.values {
                    tracker.checkpoint()?;
                    tracker.charge_operations(1)?;
                    if condition.comparison.matches(*value, condition.value) {
                        count =
                            count
                                .checked_add(1)
                                .ok_or(ProbabilityError::ArithmeticOverflow {
                                    operation: "counting FDN explosion terminal matches",
                                })?;
                    }
                }
                Some(i128::from(count))
            } else {
                let mut sum = 0_i128;
                let mut outcome = Some(0_i128);
                for value in &state.values {
                    tracker.checkpoint()?;
                    tracker.charge_operations(1)?;
                    let Some(next) = sum.checked_add(*value) else {
                        outcome = None;
                        break;
                    };
                    sum = next;
                }
                outcome.map(|_| sum)
            };
            let weight_bits = state.weight.bits();
            let denominator_bits = current_denominator.bits();
            tracker.check_bits(weight_bits)?;
            tracker.check_bits(denominator_bits)?;
            tracker.preflight_working_memory(super::budget::rational_storage_estimate(
                weight_bits,
                denominator_bits,
            )?)?;
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let mass = ExactProbability::new_raw(state.weight.clone(), current_denominator.clone());
            next_index = next_index
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "advancing FDN explosion scoring rows",
                })?;
            Ok(Some((outcome, mass)))
        },
        ExactProbability::zero(),
        tracker,
    )?;

    drop(raw_faces);
    tracker.replace_live_memory_floor(external_memory)?;
    integer_pool_support_to_scalar(support, slots_memory, retained_pmf_memory, tracker)
}

fn sole_explosion(
    pool: &DicePool,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(usize, Option<Condition>, u64), ProbabilityError> {
    let mut result = None;
    for (index, modifier) in pool.modifiers.iter().enumerate() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if let PoolModifier::Explode {
            condition,
            max_extra_rolls: Some(maximum),
        } = modifier
        {
            if result.is_some() {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "repeated explosion reached the finite explosion analyzer",
                });
            }
            result = Some((index, *condition, *maximum));
        }
    }
    result.ok_or(ProbabilityError::AnalysisInvariant {
        description: "bounded explosion analyzer received no bounded explosion",
    })
}

fn original_max_face(
    faces: &PoolFaces,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<i128, ProbabilityError> {
    match faces {
        PoolFaces::Standard { sides } => Ok(i128::from(*sides)),
        PoolFaces::Percentile => Ok(100),
        PoolFaces::Fate => Ok(1),
        PoolFaces::Custom(values) => {
            let mut maximum = None;
            for value in values {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                maximum = Some(maximum.map_or(*value, |current: i128| current.max(*value)));
            }
            maximum.ok_or(ProbabilityError::AnalysisInvariant {
                description: "validated custom FDN explosion faces are empty",
            })
        }
    }
}

fn apply_bound_to_endpoints(minimum: &mut i128, maximum: &mut i128, modifier: &PoolModifier) {
    if let PoolModifier::FaceBound(bound) = modifier {
        *minimum = apply_face_bound(*minimum, *bound);
        *maximum = apply_face_bound(*maximum, *bound);
    }
}

fn current_root_value(
    mut value: i128,
    modifiers: &[PoolModifier],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<i128, ProbabilityError> {
    for modifier in modifiers {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if let PoolModifier::FaceBound(bound) = modifier {
            value = apply_face_bound(value, *bound);
        }
    }
    Ok(value)
}

fn condition_reachable_between(minimum: i128, maximum: i128, condition: Condition) -> bool {
    match condition.comparison {
        crate::fdn::Comparison::Equal => condition.value >= minimum && condition.value <= maximum,
        crate::fdn::Comparison::NotEqual => minimum != maximum || minimum != condition.value,
        crate::fdn::Comparison::Greater => maximum > condition.value,
        crate::fdn::Comparison::GreaterOrEqual => maximum >= condition.value,
        crate::fdn::Comparison::Less => minimum < condition.value,
        crate::fdn::Comparison::LessOrEqual => minimum <= condition.value,
    }
}

fn apply_face_bound(value: i128, bound: FaceBound) -> i128 {
    match bound {
        FaceBound::Minimum(minimum) => value.max(minimum),
        FaceBound::Maximum(maximum) => value.min(maximum),
    }
}

fn collect_physical_faces(
    faces: &PoolFaces,
    face_count: usize,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<WeightedFaces, ProbabilityError> {
    tracker.check_intermediate_states(face_count)?;
    let count = u64::try_from(face_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
        operation: "converting FDN explosion physical faces for work accounting",
    })?;
    tracker.charge_operations(count)?;
    let requested = vector_storage_estimate::<(i128, BigInt)>(face_count)?
        .checked_add(bigint_payload_estimate(1)?.checked_mul(count).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating FDN explosion face weights",
            },
        )?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN explosion face support",
        })?;
    tracker.preflight_working_memory(requested)?;
    let mut support = Vec::new();
    support
        .try_reserve_exact(face_count)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "physical FDN explosion faces",
        })?;
    match faces {
        PoolFaces::Standard { sides } => {
            for face in 1..=*sides {
                tracker.checkpoint()?;
                support.push((i128::from(face), BigInt::one()));
            }
        }
        PoolFaces::Percentile => {
            for face in 1_i128..=100_i128 {
                tracker.checkpoint()?;
                support.push((face, BigInt::one()));
            }
        }
        PoolFaces::Fate => {
            for face in [-1_i128, 0, 1] {
                tracker.checkpoint()?;
                support.push((face, BigInt::one()));
            }
        }
        PoolFaces::Custom(values) => {
            for face in values {
                tracker.checkpoint()?;
                support.push((*face, BigInt::one()));
            }
        }
    }
    if support.len() != face_count {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "FDN explosion face iterator disagrees with physical face count",
        });
    }
    let memory = weighted_support_memory(&support, support.capacity(), tracker)?;
    tracker.observe_live_memory(memory)?;
    sort_and_aggregate_faces(&mut support, tracker)?;
    tracker.check_distribution_entries(support.len())?;
    let memory = weighted_support_memory(&support, support.capacity(), tracker)?;
    tracker.observe_live_memory(memory)?;
    Ok(support)
}

fn transform_initial_support(
    raw_faces: &WeightedFaces,
    prefix: &[PoolModifier],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<WeightedFaces, ProbabilityError> {
    tracker.check_intermediate_states(raw_faces.len())?;
    let requested = vector_storage_estimate::<(i128, BigInt)>(raw_faces.len())?
        .checked_add(
            bigint_payload_estimate(1)?
                .checked_mul(u64::try_from(raw_faces.len()).map_err(|_| {
                    ProbabilityError::ArithmeticOverflow {
                        operation: "converting FDN initial explosion support size",
                    }
                })?)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "estimating FDN initial explosion weights",
                })?,
        )
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN initial explosion support",
        })?;
    tracker.preflight_working_memory(requested)?;
    let mut support = Vec::new();
    support
        .try_reserve_exact(raw_faces.len())
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "bounded FDN explosion root faces",
        })?;
    for (value, weight) in raw_faces {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let mut bounded = *value;
        for modifier in prefix {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            if let PoolModifier::FaceBound(bound) = modifier {
                bounded = apply_face_bound(bounded, *bound);
            }
        }
        support.push((bounded, weight.clone()));
    }
    let raw_memory = weighted_support_memory(raw_faces, raw_faces.capacity(), tracker)?;
    let initial_memory = weighted_support_memory(&support, support.capacity(), tracker)?;
    tracker.observe_live_memory(raw_memory.checked_add(initial_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating live FDN explosion face transforms",
        },
    )?)?;
    sort_and_aggregate_faces(&mut support, tracker)?;
    tracker.check_distribution_entries(support.len())?;
    let raw_memory = weighted_support_memory(raw_faces, raw_faces.capacity(), tracker)?;
    let initial_memory = weighted_support_memory(&support, support.capacity(), tracker)?;
    tracker.observe_live_memory(raw_memory.checked_add(initial_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating transformed FDN explosion face supports",
        },
    )?)?;
    Ok(support)
}

fn initial_product(
    support: &[(i128, BigInt)],
    count: u64,
    persistent_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<OrderedState>, ProbabilityError> {
    let mut states = Vec::new();
    states
        .try_reserve_exact(1)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "initial ordered FDN explosion frontier",
        })?;
    states.push(OrderedState {
        values: Vec::new(),
        weight: BigInt::one(),
        pending: false,
    });
    tracker.replace_live_memory_floor(persistent_memory)?;
    let initial_memory = ordered_states_memory(&states, tracker)?;
    tracker.observe_live_memory(initial_memory)?;
    for _ in 0..count {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let state_count = states.len().checked_mul(support.len()).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "counting initial FDN explosion histories",
            },
        )?;
        tracker.check_intermediate_states(state_count)?;
        let mut max_weight_bits = 0_u64;
        for state in &states {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            max_weight_bits = max_weight_bits.max(state.weight.bits());
        }
        let support_weight_bits = max_face_weight_bits(support, tracker)?;
        let candidate_weight_bits = max_weight_bits.checked_add(support_weight_bits).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "preflighting initial FDN explosion weights",
            },
        )?;
        tracker.check_bits(candidate_weight_bits)?;
        let source_length = states.first().map_or(0, |state| state.values.len());
        let total_value_slots = state_count
            .checked_mul(source_length.checked_add(1).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "sizing initial FDN explosion values",
                },
            )?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating initial FDN explosion value storage",
            })?;
        let candidate_memory =
            candidate_storage(state_count, total_value_slots, candidate_weight_bits)?;
        tracker.preflight_working_memory(candidate_memory)?;
        let mut candidates = Vec::new();
        candidates.try_reserve_exact(state_count).map_err(|_| {
            ProbabilityError::AllocationFailed {
                collection: "initial FDN explosion history candidates",
            }
        })?;
        for state in &states {
            for (face, face_weight) in support {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                let next_length = state.values.len().checked_add(1).ok_or(
                    ProbabilityError::ArithmeticOverflow {
                        operation: "growing initial FDN explosion values",
                    },
                )?;
                tracker.charge_operations(u64::try_from(state.values.len()).map_err(|_| {
                    ProbabilityError::ArithmeticOverflow {
                        operation: "metering initial FDN explosion value copies",
                    }
                })?)?;
                let mut values = Vec::new();
                values.try_reserve_exact(next_length).map_err(|_| {
                    ProbabilityError::AllocationFailed {
                        collection: "initial ordered FDN explosion values",
                    }
                })?;
                values.extend_from_slice(&state.values);
                values.push(*face);
                candidates.push(OrderedState {
                    values,
                    weight: multiply_bigints(&state.weight, face_weight, tracker)?,
                    pending: false,
                });
            }
        }
        let before_memory = ordered_states_memory(&states, tracker)?;
        let candidate_actual = ordered_states_memory(&candidates, tracker)?;
        tracker.observe_live_memory(before_memory.checked_add(candidate_actual).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating overlapping initial FDN explosion frontiers",
            },
        )?)?;
        sort_and_aggregate(&mut candidates, tracker)?;
        tracker.check_distribution_entries(candidates.len())?;
        drop(states);
        states = candidates;
        let retained = ordered_states_memory(&states, tracker)?;
        tracker.replace_live_memory_floor(persistent_memory)?;
        tracker.observe_live_memory(retained)?;
    }
    Ok(states)
}

#[allow(clippy::too_many_arguments)]
fn expand_one_chain_level(
    states: Vec<OrderedState>,
    pending_count: usize,
    raw_faces: &[(i128, BigInt)],
    trigger: Condition,
    extras_rolled: u64,
    maximum: u64,
    persistent_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<OrderedState>, ProbabilityError> {
    let completed_count =
        states
            .len()
            .checked_sub(pending_count)
            .ok_or(ProbabilityError::AnalysisInvariant {
                description: "pending FDN explosion count exceeds frontier size",
            })?;
    let branch_count =
        pending_count
            .checked_mul(raw_faces.len())
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting bounded FDN explosion candidates",
            })?;
    let candidate_count =
        completed_count
            .checked_add(branch_count)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting completed FDN explosion candidates",
            })?;
    tracker.check_intermediate_states(candidate_count)?;

    let mut maximum_weight_bits = 0_u64;
    for state in &states {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        maximum_weight_bits = maximum_weight_bits.max(state.weight.bits());
    }
    let maximum_face_weight_bits = max_face_weight_bits(raw_faces, tracker)?;
    let candidate_weight_bits = maximum_weight_bits
        .checked_add(maximum_face_weight_bits)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "preflighting bounded FDN explosion weights",
        })?;
    tracker.check_bits(candidate_weight_bits)?;

    let old_memory = ordered_states_memory(&states, tracker)?;
    let old_outer_memory = vector_storage_estimate::<OrderedState>(states.capacity())?;
    let initial_live_memory = persistent_memory
        .checked_add(old_memory)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "retaining bounded FDN explosion input frontier",
        })?;
    tracker.replace_live_memory_floor(initial_live_memory)?;

    // Preflight the candidate row buffer while raw support and the entire old
    // frontier are still live. Candidate value vectors and weights are then
    // charged incrementally, before their allocations/multiplications, so the
    // live estimate follows moved states rather than counting a second copy.
    let requested_rows_memory = vector_storage_estimate::<OrderedState>(candidate_count)?;
    tracker.preflight_working_memory(requested_rows_memory)?;
    let mut candidates = Vec::new();
    candidates.try_reserve_exact(candidate_count).map_err(|_| {
        ProbabilityError::AllocationFailed {
            collection: "bounded FDN explosion candidates",
        }
    })?;
    let actual_rows_memory = vector_storage_estimate::<OrderedState>(candidates.capacity())?;
    let mut live_memory = initial_live_memory
        .checked_add(actual_rows_memory)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "accounting bounded FDN explosion candidate rows",
        })?;
    tracker.replace_live_memory_floor(live_memory)?;

    for state in states {
        tracker.checkpoint()?;
        if !state.pending {
            // Its values and weight are moved, not cloned. Their payload stays
            // in the live estimate and changes ownership from old to candidate.
            candidates.push(state);
            continue;
        }
        let state_payload_memory = vector_storage_estimate::<i128>(state.values.capacity())?
            .checked_add(bigint_payload_estimate(state.weight.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "retaining a bounded FDN explosion source state",
            })?;
        for (face, face_weight) in raw_faces {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let next_length =
                state
                    .values
                    .len()
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "growing bounded FDN explosion values",
                    })?;
            tracker.charge_operations(u64::try_from(state.values.len()).map_err(|_| {
                ProbabilityError::ArithmeticOverflow {
                    operation: "metering bounded FDN explosion value copies",
                }
            })?)?;
            let requested_value_memory = vector_storage_estimate::<i128>(next_length)?;
            tracker.preflight_working_memory(requested_value_memory)?;
            let mut values = Vec::new();
            values.try_reserve_exact(next_length).map_err(|_| {
                ProbabilityError::AllocationFailed {
                    collection: "ordered bounded FDN explosion values",
                }
            })?;
            let actual_value_memory = vector_storage_estimate::<i128>(values.capacity())?;
            live_memory = live_memory
                .checked_add(actual_value_memory)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "accounting bounded FDN explosion values",
                })?;
            tracker.replace_live_memory_floor(live_memory)?;
            values.extend_from_slice(&state.values);
            values.push(*face);
            let weight = multiply_bigints(&state.weight, face_weight, tracker)?;
            let weight_memory = bigint_payload_estimate(weight.bits())?;
            live_memory = live_memory
                .checked_add(weight_memory)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "accounting bounded FDN explosion weights",
                })?;
            tracker.replace_live_memory_floor(live_memory)?;
            let pending =
                extras_rolled < maximum && trigger.comparison.matches(*face, trigger.value);
            candidates.push(OrderedState {
                values,
                weight,
                pending,
            });
        }
        drop(state);
        live_memory = live_memory.checked_sub(state_payload_memory).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "releasing bounded FDN explosion source state",
            },
        )?;
        tracker.replace_live_memory_floor(live_memory)?;
    }
    if candidates.len() != candidate_count {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "bounded FDN explosion emitted an unexpected candidate count",
        });
    }

    // The consuming iterator has now dropped the old outer frontier buffer.
    // Release that capacity before the candidate-only sort scratch preflight.
    live_memory = live_memory.checked_sub(old_outer_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "releasing consumed bounded FDN explosion frontier",
        },
    )?;
    tracker.replace_live_memory_floor(live_memory)?;
    let candidate_actual = ordered_states_memory(&candidates, tracker)?;
    let expected_live_memory = persistent_memory
        .checked_add(candidate_actual)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "checking bounded FDN explosion candidate memory",
        })?;
    if live_memory != expected_live_memory {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "bounded FDN explosion live-memory ownership did not reconcile",
        });
    }
    tracker.replace_live_memory_floor(persistent_memory)?;
    tracker.observe_live_memory(candidate_actual)?;
    sort_and_aggregate(&mut candidates, tracker)?;
    tracker.check_distribution_entries(candidates.len())?;
    let retained = ordered_states_memory(&candidates, tracker)?;
    tracker.replace_live_memory_floor(persistent_memory)?;
    tracker.observe_live_memory(retained)?;
    Ok(candidates)
}

fn sort_and_aggregate_faces(
    support: &mut WeightedFaces,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let maximum_weight_bits = max_face_weight_bits(support, tracker)?;
    let aggregation_scratch = aggregate_weight_scratch_memory(support.len(), maximum_weight_bits)?;
    tracker.preflight_working_memory(aggregation_scratch)?;
    fallible_sort_by(support, |left, right| left.0.cmp(&right.0), tracker)?;
    let mut read = 0;
    let mut write = 0;
    while read < support.len() {
        tracker.checkpoint()?;
        let value = support[read].0;
        let mut weight = mem::take(&mut support[read].1);
        read += 1;
        while read < support.len() && support[read].0 == value {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            weight = add_bigints(&weight, &mem::take(&mut support[read].1), tracker)?;
            read += 1;
        }
        support[write] = (value, weight);
        write += 1;
    }
    support.truncate(write);
    Ok(())
}

fn sort_and_aggregate(
    states: &mut Vec<OrderedState>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let mut maximum_weight_bits = 0_u64;
    for state in states.iter() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        maximum_weight_bits = maximum_weight_bits.max(state.weight.bits());
    }
    let aggregation_scratch = aggregate_weight_scratch_memory(states.len(), maximum_weight_bits)?;
    tracker.preflight_working_memory(aggregation_scratch)?;
    fallible_sort_by_checked(states, compare_states, tracker)?;
    let mut read = 0;
    let mut write = 0;
    while read < states.len() {
        tracker.checkpoint()?;
        let mut current = mem::take(&mut states[read]);
        read += 1;
        while read < states.len() {
            tracker.checkpoint()?;
            if compare_states(&current, &states[read], tracker)? != Ordering::Equal {
                break;
            }
            let next = mem::take(&mut states[read]);
            current.weight = add_bigints(&current.weight, &next.weight, tracker)?;
            read += 1;
        }
        states[write] = current;
        write += 1;
    }
    states.truncate(write);
    Ok(())
}

fn compare_states(
    left: &OrderedState,
    right: &OrderedState,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Ordering, ProbabilityError> {
    let status_order = left.pending.cmp(&right.pending);
    if status_order != Ordering::Equal {
        return Ok(status_order);
    }
    let length_order = left.values.len().cmp(&right.values.len());
    if length_order != Ordering::Equal {
        return Ok(length_order);
    }
    for (left_value, right_value) in left.values.iter().zip(&right.values) {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let order = left_value.cmp(right_value);
        if order != Ordering::Equal {
            return Ok(order);
        }
    }
    Ok(Ordering::Equal)
}

fn aggregate_weight_scratch_memory(
    candidate_count: usize,
    maximum_weight_bits: u64,
) -> Result<u64, ProbabilityError> {
    if candidate_count <= 1 {
        return Ok(0);
    }
    let count_minus_one =
        u64::try_from(candidate_count - 1).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting FDN explosion aggregation candidate count",
        })?;
    let additional_bits = u64::from(u64::BITS - count_minus_one.leading_zeros());
    let aggregate_bits = maximum_weight_bits.checked_add(additional_bits).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "preflighting FDN explosion aggregate weight width",
        },
    )?;
    bigint_payload_estimate(aggregate_bits)
}

fn candidate_storage(
    state_count: usize,
    value_slots: usize,
    weight_bits: u64,
) -> Result<u64, ProbabilityError> {
    let rows = vector_storage_estimate::<OrderedState>(state_count)?;
    let values = vector_storage_estimate::<i128>(value_slots)?;
    let weight = bigint_payload_estimate(weight_bits)?
        .checked_mul(u64::try_from(state_count).map_err(|_| {
            ProbabilityError::ArithmeticOverflow {
                operation: "converting FDN explosion candidate count",
            }
        })?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN explosion candidate weights",
        })?;
    rows.checked_add(values)
        .and_then(|bytes| bytes.checked_add(weight))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN explosion candidate storage",
        })
}

fn max_face_weight_bits(
    faces: &[(i128, BigInt)],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<u64, ProbabilityError> {
    let mut bits = 0_u64;
    for (_, weight) in faces {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        bits = bits.max(weight.bits());
    }
    Ok(bits)
}

fn ordered_states_memory(
    states: &Vec<OrderedState>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<u64, ProbabilityError> {
    let mut bytes = vector_storage_estimate::<OrderedState>(states.capacity())?;
    for state in states {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        bytes = bytes
            .checked_add(vector_storage_estimate::<i128>(state.values.capacity())?)
            .and_then(|value| value.checked_add(bigint_payload_estimate(state.weight.bits()).ok()?))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN explosion frontier",
            })?;
    }
    Ok(bytes)
}

fn observe_frontiers(
    raw_memory: u64,
    state_memory: u64,
    scratch_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let memory = raw_memory
        .checked_add(state_memory)
        .and_then(|bytes| bytes.checked_add(scratch_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating live FDN explosion frontiers",
        })?;
    tracker.observe_live_memory(memory)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::fdn::Comparison;
    use crate::probability::{
        ProbabilityControl, ProbabilityLimits, ProbabilityResource,
    };

    const RAW_MEMORY: u64 = 100;

    fn pending_state() -> Vec<OrderedState> {
        vec![OrderedState {
            values: vec![0; 100],
            weight: BigInt::from(1_u8),
            pending: true,
        }]
    }

    fn expansion_threshold() -> u64 {
        let mut tracker = ProbabilityTracker::new(
            ProbabilityLimits::unlimited(),
            ProbabilityControl::new(),
        )
        .unwrap();
        let states = pending_state();
        let old_memory = ordered_states_memory(&states, &mut tracker).unwrap();
        let candidate_rows = vector_storage_estimate::<OrderedState>(2).unwrap();
        let candidate_values = vector_storage_estimate::<i128>(202).unwrap();
        let first_candidate_weight = bigint_payload_estimate(1).unwrap();
        let second_multiply_scratch = bigint_payload_estimate(2).unwrap() * 3;
        RAW_MEMORY
            .checked_add(old_memory)
            .and_then(|bytes| bytes.checked_add(candidate_rows))
            .and_then(|bytes| bytes.checked_add(candidate_values))
            .and_then(|bytes| bytes.checked_add(first_candidate_weight))
            .and_then(|bytes| bytes.checked_add(second_multiply_scratch))
            .unwrap()
    }

    fn expand_at_limit(
        max_memory: u64,
    ) -> Result<Vec<OrderedState>, ProbabilityError> {
        let mut tracker = ProbabilityTracker::new(
            ProbabilityLimits {
                max_estimated_memory_bytes: Some(max_memory),
                ..ProbabilityLimits::default()
            },
            ProbabilityControl::new(),
        )?;
        let states = pending_state();
        let old_memory = ordered_states_memory(&states, &mut tracker)?;
        tracker.observe_live_memory(
            RAW_MEMORY
                .checked_add(old_memory)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "preparing explosion memory regression",
                })?,
        )?;
        let raw_faces = [
            (1, BigInt::from(1_u8)),
            (2, BigInt::from(1_u8)),
        ];
        expand_one_chain_level(
            states,
            1,
            &raw_faces,
            Condition::new(Comparison::Equal, 2),
            1,
            1,
            RAW_MEMORY,
            &mut tracker,
        )
    }

    #[test]
    fn candidate_values_and_weights_are_live_during_multiplication() {
        let threshold = expansion_threshold();
        let below = threshold.checked_sub(1).unwrap();
        match expand_at_limit(below) {
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit,
                attempted,
            }) if limit == below && attempted == threshold => {}
            Ok(states) => panic!(
                "expected memory cap {below} to reject at {threshold}, but accepted {} states",
                states.len()
            ),
            Err(error) => panic!(
                "expected memory cap {below} to reject at {threshold}, got {error:?}"
            ),
        }

        let expanded = expand_at_limit(threshold).unwrap();
        assert_eq!(expanded.len(), 2);
        let mut first_values = vec![0; 100];
        first_values.push(1);
        let mut second_values = vec![0; 100];
        second_values.push(2);
        assert_eq!(expanded[0].values, first_values);
        assert_eq!(expanded[1].values, second_values);
        assert_eq!(expanded[0].weight, BigInt::from(1_u8));
        assert_eq!(expanded[1].weight, BigInt::from(1_u8));
    }
}
