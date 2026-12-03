//! Exact finite FDN keep/drop analysis.
//!
//! Pools whose checked sum is provably safe in every order use a weighted
//! histogram frontier. Full-width mixed-sign pools whose checked prefix sum
//! can depend on survivor creation order use a budgeted ordered-state frontier.

use alloc::vec::Vec;
use core::cmp::Ordering;
use num_traits::{One, Zero};

use crate::exact::ExactRational;
use crate::fdn::{DicePool, FaceBound, PoolFaces, PoolModifier};

use super::budget::{bigint_payload_estimate, vector_storage_estimate};
use super::{
    BigInt, ExactProbability, FinitePmf, ProbabilityError, ProbabilityTracker, fallible_sort_by,
};

/// Analyze a finite pool that contains at least one keep/drop modifier.
pub(super) fn analyze_pool(
    pool: &DicePool,
    slots_memory: u64,
    retained_pmf_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let mut first_selection = None;
    for (index, modifier) in pool.modifiers.iter().enumerate() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if is_selection(modifier) {
            first_selection = Some(index);
            break;
        }
    }
    let first_selection = first_selection.ok_or(ProbabilityError::AnalysisInvariant {
        description: "selection analyzer received a pool without selection",
    })?;
    let categories = collect_categories(pool, &pool.modifiers[..first_selection], tracker)?;
    let base_memory = slots_memory.checked_add(retained_pmf_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "counting retained FDN selection inputs",
        },
    )?;
    let terminal_count = pool.modifiers.last().and_then(|modifier| match modifier {
        PoolModifier::CountSuccess(condition) | PoolModifier::CountFailure(condition) => {
            Some(*condition)
        }
        _ => None,
    });
    let order_independent = terminal_count.is_some()
        || sum_is_order_independent(pool, &categories, first_selection, tracker)?;

    tracker.replace_live_memory_floor(base_memory)?;
    if order_independent {
        let pmf = analyze_histograms(pool, categories, first_selection, tracker)?;
        tracker.replace_live_memory_floor(base_memory)?;
        Ok(pmf)
    } else {
        let pmf = analyze_ordered_states(pool, categories, first_selection, tracker)?;
        tracker.replace_live_memory_floor(base_memory)?;
        Ok(pmf)
    }
}

fn is_selection(modifier: &PoolModifier) -> bool {
    matches!(
        modifier,
        PoolModifier::KeepHighest(_)
            | PoolModifier::KeepLowest(_)
            | PoolModifier::DropHighest(_)
            | PoolModifier::DropLowest(_)
    )
}

fn collect_categories(
    pool: &DicePool,
    prefix_bounds: &[PoolModifier],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<(i128, u64)>, ProbabilityError> {
    let face_count_u64 = pool
        .faces
        .face_count()
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "converting FDN selection face count to u64",
        })?;
    let face_count =
        usize::try_from(face_count_u64).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting FDN selection face count to usize",
        })?;
    let values = match &pool.faces {
        PoolFaces::Standard { sides } => collect_categories_from_values(
            (1..=*sides).map(i128::from),
            face_count,
            prefix_bounds,
            tracker,
        )?,
        PoolFaces::Percentile => {
            collect_categories_from_values(1_i128..=100_i128, face_count, prefix_bounds, tracker)?
        }
        PoolFaces::Fate => {
            collect_categories_from_values([-1_i128, 0, 1], face_count, prefix_bounds, tracker)?
        }
        PoolFaces::Custom(values) => collect_categories_from_values(
            values.iter().copied(),
            face_count,
            prefix_bounds,
            tracker,
        )?,
    };
    Ok(values)
}

fn collect_categories_from_values(
    values: impl IntoIterator<Item = i128>,
    face_count: usize,
    prefix_bounds: &[PoolModifier],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Vec<(i128, u64)>, ProbabilityError> {
    if face_count == 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "validated FDN pool has no physical faces",
        });
    }
    tracker.check_intermediate_states(face_count)?;
    let face_count_u64 =
        u64::try_from(face_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting FDN selection face count to u64",
        })?;
    let bounds_per_face =
        u64::try_from(prefix_bounds.len()).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "counting FDN selection prefix bounds",
        })?;
    tracker.charge_operations(
        face_count_u64
            .checked_mul(bounds_per_face.checked_add(1).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "counting FDN selection face work",
                },
            )?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "precharging FDN selection face transforms",
            })?,
    )?;
    let requested = vector_storage_estimate::<(i128, u64)>(face_count)?;
    tracker.preflight_working_memory(requested)?;
    let mut categories: Vec<(i128, u64)> = Vec::new();
    categories
        .try_reserve_exact(face_count)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "FDN selection face categories",
        })?;
    tracker.observe_live_memory(vector_storage_estimate::<(i128, u64)>(
        categories.capacity(),
    )?)?;

    for sampled in values {
        tracker.checkpoint()?;
        let mut value = sampled;
        for modifier in prefix_bounds {
            tracker.checkpoint()?;
            value = match modifier {
                PoolModifier::FaceBound(FaceBound::Minimum(minimum)) => value.max(*minimum),
                PoolModifier::FaceBound(FaceBound::Maximum(maximum)) => value.min(*maximum),
                _ => {
                    return Err(ProbabilityError::AnalysisInvariant {
                        description: "non-bound modifier precedes first FDN selection",
                    });
                }
            };
        }
        categories.push((value, 1));
    }
    if categories.len() != face_count {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "FDN face iterator length disagrees with validated face count",
        });
    }
    fallible_sort_by(&mut categories, |left, right| left.0.cmp(&right.0), tracker)?;
    let mut write = 0_usize;
    for read in 0..categories.len() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let (value, multiplicity) = categories[read];
        if write > 0 && categories[write - 1].0 == value {
            categories[write - 1].1 = categories[write - 1].1.checked_add(multiplicity).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "aggregating FDN physical selection slots",
                },
            )?;
        } else {
            categories[write] = (value, multiplicity);
            write += 1;
        }
    }
    categories.truncate(write);
    tracker.check_distribution_entries(categories.len())?;
    tracker.observe_live_memory(vector_storage_estimate::<(i128, u64)>(
        categories.capacity(),
    )?)?;
    Ok(categories)
}

