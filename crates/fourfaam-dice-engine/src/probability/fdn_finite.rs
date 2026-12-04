//! Exact finite scalar FDN analysis over canonical pools with unmodified leaves,
//! face bounds, keep/drop selection, rerolls, and terminal counting.
//!
//! Scalar operators use the same checked value helpers as runtime evaluation,
//! and each expression node retains its actual failure mass rather than
//! renormalizing successes.

use alloc::vec::Vec;
use num_traits::{One, Zero};

use crate::exact::{ExactRational, RoundingConfig};
use crate::fdn::eval::FunctionValueError;
use crate::fdn::{
    BinaryOperator, Condition, DicePool, Expression, ExpressionLimits, FaceBound, Function, NodeId,
    PoolFaces, PoolModifier, ScalarNode, UnaryOperator,
};

use super::budget::{ProbabilityTracker, rational_storage_estimate, vector_storage_estimate};
use super::universal::{uniform_integer_count, uniform_integer_sum, uniform_integer_sum_mapped};
use super::{
    ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError, ProbabilityLimits,
    checked_add, checked_mul, checked_sub,
};

struct DistributionSlot {
    distribution: Option<FinitePmf<ExactRational>>,
    /// Retained PMF storage, cached when the PMF builder completes.
    retained_memory: u64,
}

