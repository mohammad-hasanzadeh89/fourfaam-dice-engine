//! Small, deterministic, host-neutral WASM request transport.
//!
//! The ABI uses one fixed-size request region and one fixed-size response
//! region owned by this module instance. Hosts transfer UTF-8 bytes through the
//! exported linear memory, then invoke a synchronous request function. There is
//! no JavaScript import, allocator hand-off, global RNG, or pointer dereference
//! in Rust's transport code.
#![deny(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::io::{self, Write};

mod exact_math;
mod expression_ast;
mod expression_metadata;
mod probability;
mod profile;

use fourfaam_dice_engine::exact::{
    ExactRational, RoundingConfig, RoundingConvention, RoundingMode,
};
use fourfaam_dice_engine::fdn::{
    self, EvaluationConfig, EvaluationErrorKind, Expression, ExpressionLimits, FdnError,
    FormatErrorKind, ParseError, ParseErrorKind,
};
use fourfaam_dice_engine::fourfaam6::{
    FourFaam6Configuration, FourFaam6Error, FourFaam6ResultSnapshot, OutcomePercentages,
    standard_profile,
};
use fourfaam_dice_engine::rng::{ChaCha8Rng, RngSnapshot, Seed256};
use fourfaam_dice_engine::{Budget, BudgetUsage, Error as DiceError, Limits, dice};
use serde::de::Deserialize;
use serde::{Deserialize as DeriveDeserialize, Serialize};
use serde_json::value::RawValue;

/// The ABI and JSON envelope version implemented by this crate.
pub const ABI_VERSION: u32 = 1;
/// Maximum UTF-8 request and response buffer size in bytes.
pub const BUFFER_CAPACITY: usize = 65_536;
/// Maximum number of dice in one web transport operation.
pub const MAX_LOGICAL_DRAWS: u64 = 1_024;
/// Maximum logical draws retained by one web FDN expression evaluation.
pub const MAX_FDN_LOGICAL_DRAWS: u64 = 256;
/// Maximum logical FDN trace entries retained by one web evaluation.
pub const MAX_FDN_TRACE_ENTRIES: u64 = 4_096;
/// Status returned when the response buffer can be read.
pub const STATUS_READY: u32 = 0;
/// Status returned if a request is attempted while this instance is busy.
pub const STATUS_BUSY: u32 = 1;

const FALLBACK_RESPONSE: &[u8] =
    br#"{"abi_version":1,"ok":false,"error":{"code":"internal_error","message":"response encoding failed"}}"#;

#[derive(Debug, DeriveDeserialize)]
struct OperationRequest {
    op: String,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct RoundExactRequest {
    abi_version: u32,
    op: String,
    numerator: String,
    denominator: String,
    mode: RoundingMode,
    convention: RoundingConvention,
    #[serde(default)]
    minimum_magnitude: RequiredNullableString,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct CreateSnapshotRequest {
    abi_version: u32,
    op: String,
    seed: [u8; 32],
    stream: String,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct ValidateSnapshotRequest<'a> {
    abi_version: u32,
    op: String,
    #[serde(borrow)]
    snapshot: &'a RawValue,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct RollDiceRequest<'a> {
    abi_version: u32,
    op: String,
    #[serde(borrow)]
    snapshot: &'a RawValue,
    count: String,
    sides: String,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct FormatExpressionRequest {
    abi_version: u32,
    op: String,
    source: String,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct RollExpressionRequest<'a> {
    abi_version: u32,
    op: String,
    #[serde(borrow)]
    snapshot: &'a RawValue,
    source: String,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct ParseExpressionAstRequest {
    abi_version: u32,
    op: String,
    source: String,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct ValidateExpressionAstRequest<'a> {
    abi_version: u32,
    op: String,
    #[serde(borrow)]
    ast_json: expression_ast::AstJsonText<'a>,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct DescribeExpressionAstRequest<'a> {
    abi_version: u32,
    op: String,
    #[serde(borrow)]
    ast_json: expression_ast::AstJsonText<'a>,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct ExpressionVocabularyRequest {
    abi_version: u32,
    op: String,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct RollExpressionAstRequest<'a> {
    abi_version: u32,
    op: String,
    #[serde(borrow)]
    ast_json: expression_ast::AstJsonText<'a>,
    #[serde(borrow)]
    snapshot: &'a RawValue,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct ResolveFourFaam6Request<'a> {
    abi_version: u32,
    op: String,
    faces: [u8; 4],
    #[serde(borrow)]
    configuration: &'a RawValue,
    #[serde(default)]
    percentages: OptionalRawValue,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct RollFourFaam6Request<'a> {
    abi_version: u32,
    op: String,
    #[serde(borrow)]
    snapshot: &'a RawValue,
    #[serde(borrow)]
    configuration: &'a RawValue,
    #[serde(default)]
    percentages: OptionalRawValue,
}

#[derive(Debug, Default)]
enum OptionalRawValue {
    #[default]
    Missing,
    Null,
    Value(Box<RawValue>),
}

impl<'de> Deserialize<'de> for OptionalRawValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct OptionalRawValueVisitor;

        impl<'de> serde::de::Visitor<'de> for OptionalRawValueVisitor {
            type Value = OptionalRawValue;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a typed value or an omitted field")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(OptionalRawValue::Null)
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(OptionalRawValue::Null)
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                Box::<RawValue>::deserialize(deserializer).map(OptionalRawValue::Value)
            }
        }

        deserializer.deserialize_option(OptionalRawValueVisitor)
    }
}

/// An Option field wrapper which does not make an omitted field default to None.
#[derive(Debug, Default)]
enum RequiredNullableString {
    #[default]
    Missing,
    Null,
    Value(String),
}

impl<'de> Deserialize<'de> for RequiredNullableString {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct NullableStringVisitor;

        impl<'de> serde::de::Visitor<'de> for NullableStringVisitor {
            type Value = RequiredNullableString;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("null or a decimal string")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(RequiredNullableString::Null)
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(RequiredNullableString::Null)
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                String::deserialize(deserializer).map(RequiredNullableString::Value)
            }
        }

        deserializer.deserialize_option(NullableStringVisitor)
    }
}

#[derive(Serialize)]
#[serde(untagged)]
enum Response {
    RoundSuccess(RoundSuccessResponse),
    ExactSuccess(ExactSuccessResponse),
    SnapshotSuccess(SnapshotSuccessResponse),
    DiceSuccess(DiceSuccessResponse),
    FormatExpressionSuccess(FormatExpressionSuccessResponse),
    ParseExpressionAstSuccess(ParseExpressionAstSuccessResponse),
    ValidateExpressionAstSuccess(ValidateExpressionAstSuccessResponse),
    ExpressionDescriptionSuccess(ExpressionDescriptionSuccessResponse),
    ExpressionVocabularySuccess(ExpressionVocabularySuccessResponse),
    ExpressionSuccess(ExpressionSuccessResponse),
    FourFaam6ResolveSuccess(FourFaam6ResolveSuccessResponse),
    FourFaam6RollSuccess(FourFaam6RollSuccessResponse),
    ProfileSuccess(ProfileSuccessResponse),
    ProbabilitySuccess(probability::ProbabilitySuccessResponse),
    UniversalProbabilitySuccess(probability::UniversalProbabilitySuccessResponse),
    FiniteExpressionProbabilitySuccess(probability::FiniteExpressionSuccessResponse),
    ExplodingDieProbabilitySuccess(probability::ExplodingDieSuccessResponse),
    FiniteProfileProbabilitySuccess(probability::FiniteProfileSuccessResponse),
    FourFaam6StatisticsProbabilitySuccess(Box<probability::FourFaam6StatisticsSuccessResponse>),
    Failure(FailureResponse),
}

#[derive(Serialize)]
struct RoundSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: RoundedResult,
}

#[derive(Serialize)]
struct ExactSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: RationalResult,
}

#[derive(Serialize)]
struct RoundedResult {
    value: String,
}

#[derive(Serialize)]
struct SnapshotSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: SnapshotResult,
}

#[derive(Serialize)]
struct SnapshotResult {
    snapshot: RngSnapshot,
}

#[derive(Serialize)]
struct DiceSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: DiceResult,
}

#[derive(Serialize)]
struct DiceResult {
    values: Vec<String>,
    total: String,
    snapshot: RngSnapshot,
    usage: UsageResult,
}

#[derive(Serialize)]
struct UsageResult {
    work_units: String,
    logical_draws: String,
    raw_rng_calls: String,
}

#[derive(Serialize)]
struct FormatExpressionSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: CanonicalExpressionResult,
}

#[derive(Serialize)]
struct CanonicalExpressionResult {
    canonical: String,
}

#[derive(Serialize)]
struct ParseExpressionAstSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: ExpressionAstResult,
}

#[derive(Serialize)]
struct ExpressionAstResult {
    ast_json: String,
}

#[derive(Serialize)]
struct ValidateExpressionAstSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: EmptyResult,
}

#[derive(Serialize)]
struct ExpressionDescriptionSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: expression_metadata::DescriptionResult,
}

#[derive(Serialize)]
struct ExpressionVocabularySuccessResponse {
    abi_version: u32,
    ok: bool,
    result: expression_metadata::VocabularyResult,
}

#[derive(Serialize)]
struct EmptyResult {}

#[derive(Serialize)]
struct ExpressionSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: ExpressionResult,
}

#[derive(Serialize)]
struct ExpressionResult {
    schema_version: u16,
    fdn_version: u16,
    value: RationalResult,
    snapshot: RngSnapshot,
    budget_usage: UsageResult,
    trace_usage: TraceUsageResult,
    trace: serde_json::Value,
}

#[derive(Serialize)]
struct FourFaam6ResolveSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: FourFaam6ResolveResult,
}

#[derive(Serialize)]
struct FourFaam6RollSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: FourFaam6RollResult,
}

#[derive(Serialize)]
struct ProfileSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: serde_json::Value,
}

#[derive(Serialize)]
struct FourFaam6ResolveResult {
    tier_number: u8,
    tier_index: u8,
    direct_percentage: String,
    saving_throw_percentage: String,
    details: serde_json::Value,
}

#[derive(Serialize)]
struct FourFaam6RollResult {
    tier_number: u8,
    tier_index: u8,
    direct_percentage: String,
    saving_throw_percentage: String,
    details: serde_json::Value,
    snapshot: RngSnapshot,
}

#[derive(Serialize)]
struct RationalResult {
    numerator: String,
    denominator: String,
}

#[derive(Serialize)]
struct TraceUsageResult {
    entries: String,
}

impl From<BudgetUsage> for UsageResult {
    fn from(usage: BudgetUsage) -> Self {
        Self {
            work_units: usage.work_units.to_string(),
            logical_draws: usage.logical_draws.to_string(),
            raw_rng_calls: usage.raw_rng_calls.to_string(),
        }
    }
}

#[derive(Serialize)]
struct FailureResponse {
    abi_version: u32,
    ok: bool,
    error: ErrorBody,
}

#[derive(Serialize)]
struct ErrorBody {
    code: &'static str,
    message: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    span: Option<SourceSpanResult>,
}

#[derive(Serialize)]
struct SourceSpanResult {
    start_byte: u64,
    end_byte: u64,
}

impl Response {
    fn failure(code: &'static str, message: &'static str) -> Self {
        Self::failure_body(ErrorBody {
            code,
            message,
            span: None,
        })
    }

    fn failure_with_span(
        code: &'static str,
        message: &'static str,
        span: SourceSpanResult,
    ) -> Self {
        Self::failure_body(ErrorBody {
            code,
            message,
            span: Some(span),
        })
    }

    fn failure_body(error: ErrorBody) -> Self {
        Self::Failure(FailureResponse {
            abi_version: ABI_VERSION,
            ok: false,
            error,
        })
    }
}

fn canonical_unsigned_decimal(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes == b"0" {
        return true;
    }
    !bytes.is_empty()
        && bytes[0].is_ascii_digit()
        && bytes[0] != b'0'
        && bytes.iter().all(u8::is_ascii_digit)
}

fn canonical_signed_decimal(value: &str) -> bool {
    if let Some(magnitude) = value.strip_prefix('-') {
        magnitude != "0" && canonical_unsigned_decimal(magnitude)
    } else {
        canonical_unsigned_decimal(value)
    }
}

fn parse_u64_decimal(value: &str) -> Option<u64> {
    if !canonical_unsigned_decimal(value) {
        return None;
    }
    value.parse().ok()
}

fn execute_json(input: &[u8]) -> Response {
    let request: OperationRequest = match serde_json::from_slice(input) {
        Ok(request) => request,
        Err(_) => {
            return Response::failure(
                "invalid_request",
                "request must be valid JSON matching a strict version 1 operation schema",
            );
        }
    };

    match request.op.as_str() {
        "round_exact" => execute_round_exact(input),
        "calculate_exact" => exact_math::execute(input),
        "create_snapshot" => execute_create_snapshot(input),
        "validate_snapshot" => execute_validate_snapshot(input),
        "roll_dice" => execute_roll_dice(input),
        "format_expression" => execute_format_expression(input),
        "parse_expression" => execute_parse_expression_ast(input),
        "validate_expression_ast" => execute_validate_expression_ast(input),
        "describe_expression_ast" => execute_describe_expression_ast(input),
        "expression_vocabulary" => execute_expression_vocabulary(input),
        "roll_expression" => execute_roll_expression(input),
        "roll_expression_ast" => execute_roll_expression_ast(input),
        "resolve_fourfaam6" => execute_resolve_fourfaam6(input),
        "roll_fourfaam6" => execute_roll_fourfaam6(input),
        "evaluate_profile" => execute_profile(input, false),
        "roll_profile" => execute_profile(input, true),
        "probability_standard_dice" => probability::execute(input),
        "probability_finite_expression" => probability::execute_finite_expression(input),
        "probability_exploding_die" => probability::execute_exploding_die(input),
        "probability_finite_profile" => probability::execute_finite_profile(input),
        "probability_fourfaam6_statistics" => probability::execute_fourfaam6_statistics(input),
        "probability_numeric_faces"
        | "probability_weighted_numeric_dice"
        | "probability_weighted_face_positions" => {
            probability::execute_universal(input, &request.op)
        }
        _ => Response::failure(
            "unknown_operation",
            "operation is not supported by ABI version 1",
        ),
    }
}

fn decode_request<'de, T: DeriveDeserialize<'de>>(request: &'de [u8]) -> Result<T, ErrorBody> {
    serde_json::from_slice(request).map_err(|_| ErrorBody {
        code: "invalid_request",
        message: "request does not match its strict operation schema",
        span: None,
    })
}

