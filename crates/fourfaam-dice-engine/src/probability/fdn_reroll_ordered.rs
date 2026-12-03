//! Exact ordered-state fallback for FDN reroll sums whose checked prefix
//! arithmetic depends on canonical replacement order.
//!
//! States are ordered active value vectors with exact integer history weights.
//! Each modifier maps the frontier, then identical ordered vectors are
//! coalesced. The frontier is budgeted before allocation and transition work;
//! it can grow to the number of distinct reachable ordered states (up to raw
//! histories), so state, operation, bit, memory, cancellation, and deadline
//! limits remain essential.

use alloc::vec::Vec;
use core::mem;
use num_traits::{One, Zero};

use crate::fdn::{Condition, DicePool, FaceBound, NodeId, PoolModifier, RerollMode};

use super::budget::{bigint_payload_estimate, vector_storage_estimate};
use super::fdn_reroll::{
    add_bigints, multiply_bigints, nonterminating_reroll, weighted_support_memory,
};
use super::fdn_selection::{OrderedSelectionScratch, apply_ordered_selection};
use super::{
    BigInt, ExactProbability, FinitePmf, ProbabilityError, ProbabilityTracker,
    fallible_sort_by_checked,
};

type OrderedRow = (Vec<i128>, BigInt);
type OrderedSupport = Vec<OrderedRow>;

/// Analyze finite reroll and keep/drop compositions using an ordered frontier.
/// Selection changes the active cardinality, so each reroll transition scales
/// its common denominator by the current validated survivor count.
pub(super) fn analyze_ordered_mixed(
    pool: &DicePool,
    raw_faces: &Vec<(i128, BigInt)>,
    physical_face_count: u64,
    node: NodeId,
    external_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<Option<i128>>, ProbabilityError> {
    if raw_faces.is_empty() {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "mixed ordered FDN input has no physical face values",
        });
    }
    let mut active_count =
        usize::try_from(pool.count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting mixed ordered FDN initial pool count",
        })?;
    if active_count == 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "validated mixed ordered FDN pool is empty",
        });
    }

    tracker.replace_live_memory_floor(external_memory)?;
    let raw_memory = weighted_support_memory(raw_faces, raw_faces.capacity(), tracker)?;
    tracker.observe_live_memory(raw_memory)?;
    let mut denominator = integer_power(&BigInt::from(physical_face_count), pool.count, tracker)?;
    let denominator_memory = bigint_payload_estimate(denominator.bits())?;
    tracker.observe_live_memory(raw_memory.checked_add(denominator_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating mixed ordered FDN initial denominator",
        },
    )?)?;

    let mut states = initial_product(
        raw_faces,
        active_count,
        &denominator,
        raw_memory,
        denominator_memory,
        tracker,
    )?;
    tracker.check_distribution_entries(states.len())?;
    let mut state_memory = ordered_support_memory(&states, tracker)?;
    tracker.observe_live_memory(
        raw_memory
            .checked_add(state_memory)
            .and_then(|bytes| bytes.checked_add(denominator_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating initial mixed ordered FDN frontier",
            })?,
    )?;

    let mut selection_scratch = None;
    let mut selection_scratch_memory = 0_u64;
    for (modifier_index, modifier) in pool.modifiers.iter().enumerate() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        match modifier {
            PoolModifier::FaceBound(bound) => {
                apply_bound(&mut states, *bound, raw_memory, &denominator, tracker)?;
                state_memory = ordered_support_memory(&states, tracker)?;
                observe_mixed_frontier(
                    raw_memory,
                    state_memory,
                    &denominator,
                    selection_scratch_memory,
                    tracker,
                )?;
            }
            PoolModifier::KeepHighest(_)
            | PoolModifier::KeepLowest(_)
            | PoolModifier::DropHighest(_)
            | PoolModifier::DropLowest(_) => {
                if selection_scratch.is_none() {
                    let scratch = OrderedSelectionScratch::new(
                        u64::try_from(active_count).map_err(|_| {
                            ProbabilityError::ArithmeticOverflow {
                                operation: "converting mixed FDN selection scratch count",
                            }
                        })?,
                        tracker,
                    )?;
                    selection_scratch_memory = scratch.memory()?;
                    tracker.observe_live_memory(
                        raw_memory
                            .checked_add(state_memory)
                            .and_then(|bytes| {
                                bytes.checked_add(bigint_payload_estimate(denominator.bits()).ok()?)
                            })
                            .and_then(|bytes| bytes.checked_add(selection_scratch_memory))
                            .ok_or(ProbabilityError::ArithmeticOverflow {
                                operation: "retaining mixed FDN selection scratch",
                            })?,
                    )?;
                    selection_scratch = Some(scratch);
                }
                let scratch =
                    selection_scratch
                        .as_mut()
                        .ok_or(ProbabilityError::AnalysisInvariant {
                            description: "mixed FDN selection scratch was not initialized",
                        })?;
                for (values, _) in &mut states {
                    tracker.checkpoint()?;
                    apply_ordered_selection(values, modifier, scratch, tracker)?;
                }
                active_count = selected_active_count(active_count, modifier)?;
                states = sort_and_aggregate(mem::take(&mut states), tracker)?;
                tracker.check_distribution_entries(states.len())?;
                let total = ordered_total_weight(&states, tracker)?;
                if total != denominator {
                    return Err(ProbabilityError::AnalysisInvariant {
                        description: "mixed FDN selection changed total history weight",
                    });
                }
                state_memory = ordered_support_memory(&states, tracker)?;
                observe_mixed_frontier(
                    raw_memory,
                    state_memory,
                    &denominator,
                    selection_scratch_memory,
                    tracker,
                )?;
            }
            PoolModifier::Reroll { mode, condition } => {
                apply_mixed_reroll(
                    &mut states,
                    raw_faces,
                    active_count,
                    physical_face_count,
                    &mut denominator,
                    *mode,
                    *condition,
                    node,
                    modifier_index,
                    raw_memory,
                    selection_scratch_memory,
                    tracker,
                )?;
                state_memory = ordered_support_memory(&states, tracker)?;
            }
            PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_) => {
                // The validated count is terminal and is applied at scoring time.
            }
            _ => {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "unsupported modifier reached mixed ordered FDN analysis",
                });
            }
        }
        for (values, _) in &states {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            if values.len() != active_count {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "mixed ordered FDN transition changed validated survivor count",
                });
            }
        }
    }

    // Scratch is no longer live while the PMF builder overlaps the frontier.
    drop(selection_scratch);
    state_memory = ordered_support_memory(&states, tracker)?;
    let denominator_memory = bigint_payload_estimate(denominator.bits())?;
    let final_frontier_memory = raw_memory
        .checked_add(state_memory)
        .and_then(|bytes| bytes.checked_add(denominator_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating final mixed ordered FDN frontier",
        })?;
    tracker.observe_live_memory(final_frontier_memory)?;
    let generated_live_floor = external_memory.checked_add(final_frontier_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "retaining mixed ordered FDN generator inputs",
        },
    )?;
    tracker.replace_live_memory_floor(generated_live_floor)?;

    let count_condition = pool.modifiers.last().and_then(|modifier| match modifier {
        PoolModifier::CountSuccess(condition) | PoolModifier::CountFailure(condition) => {
            Some(*condition)
        }
        _ => None,
    });
    let mut index = 0_usize;
    let scored = FinitePmf::try_new_generated_with_tracker(
        move |tracker| {
            let Some((values, weight)) = states.get(index) else {
                return Ok(None);
            };
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let result = if let Some(condition) = count_condition {
                let mut count = 0_u64;
                for value in values {
                    tracker.checkpoint()?;
                    tracker.charge_operations(1)?;
                    if condition.comparison.matches(*value, condition.value) {
                        count =
                            count
                                .checked_add(1)
                                .ok_or(ProbabilityError::ArithmeticOverflow {
                                    operation: "counting mixed ordered FDN terminal matches",
                                })?;
                    }
                }
                Some(i128::from(count))
            } else {
                let mut sum = 0_i128;
                let mut result = Some(0_i128);
                for value in values {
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
            let mass_memory =
                super::budget::rational_storage_estimate(weight.bits(), denominator.bits())?;
            tracker.preflight_working_memory(mass_memory)?;
            tracker.checkpoint()?;
            tracker.charge_operations(2)?;
            let mass = ExactProbability::new_raw(weight.clone(), denominator.clone());
            index = index
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "advancing mixed ordered FDN score rows",
                })?;
            Ok(Some((result, mass)))
        },
        ExactProbability::zero(),
        tracker,
    )?;

    tracker.replace_live_memory_floor(external_memory.checked_add(raw_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "retaining mixed ordered FDN raw input support",
        },
    )?)?;
    Ok(scored)
}

