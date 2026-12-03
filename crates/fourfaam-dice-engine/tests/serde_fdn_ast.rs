#![cfg(all(feature = "serde", feature = "expressions"))]

use fourfaam_dice_engine::exact::ExactRational;
use fourfaam_dice_engine::fdn::{
    BinaryOperator, Comparison, Condition, EvaluationConfig, Expression, ExpressionBuilder,
    ExpressionLimits, FaceBound, Function, NodeId, PoolFaces, PoolModifier, RerollMode,
    UnaryOperator, evaluate, parse,
};
use fourfaam_dice_engine::rng::RawU64Rng;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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

fn assert_same_ast(left: &Expression, right: &Expression) {
    assert_eq!(left.version(), right.version());
    assert_eq!(left.root(), right.root());
    assert_eq!(left.nodes(), right.nodes());
    assert_eq!(left.validation_report(), right.validation_report());
}

fn broad_programmatic_expression() -> Expression {
    let mut builder = ExpressionBuilder::new();
    let custom = builder
        .pool(
            1,
            PoolFaces::Custom(vec![i128::MIN, -1, 0, 5, i128::MAX, i128::MAX]),
            vec![
                PoolModifier::Reroll {
                    mode: RerollMode::Once,
                    condition: Condition::equal(0),
                },
                PoolModifier::Reroll {
                    mode: RerollMode::Recursive,
                    condition: Condition::equal(i128::MAX),
                },
                PoolModifier::Explode {
                    condition: None,
                    max_extra_rolls: Some(1),
                },
                PoolModifier::KeepHighest(1),
                PoolModifier::KeepLowest(1),
                PoolModifier::DropHighest(0),
                PoolModifier::DropLowest(0),
                PoolModifier::FaceBound(FaceBound::Minimum(-100)),
                PoolModifier::FaceBound(FaceBound::Maximum(100)),
                PoolModifier::CountSuccess(Condition::new(Comparison::GreaterOrEqual, 0)),
            ],
        )
        .unwrap();
    let failures = builder
        .pool(
            1,
            PoolFaces::Standard { sides: 6 },
            vec![PoolModifier::CountFailure(Condition::new(
                Comparison::GreaterOrEqual,
                4,
            ))],
        )
        .unwrap();
    let percentile = builder.pool(1, PoolFaces::Percentile, Vec::new()).unwrap();
    let fate = builder.pool(1, PoolFaces::Fate, Vec::new()).unwrap();
    let first = builder
        .binary(BinaryOperator::Add, custom, failures)
        .unwrap();
    let second = builder
        .binary(BinaryOperator::Subtract, percentile, fate)
        .unwrap();
    let pools = builder.binary(BinaryOperator::Add, first, second).unwrap();
    let four = builder.integer(4).unwrap();
    let negative_four = builder.unary(UnaryOperator::Minus, four).unwrap();
    let value = builder
        .binary(BinaryOperator::Add, pools, negative_four)
        .unwrap();
    let lower = builder.integer(-1_000).unwrap();
    let upper = builder.integer(1_000).unwrap();
    let root = builder
        .function(Function::Clamp, vec![value, lower, upper])
        .unwrap();
    builder.build(root).unwrap()
}

#[test]
fn parsed_expression_roundtrips_with_a_stable_versioned_flat_schema() {
    let expression = parse("2d6ro1kh1 + abs(-3)").unwrap();
    let encoded = serde_json::to_string(&expression).unwrap();
    let json: Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["fdn_version"], 1);
    assert!(json["entries"].is_array());
    assert!(json["entries"][0].get("node").is_some());
    assert!(
        json["entries"][0]["node"]["kind"]
            .get("dice_pool")
            .is_some()
    );
    assert!(json["entries"].as_array().unwrap().iter().all(|entry| {
        entry.get("custom_face").is_none() || entry["custom_face"]["value"].is_string()
    }));

    let decoded: Expression = serde_json::from_str(&encoded).unwrap();
    assert_same_ast(&expression, &decoded);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), encoded);

    let grouped = parse("1 - (2 - 3)").unwrap();
    let grouped_wire = serde_json::to_string(&grouped).unwrap();
    let grouped_decoded: Expression = serde_json::from_str(&grouped_wire).unwrap();
    assert_same_ast(&grouped, &grouped_decoded);

    let wide_sides = parse("d18446744073709551615").unwrap();
    let wide_wire = serde_json::to_value(&wide_sides).unwrap();
    assert_eq!(
        wide_wire["entries"][0]["node"]["kind"]["dice_pool"]["faces"]["standard"]["sides"],
        json!(u64::MAX)
    );
    assert_same_ast(&wide_sides, &serde_json::from_value(wide_wire).unwrap());
}

