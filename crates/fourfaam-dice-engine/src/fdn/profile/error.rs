//! Structured errors for restricted FDN rule profiles.

use core::fmt;

use super::definition::ValueType;
use crate::fdn::EvaluationError;

/// The invalid part of a supplied raw sample binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SampleBindingProblem {
    /// A binding was not supplied for a declared sample, or an extra was supplied.
    Count,
    /// The sequence length differs from the fixed declared pool count.
    Length,
    /// A standard or percentile result is outside its one-based physical range.
    OutOfRange,
    /// A value does not occur in an ordered custom/Fate face definition.
    FaceNotDeclared,
}

/// A machine-readable failure while defining, validating, preflighting, or
/// evaluating an immutable FDN rule profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileError {
    /// A stable namespace or profile identifier is malformed or too long.
    InvalidIdentity,
    /// A typed slot name is malformed or too long.
    InvalidName,
    /// Profile version zero is reserved and cannot identify a definition.
    ZeroVersion,
    /// An identifier is repeated in its ordered category.
    DuplicateName {
        /// Category index: 0 inputs, 1 samples, 2 derived values, 3 outputs.
        category: u8,
    },
    /// A configured hard resource limit is zero or exceeds the documented cap.
    InvalidLimits,
    /// A profile definition exceeded a bounded slot/list/operation limit.
    DefinitionLimit {
        /// Resource being limited.
        resource: &'static str,
        /// Configured maximum.
        limit: u64,
        /// Requested amount.
        attempted: u64,
    },
    /// A declarative part is invalid for the restricted profile v1 model.
    InvalidDefinition {
        /// Static reason that is suitable for diagnostics.
        reason: &'static str,
    },
    /// A value reference is absent, forward, or invalid for its owning profile.
    InvalidReference {
        /// Static location/reason.
        reason: &'static str,
    },
    /// An operation's actual reference type does not match its contract.
    TypeMismatch {
        /// Expected value type.
        expected: ValueType,
        /// Referenced value type.
        actual: ValueType,
    },
    /// The supplied typed input count differs from the immutable schema.
    InputCount {
        /// Number of declared input slots.
        expected: usize,
        /// Number supplied.
        actual: usize,
    },
    /// An input slot has the wrong runtime value type.
    InputType {
        /// Zero-based input slot.
        input: u32,
        /// Required schema type.
        expected: ValueType,
        /// Supplied type.
        actual: ValueType,
    },
    /// An input integer list exceeds either its slot or aggregate preflight cap.
    InputListLimit {
        /// Zero-based input slot, or `u32::MAX` for the aggregate cap.
        input: u32,
        /// Configured maximum.
        limit: u64,
        /// Supplied length or aggregate length.
        attempted: u64,
    },
    /// A supplied optional range is inverted or violates its declared policy.
    InvalidInputRange {
        /// Zero-based input slot.
        input: u32,
    },
    /// A typed input value is required to evaluate this profile.
    InvalidInput {
        /// Static reason.
        reason: &'static str,
    },
    /// The ordered external sample binding count differs from declarations.
    SampleBindingCount {
        /// Number of declarations.
        expected: usize,
        /// Number supplied.
        actual: usize,
    },
    /// One external sequence violates its declared fixed physical pool.
    InvalidSampleBinding {
        /// Zero-based sample declaration.
        sample: u32,
        /// Kind of sample-shape/face defect.
        problem: SampleBindingProblem,
        /// Optional offending numeric face.
        value: Option<i128>,
    },
    /// An operation selected a list index absent from a runtime input list.
    ListIndexOutOfBounds {
        /// Zero-based index.
        index: u64,
        /// Runtime list length.
        length: usize,
    },
    /// A dynamic inclusive range has lower bound greater than upper bound.
    InvertedRange,
    /// Checked signed integer arithmetic overflowed.
    ArithmeticOverflow {
        /// Operation name.
        operation: &'static str,
    },
    /// An optional integer was extracted while it contained no value.
    MissingOptionalInteger,
    /// More than one distinct list value met the unique-frequency threshold.
    AmbiguousFrequency,
    /// A deterministic operation or definition scan exhausted its work budget.
    WorkLimit {
        /// Maximum charged work units.
        limit: u64,
        /// First rejected cumulative amount.
        attempted: u64,
    },
    /// A bounded allocation failed.
    AllocationFailed {
        /// Collection being allocated.
        collection: &'static str,
    },
}

