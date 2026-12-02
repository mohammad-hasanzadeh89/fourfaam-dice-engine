#![cfg(feature = "expressions")]

use fourfaam_dice_engine::fdn::profile::{
    DecisionCase, InputType, InputValue, IntegerComparison, IntegerRange, PreflightLimits,
    ProfileBuilder, ProfileError, ProfileLimits, ProfileValue, PureOperation, SampleBinding,
    SampleBindingProblem, ValueRef, ValueType,
};
use fourfaam_dice_engine::fdn::{parse, profile};

fn sample_profile() -> (
    profile::Profile,
    profile::SampleId,
    profile::SampleId,
    profile::DerivedId,
) {
    let mut builder = ProfileBuilder::new("example.rules", "sample-check", 1).unwrap();
    let first = builder
        .add_sample("first", parse("2d[1,4,9]").unwrap())
        .unwrap();
    let second = builder.add_sample("second", parse("2dF").unwrap()).unwrap();
    let total = builder
        .add_derived(
            "total",
            PureOperation::Sum {
                values: ValueRef::SampleList(first),
            },
        )
        .unwrap();
    let repeated = builder
        .add_derived(
            "again",
            PureOperation::Add {
                left: ValueRef::Derived(total),
                right: ValueRef::SampleIndex {
                    sample: first,
                    index: 0,
                },
            },
        )
        .unwrap();
    builder
        .add_output("first_raw", ValueRef::SampleList(first))
        .unwrap();
    builder
        .add_output("second_raw", ValueRef::SampleList(second))
        .unwrap();
    builder
        .add_output("total", ValueRef::Derived(total))
        .unwrap();
    builder
        .add_output("repeated", ValueRef::Derived(repeated))
        .unwrap();
    (builder.build().unwrap(), first, second, total)
}

#[test]
fn ordered_samples_are_external_borrowed_bindings_and_references_reuse_values() {
    let (profile, first, second, total) = sample_profile();
    assert_eq!(profile.identity().namespace(), "example.rules");
    assert_eq!(profile.identity().identifier(), "sample-check");
    assert_eq!(profile.identity().version().get(), 1);
    assert_eq!(profile.sample_value_count(), 4);
    assert_eq!(profile.samples()[0].name(), "first");
    assert_eq!(profile.samples()[0].expected_value_count(), 2);
    assert_eq!(profile.samples()[0].expected_type(), ValueType::IntegerList);
    assert_eq!(profile.samples()[1].name(), "second");
    assert_eq!(profile.samples()[1].expected_value_count(), 2);

    let inputs = [];
    let raw_first = [9, 4];
    let raw_second = [-1, 1];
    let bindings = [
        SampleBinding::new(&raw_first),
        SampleBinding::new(&raw_second),
    ];
    let preflight = profile
        .preflight(&inputs, PreflightLimits::default())
        .unwrap();
    assert_eq!(preflight.sample_value_count(), 4);
    assert_eq!(preflight.minimum_work_units(), 8);
    let result = preflight.evaluate(&bindings).unwrap();
    assert_eq!(result.outputs()[0], ProfileValue::IntegerList(&raw_first));
    assert_eq!(result.outputs()[1], ProfileValue::IntegerList(&raw_second));
    assert_eq!(result.outputs()[2], ProfileValue::Integer(13));
    assert_eq!(result.outputs()[3], ProfileValue::Integer(22));
    assert_eq!(result.derived_value(total), Some(ProfileValue::Integer(13)));
    assert_eq!(first.index(), 0);
    assert_eq!(second.index(), 1);
}

