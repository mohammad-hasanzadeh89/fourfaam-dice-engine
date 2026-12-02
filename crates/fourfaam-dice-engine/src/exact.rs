//! Bounded exact rational arithmetic and generic integer rounding.
//!
//! This module depends only on `core`; it is available without `std` or
//! allocation. See `docs/phase-2-exact.md` for the representational and
//! intermediate arithmetic limits.

use core::cmp::Ordering;
use core::fmt;

/// Errors from exact rational arithmetic and rounding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExactError {
    /// A constructor, division, or remainder operation had a zero denominator.
    DivisionByZero,
    /// A representational or checked intermediate bound was exceeded.
    Overflow {
        /// The operation that could not be represented.
        operation: ExactOperation,
        /// Which bounded quantity exceeded its range.
        stage: OverflowStage,
    },
    /// A clamp's lower bound exceeded its upper bound.
    ReversedBounds,
}

/// Exact operation associated with an [`ExactError::Overflow`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExactOperation {
    /// Construction or sign normalization.
    Constructor,
    /// Addition.
    Addition,
    /// Subtraction.
    Subtraction,
    /// Multiplication.
    Multiplication,
    /// Division.
    Division,
    /// Remainder.
    Remainder,
    /// Unary negation.
    Negation,
    /// Absolute value.
    AbsoluteValue,
    /// Floor conversion.
    Floor,
    /// Ceiling conversion.
    Ceiling,
    /// Truncation conversion.
    Truncation,
    /// Configured rounding.
    Rounding,
}

/// Bounded quantity responsible for an exact arithmetic overflow.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverflowStage {
    /// A checked fixed-width intermediate exceeded `u128`.
    Intermediate,
    /// A reduced numerator does not fit the signed `i128` range.
    Numerator,
    /// A reduced positive denominator does not fit `u128`.
    Denominator,
    /// The requested integer result or configured minimum does not fit `i128`.
    IntegerResult,
}

impl fmt::Display for ExactError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DivisionByZero => formatter.write_str("division by zero"),
            Self::Overflow { operation, stage } => {
                write!(formatter, "{operation:?} overflow at {stage:?}")
            }
            Self::ReversedBounds => formatter.write_str("clamp lower bound exceeds upper bound"),
        }
    }
}

/// A canonical exact rational with an `i128` numerator and positive `u128` denominator.
///
/// Every `i128` integer is representable. Zero is always stored as `0/1`, and
/// nonzero values are reduced by their greatest common divisor.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ExactRational {
    numerator: i128,
    denominator: u128,
}

impl ExactRational {
    /// Exact zero.
    pub const ZERO: Self = Self {
        numerator: 0,
        denominator: 1,
    };

    /// Exact one.
    pub const ONE: Self = Self {
        numerator: 1,
        denominator: 1,
    };

    /// Construct and normalize a rational with a signed denominator.
    ///
    /// A zero denominator returns [`ExactError::DivisionByZero`]. The absolute
    /// value of `i128::MIN` is accepted as a positive `u128` denominator. If a
    /// negative denominator would require the unrepresentable positive value
    /// `2^127` as the normalized numerator, this returns a structured overflow.
    pub fn new(numerator: i128, denominator: i128) -> Result<Self, ExactError> {
        if denominator == 0 {
            return Err(ExactError::DivisionByZero);
        }
        let negative = (numerator < 0) ^ (denominator < 0);
        Self::from_magnitude(
            negative,
            numerator.unsigned_abs(),
            denominator.unsigned_abs(),
            ExactOperation::Constructor,
        )
    }

    /// Construct and normalize a rational with a positive unsigned denominator.
    ///
    /// A zero denominator returns [`ExactError::DivisionByZero`].
    pub fn from_parts(numerator: i128, denominator: u128) -> Result<Self, ExactError> {
        Self::from_magnitude(
            numerator < 0,
            numerator.unsigned_abs(),
            denominator,
            ExactOperation::Constructor,
        )
    }

    /// Construct an exact integer.
    #[must_use]
    pub const fn from_integer(value: i128) -> Self {
        Self {
            numerator: value,
            denominator: 1,
        }
    }

