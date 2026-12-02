use fourfaam_dice_engine::exact::{
    ExactError, ExactOperation, ExactRational, FOURFAAM6_ROUNDING_CONFIG, OverflowStage,
    RoundingConfig, RoundingConvention, RoundingMode,
};

fn rational(numerator: i128, denominator: i128) -> ExactRational {
    ExactRational::new(numerator, denominator).expect("test rational is representable")
}

#[test]
fn exact_multiplier_and_signed_percentage_scaling_preserve_rational_values() {
    let three_halves = rational(3, 2);
    assert_eq!(
        three_halves.checked_scale(rational(7, 3)),
        Ok(rational(7, 2))
    );
    assert_eq!(
        rational(1, 3).checked_scale(ExactRational::from_integer(3)),
        Ok(ExactRational::ONE)
    );

    // These are direct integer-ratio calculations: 30/100, 750/100 and
    // 1500/100 respectively, reduced without an intermediate rounding step.
    assert_eq!(
        ExactRational::from_integer(1).checked_scale_percent(30),
        Ok(rational(3, 10))
    );
    assert_eq!(
        ExactRational::from_integer(10).checked_scale_percent(75),
        Ok(rational(15, 2))
    );
    assert_eq!(
        ExactRational::from_integer(10).checked_scale_percent(150),
        Ok(ExactRational::from_integer(15))
    );
    assert_eq!(
        ExactRational::from_integer(37).checked_scale_percent(100),
        Ok(ExactRational::from_integer(37))
    );
    assert_eq!(
        ExactRational::from_integer(8).checked_scale_percent(-100),
        Ok(ExactRational::from_integer(-8))
    );

    assert_eq!(
        ExactRational::ZERO.checked_scale_percent(i128::MAX),
        Ok(ExactRational::ZERO)
    );
    assert_eq!(
        ExactRational::from_integer(5).checked_scale_percent(0),
        Ok(ExactRational::ZERO)
    );
    assert_eq!(
        ExactRational::from_integer(-8).checked_scale_percent(25),
        Ok(ExactRational::from_integer(-2))
    );
    assert_eq!(
        ExactRational::from_integer(8).checked_scale_percent(-25),
        Ok(ExactRational::from_integer(-2))
    );
    assert_eq!(
        ExactRational::from_integer(-8).checked_scale_percent(-25),
        Ok(ExactRational::from_integer(2))
    );

    // Cross-factor cancellation retains the full endpoint after scaling.
    assert_eq!(
        rational(i128::MAX, 3).checked_scale_percent(300),
        Ok(ExactRational::from_integer(i128::MAX))
    );
    assert_eq!(
        rational(i128::MIN, 2).checked_scale_percent(200),
        Ok(ExactRational::from_integer(i128::MIN))
    );
}

#[test]
fn percentage_endpoints_and_bounded_overflow_are_structured() {
    assert_eq!(
        ExactRational::ONE.checked_scale_percent(i128::MAX),
        Ok(rational(i128::MAX, 100))
    );
    assert_eq!(
        ExactRational::ONE.checked_scale_percent(i128::MIN),
        Ok(rational(i128::MIN, 100))
    );
    assert_eq!(
        ExactRational::from_integer(i128::MAX).checked_scale_percent(100),
        Ok(ExactRational::from_integer(i128::MAX))
    );
    assert_eq!(
        ExactRational::from_integer(i128::MIN).checked_scale_percent(100),
        Ok(ExactRational::from_integer(i128::MIN))
    );

    assert_eq!(
        ExactRational::from_integer(i128::MAX).checked_scale_percent(200),
        Err(ExactError::Overflow {
            operation: ExactOperation::Multiplication,
            stage: OverflowStage::Numerator,
        })
    );
    assert_eq!(
        rational(1, i128::MIN).checked_scale(rational(1, i128::MIN)),
        Err(ExactError::Overflow {
            operation: ExactOperation::Multiplication,
            stage: OverflowStage::Denominator,
        })
    );
}

#[test]
fn chained_fractional_scaling_retains_intermediates_until_one_final_round() {
    let base = ExactRational::ONE;
    let first = base.checked_scale_percent(151).unwrap();
    assert_eq!(first, rational(151, 100));

    let unrounded_chain = first.checked_scale_percent(150).unwrap();
    assert_eq!(unrounded_chain, rational(453, 200));
    assert_eq!(unrounded_chain.round(FOURFAAM6_ROUNDING_CONFIG), Ok(2));

    // Rounding the first stage prematurely changes the second-stage answer.
    let prematurely_rounded =
        ExactRational::from_integer(first.round(FOURFAAM6_ROUNDING_CONFIG).unwrap());
    assert_eq!(
        prematurely_rounded.checked_scale_percent(150),
        Ok(ExactRational::from_integer(3))
    );
}

