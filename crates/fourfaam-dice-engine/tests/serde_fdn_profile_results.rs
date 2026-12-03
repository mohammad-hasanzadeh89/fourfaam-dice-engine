#![cfg(all(feature = "serde", feature = "expressions"))]

use fourfaam_dice_engine::fdn::profile::{
    self, DecisionCase, InputType, InputValue, PreflightLimits, Profile, ProfileBuilder,
    ProfileEvaluationSnapshot, ProfileSampledSnapshot, ProfileValueSnapshot, PureOperation,
    ValueRef,
};
use fourfaam_dice_engine::fdn::{EvaluationConfig, parse};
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

fn nullable_lazy_profile() -> Profile {
    let mut builder = ProfileBuilder::new("snapshot.tests", "nullable-lazy", 7).unwrap();
    let choose_optional = builder
        .add_input("choose_optional", InputType::Boolean)
        .unwrap();
    let optional = builder
        .add_input("optional", InputType::OptionalInteger)
        .unwrap();
    let skipped = builder
        .add_derived(
            "skipped",
            PureOperation::Decision {
                cases: vec![DecisionCase {
                    condition: ValueRef::Input(choose_optional),
                    result: ValueRef::Input(optional),
                }],
                fallback: ValueRef::Input(optional),
            },
        )
        .unwrap();
    let selected = builder
        .add_derived(
            "selected",
            PureOperation::Decision {
                cases: vec![DecisionCase {
                    condition: ValueRef::Input(choose_optional),
                    result: ValueRef::Input(optional),
                }],
                fallback: ValueRef::Derived(skipped),
            },
        )
        .unwrap();
    builder
        .add_output("selected", ValueRef::Derived(selected))
        .unwrap();
    builder.build().unwrap()
}

#[test]
fn evaluation_snapshot_preserves_lazy_and_nullable_slots_and_exact_wide_integers() {
    let profile = nullable_lazy_profile();
    let inputs = [InputValue::Boolean(true), InputValue::OptionalInteger(None)];
    let evaluation = profile.evaluate(&inputs, &[]).unwrap();
    let snapshot = ProfileEvaluationSnapshot::capture(&evaluation).unwrap();

    assert_eq!(snapshot.profile_identity(), profile.identity());
    assert_eq!(snapshot.derived_values().len(), 2);
    assert_eq!(snapshot.derived_values()[0], None);
    assert_eq!(
        snapshot.derived_values()[1],
        Some(ProfileValueSnapshot::OptionalInteger(None))
    );
    assert_eq!(
        snapshot.outputs(),
        &[ProfileValueSnapshot::OptionalInteger(None)]
    );
    assert_eq!(snapshot.work_units(), evaluation.work_units());
    assert!(snapshot.work_units() > 0);

    let wire = serde_json::to_value(&snapshot).unwrap();
    assert_eq!(
        wire["schema_version"],
        json!(profile::PROFILE_RESULTS_SCHEMA_VERSION)
    );
    assert_eq!(
        wire["derived_values"],
        json!([null, {"optional_integer": null}])
    );
    assert_eq!(wire["outputs"], json!([{"optional_integer": null}]));
    let encoded = serde_json::to_string(&snapshot).unwrap();
    let decoded: ProfileEvaluationSnapshot = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, snapshot);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), encoded);

    let mut wide_builder = ProfileBuilder::new("snapshot.tests", "wide", 1).unwrap();
    let wide = wide_builder
        .add_input("number", InputType::Integer)
        .unwrap();
    wide_builder
        .add_output("number", ValueRef::Input(wide))
        .unwrap();
    let wide_profile = wide_builder.build().unwrap();
    let wide_inputs = [InputValue::Integer(i128::MIN)];
    let wide_evaluation = wide_profile.evaluate(&wide_inputs, &[]).unwrap();
    let wide_snapshot = ProfileEvaluationSnapshot::capture(&wide_evaluation).unwrap();
    let wide_wire = serde_json::to_value(&wide_snapshot).unwrap();
    assert_eq!(
        wide_wire["outputs"][0]["integer"],
        json!(i128::MIN.to_string())
    );
    let wide_decoded: ProfileEvaluationSnapshot = serde_json::from_value(wide_wire).unwrap();
    assert_eq!(wide_decoded, wide_snapshot);
}

fn two_sample_profile() -> Profile {
    let mut builder = ProfileBuilder::new("snapshot.tests", "two-samples", 3).unwrap();
    let first = builder.add_sample("first", parse("2d6").unwrap()).unwrap();
    let second = builder.add_sample("second", parse("1d4").unwrap()).unwrap();
    builder
        .add_output("first", ValueRef::SampleList(first))
        .unwrap();
    builder
        .add_output("second", ValueRef::SampleList(second))
        .unwrap();
    builder.build().unwrap()
}

