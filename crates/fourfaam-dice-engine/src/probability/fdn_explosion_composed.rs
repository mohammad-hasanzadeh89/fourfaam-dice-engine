//! Exact ordered-frontier analysis for bounded explosions composed with
//! selection, rerolls, and later bounded explosion stages.
//!
//! Each frontier row keeps active values in creation order, an exact integer
//! history weight, and a physical-draw exponent counting only face draws.
//! Conditional reroll denominator factors are pooled separately for each
//! stage, not folded into the physical-draw exponent or inferred from survivor
//! count. States merge only when their visible sequence, physical-draw
//! exponent, and current stage-continuation markers all agree. An explosion
//! stage snapshots each row's active length on entry; extras are appended in
//! complete root-chain order and become roots only when a later stage takes its
//! own snapshot.

use alloc::vec::Vec;
use core::{cmp::Ordering, mem};
use num_traits::{One, ToPrimitive, Zero};

use crate::exact::ExactRational;
use crate::fdn::{Condition, DicePool, FaceBound, NodeId, PoolModifier, RerollMode};

use super::budget::{bigint_payload_estimate, rational_storage_estimate, vector_storage_estimate};
use super::fdn_explosion::{apply_face_bound, collect_physical_faces, original_max_face};
use super::fdn_reroll::{add_bigints, multiply_bigints};
use super::fdn_reroll_ordered::integer_power;
use super::fdn_selection::{OrderedSelectionScratch, apply_ordered_selection};
use super::memory::{MemoryOwner, MemorySlot};
use super::{
    BigInt, ExactProbability, FinitePmf, ProbabilityError, ProbabilityTracker,
    fallible_sort_by_checked, fdn_finite::integer_pool_support_to_scalar,
};

#[derive(Default)]
struct OrderedState {
    values: Vec<i128>,
    weight: BigInt,
    /// Number of original physical face draws represented in `weight`'s law.
    draw_exponent: u64,
    /// Active length captured at entry to the current explosion stage.
    root_count: usize,
    /// This row's current stage root chain still needs another raw face.
    pending: bool,
}

struct RerollTransition<'a> {
    support: &'a [(i128, BigInt)],
    denominator_base: &'a BigInt,
    maximum_triggers: usize,
    candidate_weight_bits: u64,
    condition: Condition,
}

/// Analyze a validated pool with bounded explosions composed with rerolls or
/// selection, or with more than one bounded explosion stage. Modifier stages
/// are applied in valid written order. The D1 one-stage fast path in
/// `fdn_explosion` applies only when neither rerolls nor selection are present;
/// reroll/explosion and selection/explosion compositions use this ordered
/// frontier instead.
pub(super) fn analyze_pool(
    pool: &DicePool,
    node: NodeId,
    slots_memory: u64,
    retained_pmf_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let external_memory = slots_memory.checked_add(retained_pmf_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "counting retained composed FDN explosion inputs",
        },
    )?;
    let mut owner = MemoryOwner::new();
    owner.replace(MemorySlot::External, external_memory, tracker)?;

    let physical_count = pool
        .faces
        .face_count()
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "converting composed FDN explosion physical face count",
        })?;
    let physical_count_usize =
        usize::try_from(physical_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting composed FDN explosion face count to usize",
        })?;
    let raw_faces = collect_physical_faces(&pool.faces, physical_count_usize, &mut owner, tracker)?;

    let mut states = initial_product(pool.count, &raw_faces, &mut owner, tracker)?;
    let mut conditional_denominator: Option<BigInt> = None;
    for (modifier_index, modifier) in pool.modifiers.iter().enumerate() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        match modifier {
            PoolModifier::FaceBound(bound) => {
                apply_bound(&mut states, *bound, &mut owner, tracker)?;
            }
            PoolModifier::KeepHighest(_)
            | PoolModifier::KeepLowest(_)
            | PoolModifier::DropHighest(_)
            | PoolModifier::DropLowest(_) => {
                apply_selection(&mut states, modifier, &mut owner, tracker)?;
            }
            PoolModifier::Explode {
                condition,
                max_extra_rolls: Some(maximum),
            } => {
                let trigger = match condition {
                    Some(condition) => *condition,
                    None => Condition::equal(original_max_face(&pool.faces, tracker)?),
                };
                states = apply_explosion_stage(
                    states, &raw_faces, trigger, *maximum, &mut owner, tracker,
                )?;
            }
            PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_) => {
                // The validated count modifier is terminal and is applied while
                // scoring the completed ordered frontier.
            }
            PoolModifier::Reroll { mode, condition } => {
                apply_reroll_stage(
                    &mut states,
                    &raw_faces,
                    *mode,
                    *condition,
                    node,
                    modifier_index,
                    &mut conditional_denominator,
                    &mut owner,
                    tracker,
                )?;
            }
            PoolModifier::Explode { .. } => {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "unbounded explosion reached composed finite FDN analysis",
                });
            }
        }
    }

    let count_condition = pool.modifiers.last().and_then(|modifier| match modifier {
        PoolModifier::CountSuccess(condition) | PoolModifier::CountFailure(condition) => {
            Some(*condition)
        }
        _ => None,
    });
    let face_base_bits = u64::from(u64::BITS - physical_count.leading_zeros());
    let face_base_memory = bigint_payload_estimate(face_base_bits)?;
    let initial_denominator_memory = bigint_payload_estimate(1)?;
    owner.preflight(
        face_base_memory
            .checked_add(initial_denominator_memory)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting composed FDN score producer captures",
            })?,
        tracker,
    )?;
    let face_base = BigInt::from(physical_count);
    let mut current_denominator = BigInt::one();
    owner.replace(
        MemorySlot::ProducerCapture,
        face_base_memory
            .checked_add(bigint_payload_estimate(current_denominator.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "accounting composed FDN score producer captures",
            })?,
        tracker,
    )?;

    let mut next_index = 0_usize;
    let mut current_exponent = None;
    let support = FinitePmf::try_new_generated_accounted_with_tracker(
        move |tracker, owner| {
            let Some(state) = states.get(next_index) else {
                return Ok(None);
            };
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;

            if current_exponent != Some(state.draw_exponent) {
                let upper_denominator_bits = if state.draw_exponent == 0 || physical_count == 1 {
                    1
                } else {
                    face_base_bits.checked_mul(state.draw_exponent).ok_or(
                        ProbabilityError::ArithmeticOverflow {
                            operation: "preflighting composed FDN denominator width",
                        },
                    )?
                };
                tracker.check_bits(upper_denominator_bits)?;
                let next_memory = bigint_payload_estimate(upper_denominator_bits)?;
                owner.preflight(next_memory, tracker)?;
                let physical_denominator = integer_power(&face_base, state.draw_exponent, tracker)?;
                tracker.check_bits(physical_denominator.bits())?;
                let next_denominator = if let Some(conditional) = conditional_denominator.as_ref() {
                    let physical_memory = bigint_payload_estimate(physical_denominator.bits())?;
                    owner.replace(
                        MemorySlot::ConditionalNextDenominator,
                        physical_memory,
                        tracker,
                    )?;
                    let combined = multiply_bigints(&physical_denominator, conditional, tracker)?;
                    owner.replace(
                        MemorySlot::ConditionalScale,
                        bigint_payload_estimate(combined.bits())?,
                        tracker,
                    )?;
                    drop(physical_denominator);
                    owner.replace(MemorySlot::ConditionalNextDenominator, 0, tracker)?;
                    combined
                } else {
                    physical_denominator
                };
                tracker.check_bits(next_denominator.bits())?;
                let next_denominator_memory = bigint_payload_estimate(next_denominator.bits())?;
                let previous_memory = bigint_payload_estimate(current_denominator.bits())?;
                let previous = mem::replace(&mut current_denominator, next_denominator);
                drop(previous);
                if conditional_denominator.is_some() {
                    owner.transfer(
                        MemorySlot::ConditionalScale,
                        MemorySlot::ProducerCapture,
                        next_denominator_memory,
                        tracker,
                    )?;
                    owner.release(MemorySlot::ProducerCapture, previous_memory, tracker)?;
                } else {
                    let capture_memory = face_base_memory
                        .checked_add(next_denominator_memory)
                        .ok_or(ProbabilityError::ArithmeticOverflow {
                            operation: "updating composed FDN score producer captures",
                        })?;
                    owner.replace(MemorySlot::ProducerCapture, capture_memory, tracker)?;
                }
                current_exponent = Some(state.draw_exponent);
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
                                    operation: "counting composed FDN terminal matches",
                                })?;
                    }
                }
                Some(i128::from(count))
            } else {
                let mut sum = 0_i128;
                let mut result = Some(0_i128);
                for value in &state.values {
                    tracker.checkpoint()?;
                    tracker.charge_operations(1)?;
                    let Some(next) = sum.checked_add(*value) else {
                        result = None;
                        break;
                    };
                    sum = next;
                }
                result.map(|_| sum)
            };

            tracker.check_bits(state.weight.bits())?;
            tracker.check_bits(current_denominator.bits())?;
            let row_memory =
                rational_storage_estimate(state.weight.bits(), current_denominator.bits())?;
            owner.preflight(row_memory, tracker)?;
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let mass = ExactProbability::new_raw(state.weight.clone(), current_denominator.clone());
            owner.replace(MemorySlot::ProducerRow, row_memory, tracker)?;
            next_index = next_index
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "advancing composed FDN score rows",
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
    owner.replace(MemorySlot::ConditionalDenominator, 0, tracker)?;
    if owner.get(MemorySlot::ProducerRow) != 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "composed FDN producer row charge survived PMF handoff",
        });
    }
    let expected_live =
        external_memory
            .checked_add(source_memory)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "handing off composed FDN support PMF",
            })?;
    if owner.total() != expected_live {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "composed FDN explosion memory owner did not reconcile at handoff",
        });
    }
    integer_pool_support_to_scalar(support, slots_memory, retained_pmf_memory, tracker)
}

