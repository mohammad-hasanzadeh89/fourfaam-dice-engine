//! Exact finite distributions for the universal dice layer.
//!
//! Integer-weight support vectors represent probabilities as `coefficient /
//! sum(coefficients)`. Each die is convolved into the current support, so work
//! grows with aggregated outcomes rather than enumerated roll histories.

use alloc::vec::Vec;

use num_traits::{One, Zero};

#[cfg(feature = "expressions")]
use num_traits::Signed;

use crate::dice::{NumericFaces, WeightedFaces};

use super::{
    BigInt, ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError,
    ProbabilityInvalidInput, ProbabilityLimits, ProbabilityResource,
    budget::{ProbabilityTracker, bigint_payload_estimate, vector_storage_estimate},
    fallible_sort_by,
};

/// Exact sum distribution for `count` independent standard `sides`-sided dice.
///
/// This is mathematical analysis, not a runtime roll: it consumes no RNG and
/// is independent of runtime draw budgets. A successful result has explicit
/// zero failure mass. Zero count and zero sides are invalid. Resource exhaustion
/// is returned as a structured error; no support is truncated or approximated.
pub fn standard_dice(
    count: u64,
    sides: u64,
    limits: ProbabilityLimits,
    control: ProbabilityControl<'_>,
) -> Result<FinitePmf<u128>, ProbabilityError> {
    if sides == 0 {
        return Err(invalid_positive("sides"));
    }
    validate_count(count)?;
    let _minimum_total = u128::from(count);
    let _maximum_total = u128::from(count).checked_mul(u128::from(sides)).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "checking standard-dice support endpoint",
        },
    )?;
    let minimum = 1_u128;
    let maximum = u128::from(sides);

    // Every standard face is a distinct outcome. Reject an impossible support
    // before converting or allocating the caller-sized face vector.
    check_u64_cap(
        ProbabilityResource::DistributionEntries,
        limits.max_distribution_entries,
        sides,
    )?;
    check_u64_cap(
        ProbabilityResource::IntermediateStates,
        limits.max_intermediate_states,
        sides,
    )?;
    let side_count = usize::try_from(sides).map_err(|_| ProbabilityError::ArithmeticOverflow {
        operation: "converting standard die support size to usize",
    })?;

    let mut tracker = ProbabilityTracker::new(limits, control)?;
    let base = initial_support(
        (1..=sides).map(|face| (u128::from(face), 1_u64)),
        side_count,
        Some(side_count),
        &mut tracker,
    )?;
    finish_dice(
        count,
        base,
        minimum,
        maximum,
        |left, right| {
            left.checked_add(right)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "convolving standard-dice outcomes",
                })
        },
        |outcome, count| {
            outcome
                .checked_mul(u128::from(count))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "scaling standard-dice support endpoint",
                })
        },
        &mut tracker,
    )
}

/// Exact sum distribution for `count` independent draws from signed numeric faces.
///
/// Repeated physical face values contribute their separate equal-probability
/// weight to the same numeric outcome. Zero count is invalid; the validated face
/// list is nonempty. This mathematical distribution does not consume RNG state
/// or runtime draw budgets and returns explicit zero failure mass on success.
pub fn numeric_faces(
    count: u64,
    faces: &NumericFaces,
    limits: ProbabilityLimits,
    control: ProbabilityControl<'_>,
) -> Result<FinitePmf<i128>, ProbabilityError> {
    validate_count(count)?;
    let values = faces.values();
    if values.is_empty() {
        return Err(ProbabilityError::InvalidInput {
            field: "faces",
            reason: ProbabilityInvalidInput::MustNotBeEmpty,
        });
    }
    let (minimum, maximum) = signed_endpoints(values.iter().copied(), count)?;
    let mut tracker = ProbabilityTracker::new(limits, control)?;
    let base = initial_support(
        values
            .iter()
            .copied()
            .map(|value| (i128::from(value), 1_u64)),
        values.len(),
        None,
        &mut tracker,
    )?;
    finish_dice(
        count,
        base,
        minimum,
        maximum,
        |left, right| {
            left.checked_add(right)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "convolving numeric-face outcomes",
                })
        },
        |outcome, count| {
            outcome
                .checked_mul(i128::from(count))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "scaling numeric-face support endpoint",
                })
        },
        &mut tracker,
    )
}

