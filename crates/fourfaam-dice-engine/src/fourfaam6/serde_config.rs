//! Validated Serde support for 4Faam6 tables and standard options.
//!
//! This module intentionally does not encode detailed results, profile state,
//! traces, or persistence snapshots.

use alloc::vec::Vec;
use core::fmt;

use serde::de::{self, Deserializer};
use serde::ser::{SerializeStruct, Serializer};

use super::adapter::{
    CombinedShiftLimit, FourFaam6Faces, FourFaam6Options, OptionsError, SourceListRole, TierIndex,
};
use super::outcomes::{OutcomePercentages, OutcomeTable};
use super::standard::MAX_SOURCE_VALUES_PER_LIST;

/// Errors while capturing borrowed standard options into owned configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FourFaam6ConfigurationError {
    /// A borrowed input list exceeds the standard profile's per-list bound.
    Options(OptionsError),
    /// An owned source list could not reserve its bounded copy.
    AllocationFailed {
        /// The list whose owned copy could not be allocated.
        role: SourceListRole,
    },
}

impl fmt::Display for FourFaam6ConfigurationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Options(error) => error.fmt(formatter),
            Self::AllocationFailed { role } => {
                write!(
                    formatter,
                    "unable to allocate owned {role:?} configuration list"
                )
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for FourFaam6ConfigurationError {}

/// Owned, validated standard 4Faam6 options suitable for portable
/// serialization and deserialization.
///
/// Each source list preserves caller order and is limited to
/// [`MAX_SOURCE_VALUES_PER_LIST`] entries. Wide signed `i64` values use
/// canonical decimal strings in Serde formats. Use [`Self::as_options`] to
/// borrow this owned configuration for the ordinary adapter.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FourFaam6Configuration {
    #[serde(with = "decimal_i64")]
    target_difficulty: i64,
    #[serde(with = "decimal_i64_list")]
    modifiers: Vec<i64>,
    #[serde(with = "decimal_i64_list")]
    advantage_sources: Vec<i64>,
    #[serde(with = "decimal_i64_list")]
    independent_shifts: Vec<i64>,
    natural_criticals_enabled: bool,
    #[serde(deserialize_with = "deserialize_required_option")]
    combined_shift_limit: Option<CombinedShiftLimit>,
}

impl FourFaam6Configuration {
    /// Copy validated borrowed options into bounded owned storage.
    ///
    /// Every list length is checked before any list allocation occurs.
    pub fn try_capture(options: FourFaam6Options<'_>) -> Result<Self, FourFaam6ConfigurationError> {
        let maximum = usize::try_from(MAX_SOURCE_VALUES_PER_LIST).map_err(|_| {
            FourFaam6ConfigurationError::Options(OptionsError::LimitNotRepresentable)
        })?;
        check_length(SourceListRole::Modifiers, options.modifiers(), maximum)?;
        check_length(
            SourceListRole::AdvantageSources,
            options.advantage_sources(),
            maximum,
        )?;
        check_length(
            SourceListRole::IndependentShifts,
            options.independent_shifts(),
            maximum,
        )?;

        Ok(Self {
            target_difficulty: options.target_difficulty(),
            modifiers: copy_list(SourceListRole::Modifiers, options.modifiers())?,
            advantage_sources: copy_list(
                SourceListRole::AdvantageSources,
                options.advantage_sources(),
            )?,
            independent_shifts: copy_list(
                SourceListRole::IndependentShifts,
                options.independent_shifts(),
            )?,
            natural_criticals_enabled: options.natural_criticals_enabled(),
            combined_shift_limit: options.combined_shift_limit(),
        })
    }

    /// Create borrowed adapter options over this owned configuration.
    #[must_use]
    pub fn as_options(&self) -> FourFaam6Options<'_> {
        FourFaam6Options::new(self.target_difficulty)
            .with_modifiers(&self.modifiers)
            .with_advantage_sources(&self.advantage_sources)
            .with_independent_shifts(&self.independent_shifts)
            .with_natural_criticals_enabled(self.natural_criticals_enabled)
            .with_combined_shift_limit(self.combined_shift_limit)
    }

    /// Target difficulty, retaining its exact signed `i64` range.
    #[must_use]
    pub const fn target_difficulty(&self) -> i64 {
        self.target_difficulty
    }

    /// Ordered ordinary modifier values.
    #[must_use]
    pub fn modifiers(&self) -> &[i64] {
        &self.modifiers
    }

    /// Ordered eligible advantage/disadvantage source values.
    #[must_use]
    pub fn advantage_sources(&self) -> &[i64] {
        &self.advantage_sources
    }

    /// Ordered independent tier-shift source values.
    #[must_use]
    pub fn independent_shifts(&self) -> &[i64] {
        &self.independent_shifts
    }

    /// Whether natural criticals are enabled.
    #[must_use]
    pub const fn natural_criticals_enabled(&self) -> bool {
        self.natural_criticals_enabled
    }

    /// Optional validated combined shift limit.
    #[must_use]
    pub const fn combined_shift_limit(&self) -> Option<CombinedShiftLimit> {
        self.combined_shift_limit
    }
}