fn check_abi_version(version: u32) -> Result<(), ErrorBody> {
    if version == ABI_VERSION {
        Ok(())
    } else {
        Err(ErrorBody {
            code: "unsupported_version",
            message: "request ABI version is unsupported",
            span: None,
        })
    }
}

fn execute_round_exact(input: &[u8]) -> Response {
    let request: RoundExactRequest = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "round_exact" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }

    if !canonical_signed_decimal(&request.numerator)
        || !canonical_unsigned_decimal(&request.denominator)
    {
        return Response::failure(
            "invalid_rational",
            "numerator and denominator must be canonical decimal strings",
        );
    }
    let numerator = match request.numerator.parse::<i128>() {
        Ok(value) => value,
        Err(_) => {
            return Response::failure(
                "invalid_rational",
                "rational is outside the supported range",
            );
        }
    };
    let denominator = match request.denominator.parse::<u128>() {
        Ok(value) if value != 0 => value,
        _ => return Response::failure("invalid_rational", "denominator must be positive u128"),
    };
    let minimum_magnitude = match request.minimum_magnitude {
        RequiredNullableString::Missing => {
            return Response::failure(
                "invalid_request",
                "minimum_magnitude is a required nullable field",
            );
        }
        RequiredNullableString::Null => None,
        RequiredNullableString::Value(value) if canonical_unsigned_decimal(&value) => {
            match value.parse::<u128>() {
                Ok(value) => Some(value),
                Err(_) => {
                    return Response::failure(
                        "invalid_rounding_config",
                        "minimum_magnitude is outside the supported range",
                    );
                }
            }
        }
        RequiredNullableString::Value(_) => {
            return Response::failure(
                "invalid_rounding_config",
                "minimum_magnitude must be null or a canonical unsigned decimal string",
            );
        }
    };

    let rational = match ExactRational::from_parts(numerator, denominator) {
        Ok(value) => value,
        Err(_) => return Response::failure("invalid_rational", "denominator must be positive"),
    };
    let config = RoundingConfig {
        mode: request.mode,
        convention: request.convention,
        minimum_magnitude,
    };
    match rational.round(config) {
        Ok(value) => Response::RoundSuccess(RoundSuccessResponse {
            abi_version: ABI_VERSION,
            ok: true,
            result: RoundedResult {
                value: value.to_string(),
            },
        }),
        Err(_) => Response::failure(
            "rounding_overflow",
            "rounded integer is outside the supported i128 range",
        ),
    }
}

fn execute_create_snapshot(input: &[u8]) -> Response {
    let request: CreateSnapshotRequest = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "create_snapshot" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    let Some(stream) = parse_u64_decimal(&request.stream) else {
        return Response::failure(
            "invalid_snapshot",
            "stream must be a canonical unsigned u64 decimal string",
        );
    };
    let rng = ChaCha8Rng::with_stream(Seed256::from_bytes(request.seed), stream);
    snapshot_success(rng.snapshot())
}

fn execute_validate_snapshot(input: &[u8]) -> Response {
    let request: ValidateSnapshotRequest<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "validate_snapshot" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    let snapshot = match decode_snapshot(request.snapshot) {
        Ok(snapshot) => snapshot,
        Err(error) => return Response::failure_body(error),
    };
    snapshot_success(snapshot)
}

fn execute_roll_dice(input: &[u8]) -> Response {
    let request: RollDiceRequest<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "roll_dice" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    let Some(count) = parse_u64_decimal(&request.count) else {
        return Response::failure(
            "invalid_dice_request",
            "count must be a canonical unsigned u64 decimal string",
        );
    };
    let Some(sides) = parse_u64_decimal(&request.sides) else {
        return Response::failure(
            "invalid_dice_request",
            "sides must be a canonical unsigned u64 decimal string",
        );
    };
    let snapshot = match decode_snapshot(request.snapshot) {
        Ok(snapshot) => snapshot,
        Err(error) => return Response::failure_body(error),
    };
    let mut rng = match ChaCha8Rng::restore(&snapshot) {
        Ok(rng) => rng,
        Err(_) => {
            return Response::failure("invalid_snapshot", "RNG snapshot cannot be restored");
        }
    };

    let limits = Limits {
        max_logical_draws: Some(MAX_LOGICAL_DRAWS),
        ..Limits::default()
    };
    let mut budget = Budget::new(limits);
    match dice::roll_dice_with_budget(&mut rng, count, sides, &mut budget) {
        Ok(roll) => Response::DiceSuccess(DiceSuccessResponse {
            abi_version: ABI_VERSION,
            ok: true,
            result: DiceResult {
                values: roll.values().iter().map(u64::to_string).collect(),
                total: roll.total().to_string(),
                snapshot: rng.snapshot(),
                usage: budget.usage().into(),
            },
        }),
        Err(error) => dice_error(error),
    }
}

fn decode_snapshot(value: &RawValue) -> Result<RngSnapshot, ErrorBody> {
    serde_json::from_str(value.get()).map_err(|_| ErrorBody {
        code: "invalid_snapshot",
        message: "RNG snapshot schema or contract is invalid",
        span: None,
    })
}

fn snapshot_success(snapshot: RngSnapshot) -> Response {
    Response::SnapshotSuccess(SnapshotSuccessResponse {
        abi_version: ABI_VERSION,
        ok: true,
        result: SnapshotResult { snapshot },
    })
}

fn dice_error(error: DiceError) -> Response {
    match error {
        DiceError::LimitExceeded { .. } => Response::failure(
            "resource_limit_exceeded",
            "dice operation exceeded a configured core or WASM resource limit",
        ),
        DiceError::AllocationFailed { .. } => Response::failure(
            "resource_limit_exceeded",
            "dice operation could not allocate its bounded result trace",
        ),
        DiceError::InvalidInput { .. } => Response::failure(
            "invalid_dice_request",
            "dice request has an invalid count or sides value",
        ),
        DiceError::ArithmeticOverflow { .. } => Response::failure(
            "arithmetic_overflow",
            "dice operation exceeded a checked arithmetic boundary",
        ),
        DiceError::UnsupportedVersion { .. } => Response::failure(
            "unsupported_version",
            "dice operation requires an unsupported deterministic contract",
        ),
    }
}

fn execute_format_expression(input: &[u8]) -> Response {
    let request: FormatExpressionRequest = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "format_expression" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }

    let expression = match fdn::parse(&request.source) {
        Ok(expression) => expression,
        Err(error) => return parse_error(error),
    };
    match fdn::format_canonical(&expression) {
        Ok(canonical) => Response::FormatExpressionSuccess(FormatExpressionSuccessResponse {
            abi_version: ABI_VERSION,
            ok: true,
            result: CanonicalExpressionResult { canonical },
        }),
        Err(error) => match error.kind() {
            FormatErrorKind::AllocationFailed { .. } | FormatErrorKind::NotRepresentable { .. } => {
                Response::failure(
                    "resource_limit_exceeded",
                    "canonical FDN output exceeds a representational or allocation limit",
                )
            }
            FormatErrorKind::InvalidOutputEncoding => {
                Response::failure("fdn_format_error", "FDN expression cannot be formatted")
            }
        },
    }
}

fn execute_parse_expression_ast(input: &[u8]) -> Response {
    let request: ParseExpressionAstRequest = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "parse_expression" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    let expression = match fdn::parse(&request.source) {
        Ok(expression) => expression,
        Err(error) => return parse_error(error),
    };
    let ast_json = match expression_ast::serialize_expression_ast(&expression) {
        Ok(ast_json) => ast_json,
        Err(expression_ast::AstSerializationError::TooLarge)
        | Err(expression_ast::AstSerializationError::AllocationFailed) => {
            return Response::failure(
                "resource_limit_exceeded",
                "native FDN AST JSON exceeds the 32768-byte transport limit",
            );
        }
        Err(expression_ast::AstSerializationError::InvalidEncoding) => {
            return Response::failure("internal_error", "native FDN AST JSON encoding failed");
        }
    };
    Response::ParseExpressionAstSuccess(ParseExpressionAstSuccessResponse {
        abi_version: ABI_VERSION,
        ok: true,
        result: ExpressionAstResult { ast_json },
    })
}

fn execute_validate_expression_ast(input: &[u8]) -> Response {
    let request: ValidateExpressionAstRequest<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "validate_expression_ast" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    let expression = match decode_expression_ast(request.ast_json) {
        Ok(expression) => expression,
        Err(error) => return expression_ast_decode_error(error),
    };
    if let Err(error) = expression.validate(ExpressionLimits::default()) {
        return expression_ast_validation_error(error);
    }
    Response::ValidateExpressionAstSuccess(ValidateExpressionAstSuccessResponse {
        abi_version: ABI_VERSION,
        ok: true,
        result: EmptyResult {},
    })
}

fn execute_describe_expression_ast(input: &[u8]) -> Response {
    let request: DescribeExpressionAstRequest<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "describe_expression_ast" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    let expression = match decode_expression_ast(request.ast_json) {
        Ok(expression) => expression,
        Err(error) => return expression_ast_decode_error(error),
    };
    if let Err(error) = expression.validate(ExpressionLimits::default()) {
        return expression_ast_validation_error(error);
    }
    let result = match expression_metadata::describe(&expression) {
        Ok(result) => result,
        Err(()) => {
            return Response::failure(
                "internal_error",
                "FDN description violated a validated native invariant",
            );
        }
    };
    Response::ExpressionDescriptionSuccess(ExpressionDescriptionSuccessResponse {
        abi_version: ABI_VERSION,
        ok: true,
        result,
    })
}

fn execute_expression_vocabulary(input: &[u8]) -> Response {
    let request: ExpressionVocabularyRequest = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "expression_vocabulary" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    Response::ExpressionVocabularySuccess(ExpressionVocabularySuccessResponse {
        abi_version: ABI_VERSION,
        ok: true,
        result: expression_metadata::vocabulary(),
    })
}

fn execute_roll_expression(input: &[u8]) -> Response {
    let request: RollExpressionRequest<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "roll_expression" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }

    let expression = match fdn::parse(&request.source) {
        Ok(expression) => expression,
        Err(error) => return parse_error(error),
    };
    let snapshot = match decode_snapshot(request.snapshot) {
        Ok(snapshot) => snapshot,
        Err(error) => return Response::failure_body(error),
    };
    evaluate_expression(&expression, snapshot)
}

fn execute_roll_expression_ast(input: &[u8]) -> Response {
    let request: RollExpressionAstRequest<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "roll_expression_ast" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    let expression = match decode_expression_ast(request.ast_json) {
        Ok(expression) => expression,
        Err(error) => return expression_ast_decode_error(error),
    };
    let snapshot = match decode_snapshot(request.snapshot) {
        Ok(snapshot) => snapshot,
        Err(error) => return Response::failure_body(error),
    };
    evaluate_expression(&expression, snapshot)
}

#[derive(Clone, Copy)]
enum ExpressionAstDecodeError {
    TooLarge,
    Invalid,
}

fn decode_expression_ast(
    ast_json: expression_ast::AstJsonText<'_>,
) -> Result<Expression, ExpressionAstDecodeError> {
    let ast_json = match ast_json {
        expression_ast::AstJsonText::Text(ast_json) => ast_json,
        expression_ast::AstJsonText::TooLarge => return Err(ExpressionAstDecodeError::TooLarge),
    };
    serde_json::from_str::<Expression>(&ast_json).map_err(|_| ExpressionAstDecodeError::Invalid)
}

fn expression_ast_decode_error(error: ExpressionAstDecodeError) -> Response {
    match error {
        ExpressionAstDecodeError::TooLarge => Response::failure(
            "resource_limit_exceeded",
            "native FDN AST JSON exceeds the 32768-byte transport limit",
        ),
        ExpressionAstDecodeError::Invalid => Response::failure(
            "invalid_expression",
            "ast_json is not a valid native Phase 7 FDN expression",
        ),
    }
}

fn expression_ast_validation_error(error: FdnError) -> Response {
    match error {
        FdnError::ExpressionLimitExceeded { .. }
        | FdnError::RepresentationLimit { .. }
        | FdnError::Core(DiceError::LimitExceeded { .. } | DiceError::AllocationFailed { .. }) => {
            Response::failure(
                "resource_limit_exceeded",
                "native FDN expression exceeds the default validation limits",
            )
        }
        _ => Response::failure(
            "invalid_expression",
            "native FDN expression is invalid under the default validation limits",
        ),
    }
}

fn evaluate_expression(expression: &Expression, snapshot: RngSnapshot) -> Response {
    let mut rng = match ChaCha8Rng::restore(&snapshot) {
        Ok(rng) => rng,
        Err(_) => return Response::failure("invalid_snapshot", "RNG snapshot cannot be restored"),
    };

    let mut expression_limits = ExpressionLimits::default();
    expression_limits.dice.max_logical_draws = Some(MAX_FDN_LOGICAL_DRAWS);
    let mut config = EvaluationConfig::with_limits(expression_limits);
    config.max_trace_entries = Some(MAX_FDN_TRACE_ENTRIES);
    let evaluation = match fdn::evaluate(expression, &mut rng, config) {
        Ok(evaluation) => evaluation,
        Err(error) => return evaluation_error(error.kind),
    };
    if evaluation.trace_usage.entries > MAX_FDN_TRACE_ENTRIES {
        return Response::failure(
            "resource_limit_exceeded",
            "FDN trace exceeded the web trace-entry limit",
        );
    }
    let mut trace = match serde_json::to_value(&evaluation.trace) {
        Ok(trace) => trace,
        Err(_) => {
            return Response::failure("internal_error", "FDN trace encoding failed");
        }
    };
    if decimalize_trace_numbers(&mut trace).is_err() {
        return Response::failure("internal_error", "FDN trace integer conversion failed");
    }

    Response::ExpressionSuccess(ExpressionSuccessResponse {
        abi_version: ABI_VERSION,
        ok: true,
        result: ExpressionResult {
            schema_version: fourfaam_dice_engine::fdn::eval::serde_trace::FDN_TRACE_SCHEMA_VERSION,
            fdn_version: fdn::FDN_VERSION,
            value: RationalResult {
                numerator: evaluation.value.numerator().to_string(),
                denominator: evaluation.value.denominator().to_string(),
            },
            snapshot: rng.snapshot(),
            budget_usage: evaluation.budget_usage.into(),
            trace_usage: TraceUsageResult {
                entries: evaluation.trace_usage.entries.to_string(),
            },
            trace,
        },
    })
}