/// Prove every possible checked prefix sum is representable, not just the
/// unbounded or final total. The positive and negative contributions are
/// bounded independently, which is conservative and independent of ordering.
fn sum_is_order_independent(
    pool: &DicePool,
    categories: &[(i128, u64)],
    first_selection: usize,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<bool, ProbabilityError> {
    let mut active = pool.count;
    for modifier in &pool.modifiers[first_selection..] {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if let Some(requested) = selection_count(modifier) {
            active = match modifier {
                PoolModifier::KeepHighest(_) | PoolModifier::KeepLowest(_) => requested,
                PoolModifier::DropHighest(_) | PoolModifier::DropLowest(_) => active
                    .checked_sub(requested)
                    .ok_or(ProbabilityError::AnalysisInvariant {
                        description: "validated FDN selection underflowed active pool size",
                    })?,
                _ => active,
            };
        }
    }
    if active == 0 {
        return Ok(true);
    }
    let mut minimum = i128::MAX;
    let mut maximum = i128::MIN;
    for (initial, _) in categories {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let mut value = *initial;
        for modifier in &pool.modifiers[first_selection..] {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            if let PoolModifier::FaceBound(bound) = modifier {
                value = match bound {
                    FaceBound::Minimum(bound) => value.max(*bound),
                    FaceBound::Maximum(bound) => value.min(*bound),
                };
            }
        }
        minimum = minimum.min(value);
        maximum = maximum.max(value);
    }
    let active = i128::from(active);
    let max_positive = maximum.max(0);
    let min_negative = minimum.min(0);
    let positive_safe = max_positive.checked_mul(active).is_some();
    let negative_safe = min_negative.checked_mul(active).is_some();
    Ok(positive_safe && negative_safe)
}

fn selection_count(modifier: &PoolModifier) -> Option<u64> {
    match modifier {
        PoolModifier::KeepHighest(count)
        | PoolModifier::KeepLowest(count)
        | PoolModifier::DropHighest(count)
        | PoolModifier::DropLowest(count) => Some(*count),
        _ => None,
    }
}

fn analyze_histograms(
    pool: &DicePool,
    categories: Vec<(i128, u64)>,
    first_selection: usize,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let count = categories.len();
    let category_memory = vector_storage_estimate::<(i128, u64)>(categories.capacity())?;
    tracker.observe_live_memory(category_memory)?;
    tracker.check_intermediate_states(count)?;
    let requested = vector_storage_estimate::<u64>(count)?
        .checked_add(vector_storage_estimate::<(i128, u64)>(count)?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN histogram selection scratch",
        })?;
    tracker.preflight_working_memory(requested)?;
    let mut allocations = Vec::new();
    allocations
        .try_reserve_exact(count)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "FDN selection histogram counts",
        })?;
    allocations.resize(count, 0_u64);
    let mut histogram = Vec::new();
    histogram
        .try_reserve_exact(count)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "FDN selection histogram",
        })?;
    let scratch_memory = vector_storage_estimate::<u64>(allocations.capacity())?
        .checked_add(vector_storage_estimate::<(i128, u64)>(
            histogram.capacity(),
        )?)
        .and_then(|memory| memory.checked_add(category_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN histogram selection memory",
        })?;
    tracker.observe_live_memory(scratch_memory)?;
    let denominator = bigint_power(
        pool.faces
            .face_count()
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "converting FDN physical face count for histogram denominator",
            })?,
        pool.count,
        tracker,
    )?;
    let denominator_memory = bigint_payload_estimate(denominator.bits())?;
    tracker.observe_live_memory(scratch_memory.checked_add(denominator_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN histogram working storage",
        },
    )?)?;

    let mut rows = HistogramRows {
        categories,
        allocations,
        histogram,
        pool_count: pool.count,
        modifiers: &pool.modifiers[first_selection..],
        denominator,
        first: true,
        finished: false,
    };
    let persistent_memory = scratch_memory.checked_add(denominator_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN histogram persistent scratch",
        },
    )?;
    let mut weighted_outcomes = Vec::<(i128, BigInt)>::new();
    let mut outcomes_capacity_memory = 0_u64;
    let mut outcomes_payload_memory = 0_u64;
    while let Some((outcome, weight)) = rows.next_row(tracker)? {
        let incoming_payload = bigint_payload_estimate(weight.bits())?;
        let next_length =
            weighted_outcomes
                .len()
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "counting FDN histogram result rows",
                })?;
        tracker.check_intermediate_states(next_length)?;
        if next_length > weighted_outcomes.capacity() {
            let target = if weighted_outcomes.capacity() == 0 {
                4
            } else {
                weighted_outcomes
                    .capacity()
                    .checked_mul(2)
                    .unwrap_or(next_length)
                    .max(next_length)
            };
            let requested = vector_storage_estimate::<(i128, BigInt)>(target)?;
            tracker.preflight_working_memory(requested.checked_add(incoming_payload).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "preflighting FDN histogram outcome storage",
                },
            )?)?;
            weighted_outcomes
                .try_reserve_exact(target - weighted_outcomes.len())
                .map_err(|_| ProbabilityError::AllocationFailed {
                    collection: "FDN histogram weighted outcomes",
                })?;
            outcomes_capacity_memory =
                vector_storage_estimate::<(i128, BigInt)>(weighted_outcomes.capacity())?;
        } else {
            tracker.preflight_working_memory(incoming_payload)?;
        }
        outcomes_payload_memory = outcomes_payload_memory
            .checked_add(incoming_payload)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting FDN histogram outcome masses",
            })?;
        tracker.observe_live_memory(
            persistent_memory
                .checked_add(outcomes_capacity_memory)
                .and_then(|memory| memory.checked_add(outcomes_payload_memory))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "estimating FDN histogram result storage",
                })?,
        )?;
        weighted_outcomes.push((outcome, weight));
    }
    let denominator = core::mem::replace(&mut rows.denominator, BigInt::zero());
    let denominator_bytes = bigint_payload_estimate(denominator.bits())?;
    drop(rows);
    fallible_sort_by(
        &mut weighted_outcomes,
        |left, right| left.0.cmp(&right.0),
        tracker,
    )?;
    aggregate_integer_outcomes(
        &mut weighted_outcomes,
        &mut outcomes_payload_memory,
        persistent_memory,
        tracker,
    )?;
    let aggregated_capacity_memory =
        vector_storage_estimate::<(i128, BigInt)>(weighted_outcomes.capacity())?;
    let aggregated_memory = aggregated_capacity_memory
        .checked_add(outcomes_payload_memory)
        .and_then(|memory| memory.checked_add(denominator_bytes))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating aggregated FDN histogram outcomes",
        })?;
    tracker.observe_live_memory(aggregated_memory)?;
    let base_memory = tracker.live_memory_floor();
    tracker.set_live_memory_floor(base_memory.checked_add(aggregated_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "retaining FDN histogram input during PMF construction",
        },
    )?)?;
    let mut output_rows = IntegerWeightedRows {
        outcomes: &weighted_outcomes,
        index: 0,
        denominator,
    };
    let pmf = FinitePmf::try_new_generated_with_tracker(
        move |tracker| output_rows.next_row(tracker),
        ExactProbability::zero(),
        tracker,
    )?;
    drop(weighted_outcomes);
    tracker.replace_live_memory_floor(base_memory)?;
    Ok(pmf)
}