#[test]
fn generic_profile_uses_lists_checked_arithmetic_ranges_decisions_and_priorities() {
    let mut builder = ProfileBuilder::new("generic", "operators", 3).unwrap();
    let modifiers = builder
        .add_input("modifiers", InputType::IntegerList { max_len: 6 })
        .unwrap();
    let td = builder.add_input("td", InputType::Integer).unwrap();
    let cap = builder
        .add_input(
            "cap",
            InputType::OptionalIntegerRange {
                must_contain_zero: true,
            },
        )
        .unwrap();
    let flag = builder.add_input("flag", InputType::Boolean).unwrap();
    let pool = builder
        .add_sample("ordered", parse("4d[3,1,5,5]").unwrap())
        .unwrap();

    let sum = builder
        .add_derived(
            "modifier_sum",
            PureOperation::Sum {
                values: ValueRef::Input(modifiers),
            },
        )
        .unwrap();
    let total = builder
        .add_derived(
            "modified_total",
            PureOperation::Add {
                left: ValueRef::Derived(sum),
                right: ValueRef::Input(td),
            },
        )
        .unwrap();
    let difference = builder
        .add_derived(
            "difference",
            PureOperation::Subtract {
                left: ValueRef::Derived(total),
                right: ValueRef::SampleIndex {
                    sample: pool,
                    index: 0,
                },
            },
        )
        .unwrap();
    let product = builder
        .add_derived(
            "product",
            PureOperation::Multiply {
                left: ValueRef::Derived(difference),
                right: ValueRef::SampleIndex {
                    sample: pool,
                    index: 1,
                },
            },
        )
        .unwrap();
    let sign = builder
        .add_derived(
            "sign",
            PureOperation::Sign {
                value: ValueRef::Derived(product),
            },
        )
        .unwrap();
    let absolute = builder
        .add_derived(
            "absolute",
            PureOperation::Absolute {
                value: ValueRef::Derived(product),
            },
        )
        .unwrap();
    let clamped = builder
        .add_derived(
            "clamped",
            PureOperation::ClampOptionalRange {
                value: ValueRef::Derived(absolute),
                range: ValueRef::Input(cap),
            },
        )
        .unwrap();
    let meets = builder
        .add_derived(
            "meets_td",
            PureOperation::Compare {
                left: ValueRef::Derived(total),
                comparison: IntegerComparison::GreaterOrEqual,
                right: ValueRef::Input(td),
            },
        )
        .unwrap();
    let in_range = builder
        .add_derived(
            "inclusive",
            PureOperation::InInclusiveRange {
                value: ValueRef::Derived(total),
                lower: ValueRef::Input(td),
                upper: ValueRef::Derived(clamped),
            },
        )
        .unwrap();
    let combined = builder
        .add_derived(
            "boolean",
            PureOperation::BooleanAnd {
                left: ValueRef::Derived(meets),
                right: ValueRef::Derived(in_range),
            },
        )
        .unwrap();
    let not_flag = builder
        .add_derived(
            "not_flag",
            PureOperation::BooleanNot {
                value: ValueRef::Input(flag),
            },
        )
        .unwrap();
    let either = builder
        .add_derived(
            "either",
            PureOperation::BooleanOr {
                left: ValueRef::Derived(combined),
                right: ValueRef::Derived(not_flag),
            },
        )
        .unwrap();
    let first_max = builder
        .add_derived(
            "priority_max",
            PureOperation::FirstMaximum {
                values: ValueRef::SampleList(pool),
                priority_indices: vec![1, 0, 3, 2],
            },
        )
        .unwrap();
    let matched = builder
        .add_derived(
            "matching",
            PureOperation::UniqueFrequency {
                values: ValueRef::SampleList(pool),
                minimum: 2,
            },
        )
        .unwrap();
    let matched_exists = builder
        .add_derived(
            "matching_exists",
            PureOperation::OptionalIntegerIsSome {
                value: ValueRef::Derived(matched),
            },
        )
        .unwrap();
    let extracted = builder
        .add_derived(
            "matching_value",
            PureOperation::OptionalIntegerExtract {
                value: ValueRef::Derived(matched),
            },
        )
        .unwrap();
    let fallback = builder
        .add_derived(
            "fallback",
            PureOperation::OptionalIntegerOr {
                value: ValueRef::Derived(matched),
                fallback: ValueRef::Derived(total),
            },
        )
        .unwrap();
    let decision = builder
        .add_derived(
            "ordered_decision",
            PureOperation::Decision {
                cases: vec![
                    DecisionCase {
                        condition: ValueRef::Derived(either),
                        result: ValueRef::Derived(extracted),
                    },
                    DecisionCase {
                        condition: ValueRef::Derived(matched_exists),
                        result: ValueRef::Derived(fallback),
                    },
                ],
                fallback: ValueRef::Derived(total),
            },
        )
        .unwrap();

    for (name, reference) in [
        ("sum", ValueRef::Derived(sum)),
        ("modified", ValueRef::Derived(total)),
        ("difference", ValueRef::Derived(difference)),
        ("product", ValueRef::Derived(product)),
        ("sign", ValueRef::Derived(sign)),
        ("clamped", ValueRef::Derived(clamped)),
        ("range", ValueRef::Derived(in_range)),
        ("priority", ValueRef::Derived(first_max)),
        ("matched", ValueRef::Derived(matched)),
        ("fallback", ValueRef::Derived(fallback)),
        ("decision", ValueRef::Derived(decision)),
    ] {
        builder.add_output(name, reference).unwrap();
    }
    let profile = builder.build().unwrap();
    let modifiers_value = [2, -1, 4];
    let inputs = [
        InputValue::IntegerList(&modifiers_value),
        InputValue::Integer(7),
        InputValue::OptionalIntegerRange(Some(IntegerRange::new(-2, 8).unwrap())),
        InputValue::Boolean(false),
    ];
    let raw = [3, 5, 1, 5];
    let bindings = [SampleBinding::new(&raw)];
    let result = profile.evaluate(&inputs, &bindings).unwrap();
    assert_eq!(result.outputs()[0], ProfileValue::Integer(5));
    assert_eq!(result.outputs()[1], ProfileValue::Integer(12));
    assert_eq!(result.outputs()[2], ProfileValue::Integer(9));
    assert_eq!(result.outputs()[3], ProfileValue::Integer(45));
    assert_eq!(result.outputs()[4], ProfileValue::Integer(1));
    assert_eq!(result.outputs()[5], ProfileValue::Integer(8));
    assert_eq!(result.outputs()[6], ProfileValue::Boolean(false));
    assert_eq!(result.outputs()[7], ProfileValue::OptionalInteger(Some(1)));
    assert_eq!(result.outputs()[8], ProfileValue::OptionalInteger(Some(5)));
    assert_eq!(result.outputs()[9], ProfileValue::Integer(5));
    assert_eq!(result.outputs()[10], ProfileValue::Integer(5));
}

