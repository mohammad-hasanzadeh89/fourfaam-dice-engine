//! Bounded, exact, format-independent native probability interchange.
//!
//! The helpers in this module are crate-internal so later probability DTOs can
//! share the same decimal, fraction, bounded-sequence, and required-nullable
//! validation rules. Nothing here selects a concrete wire format.

use alloc::vec::Vec;
use core::{fmt, marker::PhantomData, time::Duration};

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Signed, Zero};
use serde::de::{self, Deserialize, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{Serialize, SerializeSeq, SerializeStruct, Serializer};

use super::{ExactProbability, FinitePmf, ProbabilityControl, ProbabilityLimits, ProbabilityUsage};

/// Maximum number of successful rows in the native probability PMF schema.
pub(crate) const MAX_SERDE_PROBABILITY_ROWS: usize = 100_000;
/// Maximum numerator or denominator magnitude accepted by probability wire codecs.
pub(crate) const MAX_SERDE_PROBABILITY_MEMBER_BITS: u64 = 65_536;
/// Maximum decimal characters in one signed or unsigned fraction component.
pub(crate) const MAX_SERDE_PROBABILITY_COMPONENT_DECIMAL_BYTES: usize = 19_730;
/// Maximum combined fraction decimal bytes in one top-level PMF or standalone fraction.
pub(crate) const MAX_SERDE_PROBABILITY_DECIMAL_BYTES: usize = 8 * 1024 * 1024;
const MAX_GCD_STEPS: u64 = 2 * MAX_SERDE_PROBABILITY_MEMBER_BITS + 1;
const SCHEMA_VERSION: u16 = 1;

#[path = "serde_probability_concrete.rs"]
mod concrete;

macro_rules! field_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        enum $name { $($variant),+ }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where D: Deserializer<'de> {
                struct FieldVisitor;
                impl Visitor<'_> for FieldVisitor {
                    type Value = $name;
                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str("a recognized probability wire field")
                    }
                    fn visit_str<E: de::Error>(self, value: &str) -> Result<$name, E> {
                        match value {
                            $($text => Ok($name::$variant),)+
                            _ => Err(E::custom("unknown field in probability Serde schema")),
                        }
                    }
                }
                deserializer.deserialize_identifier(FieldVisitor)
            }
        }
    };
}

/// A checked aggregate decimal-character budget. Charge before parsing or retaining a BigInt.
#[derive(Clone, Debug)]
pub(crate) struct DecimalByteBudget {
    used: usize,
    maximum: usize,
}

impl DecimalByteBudget {
    pub(crate) const fn new() -> Self {
        Self {
            used: 0,
            maximum: MAX_SERDE_PROBABILITY_DECIMAL_BYTES,
        }
    }

    #[cfg(test)]
    const fn with_maximum(maximum: usize) -> Self {
        Self { used: 0, maximum }
    }

    pub(crate) fn charge(&mut self, bytes: usize) -> Result<(), &'static str> {
        let attempted = self
            .used
            .checked_add(bytes)
            .ok_or("probability decimal byte count overflow")?;
        if attempted > self.maximum {
            return Err("probability decimal data exceeds the configured Serde byte limit");
        }
        self.used = attempted;
        Ok(())
    }

    #[allow(dead_code)] // Exposed to later probability-serde visitors for shared accounting.
    pub(crate) const fn used(&self) -> usize {
        self.used
    }
}

/// Deserialize an optional value while still requiring its containing field.
/// An explicit `null` remains `None`; omission is handled as a missing-field error.
pub(crate) fn deserialize_required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// Decode a bounded sequence without reserving from an untrusted size hint.
/// At the cap, an extra element is rejected before invoking any method on its
/// deserializer, without invoking the caller's payload `Deserialize` implementation.
#[allow(dead_code)] // Shared by the next probability-serde slice (G2).
pub(crate) fn deserialize_bounded_vec<'de, D, T>(
    deserializer: D,
    maximum: usize,
) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct BoundedVisitor<T> {
        maximum: usize,
        marker: PhantomData<T>,
    }

    impl<'de, T> Visitor<'de> for BoundedVisitor<T>
    where
        T: Deserialize<'de>,
    {
        type Value = Vec<T>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(
                formatter,
                "a sequence with at most {} elements",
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
                    reject_extra(
                        &mut sequence,
                        "sequence exceeds the configured Serde collection limit",
                    )?;
                    return Ok(values);
                }
                values
                    .try_reserve(1)
                    .map_err(|_| de::Error::custom("unable to reserve bounded Serde collection"))?;
                match sequence.next_element()? {
                    Some(value) => values.push(value),
                    None => return Ok(values),
                }
            }
        }
    }

    deserializer.deserialize_seq(BoundedVisitor {
        maximum,
        marker: PhantomData,
    })
}

/// Probe for another sequence element with a seed that fails before using the
/// element deserializer. `SeqAccess` reports end-of-sequence without invoking
/// the seed, so extra payload content is never decoded merely to reject it.
struct RejectExtraSeed(&'static str);

impl<'de> DeserializeSeed<'de> for RejectExtraSeed {
    type Value = ();

    fn deserialize<D>(self, _deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Err(de::Error::custom(self.0))
    }
}

fn reject_extra<'de, A>(sequence: &mut A, message: &'static str) -> Result<(), A::Error>
where
    A: SeqAccess<'de>,
{
    sequence.next_element_seed(RejectExtraSeed(message))?;
    Ok(())
}

fn canonical_unsigned(value: &str, max_bytes: usize) -> Result<(), &'static str> {
    let bytes = value.as_bytes();
    if bytes.is_empty()
        || bytes.len() > max_bytes
        || (bytes.len() > 1 && bytes[0] == b'0')
        || !bytes.iter().all(u8::is_ascii_digit)
    {
        return Err("invalid canonical unsigned decimal string");
    }
    Ok(())
}

