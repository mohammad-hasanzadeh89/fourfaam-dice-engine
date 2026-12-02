//! Versioned, unbiased reduction of raw `u64` words to bounded integers.
//!
//! [`sample_below`] is the version-1 primitive used by all dice and random
//! helpers. Its `upper_exclusive` bound is in `1..=2^64`, represented as `u128`
//! so it can also express the complete raw-word domain needed by full-width
//! signed integer ranges.

use crate::budget::Budget;
use crate::error::{Error, InputError};
use crate::rng::RawU64Rng;

const WORD_SPACE: u128 = 1_u128 << u64::BITS;

/// Sample uniformly from `0..upper_exclusive` using the version-1 mapping.
///
/// Version 1 multiplies each raw word by the bound in `u128`, splits the
/// product into its high and low 64-bit words, and rejects when the low word is
/// below `2^64 mod upper_exclusive`. The high word is returned otherwise. This
/// is multiply-high range reduction with rejection; it does not use biased
/// modulo reduction. A rejected candidate consumes one raw word and work unit,
/// but does not begin another logical draw. All raw reads pass through
/// [`Budget::next_raw_u64`].
///
/// A valid bound of one is deterministic: it begins one logical draw and
/// consumes no raw word or work unit. Invalid bounds do not change the budget
/// or provider state. The accepted bound range `1..=2^64` is necessary for
/// full-width inclusive integer intervals.
pub fn sample_below<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    upper_exclusive: u128,
    budget: &mut Budget,
) -> Result<u128, Error> {
    validate_bound(upper_exclusive)?;
    if upper_exclusive > 1 {
        budget.preflight_raw_calls(1)?;
        budget.preflight_work(1)?;
    }
    budget.preflight_draws(1)?;
    budget.begin_draw()?;
    sample_below_in_draw(rng, upper_exclusive, budget)
}

/// Version-1 range reduction after the caller has begun exactly one logical
/// draw. Compound operations use this helper so their raw words remain counted
/// under the same budget without double-counting logical draws.
pub(crate) fn sample_below_in_draw<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    upper_exclusive: u128,
    budget: &mut Budget,
) -> Result<u128, Error> {
    validate_bound(upper_exclusive)?;
    if upper_exclusive == 1 {
        return Ok(0);
    }

    let threshold = WORD_SPACE % upper_exclusive;
    loop {
        budget.charge_work(1)?;
        let word = budget.next_raw_u64(rng)?;
        let product = u128::from(word)
            .checked_mul(upper_exclusive)
            .ok_or(Error::arithmetic_overflow("multiplying sampling candidate"))?;
        let high = product / WORD_SPACE;
        let low = product % WORD_SPACE;
        if low >= threshold {
            return Ok(high);
        }
    }
}

fn validate_bound(upper_exclusive: u128) -> Result<(), Error> {
    if upper_exclusive == 0 {
        return Err(Error::InvalidInput {
            field: "upper_exclusive",
            reason: InputError::MustBePositive,
        });
    }
    if upper_exclusive > WORD_SPACE {
        return Err(Error::InvalidInput {
            field: "upper_exclusive",
            reason: InputError::MustNotExceed("2^64"),
        });
    }
    Ok(())
}
