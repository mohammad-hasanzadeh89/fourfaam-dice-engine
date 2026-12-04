//! ABI v1 scalar FDN probability and analytical exploding-die operations.
//!
//! Requests are decoded from their original JSON bytes, with nested objects
//! decoded strictly and AST/source limits applied before native analysis.

use fourfaam_dice_engine::exact::{
    ExactRational, RoundingConfig, RoundingConvention, RoundingMode,
};
use fourfaam_dice_engine::fdn::{self, Expression, ExpressionLimits, ParseError, ParseErrorKind};
use fourfaam_dice_engine::probability::{
    ExactProbability, ExplodingStandardDie, FinitePmf, ProbabilityControl, finite_expression,
};
use serde::de::Visitor;
use serde::ser::{SerializeSeq, SerializeStruct};
use serde::{Deserialize, Serialize, Serializer};

use crate::expression_ast::AstJsonText;
use crate::{ErrorBody, OptionalRawValue, RequiredNullableString, Response};

use super::{ABI_VERSION, PROBABILITY_VERSION, ProbabilityUsageResult};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FiniteExpressionRequest<'a> {
    abi_version: u32,
    op: String,
    probability_version: u32,
    #[serde(default)]
    source: RequiredNullableString,
    #[serde(default, borrow)]
    ast_json: OptionalAstJson<'a>,
    #[serde(default)]
    rounding: OptionalRawValue,
    #[serde(default)]
    limits: OptionalRawValue,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExplodingDieRequest<'a> {
    abi_version: u32,
    op: String,
    probability_version: u32,
    #[serde(default)]
    sides: RequiredNullableString,
    #[serde(default)]
    source: RequiredNullableString,
    #[serde(default, borrow)]
    ast_json: OptionalAstJson<'a>,
    query: ExplodingQuery,
    #[serde(default)]
    outcome: RequiredNullableString,
    #[serde(default)]
    limits: OptionalRawValue,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RoundingRequest {
    mode: RoundingMode,
    convention: RoundingConvention,
    #[serde(default)]
    minimum_magnitude: RequiredNullableString,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ExplodingQuery {
    ProbabilityOf,
    CumulativeProbability,
    Expectation,
}

#[derive(Debug, Default)]
enum OptionalAstJson<'a> {
    #[default]
    Missing,
    Null,
    Value(AstJsonText<'a>),
}

impl<'de: 'a, 'a> Deserialize<'de> for OptionalAstJson<'a> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct OptionalAstJsonVisitor<'a>(std::marker::PhantomData<&'a ()>);

        impl<'de: 'a, 'a> Visitor<'de> for OptionalAstJsonVisitor<'a> {
            type Value = OptionalAstJson<'a>;

            fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                formatter.write_str("native FDN AST JSON text or null")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(OptionalAstJson::Null)
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(OptionalAstJson::Null)
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                AstJsonText::deserialize(deserializer).map(OptionalAstJson::Value)
            }
        }

        deserializer.deserialize_option(OptionalAstJsonVisitor(std::marker::PhantomData))
    }
}

/// The streamed finite scalar PMF success envelope.
#[derive(Serialize)]
pub struct FiniteExpressionSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: FiniteExpressionResult,
}

struct FiniteExpressionResult {
    pmf: FinitePmf<ExactRational>,
    usage: ProbabilityUsageResult,
}

impl Serialize for FiniteExpressionResult {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut result = serializer.serialize_struct("FiniteExpressionResult", 4)?;
        result.serialize_field("probability_version", &PROBABILITY_VERSION)?;
        result.serialize_field("rows", &FiniteRows(&self.pmf))?;
        result.serialize_field("failure_mass", &super::Fraction(self.pmf.failure_mass()))?;
        result.serialize_field("usage", &self.usage)?;
        result.end()
    }
}

struct FiniteRows<'a>(&'a FinitePmf<ExactRational>);

impl Serialize for FiniteRows<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut rows = serializer.serialize_seq(Some(self.0.rows().len()))?;
        for (outcome, mass) in self.0.rows() {
            rows.serialize_element(&FiniteProbabilityRow { outcome, mass })?;
        }
        rows.end()
    }
}

struct FiniteProbabilityRow<'a> {
    outcome: &'a ExactRational,
    mass: &'a ExactProbability,
}

impl Serialize for FiniteProbabilityRow<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut row = serializer.serialize_struct("FiniteProbabilityRow", 2)?;
        row.serialize_field("outcome", &RationalOutcome(self.outcome))?;
        row.serialize_field("mass", &super::Fraction(self.mass))?;
        row.end()
    }
}

