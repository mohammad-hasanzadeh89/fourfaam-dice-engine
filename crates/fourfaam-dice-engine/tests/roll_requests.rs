use fourfaam_dice_engine::dice;
use fourfaam_dice_engine::random;
use fourfaam_dice_engine::{
    DiceEngine, DiceRequest, Error, Limits, NumericFaces, NumericFacesRequest, NumericRoll,
    RawU64Rng, WeightedFace, WeightedFaces, WeightedFacesRequest, roll, roll_with_limits,
};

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

#[test]
fn standard_request_functional_engine_and_legacy_calls_share_samples_and_rejection_order() {
    let words = [0, 1, u64::MAX, 1, u64::MAX];
    let mut functional_rng = ScriptedRng::new(&words);
    let first: Result<NumericRoll, Error> = roll(&mut functional_rng, DiceRequest::new(2, 6));
    let first = first.unwrap();
    assert_eq!(first.values(), &[1, 6]);
    assert_eq!(functional_rng.calls, 3, "the first d6 rejects raw zero");
    let functional_next = roll(&mut functional_rng, DiceRequest::new(2, 6)).unwrap();

    let provider = ScriptedRng::new(&words);
    let mut engine = DiceEngine::new(provider);
    let engine_first: Result<NumericRoll, Error> = engine.roll(DiceRequest::new(2, 6));
    assert_eq!(engine_first.unwrap(), first);
    let engine_next = engine.roll(DiceRequest::new(2, 6)).unwrap();
    assert_eq!(engine_next, functional_next);
    assert_eq!(engine.rng().calls, functional_rng.calls);

    let mut legacy_rng = ScriptedRng::new(&words);
    let legacy_first =
        dice::roll_dice_with_limits(&mut legacy_rng, 2, 6, Limits::default()).unwrap();
    let legacy_next =
        dice::roll_dice_with_limits(&mut legacy_rng, 2, 6, Limits::default()).unwrap();
    assert_eq!(legacy_first, first);
    assert_eq!(legacy_next, functional_next);
    assert_eq!(legacy_rng.calls, functional_rng.calls);
}

#[test]
fn custom_numeric_and_weighted_requests_borrow_definitions_and_preserve_concrete_errors() {
    let custom = NumericFaces::new(vec![8, -3, 8], Limits::default()).unwrap();
    let weighted = WeightedFaces::new(
        vec![
            WeightedFace::new("copper", 1).unwrap(),
            WeightedFace::new("silver", 3).unwrap(),
        ],
        Limits::default(),
    )
    .unwrap();

    let mut custom_rng = ScriptedRng::new(&[1, u64::MAX]);
    let custom_roll = roll(&mut custom_rng, NumericFacesRequest::new(2, &custom)).unwrap();
    assert_eq!(custom_roll.face_indices(), &[0, 2]);
    assert_eq!(custom_roll.values(), &[8, 8]);
    assert_eq!(custom_roll.total(), 16);

    let mut custom_engine = DiceEngine::new(ScriptedRng::new(&[1, u64::MAX]));
    assert_eq!(
        custom_engine
            .roll(NumericFacesRequest::new(2, &custom))
            .unwrap(),
        custom_roll
    );
    let mut legacy_custom_rng = ScriptedRng::new(&[1, u64::MAX]);
    assert_eq!(
        dice::roll_numeric_faces_with_limits(
            &mut legacy_custom_rng,
            2,
            &custom,
            Limits::default(),
        )
        .unwrap(),
        custom_roll
    );
    assert_eq!(custom_engine.rng().calls, legacy_custom_rng.calls);

    let mut weighted_rng = ScriptedRng::new(&[u64::MAX, 0]);
    let weighted_roll: Result<fourfaam_dice_engine::WeightedRoll, Error> =
        roll(&mut weighted_rng, WeightedFacesRequest::new(2, &weighted));
    let weighted_roll = weighted_roll.unwrap();
    assert_eq!(weighted_roll.face_indices(), &[1, 0]);
    assert_eq!(weighted_roll.face_at(&weighted, 0), Some(&"silver"));
    assert_eq!(weighted_roll.face_at(&weighted, 1), Some(&"copper"));

    let mut weighted_engine = DiceEngine::new(ScriptedRng::new(&[u64::MAX, 0]));
    assert_eq!(
        weighted_engine
            .roll(WeightedFacesRequest::new(2, &weighted))
            .unwrap(),
        weighted_roll
    );
    let mut legacy_weighted_rng = ScriptedRng::new(&[u64::MAX, 0]);
    assert_eq!(
        random::roll_weighted_with_limits(
            &mut legacy_weighted_rng,
            2,
            &weighted,
            Limits::default(),
        )
        .unwrap(),
        weighted_roll
    );
    assert_eq!(weighted_engine.rng().calls, legacy_weighted_rng.calls);

    let mut no_draws = ScriptedRng::new(&[42]);
    let error: Result<NumericRoll, Error> = roll(&mut no_draws, DiceRequest::new(0, 6));
    assert!(matches!(
        error,
        Err(Error::InvalidInput { field: "count", .. })
    ));
    assert_eq!(no_draws.calls, 0);
}

