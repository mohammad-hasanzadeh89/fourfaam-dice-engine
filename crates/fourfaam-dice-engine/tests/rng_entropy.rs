#![cfg(feature = "entropy")]

use fourfaam_dice_engine::rng::{EntropyErrorKind, Seed256};

#[cfg(feature = "chacha8")]
#[test]
fn entropy_seeded_chacha_exposes_seed_for_deterministic_replay() {
    use fourfaam_dice_engine::rng::{ChaCha8Rng, RawU64Rng};

    let mut entropy_rng = match ChaCha8Rng::from_entropy() {
        Ok(rng) => rng,
        Err(error) => panic!("configured operating-system entropy failed: {error}"),
    };
    let mut replay_rng = ChaCha8Rng::from_seed(entropy_rng.seed());
    for _ in 0..8 {
        assert_eq!(entropy_rng.next_raw_u64(), replay_rng.next_raw_u64());
    }
}

#[test]
fn host_entropy_returns_recordable_raw_seed_bytes() {
    let seed = match Seed256::from_entropy() {
        Ok(seed) => seed,
        Err(error) => {
            assert_eq!(error.kind(), EntropyErrorKind::OsRandomUnavailable);
            panic!("configured operating-system entropy failed: {error}");
        }
    };
    let recorded = seed.into_bytes();
    let replay_seed = Seed256::from_bytes(recorded);
    assert_eq!(replay_seed.as_bytes(), &recorded);

    #[cfg(feature = "chacha8")]
    {
        use fourfaam_dice_engine::rng::{ChaCha8Rng, RawU64Rng};

        let mut original = ChaCha8Rng::from_seed(seed);
        let mut replay = ChaCha8Rng::from_seed(replay_seed);
        for _ in 0..8 {
            assert_eq!(original.next_raw_u64(), replay.next_raw_u64());
        }
    }
}
