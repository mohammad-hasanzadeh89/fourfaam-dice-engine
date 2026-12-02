#![cfg(feature = "expressions")]

#[path = "support/fourfaam6_reference.rs"]
mod fourfaam6_reference;

use fourfaam_dice_engine::fdn::profile::{
    InputType, InputValue, IntegerRange, PreflightLimits, ProfileError, ProfileValue,
    SampleBinding, ValueType,
};
use fourfaam_dice_engine::fourfaam6::standard::{
    MAX_SOURCE_VALUES_PER_LIST, PROFILE_IDENTIFIER, PROFILE_NAMESPACE, PROFILE_VERSION,
    StandardOutput, StandardProfile, standard_profile,
};
use fourfaam6_reference::resolve;

struct Scenario {
    name: &'static str,
    td: i32,
    modifiers: &'static [i32],
    advantage_sources: &'static [i32],
    independent_shifts: &'static [i32],
    natural_criticals_enabled: bool,
    combined_shift_limit: Option<(i32, i32)>,
}

const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "normal baseline",
        td: 14,
        modifiers: &[],
        advantage_sources: &[],
        independent_shifts: &[],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "natural criticals disabled",
        td: 14,
        modifiers: &[],
        advantage_sources: &[],
        independent_shifts: &[],
        natural_criticals_enabled: false,
        combined_shift_limit: None,
    },
    Scenario {
        name: "td 12",
        td: 12,
        modifiers: &[],
        advantage_sources: &[],
        independent_shifts: &[],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "td 16",
        td: 16,
        modifiers: &[],
        advantage_sources: &[],
        independent_shifts: &[],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "additive modifier",
        td: 14,
        modifiers: &[2, -1],
        advantage_sources: &[],
        independent_shifts: &[],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "double disadvantage",
        td: 14,
        modifiers: &[],
        advantage_sources: &[-2],
        independent_shifts: &[],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "disadvantage",
        td: 14,
        modifiers: &[],
        advantage_sources: &[-1],
        independent_shifts: &[],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "normal advantage state",
        td: 14,
        modifiers: &[],
        advantage_sources: &[0],
        independent_shifts: &[],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "advantage",
        td: 14,
        modifiers: &[],
        advantage_sources: &[1],
        independent_shifts: &[],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "double advantage",
        td: 14,
        modifiers: &[],
        advantage_sources: &[2],
        independent_shifts: &[],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "excess cancellation before advantage cap",
        td: 14,
        modifiers: &[],
        advantage_sources: &[2, 2, -2, -1],
        independent_shifts: &[],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "mixed opposing advantage sources",
        td: 14,
        modifiers: &[],
        advantage_sources: &[2, -2],
        independent_shifts: &[],
        natural_criticals_enabled: false,
        combined_shift_limit: None,
    },
    Scenario {
        name: "positive independent shift",
        td: 14,
        modifiers: &[],
        advantage_sources: &[],
        independent_shifts: &[1],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "negative independent shift",
        td: 14,
        modifiers: &[],
        advantage_sources: &[],
        independent_shifts: &[-1],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "advantage and independent shifts cancel",
        td: 14,
        modifiers: &[],
        advantage_sources: &[2],
        independent_shifts: &[-1],
        natural_criticals_enabled: true,
        combined_shift_limit: None,
    },
    Scenario {
        name: "combined cap applies before final tier clamp",
        td: 14,
        modifiers: &[],
        advantage_sources: &[2],
        independent_shifts: &[2],
        natural_criticals_enabled: true,
        combined_shift_limit: Some((0, 0)),
    },
    Scenario {
        name: "asymmetric combined shift cap",
        td: 14,
        modifiers: &[],
        advantage_sources: &[],
        independent_shifts: &[5],
        natural_criticals_enabled: true,
        combined_shift_limit: Some((-1, 3)),
    },
    Scenario {
        name: "negative asymmetric combined shift cap",
        td: 14,
        modifiers: &[],
        advantage_sources: &[-2],
        independent_shifts: &[-5],
        natural_criticals_enabled: false,
        combined_shift_limit: Some((-3, 1)),
    },
];

