//! Bounded operation-local live-memory ownership for composed probability work.
//!
//! An owner has a fixed set of named components. Updating one component keeps
//! all siblings live; only the checked sum is synchronized with the shared
//! tracker. The owner is a scoped accounting value, not a cumulative meter.

use alloc::vec::Vec;

use super::ProbabilityError;
use super::budget::{ProbabilityTracker, vector_storage_estimate};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub(crate) enum MemorySlot {
    #[cfg(any(test, feature = "expressions"))]
    External,
    #[cfg(any(test, feature = "expressions"))]
    RawFaceRows,
    #[cfg(feature = "expressions")]
    RawFacePayload,
    #[cfg(feature = "expressions")]
    InitialFaceRows,
    #[cfg(feature = "expressions")]
    InitialFacePayload,
    #[cfg(any(test, feature = "expressions"))]
    FrontierRows,
    #[cfg(feature = "expressions")]
    FrontierPayload,
    #[cfg(any(test, feature = "expressions"))]
    NextFrontierRows,
    #[cfg(feature = "expressions")]
    NextFrontierPayload,
    #[cfg(any(test, feature = "expressions"))]
    ProducerCapture,
    ProducerRow,
    PmfFailure,
    PmfRawRows,
    PmfRawPayload,
    PmfAggregateRows,
    PmfAggregatePayload,
    PmfScratch,
    #[cfg(feature = "expressions")]
    SelectionScratch,
    #[cfg(feature = "expressions")]
    ConditionalSupport,
    #[cfg(feature = "expressions")]
    ConditionalScratch,
    #[cfg(feature = "expressions")]
    ConditionalDenominator,
    #[cfg(feature = "expressions")]
    ConditionalScale,
    #[cfg(feature = "expressions")]
    ConditionalPower,
    #[cfg(feature = "expressions")]
    ConditionalNextDenominator,
    #[cfg(feature = "expressions")]
    ProfileAxes,
    #[cfg(feature = "expressions")]
    ProfileBindings,
    #[cfg(feature = "expressions")]
    ProfileOdometer,
    #[cfg(feature = "expressions")]
    ProfileRawFaces,
    #[cfg(feature = "expressions")]
    ProfileOutcomes,
    #[cfg(feature = "expressions")]
    ProfileCapture,
    #[cfg(feature = "expressions")]
    ProfilePreflightStates,
    #[cfg(feature = "expressions")]
    ProfilePreflightKnownValues,
    #[cfg(feature = "expressions")]
    ProfilePreflightStack,
    #[cfg(feature = "expressions")]
    ProfileEvaluationDerived,
    #[cfg(feature = "expressions")]
    ProfileEvaluationStack,
    #[cfg(feature = "expressions")]
    ProfileEvaluationOutputs,
    #[cfg(feature = "expressions")]
    FourFaam6Modifiers,
    #[cfg(feature = "expressions")]
    FourFaam6AdvantageSources,
    #[cfg(feature = "expressions")]
    FourFaam6IndependentShifts,
    #[cfg(feature = "expressions")]
    FourFaam6Statistics,
    PmfResult,
}

const SLOT_COUNT: usize = MemorySlot::PmfResult as usize + 1;

/// Private fixed-capacity ownership ledger for one nested probability phase.
///
/// `replace`, `add`, `release`, and `transfer` are checked and synchronize the
/// aggregate live estimate before committing local changes. Dropping the owner
/// ends the scope; callers must retain or hand off any successful result before
/// doing so. On `Err` (including cancellation), the whole operation-local
/// owner is discarded with the failed operation. The tracker's usage peak is
/// intentionally monotonic and is not reset when a phase or owner is dropped.
#[derive(Debug)]
pub(crate) struct MemoryOwner {
    slots: [u64; SLOT_COUNT],
    total: u64,
}

impl MemoryOwner {
    #[cfg(any(test, feature = "expressions"))]
    pub(crate) const fn new() -> Self {
        Self {
            slots: [0; SLOT_COUNT],
            total: 0,
        }
    }

    #[cfg(any(test, feature = "expressions"))]
    pub(crate) const fn total(&self) -> u64 {
        self.total
    }

    pub(crate) const fn get(&self, slot: MemorySlot) -> u64 {
        self.slots[slot as usize]
    }