struct HistogramRows<'a> {
    categories: Vec<(i128, u64)>,
    allocations: Vec<u64>,
    histogram: Vec<(i128, u64)>,
    pool_count: u64,
    modifiers: &'a [PoolModifier],
    denominator: BigInt,
    first: bool,
    finished: bool,
}

impl HistogramRows<'_> {
    fn next_row(
        &mut self,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<Option<(i128, BigInt)>, ProbabilityError> {
        if self.finished {
            return Ok(None);
        }
        tracker.checkpoint()?;
        if self.first {
            self.first = false;
            if let Some(last) = self.allocations.last_mut() {
                *last = self.pool_count;
            } else {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "FDN selection histogram has no face categories",
                });
            }
        }

        let mut remaining = self.pool_count;
        let mut weight = BigInt::one();
        for (index, ((_, physical_weight), selected)) in self
            .categories
            .iter()
            .zip(self.allocations.iter())
            .enumerate()
        {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            if *selected > remaining {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "FDN histogram allocation exceeds remaining dice",
                });
            }
            let ways = binomial(remaining, *selected, tracker)?;
            weight = bigint_multiply(&weight, &ways, tracker)?;
            let slot_ways = bigint_power(*physical_weight, *selected, tracker)?;
            weight = bigint_multiply(&weight, &slot_ways, tracker)?;
            remaining =
                remaining
                    .checked_sub(*selected)
                    .ok_or(ProbabilityError::AnalysisInvariant {
                        description: "FDN histogram remaining-dice count underflowed",
                    })?;
            if index + 1 == self.categories.len() && remaining != 0 {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "FDN histogram does not allocate every die",
                });
            }
        }
        if self.categories.is_empty() {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "FDN histogram has no distinct physical face values",
            });
        }

        self.histogram.clear();
        for (index, ((value, _), selected)) in self
            .categories
            .iter()
            .zip(self.allocations.iter())
            .enumerate()
        {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            if *selected > 0 {
                self.histogram.push((*value, *selected));
            }
            if index >= self.categories.len() {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "FDN selection histogram scan escaped category vector",
                });
            }
        }
        let outcome = apply_histogram_modifiers(&mut self.histogram, self.modifiers, tracker)?;
        advance_composition(
            &mut self.allocations,
            self.pool_count,
            &mut self.finished,
            tracker,
        )?;
        Ok(Some((outcome, weight)))
    }
}

fn aggregate_integer_outcomes(
    outcomes: &mut Vec<(i128, BigInt)>,
    payload_memory: &mut u64,
    persistent_memory: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let length = outcomes.len();
    let mut write = 0_usize;
    for read in 0..length {
        tracker.checkpoint()?;
        let duplicate = if write > 0 {
            tracker.charge_operations(1)?;
            outcomes[write - 1].0 == outcomes[read].0
        } else {
            false
        };
        if duplicate {
            let old_memory = bigint_payload_estimate(outcomes[write - 1].1.bits())?;
            let merged = bigint_add(&outcomes[write - 1].1, &outcomes[read].1, tracker)?;
            let new_memory = bigint_payload_estimate(merged.bits())?;
            *payload_memory = payload_memory
                .checked_sub(old_memory)
                .and_then(|bytes| bytes.checked_add(new_memory))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "updating FDN histogram outcome mass storage",
                })?;
            outcomes[write - 1].1 = merged;
            let capacity_memory = vector_storage_estimate::<(i128, BigInt)>(outcomes.capacity())?;
            tracker.observe_live_memory(
                persistent_memory
                    .checked_add(capacity_memory)
                    .and_then(|memory| memory.checked_add(*payload_memory))
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "estimating aggregated FDN histogram masses",
                    })?,
            )?;
        } else {
            if write != read {
                outcomes.swap(write, read);
            }
            write += 1;
        }
    }
    outcomes.truncate(write);

    *payload_memory = 0;
    for (_, weight) in outcomes.iter() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        *payload_memory = payload_memory
            .checked_add(bigint_payload_estimate(weight.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting aggregated FDN histogram masses",
            })?;
    }
    let memory = vector_storage_estimate::<(i128, BigInt)>(outcomes.capacity())?
        .checked_add(*payload_memory)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating final FDN histogram mass storage",
        })?;
    tracker.observe_live_memory(persistent_memory.checked_add(memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating final FDN histogram aggregate",
        },
    )?)?;
    Ok(())
}