/// Analyze a validated FDN scalar expression as an exact finite PMF.
///
/// `expression_limits` revalidates the canonical AST, its structure, pool
/// definitions, and the expression's statically knowable runtime draw/raw-call
/// minima before probability analysis. These are **not** probability-mass
/// budgets: runtime exhaustion is not added as failure mass. To analyze an
/// expression whose draw count exceeds ordinary runtime policy caps, callers
/// may raise/disable the relevant `expression_limits.dice` validation caps;
/// representation and arithmetic checks remain mandatory. Probability work,
/// state, memory, bit, deadline, and cancellation controls are exclusively in
/// `limits` and `control`. Ideal mathematical independence is analyzed, not
/// the probability that a finite runtime draw/trace/rejection cap permits a
/// roll to finish.
///
/// Finite unmodified standard, percentile, Fate, and custom numeric pools are
/// supported, together with per-face `mi`/`ma` bounds, keep/drop selection,
/// reroll compositions, terminal success/failure counts, scalar arithmetic,
/// and fixed functions. Bounded explosions are supported, including bounded
/// compositions with rerolls applied in their valid written order. Expressions
/// with unbounded explosions remain unsupported because a finite PMF cannot
/// represent their infinite support; the reported unsupported analysis may
/// depend on the modifier composition. Checked pool sum or scalar-operator
/// runtime failures remain explicit `failure_mass`, without renormalization.
/// Invalid ASTs, unsupported mechanics, and probability resource failures
/// remain distinct errors.
///
/// The function consumes no RNG state. It validates before starting one shared
/// probability tracker that covers node work, universal leaf convolution,
/// retained child distributions, operator composition, and final PMF building.
pub fn finite_expression(
    expression: &Expression,
    expression_limits: ExpressionLimits,
    rounding: RoundingConfig,
    limits: ProbabilityLimits,
    control: ProbabilityControl<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    expression
        .validate(expression_limits)
        .map_err(ProbabilityError::Expression)?;

    let mut tracker = ProbabilityTracker::new(limits, control)?;
    reject_pool_modifiers(expression, &mut tracker)?;
    let node_count = expression.nodes().len();
    let requested_slots_memory = vector_storage_estimate::<DistributionSlot>(node_count)?;
    tracker.preflight_working_memory(requested_slots_memory)?;

    let mut distributions: Vec<DistributionSlot> = Vec::new();
    distributions.try_reserve_exact(node_count).map_err(|_| {
        ProbabilityError::AllocationFailed {
            collection: "FDN probability node distributions",
        }
    })?;
    let slots_memory = vector_storage_estimate::<DistributionSlot>(distributions.capacity())?;
    tracker.replace_live_memory_floor(slots_memory)?;
    distributions.resize_with(node_count, || DistributionSlot {
        distribution: None,
        retained_memory: 0,
    });

    // This total includes PMFs stored in slots and children temporarily moved
    // out for composition. It changes only when a newly built result is ready
    // and consumed children have actually been dropped.
    let mut retained_pmf_memory = 0_u64;
    for (index, node) in expression.nodes().iter().enumerate() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let (distribution, consumed_memory) =
            match node {
                ScalarNode::Integer(value) => (
                    single_success(ExactRational::from_integer(*value), &mut tracker)?,
                    0,
                ),
                ScalarNode::DicePool(pool) => {
                    let node_id = NodeId::from_index(u32::try_from(index).map_err(|_| {
                        ProbabilityError::ArithmeticOverflow {
                            operation: "converting FDN probability node identity",
                        }
                    })?);
                    (
                        analyze_pool(
                            pool,
                            node_id,
                            slots_memory,
                            retained_pmf_memory,
                            &mut tracker,
                        )?,
                        0,
                    )
                }
                ScalarNode::Unary { operator, operand } => {
                    let (child, child_memory) = take_distribution(&mut distributions, *operand)?;
                    let result = compose(
                        &[&child],
                        ScalarOperation::Unary(*operator),
                        rounding,
                        &mut tracker,
                    )?;
                    drop(child);
                    (result, child_memory)
                }
                ScalarNode::Binary {
                    operator,
                    left,
                    right,
                } => {
                    let (left_distribution, left_memory) =
                        take_distribution(&mut distributions, *left)?;
                    let (right_distribution, right_memory) =
                        take_distribution(&mut distributions, *right)?;
                    let consumed_memory = left_memory.checked_add(right_memory).ok_or(
                        ProbabilityError::ArithmeticOverflow {
                            operation: "counting consumed FDN child PMF storage",
                        },
                    )?;
                    let result = compose(
                        &[&left_distribution, &right_distribution],
                        ScalarOperation::Binary(*operator),
                        rounding,
                        &mut tracker,
                    )?;
                    drop((left_distribution, right_distribution));
                    (result, consumed_memory)
                }
                ScalarNode::FunctionCall {
                    function,
                    arguments,
                } => {
                    let mut children: [Option<FinitePmf<ExactRational>>; 3] = [None, None, None];
                    let mut consumed_memory = 0_u64;
                    for (position, child) in arguments.iter().copied().enumerate() {
                        let slot = children.get_mut(position).ok_or(
                            ProbabilityError::AnalysisInvariant {
                                description: "validated FDN function arity exceeds three",
                            },
                        )?;
                        let (distribution, child_memory) =
                            take_distribution(&mut distributions, child)?;
                        consumed_memory = consumed_memory.checked_add(child_memory).ok_or(
                            ProbabilityError::ArithmeticOverflow {
                                operation: "counting consumed FDN child PMF storage",
                            },
                        )?;
                        *slot = Some(distribution);
                    }
                    let result = match arguments.len() {
                        1 => {
                            let child = children[0].as_ref().ok_or(
                                ProbabilityError::AnalysisInvariant {
                                    description: "validated FDN function argument is missing",
                                },
                            )?;
                            compose(
                                &[child],
                                ScalarOperation::Function(*function),
                                rounding,
                                &mut tracker,
                            )?
                        }
                        2 => {
                            let first = children[0].as_ref().ok_or(
                                ProbabilityError::AnalysisInvariant {
                                    description: "validated FDN function argument is missing",
                                },
                            )?;
                            let second = children[1].as_ref().ok_or(
                                ProbabilityError::AnalysisInvariant {
                                    description: "validated FDN function argument is missing",
                                },
                            )?;
                            compose(
                                &[first, second],
                                ScalarOperation::Function(*function),
                                rounding,
                                &mut tracker,
                            )?
                        }
                        3 => {
                            let first = children[0].as_ref().ok_or(
                                ProbabilityError::AnalysisInvariant {
                                    description: "validated FDN function argument is missing",
                                },
                            )?;
                            let second = children[1].as_ref().ok_or(
                                ProbabilityError::AnalysisInvariant {
                                    description: "validated FDN function argument is missing",
                                },
                            )?;
                            let third = children[2].as_ref().ok_or(
                                ProbabilityError::AnalysisInvariant {
                                    description: "validated FDN function argument is missing",
                                },
                            )?;
                            compose(
                                &[first, second, third],
                                ScalarOperation::Function(*function),
                                rounding,
                                &mut tracker,
                            )?
                        }
                        _ => {
                            return Err(ProbabilityError::AnalysisInvariant {
                                description: "validated FDN function has unsupported arity",
                            });
                        }
                    };
                    drop(children);
                    (result, consumed_memory)
                }
            };

        let result_memory = tracker.last_pmf_retained_memory()?;
        retained_pmf_memory = retained_pmf_memory
            .checked_sub(consumed_memory)
            .and_then(|bytes| bytes.checked_add(result_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "updating retained FDN PMF memory",
            })?;
        let live_memory = slots_memory.checked_add(retained_pmf_memory).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating retained FDN distributions",
            },
        )?;
        tracker.replace_live_memory_floor(live_memory)?;
        distributions[index] = DistributionSlot {
            distribution: Some(distribution),
            retained_memory: result_memory,
        };
    }

    let root_index = expression.root().index();
    distributions
        .get_mut(root_index)
        .and_then(|slot| slot.distribution.take())
        .ok_or(ProbabilityError::AnalysisInvariant {
            description: "validated FDN root distribution is missing",
        })
}

