//! Exact-ratio and collection random utilities built on version-1 sampling.

use alloc::vec::Vec;

use crate::budget::Budget;
use crate::dice::{WeightedFaces, WeightedRoll};
use crate::error::{Error, InputError};
use crate::limits::Limits;
use crate::rng::RawU64Rng;
use crate::sampling::{sample_below, sample_below_in_draw};

/// Sample uniformly from an inclusive signed integer interval with default limits.
pub fn range_inclusive<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    start: i64,
    end: i64,
) -> Result<i64, Error> {
    range_inclusive_with_limits(rng, start, end, Limits::default())
}

/// Sample uniformly from an inclusive signed integer interval with explicit limits.
pub fn range_inclusive_with_limits<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    start: i64,
    end: i64,
    limits: Limits,
) -> Result<i64, Error> {
    let mut budget = Budget::new(limits);
    range_inclusive_with_budget(rng, start, end, &mut budget)
}

/// Inclusive signed-range sampling under a caller-owned budget.
pub fn range_inclusive_with_budget<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    start: i64,
    end: i64,
    budget: &mut Budget,
) -> Result<i64, Error> {
    let width = inclusive_width(start, end)?;
    let offset = sample_below(rng, width, budget)?;
    let offset = i128::try_from(offset)
        .map_err(|_| Error::arithmetic_overflow("converting range offset to i128"))?;
    let value = i128::from(start)
        .checked_add(offset)
        .ok_or(Error::arithmetic_overflow("adding inclusive range offset"))?;
    i64::try_from(value).map_err(|_| Error::arithmetic_overflow("converting sampled range value"))
}

/// Sample uniformly from an inclusive unsigned integer interval with default limits.
pub fn range_u64_inclusive<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    start: u64,
    end: u64,
) -> Result<u64, Error> {
    range_u64_inclusive_with_limits(rng, start, end, Limits::default())
}

/// Sample uniformly from an inclusive unsigned integer interval with explicit limits.
pub fn range_u64_inclusive_with_limits<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    start: u64,
    end: u64,
    limits: Limits,
) -> Result<u64, Error> {
    let mut budget = Budget::new(limits);
    range_u64_inclusive_with_budget(rng, start, end, &mut budget)
}

/// Inclusive unsigned-range sampling under a caller-owned budget.
pub fn range_u64_inclusive_with_budget<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    start: u64,
    end: u64,
    budget: &mut Budget,
) -> Result<u64, Error> {
    if start > end {
        return Err(Error::InvalidInput {
            field: "range",
            reason: InputError::RangeStartExceedsEnd,
        });
    }
    let width = u128::from(end)
        .checked_sub(u128::from(start))
        .and_then(|distance| distance.checked_add(1))
        .ok_or(Error::arithmetic_overflow(
            "calculating inclusive u64 range width",
        ))?;
    let offset = sample_below(rng, width, budget)?;
    let value = u128::from(start)
        .checked_add(offset)
        .ok_or(Error::arithmetic_overflow(
            "adding inclusive u64 range offset",
        ))?;
    u64::try_from(value)
        .map_err(|_| Error::arithmetic_overflow("converting sampled u64 range value"))
}

/// Return whether an exact rational chance succeeds, using default limits.
pub fn chance<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    numerator: u64,
    denominator: u64,
) -> Result<bool, Error> {
    chance_with_limits(rng, numerator, denominator, Limits::default())
}

/// Return whether an exact rational chance succeeds, using explicit limits.
pub fn chance_with_limits<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    numerator: u64,
    denominator: u64,
    limits: Limits,
) -> Result<bool, Error> {
    let mut budget = Budget::new(limits);
    chance_with_budget(rng, numerator, denominator, &mut budget)
}

