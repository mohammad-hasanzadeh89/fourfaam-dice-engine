use fourfaam_dice_engine::{
    Budget, DiceEngine, Error, InputError, Limits, NumericFaces, RawU64Rng, WeightedFace,
    WeightedFaces, dice,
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
fn d1_and_d32_cover_degenerate_and_boundary_faces() {
    let mut provider = ScriptedProvider::new(&[0, u64::MAX]);
    let mut budget = Budget::default();
    let d1 = dice::roll_dice_with_budget(&mut provider, 3, 1, &mut budget).unwrap();
    assert_eq!(d1.values(), &[1, 1, 1]);
    assert_eq!(d1.total(), 3);
    assert_eq!(provider.calls, 0);
    assert_eq!(budget.usage().logical_draws, 3);
    assert_eq!(budget.usage().raw_rng_calls, 0);

    let d32 = dice::roll_dice_with_budget(&mut provider, 2, 32, &mut budget).unwrap();
    assert_eq!(d32.values(), &[1, 32]);
    assert_eq!(d32.total(), 33);
    assert_eq!(provider.calls, 2);
    assert_eq!(budget.usage().logical_draws, 5);
    assert_eq!(budget.usage().raw_rng_calls, 2);
}

#[test]
fn maximum_sided_rolls_keep_u64_faces_and_exact_u128_total() {
    let mut provider = ScriptedProvider::new(&[u64::MAX, u64::MAX]);
    let result = dice::roll_dice(&mut provider, 2, u64::MAX).unwrap();
    assert_eq!(result.values(), &[u64::MAX, u64::MAX]);
    assert_eq!(result.sides(), u64::MAX);
    assert_eq!(result.total(), u128::from(u64::MAX) * 2);
}

#[test]
fn invalid_sides_count_and_known_draw_limits_do_not_consume_rng() {
    let mut provider = ScriptedProvider::new(&[99]);
    assert!(matches!(
        dice::roll_die(&mut provider, 0),
        Err(Error::InvalidInput {
            field: "sides",
            reason: InputError::MustBePositive,
        })
    ));
    assert!(matches!(
        dice::roll_dice(&mut provider, 0, 6),
        Err(Error::InvalidInput {
            field: "count",
            reason: InputError::MustBePositive,
        })
    ));

    let limits = Limits {
        max_logical_draws: Some(1),
        ..Limits::default()
    };
    assert!(matches!(
        dice::roll_dice_with_limits(&mut provider, 2, 6, limits),
        Err(Error::LimitExceeded { .. })
    ));
    assert_eq!(provider.calls, 0);
}

#[test]
fn standard_custom_and_weighted_bulk_rolls_preflight_minimum_raw_calls() {
    let limits = Limits {
        max_raw_rng_calls: Some(2),
        ..Limits::default()
    };
    let mut budget = Budget::new(limits);
    let mut provider = ScriptedProvider::new(&[99]);
    budget.next_raw_u64(&mut provider).unwrap();
    let before = budget.usage();

    let error = dice::roll_dice_with_budget(&mut provider, 2, 6, &mut budget).unwrap_err();
    assert_eq!(
        error,
        Error::LimitExceeded {
            resource: fourfaam_dice_engine::ResourceLimit::RawRngCalls,
            limit: 2,
            attempted: 3,
        }
    );
    assert_eq!(provider.calls, 1);
    assert_eq!(budget.usage(), before);

    let custom_faces = NumericFaces::new(vec![1, 2], Limits::default()).unwrap();
    assert_eq!(
        dice::roll_numeric_faces_with_budget(&mut provider, 2, &custom_faces, &mut budget)
            .unwrap_err(),
        error
    );
    assert_eq!(provider.calls, 1);
    assert_eq!(budget.usage(), before);

    let weighted_faces = WeightedFaces::new(
        vec![
            WeightedFace::new("one", 1).unwrap(),
            WeightedFace::new("two", 1).unwrap(),
        ],
        Limits::default(),
    )
    .unwrap();
    assert_eq!(
        fourfaam_dice_engine::random::roll_weighted_with_budget(
            &mut provider,
            2,
            &weighted_faces,
            &mut budget,
        )
        .unwrap_err(),
        error
    );
    assert_eq!(provider.calls, 1);
    assert_eq!(budget.usage(), before);
}

#[test]
fn numeric_custom_faces_keep_duplicate_positions_and_signed_exact_total() {
    let faces = NumericFaces::new(vec![7, -2, 7], Limits::default()).unwrap();
    assert_eq!(faces.values(), &[7, -2, 7]);
    let mut provider = ScriptedProvider::new(&[u64::MAX, 1]);
    let roll = dice::roll_numeric_faces(&mut provider, 2, &faces).unwrap();
    assert_eq!(roll.face_indices(), &[2, 0]);
    assert_eq!(roll.values(), &[7, 7]);
    assert_eq!(roll.total(), 14);

    let negative_faces = NumericFaces::new(vec![i64::MIN, i64::MAX], Limits::default()).unwrap();
    let mut provider = ScriptedProvider::new(&[0]);
    let negative = dice::roll_numeric_faces(&mut provider, 1, &negative_faces).unwrap();
    assert_eq!(negative.values(), &[i64::MIN]);
    assert_eq!(negative.total(), i128::from(i64::MIN));
}

#[test]
fn custom_face_definition_and_budget_limits_are_validated_without_rng() {
    assert!(matches!(
        NumericFaces::new(Vec::new(), Limits::default()),
        Err(Error::InvalidInput {
            field: "faces",
            reason: InputError::MustNotBeEmpty,
        })
    ));
    let limits = Limits {
        max_face_list_len: Some(1),
        ..Limits::default()
    };
    assert!(matches!(
        NumericFaces::new(vec![1, 2], limits),
        Err(Error::LimitExceeded { .. })
    ));

    let faces = NumericFaces::new(vec![1, 2], Limits::default()).unwrap();
    let limits = Limits {
        max_work_units: Some(2),
        ..Limits::default()
    };
    let mut provider = ScriptedProvider::new(&[u64::MAX]);
    assert!(matches!(
        dice::roll_numeric_faces_with_limits(&mut provider, 1, &faces, limits),
        Err(Error::LimitExceeded { .. })
    ));
    assert_eq!(provider.calls, 0);
}

#[test]
fn weighted_faces_preserve_symbolic_payloads_and_checked_positive_weights() {
    assert!(matches!(
        WeightedFace::new("zero", 0),
        Err(Error::InvalidInput {
            field: "weight",
            reason: InputError::MustBePositive,
        })
    ));
    let overflow = vec![
        WeightedFace::new("a", u64::MAX).unwrap(),
        WeightedFace::new("b", 1).unwrap(),
    ];
    assert!(matches!(
        WeightedFaces::new(overflow, Limits::default()),
        Err(Error::ArithmeticOverflow { .. })
    ));

    let faces = WeightedFaces::new(
        vec![
            WeightedFace::new("copper", 1).unwrap(),
            WeightedFace::new("silver", 3).unwrap(),
        ],
        Limits::default(),
    )
    .unwrap();
    assert_eq!(faces.total_weight(), 4);
    assert_eq!(faces.face(0), Some(&"copper"));
    let mut provider = ScriptedProvider::new(&[u64::MAX, 0]);
    let mut engine = DiceEngine::new(&mut provider);
    let roll = engine.roll_weighted(2, &faces).unwrap();
    assert_eq!(roll.face_indices(), &[1, 0]);
    assert_eq!(roll.face_at(&faces, 0), Some(&"silver"));
    assert_eq!(roll.face_at(&faces, 1), Some(&"copper"));
}

#[test]
fn degenerate_custom_and_weighted_rolls_need_no_raw_calls() {
    let raw_zero_limits = Limits {
        max_raw_rng_calls: Some(0),
        ..Limits::default()
    };
    let numeric_faces = NumericFaces::new(vec![9], Limits::default()).unwrap();
    let mut provider = ScriptedProvider::new(&[]);
    let mut budget = Budget::new(raw_zero_limits);
    let numeric =
        dice::roll_numeric_faces_with_budget(&mut provider, 2, &numeric_faces, &mut budget)
            .unwrap();
    assert_eq!(numeric.values(), &[9, 9]);
    assert_eq!(budget.usage().raw_rng_calls, 0);
    assert_eq!(provider.calls, 0);

    let faces = WeightedFaces::new(
        vec![WeightedFace::new("only", u64::MAX).unwrap()],
        Limits::default(),
    )
    .unwrap();
    let mut provider = ScriptedProvider::new(&[]);
    let mut budget = Budget::new(raw_zero_limits);
    let result = fourfaam_dice_engine::random::roll_weighted_with_budget(
        &mut provider,
        2,
        &faces,
        &mut budget,
    )
    .unwrap();
    assert_eq!(result.face_indices(), &[0, 0]);
    assert_eq!(budget.usage().logical_draws, 2);
    assert_eq!(budget.usage().raw_rng_calls, 0);
    assert_eq!(provider.calls, 0);
}
