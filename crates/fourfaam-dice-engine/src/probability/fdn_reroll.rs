//! Exact finite FDN reroll analysis.
//!
//! Without selection, each physical die is transformed independently in
//! written modifier order. Reroll/selection compositions use the ordered state
//! frontier so survivor order and changing active cardinality remain exact.
//! Once-only replacements use the original face set; recursive replacements
//! use its exact conditional nonmatching-slot distribution. The resulting
//! weighted single-die distribution is then reduced by a count convolution or
//! by a checked sum convolution when every ordering is safe (or all values have
//! one sign). Canonical runtime replacement ordering is never treated as iid
//! when checked prefix sums could depend on that ordering.

use alloc::vec::Vec;
use core::mem;

use num_traits::{One, Zero};

use crate::exact::ExactRational;
use crate::fdn::{
    Condition, DicePool, ExpressionProblem, FaceBound, FdnError, NodeId, NonTerminatingModifier,
    PoolFaces, PoolModifier, RerollMode,
};

use super::budget::{bigint_payload_estimate, rational_storage_estimate, vector_storage_estimate};
use super::universal::{uniform_integer_count_probability, uniform_integer_sum_weighted};
use super::{
    BigInt, ExactProbability, FinitePmf, ProbabilityError, ProbabilityTracker, fallible_sort_by,
    fdn_finite::{integer_count_support_to_scalar, integer_pool_support_to_scalar},
};

/// Analyze a validated pool with face bounds, rerolls, and optional terminal
/// counts. Reroll/selection compositions use an ordered frontier; explosions
/// are rejected before this function is entered.
pub(super) fn analyze_pool(
    pool: &DicePool,
    node: NodeId,
    slots_memory: u64,
    retained_pmf_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let external_memory = slots_memory.checked_add(retained_pmf_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "counting retained FDN reroll inputs",
        },
    )?;
    tracker.replace_live_memory_floor(external_memory)?;

    let (face_count, face_count_usize) = physical_face_count(&pool.faces)?;
    let raw_faces = collect_physical_faces(&pool.faces, face_count_usize, tracker)?;
    let mut has_selection = false;
    for modifier in &pool.modifiers {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        has_selection |= matches!(
            modifier,
            PoolModifier::KeepHighest(_)
                | PoolModifier::KeepLowest(_)
                | PoolModifier::DropHighest(_)
                | PoolModifier::DropLowest(_)
        );
    }
    if has_selection {
        let support = super::fdn_reroll_ordered::analyze_ordered_mixed(
            pool,
            &raw_faces,
            face_count,
            node,
            external_memory,
            tracker,
        )?;
        drop(raw_faces);
        return integer_pool_support_to_scalar(support, slots_memory, retained_pmf_memory, tracker);
    }
    let mut current = clone_support(&raw_faces, tracker)?;
    let mut denominator = BigInt::from(face_count);
    tracker.check_bits(denominator.bits())?;
    observe_transform_memory(external_memory, &raw_faces, &current, &denominator, tracker)?;

    for (modifier_index, modifier) in pool.modifiers.iter().enumerate() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        match modifier {
            PoolModifier::FaceBound(bound) => {
                apply_face_bound(&mut current, *bound, tracker)?;
                observe_transform_memory(
                    external_memory,
                    &raw_faces,
                    &current,
                    &denominator,
                    tracker,
                )?;
            }
            PoolModifier::Reroll { mode, condition } => apply_reroll(
                &mut current,
                &raw_faces,
                &mut denominator,
                face_count,
                *mode,
                *condition,
                node,
                modifier_index,
                external_memory,
                tracker,
            )?,
            PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_) => {
                // Validation makes a count terminal.
            }
            _ => {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "unsupported modifier reached the finite reroll analyzer",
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
    if let Some(condition) = count_condition {
        let matching_weight = matching_weight(&current, condition, tracker)?;
        let probability = ExactProbability::new_raw(matching_weight, denominator);
        let (numerator_bits, denominator_bits) = tracker.check_rational(&probability)?;
        let probability_memory = rational_storage_estimate(numerator_bits, denominator_bits)?;
        drop((current, raw_faces));
        let probability_floor = external_memory.checked_add(probability_memory).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "retaining FDN reroll count probability memory",
            },
        )?;
        tracker.replace_live_memory_floor(probability_floor)?;
        let support = uniform_integer_count_probability(pool.count, &probability, tracker)?;
        // The borrowed probability remains live throughout the binomial phases;
        // drop it before the integer support is converted to the scalar PMF.
        drop(probability);
        tracker.replace_live_memory_floor(external_memory)?;
        integer_count_support_to_scalar(support, slots_memory, retained_pmf_memory, tracker)
    } else if !sum_order_is_independent(pool.count, &current)? {
        drop(current);
        drop(denominator);
        tracker.replace_live_memory_floor(external_memory)?;
        let support = super::fdn_reroll_ordered::analyze_ordered_sum(
            pool,
            &raw_faces,
            face_count,
            node,
            external_memory,
            tracker,
        )?;
        drop(raw_faces);
        integer_pool_support_to_scalar(support, slots_memory, retained_pmf_memory, tracker)
    } else {
        drop(raw_faces);
        drop(denominator);
        tracker.replace_live_memory_floor(external_memory)?;
        let support = uniform_integer_sum_weighted(pool.count, current, tracker)?;
        integer_pool_support_to_scalar(support, slots_memory, retained_pmf_memory, tracker)
    }
}

