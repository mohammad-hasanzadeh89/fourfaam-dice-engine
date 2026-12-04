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
use super::fdn_reroll::{add_bigints, multiply_bigints};
use super::fdn_reroll_ordered::integer_power;
use super::memory::{MemoryOwner, MemorySlot};
use super::{
    BigInt, ExactProbability, FinitePmf, ProbabilityError, ProbabilityTracker, fallible_sort_by,
    fallible_sort_by_checked, fdn_finite::integer_pool_support_to_scalar,
};

pub(super) type WeightedFaces = Vec<(i128, BigInt)>;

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
    let mut owner = MemoryOwner::new();
    owner.replace(MemorySlot::External, external_memory, tracker)?;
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
    let raw_faces = collect_physical_faces(&pool.faces, physical_count_usize, &mut owner, tracker)?;

    let initial_faces = transform_initial_support(
        &raw_faces,
        &pool.modifiers[..explosion_index],
        &mut owner,
        tracker,
    )?;

    let initial_count =
        usize::try_from(pool.count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting FDN explosion initial pool count",
        })?;
    let mut states = initial_product(&initial_faces, pool.count, &mut owner, tracker)?;
    drop(initial_faces);
    owner.replace(MemorySlot::InitialFaceRows, 0, tracker)?;
    owner.replace(MemorySlot::InitialFacePayload, 0, tracker)?;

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
        sort_and_aggregate(
            &mut states,
            MemorySlot::FrontierPayload,
            &mut owner,
            tracker,
        )?;
        tracker.check_distribution_entries(states.len())?;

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
                &mut owner,
                tracker,
            )?;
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
    let _frontier_live_bytes = owner
        .get(MemorySlot::FrontierRows)
        .checked_add(owner.get(MemorySlot::FrontierPayload))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating bounded FDN scoring frontier",
        })?;

    let count_condition = pool.modifiers.last().and_then(|modifier| match modifier {
        PoolModifier::CountSuccess(condition) | PoolModifier::CountFailure(condition) => {
            Some(*condition)
        }
        _ => None,
    });
    let face_base_bits = u64::from(u64::BITS - physical_count.leading_zeros());
    let face_base_memory = bigint_payload_estimate(face_base_bits)?;
    let denominator_memory = bigint_payload_estimate(1)?;
    let producer_memory = face_base_memory.checked_add(denominator_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "preflighting FDN explosion score producer values",
        },
    )?;
    owner.preflight(producer_memory, tracker)?;
    let face_base = BigInt::from(physical_count);
    let mut current_denominator = BigInt::one();
    owner.replace(MemorySlot::ProducerCapture, producer_memory, tracker)?;
    let mut next_index = 0_usize;
    let mut current_length = None;
    let support = FinitePmf::try_new_generated_accounted_with_tracker(
        move |tracker, owner| {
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
                let upper_denominator_bits = if exponent == 0 {
                    1
                } else {
                    face_base.bits().checked_mul(exponent).ok_or(
                        ProbabilityError::ArithmeticOverflow {
                            operation: "preflighting FDN explosion denominator width",
                        },
                    )?
                };
                owner.preflight(bigint_payload_estimate(upper_denominator_bits)?, tracker)?;
                let next_denominator = integer_power(&face_base, exponent, tracker)?;
                let next_producer_memory = face_base_memory
                    .checked_add(bigint_payload_estimate(next_denominator.bits())?)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "updating FDN explosion producer captures",
                    })?;
                current_denominator = next_denominator;
                owner.replace(MemorySlot::ProducerCapture, next_producer_memory, tracker)?;
                current_length = Some(state.values.len());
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
            let row_memory =
                super::budget::rational_storage_estimate(weight_bits, denominator_bits)?;
            owner.preflight(row_memory, tracker)?;
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let mass = ExactProbability::new_raw(state.weight.clone(), current_denominator.clone());
            owner.replace(MemorySlot::ProducerRow, row_memory, tracker)?;
            next_index = next_index
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "advancing FDN explosion scoring rows",
                })?;
            Ok(Some((outcome, mass)))
        },
        ExactProbability::zero(),
        tracker,
        &mut owner,
    )?;

    let source_memory = owner.get(MemorySlot::PmfResult);
    drop(raw_faces);
    owner.replace(MemorySlot::RawFaceRows, 0, tracker)?;
    owner.replace(MemorySlot::RawFacePayload, 0, tracker)?;
    owner.replace(MemorySlot::FrontierRows, 0, tracker)?;
    owner.replace(MemorySlot::FrontierPayload, 0, tracker)?;
    owner.replace(MemorySlot::ProducerCapture, 0, tracker)?;
    if owner.get(MemorySlot::ProducerRow) != 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "FDN explosion producer row charge survived PMF handoff",
        });
    }
    let expected_live =
        external_memory
            .checked_add(source_memory)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "handing off bounded FDN explosion source PMF",
            })?;
    if owner.total() != expected_live {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "bounded FDN explosion memory owner did not reconcile at handoff",
        });
    }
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

