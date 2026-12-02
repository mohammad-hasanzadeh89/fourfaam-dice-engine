//! FDN v1 streaming lexer/parser and source-ranged diagnostics.
//!
//! The parser constructs the committed flat AST directly with
//! [`ExpressionBuilder`]; it does not introduce a second expression tree. The
//! lexer is lazy and retains at most two lookahead tokens. Explicit recursive
//! syntax nesting is capped at [`HARD_NESTING_LIMIT`] even when policy limits
//! are disabled, while flat AST construction and validation remain iterative.

mod lexer;

use alloc::vec::Vec;
use core::fmt;

use crate::error::{Error, ResourceLimit};

use super::{
    BinaryOperator, Comparison, Condition, Expression, ExpressionBuilder, ExpressionLimit,
    ExpressionLimits, FaceBound, FdnError, Function, NodeId, PoolFaces, PoolModifier, RerollMode,
    SourceSpan, UnaryOperator,
};
use lexer::{Lexer, Token, TokenKind};

/// Hard stack-safe cap for recursive grammar constructs, independent of
/// configurable expression-policy caps.
pub const HARD_NESTING_LIMIT: u64 = 128;

/// Signed/unsigned integer domain reported by a parser diagnostic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntegerDomain {
    /// A signed AST literal, condition operand, or custom face (`i128`).
    Signed128,
    /// A dice count, side count, selection count, or explosion bound (`u64`).
    Unsigned64,
}

/// Machine-readable syntax, lexical, semantic, and resource diagnostic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseErrorKind {
    /// A required token was not present. The diagnostic span identifies the
    /// unexpected token, or is empty at end of input.
    Expected(&'static str),
    /// A character is not part of the ASCII FDN v1 token alphabet.
    UnexpectedCharacter(char),
    /// An identifier is not one of the case-sensitive v1 functions/operators.
    UnknownIdentifier,
    /// A decimal token's magnitude exceeded the lexer's `u128` scratch domain.
    IntegerMagnitudeOutOfRange,
    /// The token does not fit the required typed integer domain.
    IntegerOutOfRange(IntegerDomain),
    /// Tokens remain after one complete expression.
    TrailingInput,
    /// A recognized function was supplied with a non-v1 argument count.
    FunctionArity {
        /// Function named by the source.
        function: Function,
        /// Exact required v1 argument count.
        expected: usize,
        /// Number of parsed arguments (or the first count known to exceed the
        /// function's fixed arity).
        actual: usize,
    },
    /// The source exceeds a hard recursion-safe syntax nesting cap.
    HardNestingLimit { limit: u64 },
    /// Shared AST or engine semantic/resource diagnostic, ranged to the
    /// responsible literal, modifier, pool, or expression.
    Ast(FdnError),
    /// A token/source representation cannot be represented safely.
    RepresentationLimit,
    /// A fallible parser-owned scratch allocation failed.
    AllocationFailed(&'static str),
}

/// A parser error with a half-open UTF-8 byte range into the original source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParseError {
    kind: ParseErrorKind,
    span: SourceSpan,
}

impl ParseError {
    const fn new(kind: ParseErrorKind, span: SourceSpan) -> Self {
        Self { kind, span }
    }

    /// Machine-readable error category.
    #[must_use]
    pub const fn kind(self) -> ParseErrorKind {
        self.kind
    }

    /// Half-open UTF-8 byte range of the offending token or construct.
    #[must_use]
    pub const fn span(self) -> SourceSpan {
        self.span
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "FDN parse error at bytes {}..{}: {:?}",
            self.span.start_byte(),
            self.span.end_byte(),
            self.kind
        )
    }
}

#[cfg(feature = "std")]
impl std::error::Error for ParseError {}

/// Parse one FDN v1 expression using the safe default source/AST/dice limits.
///
/// The result is immutable, validated, and reusable. Parsing consumes no RNG.
pub fn parse(source: &str) -> Result<Expression, ParseError> {
    parse_with_limits(source, ExpressionLimits::default())
}