fn advance_composition(
    allocations: &mut [u64],
    total: u64,
    finished: &mut bool,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    if allocations.len() == 1 {
        *finished = true;
        return Ok(());
    }
    for index in (0..allocations.len() - 1).rev() {
        let mut prefix = 0_u64;
        for count in allocations.iter().take(index) {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            prefix = prefix
                .checked_add(*count)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "advancing FDN histogram composition",
                })?;
        }
        let maximum = total
            .checked_sub(prefix)
            .ok_or(ProbabilityError::AnalysisInvariant {
                description: "FDN histogram composition prefix exceeds total",
            })?;
        if allocations[index] < maximum {
            allocations[index] =
                allocations[index]
                    .checked_add(1)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "incrementing FDN histogram composition",
                    })?;
            let prefix_end = allocations.len() - 1;
            for count in allocations.iter_mut().take(prefix_end).skip(index + 1) {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                *count = 0;
            }
            let mut prefix = 0_u64;
            for count in allocations.iter().take(prefix_end) {
                tracker.checkpoint()?;
                tracker.charge_operations(1)?;
                prefix =
                    prefix
                        .checked_add(*count)
                        .ok_or(ProbabilityError::ArithmeticOverflow {
                            operation: "resetting FDN histogram composition suffix",
                        })?;
            }
            allocations[allocations.len() - 1] =
                total
                    .checked_sub(prefix)
                    .ok_or(ProbabilityError::AnalysisInvariant {
                        description: "FDN histogram suffix exceeds total dice",
                    })?;
            return Ok(());
        }
    }
    *finished = true;
    Ok(())
}

fn apply_histogram_modifiers(
    histogram: &mut Vec<(i128, u64)>,
    modifiers: &[PoolModifier],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<i128, ProbabilityError> {
    for modifier in modifiers {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        match modifier {
            PoolModifier::FaceBound(bound) => {
                for (value, _) in histogram.iter_mut() {
                    tracker.checkpoint()?;
                    tracker.charge_operations(1)?;
                    *value = match bound {
                        FaceBound::Minimum(minimum) => (*value).max(*minimum),
                        FaceBound::Maximum(maximum) => (*value).min(*maximum),
                    };
                }
                compact_histogram(histogram, tracker)?;
            }
            PoolModifier::KeepHighest(count) => {
                select_histogram(histogram, Selection::KeepHighest, *count, tracker)?;
            }
            PoolModifier::KeepLowest(count) => {
                select_histogram(histogram, Selection::KeepLowest, *count, tracker)?;
            }
            PoolModifier::DropHighest(count) => {
                select_histogram(histogram, Selection::DropHighest, *count, tracker)?;
            }
            PoolModifier::DropLowest(count) => {
                select_histogram(histogram, Selection::DropLowest, *count, tracker)?;
            }
            PoolModifier::CountSuccess(condition) | PoolModifier::CountFailure(condition) => {
                let mut count = 0_u64;
                for (value, frequency) in histogram.iter() {
                    tracker.checkpoint()?;
                    tracker.charge_operations(1)?;
                    if condition.comparison.matches(*value, condition.value) {
                        count = count.checked_add(*frequency).ok_or(
                            ProbabilityError::ArithmeticOverflow {
                                operation: "counting FDN histogram matches",
                            },
                        )?;
                    }
                }
                return Ok(i128::from(count));
            }
            _ => {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "unsupported modifier reached FDN histogram selection",
                });
            }
        }
    }

    let mut sum = 0_i128;
    for (value, frequency) in histogram.iter() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let frequency = i128::from(*frequency);
        let contribution =
            value
                .checked_mul(frequency)
                .ok_or(ProbabilityError::AnalysisInvariant {
                    description: "proved-safe FDN histogram contribution overflowed",
                })?;
        sum = sum
            .checked_add(contribution)
            .ok_or(ProbabilityError::AnalysisInvariant {
                description: "proved-safe FDN histogram sum overflowed",
            })?;
    }
    Ok(sum)
}

fn compact_histogram(
    histogram: &mut Vec<(i128, u64)>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let length = histogram.len();
    let mut write = 0_usize;
    for read in 0..length {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let (value, count) = histogram[read];
        if count == 0 {
            continue;
        }
        if write > 0 && histogram[write - 1].0 == value {
            histogram[write - 1].1 = histogram[write - 1].1.checked_add(count).ok_or(
                ProbabilityError::ArithmeticOverflow {
                    operation: "aggregating bounded FDN selection histogram",
                },
            )?;
        } else {
            histogram[write] = (value, count);
            write += 1;
        }
    }
    histogram.truncate(write);
    Ok(())
}

#[derive(Clone, Copy)]
enum Selection {
    KeepHighest,
    KeepLowest,
    DropHighest,
    DropLowest,
}

fn select_histogram(
    histogram: &mut Vec<(i128, u64)>,
    selection: Selection,
    requested: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let mut active = 0_u64;
    for (_, count) in histogram.iter() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        active = active
            .checked_add(*count)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting active FDN selection histogram values",
            })?;
    }
    let (remove_low, remove_high) = match selection {
        Selection::KeepHighest => (
            active
                .checked_sub(requested)
                .ok_or(ProbabilityError::AnalysisInvariant {
                    description: "validated FDN keep-highest exceeds active histogram",
                })?,
            0,
        ),
        Selection::KeepLowest => (
            0,
            active
                .checked_sub(requested)
                .ok_or(ProbabilityError::AnalysisInvariant {
                    description: "validated FDN keep-lowest exceeds active histogram",
                })?,
        ),
        Selection::DropHighest => (0, requested),
        Selection::DropLowest => (requested, 0),
    };
    if remove_low > 0 {
        remove_histogram_low(histogram, remove_low, tracker)?;
    }
    if remove_high > 0 {
        remove_histogram_high(histogram, remove_high, tracker)?;
    }
    compact_histogram(histogram, tracker)
}

fn remove_histogram_low(
    histogram: &mut [(i128, u64)],
    mut remove: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    for (_, count) in histogram.iter_mut() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let removed = (*count).min(remove);
        *count -= removed;
        remove -= removed;
        if remove == 0 {
            break;
        }
    }
    if remove != 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "low-ranked FDN histogram removal exceeded active values",
        });
    }
    Ok(())
}

fn remove_histogram_high(
    histogram: &mut [(i128, u64)],
    mut remove: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    for (_, count) in histogram.iter_mut().rev() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let removed = (*count).min(remove);
        *count -= removed;
        remove -= removed;
        if remove == 0 {
            break;
        }
    }
    if remove != 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "high-ranked FDN histogram removal exceeded active values",
        });
    }
    Ok(())
}

