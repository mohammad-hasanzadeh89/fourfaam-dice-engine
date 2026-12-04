#![cfg(all(feature = "probability", feature = "expressions"))]

use fourfaam_dice_engine::exact::{ExactRational, RoundingConfig};
use fourfaam_dice_engine::fdn::{
    Comparison, Condition, Expression, ExpressionBuilder, ExpressionLimits, PoolFaces,
    PoolModifier, RerollMode,
};
use fourfaam_dice_engine::probability::{ProbabilityControl, ProbabilityLimits, finite_expression};
use num_traits::Zero;

#[test]
fn deterministic_recursive_conditional_support_does_not_inflate_denominator_bits() {
    let mut builder = ExpressionBuilder::new();
    let root = builder
        .pool(
            1,
            PoolFaces::Custom(vec![0, 0, 1, 1]),
            vec![
                PoolModifier::Reroll {
                    mode: RerollMode::Recursive,
                    condition: Condition::equal(0),
                },
                PoolModifier::Explode {
                    condition: Some(Condition::new(Comparison::Equal, 99)),
                    max_extra_rolls: Some(1),
                },
            ],
        )
        .unwrap();
    let expression: Expression = builder.build(root).unwrap();
    let limits = ProbabilityLimits {
        // The raw physical denominator 4 fits in three bits. A recursive
        // conditional set containing only duplicate copies of value 1 is
        // deterministic and must not add an artificial factor of two.
        max_numerator_denominator_bits: Some(3),
        ..ProbabilityLimits::default()
    };
    let pmf = finite_expression(
        &expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        limits,
        ProbabilityControl::new(),
    )
    .unwrap();
    let rows = pmf.rows().collect::<Vec<_>>();
    assert_eq!(rows.len(), 1);
    assert_eq!(*rows[0].0, ExactRational::from_integer(1.into()));
    assert_eq!(
        *rows[0].1,
        fourfaam_dice_engine::probability::ExactProbability::from_integer(1.into())
    );
    assert!(pmf.failure_mass().is_zero());
}
