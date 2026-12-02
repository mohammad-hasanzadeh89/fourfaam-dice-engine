use fourfaam_dice_engine::exact::{
    ExactError, ExactOperation, ExactRational, OverflowStage, RoundingConfig, RoundingConvention,
    RoundingMode,
};

fn rational(numerator: i128, denominator: i128) -> ExactRational {
    ExactRational::new(numerator, denominator).expect("test rational is representable")
}

fn unsigned_rational(numerator: i128, denominator: u128) -> ExactRational {
    ExactRational::from_parts(numerator, denominator).expect("test rational is representable")
}

#[test]
fn construction_reduces_signs_zero_and_i128_min_without_negating_min() {
    assert_eq!(rational(6, -8), rational(-3, 4));
    assert_eq!(rational(-6, -8), rational(3, 4));
    assert_eq!(rational(i128::MIN, i128::MIN), ExactRational::ONE);
    assert_eq!(
        rational(i128::MIN, 1),
        ExactRational::from_integer(i128::MIN)
    );
    assert_eq!(
        unsigned_rational(0, u128::MAX),
        ExactRational::ZERO,
        "all zero values have canonical denominator one"
    );
    assert_eq!(
        rational(1, i128::MIN).denominator(),
        1_u128 << 127,
        "the magnitude of a signed minimum denominator is representable"
    );
    assert_eq!(rational(6, -8).numerator(), -3);
    assert_eq!(rational(6, -8).denominator(), 4);
    assert_eq!(rational(1, 1).to_string(), "1");
    assert_eq!(rational(-3, 4).to_string(), "-3/4");

    assert_eq!(ExactRational::new(1, 0), Err(ExactError::DivisionByZero));
    assert_eq!(
        ExactRational::from_parts(1, 0),
        Err(ExactError::DivisionByZero)
    );
    assert!(matches!(
        ExactRational::new(i128::MIN, -1),
        Err(ExactError::Overflow {
            operation: ExactOperation::Constructor,
            stage: OverflowStage::Numerator,
        })
    ));
}

#[test]
fn checked_arithmetic_cancels_factors_and_reports_overflow() {
    let min = ExactRational::from_integer(i128::MIN);
    let max = ExactRational::from_integer(i128::MAX);
    assert_eq!(min.checked_add(max), Ok(ExactRational::from_integer(-1)));
    assert_eq!(
        min.checked_add(ExactRational::ONE),
        Ok(ExactRational::from_integer(i128::MIN + 1))
    );
    assert_eq!(
        rational(i128::MIN, 2).checked_mul(ExactRational::from_integer(2)),
        Ok(min),
        "cross-cancellation retains the representable minimum integer"
    );
    assert_eq!(
        rational(i128::MIN, 3).checked_div(rational(i128::MIN, 3)),
        Ok(ExactRational::ONE)
    );
    assert_eq!(
        rational(1, 3).checked_add(rational(1, 6)),
        Ok(rational(1, 2))
    );
    assert_eq!(
        rational(5, 6).checked_sub(rational(1, 2)),
        Ok(rational(1, 3))
    );

    assert!(matches!(
        max.checked_add(ExactRational::ONE),
        Err(ExactError::Overflow {
            operation: ExactOperation::Addition,
            stage: OverflowStage::Numerator,
        })
    ));
    assert!(matches!(
        max.checked_mul(ExactRational::from_integer(2)),
        Err(ExactError::Overflow {
            operation: ExactOperation::Multiplication,
            stage: OverflowStage::Numerator,
        })
    ));
    assert!(matches!(
        unsigned_rational(1, u128::MAX).checked_mul(unsigned_rational(1, u128::MAX)),
        Err(ExactError::Overflow {
            operation: ExactOperation::Multiplication,
            stage: OverflowStage::Denominator,
        })
    ));
    assert_eq!(min.unary_plus(), min);
    assert_eq!(
        min.checked_neg(),
        Err(ExactError::Overflow {
            operation: ExactOperation::Negation,
            stage: OverflowStage::Numerator,
        })
    );
    assert_eq!(
        ExactRational::ZERO.checked_sub(min),
        Err(ExactError::Overflow {
            operation: ExactOperation::Subtraction,
            stage: OverflowStage::Numerator,
        })
    );
    assert_eq!(
        min.checked_abs(),
        Err(ExactError::Overflow {
            operation: ExactOperation::AbsoluteValue,
            stage: OverflowStage::Numerator,
        })
    );
    assert_eq!(
        ExactRational::ONE.checked_div(ExactRational::ZERO),
        Err(ExactError::DivisionByZero)
    );
}

