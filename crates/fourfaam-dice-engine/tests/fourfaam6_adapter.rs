#![cfg(feature = "expressions")]

#[path = "support/fourfaam6_reference.rs"]
mod fourfaam6_reference;

use fourfaam_dice_engine::Limits;
use fourfaam_dice_engine::error::{Error, ResourceLimit};
use fourfaam_dice_engine::fdn::profile::{
    InputValue, ProfileError, ProfileSamplingError, ProfileValue, SampleBinding,
};
use fourfaam_dice_engine::fdn::{
    EvaluationConfig, EvaluationErrorKind, ExpressionLimits, evaluate, parse,
};
use fourfaam_dice_engine::fourfaam6::{
    AdvantageState, CombinedShiftLimit, FaceRole, FourFaam6Error, FourFaam6Options,
    NaturalCriticalEvent, Outcome, RollerTier, ShiftLimitError, SourceListRole, StandardOutput,
    standard_profile,
};
use fourfaam_dice_engine::rng::RawU64Rng;
use fourfaam6_reference::resolve as reference_resolve;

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
fn typed_sample_matches_manual_and_scalar_trace_with_rejection_order() {
    let profile = standard_profile().expect("profile construction succeeds once");
    // Zero is rejected by the v1 6-sided range reducer (2^64 mod 6 == 4);
    // the following max word is accepted as face six. Four initial dice plus
    // the one rejection therefore require five provider calls.
    let words = [0, u64::MAX, u64::MAX, u64::MAX, u64::MAX];
    let mut typed_rng = ScriptedRng::new(&words);
    let typed = profile
        .roll(FourFaam6Options::new(14), &mut typed_rng)
        .expect("typed sample and pure resolution succeed");

    let mut scalar_rng = ScriptedRng::new(&words);
    let scalar = evaluate(
        &parse("4d6").expect("scalar expression parses"),
        &mut scalar_rng,
        EvaluationConfig::default(),
    )
    .expect("scalar FDN sample succeeds");

    assert_eq!(typed.faces.ordered(), [6, 6, 6, 6]);
    assert_eq!(typed.sampled_raw_faces(), Some(&[6, 6, 6, 6][..]));
    assert_eq!(typed.trace(), Some(&scalar.trace));
    assert_eq!(typed.profile_identity.namespace(), "fourfaam.engine");
    assert_eq!(typed.profile_identity.identifier(), "4faam6");
    assert_eq!(typed.profile_identity.version().get(), 1);
    assert_eq!(typed_rng.calls, 5);
    assert_eq!(scalar_rng.calls, 5);
    assert_eq!(typed.sampling_budget_usage().unwrap().logical_draws, 4);
    assert_eq!(typed.sampling_budget_usage().unwrap().raw_rng_calls, 5);
    assert!(typed.sampling_trace_usage().unwrap().entries > 0);

    let manual = profile
        .resolve([6, 6, 6, 6], FourFaam6Options::new(14))
        .expect("manual profile evaluation succeeds");
    assert_eq!(manual.faces, typed.faces);
    assert_eq!(manual.raw_total, typed.raw_total);
    assert_eq!(manual.natural_critical_event, typed.natural_critical_event);
    assert_eq!(manual.initial_tier, typed.initial_tier);
    assert_eq!(manual.final_roller_tier, typed.final_roller_tier);
    assert_eq!(manual.trace(), None);
    assert_eq!(manual.sampled_raw_faces(), None);
    assert_eq!(manual.sampling_budget_usage(), None);
}

