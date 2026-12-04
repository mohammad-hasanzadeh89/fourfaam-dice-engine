//! Exact scalar queries for supported infinite-support dice.
//!
//! This module deliberately exposes analytic queries rather than attempting to
//! publish an infinite probability mass function.

use core::mem::size_of;

use num_bigint::BigInt;
use num_traits::Zero;

#[cfg(feature = "expressions")]
use crate::fdn::{Comparison, Condition, PoolFaces, PoolModifier, ScalarNode};

use super::{
    ExactProbability, ProbabilityControl, ProbabilityError, ProbabilityInvalidInput,
    ProbabilityLimits,
    budget::{ProbabilityTracker, bigint_payload_estimate, rational_storage_estimate},
};

/// One standard die that rerolls its maximum face and adds that value forever.
///
/// This mathematical die has infinite support for every `sides > 1`; the
/// runtime roll budget and finite-die APIs do not truncate its distribution.
/// Queries return exact fractions or a structured error. They never use RNG
/// state, approximation, or a finite support cutoff.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExplodingStandardDie {
    sides: u64,
}

impl ExplodingStandardDie {
    /// Construct a standard exploding die with more than one side.
    pub const fn new(sides: u64) -> Result<Self, ProbabilityError> {
        if sides <= 1 {
            return Err(ProbabilityError::InvalidInput {
                field: "sides",
                reason: ProbabilityInvalidInput::MustBePositive,
            });
        }
        Ok(Self { sides })
    }

    /// Construct this analytic distribution from the one supported FDN shape.
    ///
    /// The complete AST is revalidated under `expression_limits` before its
    /// shape is classified. Only a single standard die with exactly one
    /// unbounded explosion modifier whose trigger is precisely the maximum
    /// physical face is supported. A default trigger (`!`) or an explicit
    /// equivalent comparison is accepted. Other valid FDN shapes return a
    /// structured [`ProbabilityError::Unsupported`].
    ///
    /// This constructor uses only expression-validation limits. Probability
    /// budgets, cancellation, and progress callbacks are owned independently
    /// by each later analytic query. Neither validation nor these mathematical
    /// queries consume RNG state or the runtime draw budget, and no finite PMF
    /// or finite-support claim is made for the resulting infinite distribution.
    #[cfg(feature = "expressions")]
    pub fn from_expression(
        expression: &crate::fdn::Expression,
        expression_limits: crate::fdn::ExpressionLimits,
    ) -> Result<Self, ProbabilityError> {
        expression
            .validate(expression_limits)
            .map_err(ProbabilityError::Expression)?;

        if expression.scalar_node_count() != 1 {
            return Err(unsupported_fdn_explosion());
        }
        let Some(ScalarNode::DicePool(pool)) = expression.node(expression.root()) else {
            return Err(unsupported_fdn_explosion());
        };
        let PoolFaces::Standard { sides } = &pool.faces else {
            return Err(unsupported_fdn_explosion());
        };
        if pool.count != 1 || *sides <= 1 {
            return Err(unsupported_fdn_explosion());
        }
        let [
            PoolModifier::Explode {
                condition,
                max_extra_rolls: None,
            },
        ] = pool.modifiers.as_slice()
        else {
            return Err(unsupported_fdn_explosion());
        };
        if condition
            .as_ref()
            .is_some_and(|condition| !is_maximum_face_condition(*condition, *sides))
        {
            return Err(unsupported_fdn_explosion());
        }
        Self::new(*sides)
    }

    /// Return the immutable number of sides.
    #[must_use]
    pub const fn sides(&self) -> u64 {
        self.sides
    }

    /// Return the successful mathematical outcome range as `(minimum, maximum)`.
    ///
    /// `None` for the maximum identifies an unbounded upper range. The minimum
    /// is one; not every integer in the range is attainable because multiples
    /// of `sides` are support holes.
    #[must_use]
    pub const fn range(&self) -> (u128, Option<u128>) {
        (1, None)
    }

