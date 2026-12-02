//! Fallible canonical formatting of validated FDN expressions.
//!
//! The formatter is iterative, writes operands in declared semantic order,
//! and never evaluates an expression or consumes RNG. It preserves binary
//! tree grouping (including checked arithmetic grouping) with only the
//! parentheses required by precedence and left associativity.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use super::ast::{
    BinaryOperator, Comparison, Condition, Expression, FaceBound, Function, NodeId, PoolFaces,
    PoolModifier, RerollMode, ScalarNode, UnaryOperator,
};
use super::parser::HARD_NESTING_LIMIT;

/// Why canonical FDN text could not be represented under mandatory parser
/// constraints.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormatRepresentability {
    /// The canonical syntax requires more nested groups/unary operators than
    /// the parser's non-disableable hard nesting limit.
    ParserNesting,
    /// A source byte offset would exceed the parser's `u64` span domain.
    SourceByteOffset,
    /// The validated arena contains an invalid node identity (not expected for
    /// expressions created by the public builder/parser).
    InvalidNodeReference,
}

/// Machine-readable canonical-formatting failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormatErrorKind {
    /// Text is impossible to reparse even with optional policy limits disabled.
    NotRepresentable {
        /// Mandatory representational constraint that cannot be satisfied.
        reason: FormatRepresentability,
        /// The applicable mandatory parser limit.
        limit: u64,
        /// The output's required nesting or byte count.
        required: u64,
    },
    /// A fallible output or event-stack allocation failed.
    AllocationFailed {
        /// Name of the allocation being grown.
        collection: &'static str,
    },
    /// Internal decimal-output bytes failed their ASCII/UTF-8 invariant.
    InvalidOutputEncoding,
}

/// Failure from [`format_canonical`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FormatError {
    kind: FormatErrorKind,
}

impl FormatError {
    const fn new(kind: FormatErrorKind) -> Self {
        Self { kind }
    }

    /// Stable machine-readable error category and details.
    #[must_use]
    pub const fn kind(self) -> FormatErrorKind {
        self.kind
    }
}

impl fmt::Display for FormatError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "FDN canonical formatting failed: {:?}",
            self.kind
        )
    }
}

#[cfg(feature = "std")]
impl std::error::Error for FormatError {}

#[derive(Clone, Copy)]
enum BinarySide {
    Left,
    Right,
}

#[derive(Clone, Copy)]
enum PrintContext {
    Root,
    UnaryOperand,
    BinaryOperand {
        parent: BinaryOperator,
        side: BinarySide,
    },
}

