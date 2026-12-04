//! Exact ordered physical-history analysis of validated fixed FDN profile pools.
//!
//! This deliberately enumerates raw slots rather than substituting a sum
//! distribution: profile outputs can preserve role, order, and natural facts.

use alloc::vec::Vec;
use core::cmp::Ordering;

use crate::fdn::PoolFaces;
use crate::fdn::profile::analysis_meter::{
    ProfileAllocationAcquired, ProfileAllocationPlan, ProfileAllocationRelease,
    ProfileAnalysisBuffer, ProfileAnalysisError, ProfileAnalysisMeter, ProfileAnalysisWorkKind,
};
use crate::fdn::profile::{
    InputValue, MAX_PROFILE_SAMPLES, OutputId, PreflightLimits, Profile, ProfileError,
    ProfilePreflight, SampleBinding, ValueType,
};

use super::budget::{ProbabilityTracker, bigint_payload_estimate, rational_storage_estimate};
use super::memory::{MemoryOwner, MemorySlot};
use super::{
    BigInt, ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError,
    ProbabilityInvalidInput, ProbabilityLimits, fallible_sort_by_checked,
};

const MAX_PROFILE_PROJECTION: usize = 8;

/// One owned scalar selected from a canonical profile output.
///
/// Ordering is deterministic by variant (`Integer`, `Boolean`,
/// `OptionalInteger`) and then by the contained Rust scalar ordering.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ProfileScalar {
    /// A signed checked integer output.
    Integer(i128),
    /// A Boolean output (`false < true`).
    Boolean(bool),
    /// An optional signed integer (`None < Some(value)`).
    OptionalInteger(Option<i128>),
}

/// One owned ordered key projected from one profile history.
///
/// The backing is fixed at eight scalar slots. It does not allocate per key;
/// [`values`](Self::values) exposes only the requested prefix, in the exact
/// order passed to [`finite_profile`]. Repeated output IDs remain repeated key
/// components.
#[derive(Clone, Copy, Debug)]
pub struct ProfileOutcome {
    values: [ProfileScalar; MAX_PROFILE_PROJECTION],
    length: u8,
}

impl ProfileOutcome {
    /// Borrow the requested scalar projection in caller-specified order.
    #[must_use]
    pub fn values(&self) -> &[ProfileScalar] {
        &self.values[..usize::from(self.length)]
    }
}

/// Construct a profile outcome after a codec has bounded its ordered scalar
/// payload. The nonempty and maximum-length checks remain private to the
/// canonical representation.
#[cfg(feature = "serde")]
pub(super) fn profile_outcome_from_serde_values(
    values: &[ProfileScalar],
) -> Option<ProfileOutcome> {
    if values.is_empty() || values.len() > MAX_PROFILE_PROJECTION {
        return None;
    }
    let length = u8::try_from(values.len()).ok()?;
    let mut stored = [ProfileScalar::Integer(0); MAX_PROFILE_PROJECTION];
    stored[..values.len()].copy_from_slice(values);
    Some(ProfileOutcome {
        values: stored,
        length,
    })
}

impl PartialEq for ProfileOutcome {
    fn eq(&self, other: &Self) -> bool {
        self.values() == other.values()
    }
}

impl Eq for ProfileOutcome {}

impl PartialOrd for ProfileOutcome {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ProfileOutcome {
    fn cmp(&self, other: &Self) -> Ordering {
        self.values().cmp(other.values())
    }
}

/// Enumerate every ordered physical history of a profile's unmodified fixed
/// sample pools, project selected integer/Boolean/optional-integer outputs, and
/// return their exact finite PMF.
///
/// The output selection must contain one through eight declared scalar output
/// IDs. IDs may repeat; the resulting [`ProfileOutcome`] retains that order.
/// Integer-list and optional-range outputs are explicitly unsupported.
///
/// Pools are sampled in profile declaration order and each pool's physical die
/// positions are ordered left to right. Standard, percentile, Fate, and custom
/// faces use their fixed physical slots; duplicate custom values remain
/// separate equally likely slots. With no sample declarations there is one
/// empty-product history. This operation consumes no RNG and does not apply
/// runtime draw, call, or trace limits.
///
/// Static canonical profile/preflight failures and profile work limits are
/// returned as [`ProbabilityError::Profile`]. Only history-dependent checked
/// pool-prefix overflow and canonical pure-evaluation numerical failures become
/// explicit failure mass; successful mass is never renormalized. Generated
/// invalid bindings are treated as an analysis invariant. Canonical profile
/// allocations are also retained as `Profile` errors, while allocations owned
/// directly by this analyzer use `AllocationFailed`.
///
/// Cardinality is checked exactly in `u64` before history-dependent storage or
/// enumeration. An unrepresentable `u64` product or a host-unrepresentable
/// history count is a structured arithmetic overflow. The configured
/// intermediate-state limit is applied to raw history cardinality, separately
/// from the final distinct-entry limit. The byte limit is a conservative
/// engine-owned estimate, not an allocator/RSS bound.
pub fn finite_profile(
    profile: &Profile,
    inputs: &[InputValue<'_>],
    outputs: &[OutputId],
    preflight_limits: PreflightLimits,
    limits: ProbabilityLimits,
    control: ProbabilityControl<'_>,
) -> Result<FinitePmf<ProfileOutcome>, ProbabilityError> {
    validate_outputs(profile, outputs)?;

    let mut tracker = ProbabilityTracker::new(limits, control)?;
    let mut owner = MemoryOwner::new();
    finite_profile_with_tracker(
        profile,
        inputs,
        outputs,
        preflight_limits,
        &mut tracker,
        &mut owner,
    )
}

/// Shared F2 enumeration seam for typed profile analyzers. The caller must
/// validate `outputs` before entering when preserving a public API's validation
/// precedence matters. One caller-owned tracker and memory owner cover
/// preflight, enumeration, PMF construction, and subsequent composed work.
pub(super) fn finite_profile_with_tracker(
    profile: &Profile,
    inputs: &[InputValue<'_>],
    outputs: &[OutputId],
    preflight_limits: PreflightLimits,
    tracker: &mut ProbabilityTracker<'_>,
    owner: &mut MemoryOwner,
) -> Result<FinitePmf<ProfileOutcome>, ProbabilityError> {
    let preflight = {
        let mut meter = ProfileMeter::new(tracker, owner);
        let result = crate::fdn::profile::preflight_with_meter(
            profile,
            inputs,
            preflight_limits,
            &mut meter,
        );
        match result {
            Ok(preflight) => {
                if let Some(error) = meter.latched_error {
                    return Err(error);
                }
                preflight
            }
            Err(ProfileAnalysisError::MeterInterrupted) => {
                return Err(meter.interruption_error());
            }
            Err(ProfileAnalysisError::Profile(error)) => {
                return Err(ProbabilityError::Profile(error));
            }
        }
    };

    let cardinality = history_cardinality(profile, tracker)?;
    let cardinality_bits = u64::from(u64::BITS - cardinality.leading_zeros());
    tracker.check_bits(cardinality_bits)?;
    tracker.check_intermediate_state_count(cardinality)?;
    let history_count =
        usize::try_from(cardinality).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting profile history cardinality to usize",
        })?;

    let mut history_storage =
        allocate_history_storage(profile, preflight.sample_value_count(), owner, tracker)?;
    let mut outcomes = Vec::new();
    let mut failure_count = 0_u64;

    for history in 0..history_count {
        step(tracker)?;
        let evaluated = evaluate_history(
            &mut HistoryEvaluationContext {
                preflight: &preflight,
                history: &mut history_storage,
                outputs,
            },
            cardinality,
            &mut failure_count,
            owner,
            tracker,
        )?;
        if let Some(outcome) = evaluated {
            step(tracker)?;
            let next_len =
                outcomes
                    .len()
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "growing profile outcomes",
                    })?;
            owner.reserve_vec(
                MemorySlot::ProfileOutcomes,
                &mut outcomes,
                next_len,
                "profile outcome histories",
                tracker,
            )?;
            outcomes.push(outcome);
        }

