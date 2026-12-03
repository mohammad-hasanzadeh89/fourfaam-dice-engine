#![cfg(feature = "expressions")]

use fourfaam_dice_engine::budget::BudgetUsage;
use fourfaam_dice_engine::error::{Error, ResourceLimit};
use fourfaam_dice_engine::exact::{
    ExactError, ExactOperation, ExactRational, RoundingConfig, RoundingConvention, RoundingMode,
};
use fourfaam_dice_engine::fdn::{
    BinaryOperator, DieLineage, DieState, EvaluationConfig, EvaluationErrorKind, ExpressionBuilder,
    ExpressionLimits, Function, PoolFaces, ScalarOperation, evaluate, parse,
};
use fourfaam_dice_engine::rng::RawU64Rng;

#[derive(Debug)]
struct ScriptedRng {
    words: Vec<u64>,
    calls: usize,
}

impl ScriptedRng {
    fn new(words: &[u64]) -> Self {
        Self {
            words: words.to_vec(),
            calls: 0,
        }
    }
}

impl RawU64Rng for ScriptedRng {
    fn next_raw_u64(&mut self) -> u64 {
        let word = self.words.get(self.calls).copied().unwrap_or(u64::MAX);
        self.calls += 1;
        word
    }
}

fn run(source: &str, words: &[u64]) -> (fourfaam_dice_engine::fdn::EvaluationResult, ScriptedRng) {
    run_with_config(source, words, EvaluationConfig::default())
}

fn run_with_config(
    source: &str,
    words: &[u64],
    config: EvaluationConfig,
) -> (fourfaam_dice_engine::fdn::EvaluationResult, ScriptedRng) {
    let expression = parse(source).expect("valid test expression");
    let mut rng = ScriptedRng::new(words);
    let result = evaluate(&expression, &mut rng, config).expect("evaluation succeeds");
    (result, rng)
}

fn integer(value: i128) -> ExactRational {
    ExactRational::from_integer(value)
}

#[test]
fn standard_percentile_fate_custom_and_degenerate_faces_preserve_positions() {
    let (d1, rng) = run("3d1", &[]);
    assert_eq!(d1.value, integer(3));
    assert_eq!(rng.calls, 0, "d1 is a logical draw but needs no raw word");
    assert_eq!(d1.budget_usage.logical_draws, 3);
    assert_eq!(d1.budget_usage.raw_rng_calls, 0);
    assert_eq!(
        d1.trace.node_evaluations[0]
            .pool
            .as_ref()
            .unwrap()
            .samples
            .iter()
            .map(|die| die.face_index)
            .collect::<Vec<_>>(),
        [0, 0, 0]
    );

    let (percentile, _) = run("d%", &[u64::MAX]);
    assert_eq!(percentile.value, integer(100));
    let percentile_pool = percentile.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(percentile_pool.samples[0].face_index, 99);
    assert_eq!(percentile_pool.samples[0].sampled_value, 100);

    let (fate, _) = run("dF", &[u64::MAX]);
    assert_eq!(fate.value, integer(1));
    let fate_pool = fate.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(fate_pool.samples[0].face_index, 2);
    assert_eq!(fate_pool.samples[0].sampled_value, 1);

    let (custom, _) = run("2d[7,-2,7]", &[1, u64::MAX]);
    assert_eq!(custom.value, integer(14));
    let custom_pool = custom.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(custom_pool.samples[0].face_index, 0);
    assert_eq!(custom_pool.samples[1].face_index, 2);
    assert_eq!(custom_pool.samples[0].sampled_value, 7);
    assert_eq!(custom_pool.samples[1].sampled_value, 7);
    assert_ne!(custom_pool.samples[0].id, custom_pool.samples[1].id);

    let (wide, _) = run("d18446744073709551615", &[u64::MAX]);
    assert_eq!(wide.value, integer(i128::from(u64::MAX)));
    let wide_pool = wide.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(wide_pool.samples[0].face_index, u64::MAX - 1);
    assert_eq!(wide_pool.samples[0].sampled_value, i128::from(u64::MAX));
}

