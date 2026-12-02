//! Structured errors for typed FDN construction and validation.

use core::fmt;

use crate::error::Error;

use super::ast::{Function, NodeId};
use super::limits::ExpressionLimit;

/// The kind of recursively-triggered modifier proven nonterminating locally.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NonTerminatingModifier {
    /// A recursive reroll condition matches every possible die face.
    RecursiveReroll,
    /// An unbounded explosion condition matches every possible die face.
    UnboundedExplosion,
}

/// A knowable structural or local semantic defect in a typed expression.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExpressionProblem {
    /// A dice pool must contain at least one die.
    ZeroPoolCount,
    /// A custom face definition must contain at least one ordered face.
    EmptyCustomFaces,
    /// A node references itself or a node not yet present in postorder storage.
    ForwardNodeReference,
    /// A scalar AST node is referenced more than once; use distinct nodes for
    /// distinct FDN occurrences, especially when they contain dice pools.
    NodeUsedMoreThanOnce,
    /// The requested root does not identify a stored scalar node.
    InvalidRoot,
    /// The finished expression contains an unreferenced scalar node.
    UnreachableNode,
    /// The expression root is not the final postorder node.
    RootMustBeFinalNode,
    /// A pool reducer is followed by another pool modifier.
    NonTerminalReducer {
        /// Zero-based position in the pool's modifier sequence.
        modifier_index: usize,
    },
    /// A statically known pool cannot contain the requested selection count.
    SelectionExceedsKnownPool {
        /// Zero-based position in the pool's modifier sequence.
        modifier_index: usize,
        /// Requested keep/drop count.
        requested: u64,
        /// Maximum number of active dice at that point.
        maximum_active: u64,
    },
    /// A recursive modifier is guaranteed to continue forever for a nonempty
    /// active pool and the unmodified finite face domain.
    ProvenNonTermination {
        /// Zero-based position in the pool's modifier sequence.
        modifier_index: usize,
        /// Modifier proven nonterminating.
        modifier: NonTerminatingModifier,
    },
}

/// Errors from versioned expression construction, validation, and limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FdnError {
    /// A shared Phase 1 input, resource, allocation, arithmetic, or version error.
    Core(Error),
    /// A FDN-specific source, node, or depth policy limit was exceeded.
    ExpressionLimitExceeded {
        /// The policy cap that rejected the expression.
        resource: ExpressionLimit,
        /// Configured maximum.
        limit: u64,
        /// Required amount.
        attempted: u64,
    },
    /// The AST violates a structural or knowable local semantic rule.
    InvalidExpression {
        /// Node associated with the defect, when one exists.
        node: Option<NodeId>,
        /// Machine-readable defect.
        problem: ExpressionProblem,
    },
    /// A function call does not have the function's fixed v1 arity.
    FunctionArity {
        /// Called mathematical function.
        function: Function,
        /// Required number of arguments.
        expected: usize,
        /// Supplied number of arguments.
        actual: usize,
    },
    /// A hard representation bound was reached even when policy caps are off.
    RepresentationLimit {
        /// The representation that cannot be extended safely.
        resource: &'static str,
    },
}

impl From<Error> for FdnError {
    fn from(error: Error) -> Self {
        Self::Core(error)
    }
}

impl fmt::Display for FdnError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Core(error) => error.fmt(formatter),
            Self::ExpressionLimitExceeded {
                resource,
                limit,
                attempted,
            } => write!(
                formatter,
                "FDN {resource:?} limit {limit} would be exceeded (attempted {attempted})"
            ),
            Self::InvalidExpression { node, problem } => {
                if let Some(node) = node {
                    write!(formatter, "invalid FDN node {}: {problem:?}", node.as_u32())
                } else {
                    write!(formatter, "invalid FDN expression: {problem:?}")
                }
            }
            Self::FunctionArity {
                function,
                expected,
                actual,
            } => write!(
                formatter,
                "FDN function {function:?} expects {expected} numeric argument(s), got {actual}"
            ),
            Self::RepresentationLimit { resource } => {
                write!(formatter, "FDN {resource} representation limit reached")
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for FdnError {}
