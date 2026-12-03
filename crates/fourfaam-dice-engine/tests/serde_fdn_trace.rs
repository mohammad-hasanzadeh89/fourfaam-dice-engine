#![cfg(all(feature = "serde", feature = "expressions"))]

use fourfaam_dice_engine::exact::{
    ExactRational, RoundingConfig, RoundingConvention, RoundingMode,
};
use fourfaam_dice_engine::fdn::eval::serde_trace::{
    FDN_TRACE_SCHEMA_VERSION, MAX_SERDE_TRACE_UNITS,
};
use fourfaam_dice_engine::fdn::{
    EvaluationConfig, EvaluationResult, EvaluationTrace, ExpressionLimits, evaluate, parse,
};
use fourfaam_dice_engine::rng::RawU64Rng;
use serde_json::{Value, json};

#[derive(Debug)]
struct ScriptedRng {
    values: Vec<u64>,
    calls: usize,
}

impl ScriptedRng {
    fn new(values: &[u64]) -> Self {
        Self {
            values: values.to_vec(),
            calls: 0,
        }
    }
}

impl RawU64Rng for ScriptedRng {
    fn next_raw_u64(&mut self) -> u64 {
        let value = self.values.get(self.calls).copied().unwrap_or(u64::MAX);
        self.calls += 1;
        value
    }
}

fn entry_payload_mut<'a>(entries: &'a mut [Value], variant: &str) -> &'a mut Value {
    entries
        .iter_mut()
        .find_map(|entry| entry.get_mut(variant))
        .unwrap()
}

fn layered_result() -> (fourfaam_dice_engine::fdn::Expression, EvaluationResult) {
    let expression = parse("(2d[1,1,2,3]ro1!{1}mi2ma3dh1)/3 + 1/2").unwrap();
    // Initial faces are 1 and 3; the reroll is 2; the bounded explosion
    // appends 1. Duplicate physical faces at positions 0 and 1 stay distinct.
    let mut rng = ScriptedRng::new(&[0, u64::MAX, 2_u64 << 62, 0]);
    let result = evaluate(&expression, &mut rng, EvaluationConfig::default()).unwrap();
    assert_eq!(rng.calls, 4);
    (expression, result)
}

#[test]
fn config_and_full_evaluation_result_roundtrip_preserve_trace_and_exact_values() {
    let config = EvaluationConfig {
        expression_limits: ExpressionLimits::unlimited(),
        rounding: RoundingConfig {
            mode: RoundingMode::HalfDown,
            convention: RoundingConvention::Directional,
            minimum_magnitude: None,
        },
        max_trace_entries: None,
    };
    let config_wire = serde_json::to_value(config).unwrap();
    assert_eq!(config_wire["max_trace_entries"], Value::Null);
    assert_eq!(config_wire["rounding"]["minimum_magnitude"], Value::Null);
    assert_eq!(
        serde_json::from_value::<EvaluationConfig>(config_wire).unwrap(),
        config
    );

    let (expression, result) = layered_result();
    assert_eq!(result.value, ExactRational::from_parts(11, 6).unwrap());
    result.validate_against_expression(&expression).unwrap();
    let wire = serde_json::to_value(&result).unwrap();
    assert_eq!(wire["schema_version"], FDN_TRACE_SCHEMA_VERSION);
    assert_eq!(wire["fdn_version"], 1);
    assert_eq!(wire["value"]["numerator"], "11");
    assert_eq!(wire["value"]["denominator"], "6");
    let entries = wire["trace"]["entries"].as_array().unwrap();
    assert_eq!(entries.len() as u64, result.trace_usage.entries);
    assert!(entries.iter().all(|entry| {
        entry
            .as_object()
            .is_some_and(|object| object.len() == 1 && !object.contains_key("type"))
    }));
    assert!(entries.iter().any(|entry| {
        entry
            .get("node")
            .and_then(|node| node.get("operation"))
            .and_then(Value::as_object)
            .is_some_and(|operation| operation.len() == 1 && !operation.contains_key("type"))
    }));

    let restored: EvaluationResult = serde_json::from_value(wire).unwrap();
    assert_eq!(restored, result);
    restored.validate_against_expression(&expression).unwrap();
    let trace_wire = serde_json::to_value(&result.trace).unwrap();
    let restored_trace: EvaluationTrace = serde_json::from_value(trace_wire).unwrap();
    assert_eq!(restored_trace, result.trace);

    let pool = result
        .trace
        .node_evaluations
        .iter()
        .find_map(|node| node.pool.as_ref())
        .unwrap();
    assert_eq!(pool.samples.len(), 4);
    assert_eq!(pool.samples[0].face_index, 0);
    assert_eq!(pool.samples[0].sampled_value, 1);
    assert_eq!(pool.samples[2].sampled_value, 2);
    assert_eq!(
        pool.samples[3].lineage,
        fourfaam_dice_engine::fdn::DieLineage::Explosion
    );
    assert_eq!(pool.modifiers.len(), 5);
    assert!(!pool.modifiers[4].dropped_ids.is_empty());
}

