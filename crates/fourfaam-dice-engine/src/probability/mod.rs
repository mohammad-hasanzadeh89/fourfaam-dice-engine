//! Optional exact probability foundations.
//!
//! This module is available with the `probability` feature and uses only
//! `alloc` plus exact arbitrary-precision integers. It is independent of
//! `std`, FDN expressions, 4Faam6, and Serde. It provides exact fractions, a
//! validated immutable finite probability mass function (PMF), and universal
//! finite dice distributions. Budgets are deterministic estimates, not
//! process-wide hard caps;
//! callbacks and `Ord` implementations execute synchronously on the caller's
//! thread and their arbitrary latency cannot be bounded by the engine.

pub(crate) mod budget;
#[cfg(feature = "expressions")]
mod fdn_explosion;
#[cfg(feature = "expressions")]
mod fdn_explosion_composed;
#[cfg(feature = "expressions")]
mod fdn_finite;
#[cfg(feature = "expressions")]
mod fdn_profile;
#[cfg(feature = "expressions")]
mod fdn_reroll;
#[cfg(feature = "expressions")]
mod fdn_reroll_ordered;
#[cfg(feature = "expressions")]
mod fdn_selection;
#[cfg(feature = "expressions")]
mod fourfaam6;
mod infinite;
pub(crate) mod memory;
#[cfg(feature = "serde")]
mod serde_probability;
mod universal;

#[cfg(feature = "serde")]
pub use self::serde_probability::serde_fraction;

use alloc::vec::Vec;
use core::{cmp::Ordering, ops::ControlFlow, time::Duration};

use num_rational::BigRational;
use num_traits::{One, Signed, Zero};

pub use num_bigint::BigInt;

use self::budget::{
    ProbabilityTracker, bigint_payload_estimate, rational_storage_estimate, vector_storage_estimate,
};
use self::memory::{MemoryOwner, MemorySlot};

#[cfg(feature = "expressions")]
use crate::fdn::FdnError;

#[cfg(feature = "expressions")]
pub use self::fdn_finite::finite_expression;
#[cfg(feature = "expressions")]
pub use self::fdn_profile::{ProfileOutcome, ProfileScalar, finite_profile};
#[cfg(feature = "expressions")]
pub use self::fourfaam6::{FourFaam6Statistics, fourfaam6_statistics};
pub use self::infinite::ExplodingStandardDie;
pub use self::universal::{
    numeric_faces, standard_dice, weighted_face_positions, weighted_numeric_dice,
};

/// Canonical arbitrary-precision exact fraction used for probability masses.
///
/// This aliases `num_rational::BigRational`; because that public type also
/// exposes raw constructors, values passed to [`FinitePmf::try_new`] are
/// validated and canonicalized before retention. No floating-point conversions
/// or implicit approximation are performed by this module.
pub type ExactProbability = BigRational;

/// An independent probability-work resource whose limit can be configured.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbabilityResource {
    /// Number of distinct successful outcomes in the final finite PMF.
    DistributionEntries,
    /// Number of input/intermediate states admitted during the operation.
    IntermediateStates,
    /// Cumulative engine-level elementary exact work units.
    ElementaryOperations,
    /// Maximum bit length checked for either a rational numerator or denominator.
    IntegerBits,
    /// Estimated engine-owned live or transient working-memory bytes.
    EstimatedMemoryBytes,
}

/// Machine-readable reasons for rejected probability inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbabilityInvalidInput {
    /// A successful outcome mass was negative.
    NegativeSuccessfulMass,
    /// The aggregate failure mass was negative.
    NegativeFailureMass,
    /// Successful masses plus the explicit failure mass did not equal one.
    TotalMassMustEqualOne,
    /// A rational denominator was zero.
    ZeroDenominator,
    /// A required positive count or side count was zero.
    MustBePositive,
    /// A required collection was empty.
    MustNotBeEmpty,
    /// A requested profile output ID does not name a declared output.
    InvalidOutputId,
    /// An exact division was attempted with a zero divisor.
    DivisionByZero,
    /// The supplied host clock moved backwards.
    ClockWentBackwards,
}

/// Structured failure from exact probability analysis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbabilityError {
    /// A configured probability-work resource would be exceeded.
    BudgetExceeded {
        /// The independently configured resource that blocked the operation.
        resource: ProbabilityResource,
        /// Configured maximum.
        limit: u64,
        /// Value required by the attempted operation.
        attempted: u64,
    },
    /// The application-requested progress hook stopped cooperative work.
    Cancelled,
    /// The configured elapsed-time limit was reached at a checkpoint.
    TimedOut,
    /// Input values or exact masses violate a documented invariant.
    InvalidInput {
        /// Public input field or invariant name.
        field: &'static str,
        /// Machine-readable reason.
        reason: ProbabilityInvalidInput,
    },
    /// A requested analysis capability is unavailable or not implemented.
    Unsupported {
        /// Capability name, reserved for later analysis domains.
        capability: &'static str,
        /// Stable explanatory reason.
        reason: &'static str,
    },
    /// A checked counter, size, or exact-arithmetic preflight overflowed.
    ArithmeticOverflow {
        /// Short description of the checked operation.
        operation: &'static str,
    },
    /// A fallible engine-owned allocation could not be reserved.
    AllocationFailed {
        /// Collection the allocation was intended for.
        collection: &'static str,
    },
    /// FDN expression validation rejected the supplied canonical AST.
    #[cfg(feature = "expressions")]
    Expression(FdnError),
    /// Canonical profile preflight or a per-history profile work limit failed.
    #[cfg(feature = "expressions")]
    Profile(crate::fdn::profile::ProfileError),
    /// Typed 4Faam6 option validation or projected-output interpretation failed.
    #[cfg(feature = "expressions")]
    FourFaam6(crate::fourfaam6::FourFaam6Error),
    /// A canonical validated input violated an internal analysis invariant.
    AnalysisInvariant {
        /// Failed invariant description.
        description: &'static str,
    },
}

impl core::fmt::Display for ProbabilityError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BudgetExceeded {
                resource,
                limit,
                attempted,
            } => write!(
                formatter,
                "probability {resource:?} limit {limit} would be exceeded (attempted {attempted})"
            ),
            Self::Cancelled => formatter.write_str("probability analysis was cancelled"),
            Self::TimedOut => formatter.write_str("probability analysis timed out"),
            Self::InvalidInput { field, reason } => {
                write!(formatter, "invalid probability {field}: {reason:?}")
            }
            Self::Unsupported { capability, reason } => write!(
                formatter,
                "probability capability {capability} is unsupported: {reason}"
            ),
            Self::ArithmeticOverflow { operation } => {
                write!(
                    formatter,
                    "probability arithmetic overflow during {operation}"
                )
            }
            Self::AllocationFailed { collection } => {
                write!(formatter, "could not allocate probability {collection}")
            }
            #[cfg(feature = "expressions")]
            Self::Expression(error) => {
                write!(formatter, "invalid FDN probability expression: {error}")
            }
            #[cfg(feature = "expressions")]
            Self::Profile(error) => {
                write!(
                    formatter,
                    "FDN probability profile analysis failed: {error}"
                )
            }
            #[cfg(feature = "expressions")]
            Self::FourFaam6(error) => {
                write!(
                    formatter,
                    "typed 4Faam6 probability analysis failed: {error}"
                )
            }
            Self::AnalysisInvariant { description } => {
                write!(
                    formatter,
                    "probability analysis invariant failed: {description}"
                )
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for ProbabilityError {}

/// Independently configurable policy bounds for one exact probability operation.
///
/// `None` disables the named policy cap for trusted workloads. Checked counter
/// arithmetic and representability checks remain active. `max_elapsed` is
/// disabled by default; enabling it requires a monotonic host clock through
/// [`ProbabilityControl::with_monotonic_clock`]. All defaults are provisional
/// policy values from technical spec v3 §8, not measured performance guarantees.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProbabilityLimits {
    /// Maximum distinct successful rows in the result PMF (default 100,000).
    pub max_distribution_entries: Option<u64>,
    /// Maximum admitted input/intermediate rows (default 1,000,000).
    pub max_intermediate_states: Option<u64>,
    /// Maximum cumulative engine-level elementary work units (default 10,000,000).
    pub max_elementary_operations: Option<u64>,
    /// Maximum bit length for each numerator and denominator (default 65,536).
    pub max_numerator_denominator_bits: Option<u64>,
    /// Maximum estimated engine-owned working-memory bytes (default 64 MiB).
    pub max_estimated_memory_bytes: Option<u64>,
    /// Optional elapsed-time deadline; disabled by default.
    pub max_elapsed: Option<Duration>,
}