/// Exact ratio sampling under a caller-owned budget.
///
/// The ratio must satisfy `denominator > 0` and `numerator <= denominator`.
/// The endpoint ratios are deterministic (no raw RNG word) but each is still
/// one logical chance draw.
pub fn chance_with_budget<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    numerator: u64,
    denominator: u64,
    budget: &mut Budget,
) -> Result<bool, Error> {
    if denominator == 0 {
        return Err(Error::InvalidInput {
            field: "denominator",
            reason: InputError::MustBePositive,
        });
    }
    if numerator > denominator {
        return Err(Error::InvalidInput {
            field: "numerator",
            reason: InputError::MustNotExceed("denominator"),
        });
    }
    if numerator == 0 || numerator == denominator {
        budget.preflight_draws(1)?;
        budget.begin_draw()?;
        return Ok(numerator != 0);
    }

    budget.preflight_raw_calls(1)?;
    budget.preflight_work(1)?;
    budget.preflight_draws(1)?;
    budget.begin_draw()?;
    let ticket = sample_below_in_draw(rng, u128::from(denominator), budget)?;
    Ok(ticket < u128::from(numerator))
}

/// Choose a zero-based position uniformly from a nonempty slice.
pub fn choose_index<R: RawU64Rng + ?Sized, T>(rng: &mut R, values: &[T]) -> Result<usize, Error> {
    choose_index_with_limits(rng, values, Limits::default())
}

/// Choose a zero-based position uniformly from a nonempty slice, with limits.
pub fn choose_index_with_limits<R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    values: &[T],
    limits: Limits,
) -> Result<usize, Error> {
    let mut budget = Budget::new(limits);
    choose_index_with_budget(rng, values, &mut budget)
}

/// Choose a zero-based position uniformly under a caller-owned budget.
pub fn choose_index_with_budget<R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    values: &[T],
    budget: &mut Budget,
) -> Result<usize, Error> {
    budget.limits().validate_face_list_len(values.len())?;
    let count = u64::try_from(values.len())
        .map_err(|_| Error::arithmetic_overflow("converting choice count to u64"))?;
    let selected = sample_below(rng, u128::from(count), budget)?;
    usize::try_from(selected)
        .map_err(|_| Error::arithmetic_overflow("converting selected position to usize"))
}

/// Choose and borrow a value uniformly from a nonempty slice.
pub fn choose<'a, R: RawU64Rng + ?Sized, T>(rng: &mut R, values: &'a [T]) -> Result<&'a T, Error> {
    choose_with_limits(rng, values, Limits::default())
}

/// Choose and borrow a value uniformly from a nonempty slice, with limits.
pub fn choose_with_limits<'a, R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    values: &'a [T],
    limits: Limits,
) -> Result<&'a T, Error> {
    let mut budget = Budget::new(limits);
    choose_with_budget(rng, values, &mut budget)
}

/// Choose and borrow a value from a nonempty slice under a caller-owned budget.
pub fn choose_with_budget<'a, R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    values: &'a [T],
    budget: &mut Budget,
) -> Result<&'a T, Error> {
    let index = choose_index_with_budget(rng, values, budget)?;
    values
        .get(index)
        .ok_or(Error::arithmetic_overflow("accessing selected choice"))
}

/// Choose a weighted face position, preserving caller order for deterministic mapping.
pub fn weighted_choose_index<R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    faces: &WeightedFaces<T>,
) -> Result<usize, Error> {
    weighted_choose_index_with_limits(rng, faces, Limits::default())
}

/// Choose a weighted face position with explicit policy limits.
pub fn weighted_choose_index_with_limits<R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    faces: &WeightedFaces<T>,
    limits: Limits,
) -> Result<usize, Error> {
    let mut budget = Budget::new(limits);
    weighted_choose_index_with_budget(rng, faces, &mut budget)
}