fn canonical_signed(value: &str, max_bytes: usize) -> Result<(bool, &[u8]), &'static str> {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > max_bytes {
        return Err("invalid canonical signed decimal string");
    }
    let (negative, digits) = match bytes.first() {
        Some(b'-') => (true, &bytes[1..]),
        _ => (false, bytes),
    };
    if digits.is_empty()
        || (digits.len() > 1 && digits[0] == b'0')
        || !digits.iter().all(u8::is_ascii_digit)
        || (negative && digits == b"0")
    {
        return Err("invalid canonical signed decimal string");
    }
    Ok((negative, digits))
}

fn parse_u64_decimal<E: de::Error>(value: &str) -> Result<u64, E> {
    canonical_unsigned(value, 20).map_err(E::custom)?;
    value
        .parse()
        .map_err(|_| E::custom("u64 decimal value is out of range"))
}

fn parse_bigint_decimal<E: de::Error>(
    value: &str,
    signed: bool,
    budget: &mut DecimalByteBudget,
) -> Result<BigInt, E> {
    budget.charge(value.len()).map_err(E::custom)?;
    let digits = if signed {
        canonical_signed(value, MAX_SERDE_PROBABILITY_COMPONENT_DECIMAL_BYTES)
            .map_err(E::custom)?
            .1
    } else {
        canonical_unsigned(value, MAX_SERDE_PROBABILITY_COMPONENT_DECIMAL_BYTES)
            .map_err(E::custom)?;
        value.as_bytes()
    };
    let mut result =
        BigInt::parse_bytes(digits, 10).ok_or_else(|| E::custom("invalid base-ten integer"))?;
    if signed && value.as_bytes().first() == Some(&b'-') {
        result = -result;
    }
    if result.bits() > MAX_SERDE_PROBABILITY_MEMBER_BITS {
        return Err(E::custom(
            "probability fraction component exceeds the configured bit limit",
        ));
    }
    Ok(result)
}

fn reduced_fraction<E: de::Error>(numerator: &BigInt, denominator: &BigInt) -> Result<(), E> {
    if denominator <= &BigInt::zero() {
        return Err(E::custom(
            "probability fraction denominator must be positive",
        ));
    }
    if numerator.bits() > MAX_SERDE_PROBABILITY_MEMBER_BITS
        || denominator.bits() > MAX_SERDE_PROBABILITY_MEMBER_BITS
    {
        return Err(E::custom(
            "probability fraction component exceeds the configured bit limit",
        ));
    }
    if numerator.is_zero() {
        if denominator.is_one() {
            return Ok(());
        }
        return Err(E::custom(
            "zero probability must use the canonical fraction 0/1",
        ));
    }

    let mut left = numerator.abs();
    let mut right = denominator.clone();
    if left.is_one() || right.is_one() {
        return Ok(());
    }
    let mut steps = 0_u64;
    while !right.is_zero() {
        steps += 1;
        if steps > MAX_GCD_STEPS {
            return Err(E::custom(
                "probability fraction canonicality validation exceeded its work limit",
            ));
        }
        let remainder = &left % &right;
        left = right;
        right = remainder;
    }
    if left.is_one() {
        Ok(())
    } else {
        Err(E::custom("probability fraction is not reduced"))
    }
}

fn measure_integer(value: &BigInt) -> Result<usize, &'static str> {
    struct Counter(usize);
    impl fmt::Write for Counter {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            self.0 = self.0.checked_add(text.len()).ok_or(fmt::Error)?;
            Ok(())
        }
    }
    let mut counter = Counter(0);
    use fmt::Write as _;
    write!(&mut counter, "{value}").map_err(|_| "integer decimal length overflow")?;
    Ok(counter.0)
}

fn validate_fraction(value: &BigRational) -> Result<usize, &'static str> {
    let numerator = value.numer();
    let denominator = value.denom();
    if denominator <= &BigInt::zero() {
        return Err("probability fraction denominator must be positive");
    }
    if numerator.bits() > MAX_SERDE_PROBABILITY_MEMBER_BITS
        || denominator.bits() > MAX_SERDE_PROBABILITY_MEMBER_BITS
    {
        return Err("probability fraction component exceeds the configured bit limit");
    }
    if numerator.is_zero() {
        if !denominator.is_one() {
            return Err("zero probability must use the canonical fraction 0/1");
        }
    } else {
        let mut left = numerator.abs();
        let mut right = denominator.clone();
        if !left.is_one() && !right.is_one() {
            let mut steps = 0_u64;
            while !right.is_zero() {
                steps += 1;
                if steps > MAX_GCD_STEPS {
                    return Err(
                        "probability fraction canonicality validation exceeded its work limit",
                    );
                }
                let remainder = &left % &right;
                left = right;
                right = remainder;
            }
            if !left.is_one() {
                return Err("probability fraction is not reduced");
            }
        }
    }
    let bytes = measure_integer(numerator)?
        .checked_add(measure_integer(denominator)?)
        .ok_or("probability fraction decimal length overflow")?;
    if bytes > MAX_SERDE_PROBABILITY_COMPONENT_DECIMAL_BYTES * 2 {
        return Err("probability fraction exceeds the configured decimal limit");
    }
    Ok(bytes)
}

/// Shared bounded seed for a canonical exact fraction. G2 can reuse this seed
/// and [`DecimalByteBudget`] for fraction members embedded in typed DTOs.
pub(crate) struct FractionSeed<'a> {
    pub(crate) budget: &'a mut DecimalByteBudget,
}

struct BigIntDecimalSeed<'a> {
    budget: &'a mut DecimalByteBudget,
    signed: bool,
}

impl<'de> DeserializeSeed<'de> for BigIntDecimalSeed<'_> {
    type Value = BigInt;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct DecimalVisitor<'a> {
            budget: &'a mut DecimalByteBudget,
            signed: bool,
        }
        impl Visitor<'_> for DecimalVisitor<'_> {
            type Value = BigInt;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a bounded canonical base-ten integer string")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<BigInt, E> {
                parse_bigint_decimal::<E>(value, self.signed, self.budget)
            }
        }
        deserializer.deserialize_str(DecimalVisitor {
            budget: self.budget,
            signed: self.signed,
        })
    }
}

field_enum!(FractionField { Numerator => "numerator", Denominator => "denominator" });