impl ProbabilityLimits {
    /// Disable policy caps while retaining checked accounting and arithmetic.
    #[must_use]
    pub const fn unlimited() -> Self {
        Self {
            max_distribution_entries: None,
            max_intermediate_states: None,
            max_elementary_operations: None,
            max_numerator_denominator_bits: None,
            max_estimated_memory_bytes: None,
            max_elapsed: None,
        }
    }
}

impl Default for ProbabilityLimits {
    fn default() -> Self {
        Self {
            max_distribution_entries: Some(100_000),
            max_intermediate_states: Some(1_000_000),
            max_elementary_operations: Some(10_000_000),
            max_numerator_denominator_bits: Some(65_536),
            max_estimated_memory_bytes: Some(64 * 1024 * 1024),
            max_elapsed: None,
        }
    }
}

/// Cumulative/peak resource accounting for a successful exact operation.
///
/// Entry and state counters are peaks. `elementary_operations` is cumulative.
/// `peak_estimated_memory_bytes` is the maximum engine estimate admitted by a
/// preflight, not process RSS or a hard allocator limit.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProbabilityUsage {
    /// Peak number of distinct successful result entries.
    pub peak_distribution_entries: u64,
    /// Peak number of raw input/intermediate states admitted.
    pub peak_intermediate_states: u64,
    /// Cumulative engine-level elementary work units charged before work.
    pub elementary_operations: u64,
    /// Peak conservative engine estimate of live/transient working memory.
    pub peak_estimated_memory_bytes: u64,
}

/// Snapshot delivered to a cooperative progress callback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProbabilityProgress {
    /// One-based callback checkpoint number within this operation.
    pub checkpoint: u64,
    /// Accounting snapshot at this checkpoint.
    pub usage: ProbabilityUsage,
}

/// Application-controlled cooperative cancellation, progress, and host time.
///
/// Callbacks run synchronously on the operation's calling thread; the engine
/// creates no threads and requires no async runtime. Long-running applications
/// can arrange cancellation from their own worker/task mechanism and return
/// `ControlFlow::Break(())` at a checkpoint. To use a deadline, provide a
/// monotonic clock returning nanoseconds from an arbitrary fixed origin. A
/// missing clock (or a clock that reports unavailable) makes a configured
/// timeout return [`ProbabilityError::Unsupported`] rather than attempting an
/// OS clock; this is safe on bare `wasm32-unknown-unknown`.
pub struct ProbabilityControl<'a> {
    pub(super) progress: Option<&'a mut dyn FnMut(ProbabilityProgress) -> ControlFlow<()>>,
    pub(super) clock: Option<&'a mut dyn FnMut() -> Option<u64>>,
}

impl<'a> ProbabilityControl<'a> {
    /// Construct controls with no progress hook and no host clock.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            progress: None,
            clock: None,
        }
    }

    /// Add a cooperative progress/cancellation callback.
    #[must_use]
    pub fn with_progress(
        mut self,
        progress: &'a mut dyn FnMut(ProbabilityProgress) -> ControlFlow<()>,
    ) -> Self {
        self.progress = Some(progress);
        self
    }

    /// Add a caller-owned monotonic clock in nanoseconds.
    ///
    /// The callback should return a value from the same monotonic timebase on
    /// each call, or `None` when the clock is unavailable. It is consulted at
    /// operation start and each cooperative checkpoint only when a timeout is
    /// configured.
    #[must_use]
    pub fn with_monotonic_clock(mut self, clock: &'a mut dyn FnMut() -> Option<u64>) -> Self {
        self.clock = Some(clock);
        self
    }
}

impl Default for ProbabilityControl<'_> {
    fn default() -> Self {
        Self::new()
    }
}

/// One successful row in a finite PMF, borrowed through [`FinitePmf::rows`].
pub type PmfRow<'a, T> = (&'a T, &'a ExactProbability);

/// Immutable generic finite probability mass function with explicit failure mass.
///
/// Rows are strictly ordered by outcome and contain only positive successful
/// masses. Duplicate inputs are aggregated exactly; zero-mass outcomes are
/// omitted. The constructor requires successful masses plus `failure_mass` to
/// equal exactly one. It never renormalizes or drops failure mass.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FinitePmf<T> {
    rows: Vec<(T, ExactProbability)>,
    failure_mass: ExactProbability,
    usage: ProbabilityUsage,
}

impl<T: Ord> FinitePmf<T> {
    /// Validate and aggregate weighted rows into a deterministic finite PMF.
    ///
    /// The complete operation is private until success: on any invalid mass,
    /// resource failure, cancellation, timeout, or unsupported timeout clock,
    /// this returns no partial PMF. `T::Ord` must implement a stable total order.
    /// Each `Ord` comparison is charged and checkpointed before invocation, but
    /// arbitrary `T::Ord` and progress/clock callback latency cannot be bounded.
    /// Memory estimates include tracked rational payloads, inline vector
    /// capacity, and known arithmetic scratch, but exclude caller-owned outcome
    /// data, allocator metadata/over-allocation, and dependency-internal allocations.
    pub fn try_new<I>(
        rows: I,
        failure_mass: ExactProbability,
        limits: ProbabilityLimits,
        control: ProbabilityControl<'_>,
    ) -> Result<Self, ProbabilityError>
    where
        I: IntoIterator<Item = (T, ExactProbability)>,
    {
        let mut tracker = ProbabilityTracker::new(limits, control)?;
        Self::try_new_with_tracker(rows, failure_mass, &mut tracker)
    }

