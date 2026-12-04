#![cfg(all(feature = "probability", feature = "expressions"))]

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use fourfaam_dice_engine::fdn::parse;
use fourfaam_dice_engine::fdn::profile::{
    InputType, InputValue, IntegerComparison, OutputId, PreflightLimits, Profile, ProfileBuilder,
    ProfileError, PureOperation, ValueRef,
};
use fourfaam_dice_engine::probability::{
    ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError, ProbabilityLimits,
    ProbabilityResource, ProfileOutcome, ProfileScalar, finite_profile,
};

fn q(numerator: u64, denominator: u64) -> ExactProbability {
    ExactProbability::new(numerator.into(), denominator.into())
}

type ScalarTuple = Vec<ProfileScalar>;
type ScalarRows = BTreeMap<ScalarTuple, ExactProbability>;

fn raw_rows(pmf: &FinitePmf<ProfileOutcome>) -> ScalarRows {
    pmf.rows()
        .map(|(outcome, mass)| (outcome.values().to_vec(), mass.clone()))
        .collect()
}

fn expected_rows<const N: usize>(rows: [(ScalarTuple, u64); N], denominator: u64) -> ScalarRows {
    rows.into_iter()
        .map(|(values, count)| (values, q(count, denominator)))
        .collect()
}

fn analyze(
    profile: &Profile,
    inputs: &[InputValue<'_>],
    outputs: &[OutputId],
) -> Result<FinitePmf<ProfileOutcome>, ProbabilityError> {
    finite_profile(
        profile,
        inputs,
        outputs,
        PreflightLimits::default(),
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
}

#[test]
fn ordered_physical_slots_preserve_multiplicity_positions_and_projection_order() {
    let mut builder = ProfileBuilder::new("probability.tests", "ordered-projection", 1).unwrap();
    let first = builder
        .add_sample("first", parse("2d[1,1,3]").unwrap())
        .unwrap();
    let second = builder
        .add_sample("second", parse("1d[2,2,5]").unwrap())
        .unwrap();
    let first_value = ValueRef::SampleIndex {
        sample: first,
        index: 0,
    };
    let second_value = ValueRef::SampleIndex {
        sample: first,
        index: 1,
    };
    let difference = builder
        .add_derived(
            "first_minus_second",
            PureOperation::Subtract {
                left: first_value,
                right: second_value,
            },
        )
        .unwrap();
    let ordered = builder
        .add_derived(
            "first_at_least_second",
            PureOperation::Compare {
                left: first_value,
                comparison: IntegerComparison::GreaterOrEqual,
                right: ValueRef::SampleIndex {
                    sample: second,
                    index: 0,
                },
            },
        )
        .unwrap();
    let repeated = builder
        .add_derived(
            "repeated_face",
            PureOperation::UniqueFrequency {
                values: ValueRef::SampleList(first),
                minimum: 2,
            },
        )
        .unwrap();
    let second_output = builder
        .add_output(
            "second_face",
            ValueRef::SampleIndex {
                sample: second,
                index: 0,
            },
        )
        .unwrap();
    let difference_output = builder
        .add_output("difference", ValueRef::Derived(difference))
        .unwrap();
    let ordered_output = builder
        .add_output("ordered", ValueRef::Derived(ordered))
        .unwrap();
    let repeated_output = builder
        .add_output("repeated", ValueRef::Derived(repeated))
        .unwrap();
    let profile = builder.build().unwrap();
    let selected = [
        second_output,
        difference_output,
        ordered_output,
        repeated_output,
        difference_output,
    ];

    let pmf = analyze(&profile, &[], &selected).unwrap();
    // The physical slot tables are [1, 1, 3] x [1, 1, 3] x [2, 2, 5],
    // so the 27 ordered histories are not equiprobable by distinct face value.
    let expected = expected_rows(
        [
            (
                vec![
                    ProfileScalar::Integer(2),
                    ProfileScalar::Integer(-2),
                    ProfileScalar::Boolean(false),
                    ProfileScalar::OptionalInteger(None),
                    ProfileScalar::Integer(-2),
                ],
                4,
            ),
            (
                vec![
                    ProfileScalar::Integer(2),
                    ProfileScalar::Integer(0),
                    ProfileScalar::Boolean(false),
                    ProfileScalar::OptionalInteger(Some(1)),
                    ProfileScalar::Integer(0),
                ],
                8,
            ),
            (
                vec![
                    ProfileScalar::Integer(2),
                    ProfileScalar::Integer(0),
                    ProfileScalar::Boolean(true),
                    ProfileScalar::OptionalInteger(Some(3)),
                    ProfileScalar::Integer(0),
                ],
                2,
            ),
            (
                vec![
                    ProfileScalar::Integer(2),
                    ProfileScalar::Integer(2),
                    ProfileScalar::Boolean(true),
                    ProfileScalar::OptionalInteger(None),
                    ProfileScalar::Integer(2),
                ],
                4,
            ),
            (
                vec![
                    ProfileScalar::Integer(5),
                    ProfileScalar::Integer(-2),
                    ProfileScalar::Boolean(false),
                    ProfileScalar::OptionalInteger(None),
                    ProfileScalar::Integer(-2),
                ],
                2,
            ),
            (
                vec![
                    ProfileScalar::Integer(5),
                    ProfileScalar::Integer(0),
                    ProfileScalar::Boolean(false),
                    ProfileScalar::OptionalInteger(Some(3)),
                    ProfileScalar::Integer(0),
                ],
                1,
            ),
            (
                vec![
                    ProfileScalar::Integer(5),
                    ProfileScalar::Integer(0),
                    ProfileScalar::Boolean(false),
                    ProfileScalar::OptionalInteger(Some(1)),
                    ProfileScalar::Integer(0),
                ],
                4,
            ),
            (
                vec![
                    ProfileScalar::Integer(5),
                    ProfileScalar::Integer(2),
                    ProfileScalar::Boolean(false),
                    ProfileScalar::OptionalInteger(None),
                    ProfileScalar::Integer(2),
                ],
                2,
            ),
        ],
        27,
    );
    assert_eq!(raw_rows(&pmf), expected);
    assert_eq!(pmf.failure_mass(), &q(0, 1));
}

#[test]
fn no_sample_declarations_form_the_single_empty_product_history() {
    let mut builder = ProfileBuilder::new("probability.tests", "empty-product", 1).unwrap();
    let value = builder.add_input("value", InputType::Integer).unwrap();
    let output = builder.add_output("value", ValueRef::Input(value)).unwrap();
    let profile = builder.build().unwrap();
    let inputs = [InputValue::Integer(7)];

    let pmf = analyze(&profile, &inputs, &[output]).unwrap();
    assert_eq!(
        raw_rows(&pmf),
        expected_rows([(vec![ProfileScalar::Integer(7)], 1)], 1,)
    );
    assert_eq!(pmf.failure_mass(), &q(0, 1));
}

#[test]
fn ordered_sum_prefix_overflow_is_failure_mass_even_when_its_output_is_unselected() {
    let mut builder = ProfileBuilder::new("probability.tests", "prefix-overflow", 1).unwrap();
    let sample = builder
        .add_sample(
            "ordered",
            parse(&format!("3d[{},1,-1]", i128::MAX)).unwrap(),
        )
        .unwrap();
    let fixed = builder.add_input("fixed", InputType::Integer).unwrap();
    let sum = builder
        .add_derived(
            "checked_sum",
            PureOperation::Sum {
                values: ValueRef::SampleList(sample),
            },
        )
        .unwrap();
    builder
        .add_output("checked_sum", ValueRef::Derived(sum))
        .unwrap();
    let fixed_output = builder.add_output("fixed", ValueRef::Input(fixed)).unwrap();
    let profile = builder.build().unwrap();
    let inputs = [InputValue::Integer(7)];

    let pmf = analyze(&profile, &inputs, &[fixed_output]).unwrap();
    // Of the 27 ordered histories, 12 checked prefixes overflow. In
    // particular, MAX,+1,-1 and +1,MAX,-1 fail before their mathematical
    // final sum can recover to MAX.
    assert_eq!(
        raw_rows(&pmf),
        expected_rows([(vec![ProfileScalar::Integer(7)], 15)], 27)
    );
    assert_eq!(pmf.failure_mass(), &q(12, 27));
}

#[test]
fn sample_dependent_lazy_overflow_is_failure_mass_but_input_only_overflow_is_profile_error() {
    let mut builder = ProfileBuilder::new("probability.tests", "sample-branch", 1).unwrap();
    let sample = builder
        .add_sample("face", parse("1d[1,2]").unwrap())
        .unwrap();
    let target = builder.add_input("target", InputType::Integer).unwrap();
    let largest = builder.add_input("largest", InputType::Integer).unwrap();
    let one = builder.add_input("one", InputType::Integer).unwrap();
    let zero = builder.add_input("zero", InputType::Integer).unwrap();
    let condition = builder
        .add_derived(
            "condition",
            PureOperation::Compare {
                left: ValueRef::SampleIndex { sample, index: 0 },
                comparison: IntegerComparison::Equal,
                right: ValueRef::Input(target),
            },
        )
        .unwrap();
    let overflow = builder
        .add_derived(
            "overflow",
            PureOperation::Add {
                left: ValueRef::Input(largest),
                right: ValueRef::Input(one),
            },
        )
        .unwrap();
    let result = builder
        .add_derived(
            "result",
            PureOperation::Decision {
                cases: vec![fourfaam_dice_engine::fdn::profile::DecisionCase {
                    condition: ValueRef::Derived(condition),
                    result: ValueRef::Derived(overflow),
                }],
                fallback: ValueRef::Input(zero),
            },
        )
        .unwrap();
    let output = builder
        .add_output("result", ValueRef::Derived(result))
        .unwrap();
    let profile = builder.build().unwrap();
    let inputs = [
        InputValue::Integer(1),
        InputValue::Integer(i128::MAX),
        InputValue::Integer(1),
        InputValue::Integer(0),
    ];
    let pmf = analyze(&profile, &inputs, &[output]).unwrap();
    assert_eq!(
        raw_rows(&pmf),
        expected_rows([(vec![ProfileScalar::Integer(0)], 1)], 2)
    );
    assert_eq!(pmf.failure_mass(), &q(1, 2));

    let mut static_builder =
        ProfileBuilder::new("probability.tests", "preflight-overflow", 1).unwrap();
    let left = static_builder
        .add_input("left", InputType::Integer)
        .unwrap();
    let right = static_builder
        .add_input("right", InputType::Integer)
        .unwrap();
    let sum = static_builder
        .add_derived(
            "sum",
            PureOperation::Add {
                left: ValueRef::Input(left),
                right: ValueRef::Input(right),
            },
        )
        .unwrap();
    let static_output = static_builder
        .add_output("sum", ValueRef::Derived(sum))
        .unwrap();
    let static_profile = static_builder.build().unwrap();
    let overflowing_inputs = [InputValue::Integer(i128::MAX), InputValue::Integer(1)];
    assert!(matches!(
        analyze(&static_profile, &overflowing_inputs, &[static_output]),
        Err(ProbabilityError::Profile(
            ProfileError::ArithmeticOverflow {
                operation: "signed addition"
            }
        ))
    ));
}

#[test]
fn unsupported_and_malformed_output_selections_are_structured_errors() {
    let mut list_builder = ProfileBuilder::new("probability.tests", "list-output", 1).unwrap();
    let sample = list_builder
        .add_sample("faces", parse("1d6").unwrap())
        .unwrap();
    let list_output = list_builder
        .add_output("faces", ValueRef::SampleList(sample))
        .unwrap();
    let list_profile = list_builder.build().unwrap();
    assert!(matches!(
        analyze(&list_profile, &[], &[]),
        Err(ProbabilityError::InvalidInput { .. })
    ));
    assert!(matches!(
        analyze(&list_profile, &[], &[list_output]),
        Err(ProbabilityError::Unsupported { .. })
    ));

    let mut range_builder = ProfileBuilder::new("probability.tests", "range-output", 1).unwrap();
    let range = range_builder
        .add_input(
            "range",
            InputType::OptionalIntegerRange {
                must_contain_zero: true,
            },
        )
        .unwrap();
    let range_output = range_builder
        .add_output("range", ValueRef::Input(range))
        .unwrap();
    let range_profile = range_builder.build().unwrap();
    let range_inputs = [InputValue::OptionalIntegerRange(None)];
    assert!(matches!(
        analyze(&range_profile, &range_inputs, &[range_output]),
        Err(ProbabilityError::Unsupported { .. })
    ));

    let mut many_builder = ProfileBuilder::new("probability.tests", "many-outputs", 1).unwrap();
    let value = many_builder.add_input("value", InputType::Integer).unwrap();
    let mut many_outputs = Vec::new();
    for index in 0..9 {
        many_outputs.push(
            many_builder
                .add_output(format!("value_{index}"), ValueRef::Input(value))
                .unwrap(),
        );
    }
    let many_profile = many_builder.build().unwrap();
    let values = [InputValue::Integer(4)];
    assert!(matches!(
        analyze(&many_profile, &values, &many_outputs),
        Err(ProbabilityError::Unsupported { .. })
    ));
    // OutputId is positional: slot eight is valid in `many_profile` but not
    // in the one-output list profile above.
    assert!(matches!(
        analyze(&list_profile, &[], &[many_outputs[8]]),
        Err(ProbabilityError::InvalidInput { .. })
    ));
}

#[test]
fn intermediate_and_distinct_result_caps_and_cancellation_remain_structured() {
    let mut duplicate_builder =
        ProfileBuilder::new("probability.tests", "duplicate-slots", 1).unwrap();
    let duplicate_sample = duplicate_builder
        .add_sample("faces", parse("1d[4,4]").unwrap())
        .unwrap();
    let duplicate_output = duplicate_builder
        .add_output(
            "face",
            ValueRef::SampleIndex {
                sample: duplicate_sample,
                index: 0,
            },
        )
        .unwrap();
    let duplicate_profile = duplicate_builder.build().unwrap();

    let distinct_cap = ProbabilityLimits {
        max_distribution_entries: Some(1),
        ..ProbabilityLimits::default()
    };
    let collapsed = finite_profile(
        &duplicate_profile,
        &[],
        &[duplicate_output],
        PreflightLimits::default(),
        distinct_cap,
        ProbabilityControl::new(),
    )
    .unwrap();
    assert_eq!(
        raw_rows(&collapsed),
        expected_rows([(vec![ProfileScalar::Integer(4)], 1)], 1)
    );

    let intermediate_cap = ProbabilityLimits {
        max_intermediate_states: Some(0),
        ..ProbabilityLimits::default()
    };
    assert!(matches!(
        finite_profile(
            &duplicate_profile,
            &[],
            &[duplicate_output],
            PreflightLimits::default(),
            intermediate_cap,
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntermediateStates,
            limit: 0,
            attempted: 1..,
        })
    ));

    let mut distinct_builder =
        ProfileBuilder::new("probability.tests", "distinct-results", 1).unwrap();
    let distinct_sample = distinct_builder
        .add_sample("faces", parse("1d[1,2]").unwrap())
        .unwrap();
    let distinct_output = distinct_builder
        .add_output(
            "face",
            ValueRef::SampleIndex {
                sample: distinct_sample,
                index: 0,
            },
        )
        .unwrap();
    let distinct_profile = distinct_builder.build().unwrap();
    assert!(matches!(
        finite_profile(
            &distinct_profile,
            &[],
            &[distinct_output],
            PreflightLimits::default(),
            distinct_cap,
            ProbabilityControl::new(),
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::DistributionEntries,
            limit: 1,
            attempted: 2..,
        })
    ));

    let mut cancel_builder =
        ProfileBuilder::new("probability.tests", "cancelled-query", 1).unwrap();
    let cancel_sample = cancel_builder
        .add_sample("faces", parse("3d6").unwrap())
        .unwrap();
    let cancel_sum = cancel_builder
        .add_derived(
            "total",
            PureOperation::Sum {
                values: ValueRef::SampleList(cancel_sample),
            },
        )
        .unwrap();
    let cancel_output = cancel_builder
        .add_output("total", ValueRef::Derived(cancel_sum))
        .unwrap();
    let cancel_profile = cancel_builder.build().unwrap();
    let mut progress_calls = 0_u64;
    let mut progress = |_| {
        progress_calls += 1;
        ControlFlow::Break(())
    };
    let cancelled = finite_profile(
        &cancel_profile,
        &[],
        &[cancel_output],
        PreflightLimits::default(),
        ProbabilityLimits::default(),
        ProbabilityControl::new().with_progress(&mut progress),
    );
    assert!(matches!(cancelled, Err(ProbabilityError::Cancelled)));
    assert!(progress_calls > 0);
}