        if history + 1 < history_count {
            advance_odometer(
                &history_storage.axes,
                &mut history_storage.odometer,
                tracker,
            )?;
        }
    }

    fallible_sort_by_checked(
        &mut outcomes,
        |left, right, _tracker| Ok(left.cmp(right)),
        tracker,
    )?;

    let denominator_memory = bigint_payload_estimate(cardinality_bits)?;
    let failure_mass_memory = rational_storage_estimate(cardinality_bits, cardinality_bits)?;
    let capture_memory = denominator_memory.checked_add(failure_mass_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating profile probability capture storage",
        },
    )?;
    owner.preflight(capture_memory, tracker)?;
    tracker.checkpoint()?;
    tracker.charge_operations(1)?;
    let denominator = BigInt::from(cardinality);
    let failure_mass = ExactProbability::new(BigInt::from(failure_count), denominator.clone());
    owner.replace(MemorySlot::ProfileCapture, capture_memory, tracker)?;

    let mut next_outcome = 0_usize;
    let outcome_values = &outcomes;
    let denominator_value = &denominator;
    let pmf = FinitePmf::try_new_generated_accounted_with_tracker(
        move |tracker, owner| {
            let Some(first) = outcome_values.get(next_outcome).copied() else {
                return Ok(None);
            };
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let start = next_outcome;
            next_outcome =
                next_outcome
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "advancing grouped profile outcomes",
                    })?;
            while let Some(candidate) = outcome_values.get(next_outcome) {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                if *candidate != first {
                    break;
                }
                next_outcome =
                    next_outcome
                        .checked_add(1)
                        .ok_or(ProbabilityError::ArithmeticOverflow {
                            operation: "counting grouped profile outcomes",
                        })?;
            }
            let multiplicity = u64::try_from(next_outcome - start).map_err(|_| {
                ProbabilityError::ArithmeticOverflow {
                    operation: "converting profile outcome multiplicity to u64",
                }
            })?;
            let numerator_bits = u64::from(u64::BITS - multiplicity.leading_zeros());
            tracker.check_bits(numerator_bits)?;
            let mass_memory = rational_storage_estimate(numerator_bits, cardinality_bits)?;
            owner.replace(MemorySlot::ProducerRow, mass_memory, tracker)?;
            let construction_scratch =
                mass_memory
                    .checked_mul(2)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "estimating profile outcome rational scratch",
                    })?;
            owner.preflight(construction_scratch, tracker)?;
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let mass = ExactProbability::new(BigInt::from(multiplicity), denominator_value.clone());
            tracker.check_rational(&mass)?;
            Ok(Some((first, mass)))
        },
        failure_mass,
        tracker,
        owner,
    )?;

    drop(denominator);
    let ProfileHistoryStorage {
        axes,
        raw_faces,
        odometer,
    } = history_storage;
    drop(raw_faces);
    drop(axes);
    drop(odometer);
    drop(outcomes);
    for slot in [
        MemorySlot::ProfileAxes,
        MemorySlot::ProfileBindings,
        MemorySlot::ProfileOdometer,
        MemorySlot::ProfileRawFaces,
        MemorySlot::ProfileOutcomes,
        MemorySlot::ProfileCapture,
    ] {
        owner.replace(slot, 0, tracker)?;
    }
    Ok(pmf)
}

fn validate_outputs(profile: &Profile, outputs: &[OutputId]) -> Result<(), ProbabilityError> {
    if outputs.is_empty() {
        return Err(ProbabilityError::InvalidInput {
            field: "outputs",
            reason: ProbabilityInvalidInput::MustNotBeEmpty,
        });
    }
    if outputs.len() > MAX_PROFILE_PROJECTION {
        return Err(ProbabilityError::Unsupported {
            capability: "profile outcome projection",
            reason: "at most eight outputs are supported",
        });
    }
    for output in outputs {
        let index =
            usize::try_from(output.index()).map_err(|_| ProbabilityError::InvalidInput {
                field: "outputs",
                reason: ProbabilityInvalidInput::InvalidOutputId,
            })?;
        let definition = profile
            .outputs()
            .get(index)
            .ok_or(ProbabilityError::InvalidInput {
                field: "outputs",
                reason: ProbabilityInvalidInput::InvalidOutputId,
            })?;
        if matches!(
            definition.value_type(),
            ValueType::IntegerList | ValueType::OptionalIntegerRange
        ) {
            return Err(ProbabilityError::Unsupported {
                capability: "profile outcome projection",
                reason: "integer-list and optional-range outputs are unsupported",
            });
        }
    }
    Ok(())
}