pub(super) fn original_max_face(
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

pub(super) fn apply_face_bound(value: i128, bound: FaceBound) -> i128 {
    match bound {
        FaceBound::Minimum(minimum) => value.max(minimum),
        FaceBound::Maximum(maximum) => value.min(maximum),
    }
}

pub(super) fn collect_physical_faces(
    faces: &PoolFaces,
    face_count: usize,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<WeightedFaces, ProbabilityError> {
    tracker.check_intermediate_states(face_count)?;
    let count = u64::try_from(face_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
        operation: "converting FDN explosion physical faces for work accounting",
    })?;
    tracker.charge_operations(count)?;
    let requested_rows = vector_storage_estimate::<(i128, BigInt)>(face_count)?;
    let requested_payload = bigint_payload_estimate(1)?.checked_mul(count).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN explosion face weights",
        },
    )?;
    owner.preflight(
        requested_rows.checked_add(requested_payload).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating FDN explosion face support",
            },
        )?,
        tracker,
    )?;
    let mut support = Vec::new();
    owner.reserve_vec(
        MemorySlot::RawFaceRows,
        &mut support,
        face_count,
        "physical FDN explosion faces",
        tracker,
    )?;
    let face_weight_memory = bigint_payload_estimate(1)?;
    let mut push_face = |face, tracker: &mut ProbabilityTracker<'_>| {
        tracker.checkpoint()?;
        owner.preflight(face_weight_memory, tracker)?;
        let weight = BigInt::one();
        owner.add(MemorySlot::RawFacePayload, face_weight_memory, tracker)?;
        support.push((face, weight));
        Ok::<(), ProbabilityError>(())
    };
    match faces {
        PoolFaces::Standard { sides } => {
            for face in 1..=*sides {
                push_face(i128::from(face), tracker)?;
            }
        }
        PoolFaces::Percentile => {
            for face in 1_i128..=100_i128 {
                push_face(face, tracker)?;
            }
        }
        PoolFaces::Fate => {
            for face in [-1_i128, 0, 1] {
                push_face(face, tracker)?;
            }
        }
        PoolFaces::Custom(values) => {
            for face in values {
                push_face(*face, tracker)?;
            }
        }
    }
    drop(push_face);
    if support.len() != face_count {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "FDN explosion face iterator disagrees with physical face count",
        });
    }
    sort_and_aggregate_faces(&mut support, MemorySlot::RawFacePayload, owner, tracker)?;
    tracker.check_distribution_entries(support.len())?;
    Ok(support)
}

