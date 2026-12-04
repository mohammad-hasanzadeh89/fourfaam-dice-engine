//! Shared accounting and conservative preflight for exact probability work.

use core::{mem::size_of, ops::ControlFlow};

use super::{
    ProbabilityControl, ProbabilityError, ProbabilityLimits, ProbabilityProgress,
    ProbabilityResource, ProbabilityUsage,
};
use num_rational::BigRational;

/// One operation-local accounting tracker shared by probability algorithms.
///
/// This is deliberately crate-private: domain solvers share its accounting
/// contract, while public entry points own their complete operation and never
/// expose partial state after a failed budget, cancellation, or timeout check.
pub(crate) struct ProbabilityTracker<'a> {
    limits: ProbabilityLimits,
    usage: ProbabilityUsage,
    control: ProbabilityControl<'a>,
    start_tick_ns: Option<u64>,
    live_memory_estimate: u64,
    /// Engine-owned memory that remains live outside the PMF builder's local buffers.
    live_memory_floor: u64,
    /// Retained storage estimate from the most recently completed PMF builder.
    #[cfg(feature = "expressions")]
    last_pmf_retained_memory: Option<u64>,
    checkpoint_count: u64,
}

impl<'a> ProbabilityTracker<'a> {
    pub(crate) fn new(
        limits: ProbabilityLimits,
        mut control: ProbabilityControl<'a>,
    ) -> Result<Self, ProbabilityError> {
        let start_tick_ns = if limits.max_elapsed.is_some() {
            Some(control.read_clock()?)
        } else {
            None
        };
        Ok(Self {
            limits,
            usage: ProbabilityUsage::default(),
            control,
            start_tick_ns,
            live_memory_estimate: 0,
            live_memory_floor: 0,
            #[cfg(feature = "expressions")]
            last_pmf_retained_memory: None,
            checkpoint_count: 0,
        })
    }

    pub(crate) const fn usage(&self) -> ProbabilityUsage {
        self.usage
    }

    pub(crate) const fn live_memory_floor(&self) -> u64 {
        self.live_memory_floor
    }

    /// Return the retained-memory estimate from the most recently completed PMF.
    #[cfg(feature = "expressions")]
    pub(crate) fn last_pmf_retained_memory(&self) -> Result<u64, ProbabilityError> {
        self.last_pmf_retained_memory
            .ok_or(ProbabilityError::AnalysisInvariant {
                description: "completed PMF retained-memory estimate is missing",
            })
    }

    #[cfg(feature = "expressions")]
    pub(crate) fn record_pmf_retained_memory(&mut self, bytes: u64) {
        self.last_pmf_retained_memory = Some(bytes);
    }