/// Keep validation failures, modifier analysis limits, and probability budgets
/// separate: the complete AST is validated before supported modifier shapes are
/// recognized here.
fn reject_pool_modifiers(
    expression: &Expression,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    for node in expression.nodes() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let ScalarNode::DicePool(pool) = node else {
            continue;
        };
        let mut has_reroll = false;
        let mut has_selection = false;
        let mut explosion_count = 0_u64;
        let mut has_unbounded_explosion = false;
        for modifier in &pool.modifiers {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            match modifier {
                PoolModifier::Reroll { .. } => has_reroll = true,
                PoolModifier::KeepHighest(_)
                | PoolModifier::KeepLowest(_)
                | PoolModifier::DropHighest(_)
                | PoolModifier::DropLowest(_) => has_selection = true,
                PoolModifier::Explode {
                    max_extra_rolls: Some(_),
                    ..
                } => {
                    explosion_count = explosion_count.checked_add(1).ok_or(
                        ProbabilityError::ArithmeticOverflow {
                            operation: "counting finite FDN explosions",
                        },
                    )?;
                }
                PoolModifier::Explode {
                    max_extra_rolls: None,
                    ..
                } => {
                    explosion_count = explosion_count.checked_add(1).ok_or(
                        ProbabilityError::ArithmeticOverflow {
                            operation: "counting finite FDN explosions",
                        },
                    )?;
                    has_unbounded_explosion = true;
                }
                _ => {}
            }
        }
        if has_reroll && has_unbounded_explosion {
            return Err(ProbabilityError::Unsupported {
                capability: "FDN reroll with selection or explosion",
                reason: "finite reroll analysis does not compose with unbounded explosions",
            });
        }
        if has_unbounded_explosion {
            if explosion_count > 1 || has_selection {
                return Err(ProbabilityError::Unsupported {
                    capability: "finite FDN pool modifiers",
                    reason: "unbounded explosions do not compose with finite pool modifiers",
                });
            }
            return Err(ProbabilityError::Unsupported {
                capability: "unbounded exploding FDN pools",
                reason: "a finite PMF cannot represent infinite support",
            });
        }
        for (index, modifier) in pool.modifiers.iter().enumerate() {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            match modifier {
                PoolModifier::FaceBound(_)
                | PoolModifier::Reroll { .. }
                | PoolModifier::KeepHighest(_)
                | PoolModifier::KeepLowest(_)
                | PoolModifier::DropHighest(_)
                | PoolModifier::DropLowest(_)
                | PoolModifier::Explode {
                    max_extra_rolls: Some(_),
                    ..
                } => {}
                PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_)
                    if index + 1 == pool.modifiers.len() => {}
                PoolModifier::Explode {
                    max_extra_rolls: None,
                    ..
                }
                | PoolModifier::CountSuccess(_)
                | PoolModifier::CountFailure(_) => {
                    return Err(ProbabilityError::Unsupported {
                        capability: "finite FDN pool modifiers",
                        reason: "this modifier composition is not implemented in this slice",
                    });
                }
            }
        }
    }
    Ok(())
}

