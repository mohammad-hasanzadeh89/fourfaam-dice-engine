use fourfaam_dice_engine::{
    Budget, Error, InputError, Limits, RawU64Rng, WeightedFace, WeightedFaces, random,
};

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
fn signed_and_unsigned_inclusive_ranges_cover_full_width_boundaries() {
    let mut provider = ScriptedProvider::new(&[u64::MAX, 0, u64::MAX]);
    assert_eq!(
        random::range_inclusive(&mut provider, i64::MIN, i64::MAX).unwrap(),
        i64::MAX
    );
    assert_eq!(
        random::range_u64_inclusive(&mut provider, 0, u64::MAX).unwrap(),
        0
    );
    assert_eq!(
        random::range_u64_inclusive(&mut provider, 0, u64::MAX).unwrap(),
        u64::MAX
    );
    assert_eq!(provider.calls, 3);
}

#[test]
fn singleton_ranges_and_exact_chance_endpoints_are_zero_rng() {
    let mut provider = ScriptedProvider::new(&[]);
    let mut budget = Budget::default();
    assert_eq!(
        random::range_inclusive_with_budget(&mut provider, -4, -4, &mut budget).unwrap(),
        -4
    );
    assert!(!random::chance_with_budget(&mut provider, 0, 5, &mut budget).unwrap());
    assert!(random::chance_with_budget(&mut provider, 5, 5, &mut budget).unwrap());
    assert_eq!(budget.usage().logical_draws, 3);
    assert_eq!(budget.usage().raw_rng_calls, 0);
    assert_eq!(provider.calls, 0);
}

#[test]
fn invalid_ranges_and_chance_ratios_do_not_consume_rng() {
    let mut provider = ScriptedProvider::new(&[1]);
    assert_eq!(
        random::range_inclusive(&mut provider, 2, 1).unwrap_err(),
        Error::InvalidInput {
            field: "range",
            reason: InputError::RangeStartExceedsEnd,
        }
    );
    assert!(matches!(
        random::chance(&mut provider, 1, 0),
        Err(Error::InvalidInput {
            field: "denominator",
            reason: InputError::MustBePositive,
        })
    ));
    assert!(matches!(
        random::chance(&mut provider, 2, 1),
        Err(Error::InvalidInput {
            field: "numerator",
            reason: InputError::MustNotExceed("denominator"),
        })
    ));
    assert_eq!(provider.calls, 0);
}

#[test]
fn chance_uses_exact_uniform_ticket_and_shared_rejection_accounting() {
    let mut provider = ScriptedProvider::new(&[1]);
    let mut budget = Budget::default();
    assert!(random::chance_with_budget(&mut provider, 1, 3, &mut budget).unwrap());
    assert_eq!(provider.calls, 1);
    assert_eq!(budget.usage().logical_draws, 1);
    assert_eq!(budget.usage().raw_rng_calls, 1);
}

#[test]
fn raw_minimums_for_interior_chance_range_choice_and_weighted_choice_preflight() {
    let limits = Limits {
        max_raw_rng_calls: Some(0),
        ..Limits::default()
    };
    let mut budget = Budget::new(limits);
    let mut provider = ScriptedProvider::new(&[42]);
    let before = budget.usage();
    let expected_error = Error::LimitExceeded {
        resource: fourfaam_dice_engine::ResourceLimit::RawRngCalls,
        limit: 0,
        attempted: 1,
    };

    assert_eq!(
        random::range_inclusive_with_budget(&mut provider, -1, 1, &mut budget).unwrap_err(),
        expected_error
    );
    assert_eq!(
        random::choose_index_with_budget(&mut provider, &[1, 2], &mut budget).unwrap_err(),
        expected_error
    );
    assert_eq!(
        random::chance_with_budget(&mut provider, 1, 2, &mut budget).unwrap_err(),
        expected_error
    );
    let faces = WeightedFaces::new(
        vec![
            WeightedFace::new("first", 1).unwrap(),
            WeightedFace::new("second", 1).unwrap(),
        ],
        Limits::default(),
    )
    .unwrap();
    assert_eq!(
        random::weighted_choose_index_with_budget(&mut provider, &faces, &mut budget).unwrap_err(),
        expected_error
    );

    assert_eq!(provider.calls, 0);
    assert_eq!(budget.usage(), before);
}

#[test]
fn choose_is_uniform_by_position_and_rejects_empty_slices_statically() {
    let values = ["first", "second"];
    let mut provider = ScriptedProvider::new(&[u64::MAX]);
    assert_eq!(random::choose(&mut provider, &values).unwrap(), &"second");

    let mut provider = ScriptedProvider::new(&[]);
    assert!(matches!(
        random::choose_index::<_, u8>(&mut provider, &[]),
        Err(Error::InvalidInput {
            field: "faces",
            reason: InputError::MustNotBeEmpty,
        })
    ));
    assert_eq!(provider.calls, 0);
}

