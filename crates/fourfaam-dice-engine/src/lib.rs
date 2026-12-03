//! Portable foundations for deterministic dice APIs.
//!
//! This crate deliberately separates the small bring-your-own-RNG contract
//! from optional built-in RNG, seed, entropy, and serialization capabilities.
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod budget;
pub mod dice;
pub mod engine;
pub mod error;
pub mod exact;
#[cfg(feature = "expressions")]
pub mod fdn;
#[cfg(feature = "expressions")]
pub mod fourfaam6;
pub mod limits;
pub mod random;
pub mod request;
pub mod rng;
pub mod sampling;
#[cfg(feature = "serde")]
pub mod serialization;
#[cfg(feature = "probability")]
pub mod probability;
pub mod version;

pub use budget::{Budget, BudgetUsage};
pub use dice::{
    NumericFaces, NumericFacesRoll, NumericRoll, WeightedFace, WeightedFaces, WeightedRoll,
};
pub use engine::DiceEngine;
pub use error::{CounterKind, Error, InputError, ResourceLimit};
pub use limits::Limits;
pub use request::{
    DiceRequest, NumericFacesRequest, RollRequest, WeightedFacesRequest, roll, roll_with_limits,
};
#[cfg(feature = "expressions")]
pub use request::{ExpressionRequest, ProfileSampleRequest, StandardProfileRequest};
pub use rng::{RandCoreAdapter, RawU64Rng};
#[cfg(feature = "probability")]
pub use probability::{
    BigInt, ExactProbability, FinitePmf, PmfRow, ProbabilityControl, ProbabilityError,
    ProbabilityInvalidInput, ProbabilityLimits, ProbabilityProgress, ProbabilityResource,
    ProbabilityUsage,
};