#[test]
fn global_and_request_policy_caps_intersect_and_unlimited_is_not_a_bypass() {
    let mut global_tight_rng = ScriptedRng::new(&[u64::MAX]);
    let global_tight = Limits {
        max_logical_draws: Some(1),
        ..Limits::unlimited()
    };
    assert!(matches!(
        roll_with_limits(
            &mut global_tight_rng,
            DiceRequest::new(2, 6).with_limits(Limits::unlimited()),
            global_tight,
        ),
        Err(Error::LimitExceeded {
            limit: 1,
            attempted: 2,
            ..
        })
    ));
    assert_eq!(global_tight_rng.calls, 0);

    let mut request_tight_rng = ScriptedRng::new(&[u64::MAX]);
    assert!(matches!(
        roll_with_limits(
            &mut request_tight_rng,
            DiceRequest::new(2, 6).with_limits(Limits {
                max_logical_draws: Some(1),
                ..Limits::unlimited()
            }),
            Limits::unlimited(),
        ),
        Err(Error::LimitExceeded {
            limit: 1,
            attempted: 2,
            ..
        })
    ));
    assert_eq!(request_tight_rng.calls, 0);

    // A `None` in either policy does not disable a `Some` in the other.
    let mut disabled_global_rng = ScriptedRng::new(&[u64::MAX]);
    assert!(
        roll_with_limits(
            &mut disabled_global_rng,
            DiceRequest::new(2, 6).with_limits(Limits {
                max_logical_draws: Some(1),
                ..Limits::unlimited()
            }),
            Limits::unlimited(),
        )
        .is_err()
    );
    assert_eq!(disabled_global_rng.calls, 0);

    let mut disabled_request_rng = ScriptedRng::new(&[u64::MAX]);
    assert!(
        roll_with_limits(
            &mut disabled_request_rng,
            DiceRequest::new(2, 6).with_limits(Limits::unlimited()),
            Limits {
                max_logical_draws: Some(1),
                ..Limits::unlimited()
            },
        )
        .is_err()
    );
    assert_eq!(disabled_request_rng.calls, 0);

    let mut both_disabled_rng = ScriptedRng::new(&[u64::MAX, 1]);
    let unlimited = roll_with_limits(
        &mut both_disabled_rng,
        DiceRequest::new(2, 6).with_limits(Limits::unlimited()),
        Limits::unlimited(),
    )
    .unwrap();
    assert_eq!(unlimited.values(), &[6, 1]);
    assert_eq!(both_disabled_rng.calls, 2);
}

#[test]
fn request_and_engine_defaults_agree_and_legacy_engine_methods_remain_compatible() {
    let words = [0, 1, u64::MAX, 0];
    let mut functional_rng = ScriptedRng::new(&words);
    let expected = roll(&mut functional_rng, DiceRequest::new(1, 6)).unwrap();

    let mut engine = DiceEngine::new(ScriptedRng::new(&words));
    assert_eq!(engine.roll(DiceRequest::new(1, 6)).unwrap(), expected);

    let mut legacy_engine = DiceEngine::new(ScriptedRng::new(&words));
    assert_eq!(legacy_engine.roll_dice(1, 6).unwrap(), expected);
    assert_eq!(legacy_engine.rng().calls, functional_rng.calls);

    let mut legacy_rng = ScriptedRng::new(&words);
    assert_eq!(
        dice::roll_dice_with_limits(&mut legacy_rng, 1, 6, Limits::default()).unwrap(),
        expected
    );
    assert_eq!(legacy_rng.calls, functional_rng.calls);

    let mut random_rng = ScriptedRng::new(&[u64::MAX]);
    assert_eq!(
        random::range_inclusive_with_limits(&mut random_rng, 1, 6, Limits::default()).unwrap(),
        6
    );
}