#[test]
fn rejection_sampling_tracks_raw_calls_separately_from_logical_draws() {
    // For bound six, raw zero is rejected because its low product word is
    // below 2^64 mod 6; raw one is accepted as ticket zero.
    let (result, rng) = run("d6", &[0, 1]);
    assert_eq!(result.value, integer(1));
    assert_eq!(rng.calls, 2);
    assert_eq!(
        result.budget_usage,
        BudgetUsage {
            work_units: result.budget_usage.work_units,
            logical_draws: 1,
            raw_rng_calls: 2,
        }
    );
}

#[test]
fn typed_child_order_overrides_deliberately_reversed_arena_insertion() {
    let mut builder = ExpressionBuilder::new();
    let right = builder
        .pool(1, PoolFaces::Standard { sides: 6 }, Vec::new())
        .unwrap();
    let left = builder
        .pool(1, PoolFaces::Standard { sides: 6 }, Vec::new())
        .unwrap();
    let root = builder
        .binary(BinaryOperator::Subtract, left, right)
        .unwrap();
    let expression = builder.build(root).unwrap();

    // Left is node 1 even though right (node 0) was inserted first. The first
    // raw word therefore samples left=1, and the second samples right=6.
    let mut rng = ScriptedRng::new(&[1, u64::MAX]);
    let result = evaluate(&expression, &mut rng, EvaluationConfig::default()).unwrap();
    assert_eq!(result.value, integer(-5));
    assert_eq!(rng.calls, 2);
    assert_eq!(
        result
            .trace
            .node_evaluations
            .iter()
            .map(|node| node.node.as_u32())
            .collect::<Vec<_>>(),
        [left.as_u32(), right.as_u32(), root.as_u32()]
    );
    assert_eq!(
        result.trace.node_evaluations[0]
            .pool
            .as_ref()
            .unwrap()
            .samples[0]
            .sampled_value,
        1
    );
}

#[test]
fn duplicate_dice_occurrences_are_sampled_once_each_in_expression_order() {
    let expression = parse("d6+d6").unwrap();
    let mut rng = ScriptedRng::new(&[1, u64::MAX]);
    let result = evaluate(&expression, &mut rng, EvaluationConfig::default()).unwrap();
    assert_eq!(result.value, integer(7));
    assert_eq!(rng.calls, 2);
    assert_eq!(result.trace.node_evaluations.len(), 3);
    assert_eq!(
        result
            .trace
            .node_evaluations
            .iter()
            .filter(|node| node.pool.is_some())
            .count(),
        2
    );
}

#[test]
fn once_and_recursive_rerolls_preserve_each_replacement_and_lineage() {
    let (once, _) = run("d6ro1", &[1, u64::MAX]);
    assert_eq!(once.value, integer(6));
    let once_pool = once.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(once_pool.samples.len(), 2);
    assert_eq!(once_pool.samples[0].state, DieState::Replaced);
    assert_eq!(once_pool.samples[1].state, DieState::Active);
    assert_eq!(once_pool.samples[1].lineage, DieLineage::Reroll);
    assert_eq!(
        once_pool.samples[1].parent_id,
        Some(once_pool.samples[0].id)
    );
    assert_eq!(once_pool.samples[0].root_id, once_pool.samples[1].root_id);
    assert_eq!(
        once_pool.modifiers[0].replaced_ids,
        [once_pool.samples[0].id]
    );

    let (recursive, _) = run("d6r1", &[1, 1, u64::MAX]);
    assert_eq!(recursive.value, integer(6));
    let recursive_pool = recursive.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(recursive_pool.samples.len(), 3);
    assert_eq!(recursive_pool.samples[0].state, DieState::Replaced);
    assert_eq!(recursive_pool.samples[1].state, DieState::Replaced);
    assert_eq!(recursive_pool.samples[2].state, DieState::Active);
    assert_eq!(
        recursive_pool.samples[1].parent_id,
        Some(recursive_pool.samples[0].id)
    );
    assert_eq!(
        recursive_pool.samples[2].parent_id,
        Some(recursive_pool.samples[1].id)
    );
    assert_eq!(recursive_pool.modifiers[0].replaced_ids.len(), 2);
}

