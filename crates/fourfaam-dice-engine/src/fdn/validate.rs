//! Iterative RNG-free structural, semantic, and resource validation.

use alloc::vec::Vec;

use crate::error::{Error, InputError, ResourceLimit};
use crate::limits::check_limit;

use super::FDN_VERSION;
use super::ast::{Comparison, Condition, DicePool, NodeId, PoolFaces, PoolModifier, ScalarNode};
use super::error::{ExpressionProblem, FdnError, NonTerminatingModifier};
use super::limits::{ExpressionLimit, ExpressionLimits, check_expression_limit};

/// Static facts established by expression validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ValidationReport {
    structural_nodes: u64,
    scalar_depth: u64,
    minimum_logical_draws: u64,
    minimum_raw_rng_calls: u64,
    maximum_logical_draws: Option<u64>,
}

impl ValidationReport {
    pub(crate) const fn empty() -> Self {
        Self {
            structural_nodes: 0,
            scalar_depth: 0,
            minimum_logical_draws: 0,
            minimum_raw_rng_calls: 0,
            maximum_logical_draws: Some(0),
        }
    }

    /// Total nodes charged to the FDN node and work limits. This includes
    /// scalar expression nodes, pool modifiers, and each custom face entry.
    #[must_use]
    pub const fn structural_nodes(self) -> u64 {
        self.structural_nodes
    }

    /// Longest scalar expression path (a scalar leaf has depth one).
    #[must_use]
    pub const fn scalar_depth(self) -> u64 {
        self.scalar_depth
    }

    /// Guaranteed minimum logical dice draws, including guaranteed modifiers.
    #[must_use]
    pub const fn minimum_logical_draws(self) -> u64 {
        self.minimum_logical_draws
    }

    /// Guaranteed minimum raw RNG provider calls, excluding possible
    /// rejection-sampling retries. A physical one-face die needs no raw call;
    /// each guaranteed draw from a pool with multiple physical faces needs at
    /// least one.
    #[must_use]
    pub const fn minimum_raw_rng_calls(self) -> u64 {
        self.minimum_raw_rng_calls
    }