#[cfg(feature = "expressions")]
mod expressions {
    use super::*;
    use fourfaam_dice_engine::StandardProfileRequest;
    use fourfaam_dice_engine::exact::ExactRational;
    use fourfaam_dice_engine::fdn::profile::{
        InputValue, PreflightLimits, ProfileBuilder, ProfileSamplingError, SampleBinding, ValueRef,
    };
    use fourfaam_dice_engine::fdn::{
        EvaluationConfig, EvaluationError, EvaluationErrorKind, EvaluationResult, ExpressionLimits,
        evaluate, parse,
    };
    use fourfaam_dice_engine::fourfaam6::{
        CombinedShiftLimit, FourFaam6Error, FourFaam6Options, OutcomeTable, standard_profile,
    };

    #[test]
    fn expression_requests_match_explicit_and_stateful_calls_with_following_rng_operation() {
        let expression = parse("d6+d6").unwrap();
        let words = [0, 1, u64::MAX, 1, u64::MAX];
        let mut functional_rng = ScriptedRng::new(&words);
        let functional: Result<EvaluationResult, EvaluationError> = roll(
            &mut functional_rng,
            fourfaam_dice_engine::ExpressionRequest::new(&expression),
        );
        let functional = functional.unwrap();
        assert_eq!(functional.value, ExactRational::from_integer(7));
        assert_eq!(functional.budget_usage.raw_rng_calls, 3);
        let functional_next = roll(&mut functional_rng, DiceRequest::new(1, 6)).unwrap();

        let mut direct_rng = ScriptedRng::new(&words);
        let direct = evaluate(&expression, &mut direct_rng, EvaluationConfig::default()).unwrap();
        let direct_next = roll(&mut direct_rng, DiceRequest::new(1, 6)).unwrap();
        assert_eq!(direct, functional);
        assert_eq!(direct_next, functional_next);
        assert_eq!(direct_rng.calls, functional_rng.calls);

        let mut engine = DiceEngine::new(ScriptedRng::new(&words));
        let stateful: Result<EvaluationResult, EvaluationError> =
            engine.roll(fourfaam_dice_engine::ExpressionRequest::new(&expression));
        assert_eq!(stateful.unwrap(), functional);
        assert_eq!(
            engine.roll(DiceRequest::new(1, 6)).unwrap(),
            functional_next
        );
        assert_eq!(engine.rng().calls, functional_rng.calls);
    }

