#![cfg(feature = "expressions")]

use fourfaam_dice_engine::error::{Error, ResourceLimit};
use fourfaam_dice_engine::fdn::profile::{
    InputValue, PreflightLimits, ProfileBuilder, ProfileError, ProfileSamplingError, ProfileValue,
    PureOperation, SampleBinding, ValueRef, sample,
};
use fourfaam_dice_engine::fdn::{
    EvaluationConfig, EvaluationErrorKind, ExpressionLimits, evaluate, parse,
};
use fourfaam_dice_engine::rng::RawU64Rng;

#[derive(Debug)]
struct ScriptedRng<'a> {
    words: &'a [u64],
    calls: usize,
}

impl<'a> ScriptedRng<'a> {
    const fn new(words: &'a [u64]) -> Self {
        Self { words, calls: 0 }
    }
}

impl RawU64Rng for ScriptedRng<'_> {
    fn next_raw_u64(&mut self) -> u64 {
        let word = self.words.get(self.calls).copied().unwrap_or(u64::MAX);
        self.calls += 1;
        word
    }
}

fn build_profile(expressions: &[&str]) -> fourfaam_dice_engine::fdn::profile::Profile {
    let mut builder = ProfileBuilder::new("sampling.tests", "ordered", 1).unwrap();
    for (index, source) in expressions.iter().copied().enumerate() {
        let name = format!("pool_{index}");
        let id = builder.add_sample(name, parse(source).unwrap()).unwrap();
        let output = format!("values_{index}");
        builder
            .add_output(output, ValueRef::SampleList(id))
            .unwrap();
    }
    builder.build().unwrap()
}

fn options() -> [InputValue<'static>; 0] {
    []
}

type ErrorMatcher = fn(EvaluationErrorKind) -> bool;

fn assert_static_evaluation_error(
    error: ProfileSamplingError,
    expected_kind: impl FnOnce(EvaluationErrorKind) -> bool,
) {
    let ProfileSamplingError::Evaluation {
        declaration,
        source,
    } = error
    else {
        panic!("expected canonical FDN evaluation error, got {error:?}");
    };
    assert_eq!(declaration, None);
    assert!(expected_kind(source.kind), "unexpected error: {source:?}");
}

#[test]
fn ordered_samples_reuse_preflight_and_match_scalar_fdn_raw_order() {
    let profile = build_profile(&["2d6", "d6"]);
    let input_values = options();
    let preflight = profile
        .preflight(&input_values, PreflightLimits::default())
        .unwrap();
    let words = [u64::MAX, 1, u64::MAX / 2];
    let mut profile_rng = ScriptedRng::new(&words);
    let sampled = sample(&preflight, &mut profile_rng, EvaluationConfig::default()).unwrap();

    assert_eq!(sampled.raw_values(), &[vec![6, 1], vec![3]]);
    assert_eq!(sampled.traces().len(), 2);
    assert_eq!(sampled.budget_usage().logical_draws, 3);
    assert_eq!(sampled.budget_usage().raw_rng_calls, 3);
    assert_eq!(profile_rng.calls, 3);

    let bindings = sampled.bindings(&preflight).unwrap();
    let pure = preflight.reborrow().evaluate(&bindings).unwrap();
    assert_eq!(
        pure.outputs(),
        &[
            ProfileValue::IntegerList(&[6, 1]),
            ProfileValue::IntegerList(&[3])
        ]
    );
    // Bindings can be recreated and the immutable plan reused; profile
    // evaluation remains the same RNG-free path as manual raw-value input.
    let second_bindings = sampled.bindings(&preflight).unwrap();
    let second_pure = preflight.reborrow().evaluate(&second_bindings).unwrap();
    assert_eq!(second_pure.outputs(), pure.outputs());

    let mut scalar_rng = ScriptedRng::new(&words);
    let scalar = evaluate(
        &parse("2d6+d6").unwrap(),
        &mut scalar_rng,
        EvaluationConfig::default(),
    )
    .unwrap();
    let scalar_raw = scalar
        .trace
        .node_evaluations
        .iter()
        .filter_map(|node| node.pool.as_ref())
        .flat_map(|pool| pool.samples.iter().map(|sample| sample.sampled_value))
        .collect::<Vec<_>>();
    assert_eq!(
        sampled
            .raw_values()
            .iter()
            .flatten()
            .copied()
            .collect::<Vec<_>>(),
        scalar_raw
    );
    assert_eq!(scalar_rng.calls, profile_rng.calls);

    let other_profile = build_profile(&["2d6", "d6"]);
    let other_inputs = options();
    let other_preflight = other_profile
        .preflight(&other_inputs, PreflightLimits::default())
        .unwrap();
    assert_eq!(
        sampled.bindings(&other_preflight).unwrap_err(),
        ProfileSamplingError::ProfileMismatch
    );
}

