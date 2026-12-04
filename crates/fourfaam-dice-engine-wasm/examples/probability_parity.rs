//! Deterministic native semantic fixture producer for the H6 probability parity
//! suite. This example calls the native probability APIs directly; it does not
//! enter the WASM request executor or serialize through the transport layer.

use fourfaam_dice_engine::Limits;
use fourfaam_dice_engine::dice::{NumericFaces, WeightedFace, WeightedFaces};
use fourfaam_dice_engine::exact::RoundingConfig;
use fourfaam_dice_engine::fdn::profile::{PreflightLimits, ProfileBuilder, ValueRef};
use fourfaam_dice_engine::fdn::{self, ExpressionLimits};
use fourfaam_dice_engine::fourfaam6::{
    FourFaam6Configuration, NaturalCriticalEvent, OutcomePercentages, RollerTier, standard_profile,
};
use fourfaam_dice_engine::probability::{
    ExactProbability, ExplodingStandardDie, FinitePmf, ProbabilityControl, ProbabilityError,
    ProbabilityLimits, ProbabilityResource, ProfileScalar, finite_expression, finite_profile,
    fourfaam6_statistics, numeric_faces, standard_dice, weighted_face_positions,
    weighted_numeric_dice,
};
use serde_json::{Value, json};

const PROBABILITY_VERSION: u32 = 1;
const FDN_SOURCE: &str = "1d[1,2]";
const CHECKED_OVERFLOW_SOURCE: &str = "170141183460469231731687303715884105727+1";
const EXPLODING_D2_POINT_DENOMINATOR: &str = "680564733841876926926749214863536422912";
const DOUBLE_ADVANTAGE_JOINT_COUNTS: [[u32; 8]; 3] = [
    [0, 0, 93, 88, 83, 306, 302, 298],
    [0, 63, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 63],
];
const DOUBLE_ADVANTAGE_FINAL_COUNTS: [u32; 8] = [0, 63, 93, 88, 83, 306, 302, 361];
const CUSTOM_DIRECT_TABLE: [&str; 8] = ["37", "0", "-123", "5", "-200", "-17", "80", "-46"];
const CUSTOM_SAVE_TABLE: [&str; 8] = ["-91", "120", "0", "-44", "33", "-180", "-7", "4"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut cases = Vec::new();
    let limits = ProbabilityLimits::default();
    let control = || ProbabilityControl::default();

    // Standard dice: retain the canonical ordered sum support and check the
    // elementary 2d6 count law independently before producing its fixture.
    let standard = standard_dice(2, 6, limits, control())?;
    let standard_result = standard_pmf(&standard);
    assert_eq!(
        standard_result["rows"],
        json!([
            {"outcome":"2", "mass": fraction_strings("1", "36")},
            {"outcome":"3", "mass": fraction_strings("1", "18")},
            {"outcome":"4", "mass": fraction_strings("1", "12")},
            {"outcome":"5", "mass": fraction_strings("1", "9")},
            {"outcome":"6", "mass": fraction_strings("5", "36")},
            {"outcome":"7", "mass": fraction_strings("1", "6")},
            {"outcome":"8", "mass": fraction_strings("5", "36")},
            {"outcome":"9", "mass": fraction_strings("1", "9")},
            {"outcome":"10", "mass": fraction_strings("1", "12")},
            {"outcome":"11", "mass": fraction_strings("1", "18")},
            {"outcome":"12", "mass": fraction_strings("1", "36")}
        ])
    );
    cases.push(case(
        "standard-2d6",
        "probability_standard_dice",
        json!({"count":"2", "sides":"6"}),
        result(standard_result),
    ));

    // Repeated custom face slots remain equally likely before aggregation.
    let duplicate_faces = NumericFaces::new(vec![2, 2, 5], Limits::default())?;
    let duplicate_pmf = numeric_faces(2, &duplicate_faces, limits, control())?;
    let duplicate_result = signed_pmf(&duplicate_pmf);
    assert_eq!(
        duplicate_result["rows"],
        json!([
            {"outcome":"4", "mass": fraction_strings("4", "9")},
            {"outcome":"7", "mass": fraction_strings("4", "9")},
            {"outcome":"10", "mass": fraction_strings("1", "9")}
        ])
    );
    cases.push(case(
        "numeric-faces-duplicate-slots",
        "probability_numeric_faces",
        json!({"count":"2", "faces":["2", "2", "5"]}),
        result(duplicate_result),
    ));

    // An outcome outside JavaScript's exact integer range is still carried as
    // a signed i128 decimal wire string.
    let beyond_js_integer = NumericFaces::new(vec![9_007_199_254_740_993], Limits::default())?;
    let beyond_js_pmf = numeric_faces(1, &beyond_js_integer, limits, control())?;
    cases.push(case(
        "numeric-face-beyond-js-precision",
        "probability_numeric_faces",
        json!({"count":"1", "faces":["9007199254740993"]}),
        result(signed_pmf(&beyond_js_pmf)),
    ));

    let weighted = WeightedFaces::new(
        vec![WeightedFace::new(-1_i64, 1)?, WeightedFace::new(2_i64, 3)?],
        Limits::default(),
    )?;
    let weighted_pmf = weighted_numeric_dice(2, &weighted, limits, control())?;
    cases.push(case(
        "weighted-numeric-dice",
        "probability_weighted_numeric_dice",
        json!({
            "count":"2",
            "faces":[{"value":"-1", "weight":"1"}, {"value":"2", "weight":"3"}]
        }),
        result(signed_pmf(&weighted_pmf)),
    ));

    // Equal payloads are intentionally kept as distinct weighted positions.
    let positional = WeightedFaces::new(
        vec![
            WeightedFace::new(9_i64, 2)?,
            WeightedFace::new(9_i64, 3)?,
            WeightedFace::new(-4_i64, 1)?,
        ],
        Limits::default(),
    )?;
    let positions_pmf = weighted_face_positions(&positional, limits, control())?;
    let positions_result = positions_pmf_result(&positions_pmf);
    assert_eq!(
        positions_result["rows"],
        json!([
            {"outcome":"0", "mass": fraction_strings("1", "3")},
            {"outcome":"1", "mass": fraction_strings("1", "2")},
            {"outcome":"2", "mass": fraction_strings("1", "6")}
        ])
    );
    cases.push(case(
        "weighted-face-positions-duplicate-payloads",
        "probability_weighted_face_positions",
        json!({"faces":[
            {"value":"9", "weight":"2"},
            {"value":"9", "weight":"3"},
            {"value":"-4", "weight":"1"}
        ]}),
        result(positions_result),
    ));

    // The source and opaque native AST spell the same validated finite law.
    let parsed = fdn::parse(FDN_SOURCE)?;
    let ast_json = serde_json::to_string(&parsed)?;
    let source_pmf = finite_expression(
        &parsed,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        limits,
        control(),
    )?;
    let source_result = finite_expression_pmf(&source_pmf);
    assert_eq!(
        source_result,
        json!({
            "probability_version":PROBABILITY_VERSION,
            "rows":[
                {"outcome":{"numerator":"1", "denominator":"1"}, "mass":fraction_strings("1", "2")},
                {"outcome":{"numerator":"2", "denominator":"1"}, "mass":fraction_strings("1", "2")}
            ],
            "failure_mass":fraction_strings("0", "1")
        })
    );
    cases.push(case(
        "finite-expression-source",
        "probability_finite_expression",
        json!({"source":FDN_SOURCE}),
        result(source_result.clone()),
    ));
    let ast_pmf = finite_expression(
        &parsed,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        limits,
        control(),
    )?;
    let ast_result = finite_expression_pmf(&ast_pmf);
    assert_eq!(ast_result, source_result);
    cases.push(case(
        "finite-expression-opaque-ast-same-law",
        "probability_finite_expression",
        json!({"ast_json":ast_json}),
        result(ast_result),
    ));

    // The checked i128 arithmetic failure is explicit failure mass, not a
    // wrapper error and not a renormalized successful law.
    let overflow_expression = fdn::parse(CHECKED_OVERFLOW_SOURCE)?;
    let overflow_pmf = finite_expression(
        &overflow_expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        limits,
        control(),
    )?;
    let overflow_result = finite_expression_pmf(&overflow_pmf);
    assert_eq!(
        overflow_result,
        json!({
            "probability_version":PROBABILITY_VERSION,
            "rows":[],
            "failure_mass":fraction_strings("1", "1")
        })
    );
    cases.push(case(
        "finite-expression-checked-numerical-failure",
        "probability_finite_expression",
        json!({"source":CHECKED_OVERFLOW_SOURCE}),
        result(overflow_result),
    ));

    // All three infinite analytical query variants share exact range/value
    // spelling and deliberately carry no PMF usage diagnostics.
    let exploding_d2 = ExplodingStandardDie::new(2)?;
    let point = exploding_d2.probability_of(257, limits, control())?;
    assert_eq!(
        fraction(&point)["denominator"],
        EXPLODING_D2_POINT_DENOMINATOR
    );
    cases.push(case(
        "exploding-d2-point-257-over-u128-fraction",
        "probability_exploding_die",
        json!({"sides":"2", "query":"probability_of", "outcome":"257"}),
        result(exploding_result(&exploding_d2, point)),
    ));

    let exploding_d6 = ExplodingStandardDie::new(6)?;
    let cumulative = exploding_d6.cumulative_probability(6, limits, control())?;
    assert_eq!(fraction(&cumulative), fraction_strings("5", "6"));
    cases.push(case(
        "exploding-d6-cumulative-at-6",
        "probability_exploding_die",
        json!({"sides":"6", "query":"cumulative_probability", "outcome":"6"}),
        result(exploding_result(&exploding_d6, cumulative)),
    ));
    let expectation = exploding_d6.expectation(limits, control())?;
    assert_eq!(fraction(&expectation), fraction_strings("21", "5"));
    cases.push(case(
        "exploding-d6-expectation",
        "probability_exploding_die",
        json!({"sides":"6", "query":"expectation"}),
        result(exploding_result(&exploding_d6, expectation)),
    ));

    // A one-die native profile exposes one face twice by requesting the same
    // output ID twice. Duplicate physical face slots retain their 2:1 mass.
    let mut profile_builder = ProfileBuilder::new("probability.parity", "repeated-output", 1)?;
    let sample = profile_builder.add_sample("faces", fdn::parse("1d[1,1,3]")?)?;
    profile_builder.add_output("first_face", ValueRef::SampleIndex { sample, index: 0 })?;
    let profile = profile_builder.build()?;
    let profile_json = serde_json::to_string(&profile)?;
    let output_id = profile.output_id(0).expect("first output exists");
    let profile_pmf = finite_profile(
        &profile,
        &[],
        &[output_id, output_id],
        PreflightLimits::default(),
        limits,
        control(),
    )?;
    let profile_result = profile_pmf_result(&profile_pmf);
    assert_eq!(
        profile_result["rows"],
        json!([
            {"outcome":[{"integer":"1"}, {"integer":"1"}], "mass":fraction_strings("2", "3")},
            {"outcome":[{"integer":"3"}, {"integer":"3"}], "mass":fraction_strings("1", "3")}
        ])
    );
    cases.push(case(
        "finite-profile-repeated-output-id",
        "probability_finite_profile",
        json!({"profile_json":profile_json, "inputs":[], "output_ids":[0, 0]}),
        result(profile_result),
    ));

    // Independent frozen ordered-tuple counts from the standalone 4Faam6
    // reference fixture validate every natural/final joint axis and marginals.
    let configuration_text = r#"{"target_difficulty":"14","modifiers":[],"advantage_sources":["2"],"independent_shifts":[],"natural_criticals_enabled":true,"combined_shift_limit":null}"#;
    let configuration: FourFaam6Configuration = serde_json::from_str(configuration_text)?;
    let standard_profile = standard_profile()?;
    let default_percentages = OutcomePercentages::default();
    let default_statistics = fourfaam6_statistics(
        &standard_profile,
        configuration.as_options(),
        &default_percentages,
        limits,
        control(),
    )?;
    assert_double_advantage_reference(&default_statistics);
    assert_eq!(
        lattice_numerator(default_statistics.expected_direct_percentage(), 1_296),
        "143475"
    );
    assert_eq!(
        lattice_numerator(default_statistics.expected_saving_throw_percentage(), 1_296),
        "73785"
    );
    let default_result = fourfaam6_result(&default_statistics);
    cases.push(case(
        "fourfaam6-double-advantage-default-tables",
        "probability_fourfaam6_statistics",
        json!({"configuration":serde_json::from_str::<Value>(configuration_text)?}),
        result(default_result),
    ));

    // Signed, independent direct/save tables are each applied by final roller
    // tier. These are the negatives of the distinct frozen custom tables from
    // tests/fourfaam6_reference.rs, making both exact expectations negative.
    let percentages_value = json!({
        "direct":CUSTOM_DIRECT_TABLE,
        "saving_throw":CUSTOM_SAVE_TABLE
    });
    let percentages_text = serde_json::to_string(&percentages_value)?;
    let custom_percentages: OutcomePercentages = serde_json::from_str(&percentages_text)?;
    let custom_statistics = fourfaam6_statistics(
        &standard_profile,
        configuration.as_options(),
        &custom_percentages,
        limits,
        control(),
    )?;
    assert_double_advantage_reference(&custom_statistics);
    assert_eq!(
        lattice_numerator(custom_statistics.expected_direct_percentage(), 1_296),
        "-25247"
    );
    assert_eq!(
        lattice_numerator(custom_statistics.expected_saving_throw_percentage(), 1_296),
        "-49323"
    );
    assert_ne!(
        custom_statistics.expected_direct_percentage(),
        custom_statistics.expected_saving_throw_percentage()
    );
    let custom_result = fourfaam6_result(&custom_statistics);
    cases.push(case(
        "fourfaam6-double-advantage-independent-signed-tables",
        "probability_fourfaam6_statistics",
        json!({
            "configuration":serde_json::from_str::<Value>(configuration_text)?,
            "percentages":percentages_value
        }),
        result(custom_result),
    ));

    // Match the native structured resource error before publishing its stable
    // ABI code; the fixture does not infer a transport error from a message.
    let constrained_limits = ProbabilityLimits {
        max_distribution_entries: Some(1),
        ..limits
    };
    let budget_error = standard_dice(1, 2, constrained_limits, ProbabilityControl::default())
        .expect_err("one result entry cannot hold a two-sided die law");
    assert!(matches!(
        budget_error,
        ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::DistributionEntries,
            limit: 1,
            attempted: 2,
        }
    ));
    cases.push(case(
        "standard-dice-native-distribution-budget",
        "probability_standard_dice",
        json!({
            "count":"1",
            "sides":"2",
            "limits":{"max_distribution_entries":"1"}
        }),
        json!({"error_code":"resource_limit_exceeded"}),
    ));

    let manifest = json!({"fixture_version":1, "cases":cases});
    println!("{}", serde_json::to_string(&manifest)?);
    Ok(())
}