fn selected_active_count(
    active_count: usize,
    modifier: &PoolModifier,
) -> Result<usize, ProbabilityError> {
    let requested = match modifier {
        PoolModifier::KeepHighest(count)
        | PoolModifier::KeepLowest(count)
        | PoolModifier::DropHighest(count)
        | PoolModifier::DropLowest(count) => {
            usize::try_from(*count).map_err(|_| ProbabilityError::ArithmeticOverflow {
                operation: "converting mixed FDN selection count",
            })?
        }
        _ => {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "non-selection modifier reached mixed FDN cardinality update",
            });
        }
    };
    match modifier {
        PoolModifier::KeepHighest(_) | PoolModifier::KeepLowest(_) => {
            if requested > active_count {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "validated mixed FDN keep count exceeds current pool",
                });
            }
            Ok(requested)
        }
        PoolModifier::DropHighest(_) | PoolModifier::DropLowest(_) => active_count
            .checked_sub(requested)
            .ok_or(ProbabilityError::AnalysisInvariant {
                description: "validated mixed FDN drop count exceeds current pool",
            }),
        _ => Err(ProbabilityError::AnalysisInvariant {
            description: "non-selection modifier reached mixed FDN cardinality update",
        }),
    }
}

fn observe_mixed_frontier(
    raw_memory: u64,
    state_memory: u64,
    denominator: &BigInt,
    selection_scratch_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let bytes = raw_memory
        .checked_add(state_memory)
        .and_then(|bytes| bytes.checked_add(bigint_payload_estimate(denominator.bits()).ok()?))
        .and_then(|bytes| bytes.checked_add(selection_scratch_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating mixed ordered FDN frontier storage",
        })?;
    tracker.observe_live_memory(bytes)
}

/// Estimate the mixed reroll's persistent inputs plus any live integer stages.
/// The tracked frontier is not replaced until every temporary stage and output
/// denominator has either been consumed or dropped.
fn mixed_reroll_live_memory(
    raw_memory: u64,
    state_memory: u64,
    denominator_memory: u64,
    replacement_memory: u64,
    selection_scratch_memory: u64,
    live_integers: &[&BigInt],
) -> Result<u64, ProbabilityError> {
    let mut bytes = raw_memory
        .checked_add(state_memory)
        .and_then(|bytes| bytes.checked_add(denominator_memory))
        .and_then(|bytes| bytes.checked_add(replacement_memory))
        .and_then(|bytes| bytes.checked_add(selection_scratch_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating mixed ordered FDN reroll inputs",
        })?;
    for value in live_integers {
        bytes = bytes
            .checked_add(bigint_payload_estimate(value.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating mixed ordered FDN reroll integer stages",
            })?;
    }
    Ok(bytes)
}

