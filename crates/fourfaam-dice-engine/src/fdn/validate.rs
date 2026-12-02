//! Iterative RNG-free structural, semantic, and resource validation.

use alloc::vec::Vec;

use crate::error::{Error, InputError, ResourceLimit};
use crate::limits::check_limit;

use super::FDN_VERSION;
use super::ast::{
    Comparison, Condition, DicePool, FaceBound, NodeId, PoolFaces, PoolModifier, ScalarNode,
};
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
    // Cache the physical sampling extrema once. Besides avoiding repeated
    // custom-face scans for default explosion triggers, these are the domain
    // used by every later replacement/additional roll, even after mi/ma.
    let raw_bounds = face_extrema(&pool.faces).ok_or(FdnError::InvalidExpression {
        node,
        problem: ExpressionProblem::EmptyCustomFaces,
    })?;

    let mut minimum_draws = pool.count;
    let mut maximum_draws = Some(pool.count);
    let mut minimum_active = pool.count;
    let mut maximum_active = Some(pool.count);
    let mut face_domain_unchanged = true;
    // Bounds are conservative extrema for values currently in the pool.
    // Witnesses are concrete reachable extrema used only to prove an entry
    // into an unbounded recursive modifier; lose them when an operation may
    // remove those particular values.
    let mut current_value_bounds = None;
    let mut current_value_witnesses = Some(raw_bounds);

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
                current_value_witnesses = None;
            }
            PoolModifier::DropHighest(requested) | PoolModifier::DropLowest(requested) => {
                validate_selection(node, modifier_index, *requested, maximum_active)?;
                // Saturate this abstract lower bound on possible active dice;
                // this is validation analysis, never game-result clamping.
                minimum_active = minimum_active.saturating_sub(*requested);
                maximum_active = maximum_active.map(|active| active - *requested);
                current_value_witnesses = None;
            }
            PoolModifier::Reroll { mode, condition } => {
                if maximum_active == Some(0) {
                    continue;
                }
                let active_domain = current_condition_domain(
                    &pool.faces,
                    face_domain_unchanged,
                    current_value_bounds,
                    *condition,
                );
                let entry_proven = provable_entry(
                    face_domain_unchanged,
                    active_domain,
                    current_value_witnesses,
                    maximum_active,
                    *condition,
                );
                let raw_domain = if face_domain_unchanged {
                    active_domain
                } else {
                    condition_domain(&pool.faces, *condition)
                };
                match mode {
                    super::ast::RerollMode::Once => {
                        if active_domain.1 {
                            minimum_draws = minimum_draws.checked_add(minimum_active).ok_or(
                                Error::arithmetic_overflow("summing guaranteed FDN reroll draws"),
                            )?;
                        }
                        if active_domain.0 {
                            maximum_draws = add_optional(maximum_draws, maximum_active);
                            if !face_domain_unchanged {
                                current_value_bounds = Some(union_bounds(
                                    current_value_bounds.unwrap_or(raw_bounds),
                                    raw_bounds,
                                ));
                                current_value_witnesses = reroll_witnesses(
                                    current_value_witnesses,
                                    *condition,
                                    active_domain.1,
                                    entry_proven,
                                    raw_bounds,
                                );
                            } else {
                                current_value_witnesses = None;
                            }
                        }
                    }
                    super::ast::RerollMode::Recursive => {
                        if raw_domain.1 && entry_proven {
                            return Err(FdnError::InvalidExpression {
                                node,
                                problem: ExpressionProblem::ProvenNonTermination {
                                    modifier_index,
                                    modifier: NonTerminatingModifier::RecursiveReroll,
                                },
                            });
                        }
                        if active_domain.1 {
                            minimum_draws = minimum_draws.checked_add(minimum_active).ok_or(
                                Error::arithmetic_overflow(
                                    "summing guaranteed recursive FDN reroll draws",
                                ),
                            )?;
                        }
                        if active_domain.0 {
                            maximum_draws = None;
                            if !face_domain_unchanged {
                                current_value_bounds = Some(union_bounds(
                                    current_value_bounds.unwrap_or(raw_bounds),
                                    raw_bounds,
                                ));
                            }
                            // The final sample is conditional on a raw
                            // nonmatching face; without a dedicated set of
                            // reachable values, retain no entry witnesses.
                            current_value_witnesses = None;
                        }
                    }
                }
            }
            PoolModifier::Explode {
                condition,
                max_extra_rolls,
            } => {
                if maximum_active == Some(0) {
                    continue;
                }
                if *max_extra_rolls == Some(0) {
                    continue;
                }
                let trigger = match condition {
                    Some(condition) => *condition,
                    None => Condition::equal(raw_bounds.1),
                };
                let active_domain = current_condition_domain(
                    &pool.faces,
                    face_domain_unchanged,
                    current_value_bounds,
                    trigger,
                );
                let entry_proven = provable_entry(
                    face_domain_unchanged,
                    active_domain,
                    current_value_witnesses,
                    maximum_active,
                    trigger,
                );
                let raw_domain = if face_domain_unchanged {
                    active_domain
                } else {
                    condition_domain(&pool.faces, trigger)
                };
                match max_extra_rolls {
                    Some(extra_per_chain) => {
                        if active_domain.0 {
                            // Every certainly-triggering root adds a first
                            // sample even when that sample's raw face may stop
                            // the chain. Further guaranteed samples require
                            // every raw face to keep matching.
                            let additional_minimum = if active_domain.1 {
                                let guaranteed_per_chain =
                                    if raw_domain.1 { *extra_per_chain } else { 1 };
                                minimum_active.checked_mul(guaranteed_per_chain).ok_or(
                                    Error::arithmetic_overflow(
                                        "summing guaranteed bounded-explosion draws",
                                    ),
                                )?
                            } else {
                                0
                            };
                            minimum_draws = minimum_draws.checked_add(additional_minimum).ok_or(
                                Error::arithmetic_overflow(
                                    "summing guaranteed bounded-explosion draws",
                                ),
                            )?;
                            minimum_active = minimum_active.checked_add(additional_minimum).ok_or(
                                Error::arithmetic_overflow(
                                    "summing guaranteed bounded-explosion active dice",
                                ),
                            )?;

                            // A chain can continue through all N extras iff
                            // some raw face can retrigger it; otherwise only
                            // its mandatory/possible first extra is possible.
                            let possible_per_chain =
                                if raw_domain.0 { *extra_per_chain } else { 1 };
                            let additional_max = maximum_active
                                .and_then(|active| active.checked_mul(possible_per_chain));
                            maximum_draws = add_optional(maximum_draws, additional_max);
                            maximum_active = add_optional(maximum_active, additional_max);

                            if !face_domain_unchanged {
                                current_value_bounds = Some(union_bounds(
                                    current_value_bounds.unwrap_or(raw_bounds),
                                    raw_bounds,
                                ));
                                if entry_proven {
                                    current_value_witnesses = Some(union_bounds(
                                        current_value_witnesses.unwrap_or(raw_bounds),
                                        raw_bounds,
                                    ));
                                }
                            }
                        }
                    }
                    None => {
                        if raw_domain.1 && entry_proven {
                            return Err(FdnError::InvalidExpression {
                                node,
                                problem: ExpressionProblem::ProvenNonTermination {
                                    modifier_index,
                                    modifier: NonTerminatingModifier::UnboundedExplosion,
                                },
                            });
                        }
                        if active_domain.1 {
                            minimum_draws = minimum_draws.checked_add(minimum_active).ok_or(
                                Error::arithmetic_overflow(
                                    "summing guaranteed unbounded-explosion draws",
                                ),
                            )?;
                        }
                        if active_domain.0 {
                            maximum_draws = None;
                            maximum_active = None;
                            if !face_domain_unchanged {
                                current_value_bounds = Some(union_bounds(
                                    current_value_bounds.unwrap_or(raw_bounds),
                                    raw_bounds,
                                ));
                                if entry_proven {
                                    current_value_witnesses = Some(union_bounds(
                                        current_value_witnesses.unwrap_or(raw_bounds),
                                        raw_bounds,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            PoolModifier::FaceBound(bound) => {
                let bounds = current_value_bounds.unwrap_or(raw_bounds);
                current_value_bounds = Some(apply_face_bound(bounds, *bound));
                current_value_witnesses =
                    current_value_witnesses.map(|witnesses| apply_face_bound(witnesses, *bound));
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

fn current_condition_domain(
    faces: &PoolFaces,
    face_domain_unchanged: bool,
    current_bounds: Option<(i128, i128)>,
    condition: Condition,
) -> (bool, bool) {
    if face_domain_unchanged {
        condition_domain(faces, condition)
    } else {
        current_bounds.map_or((true, false), |(low, high)| {
            range_condition(condition, low, high)
        })
    }
}

fn provable_entry(
    face_domain_unchanged: bool,
    active_domain: (bool, bool),
    witnesses: Option<(i128, i128)>,
    maximum_active: Option<u64>,
    condition: Condition,
) -> bool {
    if maximum_active == Some(0) {
        return false;
    }
    if face_domain_unchanged {
        // The raw-domain proof is exact for an untouched numeric domain,
        // including sparse custom face lists.
        active_domain.0
    } else {
        // Universal range proofs are sound even for sparse domains. Existential
        // proofs use concrete reachable witnesses, never a hull-only hit.
        active_domain.1
            || witnesses.is_some_and(|(low, high)| {
                condition.comparison.matches(low, condition.value)
                    || condition.comparison.matches(high, condition.value)
            })
    }
}

fn reroll_witnesses(
    witnesses: Option<(i128, i128)>,
    condition: Condition,
    all_match: bool,
    entry_proven: bool,
    raw_bounds: (i128, i128),
) -> Option<(i128, i128)> {
    let mut result: Option<(i128, i128)> = None;
    if !all_match {
        if let Some((low, high)) = witnesses {
            for value in [low, high] {
                if !condition.comparison.matches(value, condition.value) {
                    result = Some(
                        result.map_or((value, value), |(current_low, current_high)| {
                            (current_low.min(value), current_high.max(value))
                        }),
                    );
                }
            }
        }
    }
    if entry_proven {
        result = Some(result.map_or(raw_bounds, |current| union_bounds(current, raw_bounds)));
    }
    result
}

fn union_bounds(left: (i128, i128), right: (i128, i128)) -> (i128, i128) {
    (left.0.min(right.0), left.1.max(right.1))
}

fn apply_face_bound(bounds: (i128, i128), bound: FaceBound) -> (i128, i128) {
    match bound {
        FaceBound::Minimum(minimum) => (bounds.0.max(minimum), bounds.1.max(minimum)),
        FaceBound::Maximum(maximum) => (bounds.0.min(maximum), bounds.1.min(maximum)),
    }
}

fn face_extrema(faces: &PoolFaces) -> Option<(i128, i128)> {
    match faces {
        PoolFaces::Standard { sides } => Some((1, i128::from(*sides))),
        PoolFaces::Percentile => Some((1, 100)),
        PoolFaces::Fate => Some((-1, 1)),
        PoolFaces::Custom(values) => {
            let mut values = values.iter().copied();
            let first = values.next()?;
            Some(values.fold((first, first), |(low, high), value| {
                (low.min(value), high.max(value))
            }))
        }
    }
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