    pub(crate) fn checkpoint(&mut self) -> Result<(), ProbabilityError> {
        if let (Some(limit), Some(start)) = (self.limits.max_elapsed, self.start_tick_ns) {
            let now = self.control.read_clock()?;
            let elapsed = now
                .checked_sub(start)
                .ok_or(ProbabilityError::InvalidInput {
                    field: "monotonic_clock",
                    reason: super::ProbabilityInvalidInput::ClockWentBackwards,
                })?;
            if u128::from(elapsed) >= limit.as_nanos() {
                return Err(ProbabilityError::TimedOut);
            }
        }

        self.checkpoint_count =
            self.checkpoint_count
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting probability checkpoints",
                })?;
        if let Some(callback) = self.control.progress.as_deref_mut()
            && let ControlFlow::Break(()) = callback(ProbabilityProgress {
                checkpoint: self.checkpoint_count,
                usage: self.usage,
            })
        {
            return Err(ProbabilityError::Cancelled);
        }
        Ok(())
    }

    pub(crate) fn check_distribution_entries(
        &mut self,
        count: usize,
    ) -> Result<(), ProbabilityError> {
        self.observe_count(
            count,
            self.limits.max_distribution_entries,
            ProbabilityResource::DistributionEntries,
            |usage, attempted| {
                usage.peak_distribution_entries = usage.peak_distribution_entries.max(attempted);
            },
        )
    }

    pub(crate) fn check_intermediate_states(
        &mut self,
        count: usize,
    ) -> Result<(), ProbabilityError> {
        let attempted = u64::try_from(count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting a probability state count to u64",
        })?;
        self.check_intermediate_state_count(attempted)
    }

    /// Check a previously checked cardinality without narrowing it through the
    /// host's `usize` representation.
    pub(crate) fn check_intermediate_state_count(
        &mut self,
        attempted: u64,
    ) -> Result<(), ProbabilityError> {
        check_cap(
            ProbabilityResource::IntermediateStates,
            self.limits.max_intermediate_states,
            attempted,
        )?;
        self.usage.peak_intermediate_states = self.usage.peak_intermediate_states.max(attempted);
        Ok(())
    }

    fn observe_count(
        &mut self,
        count: usize,
        limit: Option<u64>,
        resource: ProbabilityResource,
        update: impl FnOnce(&mut ProbabilityUsage, u64),
    ) -> Result<(), ProbabilityError> {
        let attempted = u64::try_from(count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting a probability state count to u64",
        })?;
        check_cap(resource, limit, attempted)?;
        update(&mut self.usage, attempted);
        Ok(())
    }

    /// Charge one deterministic engine-level elementary operation.
    pub(crate) fn charge_operations(&mut self, count: u64) -> Result<(), ProbabilityError> {
        let attempted = self.usage.elementary_operations.checked_add(count).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "incrementing the probability operation counter",
            },
        )?;
        check_cap(
            ProbabilityResource::ElementaryOperations,
            self.limits.max_elementary_operations,
            attempted,
        )?;
        self.usage.elementary_operations = attempted;
        Ok(())
    }

    pub(crate) fn check_rational(
        &self,
        value: &BigRational,
    ) -> Result<(u64, u64), ProbabilityError> {
        if value.denom().bits() == 0 {
            return Err(ProbabilityError::InvalidInput {
                field: "rational",
                reason: super::ProbabilityInvalidInput::ZeroDenominator,
            });
        }
        let numerator_bits = value.numer().bits();
        let denominator_bits = value.denom().bits();
        self.check_bits(numerator_bits)?;
        self.check_bits(denominator_bits)?;
        Ok((numerator_bits, denominator_bits))
    }

    pub(crate) fn check_bits(&self, bits: u64) -> Result<(), ProbabilityError> {
        check_cap(
            ProbabilityResource::IntegerBits,
            self.limits.max_numerator_denominator_bits,
            bits,
        )
    }

    /// Include persistent operation-owned values in all subsequent memory estimates.
    pub(crate) fn set_live_memory_floor(&mut self, bytes: u64) -> Result<(), ProbabilityError> {
        check_cap(
            ProbabilityResource::EstimatedMemoryBytes,
            self.limits.max_estimated_memory_bytes,
            bytes,
        )?;
        self.live_memory_floor = bytes;
        self.live_memory_estimate = self.live_memory_estimate.max(bytes);
        self.usage.peak_estimated_memory_bytes = self.usage.peak_estimated_memory_bytes.max(bytes);
        Ok(())
    }

    /// Replace the operation's retained external-memory floor at a phase
    /// boundary. Unlike `set_live_memory_floor`, this permits consumed child
    /// PMFs to leave the live set; the peak remains monotone. Callers must
    /// only use it after temporary builder buffers and consumed inputs have
    /// actually been dropped.
    pub(crate) fn replace_live_memory_floor(&mut self, bytes: u64) -> Result<(), ProbabilityError> {
        check_cap(
            ProbabilityResource::EstimatedMemoryBytes,
            self.limits.max_estimated_memory_bytes,
            bytes,
        )?;
        self.live_memory_floor = bytes;
        self.live_memory_estimate = bytes;
        self.usage.peak_estimated_memory_bytes = self.usage.peak_estimated_memory_bytes.max(bytes);
        Ok(())
    }

    /// Account for an engine-owned live-memory estimate before allocating.
    pub(crate) fn observe_live_memory(&mut self, bytes: u64) -> Result<(), ProbabilityError> {
        let attempted = bytes.checked_add(self.live_memory_floor).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "including persistent probability memory",
            },
        )?;
        self.observe_memory_peak(attempted)?;
        self.live_memory_estimate = attempted;
        Ok(())
    }

    /// Preflight transient memory while the currently accounted values remain live.
    pub(crate) fn preflight_working_memory(
        &mut self,
        additional_bytes: u64,
    ) -> Result<(), ProbabilityError> {
        let attempted = self
            .live_memory_estimate
            .checked_add(additional_bytes)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating probability working memory",
            })?;
        self.observe_memory_peak(attempted)
    }

    fn observe_memory_peak(&mut self, attempted: u64) -> Result<(), ProbabilityError> {
        check_cap(
            ProbabilityResource::EstimatedMemoryBytes,
            self.limits.max_estimated_memory_bytes,
            attempted,
        )?;
        self.usage.peak_estimated_memory_bytes =
            self.usage.peak_estimated_memory_bytes.max(attempted);
        Ok(())
    }
}