fn transform_initial_support(
    raw_faces: &WeightedFaces,
    prefix: &[PoolModifier],
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<WeightedFaces, ProbabilityError> {
    tracker.check_intermediate_states(raw_faces.len())?;
    let requested_rows = vector_storage_estimate::<(i128, BigInt)>(raw_faces.len())?;
    let clone_payload = raw_faces.iter().try_fold(0_u64, |total, (_, weight)| {
        total
            .checked_add(bigint_payload_estimate(weight.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating cloned FDN initial explosion weights",
            })
    })?;
    owner.preflight(
        requested_rows
            .checked_add(clone_payload)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating FDN initial explosion support",
            })?,
        tracker,
    )?;
    let mut support = Vec::new();
    owner.reserve_vec(
        MemorySlot::InitialFaceRows,
        &mut support,
        raw_faces.len(),
        "bounded FDN explosion root faces",
        tracker,
    )?;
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
        let weight_memory = bigint_payload_estimate(weight.bits())?;
        owner.preflight(weight_memory, tracker)?;
        let weight = weight.clone();
        owner.add(MemorySlot::InitialFacePayload, weight_memory, tracker)?;
        support.push((bounded, weight));
    }
    sort_and_aggregate_faces(&mut support, MemorySlot::InitialFacePayload, owner, tracker)?;
    tracker.check_distribution_entries(support.len())?;
    Ok(support)
}