fn execute_profile(input: &[u8], sampled: bool) -> Response {
    let result = if sampled {
        profile::roll(input)
    } else {
        profile::evaluate(input)
    };
    match result {
        Ok(result) => Response::ProfileSuccess(ProfileSuccessResponse {
            abi_version: ABI_VERSION,
            ok: true,
            result,
        }),
        Err(error) => Response::failure(error.code, error.message),
    }
}

fn execute_resolve_fourfaam6(input: &[u8]) -> Response {
    let request: ResolveFourFaam6Request<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "resolve_fourfaam6" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    if !request.faces.iter().all(|face| (1..=6).contains(face)) {
        return Response::failure(
            "invalid_faces",
            "4Faam6 faces must be legal d6 values in 1..=6",
        );
    }
    let configuration = match decode_fourfaam6_configuration(request.configuration) {
        Ok(configuration) => configuration,
        Err(error) => return Response::failure_body(error),
    };
    let percentages = match decode_fourfaam6_percentages(request.percentages) {
        Ok(percentages) => percentages,
        Err(error) => return Response::failure_body(error),
    };
    let profile = match standard_profile() {
        Ok(profile) => profile,
        Err(_) => {
            return Response::failure(
                "profile_unavailable",
                "canonical standard 4Faam6 profile could not be constructed",
            );
        }
    };
    let result = match profile.resolve(request.faces, configuration.as_options()) {
        Ok(result) => result,
        Err(error) => return fourfaam6_error(error),
    };
    let details = match capture_fourfaam6_details(&result) {
        Ok(details) => details,
        Err(error) => return Response::failure_body(error),
    };
    Response::FourFaam6ResolveSuccess(FourFaam6ResolveSuccessResponse {
        abi_version: ABI_VERSION,
        ok: true,
        result: FourFaam6ResolveResult {
            tier_number: result.final_roller_tier.number(),
            tier_index: result.tier_index.as_u8(),
            direct_percentage: result.direct_percentage(&percentages).to_string(),
            saving_throw_percentage: result.saving_throw_percentage(&percentages).to_string(),
            details,
        },
    })
}

fn execute_roll_fourfaam6(input: &[u8]) -> Response {
    let request: RollFourFaam6Request<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "roll_fourfaam6" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    let snapshot = match decode_snapshot(request.snapshot) {
        Ok(snapshot) => snapshot,
        Err(error) => return Response::failure_body(error),
    };
    let mut rng = match ChaCha8Rng::restore(&snapshot) {
        Ok(rng) => rng,
        Err(_) => return Response::failure("invalid_snapshot", "RNG snapshot cannot be restored"),
    };
    let configuration = match decode_fourfaam6_configuration(request.configuration) {
        Ok(configuration) => configuration,
        Err(error) => return Response::failure_body(error),
    };
    let percentages = match decode_fourfaam6_percentages(request.percentages) {
        Ok(percentages) => percentages,
        Err(error) => return Response::failure_body(error),
    };
    let profile = match standard_profile() {
        Ok(profile) => profile,
        Err(_) => {
            return Response::failure(
                "profile_unavailable",
                "canonical standard 4Faam6 profile could not be constructed",
            );
        }
    };
    let result = match profile.roll(configuration.as_options(), &mut rng) {
        Ok(result) => result,
        Err(error) => return fourfaam6_error(error),
    };
    let details = match capture_fourfaam6_details(&result) {
        Ok(details) => details,
        Err(error) => return Response::failure_body(error),
    };
    Response::FourFaam6RollSuccess(FourFaam6RollSuccessResponse {
        abi_version: ABI_VERSION,
        ok: true,
        result: FourFaam6RollResult {
            tier_number: result.final_roller_tier.number(),
            tier_index: result.tier_index.as_u8(),
            direct_percentage: result.direct_percentage(&percentages).to_string(),
            saving_throw_percentage: result.saving_throw_percentage(&percentages).to_string(),
            details,
            snapshot: rng.snapshot(),
        },
    })
}

fn decode_fourfaam6_configuration(value: &RawValue) -> Result<FourFaam6Configuration, ErrorBody> {
    serde_json::from_str(value.get()).map_err(|_| ErrorBody {
        code: "invalid_configuration",
        message: "configuration does not match the strict native 4Faam6 schema",
        span: None,
    })
}

fn decode_fourfaam6_percentages(value: OptionalRawValue) -> Result<OutcomePercentages, ErrorBody> {
    match value {
        OptionalRawValue::Missing => Ok(OutcomePercentages::default()),
        OptionalRawValue::Null => Err(ErrorBody {
            code: "invalid_percentages",
            message: "percentages must be omitted or a strict native 4Faam6 percentage object",
            span: None,
        }),
        OptionalRawValue::Value(value) => {
            serde_json::from_str(value.get()).map_err(|_| ErrorBody {
                code: "invalid_percentages",
                message: "percentages do not match the strict native 4Faam6 schema",
                span: None,
            })
        }
    }
}

fn fourfaam6_error(error: FourFaam6Error) -> Response {
    match error {
        FourFaam6Error::Options(_) => Response::failure(
            "invalid_configuration",
            "configuration is not valid for the standard 4Faam6 profile",
        ),
        FourFaam6Error::Profile(_) | FourFaam6Error::Sampling(_) => Response::failure(
            "fourfaam6_evaluation_failed",
            "canonical 4Faam6 profile evaluation failed",
        ),
        FourFaam6Error::OutputInvariant { .. } => Response::failure(
            "internal_error",
            "canonical 4Faam6 result did not match its typed output schema",
        ),
    }
}

fn capture_fourfaam6_details(
    result: &fourfaam_dice_engine::fourfaam6::FourFaam6Result<'_, '_>,
) -> Result<serde_json::Value, ErrorBody> {
    let snapshot = FourFaam6ResultSnapshot::try_capture(result).map_err(|_| ErrorBody {
        code: "internal_error",
        message: "canonical 4Faam6 diagnostic snapshot validation failed",
        span: None,
    })?;
    let mut details = serde_json::to_value(snapshot).map_err(|_| ErrorBody {
        code: "internal_error",
        message: "4Faam6 diagnostic snapshot conversion failed",
        span: None,
    })?;
    decimalize_trace_numbers(&mut details).map_err(|_| ErrorBody {
        code: "internal_error",
        message: "4Faam6 diagnostic integer conversion failed",
        span: None,
    })?;
    Ok(details)
}

fn parse_error(error: ParseError) -> Response {
    let (code, message) = match error.kind() {
        ParseErrorKind::Ast(FdnError::ExpressionLimitExceeded { .. })
        | ParseErrorKind::Ast(FdnError::RepresentationLimit { .. })
        | ParseErrorKind::Ast(FdnError::Core(
            DiceError::LimitExceeded { .. } | DiceError::AllocationFailed { .. },
        ))
        | ParseErrorKind::AllocationFailed(_) => (
            "resource_limit_exceeded",
            "FDN expression exceeds a configured source or representation limit",
        ),
        _ => (
            "invalid_expression",
            "FDN expression syntax or semantics are invalid",
        ),
    };
    let span = error.span();
    Response::failure_with_span(
        code,
        message,
        SourceSpanResult {
            start_byte: span.start_byte(),
            end_byte: span.end_byte(),
        },
    )
}

fn evaluation_error(kind: EvaluationErrorKind) -> Response {
    match kind {
        EvaluationErrorKind::Validation(FdnError::Core(error))
        | EvaluationErrorKind::Core(error) => dice_error(error),
        EvaluationErrorKind::Validation(FdnError::ExpressionLimitExceeded { .. })
        | EvaluationErrorKind::Validation(FdnError::RepresentationLimit { .. })
        | EvaluationErrorKind::TraceLimitExceeded { .. }
        | EvaluationErrorKind::RepresentationLimit { .. } => Response::failure(
            "resource_limit_exceeded",
            "FDN evaluation exceeded a configured web or core resource limit",
        ),
        EvaluationErrorKind::Validation(FdnError::InvalidExpression { .. })
        | EvaluationErrorKind::Validation(FdnError::FunctionArity { .. })
        | EvaluationErrorKind::InvalidSelection { .. } => Response::failure(
            "invalid_expression",
            "FDN expression is not valid for evaluation",
        ),
        EvaluationErrorKind::Exact(fourfaam_dice_engine::exact::ExactError::DivisionByZero) => {
            Response::failure("division_by_zero", "FDN arithmetic divided by zero")
        }
        EvaluationErrorKind::Exact(_) => Response::failure(
            "arithmetic_overflow",
            "FDN exact arithmetic exceeded a checked representational boundary",
        ),
    }
}

fn decimalize_trace_numbers(value: &mut serde_json::Value) -> Result<(), ()> {
    match value {
        serde_json::Value::Number(number) => {
            let decimal = if let Some(value) = number.as_i64() {
                value.to_string()
            } else if let Some(value) = number.as_u64() {
                value.to_string()
            } else {
                return Err(());
            };
            *value = serde_json::Value::String(decimal);
        }
        serde_json::Value::Array(values) => {
            for value in values {
                decimalize_trace_numbers(value)?;
            }
        }
        serde_json::Value::Object(fields) => {
            for value in fields.values_mut() {
                decimalize_trace_numbers(value)?;
            }
        }
        serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::String(_) => {}
    }
    Ok(())
}

/// A writer that never accepts more than the fixed response capacity.
struct FixedWriter<'a> {
    buffer: &'a mut [u8],
    len: usize,
}

impl Write for FixedWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let remaining = self.buffer.len().saturating_sub(self.len);
        if remaining == 0 {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "fixed WASM response buffer is full",
            ));
        }
        let written = bytes.len().min(remaining);
        self.buffer[self.len..self.len + written].copy_from_slice(&bytes[..written]);
        self.len += written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Buffers {
    input: Vec<u8>,
    output: Vec<u8>,
    output_len: usize,
}

impl Buffers {
    fn new() -> Self {
        Self {
            input: vec![0; BUFFER_CAPACITY],
            output: vec![0; BUFFER_CAPACITY],
            output_len: 0,
        }
    }

    fn encode_response(&mut self, response: &Response) -> Result<usize, serde_json::Error> {
        let mut writer = FixedWriter {
            buffer: &mut self.output,
            len: 0,
        };
        serde_json::to_writer(&mut writer, response).map(|()| writer.len)
    }

    fn write_response(&mut self, response: &Response) {
        match self.encode_response(response) {
            Ok(encoded_len) => self.output_len = encoded_len,
            Err(_) if matches!(response, Response::ParseExpressionAstSuccess(_)) => {
                let resource_limit = Response::failure(
                    "resource_limit_exceeded",
                    "FDN AST response exceeds the fixed ABI response-byte limit",
                );
                match self.encode_response(&resource_limit) {
                    Ok(encoded_len) => self.output_len = encoded_len,
                    Err(_) => self.write_fallback(),
                }
            }
            Err(_)
                if matches!(
                    response,
                    Response::ExpressionDescriptionSuccess(_)
                        | Response::ExpressionVocabularySuccess(_)
                ) =>
            {
                let resource_limit = Response::failure(
                    "resource_limit_exceeded",
                    "FDN metadata response exceeds the fixed ABI response-byte limit",
                );
                match self.encode_response(&resource_limit) {
                    Ok(encoded_len) => self.output_len = encoded_len,
                    Err(_) => self.write_fallback(),
                }
            }
            Err(_) if matches!(response, Response::ExpressionSuccess(_)) => {
                let resource_limit = Response::failure(
                    "resource_limit_exceeded",
                    "FDN response exceeds the fixed ABI response-byte limit",
                );
                match self.encode_response(&resource_limit) {
                    Ok(encoded_len) => self.output_len = encoded_len,
                    Err(_) => self.write_fallback(),
                }
            }
            Err(_) if matches!(response, Response::ProfileSuccess(_)) => {
                let resource_limit = Response::failure(
                    "resource_limit_exceeded",
                    "profile response exceeds the fixed ABI response-byte limit",
                );
                match self.encode_response(&resource_limit) {
                    Ok(encoded_len) => self.output_len = encoded_len,
                    Err(_) => self.write_fallback(),
                }
            }
            Err(_)
                if matches!(
                    response,
                    Response::ProbabilitySuccess(_)
                        | Response::UniversalProbabilitySuccess(_)
                        | Response::FiniteExpressionProbabilitySuccess(_)
                        | Response::ExplodingDieProbabilitySuccess(_)
                        | Response::FiniteProfileProbabilitySuccess(_)
                        | Response::FourFaam6StatisticsProbabilitySuccess(_)
                ) =>
            {
                let resource_limit = Response::failure(
                    "resource_limit_exceeded",
                    "probability response exceeds the fixed ABI response-byte limit",
                );
                match self.encode_response(&resource_limit) {
                    Ok(encoded_len) => self.output_len = encoded_len,
                    Err(_) => self.write_fallback(),
                }
            }
            Err(_) => self.write_fallback(),
        }
    }

    fn write_fallback(&mut self) {
        self.output[..FALLBACK_RESPONSE.len()].copy_from_slice(FALLBACK_RESPONSE);
        self.output_len = FALLBACK_RESPONSE.len();
    }

    fn execute(&mut self, input_len: u32) {
        let response = if input_len as usize > BUFFER_CAPACITY {
            Response::failure(
                "request_too_large",
                "request length exceeds the fixed transport buffer",
            )
        } else {
            execute_json(&self.input[..input_len as usize])
        };
        self.write_response(&response);
    }
}

thread_local! {
    /// Per-instance buffers; every WASM instance gets independent transport state.
    static BUFFERS: RefCell<Buffers> = RefCell::new(Buffers::new());
}

fn with_buffers<R>(operation: impl FnOnce(&Buffers) -> R) -> Option<R> {
    BUFFERS
        .try_with(|buffers| buffers.try_borrow().ok().map(|buffers| operation(&buffers)))
        .ok()
        .flatten()
}

/// Return the address of this instance's input buffer in its exported memory.
/// The host may write at most [`fourfaam_wasm_input_capacity`] bytes there.
/// The exclusive buffer borrow ends before this function returns; the address
/// remains valid for this instance because the input allocation is not resized.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_input_ptr() -> u32 {
    BUFFERS
        .try_with(|buffers| {
            buffers
                .try_borrow_mut()
                .ok()
                .map(|mut buffers| buffers.input.as_mut_ptr() as usize as u32)
        })
        .ok()
        .flatten()
        .unwrap_or(0)
}