#[test]
fn typed_adapter_maps_all_declared_outputs_without_resolving_rules_again() {
    let profile = standard_profile().expect("profile builds");
    let modifiers = [2_i64, -1];
    let advantage = [2_i64, 2, -2, -1];
    let shifts = [5_i64, -2];
    let cap = CombinedShiftLimit::asymmetric(-1, 3).unwrap();
    let options = FourFaam6Options::new(14)
        .with_modifiers(&modifiers)
        .with_advantage_sources(&advantage)
        .with_independent_shifts(&shifts)
        .with_combined_shift_limit(Some(cap));
    let typed = profile.resolve([5, 2, 5, 4], options).unwrap();

    let generic_modifiers = [2_i128, -1];
    let generic_advantage = [2_i128, 2, -2, -1];
    let generic_shifts = [5_i128, -2];
    let raw_faces = [5_i128, 2, 5, 4];
    let inputs = [
        InputValue::Integer(14),
        InputValue::IntegerList(&generic_modifiers),
        InputValue::IntegerList(&generic_advantage),
        InputValue::IntegerList(&generic_shifts),
        InputValue::Boolean(true),
        InputValue::OptionalIntegerRange(Some(
            fourfaam_dice_engine::fdn::profile::IntegerRange::new(-1, 3).unwrap(),
        )),
    ];
    let bindings = [SampleBinding::new(&raw_faces)];
    let generic = profile.evaluate(&inputs, &bindings).unwrap();
    let read = |slot| generic.output(profile.output_id(slot)).unwrap();

    assert_eq!(
        read(StandardOutput::Faces),
        ProfileValue::IntegerList(&raw_faces)
    );
    for (slot, face) in [
        (StandardOutput::Gold, 5_i128),
        (StandardOutput::White, 2),
        (StandardOutput::Black, 5),
        (StandardOutput::Red, 4),
    ] {
        assert_eq!(read(slot), ProfileValue::Integer(face));
    }
    assert_eq!(
        read(StandardOutput::TargetDifficulty),
        ProfileValue::Integer(14)
    );
    assert_eq!(
        read(StandardOutput::Modifiers),
        ProfileValue::IntegerList(&generic_modifiers)
    );
    assert_eq!(
        read(StandardOutput::AdvantageSources),
        ProfileValue::IntegerList(&generic_advantage)
    );
    assert_eq!(
        read(StandardOutput::IndependentShifts),
        ProfileValue::IntegerList(&generic_shifts)
    );
    assert_eq!(
        read(StandardOutput::NaturalCriticalEnabled),
        ProfileValue::Boolean(true)
    );
    assert_eq!(
        read(StandardOutput::CombinedShiftLimit),
        ProfileValue::OptionalIntegerRange(Some(
            fourfaam_dice_engine::fdn::profile::IntegerRange::new(-1, 3).unwrap(),
        ))
    );

    assert_eq!(typed.faces.ordered(), [5, 2, 5, 4]);
    assert_eq!(typed.target_difficulty, 14);
    assert_eq!(typed.modifiers, modifiers);
    assert_eq!(typed.advantage_sources, advantage);
    assert_eq!(typed.independent_shifts, shifts);
    assert!(typed.natural_criticals_enabled);
    assert_eq!(typed.combined_shift_limit, Some(cap));
    assert_eq!(typed.raw_total, 16);
    assert_eq!(typed.net_modifier, 1);
    assert_eq!(typed.raw_advantage, 1);
    assert_eq!(typed.advantage_state, AdvantageState::Advantage);
    assert_eq!(typed.advantage_modifier, 2);
    assert_eq!(typed.advantage_shift, 0);
    assert_eq!(typed.total_modifier, 3);
    assert_eq!(typed.modified_total, 19);
    assert_eq!(typed.matching_face, None);
    assert_eq!(typed.natural_critical_event, NaturalCriticalEvent::None);
    assert_eq!(typed.orientation, Some(FaceRole::Gold));
    assert_eq!(typed.initial_tier, RollerTier::PositiveSuccess);
    assert_eq!(typed.independent_shift, 3);
    assert_eq!(typed.combined_shift, 3);
    assert_eq!(typed.limited_shift, 3);
    assert_eq!(typed.applied_shift, 1);
    assert_eq!(typed.final_roller_tier, RollerTier::CriticalSuccess);
    assert_eq!(typed.tier_index.as_u8(), 7);
    assert!(typed.effective_critical_tier);
    assert!(typed.final_success);
    assert_eq!(typed.compatibility_effect_tier, RollerTier::CriticalFailure);
    assert_eq!(typed.compatibility_effect_index.as_u8(), 0);

    // Each typed field is a direct conversion of its corresponding generic
    // profile output (including the compatibility outputs), not a second rule.
    for (slot, value) in [
        (StandardOutput::RawTotal, typed.raw_total),
        (StandardOutput::NetModifier, typed.net_modifier),
        (StandardOutput::RawAdvantage, typed.raw_advantage),
        (StandardOutput::AdvantageModifier, typed.advantage_modifier),
        (StandardOutput::AdvantageShift, typed.advantage_shift),
        (StandardOutput::TotalModifier, typed.total_modifier),
        (StandardOutput::ModifiedTotal, typed.modified_total),
        (StandardOutput::IndependentShift, typed.independent_shift),
        (StandardOutput::CombinedShift, typed.combined_shift),
        (StandardOutput::LimitedShift, typed.limited_shift),
        (StandardOutput::AppliedShift, typed.applied_shift),
    ] {
        assert_eq!(read(slot), ProfileValue::Integer(value));
    }
    assert_eq!(
        read(StandardOutput::MatchingFace),
        ProfileValue::OptionalInteger(None)
    );
    assert_eq!(
        read(StandardOutput::AdvantageState),
        ProfileValue::Integer(1)
    );
    assert_eq!(
        read(StandardOutput::NaturalCritical),
        ProfileValue::Integer(0)
    );
    assert_eq!(
        read(StandardOutput::OrientationRole),
        ProfileValue::OptionalInteger(Some(0))
    );
    assert_eq!(read(StandardOutput::InitialTier), ProfileValue::Integer(7));
    assert_eq!(
        read(StandardOutput::FinalRollerTier),
        ProfileValue::Integer(8)
    );
    assert_eq!(read(StandardOutput::TierIndex), ProfileValue::Integer(7));
    assert_eq!(
        read(StandardOutput::EffectiveCriticalTier),
        ProfileValue::Boolean(true)
    );
    assert_eq!(
        read(StandardOutput::FinalSuccess),
        ProfileValue::Boolean(true)
    );
    assert_eq!(
        read(StandardOutput::HarmfulEffectTier),
        ProfileValue::Integer(1)
    );
    assert_eq!(
        read(StandardOutput::HarmfulEffectIndex),
        ProfileValue::Integer(0)
    );
}