fn binomial(
    n: u64,
    k: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    if k > n {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "FDN histogram binomial selection exceeds its population",
        });
    }
    let k = k.min(n - k);
    let mut result = BigInt::one();
    for step in 1..=k {
        tracker.checkpoint()?;
        let numerator = n
            .checked_sub(k)
            .and_then(|value| value.checked_add(step))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "forming FDN histogram binomial coefficient",
            })?;
        let product = bigint_multiply(&result, &BigInt::from(numerator), tracker)?;
        result = bigint_divide_exact_u64(&product, step, tracker)?;
    }
    Ok(result)
}

fn bigint_multiply(
    left: &BigInt,
    right: &BigInt,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    tracker.checkpoint()?;
    tracker.charge_operations(1)?;
    let bits =
        left.bits()
            .checked_add(right.bits())
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting FDN selection integer multiplication",
            })?;
    tracker.check_bits(bits)?;
    let scratch = bigint_payload_estimate(bits)?.checked_mul(3).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN selection multiplication scratch",
        },
    )?;
    tracker.preflight_working_memory(scratch)?;
    let result = left * right;
    tracker.check_bits(result.bits())?;
    Ok(result)
}

fn bigint_add(
    left: &BigInt,
    right: &BigInt,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    tracker.checkpoint()?;
    tracker.charge_operations(1)?;
    let bits = left.bits().max(right.bits()).checked_add(1).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "preflighting FDN selection integer addition",
        },
    )?;
    tracker.check_bits(bits)?;
    tracker.preflight_working_memory(bigint_payload_estimate(bits)?.checked_mul(2).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating FDN selection addition scratch",
        },
    )?)?;
    let result = left + right;
    tracker.check_bits(result.bits())?;
    Ok(result)
}

fn bigint_divide_exact_u64(
    value: &BigInt,
    divisor: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    if divisor == 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "zero divisor in FDN histogram binomial coefficient",
        });
    }
    tracker.checkpoint()?;
    tracker.charge_operations(1)?;
    tracker.preflight_working_memory(
        bigint_payload_estimate(value.bits())?
            .checked_mul(2)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating FDN histogram exact division scratch",
            })?,
    )?;
    let result = value / BigInt::from(divisor);
    tracker.check_bits(result.bits())?;
    Ok(result)
}

