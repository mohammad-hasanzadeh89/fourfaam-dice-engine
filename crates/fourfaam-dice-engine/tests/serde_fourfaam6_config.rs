#![cfg(all(feature = "serde", feature = "expressions"))]

use fourfaam_dice_engine::fourfaam6::{
    AdvantageState, CombinedShiftLimit, FaceRole, FourFaam6Configuration,
    FourFaam6ConfigurationError, FourFaam6Faces, FourFaam6Options, MAX_SOURCE_VALUES_PER_LIST,
    NaturalCriticalEvent, OptionsError, Outcome, OutcomePercentages, OutcomeTable, RollerTier,
    SourceListRole, TierIndex, standard_profile,
};
use serde_json::{Value, json};

#[test]
fn generic_table_serializes_exactly_eight_caller_owned_entries() {
    let table = OutcomeTable::new(core::array::from_fn(|index| format!("custom-{index}")));
    let wire = serde_json::to_value(&table).unwrap();
    assert_eq!(wire.as_array().unwrap().len(), 8);

    let restored: OutcomeTable<String> = serde_json::from_value(wire).unwrap();
    assert_eq!(restored, table);
    assert_eq!(restored.get_index(TierIndex::new(2).unwrap()), "custom-2");
    assert_eq!(restored.get_tier(RollerTier::CriticalSuccess), "custom-7");
    assert!(serde_json::from_value::<OutcomeTable<String>>(json!({"entries": []})).is_err());
    assert!(serde_json::from_value::<OutcomeTable<String>>(json!(["a", "b"])).is_err());
    assert!(
        serde_json::from_value::<OutcomeTable<String>>(json!([0, 1, 2, 3, 4, 5, 6, 7, 8])).is_err()
    );
}

#[test]
fn percentages_preserve_wide_values_and_independent_tables_in_json_value() {
    let direct_values = [i128::MIN, -7, -1, 0, 1, 17, 100, i128::MAX];
    let saving_values = [i128::MAX, 101, 51, 1, 0, -1, -101, i128::MIN];
    let percentages = OutcomePercentages::new(
        OutcomeTable::new(direct_values),
        OutcomeTable::new(saving_values),
    );
    let wire = serde_json::to_value(&percentages).unwrap();

    assert_eq!(wire["direct"][0], i128::MIN.to_string());
    assert_eq!(wire["direct"][7], i128::MAX.to_string());
    assert_eq!(wire["saving_throw"][0], i128::MAX.to_string());
    assert_eq!(wire["saving_throw"][7], i128::MIN.to_string());
    let restored: OutcomePercentages = serde_json::from_value(wire).unwrap();
    assert_eq!(restored.direct().as_array(), &direct_values);
    assert_eq!(restored.saving_throw().as_array(), &saving_values);
    assert_eq!(
        restored.direct().get_index(TierIndex::new(0).unwrap()),
        &i128::MIN
    );
    assert_eq!(
        restored
            .saving_throw()
            .get_index(TierIndex::new(0).unwrap()),
        &i128::MAX
    );

    let malformed = json!({
        "direct": ["0", "1", "2", "3", "4", "5", "6"],
        "saving_throw": ["0", "1", "2", "3", "4", "5", "6", "7"]
    });
    assert!(serde_json::from_value::<OutcomePercentages>(malformed).is_err());
    let noncanonical = json!({
        "direct": ["-0", "1", "2", "3", "4", "5", "6", "7"],
        "saving_throw": ["0", "1", "2", "3", "4", "5", "6", "7"]
    });
    assert!(serde_json::from_value::<OutcomePercentages>(noncanonical).is_err());
    let out_of_range = json!({
        "direct": ["170141183460469231731687303715884105728", "1", "2", "3", "4", "5", "6", "7"],
        "saving_throw": ["0", "1", "2", "3", "4", "5", "6", "7"]
    });
    assert!(serde_json::from_value::<OutcomePercentages>(out_of_range).is_err());
}