#[test]
fn bundled_profile_identity_schema_and_limits_are_stable() {
    let profile = standard_profile().expect("standard profile builds");
    let identity = profile.profile().identity();
    assert_eq!(identity.namespace(), PROFILE_NAMESPACE);
    assert_eq!(identity.identifier(), PROFILE_IDENTIFIER);
    assert_eq!(identity.version().get(), PROFILE_VERSION);
    assert_eq!(identity.namespace(), "fourfaam.engine");
    assert_eq!(identity.identifier(), "4faam6");
    assert_eq!(identity.version().get(), 1);

    let inputs = profile.profile().inputs();
    assert_eq!(
        inputs.iter().map(|input| input.name()).collect::<Vec<_>>(),
        [
            "td",
            "modifiers",
            "advantage_sources",
            "independent_shifts",
            "natural_criticals_enabled",
            "combined_shift_limit",
        ]
    );
    assert_eq!(inputs[0].input_type(), InputType::Integer);
    assert_eq!(
        inputs[1].input_type(),
        InputType::IntegerList {
            max_len: MAX_SOURCE_VALUES_PER_LIST
        }
    );
    assert_eq!(inputs[2].input_type(), inputs[1].input_type());
    assert_eq!(inputs[3].input_type(), inputs[1].input_type());
    assert_eq!(inputs[4].input_type(), InputType::Boolean);
    assert_eq!(
        inputs[5].input_type(),
        InputType::OptionalIntegerRange {
            must_contain_zero: true
        }
    );

    let output_names = [
        "faces",
        "gold",
        "white",
        "black",
        "red",
        "td",
        "modifiers",
        "advantage_sources",
        "independent_shifts",
        "natural_criticals_enabled",
        "combined_shift_limit",
        "raw_total",
        "net_modifier",
        "raw_advantage",
        "advantage_state",
        "advantage_modifier",
        "advantage_shift",
        "total_modifier",
        "modified_total",
        "matching_face",
        "natural_critical",
        "orientation_role",
        "initial_tier",
        "independent_shift",
        "combined_shift",
        "limited_shift",
        "applied_shift",
        "final_roller_tier",
        "tier_index",
        "effective_critical_tier",
        "final_success",
        "harmful_effect_tier",
        "harmful_effect_index",
    ];
    assert_eq!(profile.profile().outputs().len(), output_names.len());
    for (index, expected) in output_names.into_iter().enumerate() {
        let output = &profile.profile().outputs()[index];
        assert_eq!(output.name(), expected);
        assert_eq!(profile.output_name(output_slot(index)), expected);
        assert_eq!(profile.output_id(output_slot(index)).index(), index as u32);
    }

    let sample = &profile.profile().samples()[0];
    assert_eq!(sample.name(), "faces");
    assert_eq!(sample.expected_value_count(), 4);
    assert_eq!(profile.profile().sample_value_count(), 4);
    assert_eq!(sample.expression().nodes().len(), 1);
    assert_eq!(sample.pool().count, 4);
    assert!(matches!(
        sample.faces(),
        fourfaam_dice_engine::fdn::PoolFaces::Standard { sides: 6 }
    ));
}

fn output_slot(index: usize) -> StandardOutput {
    const SLOTS: [StandardOutput; 33] = [
        StandardOutput::Faces,
        StandardOutput::Gold,
        StandardOutput::White,
        StandardOutput::Black,
        StandardOutput::Red,
        StandardOutput::TargetDifficulty,
        StandardOutput::Modifiers,
        StandardOutput::AdvantageSources,
        StandardOutput::IndependentShifts,
        StandardOutput::NaturalCriticalEnabled,
        StandardOutput::CombinedShiftLimit,
        StandardOutput::RawTotal,
        StandardOutput::NetModifier,
        StandardOutput::RawAdvantage,
        StandardOutput::AdvantageState,
        StandardOutput::AdvantageModifier,
        StandardOutput::AdvantageShift,
        StandardOutput::TotalModifier,
        StandardOutput::ModifiedTotal,
        StandardOutput::MatchingFace,
        StandardOutput::NaturalCritical,
        StandardOutput::OrientationRole,
        StandardOutput::InitialTier,
        StandardOutput::IndependentShift,
        StandardOutput::CombinedShift,
        StandardOutput::LimitedShift,
        StandardOutput::AppliedShift,
        StandardOutput::FinalRollerTier,
        StandardOutput::TierIndex,
        StandardOutput::EffectiveCriticalTier,
        StandardOutput::FinalSuccess,
        StandardOutput::HarmfulEffectTier,
        StandardOutput::HarmfulEffectIndex,
    ];
    SLOTS[index]
}

#[test]
fn standard_profile_matches_independent_reference_for_all_ordered_face_tuples() {
    let profile = standard_profile().expect("standard profile builds once for reuse");
    for scenario in SCENARIOS {
        for gold in 1_u8..=6 {
            for white in 1_u8..=6 {
                for black in 1_u8..=6 {
                    for red in 1_u8..=6 {
                        let faces = [gold, white, black, red];
                        assert_matches_reference(&profile, scenario, faces);
                    }
                }
            }
        }
    }
}