#[test]
fn programmatic_ast_keeps_occurrences_wide_faces_duplicates_modifiers_and_trace_parity() {
    let expression = broad_programmatic_expression();
    let wire = serde_json::to_value(&expression).unwrap();
    let entries = wire["entries"].as_array().unwrap();
    let values: Vec<&Value> = entries
        .iter()
        .filter(|entry| entry.get("custom_face").is_some())
        .map(|entry| &entry["custom_face"]["value"])
        .collect();
    assert_eq!(values.len(), 6);
    assert_eq!(values[0].as_str().unwrap(), i128::MIN.to_string());
    assert_eq!(values[4].as_str().unwrap(), i128::MAX.to_string());
    assert_eq!(
        values[4], values[5],
        "duplicate physical faces stay ordered"
    );
    assert_eq!(expression.root().as_u32(), 12);

    let decoded: Expression = serde_json::from_value(wire).unwrap();
    assert_same_ast(&expression, &decoded);
    let words = [u64::MAX, u64::MAX, 1, u64::MAX, u64::MAX, u64::MAX];
    let mut original_rng = ScriptedRng::new(&words);
    let original = evaluate(&expression, &mut original_rng, EvaluationConfig::default()).unwrap();
    let mut decoded_rng = ScriptedRng::new(&words);
    let restored = evaluate(&decoded, &mut decoded_rng, EvaluationConfig::default()).unwrap();
    assert_eq!(original.value, ExactRational::from_integer(96));
    assert_eq!(original, restored);
    assert_eq!(original_rng.calls, decoded_rng.calls);
    assert_eq!(original_rng.calls, 6);
    assert_eq!(original.trace.node_evaluations[0].node.as_u32(), 0);
}