fn analyze_pool(
    pool: &DicePool,
    node: NodeId,
    slots_memory: u64,
    retained_pmf_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let mut has_reroll = false;
    let mut has_selection = false;
    let mut explosion_count = 0_u64;
    let mut has_explosion = false;
    let mut count_condition = None;
    for modifier in &pool.modifiers {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        match modifier {
            PoolModifier::Reroll { .. } => has_reroll = true,
            PoolModifier::Explode { .. } => {
                has_explosion = true;
                explosion_count =
                    explosion_count
                        .checked_add(1)
                        .ok_or(ProbabilityError::ArithmeticOverflow {
                            operation: "counting finite FDN pool explosions",
                        })?;
            }
            PoolModifier::KeepHighest(_)
            | PoolModifier::KeepLowest(_)
            | PoolModifier::DropHighest(_)
            | PoolModifier::DropLowest(_) => has_selection = true,
            PoolModifier::CountSuccess(condition) | PoolModifier::CountFailure(condition) => {
                count_condition = Some(*condition);
            }
            _ => {}
        }
    }
    if has_explosion && has_reroll {
        return super::fdn_explosion_composed::analyze_pool(
            pool,
            node,
            slots_memory,
            retained_pmf_memory,
            tracker,
        );
    }
    if has_explosion && (has_selection || explosion_count > 1) {
        return super::fdn_explosion_composed::analyze_pool(
            pool,
            node,
            slots_memory,
            retained_pmf_memory,
            tracker,
        );
    }
    if has_explosion && !super::fdn_explosion::is_noop(pool, tracker)? {
        return super::fdn_explosion::analyze_pool(
            pool,
            node,
            slots_memory,
            retained_pmf_memory,
            tracker,
        );
    }
    if has_reroll {
        return super::fdn_reroll::analyze_pool(
            pool,
            node,
            slots_memory,
            retained_pmf_memory,
            tracker,
        );
    }
    if pool.modifiers.is_empty() {
        return analyze_unmodified_pool(pool, slots_memory, retained_pmf_memory, tracker);
    }
    if has_selection {
        return super::fdn_selection::analyze_pool(
            pool,
            slots_memory,
            retained_pmf_memory,
            tracker,
        );
    }
    if let Some(condition) = count_condition {
        return analyze_counted_pool(pool, condition, slots_memory, retained_pmf_memory, tracker);
    }
    analyze_bounded_pool_sum(pool, slots_memory, retained_pmf_memory, tracker)
}

fn analyze_bounded_pool_sum(
    pool: &DicePool,
    slots_memory: u64,
    retained_pmf_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let (face_count, face_count_usize) = physical_face_count(&pool.faces)?;
    let mut modifier_count = 0_u64;
    for _modifier in &pool.modifiers {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        modifier_count =
            modifier_count
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting FDN pool modifiers",
                })?;
    }
    let modifier_work =
        modifier_count
            .checked_mul(face_count)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "precharging FDN face-bound transforms",
            })?;
    tracker.charge_operations(modifier_work)?;
    let transform = |value, tracker: &mut ProbabilityTracker<'_>| {
        apply_face_bounds(value, &pool.modifiers, tracker)
    };
    let support = match &pool.faces {
        PoolFaces::Standard { sides } => uniform_integer_sum_mapped(
            pool.count,
            (1..=*sides).map(i128::from),
            face_count_usize,
            None,
            tracker,
            transform,
        )?,
        PoolFaces::Percentile => uniform_integer_sum_mapped(
            pool.count,
            1_i128..=100_i128,
            face_count_usize,
            None,
            tracker,
            transform,
        )?,
        PoolFaces::Fate => uniform_integer_sum_mapped(
            pool.count,
            [-1_i128, 0, 1],
            face_count_usize,
            None,
            tracker,
            transform,
        )?,
        PoolFaces::Custom(values) => uniform_integer_sum_mapped(
            pool.count,
            values.iter().copied(),
            face_count_usize,
            None,
            tracker,
            transform,
        )?,
    };
    integer_pool_support_to_scalar(support, slots_memory, retained_pmf_memory, tracker)
}

