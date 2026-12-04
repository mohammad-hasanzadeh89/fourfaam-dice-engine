//! Bundled, declarative 4Faam6 rules profile and typed Rust adapter.
//!
//! The reusable [`StandardProfile`] owns the canonical validated FDN profile.
//! Its typed roller and manual resolver delegate to the generic profile
//! sampler and pure evaluator; this module contains no independent resolver.

pub(crate) mod adapter;
pub mod outcomes;
#[cfg(feature = "serde")]
pub mod serde_config;
#[cfg(feature = "serde")]
pub mod serde_result;
pub mod standard;

pub use adapter::{
    AdvantageState, CombinedShiftLimit, FaceRole, FourFaam6Error, FourFaam6Faces, FourFaam6Options,
    FourFaam6Result, NaturalCriticalEvent, OptionsError, Outcome, RollerTier, ShiftLimitError,
    SourceListRole, TierIndex,
};
pub use outcomes::{
    DEFAULT_DIRECT_PERCENTAGES, DEFAULT_SAVING_THROW_PERCENTAGES, OutcomePercentages, OutcomeTable,
};
#[cfg(feature = "serde")]
pub use serde_config::{FourFaam6Configuration, FourFaam6ConfigurationError};
#[cfg(feature = "serde")]
pub use serde_result::{
    FOURFAAM6_RESULT_SCHEMA_VERSION, FourFaam6ResultSnapshot, FourFaam6ResultSnapshotError,
};
pub use standard::{
    MAX_SOURCE_VALUES_PER_LIST, PROFILE_IDENTIFIER, PROFILE_NAMESPACE, PROFILE_VERSION,
    StandardOutput, StandardProfile, standard_profile,
};
