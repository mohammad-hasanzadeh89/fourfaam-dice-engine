//! Bounded, deterministic evaluation of validated FDN expressions.
//!
//! Evaluation revalidates the immutable expression with the requested policy,
//! then follows typed child references left-to-right using an explicit stack.
//! Every dice occurrence is evaluated once. Sampling uses Phase 1's version-1
//! range reduction and one shared operation budget.

use alloc::vec::Vec;
use core::cmp::Ordering;
use core::fmt;

use crate::budget::{Budget, BudgetUsage};
use crate::error::{Error, InputError};
use crate::exact::{ExactError, ExactRational, RoundingConfig};
use crate::rng::RawU64Rng;
use crate::sampling::sample_below;

use super::ast::{
    BinaryOperator, Condition, DicePool, Expression, FaceBound, Function, NodeId, PoolFaces,
    PoolModifier, RerollMode, ScalarNode, UnaryOperator,
};
use super::error::FdnError;
use super::limits::ExpressionLimits;

#[cfg(feature = "serde")]
pub mod serde_trace;

/// Stable creation identity for one sampled die value within an evaluation.
///
/// IDs start at zero and increase in actual sample-consumption order across
/// the entire expression. A replacement gets a new ID; it never reuses the
/// identity of the value it replaced.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DieId(u64);

impl DieId {
    /// Return the zero-based creation number.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// Why a sampled die value exists in its lineage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DieLineage {
    /// One of the pool's initial dice.
    Initial,
    /// A once-only or recursive reroll replacement.
    Reroll,
    /// An extra value produced by an explosion chain.
    Explosion,
}

/// Final lifecycle state of a sample in the evaluated pool.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DieState {
    /// This sample is still an active value at the end of the pool.
    Active,
    /// A later reroll replaced this sample; it remains in the history.
    Replaced,
    /// A keep/drop modifier excluded this sample from the active pool.
    Dropped,
}

/// One sampled physical die value, including its original face position and
/// final lifecycle state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DieTrace {
    /// Stable identity assigned at sample creation.
    pub id: DieId,
    /// Initial die identity for the whole reroll/explosion lineage.
    pub root_id: DieId,
    /// Immediately preceding sample in this lineage, if this is a replacement
    /// or explosion value.
    pub parent_id: Option<DieId>,
    /// Initial, reroll, or explosion creation.
    pub lineage: DieLineage,
    /// Whether this sample belongs to the pool's initial index-ordered roll.
    pub is_initial: bool,
    /// Zero-based physical face position in the pool definition. For custom
    /// faces this is the ordered list index, so duplicate numeric faces remain
    /// distinguishable. Consult the corresponding expression node for the
    /// complete custom face list.
    pub face_index: u64,
    /// Numeric value returned by the sampled face before any `mi`/`ma` bound.
    pub sampled_value: i128,
    /// Current numeric value after any face-bound modifiers.
    pub value: i128,
    /// Final active, replaced, or dropped state.
    pub state: DieState,
}

/// A die identity and the numeric value it had in one active-pool snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DieValueSnapshot {
    /// Sample identity at this point in evaluation.
    pub id: DieId,
    /// Current numeric value at this point in evaluation.
    pub value: i128,
}

/// Face-definition shape used by one pool. Custom values are read from the
/// immutable expression node; sample records retain the selected list index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PoolFaceKind {
    /// One-based standard faces `1..=sides`.
    Standard { sides: u64 },
    /// Percentile faces `1..=100`.
    Percentile,
    /// Ordered Fate faces `[-1, 0, 1]`.
    Fate,
    /// Ordered custom numeric faces with the indicated number of entries.
    Custom { entries: u64 },
}

/// Scalar reduction applied to the active pool after all written modifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PoolReduction {
    /// Checked exact sum of active numeric values.
    Sum,
    /// Nonnegative number of active values satisfying this success condition.
    CountSuccess(Condition),
    /// Nonnegative number of active values satisfying this failure condition.
    CountFailure(Condition),
}

/// Detailed trace for one dice-pool occurrence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PoolTrace {
    /// Expression node that owns this pool occurrence.
    pub node: NodeId,
    /// Ordered face-definition shape. Custom face values and their order are
    /// available from this node in the evaluated immutable expression.
    pub face_kind: PoolFaceKind,
    /// Every sample in actual creation/RNG-consumption order, including
    /// replaced and dropped values.
    pub samples: Vec<DieTrace>,
    /// Each modifier in written order with active values before and after it.
    pub modifiers: Vec<ModifierTrace>,
    /// Active values after the final modifier, in stable creation order.
    pub final_active: Vec<DieValueSnapshot>,
    /// Sum, success count, or failure count used to reduce the pool.
    pub reduction: PoolReduction,
    /// Exact integer pool result before enclosing arithmetic.
    pub scalar_result: ExactRational,
}

/// Trace for one pool modifier, retaining its exact active-value transition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModifierTrace {
    /// Zero-based position in the pool's source-order modifier list.
    pub modifier_index: usize,
    /// The typed modifier that was applied.
    pub modifier: PoolModifier,
    /// Active values when this modifier began, in creation order.
    pub before: Vec<DieValueSnapshot>,
    /// Active values after this modifier, in creation order.
    pub after: Vec<DieValueSnapshot>,
    /// Samples excluded by this selection, listed in creation order.
    pub dropped_ids: Vec<DieId>,
    /// Samples replaced by this reroll, listed in replacement order.
    pub replaced_ids: Vec<DieId>,
    /// Result produced by a terminal `cs`/`cf`, if this is the reducer.
    pub scalar_result: Option<ExactRational>,
}

/// Operation represented by one scalar node in the detailed evaluation trace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScalarOperation {
    /// Integer literal.
    Integer { value: i128 },
    /// Dice pool reduction.
    DicePool,
    /// Unary operation over an earlier child node.
    Unary {
        operator: UnaryOperator,
        operand: NodeId,
    },
    /// Binary operation over left then right child nodes.
    Binary {
        operator: BinaryOperator,
        left: NodeId,
        right: NodeId,
    },
    /// Fixed pure function and its left-to-right argument nodes.
    Function {
        function: Function,
        arguments: Vec<NodeId>,
    },
}

/// One scalar-node evaluation, recorded in actual execution order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NodeTrace {
    /// Stable expression node identity.
    pub node: NodeId,
    /// Literal/operator/function responsible for the value.
    pub operation: ScalarOperation,
    /// Exact result of this node.
    pub value: ExactRational,
    /// Present only for a dice-pool node.
    pub pool: Option<PoolTrace>,
}

/// Ordered scalar evaluation trace. Child nodes always appear before the
/// operation that consumes them; left operands and function arguments are
/// evaluated left-to-right regardless of arena insertion order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EvaluationTrace {
    /// Root expression node.
    pub root: NodeId,
    /// Scalar evaluations in execution order.
    pub node_evaluations: Vec<NodeTrace>,
    /// Final root value, repeated here to make the trace self-describing.
    pub final_value: ExactRational,
}

/// Measurable logical trace-storage usage.
///
/// One entry is charged for each scalar operation record, child-node reference
/// stored in an operation, pool record, sample record, modifier record,
/// before/after value snapshot, dropped identity, and replaced identity. This
/// is a count of retained logical elements, not a byte estimate; every backing
/// vector also uses checked, fallible reservation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct TraceUsage {
    /// Number of retained logical trace elements.
    pub entries: u64,
}

/// Exact-evaluation policies layered over the shared expression/dice limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EvaluationConfig {
    /// Requested AST and Phase 1 policy caps. The expression is revalidated
    /// under these limits before any RNG call.
    pub expression_limits: ExpressionLimits,
    /// Generic exact rounding used only by the FDN `round()` function.
    pub rounding: RoundingConfig,
    /// Independent cap on retained logical trace elements. `None` disables
    /// this policy cap but never disables fallible allocation or checked work.
    pub max_trace_entries: Option<u64>,
}