fn analyze_counted_pool(
    pool: &DicePool,
    condition: Condition,
    slots_memory: u64,
    retained_pmf_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let (physical_slots, face_count) = physical_face_count(&pool.faces)?;
    let matching_slots = match &pool.faces {
        PoolFaces::Standard { sides } => count_matching_slots(
            (1..=*sides).map(i128::from),
            face_count,
            &pool.modifiers,
            condition,
            tracker,
        )?,
        PoolFaces::Percentile => count_matching_slots(
            1_i128..=100_i128,
            face_count,
            &pool.modifiers,
            condition,
            tracker,
        )?,
        PoolFaces::Fate => count_matching_slots(
            [-1_i128, 0, 1],
            face_count,
            &pool.modifiers,
            condition,
            tracker,
        )?,
        PoolFaces::Custom(values) => count_matching_slots(
            values.iter().copied(),
            face_count,
            &pool.modifiers,
            condition,
            tracker,
        )?,
    };
    let support = uniform_integer_count(pool.count, matching_slots, physical_slots, tracker)?;
    integer_count_support_to_scalar(support, slots_memory, retained_pmf_memory, tracker)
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
    Ok((count, count_usize))
}

fn count_matching_slots(
    faces: impl IntoIterator<Item = i128>,
    face_count: usize,
    modifiers: &[PoolModifier],
    condition: Condition,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<u64, ProbabilityError> {
    tracker.check_intermediate_states(face_count)?;
    let physical_slots =
        u64::try_from(face_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting FDN physical slots to u64",
        })?;
    let mut modifier_count = 0_u64;
    for _modifier in modifiers {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        modifier_count =
            modifier_count
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting FDN condition modifiers",
                })?;
    }
    let work_per_slot =
        modifier_count
            .checked_add(2)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting FDN condition scan work",
            })?;
    tracker.charge_operations(physical_slots.checked_mul(work_per_slot).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "precharging FDN condition scan",
        },
    )?)?;

    let mut matching = 0_u64;
    for sampled in faces {
        tracker.checkpoint()?;
        let value = apply_face_bounds(sampled, modifiers, tracker)?;
        tracker.checkpoint()?;
        if condition.comparison.matches(value, condition.value) {
            matching = matching
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting matching FDN physical slots",
                })?;
        }
    }
    Ok(matching)
}

fn apply_face_bounds(
    mut value: i128,
    modifiers: &[PoolModifier],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<i128, ProbabilityError> {
    for modifier in modifiers {
        tracker.checkpoint()?;
        match modifier {
            PoolModifier::FaceBound(bound) => {
                value = match bound {
                    FaceBound::Minimum(minimum) => value.max(*minimum),
                    FaceBound::Maximum(maximum) => value.min(*maximum),
                };
            }
            PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_) => {}
            PoolModifier::Explode {
                max_extra_rolls: Some(_),
                ..
            } => {}
            _ => {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "unsupported modifier reached the FDN face-bound analyzer",
                });
            }
        }
    }
    Ok(value)
}

pub(super) fn integer_count_support_to_scalar(
    support: FinitePmf<u64>,
    slots_memory: u64,
    retained_pmf_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let support_memory = tracker.last_pmf_retained_memory()?;
    let live_bytes = slots_memory
        .checked_add(retained_pmf_memory)
        .and_then(|bytes| bytes.checked_add(support_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "including FDN count support memory",
        })?;
    tracker.replace_live_memory_floor(live_bytes)?;
    let mut generator = CountValueRows {
        support: &support,
        next_index: 0,
    };
    let result = FinitePmf::try_new_generated_with_tracker(
        move |_| generator.next_row(),
        support.failure_mass().clone(),
        tracker,
    )?;
    drop(support);
    Ok(result)
}

struct CountValueRows<'a> {
    support: &'a FinitePmf<u64>,
    next_index: usize,
}

impl CountValueRows<'_> {
    fn next_row(&mut self) -> Result<Option<(ExactRational, ExactProbability)>, ProbabilityError> {
        let Some((count, mass)) = self.support.row_at(self.next_index) else {
            return Ok(None);
        };
        self.next_index =
            self.next_index
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "advancing FDN count support rows",
                })?;
        Ok(Some((
            ExactRational::from_integer(i128::from(*count)),
            mass.clone(),
        )))
    }
}

