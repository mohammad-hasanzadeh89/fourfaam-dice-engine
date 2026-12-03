//! Strict ABI v1 transport for checked exact rational calculations.

use fourfaam_dice_engine::exact::{ExactError, ExactRational};
use serde::Deserialize;
use serde_json::value::RawValue;

use super::{
    ABI_VERSION, RationalResult, Response, canonical_signed_decimal, canonical_unsigned_decimal,
    check_abi_version, decode_request,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CalculateExactRequest<'a> {
    abi_version: u32,
    op: String,
    #[serde(borrow)]
    calculation: &'a RawValue,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Calculation {
    Add(BinaryOperands),
    Subtract(BinaryOperands),
    Multiply(BinaryOperands),
    Divide(BinaryOperands),
    Remainder(BinaryOperands),
    Negate(UnaryOperand),
    Absolute(UnaryOperand),
    Scale(ScaleOperands),
    ScalePercent(PercentOperands),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BinaryOperands {
    left: RationalInput,
    right: RationalInput,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UnaryOperand {
    value: RationalInput,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScaleOperands {
    value: RationalInput,
    multiplier: RationalInput,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PercentOperands {
    value: RationalInput,
    percentage: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RationalInput {
    numerator: String,
    denominator: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CalculationError {
    InvalidRational,
    DivisionByZero,
    ArithmeticOverflow,
}

pub(super) fn execute(input: &[u8]) -> Response {
    let request: CalculateExactRequest<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "calculate_exact" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }

    let calculation: Calculation = match serde_json::from_str(request.calculation.get()) {
        Ok(calculation) => calculation,
        Err(_) => {
            return Response::failure(
                "invalid_request",
                "calculation must be a strict one-key exact operation",
            );
        }
    };
    let value = match calculate(calculation) {
        Ok(value) => value,
        Err(CalculationError::InvalidRational) => {
            return Response::failure(
                "invalid_rational",
                "rational components must be canonical, reduced decimal strings within range",
            );
        }
        Err(CalculationError::DivisionByZero) => {
            return Response::failure("division_by_zero", "exact arithmetic divided by zero");
        }
        Err(CalculationError::ArithmeticOverflow) => {
            return Response::failure(
                "arithmetic_overflow",
                "exact arithmetic exceeded a checked representational boundary",
            );
        }
    };

    Response::ExactSuccess(super::ExactSuccessResponse {
        abi_version: ABI_VERSION,
        ok: true,
        result: RationalResult {
            numerator: value.numerator().to_string(),
            denominator: value.denominator().to_string(),
        },
    })
}

fn calculate(calculation: Calculation) -> Result<ExactRational, CalculationError> {
    match calculation {
        Calculation::Add(operands) => {
            let left = parse_rational(operands.left)?;
            let right = parse_rational(operands.right)?;
            checked(left.checked_add(right))
        }
        Calculation::Subtract(operands) => {
            let left = parse_rational(operands.left)?;
            let right = parse_rational(operands.right)?;
            checked(left.checked_sub(right))
        }
        Calculation::Multiply(operands) => {
            let left = parse_rational(operands.left)?;
            let right = parse_rational(operands.right)?;
            checked(left.checked_mul(right))
        }
        Calculation::Divide(operands) => {
            let left = parse_rational(operands.left)?;
            let right = parse_rational(operands.right)?;
            checked(left.checked_div(right))
        }
        Calculation::Remainder(operands) => {
            let left = parse_rational(operands.left)?;
            let right = parse_rational(operands.right)?;
            checked(left.checked_rem(right))
        }
        Calculation::Negate(operand) => checked(parse_rational(operand.value)?.checked_neg()),
        Calculation::Absolute(operand) => checked(parse_rational(operand.value)?.checked_abs()),
        Calculation::Scale(operands) => {
            let value = parse_rational(operands.value)?;
            let multiplier = parse_rational(operands.multiplier)?;
            checked(value.checked_scale(multiplier))
        }
        Calculation::ScalePercent(operands) => {
            let value = parse_rational(operands.value)?;
            if !canonical_signed_decimal(&operands.percentage) {
                return Err(CalculationError::InvalidRational);
            }
            let percentage = operands
                .percentage
                .parse::<i128>()
                .map_err(|_| CalculationError::InvalidRational)?;
            checked(value.checked_scale_percent(percentage))
        }
    }
}

fn parse_rational(value: RationalInput) -> Result<ExactRational, CalculationError> {
    if !canonical_signed_decimal(&value.numerator)
        || !canonical_unsigned_decimal(&value.denominator)
    {
        return Err(CalculationError::InvalidRational);
    }
    let numerator = value
        .numerator
        .parse::<i128>()
        .map_err(|_| CalculationError::InvalidRational)?;
    let denominator = value
        .denominator
        .parse::<u128>()
        .map_err(|_| CalculationError::InvalidRational)?;
    let rational = ExactRational::from_parts(numerator, denominator)
        .map_err(|_| CalculationError::InvalidRational)?;
    if rational.numerator() != numerator || rational.denominator() != denominator {
        return Err(CalculationError::InvalidRational);
    }
    Ok(rational)
}

fn checked(value: Result<ExactRational, ExactError>) -> Result<ExactRational, CalculationError> {
    value.map_err(|error| match error {
        ExactError::DivisionByZero => CalculationError::DivisionByZero,
        ExactError::Overflow { .. } => CalculationError::ArithmeticOverflow,
        ExactError::ReversedBounds => CalculationError::ArithmeticOverflow,
    })
}
