//! Strict ABI v1 transport for the first exact probability operation.
//!
//! This is intentionally a Rust-only boundary: it decodes original request
//! bytes, delegates analysis to the canonical native probability API, and
//! serializes borrowed PMF rows directly into the fixed ABI writer.

use fourfaam_dice_engine::probability::{
    BigInt, ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError, ProbabilityLimits,
    ProbabilityUsage, standard_dice,
};
use serde::de::Visitor;
use serde::ser::{SerializeSeq, SerializeStruct};
use serde::{Deserialize, Serialize, Serializer};

use super::{ABI_VERSION, ErrorBody, OptionalRawValue, Response};

mod expression;
mod fourfaam6;
mod profile;
mod universal;

pub(super) use expression::{ExplodingDieSuccessResponse, FiniteExpressionSuccessResponse};
pub(super) use fourfaam6::FourFaam6StatisticsSuccessResponse;
pub(super) use profile::FiniteProfileSuccessResponse;
pub(super) use universal::ProbabilitySuccessResponse as UniversalProbabilitySuccessResponse;

const PROBABILITY_VERSION: u32 = 1;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StandardDiceRequest {
    abi_version: u32,
    op: String,
    probability_version: u32,
    count: String,
    sides: String,
    #[serde(default)]
    limits: OptionalRawValue,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsRequest {
    #[serde(default)]
    max_distribution_entries: OptionalDecimalString,
    #[serde(default)]
    max_intermediate_states: OptionalDecimalString,
    #[serde(default)]
    max_elementary_operations: OptionalDecimalString,
    #[serde(default)]
    max_numerator_denominator_bits: OptionalDecimalString,
    #[serde(default)]
    max_estimated_memory_bytes: OptionalDecimalString,
}

#[derive(Debug, Default)]
enum OptionalDecimalString {
    #[default]
    Missing,
    Value(String),
}

impl<'de> Deserialize<'de> for OptionalDecimalString {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct DecimalStringVisitor;

        impl<'de> Visitor<'de> for DecimalStringVisitor {
            type Value = OptionalDecimalString;

            fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                formatter.write_str("a canonical unsigned decimal string")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(OptionalDecimalString::Value(value.to_owned()))
            }

            fn visit_string<E>(self, value: String) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(OptionalDecimalString::Value(value))
            }
        }

        deserializer.deserialize_string(DecimalStringVisitor)
    }
}

/// The complete probability success envelope. The PMF remains owned here and
/// its rows are traversed only while the ABI fixed writer serializes the
/// response; no vector of row strings is built first.
#[derive(Serialize)]
pub(super) struct ProbabilitySuccessResponse {
    abi_version: u32,
    ok: bool,
    result: ProbabilityResult,
}

struct ProbabilityResult {
    pmf: FinitePmf<u128>,
    usage: ProbabilityUsageResult,
}

impl Serialize for ProbabilityResult {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut result = serializer.serialize_struct("ProbabilityResult", 4)?;
        result.serialize_field("probability_version", &PROBABILITY_VERSION)?;
        result.serialize_field("rows", &Rows(&self.pmf))?;
        result.serialize_field("failure_mass", &Fraction(self.pmf.failure_mass()))?;
        result.serialize_field("usage", &self.usage)?;
        result.end()
    }
}

struct Rows<'a>(&'a FinitePmf<u128>);

impl Serialize for Rows<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut rows = serializer.serialize_seq(Some(self.0.rows().len()))?;
        for (outcome, mass) in self.0.rows() {
            rows.serialize_element(&ProbabilityRow { outcome, mass })?;
        }
        rows.end()
    }
}

struct ProbabilityRow<'a> {
    outcome: &'a u128,
    mass: &'a ExactProbability,
}

impl Serialize for ProbabilityRow<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut row = serializer.serialize_struct("ProbabilityRow", 2)?;
        row.serialize_field("outcome", &DecimalU128(*self.outcome))?;
        row.serialize_field("mass", &Fraction(self.mass))?;
        row.end()
    }
}

struct Fraction<'a>(&'a ExactProbability);

impl Serialize for Fraction<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut fraction = serializer.serialize_struct("ProbabilityFraction", 2)?;
        fraction.serialize_field("numerator", &DecimalBigInt(self.0.numer()))?;
        fraction.serialize_field("denominator", &DecimalBigInt(self.0.denom()))?;
        fraction.end()
    }
}

struct DecimalU128(u128);

impl Serialize for DecimalU128 {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0.to_string())
    }
}

struct DecimalBigInt<'a>(&'a BigInt);

impl Serialize for DecimalBigInt<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0.to_str_radix(10))
    }
}

#[derive(Serialize)]
struct ProbabilityUsageResult {
    peak_distribution_entries: String,
    peak_intermediate_states: String,
    elementary_operations: String,
    peak_estimated_memory_bytes: String,
}