impl<'de> DeserializeSeed<'de> for FractionSeed<'_> {
    type Value = BigRational;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct FractionVisitor<'a> {
            budget: &'a mut DecimalByteBudget,
        }
        impl<'de> Visitor<'de> for FractionVisitor<'_> {
            type Value = BigRational;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter
                    .write_str("an exact fraction object with numerator and denominator strings")
            }
            fn visit_map<A>(self, mut map: A) -> Result<BigRational, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut numerator = None;
                let mut denominator = None;
                while let Some(field) = map.next_key::<FractionField>()? {
                    match field {
                        FractionField::Numerator => {
                            if numerator.is_some() {
                                return Err(de::Error::duplicate_field("numerator"));
                            }
                            numerator = Some(map.next_value_seed(BigIntDecimalSeed {
                                budget: self.budget,
                                signed: true,
                            })?);
                        }
                        FractionField::Denominator => {
                            if denominator.is_some() {
                                return Err(de::Error::duplicate_field("denominator"));
                            }
                            denominator = Some(map.next_value_seed(BigIntDecimalSeed {
                                budget: self.budget,
                                signed: false,
                            })?);
                        }
                    }
                }
                let numerator = numerator.ok_or_else(|| de::Error::missing_field("numerator"))?;
                let denominator =
                    denominator.ok_or_else(|| de::Error::missing_field("denominator"))?;
                reduced_fraction::<A::Error>(&numerator, &denominator)?;
                Ok(BigRational::new_raw(numerator, denominator))
            }
            fn visit_seq<A>(self, mut sequence: A) -> Result<BigRational, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let numerator = sequence
                    .next_element_seed(BigIntDecimalSeed {
                        budget: self.budget,
                        signed: true,
                    })?
                    .ok_or_else(|| de::Error::invalid_length(0, &self))?;
                let denominator = sequence
                    .next_element_seed(BigIntDecimalSeed {
                        budget: self.budget,
                        signed: false,
                    })?
                    .ok_or_else(|| de::Error::invalid_length(1, &self))?;
                reject_extra(&mut sequence, "exact fraction has extra positional fields")?;
                reduced_fraction::<A::Error>(&numerator, &denominator)?;
                Ok(BigRational::new_raw(numerator, denominator))
            }
        }
        deserializer.deserialize_struct(
            "ExactProbability",
            &["numerator", "denominator"],
            FractionVisitor {
                budget: self.budget,
            },
        )
    }
}

/// Serde field adapter for the foreign [`BigRational`] alias
/// [`super::ExactProbability`]. The wire form is `{ "numerator": "…",
/// "denominator": "…" }`, both canonical decimal strings. The adapter rejects
/// raw nonpositive-denominator, unreduced, out-of-width, and noncanonical-zero
/// values rather than normalizing them.
pub mod serde_fraction {
    use super::{
        DecimalByteBudget, ExactProbability, FractionSeed, MAX_SERDE_PROBABILITY_DECIMAL_BYTES,
        Serializer, validate_fraction,
    };
    use serde::de::DeserializeSeed;

    pub fn serialize<S>(value: &ExactProbability, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let decimal_bytes = validate_fraction(value).map_err(serde::ser::Error::custom)?;
        if decimal_bytes > MAX_SERDE_PROBABILITY_DECIMAL_BYTES {
            return Err(serde::ser::Error::custom(
                "probability decimal data exceeds the configured Serde byte limit",
            ));
        }
        use serde::ser::SerializeStruct;

        let mut object = serializer.serialize_struct("ExactProbability", 2)?;
        object.serialize_field("numerator", &DecimalInteger(value.numer()))?;
        object.serialize_field("denominator", &DecimalInteger(value.denom()))?;
        object.end()
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<ExactProbability, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let mut budget = DecimalByteBudget::new();
        FractionSeed {
            budget: &mut budget,
        }
        .deserialize(deserializer)
    }

    struct DecimalInteger<'a>(&'a num_bigint::BigInt);
    impl serde::Serialize for DecimalInteger<'_> {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            serializer.collect_str(self.0)
        }
    }
}

#[derive(Clone, Copy)]
struct DecimalU64(u64);
impl Serialize for DecimalU64 {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_str(&self.0)
    }
}
impl<'de> Deserialize<'de> for DecimalU64 {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        DecimalU64Seed.deserialize(deserializer).map(Self)
    }
}
struct DecimalU64Seed;
impl<'de> DeserializeSeed<'de> for DecimalU64Seed {
    type Value = u64;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct U64Visitor;
        impl Visitor<'_> for U64Visitor {
            type Value = u64;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a canonical unsigned u64 decimal string")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<u64, E> {
                parse_u64_decimal(value)
            }
        }
        deserializer.deserialize_str(U64Visitor)
    }
}

struct OptionalU64(Option<u64>);
impl Serialize for OptionalU64 {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self.0 {
            Some(value) => serializer.serialize_some(&DecimalU64(value)),
            None => serializer.serialize_none(),
        }
    }
}
struct OptionalU64Seed;
impl<'de> DeserializeSeed<'de> for OptionalU64Seed {
    type Value = Option<u64>;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value: Option<DecimalU64> = deserialize_required_option(deserializer)?;
        Ok(value.map(|number| number.0))
    }
}

#[derive(Clone, Copy)]
struct WireDuration(Duration);

fn make_wire_duration<E: de::Error>(seconds: u64, nanoseconds: u64) -> Result<WireDuration, E> {
    if nanoseconds > 999_999_999 {
        return Err(E::custom(
            "duration nanoseconds must be less than one billion",
        ));
    }
    let nanoseconds = u32::try_from(nanoseconds)
        .map_err(|_| E::custom("duration nanoseconds are out of range"))?;
    Ok(WireDuration(Duration::new(seconds, nanoseconds)))
}