#[test]
fn roles_natural_effective_critical_and_every_advantage_state_are_typed() {
    let profile = standard_profile().unwrap();
    let gold = profile
        .resolve([4, 3, 2, 3], FourFaam6Options::new(14))
        .unwrap();
    assert_eq!(gold.orientation, Some(FaceRole::Gold));
    assert_eq!(gold.initial_tier, RollerTier::PositiveFailure);

    let white = profile
        .resolve(
            [1, 4, 4, 4],
            FourFaam6Options::new(30).with_natural_criticals_enabled(false),
        )
        .unwrap();
    assert_eq!(white.matching_face, Some(4));
    assert_eq!(white.natural_critical_event, NaturalCriticalEvent::None);
    assert_eq!(white.orientation, Some(FaceRole::White));
    assert_eq!(white.initial_tier, RollerTier::NeutralFailure);

    let black = profile
        .resolve(
            [4, 4, 4, 2],
            FourFaam6Options::new(14).with_natural_criticals_enabled(false),
        )
        .unwrap();
    assert_eq!(black.orientation, Some(FaceRole::Black));
    assert_eq!(black.initial_tier, RollerTier::NegativeSuccess);

    let natural = profile
        .resolve([1, 4, 4, 4], FourFaam6Options::new(30))
        .unwrap();
    assert_eq!(
        natural.natural_critical_event,
        NaturalCriticalEvent::Success
    );
    assert_eq!(natural.orientation, None);
    assert_eq!(natural.initial_tier, RollerTier::CriticalSuccess);
    assert!(natural.effective_critical_tier);

    let effective_only = profile
        .resolve(
            [4, 3, 2, 3],
            FourFaam6Options::new(14).with_advantage_sources(&[1, 1]),
        )
        .unwrap();
    assert_eq!(
        effective_only.natural_critical_event,
        NaturalCriticalEvent::None
    );
    assert_eq!(effective_only.initial_tier, RollerTier::PositiveSuccess);
    assert_eq!(
        effective_only.final_roller_tier,
        RollerTier::CriticalSuccess
    );
    assert_eq!(
        effective_only.final_roller_tier.outcome(),
        Outcome::CriticalSuccess
    );
    assert_eq!(effective_only.outcome(), Outcome::CriticalSuccess);
    assert!(effective_only.effective_critical_tier);

    for (sources, state, modifier, shift) in [
        (&[-2_i64][..], AdvantageState::DoubleDisadvantage, -2, -1),
        (&[-1_i64][..], AdvantageState::Disadvantage, -2, 0),
        (&[][..], AdvantageState::Normal, 0, 0),
        (&[1_i64][..], AdvantageState::Advantage, 2, 0),
        (&[2_i64][..], AdvantageState::DoubleAdvantage, 2, 1),
    ] {
        let result = profile
            .resolve(
                [4, 3, 2, 3],
                FourFaam6Options::new(14).with_advantage_sources(sources),
            )
            .unwrap();
        assert_eq!(result.advantage_state, state);
        assert_eq!(result.advantage_modifier, modifier);
        assert_eq!(result.advantage_shift, shift);
    }
}