/// Shared exact integer-sum leaf seam for finite FDN scalar analysis.
///
/// The result uses `Some(sum)` for a successful checked `i128` pool sum and a
/// `None` row for the exact mass of histories whose left-to-right checked pool
/// sum overflows. The enclosing FDN solver converts that row to explicit PMF
/// failure mass. This helper takes the caller's tracker and never resets its
/// operation, cancellation, deadline, or live-memory accounting.
#[cfg(feature = "expressions")]
pub(crate) fn uniform_integer_sum(
    count: u64,
    faces: impl IntoIterator<Item = i128>,
    face_count: usize,
    known_distinct_count: Option<usize>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<Option<i128>>, ProbabilityError> {
    uniform_integer_sum_mapped(
        count,
        faces,
        face_count,
        known_distinct_count,
        tracker,
        |value, _| Ok(value),
    )
}

/// Shared checked integer-sum leaf with a tracked per-physical-slot transform.
/// The transform runs before equal values aggregate, so different physical face
/// slots that become equal retain their full combined weight.
#[cfg(feature = "expressions")]
pub(crate) fn uniform_integer_sum_mapped(
    count: u64,
    faces: impl IntoIterator<Item = i128>,
    face_count: usize,
    known_distinct_count: Option<usize>,
    tracker: &mut ProbabilityTracker<'_>,
    mut transform: impl FnMut(i128, &mut ProbabilityTracker<'_>) -> Result<i128, ProbabilityError>,
) -> Result<FinitePmf<Option<i128>>, ProbabilityError> {
    validate_count(count)?;
    if face_count == 0 {
        return Err(ProbabilityError::InvalidInput {
            field: "faces",
            reason: ProbabilityInvalidInput::MustNotBeEmpty,
        });
    }
    let support = initial_support_mapped(
        faces.into_iter().map(|value| (Some(value), 1_u64)),
        face_count,
        known_distinct_count,
        tracker,
        |value, tracker| value.map(|value| transform(value, tracker)).transpose(),
    )?;
    if support.is_empty() {
        return Err(ProbabilityError::InvalidInput {
            field: "faces",
            reason: ProbabilityInvalidInput::MustNotBeEmpty,
        });
    }

    if support.len() == 1 {
        tracker.charge_operations(1)?;
        let count = i128::from(count);
        let mut deterministic = support;
        deterministic[0].0 = deterministic[0]
            .0
            .and_then(|value| value.checked_mul(count));
        return integer_support_to_pmf(deterministic, tracker);
    }
    if count == 1 {
        return integer_support_to_pmf(support, tracker);
    }

    // Non-deterministic counts need at least one later layer per die. Charge
    // before cloning or looping, matching the universal solver's early bound.
    tracker.charge_operations(count - 1)?;
    let current = clone_support(&support, support.capacity(), tracker)?;
    let die = support;
    let mut current = current;
    let mut remaining = count - 1;
    while remaining > 0 {
        tracker.checkpoint()?;
        current = convolve(
            current,
            &die,
            die.capacity(),
            |left, right| {
                Ok(match (left, right) {
                    (Some(left), Some(right)) => left.checked_add(right),
                    _ => None,
                })
            },
            tracker,
        )?;
        remaining -= 1;
    }
    drop(die);
    integer_support_to_pmf(current, tracker)
}

/// Exact weighted Bernoulli sum for an FDN count reducer. `matching_slots` is
/// the number of matching physical slots among `physical_slots`; repeated
/// custom faces are already represented by their separate physical slots.
#[cfg(feature = "expressions")]
pub(crate) fn uniform_integer_count(
    count: u64,
    matching_slots: u64,
    physical_slots: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<u64>, ProbabilityError> {
    validate_count(count)?;
    if physical_slots == 0 || matching_slots > physical_slots {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "FDN count slot weights are outside the physical face domain",
        });
    }
    if matching_slots == 0 || matching_slots == physical_slots {
        tracker.charge_operations(1)?;
        let value = if matching_slots == 0 { 0 } else { count };
        return integer_support_to_pmf(alloc::vec![(value, BigInt::one())], tracker);
    }

    let output_states = count
        .checked_add(1)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "counting reachable FDN count outcomes",
        })?;
    let output_states_usize =
        usize::try_from(output_states).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting FDN count outcomes to usize",
        })?;
    tracker.check_distribution_entries(output_states_usize)?;
    tracker.check_intermediate_states(output_states_usize)?;

    let nonmatching_slots =
        physical_slots
            .checked_sub(matching_slots)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "computing nonmatching FDN physical slots",
            })?;
    let support = initial_support(
        [(0_u64, nonmatching_slots), (1_u64, matching_slots)]
            .into_iter()
            .filter(|(_, weight)| *weight > 0),
        2,
        Some(2),
        tracker,
    )?;
    if count == 1 {
        return integer_support_to_pmf(support, tracker);
    }

    // Each convolution combines the compact 0/1 weighted Bernoulli support
    // with an aggregated count frontier; no sequence of raw draws is visited.
    tracker.charge_operations(count - 1)?;
    let current = clone_support(&support, support.capacity(), tracker)?;
    let die = support;
    let mut current = current;
    let mut remaining = count - 1;
    while remaining > 0 {
        tracker.checkpoint()?;
        current = convolve(
            current,
            &die,
            die.capacity(),
            |left, right| {
                left.checked_add(right)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "convolving FDN count outcomes",
                    })
            },
            tracker,
        )?;
        remaining -= 1;
    }
    drop(die);
    integer_support_to_pmf(current, tracker)
}