/// Choose a weighted face position under a caller-owned budget.
pub fn weighted_choose_index_with_budget<R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    faces: &WeightedFaces<T>,
    budget: &mut Budget,
) -> Result<usize, Error> {
    validate_weighted_faces(faces, budget)?;
    let scan_work = scan_work(faces)?;
    let minimum_work =
        scan_work
            .checked_add(u64::from(faces.len() > 1))
            .ok_or(Error::arithmetic_overflow(
                "calculating weighted-choice work",
            ))?;
    if faces.len() > 1 {
        budget.preflight_raw_calls(1)?;
    }
    budget.preflight_draws(1)?;
    budget.preflight_work(minimum_work)?;
    budget.begin_draw()?;
    weighted_index_in_draw(rng, faces, budget)
}

/// Choose and borrow the payload of a weighted face.
pub fn weighted_choose<'a, R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    faces: &'a WeightedFaces<T>,
) -> Result<&'a T, Error> {
    weighted_choose_with_limits(rng, faces, Limits::default())
}

/// Choose and borrow a weighted payload with explicit limits.
pub fn weighted_choose_with_limits<'a, R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    faces: &'a WeightedFaces<T>,
    limits: Limits,
) -> Result<&'a T, Error> {
    let mut budget = Budget::new(limits);
    weighted_choose_with_budget(rng, faces, &mut budget)
}

/// Choose and borrow a weighted payload under a caller-owned budget.
pub fn weighted_choose_with_budget<'a, R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    faces: &'a WeightedFaces<T>,
    budget: &mut Budget,
) -> Result<&'a T, Error> {
    let position = weighted_choose_index_with_budget(rng, faces, budget)?;
    faces.face(position).ok_or(Error::arithmetic_overflow(
        "accessing selected weighted face",
    ))
}

/// Roll weighted symbolic or numeric faces, retaining stable face positions.
pub fn roll_weighted<R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    count: u64,
    faces: &WeightedFaces<T>,
) -> Result<WeightedRoll, Error> {
    roll_weighted_with_limits(rng, count, faces, Limits::default())
}

/// Roll weighted faces using explicit policy limits.
pub fn roll_weighted_with_limits<R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    count: u64,
    faces: &WeightedFaces<T>,
    limits: Limits,
) -> Result<WeightedRoll, Error> {
    let mut budget = Budget::new(limits);
    roll_weighted_with_budget(rng, count, faces, &mut budget)
}

/// Roll weighted faces under a caller-owned per-operation budget.
pub fn roll_weighted_with_budget<R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    count: u64,
    faces: &WeightedFaces<T>,
    budget: &mut Budget,
) -> Result<WeightedRoll, Error> {
    validate_weighted_faces(faces, budget)?;
    if count == 0 {
        return Err(Error::InvalidInput {
            field: "count",
            reason: InputError::MustBePositive,
        });
    }
    let count_usize = usize::try_from(count)
        .map_err(|_| Error::arithmetic_overflow("converting weighted roll count to usize"))?;
    budget.preflight_draws(count)?;
    let per_die_work = scan_work(faces)?
        .checked_add(u64::from(faces.len() > 1))
        .ok_or(Error::arithmetic_overflow("calculating weighted-roll work"))?;
    let total_work = count
        .checked_mul(per_die_work)
        .ok_or(Error::arithmetic_overflow("calculating weighted-roll work"))?;
    if faces.len() > 1 {
        budget.preflight_raw_calls(count)?;
    }
    budget.preflight_work(total_work)?;

    let mut face_indices = Vec::new();
    face_indices
        .try_reserve_exact(count_usize)
        .map_err(|_| Error::AllocationFailed {
            collection: "weighted roll trace",
        })?;

    for _ in 0..count {
        budget.begin_draw()?;
        face_indices.push(weighted_index_in_draw(rng, faces, budget)?);
    }
    Ok(WeightedRoll { face_indices })
}

/// In-place deterministic Fisher–Yates shuffle.
///
/// Decisions are made from the last position toward the first, choosing an
/// index uniformly from `0..=upper` at each step. If a runtime budget or RNG
/// failure occurs, earlier swaps remain applied and the current swap has not
/// yet occurred. A failed operation does not roll back RNG state or the slice.
pub fn shuffle<R: RawU64Rng + ?Sized, T>(rng: &mut R, values: &mut [T]) -> Result<(), Error> {
    shuffle_with_limits(rng, values, Limits::default())
}