#[test]
fn shift_limits_cover_zero_symmetric_and_asymmetric_cases() {
    let profile = standard_profile().unwrap();
    assert_eq!(
        CombinedShiftLimit::symmetric(-1),
        Err(ShiftLimitError::NegativeSymmetricMaximum { maximum: -1 })
    );
    assert_eq!(
        CombinedShiftLimit::asymmetric(2, 1),
        Err(ShiftLimitError::InvertedRange { lower: 2, upper: 1 })
    );
    assert_eq!(
        CombinedShiftLimit::asymmetric(1, 3),
        Err(ShiftLimitError::RangeExcludesZero { lower: 1, upper: 3 })
    );

    let zero = CombinedShiftLimit::symmetric(0).unwrap();
    let zero_limited = profile
        .resolve(
            [4, 3, 2, 3],
            FourFaam6Options::new(14)
                .with_advantage_sources(&[1, 1])
                .with_independent_shifts(&[-1])
                .with_combined_shift_limit(Some(zero)),
        )
        .unwrap();
    assert_eq!(zero_limited.initial_tier, RollerTier::PositiveSuccess);
    assert_eq!(zero_limited.combined_shift, 0);
    assert_eq!(zero_limited.limited_shift, 0);
    assert_eq!(zero_limited.final_roller_tier, RollerTier::PositiveSuccess);

    let asym = CombinedShiftLimit::asymmetric(-1, 3).unwrap();
    let asym_limited = profile
        .resolve(
            [4, 3, 2, 3],
            FourFaam6Options::new(14)
                .with_independent_shifts(&[5])
                .with_combined_shift_limit(Some(asym)),
        )
        .unwrap();
    assert_eq!(asym_limited.combined_shift, 5);
    assert_eq!(asym_limited.limited_shift, 3);
    assert_eq!(asym_limited.applied_shift, 3);
    assert_eq!(asym_limited.final_roller_tier, RollerTier::PositiveSuccess);
}