#[test]
fn ordering_is_exact_without_cross_multiplication() {
    let max = i128::MAX;
    let almost_half_below = unsigned_rational(max, u128::MAX);
    let slightly_lower = unsigned_rational(max - 1, u128::MAX - 1);
    assert!(almost_half_below > slightly_lower);
    assert!(rational(-3, 7) > rational(-1, 2));
    assert!(rational(-1, 2) < ExactRational::ZERO);
    assert_eq!(rational(8, 12), rational(2, 3));
    assert_eq!(
        unsigned_rational(i128::MIN, 1),
        ExactRational::from_integer(i128::MIN)
    );

    assert_eq!(
        rational(5, 2).clamp(rational(3, 2), rational(4, 1)),
        Ok(rational(5, 2))
    );
    assert_eq!(
        rational(-4, 1).clamp(rational(-2, 1), rational(3, 1)),
        Ok(rational(-2, 1))
    );
    assert_eq!(
        rational(1, 2).clamp(rational(2, 1), rational(1, 1)),
        Err(ExactError::ReversedBounds)
    );
}

#[test]
fn signed_rational_remainder_matches_truncating_quotient_semantics() {
    assert_eq!(
        rational(-7, 3).checked_rem(rational(2, 3)),
        Ok(rational(-1, 3))
    );
    assert_eq!(
        rational(7, 3).checked_rem(rational(-2, 3)),
        Ok(rational(1, 3))
    );
    assert_eq!(
        rational(-7, 3).checked_rem(rational(-2, 3)),
        Ok(rational(-1, 3))
    );
    assert_eq!(
        rational(7, 3).checked_rem(rational(2, 3)),
        Ok(rational(1, 3))
    );
    assert_eq!(
        rational(5, 6).checked_rem(rational(1, 3)),
        Ok(rational(1, 6))
    );
    assert_eq!(
        ExactRational::ZERO.checked_rem(ExactRational::ZERO),
        Err(ExactError::DivisionByZero)
    );

    assert!(matches!(
        ExactRational::from_integer(i128::MAX).checked_rem(unsigned_rational(1, u128::MAX)),
        Err(ExactError::Overflow {
            operation: ExactOperation::Remainder,
            stage: OverflowStage::Intermediate,
        })
    ));
}

