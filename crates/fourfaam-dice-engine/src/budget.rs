//! Checked per-operation work and RNG accounting.

use crate::error::{CounterKind, Error, ResourceLimit};
use crate::limits::{Limits, check_limit};
use crate::rng::RawU64Rng;

/// Usage accumulated by a [`Budget`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct BudgetUsage {
    /// Explicitly charged deterministic work units.
    pub work_units: u64,
    /// Logical sample/die draws begun.
    pub logical_draws: u64,
    /// Raw provider calls, including candidates rejected by sampling.
    pub raw_rng_calls: u64,
}

/// Checked counters and configured limits for one operation/evaluation.
///
/// A budget never rolls back counters or provider state. A logical draw should
/// be recorded only after static input validation and before sampling starts.
/// Every raw provider invocation must go through [`Budget::next_raw_u64`]; it
/// is charged immediately before the provider is called, so rejected values
/// count and a runtime failure never promises provider-state rollback.
#[derive(Debug)]
pub struct Budget {
    limits: Limits,
    usage: BudgetUsage,
}

impl Budget {
    /// Start a fresh operation with the supplied limits.
    #[must_use]
    pub const fn new(limits: Limits) -> Self {
        Self {
            limits,
            usage: BudgetUsage {
                work_units: 0,
                logical_draws: 0,
                raw_rng_calls: 0,
            },
        }
    }

    /// Return the limits for this operation.
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// Return a snapshot of current accounting.
    #[must_use]
    pub const fn usage(&self) -> BudgetUsage {
        self.usage
    }

    /// Charge deterministic work before performing it.
    pub fn charge_work(&mut self, units: u64) -> Result<(), Error> {
        let next = checked_increment(
            self.usage.work_units,
            units,
            self.limits.max_work_units,
            ResourceLimit::WorkUnits,
            CounterKind::WorkUnits,
        )?;
        self.usage.work_units = next;
        Ok(())
    }

    /// Check whether `count` more logical draws fit without charging them.
    ///
    /// Bulk operations use this before allocating traces or consuming RNG so a
    /// statically knowable draw-limit failure leaves both untouched.
    pub fn preflight_draws(&self, count: u64) -> Result<(), Error> {
        checked_increment(
            self.usage.logical_draws,
            count,
            self.limits.max_logical_draws,
            ResourceLimit::LogicalDraws,
            CounterKind::LogicalDraws,
        )
        .map(|_| ())
    }

    /// Check whether `units` more work units fit without charging them.
    ///
    /// This is useful for validating a statically knowable minimum amount of
    /// work before an operation starts; actual work is still charged immediately
    /// before it is performed.
    pub fn preflight_work(&self, units: u64) -> Result<(), Error> {
        checked_increment(
            self.usage.work_units,
            units,
            self.limits.max_work_units,
            ResourceLimit::WorkUnits,
            CounterKind::WorkUnits,
        )
        .map(|_| ())
    }

    /// Check whether `count` more raw provider calls fit without charging them.
    ///
    /// Use this to reject statically knowable minimum raw-call requirements
    /// before beginning draws, allocating result traces, or consuming provider
    /// state. Additional calls caused by rejection sampling remain runtime
    /// events and are charged by [`Budget::next_raw_u64`].
    pub fn preflight_raw_calls(&self, count: u64) -> Result<(), Error> {
        checked_increment(
            self.usage.raw_rng_calls,
            count,
            self.limits.max_raw_rng_calls,
            ResourceLimit::RawRngCalls,
            CounterKind::RawRngCalls,
        )
        .map(|_| ())
    }

    /// Begin one logical sample/die draw after its static inputs are validated.
    pub fn begin_draw(&mut self) -> Result<(), Error> {
        let next = checked_increment(
            self.usage.logical_draws,
            1,
            self.limits.max_logical_draws,
            ResourceLimit::LogicalDraws,
            CounterKind::LogicalDraws,
        )?;
        self.usage.logical_draws = next;
        Ok(())
    }

    /// Charge and fetch one raw word from the provider.
    ///
    /// The raw-call counter advances before the provider is invoked. Every
    /// retry/rejection must make another call through this method.
    pub fn next_raw_u64<R: RawU64Rng + ?Sized>(&mut self, rng: &mut R) -> Result<u64, Error> {
        let next = checked_increment(
            self.usage.raw_rng_calls,
            1,
            self.limits.max_raw_rng_calls,
            ResourceLimit::RawRngCalls,
            CounterKind::RawRngCalls,
        )?;
        self.usage.raw_rng_calls = next;
        Ok(rng.next_raw_u64())
    }
}

impl Default for Budget {
    fn default() -> Self {
        Self::new(Limits::default())
    }
}

fn checked_increment(
    current: u64,
    amount: u64,
    limit: Option<u64>,
    resource: ResourceLimit,
    counter: CounterKind,
) -> Result<u64, Error> {
    let attempted = current
        .checked_add(amount)
        .ok_or(Error::ArithmeticOverflow {
            counter: Some(counter),
            operation: "incrementing a budget counter",
        })?;
    check_limit(resource, limit, attempted)?;
    Ok(attempted)
}