    /// Finite worst-case logical draws where statically knowable. `None`
    /// means an unbounded or unrepresentable maximum; runtime budgets still
    /// govern recursive and condition-dependent work.
    #[must_use]
    pub const fn maximum_logical_draws(self) -> Option<u64> {
        self.maximum_logical_draws
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PoolBounds {
    pub(crate) minimum_draws: u64,
    pub(crate) minimum_raw_calls: u64,
    pub(crate) maximum_draws: Option<u64>,
}

/// Validate a complete immutable scalar tree iteratively, without RNG use.
pub(crate) fn validate_expression(
    version: u16,
    nodes: &[ScalarNode],
    root: NodeId,
    limits: ExpressionLimits,
) -> Result<ValidationReport, FdnError> {
    if version != FDN_VERSION {
        return Err(Error::UnsupportedVersion {
            contract: "FDN notation",
            version,
        }
        .into());
    }
    if nodes.is_empty() || root.index() >= nodes.len() {
        return Err(FdnError::InvalidExpression {
            node: None,
            problem: ExpressionProblem::InvalidRoot,
        });
    }
    if root.index() != nodes.len() - 1 {
        return Err(FdnError::InvalidExpression {
            node: Some(root),
            problem: ExpressionProblem::RootMustBeFinalNode,
        });
    }
    if nodes.len() > u32::MAX as usize {
        return Err(FdnError::RepresentationLimit {
            resource: "scalar node count",
        });
    }

    // Account for all inline structural components before allocating validation
    // scratch or walking potentially large modifier/face arrays.
    let mut structural_nodes = 0_u64;
    for node in nodes {
        let weight = match node {
            ScalarNode::DicePool(pool) => structural_pool_weight(pool)?,
            _ => 1,
        };
        structural_nodes =
            structural_nodes
                .checked_add(weight)
                .ok_or(FdnError::RepresentationLimit {
                    resource: "structural node count",
                })?;
        check_expression_limit(ExpressionLimit::Nodes, limits.max_nodes, structural_nodes)?;
        check_limit(
            ResourceLimit::WorkUnits,
            limits.dice.max_work_units,
            structural_nodes,
        )?;
    }

    let mut parent_uses = Vec::new();
    parent_uses
        .try_reserve_exact(nodes.len())
        .map_err(|_| Error::AllocationFailed {
            collection: "FDN validation references",
        })?;
    let mut depths = Vec::new();
    depths
        .try_reserve_exact(nodes.len())
        .map_err(|_| Error::AllocationFailed {
            collection: "FDN validation depths",
        })?;
    for _ in 0..nodes.len() {
        parent_uses.push(0_u8);
        depths.push(0_u64);
    }

    let mut minimum_draws = 0_u64;
    let mut minimum_raw_calls = 0_u64;
    let mut maximum_draws = Some(0_u64);
    let mut root_depth = 0_u64;

    for (index, node) in nodes.iter().enumerate() {
        let node_id = NodeId::from_index(u32::try_from(index).map_err(|_| {
            FdnError::RepresentationLimit {
                resource: "scalar node identity",
            }
        })?);
        let mut depth = 1_u64;
        match node {
            ScalarNode::Integer(_) | ScalarNode::DicePool(_) => {}
            ScalarNode::Unary { operand, .. } => {
                visit_child(*operand, index, node_id, &mut parent_uses)?;
                depth = depths[operand.index()].checked_add(1).ok_or(
                    FdnError::RepresentationLimit {
                        resource: "expression depth",
                    },
                )?;
            }
            ScalarNode::Binary { left, right, .. } => {
                visit_child(*left, index, node_id, &mut parent_uses)?;
                visit_child(*right, index, node_id, &mut parent_uses)?;
                depth = depths[left.index()]
                    .max(depths[right.index()])
                    .checked_add(1)
                    .ok_or(FdnError::RepresentationLimit {
                        resource: "expression depth",
                    })?;
            }
            ScalarNode::FunctionCall {
                function,
                arguments,
            } => {
                if arguments.len() != function.arity() {
                    return Err(FdnError::FunctionArity {
                        function: *function,
                        expected: function.arity(),
                        actual: arguments.len(),
                    });
                }
                let mut maximum_child_depth = 0;
                for argument in arguments {
                    visit_child(*argument, index, node_id, &mut parent_uses)?;
                    maximum_child_depth = maximum_child_depth.max(depths[argument.index()]);
                }
                depth =
                    maximum_child_depth
                        .checked_add(1)
                        .ok_or(FdnError::RepresentationLimit {
                            resource: "expression depth",
                        })?;
            }
        }
        check_expression_limit(ExpressionLimit::Depth, limits.max_depth, depth)?;
        depths[index] = depth;
        if node_id == root {
            root_depth = depth;
        }

        if let ScalarNode::DicePool(pool) = node {
            let bounds = validate_pool(pool, limits, Some(node_id))?;
            minimum_draws = minimum_draws.checked_add(bounds.minimum_draws).ok_or(
                Error::arithmetic_overflow("summing FDN minimum logical draws"),
            )?;
            minimum_raw_calls = minimum_raw_calls
                .checked_add(bounds.minimum_raw_calls)
                .ok_or(Error::arithmetic_overflow(
                    "summing FDN minimum raw RNG calls",
                ))?;
            maximum_draws = add_optional(maximum_draws, bounds.maximum_draws);
        }
    }

    for (index, uses) in parent_uses.iter().copied().enumerate() {
        let expected = u8::from(index != root.index());
        if uses != expected {
            return Err(FdnError::InvalidExpression {
                node: Some(NodeId::from_index(index as u32)),
                problem: if uses == 0 {
                    ExpressionProblem::UnreachableNode
                } else {
                    ExpressionProblem::NodeUsedMoreThanOnce
                },
            });
        }
    }

    check_limit(
        ResourceLimit::LogicalDraws,
        limits.dice.max_logical_draws,
        minimum_draws,
    )?;
    // Every guaranteed draw from a pool with multiple physical faces needs
    // at least one provider call. One-face pools are deterministic; additional
    // rejection-sampling calls remain runtime-only and are charged by Budget.
    check_limit(
        ResourceLimit::RawRngCalls,
        limits.dice.max_raw_rng_calls,
        minimum_raw_calls,
    )?;
    let minimum_work =
        structural_nodes
            .checked_add(minimum_draws)
            .ok_or(Error::arithmetic_overflow(
                "summing FDN minimum work requirements",
            ))?;
    check_limit(
        ResourceLimit::WorkUnits,
        limits.dice.max_work_units,
        minimum_work,
    )?;

    Ok(ValidationReport {
        structural_nodes,
        scalar_depth: root_depth,
        minimum_logical_draws: minimum_draws,
        minimum_raw_rng_calls: minimum_raw_calls,
        maximum_logical_draws: maximum_draws,
    })
}

/// Validate face definitions and local pool mechanics, and calculate draw bounds.
pub(crate) fn validate_pool(
    pool: &DicePool,
    limits: ExpressionLimits,
    node: Option<NodeId>,
) -> Result<PoolBounds, FdnError> {
    if pool.count == 0 {
        return Err(Error::InvalidInput {
            field: "dice count",
            reason: InputError::MustBePositive,
        }
        .into());
    }
    validate_faces(&pool.faces, limits)?;

    let mut minimum_draws = pool.count;
    let mut maximum_draws = Some(pool.count);
    let mut minimum_active = pool.count;
    let mut maximum_active = Some(pool.count);
    let mut face_domain_unchanged = true;

    for (modifier_index, modifier) in pool.modifiers.iter().enumerate() {
        if modifier.is_terminal_reducer() && modifier_index + 1 != pool.modifiers.len() {
            return Err(FdnError::InvalidExpression {
                node,
                problem: ExpressionProblem::NonTerminalReducer { modifier_index },
            });
        }

        match modifier {
            PoolModifier::KeepHighest(requested) | PoolModifier::KeepLowest(requested) => {
                validate_selection(node, modifier_index, *requested, maximum_active)?;
                minimum_active = *requested;
                maximum_active = Some(*requested);
            }
            PoolModifier::DropHighest(requested) | PoolModifier::DropLowest(requested) => {
                validate_selection(node, modifier_index, *requested, maximum_active)?;
                // Saturate this abstract lower bound on possible active dice;
                // this is validation analysis, never game-result clamping.
                minimum_active = minimum_active.saturating_sub(*requested);
                maximum_active = maximum_active.map(|active| active - *requested);
            }
            PoolModifier::Reroll { mode, condition } => {
                if maximum_active == Some(0) {
                    continue;
                }
                let possibility =
                    face_domain_unchanged.then(|| condition_domain(&pool.faces, *condition));
                match mode {
                    super::ast::RerollMode::Once => match possibility {
                        Some((false, _)) => {}
                        Some((true, true)) => {
                            minimum_draws = minimum_draws.checked_add(minimum_active).ok_or(
                                Error::arithmetic_overflow("summing guaranteed FDN reroll draws"),
                            )?;
                            maximum_draws = add_optional(maximum_draws, maximum_active);
                        }
                        Some((true, false)) | None => {
                            maximum_draws = add_optional(maximum_draws, maximum_active);
                        }
                    },
                    super::ast::RerollMode::Recursive => match possibility {
                        Some((false, _)) => {}
                        Some((true, true)) => {
                            return Err(FdnError::InvalidExpression {
                                node,
                                problem: ExpressionProblem::ProvenNonTermination {
                                    modifier_index,
                                    modifier: NonTerminatingModifier::RecursiveReroll,
                                },
                            });
                        }
                        Some((true, false)) | None => maximum_draws = None,
                    },
                }
            }
            PoolModifier::Explode {
                condition,
                max_extra_rolls,
            } => {
                if maximum_active == Some(0) {
                    continue;
                }
                let trigger = match condition {
                    Some(condition) => *condition,
                    None => Condition::equal(maximum_face(&pool.faces).ok_or(
                        FdnError::InvalidExpression {
                            node,
                            problem: ExpressionProblem::EmptyCustomFaces,
                        },
                    )?),
                };
                let possibility =
                    face_domain_unchanged.then(|| condition_domain(&pool.faces, trigger));
                match max_extra_rolls {
                    Some(0) => {}
                    Some(extra_per_chain) => match possibility {
                        Some((false, _)) => {}
                        Some((true, _)) | None => {
                            if always_matches(possibility) {
                                let additional_minimum = minimum_active
                                    .checked_mul(*extra_per_chain)
                                    .ok_or(Error::arithmetic_overflow(
                                        "summing guaranteed bounded-explosion draws",
                                    ))?;
                                minimum_draws = minimum_draws
                                    .checked_add(additional_minimum)
                                    .ok_or(Error::arithmetic_overflow(
                                        "summing guaranteed bounded-explosion draws",
                                    ))?;
                                minimum_active = minimum_active
                                    .checked_add(additional_minimum)
                                    .ok_or(Error::arithmetic_overflow(
                                        "summing guaranteed bounded-explosion active dice",
                                    ))?;
                            }
                            let additional_max = maximum_active
                                .and_then(|active| active.checked_mul(*extra_per_chain));
                            maximum_draws = add_optional(maximum_draws, additional_max);
                            maximum_active = add_optional(maximum_active, additional_max);
                        }
                    },
                    None => match possibility {
                        Some((false, _)) => {}
                        Some((true, true)) => {
                            return Err(FdnError::InvalidExpression {
                                node,
                                problem: ExpressionProblem::ProvenNonTermination {
                                    modifier_index,
                                    modifier: NonTerminatingModifier::UnboundedExplosion,
                                },
                            });
                        }
                        Some((true, false)) | None => {
                            maximum_draws = None;
                            maximum_active = None;
                        }
                    },
                }
            }
            PoolModifier::FaceBound(_) => {
                // Subsequent tests may see transformed values. We deliberately
                // defer reachability proofs instead of making assumptions about
                // modifier/evaluator interactions.
                face_domain_unchanged = false;
            }
            PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_) => {}
        }
    }

    check_limit(
        ResourceLimit::LogicalDraws,
        limits.dice.max_logical_draws,
        minimum_draws,
    )?;
    let minimum_raw_calls = if pool.faces.face_count().is_some_and(|count| count > 1) {
        minimum_draws
    } else {
        0
    };
    check_limit(
        ResourceLimit::RawRngCalls,
        limits.dice.max_raw_rng_calls,
        minimum_raw_calls,
    )?;
    Ok(PoolBounds {
        minimum_draws,
        minimum_raw_calls,
        maximum_draws,
    })
}

fn validate_faces(faces: &PoolFaces, limits: ExpressionLimits) -> Result<(), FdnError> {
    match faces {
        PoolFaces::Standard { sides } => limits.dice.validate_sides(*sides)?,
        PoolFaces::Percentile => limits.dice.validate_sides(100)?,
        PoolFaces::Fate => limits.dice.validate_sides(3)?,
        PoolFaces::Custom(values) => {
            if values.is_empty() {
                return Err(FdnError::InvalidExpression {
                    node: None,
                    problem: ExpressionProblem::EmptyCustomFaces,
                });
            }
            limits.dice.validate_face_list_len(values.len())?;
            let face_count =
                u64::try_from(values.len()).map_err(|_| FdnError::RepresentationLimit {
                    resource: "custom face count",
                })?;
            limits.dice.validate_sides(face_count)?;
        }
    }
    Ok(())
}

fn structural_pool_weight(pool: &DicePool) -> Result<u64, FdnError> {
    let modifiers =
        u64::try_from(pool.modifiers.len()).map_err(|_| FdnError::RepresentationLimit {
            resource: "pool modifier count",
        })?;
    let faces = match &pool.faces {
        PoolFaces::Custom(values) => {
            u64::try_from(values.len()).map_err(|_| FdnError::RepresentationLimit {
                resource: "custom face count",
            })?
        }
        _ => 0,
    };
    1_u64
        .checked_add(modifiers)
        .and_then(|value| value.checked_add(faces))
        .ok_or(FdnError::RepresentationLimit {
            resource: "structural node count",
        })
}

fn validate_selection(
    node: Option<NodeId>,
    modifier_index: usize,
    requested: u64,
    maximum_active: Option<u64>,
) -> Result<(), FdnError> {
    if let Some(maximum_active) = maximum_active
        && requested > maximum_active
    {
        return Err(FdnError::InvalidExpression {
            node,
            problem: ExpressionProblem::SelectionExceedsKnownPool {
                modifier_index,
                requested,
                maximum_active,
            },
        });
    }
    Ok(())
}

fn visit_child(
    child: NodeId,
    parent_index: usize,
    parent_id: NodeId,
    parent_uses: &mut [u8],
) -> Result<(), FdnError> {
    let child_index = child.index();
    if child_index >= parent_index {
        return Err(FdnError::InvalidExpression {
            node: Some(parent_id),
            problem: ExpressionProblem::ForwardNodeReference,
        });
    }
    if parent_uses[child_index] != 0 {
        return Err(FdnError::InvalidExpression {
            node: Some(child),
            problem: ExpressionProblem::NodeUsedMoreThanOnce,
        });
    }
    parent_uses[child_index] = 1;
    Ok(())
}

fn add_optional(left: Option<u64>, right: Option<u64>) -> Option<u64> {
    match (left, right) {
        (Some(left), Some(right)) => left.checked_add(right),
        _ => None,
    }
}

fn always_matches(possibility: Option<(bool, bool)>) -> bool {
    possibility.is_some_and(|(any, all)| any && all)
}

fn condition_domain(faces: &PoolFaces, condition: Condition) -> (bool, bool) {
    match faces {
        PoolFaces::Standard { sides } => {
            let low = 1_i128;
            let high = i128::from(*sides);
            range_condition(condition, low, high)
        }
        PoolFaces::Percentile => range_condition(condition, 1, 100),
        PoolFaces::Fate => range_condition(condition, -1, 1),
        PoolFaces::Custom(values) => {
            let any = values
                .iter()
                .any(|value| condition.comparison.matches(*value, condition.value));
            let all = values
                .iter()
                .all(|value| condition.comparison.matches(*value, condition.value));
            (any, all)
        }
    }
}

fn range_condition(condition: Condition, low: i128, high: i128) -> (bool, bool) {
    let value = condition.value;
    match condition.comparison {
        Comparison::Equal => (value >= low && value <= high, low == high && low == value),
        Comparison::NotEqual => (low != high || low != value, value < low || value > high),
        Comparison::Greater => (high > value, low > value),
        Comparison::GreaterOrEqual => (high >= value, low >= value),
        Comparison::Less => (low < value, high < value),
        Comparison::LessOrEqual => (low <= value, high <= value),
    }
}

fn maximum_face(faces: &PoolFaces) -> Option<i128> {
    match faces {
        PoolFaces::Standard { sides } => Some(i128::from(*sides)),
        PoolFaces::Percentile => Some(100),
        PoolFaces::Fate => Some(1),
        PoolFaces::Custom(values) => values.iter().copied().max(),
    }
}