fn analyze_ordered_states(
    pool: &DicePool,
    categories: Vec<(i128, u64)>,
    first_selection: usize,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<FinitePmf<ExactRational>, ProbabilityError> {
    let category_memory = vector_storage_estimate::<(i128, u64)>(categories.capacity())?;
    tracker.observe_live_memory(category_memory)?;
    let mut maximum_multiplicity = 0_u64;
    for (_, multiplicity) in &categories {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        maximum_multiplicity = maximum_multiplicity.max(*multiplicity);
    }
    if maximum_multiplicity == 0 {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "ordered FDN selection has no physical multiplicities",
        });
    }
    let maximum_multiplicity_bits = u64::from(u64::BITS - maximum_multiplicity.leading_zeros());
    let initial_memory = vector_storage_estimate::<OrderedState>(1)?
        .checked_add(bigint_payload_estimate(1)?)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating initial ordered FDN selection state",
        })?;
    tracker.preflight_working_memory(initial_memory)?;
    let mut states = Vec::new();
    states
        .try_reserve_exact(1)
        .map_err(|_| ProbabilityError::AllocationFailed {
            collection: "ordered FDN selection states",
        })?;
    states.push(OrderedState {
        values: Vec::new(),
        weight: BigInt::one(),
        outcome: None,
    });
    let mut state_memory = ordered_states_storage(&states, tracker)?;
    tracker.observe_live_memory(category_memory.checked_add(state_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "estimating initial ordered FDN selection state",
        },
    )?)?;

    for _ in 0..pool.count {
        tracker.checkpoint()?;
        let pair_count = states.len().checked_mul(categories.len()).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "counting ordered FDN selection transitions",
            },
        )?;
        tracker.check_intermediate_states(pair_count)?;
        let pair_count_u64 =
            u64::try_from(pair_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
                operation: "converting ordered FDN selection transition count",
            })?;
        tracker.charge_operations(pair_count_u64)?;
        let next_length = match states.first() {
            Some(state) => state.values.len().checked_add(1),
            None => Some(1),
        }
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "growing ordered FDN selection history",
        })?;
        let next_length_bytes = vector_storage_estimate::<i128>(next_length)?;
        let mut maximum_weight_bits = 1_u64;
        for state in &states {
            tracker.checkpoint()?;
            tracker.charge_operations(1)?;
            maximum_weight_bits = maximum_weight_bits.max(state.weight.bits());
        }
        // Adding operand widths conservatively bounds a product; the one-bit
        // width of singleton multiplicities avoids charging as if every face
        // had a full-width u64 multiplicity.
        let maximum_weight_bits = maximum_weight_bits
            .checked_add(maximum_multiplicity_bits)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "preflighting ordered FDN selection history weights",
            })?;
        tracker.check_bits(maximum_weight_bits)?;
        let projected_each = next_length_bytes
            .checked_add(bigint_payload_estimate(maximum_weight_bits)?)
            .and_then(|bytes| {
                bytes.checked_add(u64::try_from(core::mem::size_of::<OrderedState>()).ok()?)
            })
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN selection candidates",
            })?;
        let projected = projected_each.checked_mul(pair_count_u64).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN selection candidate storage",
            },
        )?;
        tracker.preflight_working_memory(projected)?;
        let mut candidates = Vec::new();
        candidates.try_reserve_exact(pair_count).map_err(|_| {
            ProbabilityError::AllocationFailed {
                collection: "ordered FDN selection candidate states",
            }
        })?;
        let mut candidate_memory = vector_storage_estimate::<OrderedState>(candidates.capacity())?;
        tracker.observe_live_memory(
            category_memory
                .checked_add(state_memory)
                .and_then(|memory| memory.checked_add(candidate_memory))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "estimating ordered FDN selection candidates",
                })?,
        )?;

        for state in &states {
            for (face_value, face_multiplicity) in &categories {
                tracker.checkpoint()?;
                let copied_length = u64::try_from(state.values.len()).map_err(|_| {
                    ProbabilityError::ArithmeticOverflow {
                        operation: "counting ordered FDN history copy work",
                    }
                })?;
                tracker.charge_operations(copied_length)?;
                let mut values = Vec::new();
                values.try_reserve_exact(next_length).map_err(|_| {
                    ProbabilityError::AllocationFailed {
                        collection: "ordered FDN selection history values",
                    }
                })?;
                for value in &state.values {
                    tracker.checkpoint()?;
                    values.push(*value);
                }
                values.push(*face_value);
                let values_memory = vector_storage_estimate::<i128>(values.capacity())?;
                candidate_memory = candidate_memory.checked_add(values_memory).ok_or(
                    ProbabilityError::ArithmeticOverflow {
                        operation: "counting ordered FDN candidate values",
                    },
                )?;
                tracker.observe_live_memory(
                    category_memory
                        .checked_add(state_memory)
                        .and_then(|memory| memory.checked_add(candidate_memory))
                        .ok_or(ProbabilityError::ArithmeticOverflow {
                            operation: "estimating ordered FDN candidate values",
                        })?,
                )?;
                let factor = BigInt::from(*face_multiplicity);
                let weight = bigint_multiply(&state.weight, &factor, tracker)?;
                let weight_memory = bigint_payload_estimate(weight.bits())?;
                candidate_memory = candidate_memory.checked_add(weight_memory).ok_or(
                    ProbabilityError::ArithmeticOverflow {
                        operation: "counting ordered FDN candidate storage",
                    },
                )?;
                tracker.observe_live_memory(
                    category_memory
                        .checked_add(state_memory)
                        .and_then(|memory| memory.checked_add(candidate_memory))
                        .ok_or(ProbabilityError::ArithmeticOverflow {
                            operation: "estimating ordered FDN candidate storage",
                        })?,
                )?;
                candidates.push(OrderedState {
                    values,
                    weight,
                    outcome: None,
                });
            }
        }
        if candidates.len() != pair_count {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "ordered FDN selection transition count changed",
            });
        }
        drop(states);
        tracker.observe_live_memory(category_memory.checked_add(candidate_memory).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "releasing prior ordered FDN selection frontier",
            },
        )?)?;
        sort_ordered_states(&mut candidates, tracker)?;
        aggregate_ordered_states(&mut candidates, tracker)?;
        states = candidates;
        state_memory = ordered_states_storage(&states, tracker)?;
        tracker.observe_live_memory(category_memory.checked_add(state_memory).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating aggregated ordered FDN selection frontier",
            },
        )?)?;
    }

    let mut scratch = OrderedSelectionScratch::new(pool.count, tracker)?;
    let scratch_memory = scratch.memory()?;
    tracker.observe_live_memory(
        category_memory
            .checked_add(state_memory)
            .and_then(|memory| memory.checked_add(scratch_memory))
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN selection modifier scratch",
            })?,
    )?;
    let modifiers = &pool.modifiers[first_selection..];
    let mut failure_weight = BigInt::zero();
    for state in &mut states {
        tracker.checkpoint()?;
        let outcome = apply_ordered_modifiers(&mut state.values, modifiers, &mut scratch, tracker)?;
        if let Some(outcome) = outcome {
            state.outcome = Some(outcome);
        } else {
            failure_weight = bigint_add(&failure_weight, &state.weight, tracker)?;
        }
    }
    let denominator = bigint_power(
        pool.faces
            .face_count()
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "converting FDN physical face count for ordered denominator",
            })?,
        pool.count,
        tracker,
    )?;
    let denominator_memory = bigint_payload_estimate(denominator.bits())?;
    let failure_weight_memory = bigint_payload_estimate(failure_weight.bits())?;
    tracker.preflight_working_memory(denominator_memory)?;
    let failure_mass = ExactProbability::new_raw(failure_weight, denominator.clone());
    let failure_mass_memory = failure_weight_memory
        .checked_add(denominator_memory)
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating ordered FDN failure mass",
        })?;
    let input_memory = category_memory
        .checked_add(state_memory)
        .and_then(|memory| memory.checked_add(scratch_memory))
        .and_then(|memory| memory.checked_add(denominator_memory))
        .and_then(|memory| memory.checked_add(failure_mass_memory))
        .ok_or(ProbabilityError::ArithmeticOverflow {
            operation: "estimating ordered FDN selection PMF input",
        })?;
    tracker.observe_live_memory(input_memory)?;

    let base_memory = tracker.live_memory_floor();
    tracker.set_live_memory_floor(base_memory.checked_add(input_memory).ok_or(
        ProbabilityError::ArithmeticOverflow {
            operation: "retaining ordered FDN inputs during PMF construction",
        },
    )?)?;
    let mut rows = OrderedRows {
        states: &states,
        index: 0,
        denominator,
    };
    let pmf = FinitePmf::try_new_generated_with_tracker(
        move |tracker| rows.next_row(tracker),
        failure_mass,
        tracker,
    )?;
    drop((categories, states, scratch));
    tracker.replace_live_memory_floor(base_memory)?;
    Ok(pmf)
}

struct IntegerWeightedRows<'a> {
    outcomes: &'a [(i128, BigInt)],
    index: usize,
    denominator: BigInt,
}

impl IntegerWeightedRows<'_> {
    fn next_row(
        &mut self,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<Option<(ExactRational, ExactProbability)>, ProbabilityError> {
        let Some((outcome, weight)) = self.outcomes.get(self.index) else {
            return Ok(None);
        };
        self.index = self
            .index
            .checked_add(1)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "advancing aggregated FDN histogram outcomes",
            })?;
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let mass_memory = bigint_payload_estimate(weight.bits())?
            .checked_add(bigint_payload_estimate(self.denominator.bits())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating aggregated FDN histogram PMF row",
            })?;
        tracker.preflight_working_memory(mass_memory)?;
        Ok(Some((
            ExactRational::from_integer(*outcome),
            ExactProbability::new_raw(weight.clone(), self.denominator.clone()),
        )))
    }
}