struct RationalOutcome<'a>(&'a ExactRational);

impl Serialize for RationalOutcome<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut rational = serializer.serialize_struct("RationalOutcome", 2)?;
        rational.serialize_field("numerator", &self.0.numerator().to_string())?;
        rational.serialize_field("denominator", &self.0.denominator().to_string())?;
        rational.end()
    }
}

/// Analytical exploding-die success response. It intentionally contains no
/// usage field because native analytical results do not report one.
#[derive(Serialize)]
pub struct ExplodingDieSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: ExplodingDieResult,
}

struct ExplodingDieResult {
    range: ExplodingRange,
    value: ExactProbability,
}

impl Serialize for ExplodingDieResult {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut result = serializer.serialize_struct("ExplodingDieResult", 3)?;
        result.serialize_field("probability_version", &PROBABILITY_VERSION)?;
        result.serialize_field("range", &self.range)?;
        result.serialize_field("value", &super::Fraction(&self.value))?;
        result.end()
    }
}

#[derive(Serialize)]
struct ExplodingRange {
    minimum: String,
    maximum: Option<String>,
}

pub(super) fn execute_finite_expression(input: &[u8]) -> Response {
    if !super::has_json_object_root(input) {
        return Response::failure(
            "invalid_request",
            "probability request must be a strict JSON object",
        );
    }
    let request: FiniteExpressionRequest<'_> = match crate::decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "probability_finite_expression" {
        return Response::failure(
            "invalid_request",
            "op does not match the probability schema",
        );
    }
    if let Err(error) = crate::check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    if request.probability_version != PROBABILITY_VERSION {
        return Response::failure(
            "unsupported_probability_version",
            "probability request version is unsupported",
        );
    }

    let rounding = match decode_rounding(request.rounding) {
        Ok(rounding) => rounding,
        Err(error) => return Response::failure_body(error),
    };
    let limits = match super::decode_limits(request.limits) {
        Ok(limits) => limits,
        Err(error) => return Response::failure_body(error),
    };
    let expression = match select_expression(request.source, request.ast_json) {
        Ok(expression) => expression,
        Err(error) => return Response::failure_body(error),
    };

    match finite_expression(
        &expression,
        probability_expression_limits(),
        rounding,
        limits,
        ProbabilityControl::default(),
    ) {
        Ok(pmf) => {
            let usage = ProbabilityUsageResult::from(pmf.usage());
            Response::FiniteExpressionProbabilitySuccess(FiniteExpressionSuccessResponse {
                abi_version: ABI_VERSION,
                ok: true,
                result: FiniteExpressionResult { pmf, usage },
            })
        }
        Err(error) => super::probability_error(error),
    }
}

pub(super) fn execute_exploding_die(input: &[u8]) -> Response {
    if !super::has_json_object_root(input) {
        return Response::failure(
            "invalid_request",
            "probability request must be a strict JSON object",
        );
    }
    let request: ExplodingDieRequest<'_> = match crate::decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "probability_exploding_die" {
        return Response::failure(
            "invalid_request",
            "op does not match the probability schema",
        );
    }
    if let Err(error) = crate::check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    if request.probability_version != PROBABILITY_VERSION {
        return Response::failure(
            "unsupported_probability_version",
            "probability request version is unsupported",
        );
    }
    let outcome = match decode_query_outcome(request.query, request.outcome) {
        Ok(outcome) => outcome,
        Err(error) => return Response::failure_body(error),
    };
    let limits = match super::decode_limits(request.limits) {
        Ok(limits) => limits,
        Err(error) => return Response::failure_body(error),
    };

    let die = match select_exploding_die(request.sides, request.source, request.ast_json) {
        Ok(die) => die,
        Err(error) => return Response::failure_body(error),
    };
    let result = match request.query {
        ExplodingQuery::ProbabilityOf => die.probability_of(
            outcome.expect("validated probability_of outcome"),
            limits,
            ProbabilityControl::default(),
        ),
        ExplodingQuery::CumulativeProbability => die.cumulative_probability(
            outcome.expect("validated cumulative_probability outcome"),
            limits,
            ProbabilityControl::default(),
        ),
        ExplodingQuery::Expectation => die.expectation(limits, ProbabilityControl::default()),
    };
    match result {
        Ok(value) => {
            let (minimum, maximum) = die.range();
            Response::ExplodingDieProbabilitySuccess(ExplodingDieSuccessResponse {
                abi_version: ABI_VERSION,
                ok: true,
                result: ExplodingDieResult {
                    range: ExplodingRange {
                        minimum: minimum.to_string(),
                        maximum: maximum.map(|value| value.to_string()),
                    },
                    value,
                },
            })
        }
        Err(error) => super::probability_error(error),
    }
}