fn initial_product(
    support: &[(i128, BigInt)],
    count: u64,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<OrderedState>, ProbabilityError> {
    let mut states = Vec::new();
    let seed_rows = vector_storage_estimate::<OrderedState>(1)?;
    let seed_weight = bigint_payload_estimate(1)?;
    owner.preflight(
        seed_rows
            .checked_add(seed_weight)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting initial FDN explosion seed",
            })?,
        tracker,
    )?;
    owner.reserve_vec(
        MemorySlot::FrontierRows,
        &mut states,
        1,
        "initial ordered FDN explosion frontier",
        tracker,
    )?;
    let weight = BigInt::one();
    owner.add(MemorySlot::FrontierPayload, seed_weight, tracker)?;
    states.push(OrderedState {
        values: Vec::new(),
        weight,
        pending: false,
    });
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
        let mut candidates = Vec::new();
        owner.reserve_vec(
            MemorySlot::NextFrontierRows,
            &mut candidates,
            state_count,
            "initial FDN explosion history candidates",
            tracker,
        )?;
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
                let requested_values = vector_storage_estimate::<i128>(next_length)?;
                owner.preflight(requested_values, tracker)?;
                let mut values = Vec::new();
                values.try_reserve_exact(next_length).map_err(|_| {
                    ProbabilityError::AllocationFailed {
                        collection: "initial ordered FDN explosion values",
                    }
                })?;
                let actual_values = vector_storage_estimate::<i128>(values.capacity())?;
                owner.add(MemorySlot::NextFrontierPayload, actual_values, tracker)?;
                values.extend_from_slice(&state.values);
                values.push(*face);

                // multiply_bigints' 3x allowance includes its result; register
                // that result once after the operation as retained frontier
                // payload rather than charging a second 1x result allowance.
                let weight = multiply_bigints(&state.weight, face_weight, tracker)?;
                owner.add(
                    MemorySlot::NextFrontierPayload,
                    bigint_payload_estimate(weight.bits())?,
                    tracker,
                )?;
                candidates.push(OrderedState {
                    values,
                    weight,
                    pending: false,
                });
            }
        }
        sort_and_aggregate(
            &mut candidates,
            MemorySlot::NextFrontierPayload,
            owner,
            tracker,
        )?;
        tracker.check_distribution_entries(candidates.len())?;
        drop(states);
        owner.replace(MemorySlot::FrontierRows, 0, tracker)?;
        owner.replace(MemorySlot::FrontierPayload, 0, tracker)?;
        let candidate_rows = owner.get(MemorySlot::NextFrontierRows);
        let candidate_payload = owner.get(MemorySlot::NextFrontierPayload);
        owner.transfer(
            MemorySlot::NextFrontierRows,
            MemorySlot::FrontierRows,
            candidate_rows,
            tracker,
        )?;
        owner.transfer(
            MemorySlot::NextFrontierPayload,
            MemorySlot::FrontierPayload,
            candidate_payload,
            tracker,
        )?;
        states = candidates;
        let _ = source_length;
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
    owner: &mut MemoryOwner,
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

    // Reserve the new row buffer while the raw face table and old frontier are
    // still accounted. Nested values/weights accrue to a disjoint next slot.
    let mut candidates = Vec::new();
    owner.reserve_vec(
        MemorySlot::NextFrontierRows,
        &mut candidates,
        candidate_count,
        "bounded FDN explosion candidates",
        tracker,
    )?;

    for state in states {
        tracker.checkpoint()?;
        let state_payload_memory = vector_storage_estimate::<i128>(state.values.capacity())?
            .checked_add(bigint_payload_estimate(state.weight.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "retaining a bounded FDN explosion source state",
            })?;
        if !state.pending {
            // Values/weight move, so ownership transfers with no clone charge.
            owner.transfer(
                MemorySlot::FrontierPayload,
                MemorySlot::NextFrontierPayload,
                state_payload_memory,
                tracker,
            )?;
            candidates.push(state);
            continue;
        }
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
            owner.preflight(requested_value_memory, tracker)?;
            let mut values = Vec::new();
            values.try_reserve_exact(next_length).map_err(|_| {
                ProbabilityError::AllocationFailed {
                    collection: "ordered bounded FDN explosion values",
                }
            })?;
            let actual_value_memory = vector_storage_estimate::<i128>(values.capacity())?;
            owner.add(
                MemorySlot::NextFrontierPayload,
                actual_value_memory,
                tracker,
            )?;
            values.extend_from_slice(&state.values);
            values.push(*face);

            // The common 3x arithmetic allowance includes the returned result;
            // it is not duplicated as separate transient scratch.
            let weight = multiply_bigints(&state.weight, face_weight, tracker)?;
            owner.add(
                MemorySlot::NextFrontierPayload,
                bigint_payload_estimate(weight.bits())?,
                tracker,
            )?;
            let pending =
                extras_rolled < maximum && trigger.comparison.matches(*face, trigger.value);
            candidates.push(OrderedState {
                values,
                weight,
                pending,
            });
        }
        drop(state);
        owner.release(MemorySlot::FrontierPayload, state_payload_memory, tracker)?;
    }
    if candidates.len() != candidate_count {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "bounded FDN explosion emitted an unexpected candidate count",
        });
    }
    if owner.get(MemorySlot::FrontierPayload) != 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "bounded FDN consumed frontier payload did not drain",
        });
    }
    // The consuming iterator has dropped the old row vector at this point.
    owner.replace(MemorySlot::FrontierRows, 0, tracker)?;
    sort_and_aggregate(
        &mut candidates,
        MemorySlot::NextFrontierPayload,
        owner,
        tracker,
    )?;
    tracker.check_distribution_entries(candidates.len())?;
    let candidate_rows = owner.get(MemorySlot::NextFrontierRows);
    let candidate_payload = owner.get(MemorySlot::NextFrontierPayload);
    owner.transfer(
        MemorySlot::NextFrontierRows,
        MemorySlot::FrontierRows,
        candidate_rows,
        tracker,
    )?;
    owner.transfer(
        MemorySlot::NextFrontierPayload,
        MemorySlot::FrontierPayload,
        candidate_payload,
        tracker,
    )?;
    Ok(candidates)
}