/// Apply one once-only or terminating recursive reroll to the current active
/// sequences. A pooled stage denominator M^R keeps variable trigger counts in
/// a common exact integer scale without treating discarded history as visible
/// active values.
#[allow(clippy::too_many_arguments)]
fn apply_reroll_stage(
    states: &mut Vec<OrderedState>,
    raw_faces: &[(i128, BigInt)],
    mode: RerollMode,
    condition: Condition,
    node: NodeId,
    modifier_index: usize,
    conditional_denominator: &mut Option<BigInt>,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let mut maximum_triggers = 0_usize;
    for state in states.iter() {
        tracker.checkpoint()?;
        let mut triggers = 0_usize;
        for value in &state.values {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            if condition.comparison.matches(*value, condition.value) {
                triggers = triggers
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "counting composed FDN reroll triggers",
                    })?;
            }
        }
        maximum_triggers = maximum_triggers.max(triggers);
    }
    if maximum_triggers == 0 {
        // Empty active sequences and unreachable triggers need no conditional
        // support, denominator, or replacement work.
        return Ok(());
    }

    let (support, denominator_base) =
        replacement_support(raw_faces, mode, condition, owner, tracker)?;
    if support.is_empty() {
        drop(support);
        owner.replace(MemorySlot::ConditionalSupport, 0, tracker)?;
        return Err(super::fdn_reroll::nonterminating_reroll(
            node,
            modifier_index,
        ));
    }

    if support.len() == 1 && denominator_base == 1 {
        let replacement = support
            .first()
            .ok_or(ProbabilityError::AnalysisInvariant {
                description: "deterministic composed FDN reroll support is empty",
            })?
            .0;
        for state in states.iter_mut() {
            tracker.checkpoint()?;
            for value in &mut state.values {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                if condition.comparison.matches(*value, condition.value) {
                    *value = replacement;
                }
            }
        }
        drop(support);
        owner.replace(MemorySlot::ConditionalSupport, 0, tracker)?;
        aggregate_states(states, MemorySlot::FrontierPayload, owner, tracker)?;
        tracker.check_distribution_entries(states.len())?;
        return Ok(());
    }

    let base = BigInt::from(denominator_base);
    owner.replace(
        MemorySlot::ConditionalScale,
        bigint_payload_estimate(base.bits())?,
        tracker,
    )?;
    let stage_power = integer_power(
        &base,
        u64::try_from(maximum_triggers).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting composed FDN reroll denominator exponent",
        })?,
        tracker,
    )?;
    tracker.check_bits(stage_power.bits())?;
    let stage_power_memory = bigint_payload_estimate(stage_power.bits())?;
    owner.replace(MemorySlot::ConditionalPower, stage_power_memory, tracker)?;
    let maximum_weight_bits = max_state_weight_bits(states, tracker)?;
    let candidate_weight_bits = maximum_weight_bits.checked_add(stage_power.bits()).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "preflighting composed FDN reroll transition weights",
        },
    )?;
    tracker.check_bits(candidate_weight_bits)?;

    apply_reroll_transition(
        states,
        RerollTransition {
            support: &support,
            denominator_base: &base,
            maximum_triggers,
            candidate_weight_bits,
            condition,
        },
        owner,
        tracker,
    )?;

    // Every predecessor row was scaled to M^R. Retain the same pooled factor
    // independently of physical-draw exponents for all later modifiers.
    if let Some(previous_factor) = conditional_denominator.as_ref() {
        let next_factor = multiply_bigints(previous_factor, &stage_power, tracker)?;
        let next_factor_memory = bigint_payload_estimate(next_factor.bits())?;
        owner.replace(
            MemorySlot::ConditionalNextDenominator,
            next_factor_memory,
            tracker,
        )?;
        let previous_memory = bigint_payload_estimate(previous_factor.bits())?;
        let previous = conditional_denominator.replace(next_factor);
        let stage_factor = stage_power;
        drop((previous, stage_factor));
        owner.release(MemorySlot::ConditionalDenominator, previous_memory, tracker)?;
        owner.replace(MemorySlot::ConditionalPower, 0, tracker)?;
        owner.transfer(
            MemorySlot::ConditionalNextDenominator,
            MemorySlot::ConditionalDenominator,
            next_factor_memory,
            tracker,
        )?;
    } else {
        owner.transfer(
            MemorySlot::ConditionalPower,
            MemorySlot::ConditionalDenominator,
            stage_power_memory,
            tracker,
        )?;
        *conditional_denominator = Some(stage_power);
    }
    drop(base);
    drop(support);
    owner.replace(MemorySlot::ConditionalSupport, 0, tracker)?;
    owner.replace(MemorySlot::ConditionalScale, 0, tracker)?;
    Ok(())
}