fn history_cardinality(
    profile: &Profile,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<u64, ProbabilityError> {
    let mut cardinality = 1_u64;
    for sample in profile.samples() {
        let faces = sample
            .faces()
            .face_count()
            .ok_or(ProbabilityError::AnalysisInvariant {
                description: "validated profile face count is not representable",
            })?;
        if faces == 0 {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "validated profile sample has no physical faces",
            });
        }
        for _ in 0..sample.expected_value_count() {
            step(tracker)?;
            cardinality =
                cardinality
                    .checked_mul(faces)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "computing ordered profile history cardinality",
                    })?;
        }
    }
    Ok(cardinality)
}

struct ProfileHistoryStorage<'p> {
    axes: Vec<Axis<'p>>,
    raw_faces: Vec<i128>,
    odometer: Vec<usize>,
}

fn allocate_history_storage<'p>(
    profile: &'p Profile,
    sample_value_count: u64,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<ProfileHistoryStorage<'p>, ProbabilityError> {
    let sample_count = profile.samples().len();
    let slot_count =
        usize::try_from(sample_value_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting profile sample value count to usize",
        })?;
    let mut axes = Vec::new();
    owner.reserve_vec(
        MemorySlot::ProfileAxes,
        &mut axes,
        sample_count,
        "profile sample axes",
        tracker,
    )?;
    let mut raw_faces = Vec::new();
    owner.reserve_vec(
        MemorySlot::ProfileRawFaces,
        &mut raw_faces,
        slot_count,
        "profile raw face bindings",
        tracker,
    )?;
    let mut odometer = Vec::new();
    owner.reserve_vec(
        MemorySlot::ProfileOdometer,
        &mut odometer,
        slot_count,
        "profile history odometer",
        tracker,
    )?;
    let mut offset = 0_usize;
    for sample in profile.samples() {
        step(tracker)?;
        let count = usize::try_from(sample.expected_value_count()).map_err(|_| {
            ProbabilityError::ArithmeticOverflow {
                operation: "converting profile pool count to usize",
            }
        })?;
        let face_count =
            sample
                .faces()
                .face_count()
                .ok_or(ProbabilityError::AnalysisInvariant {
                    description: "validated profile face count is not representable",
                })?;
        axes.push(Axis {
            faces: sample.faces(),
            face_count,
            count,
            value_offset: offset,
            position_offset: offset,
        });
        let end = offset
            .checked_add(count)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "laying out profile sample axes",
            })?;
        raw_faces.resize(end, 0);
        odometer.resize(end, 0);
        offset = end;
    }
    if offset != slot_count {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "profile axes do not match the preflight sample shape",
        });
    }
    Ok(ProfileHistoryStorage {
        axes,
        raw_faces,
        odometer,
    })
}

#[derive(Clone, Copy)]
struct Axis<'p> {
    faces: &'p PoolFaces,
    face_count: u64,
    count: usize,
    value_offset: usize,
    position_offset: usize,
}

fn bind_history(
    axes: &[Axis<'_>],
    odometer: &[usize],
    raw_faces: &mut [i128],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    for axis in axes {
        for within in 0..axis.count {
            step(tracker)?;
            let position = odometer.get(axis.position_offset + within).copied().ok_or(
                ProbabilityError::AnalysisInvariant {
                    description: "profile odometer is shorter than its axis",
                },
            )?;
            let value = match axis.faces {
                PoolFaces::Standard { .. } | PoolFaces::Percentile => {
                    let ordinal = u64::try_from(position).map_err(|_| {
                        ProbabilityError::ArithmeticOverflow {
                            operation: "converting a standard face position to u64",
                        }
                    })?;
                    i128::from(ordinal.checked_add(1).ok_or(
                        ProbabilityError::AnalysisInvariant {
                            description: "standard face position exceeds its validated sides",
                        },
                    )?)
                }
                PoolFaces::Fate => match position {
                    0 => -1,
                    1 => 0,
                    2 => 1,
                    _ => {
                        return Err(ProbabilityError::AnalysisInvariant {
                            description: "Fate face position exceeds its physical slots",
                        });
                    }
                },
                PoolFaces::Custom(values) => {
                    *values
                        .get(position)
                        .ok_or(ProbabilityError::AnalysisInvariant {
                            description: "custom face position exceeds its physical slots",
                        })?
                }
            };
            let target = raw_faces.get_mut(axis.value_offset + within).ok_or(
                ProbabilityError::AnalysisInvariant {
                    description: "profile axis exceeds raw face storage",
                },
            )?;
            *target = value;
        }
    }
    Ok(())
}

struct HistoryEvaluationContext<'e, 'p, 'a> {
    preflight: &'e ProfilePreflight<'p, 'a>,
    history: &'e mut ProfileHistoryStorage<'p>,
    outputs: &'e [OutputId],
}