impl EvaluationConfig {
    /// Construct a config using the requested expression and dice limits,
    /// generic rounding defaults, and the standard detailed-trace cap.
    #[must_use]
    pub const fn with_limits(expression_limits: ExpressionLimits) -> Self {
        Self {
            expression_limits,
            rounding: RoundingConfig {
                mode: crate::exact::RoundingMode::HalfUp,
                convention: crate::exact::RoundingConvention::Magnitude,
                minimum_magnitude: None,
            },
            max_trace_entries: Some(100_000),
        }
    }
}

impl Default for EvaluationConfig {
    fn default() -> Self {
        Self::with_limits(ExpressionLimits::default())
    }
}

/// Machine-readable category of a bounded evaluation failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EvaluationErrorKind {
    /// Revalidation rejected the expression under the requested policy.
    Validation(FdnError),
    /// Shared work, RNG, allocation, or checked pool-sum failure.
    Core(Error),
    /// Checked exact arithmetic or rounding failure.
    Exact(ExactError),
    /// A runtime-dependent selection exceeds the current active pool size.
    InvalidSelection { requested: u64, active: u64 },
    /// The independently configured detailed-trace cap was exhausted.
    TraceLimitExceeded { limit: u64, attempted: u64 },
    /// A hard integer or collection representation bound was reached.
    RepresentationLimit { resource: &'static str },
}

/// Evaluation error with scalar-node and pool-modifier context when available.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EvaluationError {
    /// Scalar expression occurrence associated with the failure.
    pub node: Option<NodeId>,
    /// Zero-based pool modifier index, when the failure occurred in a modifier.
    pub modifier_index: Option<usize>,
    /// Structured cause.
    pub kind: EvaluationErrorKind,
}

impl fmt::Display for EvaluationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(node) = self.node {
            write!(formatter, "FDN evaluation failed at node {}", node.as_u32())?;
        } else {
            formatter.write_str("FDN evaluation failed")?;
        }
        if let Some(modifier_index) = self.modifier_index {
            write!(formatter, ", modifier {modifier_index}")?;
        }
        write!(formatter, ": {:?}", self.kind)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for EvaluationError {}

/// Scalar result, complete ordered trace, and shared Phase 1 budget usage.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EvaluationResult {
    /// Exact scalar result at the root expression node.
    pub value: ExactRational,
    /// Ordered scalar and detailed pool trace.
    pub trace: EvaluationTrace,
    /// Shared deterministic-work, logical-draw, and raw-call usage.
    pub budget_usage: BudgetUsage,
    /// Independently measured trace storage.
    pub trace_usage: TraceUsage,
}

/// Evaluate a validated FDN expression with a caller-provided raw RNG.
///
/// The expression is revalidated under `config.expression_limits` and all
/// statically known minimum draws, raw calls, structural work, and mandatory
/// trace elements are preflighted before the first raw RNG call. Samples follow
/// expression child order, pool index order, reroll creation order, and
/// explosion-chain order. A runtime error may consume RNG state; evaluation
/// never promises rollback.
pub fn evaluate<R: RawU64Rng + ?Sized>(
    expression: &Expression,
    rng: &mut R,
    config: EvaluationConfig,
) -> Result<EvaluationResult, EvaluationError> {
    let mut batch = evaluate_ordered(&[expression], rng, config).map_err(|error| error.error)?;
    batch.evaluations.pop().ok_or_else(|| {
        representation_error("missing result from single FDN evaluation", None, None)
    })
}

/// Canonical internal evaluation of an ordered set of expressions. All static
/// minima and runtime counters share one operation budget and one trace budget.
pub(crate) struct BatchEvaluationResult {
    pub(crate) evaluations: Vec<EvaluationResult>,
    pub(crate) budget_usage: BudgetUsage,
    pub(crate) trace_usage: TraceUsage,
}

/// Failure from ordered evaluation, with the expression that failed at runtime
/// or validation; aggregate preflight failures have no single expression index.
pub(crate) struct BatchEvaluationError {
    pub(crate) expression_index: Option<u32>,
    pub(crate) error: EvaluationError,
}

pub(crate) fn evaluate_ordered<R: RawU64Rng + ?Sized>(
    expressions: &[&Expression],
    rng: &mut R,
    config: EvaluationConfig,
) -> Result<BatchEvaluationResult, BatchEvaluationError> {
    let mut reports = Vec::new();
    reports
        .try_reserve_exact(expressions.len())
        .map_err(|_| BatchEvaluationError {
            expression_index: None,
            error: allocation_error("FDN batch validation reports", None, None),
        })?;

    let mut total_draws = 0_u64;
    let mut total_raw_calls = 0_u64;
    let mut total_structural_nodes = 0_u64;
    let mut total_trace_entries = 0_u64;
    let mut total_arithmetic_dispatches = 0_u64;
    for (index, expression) in expressions.iter().copied().enumerate() {
        let expression_index = u32::try_from(index).ok();
        let report = expression
            .validate(config.expression_limits)
            .map_err(validation_error)
            .map_err(|error| BatchEvaluationError {
                expression_index,
                error,
            })?;
        let minimum_trace = minimum_trace_entries(expression, report.minimum_logical_draws())
            .map_err(|error| BatchEvaluationError {
                expression_index,
                error,
            })?;
        let arithmetic_dispatches =
            minimum_arithmetic_dispatches(expression).map_err(|error| BatchEvaluationError {
                expression_index,
                error,
            })?;
        total_draws = checked_batch_add(total_draws, report.minimum_logical_draws())?;
        total_raw_calls = checked_batch_add(total_raw_calls, report.minimum_raw_rng_calls())?;
        total_structural_nodes =
            checked_batch_add(total_structural_nodes, report.structural_nodes())?;
        total_trace_entries = checked_batch_add(total_trace_entries, minimum_trace)?;
        total_arithmetic_dispatches =
            checked_batch_add(total_arithmetic_dispatches, arithmetic_dispatches)?;
        reports.push(report);
    }

    if let Some(limit) = config.max_trace_entries
        && total_trace_entries > limit
    {
        return Err(BatchEvaluationError {
            expression_index: None,
            error: EvaluationError {
                node: None,
                modifier_index: None,
                kind: EvaluationErrorKind::TraceLimitExceeded {
                    limit,
                    attempted: total_trace_entries,
                },
            },
        });
    }

    let mut budget = Budget::new(config.expression_limits.dice);
    budget
        .preflight_draws(total_draws)
        .map_err(batch_core_error)?;
    budget
        .preflight_raw_calls(total_raw_calls)
        .map_err(batch_core_error)?;
    let mandatory_work = total_structural_nodes
        .checked_add(total_draws)
        .and_then(|value| value.checked_add(total_trace_entries))
        .and_then(|value| value.checked_add(total_arithmetic_dispatches))
        .ok_or_else(|| BatchEvaluationError {
            expression_index: None,
            error: representation_error("batch preflight work count", None, None),
        })?;
    budget
        .preflight_work(mandatory_work)
        .map_err(batch_core_error)?;

    let mut evaluations = Vec::new();
    evaluations
        .try_reserve_exact(expressions.len())
        .map_err(|_| BatchEvaluationError {
            expression_index: None,
            error: allocation_error("FDN batch results", None, None),
        })?;
    let mut trace_budget = TraceBudget::new(config.max_trace_entries);
    let mut next_die_id = 0_u64;
    for (index, (expression, report)) in expressions.iter().copied().zip(reports).enumerate() {
        let expression_index = u32::try_from(index).ok();
        budget
            .charge_work(report.structural_nodes())
            .map_err(|error| batch_core_error(error).with_index(expression_index))?;
        let result = evaluate_validated(
            expression,
            rng,
            config,
            &mut budget,
            &mut trace_budget,
            &mut next_die_id,
        )
        .map_err(|error| BatchEvaluationError {
            expression_index,
            error,
        })?;
        evaluations.push(result);
    }
    Ok(BatchEvaluationResult {
        evaluations,
        budget_usage: budget.usage(),
        trace_usage: trace_budget.usage(),
    })
}

