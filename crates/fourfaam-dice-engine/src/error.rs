//! Shared structured errors for input validation and bounded work.

use core::fmt;

/// The counter whose checked increment overflowed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CounterKind {
    /// Total explicitly charged deterministic work units.
    WorkUnits,
    /// Logical sampling operations begun.
    LogicalDraws,
    /// Raw provider calls, including values rejected by a sampling algorithm.
    RawRngCalls,
}

/// A configurable resource limit that can be exceeded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceLimit {
    /// Charged deterministic work units.
    WorkUnits,
    /// Logical sample/die draws.
    LogicalDraws,
    /// Calls to the raw RNG provider.
    RawRngCalls,
    /// The number of sides requested for one die.
    DieSides,
    /// The number of entries in a caller-supplied face list.
    FaceListLength,
}

/// Common categories of statically invalid input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputError {
    /// A positive value was required.
    MustBePositive,
    /// A nonempty collection was required.
    MustNotBeEmpty,
    /// A value must not exceed the named boundary.
    MustNotExceed(&'static str),
    /// An inclusive range start must not exceed its end.
    RangeStartExceedsEnd,
    /// A sampled face position is outside the supplied face definition.
    FacePositionOutOfBounds,
}

/// Structured errors shared by the foundation and later engine modules.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// An input field failed a static validity requirement.
    InvalidInput {
        /// Public field or input name.
        field: &'static str,
        /// Machine-readable reason.
        reason: InputError,
    },
    /// A configurable resource limit would be exceeded.
    LimitExceeded {
        /// The limit that blocked the operation.
        resource: ResourceLimit,
        /// Configured maximum.
        limit: u64,
        /// Counter value that the attempted operation would require.
        attempted: u64,
    },
    /// A checked counter or arithmetic operation overflowed.
    ArithmeticOverflow {
        /// Counter that overflowed, when the operation was a budget increment.
        counter: Option<CounterKind>,
        /// Short static description of the checked operation.
        operation: &'static str,
    },
    /// A persisted or requested deterministic contract version is unsupported.
    UnsupportedVersion {
        /// Name of the contract (for example, `dice sampling`).
        contract: &'static str,
        /// Version supplied by the caller or data.
        version: u16,
    },
    /// A fallible allocation for a result trace could not be satisfied.
    AllocationFailed {
        /// The collection being allocated.
        collection: &'static str,
    },
}

impl Error {
    /// Construct a checked-arithmetic error outside budget accounting.
    #[must_use]
    pub const fn arithmetic_overflow(operation: &'static str) -> Self {
        Self::ArithmeticOverflow {
            counter: None,
            operation,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput { field, reason } => {
                write!(formatter, "invalid {field}: {reason:?}")
            }
            Self::LimitExceeded {
                resource,
                limit,
                attempted,
            } => write!(
                formatter,
                "{resource:?} limit {limit} would be exceeded (attempted {attempted})"
            ),
            Self::ArithmeticOverflow { counter, operation } => {
                if let Some(counter) = counter {
                    write!(formatter, "{counter:?} counter overflow during {operation}")
                } else {
                    write!(formatter, "arithmetic overflow during {operation}")
                }
            }
            Self::UnsupportedVersion { contract, version } => {
                write!(formatter, "unsupported {contract} version {version}")
            }
            Self::AllocationFailed { collection } => {
                write!(formatter, "could not allocate {collection}")
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for Error {}
