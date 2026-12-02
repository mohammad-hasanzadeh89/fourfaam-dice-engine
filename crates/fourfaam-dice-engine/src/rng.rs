//! Minimal raw-u64 provider interface and adapter for `rand_core` providers.

/// A provider of raw 64-bit words for deterministic sampling.
///
/// Implementations must return one raw word per call and must not perform
/// engine-level range reduction. The engine's future samplers own all
/// rejection mapping and versioned consumption rules. BYOR determinism is
/// conditional on the provider returning the same sequence of words.
pub trait RawU64Rng {
    /// Return the next raw word from this provider.
    fn next_raw_u64(&mut self) -> u64;
}

impl<T: RawU64Rng + ?Sized> RawU64Rng for &mut T {
    fn next_raw_u64(&mut self) -> u64 {
        (**self).next_raw_u64()
    }
}

/// Adapts a standard-compatible [`rand_core::RngCore`] provider to [`RawU64Rng`].
///
/// This adapter only calls `RngCore::next_u64`; it does not require the engine
/// to own the provider, since `R` may itself be `&mut Provider`. It adds no
/// seeding, cloning, serialization, stream, or cryptographic requirements.
#[derive(Debug)]
pub struct RandCoreAdapter<R> {
    inner: R,
}

impl<R> RandCoreAdapter<R> {
    /// Wrap a `rand_core` provider or a mutable borrow of one.
    #[must_use]
    pub const fn new(inner: R) -> Self {
        Self { inner }
    }

    /// Borrow the wrapped provider.
    #[must_use]
    pub const fn inner(&self) -> &R {
        &self.inner
    }

    /// Mutably borrow the wrapped provider.
    #[must_use]
    pub const fn inner_mut(&mut self) -> &mut R {
        &mut self.inner
    }

    /// Return the wrapped provider.
    #[must_use]
    pub fn into_inner(self) -> R {
        self.inner
    }
}

impl<R: rand_core::RngCore> RawU64Rng for RandCoreAdapter<R> {
    fn next_raw_u64(&mut self) -> u64 {
        rand_core::RngCore::next_u64(&mut self.inner)
    }
}