#[test]
fn tier_role_outcome_critical_and_advantage_wire_enums_are_named_and_closed() {
    assert_eq!(serde_json::to_value(FaceRole::Red).unwrap(), json!("red"));
    assert_eq!(
        serde_json::from_value::<FaceRole>(json!("black")).unwrap(),
        FaceRole::Black
    );
    assert_eq!(
        serde_json::to_value(RollerTier::CriticalSuccess).unwrap(),
        json!("critical_success")
    );
    assert_eq!(
        serde_json::from_value::<Outcome>(json!("negative_failure")).unwrap(),
        Outcome::NegativeFailure
    );
    assert_eq!(
        serde_json::to_value(NaturalCriticalEvent::None).unwrap(),
        json!("none")
    );
    assert_eq!(
        serde_json::from_value::<AdvantageState>(json!("double_disadvantage")).unwrap(),
        AdvantageState::DoubleDisadvantage
    );
    assert!(serde_json::from_value::<FaceRole>(json!("golden")).is_err());
    assert!(serde_json::from_value::<RollerTier>(json!("tier_9")).is_err());
    assert!(serde_json::from_value::<Outcome>(json!("success")).is_err());
    assert!(serde_json::from_value::<NaturalCriticalEvent>(json!("critical")).is_err());
    assert!(serde_json::from_value::<AdvantageState>(json!("advantage_plus")).is_err());

    assert_eq!(
        serde_json::to_value(TierIndex::new(7).unwrap()).unwrap(),
        json!(7)
    );
    assert_eq!(
        serde_json::from_value::<TierIndex>(json!(0)).unwrap(),
        TierIndex::new(0).unwrap()
    );
    for invalid in [json!(-1), json!(8), json!("1"), json!(1.5)] {
        assert!(serde_json::from_value::<TierIndex>(invalid).is_err());
    }
}

#[test]
fn combined_shift_limit_has_explicit_discriminator_and_checked_decode() {
    let symmetric = CombinedShiftLimit::symmetric(3).unwrap();
    let symmetric_wire = serde_json::to_value(symmetric).unwrap();
    assert_eq!(symmetric_wire, json!({"kind": "symmetric", "maximum": "3"}));
    assert_eq!(
        serde_json::from_value::<CombinedShiftLimit>(symmetric_wire).unwrap(),
        symmetric
    );

    // Equal bounds do not erase the caller's explicit asymmetric representation.
    let asymmetric = CombinedShiftLimit::asymmetric(-3, 3).unwrap();
    let asymmetric_wire = serde_json::to_value(asymmetric).unwrap();
    assert_eq!(
        asymmetric_wire,
        json!({"kind": "asymmetric", "lower": "-3", "upper": "3"})
    );
    assert_eq!(
        serde_json::from_value::<CombinedShiftLimit>(asymmetric_wire).unwrap(),
        asymmetric
    );
    assert!(CombinedShiftLimit::symmetric(-1).is_err());
    assert!(CombinedShiftLimit::asymmetric(2, 1).is_err());
    assert!(CombinedShiftLimit::asymmetric(1, 2).is_err());

    for invalid in [
        json!({"kind": "symmetric", "maximum": "-1"}),
        json!({"kind": "asymmetric", "lower": "2", "upper": "1"}),
        json!({"kind": "asymmetric", "lower": "1", "upper": "3"}),
        json!({"kind": "asymmetric", "lower": "-2", "upper": "-1"}),
        json!({"kind": "unknown", "maximum": "1"}),
        json!({"kind": "symmetric", "maximum": "01"}),
        json!({"kind": "symmetric", "maximum": "9223372036854775808"}),
    ] {
        assert!(serde_json::from_value::<CombinedShiftLimit>(invalid).is_err());
    }
}

