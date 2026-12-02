//! FourFaam Dice Notation's versioned numeric expression model.
//!
//! This module exposes the reusable typed AST, parser, fallible canonical
//! formatter, borrowed explanation metadata, vocabulary, and bounded evaluator.
//! Parsing, formatting, description, construction, and validation consume no RNG.

mod ast;
mod error;
pub mod eval;
mod format;
mod limits;
mod metadata;
pub mod parser;
pub mod profile;
#[cfg(feature = "serde")]
mod serde_ast;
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
pub use format::{FormatError, FormatErrorKind, FormatRepresentability, format_canonical};
pub use limits::{ExpressionLimit, ExpressionLimits};
pub use metadata::{
    ChildRole, DescribedNode, DescriptionNodes, ExpressionDescription, OperandCardinality,
    OperandType, TypedChild, TypedChildren, Vocabulary, VocabularyCategory, VocabularyEntry,
    children, describe, vocabulary,
};
pub use parser::{
    HARD_NESTING_LIMIT, IntegerDomain, ParseError, ParseErrorKind, parse, parse_with_limits,
};
#[cfg(feature = "serde")]
pub use serde_ast::{FDN_AST_SCHEMA_VERSION, MAX_SERDE_AST_UNITS};
pub use validate::ValidationReport;

/// The FDN notation contract version implemented by this AST.
pub const FDN_VERSION: u16 = crate::version::FDN_NOTATION_VERSION;