fn checked_batch_add(current: u64, amount: u64) -> Result<u64, BatchEvaluationError> {
    current
        .checked_add(amount)
        .ok_or_else(|| BatchEvaluationError {
            expression_index: None,
            error: representation_error("batch preflight counter", None, None),
        })
}

fn batch_core_error(error: crate::error::Error) -> BatchEvaluationError {
    BatchEvaluationError {
        expression_index: None,
        error: core_error(error, None, None),
    }
}

impl BatchEvaluationError {
    fn with_index(mut self, expression_index: Option<u32>) -> Self {
        self.expression_index = expression_index;
        self
    }
}

fn evaluate_validated<R: RawU64Rng + ?Sized>(
    expression: &Expression,
    rng: &mut R,
    config: EvaluationConfig,
    budget: &mut Budget,
    trace_budget: &mut TraceBudget,
    next_die_id: &mut u64,
) -> Result<EvaluationResult, EvaluationError> {
    let node_count = expression.nodes().len();
    let mut values = fallible_vec(node_count, "FDN scalar values", None, None)?;
    for _ in 0..node_count {
        values.push(None);
    }
    let mut stack = Vec::new();
    let stack_capacity = node_count
        .checked_mul(2)
        .ok_or_else(|| representation_error("evaluation traversal capacity", None, None))?;
    stack
        .try_reserve_exact(stack_capacity)
        .map_err(|_| allocation_error("FDN evaluation traversal", None, None))?;
    stack.push(Frame::Visit(expression.root()));

    let mut trace_nodes = Vec::new();
    trace_nodes
        .try_reserve_exact(node_count)
        .map_err(|_| allocation_error("FDN scalar evaluation trace", None, None))?;

    while let Some(frame) = stack.pop() {
        match frame {
            Frame::Visit(node_id) => {
                let node = expression.node(node_id).ok_or_else(|| {
                    representation_error("validated expression node reference", Some(node_id), None)
                })?;
                match node {
                    ScalarNode::Integer(integer) => {
                        let value = ExactRational::from_integer(*integer);
                        append_node_trace(
                            node_id,
                            ScalarOperation::Integer { value: *integer },
                            value,
                            None,
                            &mut trace_nodes,
                            trace_budget,
                            budget,
                        )?;
                        set_value(&mut values, node_id, value)?;
                    }
                    ScalarNode::DicePool(pool) => {
                        // Reserve both the pool and scalar trace records before
                        // consuming this occurrence's first sample.
                        trace_budget.charge(2, budget, Some(node_id), None)?;
                        let (value, pool_trace) =
                            evaluate_pool(node_id, pool, rng, budget, trace_budget, next_die_id)?;
                        trace_nodes.push(NodeTrace {
                            node: node_id,
                            operation: ScalarOperation::DicePool,
                            value,
                            pool: Some(pool_trace),
                        });
                        set_value(&mut values, node_id, value)?;
                    }
                    ScalarNode::Unary { operand, .. } => {
                        push_frame(&mut stack, Frame::Apply(node_id), Some(node_id))?;
                        push_frame(&mut stack, Frame::Visit(*operand), Some(node_id))?;
                    }
                    ScalarNode::Binary { left, right, .. } => {
                        push_frame(&mut stack, Frame::Apply(node_id), Some(node_id))?;
                        // LIFO: push right first so left is evaluated first.
                        push_frame(&mut stack, Frame::Visit(*right), Some(node_id))?;
                        push_frame(&mut stack, Frame::Visit(*left), Some(node_id))?;
                    }
                    ScalarNode::FunctionCall { arguments, .. } => {
                        push_frame(&mut stack, Frame::Apply(node_id), Some(node_id))?;
                        for argument in arguments.iter().rev() {
                            push_frame(&mut stack, Frame::Visit(*argument), Some(node_id))?;
                        }
                    }
                }
            }
            Frame::Apply(node_id) => {
                let node = expression.node(node_id).ok_or_else(|| {
                    representation_error("validated expression node reference", Some(node_id), None)
                })?;
                budget
                    .charge_work(1)
                    .map_err(|error| core_error(error, Some(node_id), None))?;
                let trace_entries = scalar_trace_entries(node, node_id)?;
                trace_budget.charge(trace_entries, budget, Some(node_id), None)?;
                let operation = operation_for_node(node, node_id)?;
                let result = apply_scalar_node(node, &values, config.rounding, node_id)?;
                trace_nodes.push(NodeTrace {
                    node: node_id,
                    operation,
                    value: result,
                    pool: None,
                });
                set_value(&mut values, node_id, result)?;
            }
        }
    }

    let value = values
        .get(expression.root().index())
        .and_then(|value| *value)
        .ok_or_else(|| {
            representation_error("missing FDN root value", Some(expression.root()), None)
        })?;
    Ok(EvaluationResult {
        value,
        trace: EvaluationTrace {
            root: expression.root(),
            node_evaluations: trace_nodes,
            final_value: value,
        },
        budget_usage: budget.usage(),
        trace_usage: trace_budget.usage(),
    })
}

#[derive(Clone, Copy)]
enum Frame {
    Visit(NodeId),
    Apply(NodeId),
}

struct TraceBudget {
    max_entries: Option<u64>,
    entries: u64,
}

impl TraceBudget {
    const fn new(max_entries: Option<u64>) -> Self {
        Self {
            max_entries,
            entries: 0,
        }
    }

    fn charge(
        &mut self,
        entries: u64,
        budget: &mut Budget,
        node: Option<NodeId>,
        modifier_index: Option<usize>,
    ) -> Result<(), EvaluationError> {
        let attempted = self
            .entries
            .checked_add(entries)
            .ok_or_else(|| representation_error("trace entry count", node, modifier_index))?;
        if let Some(limit) = self.max_entries
            && attempted > limit
        {
            return Err(EvaluationError {
                node,
                modifier_index,
                kind: EvaluationErrorKind::TraceLimitExceeded { limit, attempted },
            });
        }
        budget
            .charge_work(entries)
            .map_err(|error| core_error(error, node, modifier_index))?;
        self.entries = attempted;
        Ok(())
    }

    const fn usage(&self) -> TraceUsage {
        TraceUsage {
            entries: self.entries,
        }
    }
}