/// Replay a fixed-cardinality reroll/bound pool while retaining active order,
/// then emit weighted pool sums. Called only when the marginal iid sum
/// reduction cannot prove all checked prefixes safe and no terminal count is
/// present.
pub(super) fn analyze_ordered_sum(
    pool: &DicePool,
    raw_faces: &Vec<(i128, BigInt)>,
    physical_face_count: u64,
    node: NodeId,
    external_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<Option<i128>>, ProbabilityError> {
    if raw_faces.is_empty() {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "ordered FDN reroll input has no physical face values",
        });
    }
    let pool_count =
        usize::try_from(pool.count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting ordered FDN pool count to usize",
        })?;
    if pool_count == 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "validated ordered FDN reroll pool is empty",
        });
    }

    tracker.replace_live_memory_floor(external_memory)?;
    let raw_memory = weighted_support_memory(raw_faces, raw_faces.capacity(), tracker)?;
    tracker.observe_live_memory(raw_memory)?;
    let mut denominator = integer_power(&BigInt::from(physical_face_count), pool.count, tracker)?;
    let denominator_memory = bigint_payload_estimate(denominator.bits())?;
    tracker.observe_live_memory(raw_memory.checked_add(denominator_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating ordered FDN initial denominator storage",
        },
    )?)?;

    let mut states = initial_product(
        raw_faces,
        pool_count,
        &denominator,
        raw_memory,
        denominator_memory,
        tracker,
    )?;
    tracker.check_distribution_entries(states.len())?;
    let state_memory = ordered_support_memory(&states, tracker)?;
    tracker.observe_live_memory(
        raw_memory
            .checked_add(state_memory)
            .and_then(|bytes| bytes.checked_add(denominator_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating initial ordered FDN frontier",
            })?,
    )?;

    for (modifier_index, modifier) in pool.modifiers.iter().enumerate() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        match modifier {
            PoolModifier::FaceBound(bound) => {
                apply_bound(&mut states, *bound, raw_memory, &denominator, tracker)?
            }
            PoolModifier::Reroll { mode, condition } => apply_reroll(
                &mut states,
                raw_faces,
                pool_count,
                physical_face_count,
                &mut denominator,
                *mode,
                *condition,
                node,
                modifier_index,
                raw_memory,
                tracker,
            )?,
            PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_) => {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "terminal FDN count reached ordered sum fallback",
                });
            }
            _ => {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "unsupported modifier reached ordered FDN reroll fallback",
                });
            }
        }
    }

    let state_memory = ordered_support_memory(&states, tracker)?;
    let denominator_memory = bigint_payload_estimate(denominator.bits())?;
    let final_frontier_memory = raw_memory
        .checked_add(state_memory)
        .and_then(|bytes| bytes.checked_add(denominator_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating final ordered FDN frontier",
        })?;
    tracker.observe_live_memory(final_frontier_memory)?;

    // The generated PMF builder resets its local live estimate as its input
    // rows are accumulated. The ordered states and denominator stay captured
    // by the generator throughout that work, so retain their full live set as
    // a persistent floor, together with the borrowed raw support.
    let generated_live_floor = external_memory.checked_add(final_frontier_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "retaining ordered FDN generator inputs",
        },
    )?;
    tracker.replace_live_memory_floor(generated_live_floor)?;

    let mut index = 0_usize;
    let scored = FinitePmf::try_new_generated_with_tracker(
        move |tracker| {
            let Some((values, weight)) = states.get(index) else {
                return Ok(None);
            };
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let mut sum = 0_i128;
            let mut result = Some(0_i128);
            for value in values {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                let Some(next) = sum.checked_add(*value) else {
                    result = None;
                    break;
                };
                sum = next;
            }
            if result.is_some() {
                result = Some(sum);
            }
            let mass_memory =
                super::budget::rational_storage_estimate(weight.bits(), denominator.bits())?;
            tracker.preflight_working_memory(mass_memory)?;
            tracker.checkpoint()?;
            tracker.charge_operations(2)?;
            let mass = ExactProbability::new_raw(weight.clone(), denominator.clone());
            index = index
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "advancing ordered FDN final score rows",
                })?;
            Ok(Some((result, mass)))
        },
        ExactProbability::zero(),
        tracker,
    )?;

    // The generator (and therefore its captured frontier and denominator) has
    // been dropped. The raw face support is still borrowed by the outer reroll
    // analyzer until it drops that support after this call returns.
    let raw_live_floor =
        external_memory
            .checked_add(raw_memory)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "retaining ordered FDN raw input support",
            })?;
    tracker.replace_live_memory_floor(raw_live_floor)?;
    Ok(scored)
}

fn initial_product(
    raw_faces: &[(i128, BigInt)],
    pool_count: usize,
    denominator: &BigInt,
    raw_memory: u64,
    denominator_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<OrderedSupport, ProbabilityError> {
    let state_count = checked_usize_power(raw_faces.len(), pool_count, tracker)?;
    tracker.check_intermediate_states(state_count)?;
    let state_count_u64 =
        u64::try_from(state_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting initial ordered FDN state count",
        })?;
    let pool_count_u64 =
        u64::try_from(pool_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting initial ordered FDN pool count",
        })?;
    let value_work = state_count_u64.checked_mul(pool_count_u64).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "precharging initial ordered FDN product traversal",
        },
    )?;
    tracker.charge_operations(value_work)?;

    let state_width = vector_storage_estimate::<i128>(pool_count)?;
    let outer_width = vector_storage_estimate::<OrderedRow>(state_count)?;
    let weight_width = bigint_payload_estimate(denominator.bits())?
        .checked_mul(state_count_u64)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating initial ordered FDN weights",
        })?;
    let inner_width =
        state_width
            .checked_mul(state_count_u64)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating initial ordered FDN states",
            })?;
    let requested = outer_width
        .checked_add(weight_width)
        .and_then(|bytes| bytes.checked_add(inner_width))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating initial ordered FDN frontier",
        })?;
    let scratch = vector_storage_estimate::<usize>(pool_count)?;
    tracker.preflight_working_memory(
        requested
            .checked_add(scratch)
            .and_then(|bytes| bytes.checked_add(denominator_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting initial ordered FDN frontier",
            })?,
    )?;

    let mut states = Vec::new();
    states
        .try_reserve_exact(state_count)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "initial ordered FDN reroll states",
        })?;
    let actual_outer = vector_storage_estimate::<OrderedRow>(states.capacity())?;
    tracker.observe_live_memory(
        raw_memory
            .checked_add(denominator_memory)
            .and_then(|bytes| bytes.checked_add(actual_outer))
            .and_then(|bytes| bytes.checked_add(inner_width))
            .and_then(|bytes| bytes.checked_add(weight_width))
            .and_then(|bytes| bytes.checked_add(scratch))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "accounting initial ordered FDN allocation",
            })?,
    )?;

    let mut positions = Vec::new();
    positions
        .try_reserve_exact(pool_count)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "initial ordered FDN product positions",
        })?;
    positions.resize(pool_count, 0_usize);
    let positions_memory = vector_storage_estimate::<usize>(positions.capacity())?;
    let mut actual_inner_width = 0_u64;
    for _ in 0..state_count {
        tracker.checkpoint()?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(pool_count)
            .map_err(|_| ProbabilityError::AllocationFailed {
                collection: "initial ordered FDN value state",
            })?;
        actual_inner_width = actual_inner_width
            .checked_add(vector_storage_estimate::<i128>(values.capacity())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "accounting initial ordered FDN value capacities",
            })?;
        let actual_scratch = positions_memory.max(scratch);
        tracker.observe_live_memory(
            raw_memory
                .checked_add(denominator_memory)
                .and_then(|bytes| bytes.checked_add(actual_outer))
                .and_then(|bytes| bytes.checked_add(inner_width.max(actual_inner_width)))
                .and_then(|bytes| bytes.checked_add(weight_width))
                .and_then(|bytes| bytes.checked_add(actual_scratch))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "reconciling initial ordered FDN allocations",
                })?,
        )?;
        let mut weight = BigInt::one();
        for position in &positions {
            tracker.checkpoint()?;
            let (value, face_weight) =
                raw_faces
                    .get(*position)
                    .ok_or(ProbabilityError::AnalysisInvariant {
                        description: "initial ordered FDN face position escaped support",
                    })?;
            values.push(*value);
            weight = multiply_bigints(&weight, face_weight, tracker)?;
        }
        states.push((values, weight));
        advance_product_positions(&mut positions, raw_faces.len(), tracker)?;
    }
    let states = sort_and_aggregate(states, tracker)?;
    tracker.check_distribution_entries(states.len())?;
    let total = ordered_total_weight(&states, tracker)?;
    if total != *denominator {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "initial ordered FDN weights disagree with denominator",
        });
    }
    Ok(states)
}