    /// Build a PMF as part of a larger operation without resetting its budget,
    /// cancellation hook, progress sequence, deadline, or memory high-water mark.
    pub(super) fn try_new_with_tracker<I>(
        rows: I,
        failure_mass: ExactProbability,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<Self, ProbabilityError>
    where
        I: IntoIterator<Item = (T, ExactProbability)>,
    {
        let mut rows = rows.into_iter();
        Self::try_new_generated_with_tracker(move |_| Ok(rows.next()), failure_mass, tracker)
    }

    /// Build a PMF from a fallible, tracker-aware row generator without a
    /// second caller-owned candidate buffer. `None` ends generation; generated
    /// rows are retained and aggregated by the same budgeted constructor.
    pub(super) fn try_new_generated_with_tracker<F>(
        mut next_row: F,
        failure_mass: ExactProbability,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<Self, ProbabilityError>
    where
        F: FnMut(
            &mut ProbabilityTracker<'_>,
        ) -> Result<Option<(T, ExactProbability)>, ProbabilityError>,
    {
        Self::try_new_generated_accounting(
            move |tracker, _owner| next_row(tracker),
            failure_mass,
            tracker,
            None,
        )
    }

    /// Internal generator bridge for a composed owner such as bounded FDN
    /// explosion. Existing builder callers retain the legacy tracker-only
    /// contract; this variant shares the caller's bounded account slots and
    /// lets a generator reserve producer-owned rows before returning them.
    #[cfg(feature = "expressions")]
    pub(super) fn try_new_generated_accounted_with_tracker<F>(
        mut next_row: F,
        failure_mass: ExactProbability,
        tracker: &mut ProbabilityTracker<'_>,
        owner: &mut MemoryOwner,
    ) -> Result<Self, ProbabilityError>
    where
        F: FnMut(
            &mut ProbabilityTracker<'_>,
            &mut MemoryOwner,
        ) -> Result<Option<(T, ExactProbability)>, ProbabilityError>,
    {
        Self::try_new_generated_accounting(
            move |tracker, owner| {
                let Some(owner) = owner else {
                    return Err(ProbabilityError::AnalysisInvariant {
                        description: "accounted PMF builder lost its memory owner",
                    });
                };
                next_row(tracker, owner)
            },
            failure_mass,
            tracker,
            Some(owner),
        )
    }

    fn try_new_generated_accounting<F>(
        mut next_row: F,
        failure_mass: ExactProbability,
        tracker: &mut ProbabilityTracker<'_>,
        mut owner: Option<&mut MemoryOwner>,
    ) -> Result<Self, ProbabilityError>
    where
        F: FnMut(
            &mut ProbabilityTracker<'_>,
            Option<&mut MemoryOwner>,
        ) -> Result<Option<(T, ExactProbability)>, ProbabilityError>,
    {
        tracker.checkpoint()?;
        let failure_mass =
            normalize_input_mass(failure_mass, "failure_mass", tracker, owner.is_some())?;
        if failure_mass.is_negative() {
            return Err(ProbabilityError::InvalidInput {
                field: "failure_mass",
                reason: ProbabilityInvalidInput::NegativeFailureMass,
            });
        }

        let mut raw = Vec::new();
        let mut raw_mass_memory = 0_u64;
        let failure_memory =
            rational_storage_estimate(failure_mass.numer().bits(), failure_mass.denom().bits())?;
        set_builder_component(
            &mut owner,
            MemorySlot::PmfFailure,
            failure_memory,
            failure_memory,
            tracker,
        )?;

        while let Some((outcome, mass)) = next_row(tracker, owner.as_deref_mut())? {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let next_count =
                raw.len()
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "counting finite PMF input states",
                    })?;
            tracker.check_intermediate_states(next_count)?;
            let producer_row_memory = owner
                .as_deref()
                .map_or(0, |memory_owner| memory_owner.get(MemorySlot::ProducerRow));
            let mass = normalize_input_mass(mass, "successful_mass", tracker, owner.is_some())?;
            if mass.is_negative() {
                return Err(ProbabilityError::InvalidInput {
                    field: "successful_mass",
                    reason: ProbabilityInvalidInput::NegativeSuccessfulMass,
                });
            }

            let row_memory = rational_storage_estimate(mass.numer().bits(), mass.denom().bits())?;
            raw_mass_memory = raw_mass_memory.checked_add(row_memory).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "estimating finite PMF input masses",
                },
            )?;
            let base_memory = failure_memory.checked_add(raw_mass_memory).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "estimating finite PMF input storage",
                },
            )?;
            if owner.is_some() {
                let next_raw_mass_memory = raw_mass_memory;
                let current_raw_mass_memory = next_raw_mass_memory.checked_sub(row_memory).ok_or(
                    ProbabilityError::AnalysisInvariant {
                        description: "normalized PMF row exceeds its accumulated input charge",
                    },
                )?;
                let desired_raw_mass_memory = current_raw_mass_memory
                    .checked_add(row_memory)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "reconciling normalized PMF input payloads",
                    })?;
                owner
                    .as_deref_mut()
                    .ok_or(ProbabilityError::AnalysisInvariant {
                        description: "accounted PMF builder lost its memory owner",
                    })?
                    .reassign(
                        MemorySlot::ProducerRow,
                        producer_row_memory,
                        MemorySlot::PmfRawPayload,
                        desired_raw_mass_memory,
                        tracker,
                    )?;
            } else {
                tracker.observe_live_memory(base_memory)?;
            }
            reserve_vector_mode(
                &mut owner,
                MemorySlot::PmfRawRows,
                &mut raw,
                next_count,
                base_memory,
                "input rows",
                tracker,
            )?;
            raw.push((outcome, mass));
        }

        // The fallible in-place heapsort checkpoints and charges each Ord
        // comparison before invoking caller code. It allocates no scratch buffer.
        fallible_sort_by(&mut raw, |left, right| left.0.cmp(&right.0), tracker)?;

        let raw_vector_memory = vector_storage_estimate::<(T, ExactProbability)>(raw.capacity())?;
        let mut aggregated: Vec<(T, ExactProbability)> = Vec::new();
        let mut output_mass_memory = 0_u64;
        let mut raw = raw.into_iter();
        for (outcome, mass) in raw.by_ref() {
            tracker.checkpoint()?;
            let mass_memory = rational_storage_estimate(mass.numer().bits(), mass.denom().bits())?;
            raw_mass_memory = raw_mass_memory.checked_sub(mass_memory).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "moving a finite PMF input mass to aggregation",
                },
            )?;
            let aggregated_vector_memory =
                vector_storage_estimate::<(T, ExactProbability)>(aggregated.capacity())?;
            if let Some(memory_owner) = owner.as_deref_mut() {
                memory_owner.reassign(
                    MemorySlot::PmfRawPayload,
                    mass_memory,
                    MemorySlot::PmfScratch,
                    mass_memory,
                    tracker,
                )?;
            } else {
                tracker.observe_live_memory(pmf_builder_live_memory(
                    failure_memory,
                    raw_mass_memory,
                    raw_vector_memory,
                    output_mass_memory,
                    aggregated_vector_memory,
                    mass_memory,
                )?)?;
            }

            if mass.is_zero() {
                drop((outcome, mass));
                if let Some(memory_owner) = owner.as_deref_mut() {
                    memory_owner.release(MemorySlot::PmfScratch, mass_memory, tracker)?;
                } else {
                    tracker.observe_live_memory(pmf_builder_live_memory(
                        failure_memory,
                        raw_mass_memory,
                        raw_vector_memory,
                        output_mass_memory,
                        aggregated_vector_memory,
                        0,
                    )?)?;
                }
                continue;
            }
            if let Some((previous_outcome, previous_mass)) = aggregated.last_mut() {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                if (*previous_outcome).cmp(&outcome) == Ordering::Equal {
                    let old_memory = rational_storage_estimate(
                        previous_mass.numer().bits(),
                        previous_mass.denom().bits(),
                    )?;
                    let sum = checked_add(previous_mass, &mass, tracker)?;
                    let new_memory =
                        rational_storage_estimate(sum.numer().bits(), sum.denom().bits())?;
                    let updated_output_memory = output_mass_memory
                        .checked_sub(old_memory)
                        .and_then(|bytes| bytes.checked_add(new_memory))
                        .ok_or(ProbabilityError::ArithmeticOverflow {
                            operation: "updating aggregated PMF memory estimate",
                        })?;
                    drop(outcome);
                    *previous_mass = sum;
                    output_mass_memory = updated_output_memory;
                    if let Some(memory_owner) = owner.as_deref_mut() {
                        memory_owner.reassign(
                            MemorySlot::PmfScratch,
                            mass_memory,
                            MemorySlot::PmfAggregatePayload,
                            output_mass_memory,
                            tracker,
                        )?;
                    } else {
                        drop(mass);
                        tracker.observe_live_memory(pmf_builder_live_memory(
                            failure_memory,
                            raw_mass_memory,
                            raw_vector_memory,
                            output_mass_memory,
                            aggregated_vector_memory,
                            0,
                        )?)?;
                    }
                    continue;
                }
            }

            let next_entries =
                aggregated
                    .len()
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "counting finite PMF result entries",
                    })?;
            tracker.check_distribution_entries(next_entries)?;
            output_mass_memory = output_mass_memory.checked_add(mass_memory).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "estimating aggregated PMF masses",
                },
            )?;
            let base_memory = pmf_builder_live_memory(
                failure_memory,
                raw_mass_memory,
                raw_vector_memory,
                output_mass_memory,
                0,
                0,
            )?;
            reserve_vector_mode(
                &mut owner,
                MemorySlot::PmfAggregateRows,
                &mut aggregated,
                next_entries,
                base_memory,
                "aggregated rows",
                tracker,
            )?;
            aggregated.push((outcome, mass));
            if let Some(memory_owner) = owner.as_deref_mut() {
                memory_owner.reassign(
                    MemorySlot::PmfScratch,
                    mass_memory,
                    MemorySlot::PmfAggregatePayload,
                    output_mass_memory,
                    tracker,
                )?;
            }
        }
        drop(raw);
        if let Some(memory_owner) = owner.as_deref_mut() {
            memory_owner.replace(MemorySlot::PmfRawRows, 0, tracker)?;
        }
        if raw_mass_memory != 0 {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "finite PMF input mass accounting did not drain",
            });
        }

        // The raw input vector and its values have now been dropped. Validation
        // keeps the retained rows and failure mass plus a running exact total.
        let aggregated_vector_memory =
            vector_storage_estimate::<(T, ExactProbability)>(aggregated.capacity())?;
        let retained_memory = failure_memory
            .checked_add(output_mass_memory)
            .and_then(|bytes| bytes.checked_add(aggregated_vector_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating retained finite PMF storage",
            })?;
        if owner.is_none() {
            tracker.observe_live_memory(retained_memory)?;
        }
        let mut total = ExactProbability::zero();
        let mut total_memory =
            rational_storage_estimate(total.numer().bits(), total.denom().bits())?;
        if let Some(memory_owner) = owner.as_deref_mut() {
            memory_owner.replace(MemorySlot::PmfScratch, total_memory, tracker)?;
        } else {
            tracker.observe_live_memory(retained_memory.checked_add(total_memory).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "estimating PMF total accumulator storage",
                },
            )?)?;
        }
        total = checked_add(&total, &failure_mass, tracker)?;
        total_memory = rational_storage_estimate(total.numer().bits(), total.denom().bits())?;
        if let Some(memory_owner) = owner.as_deref_mut() {
            memory_owner.replace(MemorySlot::PmfScratch, total_memory, tracker)?;
        } else {
            tracker.observe_live_memory(retained_memory.checked_add(total_memory).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "estimating PMF total accumulator storage",
                },
            )?)?;
        }
        for (_, mass) in &aggregated {
            tracker.checkpoint()?;
            total = checked_add(&total, mass, tracker)?;
            total_memory = rational_storage_estimate(total.numer().bits(), total.denom().bits())?;
            if let Some(memory_owner) = owner.as_deref_mut() {
                memory_owner.replace(MemorySlot::PmfScratch, total_memory, tracker)?;
            } else {
                tracker.observe_live_memory(retained_memory.checked_add(total_memory).ok_or(
                    ProbabilityError::ArithmeticOverflow {
                        operation: "estimating PMF total accumulator storage",
                    },
                )?)?;
            }
        }
        if !total.is_one() {
            return Err(ProbabilityError::InvalidInput {
                field: "total_mass",
                reason: ProbabilityInvalidInput::TotalMassMustEqualOne,
            });
        }

        drop(total);
        if let Some(memory_owner) = owner {
            memory_owner.replace(MemorySlot::PmfScratch, 0, tracker)?;
            for slot in [
                MemorySlot::PmfFailure,
                MemorySlot::PmfAggregateRows,
                MemorySlot::PmfAggregatePayload,
            ] {
                let bytes = memory_owner.get(slot);
                memory_owner.transfer(slot, MemorySlot::PmfResult, bytes, tracker)?;
            }
        }
        #[cfg(feature = "expressions")]
        tracker.record_pmf_retained_memory(retained_memory);
        Ok(Self {
            rows: aggregated,
            failure_mass,
            usage: tracker.usage(),
        })
    }

    /// Return successful outcome rows in ascending deterministic order.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = PmfRow<'_, T>> + DoubleEndedIterator {
        self.rows.iter().map(|(outcome, mass)| (outcome, mass))
    }

    /// Return the explicit aggregate runtime/analysis failure mass.
    #[must_use]
    pub const fn failure_mass(&self) -> &ExactProbability {
        &self.failure_mass
    }

    /// Return exact successful mass for an outcome, if its positive row exists.
    #[must_use]
    pub fn mass_of(&self, outcome: &T) -> Option<&ExactProbability> {
        self.rows
            .binary_search_by(|(candidate, _)| candidate.cmp(outcome))
            .ok()
            .map(|index| &self.rows[index].1)
    }

    /// Return accounting from the operation that built this PMF.
    #[must_use]
    pub const fn usage(&self) -> ProbabilityUsage {
        self.usage
    }

    #[cfg(feature = "expressions")]
    pub(super) fn row_at(&self, index: usize) -> Option<(&T, &ExactProbability)> {
        self.rows.get(index).map(|(outcome, mass)| (outcome, mass))
    }
}

