//! FourFaam Dice Notation's versioned numeric expression model.
//!
//! This module provides only the reusable typed AST and RNG-free construction
//! and validation. It does not tokenize, format, evaluate, or consume RNG.

mod ast;
mod error;
pub mod eval;
mod limits;
pub mod parser;
mod validate;

pub use ast::{
    BinaryOperator, Comparison, Condition, DicePool, Expression, ExpressionBuilder, FaceBound,
    Function, NodeId, PoolFaces, PoolModifier, RerollMode, ScalarNode, SourceSpan, UnaryOperator,
    ValueKind,
};
pub use error::{ExpressionProblem, FdnError, NonTerminatingModifier};
pub use eval::{
    DieId, DieLineage, DieState, DieTrace, DieValueSnapshot, EvaluationConfig, EvaluationError,
    EvaluationErrorKind, EvaluationResult, EvaluationTrace, ModifierTrace, NodeTrace, PoolFaceKind,
    PoolReduction, PoolTrace, ScalarOperation, TraceUsage, evaluate,
};
pub use limits::{ExpressionLimit, ExpressionLimits};
pub use parser::{
    HARD_NESTING_LIMIT, IntegerDomain, ParseError, ParseErrorKind, parse, parse_with_limits,
};
pub use validate::ValidationReport;

/// The FDN notation contract version implemented by this AST.
pub const FDN_VERSION: u16 = crate::version::FDN_NOTATION_VERSION;