impl From<ProbabilityUsage> for ProbabilityUsageResult {
    fn from(usage: ProbabilityUsage) -> Self {
        Self {
            peak_distribution_entries: usage.peak_distribution_entries.to_string(),
            peak_intermediate_states: usage.peak_intermediate_states.to_string(),
            elementary_operations: usage.elementary_operations.to_string(),
            peak_estimated_memory_bytes: usage.peak_estimated_memory_bytes.to_string(),
        }
    }
}

pub(super) fn execute_universal(input: &[u8], operation: &str) -> Response {
    universal::execute(input, operation)
}

pub(super) fn execute_finite_expression(input: &[u8]) -> Response {
    expression::execute_finite_expression(input)
}

pub(super) fn execute_exploding_die(input: &[u8]) -> Response {
    expression::execute_exploding_die(input)
}

pub(super) fn execute_finite_profile(input: &[u8]) -> Response {
    profile::execute(input)
}

pub(super) fn execute_fourfaam6_statistics(input: &[u8]) -> Response {
    fourfaam6::execute(input)
}

pub(super) fn execute(input: &[u8]) -> Response {
    if !has_json_object_root(input) {
        return Response::failure(
            "invalid_request",
            "probability request must be a strict JSON object",
        );
    }
    let request: StandardDiceRequest = match serde_json::from_slice(input) {
        Ok(request) => request,
        Err(_) => {
            return Response::failure(
                "invalid_request",
                "request does not match the strict probability_standard_dice schema",
            );
        }
    };
    if request.op != "probability_standard_dice" {
        return Response::failure(
            "invalid_request",
            "op does not match the probability schema",
        );
    }
    if let Err(error) = super::check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    if request.probability_version != PROBABILITY_VERSION {
        return Response::failure(
            "unsupported_probability_version",
            "probability request version is unsupported",
        );
    }

    let Some(count) = super::parse_u64_decimal(&request.count) else {
        return Response::failure(
            "invalid_probability_input",
            "count must be a canonical unsigned u64 decimal string",
        );
    };
    let Some(sides) = super::parse_u64_decimal(&request.sides) else {
        return Response::failure(
            "invalid_probability_input",
            "sides must be a canonical unsigned u64 decimal string",
        );
    };
    let limits = match decode_limits(request.limits) {
        Ok(limits) => limits,
        Err(error) => return Response::failure_body(error),
    };

    match standard_dice(count, sides, limits, ProbabilityControl::default()) {
        Ok(pmf) => {
            let usage = pmf.usage().into();
            Response::ProbabilitySuccess(ProbabilitySuccessResponse {
                abi_version: ABI_VERSION,
                ok: true,
                result: ProbabilityResult { pmf, usage },
            })
        }
        Err(error) => probability_error(error),
    }
}

fn decode_limits(value: OptionalRawValue) -> Result<ProbabilityLimits, ErrorBody> {
    let mut limits = ProbabilityLimits::default();
    let raw = match value {
        OptionalRawValue::Missing => return Ok(limits),
        OptionalRawValue::Null => {
            return Err(invalid_request(
                "limits must be omitted or a strict limits object",
            ));
        }
        OptionalRawValue::Value(raw) => raw,
    };
    if !has_json_object_root(raw.get().as_bytes()) {
        return Err(invalid_request(
            "limits must be omitted or a strict limits object",
        ));
    }
    let requested: LimitsRequest = serde_json::from_str(raw.get())
        .map_err(|_| invalid_request("limits must contain only known canonical decimal fields"))?;

    limits.max_distribution_entries = tighten(
        limits.max_distribution_entries,
        requested.max_distribution_entries,
    )?;
    limits.max_intermediate_states = tighten(
        limits.max_intermediate_states,
        requested.max_intermediate_states,
    )?;
    limits.max_elementary_operations = tighten(
        limits.max_elementary_operations,
        requested.max_elementary_operations,
    )?;
    limits.max_numerator_denominator_bits = tighten(
        limits.max_numerator_denominator_bits,
        requested.max_numerator_denominator_bits,
    )?;
    limits.max_estimated_memory_bytes = tighten(
        limits.max_estimated_memory_bytes,
        requested.max_estimated_memory_bytes,
    )?;
    // ABI H1 has no time limit or clock/callback contract.
    limits.max_elapsed = None;
    Ok(limits)
}

fn tighten(
    native_default: Option<u64>,
    requested: OptionalDecimalString,
) -> Result<Option<u64>, ErrorBody> {
    let OptionalDecimalString::Value(requested) = requested else {
        return Ok(native_default);
    };
    let Some(requested) = super::parse_u64_decimal(&requested) else {
        return Err(ErrorBody {
            code: "invalid_probability_input",
            message: "probability limits must be canonical unsigned u64 decimal strings",
            span: None,
        });
    };
    Ok(Some(
        native_default.map_or(requested, |default| default.min(requested)),
    ))
}

fn has_json_object_root(input: &[u8]) -> bool {
    input
        .iter()
        .copied()
        .find(|byte| !matches!(byte, b' ' | b'\n' | b'\r' | b'\t'))
        == Some(b'{')
}

fn invalid_request(message: &'static str) -> ErrorBody {
    ErrorBody {
        code: "invalid_request",
        message,
        span: None,
    }
}