fn set_builder_component(
    owner: &mut Option<&mut MemoryOwner>,
    slot: MemorySlot,
    bytes: u64,
    legacy_live_bytes: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    if let Some(owner) = owner.as_deref_mut() {
        owner.replace(slot, bytes, tracker)
    } else {
        tracker.observe_live_memory(legacy_live_bytes)
    }
}

fn reserve_vector_mode<T>(
    owner: &mut Option<&mut MemoryOwner>,
    slot: MemorySlot,
    vector: &mut Vec<T>,
    required_len: usize,
    legacy_base_memory: u64,
    collection: &'static str,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    if let Some(owner) = owner.as_deref_mut() {
        owner.reserve_vec(slot, vector, required_len, collection, tracker)
    } else {
        reserve_vector(
            vector,
            required_len,
            legacy_base_memory,
            collection,
            tracker,
        )
    }
}

fn pmf_builder_live_memory(
    failure_memory: u64,
    raw_mass_memory: u64,
    raw_vector_memory: u64,
    output_mass_memory: u64,
    aggregated_vector_memory: u64,
    current_mass_memory: u64,
) -> Result<u64, ProbabilityError> {
    let mut total = 0_u64;
    for component in [
        failure_memory,
        raw_mass_memory,
        raw_vector_memory,
        output_mass_memory,
        aggregated_vector_memory,
        current_mass_memory,
    ] {
        total = total
            .checked_add(component)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating live finite PMF builder storage",
            })?;
    }
    Ok(total)
}

/// Normalize untrusted public BigRational values before any ratio operation.
///
/// `new_raw` can construct an invalid zero denominator or an unreduced,
/// negative-denominator representation. Preflight raw widths, GCD work and
/// conservative scratch storage before `BigRational::new` canonicalizes it.
fn normalize_input_mass(
    value: ExactProbability,
    field: &'static str,
    tracker: &mut ProbabilityTracker<'_>,
    input_is_owned_by_memory_account: bool,
) -> Result<ExactProbability, ProbabilityError> {
    if value.denom().is_zero() {
        return Err(ProbabilityError::InvalidInput {
            field,
            reason: ProbabilityInvalidInput::ZeroDenominator,
        });
    }
    let numerator_bits = value.numer().bits();
    let denominator_bits = value.denom().bits();
    tracker.check_bits(numerator_bits)?;
    tracker.check_bits(denominator_bits)?;

    let numerator_width = numerator_bits.max(1);
    let denominator_width = denominator_bits.max(1);
    let work = numerator_width.checked_mul(denominator_width).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "preflighting rational normalization work",
        },
    )?;
    tracker.charge_operations(work)?;

    let raw_memory = rational_storage_estimate(numerator_bits, denominator_bits)?;
    // Legacy callers use 5x for the input, normalized output, and a
    // conservative allowance for GCD temporaries. Accounted generators already
    // own the input row separately, so four additional copies cover the output
    // plus the same temporary allowance without counting that input twice.
    let copies = if input_is_owned_by_memory_account {
        4
    } else {
        5
    };
    tracker.preflight_working_memory(raw_memory.checked_mul(copies).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating rational normalization temporaries",
        },
    )?)?;
    tracker.checkpoint()?;
    Ok(ExactProbability::new(
        value.numer().clone(),
        value.denom().clone(),
    ))
}