fn decode_rounding(value: OptionalRawValue) -> Result<RoundingConfig, crate::ErrorBody> {
    let raw = match value {
        OptionalRawValue::Missing => return Ok(RoundingConfig::default()),
        OptionalRawValue::Null => {
            return Err(super::invalid_request(
                "rounding must be omitted or a strict rounding object",
            ));
        }
        OptionalRawValue::Value(raw) => raw,
    };
    if !super::has_json_object_root(raw.get().as_bytes()) {
        return Err(super::invalid_request(
            "rounding must be omitted or a strict rounding object",
        ));
    }
    let requested: RoundingRequest = serde_json::from_str(raw.get())
        .map_err(|_| super::invalid_request("rounding must match the strict rounding schema"))?;
    let minimum_magnitude = match requested.minimum_magnitude {
        RequiredNullableString::Missing => {
            return Err(super::invalid_request(
                "rounding.minimum_magnitude is a required nullable field",
            ));
        }
        RequiredNullableString::Null => None,
        RequiredNullableString::Value(value) => {
            if !crate::canonical_unsigned_decimal(&value) {
                return Err(crate::ErrorBody {
                    code: "invalid_probability_input",
                    message: "rounding.minimum_magnitude must be a canonical u128 decimal string",
                    span: None,
                });
            }
            Some(value.parse::<u128>().map_err(|_| crate::ErrorBody {
                code: "invalid_probability_input",
                message: "rounding.minimum_magnitude is outside the u128 range",
                span: None,
            })?)
        }
    };
    Ok(RoundingConfig {
        mode: requested.mode,
        convention: requested.convention,
        minimum_magnitude,
    })
}

fn select_expression(
    source: RequiredNullableString,
    ast_json: OptionalAstJson<'_>,
) -> Result<Expression, ErrorBody> {
    match (source, ast_json) {
        (RequiredNullableString::Value(source), OptionalAstJson::Missing) => parse_source(&source),
        (RequiredNullableString::Missing, OptionalAstJson::Value(AstJsonText::Text(ast_json))) => {
            decode_ast(&ast_json)
        }
        (RequiredNullableString::Missing, OptionalAstJson::Value(AstJsonText::TooLarge)) => Err(
            resource_limit_exceeded("native FDN AST JSON exceeds the 32768-byte transport limit"),
        ),
        _ => Err(super::invalid_request(
            "exactly one non-null source or ast_json field is required",
        )),
    }
}

fn select_exploding_die(
    sides: RequiredNullableString,
    source: RequiredNullableString,
    ast_json: OptionalAstJson<'_>,
) -> Result<ExplodingStandardDie, ErrorBody> {
    match (sides, source, ast_json) {
        (
            RequiredNullableString::Value(sides),
            RequiredNullableString::Missing,
            OptionalAstJson::Missing,
        ) => {
            let Some(sides) = crate::parse_u64_decimal(&sides) else {
                return Err(invalid_probability_input(
                    "sides must be a canonical unsigned u64 decimal string",
                ));
            };
            ExplodingStandardDie::new(sides).map_err(super::probability_error_body)
        }
        (
            RequiredNullableString::Missing,
            RequiredNullableString::Value(source),
            OptionalAstJson::Missing,
        ) => {
            let expression = parse_source(&source)?;
            ExplodingStandardDie::from_expression(&expression, probability_expression_limits())
                .map_err(super::probability_error_body)
        }
        (
            RequiredNullableString::Missing,
            RequiredNullableString::Missing,
            OptionalAstJson::Value(AstJsonText::Text(ast_json)),
        ) => {
            let expression = decode_ast(&ast_json)?;
            ExplodingStandardDie::from_expression(&expression, probability_expression_limits())
                .map_err(super::probability_error_body)
        }
        (
            RequiredNullableString::Missing,
            RequiredNullableString::Missing,
            OptionalAstJson::Value(AstJsonText::TooLarge),
        ) => Err(resource_limit_exceeded(
            "native FDN AST JSON exceeds the 32768-byte transport limit",
        )),
        _ => Err(super::invalid_request(
            "exactly one non-null sides, source, or ast_json field is required",
        )),
    }
}