/// Parse one FDN v1 expression using independently configured resource caps.
///
/// Source bytes are checked before the first lexer operation. `None` disables
/// only the corresponding policy cap; recursive syntax still has a hard
/// [`HARD_NESTING_LIMIT`] and builder/AST representational checks remain active.
pub fn parse_with_limits(source: &str, limits: ExpressionLimits) -> Result<Expression, ParseError> {
    let source_span = span_for_range(0, source.len())?;
    Expression::validate_source_bytes(source.len(), limits)
        .map_err(|error| ParseError::new(ParseErrorKind::Ast(error), source_span))?;

    let mut parser = Parser::new(source, limits);
    let root = parser.parse_expression()?;
    let token = parser.peek(0)?;
    if token.kind != TokenKind::End {
        return Err(ParseError::new(ParseErrorKind::TrailingInput, token.span));
    }
    parser
        .builder
        .build(root.id)
        .map_err(|error| ParseError::new(ParseErrorKind::Ast(error), root.span))
}

#[derive(Clone, Copy)]
struct Parsed {
    id: NodeId,
    span: SourceSpan,
}

struct Parser<'a> {
    source: &'a str,
    limits: ExpressionLimits,
    lexer: Lexer<'a>,
    lookahead: [Option<Result<Token, ParseError>>; 2],
    builder: ExpressionBuilder,
    nesting: u64,
    charged_nodes: u64,
    minimum_draws: u64,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str, limits: ExpressionLimits) -> Self {
        Self {
            source,
            limits,
            lexer: Lexer::new(source),
            lookahead: [None, None],
            builder: ExpressionBuilder::with_limits(limits),
            nesting: 0,
            charged_nodes: 0,
            minimum_draws: 0,
        }
    }

    fn parse_expression(&mut self) -> Result<Parsed, ParseError> {
        self.parse_sum()
    }

    fn parse_sum(&mut self) -> Result<Parsed, ParseError> {
        let mut left = self.parse_product()?;
        loop {
            let token = self.peek(0)?;
            let operator = match token.kind {
                TokenKind::Plus => BinaryOperator::Add,
                TokenKind::Minus => BinaryOperator::Subtract,
                _ => break,
            };
            self.take()?;
            let right = self.parse_product()?;
            let span = join(left.span, right.span);
            let id = self
                .builder
                .binary(operator, left.id, right.id)
                .map_err(|error| ParseError::new(ParseErrorKind::Ast(error), token.span))?;
            self.charge_scalar_node(span)?;
            left = Parsed { id, span };
        }
        Ok(left)
    }

    fn parse_product(&mut self) -> Result<Parsed, ParseError> {
        let mut left = self.parse_unary()?;
        loop {
            let token = self.peek(0)?;
            let operator = match token.kind {
                TokenKind::Star => BinaryOperator::Multiply,
                TokenKind::Slash => BinaryOperator::Divide,
                TokenKind::Percent => BinaryOperator::Remainder,
                _ => break,
            };
            self.take()?;
            let right = self.parse_unary()?;
            let span = join(left.span, right.span);
            let id = self
                .builder
                .binary(operator, left.id, right.id)
                .map_err(|error| ParseError::new(ParseErrorKind::Ast(error), token.span))?;
            self.charge_scalar_node(span)?;
            left = Parsed { id, span };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Parsed, ParseError> {
        let token = self.peek(0)?;
        let operator = match token.kind {
            TokenKind::Plus => UnaryOperator::Plus,
            TokenKind::Minus => UnaryOperator::Minus,
            _ => return self.parse_primary(),
        };
        self.take()?;

        // Signed integer spellings normalize to one integer node, including
        // i128::MIN. A following `d` instead makes this a unary operation on a
        // dice pool (`-2d6`), not a negative dice count.
        if matches!(self.peek(0)?.kind, TokenKind::Number(_))
            && !is_word(self.peek(1)?, self.source, "d")
        {
            let number = self.take()?;
            let value = signed_value(number, Some(token.kind))?;
            let span = join(token.span, number.span);
            let id = self
                .builder
                .integer(value)
                .map_err(|error| ParseError::new(ParseErrorKind::Ast(error), span))?;
            self.charge_scalar_node(span)?;
            return Ok(Parsed { id, span });
        }

        self.enter_nesting(token.span)?;
        let operand = self.parse_unary();
        self.leave_nesting();
        let operand = operand?;
        let span = join(token.span, operand.span);
        let id = self
            .builder
            .unary(operator, operand.id)
            .map_err(|error| ParseError::new(ParseErrorKind::Ast(error), token.span))?;
        self.charge_scalar_node(span)?;
        Ok(Parsed { id, span })
    }

    fn parse_primary(&mut self) -> Result<Parsed, ParseError> {
        let token = self.peek(0)?;
        match token.kind {
            TokenKind::Number(_) if is_word(self.peek(1)?, self.source, "d") => {
                let count_token = self.take()?;
                let count = unsigned_value(count_token)?;
                let d_token = self.take()?;
                self.parse_pool(count_token, d_token, count, count_token.span)
            }
            TokenKind::Word if is_word(token, self.source, "d") => {
                let d_token = self.take()?;
                self.parse_pool(d_token, d_token, 1, d_token.span)
            }
            TokenKind::Number(value) => {
                let token = self.take()?;
                let value = i128::try_from(value).map_err(|_| {
                    ParseError::new(
                        ParseErrorKind::IntegerOutOfRange(IntegerDomain::Signed128),
                        token.span,
                    )
                })?;
                let id = self
                    .builder
                    .integer(value)
                    .map_err(|error| ParseError::new(ParseErrorKind::Ast(error), token.span))?;
                self.charge_scalar_node(token.span)?;
                Ok(Parsed {
                    id,
                    span: token.span,
                })
            }
            TokenKind::LeftParen => self.parse_group(),
            TokenKind::Word => self.parse_function_or_unknown(),
            TokenKind::End => Err(ParseError::new(
                ParseErrorKind::Expected("an expression"),
                token.span,
            )),
            _ => Err(ParseError::new(
                ParseErrorKind::Expected(
                    "an integer, dice pool, function call, unary sign, or `(`",
                ),
                token.span,
            )),
        }
    }

    fn parse_group(&mut self) -> Result<Parsed, ParseError> {
        let open = self.take()?;
        self.enter_nesting(open.span)?;
        let expression = self.parse_expression();
        self.leave_nesting();
        let expression = expression?;
        let close = self.expect(TokenKind::RightParen, "`)`")?;
        Ok(Parsed {
            id: expression.id,
            span: join(open.span, close.span),
        })
    }

    fn parse_function_or_unknown(&mut self) -> Result<Parsed, ParseError> {
        let name = self.take()?;
        let function = match self.word(name) {
            "min" => Function::Min,
            "max" => Function::Max,
            "clamp" => Function::Clamp,
            "abs" => Function::Abs,
            "floor" => Function::Floor,
            "ceil" => Function::Ceil,
            "trunc" => Function::Trunc,
            "round" => Function::Round,
            _ => {
                return Err(ParseError::new(
                    ParseErrorKind::UnknownIdentifier,
                    name.span,
                ));
            }
        };
        if self.peek(0)?.kind != TokenKind::LeftParen {
            return Err(ParseError::new(
                ParseErrorKind::Expected("`(` after function name"),
                name.span,
            ));
        }
        let open = self.take()?;
        self.enter_nesting(name.span)?;

        let mut arguments = Vec::new();
        let mut end = open.span;
        let parse_args = (|| {
            if self.peek(0)?.kind == TokenKind::RightParen {
                end = self.take()?.span;
                return Ok(());
            }
            loop {
                let argument = self.parse_expression()?;
                arguments.try_reserve(1).map_err(|_| {
                    ParseError::new(
                        ParseErrorKind::AllocationFailed("FDN function arguments"),
                        argument.span,
                    )
                })?;
                arguments.push(argument.id);
                end = argument.span;
                if arguments.len() > function.arity() {
                    return Err(ParseError::new(
                        ParseErrorKind::FunctionArity {
                            function,
                            expected: function.arity(),
                            actual: arguments.len(),
                        },
                        join(name.span, argument.span),
                    ));
                }
                match self.peek(0)?.kind {
                    TokenKind::Comma => {
                        self.take()?;
                    }
                    TokenKind::RightParen => {
                        end = self.take()?.span;
                        break;
                    }
                    _ => return Err(self.expected("`,` or `)`")),
                }
            }
            Ok(())
        })();
        self.leave_nesting();
        parse_args?;
        if arguments.len() != function.arity() {
            return Err(ParseError::new(
                ParseErrorKind::FunctionArity {
                    function,
                    expected: function.arity(),
                    actual: arguments.len(),
                },
                join(name.span, end),
            ));
        }
        let span = join(name.span, end);
        let id = self
            .builder
            .function(function, arguments)
            .map_err(|error| ParseError::new(ParseErrorKind::Ast(error), span))?;
        self.charge_scalar_node(span)?;
        Ok(Parsed { id, span })
    }

    fn parse_pool(
        &mut self,
        start: Token,
        d_token: Token,
        count: u64,
        count_span: SourceSpan,
    ) -> Result<Parsed, ParseError> {
        if count == 0 {
            return Err(ParseError::new(
                ParseErrorKind::Ast(FdnError::Core(Error::InvalidInput {
                    field: "dice count",
                    reason: crate::error::InputError::MustBePositive,
                })),
                count_span,
            ));
        }
        let mut pending_weight = 1_u64; // the eventual DicePool scalar node
        let mut pool_end;
        self.preflight_pending_pool(pending_weight, count, join(start.span, d_token.span))?;

        let face_token = self.peek(0)?;
        let faces = match face_token.kind {
            TokenKind::Number(_) => {
                let token = self.take()?;
                let sides = unsigned_value(token)?;
                self.limits.dice.validate_sides(sides).map_err(|error| {
                    ParseError::new(ParseErrorKind::Ast(error.into()), token.span)
                })?;
                pool_end = token.span;
                PoolFaces::Standard { sides }
            }
            TokenKind::Percent => {
                if face_token.span.start_byte() != d_token.span.end_byte() {
                    return Err(ParseError::new(
                        ParseErrorKind::Expected("`%` adjacent to `d` for percentile dice"),
                        face_token.span,
                    ));
                }
                let token = self.take()?;
                self.limits.dice.validate_sides(100).map_err(|error| {
                    ParseError::new(ParseErrorKind::Ast(error.into()), token.span)
                })?;
                pool_end = token.span;
                PoolFaces::Percentile
            }
            TokenKind::Word if is_word(face_token, self.source, "F") => {
                let token = self.take()?;
                self.limits.dice.validate_sides(3).map_err(|error| {
                    ParseError::new(ParseErrorKind::Ast(error.into()), token.span)
                })?;
                pool_end = token.span;
                PoolFaces::Fate
            }
            TokenKind::LeftBracket => {
                let open = self.take()?;
                let mut values = Vec::new();
                if self.peek(0)?.kind == TokenKind::RightBracket {
                    let close = self.take()?;
                    return Err(ParseError::new(
                        ParseErrorKind::Ast(FdnError::InvalidExpression {
                            node: None,
                            problem: super::ExpressionProblem::EmptyCustomFaces,
                        }),
                        join(open.span, close.span),
                    ));
                }
                loop {
                    let (value, value_span) = self.parse_signed_integer()?;
                    let next_len = values.len().checked_add(1).ok_or_else(|| {
                        ParseError::new(ParseErrorKind::RepresentationLimit, value_span)
                    })?;
                    self.limits
                        .dice
                        .validate_face_list_len(next_len)
                        .map_err(|error| {
                            ParseError::new(ParseErrorKind::Ast(error.into()), value_span)
                        })?;
                    let face_count = u64::try_from(next_len).map_err(|_| {
                        ParseError::new(ParseErrorKind::RepresentationLimit, value_span)
                    })?;
                    self.limits
                        .dice
                        .validate_sides(face_count)
                        .map_err(|error| {
                            ParseError::new(ParseErrorKind::Ast(error.into()), value_span)
                        })?;
                    let next_pending = pending_weight.checked_add(1).ok_or_else(|| {
                        ParseError::new(ParseErrorKind::RepresentationLimit, value_span)
                    })?;
                    self.preflight_pending_pool(next_pending, count, value_span)?;
                    values.try_reserve(1).map_err(|_| {
                        ParseError::new(
                            ParseErrorKind::AllocationFailed("FDN custom faces"),
                            value_span,
                        )
                    })?;
                    values.push(value);
                    pending_weight = next_pending;
                    match self.peek(0)?.kind {
                        TokenKind::Comma => {
                            self.take()?;
                        }
                        TokenKind::RightBracket => {
                            pool_end = self.take()?.span;
                            break;
                        }
                        _ => return Err(self.expected("`,` or `]` in custom faces")),
                    }
                }
                PoolFaces::Custom(values)
            }
            _ => return Err(self.expected("a side count, `%`, `F`, or custom face list")),
        };

        let mut modifiers = Vec::new();
        let mut modifier_spans = Vec::new();
        loop {
            let token = self.peek(0)?;
            let modifier = if is_word(token, self.source, "kh")
                || is_word(token, self.source, "kl")
                || is_word(token, self.source, "dh")
                || is_word(token, self.source, "dl")
            {
                let keyword = self.take()?;
                let number = self.expect_number("a selection count")?;
                let value = unsigned_value(number)?;
                pool_end = number.span;
                let selection = match self.word(keyword) {
                    "kh" => PoolModifier::KeepHighest(value),
                    "kl" => PoolModifier::KeepLowest(value),
                    "dh" => PoolModifier::DropHighest(value),
                    "dl" => PoolModifier::DropLowest(value),
                    _ => unreachable!(),
                };
                Some((selection, join(keyword.span, number.span)))
            } else if is_word(token, self.source, "ro") || is_word(token, self.source, "r") {
                let keyword = self.take()?;
                let condition = self.parse_condition()?;
                pool_end = condition.1;
                Some((
                    PoolModifier::Reroll {
                        mode: if self.word(keyword) == "ro" {
                            RerollMode::Once
                        } else {
                            RerollMode::Recursive
                        },
                        condition: condition.0,
                    },
                    join(keyword.span, condition.1),
                ))
            } else if token.kind == TokenKind::Bang {
                let bang = self.take()?;
                let condition = self.parse_explosion_condition()?;
                let mut end = condition.map_or(bang.span, |(_, span)| span);
                let max_extra_rolls = if self.peek(0)?.kind == TokenKind::LeftBrace {
                    self.take()?;
                    let number = self.expect_number("an explosion roll bound")?;
                    let bound = unsigned_value(number)?;
                    let close = self.expect(TokenKind::RightBrace, "`}`")?;
                    end = close.span;
                    Some(bound)
                } else {
                    None
                };
                pool_end = end;
                Some((
                    PoolModifier::Explode {
                        condition: condition.map(|(condition, _)| condition),
                        max_extra_rolls,
                    },
                    join(bang.span, end),
                ))
            } else if is_word(token, self.source, "mi") || is_word(token, self.source, "ma") {
                let keyword = self.take()?;
                let (value, value_span) = self.parse_signed_integer()?;
                pool_end = value_span;
                let bound = if self.word(keyword) == "mi" {
                    FaceBound::Minimum(value)
                } else {
                    FaceBound::Maximum(value)
                };
                Some((
                    PoolModifier::FaceBound(bound),
                    join(keyword.span, value_span),
                ))
            } else if is_word(token, self.source, "cs") || is_word(token, self.source, "cf") {
                let keyword = self.take()?;
                let (condition, condition_span) = self.parse_condition()?;
                pool_end = condition_span;
                let reducer = if self.word(keyword) == "cs" {
                    PoolModifier::CountSuccess(condition)
                } else {
                    PoolModifier::CountFailure(condition)
                };
                Some((reducer, join(keyword.span, condition_span)))
            } else if let Some(comparison) = comparison(token.kind) {
                let operator = self.take()?;
                let (value, value_span) = self.parse_signed_integer()?;
                pool_end = value_span;
                Some((
                    PoolModifier::CountSuccess(Condition::new(comparison, value)),
                    join(operator.span, value_span),
                ))
            } else {
                None
            };

            let Some((modifier, modifier_span)) = modifier else {
                break;
            };
            let next_pending = pending_weight.checked_add(1).ok_or_else(|| {
                ParseError::new(ParseErrorKind::RepresentationLimit, modifier_span)
            })?;
            self.preflight_pending_pool(next_pending, count, modifier_span)?;
            modifiers.try_reserve(1).map_err(|_| {
                ParseError::new(
                    ParseErrorKind::AllocationFailed("FDN pool modifiers"),
                    modifier_span,
                )
            })?;
            modifier_spans.try_reserve(1).map_err(|_| {
                ParseError::new(
                    ParseErrorKind::AllocationFailed("FDN modifier source spans"),
                    modifier_span,
                )
            })?;
            modifiers.push(modifier);
            modifier_spans.push(modifier_span);
            pending_weight = next_pending;
        }

        let span = join(start.span, pool_end);
        let id = self
            .builder
            .pool(count, faces, modifiers)
            .map_err(|error| {
                ParseError::new(
                    ParseErrorKind::Ast(error),
                    pool_error_span(error, span, &modifier_spans),
                )
            })?;
        self.charged_nodes = self
            .charged_nodes
            .checked_add(pending_weight)
            .ok_or_else(|| ParseError::new(ParseErrorKind::RepresentationLimit, span))?;
        self.minimum_draws = self
            .minimum_draws
            .checked_add(count)
            .ok_or_else(|| ParseError::new(ParseErrorKind::RepresentationLimit, span))?;
        Ok(Parsed { id, span })
    }

    fn parse_condition(&mut self) -> Result<(Condition, SourceSpan), ParseError> {
        let comparison_token = self.peek(0)?;
        if let Some(operator) = comparison(comparison_token.kind) {
            let token = self.take()?;
            let (value, value_span) = self.parse_signed_integer()?;
            Ok((
                Condition::new(operator, value),
                join(token.span, value_span),
            ))
        } else {
            let (value, span) = self.parse_signed_integer()?;
            Ok((Condition::equal(value), span))
        }
    }

    fn parse_explosion_condition(&mut self) -> Result<Option<(Condition, SourceSpan)>, ParseError> {
        let token = self.peek(0)?;
        if comparison(token.kind).is_some() {
            return self.parse_condition().map(Some);
        }
        if token.kind == TokenKind::LeftParen {
            let open = self.take()?;
            self.enter_nesting(open.span)?;
            let condition = self.parse_condition();
            self.leave_nesting();
            let (condition, _condition_span) = condition?;
            let close = self.expect(TokenKind::RightParen, "`)` after explosion condition")?;
            return Ok(Some((condition, join(open.span, close.span))));
        }
        if matches!(token.kind, TokenKind::Number(_)) {
            let (value, span) = self.parse_signed_integer_without_sign()?;
            return Ok(Some((Condition::equal(value), span)));
        }
        // In particular, bare `!+N` and `!-N` leave the sign for ordinary
        // arithmetic; signed equality conditions require `!(N)`/`!(=N)`.
        Ok(None)
    }

    fn parse_signed_integer(&mut self) -> Result<(i128, SourceSpan), ParseError> {
        let token = self.peek(0)?;
        let sign_token = match token.kind {
            TokenKind::Plus | TokenKind::Minus => Some(self.take()?),
            _ => None,
        };
        let number = self.expect_number("a signed integer")?;
        let sign = sign_token.map(|token| token.kind);
        let span = sign_token.map_or(number.span, |token| join(token.span, number.span));
        Ok((signed_value(number, sign)?, span))
    }

    fn parse_signed_integer_without_sign(&mut self) -> Result<(i128, SourceSpan), ParseError> {
        let number = self.expect_number("an integer condition")?;
        Ok((signed_value(number, None)?, number.span))
    }

    fn expect_number(&mut self, expected: &'static str) -> Result<Token, ParseError> {
        match self.peek(0)? {
            Token {
                kind: TokenKind::Number(_),
                ..
            } => self.take(),
            token => Err(ParseError::new(
                ParseErrorKind::Expected(expected),
                token.span,
            )),
        }
    }

    fn expected(&mut self, expected: &'static str) -> ParseError {
        match self.peek(0) {
            Ok(token) => ParseError::new(ParseErrorKind::Expected(expected), token.span),
            Err(error) => error,
        }
    }

    fn expect(&mut self, kind: TokenKind, expected: &'static str) -> Result<Token, ParseError> {
        let token = self.peek(0)?;
        if token.kind == kind {
            self.take()
        } else {
            Err(ParseError::new(
                ParseErrorKind::Expected(expected),
                token.span,
            ))
        }
    }

    fn take(&mut self) -> Result<Token, ParseError> {
        let token = self.peek(0)?;
        self.lookahead[0] = self.lookahead[1].take();
        Ok(token)
    }

    fn peek(&mut self, index: usize) -> Result<Token, ParseError> {
        debug_assert!(index < self.lookahead.len());
        for slot in 0..=index {
            if self.lookahead[slot].is_none() {
                self.lookahead[slot] = Some(self.lexer.next_token());
            }
        }
        self.lookahead[index].expect("lookahead was populated")
    }

    fn word(&self, token: Token) -> &str {
        let start = usize::try_from(token.span.start_byte()).expect("source position fits usize");
        let end = usize::try_from(token.span.end_byte()).expect("source position fits usize");
        self.source.get(start..end).unwrap_or("")
    }

    fn enter_nesting(&mut self, span: SourceSpan) -> Result<(), ParseError> {
        let next = self
            .nesting
            .checked_add(1)
            .ok_or_else(|| ParseError::new(ParseErrorKind::RepresentationLimit, span))?;
        if next > HARD_NESTING_LIMIT {
            return Err(ParseError::new(
                ParseErrorKind::HardNestingLimit {
                    limit: HARD_NESTING_LIMIT,
                },
                span,
            ));
        }
        self.limits
            .validate_nesting_depth(next)
            .map_err(|error| ParseError::new(ParseErrorKind::Ast(error), span))?;
        self.nesting = next;
        Ok(())
    }

    fn leave_nesting(&mut self) {
        self.nesting -= 1;
    }

    fn preflight_pending_pool(
        &self,
        pending_weight: u64,
        count: u64,
        span: SourceSpan,
    ) -> Result<(), ParseError> {
        let nodes = self
            .charged_nodes
            .checked_add(pending_weight)
            .ok_or_else(|| ParseError::new(ParseErrorKind::RepresentationLimit, span))?;
        if let Some(limit) = self.limits.max_nodes
            && nodes > limit
        {
            return Err(ParseError::new(
                ParseErrorKind::Ast(FdnError::ExpressionLimitExceeded {
                    resource: ExpressionLimit::Nodes,
                    limit,
                    attempted: nodes,
                }),
                span,
            ));
        }
        let draws = self
            .minimum_draws
            .checked_add(count)
            .ok_or_else(|| ParseError::new(ParseErrorKind::RepresentationLimit, span))?;
        check_core_limit(
            ResourceLimit::LogicalDraws,
            self.limits.dice.max_logical_draws,
            draws,
            span,
        )?;
        check_core_limit(
            ResourceLimit::RawRngCalls,
            self.limits.dice.max_raw_rng_calls,
            draws,
            span,
        )?;
        let work = nodes
            .checked_add(draws)
            .ok_or_else(|| ParseError::new(ParseErrorKind::RepresentationLimit, span))?;
        check_core_limit(
            ResourceLimit::WorkUnits,
            self.limits.dice.max_work_units,
            work,
            span,
        )
    }

    fn charge_scalar_node(&mut self, span: SourceSpan) -> Result<(), ParseError> {
        self.charged_nodes = self
            .charged_nodes
            .checked_add(1)
            .ok_or_else(|| ParseError::new(ParseErrorKind::RepresentationLimit, span))?;
        Ok(())
    }
}

fn signed_value(token: Token, sign: Option<TokenKind>) -> Result<i128, ParseError> {
    let TokenKind::Number(magnitude) = token.kind else {
        return Err(ParseError::new(
            ParseErrorKind::Expected("an integer"),
            token.span,
        ));
    };
    let negative = sign == Some(TokenKind::Minus);
    let max = i128::MAX as u128;
    if negative {
        if magnitude == max + 1 {
            Ok(i128::MIN)
        } else if magnitude <= max {
            Ok(-(magnitude as i128))
        } else {
            Err(ParseError::new(
                ParseErrorKind::IntegerOutOfRange(IntegerDomain::Signed128),
                token.span,
            ))
        }
    } else if magnitude <= max {
        Ok(magnitude as i128)
    } else {
        Err(ParseError::new(
            ParseErrorKind::IntegerOutOfRange(IntegerDomain::Signed128),
            token.span,
        ))
    }
}

fn unsigned_value(token: Token) -> Result<u64, ParseError> {
    let TokenKind::Number(value) = token.kind else {
        return Err(ParseError::new(
            ParseErrorKind::Expected("an unsigned integer"),
            token.span,
        ));
    };
    u64::try_from(value).map_err(|_| {
        ParseError::new(
            ParseErrorKind::IntegerOutOfRange(IntegerDomain::Unsigned64),
            token.span,
        )
    })
}

fn comparison(kind: TokenKind) -> Option<Comparison> {
    match kind {
        TokenKind::Equal => Some(Comparison::Equal),
        TokenKind::NotEqual => Some(Comparison::NotEqual),
        TokenKind::Greater => Some(Comparison::Greater),
        TokenKind::GreaterOrEqual => Some(Comparison::GreaterOrEqual),
        TokenKind::Less => Some(Comparison::Less),
        TokenKind::LessOrEqual => Some(Comparison::LessOrEqual),
        _ => None,
    }
}

fn is_word(token: Token, source: &str, word: &str) -> bool {
    if token.kind != TokenKind::Word {
        return false;
    }
    let Ok(start) = usize::try_from(token.span.start_byte()) else {
        return false;
    };
    let Ok(end) = usize::try_from(token.span.end_byte()) else {
        return false;
    };
    source.get(start..end) == Some(word)
}

fn join(left: SourceSpan, right: SourceSpan) -> SourceSpan {
    SourceSpan::new(left.start_byte(), right.end_byte().max(left.end_byte()))
        .expect("joined source spans are ordered")
}

fn span_for_range(start: usize, end: usize) -> Result<SourceSpan, ParseError> {
    let start = u64::try_from(start).map_err(|_| {
        ParseError::new(
            ParseErrorKind::RepresentationLimit,
            SourceSpan::new(0, 0).expect("zero span is valid"),
        )
    })?;
    let end = u64::try_from(end).map_err(|_| {
        ParseError::new(
            ParseErrorKind::RepresentationLimit,
            SourceSpan::new(0, 0).expect("zero span is valid"),
        )
    })?;
    Ok(SourceSpan::new(start, end).expect("source range is ordered"))
}

fn pool_error_span(
    error: FdnError,
    pool_span: SourceSpan,
    modifier_spans: &[SourceSpan],
) -> SourceSpan {
    let modifier_index = match error {
        FdnError::InvalidExpression {
            problem:
                super::ExpressionProblem::NonTerminalReducer { modifier_index }
                | super::ExpressionProblem::SelectionExceedsKnownPool { modifier_index, .. }
                | super::ExpressionProblem::ProvenNonTermination { modifier_index, .. },
            ..
        } => Some(modifier_index),
        _ => None,
    };
    modifier_index
        .and_then(|index| modifier_spans.get(index).copied())
        .unwrap_or(pool_span)
}

fn check_core_limit(
    resource: ResourceLimit,
    limit: Option<u64>,
    attempted: u64,
    span: SourceSpan,
) -> Result<(), ParseError> {
    if let Some(limit) = limit
        && attempted > limit
    {
        return Err(ParseError::new(
            ParseErrorKind::Ast(FdnError::Core(Error::LimitExceeded {
                resource,
                limit,
                attempted,
            })),
            span,
        ));
    }
    Ok(())
}
