//! Portable foundations for deterministic dice APIs.
//!
//! This crate deliberately separates the small bring-your-own-RNG contract
//! from optional built-in RNG, seed, entropy, and serialization capabilities.
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

pub mod budget;
pub mod error;
pub mod limits;
pub mod rng;
pub mod version;

pub use budget::{Budget, BudgetUsage};
pub use error::{CounterKind, Error, InputError, ResourceLimit};
pub use limits::Limits;
pub use rng::{RandCoreAdapter, RawU64Rng};