#[test]
fn weighted_choose_maps_ordered_weight_intervals_without_numeric_payloads() {
    let faces = WeightedFaces::new(
        vec![
            WeightedFace::new("tiny", 1).unwrap(),
            WeightedFace::new("large", u64::MAX - 1).unwrap(),
        ],
        Limits::default(),
    )
    .unwrap();
    let mut provider = ScriptedProvider::new(&[u64::MAX]);
    assert_eq!(
        random::weighted_choose(&mut provider, &faces).unwrap(),
        &"large"
    );
    let mut provider = ScriptedProvider::new(&[]);
    let limits = Limits {
        max_raw_rng_calls: Some(0),
        ..Limits::default()
    };
    assert!(matches!(
        random::weighted_choose_index_with_limits(&mut provider, &faces, limits),
        Err(Error::LimitExceeded {
            resource: fourfaam_dice_engine::ResourceLimit::RawRngCalls,
            limit: 0,
            attempted: 1,
        })
    ));
    assert_eq!(provider.calls, 0);
}

#[test]
fn fisher_yates_uses_descending_indices_and_static_limits_prevent_mutation() {
    let mut provider = ScriptedProvider::new(&[1, u64::MAX]);
    let mut values = [1, 2, 3];
    random::shuffle(&mut provider, &mut values).unwrap();
    assert_eq!(values, [3, 2, 1]);
    assert_eq!(provider.calls, 2);

    let mut provider = ScriptedProvider::new(&[0]);
    let mut values = [1, 2, 3, 4];
    let limits = Limits {
        max_logical_draws: Some(2),
        ..Limits::default()
    };
    assert!(matches!(
        random::shuffle_with_limits(&mut provider, &mut values, limits),
        Err(Error::LimitExceeded { .. })
    ));
    assert_eq!(values, [1, 2, 3, 4]);
    assert_eq!(provider.calls, 0);
}

#[test]
fn raw_minimum_shuffle_preflight_prevents_rng_and_slice_advancement() {
    let limits = Limits {
        max_raw_rng_calls: Some(1),
        ..Limits::default()
    };
    let mut provider = ScriptedProvider::new(&[42]);
    let mut values = [1, 2, 3, 4];
    let mut budget = Budget::new(limits);
    let before = budget.usage();

    assert_eq!(
        random::shuffle_with_budget(&mut provider, &mut values, &mut budget).unwrap_err(),
        Error::LimitExceeded {
            resource: fourfaam_dice_engine::ResourceLimit::RawRngCalls,
            limit: 1,
            attempted: 3,
        }
    );
    assert_eq!(values, [1, 2, 3, 4]);
    assert_eq!(provider.calls, 0);
    assert_eq!(budget.usage(), before);
}

#[test]
fn runtime_shuffle_rejection_keeps_prior_swaps_and_does_not_apply_current_swap() {
    let limits = Limits {
        // Three calls meet the static Fisher-Yates minimum for four items;
        // the extra rejection on the second, non-power-of-two bound exhausts it.
        max_raw_rng_calls: Some(3),
        ..Limits::default()
    };
    let mut provider = ScriptedProvider::new(&[1_u64 << 62, 0, 1_u64 << 63]);
    let mut values = [1, 2, 3, 4];
    let mut budget = Budget::new(limits);

    assert_eq!(
        random::shuffle_with_budget(&mut provider, &mut values, &mut budget).unwrap_err(),
        Error::LimitExceeded {
            resource: fourfaam_dice_engine::ResourceLimit::RawRngCalls,
            limit: 3,
            attempted: 4,
        }
    );
    // upper=3 selects index 1; upper=2 rejects 0, then selects index 1.
    // The failed upper=1 decision never swaps.
    assert_eq!(values, [1, 3, 4, 2]);
    assert_eq!(provider.calls, 3);
    assert_eq!(budget.usage().logical_draws, 2);
    assert_eq!(budget.usage().raw_rng_calls, 3);
    assert_eq!(budget.usage().work_units, 3);
}

#[test]
fn empty_and_singleton_shuffles_are_no_ops_without_draws() {
    let mut provider = ScriptedProvider::new(&[]);
    let mut empty: [u8; 0] = [];
    random::shuffle(&mut provider, &mut empty).unwrap();
    let mut singleton = [42];
    random::shuffle(&mut provider, &mut singleton).unwrap();
    assert_eq!(singleton, [42]);
    assert_eq!(provider.calls, 0);
}