fn analyze_unmodified_pool(
    pool: &DicePool,
    slots_memory: u64,
    retained_pmf_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let support = match &pool.faces {
        PoolFaces::Standard { sides } => {
            let count =
                usize::try_from(*sides).map_err(|_| ProbabilityError::ArithmeticOverflow {
                    operation: "converting FDN standard face count to usize",
                })?;
            uniform_integer_sum(
                pool.count,
                1_i128..=i128::from(*sides),
                count,
                Some(count),
                tracker,
            )?
        }
        PoolFaces::Percentile => {
            uniform_integer_sum(pool.count, 1_i128..=100_i128, 100, Some(100), tracker)?
        }
        PoolFaces::Fate => uniform_integer_sum(pool.count, [-1_i128, 0, 1], 3, Some(3), tracker)?,
        PoolFaces::Custom(values) => uniform_integer_sum(
            pool.count,
            values.iter().copied(),
            values.len(),
            None,
            tracker,
        )?,
    };

    integer_pool_support_to_scalar(support, slots_memory, retained_pmf_memory, tracker)
}

pub(super) fn integer_pool_support_to_scalar(
    support: FinitePmf<Option<i128>>,
    slots_memory: u64,
    retained_pmf_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    // The integer support PMF remains live while successful i128 outcomes are
    // converted to the shared ExactRational scalar domain. Include both child
    // rows and this source PMF in the enclosing operation's memory floor.
    let source_bytes = tracker.last_pmf_retained_memory()?;
    let live_bytes = slots_memory
        .checked_add(retained_pmf_memory)
        .and_then(|bytes| bytes.checked_add(source_bytes))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "including FDN pool support memory",
        })?;
    tracker.replace_live_memory_floor(live_bytes)?;
    let failure_mass = support
        .mass_of(&None)
        .cloned()
        .unwrap_or_else(ExactProbability::zero);
    let mut generator = PoolValueRows {
        support: &support,
        next_index: 0,
    };
    let result = FinitePmf::try_new_generated_with_tracker(
        move |_| generator.next_row(),
        failure_mass,
        tracker,
    )?;
    drop(support);
    Ok(result)
}

struct PoolValueRows<'a> {
    support: &'a FinitePmf<Option<i128>>,
    next_index: usize,
}

impl PoolValueRows<'_> {
    fn next_row(&mut self) -> Result<Option<(ExactRational, ExactProbability)>, ProbabilityError> {
        while let Some((outcome, mass)) = self.support.row_at(self.next_index) {
            self.next_index =
                self.next_index
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "advancing FDN pool support rows",
                    })?;
            if let Some(value) = outcome {
                return Ok(Some((ExactRational::from_integer(*value), mass.clone())));
            }
        }
        Ok(None)
    }
}

fn single_success(
    outcome: ExactRational,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let mut emitted = false;
    FinitePmf::try_new_generated_with_tracker(
        move |_| {
            if emitted {
                Ok(None)
            } else {
                emitted = true;
                Ok(Some((outcome, ExactProbability::one())))
            }
        },
        ExactProbability::zero(),
        tracker,
    )
}

fn single_failure(
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    FinitePmf::try_new_generated_with_tracker(|_| Ok(None), ExactProbability::one(), tracker)
}

#[derive(Clone, Copy)]
enum ScalarOperation {
    Unary(UnaryOperator),
    Binary(BinaryOperator),
    Function(Function),
}

fn compose(
    children: &[&FinitePmf<ExactRational>],
    operation: ScalarOperation,
    rounding: RoundingConfig,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    if children.is_empty() || children.len() > 3 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "validated scalar operation has invalid child count",
        });
    }
    // A child with no successful rows makes every scalar combination fail.
    // The children have all been analyzed already, and their retained memory
    // remains charged; do not scan a potentially large sibling support to
    // discover a Cartesian product that is empty.
    if children.iter().any(|child| child.rows().len() == 0) {
        return single_failure(tracker);
    }
    preflight_combinations(children, tracker)?;

    // All child-failure combinations are the complement of the joint child
    // success mass. Exact arithmetic is checked; no conditional renormalizing
    // denominator is introduced. Operator failures are added on disjoint
    // successful-child combinations in the first, allocation-free pass.
    let one = ExactProbability::one();
    let mut joint_success = one.clone();
    for child in children {
        let child_success = checked_sub(&one, child.failure_mass(), tracker)?;
        joint_success = checked_mul(&joint_success, &child_success, tracker)?;
    }
    let mut failure_mass = checked_sub(&one, &joint_success, tracker)?;
    let mut values = [ExactRational::ZERO; 3];
    visit_combinations(
        children,
        0,
        &mut values,
        &one,
        tracker,
        &mut |arguments, mass, tracker| {
            if apply_operation(operation, arguments, rounding)?.is_none() {
                failure_mass = checked_add(&failure_mass, mass, tracker)?;
            }
            Ok(())
        },
    )?;

    // Check candidate states and worst-case retained masses before the PMF
    // builder starts materializing any successful Cartesian product rows.
    // The generated-row PMF constructor holds exactly one candidate buffer and
    // uses this same tracker; no independent public solver or reset is used.
    let mut rows = CombinationRows::new(children, operation, rounding)?;
    FinitePmf::try_new_generated_with_tracker(
        move |tracker| rows.next_success(tracker),
        failure_mass,
        tracker,
    )
}