    #[test]
    fn fdn_request_config_is_preserved_and_intersects_global_and_request_limits() {
        let expression = parse("d6+1").unwrap();
        let mut config = EvaluationConfig::default();
        config.rounding.mode = fourfaam_dice_engine::exact::RoundingMode::Up;
        config.max_trace_entries = Some(100);
        config.expression_limits.dice.max_logical_draws = Some(4);
        let request = fourfaam_dice_engine::ExpressionRequest::new(&expression)
            .with_config(config)
            .with_limits(Limits {
                max_logical_draws: Some(3),
                ..Limits::unlimited()
            });

        // The global limit is stricter than the request and its embedded FDN cap.
        let mut engine_tight = ScriptedRng::new(&[u64::MAX]);
        let error = roll_with_limits(
            &mut engine_tight,
            request,
            Limits {
                max_logical_draws: Some(0),
                ..Limits::unlimited()
            },
        )
        .unwrap_err();
        assert!(matches!(error.kind, EvaluationErrorKind::Validation(_)));
        assert_eq!(engine_tight.calls, 0);

        // An embedded FDN request policy is retained even if both global caps
        // and explicit request caps are disabled.
        let mut request_config = EvaluationConfig::default();
        request_config.expression_limits.dice.max_logical_draws = Some(0);
        let mut request_tight = ScriptedRng::new(&[u64::MAX]);
        let error = roll_with_limits(
            &mut request_tight,
            fourfaam_dice_engine::ExpressionRequest::new(&expression).with_config(request_config),
            Limits::unlimited(),
        )
        .unwrap_err();
        assert!(matches!(error.kind, EvaluationErrorKind::Validation(_)));
        assert_eq!(request_tight.calls, 0);

        // The request-level structural and trace settings survive dice-policy
        // intersection rather than being replaced with engine defaults.
        let mut structural = EvaluationConfig::default();
        structural.expression_limits.max_nodes = Some(0);
        let mut structural_rng = ScriptedRng::new(&[u64::MAX]);
        let structural_error = roll(
            &mut structural_rng,
            fourfaam_dice_engine::ExpressionRequest::new(&expression).with_config(structural),
        )
        .unwrap_err();
        assert!(matches!(
            structural_error.kind,
            EvaluationErrorKind::Validation(_)
        ));
        assert_eq!(structural_rng.calls, 0);

        let no_trace = EvaluationConfig {
            max_trace_entries: Some(0),
            ..EvaluationConfig::default()
        };
        let mut trace_rng = ScriptedRng::new(&[u64::MAX]);
        let trace_error = roll(
            &mut trace_rng,
            fourfaam_dice_engine::ExpressionRequest::new(&expression).with_config(no_trace),
        )
        .unwrap_err();
        assert!(matches!(
            trace_error.kind,
            EvaluationErrorKind::TraceLimitExceeded { .. }
        ));
        assert_eq!(trace_rng.calls, 0);

        let rounding_expression = parse("round(1/4)").unwrap();
        let mut rounding = EvaluationConfig::default();
        rounding.rounding.mode = fourfaam_dice_engine::exact::RoundingMode::Up;
        let rounded = roll(
            &mut ScriptedRng::new(&[]),
            fourfaam_dice_engine::ExpressionRequest::new(&rounding_expression)
                .with_config(rounding),
        )
        .unwrap();
        assert_eq!(rounded.value, ExactRational::from_integer(1));

        // A looser engine config cannot relax the expression request's stricter
        // embedded dice limits; both Some/None directions intersect correctly.
        let mut disabled_policy = EvaluationConfig::default();
        disabled_policy.expression_limits.dice.max_logical_draws = None;
        let mut bounded_engine = ScriptedRng::new(&[u64::MAX]);
        let error = roll_with_limits(
            &mut bounded_engine,
            fourfaam_dice_engine::ExpressionRequest::new(&expression).with_config(disabled_policy),
            Limits {
                max_logical_draws: Some(0),
                ..Limits::unlimited()
            },
        )
        .unwrap_err();
        assert!(matches!(error.kind, EvaluationErrorKind::Validation(_)));
        assert_eq!(bounded_engine.calls, 0);

        // Disabled limits actually permit the operation when every relevant
        // request policy is disabled too.
        let mut fully_unlimited = EvaluationConfig::with_limits(ExpressionLimits::unlimited());
        fully_unlimited.max_trace_entries = None;
        let mut unlimited_rng = ScriptedRng::new(&[u64::MAX]);
        let result = roll_with_limits(
            &mut unlimited_rng,
            fourfaam_dice_engine::ExpressionRequest::new(&expression)
                .with_config(fully_unlimited)
                .with_limits(Limits::unlimited()),
            Limits::unlimited(),
        )
        .unwrap();
        assert_eq!(result.value, ExactRational::from_integer(7));
        assert_eq!(unlimited_rng.calls, 1);
    }

    #[test]
    fn standard_profile_requests_preserve_order_raw_traces_and_pure_table_composition() {
        let profile = standard_profile().unwrap();
        let options = FourFaam6Options::new(14)
            .with_advantage_sources(&[2])
            .with_independent_shifts(&[1])
            .with_combined_shift_limit(Some(CombinedShiftLimit::symmetric(2).unwrap()));
        let expression = parse("4d6").unwrap();
        let words = [0, 1, u64::MAX, u64::MAX, 1, u64::MAX];

        let mut explicit_rng = ScriptedRng::new(&words);
        let typed: Result<
            fourfaam_dice_engine::fourfaam6::FourFaam6Result<'_, '_>,
            FourFaam6Error,
        > = roll(
            &mut explicit_rng,
            StandardProfileRequest::new(&profile, options),
        );
        let typed = typed.unwrap();

        let mut scalar_rng = ScriptedRng::new(&words);
        let scalar = evaluate(&expression, &mut scalar_rng, EvaluationConfig::default()).unwrap();
        assert_eq!(typed.sampled_raw_faces(), Some(&[1, 6, 6, 1][..]));
        let generic_trace = &typed.profile_sample().unwrap().traces()[0];
        assert_eq!(generic_trace, &scalar.trace);
        assert_eq!(
            typed.sampling_budget_usage().unwrap().raw_rng_calls,
            scalar.budget_usage.raw_rng_calls
        );
        assert_eq!(explicit_rng.calls, scalar_rng.calls);

        let provider = ScriptedRng::new(&words);
        let mut engine = DiceEngine::new(provider);
        let engine_result = engine
            .roll(StandardProfileRequest::new(&profile, options))
            .unwrap();
        assert_eq!(engine_result.sampled_raw_faces(), typed.sampled_raw_faces());
        assert_eq!(
            engine_result.profile_sample().unwrap().traces(),
            typed.profile_sample().unwrap().traces()
        );
        assert_eq!(engine.rng().calls, explicit_rng.calls);

        // Manual resolution remains RNG-free; table selection composes from
        // the typed final index and does not participate in sampling.
        let manual = profile.resolve([1, 1, 6, 6], options).unwrap();
        assert_eq!(manual.sampling_budget_usage(), None);
        let table = OutcomeTable::new([10_i128, 20, 30, 40, 50, 60, 70, 80]);
        let mapped = *table.get_index(manual.tier_index);
        assert_eq!(
            mapped,
            table.as_array()[usize::from(manual.tier_index.as_u8())]
        );
    }

