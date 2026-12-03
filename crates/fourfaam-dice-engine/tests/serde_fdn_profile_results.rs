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

#[test]
fn sampled_snapshot_roundtrips_actual_canonical_multi_expression_sampling() {
    let profile = two_sample_profile();
    let inputs: [InputValue<'_>; 0] = [];
    let preflight = profile
        .preflight(&inputs, PreflightLimits::default())
        .unwrap();
    let mut rng = ScriptedRng::new(&[0, 1, 2]);
    let sampled = profile::sample(&preflight, &mut rng, EvaluationConfig::default()).unwrap();
    assert_eq!(rng.calls, 3);
    assert_eq!(sampled.raw_values(), &[vec![1, 2], vec![3]]);
    assert_eq!(sampled.traces().len(), 2);
    assert_eq!(sampled.budget_usage().logical_draws, 3);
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
    assert_eq!(snapshot.raw_values(), &[vec![1, 2], vec![3]]);
    assert_eq!(snapshot.budget_usage(), sampled.budget_usage());
    assert_eq!(snapshot.trace_usage(), sampled.trace_usage());
    assert!(snapshot.trace_usage().entries > 2);

    let encoded = serde_json::to_string(&snapshot).unwrap();
    let wire: Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(
        wire["schema_version"],
        json!(profile::PROFILE_RESULTS_SCHEMA_VERSION)
    );
    assert_eq!(wire["raw_values"], json!([["1", "2"], ["3"]]));
    let decoded: ProfileSampledSnapshot = serde_json::from_value(wire).unwrap();
    assert_eq!(decoded, snapshot);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), encoded);
    assert_eq!(decoded.traces(), sampled.traces());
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
    let mut rng = ScriptedRng::new(&[0, 1, 2]);
    let sampled = profile::sample(&preflight, &mut rng, EvaluationConfig::default()).unwrap();
    let sampled_snapshot = ProfileSampledSnapshot::capture(&sampled).unwrap();
    let sampled_base = serde_json::to_value(&sampled_snapshot).unwrap();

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