fn preflight_combinations(
    children: &[&FinitePmf<ExactRational>],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<u64, ProbabilityError> {
    let mut count = 1_usize;
    let mut rows_to_inspect = 0_usize;
    for child in children {
        let child_rows = child.rows().len();
        count = count
            .checked_mul(child_rows)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting scalar FDN combinations",
            })?;
        rows_to_inspect = rows_to_inspect.checked_add(child_rows).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "counting scalar FDN child rows to preflight",
            },
        )?;
    }
    tracker.check_intermediate_states(count)?;
    let count_u64 = u64::try_from(count).map_err(|_| ProbabilityError::ArithmeticOverflow {
        operation: "converting scalar FDN combination count",
    })?;
    tracker.charge_operations(count_u64.checked_mul(2).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "precharging scalar FDN combination passes",
        },
    )?)?;
    let rows_to_inspect =
        u64::try_from(rows_to_inspect).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting scalar FDN child row scan count",
        })?;
    // Charge the complete rational-width preflight scan before inspecting any
    // row. Checkpoints then make cancellation/deadlines observable before each
    // individual row access.
    tracker.charge_operations(rows_to_inspect)?;

    let mut numerator_bits = 0_u64;
    let mut denominator_bits = 0_u64;
    for child in children {
        let mut maximum_numerator = 0_u64;
        let mut maximum_denominator = 0_u64;
        for index in 0..child.rows().len() {
            tracker.checkpoint()?;
            let (_, mass) = child
                .row_at(index)
                .ok_or(ProbabilityError::AnalysisInvariant {
                    description: "scalar FDN preflight row index escaped its child PMF",
                })?;
            let (n, d) = tracker.check_rational(mass)?;
            maximum_numerator = maximum_numerator.max(n);
            maximum_denominator = maximum_denominator.max(d);
        }
        numerator_bits = numerator_bits.checked_add(maximum_numerator).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "preflighting scalar FDN probability numerators",
            },
        )?;
        denominator_bits = denominator_bits.checked_add(maximum_denominator).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "preflighting scalar FDN probability denominators",
            },
        )?;
    }

    tracker.check_bits(numerator_bits)?;
    tracker.check_bits(denominator_bits)?;
    let mass = rational_storage_estimate(numerator_bits, denominator_bits)?;
    let mass_bytes = mass
        .checked_mul(count_u64)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating scalar FDN combination masses",
        })?;
    let rows = vector_storage_estimate::<(ExactRational, ExactProbability)>(count)?;
    tracker.preflight_working_memory(rows.checked_add(mass_bytes).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating scalar FDN candidate rows",
        },
    )?)?;
    Ok(count_u64)
}

#[allow(clippy::too_many_arguments)]
fn visit_combinations(
    children: &[&FinitePmf<ExactRational>],
    position: usize,
    values: &mut [ExactRational; 3],
    mass: &ExactProbability,
    tracker: &mut ProbabilityTracker<'_>,
    visitor: &mut impl FnMut(
        &[ExactRational; 3],
        &ExactProbability,
        &mut ProbabilityTracker<'_>,
    ) -> Result<(), ProbabilityError>,
) -> Result<(), ProbabilityError> {
    if position == children.len() {
        tracker.checkpoint()?;
        return visitor(values, mass, tracker);
    }
    let row_count = children[position].rows().len();
    for index in 0..row_count {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let (value, row_mass) =
            children[position]
                .row_at(index)
                .ok_or(ProbabilityError::AnalysisInvariant {
                    description: "scalar FDN visitor row index escaped its child PMF",
                })?;
        let next_mass = checked_mul(mass, row_mass, tracker)?;
        values[position] = *value;
        visit_combinations(children, position + 1, values, &next_mass, tracker, visitor)?;
    }
    Ok(())
}