fn replace_first_sample_values(wire: &mut Value, values: &[i128], face_indices: &[u64]) {
    assert_eq!(values.len(), face_indices.len());
    wire["raw_values"][0] = Value::Array(
        values
            .iter()
            .map(|value| json!(value.to_string()))
            .collect(),
    );
    let entries = wire["traces"][0]["entries"].as_array_mut().unwrap();
    for (position, (&value, &face_index)) in values.iter().zip(face_indices).enumerate() {
        let encoded_value = json!(value.to_string());
        entries[2 + position]["sample"]["face_index"] = json!(face_index);
        entries[2 + position]["sample"]["sampled_value"] = encoded_value.clone();
        entries[2 + position]["sample"]["value"] = encoded_value.clone();
        entries[2 + values.len() + position]["final_snapshot"]["value"] = encoded_value;
    }
}

#[test]
fn sampled_snapshot_roundtrips_actual_canonical_multi_expression_sampling() {
    let profile = two_sample_profile();
    let inputs: [InputValue<'_>; 0] = [];
    let preflight = profile
        .preflight(&inputs, PreflightLimits::default())
        .unwrap();
    // 0 is rejected by d6's unbiased range reducer; the remaining words are
    // accepted. This distinguishes raw provider calls from logical die draws.
    let mut rng = ScriptedRng::new(&[0, 4, u64::MAX, u64::MAX]);
    let sampled = profile::sample(&preflight, &mut rng, EvaluationConfig::default()).unwrap();
    assert_eq!(rng.calls, 4);
    assert_eq!(sampled.raw_values(), &[vec![1, 6], vec![4]]);
    assert_eq!(sampled.budget_usage().logical_draws, 3);
    assert_eq!(sampled.budget_usage().raw_rng_calls, 4);
    assert_eq!(
        sampled.traces()[0].final_value,
        fourfaam_dice_engine::exact::ExactRational::from_integer(7)
    );
    assert_eq!(
        sampled.traces()[1].final_value,
        fourfaam_dice_engine::exact::ExactRational::from_integer(4)
    );
    assert_eq!(sampled.trace_usage().entries, 10);
    assert_eq!(sampled.traces().len(), 2);
    assert_eq!(
        sampled.traces()[0].node_evaluations[0]
            .pool
            .as_ref()
            .unwrap()
            .samples
            .len(),
        2
    );
    assert_eq!(
        sampled.traces()[1].node_evaluations[0]
            .pool
            .as_ref()
            .unwrap()
            .samples
            .len(),
        1
    );

    let snapshot = ProfileSampledSnapshot::capture(&sampled).unwrap();
    assert_eq!(snapshot.profile_identity(), profile.identity());
    assert_eq!(snapshot.raw_values(), &[vec![1, 6], vec![4]]);
    assert_eq!(snapshot.budget_usage(), sampled.budget_usage());
    assert_eq!(snapshot.trace_usage(), sampled.trace_usage());
    assert!(snapshot.trace_usage().entries > 2);

    let encoded = serde_json::to_string(&snapshot).unwrap();
    let wire: Value = serde_json::from_str(&encoded).unwrap();
    let expected_trace = |faces, total, samples: Value, active: Value| {
        let sample_count = samples.as_array().unwrap().len();
        let final_active_count = active.as_array().unwrap().len();
        let mut entries = vec![
            json!({"node": {
                "node": 0,
                "operation": "dice_pool",
                "value": {"numerator": total, "denominator": "1"},
                "reference_count": 0
            }}),
            json!({"pool": {
                "owner_node": 0,
                "face_kind": {"standard": {"sides": faces}},
                "reduction": "sum",
                "scalar_result": {"numerator": total, "denominator": "1"},
                "sample_count": sample_count,
                "modifier_count": 0,
                "final_active_count": final_active_count
            }}),
        ];
        entries.extend(samples.as_array().unwrap().iter().cloned());
        entries.extend(active.as_array().unwrap().iter().cloned());
        json!({
            "schema_version": 1,
            "fdn_version": 1,
            "root": 0,
            "final_value": {"numerator": total, "denominator": "1"},
            "entries": entries
        })
    };
    let expected_wire = json!({
        "schema_version": profile::PROFILE_RESULTS_SCHEMA_VERSION,
        "profile_identity": {
            "namespace": "snapshot.tests",
            "identifier": "two-samples",
            "version": 3
        },
        "raw_values": [["1", "6"], ["4"]],
        "traces": [
            expected_trace(
                6,
                "7",
                json!([
                    {"sample": {
                        "owner_node": 0, "position": 0, "id": 0, "root_id": 0,
                        "parent_id": null, "lineage": "initial", "is_initial": true,
                        "face_index": 0, "sampled_value": "1", "value": "1", "state": "active"
                    }},
                    {"sample": {
                        "owner_node": 0, "position": 1, "id": 1, "root_id": 1,
                        "parent_id": null, "lineage": "initial", "is_initial": true,
                        "face_index": 5, "sampled_value": "6", "value": "6", "state": "active"
                    }}
                ]),
                json!([
                    {"final_snapshot": {
                        "owner_node": 0, "position": 0, "id": 0, "value": "1"
                    }},
                    {"final_snapshot": {
                        "owner_node": 0, "position": 1, "id": 1, "value": "6"
                    }}
                ])
            ),
            expected_trace(
                4,
                "4",
                json!([
                    {"sample": {
                        "owner_node": 0, "position": 0, "id": 2, "root_id": 2,
                        "parent_id": null, "lineage": "initial", "is_initial": true,
                        "face_index": 3, "sampled_value": "4", "value": "4", "state": "active"
                    }}
                ]),
                json!([
                    {"final_snapshot": {
                        "owner_node": 0, "position": 0, "id": 2, "value": "4"
                    }}
                ])
            )
        ],
        "budget_usage": {
            "work_units": 22,
            "logical_draws": 3,
            "raw_rng_calls": 4
        },
        "trace_usage": {"entries": 10}
    });
    assert_eq!(wire, expected_wire);
    let decoded: ProfileSampledSnapshot = serde_json::from_value(wire).unwrap();
    assert_eq!(decoded, snapshot);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), encoded);
    assert_eq!(decoded.traces(), sampled.traces());
}