fn assert_matches_reference(profile: &StandardProfile, scenario: &Scenario, faces: [u8; 4]) {
    let expected = resolve(
        faces,
        scenario.td,
        scenario.modifiers,
        scenario.advantage_sources,
        scenario.independent_shifts,
        scenario.natural_criticals_enabled,
        scenario.combined_shift_limit,
    );
    let modifiers: Vec<i128> = scenario.modifiers.iter().copied().map(i128::from).collect();
    let advantage_sources: Vec<i128> = scenario
        .advantage_sources
        .iter()
        .copied()
        .map(i128::from)
        .collect();
    let independent_shifts: Vec<i128> = scenario
        .independent_shifts
        .iter()
        .copied()
        .map(i128::from)
        .collect();
    let inputs = [
        InputValue::Integer(i128::from(scenario.td)),
        InputValue::IntegerList(&modifiers),
        InputValue::IntegerList(&advantage_sources),
        InputValue::IntegerList(&independent_shifts),
        InputValue::Boolean(scenario.natural_criticals_enabled),
        InputValue::OptionalIntegerRange(scenario.combined_shift_limit.map(|(lower, upper)| {
            IntegerRange::new(i128::from(lower), i128::from(upper))
                .expect("fixture ranges are ordered")
        })),
    ];
    let raw_faces: [i128; 4] = faces.map(i128::from);
    let bindings = [SampleBinding::new(&raw_faces)];
    let evaluation = profile
        .evaluate(&inputs, &bindings)
        .unwrap_or_else(|error| panic!("{} {faces:?}: {error}", scenario.name));

    let read = |slot| {
        evaluation
            .output(profile.output_id(slot))
            .expect("declared standard output")
    };
    assert_eq!(
        read(StandardOutput::Faces),
        ProfileValue::IntegerList(&raw_faces),
        "{} {faces:?} faces",
        scenario.name
    );
    for (slot, face) in [
        (StandardOutput::Gold, faces[0]),
        (StandardOutput::White, faces[1]),
        (StandardOutput::Black, faces[2]),
        (StandardOutput::Red, faces[3]),
    ] {
        assert_eq!(read(slot), ProfileValue::Integer(i128::from(face)));
    }
    assert_eq!(
        read(StandardOutput::TargetDifficulty),
        ProfileValue::Integer(i128::from(expected.td))
    );
    assert_eq!(
        read(StandardOutput::Modifiers),
        ProfileValue::IntegerList(&modifiers)
    );
    assert_eq!(
        read(StandardOutput::AdvantageSources),
        ProfileValue::IntegerList(&advantage_sources)
    );
    assert_eq!(
        read(StandardOutput::IndependentShifts),
        ProfileValue::IntegerList(&independent_shifts)
    );
    assert_eq!(
        read(StandardOutput::NaturalCriticalEnabled),
        ProfileValue::Boolean(expected.natural_criticals_enabled)
    );
    let expected_limit = expected.combined_shift_limit.map(|(lower, upper)| {
        IntegerRange::new(i128::from(lower), i128::from(upper)).expect("oracle range is ordered")
    });
    assert_eq!(
        read(StandardOutput::CombinedShiftLimit),
        ProfileValue::OptionalIntegerRange(expected_limit)
    );

    assert_integer(
        read(StandardOutput::RawTotal),
        i128::from(expected.raw_total),
        scenario,
        faces,
        "raw total",
    );
    assert_integer(
        read(StandardOutput::NetModifier),
        i128::from(expected.net_modifier),
        scenario,
        faces,
        "net modifier",
    );
    assert_integer(
        read(StandardOutput::RawAdvantage),
        i128::from(expected.raw_advantage),
        scenario,
        faces,
        "raw advantage",
    );
    assert_integer(
        read(StandardOutput::AdvantageState),
        i128::from(expected.advantage_state),
        scenario,
        faces,
        "advantage state",
    );
    assert_integer(
        read(StandardOutput::AdvantageModifier),
        i128::from(expected.advantage_modifier),
        scenario,
        faces,
        "advantage modifier",
    );
    assert_integer(
        read(StandardOutput::AdvantageShift),
        i128::from(expected.advantage_shift),
        scenario,
        faces,
        "advantage shift",
    );
    assert_integer(
        read(StandardOutput::TotalModifier),
        i128::from(expected.total_modifier),
        scenario,
        faces,
        "total modifier",
    );
    assert_integer(
        read(StandardOutput::ModifiedTotal),
        i128::from(expected.modified_total),
        scenario,
        faces,
        "modified total",
    );
    assert_eq!(
        read(StandardOutput::MatchingFace),
        ProfileValue::OptionalInteger(expected.matching_face.map(i128::from)),
        "{} {faces:?} matching face",
        scenario.name
    );
    assert_integer(
        read(StandardOutput::NaturalCritical),
        i128::from(expected.natural_critical),
        scenario,
        faces,
        "natural critical",
    );
    assert_eq!(
        read(StandardOutput::OrientationRole),
        ProfileValue::OptionalInteger(expected.orientation_role.map(i128::from)),
        "{} {faces:?} orientation",
        scenario.name
    );
    assert_integer(
        read(StandardOutput::InitialTier),
        i128::from(expected.initial_tier),
        scenario,
        faces,
        "initial tier",
    );
    assert_integer(
        read(StandardOutput::IndependentShift),
        i128::from(expected.independent_shift),
        scenario,
        faces,
        "independent shift",
    );
    assert_integer(
        read(StandardOutput::CombinedShift),
        i128::from(expected.combined_shift),
        scenario,
        faces,
        "combined shift",
    );
    assert_integer(
        read(StandardOutput::LimitedShift),
        i128::from(expected.limited_shift),
        scenario,
        faces,
        "limited shift",
    );
    assert_integer(
        read(StandardOutput::AppliedShift),
        i128::from(expected.applied_shift),
        scenario,
        faces,
        "applied shift",
    );
    assert_integer(
        read(StandardOutput::FinalRollerTier),
        i128::from(expected.final_tier),
        scenario,
        faces,
        "final roller tier",
    );
    assert_integer(
        read(StandardOutput::TierIndex),
        i128::from(expected.tier_index),
        scenario,
        faces,
        "roller tier index",
    );
    assert_eq!(
        read(StandardOutput::EffectiveCriticalTier),
        ProfileValue::Boolean(expected.effective_critical_tier),
        "{} {faces:?} effective critical",
        scenario.name
    );
    assert_eq!(
        read(StandardOutput::FinalSuccess),
        ProfileValue::Boolean(expected.final_success),
        "{} {faces:?} final success",
        scenario.name
    );
    assert_integer(
        read(StandardOutput::HarmfulEffectTier),
        i128::from(9 - expected.final_tier),
        scenario,
        faces,
        "harmful compatibility tier",
    );
    assert_integer(
        read(StandardOutput::HarmfulEffectIndex),
        i128::from(8 - expected.final_tier),
        scenario,
        faces,
        "harmful compatibility index",
    );
}