/// Exact Bernoulli count with an arbitrary exact per-die success probability.
/// This is used by finite FDN transforms whose physical weights need not fit a
/// single `u64` denominator. The repeated trials are convolved as integer
/// weights; no raw histories are enumerated.
#[cfg(feature = "expressions")]
pub(crate) fn uniform_integer_count_probability(
    count: u64,
    success_probability: &ExactProbability,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<u64>, ProbabilityError> {
    validate_count(count)?;
    tracker.check_rational(success_probability)?;
    if success_probability.is_negative()
        || success_probability.denom().is_negative()
        || success_probability.numer() > success_probability.denom()
    {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "FDN reroll success probability is outside [0, 1]",
        });
    }
    if success_probability.is_zero() || success_probability.is_one() {
        let outcome = if success_probability.is_zero() {
            0
        } else {
            count
        };
        return FinitePmf::try_new_with_tracker(
            [(outcome, ExactProbability::one())],
            ExactProbability::zero(),
            tracker,
        );
    }

    let output_states = count
        .checked_add(1)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "counting reroll Bernoulli outcomes",
        })?;
    let output_states_usize =
        usize::try_from(output_states).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting reroll Bernoulli outcomes to usize",
        })?;
    tracker.check_distribution_entries(output_states_usize)?;
    tracker.check_intermediate_states(output_states_usize)?;
    tracker.charge_operations(count - 1)?;

    let numerator = success_probability.numer();
    let denominator = success_probability.denom();
    let subtraction_bits = denominator
        .bits()
        .max(numerator.bits())
        .checked_add(1)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "preflighting reroll Bernoulli complementary weight",
        })?;
    tracker.charge_operations(1)?;
    tracker.preflight_working_memory(
        bigint_payload_estimate(subtraction_bits)?
            .checked_mul(2)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating reroll Bernoulli subtraction scratch",
            })?,
    )?;
    let failure_weight = denominator - numerator;
    tracker.check_bits(failure_weight.bits())?;

    let requested = vector_storage_estimate::<(u64, BigInt)>(2)?
        .checked_add(bigint_payload_estimate(failure_weight.bits())?)
        .and_then(|bytes| bytes.checked_add(bigint_payload_estimate(numerator.bits()).ok()?))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating reroll Bernoulli support storage",
        })?;
    tracker.preflight_working_memory(requested)?;
    let mut support = Vec::new();
    support
        .try_reserve_exact(2)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "FDN reroll Bernoulli support",
        })?;
    support.push((0_u64, failure_weight));
    support.push((1_u64, numerator.clone()));
    let support_memory = support_storage(&support, support.capacity())?;
    tracker.observe_live_memory(support_memory)?;

    if count == 1 {
        return integer_support_to_pmf(support, tracker);
    }
    let current = clone_support(&support, support.capacity(), tracker)?;
    let die = support;
    let mut current = current;
    let mut remaining = count - 1;
    while remaining > 0 {
        tracker.checkpoint()?;
        current = convolve(
            current,
            &die,
            die.capacity(),
            |left, right| {
                left.checked_add(right)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "convolving reroll Bernoulli counts",
                    })
            },
            tracker,
        )?;
        remaining -= 1;
    }
    drop(die);
    integer_support_to_pmf(current, tracker)
}

