//! Restricted generic typed FDN rule profiles (profile IR v1).
//!
//! A profile is a stable caller-namespaced immutable definition containing
//! typed inputs, ordered fixed-pool sample declarations, earlier-only pure
//! operations, and named outputs. This is not a profile-specific roller: dice
//! values are explicit borrowed bindings supplied by an external sampler, and
//! evaluation itself is deterministic and RNG-free.
//!
//! Resource bounds are part of the interface. Defaults cap inputs, samples,
//! operations, lists, sample shape, and evaluator work; callers may lower but
//! never raise the documented v1 hard ceilings. Integer lists and sampled
//! sequences are borrowed, so the evaluator does not duplicate large values.
//! List sums and searches charge one work unit per visited value/comparison;
//! unique-frequency detection is bounded quadratic work and can return a work
//! limit error. Evaluation uses an explicit stack and does not recurse.

pub(crate) mod analysis_meter;
mod definition;
mod error;
mod pure;
mod sampling;
#[cfg(feature = "serde")]
mod serde_definition;
#[cfg(feature = "serde")]
mod serde_result;
mod validation;

pub use definition::{
    DecisionCase, DerivedDefinition, DerivedId, InputDefinition, InputId, InputType, InputValue,
    IntegerComparison, IntegerRange, MAX_PROFILE_DERIVED, MAX_PROFILE_INPUT_LIST_VALUES,
    MAX_PROFILE_INPUTS, MAX_PROFILE_LIST_LENGTH, MAX_PROFILE_OUTPUTS, MAX_PROFILE_SAMPLE_VALUES,
    MAX_PROFILE_SAMPLES, MAX_PROFILE_WORK_UNITS, OutputDefinition, OutputId, PreflightLimits,
    Profile, ProfileBuilder, ProfileIdentity, ProfileLimits, ProfilePreflight, PureOperation,
    SampleBinding, SampleDeclaration, SampleId, ValueRef, ValueType,
};
pub use error::{ProfileError, ProfileSamplingError, SampleBindingProblem};
pub use pure::{ProfileEvaluation, ProfileValue};
pub use sampling::{ProfileSampled, sample};

/// Probability-only metered preflight over the canonical profile analyzer.
/// The meter is borrowed for this call; any temporary allocations acquired
/// before an interruption are dropped and released before the error returns.
#[cfg(feature = "probability")]
// P09-F2 is the production caller; remove this temporary allowance when wired.
#[allow(dead_code)]
pub(crate) fn preflight_with_meter<'p, 'a>(
    profile: &'p Profile,
    inputs: &'a [InputValue<'a>],
    limits: PreflightLimits,
    meter: &mut dyn analysis_meter::ProfileAnalysisMeter,
) -> Result<ProfilePreflight<'p, 'a>, analysis_meter::ProfileAnalysisError> {
    validation::preflight_with_meter(profile, inputs, limits, meter)
}
#[cfg(feature = "serde")]
pub use serde_definition::{MAX_SERDE_PROFILE_UNITS, PROFILE_IR_VERSION};
#[cfg(feature = "serde")]
pub use serde_result::{
    MAX_SERDE_PROFILE_RESULT_UNITS, PROFILE_RESULTS_SCHEMA_VERSION, ProfileEvaluationSnapshot,
    ProfileSampledSnapshot, ProfileSnapshotError, ProfileValueSnapshot,
};
