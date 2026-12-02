//! Flat, versioned scalar FDN AST and safe programmatic construction.

use alloc::vec::Vec;

use crate::error::Error;

use super::FDN_VERSION;
use super::error::{ExpressionProblem, FdnError};
use super::limits::{ExpressionLimit, ExpressionLimits, check_expression_limit};
use super::validate::{ValidationReport, validate_expression, validate_pool};

/// Stable index of a scalar expression node in its owning expression/builder.
///
/// Node identities are local to one builder. The AST is stored in postorder,
/// and every child precedes its parent. Build distinct nodes for distinct
/// occurrences; a node is intentionally not shareable, avoiding ambiguous
/// repeated dice sampling and exponentially expanded expression graphs.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct NodeId(u32);

impl NodeId {
    /// Return the stable zero-based node index.
    #[must_use]
    pub const fn as_u32(self) -> u32 {
        self.0
    }

    pub(crate) const fn index(self) -> usize {
        self.0 as usize
    }

    pub(crate) const fn from_index(index: u32) -> Self {
        Self(index)
    }
}

/// Optional half-open UTF-8 byte origin for future parser/token diagnostics.
///
/// Programmatic expressions do not store spans. A parser can keep spans in a
/// parallel table keyed by stable [`NodeId`] and modifier position, while
/// lexical errors use token spans directly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceSpan {
    start_byte: u64,
    end_byte: u64,
}

impl SourceSpan {
    /// Construct a half-open source span when `start_byte <= end_byte`.
    #[must_use]
    pub const fn new(start_byte: u64, end_byte: u64) -> Option<Self> {
        if start_byte <= end_byte {
            Some(Self {
                start_byte,
                end_byte,
            })
        } else {
            None
        }
    }

    /// First UTF-8 byte offset (inclusive).
    #[must_use]
    pub const fn start_byte(self) -> u64 {
        self.start_byte
    }

    /// Final UTF-8 byte offset (exclusive).
    #[must_use]
    pub const fn end_byte(self) -> u64 {
        self.end_byte
    }
}

/// The only value kind in scalar FDN v1. Pool operations reduce to numbers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueKind {
    /// Signed numeric scalar, with exact arithmetic semantics supplied by the
    /// later numerical/evaluation layer.
    Number,
}

/// A numeric dice pool's ordered equally likely face definition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PoolFaces {
    /// Integer faces `1..=sides`, retaining the full positive `u64` range.
    Standard { sides: u64 },
    /// Percentile faces, equivalent to 100 standard faces.
    Percentile,
    /// Fate faces `[-1, 0, 1]` in that stable order.
    Fate,
    /// Ordered signed integer faces. Repeated entries are distinct physical
    /// outcomes and are retained exactly in the supplied order.
    Custom(Vec<i128>),
}

impl PoolFaces {
    /// Number of equally likely physical faces, if representable as `u64`.
    #[must_use]
    pub fn face_count(&self) -> Option<u64> {
        match self {
            Self::Standard { sides } => Some(*sides),
            Self::Percentile => Some(100),
            Self::Fate => Some(3),
            Self::Custom(values) => u64::try_from(values.len()).ok(),
        }
    }

    /// Ordered custom values, or `None` for a standard face shape.
    #[must_use]
    pub fn custom_values(&self) -> Option<&[i128]> {
        match self {
            Self::Custom(values) => Some(values),
            _ => None,
        }
    }
}

/// A pool with a positive count, numeric faces, and left-to-right modifiers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DicePool {
    /// Number of initial dice; zero is invalid.
    pub count: u64,
    /// Equally likely ordered numeric face definition.
    pub faces: PoolFaces,
    /// Pool operators in deterministic written order.
    pub modifiers: Vec<PoolModifier>,
}

/// A typed comparison condition used by pool modifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Condition {
    /// Comparison applied to each current numeric die value.
    pub comparison: Comparison,
    /// Signed comparison operand.
    pub value: i128,
}

impl Condition {
    /// Construct a comparison condition.
    #[must_use]
    pub const fn new(comparison: Comparison, value: i128) -> Self {
        Self { comparison, value }
    }

    /// Construct the shorthand equality condition (for example `r1`).
    #[must_use]
    pub const fn equal(value: i128) -> Self {
        Self::new(Comparison::Equal, value)
    }
}