fn evaluate_history(
    context: &mut HistoryEvaluationContext<'_, '_, '_>,
    cardinality: u64,
    failure_count: &mut u64,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Option<ProfileOutcome>, ProbabilityError> {
    let history = &mut *context.history;
    let axes = &history.axes;
    let odometer = &history.odometer;
    let raw_faces = &mut history.raw_faces;
    bind_history(axes, odometer, raw_faces, tracker)?;
    let binding_bytes =
        super::budget::vector_storage_estimate::<SampleBinding<'_>>(MAX_PROFILE_SAMPLES as usize)?;
    owner.replace(MemorySlot::ProfileBindings, binding_bytes, tracker)?;
    let result = {
        let mut bindings = [SampleBinding::new(&[]); MAX_PROFILE_SAMPLES as usize];
        (|| {
            if axes.len() > bindings.len() {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "profile sample count exceeds binding stack capacity",
                });
            }
            for (index, axis) in axes.iter().enumerate() {
                step(tracker)?;
                let end = axis.value_offset.checked_add(axis.count).ok_or(
                    ProbabilityError::ArithmeticOverflow {
                        operation: "slicing profile sample bindings",
                    },
                )?;
                let values = raw_faces.get(axis.value_offset..end).ok_or(
                    ProbabilityError::AnalysisInvariant {
                        description: "profile axis exceeds its raw face storage",
                    },
                )?;
                bindings[index] = SampleBinding::new(values);
            }

            if pool_prefix_overflows(axes, raw_faces, tracker)? {
                add_failure(failure_count, cardinality, tracker)?;
                return Ok(None);
            }

            let (evaluation, meter_error) = {
                let mut meter = ProfileMeter::new(tracker, owner);
                let result = context.preflight.reborrow().evaluate_with_meter(
                    &bindings[..axes.len()],
                    &mut meter,
                    |evaluation| project(evaluation, context.outputs),
                );
                (result, meter.latched_error)
            };
            match evaluation {
                Err(ProfileAnalysisError::MeterInterrupted) => {
                    Err(meter_error.unwrap_or(ProbabilityError::AnalysisInvariant {
                        description: "profile evaluation meter interrupted without a cause",
                    }))
                }
                Err(ProfileAnalysisError::Profile(error)) if numerical_failure(error) => {
                    if let Some(meter_error) = meter_error {
                        return Err(meter_error);
                    }
                    add_failure(failure_count, cardinality, tracker)?;
                    Ok(None)
                }
                Err(ProfileAnalysisError::Profile(error)) => {
                    Err(meter_error.unwrap_or(ProbabilityError::Profile(error)))
                }
                Ok(Err(error)) => Err(meter_error.unwrap_or(error)),
                Ok(Ok(outcome)) => match meter_error {
                    Some(error) => Err(error),
                    None => Ok(Some(outcome)),
                },
            }
        })()
    };
    let release = owner.replace(MemorySlot::ProfileBindings, 0, tracker);
    match (result, release) {
        (Err(error), _) => Err(error),
        (Ok(_), Err(error)) => Err(error),
        (Ok(outcome), Ok(())) => Ok(outcome),
    }
}

fn pool_prefix_overflows(
    axes: &[Axis<'_>],
    raw_faces: &[i128],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<bool, ProbabilityError> {
    for axis in axes {
        let end = axis.value_offset.checked_add(axis.count).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "slicing profile pool prefix values",
            },
        )?;
        let values =
            raw_faces
                .get(axis.value_offset..end)
                .ok_or(ProbabilityError::AnalysisInvariant {
                    description: "profile axis exceeds raw face storage",
                })?;
        let mut prefix = 0_i128;
        for value in values {
            step(tracker)?;
            let Some(next) = prefix.checked_add(*value) else {
                return Ok(true);
            };
            prefix = next;
        }
    }
    Ok(false)
}

fn advance_odometer(
    axes: &[Axis<'_>],
    odometer: &mut [usize],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    for axis in axes.iter().rev() {
        for within in (0..axis.count).rev() {
            step(tracker)?;
            let index = axis.position_offset.checked_add(within).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "indexing profile history odometer",
                },
            )?;
            let position = odometer
                .get_mut(index)
                .ok_or(ProbabilityError::AnalysisInvariant {
                    description: "profile odometer is shorter than its axes",
                })?;
            let next = u64::try_from(*position)
                .map_err(|_| ProbabilityError::ArithmeticOverflow {
                    operation: "converting profile odometer position to u64",
                })?
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "incrementing profile odometer position",
                })?;
            if next < axis.face_count {
                *position =
                    usize::try_from(next).map_err(|_| ProbabilityError::ArithmeticOverflow {
                        operation: "converting profile odometer position to usize",
                    })?;
                return Ok(());
            }
            *position = 0;
        }
    }
    Err(ProbabilityError::AnalysisInvariant {
        description: "profile odometer advanced beyond its checked cardinality",
    })
}

fn project(
    evaluation: &crate::fdn::profile::ProfileEvaluation<'_, '_>,
    outputs: &[OutputId],
) -> Result<ProfileOutcome, ProbabilityError> {
    let mut values = [ProfileScalar::Integer(0); MAX_PROFILE_PROJECTION];
    for (index, output) in outputs.iter().copied().enumerate() {
        let value = evaluation
            .output(output)
            .ok_or(ProbabilityError::AnalysisInvariant {
                description: "validated requested profile output is missing from evaluation",
            })?;
        values[index] = match value {
            crate::fdn::profile::ProfileValue::Integer(value) => ProfileScalar::Integer(value),
            crate::fdn::profile::ProfileValue::Boolean(value) => ProfileScalar::Boolean(value),
            crate::fdn::profile::ProfileValue::OptionalInteger(value) => {
                ProfileScalar::OptionalInteger(value)
            }
            crate::fdn::profile::ProfileValue::IntegerList(_)
            | crate::fdn::profile::ProfileValue::OptionalIntegerRange(_) => {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "unsupported profile output passed scalar projection validation",
                });
            }
        };
    }
    Ok(ProfileOutcome {
        values,
        length: u8::try_from(outputs.len()).map_err(|_| ProbabilityError::AnalysisInvariant {
            description: "validated profile projection exceeds its fixed capacity",
        })?,
    })
}

fn numerical_failure(error: ProfileError) -> bool {
    matches!(
        error,
        ProfileError::ArithmeticOverflow { .. }
            | ProfileError::ListIndexOutOfBounds { .. }
            | ProfileError::MissingOptionalInteger
            | ProfileError::InvertedRange
            | ProfileError::AmbiguousFrequency
    )
}

