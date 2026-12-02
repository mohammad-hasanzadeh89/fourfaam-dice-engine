//! Optional ChaCha8 raw-word provider and portable state snapshot.

use rand_core::{RngCore, SeedableRng};

use super::Seed256;
use crate::rng::RawU64Rng;

mod snapshot;
pub use snapshot::{RngSnapshot, SnapshotError};

/// The built-in ChaCha8 raw-u64 provider.
///
/// This is a deterministic game RNG, not a cryptographic security API. It
/// consumes exactly one `rand_core::RngCore::next_u64` call per
/// [`RawU64Rng::next_raw_u64`] call. In `rand_chacha` 0.9, each such call
/// advances two 32-bit words. Its implementation state is represented by the
/// seed, numeric stream, and 32-bit-word position in [`RngSnapshot`].
#[derive(Debug)]
pub struct ChaCha8Rng {
    seed: Seed256,
    stream: u64,
    inner: rand_chacha::ChaCha8Rng,
}

impl ChaCha8Rng {
    /// Construct a ChaCha8 provider on numeric stream zero from a raw seed.
    #[must_use]
    pub fn from_seed(seed: Seed256) -> Self {
        Self::with_stream(seed, 0)
    }

    /// Construct a ChaCha8 provider from a raw seed and numeric stream ID.
    ///
    /// A stream ID selects a ChaCha nonce/counter sequence for the same key; it
    /// is independent of seed derivation and is not a named child seed.
    #[must_use]
    pub fn with_stream(seed: Seed256, stream: u64) -> Self {
        let mut inner = rand_chacha::ChaCha8Rng::from_seed(*seed.as_bytes());
        inner.set_stream(stream);
        Self {
            seed,
            stream,
            inner,
        }
    }

    /// Construct a provider from a canonically derived integer seed on stream
    /// zero.
    #[cfg(feature = "seed-derivation")]
    #[must_use]
    pub fn from_u64(value: u64) -> Self {
        Self::from_seed(Seed256::from_u64(value))
    }

    /// Construct a provider from a canonically derived UTF-8 string seed on
    /// stream zero.
    #[cfg(feature = "seed-derivation")]
    #[must_use]
    pub fn from_utf8(value: &str) -> Self {
        Self::from_seed(Seed256::from_utf8(value))
    }

    /// Obtain an entropy-seeded provider on stream zero.
    ///
    /// The entropy operation returns and stores the generated raw seed in the
    /// provider; use [`Self::seed`] to record it for later deterministic replay.
    #[cfg(feature = "entropy")]
    pub fn from_entropy() -> Result<Self, super::EntropyError> {
        Seed256::from_entropy().map(Self::from_seed)
    }

    /// Return the raw 256-bit seed used by this provider.
    #[must_use]
    pub const fn seed(&self) -> Seed256 {
        self.seed
    }

    /// Return this provider's numeric ChaCha stream identifier.
    #[must_use]
    pub const fn stream_id(&self) -> u64 {
        self.stream
    }

    /// Return the current position in 32-bit words within this stream.
    ///
    /// The position wraps at `2^68` words, matching ChaCha8's 64-bit block
    /// counter and 16 32-bit words per block. A raw-u64 call advances two
    /// 32-bit words modulo that period.
    #[must_use]
    pub fn word_position(&self) -> u128 {
        self.inner.get_word_pos()
    }

    /// Capture the current portable engine-owned state.
    #[must_use]
    pub fn snapshot(&self) -> RngSnapshot {
        RngSnapshot::capture(self)
    }

    /// Restore a ChaCha8 provider from a typed snapshot after validating every
    /// deterministic contract version and the word-position boundary.
    pub fn restore(snapshot: &RngSnapshot) -> Result<Self, SnapshotError> {
        snapshot.validate()?;

        let mut inner = rand_chacha::ChaCha8Rng::from_seed(*snapshot.seed.as_bytes());
        inner.set_stream(snapshot.stream);
        inner.set_word_pos(snapshot.word_position);
        Ok(Self {
            seed: snapshot.seed,
            stream: snapshot.stream,
            inner,
        })
    }
}

impl RawU64Rng for ChaCha8Rng {
    fn next_raw_u64(&mut self) -> u64 {
        // One provider call maps exactly to one rand_core next_u64 call; no
        // range reduction or buffering is added at the engine boundary.
        self.inner.next_u64()
    }
}