    /// Return the canonical signed numerator.
    #[must_use]
    pub const fn numerator(self) -> i128 {
        self.numerator
    }

    /// Return the canonical positive denominator.
    #[must_use]
    pub const fn denominator(self) -> u128 {
        self.denominator
    }

    /// Return whether this value is exactly zero.
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.numerator == 0
    }

    /// Return the checked exact sum.
    pub fn checked_add(self, rhs: Self) -> Result<Self, ExactError> {
        self.add_sub(rhs, false)
    }

    /// Return the checked exact difference.
    pub fn checked_sub(self, rhs: Self) -> Result<Self, ExactError> {
        self.add_sub(rhs, true)
    }

    /// Return the checked exact product, cancelling common factors first.
    pub fn checked_mul(self, rhs: Self) -> Result<Self, ExactError> {
        let operation = ExactOperation::Multiplication;
        if self.is_zero() || rhs.is_zero() {
            return Ok(Self::ZERO);
        }

        let mut left_numerator = self.numerator.unsigned_abs();
        let mut right_numerator = rhs.numerator.unsigned_abs();
        let mut left_denominator = self.denominator;
        let mut right_denominator = rhs.denominator;

        cancel(&mut left_numerator, &mut right_denominator);
        cancel(&mut right_numerator, &mut left_denominator);

        let numerator = left_numerator
            .checked_mul(right_numerator)
            .ok_or_else(|| overflow(operation, OverflowStage::Intermediate))?;
        let negative = (self.numerator < 0) ^ (rhs.numerator < 0);
        Self::from_factors(
            negative,
            numerator,
            [left_denominator, right_denominator, 1],
            operation,
        )
    }

    /// Return the checked exact product, cancelling common factors first.
    ///
    /// This named scaling alias is useful when the right-hand value is an
    /// application-defined multiplier. It preserves the exact rational result;
    /// it never rounds or quantizes.
    pub fn checked_scale(self, multiplier: Self) -> Result<Self, ExactError> {
        self.checked_mul(multiplier)
    }

    /// Scale this exact value by a signed integer percentage.
    ///
    /// `100` leaves the value unchanged, `50` halves it, and negative
    /// percentages reverse its sign. The percentage is reduced as an exact
    /// rational before multiplication, and the result is never rounded.
    pub fn checked_scale_percent(self, percentage: i128) -> Result<Self, ExactError> {
        let multiplier = Self::from_parts(percentage, 100)?;
        self.checked_mul(multiplier)
    }

    /// Return the checked exact quotient, cancelling common factors first.
    pub fn checked_div(self, rhs: Self) -> Result<Self, ExactError> {
        let operation = ExactOperation::Division;
        if rhs.is_zero() {
            return Err(ExactError::DivisionByZero);
        }
        if self.is_zero() {
            return Ok(Self::ZERO);
        }

        let mut left_numerator = self.numerator.unsigned_abs();
        let mut right_numerator = rhs.numerator.unsigned_abs();
        let mut left_denominator = self.denominator;
        let mut right_denominator = rhs.denominator;

        cancel(&mut left_numerator, &mut right_numerator);
        cancel(&mut right_denominator, &mut left_denominator);

        let numerator = left_numerator
            .checked_mul(right_denominator)
            .ok_or_else(|| overflow(operation, OverflowStage::Intermediate))?;
        let negative = (self.numerator < 0) ^ (rhs.numerator < 0);
        Self::from_factors(
            negative,
            numerator,
            [left_denominator, right_numerator, 1],
            operation,
        )
    }

    /// Return `self - trunc(self / rhs) * rhs` exactly.
    ///
    /// The remainder has the sign of `self` or is zero. A zero `rhs` returns
    /// [`ExactError::DivisionByZero`].
    pub fn checked_rem(self, rhs: Self) -> Result<Self, ExactError> {
        let operation = ExactOperation::Remainder;
        if rhs.is_zero() {
            return Err(ExactError::DivisionByZero);
        }
        if self.is_zero() {
            return Ok(Self::ZERO);
        }

        // Scale both operands to their least common denominator. The two
        // resulting integer magnitudes give exactly the truncating remainder.
        let common = gcd(self.denominator, rhs.denominator);
        let left_scale = rhs.denominator / common;
        let right_scale = self.denominator / common;
        let left_integer = self
            .numerator
            .unsigned_abs()
            .checked_mul(left_scale)
            .ok_or_else(|| overflow(operation, OverflowStage::Intermediate))?;
        let right_integer = rhs
            .numerator
            .unsigned_abs()
            .checked_mul(right_scale)
            .ok_or_else(|| overflow(operation, OverflowStage::Intermediate))?;
        let remainder = left_integer % right_integer;
        Self::from_factors(
            self.numerator < 0,
            remainder,
            [left_scale, right_scale, common],
            operation,
        )
    }

    /// Return this value unchanged, implementing unary plus (`+A`).
    #[must_use]
    pub const fn unary_plus(self) -> Self {
        self
    }

    /// Return the checked additive inverse.
    pub fn checked_neg(self) -> Result<Self, ExactError> {
        if self.is_zero() {
            return Ok(Self::ZERO);
        }
        Self::from_magnitude(
            self.numerator >= 0,
            self.numerator.unsigned_abs(),
            self.denominator,
            ExactOperation::Negation,
        )
    }

    /// Return the checked absolute value.
    pub fn checked_abs(self) -> Result<Self, ExactError> {
        if self.numerator >= 0 {
            Ok(self)
        } else {
            Self::from_magnitude(
                false,
                self.numerator.unsigned_abs(),
                self.denominator,
                ExactOperation::AbsoluteValue,
            )
        }
    }

    /// Return the exact mathematical floor as an `i128`.
    pub fn floor(self) -> Result<i128, ExactError> {
        self.integer_part(IntegerRounding::Floor)
    }

    /// Return the exact mathematical ceiling as an `i128`.
    pub fn ceil(self) -> Result<i128, ExactError> {
        self.integer_part(IntegerRounding::Ceiling)
    }

    /// Return the exact truncation toward zero as an `i128`.
    pub fn trunc(self) -> Result<i128, ExactError> {
        self.integer_part(IntegerRounding::Truncation)
    }

    /// Round to an integer using the supplied generic rounding configuration.
    ///
    /// Minimum magnitude is applied after rounding, only to a nonzero input.
    /// Use [`RoundingConfig::default`] for the generic Half Up, magnitude-based
    /// convention with no minimum magnitude.
    pub fn round(self, config: RoundingConfig) -> Result<i128, ExactError> {
        let operation = ExactOperation::Rounding;
        if self.is_zero() {
            return Ok(0);
        }

        let negative = self.numerator < 0;
        let numerator = self.numerator.unsigned_abs();
        let denominator = self.denominator;
        let quotient = numerator / denominator;
        let remainder = numerator % denominator;
        let increment = match config.convention {
            RoundingConvention::Magnitude => {
                magnitude_increment(config.mode, remainder, denominator)
            }
            RoundingConvention::Directional => {
                directional_increment(config.mode, negative, remainder, denominator)
            }
        };
        let mut magnitude = if increment {
            quotient
                .checked_add(1)
                .ok_or_else(|| overflow(operation, OverflowStage::IntegerResult))?
        } else {
            quotient
        };

        if let Some(minimum) = config.minimum_magnitude
            && magnitude < minimum
        {
            magnitude = minimum;
        }
        integer_from_magnitude(negative, magnitude, operation)
    }

    /// Return the checked clamp of this value to the inclusive bounds.
    ///
    /// Reversed bounds are rejected rather than panicking.
    pub fn clamp(self, lower: Self, upper: Self) -> Result<Self, ExactError> {
        if lower > upper {
            return Err(ExactError::ReversedBounds);
        }
        Ok(if self < lower {
            lower
        } else if self > upper {
            upper
        } else {
            self
        })
    }

    fn add_sub(self, rhs: Self, subtract: bool) -> Result<Self, ExactError> {
        let operation = if subtract {
            ExactOperation::Subtraction
        } else {
            ExactOperation::Addition
        };
        if rhs.is_zero() {
            return Ok(self);
        }
        if self.is_zero() {
            return if subtract {
                Self::from_magnitude(
                    rhs.numerator >= 0,
                    rhs.numerator.unsigned_abs(),
                    rhs.denominator,
                    operation,
                )
            } else {
                Ok(rhs)
            };
        }

        let common = gcd(self.denominator, rhs.denominator);
        let left_scale = rhs.denominator / common;
        let right_scale = self.denominator / common;
        let left_magnitude = self
            .numerator
            .unsigned_abs()
            .checked_mul(left_scale)
            .ok_or_else(|| overflow(operation, OverflowStage::Intermediate))?;
        let right_magnitude = rhs
            .numerator
            .unsigned_abs()
            .checked_mul(right_scale)
            .ok_or_else(|| overflow(operation, OverflowStage::Intermediate))?;
        let left_negative = self.numerator < 0;
        let right_negative = (rhs.numerator < 0) ^ subtract;

        let (negative, numerator) = if left_negative == right_negative {
            (
                left_negative,
                left_magnitude
                    .checked_add(right_magnitude)
                    .ok_or_else(|| overflow(operation, OverflowStage::Intermediate))?,
            )
        } else if left_magnitude >= right_magnitude {
            (left_negative, left_magnitude - right_magnitude)
        } else {
            (right_negative, right_magnitude - left_magnitude)
        };

        Self::from_factors(
            negative,
            numerator,
            [left_scale, right_scale, common],
            operation,
        )
    }

    fn integer_part(self, rounding: IntegerRounding) -> Result<i128, ExactError> {
        let operation = match rounding {
            IntegerRounding::Floor => ExactOperation::Floor,
            IntegerRounding::Ceiling => ExactOperation::Ceiling,
            IntegerRounding::Truncation => ExactOperation::Truncation,
        };
        let numerator = self.numerator.unsigned_abs();
        let quotient = numerator / self.denominator;
        let has_remainder = !numerator.is_multiple_of(self.denominator);
        let negative = self.numerator < 0;
        let increment_magnitude = match rounding {
            IntegerRounding::Floor => negative && has_remainder,
            IntegerRounding::Ceiling => !negative && has_remainder,
            IntegerRounding::Truncation => false,
        };
        let magnitude = if increment_magnitude {
            quotient
                .checked_add(1)
                .ok_or_else(|| overflow(operation, OverflowStage::IntegerResult))?
        } else {
            quotient
        };
        integer_from_magnitude(negative, magnitude, operation)
    }

    fn from_magnitude(
        negative: bool,
        numerator: u128,
        denominator: u128,
        operation: ExactOperation,
    ) -> Result<Self, ExactError> {
        Self::from_factors(negative, numerator, [denominator, 1, 1], operation)
    }

    fn from_factors(
        negative: bool,
        mut numerator: u128,
        mut denominator_factors: [u128; 3],
        operation: ExactOperation,
    ) -> Result<Self, ExactError> {
        if denominator_factors.contains(&0) {
            return Err(ExactError::DivisionByZero);
        }
        if numerator == 0 {
            return Ok(Self::ZERO);
        }

        for factor in &mut denominator_factors {
            let common = gcd(numerator, *factor);
            numerator /= common;
            *factor /= common;
        }

        let denominator = denominator_factors
            .into_iter()
            .try_fold(1_u128, |product, factor| {
                product
                    .checked_mul(factor)
                    .ok_or_else(|| overflow(operation, OverflowStage::Denominator))
            })?;
        let numerator = signed_from_magnitude(negative, numerator, operation)?;
        Ok(Self {
            numerator,
            denominator,
        })
    }
}