fn add_failure(
    failure_count: &mut u64,
    cardinality: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    step(tracker)?;
    *failure_count = failure_count
        .checked_add(1)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "counting profile failure histories",
        })?;
    if *failure_count > cardinality {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "profile failure history count exceeds cardinality",
        });
    }
    Ok(())
}

fn step(tracker: &mut ProbabilityTracker<'_>) -> Result<(), ProbabilityError> {
    tracker.checkpoint()?;
    tracker.charge_operations(1)
}

#[derive(Clone, Copy)]
struct PendingAllocation {
    slot: MemorySlot,
    previous_bytes: u64,
    planned_bytes: u64,
}

struct ProfileMeter<'m, 'c> {
    tracker: &'m mut ProbabilityTracker<'c>,
    owner: &'m mut MemoryOwner,
    latched_error: Option<ProbabilityError>,
    pending: [Option<PendingAllocation>; 6],
}

impl<'m, 'c> ProfileMeter<'m, 'c> {
    fn new(tracker: &'m mut ProbabilityTracker<'c>, owner: &'m mut MemoryOwner) -> Self {
        Self {
            tracker,
            owner,
            latched_error: None,
            pending: [None; 6],
        }
    }

    fn interrupt(&mut self, error: ProbabilityError) -> bool {
        if self.latched_error.is_none() {
            self.latched_error = Some(error);
        }
        false
    }

    fn interruption_error(&self) -> ProbabilityError {
        self.latched_error
            .unwrap_or(ProbabilityError::AnalysisInvariant {
                description: "profile meter interrupted without a latched probability cause",
            })
    }

    fn pending_index(buffer: ProfileAnalysisBuffer) -> usize {
        match buffer {
            ProfileAnalysisBuffer::PreflightStates => 0,
            ProfileAnalysisBuffer::PreflightKnownValues => 1,
            ProfileAnalysisBuffer::PreflightStack => 2,
            ProfileAnalysisBuffer::EvaluationDerived => 3,
            ProfileAnalysisBuffer::EvaluationStack => 4,
            ProfileAnalysisBuffer::EvaluationOutputs => 5,
        }
    }

    fn memory_slot(buffer: ProfileAnalysisBuffer) -> MemorySlot {
        match buffer {
            ProfileAnalysisBuffer::PreflightStates => MemorySlot::ProfilePreflightStates,
            ProfileAnalysisBuffer::PreflightKnownValues => MemorySlot::ProfilePreflightKnownValues,
            ProfileAnalysisBuffer::PreflightStack => MemorySlot::ProfilePreflightStack,
            ProfileAnalysisBuffer::EvaluationDerived => MemorySlot::ProfileEvaluationDerived,
            ProfileAnalysisBuffer::EvaluationStack => MemorySlot::ProfileEvaluationStack,
            ProfileAnalysisBuffer::EvaluationOutputs => MemorySlot::ProfileEvaluationOutputs,
        }
    }
}

impl ProfileAnalysisMeter for ProfileMeter<'_, '_> {
    fn charge_work(&mut self, _kind: ProfileAnalysisWorkKind, units: u64) -> bool {
        if let Err(error) = self.tracker.checkpoint() {
            return self.interrupt(error);
        }
        if let Err(error) = self.tracker.charge_operations(units) {
            return self.interrupt(error);
        }
        true
    }

    fn before_allocation(&mut self, plan: ProfileAllocationPlan) -> bool {
        if let Err(error) = self.tracker.checkpoint() {
            return self.interrupt(error);
        }
        let slot = Self::memory_slot(plan.buffer);
        let index = Self::pending_index(plan.buffer);
        if self.pending[index].is_some() {
            return self.interrupt(ProbabilityError::AnalysisInvariant {
                description: "profile allocation plan replaced a pending reservation",
            });
        }
        let previous_bytes = self.owner.get(slot);
        if previous_bytes != plan.replacement_overlap_bytes {
            return self.interrupt(ProbabilityError::AnalysisInvariant {
                description: "profile allocation overlap disagrees with acquired capacity",
            });
        }
        let planned_bytes = match plan
            .planned_capacity_bytes
            .checked_add(plan.replacement_overlap_bytes)
        {
            Some(bytes) => bytes,
            None => {
                return self.interrupt(ProbabilityError::ArithmeticOverflow {
                    operation: "reserving profile allocation overlap",
                });
            }
        };
        if let Err(error) = self.owner.replace(slot, planned_bytes, self.tracker) {
            return self.interrupt(error);
        }
        self.pending[index] = Some(PendingAllocation {
            slot,
            previous_bytes,
            planned_bytes: plan.planned_capacity_bytes,
        });
        true
    }

    fn allocation_acquired(&mut self, allocation: ProfileAllocationAcquired) -> bool {
        let index = Self::pending_index(allocation.buffer);
        let Some(pending) = self.pending[index].take() else {
            return self.interrupt(ProbabilityError::AnalysisInvariant {
                description: "profile allocation was acquired without a reservation",
            });
        };
        if pending.planned_bytes != allocation.planned_capacity_bytes
            || pending.slot != Self::memory_slot(allocation.buffer)
        {
            return self.interrupt(ProbabilityError::AnalysisInvariant {
                description: "profile allocation acquisition differs from its plan",
            });
        }
        match self
            .owner
            .replace(pending.slot, allocation.actual_capacity_bytes, self.tracker)
        {
            Ok(()) => true,
            Err(error) => self.interrupt(error),
        }
    }

    fn allocation_cancelled(&mut self, plan: ProfileAllocationPlan) {
        let index = Self::pending_index(plan.buffer);
        let Some(pending) = self.pending[index].take() else {
            self.interrupt(ProbabilityError::AnalysisInvariant {
                description: "profile allocation cancellation has no pending plan",
            });
            return;
        };
        if let Err(error) = self
            .owner
            .replace(pending.slot, pending.previous_bytes, self.tracker)
        {
            self.interrupt(error);
        }
    }