#[test]
fn explosion_options_are_required_nullable_and_round_trip_without_changing_bounds() {
    let build_expression = |condition, max_extra_rolls| {
        let mut builder = ExpressionBuilder::new();
        let pool = builder
            .pool(
                1,
                PoolFaces::Standard { sides: 6 },
                vec![PoolModifier::Explode {
                    condition,
                    max_extra_rolls,
                }],
            )
            .unwrap();
        builder.build(pool).unwrap()
    };

    let unbounded = build_expression(None, None);
    let unbounded_wire = serde_json::to_value(&unbounded).unwrap();
    let modifier_entry = unbounded_wire["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry.get("modifier").is_some())
        .unwrap();
    assert_eq!(
        modifier_entry["modifier"]["modifier"]
            .as_object()
            .unwrap()
            .len(),
        1
    );
    assert!(modifier_entry["modifier"]["modifier"]["explode"]["condition"].is_null());
    assert!(modifier_entry["modifier"]["modifier"]["explode"]["max_extra_rolls"].is_null());
    let decoded: Expression = serde_json::from_value(unbounded_wire.clone()).unwrap();
    assert_same_ast(&unbounded, &decoded);

    for field in ["condition", "max_extra_rolls"] {
        let mut missing = unbounded_wire.clone();
        let modifier = missing["entries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry.get("modifier").is_some())
            .unwrap();
        modifier["modifier"]["modifier"]["explode"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(
            serde_json::from_value::<Expression>(missing).is_err(),
            "omitted explosion {field} was accepted"
        );
    }

    let bounded = build_expression(Some(Condition::equal(6)), Some(2));
    let bounded_wire = serde_json::to_value(&bounded).unwrap();
    let modifier = bounded_wire["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry.get("modifier").is_some())
        .unwrap();
    assert_eq!(
        modifier["modifier"]["modifier"]["explode"]["condition"]["value"],
        "6"
    );
    assert_eq!(
        modifier["modifier"]["modifier"]["explode"]["max_extra_rolls"],
        json!(2)
    );
    let decoded: Expression = serde_json::from_value(bounded_wire).unwrap();
    assert_same_ast(&bounded, &decoded);
}

#[test]
fn externally_tagged_entries_reject_wrong_typed_deep_payloads_before_generic_content_traversal() {
    // The node id is a sequence rather than a u32. Make that arbitrary wrong-typed
    // payload deeper than serde_json's generic recursion limit: direct typed
    // decoding rejects the sequence at its opening token instead of buffering it.
    let nested = format!("{}0{}", "[".repeat(256), "]".repeat(256));
    let input = format!(
        r#"{{"schema_version":1,"fdn_version":1,"root":0,"entries":[{{"node":{{"id":{nested},"kind":{{"integer":{{"value":"1"}}}}}}}}]}}"#
    );
    let error = serde_json::from_str::<Expression>(&input)
        .unwrap_err()
        .to_string();
    assert!(error.contains("expected u32"), "{error}");
}

#[test]
fn standalone_node_identity_is_an_inert_exact_u32_and_limits_are_serde_enabled() {
    let encoded = json!(u32::MAX);
    let id = serde_json::from_value::<NodeId>(encoded.clone()).unwrap();
    assert_eq!(serde_json::to_value(id).unwrap(), encoded);

    let limits = ExpressionLimits {
        max_source_bytes: Some(u64::MAX),
        max_nodes: None,
        max_depth: Some(0),
        dice: fourfaam_dice_engine::Limits {
            max_work_units: Some(0),
            max_logical_draws: None,
            max_raw_rng_calls: Some(u64::MAX),
            max_die_sides: Some(u64::MAX),
            max_face_list_len: Some(99),
        },
    };
    let value = serde_json::to_value(limits).unwrap();
    assert_eq!(value["max_source_bytes"], json!(u64::MAX));
    assert_eq!(
        serde_json::from_value::<ExpressionLimits>(value).unwrap(),
        limits
    );

    let unlimited = ExpressionLimits::unlimited();
    let unlimited_value = serde_json::to_value(unlimited).unwrap();
    for field in ["max_source_bytes", "max_nodes", "max_depth"] {
        assert!(unlimited_value[field].is_null(), "{field}");
    }
    for field in [
        "max_work_units",
        "max_logical_draws",
        "max_raw_rng_calls",
        "max_die_sides",
        "max_face_list_len",
    ] {
        assert!(unlimited_value["dice"][field].is_null(), "dice.{field}");
    }
    assert_eq!(
        serde_json::from_value::<ExpressionLimits>(unlimited_value.clone()).unwrap(),
        unlimited
    );

    for field in ["max_source_bytes", "max_nodes", "max_depth"] {
        let mut missing = unlimited_value.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<ExpressionLimits>(missing).is_err(),
            "omitted ExpressionLimits.{field} was accepted"
        );
    }
    for field in [
        "max_work_units",
        "max_logical_draws",
        "max_raw_rng_calls",
        "max_die_sides",
        "max_face_list_len",
    ] {
        let mut missing = unlimited_value.clone();
        missing["dice"].as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<ExpressionLimits>(missing).is_err(),
            "omitted ExpressionLimits.dice.{field} was accepted"
        );
    }
    assert!(serde_json::from_str::<ExpressionLimits>(r#"{"dice":{}}"#).is_err());
}

#[test]
fn unsupported_versions_bad_ids_references_and_auxiliary_order_are_rejected() {
    let expression = parse("d6 + 2").unwrap();
    let encoded = serde_json::to_value(&expression).unwrap();

    let mut unsupported_schema = encoded.clone();
    unsupported_schema["schema_version"] = json!(2);
    assert!(
        serde_json::from_value::<Expression>(unsupported_schema)
            .unwrap_err()
            .to_string()
            .contains("unsupported FDN AST schema version")
    );

    let mut unsupported_fdn = encoded.clone();
    unsupported_fdn["fdn_version"] = json!(2);
    assert!(
        serde_json::from_value::<Expression>(unsupported_fdn)
            .unwrap_err()
            .to_string()
            .contains("unsupported FDN notation version")
    );

    let mut bad_id = encoded.clone();
    bad_id["entries"][0]["node"]["id"] = json!(1);
    assert!(serde_json::from_value::<Expression>(bad_id).is_err());

    let mut bad_reference = encoded.clone();
    let entries = bad_reference["entries"].as_array_mut().unwrap();
    let binary = entries
        .iter_mut()
        .find(|entry| entry["node"]["kind"].get("binary").is_some())
        .unwrap();
    binary["node"]["kind"]["binary"]["left"] = json!(u32::MAX);
    assert!(serde_json::from_value::<Expression>(bad_reference).is_err());

    let mut multiple_use = encoded.clone();
    let entries = multiple_use["entries"].as_array_mut().unwrap();
    let binary = entries
        .iter_mut()
        .find(|entry| entry["node"]["kind"].get("binary").is_some())
        .unwrap();
    binary["node"]["kind"]["binary"]["right"] = binary["node"]["kind"]["binary"]["left"].clone();
    assert!(serde_json::from_value::<Expression>(multiple_use).is_err());

    let mut bad_order = serde_json::to_value(broad_programmatic_expression()).unwrap();
    let entries = bad_order["entries"].as_array_mut().unwrap();
    let first_two_faces: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| entry.get("custom_face").is_some().then_some(index))
        .take(2)
        .collect();
    entries.swap(first_two_faces[0], first_two_faces[1]);
    assert!(serde_json::from_value::<Expression>(bad_order).is_err());

    let mut unknown_field = encoded;
    unknown_field["extra"] = json!(true);
    assert!(serde_json::from_value::<Expression>(unknown_field).is_err());
}

#[test]
fn invalid_modifiers_unreachable_nodes_and_non_postorder_trees_are_rejected() {
    let mut builder = ExpressionBuilder::new();
    let pool = builder
        .pool(
            2,
            PoolFaces::Standard { sides: 6 },
            vec![PoolModifier::KeepHighest(2)],
        )
        .unwrap();
    let expression = builder.build(pool).unwrap();
    let mut invalid_modifier = serde_json::to_value(expression).unwrap();
    let modifier = invalid_modifier["entries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry.get("modifier").is_some())
        .unwrap();
    modifier["modifier"]["modifier"]["keep_highest"]["count"] = json!(3);
    assert!(serde_json::from_value::<Expression>(invalid_modifier).is_err());

    let source = serde_json::to_value(parse("1 + 2").unwrap()).unwrap();
    let mut unreachable = source.clone();
    unreachable["root"] = json!(0);
    assert!(serde_json::from_value::<Expression>(unreachable).is_err());

    let mut wrong_order = source;
    wrong_order["entries"].as_array_mut().unwrap().swap(0, 1);
    assert!(serde_json::from_value::<Expression>(wrong_order).is_err());
}

#[test]
fn programmatic_depth_survives_even_when_no_textual_parser_spelling_is_available() {
    let mut builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
    let mut node = builder.integer(1).unwrap();
    for _ in 0..(fourfaam_dice_engine::fdn::HARD_NESTING_LIMIT + 2) {
        node = builder.unary(UnaryOperator::Minus, node).unwrap();
    }
    let expression = builder.build(node).unwrap();
    let wire = serde_json::to_string(&expression).unwrap();
    let decoded: Expression = serde_json::from_str(&wire).unwrap();
    assert_same_ast(&expression, &decoded);
    assert!(fourfaam_dice_engine::fdn::format_canonical(&decoded).is_err());
}

#[test]
fn expression_serde_feature_is_optional() {
    fn serde_bounds<T: Serialize + for<'de> Deserialize<'de>>() {}
    serde_bounds::<Expression>();
    serde_bounds::<NodeId>();
    serde_bounds::<ExpressionLimits>();
}