fn physical_face_count(faces: &PoolFaces) -> Result<(u64, usize), ProbabilityError> {
    let count = faces
        .face_count()
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "converting FDN physical face count to u64",
        })?;
    let count_usize = usize::try_from(count).map_err(|_| ProbabilityError::ArithmeticOverflow {
        operation: "converting FDN physical face count to usize",
    })?;
    if count_usize == 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "validated FDN pool has no physical faces",
        });
    }
    Ok((count, count_usize))
}

/// Build the physical face support with its exact slot multiplicities.
fn collect_physical_faces(
    faces: &PoolFaces,
    face_count: usize,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<(i128, BigInt)>, ProbabilityError> {
    tracker.check_intermediate_states(face_count)?;
    let count = u64::try_from(face_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
        operation: "converting FDN physical face count for work accounting",
    })?;
    tracker.charge_operations(count)?;

    let inline = vector_storage_estimate::<(i128, BigInt)>(face_count)?;
    let payload = bigint_payload_estimate(1)?.checked_mul(count).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating physical FDN face weights",
        },
    )?;
    tracker.preflight_working_memory(inline.checked_add(payload).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating physical FDN face support",
        },
    )?)?;
    let mut support = Vec::new();
    support
        .try_reserve_exact(face_count)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "physical FDN reroll faces",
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
            description: "FDN face iterator length disagrees with physical face count",
        });
    }
    observe_weighted_support(&support, tracker)?;
    sort_and_aggregate(&mut support, tracker)?;
    tracker.check_distribution_entries(support.len())?;
    observe_weighted_support(&support, tracker)?;
    Ok(support)
}

fn clone_support(
    support: &Vec<(i128, BigInt)>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<(i128, BigInt)>, ProbabilityError> {
    let source_memory = weighted_support_memory(support, support.capacity(), tracker)?;
    tracker.observe_live_memory(source_memory)?;
    let source_inline = vector_storage_estimate::<(i128, BigInt)>(support.capacity())?;
    let clone_inline_requested = vector_storage_estimate::<(i128, BigInt)>(support.len())?;
    let clone_payload =
        source_memory
            .checked_sub(source_inline)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating FDN reroll clone payloads",
            })?;
    tracker.preflight_working_memory(clone_payload.checked_add(clone_inline_requested).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "preflighting FDN reroll clone support",
        },
    )?)?;
    let mut cloned = Vec::new();
    cloned
        .try_reserve_exact(support.len())
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "FDN reroll single-die support",
        })?;
    let clone_inline_actual = vector_storage_estimate::<(i128, BigInt)>(cloned.capacity())?;
    let clone_working_memory = clone_payload.checked_add(clone_inline_actual).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "reconciling FDN reroll clone capacity",
        },
    )?;
    tracker.preflight_working_memory(clone_working_memory)?;
    tracker.observe_live_memory(source_memory.checked_add(clone_working_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "accounting simultaneous FDN reroll clone buffers",
        },
    )?)?;
    for (value, weight) in support {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        cloned.push((*value, weight.clone()));
    }
    let clone_memory = weighted_support_memory(&cloned, cloned.capacity(), tracker)?;
    tracker.observe_live_memory(source_memory.checked_add(clone_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating cloned FDN reroll support",
        },
    )?)?;
    Ok(cloned)
}

fn apply_face_bound(
    support: &mut Vec<(i128, BigInt)>,
    bound: FaceBound,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    for (value, _) in support.iter_mut() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        *value = match bound {
            FaceBound::Minimum(minimum) => (*value).max(minimum),
            FaceBound::Maximum(maximum) => (*value).min(maximum),
        };
    }
    sort_and_aggregate(support, tracker)?;
    tracker.check_distribution_entries(support.len())?;
    observe_weighted_support(support, tracker)
}