#[test]
fn preflight_rejects_bad_types_limits_ranges_and_collective_shape_before_evaluation() {
    let limits = ProfileLimits::new(8, 2, 16, 8, 4, 4, 4, 20).unwrap();
    let mut builder = ProfileBuilder::with_limits("preflight", "limits", 1, limits).unwrap();
    let values = builder
        .add_input("values", InputType::IntegerList { max_len: 3 })
        .unwrap();
    let _range = builder
        .add_input(
            "shift_limit",
            InputType::OptionalIntegerRange {
                must_contain_zero: true,
            },
        )
        .unwrap();
    let sample_a = builder.add_sample("a", parse("2d6").unwrap()).unwrap();
    let sample_b = builder.add_sample("b", parse("2dF").unwrap()).unwrap();
    let sum = builder
        .add_derived(
            "sum",
            PureOperation::Sum {
                values: ValueRef::Input(values),
            },
        )
        .unwrap();
    builder.add_output("total", ValueRef::Derived(sum)).unwrap();
    let profile = builder.build().unwrap();
    assert_eq!(profile.samples()[0].expected_value_count(), 2);
    assert_eq!(profile.samples()[1].expected_value_count(), 2);
    assert_eq!(profile.sample_value_count(), 4);

    let list = [1, 2];
    let good = [
        InputValue::IntegerList(&list),
        InputValue::OptionalIntegerRange(Some(IntegerRange::new(-2, 3).unwrap())),
    ];
    let too_small_cap = PreflightLimits::new(3, 4, 20).unwrap();
    assert!(matches!(
        profile.preflight(&good, too_small_cap),
        Err(ProfileError::DefinitionLimit { .. })
    ));
    let wrong_type = [
        InputValue::Integer(9),
        InputValue::OptionalIntegerRange(None),
    ];
    assert!(matches!(
        profile.preflight(&wrong_type, PreflightLimits::default()),
        Err(ProfileError::InputType { .. })
    ));
    let too_long = [
        InputValue::IntegerList(&[1, 2, 3, 4]),
        InputValue::OptionalIntegerRange(None),
    ];
    assert!(matches!(
        profile.preflight(&too_long, PreflightLimits::default()),
        Err(ProfileError::InputListLimit { .. })
    ));
    let excludes_zero = [
        InputValue::IntegerList(&list),
        InputValue::OptionalIntegerRange(Some(IntegerRange::new(1, 3).unwrap())),
    ];
    assert!(matches!(
        profile.preflight(&excludes_zero, PreflightLimits::default()),
        Err(ProfileError::InvalidInputRange { input: 1 })
    ));
    let binding = [SampleBinding::new(&[1, 2])];
    let valid_preflight = profile
        .preflight(&good, PreflightLimits::default())
        .unwrap();
    assert_eq!(valid_preflight.input_list_value_count(), 2);
    assert!(matches!(
        valid_preflight.evaluate(&binding),
        Err(ProfileError::SampleBindingCount {
            expected: 2,
            actual: 1
        })
    ));
    assert_eq!(sample_a.index(), 0);
    assert_eq!(sample_b.index(), 1);
}