fn advance_product_positions(
    positions: &mut [usize],
    face_count: usize,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    for position in positions.iter_mut().rev() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        *position = position
            .checked_add(1)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "advancing initial ordered FDN product",
            })?;
        if *position < face_count {
            return Ok(());
        }
        *position = 0;
    }
    Ok(())
}

fn apply_bound(
    states: &mut OrderedSupport,
    bound: FaceBound,
    raw_memory: u64,
    denominator: &BigInt,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let mut work = 0_u64;
    for (values, _) in states.iter() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        work = work
            .checked_add(u64::try_from(values.len()).map_err(|_| {
                ProbabilityError::ArithmeticOverflow {
                    operation: "counting ordered FDN bound values",
                }
            })?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting ordered FDN bound work",
            })?;
    }
    tracker.check_intermediate_states(states.len())?;
    tracker.charge_operations(work)?;
    for (values, _) in states.iter_mut() {
        for value in values {
            tracker.checkpoint()?;
            *value = match bound {
                FaceBound::Minimum(minimum) => (*value).max(minimum),
                FaceBound::Maximum(maximum) => (*value).min(maximum),
            };
        }
    }
    *states = sort_and_aggregate(mem::take(states), tracker)?;
    tracker.check_distribution_entries(states.len())?;
    let state_memory = ordered_support_memory(states, tracker)?;
    tracker.observe_live_memory(
        raw_memory
            .checked_add(state_memory)
            .and_then(|bytes| bytes.checked_add(bigint_payload_estimate(denominator.bits()).ok()?))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating bounded ordered FDN frontier",
            })?,
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_mixed_reroll(
    states: &mut OrderedSupport,
    raw_faces: &[(i128, BigInt)],
    active_count: usize,
    physical_face_count: u64,
    denominator: &mut BigInt,
    mode: RerollMode,
    condition: Condition,
    node: NodeId,
    modifier_index: usize,
    raw_memory: u64,
    selection_scratch_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    tracker.checkpoint()?;
    let mut has_trigger = false;
    for (values, _) in states.iter() {
        tracker.checkpoint()?;
        for value in values {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            has_trigger |= condition.comparison.matches(*value, condition.value);
        }
    }
    if !has_trigger {
        // A zero-mass trigger is an exact no-op, including after selection has
        // emptied the active pool. Do not invent a denominator for no draws.
        return Ok(());
    }
    if active_count == 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "empty mixed ordered FDN pool has a reachable reroll trigger",
        });
    }

    let old_state_memory = ordered_support_memory(states, tracker)?;
    let old_denominator_memory = bigint_payload_estimate(denominator.bits())?;
    let input_memory = mixed_reroll_live_memory(
        raw_memory,
        old_state_memory,
        old_denominator_memory,
        0,
        selection_scratch_memory,
        &[],
    )?;
    tracker.observe_live_memory(input_memory)?;

    let replacement_capacity = raw_faces.len();
    let requested_replacement_memory = vector_storage_estimate::<usize>(replacement_capacity)?;
    tracker.preflight_working_memory(requested_replacement_memory)?;
    let mut replacement_positions = Vec::new();
    replacement_positions
        .try_reserve_exact(replacement_capacity)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "mixed ordered FDN replacement positions",
        })?;
    let replacement_memory = vector_storage_estimate::<usize>(replacement_positions.capacity())?;
    tracker.observe_live_memory(mixed_reroll_live_memory(
        raw_memory,
        old_state_memory,
        old_denominator_memory,
        replacement_memory,
        selection_scratch_memory,
        &[],
    )?)?;

    let mut scale = BigInt::zero();
    for (index, (value, weight)) in raw_faces.iter().enumerate() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if mode == RerollMode::Once || !condition.comparison.matches(*value, condition.value) {
            replacement_positions.push(index);
            scale = add_bigints(&scale, weight, tracker)?;
            tracker.observe_live_memory(mixed_reroll_live_memory(
                raw_memory,
                old_state_memory,
                old_denominator_memory,
                replacement_memory,
                selection_scratch_memory,
                &[&scale],
            )?)?;
        }
    }
    if scale.is_zero() {
        return Err(nonterminating_reroll(node, modifier_index));
    }
    if mode == RerollMode::Once && scale != BigInt::from(physical_face_count) {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "once-only mixed FDN reroll face weights disagree with face count",
        });
    }
    if replacement_positions.is_empty() {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "reachable mixed FDN reroll has no replacement slots",
        });
    }

    let active_count_u64 =
        u64::try_from(active_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting mixed FDN active count for reroll denominator",
        })?;
    let stage_scale = integer_power(&scale, active_count_u64, tracker)?;
    tracker.observe_live_memory(mixed_reroll_live_memory(
        raw_memory,
        old_state_memory,
        old_denominator_memory,
        replacement_memory,
        selection_scratch_memory,
        &[&scale, &stage_scale],
    )?)?;
    let next_denominator = multiply_bigints(denominator, &stage_scale, tracker)?;
    tracker.check_bits(next_denominator.bits())?;
    tracker.observe_live_memory(mixed_reroll_live_memory(
        raw_memory,
        old_state_memory,
        old_denominator_memory,
        replacement_memory,
        selection_scratch_memory,
        &[&scale, &stage_scale, &next_denominator],
    )?)?;
    drop(stage_scale);
    tracker.observe_live_memory(mixed_reroll_live_memory(
        raw_memory,
        old_state_memory,
        old_denominator_memory,
        replacement_memory,
        selection_scratch_memory,
        &[&scale, &next_denominator],
    )?)?;

    let candidate_count =
        count_transition_candidates(states, &replacement_positions, condition, tracker)?;
    tracker.check_intermediate_states(candidate_count)?;
    let candidate_count_u64 =
        u64::try_from(candidate_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting mixed ordered FDN reroll candidate count",
        })?;
    let active_count_u64 =
        u64::try_from(active_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting mixed ordered FDN reroll work count",
        })?;
    let work_per_candidate = active_count_u64
        .checked_mul(3)
        .and_then(|work| work.checked_add(1))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "precharging mixed ordered FDN reroll candidate work",
        })?;
    tracker.charge_operations(candidate_count_u64.checked_mul(work_per_candidate).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "precharging mixed ordered FDN reroll transition work",
        },
    )?)?;

    let candidate_memory =
        ordered_candidate_memory(candidate_count, active_count, next_denominator.bits())?;
    let transient_scratch_memory = vector_storage_estimate::<usize>(active_count)?
        .checked_add(vector_storage_estimate::<i128>(active_count)?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating mixed ordered FDN reroll scratch",
        })?;
    tracker.preflight_working_memory(
        candidate_memory
            .checked_add(transient_scratch_memory)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting mixed ordered FDN reroll output",
            })?,
    )?;

    let candidate_outer_requested = vector_storage_estimate::<OrderedRow>(candidate_count)?;
    let candidate_inner_requested = vector_storage_estimate::<i128>(active_count)?
        .checked_mul(candidate_count_u64)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating mixed ordered FDN nested candidate storage",
        })?;
    let mut next = Vec::new();
    next.try_reserve_exact(candidate_count)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "mixed ordered FDN reroll candidate states",
        })?;
    let actual_outer = vector_storage_estimate::<OrderedRow>(next.capacity())?;
    let outer_extra = actual_outer.saturating_sub(candidate_outer_requested);
    let new_denominator_memory = bigint_payload_estimate(next_denominator.bits())?;
    let transition_memory_base = raw_memory
        .checked_add(old_state_memory)
        .and_then(|bytes| bytes.checked_add(old_denominator_memory))
        .and_then(|bytes| bytes.checked_add(replacement_memory))
        .and_then(|bytes| bytes.checked_add(candidate_memory))
        .and_then(|bytes| bytes.checked_add(new_denominator_memory))
        .and_then(|bytes| bytes.checked_add(transient_scratch_memory))
        .and_then(|bytes| bytes.checked_add(selection_scratch_memory))
        .and_then(|bytes| bytes.checked_add(bigint_payload_estimate(scale.bits()).ok()?))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "accounting mixed ordered FDN reroll allocation",
        })?;
    tracker.observe_live_memory(transition_memory_base.checked_add(outer_extra).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "reconciling mixed ordered FDN candidate capacity",
        },
    )?)?;

    let mut actual_inner_total = 0_u64;
    let mut actual_transient_scratch_max = transient_scratch_memory;
    for (values, old_weight) in states.iter() {
        tracker.checkpoint()?;
        if values.len() != active_count {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "mixed ordered FDN reroll received an unexpected active count",
            });
        }
        let mut kept = Vec::new();
        kept.try_reserve_exact(active_count)
            .map_err(|_| ProbabilityError::AllocationFailed {
                collection: "mixed ordered FDN retained values",
            })?;
        let kept_capacity_memory = vector_storage_estimate::<i128>(kept.capacity())?;
        let requested_kept_memory = vector_storage_estimate::<i128>(active_count)?;
        tracker.observe_live_memory(
            transition_memory_base
                .checked_add(outer_extra)
                .and_then(|bytes| {
                    bytes.checked_add(kept_capacity_memory.saturating_sub(requested_kept_memory))
                })
                .and_then(|bytes| {
                    bytes.checked_add(actual_inner_total.saturating_sub(candidate_inner_requested))
                })
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "reconciling mixed ordered FDN retained capacity",
                })?,
        )?;
        let mut trigger_count = 0_usize;
        for value in values {
            tracker.checkpoint()?;
            if condition.comparison.matches(*value, condition.value) {
                trigger_count =
                    trigger_count
                        .checked_add(1)
                        .ok_or(ProbabilityError::ArithmeticOverflow {
                            operation: "counting mixed ordered FDN reroll triggers",
                        })?;
            } else {
                kept.push(*value);
            }
        }
        let branch_count =
            checked_usize_power(replacement_positions.len(), trigger_count, tracker)?;
        let mut choices = Vec::new();
        choices.try_reserve_exact(trigger_count).map_err(|_| {
            ProbabilityError::AllocationFailed {
                collection: "mixed ordered FDN replacement choices",
            }
        })?;
        let actual_scratch = vector_storage_estimate::<i128>(kept.capacity())?
            .checked_add(vector_storage_estimate::<usize>(choices.capacity())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "accounting mixed ordered FDN reroll scratch capacities",
            })?;
        actual_transient_scratch_max = actual_transient_scratch_max.max(actual_scratch);
        let scratch_extra = actual_transient_scratch_max.saturating_sub(transient_scratch_memory);
        tracker.observe_live_memory(
            transition_memory_base
                .checked_add(outer_extra)
                .and_then(|bytes| bytes.checked_add(scratch_extra))
                .and_then(|bytes| {
                    bytes.checked_add(actual_inner_total.saturating_sub(candidate_inner_requested))
                })
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "reconciling mixed ordered FDN reroll scratch capacities",
                })?,
        )?;
        choices.resize(trigger_count, 0_usize);

        let mut emitted = 0_usize;
        while emitted < branch_count {
            tracker.checkpoint()?;
            let mut next_values = Vec::new();
            next_values.try_reserve_exact(active_count).map_err(|_| {
                ProbabilityError::AllocationFailed {
                    collection: "mixed ordered FDN replacement state",
                }
            })?;
            let actual_values_memory = vector_storage_estimate::<i128>(next_values.capacity())?;
            actual_inner_total = actual_inner_total.checked_add(actual_values_memory).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "accounting mixed ordered FDN candidate capacities",
                },
            )?;
            tracker.observe_live_memory(
                transition_memory_base
                    .checked_add(outer_extra)
                    .and_then(|bytes| {
                        bytes.checked_add(
                            actual_transient_scratch_max.saturating_sub(transient_scratch_memory),
                        )
                    })
                    .and_then(|bytes| {
                        bytes.checked_add(
                            actual_inner_total.saturating_sub(candidate_inner_requested),
                        )
                    })
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "reconciling mixed ordered FDN nested candidate capacities",
                    })?,
            )?;
            for value in &kept {
                tracker.checkpoint()?;
                next_values.push(*value);
            }
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let mut weight = old_weight.clone();
            for _ in &kept {
                weight = multiply_bigints(&weight, &scale, tracker)?;
            }
            for choice in &choices {
                tracker.checkpoint()?;
                let raw_position = *replacement_positions.get(*choice).ok_or(
                    ProbabilityError::AnalysisInvariant {
                        description: "mixed ordered FDN replacement choice escaped support",
                    },
                )?;
                let (replacement, replacement_weight) =
                    raw_faces
                        .get(raw_position)
                        .ok_or(ProbabilityError::AnalysisInvariant {
                            description: "mixed ordered FDN replacement slot escaped raw faces",
                        })?;
                next_values.push(*replacement);
                weight = multiply_bigints(&weight, replacement_weight, tracker)?;
            }
            if next_values.len() != active_count {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "mixed ordered FDN reroll changed active cardinality",
                });
            }
            next.push((next_values, weight));
            emitted = emitted
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting mixed ordered FDN reroll outputs",
                })?;
            if emitted < branch_count {
                advance_replacement_choices(&mut choices, replacement_positions.len(), tracker)?;
            }
        }
    }
    if next.len() != candidate_count {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "mixed ordered FDN reroll candidate count changed during traversal",
        });
    }

    let next = sort_and_aggregate(next, tracker)?;
    tracker.check_distribution_entries(next.len())?;
    let next_total = ordered_total_weight(&next, tracker)?;
    if next_total != next_denominator {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "mixed ordered FDN reroll weights disagree with denominator",
        });
    }
    let next_state_memory = ordered_support_memory(&next, tracker)?;
    let next_total_memory = bigint_payload_estimate(next_total.bits())?;
    tracker.observe_live_memory(
        raw_memory
            .checked_add(old_state_memory)
            .and_then(|bytes| bytes.checked_add(old_denominator_memory))
            .and_then(|bytes| bytes.checked_add(replacement_memory))
            .and_then(|bytes| bytes.checked_add(next_state_memory))
            .and_then(|bytes| bytes.checked_add(new_denominator_memory))
            .and_then(|bytes| bytes.checked_add(selection_scratch_memory))
            .and_then(|bytes| bytes.checked_add(bigint_payload_estimate(scale.bits()).ok()?))
            .and_then(|bytes| bytes.checked_add(next_total_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "accounting mixed ordered FDN simultaneous frontiers",
            })?,
    )?;
    drop(next_total);
    drop(scale);
    tracker.observe_live_memory(
        raw_memory
            .checked_add(old_state_memory)
            .and_then(|bytes| bytes.checked_add(old_denominator_memory))
            .and_then(|bytes| bytes.checked_add(replacement_memory))
            .and_then(|bytes| bytes.checked_add(next_state_memory))
            .and_then(|bytes| bytes.checked_add(new_denominator_memory))
            .and_then(|bytes| bytes.checked_add(selection_scratch_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "releasing mixed ordered FDN reroll weights",
            })?,
    )?;

    let previous_states = mem::replace(states, next);
    drop(previous_states);
    let previous_denominator = mem::replace(denominator, next_denominator);
    drop(previous_denominator);
    let state_memory = ordered_support_memory(states, tracker)?;
    tracker.observe_live_memory(
        raw_memory
            .checked_add(state_memory)
            .and_then(|bytes| bytes.checked_add(bigint_payload_estimate(denominator.bits()).ok()?))
            .and_then(|bytes| bytes.checked_add(replacement_memory))
            .and_then(|bytes| bytes.checked_add(selection_scratch_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating mixed ordered FDN reroll frontier",
            })?,
    )?;
    drop(replacement_positions);
    tracker.observe_live_memory(
        raw_memory
            .checked_add(state_memory)
            .and_then(|bytes| bytes.checked_add(bigint_payload_estimate(denominator.bits()).ok()?))
            .and_then(|bytes| bytes.checked_add(selection_scratch_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "releasing mixed ordered FDN replacement scratch",
            })?,
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_reroll(
    states: &mut OrderedSupport,
    raw_faces: &[(i128, BigInt)],
    pool_count: usize,
    physical_face_count: u64,
    denominator: &mut BigInt,
    mode: RerollMode,
    condition: Condition,
    node: crate::fdn::NodeId,
    modifier_index: usize,
    raw_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let mut has_trigger = false;
    for (values, _) in states.iter() {
        for value in values {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            has_trigger |= condition.comparison.matches(*value, condition.value);
        }
    }
    if !has_trigger {
        // Do not demand a recursive conditional denominator for an event with
        // exactly zero reachable mass; no die is replaced and the denominator
        // is unchanged.
        return Ok(());
    }

    let mut replacement_positions = Vec::new();
    let replacement_capacity = raw_faces.len();
    tracker.preflight_working_memory(vector_storage_estimate::<usize>(replacement_capacity)?)?;
    replacement_positions
        .try_reserve_exact(replacement_capacity)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "ordered FDN replacement positions",
        })?;
    let mut scale = BigInt::zero();
    for (index, (value, weight)) in raw_faces.iter().enumerate() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if mode == RerollMode::Once || !condition.comparison.matches(*value, condition.value) {
            replacement_positions.push(index);
            scale = add_bigints(&scale, weight, tracker)?;
        }
    }
    if scale.is_zero() {
        return Err(nonterminating_reroll(node, modifier_index));
    }
    if mode == RerollMode::Once && scale != BigInt::from(physical_face_count) {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "once-only ordered FDN reroll face weights disagree with face count",
        });
    }
    if replacement_positions.is_empty() {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "reachable ordered FDN reroll has no replacement slots",
        });
    }

    let stage_scale = integer_power(
        &scale,
        u64::try_from(pool_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting ordered FDN reroll pool count",
        })?,
        tracker,
    )?;
    let next_denominator = multiply_bigints(denominator, &stage_scale, tracker)?;
    tracker.check_bits(next_denominator.bits())?;

    let candidate_count =
        count_transition_candidates(states, &replacement_positions, condition, tracker)?;
    tracker.check_intermediate_states(candidate_count)?;
    let candidate_count_u64 =
        u64::try_from(candidate_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting ordered FDN reroll candidate count",
        })?;
    let pool_count_u64 =
        u64::try_from(pool_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting ordered FDN reroll work pool count",
        })?;
    let work_per_candidate = pool_count_u64
        .checked_mul(3)
        .and_then(|work| work.checked_add(1))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "precharging ordered FDN reroll candidate work",
        })?;
    let candidate_work = candidate_count_u64.checked_mul(work_per_candidate).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "precharging ordered FDN reroll transition traversal",
        },
    )?;
    tracker.charge_operations(candidate_work)?;

    let candidate_memory =
        ordered_candidate_memory(candidate_count, pool_count, next_denominator.bits())?;
    let scratch_memory = vector_storage_estimate::<usize>(pool_count)?
        .checked_mul(2)
        .and_then(|bytes| bytes.checked_add(vector_storage_estimate::<i128>(pool_count).ok()?))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating ordered FDN transition scratch",
        })?;
    let old_state_memory = ordered_support_memory(states, tracker)?;
    let old_denominator_memory = bigint_payload_estimate(denominator.bits())?;
    let replacement_memory = vector_storage_estimate::<usize>(replacement_positions.capacity())?;
    tracker.observe_live_memory(
        raw_memory
            .checked_add(old_state_memory)
            .and_then(|bytes| bytes.checked_add(old_denominator_memory))
            .and_then(|bytes| bytes.checked_add(replacement_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN transition inputs",
            })?,
    )?;
    tracker.preflight_working_memory(
        candidate_memory
            .checked_add(scratch_memory)
            .and_then(|bytes| {
                bytes.checked_add(bigint_payload_estimate(next_denominator.bits()).ok()?)
            })
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting ordered FDN transition output",
            })?,
    )?;

    let candidate_outer_requested = vector_storage_estimate::<OrderedRow>(candidate_count)?;
    let candidate_inner_requested = vector_storage_estimate::<i128>(pool_count)?
        .checked_mul(candidate_count_u64)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating ordered FDN requested nested state storage",
        })?;
    let mut next = Vec::new();
    next.try_reserve_exact(candidate_count)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "ordered FDN reroll candidate states",
        })?;
    let actual_outer = vector_storage_estimate::<OrderedRow>(next.capacity())?;
    let outer_extra = actual_outer.saturating_sub(candidate_outer_requested);
    let new_denominator_memory = bigint_payload_estimate(next_denominator.bits())?;
    let transition_memory_base = raw_memory
        .checked_add(old_state_memory)
        .and_then(|bytes| bytes.checked_add(old_denominator_memory))
        .and_then(|bytes| bytes.checked_add(replacement_memory))
        .and_then(|bytes| bytes.checked_add(candidate_memory))
        .and_then(|bytes| bytes.checked_add(new_denominator_memory))
        .and_then(|bytes| bytes.checked_add(scratch_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "accounting ordered FDN transition allocation",
        })?;
    tracker.observe_live_memory(transition_memory_base.checked_add(outer_extra).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "reconciling ordered FDN outer candidate capacity",
        },
    )?)?;
    let mut actual_inner_total = 0_u64;
    let mut actual_scratch_max = scratch_memory;

    for (values, old_weight) in states.iter() {
        tracker.checkpoint()?;
        let mut kept = Vec::new();
        kept.try_reserve_exact(pool_count)
            .map_err(|_| ProbabilityError::AllocationFailed {
                collection: "ordered FDN retained prefix values",
            })?;
        let mut trigger_count = 0_usize;
        for value in values {
            tracker.checkpoint()?;
            if condition.comparison.matches(*value, condition.value) {
                trigger_count =
                    trigger_count
                        .checked_add(1)
                        .ok_or(ProbabilityError::ArithmeticOverflow {
                            operation: "counting ordered FDN trigger roots",
                        })?;
            } else {
                kept.push(*value);
            }
        }
        let branch_count =
            checked_usize_power(replacement_positions.len(), trigger_count, tracker)?;
        let mut choices = Vec::new();
        choices.try_reserve_exact(trigger_count).map_err(|_| {
            ProbabilityError::AllocationFailed {
                collection: "ordered FDN replacement combination positions",
            }
        })?;
        choices.resize(trigger_count, 0_usize);
        let actual_scratch = vector_storage_estimate::<i128>(kept.capacity())?
            .checked_add(vector_storage_estimate::<usize>(choices.capacity())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "accounting ordered FDN transition scratch capacities",
            })?;
        actual_scratch_max = actual_scratch_max.max(actual_scratch);
        let scratch_extra = actual_scratch_max.saturating_sub(scratch_memory);
        tracker.observe_live_memory(
            transition_memory_base
                .checked_add(outer_extra)
                .and_then(|bytes| bytes.checked_add(scratch_extra))
                .and_then(|bytes| {
                    bytes.checked_add(actual_inner_total.saturating_sub(candidate_inner_requested))
                })
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "reconciling ordered FDN transition scratch capacities",
                })?,
        )?;

        let mut emitted = 0_usize;
        while emitted < branch_count {
            tracker.checkpoint()?;
            let mut next_values = Vec::new();
            next_values.try_reserve_exact(pool_count).map_err(|_| {
                ProbabilityError::AllocationFailed {
                    collection: "ordered FDN replacement state",
                }
            })?;
            let actual_values_memory = vector_storage_estimate::<i128>(next_values.capacity())?;
            actual_inner_total = actual_inner_total.checked_add(actual_values_memory).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "accounting ordered FDN nested candidate capacities",
                },
            )?;
            tracker.observe_live_memory(
                transition_memory_base
                    .checked_add(outer_extra)
                    .and_then(|bytes| {
                        bytes.checked_add(actual_scratch_max.saturating_sub(scratch_memory))
                    })
                    .and_then(|bytes| {
                        bytes.checked_add(
                            actual_inner_total.saturating_sub(candidate_inner_requested),
                        )
                    })
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "reconciling ordered FDN nested candidate capacity",
                    })?,
            )?;
            for value in &kept {
                tracker.checkpoint()?;
                next_values.push(*value);
            }
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let mut weight = old_weight.clone();
            for _ in &kept {
                weight = multiply_bigints(&weight, &scale, tracker)?;
            }
            for choice in &choices {
                tracker.checkpoint()?;
                let raw_position = *replacement_positions.get(*choice).ok_or(
                    ProbabilityError::AnalysisInvariant {
                        description: "ordered FDN replacement choice escaped its support",
                    },
                )?;
                let (replacement, replacement_weight) =
                    raw_faces
                        .get(raw_position)
                        .ok_or(ProbabilityError::AnalysisInvariant {
                            description: "ordered FDN replacement slot escaped raw faces",
                        })?;
                next_values.push(*replacement);
                weight = multiply_bigints(&weight, replacement_weight, tracker)?;
            }
            if next_values.len() != pool_count {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "ordered FDN transition changed pool cardinality",
                });
            }
            next.push((next_values, weight));
            emitted = emitted
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting ordered FDN transition outputs",
                })?;
            if emitted < branch_count {
                advance_replacement_choices(&mut choices, replacement_positions.len(), tracker)?;
            }
        }
    }
    if next.len() != candidate_count {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "ordered FDN transition candidate count changed during traversal",
        });
    }

    let next = sort_and_aggregate(next, tracker)?;
    tracker.check_distribution_entries(next.len())?;
    let next_total = ordered_total_weight(&next, tracker)?;
    if next_total != next_denominator {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "ordered FDN reroll weights disagree with denominator",
        });
    }
    let next_state_memory = ordered_support_memory(&next, tracker)?;
    tracker.observe_live_memory(
        raw_memory
            .checked_add(old_state_memory)
            .and_then(|bytes| bytes.checked_add(old_denominator_memory))
            .and_then(|bytes| bytes.checked_add(replacement_memory))
            .and_then(|bytes| bytes.checked_add(next_state_memory))
            .and_then(|bytes| bytes.checked_add(new_denominator_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "accounting simultaneous ordered FDN frontiers",
            })?,
    )?;

    let previous_states = mem::replace(states, next);
    drop(previous_states);
    let previous_denominator = mem::replace(denominator, next_denominator);
    drop(previous_denominator);
    let state_memory = ordered_support_memory(states, tracker)?;
    tracker.observe_live_memory(
        raw_memory
            .checked_add(state_memory)
            .and_then(|bytes| bytes.checked_add(bigint_payload_estimate(denominator.bits()).ok()?))
            .and_then(|bytes| bytes.checked_add(replacement_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN reroll frontier",
            })?,
    )?;
    Ok(())
}