fn evaluate_pool<R: RawU64Rng + ?Sized>(
    node: NodeId,
    pool: &DicePool,
    rng: &mut R,
    budget: &mut Budget,
    trace_budget: &mut TraceBudget,
    next_die_id: &mut u64,
) -> Result<(ExactRational, PoolTrace), EvaluationError> {
    let face_kind = face_kind(&pool.faces, node)?;
    let initial_capacity = usize::try_from(pool.count)
        .map_err(|_| representation_error("initial pool capacity", Some(node), None))?;
    let mut samples = Vec::new();
    samples
        .try_reserve_exact(initial_capacity)
        .map_err(|_| allocation_error("FDN die trace samples", Some(node), None))?;
    let mut active = Vec::new();
    active
        .try_reserve_exact(initial_capacity)
        .map_err(|_| allocation_error("FDN active dice", Some(node), None))?;
    let mut modifier_traces = Vec::new();
    modifier_traces
        .try_reserve_exact(pool.modifiers.len())
        .map_err(|_| allocation_error("FDN modifier trace", Some(node), None))?;

    let mut pool_trace = PoolTrace {
        node,
        face_kind,
        samples,
        modifiers: modifier_traces,
        final_active: Vec::new(),
        reduction: PoolReduction::Sum,
        scalar_result: ExactRational::ZERO,
    };

    for _ in 0..pool.count {
        let sample_index = sample_and_record(
            &pool.faces,
            rng,
            budget,
            trace_budget,
            &mut pool_trace.samples,
            next_die_id,
            node,
            None,
            DieLineage::Initial,
            None,
            None,
            true,
        )?;
        pool_trace.samples[sample_index].root_id = pool_trace.samples[sample_index].id;
        active.push(sample_index);
    }

    for (modifier_index, modifier) in pool.modifiers.iter().enumerate() {
        let mut modifier_trace = begin_modifier_trace(
            modifier_index,
            modifier,
            &active,
            &pool_trace.samples,
            budget,
            trace_budget,
            node,
        )?;
        match modifier {
            PoolModifier::KeepHighest(requested) => apply_selection(
                Selection::KeepHighest,
                *requested,
                &mut active,
                &mut pool_trace.samples,
                &mut modifier_trace,
                budget,
                trace_budget,
                node,
                modifier_index,
            )?,
            PoolModifier::KeepLowest(requested) => apply_selection(
                Selection::KeepLowest,
                *requested,
                &mut active,
                &mut pool_trace.samples,
                &mut modifier_trace,
                budget,
                trace_budget,
                node,
                modifier_index,
            )?,
            PoolModifier::DropHighest(requested) => apply_selection(
                Selection::DropHighest,
                *requested,
                &mut active,
                &mut pool_trace.samples,
                &mut modifier_trace,
                budget,
                trace_budget,
                node,
                modifier_index,
            )?,
            PoolModifier::DropLowest(requested) => apply_selection(
                Selection::DropLowest,
                *requested,
                &mut active,
                &mut pool_trace.samples,
                &mut modifier_trace,
                budget,
                trace_budget,
                node,
                modifier_index,
            )?,
            PoolModifier::Reroll { mode, condition } => apply_reroll(
                *mode,
                *condition,
                &pool.faces,
                rng,
                &mut active,
                &mut pool_trace.samples,
                &mut modifier_trace,
                next_die_id,
                budget,
                trace_budget,
                node,
                modifier_index,
            )?,
            PoolModifier::Explode {
                condition,
                max_extra_rolls,
            } => apply_explosion(
                *condition,
                *max_extra_rolls,
                &pool.faces,
                rng,
                &mut active,
                &mut pool_trace.samples,
                &mut modifier_trace,
                next_die_id,
                budget,
                trace_budget,
                node,
                modifier_index,
            )?,
            PoolModifier::FaceBound(bound) => apply_face_bound(
                *bound,
                &active,
                &mut pool_trace.samples,
                budget,
                node,
                modifier_index,
            )?,
            PoolModifier::CountSuccess(condition) => {
                let count = count_matches(
                    *condition,
                    &active,
                    &pool_trace.samples,
                    budget,
                    node,
                    modifier_index,
                )?;
                let result = ExactRational::from_integer(i128::from(count));
                modifier_trace.scalar_result = Some(result);
                pool_trace.reduction = PoolReduction::CountSuccess(*condition);
                pool_trace.scalar_result = result;
            }
            PoolModifier::CountFailure(condition) => {
                let count = count_matches(
                    *condition,
                    &active,
                    &pool_trace.samples,
                    budget,
                    node,
                    modifier_index,
                )?;
                let result = ExactRational::from_integer(i128::from(count));
                modifier_trace.scalar_result = Some(result);
                pool_trace.reduction = PoolReduction::CountFailure(*condition);
                pool_trace.scalar_result = result;
            }
        }
        modifier_trace.after = snapshots(
            &active,
            &pool_trace.samples,
            budget,
            trace_budget,
            Some(node),
            Some(modifier_index),
        )?;
        pool_trace.modifiers.push(modifier_trace);
    }

    pool_trace.final_active = snapshots(
        &active,
        &pool_trace.samples,
        budget,
        trace_budget,
        Some(node),
        None,
    )?;
    if matches!(pool_trace.reduction, PoolReduction::Sum) {
        let count = u64::try_from(active.len())
            .map_err(|_| representation_error("active pool size", Some(node), None))?;
        budget
            .charge_work(count)
            .map_err(|error| core_error(error, Some(node), None))?;
        let mut total = 0_i128;
        for &sample_index in &active {
            total = total
                .checked_add(pool_trace.samples[sample_index].value)
                .ok_or_else(|| {
                    core_error(
                        Error::arithmetic_overflow("summing active FDN pool values"),
                        Some(node),
                        None,
                    )
                })?;
        }
        pool_trace.scalar_result = ExactRational::from_integer(total);
    }
    Ok((pool_trace.scalar_result, pool_trace))
}

fn begin_modifier_trace(
    modifier_index: usize,
    modifier: &PoolModifier,
    active: &[usize],
    samples: &[DieTrace],
    budget: &mut Budget,
    trace_budget: &mut TraceBudget,
    node: NodeId,
) -> Result<ModifierTrace, EvaluationError> {
    trace_budget.charge(1, budget, Some(node), Some(modifier_index))?;
    let before = snapshots(
        active,
        samples,
        budget,
        trace_budget,
        Some(node),
        Some(modifier_index),
    )?;
    Ok(ModifierTrace {
        modifier_index,
        modifier: modifier.clone(),
        before,
        after: Vec::new(),
        dropped_ids: Vec::new(),
        replaced_ids: Vec::new(),
        scalar_result: None,
    })
}

#[derive(Clone, Copy)]
enum Selection {
    KeepHighest,
    KeepLowest,
    DropHighest,
    DropLowest,
}

impl Selection {
    const fn is_keep(self) -> bool {
        matches!(self, Self::KeepHighest | Self::KeepLowest)
    }

    const fn highest_first(self) -> bool {
        matches!(self, Self::KeepHighest | Self::DropHighest)
    }
}