fn deserialize_required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(deserializer)
}

fn check_length(
    role: SourceListRole,
    values: &[i64],
    maximum: usize,
) -> Result<(), FourFaam6ConfigurationError> {
    if values.len() > maximum {
        return Err(FourFaam6ConfigurationError::Options(
            OptionsError::TooManySourceValues {
                role,
                maximum,
                actual: values.len(),
            },
        ));
    }
    Ok(())
}

fn copy_list(
    role: SourceListRole,
    values: &[i64],
) -> Result<Vec<i64>, FourFaam6ConfigurationError> {
    let mut owned = Vec::new();
    owned
        .try_reserve_exact(values.len())
        .map_err(|_| FourFaam6ConfigurationError::AllocationFailed { role })?;
    owned.extend_from_slice(values);
    Ok(owned)
}

/// Serialize a `TierIndex` as its zero-based numeric index.
impl serde::Serialize for TierIndex {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_u8(self.as_u8())
    }
}

impl<'de> serde::Deserialize<'de> for TierIndex {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let index = <u8 as serde::Deserialize>::deserialize(deserializer)?;
        TierIndex::new(index).ok_or_else(|| de::Error::custom("tier index must be in 0..=7"))
    }
}

impl serde::Serialize for CombinedShiftLimit {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self.symmetric_maximum() {
            Some(maximum) => <ShiftLimitWire as serde::Serialize>::serialize(
                &ShiftLimitWire::Symmetric { maximum },
                serializer,
            ),
            None => <ShiftLimitWire as serde::Serialize>::serialize(
                &ShiftLimitWire::Asymmetric {
                    lower: self.lower(),
                    upper: self.upper(),
                },
                serializer,
            ),
        }
    }
}

impl<'de> serde::Deserialize<'de> for CombinedShiftLimit {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        match <ShiftLimitWire as serde::Deserialize>::deserialize(deserializer)? {
            ShiftLimitWire::Symmetric { maximum } => CombinedShiftLimit::symmetric(maximum),
            ShiftLimitWire::Asymmetric { lower, upper } => {
                CombinedShiftLimit::asymmetric(lower, upper)
            }
        }
        .map_err(de::Error::custom)
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum ShiftLimitWire {
    Symmetric {
        #[serde(with = "decimal_i64")]
        maximum: i64,
    },
    Asymmetric {
        #[serde(with = "decimal_i64")]
        lower: i64,
        #[serde(with = "decimal_i64")]
        upper: i64,
    },
}

impl serde::Serialize for FourFaam6Faces {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        validate_faces(self.ordered()).map_err(serde::ser::Error::custom)?;
        let mut structure = serializer.serialize_struct("FourFaam6Faces", 4)?;
        structure.serialize_field("gold", &self.gold)?;
        structure.serialize_field("white", &self.white)?;
        structure.serialize_field("black", &self.black)?;
        structure.serialize_field("red", &self.red)?;
        structure.end()
    }
}

impl<'de> serde::Deserialize<'de> for FourFaam6Faces {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct FacesWire {
            gold: u8,
            white: u8,
            black: u8,
            red: u8,
        }

        let wire = <FacesWire as serde::Deserialize>::deserialize(deserializer)?;
        validate_faces([wire.gold, wire.white, wire.black, wire.red]).map_err(de::Error::custom)?;
        Ok(Self {
            gold: wire.gold,
            white: wire.white,
            black: wire.black,
            red: wire.red,
        })
    }
}

fn validate_faces(faces: [u8; 4]) -> Result<(), &'static str> {
    if faces.iter().all(|face| (1..=6).contains(face)) {
        Ok(())
    } else {
        Err("4Faam6 faces must be legal d6 values in 1..=6")
    }
}

impl serde::Serialize for OutcomePercentages {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let wire = PercentagesWire {
            direct: decimal_i128_array(self.direct().as_array()),
            saving_throw: decimal_i128_array(self.saving_throw().as_array()),
        };
        serde::Serialize::serialize(&wire, serializer)
    }
}