#[test]
fn faces_use_named_ordered_roles_and_validate_legal_d6_wire_values_both_ways() {
    let faces = FourFaam6Faces {
        gold: 6,
        white: 2,
        black: 4,
        red: 1,
    };
    assert_eq!(
        serde_json::to_string(&faces).unwrap(),
        r#"{"gold":6,"white":2,"black":4,"red":1}"#
    );
    let restored: FourFaam6Faces =
        serde_json::from_str(r#"{"gold":6,"white":2,"black":4,"red":1}"#).unwrap();
    assert_eq!(restored.ordered(), [6, 2, 4, 1]);
    assert!(
        serde_json::from_str::<FourFaam6Faces>(r#"{"gold":0,"white":2,"black":4,"red":1}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<FourFaam6Faces>(r#"{"gold":6,"white":2,"black":7,"red":1}"#)
            .is_err()
    );
    assert!(serde_json::from_str::<FourFaam6Faces>(r#"{"gold":6,"white":2,"black":4}"#).is_err());
    assert!(
        serde_json::from_str::<FourFaam6Faces>(
            r#"{"gold":6,"white":2,"black":4,"red":1,"other":3}"#
        )
        .is_err()
    );
    assert!(
        serde_json::to_value(FourFaam6Faces {
            gold: 0,
            white: 2,
            black: 4,
            red: 1,
        })
        .is_err()
    );
}

fn configuration_json() -> Value {
    json!({
        "target_difficulty": "-9223372036854775808",
        "modifiers": ["9223372036854775807", "-3", "0"],
        "advantage_sources": ["-1", "2", "-2"],
        "independent_shifts": ["9223372036854775807", "-9223372036854775808"],
        "natural_criticals_enabled": false,
        "combined_shift_limit": {
            "kind": "asymmetric",
            "lower": "-1",
            "upper": "3"
        }
    })
}

#[test]
fn owned_configuration_round_trips_wide_i64_values_and_borrowed_options() {
    let wire = configuration_json();
    let configuration: FourFaam6Configuration = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(configuration.target_difficulty(), i64::MIN);
    assert_eq!(configuration.modifiers(), &[i64::MAX, -3, 0]);
    assert_eq!(configuration.advantage_sources(), &[-1, 2, -2]);
    assert_eq!(configuration.independent_shifts(), &[i64::MAX, i64::MIN]);
    assert!(!configuration.natural_criticals_enabled());
    assert_eq!(configuration.combined_shift_limit().unwrap().lower(), -1);
    assert_eq!(serde_json::to_value(&configuration).unwrap(), wire);

    let mut unlimited_wire = configuration_json();
    unlimited_wire["combined_shift_limit"] = Value::Null;
    let unlimited: FourFaam6Configuration = serde_json::from_value(unlimited_wire.clone()).unwrap();
    assert_eq!(unlimited.combined_shift_limit(), None);
    assert_eq!(serde_json::to_value(unlimited).unwrap(), unlimited_wire);

    let options = configuration.as_options();
    assert_eq!(options.target_difficulty(), i64::MIN);
    assert_eq!(options.modifiers(), &[i64::MAX, -3, 0]);
    assert_eq!(options.advantage_sources(), &[-1, 2, -2]);
    assert_eq!(options.independent_shifts(), &[i64::MAX, i64::MIN]);
    assert!(!options.natural_criticals_enabled());
    assert_eq!(
        options.combined_shift_limit(),
        configuration.combined_shift_limit()
    );

    let invalid_i64 = [
        json!({"target_difficulty": "01"}),
        json!({"target_difficulty": "-0"}),
        json!({"target_difficulty": "9223372036854775808"}),
        json!({"target_difficulty": 1}),
    ];
    for bad_field in invalid_i64 {
        let mut malformed = configuration_json();
        malformed["target_difficulty"] = bad_field["target_difficulty"].clone();
        assert!(serde_json::from_value::<FourFaam6Configuration>(malformed).is_err());
    }

    let mut missing = configuration_json();
    missing
        .as_object_mut()
        .unwrap()
        .remove("independent_shifts");
    assert!(serde_json::from_value::<FourFaam6Configuration>(missing).is_err());
    let mut missing_nullable = configuration_json();
    missing_nullable
        .as_object_mut()
        .unwrap()
        .remove("combined_shift_limit");
    assert!(serde_json::from_value::<FourFaam6Configuration>(missing_nullable).is_err());
    let mut unknown = configuration_json();
    unknown["extra"] = json!(true);
    assert!(serde_json::from_value::<FourFaam6Configuration>(unknown).is_err());
}

#[test]
fn configuration_rejects_oversized_lists_and_capture_checks_before_copying() {
    let mut oversized = configuration_json();
    let count = usize::try_from(MAX_SOURCE_VALUES_PER_LIST).unwrap() + 1;
    oversized["modifiers"] = Value::Array((0..count).map(|_| json!("1")).collect());
    assert!(serde_json::from_value::<FourFaam6Configuration>(oversized).is_err());

    let too_many = vec![0_i64; count];
    let options = FourFaam6Options::new(14).with_independent_shifts(&too_many);
    assert!(matches!(
        FourFaam6Configuration::try_capture(options),
        Err(FourFaam6ConfigurationError::Options(
            OptionsError::TooManySourceValues {
                role: SourceListRole::IndependentShifts,
                ..
            }
        ))
    ));
}

#[test]
fn captured_and_decoded_configuration_resolves_like_original_borrowed_options() {
    let modifiers = [2, -1];
    let advantages = [1, 1, -1];
    let shifts = [2, -3];
    let cap = CombinedShiftLimit::asymmetric(-1, 3).unwrap();
    let borrowed = FourFaam6Options::new(14)
        .with_modifiers(&modifiers)
        .with_advantage_sources(&advantages)
        .with_independent_shifts(&shifts)
        .with_natural_criticals_enabled(false)
        .with_combined_shift_limit(Some(cap));
    let captured = FourFaam6Configuration::try_capture(borrowed).unwrap();
    let decoded: FourFaam6Configuration =
        serde_json::from_slice(&serde_json::to_vec(&captured).unwrap()).unwrap();

    let profile = standard_profile().unwrap();
    let expected = profile.resolve([4, 3, 2, 3], borrowed).unwrap();
    let actual = profile.resolve([4, 3, 2, 3], decoded.as_options()).unwrap();
    assert_eq!(actual.faces.ordered(), expected.faces.ordered());
    assert_eq!(actual.target_difficulty, expected.target_difficulty);
    assert_eq!(actual.modifiers, expected.modifiers);
    assert_eq!(actual.advantage_sources, expected.advantage_sources);
    assert_eq!(actual.independent_shifts, expected.independent_shifts);
    assert_eq!(
        actual.natural_criticals_enabled,
        expected.natural_criticals_enabled
    );
    assert_eq!(actual.combined_shift_limit, expected.combined_shift_limit);
    assert_eq!(actual.raw_total, expected.raw_total);
    assert_eq!(actual.net_modifier, expected.net_modifier);
    assert_eq!(actual.raw_advantage, expected.raw_advantage);
    assert_eq!(actual.advantage_state, expected.advantage_state);
    assert_eq!(actual.total_modifier, expected.total_modifier);
    assert_eq!(actual.modified_total, expected.modified_total);
    assert_eq!(
        actual.natural_critical_event,
        expected.natural_critical_event
    );
    assert_eq!(actual.orientation, expected.orientation);
    assert_eq!(actual.initial_tier, expected.initial_tier);
    assert_eq!(actual.combined_shift, expected.combined_shift);
    assert_eq!(actual.limited_shift, expected.limited_shift);
    assert_eq!(actual.applied_shift, expected.applied_shift);
    assert_eq!(actual.final_roller_tier, expected.final_roller_tier);
    assert_eq!(actual.tier_index, expected.tier_index);
    assert_eq!(actual.final_success, expected.final_success);
}
