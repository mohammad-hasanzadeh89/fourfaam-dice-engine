#![cfg(feature = "chacha8")]

use fourfaam_dice_engine::rng::{ChaCha8Rng, RawU64Rng, RngSnapshot, Seed256, SnapshotError};
use rand_core::{RngCore, SeedableRng};

const WORD_POSITION_PERIOD: u128 = 1_u128 << 68;

fn seed() -> Seed256 {
    Seed256::from_bytes(core::array::from_fn(|index| (index as u8).wrapping_mul(13)))
}

#[test]
fn raw_calls_match_one_rand_core_next_u64_and_advance_two_words() {
    let raw_seed = seed();
    let mut actual = ChaCha8Rng::with_stream(raw_seed, 17);
    let mut expected = rand_chacha::ChaCha8Rng::from_seed(*raw_seed.as_bytes());
    expected.set_stream(17);

    for expected_position in [2, 4, 6, 8, 10] {
        assert_eq!(actual.next_raw_u64(), expected.next_u64());
        assert_eq!(actual.word_position(), expected_position);
    }
    assert_eq!(actual.stream_id(), 17);
}

#[cfg(feature = "seed-derivation")]
#[test]
fn typed_seed_shortcuts_match_raw_seed_construction() {
    let mut integer_shortcut = ChaCha8Rng::from_u64(u64::MAX);
    let mut integer_raw = ChaCha8Rng::from_seed(Seed256::from_u64(u64::MAX));
    let mut string_shortcut = ChaCha8Rng::from_utf8("campaign\u{1f3b2}");
    let mut string_raw = ChaCha8Rng::from_seed(Seed256::from_utf8("campaign\u{1f3b2}"));

    for _ in 0..8 {
        assert_eq!(integer_shortcut.next_raw_u64(), integer_raw.next_raw_u64());
        assert_eq!(string_shortcut.next_raw_u64(), string_raw.next_raw_u64());
    }
}

#[test]
fn numeric_stream_selection_is_independent_and_repeatable() {
    let raw_seed = seed();
    let mut stream_a = ChaCha8Rng::with_stream(raw_seed, 0);
    let mut stream_b = ChaCha8Rng::with_stream(raw_seed, u64::MAX);
    let mut stream_a_again = ChaCha8Rng::with_stream(raw_seed, 0);

    let a = stream_a.next_raw_u64();
    let b = stream_b.next_raw_u64();
    assert_eq!(a, stream_a_again.next_raw_u64());
    assert_ne!(a, b);
    assert_eq!(stream_b.stream_id(), u64::MAX);
}

#[test]
fn snapshot_restore_continues_exactly_on_the_same_stream() {
    let mut rng = ChaCha8Rng::with_stream(seed(), 901);
    for _ in 0..19 {
        let _ = rng.next_raw_u64();
    }
    let snapshot = rng.snapshot();
    snapshot.validate().unwrap();
    assert_eq!(snapshot.stream, 901);
    assert_eq!(snapshot.word_position, 38);

    let mut restored = ChaCha8Rng::restore(&snapshot).unwrap();
    for _ in 0..64 {
        assert_eq!(rng.next_raw_u64(), restored.next_raw_u64());
        assert_eq!(rng.snapshot(), restored.snapshot());
    }
}

#[test]
fn snapshot_restore_supports_odd_positions_and_counter_wrap() {
    let mut snapshot = ChaCha8Rng::from_seed(seed()).snapshot();
    snapshot.word_position = 7;
    let mut at_odd_position = ChaCha8Rng::restore(&snapshot).unwrap();
    assert_eq!(at_odd_position.word_position(), 7);
    let _ = at_odd_position.next_raw_u64();
    assert_eq!(at_odd_position.word_position(), 9);

    snapshot.word_position = WORD_POSITION_PERIOD - 2;
    let mut before_wrap = ChaCha8Rng::restore(&snapshot).unwrap();
    let _ = before_wrap.next_raw_u64();
    assert_eq!(before_wrap.word_position(), 0);

    snapshot.word_position = WORD_POSITION_PERIOD - 1;
    let mut at_last_word = ChaCha8Rng::restore(&snapshot).unwrap();
    let _ = at_last_word.next_raw_u64();
    assert_eq!(at_last_word.word_position(), 1);
}

#[test]
fn unsupported_snapshot_versions_and_corrupt_positions_are_rejected() {
    let original = ChaCha8Rng::from_seed(seed()).snapshot();

    let mut snapshot = original.clone();
    snapshot.schema_version = original.schema_version + 1;
    assert_eq!(
        ChaCha8Rng::restore(&snapshot).unwrap_err(),
        SnapshotError::UnsupportedSchemaVersion {
            found: original.schema_version + 1,
            supported: original.schema_version,
        }
    );

    let mut snapshot = original.clone();
    snapshot.rng_version = original.rng_version + 1;
    assert_eq!(
        snapshot.validate().unwrap_err(),
        SnapshotError::UnsupportedRngVersion {
            found: original.rng_version + 1,
            supported: original.rng_version,
        }
    );

    let mut snapshot = original.clone();
    snapshot.sampling_version = original.sampling_version + 1;
    assert_eq!(
        snapshot.validate().unwrap_err(),
        SnapshotError::UnsupportedSamplingVersion {
            found: original.sampling_version + 1,
            supported: original.sampling_version,
        }
    );

    let mut snapshot = original;
    snapshot.word_position = WORD_POSITION_PERIOD;
    assert_eq!(
        ChaCha8Rng::restore(&snapshot).unwrap_err(),
        SnapshotError::InvalidWordPosition {
            found: WORD_POSITION_PERIOD,
            exclusive_limit: WORD_POSITION_PERIOD,
        }
    );
}

#[test]
fn snapshot_value_is_engine_owned_typed_data_not_the_provider_object() {
    let snapshot: RngSnapshot = ChaCha8Rng::with_stream(seed(), 3).snapshot();
    assert_eq!(snapshot.stream, 3);
    assert_eq!(snapshot.seed, seed());
}