/// Return the fixed request-buffer capacity in bytes.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_input_capacity() -> u32 {
    BUFFER_CAPACITY as u32
}

/// Return the address of this instance's response buffer in its exported memory.
/// The host must treat this region as read-only; Rust writes responses there.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_output_ptr() -> u32 {
    with_buffers(|buffers| buffers.output.as_ptr() as usize as u32).unwrap_or(0)
}

/// Return the fixed response-buffer capacity in bytes.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_output_capacity() -> u32 {
    BUFFER_CAPACITY as u32
}

/// Return the number of response bytes produced by the most recent request.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_response_len() -> u32 {
    with_buffers(|buffers| buffers.output_len as u32).unwrap_or(0)
}

/// Return the transport envelope version.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_abi_version() -> u32 {
    ABI_VERSION
}

/// Process `input_len` bytes previously written to this instance's input buffer.
///
/// `STATUS_READY` means a response is available, including structured errors
/// for malformed/oversize requests. `STATUS_BUSY` means a reentrant call could
/// not borrow the instance buffer state; in that case response length is zero.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_execute(input_len: u32) -> u32 {
    let result = BUFFERS.try_with(|buffers| {
        buffers
            .try_borrow_mut()
            .ok()
            .map(|mut buffers| buffers.execute(input_len))
    });
    match result {
        Ok(Some(())) => STATUS_READY,
        Ok(None) | Err(_) => STATUS_BUSY,
    }
}

#[cfg(test)]
mod tests {
    use fourfaam_dice_engine::fdn;
    use serde_json::{Value, json};

    use super::{ABI_VERSION, BUFFER_CAPACITY, Buffers, STATUS_READY, execute_json};

    fn response(input: Value) -> Value {
        let request = serde_json::to_vec(&input).unwrap();
        response_raw(&request)
    }

    fn response_raw(input: &[u8]) -> Value {
        serde_json::to_value(execute_json(input)).unwrap()
    }

    fn probability_response_raw(input: &[u8]) -> Value {
        serde_json::to_value(super::probability::execute(input)).unwrap()
    }

