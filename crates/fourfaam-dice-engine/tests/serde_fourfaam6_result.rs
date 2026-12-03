#![cfg(all(feature = "serde", feature = "expressions"))]

use fourfaam_dice_engine::fourfaam6::{
    AdvantageState, CombinedShiftLimit, FaceRole, FourFaam6Options, FourFaam6ResultSnapshot,
    MAX_SOURCE_VALUES_PER_LIST, NaturalCriticalEvent, RollerTier, standard_profile,
};
use fourfaam_dice_engine::rng::RawU64Rng;
use serde_json::{Value, json};

#[derive(Debug)]
struct ScriptedRng {
    values: [u64; 4],
    calls: usize,
}

impl ScriptedRng {
    const fn new(values: [u64; 4]) -> Self {
        Self { values, calls: 0 }
    }
}

impl RawU64Rng for ScriptedRng {
    fn next_raw_u64(&mut self) -> u64 {
        let value = self.values.get(self.calls).copied().unwrap_or(u64::MAX);
        self.calls += 1;
        value
    }
}

#[derive(Debug, Default)]
struct RejectOnceRng {
    calls: usize,
}

impl RawU64Rng for RejectOnceRng {
    fn next_raw_u64(&mut self) -> u64 {
        let value = if self.calls == 0 { 0 } else { u64::MAX };
        self.calls += 1;
        value
    }
}

fn manual_snapshot() -> FourFaam6ResultSnapshot {
    let profile = standard_profile().unwrap();
    let modifiers = [i64::MAX, i64::MIN];
    let advantage_sources = [i64::MAX, i64::MIN, 1];
    let independent_shifts = [i64::MAX, i64::MIN, 1];
    let options = FourFaam6Options::new(i64::MIN)
        .with_modifiers(&modifiers)
        .with_advantage_sources(&advantage_sources)
        .with_independent_shifts(&independent_shifts)
        .with_natural_criticals_enabled(false)
        .with_combined_shift_limit(Some(CombinedShiftLimit::asymmetric(-1, 3).unwrap()));
    let result = profile.resolve([4, 3, 3, 3], options).unwrap();
    let snapshot = FourFaam6ResultSnapshot::try_capture(&result).unwrap();

    assert!(!snapshot.is_sampled());
    assert_eq!(snapshot.faces().ordered(), [4, 3, 3, 3]);
    assert_eq!(snapshot.configuration().target_difficulty(), i64::MIN);
    assert_eq!(snapshot.configuration().modifiers(), &[i64::MAX, i64::MIN]);
    assert_eq!(
        snapshot.configuration().advantage_sources(),
        &[i64::MAX, i64::MIN, 1]
    );
    assert_eq!(
        snapshot.configuration().independent_shifts(),
        &[i64::MAX, i64::MIN, 1]
    );
    assert_eq!(snapshot.matching_face(), Some(3));
    assert_eq!(
        snapshot.natural_critical_event(),
        NaturalCriticalEvent::None
    );
    assert_eq!(snapshot.orientation(), Some(FaceRole::Gold));
    assert_eq!(snapshot.advantage_state(), AdvantageState::Normal);
    assert_eq!(snapshot.compatibility_effect_tier().number(), 2);
    snapshot
}

#[test]
fn manual_full_detail_round_trips_exact_options_and_all_diagnostic_fields() {
    let snapshot = manual_snapshot();
    let wire = serde_json::to_string(&snapshot).unwrap();
    assert_eq!(wire, serde_json::to_string(&snapshot).unwrap());

    let value: Value = serde_json::from_str(&wire).unwrap();
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["fdn_version"], 1);
    assert_eq!(
        value["configuration"]["target_difficulty"],
        i64::MIN.to_string()
    );
    assert_eq!(value["configuration"]["modifiers"][0], i64::MAX.to_string());
    assert_eq!(value["configuration"]["modifiers"][1], i64::MIN.to_string());
    assert_eq!(value["raw_total"], "13");
    assert_eq!(value["raw_advantage"], "0");
    assert_eq!(value["sampling"], Value::Null);

    let decoded: FourFaam6ResultSnapshot = serde_json::from_str(&wire).unwrap();
    assert_eq!(decoded, snapshot);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), wire);
    assert_eq!(decoded.schema_version(), 1);
    assert_eq!(decoded.fdn_version(), 1);
    assert_eq!(decoded.net_modifier(), -1);
    assert_eq!(decoded.total_modifier(), -1);
    assert_eq!(decoded.modified_total(), 12);
    assert_eq!(decoded.initial_tier(), RollerTier::PositiveSuccess);
    assert_eq!(decoded.final_roller_tier(), RollerTier::PositiveSuccess);
    assert_eq!(decoded.tier_index().as_u8(), 6);
    assert!(decoded.final_success());
    assert!(!decoded.effective_critical_tier());
    assert_eq!(decoded.sampled_trace(), None);
}