fn replacement_support(
    raw_faces: &[(i128, BigInt)],
    mode: RerollMode,
    condition: Condition,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(Vec<(i128, BigInt)>, u64), ProbabilityError> {
    tracker.check_intermediate_states(raw_faces.len())?;
    tracker.charge_operations(u64::try_from(raw_faces.len()).map_err(|_| {
        ProbabilityError::ArithmeticOverflow {
            operation: "metering composed FDN reroll physical support",
        }
    })?)?;
    let mut support = Vec::new();
    owner.reserve_vec(
        MemorySlot::ConditionalSupport,
        &mut support,
        raw_faces.len(),
        "composed FDN reroll physical support",
        tracker,
    )?;
    for (value, slot_weight) in raw_faces {
        tracker.checkpoint()?;
        if mode == RerollMode::Recursive && condition.comparison.matches(*value, condition.value) {
            continue;
        }
        let weight_memory = bigint_payload_estimate(slot_weight.bits())?;
        owner.preflight(weight_memory, tracker)?;
        let weight = slot_weight.clone();
        owner.add(MemorySlot::ConditionalSupport, weight_memory, tracker)?;
        support.push((*value, weight));
    }
    aggregate_replacement_support(&mut support, owner, tracker)?;
    tracker.check_distribution_entries(support.len())?;
    if support.is_empty() {
        return Ok((support, 0));
    }

    let mut divisor = 0_u64;
    let mut total_slots = 0_u64;
    for (_, weight) in &support {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let count = weight
            .to_u64()
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "converting composed FDN reroll slot multiplicity",
            })?;
        divisor = greatest_common_divisor(divisor, count);
        total_slots =
            total_slots
                .checked_add(count)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting composed FDN reroll replacement slots",
                })?;
    }
    if divisor == 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "composed FDN reroll support has zero physical multiplicity",
        });
    }
    let divisor_count = divisor;
    if divisor_count > 1 {
        let divisor = BigInt::from(divisor_count);
        owner.replace(
            MemorySlot::ConditionalScale,
            bigint_payload_estimate(divisor.bits())?,
            tracker,
        )?;
        for (_, weight) in &mut support {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let normalized = &*weight / &divisor;
            tracker.check_bits(normalized.bits())?;
            let old_memory = bigint_payload_estimate(weight.bits())?;
            let new_memory = bigint_payload_estimate(normalized.bits())?;
            owner.preflight(new_memory, tracker)?;
            let next_payload = owner
                .get(MemorySlot::ConditionalSupport)
                .checked_sub(old_memory)
                .and_then(|bytes| bytes.checked_add(new_memory))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "normalizing composed FDN reroll support weights",
                })?;
            let previous = mem::replace(weight, normalized);
            drop(previous);
            owner.replace(MemorySlot::ConditionalSupport, next_payload, tracker)?;
        }
        drop(divisor);
        owner.replace(MemorySlot::ConditionalScale, 0, tracker)?;
    }
    let denominator_base =
        total_slots
            .checked_div(divisor_count)
            .ok_or(ProbabilityError::AnalysisInvariant {
                description: "composed FDN reroll support normalization divisor is zero",
            })?;
    Ok((support, denominator_base))
}