#[test]
fn sample_sum_work_lower_bound_rejects_before_counting_rng_can_advance() {
    let mut builder = ProfileBuilder::new("sampling.tests", "sum-budget", 1).unwrap();
    let sample_id = builder.add_sample("pool", parse("3d6").unwrap()).unwrap();
    let sum = builder
        .add_derived(
            "total",
            fourfaam_dice_engine::fdn::profile::PureOperation::Sum {
                values: ValueRef::SampleList(sample_id),
            },
        )
        .unwrap();
    builder.add_output("total", ValueRef::Derived(sum)).unwrap();
    let profile = builder.build().unwrap();
    let inputs = options();
    let too_small = PreflightLimits::new(65_536, 65_536, 6).unwrap();
    let rng = ScriptedRng::new(&[u64::MAX; 8]);

    assert!(matches!(
        profile.preflight(&inputs, too_small),
        Err(ProfileError::WorkLimit {
            limit: 6,
            attempted: 7
        })
    ));
    assert_eq!(rng.calls, 0, "preflight must not touch the caller RNG");
}

#[test]
fn unique_frequency_preflights_quadratic_work_before_rng_and_exactly_at_cap() {
    let mut builder = ProfileBuilder::new("sampling.tests", "unique-frequency-budget", 1).unwrap();
    let sample_id = builder.add_sample("faces", parse("3d6").unwrap()).unwrap();
    let unique = builder
        .add_derived(
            "matching_face",
            PureOperation::UniqueFrequency {
                values: ValueRef::SampleList(sample_id),
                minimum: 2,
            },
        )
        .unwrap();
    builder
        .add_output("matching_face", ValueRef::Derived(unique))
        .unwrap();
    let profile = builder.build().unwrap();
    let inputs = options();

    for (limit, attempted) in [(7, 8), (12, 13)] {
        let limits = PreflightLimits::new(65_536, 65_536, limit).unwrap();
        let rng = ScriptedRng::new(&[1, 1, u64::MAX / 3]);
        assert!(matches!(
            profile.preflight(&inputs, limits),
            Err(ProfileError::WorkLimit {
                limit: actual_limit,
                attempted: actual_attempted,
            }) if actual_limit == limit && actual_attempted == attempted
        ));
        assert_eq!(rng.calls, 0, "preflight must not touch the caller RNG");
    }

    let limits = PreflightLimits::new(65_536, 65_536, 13).unwrap();
    let preflight = profile.preflight(&inputs, limits).unwrap();
    assert_eq!(preflight.minimum_work_units(), 13);

    // Version-1 bounded sampling maps these raw words to the declared [1, 1, 2].
    let mut rng = ScriptedRng::new(&[1, 1, u64::MAX / 3]);
    let sampled = sample(&preflight, &mut rng, EvaluationConfig::default()).unwrap();
    assert_eq!(sampled.raw_values(), &[vec![1, 1, 2]]);
    assert_eq!(rng.calls, 3);

    let bindings = sampled.bindings(&preflight).unwrap();
    let evaluated = preflight.reborrow().evaluate(&bindings).unwrap();
    assert_eq!(
        evaluated.outputs(),
        &[ProfileValue::OptionalInteger(Some(1))]
    );
    // Three binding-membership checks, nine frequency comparisons and one op.
    assert_eq!(evaluated.work_units(), 13);
}

#[test]
fn collective_minimum_draw_raw_work_and_trace_limits_reject_before_rng() {
    let profile = build_profile(&["d6", "d6"]);
    let input_values = options();
    let preflight = profile
        .preflight(&input_values, PreflightLimits::default())
        .unwrap();

    let cases: [(EvaluationConfig, ErrorMatcher); 4] = [
        (
            EvaluationConfig {
                expression_limits: ExpressionLimits {
                    dice: fourfaam_dice_engine::Limits {
                        max_logical_draws: Some(1),
                        ..fourfaam_dice_engine::Limits::default()
                    },
                    ..ExpressionLimits::default()
                },
                ..EvaluationConfig::default()
            },
            |kind| {
                matches!(
                    kind,
                    EvaluationErrorKind::Core(Error::LimitExceeded {
                        resource: ResourceLimit::LogicalDraws,
                        limit: 1,
                        attempted: 2
                    })
                )
            },
        ),
        (
            EvaluationConfig {
                expression_limits: ExpressionLimits {
                    dice: fourfaam_dice_engine::Limits {
                        max_raw_rng_calls: Some(1),
                        ..fourfaam_dice_engine::Limits::default()
                    },
                    ..ExpressionLimits::default()
                },
                ..EvaluationConfig::default()
            },
            |kind| {
                matches!(
                    kind,
                    EvaluationErrorKind::Core(Error::LimitExceeded {
                        resource: ResourceLimit::RawRngCalls,
                        limit: 1,
                        attempted: 2
                    })
                )
            },
        ),
        (
            EvaluationConfig {
                expression_limits: ExpressionLimits {
                    dice: fourfaam_dice_engine::Limits {
                        max_work_units: Some(9),
                        ..fourfaam_dice_engine::Limits::default()
                    },
                    ..ExpressionLimits::default()
                },
                ..EvaluationConfig::default()
            },
            |kind| {
                matches!(
                    kind,
                    EvaluationErrorKind::Core(Error::LimitExceeded {
                        resource: ResourceLimit::WorkUnits,
                        limit: 9,
                        attempted: 10
                    })
                )
            },
        ),
        (
            EvaluationConfig {
                max_trace_entries: Some(5),
                ..EvaluationConfig::default()
            },
            |kind| {
                matches!(
                    kind,
                    EvaluationErrorKind::TraceLimitExceeded {
                        limit: 5,
                        attempted: 6
                    }
                )
            },
        ),
    ];

    for (config, matches_kind) in cases {
        let mut rng = ScriptedRng::new(&[u64::MAX; 8]);
        let error = sample(&preflight, &mut rng, config).unwrap_err();
        assert_static_evaluation_error(error, matches_kind);
        assert_eq!(rng.calls, 0, "static aggregate rejection consumed RNG");
    }
}

