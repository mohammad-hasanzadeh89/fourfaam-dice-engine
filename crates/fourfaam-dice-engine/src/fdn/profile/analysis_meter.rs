//! Private, probability-neutral hooks for bounded profile analysis.
//!
//! A meter's `false` return is an explicit interruption sentinel. Meter
//! adapters must latch the precise budget/cancellation error before returning
//! `false`; profile code propagates `ProfileAnalysisError::MeterInterrupted`
//! without converting it to a numerical `ProfileError`. Release/cancel hooks
//! are unconditional bookkeeping and cannot interrupt.

use super::error::ProfileError;

/// The kind of actual metered work. Preflight lower-bound accounting is kept
/// distinct from evaluation work so callers do not mistake it for completed
/// sample-dependent evaluation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProfileAnalysisWorkKind {
    /// Typed-input and abstract-plan structural walks.
    PreflightStructure,
    /// Work spent calculating preflight's conservative minimum-work bound.
    PreflightMinimumWork,
    /// Ordered sample-binding checks and canonical evaluator work units.
    EvaluationProfileUnits,
    /// Output/dependency/frame walks not represented by profile work units.
    EvaluationStructure,
}

/// Canonical profile-owned temporary buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProfileAnalysisBuffer {
    /// Abstract-value state cache used by input-only preflight.
    PreflightStates,
    /// Known abstract values retained during preflight.
    PreflightKnownValues,
    /// Explicit dependency stack used by preflight.
    PreflightStack,
    /// Derived-value cache retained by successful evaluation results.
    EvaluationDerived,
    /// Explicit dependency stack used by evaluation.
    EvaluationStack,
    /// Ordered output values retained by successful evaluation results.
    EvaluationOutputs,
}

/// A pre-allocation reservation request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ProfileAllocationPlan {
    /// Buffer being reserved or replaced.
    pub(crate) buffer: ProfileAnalysisBuffer,
    /// Minimum requested capacity in bytes, excluding any old allocation.
    pub(crate) planned_capacity_bytes: u64,
    /// Existing capacity that can overlap the replacement allocation.
    pub(crate) replacement_overlap_bytes: u64,
}

/// Actual vector capacity following a successful reserve.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ProfileAllocationAcquired {
    /// Buffer being reserved or replaced.
    pub(crate) buffer: ProfileAnalysisBuffer,
    /// Minimum requested capacity in bytes.
    pub(crate) planned_capacity_bytes: u64,
    /// Old capacity whose storage was replaced; zero for first allocation.
    pub(crate) replaced_capacity_bytes: u64,
    /// Actual capacity in bytes reported by `Vec::capacity`.
    pub(crate) actual_capacity_bytes: u64,
}

/// A live allocation after its owning vector has been dropped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ProfileAllocationRelease {
    /// Buffer whose storage is no longer live.
    pub(crate) buffer: ProfileAnalysisBuffer,
    /// Actual capacity in bytes reported by `Vec::capacity` before drop.
    pub(crate) actual_capacity_bytes: u64,
}

/// Neutral callbacks for the canonical profile preflight/evaluator.
///
/// `charge_work` is called before the reported work. `before_allocation` is
/// called before reserve and sees planned capacity plus any replacement
/// overlap. If it returns `false`, no reserve occurred and no acquire/release
/// callback follows for that plan. After a successful reserve,
/// `allocation_acquired` reconciles the plan with actual capacity. If it
/// returns `false`, the owning vector is dropped and its actual capacity is
/// released before returning; the adapter must preserve the precise latched
/// cause during this rollback. A failed allocator reserve calls
/// `allocation_cancelled` to undo the accepted plan, with no acquire/release
/// event. `allocation_released` is called only after storage has been dropped.
/// On successful evaluation, the probability-facing projection is scoped:
/// the evaluator's retained vectors live only inside that call, and release
/// events go to the same mutably borrowed meter before it returns. Return
/// `false` only after latching the exact interruption in the adapter; this is
/// the explicit sentinel contract used by downstream probability code.
pub(crate) trait ProfileAnalysisMeter {
    /// Check and account work before it is performed.
    fn charge_work(&mut self, kind: ProfileAnalysisWorkKind, units: u64) -> bool;

    /// Check planned memory before calling `Vec::try_reserve*`.
    fn before_allocation(&mut self, plan: ProfileAllocationPlan) -> bool;

    /// Reconcile actual capacity after a successful reserve.
    fn allocation_acquired(&mut self, allocation: ProfileAllocationAcquired) -> bool;

    /// Undo a planned replacement when the allocator rejects a reserve.
    fn allocation_cancelled(&mut self, plan: ProfileAllocationPlan);

    /// Release capacity after the owning vector has been dropped.
    fn allocation_released(&mut self, allocation: ProfileAllocationRelease);
}

/// Typed distinction between a canonical profile failure and an outer meter
/// interruption. This is crate-private and does not change `ProfileError`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProfileAnalysisError {
    /// Existing canonical profile validation/evaluation failure.
    Profile(ProfileError),
    /// A meter rejected work or a memory reservation.
    MeterInterrupted,
}

impl From<ProfileError> for ProfileAnalysisError {
    fn from(error: ProfileError) -> Self {
        Self::Profile(error)
    }
}

impl ProfileAnalysisError {
    pub(crate) fn into_profile_error(self) -> ProfileError {
        match self {
            Self::Profile(error) => error,
            Self::MeterInterrupted => {
                unreachable!("an unmetered profile path cannot be interrupted")
            }
        }
    }
}