fn aggregate_replacement_support(
    support: &mut Vec<(i128, BigInt)>,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let mut payload = 0_u64;
    for (_, weight) in support.iter() {
        tracker.checkpoint()?;
        payload = payload
            .checked_add(bigint_payload_estimate(weight.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating composed FDN reroll support weights",
            })?;
    }
    fallible_sort_by_checked(
        support,
        |left, right, tracker| {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            Ok(left.0.cmp(&right.0))
        },
        tracker,
    )?;
    let mut read = 0_usize;
    let mut write = 0_usize;
    while read < support.len() {
        tracker.checkpoint()?;
        let duplicate = write > 0 && support[write - 1].0 == support[read].0;
        if !duplicate {
            if read != write {
                support.swap(read, write);
            }
            write += 1;
            read += 1;
            continue;
        }
        let current_memory = bigint_payload_estimate(support[write - 1].1.bits())?;
        let next = mem::take(&mut support[read].1);
        let next_memory = bigint_payload_estimate(next.bits())?;
        let merged = add_bigints(&support[write - 1].1, &next, tracker)?;
        let merged_memory = bigint_payload_estimate(merged.bits())?;
        payload = payload
            .checked_sub(current_memory)
            .and_then(|bytes| bytes.checked_sub(next_memory))
            .and_then(|bytes| bytes.checked_add(merged_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "aggregating composed FDN reroll slot multiplicities",
            })?;
        let previous = mem::replace(&mut support[write - 1].1, merged);
        drop((previous, next));
        let inline = vector_storage_estimate::<(i128, BigInt)>(support.capacity())?;
        owner.replace(
            MemorySlot::ConditionalSupport,
            inline
                .checked_add(payload)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "accounting composed FDN reroll support aggregation",
                })?,
            tracker,
        )?;
        read += 1;
    }
    support.truncate(write);
    Ok(())
}

fn greatest_common_divisor(mut left: u64, mut right: u64) -> u64 {
    while right != 0 {
        let remainder = left % right;
        left = right;
        right = remainder;
    }
    left
}

fn apply_reroll_transition(
    states: &mut Vec<OrderedState>,
    transition: RerollTransition<'_>,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let RerollTransition {
        support,
        denominator_base,
        maximum_triggers,
        candidate_weight_bits,
        condition,
    } = transition;
    let mut candidate_count = 0_usize;
    let mut maximum_active = 0_usize;
    for state in states.iter() {
        tracker.checkpoint()?;
        let mut triggers = 0_usize;
        for value in &state.values {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            triggers = triggers
                .checked_add(usize::from(
                    condition.comparison.matches(*value, condition.value),
                ))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting composed FDN reroll branch triggers",
                })?;
        }
        maximum_active = maximum_active.max(state.values.len());
        let branches = checked_support_power(support.len(), triggers, tracker)?;
        candidate_count =
            candidate_count
                .checked_add(branches)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting composed FDN reroll candidates",
                })?;
    }
    tracker.check_intermediate_states(candidate_count)?;
    let candidate_count_u64 =
        u64::try_from(candidate_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting composed FDN reroll candidate count",
        })?;
    let maximum_active_u64 =
        u64::try_from(maximum_active).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting composed FDN reroll active count",
        })?;
    let work_per_candidate = maximum_active_u64
        .checked_mul(2)
        .and_then(|work| work.checked_add(1))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "precharging composed FDN reroll transition work",
        })?;
    tracker.charge_operations(candidate_count_u64.checked_mul(work_per_candidate).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "precharging composed FDN reroll candidate work",
        },
    )?)?;

    let maximum_values_memory = vector_storage_estimate::<i128>(maximum_active)?;
    let values_payload = maximum_values_memory
        .checked_mul(candidate_count_u64)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating composed FDN reroll candidate values",
        })?;
    let weights_payload = bigint_payload_estimate(candidate_weight_bits)?
        .checked_mul(candidate_count_u64)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating composed FDN reroll candidate weights",
        })?;
    let scratch_memory = vector_storage_estimate::<usize>(maximum_triggers)?;
    owner.replace(MemorySlot::ConditionalScratch, scratch_memory, tracker)?;
    let mut candidates = Vec::new();
    owner.reserve_vec(
        MemorySlot::NextFrontierRows,
        &mut candidates,
        candidate_count,
        "composed FDN reroll candidates",
        tracker,
    )?;
    owner.preflight(
        values_payload.checked_add(weights_payload).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "preflighting composed FDN reroll candidate payloads",
            },
        )?,
        tracker,
    )?;
    let source = mem::take(states);
    for state in source {
        tracker.checkpoint()?;
        let source_memory = state_payload_memory(&state)?;
        let mut trigger_count = 0_usize;
        for value in &state.values {
            tracker.checkpoint()?;
            trigger_count = trigger_count
                .checked_add(usize::from(
                    condition.comparison.matches(*value, condition.value),
                ))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting composed FDN reroll transition targets",
                })?;
        }
        let power_exponent = maximum_triggers.checked_sub(trigger_count).ok_or(
            ProbabilityError::AnalysisInvariant {
                description: "composed FDN reroll trigger count exceeds pooled maximum",
            },
        )?;
        let row_scale = integer_power(
            denominator_base,
            u64::try_from(power_exponent).map_err(|_| ProbabilityError::ArithmeticOverflow {
                operation: "converting composed FDN reroll row-scale exponent",
            })?,
            tracker,
        )?;
        let row_scale_memory = bigint_payload_estimate(row_scale.bits())?;
        owner.add(MemorySlot::ConditionalScratch, row_scale_memory, tracker)?;
        let branch_count = checked_support_power(support.len(), trigger_count, tracker)?;
        let mut choices = Vec::new();
        choices.try_reserve_exact(trigger_count).map_err(|_| {
            ProbabilityError::AllocationFailed {
                collection: "composed FDN reroll replacement choices",
            }
        })?;
        let choices_memory = vector_storage_estimate::<usize>(choices.capacity())?;
        let choices_extra = choices_memory.saturating_sub(scratch_memory);
        if choices_extra != 0 {
            owner.add(MemorySlot::ConditionalScratch, choices_extra, tracker)?;
        }
        choices.resize(trigger_count, 0_usize);
        let mut emitted = 0_usize;
        while emitted < branch_count {
            tracker.checkpoint()?;
            let mut values = Vec::new();
            values.try_reserve_exact(state.values.len()).map_err(|_| {
                ProbabilityError::AllocationFailed {
                    collection: "composed FDN reroll active values",
                }
            })?;
            owner.add(
                MemorySlot::NextFrontierPayload,
                vector_storage_estimate::<i128>(values.capacity())?,
                tracker,
            )?;
            for value in &state.values {
                tracker.checkpoint()?;
                if !condition.comparison.matches(*value, condition.value) {
                    values.push(*value);
                }
            }
            let mut weight = multiply_bigints(&state.weight, &row_scale, tracker)?;
            for choice in &choices {
                tracker.checkpoint()?;
                let (replacement, replacement_weight) =
                    support
                        .get(*choice)
                        .ok_or(ProbabilityError::AnalysisInvariant {
                            description: "composed FDN reroll choice escaped support",
                        })?;
                values.push(*replacement);
                weight = multiply_bigints(&weight, replacement_weight, tracker)?;
            }
            if values.len() != state.values.len() {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "composed FDN reroll changed active cardinality",
                });
            }
            owner.add(
                MemorySlot::NextFrontierPayload,
                bigint_payload_estimate(weight.bits())?,
                tracker,
            )?;
            candidates.push(OrderedState {
                values,
                weight,
                draw_exponent: state.draw_exponent,
                root_count: state.root_count,
                pending: state.pending,
            });
            emitted = emitted
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting composed FDN reroll emitted states",
                })?;
            if emitted < branch_count {
                advance_replacement_choices(&mut choices, support.len(), tracker)?;
            }
        }
        drop(choices);
        owner.release(MemorySlot::ConditionalScratch, choices_extra, tracker)?;
        drop(state);
        owner.release(MemorySlot::FrontierPayload, source_memory, tracker)?;
        owner.release(MemorySlot::ConditionalScratch, row_scale_memory, tracker)?;
    }
    if candidates.len() != candidate_count {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "composed FDN reroll emitted an unexpected candidate count",
        });
    }
    owner.replace(MemorySlot::FrontierRows, 0, tracker)?;
    if owner.get(MemorySlot::FrontierPayload) != 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "composed FDN reroll source payload did not drain",
        });
    }
    aggregate_states(
        &mut candidates,
        MemorySlot::NextFrontierPayload,
        owner,
        tracker,
    )?;
    tracker.check_distribution_entries(candidates.len())?;
    transfer_next_frontier(states, candidates, owner, tracker)?;
    owner.replace(MemorySlot::ConditionalScratch, 0, tracker)?;
    Ok(())
}