    #[test]
    fn standard_profile_global_and_request_dice_caps_both_reject_before_rng() {
        let profile = standard_profile().unwrap();
        let options = FourFaam6Options::new(14);
        let request = StandardProfileRequest::new(&profile, options).with_config({
            let mut config = EvaluationConfig::default();
            config.expression_limits.dice.max_logical_draws = Some(10);
            config
        });

        let mut global_rng = ScriptedRng::new(&[u64::MAX; 4]);
        let global_error: Result<_, FourFaam6Error> = roll_with_limits(
            &mut global_rng,
            request,
            Limits {
                max_logical_draws: Some(3),
                ..Limits::unlimited()
            },
        );
        assert!(matches!(global_error, Err(FourFaam6Error::Sampling(_))));
        assert_eq!(global_rng.calls, 0);

        let mut request_rng = ScriptedRng::new(&[u64::MAX; 4]);
        let request_error: Result<_, FourFaam6Error> = roll_with_limits(
            &mut request_rng,
            StandardProfileRequest::new(&profile, options).with_config({
                let mut config = EvaluationConfig::default();
                config.expression_limits.dice.max_logical_draws = Some(3);
                config
            }),
            Limits::unlimited(),
        );
        assert!(matches!(request_error, Err(FourFaam6Error::Sampling(_))));
        assert_eq!(request_rng.calls, 0);
    }

    fn generic_profile() -> fourfaam_dice_engine::fdn::profile::Profile {
        let mut builder = ProfileBuilder::new("roll.requests", "ordered-sample", 1).unwrap();
        let sample = builder.add_sample("first", parse("2d6").unwrap()).unwrap();
        builder
            .add_output("faces", ValueRef::SampleList(sample))
            .unwrap();
        builder.build().unwrap()
    }

    #[test]
    fn generic_profile_request_is_sampling_only_then_uses_the_canonical_pure_binding_path() {
        let profile = generic_profile();
        let inputs: [InputValue<'static>; 0] = [];
        let preflight = profile
            .preflight(&inputs, PreflightLimits::default())
            .unwrap();
        let words = [0, 1, u64::MAX, u64::MAX];

        let mut request_rng = ScriptedRng::new(&words);
        let sampled = roll(
            &mut request_rng,
            fourfaam_dice_engine::ProfileSampleRequest::new(&preflight),
        )
        .unwrap();
        assert_eq!(sampled.raw_values(), &[vec![1, 6]]);
        assert_eq!(request_rng.calls, 3);

        let bindings = sampled.bindings(&preflight).unwrap();
        let sampled_facts = preflight.reborrow().evaluate(&bindings).unwrap();
        let manually_bound = [SampleBinding::new(&[1, 6])];
        let manual_facts = preflight.reborrow().evaluate(&manually_bound).unwrap();
        assert_eq!(sampled_facts.outputs(), manual_facts.outputs());
        assert_eq!(sampled_facts.outputs().len(), 1);

        let mut engine_rng = ScriptedRng::new(&words);
        let engine_sampled = {
            let mut engine = DiceEngine::new(&mut engine_rng);
            engine
                .roll(fourfaam_dice_engine::ProfileSampleRequest::new(&preflight))
                .unwrap()
        };
        assert_eq!(engine_sampled.raw_values(), sampled.raw_values());
        assert_eq!(engine_rng.calls, request_rng.calls);
    }

    #[test]
    fn generic_profile_sampling_error_type_and_tighter_budget_are_preserved() {
        let profile = generic_profile();
        let inputs: [InputValue<'static>; 0] = [];
        let preflight = profile
            .preflight(&inputs, PreflightLimits::default())
            .unwrap();
        let mut rng = ScriptedRng::new(&[u64::MAX]);
        let error: Result<_, ProfileSamplingError> = roll_with_limits(
            &mut rng,
            fourfaam_dice_engine::ProfileSampleRequest::new(&preflight),
            Limits {
                max_logical_draws: Some(1),
                ..Limits::unlimited()
            },
        );
        assert!(matches!(
            error,
            Err(ProfileSamplingError::Evaluation { .. })
        ));
        assert_eq!(rng.calls, 0);
    }
}