#[test]
fn independent_rounding_vectors_cover_modes_ties_signs_zero_and_minimum() {
    use RoundingConvention::{Directional, Magnitude};
    use RoundingMode::{Down, HalfDown, HalfUp, Up};

    // Each row is independently specified as [Down, Up, Half Down, Half Up].
    let modes = [Down, Up, HalfDown, HalfUp];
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
                convention: Directional,
                minimum_magnitude: None,
            };
            assert_eq!(
                value.round(config),
                Ok(expected[index]),
                "{value:?} with {mode:?}"
            );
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
                convention: Magnitude,
                minimum_magnitude: None,
            };
            assert_eq!(
                value.round(config),
                Ok(expected[index]),
                "{value:?} with {mode:?}"
            );
        }
    }

    for mode in modes {
        for convention in [Directional, Magnitude] {
            let minimum = RoundingConfig {
                mode,
                convention,
                minimum_magnitude: Some(3),
            };
            assert_eq!(ExactRational::ZERO.round(minimum), Ok(0));
            assert_eq!(rational(1, 10).round(minimum), Ok(3));
            assert_eq!(rational(-1, 10).round(minimum), Ok(-3));
        }
    }
    assert_eq!(rational(1, 10).round(RoundingConfig::default()), Ok(0));
}

#[test]
fn standard_effect_rounding_matches_reference_examples_and_checks_overflow() {
    let effect_vectors = [
        (0, 1, 0),
        (3, 10, 1),
        (45, 100, 1),
        (149, 100, 1),
        (3, 2, 2),
        (249, 100, 2),
        (5, 2, 3),
        (15, 4, 4),
        (15, 2, 8),
    ];
    for (numerator, denominator, expected) in effect_vectors {
        assert_eq!(
            rational(numerator, denominator).round(FOURFAAM6_ROUNDING_CONFIG),
            Ok(expected),
            "effect magnitude {numerator}/{denominator}"
        );
    }

    assert_eq!(ExactRational::ZERO.round(FOURFAAM6_ROUNDING_CONFIG), Ok(0));
    assert_eq!(rational(-3, 2).round(FOURFAAM6_ROUNDING_CONFIG), Ok(-2));
    assert_eq!(
        rational(1, 10).round(RoundingConfig {
            minimum_magnitude: Some(1_u128 << 127),
            ..FOURFAAM6_ROUNDING_CONFIG
        }),
        Err(ExactError::Overflow {
            operation: ExactOperation::Rounding,
            stage: OverflowStage::IntegerResult,
        })
    );
    assert_eq!(
        rational(-1, 10).round(RoundingConfig {
            minimum_magnitude: Some(1_u128 << 127),
            ..FOURFAAM6_ROUNDING_CONFIG
        }),
        Ok(i128::MIN)
    );
}

#[cfg(feature = "expressions")]
#[test]
fn fdn_round_uses_generic_default_or_explicit_fourfaam6_policy() {
    use fourfaam_dice_engine::fdn::{EvaluationConfig, evaluate, parse};
    use fourfaam_dice_engine::rng::RawU64Rng;

    struct NoDraws;
    impl RawU64Rng for NoDraws {
        fn next_raw_u64(&mut self) -> u64 {
            panic!("a scalar round expression must not consume RNG values")
        }
    }

    let evaluate_round = |source: &str, rounding: RoundingConfig| {
        let expression = parse(source).unwrap();
        let config = EvaluationConfig {
            rounding,
            ..EvaluationConfig::default()
        };
        evaluate(&expression, &mut NoDraws, config).unwrap().value
    };

    // Generic FDN applies its ordinary nearest-integer rule with no minimum;
    // the standard 4Faam6 minimum is an explicit opt-in.
    assert_eq!(
        evaluate_round("round(1/10)", RoundingConfig::default()),
        ExactRational::ZERO
    );
    assert_eq!(
        evaluate_round("round(1/10)", FOURFAAM6_ROUNDING_CONFIG),
        ExactRational::ONE
    );
    assert_eq!(
        evaluate_round("round(0)", RoundingConfig::default()),
        ExactRational::ZERO
    );
    assert_eq!(
        evaluate_round("round(0)", FOURFAAM6_ROUNDING_CONFIG),
        ExactRational::ZERO
    );
    assert_eq!(
        evaluate_round("round(-3/2)", FOURFAAM6_ROUNDING_CONFIG),
        ExactRational::from_integer(-2)
    );
}