#[test]
fn sampled_snapshots_reject_false_totals_overflow_and_inflated_counters() {
    let profile = two_sample_profile();
    let inputs: [InputValue<'_>; 0] = [];
    let preflight = profile
        .preflight(&inputs, PreflightLimits::default())
        .unwrap();
    // The first d6 candidate is rejected, so provider calls legitimately exceed
    // logical draws in this emitted, valid positive-control snapshot.
    let mut rng = ScriptedRng::new(&[0, 4, u64::MAX, u64::MAX]);
    let sampled = profile::sample(&preflight, &mut rng, EvaluationConfig::default()).unwrap();
    let snapshot = ProfileSampledSnapshot::capture(&sampled).unwrap();
    let base = serde_json::to_value(&snapshot).unwrap();
    let decoded: ProfileSampledSnapshot = serde_json::from_value(base.clone()).unwrap();
    assert_eq!(decoded, snapshot);
    assert_eq!(decoded.budget_usage().logical_draws, 3);
    assert!(decoded.budget_usage().raw_rng_calls > decoded.budget_usage().logical_draws);
    assert_eq!(decoded.trace_usage().entries, 10);

    let mut false_total = base.clone();
    replace_first_sample_values(&mut false_total, &[2, 6], &[1, 5]);
    let structurally_valid_trace: fourfaam_dice_engine::fdn::EvaluationTrace =
        serde_json::from_value(false_total["traces"][0].clone()).unwrap();
    assert!(structurally_valid_trace.validate_structure().is_ok());
    assert!(serde_json::from_value::<ProfileSampledSnapshot>(false_total).is_err());

    let mut overflowing_sum = base.clone();
    replace_first_sample_values(&mut overflowing_sum, &[i128::MAX, 1], &[0, 1]);
    overflowing_sum["traces"][0]["entries"][1]["pool"]["face_kind"] =
        json!({"custom": {"entries": 2}});
    let structurally_valid_trace: fourfaam_dice_engine::fdn::EvaluationTrace =
        serde_json::from_value(overflowing_sum["traces"][0].clone()).unwrap();
    assert!(structurally_valid_trace.validate_structure().is_ok());
    assert!(serde_json::from_value::<ProfileSampledSnapshot>(overflowing_sum).is_err());

    let mut inflated_logical_draws = base.clone();
    inflated_logical_draws["budget_usage"]["logical_draws"] = json!(4);
    assert!(serde_json::from_value::<ProfileSampledSnapshot>(inflated_logical_draws).is_err());

    let mut inflated_trace_entries = base;
    inflated_trace_entries["trace_usage"]["entries"] = json!(11);
    assert!(serde_json::from_value::<ProfileSampledSnapshot>(inflated_trace_entries).is_err());
}

#[test]
fn snapshots_reject_versions_malformed_counts_resource_limits_and_counter_mismatches() {
    let profile = nullable_lazy_profile();
    let inputs = [InputValue::Boolean(true), InputValue::OptionalInteger(None)];
    let evaluation = profile.evaluate(&inputs, &[]).unwrap();
    let snapshot = ProfileEvaluationSnapshot::capture(&evaluation).unwrap();
    let base = serde_json::to_value(&snapshot).unwrap();

    let mut wrong_version = base.clone();
    wrong_version["schema_version"] = json!(2);
    assert!(serde_json::from_value::<ProfileEvaluationSnapshot>(wrong_version).is_err());
    let mut unknown = base.clone();
    unknown["extra"] = json!(true);
    assert!(serde_json::from_value::<ProfileEvaluationSnapshot>(unknown).is_err());
    let mut wrong_decimal = base.clone();
    wrong_decimal["outputs"][0] = json!({"integer": 12});
    assert!(serde_json::from_value::<ProfileEvaluationSnapshot>(wrong_decimal).is_err());
    let mut too_many_derived = base.clone();
    too_many_derived["derived_values"] = Value::Array(vec![Value::Null; 1025]);
    assert!(serde_json::from_value::<ProfileEvaluationSnapshot>(too_many_derived).is_err());

    let mut too_many_list_values = base.clone();
    too_many_list_values["outputs"][0] = json!({
        "integer_list": vec!["0"; 4097]
    });
    assert!(serde_json::from_value::<ProfileEvaluationSnapshot>(too_many_list_values).is_err());

    let sampled_profile = two_sample_profile();
    let sample_inputs: [InputValue<'_>; 0] = [];
    let preflight = sampled_profile
        .preflight(&sample_inputs, PreflightLimits::default())
        .unwrap();
    let mut rng = ScriptedRng::new(&[0, 4, u64::MAX, u64::MAX]);
    let sampled = profile::sample(&preflight, &mut rng, EvaluationConfig::default()).unwrap();
    let sampled_snapshot = ProfileSampledSnapshot::capture(&sampled).unwrap();
    let sampled_base = serde_json::to_value(&sampled_snapshot).unwrap();
    assert_eq!(
        serde_json::from_value::<ProfileSampledSnapshot>(sampled_base.clone()).unwrap(),
        sampled_snapshot
    );

    let mut wrong_sample_version = sampled_base.clone();
    wrong_sample_version["schema_version"] = json!(999);
    assert!(serde_json::from_value::<ProfileSampledSnapshot>(wrong_sample_version).is_err());

    let mut raw_mismatch = sampled_base.clone();
    raw_mismatch["raw_values"][0][0] = json!("6");
    assert!(serde_json::from_value::<ProfileSampledSnapshot>(raw_mismatch).is_err());

    let mut missing_draw_coverage = sampled_base.clone();
    missing_draw_coverage["budget_usage"]["logical_draws"] = json!(0);
    assert!(serde_json::from_value::<ProfileSampledSnapshot>(missing_draw_coverage).is_err());

    let mut missing_trace_coverage = sampled_base.clone();
    missing_trace_coverage["trace_usage"]["entries"] = json!(0);
    assert!(serde_json::from_value::<ProfileSampledSnapshot>(missing_trace_coverage).is_err());

    let mut too_many_traces = sampled_base;
    let trace = too_many_traces["traces"][0].clone();
    too_many_traces["traces"] = Value::Array(vec![trace; 33]);
    too_many_traces["raw_values"] = Value::Array((0..33).map(|_| json!(["1", "2"])).collect());
    assert!(serde_json::from_value::<ProfileSampledSnapshot>(too_many_traces).is_err());
}

#[test]
fn sampled_wire_uses_exact_signed_decimal_strings_for_raw_values() {
    let mut builder = ProfileBuilder::new("snapshot.tests", "wide-sample", 4).unwrap();
    let mut faces = fourfaam_dice_engine::fdn::ExpressionBuilder::new();
    let root = faces
        .pool(
            1,
            fourfaam_dice_engine::fdn::PoolFaces::Custom(vec![i128::MIN, i128::MAX]),
            Vec::new(),
        )
        .unwrap();
    let expression = faces.build(root).unwrap();
    let sample = builder.add_sample("wide", expression).unwrap();
    builder
        .add_output("wide", ValueRef::SampleList(sample))
        .unwrap();
    let profile = builder.build().unwrap();
    let inputs: [InputValue<'_>; 0] = [];
    let preflight = profile
        .preflight(&inputs, PreflightLimits::default())
        .unwrap();
    let mut rng = ScriptedRng::new(&[0]);
    let sampled = profile::sample(&preflight, &mut rng, EvaluationConfig::default()).unwrap();
    let snapshot = ProfileSampledSnapshot::capture(&sampled).unwrap();
    let wire = serde_json::to_value(&snapshot).unwrap();
    assert_eq!(wire["raw_values"][0][0], json!(i128::MIN.to_string()));
    let decoded: ProfileSampledSnapshot = serde_json::from_value(wire).unwrap();
    assert_eq!(decoded, snapshot);
}