struct OrderedState {
    values: Vec<i128>,
    weight: BigInt,
    outcome: Option<i128>,
}

fn ordered_states_storage(
    states: &Vec<OrderedState>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<u64, ProbabilityError> {
    let mut bytes = vector_storage_estimate::<OrderedState>(states.capacity())?;
    for state in states {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        bytes = bytes
            .checked_add(vector_storage_estimate::<i128>(state.values.capacity())?)
            .and_then(|memory| {
                memory.checked_add(bigint_payload_estimate(state.weight.bits()).ok()?)
            })
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN selection state storage",
            })?;
    }
    Ok(bytes)
}

fn compare_ordered_states(
    left: &OrderedState,
    right: &OrderedState,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Ordering, ProbabilityError> {
    for (left_value, right_value) in left.values.iter().zip(&right.values) {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let ordering = left_value.cmp(right_value);
        if ordering != Ordering::Equal {
            return Ok(ordering);
        }
    }
    Ok(left.values.len().cmp(&right.values.len()))
}

fn sort_ordered_states(
    values: &mut [OrderedState],
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    fn sift_down(
        values: &mut [OrderedState],
        mut root: usize,
        end: usize,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<(), ProbabilityError> {
        while root < end / 2 {
            let left = root
                .checked_mul(2)
                .and_then(|index| index.checked_add(1))
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "indexing ordered FDN selection sort",
                })?;
            let right = left
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "indexing ordered FDN selection sort",
                })?;
            let mut larger = left;
            if right < end
                && compare_ordered_states(&values[left], &values[right], tracker)? == Ordering::Less
            {
                larger = right;
            }
            if compare_ordered_states(&values[root], &values[larger], tracker)? != Ordering::Less {
                break;
            }
            values.swap(root, larger);
            root = larger;
        }
        Ok(())
    }

    for start in (0..values.len() / 2).rev() {
        sift_down(values, start, values.len(), tracker)?;
    }
    for end in (1..values.len()).rev() {
        values.swap(0, end);
        sift_down(values, 0, end, tracker)?;
    }
    Ok(())
}

fn aggregate_ordered_states(
    states: &mut Vec<OrderedState>,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    let length = states.len();
    let mut write = 0_usize;
    for read in 0..length {
        tracker.checkpoint()?;
        let duplicate = if write > 0 {
            compare_ordered_states(&states[write - 1], &states[read], tracker)? == Ordering::Equal
        } else {
            false
        };
        if duplicate {
            states[write - 1].weight =
                bigint_add(&states[write - 1].weight, &states[read].weight, tracker)?;
        } else {
            if write != read {
                states.swap(write, read);
            }
            write += 1;
        }
    }
    states.truncate(write);
    Ok(())
}

pub(super) struct OrderedSelectionScratch {
    indices: Vec<usize>,
    dropped: Vec<u8>,
}

impl OrderedSelectionScratch {
    pub(super) fn new(
        maximum_count: u64,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<Self, ProbabilityError> {
        let maximum_count =
            usize::try_from(maximum_count).map_err(|_| ProbabilityError::ArithmeticOverflow {
                operation: "converting ordered FDN selection scratch length",
            })?;
        tracker.checkpoint()?;
        tracker.check_intermediate_states(maximum_count)?;
        let initialization_work = u64::try_from(maximum_count)
            .map_err(|_| ProbabilityError::ArithmeticOverflow {
                operation: "converting ordered FDN selection scratch initialization work",
            })?
            .checked_mul(2)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "counting ordered FDN selection scratch initialization work",
            })?;
        tracker.charge_operations(initialization_work)?;
        let requested_indices = vector_storage_estimate::<usize>(maximum_count)?;
        let requested_dropped = vector_storage_estimate::<u8>(maximum_count)?;
        let requested = requested_indices.checked_add(requested_dropped).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN selection scratch",
            },
        )?;
        tracker.preflight_working_memory(requested)?;
        tracker.checkpoint()?;
        let mut indices = Vec::new();
        indices.try_reserve_exact(maximum_count).map_err(|_| {
            ProbabilityError::AllocationFailed {
                collection: "ordered FDN selection indices",
            }
        })?;
        let actual_indices = vector_storage_estimate::<usize>(indices.capacity())?;
        tracker.preflight_working_memory(actual_indices.checked_add(requested_dropped).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "reconciling ordered FDN selection scratch capacities",
            },
        )?)?;
        tracker.checkpoint()?;
        let mut dropped = Vec::new();
        dropped.try_reserve_exact(maximum_count).map_err(|_| {
            ProbabilityError::AllocationFailed {
                collection: "ordered FDN selection flags",
            }
        })?;
        let actual_dropped = vector_storage_estimate::<u8>(dropped.capacity())?;
        tracker.preflight_working_memory(actual_indices.checked_add(actual_dropped).ok_or(
            ProbabilityError::ArithmeticOverflow {
                operation: "reconciling ordered FDN selection scratch capacities",
            },
        )?)?;
        tracker.checkpoint()?;
        indices.resize(maximum_count, 0);
        dropped.resize(maximum_count, 0);
        Ok(Self { indices, dropped })
    }

    pub(super) fn memory(&self) -> Result<u64, ProbabilityError> {
        vector_storage_estimate::<usize>(self.indices.capacity())?
            .checked_add(vector_storage_estimate::<u8>(self.dropped.capacity())?)
            .ok_or(ProbabilityError::ArithmeticOverflow {
                operation: "estimating ordered FDN selection scratch storage",
            })
    }
}

