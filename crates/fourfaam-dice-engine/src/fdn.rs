//! FourFaam Dice Notation's versioned numeric expression model.
//!
//! This module provides only the reusable typed AST and RNG-free construction
//! and validation. It does not tokenize, format, evaluate, or consume RNG.

mod ast;
mod error;
mod limits;
mod validate;

pub use ast::{
    BinaryOperator, Comparison, Condition, DicePool, Expression, ExpressionBuilder, FaceBound,
    Function, NodeId, PoolFaces, PoolModifier, RerollMode, ScalarNode, SourceSpan,
    UnaryOperator, ValueKind,
};
pub use error::{ExpressionProblem, FdnError, NonTerminatingModifier};
pub use limits::{ExpressionLimit, ExpressionLimits};
pub use validate::ValidationReport;

/// The FDN notation contract version implemented by this AST.
pub const FDN_VERSION: u16 = crate::version::FDN_NOTATION_VERSION;