/// Aggregate a transformed integer face distribution across independent dice.
/// Each input coefficient is its exact physical weight under one common
/// denominator; the denominator cancels during integer-weight convolution.
/// Checked sum overflow is retained as the `None` outcome for conversion to
/// explicit FDN failure mass by the caller.
#[cfg(feature = "expressions")]
pub(crate) fn uniform_integer_sum_weighted(
    count: u64,
    support: Vec<(i128, BigInt)>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<Option<i128>>, ProbabilityError> {
    validate_count(count)?;
    if support.is_empty() {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "transformed FDN die has empty support",
        });
    }
    tracker.check_intermediate_states(support.len())?;
    tracker.check_distribution_entries(support.len())?;
    let support_count =
        u64::try_from(support.len()).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting transformed FDN support size",
        })?;
    tracker.charge_operations(support_count)?;
    let mut source_memory = vector_storage_estimate::<(i128, BigInt)>(support.capacity())?;
    for (index, (_, weight)) in support.iter().enumerate() {
        tracker.checkpoint()?;
        if weight.is_zero() || weight.is_negative() {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "transformed FDN face weight is not positive",
            });
        }
        tracker.check_bits(weight.bits())?;
        source_memory = source_memory
            .checked_add(bigint_payload_estimate(weight.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating weighted FDN sum source memory",
            })?;
        if index > 0 && support[index - 1].0 == support[index].0 {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "transformed FDN face support is not aggregated",
            });
        }
    }

    tracker.observe_live_memory(source_memory)?;
    let requested = vector_storage_estimate::<(Option<i128>, BigInt)>(support.len())?;
    tracker.preflight_working_memory(requested)?;
    let mut mapped = Vec::new();
    mapped
        .try_reserve_exact(support.len())
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "weighted FDN sum support",
        })?;
    let mapped_inline = vector_storage_estimate::<(Option<i128>, BigInt)>(mapped.capacity())?;
    tracker.preflight_working_memory(mapped_inline)?;
    tracker.observe_live_memory(source_memory.checked_add(mapped_inline).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "accounting simultaneous weighted FDN sum buffers",
        },
    )?)?;
    tracker.charge_operations(support_count)?;
    let mut mapped_payload = 0_u64;
    for (value, weight) in support {
        tracker.checkpoint()?;
        mapped_payload = mapped_payload
            .checked_add(bigint_payload_estimate(weight.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating weighted FDN sum mapped payloads",
            })?;
        mapped.push((Some(value), weight));
    }
    let support_memory =
        mapped_inline
            .checked_add(mapped_payload)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating weighted FDN sum mapped memory",
            })?;
    tracker.observe_live_memory(support_memory)?;

    if mapped.len() == 1 {
        tracker.charge_operations(1)?;
        mapped[0].0 = mapped[0]
            .0
            .and_then(|value| value.checked_mul(i128::from(count)));
        return integer_support_to_pmf(mapped, tracker);
    }
    if count == 1 {
        return integer_support_to_pmf(mapped, tracker);
    }

    tracker.charge_operations(count - 1)?;
    let current = clone_support(&mapped, mapped.capacity(), tracker)?;
    let die = mapped;
    let mut current = current;
    let mut remaining = count - 1;
    while remaining > 0 {
        tracker.checkpoint()?;
        current = convolve(
            current,
            &die,
            die.capacity(),
            |left, right| {
                Ok(match (left, right) {
                    (Some(left), Some(right)) => left.checked_add(right),
                    _ => None,
                })
            },
            tracker,
        )?;
        remaining -= 1;
    }
    drop(die);
    integer_support_to_pmf(current, tracker)
}

/// Exact sum distribution for `count` independent draws from weighted `i64` faces.
///
/// Equal numeric values in different slots have their integer weights added
/// exactly. Zero count is invalid. The weighted face list is already validated
/// and nonempty. This is mathematical analysis with no RNG or runtime roll
/// budget, and successful results have explicit zero failure mass.
pub fn weighted_numeric_dice(
    count: u64,
    faces: &WeightedFaces<i64>,
    limits: ProbabilityLimits,
    control: ProbabilityControl<'_>,
) -> Result<FinitePmf<i128>, ProbabilityError> {
    validate_count(count)?;
    if faces.is_empty() {
        return Err(ProbabilityError::InvalidInput {
            field: "faces",
            reason: ProbabilityInvalidInput::MustNotBeEmpty,
        });
    }
    let (minimum, maximum) = signed_endpoints(faces.entries().map(|entry| *entry.value()), count)?;
    let mut tracker = ProbabilityTracker::new(limits, control)?;
    let base = initial_support(
        faces
            .entries()
            .map(|entry| (i128::from(*entry.value()), entry.weight())),
        faces.len(),
        None,
        &mut tracker,
    )?;
    finish_dice(
        count,
        base,
        minimum,
        maximum,
        |left, right| {
            left.checked_add(right)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "convolving weighted numeric outcomes",
                })
        },
        |outcome, count| {
            outcome
                .checked_mul(i128::from(count))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "scaling weighted numeric support endpoint",
                })
        },
        &mut tracker,
    )
}