#[test]
fn preflight_proves_input_only_overflow_and_rejects_unavoidable_sum_work() {
    let mut builder = ProfileBuilder::new("preflight", "known-work", 1).unwrap();
    let values = builder
        .add_input("values", InputType::IntegerList { max_len: 3 })
        .unwrap();
    let sum = builder
        .add_derived(
            "sum",
            PureOperation::Sum {
                values: ValueRef::Input(values),
            },
        )
        .unwrap();
    builder.add_output("total", ValueRef::Derived(sum)).unwrap();
    let profile = builder.build().unwrap();

    let overflowing = [i128::MAX, 1];
    assert!(matches!(
        profile.preflight(
            &[InputValue::IntegerList(&overflowing)],
            PreflightLimits::default(),
        ),
        Err(ProfileError::ArithmeticOverflow {
            operation: "integer list sum"
        })
    ));

    let three_values = [1, 2, 3];
    let inputs = [InputValue::IntegerList(&three_values)];
    let small_work = PreflightLimits::new(65_536, 65_536, 2).unwrap();
    assert!(matches!(
        profile.preflight(&inputs, small_work),
        Err(ProfileError::WorkLimit {
            limit: 2,
            attempted: 3
        })
    ));
    let sufficient_work = PreflightLimits::new(65_536, 65_536, 4).unwrap();
    let preflight = profile.preflight(&inputs, sufficient_work).unwrap();
    assert_eq!(preflight.minimum_work_units(), 4);
}

#[test]
fn manual_bindings_check_each_pool_length_standard_fate_and_sparse_custom_membership() {
    let mut builder = ProfileBuilder::new("manual", "membership", 1).unwrap();
    let standard = builder
        .add_sample("standard", parse("2d6").unwrap())
        .unwrap();
    let fate = builder.add_sample("fate", parse("1dF").unwrap()).unwrap();
    let custom = builder
        .add_sample("sparse", parse("2d[1,4,9]").unwrap())
        .unwrap();
    builder
        .add_output("standard_raw", ValueRef::SampleList(standard))
        .unwrap();
    builder
        .add_output("fate_raw", ValueRef::SampleList(fate))
        .unwrap();
    builder
        .add_output("custom_raw", ValueRef::SampleList(custom))
        .unwrap();
    let profile = builder.build().unwrap();
    let inputs = [];
    let std = [1, 6];
    let fate_values = [-1];
    let sparse = [1, 9];
    let valid = [
        SampleBinding::new(&std),
        SampleBinding::new(&fate_values),
        SampleBinding::new(&sparse),
    ];
    assert!(profile.evaluate(&inputs, &valid).is_ok());

    let wrong_length = [
        SampleBinding::new(&[1]),
        SampleBinding::new(&fate_values),
        SampleBinding::new(&sparse),
    ];
    assert!(matches!(
        profile.evaluate(&inputs, &wrong_length),
        Err(ProfileError::InvalidSampleBinding {
            sample: 0,
            problem: SampleBindingProblem::Length,
            ..
        })
    ));
    let wrong_range = [
        SampleBinding::new(&[0, 6]),
        SampleBinding::new(&fate_values),
        SampleBinding::new(&sparse),
    ];
    assert!(matches!(
        profile.evaluate(&inputs, &wrong_range),
        Err(ProfileError::InvalidSampleBinding {
            sample: 0,
            problem: SampleBindingProblem::OutOfRange,
            value: Some(0),
        })
    ));
    let wrong_fate = [
        SampleBinding::new(&std),
        SampleBinding::new(&[2]),
        SampleBinding::new(&sparse),
    ];
    assert!(matches!(
        profile.evaluate(&inputs, &wrong_fate),
        Err(ProfileError::InvalidSampleBinding {
            sample: 1,
            problem: SampleBindingProblem::FaceNotDeclared,
            value: Some(2),
        })
    ));
    let wrong_sparse = [
        SampleBinding::new(&std),
        SampleBinding::new(&fate_values),
        SampleBinding::new(&[1, 2]),
    ];
    assert!(matches!(
        profile.evaluate(&inputs, &wrong_sparse),
        Err(ProfileError::InvalidSampleBinding {
            sample: 2,
            problem: SampleBindingProblem::FaceNotDeclared,
            value: Some(2),
        })
    ));
}

