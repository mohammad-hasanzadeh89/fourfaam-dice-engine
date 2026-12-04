#![cfg(all(feature = "probability", feature = "serde", feature = "expressions"))]

use num_bigint::BigInt;
use num_rational::BigRational;
use serde_json::{Value, json};

use fourfaam_dice_engine::fdn::profile::{InputType, InputValue, PreflightLimits, ProfileBuilder};
use fourfaam_dice_engine::fourfaam6::{
    FourFaam6Options, NaturalCriticalEvent, OutcomePercentages, OutcomeTable, RollerTier,
    standard_profile,
};
use fourfaam_dice_engine::probability::{
    ExplodingStandardDie, FourFaam6Statistics, ProbabilityControl, ProbabilityLimits,
    ProfileOutcome, ProfileScalar, finite_profile, fourfaam6_statistics,
};

fn q(numerator: i128, denominator: i128) -> BigRational {
    BigRational::new(numerator.into(), denominator.into())
}

fn tier_order() -> [RollerTier; 8] {
    [
        RollerTier::CriticalFailure,
        RollerTier::NegativeFailure,
        RollerTier::NeutralFailure,
        RollerTier::PositiveFailure,
        RollerTier::NegativeSuccess,
        RollerTier::NeutralSuccess,
        RollerTier::PositiveSuccess,
        RollerTier::CriticalSuccess,
    ]
}

fn stats_with_extrema() -> FourFaam6Statistics {
    let profile = standard_profile().unwrap();
    let percentages = OutcomePercentages::new(
        OutcomeTable::new([i128::MIN; 8]),
        OutcomeTable::new([i128::MAX; 8]),
    );
    fourfaam6_statistics(
        &profile,
        FourFaam6Options::new(14),
        &percentages,
        ProbabilityLimits::unlimited(),
        ProbabilityControl::new(),
    )
    .unwrap()
}

fn sample_profile_outcome() -> ProfileOutcome {
    let mut builder = ProfileBuilder::new("serde.tests", "concrete-outcome", 1).unwrap();
    let integer = builder.add_input("integer", InputType::Integer).unwrap();
    let boolean = builder.add_input("boolean", InputType::Boolean).unwrap();
    let optional = builder
        .add_input("optional", InputType::OptionalInteger)
        .unwrap();
    let integer_output = builder
        .add_output(
            "integer",
            fourfaam_dice_engine::fdn::profile::ValueRef::Input(integer),
        )
        .unwrap();
    let boolean_output = builder
        .add_output(
            "boolean",
            fourfaam_dice_engine::fdn::profile::ValueRef::Input(boolean),
        )
        .unwrap();
    let optional_output = builder
        .add_output(
            "optional",
            fourfaam_dice_engine::fdn::profile::ValueRef::Input(optional),
        )
        .unwrap();
    let profile = builder.build().unwrap();
    let values = [
        InputValue::Integer(i128::MIN),
        InputValue::Boolean(true),
        InputValue::OptionalInteger(None),
    ];
    let pmf = finite_profile(
        &profile,
        &values,
        &[integer_output, boolean_output, optional_output],
        PreflightLimits::default(),
        ProbabilityLimits::unlimited(),
        ProbabilityControl::new(),
    )
    .unwrap();
    *pmf.rows().next().unwrap().0
}

fn fraction(numerator: &str, denominator: &str) -> Value {
    json!({"numerator": numerator, "denominator": denominator})
}

fn synthetic_statistics_wire() -> Value {
    let zero = fraction("0", "1");
    let one = fraction("1", "1");
    let mut joint_rows = Vec::new();
    for natural in 0..3 {
        let mut row = vec![zero.clone(); 8];
        if natural == 0 {
            row[0] = one.clone();
        }
        joint_rows.push(Value::Array(row));
    }
    let mut initial = vec![zero; 8];
    initial[0] = one;
    json!({
        "version": 1,
        "joint": joint_rows,
        "initial": initial,
        "failure_mass": fraction("0", "1"),
        "expected_direct_percentage": fraction("0", "1"),
        "expected_saving_throw_percentage": fraction("0", "1"),
        "usage": {
            "schema_version": 1,
            "peak_distribution_entries": "0",
            "peak_intermediate_states": "0",
            "elementary_operations": "0",
            "peak_estimated_memory_bytes": "0"
        }
    })
}