fn count_transition_candidates(
    states: &OrderedSupport,
    replacement_positions: &[usize],
    condition: Condition,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<usize, ProbabilityError> {
    let mut total = 0_usize;
    for (values, _) in states {
        tracker.checkpoint()?;
        let mut branches = 1_usize;
        for value in values {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            if condition.comparison.matches(*value, condition.value) {
                branches = branches.checked_mul(replacement_positions.len()).ok_or(
                    ProbabilityError::ArithmeticOverflow {
                        operation: "counting ordered FDN replacement combinations",
                    },
                )?;
            }
        }
        total = total
            .checked_add(branches)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting ordered FDN transition candidates",
            })?;
    }
    Ok(total)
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
                operation: "advancing ordered FDN replacement combinations",
            })?;
        if *choice < choice_count {
            return Ok(());
        }
        *choice = 0;
    }
    Err(ProbabilityError::AnalysisInvariant {
        description: "ordered FDN replacement combinations exhausted early",
    })
}

fn sort_and_aggregate(
    mut states: OrderedSupport,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<OrderedSupport, ProbabilityError> {
    fallible_sort_by_checked(
        &mut states,
        |left, right, tracker| compare_ordered_values(&left.0, &right.0, tracker),
        tracker,
    )?;
    let length = states.len();
    let mut read = 0_usize;
    let mut write = 0_usize;
    while read < length {
        tracker.checkpoint()?;
        let duplicate = if write > 0 {
            compare_ordered_values(&states[write - 1].0, &states[read].0, tracker)?
                == core::cmp::Ordering::Equal
        } else {
            false
        };
        if duplicate {
            let next_weight = mem::take(&mut states[read].1);
            let merged = add_bigints(&states[write - 1].1, &next_weight, tracker)?;
            states[write - 1].1 = merged;
            read += 1;
        } else {
            if read != write {
                states.swap(read, write);
            }
            write += 1;
            read += 1;
        }
    }
    states.truncate(write);
    Ok(states)
}

fn compare_ordered_values(
    left: &[i128],
    right: &[i128],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<core::cmp::Ordering, ProbabilityError> {
    for (left_value, right_value) in left.iter().zip(right) {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let ordering = left_value.cmp(right_value);
        if ordering != core::cmp::Ordering::Equal {
            return Ok(ordering);
        }
    }
    Ok(left.len().cmp(&right.len()))
}

fn ordered_total_weight(
    states: &OrderedSupport,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    let mut total = BigInt::zero();
    for (_, weight) in states {
        tracker.checkpoint()?;
        total = add_bigints(&total, weight, tracker)?;
    }
    Ok(total)
}

fn ordered_support_memory(
    states: &OrderedSupport,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<u64, ProbabilityError> {
    let mut bytes = vector_storage_estimate::<OrderedRow>(states.capacity())?;
    for (values, weight) in states {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        bytes = bytes
            .checked_add(vector_storage_estimate::<i128>(values.capacity())?)
            .and_then(|memory| memory.checked_add(bigint_payload_estimate(weight.bits()).ok()?))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN state storage",
            })?;
    }
    Ok(bytes)
}

fn ordered_candidate_memory(
    state_count: usize,
    pool_count: usize,
    maximum_weight_bits: u64,
) -> Result<u64, ProbabilityError> {
    let state_count_u64 =
        u64::try_from(state_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting ordered FDN candidate state count",
        })?;
    vector_storage_estimate::<OrderedRow>(state_count)?
        .checked_add(
            vector_storage_estimate::<i128>(pool_count)?
                .checked_mul(state_count_u64)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "estimating ordered FDN candidate value storage",
                })?,
        )
        .and_then(|bytes| {
            bigint_payload_estimate(maximum_weight_bits)
                .ok()?
                .checked_mul(state_count_u64)
                .and_then(|weight_bytes| bytes.checked_add(weight_bytes))
        })
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating ordered FDN candidate support",
        })
}