#[test]
fn percentile_sample_validation_uses_one_based_physical_membership() {
    let mut builder = ProfileBuilder::new("manual", "percentile", 1).unwrap();
    let sample = builder
        .add_sample("percentile", parse("1d%").unwrap())
        .unwrap();
    builder
        .add_output("raw", ValueRef::SampleList(sample))
        .unwrap();
    let profile = builder.build().unwrap();
    assert!(profile.evaluate(&[], &[SampleBinding::new(&[100])]).is_ok());
    assert!(matches!(
        profile.evaluate(&[], &[SampleBinding::new(&[101])]),
        Err(ProfileError::InvalidSampleBinding {
            sample: 0,
            problem: SampleBindingProblem::OutOfRange,
            value: Some(101),
        })
    ));
}

#[test]
fn lazy_ordered_decisions_skip_unselected_overflow_and_optional_extraction() {
    let mut builder = ProfileBuilder::new("lazy", "branches", 1).unwrap();
    let use_decision = builder
        .add_input("use_decision", InputType::Boolean)
        .unwrap();
    let take_safe = builder.add_input("take_safe", InputType::Boolean).unwrap();
    let optional = builder
        .add_input("maybe", InputType::OptionalInteger)
        .unwrap();
    let largest = builder.add_input("largest", InputType::Integer).unwrap();
    let one = builder.add_input("one", InputType::Integer).unwrap();
    let overflow = builder
        .add_derived(
            "overflow",
            PureOperation::Add {
                left: ValueRef::Input(largest),
                right: ValueRef::Input(one),
            },
        )
        .unwrap();
    let extract = builder
        .add_derived(
            "extract",
            PureOperation::OptionalIntegerExtract {
                value: ValueRef::Input(optional),
            },
        )
        .unwrap();
    let decision = builder
        .add_derived(
            "selected",
            PureOperation::Decision {
                cases: vec![DecisionCase {
                    condition: ValueRef::Input(take_safe),
                    result: ValueRef::Input(one),
                }],
                fallback: ValueRef::Derived(overflow),
            },
        )
        .unwrap();
    let optional_guard = builder
        .add_derived(
            "optional_guard",
            PureOperation::Decision {
                cases: vec![DecisionCase {
                    condition: ValueRef::Input(use_decision),
                    result: ValueRef::Derived(decision),
                }],
                fallback: ValueRef::Derived(extract),
            },
        )
        .unwrap();
    builder
        .add_output("safe", ValueRef::Derived(optional_guard))
        .unwrap();
    let profile = builder.build().unwrap();
    let safe_inputs = [
        InputValue::Boolean(true),
        InputValue::Boolean(true),
        InputValue::OptionalInteger(None),
        InputValue::Integer(i128::MAX),
        InputValue::Integer(1),
    ];
    let result = profile.evaluate(&safe_inputs, &[]).unwrap();
    assert_eq!(result.outputs(), &[ProfileValue::Integer(1)]);
    assert_eq!(result.derived_value(overflow), None);
    assert_eq!(result.derived_value(extract), None);

    let overflow_inputs = [
        InputValue::Boolean(true),
        InputValue::Boolean(false),
        InputValue::OptionalInteger(Some(2)),
        InputValue::Integer(i128::MAX),
        InputValue::Integer(1),
    ];
    assert!(matches!(
        profile.evaluate(&overflow_inputs, &[]),
        Err(ProfileError::ArithmeticOverflow {
            operation: "signed addition"
        })
    ));
}