fn case(id: &str, op: &str, args: Value, expected: Value) -> Value {
    json!({"id":id, "op":op, "args":args, "expected":expected})
}

fn result(result: Value) -> Value {
    json!({"result":result})
}

fn fraction_strings(numerator: &str, denominator: &str) -> Value {
    json!({"numerator":numerator, "denominator":denominator})
}

fn fraction(value: &ExactProbability) -> Value {
    fraction_strings(
        &value.numer().to_str_radix(10),
        &value.denom().to_str_radix(10),
    )
}

fn standard_pmf(pmf: &FinitePmf<u128>) -> Value {
    json!({
        "probability_version":PROBABILITY_VERSION,
        "rows":pmf.rows().map(|(outcome, mass)| json!({
            "outcome":outcome.to_string(),
            "mass":fraction(mass)
        })).collect::<Vec<_>>(),
        "failure_mass":fraction(pmf.failure_mass())
    })
}

fn signed_pmf(pmf: &FinitePmf<i128>) -> Value {
    json!({
        "probability_version":PROBABILITY_VERSION,
        "rows":pmf.rows().map(|(outcome, mass)| json!({
            "outcome":outcome.to_string(),
            "mass":fraction(mass)
        })).collect::<Vec<_>>(),
        "failure_mass":fraction(pmf.failure_mass())
    })
}