// The modifier, state vectors, shared budget, and trace cap are independent
// resources; keeping them explicit makes every charged side effect visible.
#[allow(clippy::too_many_arguments)]
fn apply_selection(
    selection: Selection,
    requested: u64,
    active: &mut Vec<usize>,
    samples: &mut [DieTrace],
    trace: &mut ModifierTrace,
    budget: &mut Budget,
    trace_budget: &mut TraceBudget,
    node: NodeId,
    modifier_index: usize,
) -> Result<(), EvaluationError> {
    let active_count = u64::try_from(active.len()).map_err(|_| {
        representation_error("active selection size", Some(node), Some(modifier_index))
    })?;
    if requested > active_count {
        return Err(EvaluationError {
            node: Some(node),
            modifier_index: Some(modifier_index),
            kind: EvaluationErrorKind::InvalidSelection {
                requested,
                active: active_count,
            },
        });
    }
    budget
        .charge_work(active_count)
        .map_err(|error| core_error(error, Some(node), Some(modifier_index)))?;
    let requested = usize::try_from(requested)
        .map_err(|_| representation_error("selection count", Some(node), Some(modifier_index)))?;
    let drop_count = if selection.is_keep() {
        active.len().checked_sub(requested).ok_or_else(|| {
            representation_error("selection difference", Some(node), Some(modifier_index))
        })?
    } else {
        requested
    };
    let keep_count = active.len().checked_sub(drop_count).ok_or_else(|| {
        representation_error("selection survivor count", Some(node), Some(modifier_index))
    })?;

    let mut sorted_positions = Vec::new();
    sorted_positions
        .try_reserve_exact(active.len())
        .map_err(|_| allocation_error("FDN selection scratch", Some(node), Some(modifier_index)))?;
    for position in 0..active.len() {
        sorted_positions.push(position);
    }
    if requested != 0 && requested != active.len() {
        let sort_bound = sortable_work_bound(active.len()).ok_or_else(|| {
            representation_error("selection sort work", Some(node), Some(modifier_index))
        })?;
        budget
            .charge_work(sort_bound)
            .map_err(|error| core_error(error, Some(node), Some(modifier_index)))?;
        heapsort_by(&mut sorted_positions, |left, right| {
            let left_die = &samples[active[*left]];
            let right_die = &samples[active[*right]];
            let value_order = if selection.highest_first() {
                right_die.value.cmp(&left_die.value)
            } else {
                left_die.value.cmp(&right_die.value)
            };
            value_order.then_with(|| left_die.id.cmp(&right_die.id))
        });
    }

    let mut dropped_flags = Vec::new();
    dropped_flags
        .try_reserve_exact(active.len())
        .map_err(|_| allocation_error("FDN selection flags", Some(node), Some(modifier_index)))?;
    dropped_flags.resize(active.len(), false);
    let select_count = if selection.is_keep() {
        requested
    } else {
        drop_count
    };
    let drop_from_ranked = !selection.is_keep();
    for (rank, position) in sorted_positions.iter().copied().enumerate() {
        let selected = rank < select_count;
        let is_dropped = if drop_from_ranked {
            selected
        } else {
            !selected
        };
        dropped_flags[position] = is_dropped;
    }

    trace_budget.charge(
        u64::try_from(drop_count).map_err(|_| {
            representation_error("dropped trace count", Some(node), Some(modifier_index))
        })?,
        budget,
        Some(node),
        Some(modifier_index),
    )?;
    trace
        .dropped_ids
        .try_reserve_exact(drop_count)
        .map_err(|_| {
            allocation_error(
                "FDN dropped identity trace",
                Some(node),
                Some(modifier_index),
            )
        })?;
    let mut survivors = Vec::new();
    survivors.try_reserve_exact(keep_count).map_err(|_| {
        allocation_error("FDN selection survivors", Some(node), Some(modifier_index))
    })?;

    for (position, sample_index) in active.iter().copied().enumerate() {
        if dropped_flags[position] {
            samples[sample_index].state = DieState::Dropped;
            trace.dropped_ids.push(samples[sample_index].id);
        } else {
            survivors.push(sample_index);
        }
    }
    *active = survivors;
    Ok(())
}

// These explicit inputs are the independent pool state and operation-wide
// resources whose mutation/charging order is part of the evaluator contract.
#[allow(clippy::too_many_arguments)]
fn apply_reroll<R: RawU64Rng + ?Sized>(
    mode: RerollMode,
    condition: Condition,
    faces: &PoolFaces,
    rng: &mut R,
    active: &mut Vec<usize>,
    samples: &mut Vec<DieTrace>,
    trace: &mut ModifierTrace,
    next_die_id: &mut u64,
    budget: &mut Budget,
    trace_budget: &mut TraceBudget,
    node: NodeId,
    modifier_index: usize,
) -> Result<(), EvaluationError> {
    let active_count = u64::try_from(active.len()).map_err(|_| {
        representation_error("reroll active size", Some(node), Some(modifier_index))
    })?;
    budget
        .charge_work(active_count)
        .map_err(|error| core_error(error, Some(node), Some(modifier_index)))?;
    let mut targets = Vec::new();
    targets
        .try_reserve_exact(active.len())
        .map_err(|_| allocation_error("FDN reroll roots", Some(node), Some(modifier_index)))?;
    targets.extend_from_slice(active);
    let mut final_values = Vec::new();
    final_values
        .try_reserve_exact(targets.len())
        .map_err(|_| allocation_error("FDN reroll survivors", Some(node), Some(modifier_index)))?;

    for original_index in targets {
        let mut current_index = original_index;
        loop {
            budget
                .charge_work(1)
                .map_err(|error| core_error(error, Some(node), Some(modifier_index)))?;
            let current_value = samples[current_index].value;
            if !condition.comparison.matches(current_value, condition.value) {
                break;
            }
            // Trace the replaced identity before sampling, so a trace cap can
            // never be discovered after an otherwise unnecessary raw call.
            trace_budget.charge(1, budget, Some(node), Some(modifier_index))?;
            trace.replaced_ids.try_reserve(1).map_err(|_| {
                allocation_error(
                    "FDN replaced identity trace",
                    Some(node),
                    Some(modifier_index),
                )
            })?;
            let previous = &samples[current_index];
            let parent_id = previous.id;
            let root_id = previous.root_id;
            let replaced_id = previous.id;
            let replacement = sample_and_record(
                faces,
                rng,
                budget,
                trace_budget,
                samples,
                next_die_id,
                node,
                Some(modifier_index),
                DieLineage::Reroll,
                Some(parent_id),
                Some(root_id),
                false,
            )?;
            samples[current_index].state = DieState::Replaced;
            trace.replaced_ids.push(replaced_id);
            current_index = replacement;
            if mode == RerollMode::Once {
                break;
            }
        }
        final_values.push(current_index);
    }

    let sort_bound = sortable_work_bound(final_values.len()).ok_or_else(|| {
        representation_error("reroll order work", Some(node), Some(modifier_index))
    })?;
    budget
        .charge_work(sort_bound)
        .map_err(|error| core_error(error, Some(node), Some(modifier_index)))?;
    heapsort_by(&mut final_values, |left, right| {
        samples[*left].id.cmp(&samples[*right].id)
    });
    *active = final_values;
    Ok(())
}

// Keep RNG, budgets, lineage storage, and the modifier's active set explicit.
#[allow(clippy::too_many_arguments)]
fn apply_explosion<R: RawU64Rng + ?Sized>(
    condition: Option<Condition>,
    max_extra_rolls: Option<u64>,
    faces: &PoolFaces,
    rng: &mut R,
    active: &mut Vec<usize>,
    samples: &mut Vec<DieTrace>,
    _trace: &mut ModifierTrace,
    next_die_id: &mut u64,
    budget: &mut Budget,
    _trace_budget: &mut TraceBudget,
    node: NodeId,
    modifier_index: usize,
) -> Result<(), EvaluationError> {
    let trigger = match condition {
        Some(condition) => condition,
        None => Condition::equal(default_max_face(faces, budget, node, modifier_index)?),
    };
    let active_count = u64::try_from(active.len()).map_err(|_| {
        representation_error("explosion active size", Some(node), Some(modifier_index))
    })?;
    budget
        .charge_work(active_count)
        .map_err(|error| core_error(error, Some(node), Some(modifier_index)))?;
    let mut roots = Vec::new();
    roots
        .try_reserve_exact(active.len())
        .map_err(|_| allocation_error("FDN explosion roots", Some(node), Some(modifier_index)))?;
    roots.extend_from_slice(active);

    for root_index in roots {
        let root_id = samples[root_index].root_id;
        let mut current_index = root_index;
        let mut extras = 0_u64;
        loop {
            budget
                .charge_work(1)
                .map_err(|error| core_error(error, Some(node), Some(modifier_index)))?;
            if !trigger
                .comparison
                .matches(samples[current_index].value, trigger.value)
            {
                break;
            }
            if max_extra_rolls.is_some_and(|maximum| extras >= maximum) {
                break;
            }
            active.try_reserve(1).map_err(|_| {
                allocation_error(
                    "FDN exploded active values",
                    Some(node),
                    Some(modifier_index),
                )
            })?;
            let parent_id = samples[current_index].id;
            let extra = sample_and_record(
                faces,
                rng,
                budget,
                _trace_budget,
                samples,
                next_die_id,
                node,
                Some(modifier_index),
                DieLineage::Explosion,
                Some(parent_id),
                Some(root_id),
                false,
            )?;
            active.push(extra);
            current_index = extra;
            extras = extras.checked_add(1).ok_or_else(|| {
                representation_error("explosion chain counter", Some(node), Some(modifier_index))
            })?;
        }
    }
    let sort_bound = sortable_work_bound(active.len()).ok_or_else(|| {
        representation_error("explosion order work", Some(node), Some(modifier_index))
    })?;
    budget
        .charge_work(sort_bound)
        .map_err(|error| core_error(error, Some(node), Some(modifier_index)))?;
    heapsort_by(active, |left, right| {
        samples[*left].id.cmp(&samples[*right].id)
    });
    Ok(())
}