impl Serialize for WireDuration {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut object = serializer.serialize_struct("ProbabilityDuration", 2)?;
        object.serialize_field("seconds", &DecimalU64(self.0.as_secs()))?;
        object.serialize_field("nanoseconds", &DecimalU64(u64::from(self.0.subsec_nanos())))?;
        object.end()
    }
}
impl<'de> Deserialize<'de> for WireDuration {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        DurationSeed.deserialize(deserializer)
    }
}
struct DurationSeed;
impl<'de> DeserializeSeed<'de> for DurationSeed {
    type Value = WireDuration;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct DurationVisitor;
        impl<'de> Visitor<'de> for DurationVisitor {
            type Value = WireDuration;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a duration object with decimal seconds and nanoseconds")
            }
            fn visit_map<A>(self, mut map: A) -> Result<WireDuration, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut seconds = None;
                let mut nanoseconds = None;
                while let Some(field) = map.next_key::<DurationField>()? {
                    match field {
                        DurationField::Seconds => {
                            if seconds.is_some() {
                                return Err(de::Error::duplicate_field("seconds"));
                            }
                            seconds = Some(map.next_value::<DecimalU64>()?.0);
                        }
                        DurationField::Nanoseconds => {
                            if nanoseconds.is_some() {
                                return Err(de::Error::duplicate_field("nanoseconds"));
                            }
                            nanoseconds = Some(map.next_value::<DecimalU64>()?.0);
                        }
                    }
                }
                let seconds = seconds.ok_or_else(|| de::Error::missing_field("seconds"))?;
                let nanoseconds =
                    nanoseconds.ok_or_else(|| de::Error::missing_field("nanoseconds"))?;
                make_wire_duration::<A::Error>(seconds, nanoseconds)
            }
            fn visit_seq<A>(self, mut sequence: A) -> Result<WireDuration, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let seconds = sequence
                    .next_element::<DecimalU64>()?
                    .ok_or_else(|| de::Error::invalid_length(0, &self))?
                    .0;
                let nanoseconds = sequence
                    .next_element::<DecimalU64>()?
                    .ok_or_else(|| de::Error::invalid_length(1, &self))?
                    .0;
                reject_extra(&mut sequence, "duration has extra positional fields")?;
                make_wire_duration::<A::Error>(seconds, nanoseconds)
            }
        }
        deserializer.deserialize_struct(
            "ProbabilityDuration",
            &["seconds", "nanoseconds"],
            DurationVisitor,
        )
    }
}
field_enum!(DurationField { Seconds => "seconds", Nanoseconds => "nanoseconds" });

struct OptionalDuration(Option<Duration>);
impl Serialize for OptionalDuration {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self.0 {
            Some(value) => serializer.serialize_some(&WireDuration(value)),
            None => serializer.serialize_none(),
        }
    }
}
struct OptionalDurationSeed;
impl<'de> DeserializeSeed<'de> for OptionalDurationSeed {
    type Value = Option<Duration>;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value: Option<WireDuration> = deserialize_required_option(deserializer)?;
        Ok(value.map(|duration| duration.0))
    }
}

impl Serialize for ProbabilityLimits {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut object = serializer.serialize_struct("ProbabilityLimits", 7)?;
        object.serialize_field("schema_version", &SCHEMA_VERSION)?;
        object.serialize_field(
            "max_distribution_entries",
            &OptionalU64(self.max_distribution_entries),
        )?;
        object.serialize_field(
            "max_intermediate_states",
            &OptionalU64(self.max_intermediate_states),
        )?;
        object.serialize_field(
            "max_elementary_operations",
            &OptionalU64(self.max_elementary_operations),
        )?;
        object.serialize_field(
            "max_numerator_denominator_bits",
            &OptionalU64(self.max_numerator_denominator_bits),
        )?;
        object.serialize_field(
            "max_estimated_memory_bytes",
            &OptionalU64(self.max_estimated_memory_bytes),
        )?;
        object.serialize_field("max_elapsed", &OptionalDuration(self.max_elapsed))?;
        object.end()
    }
}
field_enum!(LimitsField {
    SchemaVersion => "schema_version",
    MaxDistributionEntries => "max_distribution_entries",
    MaxIntermediateStates => "max_intermediate_states",
    MaxElementaryOperations => "max_elementary_operations",
    MaxNumeratorDenominatorBits => "max_numerator_denominator_bits",
    MaxEstimatedMemoryBytes => "max_estimated_memory_bytes",
    MaxElapsed => "max_elapsed"
});

fn finish_limits<E: de::Error>(
    version: Option<u16>,
    distribution: Option<Option<u64>>,
    intermediate: Option<Option<u64>>,
    operations: Option<Option<u64>>,
    bits: Option<Option<u64>>,
    memory: Option<Option<u64>>,
    elapsed: Option<Option<WireDuration>>,
) -> Result<ProbabilityLimits, E> {
    check_version(version.ok_or_else(|| de::Error::missing_field("schema_version"))?)?;
    Ok(ProbabilityLimits {
        max_distribution_entries: distribution
            .ok_or_else(|| de::Error::missing_field("max_distribution_entries"))?,
        max_intermediate_states: intermediate
            .ok_or_else(|| de::Error::missing_field("max_intermediate_states"))?,
        max_elementary_operations: operations
            .ok_or_else(|| de::Error::missing_field("max_elementary_operations"))?,
        max_numerator_denominator_bits: bits
            .ok_or_else(|| de::Error::missing_field("max_numerator_denominator_bits"))?,
        max_estimated_memory_bytes: memory
            .ok_or_else(|| de::Error::missing_field("max_estimated_memory_bytes"))?,
        max_elapsed: elapsed
            .ok_or_else(|| de::Error::missing_field("max_elapsed"))?
            .map(|duration| duration.0),
    })
}