fn probability_error(error: ProbabilityError) -> Response {
    Response::failure_body(probability_error_body(error))
}

pub(super) fn probability_error_body(error: ProbabilityError) -> ErrorBody {
    let (code, message) = match error {
        ProbabilityError::InvalidInput { .. } => (
            "invalid_probability_input",
            "probability analysis rejected invalid dice or probability input",
        ),
        ProbabilityError::Unsupported { .. } => (
            "unsupported_probability_analysis",
            "the requested exact probability analysis is unsupported",
        ),
        ProbabilityError::BudgetExceeded { .. }
        | ProbabilityError::Cancelled
        | ProbabilityError::TimedOut
        | ProbabilityError::AllocationFailed { .. } => (
            "resource_limit_exceeded",
            "probability analysis exceeded a computation or allocation limit",
        ),
        ProbabilityError::Expression(error) => match error {
            fourfaam_dice_engine::fdn::FdnError::ExpressionLimitExceeded { .. }
            | fourfaam_dice_engine::fdn::FdnError::RepresentationLimit { .. }
            | fourfaam_dice_engine::fdn::FdnError::Core(
                fourfaam_dice_engine::Error::LimitExceeded { .. }
                | fourfaam_dice_engine::Error::AllocationFailed { .. },
            ) => (
                "resource_limit_exceeded",
                "FDN probability input exceeds a validation or representation limit",
            ),
            _ => (
                "invalid_probability_input",
                "FDN probability input is not valid under the default expression limits",
            ),
        },
        ProbabilityError::ArithmeticOverflow { .. }
        | ProbabilityError::AnalysisInvariant { .. }
        | ProbabilityError::Profile(_)
        | ProbabilityError::FourFaam6(_) => (
            "probability_execution_error",
            "exact probability analysis failed during checked execution",
        ),
    };
    ErrorBody {
        code,
        message,
        span: None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        OptionalDecimalString, ProbabilityUsageResult, decode_limits, probability_error, tighten,
    };
    use crate::OptionalRawValue;
    use fourfaam_dice_engine::probability::{
        ProbabilityError, ProbabilityInvalidInput, ProbabilityResource,
    };

    #[test]
    fn optional_limit_decimal_rejects_null_and_non_string_values() {
        for raw in ["null", "1"] {
            assert!(serde_json::from_str::<OptionalDecimalString>(raw).is_err());
        }
        assert!(decode_limits(OptionalRawValue::Missing).is_ok());
    }

    #[test]
    fn native_probability_errors_have_stable_abi_codes() {
        let invalid = probability_error(ProbabilityError::InvalidInput {
            field: "sides",
            reason: ProbabilityInvalidInput::MustBePositive,
        });
        let exhausted = probability_error(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::DistributionEntries,
            limit: 0,
            attempted: 1,
        });
        assert_eq!(error_code(invalid), "invalid_probability_input");
        assert_eq!(error_code(exhausted), "resource_limit_exceeded");
        let unsupported = probability_error(ProbabilityError::Unsupported {
            capability: "test",
            reason: "not available",
        });
        assert_eq!(error_code(unsupported), "unsupported_probability_analysis");
        let execution =
            probability_error(ProbabilityError::ArithmeticOverflow { operation: "test" });
        assert_eq!(error_code(execution), "probability_execution_error");
    }

    fn error_code(response: super::Response) -> &'static str {
        match response {
            super::Response::Failure(response) => response.error.code,
            _ => panic!("expected probability error response"),
        }
    }

    #[test]
    fn supplied_limits_only_tighten_native_defaults_and_allow_zero() {
        let default = fourfaam_dice_engine::probability::ProbabilityLimits::default();
        assert_eq!(
            tighten(
                default.max_distribution_entries,
                super::OptionalDecimalString::Value("0".into())
            )
            .ok()
            .unwrap(),
            Some(0)
        );
        assert_eq!(
            tighten(
                default.max_distribution_entries,
                super::OptionalDecimalString::Value("1000000".into())
            )
            .ok()
            .unwrap(),
            default.max_distribution_entries
        );
        assert_eq!(
            ProbabilityUsageResult::from(
                fourfaam_dice_engine::probability::ProbabilityUsage::default()
            )
            .peak_distribution_entries,
            "0"
        );
        let raw: Box<serde_json::value::RawValue> =
            serde_json::from_str("{\"max_distribution_entries\":\"0\"}").unwrap();
        assert_eq!(
            decode_limits(super::OptionalRawValue::Value(raw))
                .ok()
                .unwrap()
                .max_distribution_entries,
            Some(0)
        );
        assert!(decode_limits(OptionalRawValue::Null).is_err());
        assert_eq!(
            tighten(
                default.max_distribution_entries,
                OptionalDecimalString::Value("01".into())
            )
            .unwrap_err()
            .code,
            "invalid_probability_input"
        );
        assert_eq!(
            tighten(
                default.max_distribution_entries,
                OptionalDecimalString::Value("18446744073709551616".into())
            )
            .unwrap_err()
            .code,
            "invalid_probability_input"
        );
    }
}