impl Ord for ExactRational {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.numerator.signum(), other.numerator.signum()) {
            (left, right) if left != right => left.cmp(&right),
            (0, 0) => Ordering::Equal,
            (1, 1) => compare_positive_fractions(
                self.numerator.unsigned_abs(),
                self.denominator,
                other.numerator.unsigned_abs(),
                other.denominator,
            ),
            (-1, -1) => compare_positive_fractions(
                other.numerator.unsigned_abs(),
                other.denominator,
                self.numerator.unsigned_abs(),
                self.denominator,
            ),
            _ => Ordering::Equal,
        }
    }
}

impl PartialOrd for ExactRational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for ExactRational {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.denominator == 1 {
            write!(formatter, "{}", self.numerator)
        } else {
            write!(formatter, "{}/{}", self.numerator, self.denominator)
        }
    }
}

/// Choice of tie and direction behavior for [`ExactRational::round`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum RoundingMode {
    /// Directional floor or magnitude-based truncation.
    Down,
    /// Directional ceiling or magnitude-based rounding away from zero.
    Up,
    /// Nearest integer, resolving exact ties toward the lower integer or toward zero.
    HalfDown,
    /// Nearest integer, resolving exact ties toward the higher integer or away from zero.
    HalfUp,
}

/// Interpret the directional modes in [`RoundingConfig`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum RoundingConvention {
    /// Down/Up are floor/ceiling; half ties choose the lower/higher integer.
    Directional,
    /// Round the magnitude, then restore sign; Down/Up are toward/away from zero.
    Magnitude,
}