#[test]
fn exploding_standard_die_roundtrips_full_u64_sides_and_rejects_bad_forms() {
    let die = ExplodingStandardDie::new(u64::MAX).unwrap();
    let wire = serde_json::to_value(die).unwrap();
    assert_eq!(wire, json!({"version": 1, "sides": "18446744073709551615"}));
    assert_eq!(
        serde_json::from_value::<ExplodingStandardDie>(wire).unwrap(),
        die
    );

    assert_eq!(
        serde_json::from_str::<ExplodingStandardDie>(r#"[1,"2"]"#)
            .unwrap()
            .sides(),
        2
    );
    for invalid in [
        r#"{"version":1,"sides":"0"}"#,
        r#"{"version":1,"sides":"1"}"#,
        r#"{"version":1,"sides":"02"}"#,
        r#"{"version":1,"sides":"+2"}"#,
        r#"{"version":1,"sides":2}"#,
        r#"{"version":2,"sides":"2"}"#,
        r#"{"version":1,"sides":"2","extra":0}"#,
        r#"{"version":1,"version":1,"sides":"2"}"#,
        r#"{"sides":"2"}"#,
        r#"{"version":1}"#,
        r#"[1]"#,
        r#"[1,"2",null]"#,
        r#"["2",1]"#,
    ] {
        assert!(
            serde_json::from_str::<ExplodingStandardDie>(invalid).is_err(),
            "accepted {invalid}"
        );
    }
}

#[test]
fn profile_outcome_and_scalars_preserve_order_duplicates_null_and_i128_extrema() {
    let outcome = sample_profile_outcome();
    let encoded = serde_json::to_string(&outcome).unwrap();
    assert!(encoded.contains(r#""integer":"-170141183460469231731687303715884105728""#));
    assert!(encoded.contains(r#""boolean":true"#));
    assert!(encoded.contains(r#""optional_integer":null"#));
    let decoded: ProfileOutcome = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, outcome);
    assert_eq!(
        decoded.values(),
        [
            ProfileScalar::Integer(i128::MIN),
            ProfileScalar::Boolean(true),
            ProfileScalar::OptionalInteger(None),
        ]
    );

    let scalar: ProfileScalar = serde_json::from_str(r#"{"optional_integer":null}"#).unwrap();
    assert_eq!(scalar, ProfileScalar::OptionalInteger(None));
    let maximum = serde_json::to_string(&ProfileScalar::Integer(i128::MAX)).unwrap();
    assert_eq!(
        serde_json::from_str::<ProfileScalar>(&maximum).unwrap(),
        ProfileScalar::Integer(i128::MAX)
    );
    let ordered: ProfileOutcome = serde_json::from_str(
        r#"{"values":[{"integer":"1"},{"integer":"1"},{"boolean":false}],"version":1}"#,
    )
    .unwrap();
    assert_eq!(
        ordered.values(),
        [
            ProfileScalar::Integer(1),
            ProfileScalar::Integer(1),
            ProfileScalar::Boolean(false),
        ]
    );

    for invalid in [
        r#"{"version":2,"values":[{"integer":"0"}]}"#,
        r#"{"version":1,"values":[],"extra":0}"#,
        r#"{"version":1,"version":1,"values":[{"integer":"0"}]}"#,
        r#"{"version":1,"values":[{"integer":"0"}],"values":[{"integer":"1"}]}"#,
        r#"{"version":1}"#,
        r#"{"values":[{"integer":"0"}]}"#,
        r#"[1]"#,
        r#"[1,[{"integer":"0"}],null]"#,
        r#"[[{"integer":"0"}],1]"#,
        r#"[2,[{"integer":"0"}]]"#,
        r#"[1,[]]"#,
        r#"[1,[{"integer":"0"},{"integer":"1"},{"integer":"2"},{"integer":"3"},{"integer":"4"},{"integer":"5"},{"integer":"6"},{"integer":"7"},{"integer":"8"}]]"#,
        r#"{"version":1,"values":[{"integer":"+1"}]}"#,
        r#"{"version":1,"values":[{"integer":"-0"}]}"#,
        r#"{"version":1,"values":[{"integer":"01"}]}"#,
        r#"{"version":1,"values":[{"integer":"170141183460469231731687303715884105728"}]}"#,
        r#"{"version":1,"values":[{"integer":1}]}"#,
        r#"{"version":1,"values":[{"boolean":1}]}"#,
        r#"{"version":1,"values":[{"optional_integer":"01"}]}"#,
        r#"{"version":1,"values":[{}]}"#,
        r#"{"version":1,"values":[{"integer":"1","boolean":false}]}"#,
    ] {
        assert!(
            serde_json::from_str::<ProfileOutcome>(invalid).is_err(),
            "accepted {invalid}"
        );
    }
    assert!(serde_json::from_str::<ProfileScalar>("{}").is_err());
}

#[test]
fn statistics_roundtrip_extreme_signed_expectations_and_rebuilds_marginals() {
    let statistics = stats_with_extrema();
    assert_eq!(
        statistics.expected_direct_percentage(),
        &BigRational::from_integer(BigInt::from(i128::MIN))
    );
    assert_eq!(
        statistics.expected_saving_throw_percentage(),
        &BigRational::from_integer(BigInt::from(i128::MAX))
    );

    let encoded = serde_json::to_string(&statistics).unwrap();
    assert!(encoded.contains(r#""expected_direct_percentage":{"numerator":"-170141183460469231731687303715884105728","denominator":"1"}"#));
    assert!(encoded.contains(r#""expected_saving_throw_percentage":{"numerator":"170141183460469231731687303715884105727","denominator":"1"}"#));
    let decoded: FourFaam6Statistics = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, statistics);

    let mut joint_total = q(0, 1);
    let mut successful_total = q(0, 1);
    for event in [
        NaturalCriticalEvent::None,
        NaturalCriticalEvent::Failure,
        NaturalCriticalEvent::Success,
    ] {
        let mut natural_total = q(0, 1);
        for tier in tier_order() {
            let mass = decoded.joint_mass(event, tier);
            joint_total += mass;
            natural_total += mass;
        }
        assert_eq!(decoded.natural_mass(event), &natural_total);
    }
    assert_eq!(joint_total.clone() + decoded.failure_mass(), q(1, 1));
    successful_total += &joint_total;
    let mut initial_total = q(0, 1);
    for tier in tier_order() {
        initial_total += decoded.initial_tier_mass(tier);
    }
    assert_eq!(initial_total, successful_total);

    let mut forged_usage = serde_json::to_value(&statistics).unwrap();
    forged_usage["usage"]["peak_distribution_entries"] = json!("0");
    forged_usage["usage"]["peak_intermediate_states"] = json!("18446744073709551615");
    forged_usage["usage"]["elementary_operations"] = json!("0");
    forged_usage["usage"]["peak_estimated_memory_bytes"] = json!("0");
    let forged: FourFaam6Statistics = serde_json::from_value(forged_usage).unwrap();
    assert_eq!(forged.usage().peak_distribution_entries, 0);
    assert_eq!(forged.usage().peak_intermediate_states, u64::MAX);
}

#[test]
fn statistics_reject_corrupt_lattices_totals_initial_mass_and_expectations() {
    let statistics = stats_with_extrema();
    let original = serde_json::to_value(statistics).unwrap();

    let mut invalid_lattice = original.clone();
    invalid_lattice["joint"][0][0] = fraction("1", "7");
    assert!(serde_json::from_value::<FourFaam6Statistics>(invalid_lattice).is_err());

    let mut bad_total = original.clone();
    let mut removed_positive = false;
    for natural in 0..3 {
        for tier in 0..8 {
            if bad_total["joint"][natural][tier]["numerator"] != "0" {
                bad_total["joint"][natural][tier] = fraction("0", "1");
                removed_positive = true;
                break;
            }
        }
        if removed_positive {
            break;
        }
    }
    assert!(removed_positive);
    assert!(serde_json::from_value::<FourFaam6Statistics>(bad_total).is_err());

    let mut bad_initial_total = original.clone();
    bad_initial_total["initial"][0] = fraction("1", "1296");
    assert!(serde_json::from_value::<FourFaam6Statistics>(bad_initial_total).is_err());

    let mut bad_failure = original.clone();
    bad_failure["failure_mass"] = fraction("1", "1");
    assert!(serde_json::from_value::<FourFaam6Statistics>(bad_failure).is_err());

    let mut off_lattice_expectation = original.clone();
    off_lattice_expectation["expected_direct_percentage"] = fraction("1", "7");
    assert!(serde_json::from_value::<FourFaam6Statistics>(off_lattice_expectation).is_err());

    let mut out_of_range_expectation = original.clone();
    out_of_range_expectation["expected_direct_percentage"] =
        fraction("170141183460469231731687303715884105728", "1");
    assert!(serde_json::from_value::<FourFaam6Statistics>(out_of_range_expectation).is_err());

    let mut missing_usage = original.clone();
    missing_usage.as_object_mut().unwrap().remove("usage");
    assert!(serde_json::from_value::<FourFaam6Statistics>(missing_usage).is_err());
}

#[test]
fn concrete_structs_accept_exact_positional_sequences_and_reject_bad_arity_order_and_versions() {
    let die: ExplodingStandardDie = serde_json::from_str(r#"[1,"6"]"#).unwrap();
    assert_eq!(die.sides(), 6);
    let outcome: ProfileOutcome = serde_json::from_str(r#"[1,[{"integer":"-5"}]]"#).unwrap();
    assert_eq!(outcome.values(), [ProfileScalar::Integer(-5)]);

    let map = synthetic_statistics_wire();
    let fraction_to_sequence = |fraction: &Value| {
        json!([
            fraction["numerator"].clone(),
            fraction["denominator"].clone()
        ])
    };
    let joint = map["joint"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            Value::Array(
                row.as_array()
                    .unwrap()
                    .iter()
                    .map(fraction_to_sequence)
                    .collect(),
            )
        })
        .collect::<Vec<_>>();
    let initial = map["initial"]
        .as_array()
        .unwrap()
        .iter()
        .map(fraction_to_sequence)
        .collect::<Vec<_>>();
    let usage = json!([1, "0", "0", "0", "0"]);
    let positional = json!([
        1,
        joint,
        initial,
        fraction_to_sequence(&map["failure_mass"]),
        fraction_to_sequence(&map["expected_direct_percentage"]),
        fraction_to_sequence(&map["expected_saving_throw_percentage"]),
        usage
    ]);
    let decoded: FourFaam6Statistics = serde_json::from_value(positional.clone()).unwrap();
    assert_eq!(
        decoded.joint_mass(NaturalCriticalEvent::None, tier_order()[0]),
        &q(1, 1)
    );
    assert_eq!(decoded.failure_mass(), &q(0, 1));

    for invalid in [
        json!([
            2,
            positional[1].clone(),
            positional[2].clone(),
            positional[3].clone(),
            positional[4].clone(),
            positional[5].clone(),
            positional[6].clone()
        ]),
        json!([1]),
        json!([
            1,
            positional[1].clone(),
            positional[2].clone(),
            positional[3].clone(),
            positional[4].clone(),
            positional[5].clone()
        ]),
        json!([
            1,
            positional[1].clone(),
            positional[2].clone(),
            positional[3].clone(),
            positional[4].clone(),
            positional[5].clone(),
            positional[6].clone(),
            null
        ]),
    ] {
        assert!(serde_json::from_value::<FourFaam6Statistics>(invalid).is_err());
    }

    let mut wrong_joint_rows = map.clone();
    wrong_joint_rows["joint"] = json!([map["joint"][0].clone(), map["joint"][1].clone()]);
    assert!(serde_json::from_value::<FourFaam6Statistics>(wrong_joint_rows).is_err());
    let mut wrong_joint_columns = map.clone();
    wrong_joint_columns["joint"][0] = json!([fraction("1", "1")]);
    assert!(serde_json::from_value::<FourFaam6Statistics>(wrong_joint_columns).is_err());
    let mut wrong_initial_length = map.clone();
    wrong_initial_length["initial"] = json!([fraction("1", "1")]);
    assert!(serde_json::from_value::<FourFaam6Statistics>(wrong_initial_length).is_err());

    for invalid in [
        r#"{"version":1,"joint":[],"initial":[],"failure_mass":{"numerator":"0","denominator":"1"},"expected_direct_percentage":{"numerator":"0","denominator":"1"},"expected_saving_throw_percentage":{"numerator":"0","denominator":"1"},"usage":{}}"#,
        r#"{"version":1,"version":1}"#,
        r#"{"version":2}"#,
        r#"[1,[],[],["0","1"],["0","1"],["0","1"],[1,"0","0","0","0"]]"#,
    ] {
        assert!(serde_json::from_str::<FourFaam6Statistics>(invalid).is_err());
    }
}