#[test]
fn later_declaration_static_failure_is_found_before_first_rng_call() {
    let profile = build_profile(&["d6", "2d6"]);
    let input_values = options();
    let preflight = profile
        .preflight(&input_values, PreflightLimits::default())
        .unwrap();
    let config = EvaluationConfig {
        expression_limits: ExpressionLimits {
            dice: fourfaam_dice_engine::Limits {
                max_logical_draws: Some(1),
                ..fourfaam_dice_engine::Limits::default()
            },
            ..ExpressionLimits::default()
        },
        ..EvaluationConfig::default()
    };
    let mut rng = ScriptedRng::new(&[u64::MAX; 8]);
    let error = sample(&preflight, &mut rng, config).unwrap_err();
    let ProfileSamplingError::Evaluation {
        declaration,
        source,
    } = error
    else {
        panic!("expected FDN validation error, got {error:?}");
    };
    assert_eq!(declaration, Some(1));
    assert!(matches!(source.kind, EvaluationErrorKind::Validation(_)));
    assert_eq!(rng.calls, 0);
}

#[test]
fn runtime_rejection_calls_share_raw_rng_budget_across_declarations() {
    let profile = build_profile(&["d6", "d6"]);
    let input_values = options();
    let preflight = profile
        .preflight(&input_values, PreflightLimits::default())
        .unwrap();
    let config = EvaluationConfig {
        expression_limits: ExpressionLimits {
            dice: fourfaam_dice_engine::Limits {
                max_raw_rng_calls: Some(2),
                ..fourfaam_dice_engine::Limits::default()
            },
            ..ExpressionLimits::default()
        },
        ..EvaluationConfig::default()
    };
    // For d6, zero is below the version-1 rejection threshold. The first pool
    // consumes both words; the second declaration is stopped by the shared cap.
    let mut rng = ScriptedRng::new(&[0, u64::MAX, u64::MAX]);
    let error = sample(&preflight, &mut rng, config).unwrap_err();
    let ProfileSamplingError::Evaluation {
        declaration,
        source,
    } = error
    else {
        panic!("expected runtime FDN budget error, got {error:?}");
    };
    assert_eq!(declaration, Some(1));
    assert!(matches!(
        source.kind,
        EvaluationErrorKind::Core(Error::LimitExceeded {
            resource: ResourceLimit::RawRngCalls,
            limit: 2,
            attempted: 3
        })
    ));
    assert_eq!(rng.calls, 2);
}

#[test]
fn one_face_pool_consumes_logical_draw_but_no_raw_rng_call() {
    let profile = build_profile(&["d1"]);
    let input_values = options();
    let preflight = profile
        .preflight(&input_values, PreflightLimits::default())
        .unwrap();
    let mut rng = ScriptedRng::new(&[]);
    let sampled = sample(&preflight, &mut rng, EvaluationConfig::default()).unwrap();
    assert_eq!(sampled.raw_values(), &[vec![1]]);
    assert_eq!(sampled.budget_usage().logical_draws, 1);
    assert_eq!(sampled.budget_usage().raw_rng_calls, 0);
    assert_eq!(rng.calls, 0);
}

#[test]
fn manual_bindings_and_sampled_bindings_share_the_pure_profile_contract() {
    let profile = build_profile(&["d2"]);
    let input_values = options();
    let preflight = profile
        .preflight(&input_values, PreflightLimits::default())
        .unwrap();
    let sampled_words = [u64::MAX];
    let mut rng = ScriptedRng::new(&sampled_words);
    let sampled = sample(&preflight, &mut rng, EvaluationConfig::default()).unwrap();
    let sampled_bindings = sampled.bindings(&preflight).unwrap();
    let sampled_result = preflight.reborrow().evaluate(&sampled_bindings).unwrap();

    let manual_values = [2_i128];
    let manual_bindings = [SampleBinding::new(&manual_values)];
    let manual_result = preflight.reborrow().evaluate(&manual_bindings).unwrap();
    assert_eq!(sampled_result.outputs(), manual_result.outputs());

    let wrong = [SampleBinding::new(&[3_i128])];
    assert!(matches!(
        preflight.reborrow().evaluate(&wrong),
        Err(ProfileError::InvalidSampleBinding { .. })
    ));
}