/// Reusable generic configuration for exact rational rounding.
///
/// The default is Half Up, magnitude convention, with no minimum magnitude; it
/// is deliberately not the 4Faam6 profile's default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct RoundingConfig {
    /// Rounding mode.
    pub mode: RoundingMode,
    /// Directional or magnitude interpretation.
    pub convention: RoundingConvention,
    /// Optional integer minimum magnitude applied after rounding to nonzero input.
    #[cfg_attr(
        feature = "serde",
        serde(with = "crate::serialization::option_decimal_u128")
    )]
    pub minimum_magnitude: Option<u128>,
}

impl Default for RoundingConfig {
    fn default() -> Self {
        Self {
            mode: RoundingMode::HalfUp,
            convention: RoundingConvention::Magnitude,
            minimum_magnitude: None,
        }
    }
}

/// Explicit standard 4Faam6 effect rounding: Half Up by magnitude, with a
/// minimum magnitude of one for nonzero values. Genuine zero remains zero.
///
/// This is separate from [`RoundingConfig::default`], which deliberately has
/// no minimum magnitude and is the generic FDN rounding default.
pub const FOURFAAM6_ROUNDING_CONFIG: RoundingConfig = RoundingConfig {
    mode: RoundingMode::HalfUp,
    convention: RoundingConvention::Magnitude,
    minimum_magnitude: Some(1),
};