fn decode_query_outcome(
    query: ExplodingQuery,
    outcome: RequiredNullableString,
) -> Result<Option<u128>, ErrorBody> {
    match (query, outcome) {
        (ExplodingQuery::Expectation, RequiredNullableString::Missing) => Ok(None),
        (ExplodingQuery::Expectation, _) => Err(super::invalid_request(
            "expectation forbids the outcome field",
        )),
        (_, RequiredNullableString::Value(outcome)) => {
            if !crate::canonical_unsigned_decimal(&outcome) {
                return Err(invalid_probability_input(
                    "outcome must be a canonical unsigned u128 decimal string",
                ));
            }
            outcome
                .parse::<u128>()
                .map(Some)
                .map_err(|_| invalid_probability_input("outcome is outside the u128 range"))
        }
        (_, RequiredNullableString::Missing | RequiredNullableString::Null) => {
            Err(super::invalid_request(
                "probability_of and cumulative_probability require a non-null outcome field",
            ))
        }
    }
}

fn probability_expression_limits() -> ExpressionLimits {
    let mut limits = ExpressionLimits::default();
    // Exact analysis has its own independent probability budgets. Preserve
    // default parser, AST, side-count, and custom-face policies, but do not
    // apply runtime sampling work/draw/RNG-call budgets to a mathematical law.
    limits.dice.max_work_units = None;
    limits.dice.max_logical_draws = None;
    limits.dice.max_raw_rng_calls = None;
    limits
}

fn parse_source(source: &str) -> Result<Expression, ErrorBody> {
    let limits = probability_expression_limits();
    if limits.validate_source_bytes(source.len()).is_err() {
        return Err(resource_limit_exceeded(
            "FDN source exceeds the default 4096-byte parser limit",
        ));
    }
    fdn::parse_with_limits(source, limits).map_err(parse_error)
}

fn parse_error(error: ParseError) -> ErrorBody {
    let code = match error.kind() {
        ParseErrorKind::Ast(fourfaam_dice_engine::fdn::FdnError::ExpressionLimitExceeded {
            ..
        })
        | ParseErrorKind::Ast(fourfaam_dice_engine::fdn::FdnError::RepresentationLimit {
            ..
        })
        | ParseErrorKind::Ast(fourfaam_dice_engine::fdn::FdnError::Core(
            fourfaam_dice_engine::Error::LimitExceeded { .. }
            | fourfaam_dice_engine::Error::AllocationFailed { .. },
        ))
        | ParseErrorKind::RepresentationLimit
        | ParseErrorKind::AllocationFailed(_) => "resource_limit_exceeded",
        _ => "invalid_probability_input",
    };
    ErrorBody {
        code,
        message: if code == "resource_limit_exceeded" {
            "FDN source exceeds a parser, representation, or allocation limit"
        } else {
            "FDN source syntax or semantics are invalid for exact probability analysis"
        },
        span: None,
    }
}

fn decode_ast(ast_json: &str) -> Result<Expression, ErrorBody> {
    serde_json::from_str::<Expression>(ast_json).map_err(|_| ErrorBody {
        code: "invalid_probability_input",
        message: "ast_json is not a valid native Phase 7 FDN expression",
        span: None,
    })
}

fn invalid_probability_input(message: &'static str) -> ErrorBody {
    ErrorBody {
        code: "invalid_probability_input",
        message,
        span: None,
    }
}

fn resource_limit_exceeded(message: &'static str) -> ErrorBody {
    ErrorBody {
        code: "resource_limit_exceeded",
        message,
        span: None,
    }
}

#[cfg(test)]
mod tests {
    use super::{ExplodingQuery, OptionalAstJson, decode_query_outcome};
    use crate::RequiredNullableString;

    #[test]
    fn expectation_rejects_even_null_outcome_while_other_queries_require_one() {
        assert!(matches!(
            decode_query_outcome(ExplodingQuery::Expectation, RequiredNullableString::Missing),
            Ok(None)
        ));
        assert!(
            decode_query_outcome(ExplodingQuery::Expectation, RequiredNullableString::Null)
                .is_err()
        );
        assert!(
            decode_query_outcome(
                ExplodingQuery::ProbabilityOf,
                RequiredNullableString::Missing
            )
            .is_err()
        );
        assert!(matches!(OptionalAstJson::Missing, OptionalAstJson::Missing));
    }
}
