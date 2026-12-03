#![cfg(all(feature = "serde", feature = "expressions"))]

use fourfaam_dice_engine::fdn::profile::{
    self, DecisionCase, InputType, InputValue, IntegerComparison, PreflightLimits, Profile,
    ProfileBuilder, ProfileIdentity, ProfileLimits, ProfileValue, PureOperation, SampleBinding,
    ValueRef,
};
use fourfaam_dice_engine::fdn::{ExpressionBuilder, PoolFaces, parse};
use fourfaam_dice_engine::fourfaam6::standard_profile;
use fourfaam_dice_engine::rng::RawU64Rng;
use serde_json::{Value, json};

#[derive(Clone, Debug, Eq, PartialEq)]
enum OwnedValue {
    Integer(i128),
    IntegerList(Vec<i128>),
    Boolean(bool),
    OptionalInteger(Option<i128>),
    OptionalIntegerRange(Option<(i128, i128)>),
}

fn owned_value(value: ProfileValue<'_>) -> OwnedValue {
    match value {
        ProfileValue::Integer(value) => OwnedValue::Integer(value),
        ProfileValue::IntegerList(values) => OwnedValue::IntegerList(values.to_vec()),
        ProfileValue::Boolean(value) => OwnedValue::Boolean(value),
        ProfileValue::OptionalInteger(value) => OwnedValue::OptionalInteger(value),
        ProfileValue::OptionalIntegerRange(value) => {
            OwnedValue::OptionalIntegerRange(value.map(|range| (range.lower(), range.upper())))
        }
    }
}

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

fn custom_profile() -> Profile {
    let limits = ProfileLimits::new(4, 2, 8, 3, 32, 16, 16, 500).unwrap();
    let mut builder =
        ProfileBuilder::with_limits("example.rules", "review", u32::MAX, limits).unwrap();
    let threshold = builder.add_input("threshold", InputType::Integer).unwrap();
    let sample = builder.add_sample("faces", parse("2d6").unwrap()).unwrap();
    let sum = builder
        .add_derived(
            "total",
            PureOperation::Sum {
                values: ValueRef::SampleList(sample),
            },
        )
        .unwrap();
    let met = builder
        .add_derived(
            "met",
            PureOperation::Compare {
                left: ValueRef::Derived(sum),
                comparison: IntegerComparison::GreaterOrEqual,
                right: ValueRef::Input(threshold),
            },
        )
        .unwrap();
    let chosen = builder
        .add_derived(
            "chosen",
            PureOperation::Decision {
                cases: vec![DecisionCase {
                    condition: ValueRef::Derived(met),
                    result: ValueRef::Derived(sum),
                }],
                fallback: ValueRef::Input(threshold),
            },
        )
        .unwrap();
    builder
        .add_output("result", ValueRef::Derived(chosen))
        .unwrap();
    builder
        .add_output("faces", ValueRef::SampleList(sample))
        .unwrap();
    builder.build().unwrap()
}

#[test]
fn custom_profile_keeps_identity_ir_version_semantics_and_scripted_consumption() {
    let original = custom_profile();
    let wire = serde_json::to_value(&original).unwrap();
    assert_eq!(
        wire["profile_ir_version"],
        json!(profile::PROFILE_IR_VERSION)
    );
    assert_eq!(wire["identity"]["namespace"], "example.rules");
    assert_eq!(wire["identity"]["identifier"], "review");
    assert_eq!(wire["identity"]["version"], json!(u32::MAX));
    assert!(wire["declarations"][0].get("input").is_some());
    assert!(wire["declarations"][1].get("sample").is_some());
    assert!(wire["declarations"][2].get("derived").is_some());
    assert!(wire["declarations"][4].get("derived").is_some());
    assert!(wire["declarations"][5].get("output").is_some());
    assert!(wire["declarations"][2]["derived"]["operation"]["sum"].is_object());

    let decoded: Profile = serde_json::from_value(wire).unwrap();
    assert_eq!(decoded.identity().namespace(), "example.rules");
    assert_eq!(decoded.identity().identifier(), "review");
    assert_eq!(decoded.identity().version().get(), u32::MAX);
    assert_eq!(decoded.limits(), original.limits());
    assert_eq!(decoded.sample_value_count(), 2);
    assert_eq!(
        serde_json::to_value(&decoded).unwrap(),
        serde_json::to_value(&original).unwrap()
    );

    let inputs = [InputValue::Integer(3)];
    let run = |definition: &Profile| {
        let preflight = definition
            .preflight(&inputs, PreflightLimits::default())
            .unwrap();
        let mut rng = ScriptedRng::new(&[0, 1]);
        let sampled = profile::sample(
            &preflight,
            &mut rng,
            fourfaam_dice_engine::fdn::EvaluationConfig::default(),
        )
        .unwrap();
        let raw = sampled.raw_values().to_vec();
        let bindings = sampled.bindings(&preflight).unwrap();
        let evaluated = preflight.reborrow().evaluate(&bindings).unwrap();
        let outputs = evaluated
            .outputs()
            .iter()
            .copied()
            .map(owned_value)
            .collect::<Vec<_>>();
        (raw, outputs, rng.calls)
    };
    let before = run(&original);
    let after = run(&decoded);
    assert_eq!(before, after);
    assert_eq!(before.0.len(), 1);
    assert_eq!(before.0[0].len(), 2);
    assert_eq!(before.2, 3);
    let expected_result = before.0[0].iter().sum::<i128>().max(3);
    assert_eq!(before.1[0], OwnedValue::Integer(expected_result));
    assert_eq!(before.1[1], OwnedValue::IntegerList(before.0[0].clone()));

    // A caller version of 2 remains ordinary identity data; only the outer IR
    // version selects the engine-owned serialization contract.
    let mut arbitrary_identity_version = serde_json::to_value(&original).unwrap();
    arbitrary_identity_version["identity"]["version"] = json!(2);
    assert_eq!(
        serde_json::from_value::<Profile>(arbitrary_identity_version)
            .unwrap()
            .identity()
            .version()
            .get(),
        2
    );
}

