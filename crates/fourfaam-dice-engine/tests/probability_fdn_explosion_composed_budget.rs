#![cfg(all(feature = "probability", feature = "expressions"))]

use core::ops::ControlFlow;

use fourfaam_dice_engine::exact::{ExactRational, RoundingConfig};
use fourfaam_dice_engine::fdn::{
    Condition, Expression, ExpressionBuilder, ExpressionLimits, PoolFaces, PoolModifier,
};
use fourfaam_dice_engine::probability::{
    ExactProbability, ProbabilityControl, ProbabilityError, ProbabilityLimits, ProbabilityProgress,
    ProbabilityResource, finite_expression,
};

fn analyze(
    expression: &Expression,
    limits: ProbabilityLimits,
    control: ProbabilityControl<'_>,
) -> Result<fourfaam_dice_engine::probability::FinitePmf<ExactRational>, ProbabilityError> {
    finite_expression(
        expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        limits,
        control,
    )
}

fn selection_then_unreachable_stages() -> Expression {
    let mut builder = ExpressionBuilder::new();
    let root = builder
        .pool(
            2,
            PoolFaces::Custom(vec![0, 0, 1]),
            vec![
                PoolModifier::KeepHighest(1),
                PoolModifier::Explode {
                    condition: Some(Condition::equal(99)),
                    max_extra_rolls: Some(u64::MAX),
                },
                PoolModifier::Explode {
                    condition: Some(Condition::equal(99)),
                    max_extra_rolls: Some(u64::MAX),
                },
            ],
        )
        .unwrap();
    builder.build(root).unwrap()
}

#[test]
fn composed_frontier_cancels_at_a_deterministic_checkpoint() {
    let expression = selection_then_unreachable_stages();
    let mut checkpoints = 0_u64;
    let mut progress = |progress: ProbabilityProgress| {
        checkpoints = progress.checkpoint;
        if progress.checkpoint == 12 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let control = ProbabilityControl::new().with_progress(&mut progress);
    assert_eq!(
        analyze(&expression, ProbabilityLimits::default(), control),
        Err(ProbabilityError::Cancelled)
    );
    assert_eq!(checkpoints, 12);
}

#[test]
fn composed_frontier_returns_structured_state_limits() {
    let expression = selection_then_unreachable_stages();
    let limits = ProbabilityLimits {
        max_intermediate_states: Some(1),
        ..ProbabilityLimits::default()
    };
    assert!(matches!(
        analyze(&expression, limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntermediateStates,
            limit: 1,
            attempted: 3,
        })
    ));
}

#[test]
fn repeated_unreachable_max_caps_do_not_iterate_theoretical_roll_count() {
    let pmf = analyze(
        &selection_then_unreachable_stages(),
        ProbabilityLimits {
            max_elementary_operations: Some(2_000),
            ..ProbabilityLimits::default()
        },
        ProbabilityControl::new(),
    )
    .unwrap();
    assert_eq!(
        pmf.mass_of(&ExactRational::ZERO),
        Some(&ExactProbability::new(4.into(), 9.into()))
    );
    assert_eq!(
        pmf.mass_of(&ExactRational::from_integer(1)),
        Some(&ExactProbability::new(5.into(), 9.into()))
    );
    assert_eq!(
        pmf.failure_mass(),
        &ExactProbability::new(0.into(), 1.into())
    );
}