#[test]
fn sample_dependent_lazy_branch_is_deferred_until_selected() {
    let mut builder = ProfileBuilder::new("lazy", "sample-guard", 1).unwrap();
    let sample = builder.add_sample("face", parse("d6").unwrap()).unwrap();
    let target = builder.add_input("target", InputType::Integer).unwrap();
    let largest = builder.add_input("largest", InputType::Integer).unwrap();
    let one = builder.add_input("one", InputType::Integer).unwrap();
    let zero = builder.add_input("zero", InputType::Integer).unwrap();
    let selected_face = ValueRef::SampleIndex { sample, index: 0 };
    let condition = builder
        .add_derived(
            "condition",
            PureOperation::Compare {
                left: selected_face,
                comparison: IntegerComparison::Equal,
                right: ValueRef::Input(target),
            },
        )
        .unwrap();
    let fallible = builder
        .add_derived(
            "fallible",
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
                cases: vec![DecisionCase {
                    condition: ValueRef::Derived(condition),
                    result: ValueRef::Derived(fallible),
                }],
                fallback: ValueRef::Input(zero),
            },
        )
        .unwrap();
    builder
        .add_output("result", ValueRef::Derived(result))
        .unwrap();
    let profile = builder.build().unwrap();
    let inputs = [
        InputValue::Integer(1),
        InputValue::Integer(i128::MAX),
        InputValue::Integer(1),
        InputValue::Integer(0),
    ];

    // The sample-dependent guard makes the overflowing arm conditional, so
    // preflight must not speculate and reject it.
    profile
        .preflight(&inputs, PreflightLimits::default())
        .unwrap();
    assert_eq!(
        profile
            .evaluate(&inputs, &[SampleBinding::new(&[2])])
            .unwrap()
            .outputs(),
        &[ProfileValue::Integer(0)]
    );
    assert!(matches!(
        profile.evaluate(&inputs, &[SampleBinding::new(&[1])]),
        Err(ProfileError::ArithmeticOverflow {
            operation: "signed addition"
        })
    ));
}

#[test]
fn sample_dependent_optional_fallback_is_deferred_until_absent() {
    let mut builder = ProfileBuilder::new("lazy", "sample-optional", 1).unwrap();
    let sample = builder.add_sample("faces", parse("2d6").unwrap()).unwrap();
    let largest = builder.add_input("largest", InputType::Integer).unwrap();
    let one = builder.add_input("one", InputType::Integer).unwrap();
    let matching = builder
        .add_derived(
            "matching",
            PureOperation::UniqueFrequency {
                values: ValueRef::SampleList(sample),
                minimum: 2,
            },
        )
        .unwrap();
    let fallible = builder
        .add_derived(
            "fallible",
            PureOperation::Add {
                left: ValueRef::Input(largest),
                right: ValueRef::Input(one),
            },
        )
        .unwrap();
    let result = builder
        .add_derived(
            "fallback",
            PureOperation::OptionalIntegerOr {
                value: ValueRef::Derived(matching),
                fallback: ValueRef::Derived(fallible),
            },
        )
        .unwrap();
    builder
        .add_output("result", ValueRef::Derived(result))
        .unwrap();
    let profile = builder.build().unwrap();
    let inputs = [InputValue::Integer(i128::MAX), InputValue::Integer(1)];

    profile
        .preflight(&inputs, PreflightLimits::default())
        .unwrap();
    assert_eq!(
        profile
            .evaluate(&inputs, &[SampleBinding::new(&[1, 1])])
            .unwrap()
            .outputs(),
        &[ProfileValue::Integer(1)]
    );
    assert!(matches!(
        profile.evaluate(&inputs, &[SampleBinding::new(&[1, 2])]),
        Err(ProfileError::ArithmeticOverflow {
            operation: "signed addition"
        })
    ));
}

