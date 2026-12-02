//! Stable typed snapshot and validation primitives for the built-in ChaCha8 RNG.

use core::fmt;

use super::ChaCha8Rng;
use crate::rng::Seed256;
use crate::version::{DICE_SAMPLING_VERSION, RNG_CONTRACT_VERSION, SNAPSHOT_SCHEMA_VERSION};

/// Portable engine-owned state for a built-in ChaCha8 provider.
///
/// Serde support is optional and format-independent; stream and word position
/// are represented as canonical unsigned decimal strings so JSON readers do
/// not round wide values. Call [`Self::validate`] or [`ChaCha8Rng::restore`]
/// before trusting externally supplied values.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct RngSnapshot {
    /// Snapshot schema version used to interpret these fields.
    pub schema_version: u16,
    /// Built-in raw RNG algorithm/output contract version.
    pub rng_version: u16,
    /// Sampling contract version associated with a replay using this state.
    pub sampling_version: u16,
    /// Raw ChaCha8 key seed.
    pub seed: Seed256,
    /// Numeric ChaCha stream identifier, distinct from named seed derivation.
    #[cfg_attr(feature = "serde", serde(with = "crate::serialization::decimal_u64"))]
    pub stream: u64,
    /// Position in 32-bit words within this stream; valid values are below `2^68`.
    #[cfg_attr(feature = "serde", serde(with = "crate::serialization::decimal_u128"))]
    pub word_position: u128,
}

impl RngSnapshot {
    pub(super) fn capture(rng: &ChaCha8Rng) -> Self {
        Self {
            schema_version: SNAPSHOT_SCHEMA_VERSION,
            rng_version: RNG_CONTRACT_VERSION,
            sampling_version: DICE_SAMPLING_VERSION,
            seed: rng.seed(),
            stream: rng.stream_id(),
            word_position: rng.word_position(),
        }
    }

    /// Validate supported contract versions and the ChaCha8 position boundary.
    pub fn validate(&self) -> Result<(), SnapshotError> {
        if self.schema_version != SNAPSHOT_SCHEMA_VERSION {
            return Err(SnapshotError::UnsupportedSchemaVersion {
                found: self.schema_version,
                supported: SNAPSHOT_SCHEMA_VERSION,
            });
        }
        if self.rng_version != RNG_CONTRACT_VERSION {
            return Err(SnapshotError::UnsupportedRngVersion {
                found: self.rng_version,
                supported: RNG_CONTRACT_VERSION,
            });
        }
        if self.sampling_version != DICE_SAMPLING_VERSION {
            return Err(SnapshotError::UnsupportedSamplingVersion {
                found: self.sampling_version,
                supported: DICE_SAMPLING_VERSION,
            });
        }
        if self.word_position >= WORD_POSITION_PERIOD {
            return Err(SnapshotError::InvalidWordPosition {
                found: self.word_position,
                exclusive_limit: WORD_POSITION_PERIOD,
            });
        }
        Ok(())
    }
}

/// A snapshot validation error with a machine-readable reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotError {
    /// The snapshot schema is not implemented by this engine version.
    UnsupportedSchemaVersion {
        /// Version provided by the snapshot.
        found: u16,
        /// Version supported by this implementation.
        supported: u16,
    },
    /// The raw RNG output contract is not implemented by this engine version.
    UnsupportedRngVersion {
        /// Version provided by the snapshot.
        found: u16,
        /// Version supported by this implementation.
        supported: u16,
    },
    /// The sampling contract associated with the replay is unsupported.
    UnsupportedSamplingVersion {
        /// Version provided by the snapshot.
        found: u16,
        /// Version supported by this implementation.
        supported: u16,
    },
    /// The position is outside the ChaCha stream's 68-bit word-position domain.
    InvalidWordPosition {
        /// Position provided by the snapshot.
        found: u128,
        /// Exclusive upper boundary for a valid position.
        exclusive_limit: u128,
    },
}

const WORD_POSITION_PERIOD: u128 = 1_u128 << 68;

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedSchemaVersion { found, supported } => {
                write!(
                    f,
                    "unsupported RNG snapshot schema {found}; supported schema is {supported}"
                )
            }
            Self::UnsupportedRngVersion { found, supported } => {
                write!(
                    f,
                    "unsupported RNG contract {found}; supported contract is {supported}"
                )
            }
            Self::UnsupportedSamplingVersion { found, supported } => write!(
                f,
                "unsupported sampling contract {found}; supported contract is {supported}"
            ),
            Self::InvalidWordPosition {
                found,
                exclusive_limit,
            } => write!(
                f,
                "invalid ChaCha word position {found}; valid positions are below {exclusive_limit}"
            ),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for SnapshotError {}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for RngSnapshot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct SnapshotWire {
            schema_version: u16,
            rng_version: u16,
            sampling_version: u16,
            seed: Seed256,
            #[serde(with = "crate::serialization::decimal_u64")]
            stream: u64,
            #[serde(with = "crate::serialization::decimal_u128")]
            word_position: u128,
        }

        let wire = <SnapshotWire as serde::Deserialize>::deserialize(deserializer)?;
        let snapshot = Self {
            schema_version: wire.schema_version,
            rng_version: wire.rng_version,
            sampling_version: wire.sampling_version,
            seed: wire.seed,
            stream: wire.stream,
            word_position: wire.word_position,
        };
        snapshot.validate().map_err(serde::de::Error::custom)?;
        Ok(snapshot)
    }
}