impl<'de> Deserialize<'de> for ProbabilityLimits {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct LimitsVisitor;
        impl<'de> Visitor<'de> for LimitsVisitor {
            type Value = ProbabilityLimits;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("versioned probability limits with every field present")
            }
            fn visit_map<A>(self, mut map: A) -> Result<ProbabilityLimits, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut version = None;
                let mut distribution = None;
                let mut intermediate = None;
                let mut operations = None;
                let mut bits = None;
                let mut memory = None;
                let mut elapsed = None;
                while let Some(field) = map.next_key::<LimitsField>()? {
                    match field {
                        LimitsField::SchemaVersion => {
                            set_once(&mut version, map.next_value()?, "schema_version")?
                        }
                        LimitsField::MaxDistributionEntries => set_once(
                            &mut distribution,
                            map.next_value_seed(OptionalU64Seed)?,
                            "max_distribution_entries",
                        )?,
                        LimitsField::MaxIntermediateStates => set_once(
                            &mut intermediate,
                            map.next_value_seed(OptionalU64Seed)?,
                            "max_intermediate_states",
                        )?,
                        LimitsField::MaxElementaryOperations => set_once(
                            &mut operations,
                            map.next_value_seed(OptionalU64Seed)?,
                            "max_elementary_operations",
                        )?,
                        LimitsField::MaxNumeratorDenominatorBits => set_once(
                            &mut bits,
                            map.next_value_seed(OptionalU64Seed)?,
                            "max_numerator_denominator_bits",
                        )?,
                        LimitsField::MaxEstimatedMemoryBytes => set_once(
                            &mut memory,
                            map.next_value_seed(OptionalU64Seed)?,
                            "max_estimated_memory_bytes",
                        )?,
                        LimitsField::MaxElapsed => set_once(
                            &mut elapsed,
                            map.next_value_seed(OptionalDurationSeed)?,
                            "max_elapsed",
                        )?,
                    }
                }
                finish_limits::<A::Error>(
                    version,
                    distribution,
                    intermediate,
                    operations,
                    bits,
                    memory,
                    elapsed.map(|duration| duration.map(WireDuration)),
                )
            }
            fn visit_seq<A>(self, mut sequence: A) -> Result<ProbabilityLimits, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let version = sequence.next_element::<u16>()?;
                let distribution = sequence.next_element_seed(OptionalU64Seed)?;
                let intermediate = sequence.next_element_seed(OptionalU64Seed)?;
                let operations = sequence.next_element_seed(OptionalU64Seed)?;
                let bits = sequence.next_element_seed(OptionalU64Seed)?;
                let memory = sequence.next_element_seed(OptionalU64Seed)?;
                let elapsed = sequence
                    .next_element_seed(OptionalDurationSeed)?
                    .map(|duration| duration.map(WireDuration));
                reject_extra(
                    &mut sequence,
                    "probability limits have extra positional fields",
                )?;
                finish_limits::<A::Error>(
                    version,
                    distribution,
                    intermediate,
                    operations,
                    bits,
                    memory,
                    elapsed,
                )
            }
        }
        deserializer.deserialize_struct(
            "ProbabilityLimits",
            &[
                "schema_version",
                "max_distribution_entries",
                "max_intermediate_states",
                "max_elementary_operations",
                "max_numerator_denominator_bits",
                "max_estimated_memory_bytes",
                "max_elapsed",
            ],
            LimitsVisitor,
        )
    }
}

impl Serialize for ProbabilityUsage {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut object = serializer.serialize_struct("ProbabilityUsage", 5)?;
        object.serialize_field("schema_version", &SCHEMA_VERSION)?;
        object.serialize_field(
            "peak_distribution_entries",
            &DecimalU64(self.peak_distribution_entries),
        )?;
        object.serialize_field(
            "peak_intermediate_states",
            &DecimalU64(self.peak_intermediate_states),
        )?;
        object.serialize_field(
            "elementary_operations",
            &DecimalU64(self.elementary_operations),
        )?;
        object.serialize_field(
            "peak_estimated_memory_bytes",
            &DecimalU64(self.peak_estimated_memory_bytes),
        )?;
        object.end()
    }
}
field_enum!(UsageField {
    SchemaVersion => "schema_version",
    PeakDistributionEntries => "peak_distribution_entries",
    PeakIntermediateStates => "peak_intermediate_states",
    ElementaryOperations => "elementary_operations",
    PeakEstimatedMemoryBytes => "peak_estimated_memory_bytes"
});

fn finish_usage<E: de::Error>(
    version: Option<u16>,
    distribution: Option<u64>,
    intermediate: Option<u64>,
    operations: Option<u64>,
    memory: Option<u64>,
) -> Result<ProbabilityUsage, E> {
    check_version(version.ok_or_else(|| de::Error::missing_field("schema_version"))?)?;
    Ok(ProbabilityUsage {
        peak_distribution_entries: distribution
            .ok_or_else(|| de::Error::missing_field("peak_distribution_entries"))?,
        peak_intermediate_states: intermediate
            .ok_or_else(|| de::Error::missing_field("peak_intermediate_states"))?,
        elementary_operations: operations
            .ok_or_else(|| de::Error::missing_field("elementary_operations"))?,
        peak_estimated_memory_bytes: memory
            .ok_or_else(|| de::Error::missing_field("peak_estimated_memory_bytes"))?,
    })
}