#[derive(Clone, Copy)]
enum IntegerRounding {
    Floor,
    Ceiling,
    Truncation,
}

fn magnitude_increment(mode: RoundingMode, remainder: u128, denominator: u128) -> bool {
    match mode {
        RoundingMode::Down => false,
        RoundingMode::Up => remainder != 0,
        RoundingMode::HalfDown => {
            compare_remainder_to_half(remainder, denominator) == Ordering::Greater
        }
        RoundingMode::HalfUp => compare_remainder_to_half(remainder, denominator) != Ordering::Less,
    }
}

fn directional_increment(
    mode: RoundingMode,
    negative: bool,
    remainder: u128,
    denominator: u128,
) -> bool {
    match mode {
        RoundingMode::Down => negative && remainder != 0,
        RoundingMode::Up => !negative && remainder != 0,
        RoundingMode::HalfDown | RoundingMode::HalfUp => {
            match compare_remainder_to_half(remainder, denominator) {
                Ordering::Less => false,
                Ordering::Greater => true,
                Ordering::Equal => match mode {
                    RoundingMode::HalfDown => negative,
                    RoundingMode::HalfUp => !negative,
                    RoundingMode::Down | RoundingMode::Up => false,
                },
            }
        }
    }
}

/// Compare `remainder/denominator` with one half without doubling either value.
fn compare_remainder_to_half(remainder: u128, denominator: u128) -> Ordering {
    remainder.cmp(&(denominator - remainder))
}