#[test]
fn bounded_unbounded_zero_and_consecutive_explosions_follow_chain_order() {
    let (bounded, _) = run("d6!{2}", &[u64::MAX, u64::MAX, 1]);
    assert_eq!(bounded.value, integer(13));
    let bounded_pool = bounded.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(bounded_pool.samples.len(), 3);
    assert_eq!(
        bounded_pool.samples[1].parent_id,
        Some(bounded_pool.samples[0].id)
    );
    assert_eq!(
        bounded_pool.samples[2].parent_id,
        Some(bounded_pool.samples[1].id)
    );

    let (unbounded, _) = run("d6!>=5", &[u64::MAX, u64::MAX, 1]);
    assert_eq!(unbounded.value, integer(13));
    assert_eq!(
        unbounded.trace.node_evaluations[0]
            .pool
            .as_ref()
            .unwrap()
            .samples
            .len(),
        3
    );

    let (zero, zero_rng) = run("d6!{0}", &[u64::MAX]);
    assert_eq!(zero.value, integer(6));
    assert_eq!(zero_rng.calls, 1);
    assert_eq!(
        zero.trace.node_evaluations[0]
            .pool
            .as_ref()
            .unwrap()
            .samples
            .len(),
        1
    );

    let (consecutive, _) = run("d6!{1}!{1}", &[u64::MAX, u64::MAX, 1, 1]);
    assert_eq!(consecutive.value, integer(14));
    let consecutive_pool = consecutive.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(consecutive_pool.samples.len(), 4);
    assert_eq!(consecutive_pool.modifiers[1].before.len(), 2);
    assert_eq!(consecutive_pool.modifiers[1].after.len(), 4);
    assert_eq!(
        consecutive_pool.samples[2].parent_id,
        Some(consecutive_pool.samples[0].id)
    );
    assert_eq!(
        consecutive_pool.samples[3].parent_id,
        Some(consecutive_pool.samples[1].id)
    );
}

#[test]
fn face_bound_explosion_minimum_is_preflighted_without_consuming_rng() {
    let expression = parse("d6mi6!{1}").unwrap();
    let mut config = EvaluationConfig::default();
    config.expression_limits.dice.max_logical_draws = Some(1);
    let mut rng = ScriptedRng::new(&[u64::MAX, 1]);
    let error = evaluate(&expression, &mut rng, config).unwrap_err();
    assert!(matches!(error.kind, EvaluationErrorKind::Validation(_)));
    assert_eq!(
        rng.calls, 0,
        "the guaranteed first explosion is preflighted"
    );

    let expression = parse("d6mi6r=6").unwrap();
    let mut config = EvaluationConfig::default();
    config.expression_limits.dice.max_logical_draws = Some(1);
    let mut rng = ScriptedRng::new(&[u64::MAX, 1]);
    let error = evaluate(&expression, &mut rng, config).unwrap_err();
    assert!(matches!(error.kind, EvaluationErrorKind::Validation(_)));
    assert_eq!(
        rng.calls, 0,
        "a guaranteed transformed reroll is preflighted"
    );

    let expression = parse("d6mi6!{2}").unwrap();
    let report = expression.validate(ExpressionLimits::default()).unwrap();
    assert_eq!(report.minimum_logical_draws(), 2);
    assert_eq!(report.maximum_logical_draws(), Some(3));
    let expression = parse("d6mi7!>=7{2}").unwrap();
    let report = expression.validate(ExpressionLimits::default()).unwrap();
    assert_eq!(report.minimum_logical_draws(), 2);
    assert_eq!(report.maximum_logical_draws(), Some(2));
}