#[test]
fn small_rational_arithmetic_matches_independent_cross_product_vectors() {
    for left_numerator in -4_i128..=4 {
        for right_numerator in -4_i128..=4 {
            for left_denominator in 1_i128..=5 {
                for right_denominator in 1_i128..=5 {
                    let left = rational(left_numerator, left_denominator);
                    let right = rational(right_numerator, right_denominator);
                    let common_denominator = left_denominator * right_denominator;
                    let left_scaled = left_numerator * right_denominator;
                    let right_scaled = right_numerator * left_denominator;

                    assert_eq!(
                        left.checked_add(right),
                        Ok(rational(left_scaled + right_scaled, common_denominator)),
                        "addition for {left_numerator}/{left_denominator} + {right_numerator}/{right_denominator}"
                    );
                    assert_eq!(
                        left.checked_sub(right),
                        Ok(rational(left_scaled - right_scaled, common_denominator)),
                        "subtraction for {left_numerator}/{left_denominator} - {right_numerator}/{right_denominator}"
                    );
                    assert_eq!(
                        left.checked_mul(right),
                        Ok(rational(
                            left_numerator * right_numerator,
                            common_denominator
                        )),
                        "multiplication for {left_numerator}/{left_denominator} * {right_numerator}/{right_denominator}"
                    );
                    assert_eq!(
                        left.cmp(&right),
                        left_scaled.cmp(&right_scaled),
                        "ordering for {left_numerator}/{left_denominator} and {right_numerator}/{right_denominator}"
                    );

                    if right_numerator != 0 {
                        assert_eq!(
                            left.checked_div(right),
                            Ok(rational(
                                left_numerator * right_denominator,
                                left_denominator * right_numerator
                            )),
                            "division for {left_numerator}/{left_denominator} / {right_numerator}/{right_denominator}"
                        );
                        let quotient = left_scaled / right_scaled;
                        let remainder_numerator = left_scaled - quotient * right_scaled;
                        assert_eq!(
                            left.checked_rem(right),
                            Ok(rational(remainder_numerator, common_denominator)),
                            "remainder for {left_numerator}/{left_denominator} % {right_numerator}/{right_denominator}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn floor_ceil_and_trunc_are_explicit_and_unaffected_by_round_minimums() {
    let negative = rational(-7, 3);
    assert_eq!(negative.floor(), Ok(-3));
    assert_eq!(negative.ceil(), Ok(-2));
    assert_eq!(negative.trunc(), Ok(-2));

    let positive = rational(7, 3);
    assert_eq!(positive.floor(), Ok(2));
    assert_eq!(positive.ceil(), Ok(3));
    assert_eq!(positive.trunc(), Ok(2));
    assert_eq!(
        ExactRational::from_integer(i128::MIN).trunc(),
        Ok(i128::MIN)
    );

    let minimum_one = RoundingConfig {
        mode: RoundingMode::HalfUp,
        convention: RoundingConvention::Magnitude,
        minimum_magnitude: Some(1),
    };
    assert_eq!(rational(1, 10).round(minimum_one), Ok(1));
    assert_eq!(rational(1, 10).trunc(), Ok(0));
    assert_eq!(rational(1, 10).floor(), Ok(0));
    assert_eq!(rational(1, 10).ceil(), Ok(1));
}

#[test]
fn all_rounding_modes_match_directional_and_magnitude_specification() {
    let modes = [
        RoundingMode::Down,
        RoundingMode::Up,
        RoundingMode::HalfDown,
        RoundingMode::HalfUp,
    ];
    let directional = [
        (23, 10, [2, 3, 2, 2]),
        (25, 10, [2, 3, 2, 3]),
        (27, 10, [2, 3, 3, 3]),
        (-23, 10, [-3, -2, -2, -2]),
        (-25, 10, [-3, -2, -3, -2]),
        (-27, 10, [-3, -2, -3, -3]),
    ];
    for (numerator, denominator, expected) in directional {
        let value = rational(numerator, denominator);
        for (index, mode) in modes.into_iter().enumerate() {
            let config = RoundingConfig {
                mode,
                convention: RoundingConvention::Directional,
                minimum_magnitude: None,
            };
            assert_eq!(value.round(config), Ok(expected[index]));
        }
    }

    let magnitude = [
        (23, 10, [2, 3, 2, 2]),
        (25, 10, [2, 3, 2, 3]),
        (27, 10, [2, 3, 3, 3]),
        (-23, 10, [-2, -3, -2, -2]),
        (-25, 10, [-2, -3, -2, -3]),
        (-27, 10, [-2, -3, -3, -3]),
    ];
    for (numerator, denominator, expected) in magnitude {
        let value = rational(numerator, denominator);
        for (index, mode) in modes.into_iter().enumerate() {
            let config = RoundingConfig {
                mode,
                convention: RoundingConvention::Magnitude,
                minimum_magnitude: None,
            };
            assert_eq!(value.round(config), Ok(expected[index]));
        }
    }

    assert_eq!(rational(1, 10).round(RoundingConfig::default()), Ok(0));
    assert_eq!(rational(-1, 2).round(RoundingConfig::default()), Ok(-1));
}

#[test]
fn rounding_minimum_preserves_sign_but_never_changes_genuine_zero() {
    let config = RoundingConfig {
        mode: RoundingMode::Down,
        convention: RoundingConvention::Magnitude,
        minimum_magnitude: Some(3),
    };
    assert_eq!(rational(1, 10).round(config), Ok(3));
    assert_eq!(rational(-1, 10).round(config), Ok(-3));
    assert_eq!(ExactRational::ZERO.round(config), Ok(0));

    let too_large = RoundingConfig {
        minimum_magnitude: Some(1_u128 << 127),
        ..config
    };
    assert_eq!(
        rational(1, 10).round(too_large),
        Err(ExactError::Overflow {
            operation: ExactOperation::Rounding,
            stage: OverflowStage::IntegerResult,
        })
    );
    assert_eq!(rational(-1, 10).round(too_large), Ok(i128::MIN));
}