/// Reserve a deterministic geometric capacity, preflighting old and new
/// buffers simultaneously. The actual capacity is charged after reservation.
fn reserve_vector<T>(
    vector: &mut Vec<T>,
    required_len: usize,
    base_memory: u64,
    collection: &'static str,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let old_capacity = vector.capacity();
    if required_len <= old_capacity {
        let current = base_memory
            .checked_add(vector_storage_estimate::<T>(old_capacity)?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating probability vector storage",
            })?;
        tracker.observe_live_memory(current)?;
        return Ok(());
    }

    let target_capacity = if old_capacity == 0 {
        required_len.max(4)
    } else {
        old_capacity
            .checked_mul(2)
            .unwrap_or(required_len)
            .max(required_len)
    };
    let old_bytes = vector_storage_estimate::<T>(old_capacity)?;
    let new_bytes = vector_storage_estimate::<T>(target_capacity)?;
    let current =
        base_memory
            .checked_add(old_bytes)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating old probability vector storage",
            })?;
    tracker.observe_live_memory(current)?;
    tracker.preflight_working_memory(new_bytes)?;

    vector
        .try_reserve_exact(target_capacity - vector.len())
        .map_err(|_| ProbabilityError::AllocationFailed { collection })?;
    let actual_bytes = vector_storage_estimate::<T>(vector.capacity())?;
    tracker.observe_live_memory(base_memory.checked_add(actual_bytes).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating reserved probability vector storage",
        },
    )?)?;
    Ok(())
}

/// Allocation-free heapsort whose comparisons are individually budgeted and
/// cooperatively checkpointed before caller-provided `Ord` code runs.
fn fallible_sort_by<T>(
    values: &mut [T],
    mut compare: impl FnMut(&T, &T) -> Ordering,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    fn sift_down<T>(
        values: &mut [T],
        mut root: usize,
        end: usize,
        compare: &mut impl FnMut(&T, &T) -> Ordering,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<(), ProbabilityError> {
        while root < end / 2 {
            let left = root
                .checked_mul(2)
                .and_then(|index| index.checked_add(1))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "indexing fallible probability sort",
                })?;
            let right = left
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "indexing fallible probability sort",
                })?;
            let mut larger = left;
            if right < end {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                if compare(&values[left], &values[right]) == Ordering::Less {
                    larger = right;
                }
            }
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            if compare(&values[root], &values[larger]) != Ordering::Less {
                break;
            }
            values.swap(root, larger);
            root = larger;
        }
        Ok(())
    }

    let len = values.len();
    for start in (0..len / 2).rev() {
        sift_down(values, start, len, &mut compare, tracker)?;
    }
    for end in (1..len).rev() {
        values.swap(0, end);
        sift_down(values, 0, end, &mut compare, tracker)?;
    }
    Ok(())
}

/// Allocation-free heapsort whose comparisons can perform additional
/// fallible, tracker-aware work on each compared pair.
///
/// This variant is used when comparing a pair itself requires a budgeted scan,
/// such as lexicographic comparison of ordered die states.
#[cfg(feature = "expressions")]
pub(super) fn fallible_sort_by_checked<T>(
    values: &mut [T],
    mut compare: impl FnMut(&T, &T, &mut ProbabilityTracker<'_>) -> Result<Ordering, ProbabilityError>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    fn sift_down<T>(
        values: &mut [T],
        mut root: usize,
        end: usize,
        compare: &mut impl FnMut(
            &T,
            &T,
            &mut ProbabilityTracker<'_>,
        ) -> Result<Ordering, ProbabilityError>,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<(), ProbabilityError> {
        while root < end / 2 {
            let left = root
                .checked_mul(2)
                .and_then(|index| index.checked_add(1))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "indexing checked probability sort",
                })?;
            let right = left
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "indexing checked probability sort",
                })?;
            let mut larger = left;
            if right < end {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                if compare(&values[left], &values[right], tracker)? == Ordering::Less {
                    larger = right;
                }
            }
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            if compare(&values[root], &values[larger], tracker)? != Ordering::Less {
                break;
            }
            values.swap(root, larger);
            root = larger;
        }
        Ok(())
    }

    let len = values.len();
    for start in (0..len / 2).rev() {
        sift_down(values, start, len, &mut compare, tracker)?;
    }
    for end in (1..len).rev() {
        values.swap(0, end);
        sift_down(values, 0, end, &mut compare, tracker)?;
    }
    Ok(())
}