fn compare_positive_fractions(
    mut left_numerator: u128,
    mut left_denominator: u128,
    mut right_numerator: u128,
    mut right_denominator: u128,
) -> Ordering {
    let mut reversed = false;
    loop {
        let left_whole = left_numerator / left_denominator;
        let right_whole = right_numerator / right_denominator;
        let whole_order = left_whole.cmp(&right_whole);
        if whole_order != Ordering::Equal {
            return if reversed {
                whole_order.reverse()
            } else {
                whole_order
            };
        }

        let left_remainder = left_numerator % left_denominator;
        let right_remainder = right_numerator % right_denominator;
        match (left_remainder == 0, right_remainder == 0) {
            (true, true) => return Ordering::Equal,
            (true, false) => {
                return if reversed {
                    Ordering::Greater
                } else {
                    Ordering::Less
                };
            }
            (false, true) => {
                return if reversed {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            (false, false) => {
                left_numerator = left_denominator;
                left_denominator = left_remainder;
                right_numerator = right_denominator;
                right_denominator = right_remainder;
                reversed = !reversed;
            }
        }
    }
}

fn cancel(left: &mut u128, right: &mut u128) {
    let common = gcd(*left, *right);
    *left /= common;
    *right /= common;
}

fn gcd(mut left: u128, mut right: u128) -> u128 {
    while right != 0 {
        let remainder = left % right;
        left = right;
        right = remainder;
    }
    left
}

fn integer_from_magnitude(
    negative: bool,
    magnitude: u128,
    operation: ExactOperation,
) -> Result<i128, ExactError> {
    if negative {
        if magnitude == i128::MIN.unsigned_abs() {
            Ok(i128::MIN)
        } else {
            let positive = i128::try_from(magnitude)
                .map_err(|_| overflow(operation, OverflowStage::IntegerResult))?;
            positive
                .checked_neg()
                .ok_or_else(|| overflow(operation, OverflowStage::IntegerResult))
        }
    } else {
        i128::try_from(magnitude).map_err(|_| overflow(operation, OverflowStage::IntegerResult))
    }
}

fn signed_from_magnitude(
    negative: bool,
    magnitude: u128,
    operation: ExactOperation,
) -> Result<i128, ExactError> {
    if negative {
        if magnitude == i128::MIN.unsigned_abs() {
            Ok(i128::MIN)
        } else {
            let positive = i128::try_from(magnitude)
                .map_err(|_| overflow(operation, OverflowStage::Numerator))?;
            positive
                .checked_neg()
                .ok_or_else(|| overflow(operation, OverflowStage::Numerator))
        }
    } else {
        i128::try_from(magnitude).map_err(|_| overflow(operation, OverflowStage::Numerator))
    }
}

fn overflow(operation: ExactOperation, stage: OverflowStage) -> ExactError {
    ExactError::Overflow { operation, stage }
}

#[cfg(feature = "serde")]
impl serde::Serialize for ExactRational {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        #[derive(serde::Serialize)]
        struct RationalWire {
            #[serde(with = "crate::serialization::decimal_i128")]
            numerator: i128,
            #[serde(with = "crate::serialization::decimal_u128")]
            denominator: u128,
        }

        serde::Serialize::serialize(
            &RationalWire {
                numerator: self.numerator,
                denominator: self.denominator,
            },
            serializer,
        )
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for ExactRational {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct RationalWire {
            #[serde(with = "crate::serialization::decimal_i128")]
            numerator: i128,
            #[serde(with = "crate::serialization::decimal_u128")]
            denominator: u128,
        }

        let wire = <RationalWire as serde::Deserialize>::deserialize(deserializer)?;
        let rational =
            Self::from_parts(wire.numerator, wire.denominator).map_err(serde::de::Error::custom)?;
        if rational.numerator != wire.numerator || rational.denominator != wire.denominator {
            return Err(serde::de::Error::custom(
                "exact rational components are not in canonical reduced form",
            ));
        }
        Ok(rational)
    }
}