#[test]
fn sampled_snapshot_round_trips_raw_faces_trace_and_counters_deterministically() {
    let profile = standard_profile().unwrap();
    let modifiers = [i64::MAX, i64::MIN];
    let options = FourFaam6Options::new(i64::MAX).with_modifiers(&modifiers);
    let mut rng = ScriptedRng::new([u64::MAX; 4]);
    let result = profile.roll(options, &mut rng).unwrap();
    assert_eq!(rng.calls, 4);
    assert_eq!(result.faces.ordered(), [6, 6, 6, 6]);

    let snapshot = FourFaam6ResultSnapshot::try_capture(&result).unwrap();
    assert!(snapshot.is_sampled());
    assert_eq!(snapshot.sampled_raw_values(), Some(&[6, 6, 6, 6]));
    assert_eq!(snapshot.sampled_trace(), result.trace());
    assert_eq!(
        snapshot.sampling_budget_usage(),
        result.sampling_budget_usage()
    );
    assert_eq!(
        snapshot.sampling_trace_usage(),
        result.sampling_trace_usage()
    );

    let wire = serde_json::to_string(&snapshot).unwrap();
    let value: Value = serde_json::from_str(&wire).unwrap();
    assert_eq!(value["sampling"]["raw_values"], json!(["6", "6", "6", "6"]));
    assert_eq!(value["sampling"]["budget_usage"]["logical_draws"], 4);
    assert_eq!(value["sampling"]["budget_usage"]["raw_rng_calls"], 4);
    assert_eq!(value["sampling"]["budget_usage"]["work_units"], 23);
    assert_eq!(value["sampling"]["trace_usage"]["entries"], 10);
    assert_eq!(value["sampling"]["trace"]["schema_version"], 1);

    let decoded: FourFaam6ResultSnapshot = serde_json::from_str(&wire).unwrap();
    assert_eq!(decoded, snapshot);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), wire);
    assert_eq!(decoded.sampled_trace(), result.trace());
    assert_eq!(decoded.sampled_raw_values(), Some(&[6, 6, 6, 6]));
    assert_eq!(decoded.final_roller_tier(), RollerTier::CriticalSuccess);
    assert_eq!(
        decoded.natural_critical_event(),
        NaturalCriticalEvent::Success
    );
    assert!(decoded.effective_critical_tier());
}

#[test]
fn sampled_snapshot_rejects_a_different_whole_valid_trace() {
    let profile = standard_profile().unwrap();
    let mut original_rng = ScriptedRng::new([u64::MAX; 4]);
    let original_result = profile
        .roll(FourFaam6Options::new(14), &mut original_rng)
        .unwrap();
    let original = FourFaam6ResultSnapshot::try_capture(&original_result).unwrap();
    assert_eq!(original.sampled_raw_values(), Some(&[6, 6, 6, 6]));

    let mut alternate_rng = ScriptedRng::new([1; 4]);
    let alternate_result = profile
        .roll(FourFaam6Options::new(14), &mut alternate_rng)
        .unwrap();
    let alternate = FourFaam6ResultSnapshot::try_capture(&alternate_result).unwrap();
    assert_eq!(alternate.sampled_raw_values(), Some(&[1, 1, 1, 1]));
    assert_ne!(
        original.sampled_raw_values(),
        alternate.sampled_raw_values()
    );

    let alternate_trace = alternate.sampled_trace().unwrap();
    assert!(alternate_trace.validate_structure().is_ok());
    let mut wire = serde_json::to_value(original).unwrap();
    wire["sampling"]["trace"] = serde_json::to_value(alternate_trace).unwrap();
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());
}

#[test]
fn sampled_snapshot_rejects_inflated_local_trace_and_draw_counters() {
    let profile = standard_profile().unwrap();
    let mut rng = ScriptedRng::new([u64::MAX; 4]);
    let result = profile.roll(FourFaam6Options::new(14), &mut rng).unwrap();
    let valid =
        serde_json::to_value(FourFaam6ResultSnapshot::try_capture(&result).unwrap()).unwrap();

    let mut wire = valid.clone();
    wire["sampling"]["trace_usage"]["entries"] = json!(11);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid.clone();
    wire["sampling"]["budget_usage"]["logical_draws"] = json!(5);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid;
    wire["sampling"]["budget_usage"]["work_units"] = json!(24);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());
}

#[test]
fn rejection_sampling_extra_raw_call_round_trips_valid_snapshot_counters() {
    let profile = standard_profile().unwrap();
    let mut rng = RejectOnceRng::default();
    let result = profile.roll(FourFaam6Options::new(14), &mut rng).unwrap();
    assert_eq!(rng.calls, 5);
    assert_eq!(result.faces.ordered(), [6, 6, 6, 6]);
    assert_eq!(result.sampling_budget_usage().unwrap().logical_draws, 4);
    assert_eq!(result.sampling_budget_usage().unwrap().raw_rng_calls, 5);
    assert_eq!(result.sampling_budget_usage().unwrap().work_units, 24);
    assert_eq!(result.sampling_trace_usage().unwrap().entries, 10);

    let snapshot = FourFaam6ResultSnapshot::try_capture(&result).unwrap();
    let wire = serde_json::to_string(&snapshot).unwrap();
    let decoded: FourFaam6ResultSnapshot = serde_json::from_str(&wire).unwrap();
    assert_eq!(decoded, snapshot);
    assert_eq!(decoded.sampling_budget_usage().unwrap().logical_draws, 4);
    assert_eq!(decoded.sampling_budget_usage().unwrap().raw_rng_calls, 5);
    assert_eq!(decoded.sampling_budget_usage().unwrap().work_units, 24);
    assert_eq!(decoded.sampling_trace_usage().unwrap().entries, 10);
}