/// Exact one-draw distribution over physical positions in a weighted face list.
///
/// The result maps position `i` to the exact mass of slot `i`; equal payloads
/// remain distinct positions. Payloads are borrowed only by this function's
/// input and are neither cloned nor inspected, so callers can map the resulting
/// positional masses to symbolic or nonnumeric values themselves.
pub fn weighted_face_positions<T>(
    faces: &WeightedFaces<T>,
    limits: ProbabilityLimits,
    control: ProbabilityControl<'_>,
) -> Result<FinitePmf<usize>, ProbabilityError> {
    if faces.is_empty() || faces.total_weight() == 0 {
        return Err(ProbabilityError::InvalidInput {
            field: "faces",
            reason: ProbabilityInvalidInput::MustNotBeEmpty,
        });
    }
    let count = faces.len();
    check_count_cap(
        ProbabilityResource::DistributionEntries,
        limits.max_distribution_entries,
        count,
    )?;
    check_count_cap(
        ProbabilityResource::IntermediateStates,
        limits.max_intermediate_states,
        count,
    )?;

    let mut tracker = ProbabilityTracker::new(limits, control)?;
    tracker.check_intermediate_states(count)?;
    tracker.check_distribution_entries(count)?;
    tracker.charge_operations(u64::try_from(count).map_err(|_| {
        ProbabilityError::ArithmeticOverflow {
            operation: "converting weighted face count to u64",
        }
    })?)?;

    let denominator = BigInt::from(faces.total_weight());
    tracker.check_bits(denominator.bits())?;
    let denominator_payload = bigint_payload_estimate(denominator.bits())?;
    let denominator_count =
        u64::try_from(count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "estimating weighted-position denominator copies",
        })?;
    let denominator_count =
        denominator_count
            .checked_add(1)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating weighted-position denominator copies",
            })?;
    let total_denominator_copies = denominator_payload.checked_mul(denominator_count).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating weighted-position denominator copies",
        },
    )?;
    let numerator_payload = bigint_payload_estimate(u64::from(u64::BITS))?
        .checked_mul(
            u64::try_from(count).map_err(|_| ProbabilityError::ArithmeticOverflow {
                operation: "estimating weighted-position numerator payloads",
            })?,
        )
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating weighted-position numerator payloads",
        })?;
    tracker.preflight_working_memory(
        total_denominator_copies
            .checked_add(numerator_payload)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating weighted-position mass storage",
            })?,
    )?;

    let rows = faces.entries().enumerate().map(|(position, face)| {
        (
            position,
            ExactProbability::new_raw(BigInt::from(face.weight()), denominator.clone()),
        )
    });
    FinitePmf::try_new_with_tracker(rows, ExactProbability::zero(), &mut tracker)
}

fn invalid_positive(field: &'static str) -> ProbabilityError {
    ProbabilityError::InvalidInput {
        field,
        reason: ProbabilityInvalidInput::MustBePositive,
    }
}

fn validate_count(count: u64) -> Result<(), ProbabilityError> {
    if count == 0 {
        Err(invalid_positive("count"))
    } else {
        Ok(())
    }
}

fn signed_endpoints(
    values: impl Iterator<Item = i64>,
    count: u64,
) -> Result<(i128, i128), ProbabilityError> {
    let mut values = values;
    let first = values.next().ok_or(ProbabilityError::InvalidInput {
        field: "faces",
        reason: ProbabilityInvalidInput::MustNotBeEmpty,
    })?;
    let (minimum, maximum) = values.fold((first, first), |(minimum, maximum), value| {
        (minimum.min(value), maximum.max(value))
    });
    let count_i128 = i128::from(count);
    let _minimum_total = i128::from(minimum).checked_mul(count_i128).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "checking minimum signed-dice support endpoint",
        },
    )?;
    let _maximum_total = i128::from(maximum).checked_mul(count_i128).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "checking maximum signed-dice support endpoint",
        },
    )?;
    Ok((i128::from(minimum), i128::from(maximum)))
}