/// Scalar comparison operations available to FDN conditions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Comparison {
    /// `=`
    Equal,
    /// `!=`
    NotEqual,
    /// `>`
    Greater,
    /// `>=`
    GreaterOrEqual,
    /// `<`
    Less,
    /// `<=`
    LessOrEqual,
}

impl Comparison {
    /// Evaluate this comparison using checked-domain integer operands.
    #[must_use]
    pub const fn matches(self, left: i128, right: i128) -> bool {
        match self {
            Self::Equal => left == right,
            Self::NotEqual => left != right,
            Self::Greater => left > right,
            Self::GreaterOrEqual => left >= right,
            Self::Less => left < right,
            Self::LessOrEqual => left <= right,
        }
    }
}

/// Reroll evaluation mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RerollMode {
    /// Replace each matching value at most once in this modifier.
    Once,
    /// Continue sampling a matching die until it no longer matches.
    Recursive,
}

/// Per-value minimum or maximum face bound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FaceBound {
    /// Raise values below the operand to the operand (`miN`).
    Minimum(i128),
    /// Lower values above the operand to the operand (`maN`).
    Maximum(i128),
}

/// FDN pool modifiers, retained in source/evaluation order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PoolModifier {
    /// Keep the highest `N` active values; `N = 0` is legal.
    KeepHighest(u64),
    /// Keep the lowest `N` active values; `N = 0` is legal.
    KeepLowest(u64),
    /// Drop the highest `N` active values; `N = 0` is legal.
    DropHighest(u64),
    /// Drop the lowest `N` active values; `N = 0` is legal.
    DropLowest(u64),
    /// Reroll values matching the condition once or recursively.
    Reroll {
        /// Once-only or recursive mode.
        mode: RerollMode,
        /// Values that trigger the reroll.
        condition: Condition,
    },
    /// Add extra rolls when the condition matches. `None` for the bound means
    /// unbounded recursive explosions; `Some(0)` explicitly adds no dice.
    Explode {
        /// `None` means the die definition's maximum face.
        condition: Option<Condition>,
        /// Maximum extra rolls per chain, or `None` for unbounded explosions.
        max_extra_rolls: Option<u64>,
    },
    /// Apply `mi`/`ma` to each current active numeric value.
    FaceBound(FaceBound),
    /// Reduce the pool to the nonnegative count of matching active values.
    CountSuccess(Condition),
    /// Reduce the pool to the nonnegative count of matching failure values.
    CountFailure(Condition),
}

impl PoolModifier {
    pub(crate) const fn is_terminal_reducer(&self) -> bool {
        matches!(self, Self::CountSuccess(_) | Self::CountFailure(_))
    }
}

/// Unary numeric FDN operators.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnaryOperator {
    /// Unary plus.
    Plus,
    /// Unary minus.
    Minus,
}

/// Binary numeric FDN operators.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BinaryOperator {
    /// Addition.
    Add,
    /// Subtraction.
    Subtract,
    /// Multiplication.
    Multiply,
    /// Exact division (the numerical layer defines its rational representation).
    Divide,
    /// Remainder with the v1 toward-zero quotient convention.
    Remainder,
}

/// Fixed pure scalar functions in the existing FDN vocabulary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Function {
    /// `min(a, b)`
    Min,
    /// `max(a, b)`
    Max,
    /// `clamp(value, lower, upper)`
    Clamp,
    /// `abs(value)`
    Abs,
    /// `floor(value)`
    Floor,
    /// `ceil(value)`
    Ceil,
    /// `trunc(value)`
    Trunc,
    /// `round(value)` using the supplied generic rounding configuration.
    Round,
}

impl Function {
    /// Exact argument count for this function in FDN v1.
    #[must_use]
    pub const fn arity(self) -> usize {
        match self {
            Self::Min | Self::Max => 2,
            Self::Clamp => 3,
            Self::Abs | Self::Floor | Self::Ceil | Self::Trunc | Self::Round => 1,
        }
    }
}