fn apply_face_bound(
    bound: FaceBound,
    active: &[usize],
    samples: &mut [DieTrace],
    budget: &mut Budget,
    node: NodeId,
    modifier_index: usize,
) -> Result<(), EvaluationError> {
    budget
        .charge_work(u64::try_from(active.len()).map_err(|_| {
            representation_error("face-bound active size", Some(node), Some(modifier_index))
        })?)
        .map_err(|error| core_error(error, Some(node), Some(modifier_index)))?;
    for sample_index in active.iter().copied() {
        let value = samples[sample_index].value;
        samples[sample_index].value = match bound {
            FaceBound::Minimum(minimum) if value < minimum => minimum,
            FaceBound::Maximum(maximum) if value > maximum => maximum,
            FaceBound::Minimum(_) | FaceBound::Maximum(_) => value,
        };
    }
    Ok(())
}

fn count_matches(
    condition: Condition,
    active: &[usize],
    samples: &[DieTrace],
    budget: &mut Budget,
    node: NodeId,
    modifier_index: usize,
) -> Result<u64, EvaluationError> {
    let work = u64::try_from(active.len())
        .map_err(|_| representation_error("count active size", Some(node), Some(modifier_index)))?;
    budget
        .charge_work(work)
        .map_err(|error| core_error(error, Some(node), Some(modifier_index)))?;
    let mut count = 0_u64;
    for sample_index in active {
        if condition
            .comparison
            .matches(samples[*sample_index].value, condition.value)
        {
            count = count.checked_add(1).ok_or_else(|| {
                representation_error("counted pool values", Some(node), Some(modifier_index))
            })?;
        }
    }
    Ok(count)
}

// The face mapper and all independent evaluation accounting stores are passed
// separately so draw ordering and each pre-sample charge remain auditable.
#[allow(clippy::too_many_arguments)]
fn sample_and_record<R: RawU64Rng + ?Sized>(
    faces: &PoolFaces,
    rng: &mut R,
    budget: &mut Budget,
    trace_budget: &mut TraceBudget,
    samples: &mut Vec<DieTrace>,
    next_die_id: &mut u64,
    node: NodeId,
    modifier_index: Option<usize>,
    lineage: DieLineage,
    parent_id: Option<DieId>,
    root_id: Option<DieId>,
    is_initial: bool,
) -> Result<usize, EvaluationError> {
    trace_budget.charge(1, budget, Some(node), modifier_index)?;
    samples
        .try_reserve(1)
        .map_err(|_| allocation_error("FDN die trace samples", Some(node), modifier_index))?;
    budget
        .charge_work(1)
        .map_err(|error| core_error(error, Some(node), modifier_index))?;
    if matches!(faces, PoolFaces::Custom(_)) {
        // Account for ordered custom-face access independently of the raw
        // range-reduction candidate work charged by the shared sampler.
        budget
            .charge_work(1)
            .map_err(|error| core_error(error, Some(node), modifier_index))?;
    }
    let (face_index, sampled_value) = sample_face(faces, rng, budget)
        .map_err(|error| core_error(error, Some(node), modifier_index))?;
    let id = DieId(*next_die_id);
    *next_die_id = next_die_id.checked_add(1).ok_or_else(|| {
        representation_error("stable die creation identity", Some(node), modifier_index)
    })?;
    let root_id = root_id.unwrap_or(id);
    let sample_index = samples.len();
    samples.push(DieTrace {
        id,
        root_id,
        parent_id,
        lineage,
        is_initial,
        face_index,
        sampled_value,
        value: sampled_value,
        state: DieState::Active,
    });
    Ok(sample_index)
}

fn sample_face<R: RawU64Rng + ?Sized>(
    faces: &PoolFaces,
    rng: &mut R,
    budget: &mut Budget,
) -> Result<(u64, i128), Error> {
    let (face_count, kind) = match faces {
        PoolFaces::Standard { sides } => (*sides, 0_u8),
        PoolFaces::Percentile => (100, 1),
        PoolFaces::Fate => (3, 2),
        PoolFaces::Custom(values) => (
            u64::try_from(values.len())
                .map_err(|_| Error::arithmetic_overflow("converting custom FDN face count"))?,
            3,
        ),
    };
    let position = sample_below(rng, u128::from(face_count), budget)?;
    let position = u64::try_from(position)
        .map_err(|_| Error::arithmetic_overflow("converting sampled FDN face index"))?;
    let value = match kind {
        0 => i128::from(
            position
                .checked_add(1)
                .ok_or_else(|| Error::arithmetic_overflow("mapping standard FDN face"))?,
        ),
        1 => i128::from(
            position
                .checked_add(1)
                .ok_or_else(|| Error::arithmetic_overflow("mapping percentile FDN face"))?,
        ),
        2 => match position {
            0 => -1,
            1 => 0,
            2 => 1,
            _ => {
                return Err(Error::InvalidInput {
                    field: "Fate face position",
                    reason: InputError::FacePositionOutOfBounds,
                });
            }
        },
        _ => {
            let index = usize::try_from(position)
                .map_err(|_| Error::arithmetic_overflow("converting custom FDN face index"))?;
            *faces
                .custom_values()
                .and_then(|values| values.get(index))
                .ok_or(Error::InvalidInput {
                    field: "custom FDN face position",
                    reason: InputError::FacePositionOutOfBounds,
                })?
        }
    };
    Ok((position, value))
}

fn default_max_face(
    faces: &PoolFaces,
    budget: &mut Budget,
    node: NodeId,
    modifier_index: usize,
) -> Result<i128, EvaluationError> {
    match faces {
        PoolFaces::Standard { sides } => Ok(i128::from(*sides)),
        PoolFaces::Percentile => Ok(100),
        PoolFaces::Fate => Ok(1),
        PoolFaces::Custom(values) => {
            budget
                .charge_work(u64::try_from(values.len()).map_err(|_| {
                    representation_error(
                        "custom maximum-face scan",
                        Some(node),
                        Some(modifier_index),
                    )
                })?)
                .map_err(|error| core_error(error, Some(node), Some(modifier_index)))?;
            values.iter().copied().max().ok_or(EvaluationError {
                node: Some(node),
                modifier_index: Some(modifier_index),
                kind: EvaluationErrorKind::Validation(FdnError::InvalidExpression {
                    node: Some(node),
                    problem: super::error::ExpressionProblem::EmptyCustomFaces,
                }),
            })
        }
    }
}

fn snapshots(
    active: &[usize],
    samples: &[DieTrace],
    budget: &mut Budget,
    trace_budget: &mut TraceBudget,
    node: Option<NodeId>,
    modifier_index: Option<usize>,
) -> Result<Vec<DieValueSnapshot>, EvaluationError> {
    let count = u64::try_from(active.len())
        .map_err(|_| representation_error("active snapshot size", node, modifier_index))?;
    trace_budget.charge(count, budget, node, modifier_index)?;
    let mut result = Vec::new();
    result
        .try_reserve_exact(active.len())
        .map_err(|_| allocation_error("FDN active-value snapshot", node, modifier_index))?;
    for sample_index in active {
        let sample = samples
            .get(*sample_index)
            .ok_or_else(|| representation_error("active sample reference", node, modifier_index))?;
        result.push(DieValueSnapshot {
            id: sample.id,
            value: sample.value,
        });
    }
    Ok(result)
}