#[test]
fn selection_reroll_and_two_explosions_stay_within_proved_draw_bounds() {
    let expression = parse("4d6mi6kh2ro>=1mi6!>=6{2}!>=6{1}").unwrap();
    let report = expression.validate(ExpressionLimits::default()).unwrap();
    assert_eq!(report.minimum_logical_draws(), 8);
    assert_eq!(report.maximum_logical_draws(), Some(16));

    let words = [u64::MAX, u64::MAX, u64::MAX, u64::MAX, 1, 1, 1, 1, 1, 1];
    let mut rng = ScriptedRng::new(&words);
    let result = evaluate(&expression, &mut rng, EvaluationConfig::default()).unwrap();
    assert_eq!(result.budget_usage.logical_draws, 10);
    assert!(result.budget_usage.logical_draws >= report.minimum_logical_draws());
    assert!(result.budget_usage.logical_draws <= report.maximum_logical_draws().unwrap());
    assert_eq!(rng.calls, 10);
}

#[test]
fn lowest_selection_and_success_count_use_the_same_ordered_active_pool() {
    let words = [1, (1_u64 << 63) + 1, u64::MAX];
    let (kept_low, _) = run("3d6kl1", &words);
    assert_eq!(kept_low.value, integer(1));
    let kept_pool = kept_low.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(kept_pool.modifiers[0].after[0].id.as_u64(), 0);
    assert_eq!(
        kept_pool.modifiers[0]
            .dropped_ids
            .iter()
            .map(|id| id.as_u64())
            .collect::<Vec<_>>(),
        [1, 2]
    );

    let (dropped_low, _) = run("3d6dl1", &words);
    assert_eq!(dropped_low.value, integer(10));
    let dropped_pool = dropped_low.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(dropped_pool.modifiers[0].dropped_ids[0].as_u64(), 0);

    let (successes, _) = run("2d6cs>=5", &[1, u64::MAX]);
    assert_eq!(successes.value, integer(1));
    assert_eq!(
        successes.trace.node_evaluations[0]
            .pool
            .as_ref()
            .unwrap()
            .reduction,
        fourfaam_dice_engine::fdn::PoolReduction::CountSuccess(
            fourfaam_dice_engine::fdn::Condition::new(
                fourfaam_dice_engine::fdn::Comparison::GreaterOrEqual,
                5,
            ),
        )
    );

    let (empty_sum, _) = run("d6kh0", &[1]);
    assert_eq!(empty_sum.value, integer(0));
    assert!(
        empty_sum.trace.node_evaluations[0]
            .pool
            .as_ref()
            .unwrap()
            .final_active
            .is_empty()
    );
}

#[test]
fn default_explosion_trigger_stays_the_original_definition_maximum() {
    let (capped_below_max, rng) = run("d6ma5!", &[u64::MAX]);
    assert_eq!(capped_below_max.value, integer(5));
    assert_eq!(
        rng.calls, 1,
        "ma5 changes the active value but not the die definition"
    );
    assert_eq!(
        capped_below_max.trace.node_evaluations[0]
            .pool
            .as_ref()
            .unwrap()
            .samples
            .len(),
        1
    );

    let (raised_to_max, _) = run("d6mi6!", &[1, 1]);
    assert_eq!(raised_to_max.value, integer(7));
    let pool = raised_to_max.trace.node_evaluations[0]
        .pool
        .as_ref()
        .unwrap();
    assert_eq!(pool.samples[0].sampled_value, 1);
    assert_eq!(pool.samples[0].value, 6);
    assert_eq!(pool.samples[1].lineage, DieLineage::Explosion);
}