    /// Exact probability of one integer outcome.
    ///
    /// For `outcome = k * sides + r`, with `0 <= r < sides`, multiples of the
    /// side count have zero mass, and other outcomes have mass
    /// `1 / sides^(k + 1)`. Each call owns one fresh operation tracker.
    pub fn probability_of(
        &self,
        outcome: u128,
        limits: ProbabilityLimits,
        control: ProbabilityControl<'_>,
    ) -> Result<ExactProbability, ProbabilityError> {
        let mut tracker = ProbabilityTracker::new(limits, control)?;
        tracker.checkpoint()?;

        let side_count = u128::from(self.sides);
        let remainder = outcome % side_count;
        if remainder == 0 {
            return checked_zero(&mut tracker);
        }

        let explosions = outcome / side_count;
        let exponent = explosions
            .checked_add(1)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting exploding-die probability exponent",
            })?;
        let denominator = checked_power(self.sides, exponent, &mut tracker)?;
        make_rational(BigInt::from(1_u8), denominator, &mut tracker)
    }

    /// Exact inclusive probability that the outcome is at most `at_most`.
    ///
    /// For `at_most = k * sides + r`, the exact tail complement is
    /// `(sides - r) / sides^(k + 1)` when `r > 0`. At a support-hole boundary
    /// (`r == 0`) the reduced complement is `1 / sides^k`; zero therefore has
    /// cumulative mass zero. Each call owns one fresh operation tracker.
    pub fn cumulative_probability(
        &self,
        at_most: u128,
        limits: ProbabilityLimits,
        control: ProbabilityControl<'_>,
    ) -> Result<ExactProbability, ProbabilityError> {
        let mut tracker = ProbabilityTracker::new(limits, control)?;
        tracker.checkpoint()?;
        if at_most == 0 {
            return checked_zero(&mut tracker);
        }

        let side_count = u128::from(self.sides);
        let remainder = at_most % side_count;
        let (exponent, omitted_tail) = if remainder == 0 {
            (at_most / side_count, 1_u64)
        } else {
            let exponent = (at_most / side_count).checked_add(1).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "counting exploding-die cumulative exponent",
                },
            )?;
            let remainder =
                u64::try_from(remainder).map_err(|_| ProbabilityError::ArithmeticOverflow {
                    operation: "converting exploding-die cumulative remainder",
                })?;
            let omitted_tail =
                self.sides
                    .checked_sub(remainder)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "forming exploding-die cumulative tail numerator",
                    })?;
            (exponent, omitted_tail)
        };

        let denominator = checked_power(self.sides, exponent, &mut tracker)?;
        let numerator = checked_subtract_u64(&denominator, omitted_tail, &mut tracker)?;
        make_rational(numerator, denominator, &mut tracker)
    }

    /// Exact expected outcome, `sides * (sides + 1) / (2 * (sides - 1))`.
    ///
    /// The numerator and denominator are formed using checked `u128`
    /// intermediates, then canonicalized as an arbitrary-precision fraction.
    /// Each call owns one fresh operation tracker.
    pub fn expectation(
        &self,
        limits: ProbabilityLimits,
        control: ProbabilityControl<'_>,
    ) -> Result<ExactProbability, ProbabilityError> {
        let mut tracker = ProbabilityTracker::new(limits, control)?;
        tracker.checkpoint()?;

        tracker.charge_operations(1)?;
        let sides = u128::from(self.sides);
        let successor = sides
            .checked_add(1)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "forming exploding-die expectation numerator factor",
            })?;
        tracker.charge_operations(1)?;
        let numerator =
            sides
                .checked_mul(successor)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "forming exploding-die expectation numerator",
                })?;
        tracker.charge_operations(1)?;
        let predecessor = sides
            .checked_sub(1)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "forming exploding-die expectation denominator factor",
            })?;
        tracker.charge_operations(1)?;
        let denominator =
            predecessor
                .checked_mul(2)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "forming exploding-die expectation denominator",
                })?;

        let numerator_bits = bits_u128(numerator);
        let denominator_bits = bits_u128(denominator);
        tracker.check_bits(numerator_bits)?;
        tracker.check_bits(denominator_bits)?;
        preflight_rational_inputs(numerator_bits, denominator_bits, &mut tracker)?;
        make_rational(
            BigInt::from(numerator),
            BigInt::from(denominator),
            &mut tracker,
        )
    }
}

#[cfg(feature = "expressions")]
fn unsupported_fdn_explosion() -> ProbabilityError {
    ProbabilityError::Unsupported {
        capability: "analytical FDN exploding die",
        reason: "only one standard die with one unbounded maximum-face explosion is supported",
    }
}