#[test]
fn bundled_standard_definition_roundtrips_and_recomputes_derived_schema() {
    let standard = standard_profile().unwrap();
    let original = standard.profile();
    let wire = serde_json::to_value(original).unwrap();
    let decoded: Profile = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(
        decoded.identity().namespace(),
        original.identity().namespace()
    );
    assert_eq!(
        decoded.identity().identifier(),
        original.identity().identifier()
    );
    assert_eq!(decoded.identity().version(), original.identity().version());
    assert_eq!(decoded.sample_value_count(), original.sample_value_count());
    assert_eq!(serde_json::to_value(&decoded).unwrap(), wire);

    let modifiers: [i128; 0] = [];
    let advantage_sources: [i128; 0] = [];
    let shifts: [i128; 0] = [];
    let inputs = [
        InputValue::Integer(14),
        InputValue::IntegerList(&modifiers),
        InputValue::IntegerList(&advantage_sources),
        InputValue::IntegerList(&shifts),
        InputValue::Boolean(true),
        InputValue::OptionalIntegerRange(None),
    ];
    let raw_faces = [4, 3, 2, 3];
    let bindings = [SampleBinding::new(&raw_faces)];
    let before = original.evaluate(&inputs, &bindings).unwrap();
    let after = decoded.evaluate(&inputs, &bindings).unwrap();
    assert_eq!(before.outputs(), after.outputs());
}