#[test]
fn selection_ties_choose_earlier_creation_and_survivors_remain_in_creation_order() {
    let words = [(1_u64 << 63) + 1, u64::MAX, u64::MAX, 1];
    let (kept, _) = run("4d6kh2", &words);
    assert_eq!(kept.value, integer(12));
    let pool = kept.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(
        pool.modifiers[0]
            .after
            .iter()
            .map(|die| die.id.as_u64())
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(
        pool.modifiers[0]
            .dropped_ids
            .iter()
            .map(|id| id.as_u64())
            .collect::<Vec<_>>(),
        [0, 3]
    );
    assert_eq!(pool.samples[0].state, DieState::Dropped);
    assert_eq!(pool.samples[1].state, DieState::Active);
    assert_eq!(pool.samples[2].state, DieState::Active);

    let (dropped, _) = run("4d6dh1", &words);
    assert_eq!(dropped.value, integer(11));
    let dropped_pool = dropped.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(dropped_pool.modifiers[0].dropped_ids[0].as_u64(), 1);
}

#[test]
fn face_bounds_preserve_sampled_face_and_failure_count_uses_explicit_condition() {
    let (result, _) = run("2d6mi4ma5cf<5", &[1, u64::MAX]);
    assert_eq!(result.value, integer(1));
    let pool = result.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(pool.samples[0].sampled_value, 1);
    assert_eq!(pool.samples[0].value, 4);
    assert_eq!(pool.samples[1].sampled_value, 6);
    assert_eq!(pool.samples[1].value, 5);
    assert_eq!(
        pool.reduction,
        fourfaam_dice_engine::fdn::PoolReduction::CountFailure(
            fourfaam_dice_engine::fdn::Condition::new(
                fourfaam_dice_engine::fdn::Comparison::Less,
                5,
            )
        )
    );
    assert_eq!(pool.modifiers[2].scalar_result, Some(integer(1)));
    assert_eq!(pool.modifiers[0].before[0].value, 1);
    assert_eq!(pool.modifiers[0].after[0].value, 4);
}

#[test]
fn arithmetic_functions_rational_values_and_rounding_are_exact() {
    let (nested, _) = run("min(1/3,max(2/3,5/6))+round(3/2)", &[]);
    assert_eq!(nested.value, ExactRational::new(7, 3).unwrap());
    assert_eq!(
        nested.trace.node_evaluations.last().unwrap().value,
        nested.value
    );
    assert!(nested.trace.node_evaluations.iter().any(|entry| {
        matches!(
            entry.operation,
            ScalarOperation::Function {
                function: Function::Min,
                ..
            }
        ) && entry.value == ExactRational::new(1, 3).unwrap()
    }));

    let (remainder, _) = run("(-7/3)%(2/3)", &[]);
    assert_eq!(remainder.value, ExactRational::new(-1, 3).unwrap());
    let (round_default, _) = run("round(-3/2)", &[]);
    assert_eq!(round_default.value, integer(-2));

    let config = EvaluationConfig {
        rounding: RoundingConfig {
            mode: RoundingMode::Down,
            convention: RoundingConvention::Magnitude,
            minimum_magnitude: None,
        },
        ..EvaluationConfig::default()
    };
    let (round_down, _) = run_with_config("round(-3/2)", &[], config);
    assert_eq!(round_down.value, integer(-1));

    for (source, expected) in [("floor(-3/2)", -2), ("ceil(-3/2)", -1), ("trunc(-3/2)", -1)] {
        let (result, _) = run(source, &[]);
        assert_eq!(result.value, integer(expected), "{source}");
    }

    let (clamped, _) = run("clamp(9,2,5)", &[]);
    assert_eq!(clamped.value, integer(5));
    let (unary_and_product, _) = run("-(2+3)*4", &[]);
    assert_eq!(unary_and_product.value, integer(-20));
    let (absolute, _) = run("abs(-3/2)", &[]);
    assert_eq!(absolute.value, ExactRational::new(3, 2).unwrap());
}

#[test]
fn arithmetic_domain_errors_are_exact_and_contextualized() {
    let division = parse("1/(2-2)").unwrap();
    let root = division.root();
    let mut rng = ScriptedRng::new(&[]);
    let error = evaluate(&division, &mut rng, EvaluationConfig::default()).unwrap_err();
    assert_eq!(error.node, Some(root));
    assert_eq!(
        error.kind,
        EvaluationErrorKind::Exact(ExactError::DivisionByZero)
    );

    let reversed = parse("clamp(1,3,2)").unwrap();
    let mut rng = ScriptedRng::new(&[]);
    let error = evaluate(&reversed, &mut rng, EvaluationConfig::default()).unwrap_err();
    assert!(matches!(
        error.kind,
        EvaluationErrorKind::Exact(ExactError::ReversedBounds)
    ));

    let overflow = parse("170141183460469231731687303715884105727+1").unwrap();
    let root = overflow.root();
    let mut rng = ScriptedRng::new(&[]);
    let error = evaluate(&overflow, &mut rng, EvaluationConfig::default()).unwrap_err();
    assert_eq!(error.node, Some(root));
    assert!(matches!(
        error.kind,
        EvaluationErrorKind::Exact(ExactError::Overflow {
            operation: ExactOperation::Addition,
            ..
        })
    ));
}

#[test]
fn zero_raw_cap_allows_deterministic_explosions_but_logical_caps_remain_independent() {
    let mut config = EvaluationConfig::default();
    config.expression_limits.dice.max_logical_draws = Some(9);
    config.expression_limits.dice.max_raw_rng_calls = Some(0);
    let mut rng = ScriptedRng::new(&[]);
    let result = evaluate(&parse("d1!{2}!{2}").unwrap(), &mut rng, config).unwrap();
    assert_eq!(result.value, integer(9));
    assert_eq!(rng.calls, 0);
    assert_eq!(result.budget_usage.logical_draws, 9);
    assert_eq!(result.budget_usage.raw_rng_calls, 0);

    let source = "d1!{2}!{2}+2d2!>=1{2}!>=1{2}";
    let mut config = EvaluationConfig::default();
    config.expression_limits.dice.max_logical_draws = Some(27);
    config.expression_limits.dice.max_raw_rng_calls = Some(18);
    let mut rng = ScriptedRng::new(&[u64::MAX; 18]);
    let result = evaluate(&parse(source).unwrap(), &mut rng, config).unwrap();
    assert_eq!(result.budget_usage.logical_draws, 27);
    assert_eq!(result.budget_usage.raw_rng_calls, 18);
    assert_eq!(rng.calls, 18, "only the d2 draws invoke the raw provider");

    let mut logical_too_low = EvaluationConfig::default();
    logical_too_low.expression_limits.dice.max_logical_draws = Some(8);
    logical_too_low.expression_limits.dice.max_raw_rng_calls = Some(0);
    let mut rng = ScriptedRng::new(&[]);
    let error = evaluate(&parse("d1!{2}!{2}").unwrap(), &mut rng, logical_too_low).unwrap_err();
    assert!(matches!(error.kind, EvaluationErrorKind::Validation(_)));
    assert_eq!(rng.calls, 0);

    let mut raw_too_low = EvaluationConfig::default();
    raw_too_low.expression_limits.dice.max_logical_draws = Some(9);
    raw_too_low.expression_limits.dice.max_raw_rng_calls = Some(8);
    let mut rng = ScriptedRng::new(&[]);
    let error = evaluate(&parse("d2!>=1{2}!>=1{2}").unwrap(), &mut rng, raw_too_low).unwrap_err();
    assert!(matches!(error.kind, EvaluationErrorKind::Validation(_)));
    assert_eq!(rng.calls, 0);
}

#[test]
fn repeated_custom_face_values_still_require_raw_sampling() {
    let expression = parse("d[5,5]").unwrap();
    let mut no_raw = EvaluationConfig::default();
    no_raw.expression_limits.dice.max_raw_rng_calls = Some(0);
    let mut rng = ScriptedRng::new(&[1]);
    assert!(matches!(
        evaluate(&expression, &mut rng, no_raw).unwrap_err().kind,
        EvaluationErrorKind::Validation(_)
    ));
    assert_eq!(rng.calls, 0);

    let mut one_raw = EvaluationConfig::default();
    one_raw.expression_limits.dice.max_raw_rng_calls = Some(1);
    let mut rng = ScriptedRng::new(&[1]);
    let result = evaluate(&expression, &mut rng, one_raw).unwrap();
    assert_eq!(rng.calls, 1);
    assert_eq!(result.budget_usage.logical_draws, 1);
    assert_eq!(result.budget_usage.raw_rng_calls, 1);
    let pool = result.trace.node_evaluations[0].pool.as_ref().unwrap();
    assert_eq!(pool.samples[0].face_index, 0);
    assert_eq!(pool.samples[0].sampled_value, 5);
}

#[test]
fn preflight_expression_draw_trace_and_raw_limits_do_not_consume_rng() {
    let expression = parse("d6+2").unwrap();
    let mut too_shallow = EvaluationConfig::default();
    too_shallow.expression_limits.max_depth = Some(1);
    let mut rng = ScriptedRng::new(&[1]);
    assert!(matches!(
        evaluate(&expression, &mut rng, too_shallow)
            .unwrap_err()
            .kind,
        EvaluationErrorKind::Validation(_)
    ));
    assert_eq!(rng.calls, 0);

    let mut no_draws = EvaluationConfig::default();
    no_draws.expression_limits.dice.max_logical_draws = Some(0);
    let mut rng = ScriptedRng::new(&[1]);
    assert!(matches!(
        evaluate(&expression, &mut rng, no_draws).unwrap_err().kind,
        EvaluationErrorKind::Validation(_)
    ));
    assert_eq!(rng.calls, 0);

    let mut no_raw = EvaluationConfig::default();
    no_raw.expression_limits.dice.max_raw_rng_calls = Some(0);
    let mut rng = ScriptedRng::new(&[1]);
    assert!(matches!(
        evaluate(&expression, &mut rng, no_raw).unwrap_err().kind,
        EvaluationErrorKind::Validation(_)
    ));
    assert_eq!(rng.calls, 0);

    let no_trace = EvaluationConfig {
        max_trace_entries: Some(2),
        ..EvaluationConfig::default()
    };
    let mut rng = ScriptedRng::new(&[1]);
    assert!(matches!(
        evaluate(&parse("d6").unwrap(), &mut rng, no_trace)
            .unwrap_err()
            .kind,
        EvaluationErrorKind::TraceLimitExceeded { .. }
    ));
    assert_eq!(rng.calls, 0);
}

#[test]
fn dynamic_work_raw_draw_and_trace_exhaustion_are_structured() {
    let mut work = EvaluationConfig::default();
    work.expression_limits.dice.max_work_units = Some(6);
    let mut rng = ScriptedRng::new(&[1]);
    let error = evaluate(&parse("d6").unwrap(), &mut rng, work).unwrap_err();
    assert!(matches!(
        error.kind,
        EvaluationErrorKind::Core(Error::LimitExceeded {
            resource: ResourceLimit::WorkUnits,
            ..
        })
    ));
    assert_eq!(
        rng.calls, 1,
        "runtime work exhaustion may follow a consumed roll"
    );

    let mut raw = EvaluationConfig::default();
    raw.expression_limits.dice.max_raw_rng_calls = Some(1);
    let mut rng = ScriptedRng::new(&[0, 1]);
    let error = evaluate(&parse("d6").unwrap(), &mut rng, raw).unwrap_err();
    assert!(matches!(
        error.kind,
        EvaluationErrorKind::Core(Error::LimitExceeded {
            resource: ResourceLimit::RawRngCalls,
            ..
        })
    ));
    assert_eq!(
        rng.calls, 1,
        "the rejected candidate is counted before the next provider call"
    );

    let mut draws = EvaluationConfig::default();
    draws.expression_limits.dice.max_logical_draws = Some(1);
    let mut rng = ScriptedRng::new(&[1, u64::MAX]);
    let error = evaluate(&parse("d6r=1").unwrap(), &mut rng, draws).unwrap_err();
    assert_eq!(error.modifier_index, Some(0));
    assert!(matches!(
        error.kind,
        EvaluationErrorKind::Core(Error::LimitExceeded {
            resource: ResourceLimit::LogicalDraws,
            ..
        })
    ));
    assert_eq!(rng.calls, 1);

    let trace = EvaluationConfig {
        max_trace_entries: Some(3),
        ..EvaluationConfig::default()
    };
    let mut rng = ScriptedRng::new(&[1]);
    let error = evaluate(&parse("d6").unwrap(), &mut rng, trace).unwrap_err();
    assert!(matches!(
        error.kind,
        EvaluationErrorKind::TraceLimitExceeded { .. }
    ));
    assert_eq!(
        rng.calls, 1,
        "dynamic snapshots are charged after the sampled value"
    );
}

#[test]
fn runtime_selection_count_is_never_silently_clamped() {
    let expression = parse("d6!kh3").unwrap();
    let mut rng = ScriptedRng::new(&[1]);
    let error = evaluate(&expression, &mut rng, EvaluationConfig::default()).unwrap_err();
    assert_eq!(error.node, Some(expression.root()));
    assert_eq!(error.modifier_index, Some(1));
    assert_eq!(
        error.kind,
        EvaluationErrorKind::InvalidSelection {
            requested: 3,
            active: 1,
        }
    );
    assert_eq!(rng.calls, 1);
}

#[test]
fn long_programmatically_constructed_scalar_chains_evaluate_iteratively() {
    let limits = ExpressionLimits::unlimited();
    let mut builder = ExpressionBuilder::with_limits(limits);
    let mut root = builder.integer(1).unwrap();
    for _ in 0..5_000 {
        let right = builder.integer(1).unwrap();
        root = builder.binary(BinaryOperator::Add, root, right).unwrap();
    }
    let expression = builder.build(root).unwrap();
    let mut config = EvaluationConfig::with_limits(limits);
    config.max_trace_entries = None;
    let mut rng = ScriptedRng::new(&[]);
    let result = evaluate(&expression, &mut rng, config).unwrap();
    assert_eq!(result.value, integer(5_001));
    assert_eq!(result.trace.node_evaluations.len(), 10_001);
    assert_eq!(rng.calls, 0);
}

#[test]
fn statically_known_nonterminating_modifiers_are_rejected_without_rng() {
    let expression = parse("d1r=1").unwrap_err();
    assert!(matches!(
        expression.kind(),
        fourfaam_dice_engine::fdn::ParseErrorKind::Ast(_)
    ));
    let transformed_nontermination = parse("d6mi6r>=1").unwrap_err();
    assert!(matches!(
        transformed_nontermination.kind(),
        fourfaam_dice_engine::fdn::ParseErrorKind::Ast(_)
    ));
    // Also cover the exact evaluator's validation path for an AST created with
    // trusted limits when static local validation still applies.
    let mut builder = ExpressionBuilder::new();
    let root = builder
        .pool(
            1,
            PoolFaces::Standard { sides: 2 },
            vec![fourfaam_dice_engine::fdn::PoolModifier::Reroll {
                mode: fourfaam_dice_engine::fdn::RerollMode::Recursive,
                condition: fourfaam_dice_engine::fdn::Condition::new(
                    fourfaam_dice_engine::fdn::Comparison::GreaterOrEqual,
                    1,
                ),
            }],
        )
        .unwrap_err();
    assert!(matches!(
        root,
        fourfaam_dice_engine::fdn::FdnError::InvalidExpression { .. }
    ));
}

#[test]
fn trace_budget_usage_counts_retained_entries_and_public_result_is_self_describing() {
    let (result, _) = run("2d6kh1+3", &[1, u64::MAX]);
    assert_eq!(result.trace.root, parse("2d6kh1+3").unwrap().root());
    assert_eq!(result.trace.final_value, result.value);
    assert_eq!(result.trace_usage.entries, 14);
    assert!(result.trace_usage.entries > 0);
    assert!(result.budget_usage.work_units >= result.trace_usage.entries);
}

#[test]
fn fixed_function_trace_records_arguments_without_changing_argument_order() {
    let expression = parse("max(d6,abs(-2))").unwrap();
    let root = expression.root();
    let mut rng = ScriptedRng::new(&[u64::MAX]);
    let result = evaluate(&expression, &mut rng, EvaluationConfig::default()).unwrap();
    assert_eq!(result.value, integer(6));
    let root_trace = result
        .trace
        .node_evaluations
        .iter()
        .find(|entry| entry.node == root)
        .unwrap();
    assert!(matches!(
        &root_trace.operation,
        fourfaam_dice_engine::fdn::ScalarOperation::Function {
            function: Function::Max,
            arguments,
        } if arguments.len() == 2
    ));
}