#[derive(Clone, Copy)]
enum Event {
    Node(NodeId, PrintContext),
    Text(&'static str),
    CloseParenthesis,
    CloseUnary,
}

/// Format a validated expression as deterministic, canonical FDN v1 text.
///
/// Formatting is iterative and fallibly allocates both its result and a stack
/// of output events. Parentheses are introduced only where needed to preserve
/// the exact typed tree. Direct signed integer nodes use signed decimal text;
/// explicit unary nodes over an integer are parenthesized so the parser does
/// not normalize them into a literal. One-die pools omit the redundant count,
/// comparisons are explicit for reroll/count modifiers, and explosion
/// conditions use the v1 `!N`, `!!=N`, or explicit comparison spellings.
///
/// This formatter does not apply the optional source-byte/node/depth policy
/// caps used by `parse`'s defaults. Successful output is intended to round-trip
/// with `parse_with_limits(text, ExpressionLimits::unlimited())`, provided the
/// target can satisfy its normal allocation requests. The parser's mandatory
/// `HARD_NESTING_LIMIT`, `u64` source-byte spans, expression representation,
/// and semantic validations are never disableable; when this expression has
/// no equivalent parseable spelling under those constraints, this function
/// returns [`FormatErrorKind::NotRepresentable`] rather than unparseable text.
pub fn format_canonical(expression: &Expression) -> Result<String, FormatError> {
    let mut output = String::new();
    let mut events = Vec::new();
    push_event(
        &mut events,
        Event::Node(expression.root(), PrintContext::Root),
        "FDN formatter event stack",
    )?;
    let mut nesting = 0_u64;

    while let Some(event) = events.pop() {
        match event {
            Event::Text(text) => append(&mut output, text)?,
            Event::CloseParenthesis => {
                append(&mut output, ")")?;
                nesting -= 1;
            }
            Event::CloseUnary => nesting -= 1,
            Event::Node(id, context) => {
                let Some(node) = expression.node(id) else {
                    return Err(FormatError::new(FormatErrorKind::NotRepresentable {
                        reason: FormatRepresentability::InvalidNodeReference,
                        limit: u64::from(u32::MAX),
                        required: u64::from(id.as_u32()),
                    }));
                };
                match node {
                    ScalarNode::Integer(value) => append_i128(&mut output, *value)?,
                    ScalarNode::DicePool(pool) => format_pool(&mut output, pool, &mut nesting)?,
                    ScalarNode::Unary { operator, operand } => {
                        append(
                            &mut output,
                            match operator {
                                UnaryOperator::Plus => "+",
                                UnaryOperator::Minus => "-",
                            },
                        )?;
                        enter_nesting(&mut nesting)?;
                        let child_is_integer =
                            matches!(expression.node(*operand), Some(ScalarNode::Integer(_)));
                        push_event(&mut events, Event::CloseUnary, "FDN formatter event stack")?;
                        if child_is_integer {
                            append(&mut output, "(")?;
                            enter_nesting(&mut nesting)?;
                            push_event(
                                &mut events,
                                Event::CloseParenthesis,
                                "FDN formatter event stack",
                            )?;
                            push_event(
                                &mut events,
                                Event::Node(*operand, PrintContext::Root),
                                "FDN formatter event stack",
                            )?;
                        } else {
                            push_event(
                                &mut events,
                                Event::Node(*operand, PrintContext::UnaryOperand),
                                "FDN formatter event stack",
                            )?;
                        }
                    }
                    ScalarNode::Binary {
                        operator,
                        left,
                        right,
                    } => {
                        let wrapped = needs_parentheses(*operator, context);
                        if wrapped {
                            append(&mut output, "(")?;
                            enter_nesting(&mut nesting)?;
                            push_event(
                                &mut events,
                                Event::CloseParenthesis,
                                "FDN formatter event stack",
                            )?;
                        }
                        push_event(
                            &mut events,
                            Event::Node(
                                *right,
                                PrintContext::BinaryOperand {
                                    parent: *operator,
                                    side: BinarySide::Right,
                                },
                            ),
                            "FDN formatter event stack",
                        )?;
                        push_event(
                            &mut events,
                            Event::Text(binary_spelling(*operator)),
                            "FDN formatter event stack",
                        )?;
                        push_event(
                            &mut events,
                            Event::Node(
                                *left,
                                PrintContext::BinaryOperand {
                                    parent: *operator,
                                    side: BinarySide::Left,
                                },
                            ),
                            "FDN formatter event stack",
                        )?;
                    }
                    ScalarNode::FunctionCall {
                        function,
                        arguments,
                    } => {
                        append(&mut output, function_spelling(*function))?;
                        append(&mut output, "(")?;
                        enter_nesting(&mut nesting)?;
                        push_event(
                            &mut events,
                            Event::CloseParenthesis,
                            "FDN formatter event stack",
                        )?;
                        for index in (0..arguments.len()).rev() {
                            push_event(
                                &mut events,
                                Event::Node(arguments[index], PrintContext::Root),
                                "FDN formatter event stack",
                            )?;
                            if index != 0 {
                                push_event(
                                    &mut events,
                                    Event::Text(","),
                                    "FDN formatter event stack",
                                )?;
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(output)
}

fn needs_parentheses(operator: BinaryOperator, context: PrintContext) -> bool {
    match context {
        PrintContext::Root => false,
        PrintContext::UnaryOperand => true,
        PrintContext::BinaryOperand { parent, side } => {
            let child_precedence = binary_precedence(operator);
            let parent_precedence = binary_precedence(parent);
            child_precedence < parent_precedence
                || (child_precedence == parent_precedence && matches!(side, BinarySide::Right))
        }
    }
}

const fn binary_precedence(operator: BinaryOperator) -> u8 {
    match operator {
        BinaryOperator::Add | BinaryOperator::Subtract => 1,
        BinaryOperator::Multiply | BinaryOperator::Divide | BinaryOperator::Remainder => 2,
    }
}

const fn binary_spelling(operator: BinaryOperator) -> &'static str {
    match operator {
        BinaryOperator::Add => "+",
        BinaryOperator::Subtract => "-",
        BinaryOperator::Multiply => "*",
        BinaryOperator::Divide => "/",
        BinaryOperator::Remainder => "%",
    }
}

const fn function_spelling(function: Function) -> &'static str {
    match function {
        Function::Min => "min",
        Function::Max => "max",
        Function::Clamp => "clamp",
        Function::Abs => "abs",
        Function::Floor => "floor",
        Function::Ceil => "ceil",
        Function::Trunc => "trunc",
        Function::Round => "round",
    }
}

fn format_pool(
    output: &mut String,
    pool: &super::ast::DicePool,
    nesting: &mut u64,
) -> Result<(), FormatError> {
    if pool.count != 1 {
        append_u64(output, pool.count)?;
    }
    append(output, "d")?;
    match &pool.faces {
        PoolFaces::Standard { sides } => append_u64(output, *sides)?,
        PoolFaces::Percentile => append(output, "%")?,
        PoolFaces::Fate => append(output, "F")?,
        PoolFaces::Custom(faces) => {
            append(output, "[")?;
            for (index, face) in faces.iter().enumerate() {
                if index != 0 {
                    append(output, ",")?;
                }
                append_i128(output, *face)?;
            }
            append(output, "]")?;
        }
    }

    for modifier in &pool.modifiers {
        match modifier {
            PoolModifier::KeepHighest(count) => {
                append(output, "kh")?;
                append_u64(output, *count)?;
            }
            PoolModifier::KeepLowest(count) => {
                append(output, "kl")?;
                append_u64(output, *count)?;
            }
            PoolModifier::DropHighest(count) => {
                append(output, "dh")?;
                append_u64(output, *count)?;
            }
            PoolModifier::DropLowest(count) => {
                append(output, "dl")?;
                append_u64(output, *count)?;
            }
            PoolModifier::Reroll { mode, condition } => {
                append(
                    output,
                    match mode {
                        RerollMode::Once => "ro",
                        RerollMode::Recursive => "r",
                    },
                )?;
                format_condition(output, *condition)?;
            }
            PoolModifier::Explode {
                condition,
                max_extra_rolls,
            } => {
                append(output, "!")?;
                if let Some(condition) = condition {
                    format_explosion_condition(output, *condition, nesting)?;
                }
                if let Some(bound) = max_extra_rolls {
                    append(output, "{")?;
                    append_u64(output, *bound)?;
                    append(output, "}")?;
                }
            }
            PoolModifier::FaceBound(FaceBound::Minimum(value)) => {
                append(output, "mi")?;
                append_i128(output, *value)?;
            }
            PoolModifier::FaceBound(FaceBound::Maximum(value)) => {
                append(output, "ma")?;
                append_i128(output, *value)?;
            }
            PoolModifier::CountSuccess(condition) => {
                append(output, "cs")?;
                format_condition(output, *condition)?;
            }
            PoolModifier::CountFailure(condition) => {
                append(output, "cf")?;
                format_condition(output, *condition)?;
            }
        }
    }
    Ok(())
}

fn format_condition(output: &mut String, condition: Condition) -> Result<(), FormatError> {
    append(output, comparison_spelling(condition.comparison))?;
    append_i128(output, condition.value)
}

fn format_explosion_condition(
    output: &mut String,
    condition: Condition,
    nesting: &mut u64,
) -> Result<(), FormatError> {
    match condition.comparison {
        Comparison::Equal if condition.value >= 0 => append_i128(output, condition.value),
        Comparison::Equal => {
            append(output, "(")?;
            enter_nesting(nesting)?;
            append_i128(output, condition.value)?;
            append(output, ")")?;
            *nesting -= 1;
            Ok(())
        }
        Comparison::NotEqual => {
            // FDN's explicit `!!=N` spelling is explosion followed by a
            // non-equality condition, not a bare success-count modifier.
            append(output, "!=")?;
            append_i128(output, condition.value)
        }
        comparison => {
            append(output, comparison_spelling(comparison))?;
            append_i128(output, condition.value)
        }
    }
}

const fn comparison_spelling(comparison: Comparison) -> &'static str {
    match comparison {
        Comparison::Equal => "=",
        Comparison::NotEqual => "!=",
        Comparison::Greater => ">",
        Comparison::GreaterOrEqual => ">=",
        Comparison::Less => "<",
        Comparison::LessOrEqual => "<=",
    }
}

fn enter_nesting(nesting: &mut u64) -> Result<(), FormatError> {
    let required = nesting.checked_add(1).ok_or_else(|| {
        FormatError::new(FormatErrorKind::NotRepresentable {
            reason: FormatRepresentability::ParserNesting,
            limit: HARD_NESTING_LIMIT,
            required: u64::MAX,
        })
    })?;
    if required > HARD_NESTING_LIMIT {
        return Err(FormatError::new(FormatErrorKind::NotRepresentable {
            reason: FormatRepresentability::ParserNesting,
            limit: HARD_NESTING_LIMIT,
            required,
        }));
    }
    *nesting = required;
    Ok(())
}

fn append(output: &mut String, text: &str) -> Result<(), FormatError> {
    let length = output
        .len()
        .checked_add(text.len())
        .ok_or_else(source_offset_error)?;
    if u64::try_from(length).is_err() {
        return Err(source_offset_error());
    }
    output
        .try_reserve(text.len())
        .map_err(|_| allocation_error("FDN canonical output"))?;
    output.push_str(text);
    Ok(())
}

fn append_u64(output: &mut String, value: u64) -> Result<(), FormatError> {
    let mut digits = [0_u8; 20];
    let mut cursor = digits.len();
    let mut value = value;
    loop {
        cursor -= 1;
        digits[cursor] = b'0' + u8::try_from(value % 10).expect("decimal remainder is below ten");
        value /= 10;
        if value == 0 {
            break;
        }
    }
    append_digits(output, &digits[cursor..])
}

fn append_i128(output: &mut String, value: i128) -> Result<(), FormatError> {
    if value < 0 {
        append(output, "-")?;
    }
    let mut magnitude = value.unsigned_abs();
    let mut digits = [0_u8; 39];
    let mut cursor = digits.len();
    loop {
        cursor -= 1;
        digits[cursor] =
            b'0' + u8::try_from(magnitude % 10).expect("decimal remainder is below ten");
        magnitude /= 10;
        if magnitude == 0 {
            break;
        }
    }
    append_digits(output, &digits[cursor..])
}

fn append_digits(output: &mut String, digits: &[u8]) -> Result<(), FormatError> {
    let text = core::str::from_utf8(digits)
        .map_err(|_| FormatError::new(FormatErrorKind::InvalidOutputEncoding))?;
    append(output, text)
}

fn push_event(
    events: &mut Vec<Event>,
    event: Event,
    collection: &'static str,
) -> Result<(), FormatError> {
    events
        .try_reserve(1)
        .map_err(|_| allocation_error(collection))?;
    events.push(event);
    Ok(())
}

fn allocation_error(collection: &'static str) -> FormatError {
    FormatError::new(FormatErrorKind::AllocationFailed { collection })
}

fn source_offset_error() -> FormatError {
    FormatError::new(FormatErrorKind::NotRepresentable {
        reason: FormatRepresentability::SourceByteOffset,
        limit: u64::MAX,
        required: u64::MAX,
    })
}