fn check_u64_cap(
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

fn check_count_cap(
    resource: ProbabilityResource,
    limit: Option<u64>,
    count: usize,
) -> Result<(), ProbabilityError> {
    let count = u64::try_from(count).map_err(|_| ProbabilityError::ArithmeticOverflow {
        operation: "converting universal probability support count to u64",
    })?;
    check_u64_cap(resource, limit, count)
}

/// Build and aggregate integer-weight support for one draw.
fn initial_support<T, I>(
    faces: I,
    input_count: usize,
    known_distinct_count: Option<usize>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<(T, BigInt)>, ProbabilityError>
where
    T: Copy + Ord,
    I: IntoIterator<Item = (T, u64)>,
{
    initial_support_mapped(
        faces,
        input_count,
        known_distinct_count,
        tracker,
        |outcome, _| Ok(outcome),
    )
}

fn initial_support_mapped<T, U, I, F>(
    faces: I,
    input_count: usize,
    known_distinct_count: Option<usize>,
    tracker: &mut ProbabilityTracker<'_>,
    mut transform: F,
) -> Result<Vec<(U, BigInt)>, ProbabilityError>
where
    T: Copy,
    U: Copy + Ord,
    I: IntoIterator<Item = (T, u64)>,
    F: FnMut(T, &mut ProbabilityTracker<'_>) -> Result<U, ProbabilityError>,
{
    if input_count == 0 {
        return Err(ProbabilityError::InvalidInput {
            field: "faces",
            reason: ProbabilityInvalidInput::MustNotBeEmpty,
        });
    }
    tracker.check_intermediate_states(input_count)?;
    if let Some(distinct_count) = known_distinct_count {
        tracker.check_distribution_entries(distinct_count)?;
    }
    let operation_count =
        u64::try_from(input_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting universal face count to u64",
        })?;
    tracker.charge_operations(operation_count)?;

    let capacity = input_count;
    let inline = vector_storage_estimate::<(U, BigInt)>(capacity)?;
    // Reserve conservatively for a maximum-width u64 weight in every input row.
    // IntegerBits is checked against each borrowed weight's actual width below.
    let payload_per_entry = bigint_payload_estimate(u64::from(u64::BITS))?;
    let payload = payload_per_entry.checked_mul(operation_count).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating initial integer-weight support",
        },
    )?;
    tracker.preflight_working_memory(inline.checked_add(payload).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating initial integer-weight support",
        },
    )?)?;

    let mut support = Vec::new();
    support
        .try_reserve_exact(capacity)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "universal die support",
        })?;
    let actual_inline = vector_storage_estimate::<(U, BigInt)>(support.capacity())?;
    tracker.observe_live_memory(actual_inline.checked_add(payload).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating reserved initial support",
        },
    )?)?;

    for (input, weight) in faces {
        tracker.checkpoint()?;
        if weight == 0 {
            return Err(ProbabilityError::InvalidInput {
                field: "weight",
                reason: ProbabilityInvalidInput::MustBePositive,
            });
        }
        let outcome = transform(input, tracker)?;
        let weight_bits = u64::from(u64::BITS - weight.leading_zeros());
        tracker.check_bits(weight_bits)?;
        let weight = BigInt::from(weight);
        support.push((outcome, weight));
    }
    let actual_memory = support_storage(&support, support.capacity())?;
    tracker.observe_live_memory(actual_memory)?;
    sort_and_aggregate(&mut support, tracker)?;
    if known_distinct_count.is_none() {
        tracker.check_distribution_entries(support.len())?;
    }
    let actual_memory = support_storage(&support, support.capacity())?;
    tracker.observe_live_memory(actual_memory)?;
    Ok(support)
}

/// Sort weighted outcomes, then sum equal keys in place without another layer.
fn sort_and_aggregate<T: Copy + Ord>(
    rows: &mut Vec<(T, BigInt)>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    fallible_sort_by(&mut rows[..], |left, right| left.0.cmp(&right.0), tracker)?;

    let length = rows.len();
    let mut read = 0;
    let mut write = 0;
    while read < length {
        let outcome = rows[read].0;
        let mut sum: Option<BigInt> = None;
        while read < length && rows[read].0 == outcome {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            let term = core::mem::take(&mut rows[read].1);
            if let Some(previous) = sum.take() {
                sum = Some(add_weights(&previous, &term, tracker)?);
            } else {
                sum = Some(term);
            }
            read += 1;
        }
        rows[write] = (
            outcome,
            sum.ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "aggregating empty universal support group",
            })?,
        );
        write += 1;
    }
    rows.truncate(write);
    Ok(())
}

fn support_storage<T>(rows: &[(T, BigInt)], capacity: usize) -> Result<u64, ProbabilityError> {
    let mut bytes = vector_storage_estimate::<(T, BigInt)>(capacity)?;
    for (_, weight) in rows {
        bytes = bytes
            .checked_add(bigint_payload_estimate(weight.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating integer-weight support payloads",
            })?;
    }
    Ok(bytes)
}

fn candidate_storage<T>(capacity: usize, maximum_bits: u64) -> Result<u64, ProbabilityError> {
    let inline = vector_storage_estimate::<(T, BigInt)>(capacity)?;
    let payload = bigint_payload_estimate(maximum_bits)?
        .checked_mul(
            u64::try_from(capacity).map_err(|_| ProbabilityError::ArithmeticOverflow {
                operation: "converting convolution capacity to u64",
            })?,
        )
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating convolution coefficients",
        })?;
    inline
        .checked_add(payload)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating convolution candidate storage",
        })
}