fn positions_pmf_result(pmf: &FinitePmf<usize>) -> Value {
    json!({
        "probability_version":PROBABILITY_VERSION,
        "rows":pmf.rows().map(|(outcome, mass)| json!({
            "outcome":outcome.to_string(),
            "mass":fraction(mass)
        })).collect::<Vec<_>>(),
        "failure_mass":fraction(pmf.failure_mass())
    })
}

fn finite_expression_pmf(pmf: &FinitePmf<fourfaam_dice_engine::exact::ExactRational>) -> Value {
    json!({
        "probability_version":PROBABILITY_VERSION,
        "rows":pmf.rows().map(|(outcome, mass)| json!({
            "outcome":{
                "numerator":outcome.numerator().to_string(),
                "denominator":outcome.denominator().to_string()
            },
            "mass":fraction(mass)
        })).collect::<Vec<_>>(),
        "failure_mass":fraction(pmf.failure_mass())
    })
}

fn profile_pmf_result(pmf: &FinitePmf<fourfaam_dice_engine::probability::ProfileOutcome>) -> Value {
    json!({
        "probability_version":PROBABILITY_VERSION,
        "rows":pmf.rows().map(|(outcome, mass)| json!({
            "outcome":outcome.values().iter().map(profile_scalar).collect::<Vec<_>>(),
            "mass":fraction(mass)
        })).collect::<Vec<_>>(),
        "failure_mass":fraction(pmf.failure_mass())
    })
}