#[test]
fn embedded_expression_preserves_i128_endpoints_and_ordered_custom_faces() {
    let mut expression_builder = ExpressionBuilder::new();
    let root = expression_builder
        .pool(
            2,
            PoolFaces::Custom(vec![i128::MIN, 0, i128::MAX, i128::MAX]),
            Vec::new(),
        )
        .unwrap();
    let expression = expression_builder.build(root).unwrap();
    let mut builder = ProfileBuilder::new("wide.values", "edge_faces", 9).unwrap();
    let sample = builder.add_sample("faces", expression).unwrap();
    builder
        .add_output("faces", ValueRef::SampleList(sample))
        .unwrap();
    let profile = builder.build().unwrap();

    let wire = serde_json::to_value(&profile).unwrap();
    let embedded = &wire["declarations"][0]["sample"]["expression"];
    let encoded_faces: Vec<&Value> = embedded["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry.get("custom_face").is_some())
        .map(|entry| &entry["custom_face"]["value"])
        .collect();
    assert_eq!(encoded_faces.len(), 4);
    assert_eq!(encoded_faces[0], &json!(i128::MIN.to_string()));
    assert_eq!(encoded_faces[2], &json!(i128::MAX.to_string()));
    assert_eq!(encoded_faces[2], encoded_faces[3]);

    let decoded: Profile = serde_json::from_value(wire).unwrap();
    assert_eq!(
        serde_json::to_value(&decoded).unwrap(),
        serde_json::to_value(&profile).unwrap()
    );
    let values = [i128::MIN, i128::MAX];
    let bindings = [SampleBinding::new(&values)];
    let input_values: [InputValue<'_>; 0] = [];
    assert_eq!(
        decoded
            .evaluate(&input_values, &bindings)
            .unwrap()
            .outputs(),
        &[ProfileValue::IntegerList(&values)]
    );
}

#[test]
fn reusable_identity_and_resource_policies_validate_when_decoded() {
    let identity = ProfileIdentity::new("caller.ns", "named-profile", u32::MAX).unwrap();
    let encoded = serde_json::to_value(&identity).unwrap();
    assert_eq!(
        serde_json::from_value::<ProfileIdentity>(encoded.clone()).unwrap(),
        identity
    );

    let mut malformed = encoded.clone();
    malformed["namespace"] = json!(".bad");
    assert!(serde_json::from_value::<ProfileIdentity>(malformed).is_err());
    let mut zero = encoded;
    zero["version"] = json!(0);
    assert!(serde_json::from_value::<ProfileIdentity>(zero).is_err());

    let limits = ProfileLimits::default();
    let encoded = serde_json::to_value(limits).unwrap();
    assert_eq!(
        serde_json::from_value::<ProfileLimits>(encoded.clone()).unwrap(),
        limits
    );
    let mut raised = encoded;
    raised["max_inputs"] = json!(65);
    assert!(serde_json::from_value::<ProfileLimits>(raised).is_err());

    let preflight = PreflightLimits::default();
    let encoded = serde_json::to_value(preflight).unwrap();
    assert_eq!(
        serde_json::from_value::<PreflightLimits>(encoded.clone()).unwrap(),
        preflight
    );
    let mut zero_budget = encoded;
    zero_budget["max_work_units"] = json!(0);
    assert!(serde_json::from_value::<PreflightLimits>(zero_budget).is_err());
}

#[test]
fn malformed_ir_references_types_sample_shapes_and_oversize_are_rejected() {
    let profile = custom_profile();
    let base = serde_json::to_value(profile).unwrap();

    let mut unsupported_ir = base.clone();
    unsupported_ir["profile_ir_version"] = json!(2);
    let error = serde_json::from_value::<Profile>(unsupported_ir)
        .unwrap_err()
        .to_string();
    assert!(error.contains("unsupported FDN profile IR version"));

    let mut zero_profile_version = base.clone();
    zero_profile_version["identity"]["version"] = json!(0);
    assert!(serde_json::from_value::<Profile>(zero_profile_version).is_err());
    let mut malformed_identity = base.clone();
    malformed_identity["identity"]["identifier"] = json!("not/valid");
    assert!(serde_json::from_value::<Profile>(malformed_identity).is_err());

    for field in ["profile_ir_version", "identity", "limits", "declarations"] {
        let mut missing = base.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<Profile>(missing).is_err(),
            "missing {field}"
        );
    }
    let mut missing_caller_version = base.clone();
    missing_caller_version["identity"]
        .as_object_mut()
        .unwrap()
        .remove("version");
    assert!(serde_json::from_value::<Profile>(missing_caller_version).is_err());

    let mut bad_reference = base.clone();
    bad_reference["declarations"][2]["derived"]["operation"]["sum"]["values"]["sample"] = json!(99);
    assert!(serde_json::from_value::<Profile>(bad_reference).is_err());

    let mut bad_type = base.clone();
    bad_type["declarations"][2]["derived"]["operation"]["sum"]["values"] =
        json!({"type":"input", "slot":0});
    assert!(serde_json::from_value::<Profile>(bad_type).is_err());

    let mut unsupported_shape = base.clone();
    unsupported_shape["declarations"][1]["sample"]["expression"] =
        serde_json::to_value(parse("d6 + 1").unwrap()).unwrap();
    assert!(serde_json::from_value::<Profile>(unsupported_shape).is_err());

    let mut modifier_shape = base.clone();
    modifier_shape["declarations"][1]["sample"]["expression"] =
        serde_json::to_value(parse("2d6kh1").unwrap()).unwrap();
    assert!(serde_json::from_value::<Profile>(modifier_shape).is_err());

    let mut unknown = base.clone();
    unknown["extra"] = json!(true);
    assert!(serde_json::from_value::<Profile>(unknown).is_err());

    // Even before semantic builder validation, the streaming declaration
    // visitor rejects counts above the profile v1 hard input-slot ceiling.
    let mut oversize = base;
    let declarations = oversize["declarations"].as_array_mut().unwrap();
    let input = declarations[0].clone();
    for index in 1..=64 {
        let mut extra = input.clone();
        extra["input"]["name"] = json!(format!("input_{index}"));
        declarations.insert(index, extra);
    }
    assert!(serde_json::from_value::<Profile>(oversize).is_err());
}

#[test]
fn decision_case_policy_is_checked_against_validated_profile_limits() {
    let mut builder = ProfileBuilder::new("case.rules", "ordered", 3).unwrap();
    let flag = builder.add_input("flag", InputType::Boolean).unwrap();
    let yes = builder.add_input("yes", InputType::Integer).unwrap();
    let no = builder.add_input("no", InputType::Integer).unwrap();
    let selected = builder
        .add_derived(
            "selected",
            PureOperation::Decision {
                cases: vec![
                    DecisionCase {
                        condition: ValueRef::Input(flag),
                        result: ValueRef::Input(yes),
                    },
                    DecisionCase {
                        condition: ValueRef::Input(flag),
                        result: ValueRef::Input(no),
                    },
                ],
                fallback: ValueRef::Input(no),
            },
        )
        .unwrap();
    builder
        .add_output("value", ValueRef::Derived(selected))
        .unwrap();
    let profile = builder.build().unwrap();
    let mut wire = serde_json::to_value(profile).unwrap();
    wire["limits"]["max_work_units"] = json!(1);
    assert!(serde_json::from_value::<Profile>(wire).is_err());
}