fn checked_support_power(
    mut base: usize,
    mut exponent: usize,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<usize, ProbabilityError> {
    let mut result = 1_usize;
    while exponent > 0 {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if exponent & 1 == 1 {
            result = result
                .checked_mul(base)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting composed FDN reroll support branches",
                })?;
        }
        exponent >>= 1;
        if exponent > 0 {
            base = base
                .checked_mul(base)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting composed FDN reroll support branches",
                })?;
        }
    }
    Ok(result)
}

fn advance_replacement_choices(
    choices: &mut [usize],
    choice_count: usize,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    for choice in choices.iter_mut().rev() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        *choice = choice
            .checked_add(1)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "advancing composed FDN reroll replacement choices",
            })?;
        if *choice < choice_count {
            return Ok(());
        }
        *choice = 0;
    }
    Err(ProbabilityError::AnalysisInvariant {
        description: "composed FDN reroll replacement choices exhausted early",
    })
}

fn initial_product(
    pool_count: u64,
    raw_faces: &[(i128, BigInt)],
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<OrderedState>, ProbabilityError> {
    let mut states = Vec::new();
    owner.reserve_vec(
        MemorySlot::FrontierRows,
        &mut states,
        1,
        "composed FDN initial frontier",
        tracker,
    )?;
    let seed_weight = BigInt::one();
    owner.add(
        MemorySlot::FrontierPayload,
        bigint_payload_estimate(seed_weight.bits())?,
        tracker,
    )?;
    states.push(OrderedState {
        weight: seed_weight,
        ..OrderedState::default()
    });

    let pool_count =
        usize::try_from(pool_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting composed FDN initial pool count",
        })?;
    for _ in 0..pool_count {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let candidate_count = states.len().checked_mul(raw_faces.len()).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "counting composed FDN initial histories",
            },
        )?;
        tracker.check_intermediate_states(candidate_count)?;
        let maximum_state_bits = max_state_weight_bits(&states, tracker)?;
        let maximum_face_bits = max_face_weight_bits(raw_faces, tracker)?;
        tracker.check_bits(maximum_state_bits.checked_add(maximum_face_bits).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "preflighting composed FDN initial weights",
            },
        )?)?;

        let mut candidates = Vec::new();
        owner.reserve_vec(
            MemorySlot::NextFrontierRows,
            &mut candidates,
            candidate_count,
            "composed FDN initial history candidates",
            tracker,
        )?;
        let previous = mem::take(&mut states);
        for state in previous {
            tracker.checkpoint()?;
            let source_memory = state_payload_memory(&state)?;
            for (face, face_weight) in raw_faces {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                let next_length = state.values.len().checked_add(1).ok_or(
                    ProbabilityError::ArithmeticOverflow {
                        operation: "growing composed FDN initial values",
                    },
                )?;
                tracker.charge_operations(u64::try_from(state.values.len()).map_err(|_| {
                    ProbabilityError::ArithmeticOverflow {
                        operation: "metering composed FDN initial value copies",
                    }
                })?)?;
                let mut values = Vec::new();
                owner.preflight(vector_storage_estimate::<i128>(next_length)?, tracker)?;
                values.try_reserve_exact(next_length).map_err(|_| {
                    ProbabilityError::AllocationFailed {
                        collection: "composed FDN initial values",
                    }
                })?;
                owner.add(
                    MemorySlot::NextFrontierPayload,
                    vector_storage_estimate::<i128>(values.capacity())?,
                    tracker,
                )?;
                values.extend_from_slice(&state.values);
                values.push(*face);
                let weight = multiply_bigints(&state.weight, face_weight, tracker)?;
                owner.add(
                    MemorySlot::NextFrontierPayload,
                    bigint_payload_estimate(weight.bits())?,
                    tracker,
                )?;
                let draw_exponent = state.draw_exponent.checked_add(1).ok_or(
                    ProbabilityError::ArithmeticOverflow {
                        operation: "counting composed FDN physical draws",
                    },
                )?;
                candidates.push(OrderedState {
                    values,
                    weight,
                    draw_exponent,
                    root_count: 0,
                    pending: false,
                });
            }
            drop(state);
            owner.release(MemorySlot::FrontierPayload, source_memory, tracker)?;
        }
        if candidates.len() != candidate_count {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "composed FDN initial product emitted an unexpected row count",
            });
        }
        owner.replace(MemorySlot::FrontierRows, 0, tracker)?;
        if owner.get(MemorySlot::FrontierPayload) != 0 {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "composed FDN initial source payload did not drain",
            });
        }
        aggregate_states(
            &mut candidates,
            MemorySlot::NextFrontierPayload,
            owner,
            tracker,
        )?;
        tracker.check_distribution_entries(candidates.len())?;
        transfer_next_frontier(&mut states, candidates, owner, tracker)?;
    }
    Ok(states)
}