#[cfg(feature = "expressions")]
fn is_maximum_face_condition(condition: Condition, sides: u64) -> bool {
    let maximum = i128::from(sides);
    match condition.comparison {
        Comparison::Equal => condition.value == maximum,
        Comparison::GreaterOrEqual => condition.value == maximum,
        Comparison::Greater => condition.value == maximum - 1,
        Comparison::NotEqual => sides == 2 && condition.value == 1,
        Comparison::Less | Comparison::LessOrEqual => false,
    }
}

fn checked_zero(
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<ExactProbability, ProbabilityError> {
    const NUMERATOR_BITS: u64 = 0;
    const DENOMINATOR_BITS: u64 = 1;

    tracker.check_bits(NUMERATOR_BITS)?;
    tracker.check_bits(DENOMINATOR_BITS)?;
    // Canonical zero construction is the one-unit minimum of rational
    // normalization work, matching the checked nonzero-result path.
    tracker.charge_operations(1)?;
    let result_memory = rational_storage_estimate(NUMERATOR_BITS, DENOMINATOR_BITS)?;
    tracker.preflight_working_memory(result_memory)?;
    tracker.checkpoint()?;

    let result = ExactProbability::zero();
    tracker.check_rational(&result)?;
    tracker.observe_live_memory(result_memory)?;
    Ok(result)
}

fn checked_power(
    base: u64,
    exponent: u128,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    if exponent == 0 {
        return Ok(BigInt::from(1_u8));
    }

    // Check an arbitrarily wide bound against any representable policy cap
    // before converting it. Saturation is used only for the error's u64
    // `attempted` field; an uncapped unrepresentable bound remains an explicit
    // arithmetic error rather than a truncating cast.
    let base_bits = u128::from(u64::BITS - base.leading_zeros());
    let wide_bound = exponent.checked_mul(base_bits);
    let Some(wide_bound) = wide_bound else {
        tracker.check_bits(u64::MAX)?;
        return Err(ProbabilityError::ArithmeticOverflow {
            operation: "estimating exploding-die power bit length",
        });
    };
    let bound = match u64::try_from(wide_bound) {
        Ok(value) => value,
        Err(_) => {
            tracker.check_bits(u64::MAX)?;
            return Err(ProbabilityError::ArithmeticOverflow {
                operation: "converting exploding-die power bit estimate to u64",
            });
        }
    };
    tracker.check_bits(bound)?;
    preflight_bigint_bound(bound, 3, tracker)?;

    // BigInt owns its own limb allocations and does not expose a fallible
    // reserve API. The estimate includes these live values and a conservative
    // output/scratch allowance before each multiplication.
    let base_value_memory = bigint_storage_estimate(u64::from(u64::BITS - base.leading_zeros()))?;
    let one_memory = bigint_storage_estimate(1)?;
    tracker.observe_live_memory(base_value_memory.checked_add(one_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating exploding-die power inputs",
        },
    )?)?;
    let mut factor = BigInt::from(base);
    let mut result = BigInt::from(1_u8);
    let mut remaining = exponent;

    while remaining != 0 {
        if remaining & 1 == 1 {
            result = checked_bigint_product(&result, &factor, bound, tracker)?;
            let live = bigint_storage_estimate(result.bits())?
                .checked_add(bigint_storage_estimate(factor.bits())?)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "estimating exploding-die power state",
                })?;
            tracker.observe_live_memory(live)?;
        }
        remaining >>= 1;
        if remaining != 0 {
            factor = checked_bigint_product(&factor, &factor, bound, tracker)?;
        }
    }
    tracker.check_bits(result.bits())?;
    Ok(result)
}

fn checked_bigint_product(
    left: &BigInt,
    right: &BigInt,
    result_bound: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    tracker.check_bits(result_bound)?;
    let left_bits = left.bits();
    let right_bits = right.bits();
    let work = left_bits
        .checked_mul(right_bits)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating exploding-die integer multiplication work",
        })?;
    tracker.charge_operations(work)?;

    let live_inputs = bigint_storage_estimate(left_bits)?
        .checked_add(bigint_storage_estimate(right_bits)?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating exploding-die multiplication inputs",
        })?;
    tracker.observe_live_memory(live_inputs)?;
    let output_and_scratch = bigint_storage_estimate(result_bound)?
        .checked_mul(3)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating exploding-die multiplication scratch",
        })?;
    tracker.preflight_working_memory(output_and_scratch)?;
    tracker.checkpoint()?;
    let product = left * right;
    tracker.check_bits(product.bits())?;
    Ok(product)
}