impl<'de> Deserialize<'de> for ProbabilityUsage {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct UsageVisitor;
        impl<'de> Visitor<'de> for UsageVisitor {
            type Value = ProbabilityUsage;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("versioned probability usage with every counter present")
            }
            fn visit_map<A>(self, mut map: A) -> Result<ProbabilityUsage, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut version = None;
                let mut distribution = None;
                let mut intermediate = None;
                let mut operations = None;
                let mut memory = None;
                while let Some(field) = map.next_key::<UsageField>()? {
                    match field {
                        UsageField::SchemaVersion => {
                            set_once(&mut version, map.next_value()?, "schema_version")?
                        }
                        UsageField::PeakDistributionEntries => set_once(
                            &mut distribution,
                            map.next_value::<DecimalU64>()?.0,
                            "peak_distribution_entries",
                        )?,
                        UsageField::PeakIntermediateStates => set_once(
                            &mut intermediate,
                            map.next_value::<DecimalU64>()?.0,
                            "peak_intermediate_states",
                        )?,
                        UsageField::ElementaryOperations => set_once(
                            &mut operations,
                            map.next_value::<DecimalU64>()?.0,
                            "elementary_operations",
                        )?,
                        UsageField::PeakEstimatedMemoryBytes => set_once(
                            &mut memory,
                            map.next_value::<DecimalU64>()?.0,
                            "peak_estimated_memory_bytes",
                        )?,
                    }
                }
                finish_usage::<A::Error>(version, distribution, intermediate, operations, memory)
            }
            fn visit_seq<A>(self, mut sequence: A) -> Result<ProbabilityUsage, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let version = sequence.next_element::<u16>()?;
                let distribution = sequence.next_element::<DecimalU64>()?.map(|value| value.0);
                let intermediate = sequence.next_element::<DecimalU64>()?.map(|value| value.0);
                let operations = sequence.next_element::<DecimalU64>()?.map(|value| value.0);
                let memory = sequence.next_element::<DecimalU64>()?.map(|value| value.0);
                reject_extra(
                    &mut sequence,
                    "probability usage has extra positional fields",
                )?;
                finish_usage::<A::Error>(version, distribution, intermediate, operations, memory)
            }
        }
        deserializer.deserialize_struct(
            "ProbabilityUsage",
            &[
                "schema_version",
                "peak_distribution_entries",
                "peak_intermediate_states",
                "elementary_operations",
                "peak_estimated_memory_bytes",
            ],
            UsageVisitor,
        )
    }
}

field_enum!(PmfField {
    SchemaVersion => "schema_version",
    Rows => "rows",
    FailureMass => "failure_mass",
    Usage => "usage"
});
field_enum!(RowField { Outcome => "outcome", Mass => "mass" });

fn finish_pmf<E: de::Error, T: Ord>(
    version: Option<u16>,
    rows: Option<Vec<(T, BigRational)>>,
    failure_mass: Option<BigRational>,
    usage: Option<ProbabilityUsage>,
) -> Result<FinitePmf<T>, E> {
    let version = version.ok_or_else(|| de::Error::missing_field("schema_version"))?;
    check_version(version)?;
    let rows = rows.ok_or_else(|| de::Error::missing_field("rows"))?;
    let failure_mass = failure_mass.ok_or_else(|| de::Error::missing_field("failure_mass"))?;
    let usage = usage.ok_or_else(|| de::Error::missing_field("usage"))?;
    if failure_mass.numer().is_negative() {
        return Err(de::Error::custom("PMF failure mass must be nonnegative"));
    }
    let row_count =
        u64::try_from(rows.len()).map_err(|_| de::Error::custom("PMF row count exceeds u64"))?;
    if usage.peak_distribution_entries < row_count {
        return Err(de::Error::custom(
            "PMF usage distribution peak is smaller than the encoded row count",
        ));
    }
    // The encoded usage remains diagnostic only: reconstruction uses fixed
    // native policy defaults, never limits or hints supplied by the payload.
    let mut pmf = FinitePmf::try_new(
        rows,
        failure_mass,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .map_err(de::Error::custom)?;
    pmf.usage = usage;
    Ok(pmf)
}

fn finish_row<E: de::Error, T>(
    outcome: Option<T>,
    mass: Option<BigRational>,
) -> Result<(T, BigRational), E> {
    Ok((
        outcome.ok_or_else(|| de::Error::missing_field("outcome"))?,
        mass.ok_or_else(|| de::Error::missing_field("mass"))?,
    ))
}

struct RowSeed<'a, T> {
    budget: &'a mut DecimalByteBudget,
    marker: PhantomData<T>,
}
impl<'de, T> DeserializeSeed<'de> for RowSeed<'_, T>
where
    T: Deserialize<'de>,
{
    type Value = (T, BigRational);
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct RowVisitor<'a, T> {
            budget: &'a mut DecimalByteBudget,
            marker: PhantomData<T>,
        }
        impl<'de, T> Visitor<'de> for RowVisitor<'_, T>
        where
            T: Deserialize<'de>,
        {
            type Value = (T, BigRational);
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a PMF row struct with outcome and mass")
            }
            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut outcome = None;
                let mut mass = None;
                while let Some(field) = map.next_key::<RowField>()? {
                    match field {
                        RowField::Outcome => set_once(&mut outcome, map.next_value()?, "outcome")?,
                        RowField::Mass => {
                            if mass.is_some() {
                                return Err(de::Error::duplicate_field("mass"));
                            }
                            mass = Some(map.next_value_seed(FractionSeed {
                                budget: self.budget,
                            })?);
                        }
                    }
                }
                finish_row::<A::Error, T>(outcome, mass)
            }
            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let outcome = sequence.next_element::<T>()?;
                let mass = sequence.next_element_seed(FractionSeed {
                    budget: self.budget,
                })?;
                reject_extra(&mut sequence, "PMF row has extra positional fields")?;
                finish_row::<A::Error, T>(outcome, mass)
            }
        }
        deserializer.deserialize_struct(
            "FinitePmfRow",
            &["outcome", "mass"],
            RowVisitor {
                budget: self.budget,
                marker: PhantomData,
            },
        )
    }
}

struct RowsSeed<'a, T> {
    budget: &'a mut DecimalByteBudget,
    maximum: usize,
    marker: PhantomData<T>,
}
impl<'de, T> DeserializeSeed<'de> for RowsSeed<'_, T>
where
    T: Deserialize<'de> + Ord,
{
    type Value = Vec<(T, BigRational)>;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct RowsVisitor<'a, T> {
            budget: &'a mut DecimalByteBudget,
            maximum: usize,
            marker: PhantomData<T>,
        }
        impl<'de, T> Visitor<'de> for RowsVisitor<'_, T>
        where
            T: Deserialize<'de> + Ord,
        {
            type Value = Vec<(T, BigRational)>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(formatter, "at most {} ordered PMF rows", self.maximum)
            }
            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut rows: Vec<(T, BigRational)> = Vec::new();
                loop {
                    if rows.len() == self.maximum {
                        reject_extra(
                            &mut sequence,
                            "PMF rows exceed the configured Serde collection limit",
                        )?;
                        return Ok(rows);
                    }
                    rows.try_reserve(1).map_err(|_| {
                        de::Error::custom("unable to reserve bounded PMF row collection")
                    })?;
                    let Some((outcome, mass)) = sequence.next_element_seed(RowSeed {
                        budget: self.budget,
                        marker: PhantomData,
                    })?
                    else {
                        return Ok(rows);
                    };
                    if mass.numer().sign() != num_bigint::Sign::Plus {
                        return Err(de::Error::custom("successful PMF masses must be positive"));
                    }
                    if let Some((previous, _)) = rows.last()
                        && previous.cmp(&outcome) != core::cmp::Ordering::Less
                    {
                        return Err(de::Error::custom(
                            "PMF outcomes must be strictly ascending and unique",
                        ));
                    }
                    rows.push((outcome, mass));
                }
            }
        }
        deserializer.deserialize_seq(RowsVisitor {
            budget: self.budget,
            maximum: self.maximum,
            marker: PhantomData,
        })
    }
}