fn checked_usize_power(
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
                    operation: "counting ordered FDN product states",
                })?;
        }
        exponent >>= 1;
        if exponent > 0 {
            base = base
                .checked_mul(base)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting ordered FDN product states",
                })?;
        }
    }
    Ok(result)
}

/// Include owned exponentiation operands alongside the multiplication helper's
/// transient output/scratch estimate. The square step aliases its two inputs,
/// so it contributes one factor allocation, not two.
fn preflight_power_multiplication(
    left: &BigInt,
    right: &BigInt,
    retained: &[&BigInt],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let upper_bits =
        left.bits()
            .checked_add(right.bits())
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting ordered FDN power multiplication",
            })?;
    let mut operands = bigint_payload_estimate(left.bits())?;
    if !core::ptr::eq(left, right) {
        operands = operands
            .checked_add(bigint_payload_estimate(right.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN power operands",
            })?;
    }
    for value in retained {
        operands = operands
            .checked_add(bigint_payload_estimate(value.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN retained power operands",
            })?;
    }
    let multiplication_scratch = bigint_payload_estimate(upper_bits)?.checked_mul(3).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating ordered FDN power multiplication scratch",
        },
    )?;
    tracker.preflight_working_memory(operands.checked_add(multiplication_scratch).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "preflighting ordered FDN power working set",
        },
    )?)
}

pub(super) fn integer_power(
    base: &BigInt,
    mut exponent: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    let mut result = BigInt::one();
    tracker.check_bits(base.bits())?;
    tracker.preflight_working_memory(bigint_payload_estimate(base.bits())?)?;
    tracker.checkpoint()?;
    let mut factor = base.clone();
    while exponent > 0 {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if exponent & 1 == 1 {
            preflight_power_multiplication(&result, &factor, &[], tracker)?;
            result = multiply_bigints(&result, &factor, tracker)?;
        }
        exponent >>= 1;
        if exponent > 0 {
            preflight_power_multiplication(&factor, &factor, &[&result], tracker)?;
            factor = multiply_bigints(&factor, &factor, tracker)?;
        }
    }
    tracker.check_bits(result.bits())?;
    Ok(result)
}