/// Add canonical finite rationals. Callers must validate and canonicalize
/// externally supplied values before reaching this internal arithmetic path.
pub(crate) fn checked_add(
    left: &ExactProbability,
    right: &ExactProbability,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<ExactProbability, ProbabilityError> {
    tracker.checkpoint()?;
    let (left_n, left_d) = tracker.check_rational(left)?;
    let (right_n, right_d) = tracker.check_rational(right)?;
    tracker.charge_operations(1)?;
    if left.is_zero() || right.is_zero() {
        let result = if left.is_zero() { right } else { left };
        let memory = rational_storage_estimate(result.numer().bits(), result.denom().bits())?;
        tracker.preflight_working_memory(memory)?;
        tracker.checkpoint()?;
        return Ok(result.clone());
    }
    let same_denominator = left.denom() == right.denom();
    if !same_denominator {
        let (smaller, larger, scale_left) = if left_d < right_d {
            (left.denom(), right.denom(), true)
        } else if right_d < left_d {
            (right.denom(), left.denom(), false)
        } else {
            (left.denom(), right.denom(), false)
        };
        let (smaller_bits, larger_bits) = if left_d < right_d {
            (left_d, right_d)
        } else {
            (right_d, left_d)
        };

        // Distinct denominators with the same bit width cannot divide one
        // another. Otherwise, check the exact multiple before falling back to
        // cross-products. The existing checked-add work charge is paid above;
        // preflight transient storage and checkpoint before big-integer
        // remainder/division work.
        if smaller_bits < larger_bits {
            let division_scratch = bigint_payload_estimate(larger_bits)?.checked_mul(3).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "estimating divisible-denominator check scratch",
                },
            )?;
            tracker.preflight_working_memory(division_scratch)?;
            tracker.checkpoint()?;
            let remainder = larger % smaller;
            tracker.check_bits(remainder.bits())?;
            let is_divisible = remainder.is_zero();
            drop(remainder);
            if is_divisible {
                tracker.preflight_working_memory(division_scratch)?;
                tracker.checkpoint()?;
                let scale = larger / smaller;
                tracker.check_bits(scale.bits())?;
                let (scaled, unscaled, common_denominator) = if scale_left {
                    (left, right, right.denom())
                } else {
                    (right, left, left.denom())
                };
                let scaled_numerator_upper_bits =
                    scaled.numer().bits().checked_add(scale.bits()).ok_or(
                        ProbabilityError::ArithmeticOverflow {
                            operation: "preflighting divisible-denominator numerator scaling",
                        },
                    )?;
                let sum_upper_bits = scaled_numerator_upper_bits
                    .max(unscaled.numer().bits())
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "preflighting divisible-denominator numerator sum",
                    })?;
                let scaled_memory = bigint_payload_estimate(scale.bits())?
                    .checked_add(
                        bigint_payload_estimate(scaled_numerator_upper_bits)?
                            .checked_mul(2)
                            .ok_or(ProbabilityError::ArithmeticOverflow {
                                operation: "estimating divisible-denominator scaled numerator",
                            })?,
                    )
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "estimating divisible-denominator numerator storage",
                    })?;
                let result_memory =
                    rational_storage_estimate(sum_upper_bits, common_denominator.bits())?
                        .checked_mul(4)
                        .ok_or(ProbabilityError::ArithmeticOverflow {
                            operation: "estimating divisible-denominator addition temporaries",
                        })?;
                tracker.preflight_working_memory(
                    scaled_memory.checked_add(result_memory).ok_or(
                        ProbabilityError::ArithmeticOverflow {
                            operation: "estimating divisible-denominator addition storage",
                        },
                    )?,
                )?;
                tracker.checkpoint()?;
                let scaled_numerator = scaled.numer() * &scale;
                tracker.check_bits(scaled_numerator.bits())?;
                tracker.checkpoint()?;
                let numerator = scaled_numerator + unscaled.numer();
                tracker.check_bits(numerator.bits())?;
                tracker.checkpoint()?;
                let result = ExactProbability::new(numerator, common_denominator.clone());
                tracker.check_rational(&result)?;
                return Ok(result);
            }
        }
    }
    let (numerator_bits, denominator_bits) = if same_denominator {
        // Equal denominators need only the true numerator sum; avoid charging
        // for cross-products that this path does not form. This carry bound is
        // for scratch-memory preflight; the actual sum width is checked below.
        (
            left_n
                .max(right_n)
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "preflighting same-denominator rational addition",
                })?,
            left_d,
        )
    } else {
        // For unlike denominators use unreduced cross-product bounds and a
        // product-width denominator bound. These conservative pre-cancellation
        // widths can reject a small reduced result; scratch is separately
        // budgeted below as four estimated result payloads.
        let left_n_product =
            left_n
                .checked_add(right_d)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "preflighting rational addition numerator",
                })?;
        let right_n_product =
            right_n
                .checked_add(left_d)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "preflighting rational addition numerator",
                })?;
        let numerator_bits = left_n_product.max(right_n_product).checked_add(1).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "preflighting rational addition carry",
            },
        )?;
        let denominator_bits =
            left_d
                .checked_add(right_d)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "preflighting rational addition denominator",
                })?;
        (numerator_bits, denominator_bits)
    };
    if !same_denominator {
        // Preserve the unlike-denominator path's conservative pre-cancellation
        // integer-bit policy. The same-denominator carry width is only a memory
        // bound because its actual signed sum may fit in fewer bits.
        tracker.check_bits(numerator_bits)?;
    }
    tracker.check_bits(denominator_bits)?;

    let result_memory = rational_storage_estimate(numerator_bits, denominator_bits)?;
    let temporary_memory =
        result_memory
            .checked_mul(4)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating rational addition temporaries",
            })?;
    tracker.preflight_working_memory(temporary_memory)?;
    tracker.checkpoint()?;
    if same_denominator {
        let numerator = left.numer() + right.numer();
        tracker.check_bits(numerator.bits())?;
        Ok(ExactProbability::new(numerator, left.denom().clone()))
    } else {
        Ok(left.clone() + right.clone())
    }
}