fn apply_bound(
    states: &mut Vec<OrderedState>,
    bound: FaceBound,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    for state in states.iter_mut() {
        tracker.checkpoint()?;
        for value in &mut state.values {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            *value = apply_face_bound(*value, bound);
        }
    }
    aggregate_states(states, MemorySlot::FrontierPayload, owner, tracker)?;
    tracker.check_distribution_entries(states.len())
}

fn apply_selection(
    states: &mut Vec<OrderedState>,
    modifier: &PoolModifier,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let mut maximum_count = 0_usize;
    for state in states.iter() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        maximum_count = maximum_count.max(state.values.len());
    }
    let maximum_count =
        u64::try_from(maximum_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting composed FDN selection scratch size",
        })?;
    let mut scratch = OrderedSelectionScratch::new(maximum_count, tracker)?;
    owner.replace(MemorySlot::SelectionScratch, scratch.memory()?, tracker)?;
    for state in states.iter_mut() {
        tracker.checkpoint()?;
        apply_ordered_selection(&mut state.values, modifier, &mut scratch, tracker)?;
    }
    drop(scratch);
    owner.replace(MemorySlot::SelectionScratch, 0, tracker)?;
    aggregate_states(states, MemorySlot::FrontierPayload, owner, tracker)?;
    tracker.check_distribution_entries(states.len())
}

fn apply_explosion_stage(
    mut states: Vec<OrderedState>,
    raw_faces: &[(i128, BigInt)],
    trigger: Condition,
    maximum: u64,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<OrderedState>, ProbabilityError> {
    if maximum == 0 || states.is_empty() {
        return Ok(states);
    }
    let mut maximum_roots = 0_usize;
    for state in &mut states {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        state.root_count = state.values.len();
        state.pending = false;
        maximum_roots = maximum_roots.max(state.root_count);
    }

    // `root_index` and `extras_rolled` are shared continuation markers for this
    // entire frontier pass. `root_count` and `pending` remain in every state key
    // so rows with different per-state snapshots or chain status cannot merge.
    for root_index in 0..maximum_roots {
        for state in &mut states {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            state.pending = state.root_count > root_index
                && state
                    .values
                    .get(root_index)
                    .is_some_and(|value| trigger.comparison.matches(*value, trigger.value));
        }

        let mut extras_rolled = 0_u64;
        loop {
            let pending_count = pending_state_count(&states, tracker)?;
            if pending_count == 0 {
                break;
            }
            if extras_rolled >= maximum {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "composed FDN explosion exceeded its per-root cap",
                });
            }
            states = expand_pending_level(
                states,
                pending_count,
                raw_faces,
                trigger,
                extras_rolled,
                maximum,
                owner,
                tracker,
            )?;
            extras_rolled =
                extras_rolled
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "counting composed FDN extra rolls",
                    })?;
        }
    }

    for state in &mut states {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        state.root_count = 0;
        state.pending = false;
    }
    aggregate_states(&mut states, MemorySlot::FrontierPayload, owner, tracker)?;
    tracker.check_distribution_entries(states.len())?;
    Ok(states)
}

#[allow(clippy::too_many_arguments)]
fn expand_pending_level(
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
                description: "composed FDN pending count exceeds frontier size",
            })?;
    let branch_count =
        pending_count
            .checked_mul(raw_faces.len())
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting composed FDN explosion branches",
            })?;
    let candidate_count =
        completed_count
            .checked_add(branch_count)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting composed FDN explosion candidates",
            })?;
    tracker.check_intermediate_states(candidate_count)?;
    let maximum_weight_bits = max_state_weight_bits(&states, tracker)?;
    let maximum_face_bits = max_face_weight_bits(raw_faces, tracker)?;
    tracker.check_bits(maximum_weight_bits.checked_add(maximum_face_bits).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "preflighting composed FDN explosion weights",
        },
    )?)?;

    // Keep the old frontier and nested payloads charged while reserving all
    // candidate rows and creating the replacement values/weights.
    let mut candidates = Vec::new();
    owner.reserve_vec(
        MemorySlot::NextFrontierRows,
        &mut candidates,
        candidate_count,
        "composed FDN explosion candidates",
        tracker,
    )?;
    let next_extras = extras_rolled
        .checked_add(1)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "advancing composed FDN explosion chain depth",
        })?;
    for state in states {
        tracker.checkpoint()?;
        let source_memory = state_payload_memory(&state)?;
        if !state.pending {
            owner.transfer(
                MemorySlot::FrontierPayload,
                MemorySlot::NextFrontierPayload,
                source_memory,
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
                        operation: "growing composed FDN explosion values",
                    })?;
            tracker.charge_operations(u64::try_from(state.values.len()).map_err(|_| {
                ProbabilityError::ArithmeticOverflow {
                    operation: "metering composed FDN explosion value copies",
                }
            })?)?;
            let mut values = Vec::new();
            owner.preflight(vector_storage_estimate::<i128>(next_length)?, tracker)?;
            values.try_reserve_exact(next_length).map_err(|_| {
                ProbabilityError::AllocationFailed {
                    collection: "composed FDN explosion values",
                }
            })?;
            owner.add(
                MemorySlot::NextFrontierPayload,
                vector_storage_estimate::<i128>(values.capacity())?,
                tracker,
            )?;
            values.extend_from_slice(&state.values);
            values.push(*face);

            let weight = multiply_bigints(&state.weight, face_weight, tracker)?;
            owner.add(
                MemorySlot::NextFrontierPayload,
                bigint_payload_estimate(weight.bits())?,
                tracker,
            )?;
            let draw_exponent =
                state
                    .draw_exponent
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "counting composed FDN physical draws",
                    })?;
            let pending = next_extras < maximum && trigger.comparison.matches(*face, trigger.value);
            candidates.push(OrderedState {
                values,
                weight,
                draw_exponent,
                root_count: state.root_count,
                pending,
            });
        }
        drop(state);
        owner.release(MemorySlot::FrontierPayload, source_memory, tracker)?;
    }
    if candidates.len() != candidate_count {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "composed FDN explosion emitted an unexpected candidate count",
        });
    }
    owner.replace(MemorySlot::FrontierRows, 0, tracker)?;
    if owner.get(MemorySlot::FrontierPayload) != 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "composed FDN explosion source payload did not drain",
        });
    }
    aggregate_states(
        &mut candidates,
        MemorySlot::NextFrontierPayload,
        owner,
        tracker,
    )?;
    tracker.check_distribution_entries(candidates.len())?;
    let mut result = Vec::new();
    transfer_next_frontier(&mut result, candidates, owner, tracker)?;
    Ok(result)
}