/// One flat scalar node. Every variant has numeric value kind in FDN v1.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScalarNode {
    /// Signed integer literal, within the AST's i128-compatible numeric domain.
    Integer(i128),
    /// Numeric dice pool reduced to a scalar.
    DicePool(DicePool),
    /// Unary `+` or `-`.
    Unary {
        /// Operator.
        operator: UnaryOperator,
        /// Earlier postorder node containing the numeric operand.
        operand: NodeId,
    },
    /// Binary arithmetic operation.
    Binary {
        /// Operator.
        operator: BinaryOperator,
        /// Earlier left operand.
        left: NodeId,
        /// Earlier right operand.
        right: NodeId,
    },
    /// Fixed pure function and ordered numeric argument nodes.
    FunctionCall {
        /// Called function.
        function: Function,
        /// Earlier argument nodes in left-to-right order.
        arguments: Vec<NodeId>,
    },
}

impl ScalarNode {
    /// The scalar v1 value kind produced by every node.
    #[must_use]
    pub const fn value_kind(&self) -> ValueKind {
        ValueKind::Number
    }
}

/// Validated, immutable, versioned scalar FDN expression.
///
/// Nodes use flat postorder storage rather than recursive ownership. Thus even
/// expressions built with trusted caps disabled can be validated and dropped
/// without recursive stack growth. Access nodes with [`Expression::nodes`] and
/// resolve child [`NodeId`]s through [`Expression::node`].
#[derive(Debug)]
pub struct Expression {
    version: u16,
    nodes: Vec<ScalarNode>,
    root: NodeId,
    report: ValidationReport,
}

impl Expression {
    /// FDN notation version used to construct this expression.
    #[must_use]
    pub const fn version(&self) -> u16 {
        self.version
    }

    /// Stable root node identity.
    #[must_use]
    pub const fn root(&self) -> NodeId {
        self.root
    }

    /// Number of stored scalar expression nodes (modifiers and custom faces
    /// contribute additional units to the configured total-node limit).
    #[must_use]
    pub fn scalar_node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Borrow nodes in stable postorder; children always precede their parent.
    #[must_use]
    pub fn nodes(&self) -> &[ScalarNode] {
        &self.nodes
    }

    /// Resolve a node identity without exposing mutable AST storage.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&ScalarNode> {
        self.nodes.get(id.index())
    }

    /// Validation/resource facts established at construction.
    #[must_use]
    pub const fn validation_report(&self) -> ValidationReport {
        self.report
    }

    /// Revalidate this expression under another policy configuration.
    pub fn validate(&self, limits: ExpressionLimits) -> Result<ValidationReport, FdnError> {
        validate_expression(self.version, &self.nodes, self.root, limits)
    }

    /// Check a parser's UTF-8 byte length before tokenization. Programmatic
    /// expressions do not carry a source string or require source spans.
    pub fn validate_source_bytes(
        source_bytes: usize,
        limits: ExpressionLimits,
    ) -> Result<(), FdnError> {
        limits.validate_source_bytes(source_bytes)
    }
}

/// Safe programmatic constructor for one flat scalar expression tree.
///
/// References must point to already-added nodes. Each node may be used once;
/// create a second node for a second syntactic occurrence. The builder checks
/// policy caps and uses fallible reservations. No recursive AST ownership is
/// introduced, including when all policy caps are disabled.
#[derive(Debug)]
pub struct ExpressionBuilder {
    version: u16,
    limits: ExpressionLimits,
    nodes: Vec<ScalarNode>,
    depths: Vec<u64>,
    parent_uses: Vec<u8>,
    structural_nodes: u64,
    minimum_draws: u64,
    minimum_raw_calls: u64,
}