impl<'de> serde::Deserialize<'de> for OutcomePercentages {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = <PercentagesWire as serde::Deserialize>::deserialize(deserializer)?;
        Ok(Self::new(
            OutcomeTable::new(wire.direct.map(|value| value.0)),
            OutcomeTable::new(wire.saving_throw.map(|value| value.0)),
        ))
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PercentagesWire {
    direct: [DecimalI128; 8],
    saving_throw: [DecimalI128; 8],
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct DecimalI128(#[serde(with = "crate::serialization::decimal_i128")] i128);

fn decimal_i128_array(values: &[i128; 8]) -> [DecimalI128; 8] {
    core::array::from_fn(|index| DecimalI128(values[index]))
}

mod decimal_i64 {
    use core::fmt;
    use serde::Serializer;
    use serde::de::{self, Deserializer, Visitor};

    pub(super) fn serialize<S>(value: &i64, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_str(value)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<i64, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct DecimalVisitor;

        impl<'de> Visitor<'de> for DecimalVisitor {
            type Value = i64;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a canonical signed decimal string in the i64 range")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                let bytes = value.as_bytes();
                let digits = if bytes.first() == Some(&b'-') {
                    &bytes[1..]
                } else {
                    bytes
                };
                if digits.is_empty()
                    || !digits.iter().all(u8::is_ascii_digit)
                    || (digits.len() > 1 && digits[0] == b'0')
                    || (bytes.first() == Some(&b'-') && digits == b"0")
                {
                    return Err(E::custom("invalid canonical signed decimal string"));
                }
                value
                    .parse::<i64>()
                    .map_err(|_| E::custom("signed decimal value is outside the i64 range"))
            }
        }

        deserializer.deserialize_str(DecimalVisitor)
    }
}

mod decimal_i64_list {
    use alloc::vec::Vec;
    use core::fmt;
    use serde::de::{self, Deserializer, IgnoredAny, SeqAccess, Visitor};
    use serde::ser::SerializeSeq;
    use serde::{Serialize, Serializer};

    use super::{MAX_SOURCE_VALUES_PER_LIST, decimal_i64};

    pub(super) fn serialize<S>(values: &[i64], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let maximum =
            usize::try_from(MAX_SOURCE_VALUES_PER_LIST).map_err(serde::ser::Error::custom)?;
        if values.len() > maximum {
            return Err(serde::ser::Error::custom(
                "configuration list exceeds the standard profile limit",
            ));
        }

        let mut sequence = serializer.serialize_seq(Some(values.len()))?;
        for value in values {
            sequence.serialize_element(&DecimalI64(*value))?;
        }
        sequence.end()
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<Vec<i64>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ListVisitor {
            maximum: usize,
        }

        impl<'de> Visitor<'de> for ListVisitor {
            type Value = Vec<i64>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    formatter,
                    "an ordered list of at most {} canonical signed i64 decimal strings",
                    self.maximum
                )
            }

            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut values = Vec::new();
                loop {
                    if values.len() == self.maximum {
                        if sequence.next_element::<IgnoredAny>()?.is_some() {
                            return Err(de::Error::custom(
                                "configuration list exceeds the standard profile limit",
                            ));
                        }
                        break;
                    }
                    values.try_reserve(1).map_err(de::Error::custom)?;
                    match sequence.next_element::<DecimalI64>()? {
                        Some(value) => values.push(value.0),
                        None => break,
                    }
                }
                Ok(values)
            }
        }

        let maximum = usize::try_from(MAX_SOURCE_VALUES_PER_LIST).map_err(de::Error::custom)?;
        deserializer.deserialize_seq(ListVisitor { maximum })
    }

    #[derive(Serialize)]
    #[serde(transparent)]
    struct DecimalI64(#[serde(serialize_with = "decimal_i64::serialize")] i64);

    impl<'de> serde::Deserialize<'de> for DecimalI64 {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: Deserializer<'de>,
        {
            decimal_i64::deserialize(deserializer).map(Self)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::decimal_i64;

    #[test]
    fn signed_decimal_i64_requires_canonical_form_and_exact_range() {
        for invalid in ["", "+1", "01", "-0", "9223372036854775808"] {
            assert!(
                decimal_i64::deserialize(serde::de::value::StrDeserializer::<
                    serde::de::value::Error,
                >::new(invalid))
                .is_err()
            );
        }
        assert_eq!(
            decimal_i64::deserialize(
                serde::de::value::StrDeserializer::<serde::de::value::Error>::new(
                    "-9223372036854775808"
                )
            )
            .unwrap(),
            i64::MIN
        );
    }
}