fn multiply_weights(
    left: &BigInt,
    right: &BigInt,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    tracker.checkpoint()?;
    tracker.charge_operations(1)?;
    let upper_bits =
        left.bits()
            .checked_add(right.bits())
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting convolution coefficient multiplication",
            })?;
    let scratch = bigint_payload_estimate(upper_bits)?.checked_mul(3).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating convolution multiplication scratch",
        },
    )?;
    tracker.preflight_working_memory(scratch)?;
    let product = left * right;
    tracker.check_bits(product.bits())?;
    Ok(product)
}

fn add_weights(
    left: &BigInt,
    right: &BigInt,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    tracker.checkpoint()?;
    tracker.charge_operations(1)?;
    let upper_bits = left.bits().max(right.bits()).checked_add(1).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "preflighting convolution coefficient addition",
        },
    )?;
    let scratch = bigint_payload_estimate(upper_bits)?.checked_mul(2).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating convolution addition scratch",
        },
    )?;
    tracker.preflight_working_memory(scratch)?;
    let sum = left + right;
    tracker.check_bits(sum.bits())?;
    Ok(sum)
}

fn convolve<T, F>(
    current: Vec<(T, BigInt)>,
    die: &[(T, BigInt)],
    die_capacity: usize,
    combine: F,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<(T, BigInt)>, ProbabilityError>
where
    T: Copy + Ord,
    F: Fn(T, T) -> Result<T, ProbabilityError>,
{
    let pair_count =
        current
            .len()
            .checked_mul(die.len())
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting universal convolution candidates",
            })?;
    tracker.check_intermediate_states(pair_count)?;
    let left_max_bits = current
        .iter()
        .map(|(_, weight)| weight.bits())
        .max()
        .unwrap_or(1);
    let die_max_bits = die
        .iter()
        .map(|(_, weight)| weight.bits())
        .max()
        .unwrap_or(1);
    let product_bits =
        left_max_bits
            .checked_add(die_max_bits)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting maximum convolution coefficient",
            })?;
    tracker.check_bits(product_bits)?;

    let current_memory = support_storage(&current, current.capacity())?;
    let die_memory = support_storage(die, die_capacity)?;
    tracker.observe_live_memory(current_memory.checked_add(die_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating active universal support layers",
        },
    )?)?;
    let candidate_memory = candidate_storage::<T>(pair_count, product_bits)?;
    tracker.preflight_working_memory(candidate_memory)?;
    let mut candidates = Vec::new();
    candidates
        .try_reserve_exact(pair_count)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "universal convolution candidates",
        })?;
    let actual_candidate_memory = candidate_storage::<T>(candidates.capacity(), product_bits)?;
    tracker.observe_live_memory(
        current_memory
            .checked_add(die_memory)
            .and_then(|bytes| bytes.checked_add(actual_candidate_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating reserved convolution layers",
            })?,
    )?;

    for (left_outcome, left_weight) in &current {
        for (die_outcome, die_weight) in die {
            tracker.checkpoint()?;
            let outcome = combine(*left_outcome, *die_outcome)?;
            let weight = multiply_weights(left_weight, die_weight, tracker)?;
            candidates.push((outcome, weight));
        }
    }
    sort_and_aggregate(&mut candidates, tracker)?;
    tracker.check_distribution_entries(candidates.len())?;

    // The old layer is dead once all candidate pairs have been produced. Drop it
    // before allocating a compact next layer so the estimate includes only live
    // values rather than ghost capacity from a consumed DP frontier.
    drop(current);
    let active_memory = die_memory
        .checked_add(support_storage(&candidates, candidates.capacity())?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating aggregated convolution support",
        })?;
    tracker.observe_live_memory(active_memory)?;
    if candidates.capacity() > candidates.len().saturating_mul(2).max(16) {
        let compact_memory = support_storage(&candidates, candidates.len())?;
        tracker.preflight_working_memory(compact_memory)?;
        let mut compact = Vec::new();
        compact.try_reserve_exact(candidates.len()).map_err(|_| {
            ProbabilityError::AllocationFailed {
                collection: "compacted universal convolution support",
            }
        })?;
        let compact_actual = support_storage(&candidates, compact.capacity())?;
        tracker.observe_live_memory(active_memory.checked_add(compact_actual).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating compacted convolution layers",
            },
        )?)?;
        compact.append(&mut candidates);
        drop(candidates);
        candidates = compact;
    }
    let next_memory = die_memory
        .checked_add(support_storage(&candidates, candidates.capacity())?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating next universal convolution layer",
        })?;
    tracker.observe_live_memory(next_memory)?;
    Ok(candidates)
}