impl<T> Serialize for FinitePmf<T>
where
    T: Serialize + Ord,
{
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if self.rows.len() > MAX_SERDE_PROBABILITY_ROWS {
            return Err(serde::ser::Error::custom(
                "PMF rows exceed the configured Serde collection limit",
            ));
        }
        let mut decimal_budget = DecimalByteBudget::new();
        if self.failure_mass.numer().is_negative() {
            return Err(serde::ser::Error::custom(
                "PMF failure mass must be nonnegative",
            ));
        }
        let bytes = validate_fraction(&self.failure_mass).map_err(serde::ser::Error::custom)?;
        decimal_budget
            .charge(bytes)
            .map_err(serde::ser::Error::custom)?;
        let mut previous: Option<&T> = None;
        for (outcome, mass) in &self.rows {
            if let Some(previous) = previous
                && previous.cmp(outcome) != core::cmp::Ordering::Less
            {
                return Err(serde::ser::Error::custom(
                    "PMF outcomes must be strictly ascending and unique",
                ));
            }
            if mass.numer().sign() != num_bigint::Sign::Plus {
                return Err(serde::ser::Error::custom(
                    "successful PMF masses must be positive",
                ));
            }
            let bytes = validate_fraction(mass).map_err(serde::ser::Error::custom)?;
            decimal_budget
                .charge(bytes)
                .map_err(serde::ser::Error::custom)?;
            previous = Some(outcome);
        }

        let mut object = serializer.serialize_struct("FinitePmf", 4)?;
        object.serialize_field("schema_version", &SCHEMA_VERSION)?;
        object.serialize_field("rows", &PmfRows(self))?;
        object.serialize_field("failure_mass", &FractionSerialize(&self.failure_mass))?;
        object.serialize_field("usage", &self.usage)?;
        object.end()
    }
}

struct PmfRows<'a, T>(&'a FinitePmf<T>);
impl<T: Serialize> Serialize for PmfRows<'_, T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut sequence = serializer.serialize_seq(Some(self.0.rows.len()))?;
        for (outcome, mass) in &self.0.rows {
            sequence.serialize_element(&RowSerialize { outcome, mass })?;
        }
        sequence.end()
    }
}
struct FractionSerialize<'a>(&'a BigRational);
impl Serialize for FractionSerialize<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serde_fraction::serialize(self.0, serializer)
    }
}

struct RowSerialize<'a, T> {
    outcome: &'a T,
    mass: &'a BigRational,
}
impl<T: Serialize> Serialize for RowSerialize<'_, T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut object = serializer.serialize_struct("FinitePmfRow", 2)?;
        object.serialize_field("outcome", self.outcome)?;
        object.serialize_field("mass", &FractionSerialize(self.mass))?;
        object.end()
    }
}

impl<'de, T> Deserialize<'de> for FinitePmf<T>
where
    T: Deserialize<'de> + Ord,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct PmfVisitor<'a, T> {
            budget: &'a mut DecimalByteBudget,
            marker: PhantomData<T>,
        }
        impl<'de, T> Visitor<'de> for PmfVisitor<'_, T>
        where
            T: Deserialize<'de> + Ord,
        {
            type Value = FinitePmf<T>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a version 1 finite PMF with rows, failure mass, and usage")
            }
            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut version = None;
                let mut rows = None;
                let mut failure_mass = None;
                let mut usage = None;
                while let Some(field) = map.next_key::<PmfField>()? {
                    match field {
                        PmfField::SchemaVersion => {
                            set_once(&mut version, map.next_value()?, "schema_version")?
                        }
                        PmfField::Rows => {
                            if rows.is_some() {
                                return Err(de::Error::duplicate_field("rows"));
                            }
                            rows = Some(map.next_value_seed(RowsSeed {
                                budget: self.budget,
                                maximum: MAX_SERDE_PROBABILITY_ROWS,
                                marker: PhantomData,
                            })?);
                        }
                        PmfField::FailureMass => {
                            if failure_mass.is_some() {
                                return Err(de::Error::duplicate_field("failure_mass"));
                            }
                            failure_mass = Some(map.next_value_seed(FractionSeed {
                                budget: self.budget,
                            })?);
                        }
                        PmfField::Usage => {
                            if usage.is_some() {
                                return Err(de::Error::duplicate_field("usage"));
                            }
                            usage = Some(map.next_value::<ProbabilityUsage>()?);
                        }
                    }
                }
                finish_pmf::<A::Error, T>(version, rows, failure_mass, usage)
            }
            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let version = sequence.next_element::<u16>()?;
                let rows = sequence.next_element_seed(RowsSeed {
                    budget: self.budget,
                    maximum: MAX_SERDE_PROBABILITY_ROWS,
                    marker: PhantomData,
                })?;
                let failure_mass = sequence.next_element_seed(FractionSeed {
                    budget: self.budget,
                })?;
                let usage = sequence.next_element::<ProbabilityUsage>()?;
                reject_extra(&mut sequence, "finite PMF has extra positional fields")?;
                finish_pmf::<A::Error, T>(version, rows, failure_mass, usage)
            }
        }
        let mut budget = DecimalByteBudget::new();
        deserializer.deserialize_struct(
            "FinitePmf",
            &["schema_version", "rows", "failure_mass", "usage"],
            PmfVisitor {
                budget: &mut budget,
                marker: PhantomData,
            },
        )
    }
}

