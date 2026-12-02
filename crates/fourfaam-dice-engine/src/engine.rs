//! Generic stateful convenience API over the explicit-RNG dice functions.

use crate::dice::{NumericFaces, NumericFacesRoll, NumericRoll, WeightedFaces, WeightedRoll};
use crate::error::Error;
use crate::limits::Limits;
use crate::random;
use crate::rng::RawU64Rng;

/// A stateful façade that owns a raw RNG and delegates each operation to the
/// same explicit-provider implementation used by the functional API.
#[derive(Debug)]
pub struct DiceEngine<R> {
    rng: R,
    limits: Limits,
}

impl<R: RawU64Rng> DiceEngine<R> {
    /// Construct an engine with the default resource limits.
    #[must_use]
    pub fn new(rng: R) -> Self {
        Self {
            rng,
            limits: Limits::default(),
        }
    }

    /// Construct an engine with explicit per-operation resource limits.
    #[must_use]
    pub const fn with_limits(rng: R, limits: Limits) -> Self {
        Self { rng, limits }
    }

    /// Roll a typed request using the engine's limits and its canonical
    /// explicit-RNG implementation.
    ///
    /// This is the stateful counterpart to [`crate::request::roll`] and keeps
    /// the request's associated output and error types. Request-local policy
    /// caps can tighten, but never relax, the engine policy.
    pub fn roll<Q: crate::request::RollRequest>(
        &mut self,
        request: Q,
    ) -> Result<Q::Output, Q::Error> {
        crate::request::roll_with_limits(&mut self.rng, request, self.limits)
    }

    /// Return the policy limits applied to each operation.
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// Replace the policy limits applied to future operations.
    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
    }

    /// Borrow the provider owned by this engine.
    #[must_use]
    pub const fn rng(&self) -> &R {
        &self.rng
    }

    /// Mutably borrow the provider owned by this engine.
    #[must_use]
    pub fn rng_mut(&mut self) -> &mut R {
        &mut self.rng
    }

    /// Consume the engine and return its provider.
    #[must_use]
    pub fn into_rng(self) -> R {
        self.rng
    }

    /// Roll one standard die and retain its exact trace.
    pub fn roll_die(&mut self, sides: u64) -> Result<NumericRoll, Error> {
        crate::dice::roll_die_with_limits(&mut self.rng, sides, self.limits)
    }

    /// Roll several standard dice and retain their exact trace and total.
    pub fn roll_dice(&mut self, count: u64, sides: u64) -> Result<NumericRoll, Error> {
        crate::dice::roll_dice_with_limits(&mut self.rng, count, sides, self.limits)
    }

    /// Roll a validated ordered numeric custom-face definition.
    pub fn roll_numeric_faces(
        &mut self,
        count: u64,
        faces: &NumericFaces,
    ) -> Result<NumericFacesRoll, Error> {
        crate::dice::roll_numeric_faces_with_limits(&mut self.rng, count, faces, self.limits)
    }

    /// Roll a validated weighted face definition, including symbolic values.
    pub fn roll_weighted<T>(
        &mut self,
        count: u64,
        faces: &WeightedFaces<T>,
    ) -> Result<WeightedRoll, Error> {
        random::roll_weighted_with_limits(&mut self.rng, count, faces, self.limits)
    }

    /// Sample uniformly from an inclusive signed integer interval.
    pub fn range_inclusive(&mut self, start: i64, end: i64) -> Result<i64, Error> {
        random::range_inclusive_with_limits(&mut self.rng, start, end, self.limits)
    }

    /// Sample uniformly from an inclusive unsigned integer interval.
    pub fn range_u64_inclusive(&mut self, start: u64, end: u64) -> Result<u64, Error> {
        random::range_u64_inclusive_with_limits(&mut self.rng, start, end, self.limits)
    }

    /// Evaluate an exact rational chance.
    pub fn chance(&mut self, numerator: u64, denominator: u64) -> Result<bool, Error> {
        random::chance_with_limits(&mut self.rng, numerator, denominator, self.limits)
    }

    /// Choose a uniform position from a nonempty slice.
    pub fn choose_index<T>(&mut self, values: &[T]) -> Result<usize, Error> {
        random::choose_index_with_limits(&mut self.rng, values, self.limits)
    }

    /// Choose and borrow a uniform value from a nonempty slice.
    pub fn choose<'a, T>(&mut self, values: &'a [T]) -> Result<&'a T, Error> {
        random::choose_with_limits(&mut self.rng, values, self.limits)
    }

    /// Choose a weighted physical face position.
    pub fn weighted_choose_index<T>(&mut self, faces: &WeightedFaces<T>) -> Result<usize, Error> {
        random::weighted_choose_index_with_limits(&mut self.rng, faces, self.limits)
    }

    /// Choose and borrow the payload of a weighted face.
    pub fn weighted_choose<'a, T>(&mut self, faces: &'a WeightedFaces<T>) -> Result<&'a T, Error> {
        random::weighted_choose_with_limits(&mut self.rng, faces, self.limits)
    }

    /// Shuffle a slice in place using version-1 Fisher–Yates order.
    pub fn shuffle<T>(&mut self, values: &mut [T]) -> Result<(), Error> {
        random::shuffle_with_limits(&mut self.rng, values, self.limits)
    }
}