/// Fisher–Yates shuffle using explicit policy limits.
pub fn shuffle_with_limits<R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    values: &mut [T],
    limits: Limits,
) -> Result<(), Error> {
    let mut budget = Budget::new(limits);
    shuffle_with_budget(rng, values, &mut budget)
}

/// Fisher–Yates shuffle under a caller-owned budget.
pub fn shuffle_with_budget<R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    values: &mut [T],
    budget: &mut Budget,
) -> Result<(), Error> {
    if values.len() < 2 {
        return Ok(());
    }
    let len = u64::try_from(values.len())
        .map_err(|_| Error::arithmetic_overflow("converting shuffle length to u64"))?;
    let decisions = len
        .checked_sub(1)
        .ok_or(Error::arithmetic_overflow("calculating shuffle decisions"))?;
    budget.preflight_draws(decisions)?;
    budget.preflight_work(decisions)?;
    budget.preflight_raw_calls(decisions)?;

    for upper in (1..values.len()).rev() {
        let upper_inclusive = u128::try_from(upper)
            .map_err(|_| Error::arithmetic_overflow("converting shuffle position to u128"))?;
        let bound = upper_inclusive
            .checked_add(1)
            .ok_or(Error::arithmetic_overflow("calculating shuffle bound"))?;
        let selected = sample_below(rng, bound, budget)?;
        let selected = usize::try_from(selected)
            .map_err(|_| Error::arithmetic_overflow("converting shuffle position to usize"))?;
        values.swap(upper, selected);
    }
    Ok(())
}

fn inclusive_width(start: i64, end: i64) -> Result<u128, Error> {
    if start > end {
        return Err(Error::InvalidInput {
            field: "range",
            reason: InputError::RangeStartExceedsEnd,
        });
    }
    let width = i128::from(end)
        .checked_sub(i128::from(start))
        .and_then(|distance| distance.checked_add(1))
        .ok_or(Error::arithmetic_overflow(
            "calculating inclusive range width",
        ))?;
    u128::try_from(width)
        .map_err(|_| Error::arithmetic_overflow("converting inclusive range width"))
}

fn validate_weighted_faces<T>(faces: &WeightedFaces<T>, budget: &Budget) -> Result<u64, Error> {
    budget.limits().validate_face_list_len(faces.len())?;
    if faces.is_empty() || faces.total_weight() == 0 {
        return Err(Error::InvalidInput {
            field: "faces",
            reason: InputError::MustNotBeEmpty,
        });
    }
    u64::try_from(faces.len())
        .map_err(|_| Error::arithmetic_overflow("converting weighted face count to u64"))
}

fn scan_work<T>(faces: &WeightedFaces<T>) -> Result<u64, Error> {
    if faces.len() <= 1 {
        return Ok(0);
    }
    u64::try_from(faces.len())
        .map_err(|_| Error::arithmetic_overflow("converting weighted face count to u64"))
}

fn weighted_index_in_draw<R: RawU64Rng + ?Sized, T>(
    rng: &mut R,
    faces: &WeightedFaces<T>,
    budget: &mut Budget,
) -> Result<usize, Error> {
    if faces.len() == 1 {
        return Ok(0);
    }
    let work = scan_work(faces)?;
    let ticket = sample_below_in_draw(rng, u128::from(faces.total_weight()), budget)?;
    budget.charge_work(work)?;
    let mut cumulative = 0_u64;
    for (position, face) in faces.entries().enumerate() {
        cumulative = cumulative
            .checked_add(face.weight())
            .ok_or(Error::arithmetic_overflow("summing weighted face range"))?;
        if ticket < u128::from(cumulative) {
            return Ok(position);
        }
    }
    Err(Error::arithmetic_overflow(
        "mapping weighted sampling ticket",
    ))
}