impl ExpressionBuilder {
    /// Start a builder using the current notation version and safe defaults.
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(ExpressionLimits::default())
    }

    /// Start a builder using the current notation version and supplied caps.
    #[must_use]
    pub fn with_limits(limits: ExpressionLimits) -> Self {
        Self {
            version: FDN_VERSION,
            limits,
            nodes: Vec::new(),
            depths: Vec::new(),
            parent_uses: Vec::new(),
            structural_nodes: 0,
            minimum_draws: 0,
            minimum_raw_calls: 0,
        }
    }

    /// Start a builder for a requested FDN notation version.
    ///
    /// Unsupported versions are rejected through the shared structured
    /// `Error::UnsupportedVersion` contract rather than reinterpreted.
    pub fn new_versioned(version: u16, limits: ExpressionLimits) -> Result<Self, FdnError> {
        if version != FDN_VERSION {
            return Err(Error::UnsupportedVersion {
                contract: "FDN notation",
                version,
            }
            .into());
        }
        let mut builder = Self::with_limits(limits);
        builder.version = version;
        Ok(builder)
    }

    /// Add a signed integer literal.
    pub fn integer(&mut self, value: i128) -> Result<NodeId, FdnError> {
        self.insert(ScalarNode::Integer(value), &[], 1, 0, 0)
    }

    /// Add and locally validate a numeric dice pool.
    pub fn dice_pool(&mut self, pool: DicePool) -> Result<NodeId, FdnError> {
        let weight = structural_weight(&pool)?;
        self.preflight_structural_weight(weight)?;
        let bounds = validate_pool(&pool, self.limits, None)?;
        self.insert(
            ScalarNode::DicePool(pool),
            &[],
            weight,
            bounds.minimum_draws,
            bounds.minimum_raw_calls,
        )
    }

    /// Convenience form of [`ExpressionBuilder::dice_pool`].
    pub fn pool(
        &mut self,
        count: u64,
        faces: PoolFaces,
        modifiers: Vec<PoolModifier>,
    ) -> Result<NodeId, FdnError> {
        self.dice_pool(DicePool {
            count,
            faces,
            modifiers,
        })
    }

    /// Add unary arithmetic over an earlier scalar node.
    pub fn unary(&mut self, operator: UnaryOperator, operand: NodeId) -> Result<NodeId, FdnError> {
        self.insert(ScalarNode::Unary { operator, operand }, &[operand], 1, 0, 0)
    }

    /// Add binary arithmetic over two distinct earlier occurrence nodes.
    pub fn binary(
        &mut self,
        operator: BinaryOperator,
        left: NodeId,
        right: NodeId,
    ) -> Result<NodeId, FdnError> {
        self.insert(
            ScalarNode::Binary {
                operator,
                left,
                right,
            },
            &[left, right],
            1,
            0,
            0,
        )
    }

    /// Add a fixed mathematical function call with ordered numeric arguments.
    pub fn function(
        &mut self,
        function: Function,
        arguments: Vec<NodeId>,
    ) -> Result<NodeId, FdnError> {
        let expected = function.arity();
        if arguments.len() != expected {
            return Err(FdnError::FunctionArity {
                function,
                expected,
                actual: arguments.len(),
            });
        }
        let plan = self.prepare_insert(&arguments, 1, 0, 0)?;
        for child in &arguments {
            self.parent_uses[child.index()] = 1;
        }
        Ok(self.finish_insert(
            ScalarNode::FunctionCall {
                function,
                arguments,
            },
            plan,
        ))
    }

    /// Finish the single expression rooted at `root` and validate its complete
    /// structure, version, semantics, and resource requirements without RNG.
    pub fn build(self, root: NodeId) -> Result<Expression, FdnError> {
        let mut expression = Expression {
            version: self.version,
            nodes: self.nodes,
            root,
            report: ValidationReport::empty(),
        };
        expression.report = validate_expression(
            expression.version,
            &expression.nodes,
            expression.root,
            self.limits,
        )?;
        Ok(expression)
    }

    /// Check parser-provided source bytes against this builder's byte cap.
    pub fn validate_source_bytes(&self, source_bytes: usize) -> Result<(), FdnError> {
        self.limits.validate_source_bytes(source_bytes)
    }

    fn preflight_structural_weight(&self, weight: u64) -> Result<(), FdnError> {
        let attempted =
            self.structural_nodes
                .checked_add(weight)
                .ok_or(FdnError::RepresentationLimit {
                    resource: "structural node count",
                })?;
        check_expression_limit(ExpressionLimit::Nodes, self.limits.max_nodes, attempted)?;
        let minimum_work =
            attempted
                .checked_add(self.minimum_draws)
                .ok_or(Error::arithmetic_overflow(
                    "summing FDN minimum work during construction",
                ))?;
        check_limit_work(self.limits.dice.max_work_units, minimum_work)
    }

    fn insert(
        &mut self,
        node: ScalarNode,
        children: &[NodeId],
        weight: u64,
        draw_increment: u64,
        raw_call_increment: u64,
    ) -> Result<NodeId, FdnError> {
        let plan = self.prepare_insert(children, weight, draw_increment, raw_call_increment)?;
        for child in children {
            self.parent_uses[child.index()] = 1;
        }
        Ok(self.finish_insert(node, plan))
    }

    fn prepare_insert(
        &mut self,
        children: &[NodeId],
        weight: u64,
        draw_increment: u64,
        raw_call_increment: u64,
    ) -> Result<(NodeId, u64, u64, u64, u64), FdnError> {
        let index = u32::try_from(self.nodes.len()).map_err(|_| FdnError::RepresentationLimit {
            resource: "scalar node identity",
        })?;
        if self.nodes.len() >= u32::MAX as usize {
            return Err(FdnError::RepresentationLimit {
                resource: "scalar node count",
            });
        }
        let next_structural_nodes =
            self.structural_nodes
                .checked_add(weight)
                .ok_or(FdnError::RepresentationLimit {
                    resource: "structural node count",
                })?;
        check_expression_limit(
            ExpressionLimit::Nodes,
            self.limits.max_nodes,
            next_structural_nodes,
        )?;
        check_limit_work(self.limits.dice.max_work_units, next_structural_nodes)?;
        let next_minimum_draws =
            self.minimum_draws
                .checked_add(draw_increment)
                .ok_or(Error::arithmetic_overflow(
                    "summing FDN minimum logical draws during construction",
                ))?;
        check_limit_draws(
            self.limits.dice.max_logical_draws,
            next_minimum_draws,
            crate::error::ResourceLimit::LogicalDraws,
        )?;
        let next_minimum_raw_calls = self
            .minimum_raw_calls
            .checked_add(raw_call_increment)
            .ok_or(Error::arithmetic_overflow(
                "summing FDN minimum raw RNG calls during construction",
            ))?;
        check_limit_draws(
            self.limits.dice.max_raw_rng_calls,
            next_minimum_raw_calls,
            crate::error::ResourceLimit::RawRngCalls,
        )?;
        let minimum_work = next_structural_nodes
            .checked_add(next_minimum_draws)
            .ok_or(Error::arithmetic_overflow(
                "summing FDN minimum work during construction",
            ))?;
        check_limit_work(self.limits.dice.max_work_units, minimum_work)?;

        let mut depth = 1_u64;
        for (position, child) in children.iter().enumerate() {
            let child_index = child.index();
            if child_index >= self.nodes.len() {
                return Err(FdnError::InvalidExpression {
                    node: None,
                    problem: ExpressionProblem::ForwardNodeReference,
                });
            }
            if self.parent_uses[child_index] != 0 || children[..position].contains(child) {
                return Err(FdnError::InvalidExpression {
                    node: Some(*child),
                    problem: ExpressionProblem::NodeUsedMoreThanOnce,
                });
            }
            depth = depth.max(self.depths[child_index].checked_add(1).ok_or(
                FdnError::RepresentationLimit {
                    resource: "expression depth",
                },
            )?);
        }
        check_expression_limit(ExpressionLimit::Depth, self.limits.max_depth, depth)?;

        self.nodes
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed {
                collection: "FDN scalar nodes",
            })?;
        self.depths
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed {
                collection: "FDN node depths",
            })?;
        self.parent_uses
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed {
                collection: "FDN parent references",
            })?;
        Ok((
            NodeId(index),
            depth,
            next_structural_nodes,
            next_minimum_draws,
            next_minimum_raw_calls,
        ))
    }

    fn finish_insert(
        &mut self,
        node: ScalarNode,
        (id, depth, next_structural_nodes, next_minimum_draws, next_minimum_raw_calls): (
            NodeId,
            u64,
            u64,
            u64,
            u64,
        ),
    ) -> NodeId {
        self.nodes.push(node);
        self.depths.push(depth);
        self.parent_uses.push(0);
        self.structural_nodes = next_structural_nodes;
        self.minimum_draws = next_minimum_draws;
        self.minimum_raw_calls = next_minimum_raw_calls;
        id
    }
}

impl Default for ExpressionBuilder {
    fn default() -> Self {
        Self::new()
    }
}

fn check_limit_work(limit: Option<u64>, attempted: u64) -> Result<(), FdnError> {
    crate::limits::check_limit(crate::error::ResourceLimit::WorkUnits, limit, attempted)?;
    Ok(())
}

fn check_limit_draws(
    limit: Option<u64>,
    attempted: u64,
    resource: crate::error::ResourceLimit,
) -> Result<(), FdnError> {
    crate::limits::check_limit(resource, limit, attempted)?;
    Ok(())
}

fn structural_weight(pool: &DicePool) -> Result<u64, FdnError> {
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