fn pending_state_count(
    states: &[OrderedState],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<usize, ProbabilityError> {
    let mut count = 0_usize;
    for state in states {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        count = count.checked_add(usize::from(state.pending)).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "counting composed FDN pending chains",
            },
        )?;
    }
    Ok(count)
}

fn transfer_next_frontier(
    current: &mut Vec<OrderedState>,
    next: Vec<OrderedState>,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let rows = owner.get(MemorySlot::NextFrontierRows);
    let payload = owner.get(MemorySlot::NextFrontierPayload);
    owner.transfer(
        MemorySlot::NextFrontierRows,
        MemorySlot::FrontierRows,
        rows,
        tracker,
    )?;
    owner.transfer(
        MemorySlot::NextFrontierPayload,
        MemorySlot::FrontierPayload,
        payload,
        tracker,
    )?;
    *current = next;
    Ok(())
}

fn aggregate_states(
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

    let mut read = 0_usize;
    let mut write = 0_usize;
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
            let old_current_memory = state_payload_memory(&current)?;
            let next_memory = state_payload_memory(&next)?;
            let weight = add_bigints(&current.weight, &next.weight, tracker)?;
            let new_weight_memory = bigint_payload_estimate(weight.bits())?;
            let new_current_memory = vector_storage_estimate::<i128>(current.values.capacity())?
                .checked_add(new_weight_memory)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "estimating aggregated composed FDN state",
                })?;
            let retained_payload = owner
                .get(payload_slot)
                .checked_sub(old_current_memory)
                .and_then(|bytes| bytes.checked_sub(next_memory))
                .and_then(|bytes| bytes.checked_add(new_current_memory))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "reconciling aggregated composed FDN state",
                })?;
            let previous_weight = mem::replace(&mut current.weight, weight);
            drop(previous_weight);
            drop(next);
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
    let order = left
        .draw_exponent
        .cmp(&right.draw_exponent)
        .then_with(|| left.root_count.cmp(&right.root_count))
        .then_with(|| left.pending.cmp(&right.pending))
        .then_with(|| left.values.len().cmp(&right.values.len()));
    if order != Ordering::Equal {
        return Ok(order);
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

fn state_payload_memory(state: &OrderedState) -> Result<u64, ProbabilityError> {
    vector_storage_estimate::<i128>(state.values.capacity())?
        .checked_add(bigint_payload_estimate(state.weight.bits())?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating composed FDN state payload",
        })
}