fn assert_integer(
    actual: ProfileValue<'_>,
    expected: i128,
    scenario: &Scenario,
    faces: [u8; 4],
    field: &str,
) {
    assert_eq!(
        actual,
        ProfileValue::Integer(expected),
        "{} {faces:?} {field}",
        scenario.name
    );
}

#[test]
fn profile_preflight_rejects_bad_options_before_manual_face_binding() {
    let profile = standard_profile().expect("standard profile builds");
    let too_many = vec![0_i128; usize::try_from(MAX_SOURCE_VALUES_PER_LIST).unwrap() + 1];
    let inputs = [
        InputValue::Integer(14),
        InputValue::IntegerList(&too_many),
        InputValue::IntegerList(&[]),
        InputValue::IntegerList(&[]),
        InputValue::Boolean(true),
        InputValue::OptionalIntegerRange(None),
    ];
    assert!(matches!(
        profile.preflight(&inputs, PreflightLimits::default()),
        Err(ProfileError::InputListLimit { input: 1, .. })
    ));

    let inverted = IntegerRange::new(4, 3);
    assert!(inverted.is_none());
    let excludes_zero = IntegerRange::new(1, 3).expect("valid inclusive range");
    let inputs = [
        InputValue::Integer(14),
        InputValue::IntegerList(&[]),
        InputValue::IntegerList(&[]),
        InputValue::IntegerList(&[]),
        InputValue::Boolean(true),
        InputValue::OptionalIntegerRange(Some(excludes_zero)),
    ];
    assert!(matches!(
        profile.preflight(&inputs, PreflightLimits::default()),
        Err(ProfileError::InvalidInputRange { input: 5 })
    ));

    assert_eq!(
        profile.profile().outputs()[0].value_type(),
        ValueType::IntegerList
    );

    let modifiers = [i128::MAX, 1];
    let inputs = [
        InputValue::Integer(14),
        InputValue::IntegerList(&modifiers),
        InputValue::IntegerList(&[]),
        InputValue::IntegerList(&[]),
        InputValue::Boolean(true),
        InputValue::OptionalIntegerRange(None),
    ];
    assert!(matches!(
        profile
            .profile()
            .preflight(&inputs, PreflightLimits::default()),
        Err(ProfileError::ArithmeticOverflow {
            operation: "integer list sum"
        })
    ));
}