#[test]
fn static_option_and_sampling_budget_failures_preserve_byor() {
    let profile = standard_profile().unwrap();
    let too_many = alloc_i64(257, 1);
    let mut options_rng = ScriptedRng::new(&[u64::MAX; 8]);
    let options_error = profile
        .roll(
            FourFaam6Options::new(14).with_modifiers(&too_many),
            &mut options_rng,
        )
        .unwrap_err();
    assert_eq!(options_rng.calls, 0);
    assert_eq!(
        options_error,
        FourFaam6Error::Options(
            fourfaam_dice_engine::fourfaam6::OptionsError::TooManySourceValues {
                role: SourceListRole::Modifiers,
                maximum: 256,
                actual: 257,
            }
        )
    );

    let mut budget_rng = ScriptedRng::new(&[u64::MAX; 8]);
    let config = EvaluationConfig {
        expression_limits: ExpressionLimits {
            dice: Limits {
                max_raw_rng_calls: Some(3),
                ..Limits::default()
            },
            ..ExpressionLimits::default()
        },
        ..EvaluationConfig::default()
    };
    let budget_error = profile
        .roll_with_config(FourFaam6Options::new(14), &mut budget_rng, config)
        .unwrap_err();
    assert_eq!(budget_rng.calls, 0);
    assert!(
        matches!(
            budget_error,
            FourFaam6Error::Sampling(ProfileSamplingError::Evaluation {
                declaration: Some(0),
                source,
            }) if matches!(source.kind, EvaluationErrorKind::Validation(
                fourfaam_dice_engine::fdn::FdnError::Core(Error::LimitExceeded {
                    resource: ResourceLimit::RawRngCalls,
                    limit: 3,
                    attempted: 4,
                })
            ))
        ),
        "unexpected budget error: {budget_error:?}"
    );
}

fn alloc_i64(length: usize, value: i64) -> Vec<i64> {
    core::iter::repeat_n(value, length).collect()
}

#[test]
fn invalid_manual_faces_are_rejected_by_the_profile_binding_validator() {
    let profile = standard_profile().unwrap();
    for faces in [[0, 2, 3, 4], [1, 2, 7, 4]] {
        assert!(matches!(
            profile.resolve(faces, FourFaam6Options::new(14)),
            Err(FourFaam6Error::Profile(
                ProfileError::InvalidSampleBinding {
                    problem: fourfaam_dice_engine::fdn::profile::SampleBindingProblem::OutOfRange,
                    ..
                }
            ))
        ));
    }
}

#[test]
fn typed_adapter_agrees_with_independent_reference_on_shift_and_outcome_facts() {
    let profile = standard_profile().unwrap();
    let modifiers = [2_i64, -1];
    let advantage = [2_i64, 2, -2, -1];
    let shifts = [5_i64, -2];
    let cap = CombinedShiftLimit::asymmetric(-1, 3).unwrap();
    let result = profile
        .resolve(
            [5, 2, 5, 4],
            FourFaam6Options::new(14)
                .with_modifiers(&modifiers)
                .with_advantage_sources(&advantage)
                .with_independent_shifts(&shifts)
                .with_combined_shift_limit(Some(cap)),
        )
        .unwrap();
    let expected = reference_resolve(
        [5, 2, 5, 4],
        14,
        &[2, -1],
        &[2, 2, -2, -1],
        &[5, -2],
        true,
        Some((-1, 3)),
    );
    assert_eq!(result.raw_total, i128::from(expected.raw_total));
    assert_eq!(result.net_modifier, i128::from(expected.net_modifier));
    assert_eq!(result.raw_advantage, i128::from(expected.raw_advantage));
    assert_eq!(result.advantage_state.value(), expected.advantage_state);
    assert_eq!(
        result.advantage_modifier,
        i128::from(expected.advantage_modifier)
    );
    assert_eq!(result.advantage_shift, i128::from(expected.advantage_shift));
    assert_eq!(result.modified_total, i128::from(expected.modified_total));
    assert_eq!(result.matching_face, expected.matching_face);
    assert_eq!(result.initial_tier.number(), expected.initial_tier);
    assert_eq!(
        result.independent_shift,
        i128::from(expected.independent_shift)
    );
    assert_eq!(result.combined_shift, i128::from(expected.combined_shift));
    assert_eq!(result.limited_shift, i128::from(expected.limited_shift));
    assert_eq!(result.applied_shift, i128::from(expected.applied_shift));
    assert_eq!(result.final_roller_tier.number(), expected.final_tier);
    assert_eq!(result.tier_index.as_u8(), expected.tier_index);
    assert_eq!(
        result.effective_critical_tier,
        expected.effective_critical_tier
    );
    assert_eq!(result.final_success, expected.final_success);
}