fn max_state_weight_bits(
    states: &[OrderedState],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<u64, ProbabilityError> {
    let mut bits = 0_u64;
    for state in states {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        bits = bits.max(state.weight.bits());
    }
    Ok(bits)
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

fn aggregate_weight_scratch_memory(
    candidate_count: usize,
    maximum_weight_bits: u64,
) -> Result<u64, ProbabilityError> {
    if candidate_count <= 1 {
        return Ok(0);
    }
    let count_minus_one =
        u64::try_from(candidate_count - 1).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting composed FDN aggregation state count",
        })?;
    let additional_bits = u64::from(u64::BITS - count_minus_one.leading_zeros());
    let aggregate_bits = maximum_weight_bits.checked_add(additional_bits).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "preflighting composed FDN aggregate weight width",
        },
    )?;
    bigint_payload_estimate(aggregate_bits)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::fdn::Comparison;
    use crate::probability::{ProbabilityControl, ProbabilityLimits, ProbabilityResource};

    fn stage_at_limit(max_memory: u64) -> Result<Vec<OrderedState>, ProbabilityError> {
        let mut tracker = ProbabilityTracker::new(
            ProbabilityLimits {
                max_estimated_memory_bytes: Some(max_memory),
                ..ProbabilityLimits::unlimited()
            },
            ProbabilityControl::new(),
        )?;
        let mut owner = MemoryOwner::new();
        owner.replace(MemorySlot::External, 32, &mut tracker)?;

        let mut states = Vec::new();
        states
            .try_reserve_exact(1)
            .map_err(|_| ProbabilityError::AllocationFailed {
                collection: "composed FDN overlap test frontier",
            })?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(1)
            .map_err(|_| ProbabilityError::AllocationFailed {
                collection: "composed FDN overlap test values",
            })?;
        values.push(2);
        let weight = BigInt::one();
        let state = OrderedState {
            values,
            weight,
            draw_exponent: 1,
            root_count: 0,
            pending: false,
        };
        let rows_memory = vector_storage_estimate::<OrderedState>(states.capacity())?;
        owner.replace(MemorySlot::FrontierRows, rows_memory, &mut tracker)?;
        owner.replace(
            MemorySlot::FrontierPayload,
            state_payload_memory(&state)?,
            &mut tracker,
        )?;
        states.push(state);

        let raw_faces = vec![(1, BigInt::one()), (2, BigInt::one())];
        let raw_rows_memory = vector_storage_estimate::<(i128, BigInt)>(raw_faces.capacity())?;
        let raw_payload_memory = raw_faces
            .iter()
            .try_fold(0_u64, |total, (_, face_weight)| {
                total
                    .checked_add(bigint_payload_estimate(face_weight.bits())?)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "estimating composed FDN overlap test faces",
                    })
            })?;
        owner.replace(MemorySlot::RawFaceRows, raw_rows_memory, &mut tracker)?;
        owner.replace(MemorySlot::RawFacePayload, raw_payload_memory, &mut tracker)?;

        apply_explosion_stage(
            states,
            &raw_faces,
            Condition::new(Comparison::Equal, 2),
            1,
            &mut owner,
            &mut tracker,
        )
    }

    fn reroll_at_limit(max_memory: u64) -> Result<(Vec<OrderedState>, u64), ProbabilityError> {
        let mut tracker = ProbabilityTracker::new(
            ProbabilityLimits {
                max_estimated_memory_bytes: Some(max_memory),
                ..ProbabilityLimits::unlimited()
            },
            ProbabilityControl::new(),
        )?;
        let mut owner = MemoryOwner::new();
        owner.replace(MemorySlot::External, 32, &mut tracker)?;
        let mut states = Vec::new();
        states
            .try_reserve_exact(1)
            .map_err(|_| ProbabilityError::AllocationFailed {
                collection: "composed FDN reroll overlap test frontier",
            })?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(1)
            .map_err(|_| ProbabilityError::AllocationFailed {
                collection: "composed FDN reroll overlap test values",
            })?;
        values.push(0);
        let state = OrderedState {
            values,
            weight: BigInt::one(),
            draw_exponent: 1,
            root_count: 0,
            pending: false,
        };
        owner.replace(
            MemorySlot::FrontierRows,
            vector_storage_estimate::<OrderedState>(states.capacity())?,
            &mut tracker,
        )?;
        owner.replace(
            MemorySlot::FrontierPayload,
            state_payload_memory(&state)?,
            &mut tracker,
        )?;
        states.push(state);
        let raw_faces = vec![(0, BigInt::one()), (1, BigInt::one())];
        owner.replace(
            MemorySlot::RawFaceRows,
            vector_storage_estimate::<(i128, BigInt)>(raw_faces.capacity())?,
            &mut tracker,
        )?;
        let raw_payload = raw_faces.iter().try_fold(0_u64, |total, (_, weight)| {
            total
                .checked_add(bigint_payload_estimate(weight.bits())?)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "accounting composed FDN reroll overlap test faces",
                })
        })?;
        owner.replace(MemorySlot::RawFacePayload, raw_payload, &mut tracker)?;
        let mut conditional_denominator = None;
        apply_reroll_stage(
            &mut states,
            &raw_faces,
            RerollMode::Once,
            Condition::equal(0),
            NodeId::from_index(0),
            0,
            &mut conditional_denominator,
            &mut owner,
            &mut tracker,
        )?;
        Ok((states, tracker.usage().peak_estimated_memory_bytes))
    }

    #[test]
    fn reroll_transition_preflights_candidates_while_old_frontier_is_live() {
        let (successful, peak) = reroll_at_limit(u64::MAX).unwrap();
        assert_eq!(successful.len(), 2);
        assert!(peak > 32);
        assert!(matches!(
            reroll_at_limit(peak - 1),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit,
                attempted,
            }) if limit == peak - 1 && attempted == peak
        ));
        assert_eq!(reroll_at_limit(peak).unwrap().0.len(), 2);
    }

    #[test]
    fn explosion_transition_preflights_candidates_while_old_frontier_is_live() {
        let mut unlimited = ProbabilityLimits::unlimited();
        unlimited.max_estimated_memory_bytes = Some(u64::MAX);
        let successful = stage_at_limit(u64::MAX).unwrap();
        assert_eq!(successful.len(), 2);

        // The operation's observed peak includes the simultaneously live source
        // frontier, candidate row capacity, cloned value vectors, and weights.
        // Re-run with that exact peak minus one; the transition must reject
        // rather than accounting only for the destination frontier.
        let peak = {
            let mut tracker =
                ProbabilityTracker::new(unlimited, ProbabilityControl::new()).unwrap();
            let mut owner = MemoryOwner::new();
            owner
                .replace(MemorySlot::External, 32, &mut tracker)
                .unwrap();
            let mut states = Vec::new();
            states.try_reserve_exact(1).unwrap();
            let mut values = Vec::new();
            values.try_reserve_exact(1).unwrap();
            values.push(2);
            let state = OrderedState {
                values,
                weight: BigInt::one(),
                draw_exponent: 1,
                root_count: 0,
                pending: false,
            };
            owner
                .replace(
                    MemorySlot::FrontierRows,
                    vector_storage_estimate::<OrderedState>(states.capacity()).unwrap(),
                    &mut tracker,
                )
                .unwrap();
            owner
                .replace(
                    MemorySlot::FrontierPayload,
                    state_payload_memory(&state).unwrap(),
                    &mut tracker,
                )
                .unwrap();
            states.push(state);
            let raw_faces = vec![(1, BigInt::one()), (2, BigInt::one())];
            owner
                .replace(
                    MemorySlot::RawFaceRows,
                    vector_storage_estimate::<(i128, BigInt)>(raw_faces.capacity()).unwrap(),
                    &mut tracker,
                )
                .unwrap();
            let raw_payload = raw_faces
                .iter()
                .map(|(_, weight)| bigint_payload_estimate(weight.bits()).unwrap())
                .sum();
            owner
                .replace(MemorySlot::RawFacePayload, raw_payload, &mut tracker)
                .unwrap();
            let _ = apply_explosion_stage(
                states,
                &raw_faces,
                Condition::new(Comparison::Equal, 2),
                1,
                &mut owner,
                &mut tracker,
            )
            .unwrap();
            tracker.usage().peak_estimated_memory_bytes
        };
        assert!(peak > 32);
        assert!(matches!(
            stage_at_limit(peak - 1),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit,
                attempted,
            }) if limit == peak - 1 && attempted == peak
        ));
        assert_eq!(stage_at_limit(peak).unwrap().len(), 2);
    }
}