struct CombinationRows<'a> {
    children: [&'a FinitePmf<ExactRational>; 3],
    child_count: usize,
    indices: [usize; 3],
    first: bool,
    finished: bool,
    operation: ScalarOperation,
    rounding: RoundingConfig,
}

impl<'a> CombinationRows<'a> {
    fn new(
        children: &[&'a FinitePmf<ExactRational>],
        operation: ScalarOperation,
        rounding: RoundingConfig,
    ) -> Result<Self, ProbabilityError> {
        let first = *children
            .first()
            .ok_or(ProbabilityError::AnalysisInvariant {
                description: "scalar combination generator has no child distributions",
            })?;
        if children.len() > 3 {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "scalar combination generator exceeds its fixed arity",
            });
        }
        let mut fixed = [first; 3];
        for (index, child) in children.iter().copied().enumerate() {
            fixed[index] = child;
        }
        Ok(Self {
            children: fixed,
            child_count: children.len(),
            indices: [0; 3],
            first: true,
            finished: children.iter().any(|child| child.rows().len() == 0),
            operation,
            rounding,
        })
    }

    fn advance(&mut self) -> bool {
        if self.first {
            self.first = false;
            return !self.finished;
        }
        for position in (0..self.child_count).rev() {
            self.indices[position] += 1;
            if self.indices[position] < self.children[position].rows().len() {
                return true;
            }
            self.indices[position] = 0;
        }
        self.finished = true;
        false
    }

    fn next_success(
        &mut self,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<Option<(ExactRational, ExactProbability)>, ProbabilityError> {
        while self.advance() {
            tracker.checkpoint()?;
            let mut values = [ExactRational::ZERO; 3];
            let mut mass = ExactProbability::one();
            for position in 0..self.child_count {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                let (value, row_mass) = self.children[position]
                    .row_at(self.indices[position])
                    .ok_or(ProbabilityError::AnalysisInvariant {
                        description: "scalar combination index escaped its child PMF",
                    })?;
                values[position] = *value;
                mass = checked_mul(&mass, row_mass, tracker)?;
            }
            if let Some(outcome) = apply_operation(self.operation, &values, self.rounding)? {
                return Ok(Some((outcome, mass)));
            }
        }
        Ok(None)
    }
}

fn apply_operation(
    operation: ScalarOperation,
    values: &[ExactRational; 3],
    rounding: RoundingConfig,
) -> Result<Option<ExactRational>, ProbabilityError> {
    match operation {
        ScalarOperation::Unary(operator) => {
            Ok(crate::fdn::eval::apply_unary_value(operator, values[0]).ok())
        }
        ScalarOperation::Binary(operator) => {
            Ok(crate::fdn::eval::apply_binary_values(operator, values[0], values[1]).ok())
        }
        ScalarOperation::Function(function) => {
            let (b, c) = match function.arity() {
                1 => (None, None),
                2 => (Some(values[1]), None),
                3 => (Some(values[1]), Some(values[2])),
                _ => {
                    return Err(ProbabilityError::AnalysisInvariant {
                        description: "validated FDN function has unsupported arity",
                    });
                }
            };
            match crate::fdn::eval::apply_function_values(function, values[0], b, c, rounding) {
                Ok(value) => Ok(Some(value)),
                Err(FunctionValueError::Exact(_)) => Ok(None),
                Err(FunctionValueError::InvalidOperandShape) => {
                    Err(ProbabilityError::AnalysisInvariant {
                        description: "validated FDN function operand shape is inconsistent",
                    })
                }
            }
        }
    }
}

fn take_distribution(
    distributions: &mut [DistributionSlot],
    child: NodeId,
) -> Result<(FinitePmf<ExactRational>, u64), ProbabilityError> {
    let slot = distributions
        .get_mut(child.index())
        .ok_or(ProbabilityError::AnalysisInvariant {
            description: "validated FDN child distribution slot is missing",
        })?;
    let retained_memory = core::mem::replace(&mut slot.retained_memory, 0);
    let distribution = slot
        .distribution
        .take()
        .ok_or(ProbabilityError::AnalysisInvariant {
            description: "validated FDN child distribution is missing or reused",
        })?;
    Ok((distribution, retained_memory))
}