#[allow(clippy::too_many_arguments)]
fn apply_reroll(
    current: &mut Vec<(i128, BigInt)>,
    raw_faces: &Vec<(i128, BigInt)>,
    denominator: &mut BigInt,
    physical_face_count: u64,
    mode: RerollMode,
    condition: Condition,
    node: NodeId,
    modifier_index: usize,
    external_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let matching = matching_weight(current, condition, tracker)?;
    // An unreachable trigger performs no draw, even when recursive replacements
    // would otherwise have no terminating face.
    if matching.is_zero() {
        return Ok(());
    }

    let scale = match mode {
        RerollMode::Once => BigInt::from(physical_face_count),
        RerollMode::Recursive => {
            let nonmatching = raw_nonmatching_weight(raw_faces, condition, tracker)?;
            if nonmatching.is_zero() {
                return Err(nonterminating_reroll(node, modifier_index));
            }
            nonmatching
        }
    };
    let next_denominator = multiply_bigints(denominator, &scale, tracker)?;
    let capacity =
        current
            .len()
            .checked_add(raw_faces.len())
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "sizing FDN reroll transformed support",
            })?;
    tracker.check_intermediate_states(capacity)?;
    let coefficient_bits = next_denominator.bits().max(1);
    tracker.check_bits(coefficient_bits)?;
    let requested_candidate_memory =
        candidate_storage::<(i128, BigInt)>(capacity, coefficient_bits)?;
    let denominator_memory = bigint_payload_estimate(next_denominator.bits())?;
    let old_current_memory = weighted_support_memory(current, current.capacity(), tracker)?;
    let raw_memory = weighted_support_memory(raw_faces, raw_faces.capacity(), tracker)?;
    let old_denominator_memory = bigint_payload_estimate(denominator.bits())?;
    let old_memory = old_current_memory
        .checked_add(raw_memory)
        .and_then(|bytes| bytes.checked_add(old_denominator_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating live FDN reroll inputs",
        })?;
    tracker.observe_live_memory(old_memory)?;
    tracker.preflight_working_memory(
        requested_candidate_memory
            .checked_add(denominator_memory)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting FDN reroll result memory",
            })?,
    )?;
    let mut next = Vec::new();
    next.try_reserve_exact(capacity)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "FDN reroll transformed support",
        })?;
    let candidate_memory = candidate_storage::<(i128, BigInt)>(next.capacity(), coefficient_bits)?;
    let candidate_working_memory = candidate_memory.checked_add(denominator_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "reconciling FDN reroll result capacity",
        },
    )?;
    tracker.preflight_working_memory(candidate_working_memory)?;
    tracker.observe_live_memory(old_memory.checked_add(candidate_working_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "accounting simultaneous FDN reroll candidate buffers",
        },
    )?)?;

    for (value, weight) in current.iter() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if !condition.comparison.matches(*value, condition.value) {
            next.push((*value, multiply_bigints(weight, &scale, tracker)?));
        }
    }
    for (value, raw_weight) in raw_faces {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if mode == RerollMode::Recursive && condition.comparison.matches(*value, condition.value) {
            continue;
        }
        next.push((*value, multiply_bigints(&matching, raw_weight, tracker)?));
    }

    sort_and_aggregate(&mut next, tracker)?;
    tracker.check_distribution_entries(next.len())?;
    let total = total_weight(&next, tracker)?;
    if total != next_denominator {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "FDN reroll transformed weights do not match their denominator",
        });
    }
    let next_memory = weighted_support_memory(&next, next.capacity(), tracker)?;
    let simultaneous_memory = old_current_memory
        .checked_add(raw_memory)
        .and_then(|bytes| bytes.checked_add(old_denominator_memory))
        .and_then(|bytes| bytes.checked_add(next_memory))
        .and_then(|bytes| bytes.checked_add(denominator_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "accounting FDN reroll transformed support",
        })?;
    tracker.observe_live_memory(simultaneous_memory)?;

    let previous = mem::replace(current, next);
    drop(previous);
    *denominator = next_denominator;
    observe_transform_memory(external_memory, raw_faces, current, denominator, tracker)
}

fn raw_nonmatching_weight(
    raw_faces: &[(i128, BigInt)],
    condition: Condition,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    let mut total = BigInt::zero();
    for (value, weight) in raw_faces {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if !condition.comparison.matches(*value, condition.value) {
            total = add_bigints(&total, weight, tracker)?;
        }
    }
    Ok(total)
}

fn matching_weight(
    support: &[(i128, BigInt)],
    condition: Condition,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    let mut matching = BigInt::zero();
    for (value, weight) in support {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if condition.comparison.matches(*value, condition.value) {
            matching = add_bigints(&matching, weight, tracker)?;
        }
    }
    Ok(matching)
}

fn sum_order_is_independent(
    count: u64,
    support: &[(i128, BigInt)],
) -> Result<bool, ProbabilityError> {
    // Every reroll support is sorted and aggregated, so its endpoints are the
    // first and last rows; do not make an unmetered linear bounds scan here.
    let bounds = support
        .first()
        .zip(support.last())
        .map(|((minimum, _), (maximum, _))| (*minimum, *maximum));
    let Some((minimum, maximum)) = bounds else {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "transformed FDN reroll support is empty",
        });
    };
    if count <= 1 || minimum >= 0 || maximum <= 0 {
        return Ok(true);
    }
    let active = i128::from(count);
    let positive_safe = maximum.max(0).checked_mul(active).is_some();
    let negative_safe = minimum.min(0).checked_mul(active).is_some();
    Ok(positive_safe && negative_safe)
}