    fn finite_expression_request(source: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "probability_finite_expression",
            "probability_version": 1,
            "source": source,
        })
    }

    fn exploding_die_request(
        input_field: &str,
        input: &str,
        query: &str,
        outcome: Option<&str>,
    ) -> Value {
        let mut request = json!({
            "abi_version": 1,
            "op": "probability_exploding_die",
            "probability_version": 1,
            "query": query,
        });
        request[input_field] = json!(input);
        if let Some(outcome) = outcome {
            request["outcome"] = json!(outcome);
        }
        request
    }

    fn buffered_response(input: &[u8]) -> Value {
        let mut buffers = Buffers::new();
        buffers.input[..input.len()].copy_from_slice(input);
        buffers.execute(input.len() as u32);
        serde_json::from_slice(&buffers.output[..buffers.output_len]).unwrap()
    }

    fn snapshot(seed: Value, stream: &str, position: &str) -> Value {
        json!({
            "schema_version": 1,
            "rng_version": 1,
            "sampling_version": 1,
            "seed": seed,
            "stream": stream,
            "word_position": position,
        })
    }

    fn raw_seed() -> Value {
        Value::Array((0..32).map(|byte| json!(byte)).collect())
    }

    #[test]
    fn finite_expression_returns_ordered_exact_scalar_outcomes_and_failure_mass() {
        let output = response(finite_expression_request("1d4/2"));
        assert_eq!(output["ok"], true, "response: {output}");
        assert_eq!(output["result"]["probability_version"], 1);
        assert_eq!(
            output["result"]["rows"],
            json!([
                {"outcome":{"numerator":"1","denominator":"2"},"mass":{"numerator":"1","denominator":"4"}},
                {"outcome":{"numerator":"1","denominator":"1"},"mass":{"numerator":"1","denominator":"4"}},
                {"outcome":{"numerator":"3","denominator":"2"},"mass":{"numerator":"1","denominator":"4"}},
                {"outcome":{"numerator":"2","denominator":"1"},"mass":{"numerator":"1","denominator":"4"}},
            ])
        );
        assert_eq!(
            output["result"]["failure_mass"],
            json!({"numerator":"0","denominator":"1"})
        );
        assert_eq!(output["result"]["usage"].as_object().unwrap().len(), 4);
        assert!(output["result"].get("snapshot").is_none());
        assert!(output["result"].get("trace").is_none());
    }

    #[test]
    fn finite_expression_source_and_native_ast_have_identical_probability_results() {
        let source = "4d6kh3-1/2";
        let ast = response(parse_expression_ast_request(source));
        assert_eq!(ast["ok"], true);
        let ast_json = ast["result"]["ast_json"].as_str().unwrap();
        let from_source = response(finite_expression_request(source));
        let from_ast = response(json!({
            "abi_version":1,
            "op":"probability_finite_expression",
            "probability_version":1,
            "ast_json":ast_json,
        }));
        assert_eq!(from_source["ok"], true, "source result: {from_source}");
        assert_eq!(from_ast["ok"], true, "AST result: {from_ast}");
        assert_eq!(from_source["result"], from_ast["result"]);
    }

    #[test]
    fn finite_expression_probability_uses_analysis_not_runtime_sampling_limits() {
        let source = "10001d1";
        let from_source = response(finite_expression_request(source));
        assert_eq!(from_source["ok"], true, "source result: {from_source}");
        assert_eq!(
            from_source["result"]["rows"],
            json!([{
                "outcome":{"numerator":"10001","denominator":"1"},
                "mass":{"numerator":"1","denominator":"1"},
            }])
        );
        assert_eq!(
            from_source["result"]["failure_mass"],
            json!({"numerator":"0","denominator":"1"})
        );

        // Ordinary FDN parsing still enforces the runtime-facing logical draw
        // cap, including at the existing boundary.
        let at_default_boundary = response(parse_expression_ast_request("10000d1"));
        assert_eq!(
            at_default_boundary["ok"], true,
            "boundary: {at_default_boundary}"
        );
        let over_default_boundary = response(parse_expression_ast_request(source));
        assert_eq!(
            over_default_boundary["error"]["code"],
            "resource_limit_exceeded"
        );

        // Construct an opaque native AST under the same structural policy but
        // without runtime sampling caps; probability revalidation must honor
        // the analysis-specific limit constructor as the source path does.
        let mut native_limits = fourfaam_dice_engine::fdn::ExpressionLimits::default();
        native_limits.dice.max_work_units = None;
        native_limits.dice.max_logical_draws = None;
        native_limits.dice.max_raw_rng_calls = None;
        let native_expression = fdn::parse_with_limits(source, native_limits).unwrap();
        let ast_json = super::expression_ast::serialize_expression_ast(&native_expression).unwrap();
        let from_native_ast = response(json!({
            "abi_version":1,
            "op":"probability_finite_expression",
            "probability_version":1,
            "ast_json":ast_json,
        }));
        assert_eq!(from_native_ast["ok"], true, "AST result: {from_native_ast}");
        assert_eq!(from_native_ast["result"], from_source["result"]);

        // The FDN runtime cap is disabled only for analysis. Independent
        // probability budgets still reject the otherwise valid exact query.
        let mut probability_limited = finite_expression_request(source);
        probability_limited["limits"] = json!({"max_distribution_entries":"0"});
        let probability_limited = response(probability_limited);
        assert_eq!(probability_limited["ok"], false);
        assert_eq!(
            probability_limited["error"]["code"],
            "resource_limit_exceeded"
        );
    }

    #[test]
    fn finite_expression_rounding_defaults_and_strict_overrides_are_applied() {
        let default = response(finite_expression_request("round(1d4/2)"));
        assert_eq!(default["ok"], true, "default rounding: {default}");
        assert_eq!(
            default["result"]["rows"],
            json!([
                {"outcome":{"numerator":"1","denominator":"1"},"mass":{"numerator":"1","denominator":"2"}},
                {"outcome":{"numerator":"2","denominator":"1"},"mass":{"numerator":"1","denominator":"2"}},
            ])
        );

        let mut overridden = finite_expression_request("round(1d4/2)");
        overridden["rounding"] = json!({
            "mode":"Down",
            "convention":"Directional",
            "minimum_magnitude":null,
        });
        let overridden = response(overridden);
        assert_eq!(overridden["ok"], true, "override rounding: {overridden}");
        assert_eq!(
            overridden["result"]["rows"],
            json!([
                {"outcome":{"numerator":"0","denominator":"1"},"mass":{"numerator":"1","denominator":"4"}},
                {"outcome":{"numerator":"1","denominator":"1"},"mass":{"numerator":"1","denominator":"2"}},
                {"outcome":{"numerator":"2","denominator":"1"},"mass":{"numerator":"1","denominator":"4"}},
            ])
        );
    }

    #[test]
    fn finite_expression_preserves_checked_numeric_failure_mass() {
        let source = "170141183460469231731687303715884105727+1";
        let output = response(finite_expression_request(source));
        assert_eq!(output["ok"], true, "response: {output}");
        assert_eq!(output["result"]["rows"], json!([]));
        assert_eq!(
            output["result"]["failure_mass"],
            json!({"numerator":"1","denominator":"1"})
        );
    }

    #[test]
    fn exploding_die_analytical_queries_report_exact_holes_cdf_and_expectation() {
        let probability = response(exploding_die_request(
            "sides",
            "6",
            "probability_of",
            Some("4"),
        ));
        assert_eq!(probability["ok"], true, "response: {probability}");
        assert_eq!(
            probability["result"],
            json!({
                "probability_version":1,
                "range":{"minimum":"1","maximum":null},
                "value":{"numerator":"1","denominator":"6"},
            })
        );
        let hole = response(exploding_die_request(
            "sides",
            "6",
            "probability_of",
            Some("6"),
        ));
        assert_eq!(
            hole["result"]["value"],
            json!({"numerator":"0","denominator":"1"})
        );
        let cdf = response(exploding_die_request(
            "sides",
            "6",
            "cumulative_probability",
            Some("6"),
        ));
        assert_eq!(
            cdf["result"]["value"],
            json!({"numerator":"5","denominator":"6"})
        );
        let expectation = response(exploding_die_request("sides", "6", "expectation", None));
        assert_eq!(
            expectation["result"]["value"],
            json!({"numerator":"21","denominator":"5"})
        );
        assert!(expectation["result"].get("usage").is_none());
    }

    #[test]
    fn exploding_die_supports_full_width_sides_and_outcomes_without_truncation() {
        let sides = u64::MAX.to_string();
        let outcome = u128::MAX.to_string();
        let hole = response(exploding_die_request(
            "sides",
            &sides,
            "probability_of",
            Some(&outcome),
        ));
        assert_eq!(hole["ok"], true, "response: {hole}");
        assert_eq!(hole["result"]["range"]["minimum"], "1");
        assert_eq!(hole["result"]["range"]["maximum"], Value::Null);
        assert_eq!(
            hole["result"]["value"],
            json!({"numerator":"0","denominator":"1"})
        );

        let expectation = response(exploding_die_request("sides", &sides, "expectation", None));
        assert_eq!(expectation["ok"], true, "response: {expectation}");
        assert_ne!(expectation["result"]["value"]["numerator"], Value::Null);
        assert_ne!(expectation["result"]["value"]["denominator"], Value::Null);
    }

    #[test]
    fn exploding_die_recognizes_native_maximum_face_ast_and_rejects_other_shapes() {
        let source = "1d6!";
        let source_result = response(exploding_die_request("source", source, "expectation", None));
        assert_eq!(
            source_result["result"]["value"],
            json!({"numerator":"21","denominator":"5"})
        );
        let parsed = response(parse_expression_ast_request(source));
        let ast_json = parsed["result"]["ast_json"].as_str().unwrap();
        let ast_result = response(exploding_die_request(
            "ast_json",
            ast_json,
            "expectation",
            None,
        ));
        assert_eq!(ast_result["result"], source_result["result"]);

        for unsupported in ["1d6!>=5", "1d6!{1}", "2d6!"] {
            let output = response(exploding_die_request(
                "source",
                unsupported,
                "expectation",
                None,
            ));
            assert_eq!(
                output["error"]["code"], "unsupported_probability_analysis",
                "{unsupported}: {output}"
            );
        }
        let finite_unbounded = response(finite_expression_request("1d6!"));
        assert_eq!(
            finite_unbounded["error"]["code"],
            "unsupported_probability_analysis"
        );
        let wide = response(exploding_die_request(
            "source",
            "1d18446744073709551615!",
            "expectation",
            None,
        ));
        assert_eq!(wide["ok"], true, "wide analytical source: {wide}");
        assert_eq!(wide["result"]["range"]["maximum"], Value::Null);
    }

    #[test]
    fn finite_probability_requests_reject_malformed_duplicate_and_ambiguous_fields() {
        let invalid = [
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1}"#.as_slice(),
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1,"source":null}"#,
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1,"source":"1","ast_json":"{}"}"#,
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1,"ast_json":null}"#,
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1,"source":"1","source":"2"}"#,
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1,"source":"1","extra":true}"#,
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1,"source":"1","max_draws":"1"}"#,
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1,"source":"1","rounding":null}"#,
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1,"source":"1","rounding":{"mode":"Down","convention":"Directional"}}"#,
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1,"source":"1","rounding":{"mode":"Down","mode":"Up","convention":"Directional","minimum_magnitude":null}}"#,
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1,"source":"1","rounding":{"mode":"Down","convention":"Directional","minimum_magnitude":null,"unexpected":true}}"#,
        ];
        for request in invalid {
            assert_eq!(
                response_raw(request)["error"]["code"],
                "invalid_request",
                "{}",
                String::from_utf8_lossy(request),
            );
        }
        let invalid_numeric = response_raw(
            br#"{"abi_version":1,"op":"probability_finite_expression","probability_version":1,"source":"1","rounding":{"mode":"Down","convention":"Directional","minimum_magnitude":"01"}}"#,
        );
        assert_eq!(
            invalid_numeric["error"]["code"],
            "invalid_probability_input"
        );
        let invalid_ast = response(json!({
            "abi_version":1,
            "op":"probability_finite_expression",
            "probability_version":1,
            "ast_json":"not native AST",
        }));
        assert_eq!(invalid_ast["error"]["code"], "invalid_probability_input");
    }

    #[test]
    fn exploding_probability_requests_enforce_one_of_query_outcome_and_strict_schema() {
        let invalid = [
            br#"{"abi_version":1,"op":"probability_exploding_die","probability_version":1,"query":"expectation"}"#.as_slice(),
            br#"{"abi_version":1,"op":"probability_exploding_die","probability_version":1,"sides":null,"query":"expectation"}"#,
            br#"{"abi_version":1,"op":"probability_exploding_die","probability_version":1,"sides":"6","source":"1d6!","query":"expectation"}"#,
            br#"{"abi_version":1,"op":"probability_exploding_die","probability_version":1,"sides":"6","query":"probability_of"}"#,
            br#"{"abi_version":1,"op":"probability_exploding_die","probability_version":1,"sides":"6","query":"expectation","outcome":null}"#,
            br#"{"abi_version":1,"op":"probability_exploding_die","probability_version":1,"sides":"6","query":"expectation","outcome":"1"}"#,
            br#"{"abi_version":1,"op":"probability_exploding_die","probability_version":1,"sides":"6","query":"future_query"}"#,
            br#"{"abi_version":1,"op":"probability_exploding_die","probability_version":1,"sides":"6","query":"expectation","query":"probability_of"}"#,
        ];
        for request in invalid {
            assert_eq!(
                response_raw(request)["error"]["code"],
                "invalid_request",
                "{}",
                String::from_utf8_lossy(request),
            );
        }
        for noncanonical in [
            exploding_die_request("sides", "06", "expectation", None),
            exploding_die_request("sides", "6", "probability_of", Some("01")),
        ] {
            assert_eq!(
                response(noncanonical)["error"]["code"],
                "invalid_probability_input"
            );
        }
    }

    #[test]
    fn probability_fdn_caps_and_response_overflow_are_structured_resource_errors() {
        let source_over_cap = response(finite_expression_request(&" ".repeat(4_097)));
        assert_eq!(source_over_cap["error"]["code"], "resource_limit_exceeded");

        let ast_over_cap = response(json!({
            "abi_version":1,
            "op":"probability_finite_expression",
            "probability_version":1,
            "ast_json":"x".repeat(32 * 1024 + 1),
        }));
        assert_eq!(ast_over_cap["error"]["code"], "resource_limit_exceeded");

        let mut budget = finite_expression_request("1d6");
        budget["limits"] = json!({"max_distribution_entries":"0"});
        assert_eq!(response(budget)["error"]["code"], "resource_limit_exceeded");

        let request = serde_json::to_vec(&finite_expression_request("1d2000")).unwrap();
        assert!(serde_json::to_vec(&execute_json(&request)).unwrap().len() > BUFFER_CAPACITY);
        let output = buffered_response(&request);
        assert_eq!(output["error"]["code"], "resource_limit_exceeded");
        assert!(output.get("result").is_none());

        let mut buffers = Buffers::new();
        buffers.execute((BUFFER_CAPACITY as u32) + 1);
        let output: Value = serde_json::from_slice(&buffers.output[..buffers.output_len]).unwrap();
        assert_eq!(output["error"]["code"], "request_too_large");
    }

    #[test]
    fn probability_standard_dice_serializes_the_complete_exact_law() {
        let request = serde_json::to_vec(&probability_request("2", "6")).unwrap();
        let output = buffered_response(&request);
        assert_eq!(output["ok"], true);
        assert_eq!(output["result"]["probability_version"], 1);
        assert_eq!(
            output["result"]["rows"],
            json!([
                {"outcome":"2", "mass":{"numerator":"1", "denominator":"36"}},
                {"outcome":"3", "mass":{"numerator":"1", "denominator":"18"}},
                {"outcome":"4", "mass":{"numerator":"1", "denominator":"12"}},
                {"outcome":"5", "mass":{"numerator":"1", "denominator":"9"}},
                {"outcome":"6", "mass":{"numerator":"5", "denominator":"36"}},
                {"outcome":"7", "mass":{"numerator":"1", "denominator":"6"}},
                {"outcome":"8", "mass":{"numerator":"5", "denominator":"36"}},
                {"outcome":"9", "mass":{"numerator":"1", "denominator":"9"}},
                {"outcome":"10", "mass":{"numerator":"1", "denominator":"12"}},
                {"outcome":"11", "mass":{"numerator":"1", "denominator":"18"}},
                {"outcome":"12", "mass":{"numerator":"1", "denominator":"36"}},
            ])
        );
        assert_eq!(
            output["result"]["failure_mass"],
            json!({"numerator":"0", "denominator":"1"})
        );
        let usage = output["result"]["usage"].as_object().unwrap();
        assert_eq!(usage.len(), 4);
        for field in [
            "peak_distribution_entries",
            "peak_intermediate_states",
            "elementary_operations",
            "peak_estimated_memory_bytes",
        ] {
            assert!(usage[field].as_str().unwrap().parse::<u64>().is_ok());
        }
        assert!(output["result"].get("snapshot").is_none());
    }

    #[test]
    fn probability_standard_dice_preserves_wide_outcomes_and_big_integer_masses() {
        let wide_count = "18446744073709551615";
        let wide = response(probability_request(wide_count, "1"));
        assert_eq!(wide, response(probability_request(wide_count, "1")));
        assert_eq!(
            wide["result"]["rows"],
            json!([{
                "outcome": wide_count,
                "mass": {"numerator":"1", "denominator":"1"}
            }])
        );
        assert!(
            wide["result"]["usage"]["elementary_operations"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .is_ok()
        );

        let binary = response(probability_request("140", "2"));
        assert_eq!(binary["ok"], true, "binary analysis failed: {binary}");
        assert_eq!(binary["result"]["rows"].as_array().unwrap().len(), 141);
        let center = binary["result"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["outcome"] == "210")
            .unwrap();
        assert!(
            center["mass"]["numerator"]
                .as_str()
                .unwrap()
                .parse::<i128>()
                .is_err()
        );
        assert!(
            center["mass"]["denominator"]
                .as_str()
                .unwrap()
                .parse::<u128>()
                .is_err()
        );
    }

    #[test]
    fn probability_standard_dice_rejects_strict_schema_and_noncanonical_values() {
        let invalid = [
            br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"1","count":"2","sides":"6"}"#.as_slice(),
            br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"1","sides":"6","extra":true}"#,
            br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"1","sides":"6","limits":{"max_distribution_entries":"1","max_distribution_entries":"2"}}"#,
            br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"1","sides":"6","limits":{"max_elapsed":"1"}}"#,
            br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"1","sides":"6","limits":null}"#,
            br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"1","sides":"6","limits":{"max_distribution_entries":null}}"#,
        ];
        for request in invalid {
            assert_eq!(response_raw(request)["error"]["code"], "invalid_request");
        }
        let noncanonical = [
            br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"01","sides":"6"}"#.as_slice(),
            br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"1","sides":"06"}"#,
            br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"1","sides":"6","limits":{"max_distribution_entries":"01"}}"#,
            br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"1","sides":"6","limits":{"max_distribution_entries":"18446744073709551616"}}"#,
        ];
        for request in noncanonical {
            assert_eq!(
                response_raw(request)["error"]["code"],
                "invalid_probability_input"
            );
        }
        assert_eq!(
            response_raw(br#"{"abi_version":2,"op":"probability_standard_dice","probability_version":1,"count":"1","sides":"6"}"#)["error"]["code"],
            "unsupported_version"
        );
        assert_eq!(
            response_raw(br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":2,"count":"1","sides":"6"}"#)["error"]["code"],
            "unsupported_probability_version"
        );
    }

    #[test]
    fn probability_standard_dice_requires_object_roots_for_request_and_limits() {
        assert_eq!(
            response_raw(br#"["probability_standard_dice"]"#)["error"]["code"],
            "invalid_request",
            "the existing dispatcher must not route a top-level sequence as an H1 request",
        );

        for request in [
            br#"[]"#.as_slice(),
            br#"["probability_standard_dice"]"#,
            br#"[1,"probability_standard_dice",1,"1","6",{}]"#,
            br#"null"#,
            br#"0"#,
            br#""probability_standard_dice""#,
        ] {
            assert_eq!(
                probability_response_raw(request)["error"]["code"],
                "invalid_request",
                "request was not rejected as a non-object: {}",
                String::from_utf8_lossy(request),
            );
        }

        for limits in [
            "[]",
            r#"["0"]"#,
            r#"["0","0","0","0","0"]"#,
            r#"["0",null]"#,
            "null",
            "0",
            "false",
            r#""0""#,
        ] {
            let request = format!(
                r#"{{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"1","sides":"6","limits":{limits}}}"#
            );
            assert_eq!(
                response_raw(request.as_bytes())["error"]["code"],
                "invalid_request",
                "limits value was not rejected as a non-object: {limits}",
            );
        }

        let empty_limits = br#"{"abi_version":1,"op":"probability_standard_dice","probability_version":1,"count":"1","sides":"6","limits":{}}"#;
        assert_eq!(response_raw(empty_limits)["ok"], true);

        let whitespace_and_reordered = br#"
 { "limits" : { "max_estimated_memory_bytes" : "67108864", "max_distribution_entries" : "10" }, "sides" : "6", "count" : "1", "probability_version" : 1, "op" : "probability_standard_dice", "abi_version" : 1 } 	 "#;
        assert_eq!(
            response_raw(whitespace_and_reordered)["ok"],
            true,
            "valid whitespace and field ordering must remain accepted",
        );

        let whitespace_zero_cap = br#" { "limits" : { "max_distribution_entries" : "0" }, "sides" : "6", "count" : "1", "probability_version" : 1, "op" : "probability_standard_dice", "abi_version" : 1 } "#;
        assert_eq!(
            response_raw(whitespace_zero_cap)["error"]["code"],
            "resource_limit_exceeded",
            "zero remains a valid limit value",
        );
    }

    #[test]
    fn probability_standard_dice_reports_invalid_dice_and_each_zero_cap() {
        for request in [probability_request("0", "6"), probability_request("1", "0")] {
            assert_eq!(
                response(request)["error"]["code"],
                "invalid_probability_input"
            );
        }
        let fields = [
            "max_distribution_entries",
            "max_intermediate_states",
            "max_elementary_operations",
            "max_numerator_denominator_bits",
            "max_estimated_memory_bytes",
        ];
        for field in fields {
            let mut request = probability_request("1", "1");
            request["limits"] = json!({field:"0"});
            let exhausted = response(request);
            assert_eq!(exhausted["ok"], false, "field {field}: {exhausted}");
            assert_eq!(exhausted["error"]["code"], "resource_limit_exceeded");
            assert!(exhausted.get("result").is_none());
        }
        let mut attempted_loosen = probability_request("1", "100001");
        attempted_loosen["limits"] = json!({"max_distribution_entries":"100001"});
        assert_eq!(
            response(attempted_loosen)["error"]["code"],
            "resource_limit_exceeded"
        );
    }

    #[test]
    fn probability_response_overflow_is_a_resource_error_not_a_partial_law() {
        let request = serde_json::to_vec(&probability_request("1", "2000")).unwrap();
        let unbounded_response = serde_json::to_vec(&execute_json(&request)).unwrap();
        assert!(unbounded_response.len() > BUFFER_CAPACITY);

        let mut buffers = Buffers::new();
        buffers.input[..request.len()].copy_from_slice(&request);
        buffers.execute(request.len() as u32);
        let output: Value = serde_json::from_slice(&buffers.output[..buffers.output_len]).unwrap();
        assert_eq!(output["ok"], false);
        assert_eq!(output["error"]["code"], "resource_limit_exceeded");
        assert!(output.get("result").is_none());
    }

    #[test]
    fn probability_operation_leaves_legacy_abi_response_shapes_unchanged() {
        let rounded = response(round_request("5", "2", "HalfUp", "Magnitude"));
        assert_eq!(
            rounded,
            json!({"abi_version":1,"ok":true,"result":{"value":"3"}})
        );
        let rolled = response(roll_request(snapshot(raw_seed(), "0", "0"), "1", "6"));
        assert_eq!(rolled["ok"], true);
        assert_eq!(rolled["result"]["values"], json!(["3"]));
        assert!(rolled["result"]["snapshot"].is_object());
    }

    fn round_request(numerator: &str, denominator: &str, mode: &str, convention: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "round_exact",
            "numerator": numerator,
            "denominator": denominator,
            "mode": mode,
            "convention": convention,
            "minimum_magnitude": null,
        })
    }

    fn exact_rational(numerator: &str, denominator: &str) -> Value {
        json!({"numerator": numerator, "denominator": denominator})
    }

    fn probability_request(count: &str, sides: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "probability_standard_dice",
            "probability_version": 1,
            "count": count,
            "sides": sides,
        })
    }

    fn calculate_exact_request(calculation: Value) -> Value {
        json!({
            "abi_version": 1,
            "op": "calculate_exact",
            "calculation": calculation,
        })
    }

    fn roll_request(snapshot: Value, count: &str, sides: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "roll_dice",
            "snapshot": snapshot,
            "count": count,
            "sides": sides,
        })
    }

    fn format_expression_request(source: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "format_expression",
            "source": source,
        })
    }

    fn roll_expression_request(snapshot: Value, source: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "roll_expression",
            "snapshot": snapshot,
            "source": source,
        })
    }

    fn parse_expression_ast_request(source: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "parse_expression",
            "source": source,
        })
    }

    fn validate_expression_ast_request(ast_json: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "validate_expression_ast",
            "ast_json": ast_json,
        })
    }

    fn describe_expression_ast_request(ast_json: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "describe_expression_ast",
            "ast_json": ast_json,
        })
    }

    fn expression_vocabulary_request() -> Value {
        json!({
            "abi_version": 1,
            "op": "expression_vocabulary",
        })
    }

    fn roll_expression_ast_request(snapshot: Value, ast_json: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "roll_expression_ast",
            "ast_json": ast_json,
            "snapshot": snapshot,
        })
    }

    fn fourfaam6_configuration() -> Value {
        json!({
            "target_difficulty": "14",
            "modifiers": [],
            "advantage_sources": [],
            "independent_shifts": [],
            "natural_criticals_enabled": true,
            "combined_shift_limit": null,
        })
    }

    fn resolve_fourfaam6_request(
        faces: Value,
        configuration: Value,
        percentages: Option<Value>,
    ) -> Value {
        let mut request = json!({
            "abi_version": 1,
            "op": "resolve_fourfaam6",
            "faces": faces,
            "configuration": configuration,
        });
        if let Some(percentages) = percentages {
            request["percentages"] = percentages;
        }
        request
    }

    fn roll_fourfaam6_request(
        snapshot: Value,
        configuration: Value,
        percentages: Option<Value>,
    ) -> Value {
        let mut request = json!({
            "abi_version": 1,
            "op": "roll_fourfaam6",
            "snapshot": snapshot,
            "configuration": configuration,
        });
        if let Some(percentages) = percentages {
            request["percentages"] = percentages;
        }
        request
    }

    fn trace_has_number(value: &Value) -> bool {
        match value {
            Value::Number(_) => true,
            Value::Array(values) => values.iter().any(trace_has_number),
            Value::Object(fields) => fields.values().any(trace_has_number),
            Value::Null | Value::Bool(_) | Value::String(_) => false,
        }
    }

    #[test]
    fn exact_rounding_abi_v1_shape_and_precision_remain_unchanged() {
        let output = response(round_request(
            "9007199254740993",
            "1",
            "HalfUp",
            "Magnitude",
        ));
        assert_eq!(output["abi_version"], ABI_VERSION);
        assert_eq!(output["ok"], true);
        assert_eq!(output["result"]["value"], "9007199254740993");
    }

    #[test]
    fn exact_rounding_ties_and_strict_request_validation_remain_unchanged() {
        let cases = [
            ("5", "2", "HalfDown", "Magnitude", "2"),
            ("5", "2", "HalfUp", "Magnitude", "3"),
            ("-5", "2", "HalfDown", "Magnitude", "-2"),
            ("-5", "2", "HalfUp", "Magnitude", "-3"),
            ("-5", "2", "HalfDown", "Directional", "-3"),
            ("-5", "2", "HalfUp", "Directional", "-2"),
        ];
        for (numerator, denominator, mode, convention, expected) in cases {
            let output = response(round_request(numerator, denominator, mode, convention));
            assert_eq!(output["ok"], true);
            assert_eq!(output["result"]["value"], expected);
        }

        for invalid in [
            json!({"abi_version":1,"op":"round_exact"}),
            round_request("-0", "1", "HalfUp", "Magnitude"),
            round_request("1", "0", "HalfUp", "Magnitude"),
            round_request("01", "1", "HalfUp", "Magnitude"),
            json!({"abi_version":1,"op":"round_exact","numerator":"1","denominator":"1","mode":"HalfUp","convention":"Magnitude","minimum_magnitude":null,"other":true}),
        ] {
            assert_eq!(response(invalid)["ok"], false);
        }
    }

    #[test]
    fn calculate_exact_supports_checked_signed_full_width_rationals() {
        let minimum = i128::MIN.to_string();
        let maximum = i128::MAX.to_string();
        let maximum_denominator = u128::MAX.to_string();
        let cases = [
            (
                json!({"add": {
                    "left": exact_rational(&minimum, "1"),
                    "right": exact_rational(&maximum, "1"),
                }}),
                "-1",
                "1",
            ),
            (
                json!({"multiply": {
                    "left": exact_rational(&maximum, "2"),
                    "right": exact_rational("2", "3"),
                }}),
                maximum.as_str(),
                "3",
            ),
            (
                json!({"add": {
                    "left": exact_rational("-5", "6"),
                    "right": exact_rational("1", "3"),
                }}),
                "-1",
                "2",
            ),
            (
                json!({"subtract": {
                    "left": exact_rational("-1", "3"),
                    "right": exact_rational("-5", "6"),
                }}),
                "1",
                "2",
            ),
            (
                json!({"divide": {
                    "left": exact_rational("3", "7"),
                    "right": exact_rational("-9", "14"),
                }}),
                "-2",
                "3",
            ),
            (
                json!({"remainder": {
                    "left": exact_rational("-17", "3"),
                    "right": exact_rational("2", "1"),
                }}),
                "-5",
                "3",
            ),
            (
                json!({"absolute": {"value": exact_rational("-9", "4")}}),
                "9",
                "4",
            ),
            (
                json!({"absolute": {
                    "value": exact_rational("1", &maximum_denominator),
                }}),
                "1",
                maximum_denominator.as_str(),
            ),
            (
                json!({"scale": {
                    "value": exact_rational("3", "7"),
                    "multiplier": exact_rational("7", "9"),
                }}),
                "1",
                "3",
            ),
            (
                json!({"scale_percent": {
                    "value": exact_rational("10", "1"),
                    "percentage": "75",
                }}),
                "15",
                "2",
            ),
            (
                json!({"scale_percent": {
                    "value": exact_rational("2", "3"),
                    "percentage": "-150",
                }}),
                "-1",
                "1",
            ),
        ];
        for (calculation, numerator, denominator) in cases {
            let output = response(calculate_exact_request(calculation));
            assert_eq!(output["ok"], true, "response: {output}");
            assert_eq!(output["result"]["numerator"], numerator);
            assert_eq!(output["result"]["denominator"], denominator);
        }

        let negated = response(calculate_exact_request(json!({
            "negate": {"value": exact_rational("-17", "5")}
        })));
        assert_eq!(negated["result"]["numerator"], "17");
        assert_eq!(negated["result"]["denominator"], "5");
    }

    #[test]
    fn calculate_exact_reports_zero_division_and_arithmetic_overflow() {
        for calculation in [
            json!({"divide": {
                "left": exact_rational("1", "1"),
                "right": exact_rational("0", "1"),
            }}),
            json!({"remainder": {
                "left": exact_rational("1", "1"),
                "right": exact_rational("0", "1"),
            }}),
        ] {
            let output = response(calculate_exact_request(calculation));
            assert_eq!(output["error"]["code"], "division_by_zero");
        }

        let overflows = [
            json!({"add": {
                "left": exact_rational(&i128::MAX.to_string(), "1"),
                "right": exact_rational("1", "1"),
            }}),
            json!({"multiply": {
                "left": exact_rational(&i128::MAX.to_string(), "1"),
                "right": exact_rational("2", "1"),
            }}),
            json!({"negate": {"value": exact_rational(&i128::MIN.to_string(), "1")}}),
            json!({"absolute": {"value": exact_rational(&i128::MIN.to_string(), "1")}}),
        ];
        for calculation in overflows {
            let output = response(calculate_exact_request(calculation));
            assert_eq!(output["error"]["code"], "arithmetic_overflow");
        }
    }

    #[test]
    fn calculate_exact_rejects_noncanonical_rationals_and_strict_schema_violations() {
        for value in [
            exact_rational("-0", "1"),
            exact_rational("01", "1"),
            exact_rational("1", "02"),
            exact_rational("1", "0"),
            exact_rational("2", "4"),
            exact_rational("0", "2"),
            exact_rational("170141183460469231731687303715884105728", "1"),
        ] {
            let output = response(calculate_exact_request(json!({
                "negate": {"value": value}
            })));
            assert_eq!(output["error"]["code"], "invalid_rational", "{output}");
        }

        let invalid_percentage = response(calculate_exact_request(json!({
            "scale_percent": {
                "value": exact_rational("1", "1"),
                "percentage": "-0",
            }
        })));
        assert_eq!(invalid_percentage["error"]["code"], "invalid_rational");

        for invalid in [
            json!({"abi_version":1,"op":"calculate_exact","calculation":{"subtract":{"left":exact_rational("1","1"),"right":exact_rational("1","1"),"extra":true}}}),
            json!({"abi_version":1,"op":"calculate_exact","calculation":{"unknown":{"value":exact_rational("1","1")}}}),
            json!({"abi_version":1,"op":"calculate_exact","calculation":{"negate":{"value":exact_rational("1","1")},"absolute":{"value":exact_rational("1","1")}}}),
            json!({"abi_version":1,"op":"calculate_exact","calculation":{"negate":{"value":exact_rational("1","1")}},"extra":true}),
        ] {
            assert_eq!(response(invalid)["error"]["code"], "invalid_request");
        }

        let duplicate_nested_rational_field = br#"{"abi_version":1,"op":"calculate_exact","calculation":{"add":{"left":{"numerator":"1","numerator":"2","denominator":"1"},"right":{"numerator":"3","denominator":"1"}}}}"#;
        let output = response_raw(duplicate_nested_rational_field);
        assert_eq!(output["error"]["code"], "invalid_request");

        let duplicate_calculation_field = br#"{"abi_version":1,"op":"calculate_exact","calculation":{"negate":{"value":{"numerator":"1","denominator":"1"}}},"calculation":{"negate":{"value":{"numerator":"2","denominator":"1"}}}}"#;
        let output = response_raw(duplicate_calculation_field);
        assert_eq!(output["error"]["code"], "invalid_request");

        let duplicate_operation_key = br#"{"abi_version":1,"op":"calculate_exact","calculation":{"negate":{"value":{"numerator":"1","denominator":"1"}},"negate":{"value":{"numerator":"2","denominator":"1"}}}}"#;
        let output = response_raw(duplicate_operation_key);
        assert_eq!(output["error"]["code"], "invalid_request");
    }

    #[test]
    fn raw_duplicate_request_and_snapshot_fields_are_rejected() {
        let duplicate_rounding_field = br#"{"abi_version":1,"op":"round_exact","numerator":"1","numerator":"5","denominator":"2","mode":"HalfUp","convention":"Magnitude","minimum_magnitude":null}"#;
        let rounding = response_raw(duplicate_rounding_field);
        assert_eq!(rounding["ok"], false);
        assert_eq!(rounding["error"]["code"], "invalid_request");

        let duplicate_nested_snapshot_field = br#"{"abi_version":1,"op":"validate_snapshot","snapshot":{"schema_version":1,"rng_version":1,"rng_version":1,"sampling_version":1,"seed":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31],"stream":"0","word_position":"0"}}"#;
        let snapshot = response_raw(duplicate_nested_snapshot_field);
        assert_eq!(snapshot["ok"], false);
        assert_eq!(snapshot["error"]["code"], "invalid_snapshot");
    }

    #[test]
    fn version_unknown_operation_and_oversize_length_handling_are_stable() {
        let mut other_version = round_request("1", "1", "HalfUp", "Magnitude");
        other_version["abi_version"] = json!(2);
        assert_eq!(
            response(other_version)["error"]["code"],
            "unsupported_version"
        );
        assert_eq!(
            response(json!({"abi_version":1,"op":"future_op"}))["error"]["code"],
            "unknown_operation"
        );

        let mut buffers = Buffers::new();
        buffers.execute((BUFFER_CAPACITY as u32) + 1);
        assert!(buffers.output_len > 0);
        let output: Value = serde_json::from_slice(&buffers.output[..buffers.output_len]).unwrap();
        assert_eq!(output["error"]["code"], "request_too_large");
        assert_eq!(STATUS_READY, 0);
    }

    #[test]
    fn snapshot_creation_and_portable_round_trip_preserve_wide_fields() {
        let high_stream = "18446744073709551615";
        let position = ((1_u128 << 68) - 1).to_string();
        let portable = snapshot(raw_seed(), high_stream, &position);
        let imported = json!({
            "abi_version":1,
            "op":"validate_snapshot",
            "snapshot":portable,
        });
        let output = response(imported);
        assert_eq!(output["ok"], true);
        assert_eq!(output["result"]["snapshot"]["stream"], high_stream);
        assert_eq!(output["result"]["snapshot"]["word_position"], position);
        assert_eq!(output["result"]["snapshot"]["seed"], raw_seed());

        let created = response(json!({
            "abi_version":1,
            "op":"create_snapshot",
            "seed":raw_seed(),
            "stream":high_stream,
        }));
        assert_eq!(created["ok"], true);
        assert_eq!(created["result"]["snapshot"]["stream"], high_stream);
        assert_eq!(created["result"]["snapshot"]["word_position"], "0");
        assert_eq!(created["result"]["snapshot"]["schema_version"], 1);
    }

    #[test]
    fn malformed_snapshots_and_unknown_fields_are_rejected_without_state() {
        let valid_seed = raw_seed();
        let mut invalids = Vec::new();

        let mut bad_seed = valid_seed.clone();
        bad_seed.as_array_mut().unwrap().pop();
        invalids.push(snapshot(bad_seed, "0", "0"));

        let mut unknown = snapshot(valid_seed.clone(), "0", "0");
        unknown["extra"] = json!(true);
        invalids.push(unknown);

        let mut unsupported = snapshot(valid_seed.clone(), "0", "0");
        unsupported["rng_version"] = json!(2);
        invalids.push(unsupported);
        invalids.push(snapshot(valid_seed.clone(), "00", "0"));
        invalids.push(snapshot(valid_seed.clone(), "0", "295147905179352825856"));

        for snapshot in invalids {
            let invalid = response(json!({
                "abi_version":1,
                "op":"validate_snapshot",
                "snapshot":snapshot,
            }));
            assert_eq!(invalid["ok"], false);
            assert_eq!(invalid["error"]["code"], "invalid_snapshot");
        }

        let initial = roll_request(snapshot(valid_seed, "0", "0"), "4", "6");
        let first = response(initial.clone());
        assert_eq!(first["result"]["values"], json!(["3", "2", "2", "5"]));
        assert_eq!(
            response(initial)["result"]["values"],
            first["result"]["values"]
        );
    }

    #[test]
    fn dice_golden_and_explicit_snapshot_continuation_match_phase_one_reference() {
        // Independent Phase 1 vectors use seed bytes 00..1f. Their raw stream-zero
        // words map under sampling v1 to 3, 2, 2, 5 for four d6, then 2, 6.
        let first = response(roll_request(snapshot(raw_seed(), "0", "0"), "4", "6"));
        assert_eq!(first["ok"], true);
        assert_eq!(first["result"]["values"], json!(["3", "2", "2", "5"]));
        assert_eq!(first["result"]["total"], "12");
        assert_eq!(first["result"]["snapshot"]["word_position"], "8");
        assert_eq!(first["result"]["usage"]["logical_draws"], "4");
        assert_eq!(first["result"]["usage"]["raw_rng_calls"], "4");
        assert_eq!(first["result"]["usage"]["work_units"], "4");

        let next = response(roll_request(first["result"]["snapshot"].clone(), "2", "6"));
        assert_eq!(next["result"]["values"], json!(["2", "6"]));
        assert_eq!(next["result"]["snapshot"]["word_position"], "12");
    }

    #[test]
    fn same_seed_separate_streams_are_independent_and_large_dice_are_exact() {
        let zero_stream = response(roll_request(snapshot(raw_seed(), "0", "0"), "4", "6"));
        let high_stream = response(roll_request(
            snapshot(raw_seed(), "18364758544493064720", "0"),
            "4",
            "6",
        ));
        assert_eq!(zero_stream["result"]["values"], json!(["3", "2", "2", "5"]));
        assert_eq!(high_stream["result"]["values"], json!(["4", "6", "5", "4"]));
        assert_ne!(
            zero_stream["result"]["values"],
            high_stream["result"]["values"]
        );

        let extreme = response(roll_request(
            snapshot(raw_seed(), "0", ((1_u128 << 68) - 1).to_string().as_str()),
            "1024",
            "18446744073709551615",
        ));
        assert_eq!(extreme["ok"], true);
        let total: u128 = extreme["result"]["total"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(total > u128::from(u64::MAX));
        assert_eq!(extreme["result"]["values"].as_array().unwrap().len(), 1024);
        assert_eq!(extreme["result"]["usage"]["logical_draws"], "1024");
        assert_eq!(extreme["result"]["usage"]["raw_rng_calls"], "1024");
        assert_eq!(extreme["result"]["usage"]["work_units"], "1024");
        assert_eq!(extreme["result"]["snapshot"]["stream"], "0");
        assert_eq!(extreme["result"]["snapshot"]["word_position"], "2047");
    }

    #[test]
    fn logical_draw_cap_returns_structured_error_without_mutable_rng_state() {
        let initial_snapshot = snapshot(raw_seed(), "7", "20");
        let over_limit = response(roll_request(initial_snapshot.clone(), "1025", "6"));
        assert_eq!(over_limit["ok"], false);
        assert_eq!(over_limit["error"]["code"], "resource_limit_exceeded");

        let replay = response(roll_request(initial_snapshot, "1", "6"));
        assert_eq!(replay["result"]["snapshot"]["word_position"], "22");
    }

    #[test]
    fn fourfaam6_manual_and_sampled_golden_preserve_custom_table_selection_and_exact_values() {
        let configuration = fourfaam6_configuration();
        let faces = json!([3, 2, 2, 5]);
        let direct_values: Vec<String> = (0..8)
            .map(|index| (i128::MAX - i128::from(index)).to_string())
            .collect();
        let saving_values: Vec<String> = (0..8)
            .map(|index| (i128::MIN + i128::from(index)).to_string())
            .collect();
        let percentages = json!({
            "direct": direct_values,
            "saving_throw": saving_values,
        });

        let manual = response(resolve_fourfaam6_request(
            faces,
            configuration.clone(),
            Some(percentages.clone()),
        ));
        assert_eq!(manual["ok"], true);
        assert_eq!(manual["result"]["details"]["faces"]["gold"], "3");
        assert_eq!(manual["result"]["details"]["faces"]["white"], "2");
        assert_eq!(manual["result"]["details"]["faces"]["black"], "2");
        assert_eq!(manual["result"]["details"]["faces"]["red"], "5");
        assert_eq!(manual["result"]["details"]["raw_total"], "12");
        assert_eq!(manual["result"]["details"]["sampling"], Value::Null);
        assert!(!trace_has_number(&manual["result"]["details"]));

        let tier_index = usize::try_from(manual["result"]["tier_index"].as_u64().unwrap()).unwrap();
        assert_eq!(
            manual["result"]["direct_percentage"],
            percentages["direct"][tier_index]
        );
        assert_eq!(
            manual["result"]["saving_throw_percentage"],
            percentages["saving_throw"][tier_index]
        );
        assert!(
            manual["result"]["direct_percentage"]
                .as_str()
                .unwrap()
                .parse::<i128>()
                .unwrap()
                > i128::from(u64::MAX)
        );
        assert!(
            manual["result"]["saving_throw_percentage"]
                .as_str()
                .unwrap()
                .parse::<i128>()
                .unwrap()
                < -i128::from(u64::MAX)
        );

        let sampled = response(roll_fourfaam6_request(
            snapshot(raw_seed(), "0", "0"),
            configuration,
            Some(percentages.clone()),
        ));
        assert_eq!(sampled["ok"], true);
        assert_eq!(
            sampled["result"]["tier_index"],
            manual["result"]["tier_index"]
        );
        assert_eq!(
            sampled["result"]["tier_number"],
            manual["result"]["tier_number"]
        );
        assert_eq!(
            sampled["result"]["direct_percentage"],
            manual["result"]["direct_percentage"]
        );
        assert_eq!(
            sampled["result"]["saving_throw_percentage"],
            manual["result"]["saving_throw_percentage"]
        );
        assert_eq!(
            sampled["result"]["details"]["sampling"]["raw_values"],
            json!(["3", "2", "2", "5"])
        );
        assert_eq!(sampled["result"]["snapshot"]["word_position"], "8");
        assert!(!trace_has_number(&sampled["result"]["details"]));

        let continuation = response(roll_request(
            sampled["result"]["snapshot"].clone(),
            "2",
            "6",
        ));
        assert_eq!(continuation["result"]["values"], json!(["2", "6"]));
        assert_eq!(continuation["result"]["snapshot"]["word_position"], "12");
    }

    #[test]
    fn fourfaam6_rejects_invalid_faces_configuration_and_explicit_null_percentages() {
        let invalid_faces = response(resolve_fourfaam6_request(
            json!([3, 0, 2, 5]),
            fourfaam6_configuration(),
            None,
        ));
        assert_eq!(invalid_faces["ok"], false);
        assert_eq!(invalid_faces["error"]["code"], "invalid_faces");

        let mut invalid_configuration = fourfaam6_configuration();
        invalid_configuration["target_difficulty"] = json!(14);
        let invalid = response(resolve_fourfaam6_request(
            json!([3, 2, 2, 5]),
            invalid_configuration,
            None,
        ));
        assert_eq!(invalid["ok"], false);
        assert_eq!(invalid["error"]["code"], "invalid_configuration");

        let null_percentages = response(resolve_fourfaam6_request(
            json!([3, 2, 2, 5]),
            fourfaam6_configuration(),
            Some(Value::Null),
        ));
        assert_eq!(null_percentages["ok"], false);
        assert_eq!(null_percentages["error"]["code"], "invalid_percentages");
    }

    #[test]
    fn fdn_format_and_roll_golden_replay_continuation_and_exact_modifier_arithmetic() {
        let formatted = response(format_expression_request("  2d6 + 1 / 3  "));
        assert_eq!(formatted["ok"], true);
        assert_eq!(formatted["result"]["canonical"], "2d6+1/3");

        // This is the independent Phase 1 seed-00..1f d6 vector. FDN uses the
        // same core sampler; parsing, formatting, and trace conversion do not
        // consume random state.
        let initial = snapshot(raw_seed(), "0", "0");
        let first = response(roll_expression_request(initial.clone(), "4d6"));
        assert_eq!(first["ok"], true);
        assert_eq!(
            first["result"]["value"],
            json!({"numerator":"12","denominator":"1"})
        );
        assert_eq!(first["result"]["snapshot"]["word_position"], "8");
        assert_eq!(first["result"]["budget_usage"]["logical_draws"], "4");
        assert_eq!(first["result"]["trace"]["schema_version"], "1");
        assert_eq!(first["result"]["trace"]["fdn_version"], "1");
        assert_eq!(first["result"]["trace"]["final_value"]["numerator"], "12");
        assert!(!trace_has_number(&first["result"]["trace"]));
        assert_eq!(
            response(roll_expression_request(initial, "4d6"))["result"],
            first["result"]
        );
        let continued = response(roll_expression_request(
            first["result"]["snapshot"].clone(),
            "2d6",
        ));
        assert_eq!(continued["result"]["value"]["numerator"], "8");
        assert_eq!(continued["result"]["budget_usage"]["logical_draws"], "2");
        assert_eq!(continued["result"]["snapshot"]["word_position"], "12");

        // Hand calculation: seed-vector initial values [3,2,2,5], then the
        // two rerolls [2,6]. kh3 retains 3, 6, 5 (sum 14); +1/3 is 43/3.
        let modified = response(roll_expression_request(
            snapshot(raw_seed(), "0", "0"),
            "4d6ro2kh3+1/3",
        ));
        assert_eq!(modified["ok"], true);
        assert_eq!(
            modified["result"]["value"],
            json!({"numerator":"43","denominator":"3"})
        );
        assert_eq!(modified["result"]["budget_usage"]["logical_draws"], "6");
        assert_eq!(modified["result"]["snapshot"]["word_position"], "12");
        assert_eq!(
            modified["result"]["trace"]["final_value"]["numerator"],
            "43"
        );
    }

    #[test]
    fn fdn_ast_abi_round_trips_native_schema_and_reuses_the_shared_evaluator() {
        let parsed = response(parse_expression_ast_request("4d6+1/3"));
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["abi_version"], ABI_VERSION);
        let ast_json = parsed["result"]["ast_json"].as_str().unwrap();
        let native: Value = serde_json::from_str(ast_json).unwrap();
        assert_eq!(native["schema_version"], 1);
        assert_eq!(native["fdn_version"], 1);
        assert!(native["entries"].is_array());

        let validated = response(validate_expression_ast_request(ast_json));
        assert_eq!(validated["ok"], true);
        assert_eq!(validated["result"], json!({}));

        let initial = snapshot(raw_seed(), "0", "0");
        let text_result = response(roll_expression_request(initial.clone(), "4d6+1/3"));
        let ast_result = response(roll_expression_ast_request(initial, ast_json));
        assert_eq!(ast_result["ok"], true);
        assert_eq!(ast_result["result"], text_result["result"]);

        let text_continuation = response(roll_expression_request(
            text_result["result"]["snapshot"].clone(),
            "2d6",
        ));
        let ast_continuation = response(roll_expression_ast_request(
            ast_result["result"]["snapshot"].clone(),
            response(parse_expression_ast_request("2d6"))["result"]["ast_json"]
                .as_str()
                .unwrap(),
        ));
        assert_eq!(ast_continuation["result"], text_continuation["result"]);
    }

    #[test]
    fn fdn_ast_abi_preserves_full_u64_and_enforces_strict_bounded_inputs() {
        let parsed = response(parse_expression_ast_request("d18446744073709551615"));
        assert_eq!(parsed["ok"], true);
        let ast_json = parsed["result"]["ast_json"].as_str().unwrap();
        assert!(ast_json.contains("\"sides\":18446744073709551615"));
        assert_eq!(
            response(validate_expression_ast_request(ast_json))["ok"],
            true
        );

        let invalid_ast = response(validate_expression_ast_request("{}"));
        assert_eq!(invalid_ast["ok"], false);
        assert_eq!(invalid_ast["error"]["code"], "invalid_expression");

        let duplicate = response_raw(
            br#"{"abi_version":1,"op":"validate_expression_ast","ast_json":"{}","ast_json":"{}"}"#,
        );
        assert_eq!(duplicate["error"]["code"], "invalid_request");
        let unknown = response(json!({
            "abi_version": 1,
            "op": "parse_expression",
            "source": "1",
            "extra": true,
        }));
        assert_eq!(unknown["error"]["code"], "invalid_request");

        let small_ast = response(parse_expression_ast_request("1"))["result"]["ast_json"]
            .as_str()
            .unwrap()
            .to_owned();
        let padding = " ".repeat(super::expression_ast::MAX_AST_JSON_BYTES - small_ast.len());
        let at_limit = format!("{small_ast}{padding}");
        assert_eq!(
            response(validate_expression_ast_request(&at_limit))["ok"],
            true
        );

        let over_limit = format!("{small_ast}{}", "é".repeat(16_384));
        let too_large = response(validate_expression_ast_request(&over_limit));
        assert_eq!(too_large["error"]["code"], "resource_limit_exceeded");

        let too_large_source = "1+".repeat(511) + "1";
        let too_large_ast = response(parse_expression_ast_request(&too_large_source));
        assert_eq!(too_large_ast["ok"], false);
        assert_eq!(too_large_ast["error"]["code"], "resource_limit_exceeded");
    }

    #[test]
    fn expression_description_projects_native_nodes_children_and_nullable_measurements() {
        let source = "min(3, clamp(2, 1, 4))";
        let parsed = response(parse_expression_ast_request(source));
        assert_eq!(parsed["ok"], true);
        let ast_json = parsed["result"]["ast_json"].as_str().unwrap();
        let described = response(describe_expression_ast_request(ast_json));
        assert_eq!(described["ok"], true);

        let expression = fdn::parse(source).unwrap();
        let native = fdn::describe(&expression);
        let result = &described["result"];
        assert_eq!(result["fdn_version"], native.version());
        assert_eq!(result["root"], native.root().as_u32());
        let measurements = native.measurements();
        assert_eq!(
            result["measurements"],
            json!({
                "structural_nodes": measurements.structural_nodes().to_string(),
                "scalar_depth": measurements.scalar_depth().to_string(),
                "minimum_logical_draws": measurements.minimum_logical_draws().to_string(),
                "minimum_raw_rng_calls": measurements.minimum_raw_rng_calls().to_string(),
                "maximum_logical_draws": measurements.maximum_logical_draws().map(|value| value.to_string()),
            })
        );

        let output_nodes = result["nodes"].as_array().unwrap();
        let native_nodes = native.nodes().collect::<Vec<_>>();
        assert_eq!(output_nodes.len(), native_nodes.len());
        for (output, described_node) in output_nodes.iter().zip(native_nodes) {
            assert_eq!(output["id"], described_node.id().as_u32());
            assert_eq!(
                output["kind"],
                match described_node.node() {
                    fdn::ScalarNode::Integer(_) => "integer",
                    fdn::ScalarNode::DicePool(_) => "dice_pool",
                    fdn::ScalarNode::Unary { .. } => "unary",
                    fdn::ScalarNode::Binary { .. } => "binary",
                    fdn::ScalarNode::FunctionCall { .. } => "function_call",
                }
            );
            let output_children = output["children"].as_array().unwrap();
            let native_children = described_node.children().collect::<Vec<_>>();
            assert_eq!(output_children.len(), native_children.len());
            for (output_child, native_child) in output_children.iter().zip(native_children) {
                let (role, argument_index) = match native_child.role() {
                    fdn::ChildRole::UnaryOperand => ("unary_operand", None),
                    fdn::ChildRole::BinaryLeft => ("binary_left", None),
                    fdn::ChildRole::BinaryRight => ("binary_right", None),
                    fdn::ChildRole::FunctionArgument(index) => ("function_argument", Some(index)),
                };
                assert_eq!(output_child["node"], native_child.node().as_u32());
                assert_eq!(output_child["role"], role);
                assert_eq!(output_child["argument_index"], json!(argument_index));
            }
        }
        let root = &result["nodes"][native.root().as_u32() as usize];
        assert_eq!(root["kind"], "function_call");
        assert_eq!(root["children"][0]["argument_index"], 0);
        assert_eq!(root["children"][0]["node"], 0);
        assert_eq!(root["children"][1]["argument_index"], 1);
        assert_eq!(root["children"][1]["node"], 4);
        let nested = &result["nodes"][4];
        assert_eq!(nested["children"][0]["node"], 1);
        assert_eq!(nested["children"][1]["node"], 2);
        assert_eq!(nested["children"][2]["node"], 3);

        let binary_ast = response(parse_expression_ast_request("10-3"));
        let binary = response(describe_expression_ast_request(
            binary_ast["result"]["ast_json"].as_str().unwrap(),
        ));
        assert_eq!(binary["ok"], true);
        assert_eq!(binary["result"]["nodes"][2]["kind"], "binary");
        assert_eq!(
            binary["result"]["nodes"][2]["children"][0]["role"],
            "binary_left"
        );
        assert_eq!(binary["result"]["nodes"][2]["children"][0]["node"], 0);
        assert_eq!(
            binary["result"]["nodes"][2]["children"][0]["argument_index"],
            Value::Null
        );
        assert_eq!(
            binary["result"]["nodes"][2]["children"][1]["role"],
            "binary_right"
        );
        assert_eq!(binary["result"]["nodes"][2]["children"][1]["node"], 1);
        assert_eq!(
            binary["result"]["nodes"][2]["children"][1]["argument_index"],
            Value::Null
        );

        let unbounded_source = "1d6!";
        let unbounded_ast = response(parse_expression_ast_request(unbounded_source));
        let unbounded = response(describe_expression_ast_request(
            unbounded_ast["result"]["ast_json"].as_str().unwrap(),
        ));
        let unbounded_expression = fdn::parse(unbounded_source).unwrap();
        assert_eq!(
            fdn::describe(&unbounded_expression)
                .measurements()
                .maximum_logical_draws(),
            None
        );
        assert_eq!(
            unbounded["result"]["measurements"]["maximum_logical_draws"],
            Value::Null
        );
    }

    #[test]
    fn expression_description_includes_typed_data_and_ordered_native_details() {
        fn describe_source(source: &str) -> Value {
            let parsed = response(parse_expression_ast_request(source));
            assert_eq!(parsed["ok"], true);
            let ast_json = parsed["result"]["ast_json"].as_str().unwrap();
            response(describe_expression_ast_request(ast_json))
        }

        let one = describe_source("1");
        let two = describe_source("2");
        assert_eq!(
            one["result"]["nodes"][0]["data"],
            json!({"integer": {"value": "1"}})
        );
        assert_eq!(
            two["result"]["nodes"][0]["data"],
            json!({"integer": {"value": "2"}})
        );
        assert_eq!(one["result"]["nodes"][0]["details"], json!([]));

        let unary = describe_source("-(1)");
        let unary_root = &unary["result"]["nodes"][1];
        assert_eq!(unary_root["kind"], "unary");
        assert_eq!(
            unary_root["data"],
            json!({"unary": {"operator": "minus", "operand": "0"}})
        );
        let binary = describe_source("10-3");
        assert_eq!(
            binary["result"]["nodes"][2]["data"],
            json!({"binary": {"operator": "subtract", "left": "0", "right": "1"}})
        );

        let functions = describe_source("min(3, clamp(2, 1, 4))");
        assert_eq!(
            functions["result"]["nodes"][4]["data"],
            json!({"function_call": {"function": "clamp"}})
        );
        assert_eq!(
            functions["result"]["nodes"][5]["data"],
            json!({"function_call": {"function": "min"}})
        );
        assert_eq!(
            functions["result"]["nodes"][5]["details"],
            json!([
                {"argument": {"owner": "5", "position": "0", "child": "0"}},
                {"argument": {"owner": "5", "position": "1", "child": "4"}},
            ])
        );

        let pool = describe_source("2d[3,3,-1]ro=3ro=3kh1kh1");
        let pool_node = &pool["result"]["nodes"][0];
        assert_eq!(
            pool_node["data"],
            json!({"dice_pool": {"count": "2", "faces": "custom"}})
        );
        let details = pool_node["details"].as_array().unwrap();
        assert_eq!(details.len(), 7);
        assert_eq!(details[0]["custom_face"]["position"], "0");
        assert_eq!(details[0]["custom_face"]["value"], "3");
        assert_eq!(details[1]["custom_face"]["position"], "1");
        assert_eq!(details[1]["custom_face"]["value"], "3");
        assert_eq!(details[2]["custom_face"]["position"], "2");
        assert_eq!(details[2]["custom_face"]["value"], "-1");
        assert_eq!(
            details[3]["modifier"]["modifier"],
            json!({"reroll": {
                "mode": "once",
                "condition": {"comparison": "equal", "value": "3"},
            }})
        );
        assert_eq!(
            details[4]["modifier"]["modifier"],
            json!({"reroll": {
                "mode": "once",
                "condition": {"comparison": "equal", "value": "3"},
            }})
        );
        assert_eq!(
            details[5]["modifier"]["modifier"],
            json!({"keep_highest": {"count": "1"}})
        );
        assert_eq!(
            details[6]["modifier"]["modifier"],
            json!({"keep_highest": {"count": "1"}})
        );
        for (detail, position) in details[3..].iter().zip(["0", "1", "2", "3"]) {
            assert_eq!(detail["modifier"]["position"], position);
        }

        let maximum_sides = describe_source("1d18446744073709551615");
        assert_eq!(
            maximum_sides["result"]["nodes"][0]["data"],
            json!({"dice_pool": {
                "count": "1",
                "faces": {"standard": {"sides": "18446744073709551615"}},
            }})
        );
    }

    #[test]
    fn expression_vocabulary_matches_native_metadata_and_uses_stable_enum_names() {
        fn category_name(category: fdn::VocabularyCategory) -> &'static str {
            match category {
                fdn::VocabularyCategory::Literal => "literal",
                fdn::VocabularyCategory::DicePool => "dice_pool",
                fdn::VocabularyCategory::FaceDefinition => "face_definition",
                fdn::VocabularyCategory::Selection => "selection",
                fdn::VocabularyCategory::Reroll => "reroll",
                fdn::VocabularyCategory::Explosion => "explosion",
                fdn::VocabularyCategory::FaceBound => "face_bound",
                fdn::VocabularyCategory::Counting => "counting",
                fdn::VocabularyCategory::Comparison => "comparison",
                fdn::VocabularyCategory::CountShorthand => "count_shorthand",
                fdn::VocabularyCategory::Arithmetic => "arithmetic",
                fdn::VocabularyCategory::Function => "function",
                fdn::VocabularyCategory::Delimiter => "delimiter",
                fdn::VocabularyCategory::Whitespace => "whitespace",
            }
        }
        fn operand_name(operand: fdn::OperandType) -> &'static str {
            match operand {
                fdn::OperandType::UnsignedInteger => "unsigned_integer",
                fdn::OperandType::SignedInteger => "signed_integer",
                fdn::OperandType::Condition => "condition",
                fdn::OperandType::NumericExpression => "numeric_expression",
                fdn::OperandType::FaceDefinition => "face_definition",
                fdn::OperandType::FaceList => "face_list",
            }
        }
        fn cardinality_name(cardinality: fdn::OperandCardinality) -> &'static str {
            match cardinality {
                fdn::OperandCardinality::Required => "required",
                fdn::OperandCardinality::Optional => "optional",
                fdn::OperandCardinality::OneOrMore => "one_or_more",
                fdn::OperandCardinality::ZeroOrMore => "zero_or_more",
            }
        }

        let output = response(expression_vocabulary_request());
        assert_eq!(output["ok"], true);
        let native = fdn::vocabulary();
        assert_eq!(output["result"]["fdn_version"], native.version());
        let entries = output["result"]["entries"].as_array().unwrap();
        assert_eq!(entries.len(), native.entries().len());
        for (output, native) in entries.iter().zip(native.iter()) {
            assert_eq!(output.as_object().unwrap().len(), 10);
            assert_eq!(output["token"], native.token());
            assert_eq!(output["category"], category_name(native.category()));
            assert_eq!(
                output["operands"],
                json!(
                    native
                        .operands()
                        .iter()
                        .copied()
                        .map(operand_name)
                        .collect::<Vec<_>>()
                )
            );
            assert_eq!(
                output["operand_cardinalities"],
                json!(
                    native
                        .operand_cardinalities()
                        .iter()
                        .copied()
                        .map(cardinality_name)
                        .collect::<Vec<_>>()
                )
            );
            assert_eq!(output["min_arity"], native.min_arity());
            assert_eq!(output["max_arity"], json!(native.max_arity()));
            assert_eq!(output["precedence"], json!(native.precedence()));
            assert_eq!(output["aliases"], json!(native.aliases()));
            assert_eq!(output["contextual"], native.is_contextual());
            assert_eq!(output["description"], native.description());
        }
        let custom_face_list = entries.iter().find(|entry| entry["token"] == "[").unwrap();
        assert_eq!(
            custom_face_list["operand_cardinalities"],
            json!(["one_or_more"])
        );
        assert_eq!(custom_face_list["min_arity"], 1);
        assert_eq!(custom_face_list["max_arity"], Value::Null);
        let unsigned_literal = entries
            .iter()
            .find(|entry| entry["token"] == "uint")
            .unwrap();
        assert_eq!(unsigned_literal["precedence"], Value::Null);
    }

    #[test]
    fn expression_metadata_requests_are_strict_versioned_and_bounded() {
        let invalid_ast = response(describe_expression_ast_request("{}"));
        assert_eq!(invalid_ast["ok"], false);
        assert_eq!(invalid_ast["error"]["code"], "invalid_expression");

        let mut wrong_version = expression_vocabulary_request();
        wrong_version["abi_version"] = json!(2);
        assert_eq!(
            response(wrong_version)["error"]["code"],
            "unsupported_version"
        );

        let mut unknown_vocabulary_field = expression_vocabulary_request();
        unknown_vocabulary_field["extra"] = json!(true);
        assert_eq!(
            response(unknown_vocabulary_field)["error"]["code"],
            "invalid_request"
        );
        assert_eq!(
            response(json!({"op":"expression_vocabulary"}))["error"]["code"],
            "invalid_request"
        );

        let duplicate = response_raw(
            br#"{"abi_version":1,"op":"describe_expression_ast","ast_json":"{}","ast_json":"{}"}"#,
        );
        assert_eq!(duplicate["error"]["code"], "invalid_request");
        let unknown = response(json!({
            "abi_version": 1,
            "op": "describe_expression_ast",
            "ast_json": "{}",
            "extra": true,
        }));
        assert_eq!(unknown["error"]["code"], "invalid_request");

        let parsed = response(parse_expression_ast_request("1"));
        let ast_json = parsed["result"]["ast_json"].as_str().unwrap();
        let oversized = format!(
            "{ast_json}{}",
            " ".repeat(super::expression_ast::MAX_AST_JSON_BYTES - ast_json.len() + 1)
        );
        assert_eq!(
            response(describe_expression_ast_request(&oversized))["error"]["code"],
            "resource_limit_exceeded"
        );
    }

    #[test]
    fn fdn_wide_trace_integer_conversion_parse_spans_and_strict_failures() {
        let wide = response(roll_expression_request(
            snapshot(raw_seed(), "0", "0"),
            "d18446744073709551615",
        ));
        assert_eq!(wide["ok"], true);
        assert!(!trace_has_number(&wide["result"]["trace"]));
        let samples = wide["result"]["trace"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|entry| entry.get("sample"))
            .collect::<Vec<_>>();
        assert_eq!(samples.len(), 1);
        let sampled = samples[0]["sampled_value"].as_str().unwrap();
        assert!(sampled.parse::<u64>().unwrap() > (1_u64 << 53));
        assert_eq!(wide["result"]["value"]["numerator"], sampled);

        let parse = response(format_expression_request("1 + 💩"));
        assert_eq!(parse["ok"], false);
        assert_eq!(parse["error"]["code"], "invalid_expression");
        assert_eq!(parse["error"]["span"]["start_byte"], 4);
        assert_eq!(parse["error"]["span"]["end_byte"], 8);
        assert!(!parse["error"]["message"].as_str().unwrap().contains('💩'));

        let duplicate = response_raw(
            br#"{"abi_version":1,"op":"format_expression","source":"1","source":"2"}"#,
        );
        assert_eq!(duplicate["ok"], false);
        assert_eq!(duplicate["error"]["code"], "invalid_request");
        let duplicate_snapshot = response_raw(
            br#"{"abi_version":1,"op":"roll_expression","snapshot":{"schema_version":1,"rng_version":1,"rng_version":1,"sampling_version":1,"seed":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31],"stream":"0","word_position":"0"},"source":"d6"}"#,
        );
        assert_eq!(duplicate_snapshot["ok"], false);
        assert_eq!(duplicate_snapshot["error"]["code"], "invalid_snapshot");

        let initial = snapshot(raw_seed(), "0", "0");
        let too_many_draws = response(roll_expression_request(initial.clone(), "257d6"));
        assert_eq!(too_many_draws["ok"], false);
        assert_eq!(too_many_draws["error"]["code"], "resource_limit_exceeded");
        assert!(too_many_draws.get("result").is_none());
        let replay = response(roll_expression_request(initial, "4d6"));
        assert_eq!(replay["result"]["value"]["numerator"], "12");
    }

    #[test]
    fn fdn_response_byte_cap_is_structured_and_never_returns_next_snapshot() {
        fn balanced_sum(terms: u32) -> String {
            if terms == 1 {
                "1".to_owned()
            } else {
                let left = terms / 2;
                format!("({}+{})", balanced_sum(left), balanced_sum(terms - left))
            }
        }
        let source = balanced_sum(512);
        let request = serde_json::to_vec(&roll_expression_request(
            snapshot(raw_seed(), "0", "0"),
            &source,
        ))
        .unwrap();
        let mut buffers = Buffers::new();
        buffers.input[..request.len()].copy_from_slice(&request);
        buffers.execute(u32::try_from(request.len()).unwrap());
        let response: Value =
            serde_json::from_slice(&buffers.output[..buffers.output_len]).unwrap();
        assert_eq!(response["ok"], false);
        assert_eq!(response["error"]["code"], "resource_limit_exceeded");
        assert!(response.get("result").is_none());
        assert!(
            response["error"]["message"]
                .as_str()
                .unwrap()
                .contains("response-byte"),
            "response: {response}"
        );
    }
}
