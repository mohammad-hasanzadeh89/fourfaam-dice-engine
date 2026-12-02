//! Ordered random sampling for already-preflighted generic FDN profiles.

use alloc::vec::Vec;

use super::definition::{Profile, ProfilePreflight, SampleBinding};
use super::error::ProfileSamplingError;
use crate::budget::BudgetUsage;
use crate::fdn::eval::evaluate_ordered;
use crate::fdn::{EvaluationConfig, EvaluationTrace, TraceUsage};
use crate::rng::RawU64Rng;

/// Owned raw values and canonical FDN traces for ordered profile declarations.
///
/// The result retains the exact profile definition identity it was sampled
/// from. Use [`ProfileSampled::bindings`] with a preflight for that definition,
/// then call the same pure [`ProfilePreflight::evaluate`] path used by manual
/// resolution. The raw values are owned; the trace is the original FDN trace.
#[derive(Debug)]
pub struct ProfileSampled<'p> {
    profile: &'p Profile,
    raw_values: Vec<Vec<i128>>,
    traces: Vec<EvaluationTrace>,
    budget_usage: BudgetUsage,
    trace_usage: TraceUsage,
}

impl ProfileSampled<'_> {
    /// Immutable profile definition these ordered values and traces belong to.
    #[must_use]
    pub const fn profile(&self) -> &Profile {
        self.profile
    }

    /// Borrow raw individual pool values in sample-declaration order.
    #[must_use]
    pub fn raw_values(&self) -> &[Vec<i128>] {
        &self.raw_values
    }

    /// Borrow the raw individual pool values for one declaration.
    #[must_use]
    pub fn raw_values_for(&self, declaration: usize) -> Option<&[i128]> {
        self.raw_values.get(declaration).map(Vec::as_slice)
    }

    /// Borrow original canonical FDN traces in sample-declaration order.
    #[must_use]
    pub fn traces(&self) -> &[EvaluationTrace] {
        &self.traces
    }

    /// Shared work, logical draws, and raw provider-call totals for the whole
    /// profile sampling call. These counters were not reset per declaration.
    #[must_use]
    pub const fn budget_usage(&self) -> BudgetUsage {
        self.budget_usage
    }

    /// Total logical trace-storage entries charged across all declarations.
    #[must_use]
    pub const fn trace_usage(&self) -> TraceUsage {
        self.trace_usage
    }

    /// Make borrowed bindings in declaration order, requiring the exact same
    /// immutable profile instance used when these values were sampled.
    pub fn bindings<'s>(
        &'s self,
        preflight: &ProfilePreflight<'_, '_>,
    ) -> Result<Vec<SampleBinding<'s>>, ProfileSamplingError> {
        if !core::ptr::eq(self.profile, preflight.profile) {
            return Err(ProfileSamplingError::ProfileMismatch);
        }
        let mut bindings = Vec::new();
        bindings
            .try_reserve_exact(self.raw_values.len())
            .map_err(|_| ProfileSamplingError::AllocationFailed {
                collection: "sample bindings",
            })?;
        bindings.extend(
            self.raw_values
                .iter()
                .map(|values| SampleBinding::new(values)),
        );
        Ok(bindings)
    }
}

/// Evaluate every declared FDN dice expression exactly once, in declaration
/// order, using one shared FDN work/RNG/trace budget.
///
/// The caller must pass a validated [`ProfilePreflight`], built before any RNG
/// use. Every expression is revalidated under `config`; all per-expression
/// validation and the provable collective minimum logical draws, raw RNG calls,
/// work, and trace entries are checked before the first raw RNG call. Raw RNG
/// calls caused by rejection sampling and conditional/reroll work beyond those
/// minima remain runtime events. If a runtime error occurs, BYOR state is not
/// rolled back. A one-face pool still consumes one logical draw and zero raw
/// RNG calls, as in scalar FDN evaluation.
pub fn sample<'p, 'a, R: RawU64Rng + ?Sized>(
    preflight: &ProfilePreflight<'p, 'a>,
    rng: &mut R,
    config: EvaluationConfig,
) -> Result<ProfileSampled<'p>, ProfileSamplingError> {
    let profile = preflight.profile;
    let mut expressions = Vec::new();
    expressions
        .try_reserve_exact(profile.samples().len())
        .map_err(|_| ProfileSamplingError::AllocationFailed {
            collection: "ordered expression references",
        })?;

    let mut raw_values = Vec::new();
    raw_values
        .try_reserve_exact(profile.samples().len())
        .map_err(|_| ProfileSamplingError::AllocationFailed {
            collection: "ordered raw-value pools",
        })?;
    for declaration in profile.samples() {
        expressions.push(declaration.expression());
        let capacity = usize::try_from(declaration.expected_value_count()).map_err(|_| {
            ProfileSamplingError::AllocationFailed {
                collection: "raw-value pool capacity",
            }
        })?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(capacity)
            .map_err(|_| ProfileSamplingError::AllocationFailed {
                collection: "raw-value pool",
            })?;
        raw_values.push(values);
    }

    let mut traces = Vec::new();
    traces
        .try_reserve_exact(profile.samples().len())
        .map_err(|_| ProfileSamplingError::AllocationFailed {
            collection: "original FDN traces",
        })?;

    let batch = evaluate_ordered(&expressions, rng, config).map_err(|error| {
        ProfileSamplingError::Evaluation {
            declaration: error.expression_index,
            source: error.error,
        }
    })?;

    for (index, (evaluation, values)) in batch
        .evaluations
        .into_iter()
        .zip(raw_values.iter_mut())
        .enumerate()
    {
        let expected = profile.samples()[index].expected_value_count();
        let [node] = evaluation.trace.node_evaluations.as_slice() else {
            return Err(ProfileSamplingError::InvalidTrace {
                declaration: index as u32,
                reason: "fixed-pool expression did not produce exactly one node trace",
            });
        };
        let Some(pool) = node.pool.as_ref() else {
            return Err(ProfileSamplingError::InvalidTrace {
                declaration: index as u32,
                reason: "sample expression trace did not contain a pool",
            });
        };
        if u64::try_from(pool.samples.len()).unwrap_or(u64::MAX) != expected {
            return Err(ProfileSamplingError::InvalidTrace {
                declaration: index as u32,
                reason: "sample count differs from the fixed declared pool shape",
            });
        }
        for sample in &pool.samples {
            if !sample.is_initial {
                return Err(ProfileSamplingError::InvalidTrace {
                    declaration: index as u32,
                    reason: "fixed unmodified pool unexpectedly produced a replacement sample",
                });
            }
            values.push(sample.sampled_value);
        }
        traces.push(evaluation.trace);
    }

    Ok(ProfileSampled {
        profile,
        raw_values,
        traces,
        budget_usage: batch.budget_usage,
        trace_usage: batch.trace_usage,
    })
}