fn profile_scalar(value: &ProfileScalar) -> Value {
    match value {
        ProfileScalar::Integer(value) => json!({"integer":value.to_string()}),
        ProfileScalar::Boolean(value) => json!({"boolean":value}),
        ProfileScalar::OptionalInteger(value) => {
            json!({"optional_integer":value.map(|value| value.to_string())})
        }
    }
}

fn exploding_result(die: &ExplodingStandardDie, value: ExactProbability) -> Value {
    let (minimum, maximum) = die.range();
    json!({
        "probability_version":PROBABILITY_VERSION,
        "range":{"minimum":minimum.to_string(), "maximum":maximum.map(|v| v.to_string())},
        "value":fraction(&value)
    })
}

fn fourfaam6_result(statistics: &fourfaam_dice_engine::probability::FourFaam6Statistics) -> Value {
    const EVENTS: [NaturalCriticalEvent; 3] = [
        NaturalCriticalEvent::None,
        NaturalCriticalEvent::Failure,
        NaturalCriticalEvent::Success,
    ];
    const TIERS: [RollerTier; 8] = [
        RollerTier::CriticalFailure,
        RollerTier::NegativeFailure,
        RollerTier::NeutralFailure,
        RollerTier::PositiveFailure,
        RollerTier::NegativeSuccess,
        RollerTier::NeutralSuccess,
        RollerTier::PositiveSuccess,
        RollerTier::CriticalSuccess,
    ];
    json!({
        "probability_version":PROBABILITY_VERSION,
        "joint":EVENTS.map(|event| TIERS.map(|tier| fraction(statistics.joint_mass(event, tier)))),
        "natural":EVENTS.map(|event| fraction(statistics.natural_mass(event))),
        "initial":TIERS.map(|tier| fraction(statistics.initial_tier_mass(tier))),
        "final":TIERS.map(|tier| fraction(statistics.final_tier_mass(tier))),
        "failure_mass":fraction(statistics.failure_mass()),
        "expected_direct_percentage":fraction(statistics.expected_direct_percentage()),
        "expected_saving_throw_percentage":fraction(statistics.expected_saving_throw_percentage())
    })
}