fn check_version<E: de::Error>(version: u16) -> Result<(), E> {
    if version != SCHEMA_VERSION {
        return Err(E::custom("unsupported probability Serde schema version"));
    }
    Ok(())
}

fn set_once<T, E: de::Error>(slot: &mut Option<T>, value: T, field: &'static str) -> Result<(), E> {
    if slot.is_some() {
        return Err(E::duplicate_field(field));
    }
    *slot = Some(value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{DecimalByteBudget, FractionSeed, deserialize_bounded_vec};
    use alloc::string::ToString;
    use core::{cell::Cell, marker::PhantomData};
    use serde::Deserialize;
    use serde::de::DeserializeSeed;

    #[test]
    fn bounded_sequences_ignore_untrusted_hints_and_reject_extra_payload_before_decoding() {
        #[derive(Debug)]
        struct Marker;
        impl<'de> Deserialize<'de> for Marker {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                let _ = u8::deserialize(deserializer)?;
                Ok(Self)
            }
        }
        struct LyingDeserializer<'a> {
            index: u8,
            touched: &'a Cell<bool>,
        }
        impl<'de> serde::Deserializer<'de> for LyingDeserializer<'_> {
            type Error = serde::de::value::Error;
            fn deserialize_any<V>(self, _visitor: V) -> Result<V::Value, Self::Error>
            where
                V: serde::de::Visitor<'de>,
            {
                Err(serde::de::Error::custom("unexpected deserialize_any"))
            }
            fn deserialize_seq<V>(self, visitor: V) -> Result<V::Value, Self::Error>
            where
                V: serde::de::Visitor<'de>,
            {
                visitor.visit_seq(LyingSeq {
                    index: self.index,
                    touched: self.touched,
                })
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes
                byte_buf option unit unit_struct newtype_struct tuple tuple_struct map struct
                enum identifier ignored_any
            }
        }
        struct LyingSeq<'a> {
            index: u8,
            touched: &'a Cell<bool>,
        }
        impl<'de> serde::de::SeqAccess<'de> for LyingSeq<'_> {
            type Error = serde::de::value::Error;
            fn next_element_seed<S>(&mut self, seed: S) -> Result<Option<S::Value>, Self::Error>
            where
                S: DeserializeSeed<'de>,
            {
                if self.index == 2 {
                    return Ok(None);
                }
                let index = self.index;
                self.index += 1;
                if index == 1 {
                    seed.deserialize(ExtraPayloadDeserializer {
                        touched: self.touched,
                    })
                    .map(Some)
                } else {
                    seed.deserialize(serde::de::value::U8Deserializer::new(1))
                        .map(Some)
                }
            }
            fn size_hint(&self) -> Option<usize> {
                Some(usize::MAX)
            }
        }
        struct ExtraPayloadDeserializer<'a> {
            touched: &'a Cell<bool>,
        }
        impl<'de> serde::Deserializer<'de> for ExtraPayloadDeserializer<'_> {
            type Error = serde::de::value::Error;
            fn deserialize_any<V>(self, _visitor: V) -> Result<V::Value, Self::Error>
            where
                V: serde::de::Visitor<'de>,
            {
                self.touched.set(true);
                Err(serde::de::Error::custom("extra payload was decoded"))
            }
            fn deserialize_ignored_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
            where
                V: serde::de::Visitor<'de>,
            {
                self.touched.set(true);
                visitor.visit_unit()
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes
                byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct map struct
                enum identifier
            }
        }
        let touched = Cell::new(false);
        let error = deserialize_bounded_vec::<_, Marker>(
            LyingDeserializer {
                index: 0,
                touched: &touched,
            },
            1,
        )
        .unwrap_err();
        assert!(error.to_string().contains("collection limit"));
        assert!(!touched.get());

        let mut budget = DecimalByteBudget::new();
        let error = super::RowsSeed::<u8> {
            budget: &mut budget,
            maximum: 0,
            marker: PhantomData,
        }
        .deserialize(LyingDeserializer {
            index: 1,
            touched: &touched,
        })
        .unwrap_err();
        assert!(error.to_string().contains("PMF rows"));
        assert!(!touched.get());
    }

    #[test]
    fn fraction_decimal_budget_is_shared_across_seeded_members() {
        let mut budget = DecimalByteBudget::with_maximum(3);
        let mut first =
            serde_json::Deserializer::from_str(r#"{"numerator":"1","denominator":"2"}"#);
        FractionSeed {
            budget: &mut budget,
        }
        .deserialize(&mut first)
        .unwrap();
        let mut second =
            serde_json::Deserializer::from_str(r#"{"numerator":"1","denominator":"2"}"#);
        let error = FractionSeed {
            budget: &mut budget,
        }
        .deserialize(&mut second)
        .unwrap_err();
        assert!(error.to_string().contains("decimal data"));
        assert_eq!(budget.used(), 3);
    }

    #[test]
    fn pmf_row_seed_rejects_at_a_small_cap_without_deserializing_the_extra_outcome() {
        #[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
        struct FirstOnly;
        impl<'de> Deserialize<'de> for FirstOnly {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                let value = u8::deserialize(deserializer)?;
                if value == 1 {
                    Ok(Self)
                } else {
                    Err(serde::de::Error::custom("extra outcome was deserialized"))
                }
            }
        }

        let input = r#"[{"outcome":1,"mass":{"numerator":"1","denominator":"4"}},{"outcome":2,"mass":{"numerator":"1","denominator":"4"}}]"#;
        let mut deserializer = serde_json::Deserializer::from_str(input);
        let mut budget = DecimalByteBudget::new();
        let error = super::RowsSeed::<FirstOnly> {
            budget: &mut budget,
            maximum: 1,
            marker: PhantomData,
        }
        .deserialize(&mut deserializer)
        .unwrap_err();
        assert!(error.to_string().contains("PMF rows"));
    }
}