fn sort_and_aggregate_faces(
    support: &mut WeightedFaces,
    payload_slot: MemorySlot,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let maximum_weight_bits = max_face_weight_bits(support, tracker)?;
    let aggregation_scratch = aggregate_weight_scratch_memory(support.len(), maximum_weight_bits)?;
    owner.preflight(aggregation_scratch, tracker)?;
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
            let right = mem::take(&mut support[read].1);
            let left_memory = bigint_payload_estimate(weight.bits())?;
            let right_memory = bigint_payload_estimate(right.bits())?;
            let sum = add_bigints(&weight, &right, tracker)?;
            let sum_memory = bigint_payload_estimate(sum.bits())?;
            let retained_payload = owner
                .get(payload_slot)
                .checked_sub(left_memory)
                .and_then(|bytes| bytes.checked_sub(right_memory))
                .and_then(|bytes| bytes.checked_add(sum_memory))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "reconciling aggregated FDN face weights",
                })?;
            weight = sum;
            drop(right);
            owner.replace(payload_slot, retained_payload, tracker)?;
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
    payload_slot: MemorySlot,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let mut maximum_weight_bits = 0_u64;
    for state in states.iter() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        maximum_weight_bits = maximum_weight_bits.max(state.weight.bits());
    }
    let aggregation_scratch = aggregate_weight_scratch_memory(states.len(), maximum_weight_bits)?;
    owner.preflight(aggregation_scratch, tracker)?;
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
            let current_weight_memory = bigint_payload_estimate(current.weight.bits())?;
            let next_payload_memory = vector_storage_estimate::<i128>(next.values.capacity())?
                .checked_add(bigint_payload_estimate(next.weight.bits())?)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "estimating duplicate FDN frontier state",
                })?;
            let sum = add_bigints(&current.weight, &next.weight, tracker)?;
            let sum_memory = bigint_payload_estimate(sum.bits())?;
            current.weight = sum;
            drop(next);
            let retained_payload = owner
                .get(payload_slot)
                .checked_sub(current_weight_memory)
                .and_then(|bytes| bytes.checked_sub(next_payload_memory))
                .and_then(|bytes| bytes.checked_add(sum_memory))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "reconciling aggregated FDN frontier states",
                })?;
            owner.replace(payload_slot, retained_payload, tracker)?;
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

