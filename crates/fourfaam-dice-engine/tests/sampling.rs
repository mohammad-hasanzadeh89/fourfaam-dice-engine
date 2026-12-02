use fourfaam_dice_engine::version::DICE_SAMPLING_VERSION;
use fourfaam_dice_engine::{Budget, Error, InputError, Limits, RawU64Rng, sampling};

#[derive(Debug)]
struct ScriptedProvider {
    values: Vec<u64>,
    calls: usize,
}

impl ScriptedProvider {
    fn new(values: &[u64]) -> Self {
        Self {
            values: values.to_vec(),
            calls: 0,
        }
    }
}

impl RawU64Rng for ScriptedProvider {
    fn next_raw_u64(&mut self) -> u64 {
        let value = self.values[self.calls];
        self.calls += 1;
        value
    }
}

#[test]
fn version_one_multiplier_rejection_uses_raw_words_and_one_logical_draw() {
    assert_eq!(DICE_SAMPLING_VERSION, 1);
    let mut provider = ScriptedProvider::new(&[0, 1]);
    let mut budget = Budget::default();

    assert_eq!(
        sampling::sample_below(&mut provider, u128::from(u64::MAX), &mut budget).unwrap(),
        0
    );
    assert_eq!(provider.calls, 2);
    assert_eq!(budget.usage().logical_draws, 1);
    assert_eq!(budget.usage().raw_rng_calls, 2);
    assert_eq!(budget.usage().work_units, 2);
}

#[test]
fn full_raw_word_domain_is_identity_and_bound_one_is_zero_rng() {
    let mut provider = ScriptedProvider::new(&[u64::MAX]);
    let mut budget = Budget::default();
    assert_eq!(
        sampling::sample_below(&mut provider, 1_u128 << 64, &mut budget).unwrap(),
        u128::from(u64::MAX)
    );
    assert_eq!(provider.calls, 1);

    let mut provider = ScriptedProvider::new(&[]);
    let mut budget = Budget::default();
    assert_eq!(
        sampling::sample_below(&mut provider, 1, &mut budget).unwrap(),
        0
    );
    assert_eq!(provider.calls, 0);
    assert_eq!(budget.usage().logical_draws, 1);
    assert_eq!(budget.usage().raw_rng_calls, 0);
    assert_eq!(budget.usage().work_units, 0);
}

#[test]
fn invalid_bounds_are_rejected_before_budget_or_provider_changes() {
    for (bound, reason) in [
        (0, InputError::MustBePositive),
        (1_u128 << 64 | 1, InputError::MustNotExceed("2^64")),
    ] {
        let mut provider = ScriptedProvider::new(&[]);
        let mut budget = Budget::default();
        assert_eq!(
            sampling::sample_below(&mut provider, bound, &mut budget).unwrap_err(),
            Error::InvalidInput {
                field: "upper_exclusive",
                reason,
            }
        );
        assert_eq!(provider.calls, 0);
        assert_eq!(budget.usage().logical_draws, 0);
    }
}

#[test]
fn known_minimum_raw_call_is_preflighted_without_charging_counters() {
    let limits = Limits {
        max_raw_rng_calls: Some(0),
        ..Limits::unlimited()
    };
    let mut budget = Budget::new(limits);
    let mut provider = ScriptedProvider::new(&[42]);

    assert_eq!(
        sampling::sample_below(&mut provider, 2, &mut budget).unwrap_err(),
        Error::LimitExceeded {
            resource: fourfaam_dice_engine::ResourceLimit::RawRngCalls,
            limit: 0,
            attempted: 1,
        }
    );
    assert_eq!(provider.calls, 0);
    assert_eq!(budget.usage().logical_draws, 0);
    assert_eq!(budget.usage().raw_rng_calls, 0);
    assert_eq!(budget.usage().work_units, 0);
}

#[test]
fn raw_call_preflight_accounts_for_existing_usage_without_charging() {
    let limits = Limits {
        max_raw_rng_calls: Some(2),
        ..Limits::unlimited()
    };
    let mut budget = Budget::new(limits);
    let mut provider = ScriptedProvider::new(&[42]);
    budget.next_raw_u64(&mut provider).unwrap();
    let before = budget.usage();

    assert_eq!(
        budget.preflight_raw_calls(2).unwrap_err(),
        Error::LimitExceeded {
            resource: fourfaam_dice_engine::ResourceLimit::RawRngCalls,
            limit: 2,
            attempted: 3,
        }
    );
    assert_eq!(budget.usage(), before);
    assert_eq!(provider.calls, 1);
    budget.preflight_raw_calls(1).unwrap();
}

#[test]
fn rejected_raw_word_is_charged_even_when_the_next_call_hits_its_limit() {
    let limits = Limits {
        max_raw_rng_calls: Some(1),
        ..Limits::unlimited()
    };
    let mut budget = Budget::new(limits);
    let mut provider = ScriptedProvider::new(&[0, 42]);

    assert_eq!(
        sampling::sample_below(&mut provider, u128::from(u64::MAX), &mut budget).unwrap_err(),
        Error::LimitExceeded {
            resource: fourfaam_dice_engine::ResourceLimit::RawRngCalls,
            limit: 1,
            attempted: 2,
        }
    );
    assert_eq!(provider.calls, 1);
    assert_eq!(budget.usage().logical_draws, 1);
    assert_eq!(budget.usage().raw_rng_calls, 1);
    assert_eq!(budget.usage().work_units, 2);
}