fn finish_dice<T, F, S>(
    count: u64,
    support: Vec<(T, BigInt)>,
    minimum: T,
    maximum: T,
    combine: F,
    scale: S,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<T>, ProbabilityError>
where
    T: Copy + Ord,
    F: Fn(T, T) -> Result<T, ProbabilityError>,
    S: Fn(T, u64) -> Result<T, ProbabilityError>,
{
    // Check the independently computed extremal endpoints in the result domain.
    let _scaled_minimum = scale(minimum, count)?;
    let _scaled_maximum = scale(maximum, count)?;
    if support.len() == 1 {
        let outcome = scale(support[0].0, count)?;
        let support_memory = support_storage(&support, support.capacity())?;
        tracker.observe_live_memory(support_memory)?;
        tracker.set_live_memory_floor(support_memory)?;
        return FinitePmf::try_new_with_tracker(
            [(outcome, ExactProbability::one())],
            ExactProbability::zero(),
            tracker,
        );
    }
    if count == 1 {
        return integer_support_to_pmf(support, tracker);
    }

    // Keep an immutable one-die layer and a separately owned current layer.
    // Clone only after preflighting both vectors and all copied BigInt payloads.
    // A non-deterministic count has at least one operation per later die. Charge
    // this lower bound up front, so a huge count fails before cloning or looping.
    tracker.charge_operations(count - 1)?;
    let current = clone_support(&support, support.capacity(), tracker)?;
    let die = support;
    let mut current = current;
    let mut remaining = count - 1;
    while remaining > 0 {
        tracker.checkpoint()?;
        current = convolve(current, &die, die.capacity(), &combine, tracker)?;
        remaining -= 1;
    }
    drop(die);
    let current_memory = support_storage(&current, current.capacity())?;
    tracker.observe_live_memory(current_memory)?;
    integer_support_to_pmf(current, tracker)
}

fn clone_support<T: Copy>(
    support: &[(T, BigInt)],
    source_capacity: usize,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<(T, BigInt)>, ProbabilityError> {
    let source_memory = support_storage(support, source_capacity)?;
    tracker.observe_live_memory(source_memory)?;
    tracker.preflight_working_memory(source_memory)?;
    let mut cloned = Vec::new();
    cloned
        .try_reserve_exact(support.len())
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "universal die support layer",
        })?;
    for (outcome, coefficient) in support {
        tracker.checkpoint()?;
        cloned.push((*outcome, coefficient.clone()));
    }
    let clone_memory = support_storage(&cloned, cloned.capacity())?;
    tracker.observe_live_memory(source_memory.checked_add(clone_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating cloned universal die support",
        },
    )?)?;
    Ok(cloned)
}

fn integer_support_to_pmf<T: Ord>(
    support: Vec<(T, BigInt)>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<T>, ProbabilityError> {
    if support.is_empty() {
        return Err(ProbabilityError::ArithmeticOverflow {
            operation: "publishing empty universal dice support",
        });
    }
    let enclosing_floor = tracker.live_memory_floor();
    let support_memory = support_storage(&support, support.capacity())?;
    tracker.observe_live_memory(support_memory)?;
    let mut denominator = BigInt::zero();
    for (_, coefficient) in &support {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let accumulator_memory = bigint_payload_estimate(denominator.bits())?;
        tracker.observe_live_memory(support_memory.checked_add(accumulator_memory).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating universal denominator accumulator",
            },
        )?)?;
        denominator = add_weights(&denominator, coefficient, tracker)?;
    }
    if denominator.is_zero() {
        return Err(ProbabilityError::ArithmeticOverflow {
            operation: "computing universal probability denominator",
        });
    }
    tracker.observe_live_memory(support_memory)?;
    let denominator_payload = bigint_payload_estimate(denominator.bits())?;
    let denominator_floor = enclosing_floor
        .checked_add(support_memory)
        .and_then(|bytes| bytes.checked_add(denominator_payload))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating universal probability denominator storage",
        })?;
    tracker.replace_live_memory_floor(denominator_floor)?;
    let copies = denominator_payload
        .checked_mul(u64::try_from(support.len()).map_err(|_| {
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating universal probability denominator copies",
            }
        })?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating universal probability denominator copies",
        })?;
    tracker.preflight_working_memory(copies)?;

    let rows = support.into_iter().map(|(outcome, coefficient)| {
        (
            outcome,
            ExactProbability::new_raw(coefficient, denominator.clone()),
        )
    });
    let result = FinitePmf::try_new_with_tracker(rows, ExactProbability::zero(), tracker);
    // The returned PMF is accounted by its enclosing caller at the next
    // operation boundary. Restore the caller's live floor now, including on an
    // error, so nested universal support construction cannot erase or retain a
    // stale leaf floor.
    tracker.replace_live_memory_floor(enclosing_floor)?;
    result
}