fn face_kind(faces: &PoolFaces, node: NodeId) -> Result<PoolFaceKind, EvaluationError> {
    match faces {
        PoolFaces::Standard { sides } => Ok(PoolFaceKind::Standard { sides: *sides }),
        PoolFaces::Percentile => Ok(PoolFaceKind::Percentile),
        PoolFaces::Fate => Ok(PoolFaceKind::Fate),
        PoolFaces::Custom(values) => Ok(PoolFaceKind::Custom {
            entries: u64::try_from(values.len())
                .map_err(|_| representation_error("custom face count", Some(node), None))?,
        }),
    }
}

/// Apply one unary operator to an already evaluated exact value.
///
/// This is the canonical checked numeric implementation shared with exact
/// analysis; callers retain responsibility for attribution to an expression
/// node.
#[must_use = "checked arithmetic can fail and the result must be handled"]
pub(crate) fn apply_unary_value(
    operator: UnaryOperator,
    value: ExactRational,
) -> Result<ExactRational, ExactError> {
    match operator {
        UnaryOperator::Plus => Ok(value.unary_plus()),
        UnaryOperator::Minus => value.checked_neg(),
    }
}

/// Apply one binary operator to already evaluated exact values.
///
/// Operand order is canonical and significant for subtraction, division, and
/// remainder. This is shared with exact analysis so checked-domain failures
/// have the same behavior in both paths.
#[must_use = "checked arithmetic can fail and the result must be handled"]
pub(crate) fn apply_binary_values(
    operator: BinaryOperator,
    left: ExactRational,
    right: ExactRational,
) -> Result<ExactRational, ExactError> {
    match operator {
        BinaryOperator::Add => left.checked_add(right),
        BinaryOperator::Subtract => left.checked_sub(right),
        BinaryOperator::Multiply => left.checked_mul(right),
        BinaryOperator::Divide => left.checked_div(right),
        BinaryOperator::Remainder => left.checked_rem(right),
    }
}

/// Structured malformed fixed-argument shape error for function value helpers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FunctionValueError {
    /// A valid function shape reached a checked exact arithmetic failure.
    Exact(ExactError),
    /// Optional operand slots did not match the function's fixed arity.
    InvalidOperandShape,
}

impl From<ExactError> for FunctionValueError {
    fn from(error: ExactError) -> Self {
        Self::Exact(error)
    }
}

/// Apply a fixed-arity pure FDN function to values whose children were already
/// evaluated.
///
/// Exact signature: `(function, a, b: Option<_>, c: Option<_>, rounding) ->
/// Result<ExactRational, FunctionValueError>`. The optional slots encode the
/// fixed arity without allocating or dynamically dispatching on a slice; the
/// shape is checked here, while runtime callers separately resolve `NodeId`s
/// left-to-right and attach node context to exact failures.
#[must_use = "function arithmetic can fail and the result must be handled"]
pub(crate) fn apply_function_values(
    function: Function,
    a: ExactRational,
    b: Option<ExactRational>,
    c: Option<ExactRational>,
    rounding: RoundingConfig,
) -> Result<ExactRational, FunctionValueError> {
    let invalid_shape = || FunctionValueError::InvalidOperandShape;

    match function {
        Function::Min => match (b, c) {
            (Some(b), None) => Ok(a.min(b)),
            _ => Err(invalid_shape()),
        },
        Function::Max => match (b, c) {
            (Some(b), None) => Ok(a.max(b)),
            _ => Err(invalid_shape()),
        },
        Function::Clamp => match (b, c) {
            (Some(lower), Some(upper)) => Ok(a.clamp(lower, upper)?),
            _ => Err(invalid_shape()),
        },
        Function::Abs => {
            if b.is_some() || c.is_some() {
                return Err(invalid_shape());
            }
            Ok(a.checked_abs()?)
        }
        Function::Floor => {
            if b.is_some() || c.is_some() {
                return Err(invalid_shape());
            }
            Ok(ExactRational::from_integer(a.floor()?))
        }
        Function::Ceil => {
            if b.is_some() || c.is_some() {
                return Err(invalid_shape());
            }
            Ok(ExactRational::from_integer(a.ceil()?))
        }
        Function::Trunc => {
            if b.is_some() || c.is_some() {
                return Err(invalid_shape());
            }
            Ok(ExactRational::from_integer(a.trunc()?))
        }
        Function::Round => {
            if b.is_some() || c.is_some() {
                return Err(invalid_shape());
            }
            Ok(ExactRational::from_integer(a.round(rounding)?))
        }
    }
}

fn apply_scalar_node(
    node: &ScalarNode,
    values: &[Option<ExactRational>],
    rounding: RoundingConfig,
    node_id: NodeId,
) -> Result<ExactRational, EvaluationError> {
    match node {
        ScalarNode::Unary { operator, operand } => {
            let value = value_at(values, *operand, node_id)?;
            apply_unary_value(*operator, value).map_err(|error| exact_error(error, node_id, None))
        }
        ScalarNode::Binary {
            operator,
            left,
            right,
        } => {
            let left_value = value_at(values, *left, node_id)?;
            let right_value = value_at(values, *right, node_id)?;
            apply_binary_values(*operator, left_value, right_value)
                .map_err(|error| exact_error(error, node_id, None))
        }
        ScalarNode::FunctionCall {
            function,
            arguments,
        } => {
            let first_argument = arguments.first().copied().ok_or_else(|| {
                representation_error("FDN function first argument", Some(node_id), None)
            })?;
            let a = value_at(values, first_argument, node_id)?;
            let b = if function.arity() >= 2 {
                let second_argument = arguments.get(1).copied().ok_or_else(|| {
                    representation_error("FDN function second argument", Some(node_id), None)
                })?;
                Some(value_at(values, second_argument, node_id)?)
            } else {
                None
            };
            let c = if function.arity() >= 3 {
                let third_argument = arguments.get(2).copied().ok_or_else(|| {
                    representation_error("FDN function third argument", Some(node_id), None)
                })?;
                Some(value_at(values, third_argument, node_id)?)
            } else {
                None
            };
            apply_function_values(*function, a, b, c, rounding).map_err(|error| match error {
                FunctionValueError::Exact(error) => exact_error(error, node_id, None),
                FunctionValueError::InvalidOperandShape => {
                    representation_error("FDN function argument shape", Some(node_id), None)
                }
            })
        }
        ScalarNode::Integer(_) | ScalarNode::DicePool(_) => Err(representation_error(
            "scalar apply frame node type",
            Some(node_id),
            None,
        )),
    }
}

fn append_node_trace(
    node: NodeId,
    operation: ScalarOperation,
    value: ExactRational,
    pool: Option<PoolTrace>,
    trace: &mut Vec<NodeTrace>,
    trace_budget: &mut TraceBudget,
    budget: &mut Budget,
) -> Result<(), EvaluationError> {
    let modifier_index = None;
    let references = match &operation {
        ScalarOperation::Unary { .. } => 1_u64,
        ScalarOperation::Binary { .. } => 2,
        ScalarOperation::Function { arguments, .. } => {
            u64::try_from(arguments.len()).map_err(|_| {
                representation_error("trace child reference count", Some(node), modifier_index)
            })?
        }
        ScalarOperation::Integer { .. } | ScalarOperation::DicePool => 0,
    };
    trace_budget.charge(
        1_u64.checked_add(references).ok_or_else(|| {
            representation_error("trace operation size", Some(node), modifier_index)
        })?,
        budget,
        Some(node),
        modifier_index,
    )?;
    trace
        .try_reserve(1)
        .map_err(|_| allocation_error("FDN scalar evaluation trace", Some(node), modifier_index))?;
    trace.push(NodeTrace {
        node,
        operation,
        value,
        pool,
    });
    Ok(())
}