#[test]
fn invalid_types_references_decisions_limits_identity_and_sample_shapes_are_rejected() {
    assert!(matches!(
        ProfileBuilder::new("bad", "zero", 0),
        Err(ProfileError::ZeroVersion)
    ));
    assert!(matches!(
        ProfileBuilder::new("bad namespace", "identifier", 1),
        Err(ProfileError::InvalidIdentity)
    ));
    assert!(matches!(
        ProfileLimits::new(0, 0, 0, 0, 4_097, 1, 1, 1),
        Err(ProfileError::InvalidLimits)
    ));

    let mut builder = ProfileBuilder::new("invalid", "types", 1).unwrap();
    let flag = builder.add_input("flag", InputType::Boolean).unwrap();
    assert!(matches!(
        builder.add_derived(
            "bad_add",
            PureOperation::Add {
                left: ValueRef::Input(flag),
                right: ValueRef::Input(flag),
            },
        ),
        Err(ProfileError::TypeMismatch {
            expected: ValueType::Integer,
            actual: ValueType::Boolean,
        })
    ));

    let mut other = ProfileBuilder::new("invalid", "foreign", 1).unwrap();
    let other_list = other
        .add_input("list", InputType::IntegerList { max_len: 1 })
        .unwrap();
    let foreign_derived = other
        .add_derived(
            "value",
            PureOperation::Sum {
                values: ValueRef::Input(other_list),
            },
        )
        .unwrap();
    let mut forward = ProfileBuilder::new("invalid", "forward", 1).unwrap();
    assert!(matches!(
        forward.add_derived(
            "forward",
            PureOperation::Sign {
                value: ValueRef::Derived(foreign_derived)
            }
        ),
        Err(ProfileError::InvalidReference { .. })
    ));

    let mut incomplete = ProfileBuilder::new("invalid", "branches", 1).unwrap();
    let condition = incomplete
        .add_input("condition", InputType::Boolean)
        .unwrap();
    let yes = incomplete.add_input("yes", InputType::Integer).unwrap();
    assert!(matches!(
        incomplete.add_derived(
            "disagree",
            PureOperation::Decision {
                cases: vec![DecisionCase {
                    condition: ValueRef::Input(condition),
                    result: ValueRef::Input(yes),
                }],
                fallback: ValueRef::Input(condition),
            },
        ),
        Err(ProfileError::TypeMismatch { .. })
    ));

    let mut bad_sample = ProfileBuilder::new("invalid", "modified", 1).unwrap();
    assert!(matches!(
        bad_sample.add_sample("pool", parse("2d6kh1").unwrap()),
        Err(ProfileError::InvalidDefinition { .. })
    ));
    let no_outputs = ProfileBuilder::new("invalid", "empty", 1).unwrap();
    assert!(matches!(
        no_outputs.build(),
        Err(ProfileError::InvalidDefinition { .. })
    ));

    let mut bad_index = ProfileBuilder::new("invalid", "index", 1).unwrap();
    let sample = bad_index.add_sample("pool", parse("1d6").unwrap()).unwrap();
    assert!(matches!(
        bad_index.add_derived(
            "out_of_range",
            PureOperation::Index {
                values: ValueRef::SampleList(sample),
                index: 1,
            },
        ),
        Err(ProfileError::InvalidReference { .. })
    ));
}

#[test]
fn checked_overflow_frequency_uniqueness_and_first_max_priority_are_explicit() {
    let mut builder = ProfileBuilder::new("checked", "arithmetic", 1).unwrap();
    let min = builder.add_input("min", InputType::Integer).unwrap();
    let list = builder
        .add_input("list", InputType::IntegerList { max_len: 8 })
        .unwrap();
    let absolute = builder
        .add_derived(
            "abs",
            PureOperation::Absolute {
                value: ValueRef::Input(min),
            },
        )
        .unwrap();
    let frequency = builder
        .add_derived(
            "frequency",
            PureOperation::UniqueFrequency {
                values: ValueRef::Input(list),
                minimum: 2,
            },
        )
        .unwrap();
    let maximum = builder
        .add_derived(
            "maximum",
            PureOperation::FirstMaximum {
                values: ValueRef::Input(list),
                priority_indices: vec![2, 0, 1],
            },
        )
        .unwrap();
    builder
        .add_output("frequency", ValueRef::Derived(frequency))
        .unwrap();
    builder
        .add_output("maximum", ValueRef::Derived(maximum))
        .unwrap();
    builder
        .add_output("absolute", ValueRef::Derived(absolute))
        .unwrap();
    let profile = builder.build().unwrap();
    let ambiguous = [1, 1, 2, 2];
    let inputs = [InputValue::Integer(0), InputValue::IntegerList(&ambiguous)];
    assert!(matches!(
        profile.evaluate(&inputs, &[]),
        Err(ProfileError::AmbiguousFrequency)
    ));
    let tie = [5, 1, 5];
    let tie_inputs = [InputValue::Integer(0), InputValue::IntegerList(&tie)];
    let tied = profile.evaluate(&tie_inputs, &[]).unwrap();
    assert_eq!(tied.outputs()[0], ProfileValue::OptionalInteger(Some(5)));
    assert_eq!(tied.outputs()[1], ProfileValue::OptionalInteger(Some(2)));

    let min_inputs = [
        InputValue::Integer(i128::MIN),
        InputValue::IntegerList(&tie),
    ];
    assert!(matches!(
        profile.evaluate(&min_inputs, &[]),
        Err(ProfileError::ArithmeticOverflow {
            operation: "absolute value"
        })
    ));
}