/// Failure while sampling the ordered dice declarations of a preflighted profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileSamplingError {
    /// A declaration failed static validation or runtime FDN evaluation. Aggregate
    /// preflight failures have no single declaration index.
    Evaluation {
        /// Failed zero-based declaration, when the error belongs to one expression.
        declaration: Option<u32>,
        /// Canonical FDN evaluator error.
        source: EvaluationError,
    },
    /// The evaluator trace did not have the one fixed-pool shape guaranteed by
    /// profile declaration validation.
    InvalidTrace {
        /// Zero-based sample declaration.
        declaration: u32,
        /// Static explanation of the invariant violation.
        reason: &'static str,
    },
    /// A sampled value set was bound against a different immutable profile.
    ProfileMismatch,
    /// A bounded allocation failed.
    AllocationFailed {
        /// Collection being allocated.
        collection: &'static str,
    },
    /// A generic profile binding/evaluation contract failed.
    Profile(ProfileError),
}

impl fmt::Display for ProfileSamplingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Evaluation {
                declaration,
                source,
            } => {
                if let Some(declaration) = declaration {
                    write!(formatter, "profile sample declaration {declaration}: ")?;
                } else {
                    formatter.write_str("profile sample preflight: ")?;
                }
                source.fmt(formatter)
            }
            Self::InvalidTrace {
                declaration,
                reason,
            } => write!(
                formatter,
                "profile sample declaration {declaration} produced an invalid FDN trace: {reason}"
            ),
            Self::ProfileMismatch => {
                formatter.write_str("sampled FDN values belong to a different profile definition")
            }
            Self::AllocationFailed { collection } => {
                write!(
                    formatter,
                    "allocation failed for profile sampling {collection}"
                )
            }
            Self::Profile(error) => error.fmt(formatter),
        }
    }
}

impl From<ProfileError> for ProfileSamplingError {
    fn from(error: ProfileError) -> Self {
        Self::Profile(error)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for ProfileSamplingError {}

impl fmt::Display for ProfileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIdentity => formatter.write_str("invalid FDN profile identity"),
            Self::InvalidName => formatter.write_str("invalid FDN profile slot name"),
            Self::ZeroVersion => formatter.write_str("FDN profile version must be nonzero"),
            Self::DuplicateName { category } => {
                write!(
                    formatter,
                    "duplicate FDN profile name in category {category}"
                )
            }
            Self::InvalidLimits => formatter.write_str("invalid FDN profile resource limits"),
            Self::DefinitionLimit {
                resource,
                limit,
                attempted,
            } => write!(
                formatter,
                "FDN profile {resource} limit {limit} exceeded by {attempted}"
            ),
            Self::InvalidDefinition { reason } => {
                write!(formatter, "invalid FDN profile definition: {reason}")
            }
            Self::InvalidReference { reason } => {
                write!(formatter, "invalid FDN profile reference: {reason}")
            }
            Self::TypeMismatch { expected, actual } => write!(
                formatter,
                "FDN profile expected {expected:?}, referenced {actual:?}"
            ),
            Self::InputCount { expected, actual } => write!(
                formatter,
                "FDN profile expects {expected} typed inputs, got {actual}"
            ),
            Self::InputType {
                input,
                expected,
                actual,
            } => write!(
                formatter,
                "FDN profile input {input} expects {expected:?}, got {actual:?}"
            ),
            Self::InputListLimit {
                input,
                limit,
                attempted,
            } => write!(
                formatter,
                "FDN profile input list {input} length {attempted} exceeds {limit}"
            ),
            Self::InvalidInputRange { input } => {
                write!(formatter, "FDN profile input range {input} is invalid")
            }
            Self::InvalidInput { reason } => {
                write!(formatter, "invalid FDN profile input: {reason}")
            }
            Self::SampleBindingCount { expected, actual } => write!(
                formatter,
                "FDN profile expects {expected} ordered sample bindings, got {actual}"
            ),
            Self::InvalidSampleBinding {
                sample,
                problem,
                value,
            } => write!(
                formatter,
                "invalid FDN profile sample {sample}: {problem:?} ({value:?})"
            ),
            Self::ListIndexOutOfBounds { index, length } => {
                write!(formatter, "list index {index} is outside length {length}")
            }
            Self::InvertedRange => {
                formatter.write_str("FDN profile range lower bound exceeds upper bound")
            }
            Self::ArithmeticOverflow { operation } => {
                write!(
                    formatter,
                    "FDN profile checked arithmetic overflow in {operation}"
                )
            }
            Self::MissingOptionalInteger => {
                formatter.write_str("FDN profile extracted an absent optional integer")
            }
            Self::AmbiguousFrequency => formatter
                .write_str("multiple values meet the FDN profile unique-frequency threshold"),
            Self::WorkLimit { limit, attempted } => write!(
                formatter,
                "FDN profile work limit {limit} exceeded by {attempted}"
            ),
            Self::AllocationFailed { collection } => {
                write!(formatter, "allocation failed for FDN profile {collection}")
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for ProfileError {}