#[cfg(feature = "expressions")]
pub(crate) fn checked_sub(
    left: &ExactProbability,
    right: &ExactProbability,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<ExactProbability, ProbabilityError> {
    tracker.checkpoint()?;
    tracker.check_rational(left)?;
    tracker.check_rational(right)?;
    tracker.charge_operations(1)?;
    let scratch = rational_storage_estimate(
        left.numer().bits().max(right.numer().bits()),
        left.denom().bits().max(right.denom().bits()),
    )?
    .checked_mul(2)
    .ok_or(ProbabilityError::ArithmeticOverflow {
        operation: "estimating rational subtraction scratch",
    })?;
    tracker.preflight_working_memory(scratch)?;
    tracker.checkpoint()?;
    let negated = -right.clone();
    checked_add(left, &negated, tracker)
}

#[cfg(any(test, feature = "expressions"))]
pub(crate) fn checked_mul(
    left: &ExactProbability,
    right: &ExactProbability,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<ExactProbability, ProbabilityError> {
    checked_product(left, right, tracker, false)
}

#[cfg(test)]
pub(crate) fn checked_div(
    left: &ExactProbability,
    right: &ExactProbability,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<ExactProbability, ProbabilityError> {
    if right.is_zero() {
        return Err(ProbabilityError::InvalidInput {
            field: "divisor",
            reason: ProbabilityInvalidInput::DivisionByZero,
        });
    }
    checked_product(left, right, tracker, true)
}

#[cfg(any(test, feature = "expressions"))]
fn checked_product(
    left: &ExactProbability,
    right: &ExactProbability,
    tracker: &mut ProbabilityTracker<'_>,
    divide: bool,
) -> Result<ExactProbability, ProbabilityError> {
    tracker.checkpoint()?;
    let (left_n, left_d) = tracker.check_rational(left)?;
    let (right_n, right_d) = tracker.check_rational(right)?;
    tracker.charge_operations(1)?;
    let (numerator_bits, denominator_bits) = if divide {
        (
            left_n
                .checked_add(right_d)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "preflighting rational division numerator",
                })?,
            left_d
                .checked_add(right_n)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "preflighting rational division denominator",
                })?,
        )
    } else {
        (
            left_n
                .checked_add(right_n)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "preflighting rational multiplication numerator",
                })?,
            left_d
                .checked_add(right_d)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "preflighting rational multiplication denominator",
                })?,
        )
    };
    tracker.check_bits(numerator_bits)?;
    tracker.check_bits(denominator_bits)?;

    let result_memory = rational_storage_estimate(numerator_bits, denominator_bits)?;
    tracker.preflight_working_memory(result_memory.checked_mul(3).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating rational product temporaries",
        },
    )?)?;
    tracker.checkpoint()?;
    if divide {
        Ok(left.clone() / right.clone())
    } else {
        Ok(left.clone() * right.clone())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "expressions")]
    use alloc::vec;

    use super::*;

    fn q(numerator: i64, denominator: i64) -> ExactProbability {
        ExactProbability::new(numerator.into(), denominator.into())
    }

    fn pmf<I>(
        rows: I,
        failure: ExactProbability,
        limits: ProbabilityLimits,
    ) -> Result<FinitePmf<i32>, ProbabilityError>
    where
        I: IntoIterator<Item = (i32, ExactProbability)>,
    {
        FinitePmf::try_new(rows, failure, limits, ProbabilityControl::new())
    }

    #[cfg(feature = "expressions")]
    fn accounted_builder_with_capture_growth(
        max_memory: Option<u64>,
        boundary: &core::cell::Cell<u64>,
        completed_rows: &core::cell::Cell<usize>,
    ) -> Result<FinitePmf<usize>, ProbabilityError> {
        let mut limits = ProbabilityLimits::unlimited();
        limits.max_estimated_memory_bytes = max_memory;
        let mut tracker = ProbabilityTracker::new(limits, ProbabilityControl::new())?;
        let mut owner = MemoryOwner::new();
        owner.replace(MemorySlot::External, 32, &mut tracker)?;
        let mut capture = BigInt::one();
        owner.replace(
            MemorySlot::ProducerCapture,
            bigint_payload_estimate(capture.bits())?,
            &mut tracker,
        )?;
        let mut next = 0_usize;
        FinitePmf::try_new_generated_accounted_with_tracker(
            move |tracker, owner| {
                let capture_bits = [8_u64, 128, 4096, 8192].get(next).copied();
                let Some(capture_bits) = capture_bits else {
                    return Ok(None);
                };
                assert_eq!(
                    owner.get(MemorySlot::ProducerCapture),
                    bigint_payload_estimate(capture.bits())?
                );
                let new_capture_memory = bigint_payload_estimate(capture_bits)?;
                if next == 2 {
                    assert!(owner.get(MemorySlot::PmfRawRows) > 0);
                    assert!(owner.get(MemorySlot::PmfRawPayload) > 0);
                    assert_eq!(
                        owner.get(MemorySlot::ProducerCapture),
                        bigint_payload_estimate(128)?
                    );
                    let named_live_components = [
                        MemorySlot::External,
                        MemorySlot::ProducerCapture,
                        MemorySlot::ProducerRow,
                        MemorySlot::PmfFailure,
                        MemorySlot::PmfRawRows,
                        MemorySlot::PmfRawPayload,
                        MemorySlot::PmfAggregateRows,
                        MemorySlot::PmfAggregatePayload,
                        MemorySlot::PmfScratch,
                        MemorySlot::PmfResult,
                    ]
                    .into_iter()
                    .map(|slot| owner.get(slot))
                    .sum::<u64>();
                    assert_eq!(owner.total(), named_live_components);
                    boundary.set(named_live_components + new_capture_memory);
                }
                owner.preflight(new_capture_memory, tracker)?;
                let next_capture = BigInt::one()
                    << usize::try_from(capture_bits - 1).map_err(|_| {
                        ProbabilityError::ArithmeticOverflow {
                            operation: "converting producer-capture fixture width",
                        }
                    })?;
                owner.replace(MemorySlot::ProducerCapture, new_capture_memory, tracker)?;
                let numerator_bits = next_capture.bits();
                let denominator = &next_capture << 2_usize;
                let row_memory = rational_storage_estimate(numerator_bits, denominator.bits())?;
                owner.preflight(row_memory, tracker)?;
                let mass = ExactProbability::new_raw(next_capture.clone(), denominator);
                capture = next_capture;
                owner.replace(MemorySlot::ProducerRow, row_memory, tracker)?;
                let outcome = next;
                next += 1;
                completed_rows.set(completed_rows.get() + 1);
                Ok(Some((outcome, mass)))
            },
            ExactProbability::zero(),
            &mut tracker,
            &mut owner,
        )
    }

    #[cfg(feature = "expressions")]
    #[test]
    fn producer_capture_growth_composes_with_live_pmf_builder_storage() {
        use core::cell::Cell;

        let observed_boundary = Cell::new(0_u64);
        let completed_rows = Cell::new(0_usize);
        let pmf = accounted_builder_with_capture_growth(None, &observed_boundary, &completed_rows)
            .unwrap();
        assert_eq!(completed_rows.get(), 4);
        assert_eq!(pmf.rows().len(), 4);
        assert_eq!(
            pmf.rows().map(|(_, mass)| mass.clone()).collect::<Vec<_>>(),
            vec![q(1, 4); 4]
        );

        let boundary = observed_boundary.get();
        assert!(boundary > 1);
        let bounded_completions = Cell::new(0_usize);
        assert_eq!(
            accounted_builder_with_capture_growth(
                Some(boundary - 1),
                &Cell::new(0_u64),
                &bounded_completions,
            ),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit: boundary - 1,
                attempted: boundary,
            })
        );
        assert_eq!(bounded_completions.get(), 2);
    }

    #[test]
    fn default_and_unlimited_limits_match_the_policy_contract() {
        assert_eq!(
            ProbabilityLimits::default(),
            ProbabilityLimits {
                max_distribution_entries: Some(100_000),
                max_intermediate_states: Some(1_000_000),
                max_elementary_operations: Some(10_000_000),
                max_numerator_denominator_bits: Some(65_536),
                max_estimated_memory_bytes: Some(64 * 1024 * 1024),
                max_elapsed: None,
            }
        );
        assert_eq!(
            ProbabilityLimits::unlimited(),
            ProbabilityLimits {
                max_distribution_entries: None,
                max_intermediate_states: None,
                max_elementary_operations: None,
                max_numerator_denominator_bits: None,
                max_estimated_memory_bytes: None,
                max_elapsed: None,
            }
        );
    }

    #[test]
    fn entries_and_intermediate_states_are_independent_exact_at_cap() {
        let rows = [(0, q(1, 2)), (1, q(1, 2))];
        let mut limits = ProbabilityLimits::unlimited();
        limits.max_distribution_entries = Some(2);
        limits.max_intermediate_states = Some(2);
        assert_eq!(pmf(rows.clone(), q(0, 1), limits).unwrap().rows().len(), 2);

        let mut limits = ProbabilityLimits::unlimited();
        limits.max_distribution_entries = Some(2);
        limits.max_intermediate_states = Some(1);
        assert_eq!(
            pmf(rows, q(0, 1), limits),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::IntermediateStates,
                limit: 1,
                attempted: 2,
            })
        );

        let duplicate_rows = [(0, q(1, 4)), (0, q(1, 4)), (1, q(1, 2))];
        let mut limits = ProbabilityLimits::unlimited();
        limits.max_distribution_entries = Some(1);
        limits.max_intermediate_states = Some(3);
        assert_eq!(
            pmf(duplicate_rows, q(0, 1), limits),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::DistributionEntries,
                limit: 1,
                attempted: 2,
            })
        );
    }

    #[test]
    fn operation_bit_and_memory_caps_are_independent_and_inclusive() {
        let operations = pmf([(0, q(1, 1))], q(0, 1), ProbabilityLimits::unlimited())
            .unwrap()
            .usage()
            .elementary_operations;
        let limits = ProbabilityLimits {
            max_elementary_operations: Some(operations),
            ..ProbabilityLimits::unlimited()
        };
        assert!(pmf([(0, q(1, 1))], q(0, 1), limits).is_ok());
        let limits = ProbabilityLimits {
            max_elementary_operations: Some(operations - 1),
            ..ProbabilityLimits::unlimited()
        };
        assert!(matches!(
            pmf([(0, q(1, 1))], q(0, 1), limits),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::ElementaryOperations,
                limit,
                attempted,
            }) if attempted == limit + 1
        ));

        let mut limits = ProbabilityLimits::unlimited();
        limits.max_numerator_denominator_bits = Some(1);
        assert!(pmf([(0, q(1, 1))], q(0, 1), limits).is_ok());
        limits.max_numerator_denominator_bits = Some(0);
        assert!(matches!(
            pmf([(0, q(1, 1))], q(0, 1), limits),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::IntegerBits,
                limit: 0,
                attempted: 1,
            })
        ));

        let mut unlimited = ProbabilityLimits::unlimited();
        let usage = pmf([(0, q(1, 1))], q(0, 1), unlimited).unwrap().usage();
        let memory_at_cap = usage.peak_estimated_memory_bytes;
        unlimited.max_estimated_memory_bytes = Some(memory_at_cap);
        assert!(pmf([(0, q(1, 1))], q(0, 1), unlimited).is_ok());
        unlimited.max_estimated_memory_bytes = Some(memory_at_cap - 1);
        assert!(matches!(
            pmf([(0, q(1, 1))], q(0, 1), unlimited),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit,
                attempted,
            }) if limit + 1 == attempted
        ));
    }

    #[test]
    fn positive_mass_and_explicit_failure_are_validated_without_renormalizing() {
        let valid = pmf(
            [(2, q(1, 4)), (1, q(1, 2)), (2, q(1, 4))],
            q(0, 1),
            ProbabilityLimits::default(),
        )
        .unwrap();
        let rows: Vec<_> = valid
            .rows()
            .map(|(outcome, mass)| (*outcome, mass.clone()))
            .collect();
        assert_eq!(rows, [(1, q(1, 2)), (2, q(1, 2))]);
        assert_eq!(valid.mass_of(&2), Some(&q(1, 2)));
        assert_eq!(valid.mass_of(&0), None);

        assert_eq!(
            pmf([(1, q(-1, 2))], q(3, 2), ProbabilityLimits::default()),
            Err(ProbabilityError::InvalidInput {
                field: "successful_mass",
                reason: ProbabilityInvalidInput::NegativeSuccessfulMass,
            })
        );
        assert_eq!(
            pmf([(1, q(1, 2))], q(-1, 2), ProbabilityLimits::default()),
            Err(ProbabilityError::InvalidInput {
                field: "failure_mass",
                reason: ProbabilityInvalidInput::NegativeFailureMass,
            })
        );
        assert_eq!(
            pmf([(1, q(1, 2))], q(0, 1), ProbabilityLimits::default()),
            Err(ProbabilityError::InvalidInput {
                field: "total_mass",
                reason: ProbabilityInvalidInput::TotalMassMustEqualOne,
            })
        );
        assert_eq!(
            pmf([], q(1, 1), ProbabilityLimits::default())
                .unwrap()
                .failure_mass(),
            &q(1, 1)
        );
    }

    #[test]
    fn cancellation_and_progress_are_cooperative_and_return_no_partial_pmf() {
        let mut callback_count = 0;
        let mut callback = |progress: ProbabilityProgress| {
            callback_count += 1;
            if progress.checkpoint == 3 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let control = ProbabilityControl::new().with_progress(&mut callback);
        let result = FinitePmf::try_new(
            [(0, q(1, 2)), (1, q(1, 2))],
            q(0, 1),
            ProbabilityLimits::default(),
            control,
        );
        assert_eq!(result, Err(ProbabilityError::Cancelled));
        assert_eq!(callback_count, 3);
    }

    #[test]
    fn fallible_sort_stops_comparing_on_charge_or_cancellation_failure() {
        use core::cell::Cell;

        let comparisons = Cell::new(0);
        let mut values = [3, 2, 1];
        let limits = ProbabilityLimits {
            max_elementary_operations: Some(2),
            ..ProbabilityLimits::unlimited()
        };
        let mut tracker = ProbabilityTracker::new(limits, ProbabilityControl::new()).unwrap();
        let result = fallible_sort_by(
            &mut values,
            |left, right| {
                comparisons.set(comparisons.get() + 1);
                left.cmp(right)
            },
            &mut tracker,
        );
        assert_eq!(
            result,
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::ElementaryOperations,
                limit: 2,
                attempted: 3,
            })
        );
        assert_eq!(comparisons.get(), 2);

        comparisons.set(0);
        let mut values = [3, 2, 1];
        let mut cancel_before_third_comparison = |progress: ProbabilityProgress| {
            if progress.checkpoint == 3 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let control = ProbabilityControl::new().with_progress(&mut cancel_before_third_comparison);
        let mut tracker = ProbabilityTracker::new(ProbabilityLimits::unlimited(), control).unwrap();
        let result = fallible_sort_by(
            &mut values,
            |left, right| {
                comparisons.set(comparisons.get() + 1);
                left.cmp(right)
            },
            &mut tracker,
        );
        assert_eq!(result, Err(ProbabilityError::Cancelled));
        assert_eq!(comparisons.get(), 2);
    }

    #[test]
    fn deadlines_use_supplied_monotonic_clock_and_fail_explicitly_without_one() {
        let limits = ProbabilityLimits {
            max_elapsed: Some(Duration::from_nanos(5)),
            ..ProbabilityLimits::default()
        };
        let mut ticks = [10_u64, 14, 15].into_iter();
        let mut clock = || ticks.next();
        let control = ProbabilityControl::new().with_monotonic_clock(&mut clock);
        assert_eq!(
            FinitePmf::try_new([(1, q(1, 1))], q(0, 1), limits, control),
            Err(ProbabilityError::TimedOut)
        );

        assert_eq!(
            FinitePmf::<i32>::try_new([], q(1, 1), limits, ProbabilityControl::new(),),
            Err(ProbabilityError::Unsupported {
                capability: "timeout",
                reason: "a monotonic host clock was not supplied",
            })
        );

        let mut ticks = [20_u64, 19].into_iter();
        let mut clock = || ticks.next();
        let control = ProbabilityControl::new().with_monotonic_clock(&mut clock);
        assert!(matches!(
            FinitePmf::try_new([(1, q(1, 1))], q(0, 1), limits, control),
            Err(ProbabilityError::InvalidInput {
                field: "monotonic_clock",
                reason: ProbabilityInvalidInput::ClockWentBackwards,
            })
        ));
    }

    #[test]
    fn exact_fractions_preserve_more_than_128_bits() {
        let denominator = BigInt::one() << 200_usize;
        let remaining = denominator.clone() - BigInt::one();
        let first = ExactProbability::new(remaining, denominator.clone());
        let second = ExactProbability::new(BigInt::one(), denominator);
        let distribution = pmf(
            [(0, first.clone()), (1, second.clone())],
            q(0, 1),
            ProbabilityLimits::default(),
        )
        .unwrap();
        assert_eq!(distribution.mass_of(&0), Some(&first));
        assert_eq!(distribution.mass_of(&1), Some(&second));
        assert!(distribution.mass_of(&0).unwrap().denom().bits() > 128);
    }

    #[test]
    fn divisible_denominator_addition_uses_actual_intermediate_widths() {
        let mut limits = ProbabilityLimits::unlimited();
        limits.max_numerator_denominator_bits = Some(9);
        let mut tracker = ProbabilityTracker::new(limits, ProbabilityControl::new()).unwrap();
        assert_eq!(
            checked_add(&q(1, 128), &q(1, 256), &mut tracker),
            Ok(q(3, 256))
        );

        let mut limits = ProbabilityLimits::unlimited();
        limits.max_numerator_denominator_bits = Some(11);
        let mut tracker = ProbabilityTracker::new(limits, ProbabilityControl::new()).unwrap();
        assert!(matches!(
            checked_add(&q(1_023, 512), &q(1_023, 1_024), &mut tracker),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::IntegerBits,
                limit: 11,
                attempted: 12,
            })
        ));
    }

    #[test]
    fn nondivisible_denominator_addition_keeps_conservative_preflight() {
        let mut limits = ProbabilityLimits::unlimited();
        limits.max_numerator_denominator_bits = Some(4);
        let mut tracker = ProbabilityTracker::new(limits, ProbabilityControl::new()).unwrap();
        assert!(matches!(
            checked_add(&q(1, 3), &q(1, 5), &mut tracker),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::IntegerBits,
                limit: 4,
                attempted: 5,
            })
        ));
    }

    #[test]
    fn arithmetic_preflight_rejects_bit_growth_before_bigint_operation() {
        let mut limits = ProbabilityLimits::unlimited();
        limits.max_numerator_denominator_bits = Some(2);
        let mut tracker = ProbabilityTracker::new(limits, ProbabilityControl::new()).unwrap();
        assert_eq!(checked_add(&q(1, 2), &q(1, 2), &mut tracker), Ok(q(1, 1)));

        limits.max_numerator_denominator_bits = Some(1);
        let mut tracker = ProbabilityTracker::new(limits, ProbabilityControl::new()).unwrap();
        assert!(matches!(
            checked_add(&q(1, 2), &q(1, 2), &mut tracker),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::IntegerBits,
                limit: 1,
                attempted: 2,
            })
        ));

        let mut tracker =
            ProbabilityTracker::new(ProbabilityLimits::unlimited(), ProbabilityControl::new())
                .unwrap();
        assert_eq!(checked_mul(&q(2, 3), &q(3, 5), &mut tracker), Ok(q(2, 5)));
        assert_eq!(checked_div(&q(2, 3), &q(4, 5), &mut tracker), Ok(q(5, 6)));
        assert_eq!(
            checked_div(&q(2, 3), &q(0, 1), &mut tracker),
            Err(ProbabilityError::InvalidInput {
                field: "divisor",
                reason: ProbabilityInvalidInput::DivisionByZero,
            })
        );
    }
}