#[test]
fn wide_signed_and_unsigned_rational_parts_use_exact_decimal_strings() {
    let mut builder = fourfaam_dice_engine::fdn::ExpressionBuilder::new();
    let root = builder.integer(i128::MIN).unwrap();
    let min_expression = builder.build(root).unwrap();
    let mut rng = ScriptedRng::new(&[]);
    let min_result = evaluate(&min_expression, &mut rng, EvaluationConfig::default()).unwrap();
    let min_wire = serde_json::to_value(&min_result).unwrap();
    assert_eq!(min_wire["value"]["numerator"], i128::MIN.to_string());
    assert_eq!(min_wire["value"]["denominator"], "1");
    let min_decoded: EvaluationResult = serde_json::from_value(min_wire).unwrap();
    assert_eq!(min_decoded.value, ExactRational::from_integer(i128::MIN));

    let wide_expression = parse("1/18446744073709551615/18446744073709551615").unwrap();
    let wide_result = evaluate(&wide_expression, &mut rng, EvaluationConfig::default()).unwrap();
    let wide_wire = serde_json::to_value(&wide_result).unwrap();
    assert_eq!(
        wide_wire["value"]["denominator"],
        "340282366920938463426481119284349108225"
    );
    assert_eq!(
        serde_json::from_value::<EvaluationResult>(wide_wire).unwrap(),
        wide_result
    );
}

#[test]
fn missing_nullable_fields_and_unsupported_schema_are_rejected() {
    let config = serde_json::to_value(EvaluationConfig::default()).unwrap();
    let mut missing_trace_limit = config.clone();
    missing_trace_limit
        .as_object_mut()
        .unwrap()
        .remove("max_trace_entries");
    assert!(serde_json::from_value::<EvaluationConfig>(missing_trace_limit).is_err());
    let mut missing_rounding_minimum = config;
    missing_rounding_minimum["rounding"]
        .as_object_mut()
        .unwrap()
        .remove("minimum_magnitude");
    assert!(serde_json::from_value::<EvaluationConfig>(missing_rounding_minimum).is_err());

    let (_, result) = layered_result();
    let mut missing_parent_id = serde_json::to_value(&result).unwrap();
    let entries = missing_parent_id["trace"]["entries"]
        .as_array_mut()
        .unwrap();
    let initial_sample = entries
        .iter_mut()
        .find_map(|entry| {
            let sample = entry.get_mut("sample")?;
            sample["is_initial"].as_bool().unwrap().then_some(sample)
        })
        .unwrap();
    initial_sample.as_object_mut().unwrap().remove("parent_id");
    assert!(serde_json::from_value::<EvaluationResult>(missing_parent_id).is_err());

    let mut missing_modifier_result = serde_json::to_value(&result).unwrap();
    let entries = missing_modifier_result["trace"]["entries"]
        .as_array_mut()
        .unwrap();
    let modifier = entries
        .iter_mut()
        .find_map(|entry| entry.get_mut("modifier"))
        .unwrap();
    assert!(modifier["scalar_result"].is_null());
    modifier.as_object_mut().unwrap().remove("scalar_result");
    assert!(serde_json::from_value::<EvaluationResult>(missing_modifier_result).is_err());

    let mut missing_explosion_condition = serde_json::to_value(&result).unwrap();
    let entries = missing_explosion_condition["trace"]["entries"]
        .as_array_mut()
        .unwrap();
    let explosion = entries
        .iter_mut()
        .find_map(|entry| {
            entry
                .get_mut("modifier")?
                .get_mut("modifier")?
                .get_mut("explode")
        })
        .unwrap();
    assert!(explosion["condition"].is_null());
    explosion.as_object_mut().unwrap().remove("condition");
    assert!(serde_json::from_value::<EvaluationResult>(missing_explosion_condition).is_err());

    let mut wire = serde_json::to_value(&result).unwrap();
    wire["schema_version"] = json!(999);
    assert!(serde_json::from_value::<EvaluationResult>(wire).is_err());
    let mut wire = serde_json::to_value(&result).unwrap();
    wire["fdn_version"] = json!(999);
    assert!(serde_json::from_value::<EvaluationResult>(wire).is_err());
}