pub(super) fn nonterminating_reroll(node: NodeId, modifier_index: usize) -> ProbabilityError {
    ProbabilityError::Expression(FdnError::InvalidExpression {
        node: Some(node),
        problem: ExpressionProblem::ProvenNonTermination {
            modifier_index,
            modifier: NonTerminatingModifier::RecursiveReroll,
        },
    })
}

fn sort_and_aggregate(
    support: &mut Vec<(i128, BigInt)>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    fallible_sort_by(
        &mut support[..],
        |left, right| left.0.cmp(&right.0),
        tracker,
    )?;
    let mut read = 0;
    let mut write = 0;
    while read < support.len() {
        tracker.checkpoint()?;
        let value = support[read].0;
        let mut weight = mem::take(&mut support[read].1);
        read += 1;
        while read < support.len() && support[read].0 == value {
            tracker.checkpoint()?;
            let next = mem::take(&mut support[read].1);
            weight = add_bigints(&weight, &next, tracker)?;
            read += 1;
        }
        support[write] = (value, weight);
        write += 1;
    }
    support.truncate(write);
    Ok(())
}

pub(super) fn add_bigints(
    left: &BigInt,
    right: &BigInt,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    tracker.checkpoint()?;
    tracker.charge_operations(1)?;
    let upper_bits = left.bits().max(right.bits()).checked_add(1).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "preflighting FDN reroll weight addition",
        },
    )?;
    tracker.preflight_working_memory(
        bigint_payload_estimate(upper_bits)?.checked_mul(2).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating FDN reroll weight addition",
            },
        )?,
    )?;
    let result = left + right;
    tracker.check_bits(result.bits())?;
    Ok(result)
}

pub(super) fn multiply_bigints(
    left: &BigInt,
    right: &BigInt,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    tracker.checkpoint()?;
    tracker.charge_operations(1)?;
    let upper_bits =
        left.bits()
            .checked_add(right.bits())
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting FDN reroll weight multiplication",
            })?;
    tracker.preflight_working_memory(
        bigint_payload_estimate(upper_bits)?.checked_mul(3).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating FDN reroll weight multiplication",
            },
        )?,
    )?;
    let result = left * right;
    tracker.check_bits(result.bits())?;
    Ok(result)
}

pub(super) fn total_weight(
    support: &[(i128, BigInt)],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    let mut total = BigInt::zero();
    for (_, weight) in support {
        total = add_bigints(&total, weight, tracker)?;
    }
    Ok(total)
}

fn observe_transform_memory(
    external_memory: u64,
    raw_faces: &Vec<(i128, BigInt)>,
    current: &Vec<(i128, BigInt)>,
    denominator: &BigInt,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let raw_memory = weighted_support_memory(raw_faces, raw_faces.capacity(), tracker)?;
    let current_memory = weighted_support_memory(current, current.capacity(), tracker)?;
    let support_memory = raw_memory
        .checked_add(current_memory)
        .and_then(|bytes| bytes.checked_add(bigint_payload_estimate(denominator.bits()).ok()?))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating live FDN reroll supports",
        })?;
    tracker.replace_live_memory_floor(external_memory)?;
    tracker.observe_live_memory(support_memory)
}

fn observe_weighted_support(
    support: &Vec<(i128, BigInt)>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let support_memory = weighted_support_memory(support, support.capacity(), tracker)?;
    tracker.observe_live_memory(support_memory)
}

pub(super) fn weighted_support_memory(
    support: &[(i128, BigInt)],
    capacity: usize,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<u64, ProbabilityError> {
    let mut bytes = vector_storage_estimate::<(i128, BigInt)>(capacity)?;
    for (_, weight) in support {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        bytes = bytes
            .checked_add(bigint_payload_estimate(weight.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating FDN reroll weight storage",
            })?;
    }
    Ok(bytes)
}

fn candidate_storage<T>(capacity: usize, maximum_bits: u64) -> Result<u64, ProbabilityError> {
    let inline = vector_storage_estimate::<T>(capacity)?;
    let payload = bigint_payload_estimate(maximum_bits)?
        .checked_mul(
            u64::try_from(capacity).map_err(|_| ProbabilityError::ArithmeticOverflow {
                operation: "converting FDN reroll candidate count",
            })?,
        )
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN reroll candidate coefficient storage",
        })?;
    inline
        .checked_add(payload)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN reroll candidate storage",
        })
}