fn assert_double_advantage_reference(
    statistics: &fourfaam_dice_engine::probability::FourFaam6Statistics,
) {
    const EVENTS: [NaturalCriticalEvent; 3] = [
        NaturalCriticalEvent::None,
        NaturalCriticalEvent::Failure,
        NaturalCriticalEvent::Success,
    ];
    const TIERS: [RollerTier; 8] = [
        RollerTier::CriticalFailure,
        RollerTier::NegativeFailure,
        RollerTier::NeutralFailure,
        RollerTier::PositiveFailure,
        RollerTier::NegativeSuccess,
        RollerTier::NeutralSuccess,
        RollerTier::PositiveSuccess,
        RollerTier::CriticalSuccess,
    ];

    for (event_index, event) in EVENTS.into_iter().enumerate() {
        for (tier_index, tier) in TIERS.into_iter().enumerate() {
            assert_eq!(
                lattice_numerator(statistics.joint_mass(event, tier), 1_296),
                DOUBLE_ADVANTAGE_JOINT_COUNTS[event_index][tier_index].to_string(),
                "frozen natural/final cell ({event_index}, {tier_index})"
            );
        }
    }
    for (tier_index, tier) in TIERS.into_iter().enumerate() {
        assert_eq!(
            lattice_numerator(statistics.final_tier_mass(tier), 1_296),
            DOUBLE_ADVANTAGE_FINAL_COUNTS[tier_index].to_string(),
            "frozen final-tier marginal {tier_index}"
        );
    }
    assert_eq!(
        [
            NaturalCriticalEvent::None,
            NaturalCriticalEvent::Failure,
            NaturalCriticalEvent::Success,
        ]
        .map(|event| lattice_numerator(statistics.natural_mass(event), 1_296)),
        ["1170", "63", "63"].map(str::to_owned)
    );
    assert_eq!(
        fraction(statistics.failure_mass()),
        fraction_strings("0", "1")
    );
    assert_eq!(
        DOUBLE_ADVANTAGE_FINAL_COUNTS.iter().sum::<u32>(),
        1_296,
        "independent frozen final-tier counts total all 4d6 histories"
    );
}

fn lattice_numerator(value: &ExactProbability, denominator: u32) -> String {
    let scaled = value.numer() * fourfaam_dice_engine::probability::BigInt::from(denominator);
    let remainder = &scaled % value.denom();
    assert_eq!(
        remainder,
        fourfaam_dice_engine::probability::BigInt::from(0)
    );
    (&scaled / value.denom()).to_str_radix(10)
}