fn apply_ordered_modifiers(
    values: &mut Vec<i128>,
    modifiers: &[PoolModifier],
    scratch: &mut OrderedSelectionScratch,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<Option<i128>, ProbabilityError> {
    for modifier in modifiers {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        match modifier {
            PoolModifier::FaceBound(bound) => {
                for value in values.iter_mut() {
                    tracker.checkpoint()?;
                    tracker.charge_operations(1)?;
                    *value = match bound {
                        FaceBound::Minimum(minimum) => (*value).max(*minimum),
                        FaceBound::Maximum(maximum) => (*value).min(*maximum),
                    };
                }
            }
            PoolModifier::KeepHighest(_)
            | PoolModifier::KeepLowest(_)
            | PoolModifier::DropHighest(_)
            | PoolModifier::DropLowest(_) => {
                apply_ordered_selection(values, modifier, scratch, tracker)?;
            }
            PoolModifier::CountSuccess(condition) | PoolModifier::CountFailure(condition) => {
                let mut count = 0_u64;
                for value in values.iter() {
                    tracker.checkpoint()?;
                    tracker.charge_operations(1)?;
                    if condition.comparison.matches(*value, condition.value) {
                        count =
                            count
                                .checked_add(1)
                                .ok_or(ProbabilityError::ArithmeticOverflow {
                                    operation: "counting ordered FDN selection matches",
                                })?;
                    }
                }
                return Ok(Some(i128::from(count)));
            }
            _ => {
                return Err(ProbabilityError::AnalysisInvariant {
                    description: "unsupported modifier reached ordered FDN selection",
                });
            }
        }
    }
    let mut total = 0_i128;
    for value in values.iter() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        let Some(next) = total.checked_add(*value) else {
            return Ok(None);
        };
        total = next;
    }
    Ok(Some(total))
}

pub(super) fn apply_ordered_selection(
    values: &mut Vec<i128>,
    modifier: &PoolModifier,
    scratch: &mut OrderedSelectionScratch,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    tracker.checkpoint()?;
    let (requested, selection) = match modifier {
        PoolModifier::KeepHighest(count) => (*count, Selection::KeepHighest),
        PoolModifier::KeepLowest(count) => (*count, Selection::KeepLowest),
        PoolModifier::DropHighest(count) => (*count, Selection::DropHighest),
        PoolModifier::DropLowest(count) => (*count, Selection::DropLowest),
        _ => {
            return Err(ProbabilityError::AnalysisInvariant {
                description: "non-selection modifier reached ordered FDN selection helper",
            });
        }
    };
    let active_count =
        u64::try_from(values.len()).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting ordered FDN active selection size",
        })?;
    let requested =
        usize::try_from(requested).map_err(|_| ProbabilityError::ArithmeticOverflow {
            operation: "converting ordered FDN selection request",
        })?;
    if requested > values.len()
        || values.len() > scratch.indices.len()
        || values.len() > scratch.dropped.len()
    {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "validated ordered FDN selection exceeds scratch or active size",
        });
    }
    let select_count = requested;
    let drop_count = match selection {
        Selection::KeepHighest | Selection::KeepLowest => values.len() - requested,
        Selection::DropHighest | Selection::DropLowest => requested,
    };
    let keep_count =
        values
            .len()
            .checked_sub(drop_count)
            .ok_or(ProbabilityError::AnalysisInvariant {
                description: "ordered FDN selection survivor count underflowed",
            })?;
    tracker.charge_operations(active_count)?;
    tracker.checkpoint()?;
    for (index, position) in scratch.indices.iter_mut().take(values.len()).enumerate() {
        tracker.checkpoint()?;
        *position = index;
        scratch.dropped[index] = 0;
    }
    let highest_first = matches!(selection, Selection::KeepHighest | Selection::DropHighest);
    if select_count != 0 && select_count != values.len() {
        fallible_sort_by(
            &mut scratch.indices[..values.len()],
            |left, right| {
                let order = if highest_first {
                    values[*right].cmp(&values[*left])
                } else {
                    values[*left].cmp(&values[*right])
                };
                order.then_with(|| left.cmp(right))
            },
            tracker,
        )?;
    }
    let drop_from_ranked = matches!(selection, Selection::DropHighest | Selection::DropLowest);
    for (rank, position) in scratch
        .indices
        .iter()
        .copied()
        .take(values.len())
        .enumerate()
    {
        tracker.checkpoint()?;
        let selected = rank < select_count;
        let is_dropped = if drop_from_ranked {
            selected
        } else {
            !selected
        };
        scratch.dropped[position] = u8::from(is_dropped);
    }
    tracker.checkpoint()?;
    let mut write = 0_usize;
    for read in 0..values.len() {
        tracker.checkpoint()?;
        tracker.charge_operations(1)?;
        if scratch.dropped[read] == 0 {
            values[write] = values[read];
            write += 1;
        }
    }
    values.truncate(keep_count);
    if write != keep_count {
        return Err(ProbabilityError::AnalysisInvariant {
            description: "ordered FDN selection retained an unexpected number of values",
        });
    }
    Ok(())
}

struct OrderedRows<'a> {
    states: &'a [OrderedState],
    index: usize,
    denominator: BigInt,
}

impl OrderedRows<'_> {
    fn next_row(
        &mut self,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<Option<(ExactRational, ExactProbability)>, ProbabilityError> {
        while let Some(state) = self.states.get(self.index) {
            self.index = self
                .index
                .checked_add(1)
                .ok_or(ProbabilityError::ArithmeticOverflow {
                    operation: "advancing ordered FDN selection PMF rows",
                })?;
            tracker.checkpoint()?;
            let Some(outcome) = state.outcome else {
                continue;
            };
            tracker.charge_operations(1)?;
            tracker.preflight_working_memory(
                bigint_payload_estimate(state.weight.bits())?
                    .checked_add(bigint_payload_estimate(self.denominator.bits())?)
                    .ok_or(ProbabilityError::ArithmeticOverflow {
                        operation: "estimating ordered FDN selection PMF row",
                    })?,
            )?;
            return Ok(Some((
                ExactRational::from_integer(outcome),
                ExactProbability::new_raw(state.weight.clone(), self.denominator.clone()),
            )));
        }
        Ok(None)
    }
}

fn bigint_power(
    base: u64,
    mut exponent: u64,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<BigInt, ProbabilityError> {
    let mut result = BigInt::one();
    let mut factor = BigInt::from(base);
    while exponent > 0 {
        tracker.checkpoint()?;
        if exponent & 1 == 1 {
            result = bigint_multiply(&result, &factor, tracker)?;
        }
        exponent >>= 1;
        if exponent > 0 {
            factor = bigint_multiply(&factor, &factor, tracker)?;
        }
    }
    Ok(result)
}