    fn allocation_released(&mut self, allocation: ProfileAllocationRelease) {
        let slot = Self::memory_slot(allocation.buffer);
        if self.owner.get(slot) != allocation.actual_capacity_bytes
            && self.pending[Self::pending_index(allocation.buffer)].is_none()
        {
            // A rejected post-reserve acquisition may leave its checked planned
            // overlap in the owner. The vector is dropped before this callback,
            // so retiring the reservation is still safe; the original latched
            // error remains authoritative.
            if self.latched_error.is_none() {
                self.interrupt(ProbabilityError::AnalysisInvariant {
                    description: "released profile capacity differs from its owner charge",
                });
            }
        }
        if let Err(error) = self.owner.replace(slot, 0, self.tracker) {
            self.interrupt(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use num_traits::{One, Zero};

    use super::*;
    use crate::fdn::parse;
    use crate::fdn::profile::{
        DecisionCase, InputType, IntegerComparison, ProfileBuilder, PureOperation, ValueRef,
    };
    use crate::probability::ProbabilityResource;

    fn profile_builder() -> ProfileBuilder {
        ProfileBuilder::new("tests", "finite-profile", 1).unwrap()
    }

    fn add_sample(
        builder: &mut ProfileBuilder,
        name: &str,
        source: &str,
    ) -> crate::fdn::profile::SampleId {
        builder.add_sample(name, parse(source).unwrap()).unwrap()
    }

    fn profile_with_one_sample(source: &str) -> (Profile, OutputId) {
        let mut builder = profile_builder();
        let sample = add_sample(&mut builder, "pool", source);
        let sum = builder
            .add_derived(
                "sum",
                PureOperation::Sum {
                    values: ValueRef::SampleList(sample),
                },
            )
            .unwrap();
        let output = builder.add_output("total", ValueRef::Derived(sum)).unwrap();
        (builder.build().unwrap(), output)
    }

    fn exact(numerator: i64, denominator: i64) -> ExactProbability {
        ExactProbability::new(BigInt::from(numerator), BigInt::from(denominator))
    }

    fn profile_pmf(
        profile: &Profile,
        outputs: &[OutputId],
        limits: ProbabilityLimits,
    ) -> Result<FinitePmf<ProfileOutcome>, ProbabilityError> {
        finite_profile(
            profile,
            &[],
            outputs,
            PreflightLimits::default(),
            limits,
            ProbabilityControl::new(),
        )
    }

    #[test]
    fn ordered_profiles_retain_custom_duplicate_physical_slots_and_projection_order() {
        let mut builder = profile_builder();
        let sample = add_sample(&mut builder, "custom", "2d[5,5,9]");
        let first = builder
            .add_derived(
                "first",
                PureOperation::Index {
                    values: ValueRef::SampleList(sample),
                    index: 0,
                },
            )
            .unwrap();
        let second = builder
            .add_derived(
                "second",
                PureOperation::Index {
                    values: ValueRef::SampleList(sample),
                    index: 1,
                },
            )
            .unwrap();
        let output_first = builder
            .add_output("left", ValueRef::Derived(first))
            .unwrap();
        let output_second = builder
            .add_output("right", ValueRef::Derived(second))
            .unwrap();
        let profile = builder.build().unwrap();
        let pmf = profile_pmf(
            &profile,
            &[output_second, output_first, output_second],
            ProbabilityLimits::unlimited(),
        )
        .unwrap();
        assert_eq!(pmf.failure_mass(), &ExactProbability::zero());
        assert_eq!(pmf.rows().len(), 4);
        let rows: Vec<_> = pmf
            .rows()
            .map(|(outcome, mass)| (outcome.values().to_vec(), mass.clone()))
            .collect();
        assert_eq!(
            rows,
            vec![
                (
                    vec![
                        ProfileScalar::Integer(5),
                        ProfileScalar::Integer(5),
                        ProfileScalar::Integer(5)
                    ],
                    exact(4, 9)
                ),
                (
                    vec![
                        ProfileScalar::Integer(5),
                        ProfileScalar::Integer(9),
                        ProfileScalar::Integer(5)
                    ],
                    exact(2, 9)
                ),
                (
                    vec![
                        ProfileScalar::Integer(9),
                        ProfileScalar::Integer(5),
                        ProfileScalar::Integer(9)
                    ],
                    exact(2, 9)
                ),
                (
                    vec![
                        ProfileScalar::Integer(9),
                        ProfileScalar::Integer(9),
                        ProfileScalar::Integer(9)
                    ],
                    exact(1, 9)
                ),
            ]
        );
    }

    #[test]
    fn no_sample_profile_has_one_empty_product_history() {
        let mut builder = profile_builder();
        let input = builder.add_input("value", InputType::Integer).unwrap();
        let output = builder
            .add_output("value_out", ValueRef::Input(input))
            .unwrap();
        let profile = builder.build().unwrap();
        let inputs = [InputValue::Integer(-7)];
        let pmf = finite_profile(
            &profile,
            &inputs,
            &[output],
            PreflightLimits::default(),
            ProbabilityLimits::unlimited(),
            ProbabilityControl::new(),
        )
        .unwrap();
        assert_eq!(pmf.rows().len(), 1);
        assert_eq!(
            pmf.rows().next().unwrap().0.values(),
            &[ProfileScalar::Integer(-7)]
        );
        assert_eq!(
            pmf.mass_of(&ProfileOutcome {
                values: [ProfileScalar::Integer(-7); MAX_PROFILE_PROJECTION],
                length: 1,
            }),
            Some(&ExactProbability::one())
        );
        assert!(pmf.failure_mass().is_zero());
    }

    #[test]
    fn custom_pool_prefix_overflow_is_failure_even_when_projection_ignores_it() {
        let mut builder = profile_builder();
        add_sample(
            &mut builder,
            "pool",
            "2d[170141183460469231731687303715884105727]",
        );
        let input = builder.add_input("ignored", InputType::Integer).unwrap();
        let output = builder.add_output("out", ValueRef::Input(input)).unwrap();
        let profile = builder.build().unwrap();
        let inputs = [InputValue::Integer(1)];
        let mut large = ProbabilityLimits::unlimited();
        large.max_intermediate_states = Some(2);
        let pmf = finite_profile(
            &profile,
            &inputs,
            &[output],
            PreflightLimits::default(),
            large,
            ProbabilityControl::new(),
        )
        .unwrap();
        assert_eq!(pmf.rows().len(), 0);
        assert_eq!(pmf.failure_mass(), &ExactProbability::one());
    }

    #[test]
    fn pure_numerical_failures_are_failure_mass_but_preflight_errors_are_profile() {
        let mut builder = profile_builder();
        let sample = add_sample(&mut builder, "pool", "1d2");
        let largest = builder
            .add_derived(
                "largest",
                PureOperation::Index {
                    values: ValueRef::SampleList(sample),
                    index: 0,
                },
            )
            .unwrap();
        let base = builder.add_input("base", InputType::Integer).unwrap();
        let value = builder
            .add_derived(
                "overflow",
                PureOperation::Add {
                    left: ValueRef::Derived(largest),
                    right: ValueRef::Input(base),
                },
            )
            .unwrap();
        let output = builder
            .add_output("result", ValueRef::Derived(value))
            .unwrap();
        let profile = builder.build().unwrap();
        let inputs = [InputValue::Integer(i128::MAX)];
        let pmf = finite_profile(
            &profile,
            &inputs,
            &[output],
            PreflightLimits::default(),
            ProbabilityLimits::unlimited(),
            ProbabilityControl::new(),
        )
        .unwrap();
        assert_eq!(pmf.rows().len(), 0);
        assert_eq!(pmf.failure_mass(), &ExactProbability::one());

        let wrong_inputs = [InputValue::Boolean(true)];
        assert!(matches!(
            finite_profile(
                &profile,
                &wrong_inputs,
                &[output],
                PreflightLimits::default(),
                ProbabilityLimits::unlimited(),
                ProbabilityControl::new(),
            ),
            Err(ProbabilityError::Profile(ProfileError::InputType { .. }))
        ));
    }

    #[test]
    fn invalid_or_unsupported_output_selections_are_structured() {
        let (profile, output) = profile_with_one_sample("1d2");
        assert!(matches!(
            profile_pmf(&profile, &[], ProbabilityLimits::unlimited()),
            Err(ProbabilityError::InvalidInput {
                field: "outputs",
                reason: ProbabilityInvalidInput::MustNotBeEmpty
            })
        ));
        let mut source_builder = profile_builder();
        let input = source_builder
            .add_input("value", InputType::Integer)
            .unwrap();
        source_builder
            .add_output("first", ValueRef::Input(input))
            .unwrap();
        let foreign_output = source_builder
            .add_output("second", ValueRef::Input(input))
            .unwrap();
        let _source_profile = source_builder.build().unwrap();
        let mut target_builder = profile_builder();
        let target_input = target_builder
            .add_input("value", InputType::Integer)
            .unwrap();
        let _target_output = target_builder
            .add_output("only", ValueRef::Input(target_input))
            .unwrap();
        let target_profile = target_builder.build().unwrap();
        assert!(matches!(
            finite_profile(
                &target_profile,
                &[InputValue::Integer(1)],
                &[foreign_output],
                PreflightLimits::default(),
                ProbabilityLimits::unlimited(),
                ProbabilityControl::new(),
            ),
            Err(ProbabilityError::InvalidInput {
                reason: ProbabilityInvalidInput::InvalidOutputId,
                ..
            })
        ));
        let mut builder = profile_builder();
        let input = builder
            .add_input("list", InputType::IntegerList { max_len: 1 })
            .unwrap();
        let list_output = builder
            .add_output("list_out", ValueRef::Input(input))
            .unwrap();
        let list_profile = builder.build().unwrap();
        assert!(matches!(
            profile_pmf(
                &list_profile,
                &[list_output],
                ProbabilityLimits::unlimited()
            ),
            Err(ProbabilityError::Unsupported { .. })
        ));
        assert!(matches!(
            profile_pmf(&profile, &[output; 9], ProbabilityLimits::unlimited()),
            Err(ProbabilityError::Unsupported { .. })
        ));
    }

    #[test]
    fn raw_history_cardinality_is_checked_before_history_storage_and_not_entry_cap() {
        let (profile, output) = profile_with_one_sample("4d6");
        let mut limits = ProbabilityLimits::unlimited();
        limits.max_intermediate_states = Some(1_295);
        assert!(matches!(
            profile_pmf(&profile, &[output], limits),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::IntermediateStates,
                limit: 1_295,
                attempted: 1_296,
            })
        ));

        let mut entry_limited = ProbabilityLimits::unlimited();
        entry_limited.max_distribution_entries = Some(1);
        assert!(matches!(
            profile_pmf(&profile, &[output], entry_limited),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::DistributionEntries,
                limit: 1,
                ..
            })
        ));
    }

    #[test]
    fn cancellation_and_operation_limits_preserve_the_first_exact_meter_error() {
        let (profile, output) = profile_with_one_sample("1d2");
        let mut cancel = |_progress| core::ops::ControlFlow::Break(());
        assert_eq!(
            finite_profile(
                &profile,
                &[],
                &[output],
                PreflightLimits::default(),
                ProbabilityLimits::unlimited(),
                ProbabilityControl::new().with_progress(&mut cancel),
            ),
            Err(ProbabilityError::Cancelled)
        );
        let mut op_limited = ProbabilityLimits::unlimited();
        op_limited.max_elementary_operations = Some(1);
        assert!(matches!(
            profile_pmf(&profile, &[output], op_limited),
            Err(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::ElementaryOperations,
                limit: 1,
                attempted: 2,
            })
        ));
    }

    #[test]
    fn profile_allocations_overlap_enumeration_storage_in_the_shared_owner() {
        let mut limits = ProbabilityLimits::unlimited();
        limits.max_estimated_memory_bytes = Some(64);
        let mut tracker = ProbabilityTracker::new(limits, ProbabilityControl::new()).unwrap();
        let mut owner = MemoryOwner::new();
        owner
            .replace(MemorySlot::ProfileRawFaces, 40, &mut tracker)
            .unwrap();
        let mut meter = ProfileMeter::new(&mut tracker, &mut owner);
        let plan = ProfileAllocationPlan {
            buffer: ProfileAnalysisBuffer::EvaluationDerived,
            planned_capacity_bytes: 20,
            replacement_overlap_bytes: 0,
        };
        assert!(meter.before_allocation(plan));
        assert!(meter.allocation_acquired(ProfileAllocationAcquired {
            buffer: plan.buffer,
            planned_capacity_bytes: 20,
            replaced_capacity_bytes: 0,
            actual_capacity_bytes: 24,
        }));
        assert_eq!(meter.owner.total(), 64);
        meter.allocation_released(ProfileAllocationRelease {
            buffer: plan.buffer,
            actual_capacity_bytes: 24,
        });
        assert_eq!(meter.owner.total(), 40);
        assert_eq!(meter.latched_error, None);
    }

    #[test]
    fn post_acquire_denial_keeps_its_exact_error_through_release() {
        let mut limits = ProbabilityLimits::unlimited();
        limits.max_estimated_memory_bytes = Some(100);
        let mut tracker = ProbabilityTracker::new(limits, ProbabilityControl::new()).unwrap();
        let mut owner = MemoryOwner::new();
        let mut meter = ProfileMeter::new(&mut tracker, &mut owner);
        let plan = ProfileAllocationPlan {
            buffer: ProfileAnalysisBuffer::EvaluationDerived,
            planned_capacity_bytes: 20,
            replacement_overlap_bytes: 0,
        };
        assert!(meter.before_allocation(plan));
        assert!(!meter.allocation_acquired(ProfileAllocationAcquired {
            buffer: plan.buffer,
            planned_capacity_bytes: plan.planned_capacity_bytes,
            replaced_capacity_bytes: 0,
            actual_capacity_bytes: 101,
        }));
        assert_eq!(
            meter.latched_error,
            Some(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit: 100,
                attempted: 101,
            })
        );
        meter.allocation_released(ProfileAllocationRelease {
            buffer: plan.buffer,
            actual_capacity_bytes: 101,
        });
        assert_eq!(
            meter.latched_error,
            Some(ProbabilityError::BudgetExceeded {
                resource: ProbabilityResource::EstimatedMemoryBytes,
                limit: 100,
                attempted: 101,
            })
        );
        assert_eq!(owner.total(), 0);
    }

    #[test]
    fn supports_all_declared_physical_face_kinds() {
        let mut builder = profile_builder();
        let percentile = add_sample(&mut builder, "percentile", "1d%");
        let fate = add_sample(&mut builder, "fate", "1dF");
        let standard = add_sample(&mut builder, "standard", "1d4");
        let outputs = vec![
            builder
                .add_output(
                    "p",
                    ValueRef::SampleIndex {
                        sample: percentile,
                        index: 0,
                    },
                )
                .unwrap(),
            builder
                .add_output(
                    "f",
                    ValueRef::SampleIndex {
                        sample: fate,
                        index: 0,
                    },
                )
                .unwrap(),
            builder
                .add_output(
                    "s",
                    ValueRef::SampleIndex {
                        sample: standard,
                        index: 0,
                    },
                )
                .unwrap(),
        ];
        let profile = builder.build().unwrap();
        let pmf = profile_pmf(&profile, &outputs, ProbabilityLimits::unlimited()).unwrap();
        assert_eq!(pmf.rows().len(), 100 * 3 * 4);
        assert_eq!(pmf.failure_mass(), &ExactProbability::zero());
    }

    #[test]
    fn profile_work_limit_is_not_numerical_failure_mass() {
        let (profile, output) = profile_with_one_sample("2d6");
        let mut preflight = PreflightLimits::default();
        preflight = PreflightLimits::new(
            preflight.max_sample_values(),
            preflight.max_input_list_values(),
            4,
        )
        .unwrap();
        assert!(matches!(
            finite_profile(
                &profile,
                &[],
                &[output],
                preflight,
                ProbabilityLimits::unlimited(),
                ProbabilityControl::new(),
            ),
            Err(ProbabilityError::Profile(ProfileError::WorkLimit { .. }))
        ));
    }

    #[test]
    fn static_output_and_dynamic_optional_values_keep_exact_types() {
        let mut builder = profile_builder();
        let sample = add_sample(&mut builder, "pool", "1d2");
        let one = builder.add_input("one", InputType::Integer).unwrap();
        let none = builder
            .add_input("none", InputType::OptionalInteger)
            .unwrap();
        let fallback = builder
            .add_input("fallback", InputType::OptionalInteger)
            .unwrap();
        let is_one = builder
            .add_derived(
                "is_one",
                PureOperation::Compare {
                    left: ValueRef::SampleIndex { sample, index: 0 },
                    comparison: IntegerComparison::Equal,
                    right: ValueRef::Input(one),
                },
            )
            .unwrap();
        let optional = builder
            .add_derived(
                "maybe",
                PureOperation::Decision {
                    cases: vec![DecisionCase {
                        condition: ValueRef::Derived(is_one),
                        result: ValueRef::Input(none),
                    }],
                    fallback: ValueRef::Input(fallback),
                },
            )
            .unwrap();
        let output = builder
            .add_output("optional", ValueRef::Derived(optional))
            .unwrap();
        let profile = builder.build().unwrap();
        let inputs = [
            InputValue::Integer(1),
            InputValue::OptionalInteger(None),
            InputValue::OptionalInteger(Some(9)),
        ];
        let pmf = finite_profile(
            &profile,
            &inputs,
            &[output],
            PreflightLimits::default(),
            ProbabilityLimits::unlimited(),
            ProbabilityControl::new(),
        )
        .unwrap();
        assert_eq!(pmf.rows().len(), 2);
        assert_eq!(
            pmf.mass_of(&ProfileOutcome {
                values: [ProfileScalar::OptionalInteger(None); MAX_PROFILE_PROJECTION],
                length: 1,
            }),
            Some(&exact(1, 2))
        );
    }
}