    pub(crate) fn replace(
        &mut self,
        slot: MemorySlot,
        bytes: u64,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<(), ProbabilityError> {
        let index = slot as usize;
        let previous = self.slots[index];
        let total = self
            .total
            .checked_sub(previous)
            .and_then(|current| current.checked_add(bytes))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "updating probability memory ownership",
            })?;
        tracker.replace_live_memory_floor(total)?;
        self.slots[index] = bytes;
        self.total = total;
        Ok(())
    }

    #[cfg(feature = "expressions")]
    pub(crate) fn add(
        &mut self,
        slot: MemorySlot,
        bytes: u64,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<(), ProbabilityError> {
        let next = self.slots[slot as usize].checked_add(bytes).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "growing probability memory ownership",
            },
        )?;
        self.replace(slot, next, tracker)
    }

    /// Release a component only after its allocation/payload was dropped.
    pub(crate) fn release(
        &mut self,
        slot: MemorySlot,
        bytes: u64,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<(), ProbabilityError> {
        let next = self.slots[slot as usize].checked_sub(bytes).ok_or(
            ProbabilityError::AnalysisInvariant {
                description: "probability memory release exceeds its owner slot",
            },
        )?;
        self.replace(slot, next, tracker)
    }

    /// Atomically replace one slot while consuming another slot's charge.
    /// This is useful at an ownership handoff where the destination estimate
    /// is reconciled as a just-created value becomes retained.
    pub(crate) fn reassign(
        &mut self,
        from: MemorySlot,
        consumed: u64,
        to: MemorySlot,
        replacement: u64,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<(), ProbabilityError> {
        let source = self.slots[from as usize].checked_sub(consumed).ok_or(
            ProbabilityError::AnalysisInvariant {
                description: "probability memory handoff exceeds its source slot",
            },
        )?;
        let total = self
            .total
            .checked_sub(consumed)
            .and_then(|current| current.checked_sub(self.slots[to as usize]))
            .and_then(|current| current.checked_add(replacement))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "reconciling probability memory handoff",
            })?;
        tracker.replace_live_memory_floor(total)?;
        self.slots[from as usize] = source;
        self.slots[to as usize] = replacement;
        self.total = total;
        Ok(())
    }

    /// Move an existing charge without creating or releasing live storage.
    pub(crate) fn transfer(
        &mut self,
        from: MemorySlot,
        to: MemorySlot,
        bytes: u64,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<(), ProbabilityError> {
        if from == to {
            return Ok(());
        }
        let source = self.slots[from as usize].checked_sub(bytes).ok_or(
            ProbabilityError::AnalysisInvariant {
                description: "probability memory transfer exceeds its source slot",
            },
        )?;
        let target = self.slots[to as usize].checked_add(bytes).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "transferring probability memory ownership",
            },
        )?;
        tracker.replace_live_memory_floor(self.total)?;
        self.slots[from as usize] = source;
        self.slots[to as usize] = target;
        Ok(())
    }

    /// Preflight additional simultaneously live storage before allocation or
    /// arithmetic. Unlike a peak-only observation, the current owner total is
    /// always the checked live base.
    pub(crate) fn preflight(
        &self,
        additional: u64,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<(), ProbabilityError> {
        tracker.replace_live_memory_floor(self.total)?;
        tracker.preflight_working_memory(additional)
    }

    /// Reserve a vector while old capacity and requested replacement capacity
    /// overlap in the preflight, then reconcile the actual capacity at once.
    pub(crate) fn reserve_vec<T>(
        &mut self,
        slot: MemorySlot,
        vector: &mut Vec<T>,
        required_len: usize,
        collection: &'static str,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<(), ProbabilityError> {
        let old_capacity = vector.capacity();
        let old_bytes = vector_storage_estimate::<T>(old_capacity)?;
        self.replace(slot, old_bytes, tracker)?;
        if required_len <= old_capacity {
            return Ok(());
        }

        let requested_capacity = if old_capacity == 0 {
            required_len.max(4)
        } else {
            old_capacity
                .checked_mul(2)
                .unwrap_or(required_len)
                .max(required_len)
        };
        let requested_bytes = vector_storage_estimate::<T>(requested_capacity)?;
        self.preflight(requested_bytes, tracker)?;
        vector
            .try_reserve_exact(requested_capacity - vector.len())
            .map_err(|_| ProbabilityError::AllocationFailed { collection })?;
        let actual_bytes = vector_storage_estimate::<T>(vector.capacity())?;
        self.replace(slot, actual_bytes, tracker)
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::probability::{ProbabilityControl, ProbabilityLimits, ProbabilityResource};

    fn new_tracker(limit: u64) -> ProbabilityTracker<'static> {
        ProbabilityTracker::new(
            ProbabilityLimits {
                max_estimated_memory_bytes: Some(limit),
                ..ProbabilityLimits::unlimited()
            },
            ProbabilityControl::new(),
        )
        .unwrap()
    }

    #[test]
    fn component_updates_preserve_siblings_and_transfer_without_duplication() {
        let mut tracker = new_tracker(100);
        let mut owner = MemoryOwner::new();
        owner
            .replace(MemorySlot::External, 20, &mut tracker)
            .unwrap();
        owner
            .replace(MemorySlot::FrontierRows, 30, &mut tracker)
            .unwrap();
        owner
            .replace(MemorySlot::ProducerCapture, 10, &mut tracker)
            .unwrap();
        owner
            .transfer(
                MemorySlot::FrontierRows,
                MemorySlot::NextFrontierRows,
                12,
                &mut tracker,
            )
            .unwrap();
        assert_eq!(owner.total(), 60);
        assert_eq!(owner.get(MemorySlot::External), 20);
        assert_eq!(owner.get(MemorySlot::FrontierRows), 18);
        assert_eq!(owner.get(MemorySlot::NextFrontierRows), 12);
        assert_eq!(owner.get(MemorySlot::ProducerCapture), 10);

        let mut sibling_rejection = new_tracker(59);
        let mut bounded_owner = MemoryOwner::new();
        bounded_owner
            .replace(MemorySlot::External, 20, &mut sibling_rejection)
            .unwrap();
        bounded_owner
            .replace(MemorySlot::FrontierRows, 30, &mut sibling_rejection)
            .unwrap();
        assert!(matches!(
            bounded_owner.replace(MemorySlot::ProducerCapture, 10, &mut sibling_rejection),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit: 59,
                attempted: 60,
            })
        ));
        assert_eq!(bounded_owner.get(MemorySlot::External), 20);
        assert_eq!(bounded_owner.get(MemorySlot::FrontierRows), 30);
        assert_eq!(bounded_owner.get(MemorySlot::ProducerCapture), 0);
        assert_eq!(bounded_owner.total(), 50);
    }

    #[test]
    fn owner_reservation_preflights_overlap_and_reconciles_capacity() {
        let mut probe = new_tracker(u64::MAX);
        let mut owner = MemoryOwner::new();
        owner.replace(MemorySlot::External, 8, &mut probe).unwrap();
        let mut values = Vec::<u32>::new();
        owner
            .reserve_vec(MemorySlot::RawFaceRows, &mut values, 1, "probe", &mut probe)
            .unwrap();
        let actual = vector_storage_estimate::<u32>(values.capacity()).unwrap();
        assert_eq!(owner.get(MemorySlot::RawFaceRows), actual);
        assert_eq!(owner.total(), 8 + actual);

        let mut old = vec![0_u32; 1];
        let old_capacity = old.capacity();
        let old_bytes = vector_storage_estimate::<u32>(old_capacity).unwrap();
        let requested = old_capacity.checked_mul(2).unwrap().max(old_capacity + 1);
        let replacement = vector_storage_estimate::<u32>(requested).unwrap();
        let cap = 8 + old_bytes + replacement - 1;
        let mut too_small = new_tracker(cap);
        let mut full = MemoryOwner::new();
        full.replace(MemorySlot::External, 8, &mut too_small)
            .unwrap();
        full.reserve_vec(
            MemorySlot::RawFaceRows,
            &mut old,
            old_capacity,
            "probe",
            &mut too_small,
        )
        .unwrap();
        assert!(matches!(
            full.reserve_vec(MemorySlot::RawFaceRows, &mut old, old_capacity + 1, "probe", &mut too_small),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit,
                attempted,
            }) if limit == cap && attempted == cap + 1
        ));
        assert_eq!(old.capacity(), old_capacity);
        assert_eq!(full.get(MemorySlot::RawFaceRows), old_bytes);
        assert_eq!(full.total(), 8 + old_bytes);
    }

    #[cfg(feature = "expressions")]
    #[test]
    fn checked_component_overflow_is_reported() {
        let mut tracker = new_tracker(u64::MAX);
        let mut owner = MemoryOwner::new();
        owner
            .replace(MemorySlot::External, u64::MAX, &mut tracker)
            .unwrap();
        assert!(matches!(
            owner.add(MemorySlot::External, 1, &mut tracker),
            Err(ProbabilityError::ArithmeticOverflow { .. })
        ));
        assert_eq!(owner.total(), u64::MAX);
    }
}