fn scalar_trace_entries(node: &ScalarNode, node_id: NodeId) -> Result<u64, EvaluationError> {
    let references = match node {
        ScalarNode::Unary { .. } => 1,
        ScalarNode::Binary { .. } => 2,
        ScalarNode::FunctionCall { arguments, .. } => {
            u64::try_from(arguments.len()).map_err(|_| {
                representation_error("trace child reference count", Some(node_id), None)
            })?
        }
        ScalarNode::Integer(_) | ScalarNode::DicePool(_) => 0,
    };
    references
        .checked_add(1)
        .ok_or_else(|| representation_error("trace operation size", Some(node_id), None))
}

fn operation_for_node(
    node: &ScalarNode,
    node_id: NodeId,
) -> Result<ScalarOperation, EvaluationError> {
    match node {
        ScalarNode::Integer(value) => Ok(ScalarOperation::Integer { value: *value }),
        ScalarNode::DicePool(_) => Ok(ScalarOperation::DicePool),
        ScalarNode::Unary { operator, operand } => Ok(ScalarOperation::Unary {
            operator: *operator,
            operand: *operand,
        }),
        ScalarNode::Binary {
            operator,
            left,
            right,
        } => Ok(ScalarOperation::Binary {
            operator: *operator,
            left: *left,
            right: *right,
        }),
        ScalarNode::FunctionCall {
            function,
            arguments,
        } => {
            let mut copied = Vec::new();
            copied.try_reserve_exact(arguments.len()).map_err(|_| {
                allocation_error("FDN trace function arguments", Some(node_id), None)
            })?;
            copied.extend_from_slice(arguments);
            Ok(ScalarOperation::Function {
                function: *function,
                arguments: copied,
            })
        }
    }
}

fn value_at(
    values: &[Option<ExactRational>],
    child: NodeId,
    parent: NodeId,
) -> Result<ExactRational, EvaluationError> {
    values
        .get(child.index())
        .and_then(|value| *value)
        .ok_or_else(|| representation_error("unevaluated FDN child", Some(parent), None))
}

fn set_value(
    values: &mut [Option<ExactRational>],
    node: NodeId,
    value: ExactRational,
) -> Result<(), EvaluationError> {
    let slot = values
        .get_mut(node.index())
        .ok_or_else(|| representation_error("FDN result node slot", Some(node), None))?;
    if slot.is_some() {
        return Err(representation_error(
            "duplicate FDN node evaluation",
            Some(node),
            None,
        ));
    }
    *slot = Some(value);
    Ok(())
}

fn push_frame(
    stack: &mut Vec<Frame>,
    frame: Frame,
    node: Option<NodeId>,
) -> Result<(), EvaluationError> {
    stack
        .try_reserve(1)
        .map_err(|_| allocation_error("FDN evaluation traversal", node, None))?;
    stack.push(frame);
    Ok(())
}

fn minimum_trace_entries(
    expression: &Expression,
    minimum_draws: u64,
) -> Result<u64, EvaluationError> {
    let mut entries = minimum_draws;
    for node in expression.nodes() {
        let addition =
            match node {
                ScalarNode::Integer(_) => 1,
                ScalarNode::DicePool(pool) => 2_u64
                    .checked_add(u64::try_from(pool.modifiers.len()).map_err(|_| {
                        representation_error("pool modifier trace count", None, None)
                    })?)
                    .ok_or_else(|| representation_error("minimum trace count", None, None))?,
                ScalarNode::Unary { .. } => 2,
                ScalarNode::Binary { .. } => 3,
                ScalarNode::FunctionCall { arguments, .. } => 1_u64
                    .checked_add(u64::try_from(arguments.len()).map_err(|_| {
                        representation_error("function trace reference count", None, None)
                    })?)
                    .ok_or_else(|| representation_error("minimum trace count", None, None))?,
            };
        entries = entries
            .checked_add(addition)
            .ok_or_else(|| representation_error("minimum trace count", None, None))?;
    }
    Ok(entries)
}

fn minimum_arithmetic_dispatches(expression: &Expression) -> Result<u64, EvaluationError> {
    let mut dispatches = 0_u64;
    for node in expression.nodes() {
        if matches!(
            node,
            ScalarNode::Unary { .. } | ScalarNode::Binary { .. } | ScalarNode::FunctionCall { .. }
        ) {
            dispatches = dispatches
                .checked_add(1)
                .ok_or_else(|| representation_error("minimum arithmetic dispatches", None, None))?;
        }
    }
    Ok(dispatches)
}

fn sortable_work_bound(len: usize) -> Option<u64> {
    let len = u64::try_from(len).ok()?;
    if len < 2 {
        return Some(0);
    }
    let mut reduced = len;
    let mut levels = 0_u64;
    while reduced > 1 {
        reduced = reduced.checked_add(1)?.checked_div(2)?;
        levels = levels.checked_add(1)?;
    }
    len.checked_mul(levels.checked_mul(4)?.checked_add(4)?)
}

/// In-place heapsort. It uses no hidden scratch allocation and its loop depth
/// is iterative even when expression policy caps are disabled.
fn heapsort_by<T, F>(values: &mut [T], mut compare: F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = values.len();
    let Some(last_parent) = len.checked_div(2).and_then(|half| half.checked_sub(1)) else {
        return;
    };
    for start in (0..=last_parent).rev() {
        sift_down(values, start, len, &mut compare);
    }
    let mut end = len;
    while end > 1 {
        let Some(new_end) = end.checked_sub(1) else {
            return;
        };
        values.swap(0, new_end);
        end = new_end;
        sift_down(values, 0, end, &mut compare);
    }
}

fn sift_down<T, F>(values: &mut [T], mut root: usize, end: usize, compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    while let Some(left) = root.checked_mul(2).and_then(|value| value.checked_add(1)) {
        if left >= end {
            break;
        }
        let child = match left.checked_add(1) {
            Some(right)
                if right < end && compare(&values[left], &values[right]) == Ordering::Less =>
            {
                right
            }
            _ => left,
        };
        if compare(&values[root], &values[child]) != Ordering::Less {
            break;
        }
        values.swap(root, child);
        root = child;
    }
}

fn fallible_vec<T>(
    capacity: usize,
    collection: &'static str,
    node: Option<NodeId>,
    modifier_index: Option<usize>,
) -> Result<Vec<T>, EvaluationError> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(capacity)
        .map_err(|_| allocation_error(collection, node, modifier_index))?;
    Ok(result)
}

fn validation_error(error: FdnError) -> EvaluationError {
    let (node, modifier_index) = match error {
        FdnError::InvalidExpression { node, problem } => {
            let modifier_index = match problem {
                super::error::ExpressionProblem::NonTerminalReducer { modifier_index }
                | super::error::ExpressionProblem::SelectionExceedsKnownPool {
                    modifier_index,
                    ..
                }
                | super::error::ExpressionProblem::ProvenNonTermination {
                    modifier_index, ..
                } => Some(modifier_index),
                _ => None,
            };
            (node, modifier_index)
        }
        _ => (None, None),
    };
    EvaluationError {
        node,
        modifier_index,
        kind: EvaluationErrorKind::Validation(error),
    }
}

fn exact_error(error: ExactError, node: NodeId, modifier_index: Option<usize>) -> EvaluationError {
    EvaluationError {
        node: Some(node),
        modifier_index,
        kind: EvaluationErrorKind::Exact(error),
    }
}

fn core_error(
    error: Error,
    node: Option<NodeId>,
    modifier_index: Option<usize>,
) -> EvaluationError {
    EvaluationError {
        node,
        modifier_index,
        kind: EvaluationErrorKind::Core(error),
    }
}

fn allocation_error(
    collection: &'static str,
    node: Option<NodeId>,
    modifier_index: Option<usize>,
) -> EvaluationError {
    core_error(Error::AllocationFailed { collection }, node, modifier_index)
}

fn representation_error(
    resource: &'static str,
    node: Option<NodeId>,
    modifier_index: Option<usize>,
) -> EvaluationError {
    EvaluationError {
        node,
        modifier_index,
        kind: EvaluationErrorKind::RepresentationLimit { resource },
    }
}