#[cfg(test)]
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

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::fdn::Comparison;
    use crate::probability::{ProbabilityControl, ProbabilityLimits, ProbabilityResource};

    const RAW_MEMORY: u64 = 100;

    fn pending_state() -> Vec<OrderedState> {
        vec![OrderedState {
            values: vec![0; 100],
            weight: BigInt::from(1_u8),
            pending: true,
        }]
    }

    fn expansion_threshold() -> u64 {
        let mut tracker =
            ProbabilityTracker::new(ProbabilityLimits::unlimited(), ProbabilityControl::new())
                .unwrap();
        let states = pending_state();
        let old_memory = ordered_states_memory(&states, &mut tracker).unwrap();
        // `reserve_vec` uses its documented four-row minimum for an initially
        // empty frontier. Each cloned history owns its own exact value-vector
        // capacity, as opposed to a shared 202-element backing array.
        let candidate_rows = vector_storage_estimate::<OrderedState>(4).unwrap();
        let one_history_values = vector_storage_estimate::<i128>(101).unwrap();
        let candidate_values = one_history_values.checked_mul(2).unwrap();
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

    fn expand_at_limit(max_memory: u64) -> Result<Vec<OrderedState>, ProbabilityError> {
        let mut tracker = ProbabilityTracker::new(
            ProbabilityLimits {
                max_estimated_memory_bytes: Some(max_memory),
                ..ProbabilityLimits::default()
            },
            ProbabilityControl::new(),
        )?;
        let states = pending_state();
        let old_memory = ordered_states_memory(&states, &mut tracker)?;
        let old_rows = vector_storage_estimate::<OrderedState>(states.capacity())?;
        let old_payload =
            old_memory
                .checked_sub(old_rows)
                .ok_or(ProbabilityError::AnalysisInvariant {
                    description: "test frontier row storage exceeds its total estimate",
                })?;
        let mut owner = MemoryOwner::new();
        owner.replace(MemorySlot::External, RAW_MEMORY, &mut tracker)?;
        owner.replace(MemorySlot::FrontierRows, old_rows, &mut tracker)?;
        owner.replace(MemorySlot::FrontierPayload, old_payload, &mut tracker)?;
        let raw_faces = [(1, BigInt::from(1_u8)), (2, BigInt::from(1_u8))];
        expand_one_chain_level(
            states,
            1,
            &raw_faces,
            Condition::new(Comparison::Equal, 2),
            1,
            1,
            &mut owner,
            &mut tracker,
        )
    }

    fn initial_support() -> WeightedFaces {
        let weight = BigInt::from(1_u8) << 100_usize;
        vec![(1, weight.clone()), (2, weight)]
    }

    fn initial_product_at_limit(max_memory: u64) -> Result<Vec<OrderedState>, ProbabilityError> {
        let mut tracker = ProbabilityTracker::new(
            ProbabilityLimits {
                max_estimated_memory_bytes: Some(max_memory),
                ..ProbabilityLimits::default()
            },
            ProbabilityControl::new(),
        )?;
        let mut owner = MemoryOwner::new();
        owner.replace(MemorySlot::External, RAW_MEMORY, &mut tracker)?;
        let support = initial_support();
        let support_rows = vector_storage_estimate::<(i128, BigInt)>(support.capacity())?;
        let support_payload = support.iter().try_fold(0_u64, |total, (_, weight)| {
            total
                .checked_add(bigint_payload_estimate(weight.bits())?)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "estimating initial-product test support",
                })
        })?;
        owner.replace(MemorySlot::InitialFaceRows, support_rows, &mut tracker)?;
        owner.replace(
            MemorySlot::InitialFacePayload,
            support_payload,
            &mut tracker,
        )?;
        initial_product(&support, 1, &mut owner, &mut tracker)
    }

    fn initial_product_threshold() -> u64 {
        let support = initial_support();
        let mut initial_rows = Vec::<OrderedState>::new();
        initial_rows.try_reserve_exact(4).unwrap();
        let mut candidate_rows = Vec::<OrderedState>::new();
        candidate_rows.try_reserve_exact(4).unwrap();
        let mut candidate_values = Vec::<i128>::new();
        candidate_values.try_reserve_exact(1).unwrap();

        let support_rows = vector_storage_estimate::<(i128, BigInt)>(support.capacity()).unwrap();
        let support_payload = support
            .iter()
            .map(|(_, weight)| bigint_payload_estimate(weight.bits()).unwrap())
            .sum::<u64>();
        let initial_frontier_rows =
            vector_storage_estimate::<OrderedState>(initial_rows.capacity()).unwrap();
        let seed_weight = bigint_payload_estimate(1).unwrap();
        let next_frontier_rows =
            vector_storage_estimate::<OrderedState>(candidate_rows.capacity()).unwrap();
        let one_history_values =
            vector_storage_estimate::<i128>(candidate_values.capacity()).unwrap();
        let retained_first_weight = bigint_payload_estimate(101).unwrap();
        let second_multiply_scratch = bigint_payload_estimate(102).unwrap() * 3;

        [
            RAW_MEMORY,
            support_rows,
            support_payload,
            initial_frontier_rows,
            seed_weight,
            next_frontier_rows,
            one_history_values,
            retained_first_weight,
            one_history_values,
            second_multiply_scratch,
        ]
        .into_iter()
        .sum()
    }

    #[test]
    fn initial_product_candidates_and_weight_scratch_are_live_at_exact_cap() {
        let threshold = initial_product_threshold();
        let below = threshold.checked_sub(1).unwrap();
        match initial_product_at_limit(below) {
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit,
                attempted,
            }) if limit == below && attempted == threshold => {}
            Ok(states) => panic!(
                "expected initial-product memory cap {below} to reject at {threshold}, but accepted {} states",
                states.len()
            ),
            Err(error) => panic!(
                "expected initial-product cap {below} to reject at {threshold}, got {error:?}"
            ),
        }

        let candidates = initial_product_at_limit(threshold).unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].values, vec![1]);
        assert_eq!(candidates[1].values, vec![2]);
        assert_eq!(candidates[0].weight, BigInt::from(1_u8) << 100_usize);
        assert_eq!(candidates[1].weight, BigInt::from(1_u8) << 100_usize);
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
            Err(error) => {
                panic!("expected memory cap {below} to reject at {threshold}, got {error:?}")
            }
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
