//! Independently configurable policy bounds for dice work and inputs.

use crate::error::{Error, InputError, ResourceLimit};

/// Resource limits for a single operation/evaluation.
///
/// `None` disables that policy limit for trusted workloads. Checked arithmetic,
/// representability, and memory safety remain mandatory. A die's side count is
/// `u64`, so the default accepts the full positive `u64` range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Limits {
    /// Maximum charged deterministic work units.
    #[cfg_attr(
        feature = "serde",
        serde(deserialize_with = "crate::serialization::deserialize_required_option")
    )]
    pub max_work_units: Option<u64>,
    /// Maximum logical sample/die draws.
    #[cfg_attr(
        feature = "serde",
        serde(deserialize_with = "crate::serialization::deserialize_required_option")
    )]
    pub max_logical_draws: Option<u64>,
    /// Maximum raw RNG provider calls, including rejected sample candidates.
    #[cfg_attr(
        feature = "serde",
        serde(deserialize_with = "crate::serialization::deserialize_required_option")
    )]
    pub max_raw_rng_calls: Option<u64>,
    /// Maximum sides of a single die; zero sides are always invalid.
    #[cfg_attr(
        feature = "serde",
        serde(deserialize_with = "crate::serialization::deserialize_required_option")
    )]
    pub max_die_sides: Option<u64>,
    /// Maximum length of a caller-supplied face list.
    #[cfg_attr(
        feature = "serde",
        serde(deserialize_with = "crate::serialization::deserialize_required_option")
    )]
    pub max_face_list_len: Option<u64>,
}

impl Limits {
    /// Construct limits that disable policy caps while retaining checked counters.
    #[must_use]
    pub const fn unlimited() -> Self {
        Self {
            max_work_units: None,
            max_logical_draws: None,
            max_raw_rng_calls: None,
            max_die_sides: None,
            max_face_list_len: None,
        }
    }

    /// Validate a die's positive side count without narrowing it to a signed type.
    pub fn validate_sides(&self, sides: u64) -> Result<(), Error> {
        if sides == 0 {
            return Err(Error::InvalidInput {
                field: "sides",
                reason: InputError::MustBePositive,
            });
        }
        check_limit(ResourceLimit::DieSides, self.max_die_sides, sides)
    }

    /// Validate a face-list length before allocating or iterating over it.
    pub fn validate_face_list_len(&self, len: usize) -> Result<(), Error> {
        if len == 0 {
            return Err(Error::InvalidInput {
                field: "faces",
                reason: InputError::MustNotBeEmpty,
            });
        }
        let len = u64::try_from(len)
            .map_err(|_| Error::arithmetic_overflow("converting face-list length to u64"))?;
        check_limit(ResourceLimit::FaceListLength, self.max_face_list_len, len)
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_work_units: Some(1_000_000),
            max_logical_draws: Some(10_000),
            max_raw_rng_calls: Some(100_000),
            max_die_sides: Some(u64::MAX),
            max_face_list_len: Some(100_000),
        }
    }
}

pub(crate) fn check_limit(
    resource: ResourceLimit,
    limit: Option<u64>,
    attempted: u64,
) -> Result<(), Error> {
    if let Some(limit) = limit
        && attempted > limit
    {
        return Err(Error::LimitExceeded {
            resource,
            limit,
            attempted,
        });
    }
    Ok(())
}