#[test]
fn malformed_owners_lineage_and_root_final_values_are_rejected() {
    let (_, result) = layered_result();
    let mut wire = serde_json::to_value(&result).unwrap();
    let entries = wire["trace"]["entries"].as_array_mut().unwrap();
    let sample = entry_payload_mut(entries, "sample");
    sample["parent_id"] = json!(123_456);
    assert!(serde_json::from_value::<EvaluationResult>(wire).is_err());

    let mut wire = serde_json::to_value(&result).unwrap();
    let entries = wire["trace"]["entries"].as_array_mut().unwrap();
    let reference = entry_payload_mut(entries, "node_reference");
    reference["owner_node"] = json!(u32::MAX);
    assert!(serde_json::from_value::<EvaluationResult>(wire).is_err());

    let mut wire = serde_json::to_value(&result).unwrap();
    wire["trace"]["final_value"]["numerator"] = json!("0");
    assert!(serde_json::from_value::<EvaluationResult>(wire).is_err());
}

#[test]
fn expression_check_detects_operation_and_face_mapping_mismatches() {
    let (expression, result) = layered_result();
    let mut wire = serde_json::to_value(&result).unwrap();
    let entries = wire["trace"]["entries"].as_array_mut().unwrap();
    let integer = entries
        .iter_mut()
        .find_map(|entry| {
            let node = entry.get_mut("node")?;
            node.get("operation")?.get("integer")?;
            Some(node)
        })
        .unwrap();
    integer["operation"]["integer"]["value"] = json!("42");
    // Structural decoding does not replay a scalar operation; the explicit
    // expression check identifies the exact operation/expression mismatch.
    let altered: EvaluationResult = serde_json::from_value(wire).unwrap();
    assert!(altered.validate_against_expression(&expression).is_err());

    let mut wire = serde_json::to_value(&result).unwrap();
    let entries = wire["trace"]["entries"].as_array_mut().unwrap();
    let sample = entry_payload_mut(entries, "sample");
    sample["sampled_value"] = json!("999");
    let before = entries
        .iter_mut()
        .find_map(|entry| {
            let snapshot = entry.get_mut("modifier_snapshot")?;
            (snapshot["stage"] == "before" && snapshot["position"] == 0).then_some(snapshot)
        })
        .unwrap();
    before["value"] = json!("999");
    let altered: EvaluationResult = serde_json::from_value(wire).unwrap();
    assert!(altered.validate_against_expression(&expression).is_err());
}

#[test]
fn result_counters_must_cover_local_trace_even_when_batches_are_cumulative() {
    let (_, result) = layered_result();
    let mut wire = serde_json::to_value(&result).unwrap();
    wire["trace_usage"]["entries"] = json!(0);
    assert!(serde_json::from_value::<EvaluationResult>(wire).is_err());
    let mut wire = serde_json::to_value(&result).unwrap();
    wire["budget_usage"]["logical_draws"] = json!(0);
    assert!(serde_json::from_value::<EvaluationResult>(wire).is_err());

    let mut cumulative_wire = serde_json::to_value(&result).unwrap();
    cumulative_wire["trace_usage"]["entries"] =
        json!(result.trace_usage.entries.saturating_add(100));
    cumulative_wire["budget_usage"]["logical_draws"] =
        json!(result.budget_usage.logical_draws.saturating_add(100));
    let cumulative: EvaluationResult = serde_json::from_value(cumulative_wire).unwrap();
    assert_eq!(cumulative.trace, result.trace);
    assert!(cumulative.trace_usage.entries > result.trace_usage.entries);
    assert!(cumulative.budget_usage.logical_draws > result.budget_usage.logical_draws);
    assert_eq!(MAX_SERDE_TRACE_UNITS, 1_000_000);
}

#[test]
fn malformed_non_tag_payload_is_rejected_from_a_manageable_adversarial_fixture() {
    let (_, result) = layered_result();
    let mut wire = serde_json::to_value(&result).unwrap();
    let entries = wire["trace"]["entries"].as_array_mut().unwrap();
    let node = entries
        .iter_mut()
        .find_map(|entry| entry.get_mut("node"))
        .unwrap();
    node["value"] = Value::Array(
        (0..4_096)
            .map(|index| json!({"nested": [index, {"payload": "malformed"}]}))
            .collect(),
    );

    // This bounded fixture models an attacker placing a large structured value
    // in a field that must be an exact rational. It remains small enough for a
    // regular test while exercising direct typed decoding of the external tag.
    let input = serde_json::to_string(&wire).unwrap();
    assert!(serde_json::from_str::<EvaluationResult>(&input).is_err());
}
