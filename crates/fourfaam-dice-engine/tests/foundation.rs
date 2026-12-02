use fourfaam_dice_engine::{
    Budget, BudgetUsage, Error, InputError, Limits, RawU64Rng, ResourceLimit,
};

#[derive(Debug)]
struct ScriptedProvider {
    values: Vec<u64>,
    index: usize,
    calls: usize,
}

impl ScriptedProvider {
    fn new(values: &[u64]) -> Self {
        Self {
            values: values.to_vec(),
            index: 0,
            calls: 0,
        }
    }
}

impl RawU64Rng for ScriptedProvider {
    fn next_raw_u64(&mut self) -> u64 {
        let value = self.values[self.index];
        self.index += 1;
        self.calls += 1;
        value
    }
}

#[test]
fn raw_calls_and_logical_draws_are_counted_separately() {
    let mut budget = Budget::default();
    let mut provider = ScriptedProvider::new(&[u64::MAX, 17]);

    budget.begin_draw().unwrap();
    assert_eq!(budget.next_raw_u64(&mut provider).unwrap(), u64::MAX);
    // A sampler retry after rejecting the first candidate is another raw call,
    // not another logical draw.
    assert_eq!(budget.next_raw_u64(&mut provider).unwrap(), 17);

    assert_eq!(budget.usage().logical_draws, 1);
    assert_eq!(budget.usage().raw_rng_calls, 2);
    assert_eq!(provider.calls, 2);
}

#[test]
fn raw_call_limit_is_checked_before_provider_access_and_is_not_rolled_back() {
    let limits = Limits {
        max_raw_rng_calls: Some(1),
        ..Limits::unlimited()
    };
    let mut budget = Budget::new(limits);
    let mut provider = ScriptedProvider::new(&[23, 24]);

    assert_eq!(budget.next_raw_u64(&mut provider).unwrap(), 23);
    let error = budget.next_raw_u64(&mut provider).unwrap_err();

    assert_eq!(
        error,
        Error::LimitExceeded {
            resource: ResourceLimit::RawRngCalls,
            limit: 1,
            attempted: 2,
        }
    );
    assert_eq!(provider.calls, 1);
    assert_eq!(budget.usage().raw_rng_calls, 1);
}

#[test]
fn logical_draw_and_work_limits_have_independent_checked_boundaries() {
    let limits = Limits {
        max_logical_draws: Some(1),
        max_work_units: Some(3),
        ..Limits::unlimited()
    };
    let mut budget = Budget::new(limits);
    budget.begin_draw().unwrap();
    assert_eq!(
        budget.begin_draw().unwrap_err(),
        Error::LimitExceeded {
            resource: ResourceLimit::LogicalDraws,
            limit: 1,
            attempted: 2,
        }
    );

    budget.charge_work(2).unwrap();
    assert_eq!(
        budget.charge_work(2).unwrap_err(),
        Error::LimitExceeded {
            resource: ResourceLimit::WorkUnits,
            limit: 3,
            attempted: 4,
        }
    );
    assert_eq!(
        budget.usage(),
        BudgetUsage {
            work_units: 2,
            logical_draws: 1,
            raw_rng_calls: 0,
        }
    );
}

#[test]
fn checked_counters_report_overflow_without_mutating_usage() {
    let mut budget = Budget::new(Limits::unlimited());
    budget.charge_work(u64::MAX).unwrap();

    let error = budget.charge_work(1).unwrap_err();
    assert!(matches!(
        error,
        Error::ArithmeticOverflow {
            counter: Some(fourfaam_dice_engine::CounterKind::WorkUnits),
            ..
        }
    ));
    assert_eq!(budget.usage().work_units, u64::MAX);
}

#[test]
fn sides_keep_full_positive_u64_range_and_face_lists_are_bounded() {
    let limits = Limits::default();
    limits.validate_sides(1).unwrap();
    limits.validate_sides(u64::MAX).unwrap();
    assert_eq!(
        limits.validate_sides(0).unwrap_err(),
        Error::InvalidInput {
            field: "sides",
            reason: InputError::MustBePositive,
        }
    );
    assert_eq!(
        limits.validate_face_list_len(0).unwrap_err(),
        Error::InvalidInput {
            field: "faces",
            reason: InputError::MustNotBeEmpty,
        }
    );
    limits.validate_face_list_len(100_000).unwrap();
    assert_eq!(
        limits.validate_face_list_len(100_001).unwrap_err(),
        Error::LimitExceeded {
            resource: ResourceLimit::FaceListLength,
            limit: 100_000,
            attempted: 100_001,
        }
    );

    let restrictive = Limits {
        max_die_sides: Some(i64::MAX as u64),
        ..Limits::default()
    };
    assert_eq!(
        restrictive.validate_sides(i64::MAX as u64 + 1).unwrap_err(),
        Error::LimitExceeded {
            resource: ResourceLimit::DieSides,
            limit: i64::MAX as u64,
            attempted: i64::MAX as u64 + 1,
        }
    );
}

#[cfg(feature = "chacha8")]
#[test]
fn rand_core_adapter_preserves_provider_sequence_and_supports_borrowing() {
    use fourfaam_dice_engine::RandCoreAdapter;
    use rand_chacha::ChaCha8Rng;
    use rand_core::{RngCore, SeedableRng};

    let seed = 0x4f_61_61_6d;
    let mut expected = ChaCha8Rng::seed_from_u64(seed);
    let expected_first = expected.next_u64();
    let expected_second = expected.next_u64();

    let mut externally_owned = ChaCha8Rng::seed_from_u64(seed);
    {
        let mut adapter = RandCoreAdapter::new(&mut externally_owned);
        assert_eq!(adapter.next_raw_u64(), expected_first);
    }
    assert_eq!(externally_owned.next_u64(), expected_second);
}

#[test]
fn errors_have_stable_structured_display() {
    let error = Error::LimitExceeded {
        resource: ResourceLimit::RawRngCalls,
        limit: 4,
        attempted: 5,
    };
    assert_eq!(
        error.to_string(),
        "RawRngCalls limit 4 would be exceeded (attempted 5)"
    );
}