fn checked_subtract_u64(
    value: &BigInt,
    subtrahend: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    let value_bits = value.bits();
    let subtrahend_bits = u64::from(u64::BITS - subtrahend.leading_zeros()).max(1);
    tracker.check_bits(value_bits)?;
    tracker.check_bits(subtrahend_bits)?;
    tracker.charge_operations(value_bits.max(subtrahend_bits))?;

    let input_memory = bigint_storage_estimate(value_bits)?
        .checked_add(bigint_storage_estimate(subtrahend_bits)?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating exploding-die subtraction inputs",
        })?;
    tracker.observe_live_memory(input_memory)?;
    tracker.preflight_working_memory(
        bigint_storage_estimate(value_bits)?.checked_mul(2).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating exploding-die subtraction scratch",
            },
        )?,
    )?;
    tracker.checkpoint()?;
    let subtrahend = BigInt::from(subtrahend);
    if value < &subtrahend {
        return Err(ProbabilityError::ArithmeticOverflow {
            operation: "subtracting exploding-die cumulative tail",
        });
    }
    let difference = value - subtrahend;
    tracker.check_bits(difference.bits())?;
    tracker.observe_live_memory(
        bigint_storage_estimate(value_bits)?
            .checked_add(bigint_storage_estimate(difference.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating exploding-die cumulative result",
            })?,
    )?;
    Ok(difference)
}

fn preflight_bigint_bound(
    bits: u64,
    copies: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let allowance = bigint_storage_estimate(bits)?.checked_mul(copies).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating exploding-die power memory",
        },
    )?;
    tracker.preflight_working_memory(allowance)
}

fn preflight_rational_inputs(
    numerator_bits: u64,
    denominator_bits: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let numerator_memory = bigint_storage_estimate(numerator_bits)?;
    let denominator_memory = bigint_storage_estimate(denominator_bits)?;
    let input_memory = numerator_memory.checked_add(denominator_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating exploding-die rational inputs",
        },
    )?;
    tracker.observe_live_memory(input_memory)?;
    let rational_memory = rational_storage_estimate(numerator_bits, denominator_bits)?;
    tracker.preflight_working_memory(rational_memory.checked_mul(4).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating exploding-die rational normalization scratch",
        },
    )?)
}

fn make_rational(
    numerator: BigInt,
    denominator: BigInt,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<ExactProbability, ProbabilityError> {
    let numerator_bits = numerator.bits();
    let denominator_bits = denominator.bits();
    if denominator.is_zero() {
        return Err(ProbabilityError::InvalidInput {
            field: "denominator",
            reason: ProbabilityInvalidInput::ZeroDenominator,
        });
    }
    tracker.check_bits(numerator_bits)?;
    tracker.check_bits(denominator_bits)?;
    let normalization_work = numerator_bits
        .max(1)
        .checked_mul(denominator_bits.max(1))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating exploding-die rational normalization work",
        })?;
    tracker.charge_operations(normalization_work)?;
    preflight_rational_inputs(numerator_bits, denominator_bits, tracker)?;
    tracker.checkpoint()?;

    let result = ExactProbability::new(numerator, denominator);
    tracker.check_rational(&result)?;
    tracker.observe_live_memory(rational_storage_estimate(
        result.numer().bits(),
        result.denom().bits(),
    )?)?;
    Ok(result)
}

fn bigint_storage_estimate(bits: u64) -> Result<u64, ProbabilityError> {
    let inline =
        u64::try_from(size_of::<BigInt>()).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting BigInt inline storage size to u64",
        })?;
    inline
        .checked_add(bigint_payload_estimate(bits)?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating exploding-die BigInt storage",
        })
}

fn bits_u128(value: u128) -> u64 {
    u64::from(u128::BITS - value.leading_zeros()).max(1)
}