#[test]
fn natural_event_and_effective_critical_tier_remain_distinct() {
    let profile = standard_profile().unwrap();
    let sources = [1, 1];
    let options = FourFaam6Options::new(14).with_advantage_sources(&sources);
    let result = profile.resolve([1, 1, 1, 2], options).unwrap();
    assert_eq!(result.natural_critical_event, NaturalCriticalEvent::Failure);
    assert_eq!(result.final_roller_tier, RollerTier::NegativeFailure);
    assert!(!result.effective_critical_tier);

    let snapshot = FourFaam6ResultSnapshot::try_capture(&result).unwrap();
    let decoded: FourFaam6ResultSnapshot =
        serde_json::from_str(&serde_json::to_string(&snapshot).unwrap()).unwrap();
    assert_eq!(
        decoded.natural_critical_event(),
        NaturalCriticalEvent::Failure
    );
    assert_eq!(decoded.final_roller_tier(), RollerTier::NegativeFailure);
    assert!(!decoded.effective_critical_tier());
}

fn valid_wire() -> Value {
    serde_json::to_value(manual_snapshot()).unwrap()
}

#[test]
fn malformed_versions_domains_and_required_nullable_fields_are_rejected() {
    let mut wire = valid_wire();
    wire["schema_version"] = json!(2);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid_wire();
    wire["fdn_version"] = json!(2);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid_wire();
    wire["profile_identity"]["version"] = json!(0);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid_wire();
    wire["profile_identity"]["namespace"] = json!("");
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    for field in ["matching_face", "orientation", "sampling"] {
        let mut wire = valid_wire();
        wire.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());
    }

    let mut wire = valid_wire();
    wire["faces"]["gold"] = json!(0);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid_wire();
    wire["configuration"]["target_difficulty"] = json!("-0");
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());
}

#[test]
fn contradictory_tier_flags_and_canonical_derived_facts_are_rejected() {
    let mut wire = valid_wire();
    wire["tier_index"] = json!(5);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid_wire();
    wire["compatibility_effect_tier"] = json!("critical_failure");
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid_wire();
    wire["final_success"] = json!(false);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid_wire();
    wire["effective_critical_tier"] = json!(true);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid_wire();
    wire["raw_total"] = json!("12");
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());
}

#[test]
fn sampled_role_trace_and_counter_contradictions_are_rejected() {
    let profile = standard_profile().unwrap();
    let mut rng = ScriptedRng::new([u64::MAX; 4]);
    let result = profile.roll(FourFaam6Options::new(14), &mut rng).unwrap();
    let valid =
        serde_json::to_value(FourFaam6ResultSnapshot::try_capture(&result).unwrap()).unwrap();

    let mut wire = valid.clone();
    wire["sampling"]["raw_values"][0] = json!("5");
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid.clone();
    wire["sampling"]["trace_usage"]["entries"] = json!(0);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid.clone();
    wire["sampling"]["budget_usage"]["logical_draws"] = json!(0);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid.clone();
    wire["sampling"]["budget_usage"]["raw_rng_calls"] = json!(3);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    let mut wire = valid;
    let sample = wire["sampling"]["trace"]["entries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find_map(|entry| entry.get_mut("sample"))
        .unwrap();
    sample["face_index"] = json!(0);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());
}

#[test]
fn source_lists_remain_bounded_and_capture_reports_invalid_input() {
    let values = vec![1_i64; MAX_SOURCE_VALUES_PER_LIST as usize + 1];
    let profile = standard_profile().unwrap();
    let mut rng = ScriptedRng::new([u64::MAX; 4]);
    assert!(
        profile
            .roll(FourFaam6Options::new(14).with_modifiers(&values), &mut rng)
            .is_err()
    );
    assert_eq!(rng.calls, 0);

    let mut wire = valid_wire();
    wire["configuration"]["modifiers"] = json!(vec!["1"; MAX_SOURCE_VALUES_PER_LIST as usize + 1]);
    assert!(serde_json::from_value::<FourFaam6ResultSnapshot>(wire).is_err());

    // A validated borrowed result can be captured into owned storage.
    let captured = FourFaam6ResultSnapshot::try_capture(
        &profile
            .resolve([4, 3, 3, 3], FourFaam6Options::new(14))
            .unwrap(),
    );
    assert!(captured.is_ok());
}
