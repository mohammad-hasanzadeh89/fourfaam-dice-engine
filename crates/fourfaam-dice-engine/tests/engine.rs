use fourfaam_dice_engine::{DiceEngine, Limits, RawU64Rng, dice, random};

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
fn stateful_engine_delegates_to_explicit_rng_roll_and_random_implementations() {
    let mut explicit_provider = ScriptedProvider::new(&[1, u64::MAX, 1, u64::MAX]);
    let explicit_roll =
        dice::roll_dice_with_limits(&mut explicit_provider, 2, 6, Limits::default()).unwrap();
    let explicit_range =
        random::range_inclusive_with_limits(&mut explicit_provider, -10, 10, Limits::default())
            .unwrap();

    let provider = ScriptedProvider::new(&[1, u64::MAX, 1, u64::MAX]);
    let mut engine = DiceEngine::with_limits(provider, Limits::default());
    let engine_roll = engine.roll_dice(2, 6).unwrap();
    let engine_range = engine.range_inclusive(-10, 10).unwrap();

    assert_eq!(engine_roll, explicit_roll);
    assert_eq!(engine_range, explicit_range);
    assert_eq!(engine.rng().calls, explicit_provider.calls);
}

#[test]
fn engine_exposes_borrowed_rng_and_can_change_limits_without_global_state() {
    let provider = ScriptedProvider::new(&[u64::MAX]);
    let limits = Limits {
        max_raw_rng_calls: Some(0),
        ..Limits::default()
    };
    let mut engine = DiceEngine::with_limits(provider, limits);
    assert!(engine.roll_die(20).is_err());
    assert_eq!(engine.rng().calls, 0);

    engine.set_limits(Limits::default());
    let roll = engine.roll_die(20).unwrap();
    assert_eq!(roll.values(), &[20]);
    assert_eq!(engine.rng().calls, 1);
    let provider = engine.into_rng();
    assert_eq!(provider.calls, 1);
}

#[test]
fn stateful_chance_choose_and_shuffle_share_public_functional_semantics() {
    let provider = ScriptedProvider::new(&[1, u64::MAX, 1, u64::MAX]);
    let mut engine = DiceEngine::new(provider);
    assert!(engine.chance(1, 3).unwrap());
    assert_eq!(engine.choose_index(&[10, 20]).unwrap(), 1);
    let mut values = [1, 2, 3];
    engine.shuffle(&mut values).unwrap();
    assert_eq!(values, [3, 2, 1]);
    assert_eq!(engine.rng().calls, 4);
}