impl ProbabilityControl<'_> {
    fn read_clock(&mut self) -> Result<u64, ProbabilityError> {
        let Some(clock) = self.clock.as_deref_mut() else {
            return Err(ProbabilityError::Unsupported {
                capability: "timeout",
                reason: "a monotonic host clock was not supplied",
            });
        };
        clock().ok_or(ProbabilityError::Unsupported {
            capability: "timeout",
            reason: "the supplied monotonic host clock is unavailable",
        })
    }
}

fn check_cap(
    resource: ProbabilityResource,
    limit: Option<u64>,
    attempted: u64,
) -> Result<(), ProbabilityError> {
    if let Some(limit) = limit
        && attempted > limit
    {
        return Err(ProbabilityError::BudgetExceeded {
            resource,
            limit,
            attempted,
        });
    }
    Ok(())
}

/// Conservative storage estimate for one exact fraction's BigInt payloads.
///
/// The estimate includes twice the payload size to allow for integer capacity
/// slack, plus the inline `BigRational` representation. It is an engine policy
/// estimate, not an allocator or process-memory measurement.
pub(crate) fn rational_storage_estimate(
    numerator_bits: u64,
    denominator_bits: u64,
) -> Result<u64, ProbabilityError> {
    let fixed = u64::try_from(size_of::<BigRational>()).map_err(|_| {
        ProbabilityError::ArithmeticOverflow {
            operation: "converting rational storage size to u64",
        }
    })?;
    let numerator = bigint_payload_estimate(numerator_bits)?;
    let denominator = bigint_payload_estimate(denominator_bits)?;
    fixed
        .checked_add(numerator)
        .and_then(|bytes| bytes.checked_add(denominator))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating rational storage",
        })
}

pub(crate) fn bigint_payload_estimate(bits: u64) -> Result<u64, ProbabilityError> {
    let bytes = bits
        .checked_add(7)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "rounding a BigInt bit count to bytes",
        })?
        / 8;
    bytes
        .checked_mul(2)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating BigInt capacity",
        })
}

/// Estimate the inline storage for a vector at its supplied capacity.
pub(crate) fn vector_storage_estimate<T>(capacity: usize) -> Result<u64, ProbabilityError> {
    let inline =
        u64::try_from(size_of::<T>()).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting vector element size to u64",
        })?;
    let capacity = u64::try_from(capacity).map_err(|_| ProbabilityError::ArithmeticOverflow {
        operation: "converting vector capacity to u64",
    })?;
    capacity
        .checked_mul(inline)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating probability vector storage",
        })
}
