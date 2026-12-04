//! Versioned native codecs for the concrete probability result types.
//!
//! This is a private child of `serde_probability` so concrete profile codecs
//! can share its decimal budget, bounded fraction seed, and strict sequence
//! helpers without expanding the public API.

use core::fmt;

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{Serialize, SerializeStruct, Serializer};

use super::{DecimalU64, DecimalU64Seed, check_version, reject_extra, set_once};

#[cfg(feature = "expressions")]
use super::{
    DecimalByteBudget, FractionSeed, FractionSerialize, canonical_signed, validate_fraction,
};
use crate::probability::ExplodingStandardDie;

const CONCRETE_VERSION: u16 = 1;

macro_rules! field_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        enum $name { $($variant),+ }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                struct FieldVisitor;
                impl Visitor<'_> for FieldVisitor {
                    type Value = $name;
                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str("a recognized concrete probability wire field")
                    }
                    fn visit_str<E: de::Error>(self, value: &str) -> Result<$name, E> {
                        match value {
                            $($text => Ok($name::$variant),)+
                            _ => Err(E::custom("unknown field in concrete probability Serde schema")),
                        }
                    }
                }
                deserializer.deserialize_identifier(FieldVisitor)
            }
        }
    };
}

field_enum!(ExplodingField { Version => "version", Sides => "sides" });

impl Serialize for ExplodingStandardDie {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut object = serializer.serialize_struct("ExplodingStandardDie", 2)?;
        object.serialize_field("version", &CONCRETE_VERSION)?;
        object.serialize_field("sides", &DecimalU64(self.sides()))?;
        object.end()
    }
}

impl<'de> Deserialize<'de> for ExplodingStandardDie {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ExplodingVisitor;
        impl<'de> Visitor<'de> for ExplodingVisitor {
            type Value = ExplodingStandardDie;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter
                    .write_str("a versioned exploding standard die with canonical decimal sides")
            }
            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut version = None;
                let mut sides = None;
                while let Some(field) = map.next_key::<ExplodingField>()? {
                    match field {
                        ExplodingField::Version => {
                            set_once(&mut version, map.next_value()?, "version")?
                        }
                        ExplodingField::Sides => {
                            set_once(&mut sides, map.next_value_seed(DecimalU64Seed)?, "sides")?
                        }
                    }
                }
                finish_exploding::<A::Error>(version, sides)
            }
            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let version = sequence.next_element::<u16>()?;
                let sides = sequence.next_element_seed(DecimalU64Seed)?;
                reject_extra(
                    &mut sequence,
                    "exploding standard die has extra positional fields",
                )?;
                finish_exploding::<A::Error>(version, sides)
            }
        }
        deserializer.deserialize_struct(
            "ExplodingStandardDie",
            &["version", "sides"],
            ExplodingVisitor,
        )
    }
}

fn finish_exploding<E: de::Error>(
    version: Option<u16>,
    sides: Option<u64>,
) -> Result<ExplodingStandardDie, E> {
    check_version(version.ok_or_else(|| E::missing_field("version"))?)?;
    ExplodingStandardDie::new(sides.ok_or_else(|| E::missing_field("sides"))?).map_err(E::custom)
}

#[cfg(feature = "expressions")]
mod expressions {
    use alloc::vec::Vec;
    use core::fmt;

    use num_rational::BigRational;
    use serde::de::{
        self, Deserialize, DeserializeSeed, Deserializer, EnumAccess, MapAccess, SeqAccess,
        VariantAccess, Visitor,
    };
    use serde::ser::{Serialize, SerializeSeq, SerializeStruct, Serializer};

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
                            formatter.write_str("a supported profile scalar tag")
                        }
                        fn visit_str<E: de::Error>(self, value: &str) -> Result<$name, E> {
                            match value {
                                $($text => Ok($name::$variant),)+
                                _ => Err(E::custom("unknown profile scalar tag")),
                            }
                        }
                    }
                    deserializer.deserialize_identifier(FieldVisitor)
                }
            }
        };
    }

    use super::{
        CONCRETE_VERSION, DecimalByteBudget, FractionSeed, FractionSerialize, canonical_signed,
        check_version, reject_extra, set_once, validate_fraction,
    };
    use crate::probability::{
        ExactProbability, FourFaam6Statistics, ProbabilityUsage, ProfileOutcome, ProfileScalar,
    };

    const MAX_PROFILE_VALUES: usize = 8;

    struct I128Text(i128);
    impl Serialize for I128Text {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            serializer.collect_str(&self.0)
        }
    }

    fn i128_decimal_len(value: i128) -> usize {
        let mut magnitude = value.unsigned_abs();
        let mut digits = 1;
        while magnitude >= 10 {
            magnitude /= 10;
            digits += 1;
        }
        digits + usize::from(value.is_negative())
    }

    fn parse_i128<E: de::Error>(value: &str, budget: &mut DecimalByteBudget) -> Result<i128, E> {
        budget.charge(value.len()).map_err(E::custom)?;
        canonical_signed(value, 40).map_err(E::custom)?;
        value
            .parse::<i128>()
            .map_err(|_| E::custom("profile integer is outside the i128 range"))
    }

    struct I128Seed<'a> {
        budget: &'a mut DecimalByteBudget,
    }
    impl<'de> DeserializeSeed<'de> for I128Seed<'_> {
        type Value = i128;
        fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: Deserializer<'de>,
        {
            struct I128Visitor<'a> {
                budget: &'a mut DecimalByteBudget,
            }
            impl Visitor<'_> for I128Visitor<'_> {
                type Value = i128;
                fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    formatter.write_str("a canonical signed i128 decimal string")
                }
                fn visit_str<E: de::Error>(self, value: &str) -> Result<i128, E> {
                    parse_i128::<E>(value, self.budget)
                }
            }
            deserializer.deserialize_str(I128Visitor {
                budget: self.budget,
            })
        }
    }

    struct OptionalI128Seed<'a> {
        budget: &'a mut DecimalByteBudget,
    }
    impl<'de> DeserializeSeed<'de> for OptionalI128Seed<'_> {
        type Value = Option<i128>;
        fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: Deserializer<'de>,
        {
            struct OptionalVisitor<'a> {
                budget: &'a mut DecimalByteBudget,
            }
            impl<'de> Visitor<'de> for OptionalVisitor<'_> {
                type Value = Option<i128>;
                fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    formatter.write_str("null or a canonical signed i128 decimal string")
                }
                fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                    Ok(None)
                }
                fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
                where
                    D: Deserializer<'de>,
                {
                    I128Seed {
                        budget: self.budget,
                    }
                    .deserialize(deserializer)
                    .map(Some)
                }
            }
            deserializer.deserialize_option(OptionalVisitor {
                budget: self.budget,
            })
        }
    }

    struct OptionalI128(Option<i128>);
    impl Serialize for OptionalI128 {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            match self.0 {
                Some(value) => serializer.serialize_some(&I128Text(value)),
                None => serializer.serialize_none(),
            }
        }
    }

    enum ScalarVariant {
        Integer,
        Boolean,
        OptionalInteger,
    }

    impl<'de> Deserialize<'de> for ScalarVariant {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: Deserializer<'de>,
        {
            struct ScalarVariantVisitor;
            impl ScalarVariantVisitor {
                fn from_index<E: de::Error>(index: u128) -> Result<ScalarVariant, E> {
                    match index {
                        0 => Ok(ScalarVariant::Integer),
                        1 => Ok(ScalarVariant::Boolean),
                        2 => Ok(ScalarVariant::OptionalInteger),
                        _ => Err(E::custom("unknown profile scalar variant index")),
                    }
                }
            }
            impl Visitor<'_> for ScalarVariantVisitor {
                type Value = ScalarVariant;
                fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    formatter.write_str("a profile scalar name or unsigned variant index")
                }
                fn visit_str<E: de::Error>(self, value: &str) -> Result<ScalarVariant, E> {
                    match value {
                        "integer" => Ok(ScalarVariant::Integer),
                        "boolean" => Ok(ScalarVariant::Boolean),
                        "optional_integer" => Ok(ScalarVariant::OptionalInteger),
                        _ => Err(E::custom("unknown profile scalar tag")),
                    }
                }
                fn visit_u8<E: de::Error>(self, value: u8) -> Result<ScalarVariant, E> {
                    Self::from_index(value.into())
                }
                fn visit_u16<E: de::Error>(self, value: u16) -> Result<ScalarVariant, E> {
                    Self::from_index(value.into())
                }
                fn visit_u32<E: de::Error>(self, value: u32) -> Result<ScalarVariant, E> {
                    Self::from_index(value.into())
                }
                fn visit_u64<E: de::Error>(self, value: u64) -> Result<ScalarVariant, E> {
                    Self::from_index(value.into())
                }
                fn visit_u128<E: de::Error>(self, value: u128) -> Result<ScalarVariant, E> {
                    Self::from_index(value)
                }
            }
            deserializer.deserialize_identifier(ScalarVariantVisitor)
        }
    }

    struct ProfileScalarSeed<'a> {
        budget: &'a mut DecimalByteBudget,
    }
    impl<'de> DeserializeSeed<'de> for ProfileScalarSeed<'_> {
        type Value = ProfileScalar;
        fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: Deserializer<'de>,
        {
            struct ScalarVisitor<'a> {
                budget: &'a mut DecimalByteBudget,
            }
            impl<'de> Visitor<'de> for ScalarVisitor<'_> {
                type Value = ProfileScalar;
                fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    formatter.write_str("one externally tagged profile scalar")
                }
                fn visit_enum<A>(self, data: A) -> Result<Self::Value, A::Error>
                where
                    A: EnumAccess<'de>,
                {
                    let (variant, access) = data.variant::<ScalarVariant>()?;
                    match variant {
                        ScalarVariant::Integer => access
                            .newtype_variant_seed(I128Seed {
                                budget: self.budget,
                            })
                            .map(ProfileScalar::Integer),
                        ScalarVariant::Boolean => {
                            access.newtype_variant::<bool>().map(ProfileScalar::Boolean)
                        }
                        ScalarVariant::OptionalInteger => access
                            .newtype_variant_seed(OptionalI128Seed {
                                budget: self.budget,
                            })
                            .map(ProfileScalar::OptionalInteger),
                    }
                }
            }
            deserializer.deserialize_enum(
                "ProfileScalar",
                &["integer", "boolean", "optional_integer"],
                ScalarVisitor {
                    budget: self.budget,
                },
            )
        }
    }

    impl Serialize for ProfileScalar {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            match self {
                Self::Integer(value) => serializer.serialize_newtype_variant(
                    "ProfileScalar",
                    0,
                    "integer",
                    &I128Text(*value),
                ),
                Self::Boolean(value) => {
                    serializer.serialize_newtype_variant("ProfileScalar", 1, "boolean", value)
                }
                Self::OptionalInteger(value) => serializer.serialize_newtype_variant(
                    "ProfileScalar",
                    2,
                    "optional_integer",
                    &OptionalI128(*value),
                ),
            }
        }
    }

    impl<'de> Deserialize<'de> for ProfileScalar {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: Deserializer<'de>,
        {
            let mut budget = DecimalByteBudget::new();
            ProfileScalarSeed {
                budget: &mut budget,
            }
            .deserialize(deserializer)
        }
    }

    pub(super) struct ProfileValuesSeed<'a> {
        pub(super) budget: &'a mut DecimalByteBudget,
    }
    impl<'de> DeserializeSeed<'de> for ProfileValuesSeed<'_> {
        type Value = Vec<ProfileScalar>;
        fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: Deserializer<'de>,
        {
            struct ValuesVisitor<'a> {
                budget: &'a mut DecimalByteBudget,
            }
            impl<'de> Visitor<'de> for ValuesVisitor<'_> {
                type Value = Vec<ProfileScalar>;
                fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    formatter.write_str("a sequence of one through eight profile scalars")
                }
                fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
                where
                    A: SeqAccess<'de>,
                {
                    let mut values = Vec::new();
                    while values.len() < MAX_PROFILE_VALUES {
                        values.try_reserve(1).map_err(|_| {
                            de::Error::custom("unable to reserve bounded profile scalar values")
                        })?;
                        match sequence.next_element_seed(ProfileScalarSeed {
                            budget: self.budget,
                        })? {
                            Some(value) => values.push(value),
                            None => return Ok(values),
                        }
                    }
                    reject_extra(
                        &mut sequence,
                        "profile outcome exceeds the eight-scalar limit",
                    )?;
                    Ok(values)
                }
            }
            deserializer.deserialize_seq(ValuesVisitor {
                budget: self.budget,
            })
        }
    }

    field_enum!(ProfileOutcomeField { Version => "version", Values => "values" });

    impl Serialize for ProfileOutcome {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            let values = self.values();
            if values.is_empty() || values.len() > MAX_PROFILE_VALUES {
                return Err(serde::ser::Error::custom(
                    "profile outcome must contain one through eight scalars",
                ));
            }
            let mut budget = DecimalByteBudget::new();
            for value in values {
                if let ProfileScalar::Integer(integer)
                | ProfileScalar::OptionalInteger(Some(integer)) = value
                {
                    budget
                        .charge(i128_decimal_len(*integer))
                        .map_err(serde::ser::Error::custom)?;
                }
            }
            let mut object = serializer.serialize_struct("ProfileOutcome", 2)?;
            object.serialize_field("version", &CONCRETE_VERSION)?;
            object.serialize_field("values", &ProfileValues(values))?;
            object.end()
        }
    }

    struct ProfileValues<'a>(&'a [ProfileScalar]);
    impl Serialize for ProfileValues<'_> {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            let mut sequence = serializer.serialize_seq(Some(self.0.len()))?;
            for value in self.0 {
                sequence.serialize_element(value)?;
            }
            sequence.end()
        }
    }

    impl<'de> Deserialize<'de> for ProfileOutcome {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: Deserializer<'de>,
        {
            struct OutcomeVisitor<'a> {
                budget: &'a mut DecimalByteBudget,
            }
            impl<'de> Visitor<'de> for OutcomeVisitor<'_> {
                type Value = ProfileOutcome;
                fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    formatter.write_str("a versioned ordered profile outcome")
                }
                fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
                where
                    A: MapAccess<'de>,
                {
                    let mut version = None;
                    let mut values = None;
                    while let Some(field) = map.next_key::<ProfileOutcomeField>()? {
                        match field {
                            ProfileOutcomeField::Version => {
                                set_once(&mut version, map.next_value()?, "version")?
                            }
                            ProfileOutcomeField::Values => {
                                if values.is_some() {
                                    return Err(de::Error::duplicate_field("values"));
                                }
                                values = Some(map.next_value_seed(ProfileValuesSeed {
                                    budget: self.budget,
                                })?);
                            }
                        }
                    }
                    finish_profile_outcome::<A::Error>(version, values)
                }
                fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
                where
                    A: SeqAccess<'de>,
                {
                    let version = sequence.next_element::<u16>()?;
                    let values = sequence.next_element_seed(ProfileValuesSeed {
                        budget: self.budget,
                    })?;
                    reject_extra(&mut sequence, "profile outcome has extra positional fields")?;
                    finish_profile_outcome::<A::Error>(version, values)
                }
            }
            let mut budget = DecimalByteBudget::new();
            deserializer.deserialize_struct(
                "ProfileOutcome",
                &["version", "values"],
                OutcomeVisitor {
                    budget: &mut budget,
                },
            )
        }
    }

    fn finish_profile_outcome<E: de::Error>(
        version: Option<u16>,
        values: Option<Vec<ProfileScalar>>,
    ) -> Result<ProfileOutcome, E> {
        check_version(version.ok_or_else(|| E::missing_field("version"))?)?;
        let values = values.ok_or_else(|| E::missing_field("values"))?;
        crate::probability::fdn_profile::profile_outcome_from_serde_values(&values)
            .ok_or_else(|| E::custom("profile outcome must contain one through eight scalars"))
    }

    type Joint = [[ExactProbability; 8]; 3];
    type TierMasses = [ExactProbability; 8];

    struct FractionSequenceSeed<'a> {
        budget: &'a mut DecimalByteBudget,
        length: usize,
    }
    impl<'de> DeserializeSeed<'de> for FractionSequenceSeed<'_> {
        type Value = Vec<BigRational>;
        fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: Deserializer<'de>,
        {
            struct FractionsVisitor<'a> {
                budget: &'a mut DecimalByteBudget,
                length: usize,
            }
            impl<'de> Visitor<'de> for FractionsVisitor<'_> {
                type Value = Vec<BigRational>;
                fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    write!(formatter, "a sequence of exactly {} fractions", self.length)
                }
                fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
                where
                    A: SeqAccess<'de>,
                {
                    let mut values = Vec::new();
                    values.try_reserve_exact(self.length).map_err(|_| {
                        de::Error::custom("unable to reserve fixed probability fractions")
                    })?;
                    for index in 0..self.length {
                        let value = sequence
                            .next_element_seed(FractionSeed {
                                budget: self.budget,
                            })?
                            .ok_or_else(|| de::Error::invalid_length(index, &self))?;
                        values.push(value);
                    }
                    reject_extra(&mut sequence, "fixed fraction sequence has extra elements")?;
                    Ok(values)
                }
            }
            deserializer.deserialize_seq(FractionsVisitor {
                budget: self.budget,
                length: self.length,
            })
        }
    }

    struct JointSeed<'a> {
        budget: &'a mut DecimalByteBudget,
    }
    impl<'de> DeserializeSeed<'de> for JointSeed<'_> {
        type Value = Joint;
        fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: Deserializer<'de>,
        {
            struct JointVisitor<'a> {
                budget: &'a mut DecimalByteBudget,
            }
            impl<'de> Visitor<'de> for JointVisitor<'_> {
                type Value = Joint;
                fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    formatter.write_str("a 3 by 8 joint fraction array")
                }
                fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
                where
                    A: SeqAccess<'de>,
                {
                    let mut rows = Vec::new();
                    rows.try_reserve_exact(3).map_err(|_| {
                        de::Error::custom("unable to reserve fixed joint fraction rows")
                    })?;
                    for index in 0..3 {
                        let row = sequence
                            .next_element_seed(FractionSequenceSeed {
                                budget: self.budget,
                                length: 8,
                            })?
                            .ok_or_else(|| de::Error::invalid_length(index, &self))?;
                        let row: TierMasses = row.try_into().map_err(|_| {
                            de::Error::custom("joint row must contain eight fractions")
                        })?;
                        rows.push(row);
                    }
                    reject_extra(&mut sequence, "joint fraction array has extra rows")?;
                    let mut rows = rows.into_iter();
                    let first = rows
                        .next()
                        .ok_or_else(|| de::Error::custom("joint array must contain three rows"))?;
                    let second = rows
                        .next()
                        .ok_or_else(|| de::Error::custom("joint array must contain three rows"))?;
                    let third = rows
                        .next()
                        .ok_or_else(|| de::Error::custom("joint array must contain three rows"))?;
                    Ok([first, second, third])
                }
            }
            deserializer.deserialize_seq(JointVisitor {
                budget: self.budget,
            })
        }
    }

    struct TierMassesSeed<'a> {
        budget: &'a mut DecimalByteBudget,
    }
    impl<'de> DeserializeSeed<'de> for TierMassesSeed<'_> {
        type Value = TierMasses;
        fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: Deserializer<'de>,
        {
            let values = FractionSequenceSeed {
                budget: self.budget,
                length: 8,
            }
            .deserialize(deserializer)?;
            values
                .try_into()
                .map_err(|_| de::Error::custom("tier masses must contain eight fractions"))
        }
    }

    struct JointSerialize<'a>(&'a Joint);
    impl Serialize for JointSerialize<'_> {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            let mut sequence = serializer.serialize_seq(Some(3))?;
            for row in &self.0[..] {
                sequence.serialize_element(&FractionRowSerialize(row))?;
            }
            sequence.end()
        }
    }

    struct FractionRowSerialize<'a>(&'a [ExactProbability]);
    impl Serialize for FractionRowSerialize<'_> {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            let mut sequence = serializer.serialize_seq(Some(self.0.len()))?;
            for fraction in self.0 {
                sequence.serialize_element(&FractionSerialize(fraction))?;
            }
            sequence.end()
        }
    }

    struct TierMassesSerialize<'a>(&'a TierMasses);
    impl Serialize for TierMassesSerialize<'_> {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            FractionRowSerialize(self.0).serialize(serializer)
        }
    }

    fn validate_and_charge_fraction(
        fraction: &BigRational,
        budget: &mut DecimalByteBudget,
    ) -> Result<(), &'static str> {
        let bytes = validate_fraction(fraction)?;
        budget.charge(bytes)
    }

    impl Serialize for FourFaam6Statistics {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            self.validate_serde_state()
                .map_err(serde::ser::Error::custom)?;
            let (joint, initial, failure, expected_direct, expected_saving_throw, usage) =
                self.serde_parts();
            let mut budget = DecimalByteBudget::new();
            for row in joint {
                for mass in row {
                    validate_and_charge_fraction(mass, &mut budget)
                        .map_err(serde::ser::Error::custom)?;
                }
            }
            for mass in initial {
                validate_and_charge_fraction(mass, &mut budget)
                    .map_err(serde::ser::Error::custom)?;
            }
            validate_and_charge_fraction(failure, &mut budget)
                .map_err(serde::ser::Error::custom)?;
            validate_and_charge_fraction(expected_direct, &mut budget)
                .map_err(serde::ser::Error::custom)?;
            validate_and_charge_fraction(expected_saving_throw, &mut budget)
                .map_err(serde::ser::Error::custom)?;

            let mut object = serializer.serialize_struct("FourFaam6Statistics", 7)?;
            object.serialize_field("version", &CONCRETE_VERSION)?;
            object.serialize_field("joint", &JointSerialize(joint))?;
            object.serialize_field("initial", &TierMassesSerialize(initial))?;
            object.serialize_field("failure_mass", &FractionSerialize(failure))?;
            object.serialize_field(
                "expected_direct_percentage",
                &FractionSerialize(expected_direct),
            )?;
            object.serialize_field(
                "expected_saving_throw_percentage",
                &FractionSerialize(expected_saving_throw),
            )?;
            object.serialize_field("usage", &usage)?;
            object.end()
        }
    }

    field_enum!(StatisticsField {
        Version => "version",
        Joint => "joint",
        Initial => "initial",
        FailureMass => "failure_mass",
        ExpectedDirectPercentage => "expected_direct_percentage",
        ExpectedSavingThrowPercentage => "expected_saving_throw_percentage",
        Usage => "usage"
    });

    impl<'de> Deserialize<'de> for FourFaam6Statistics {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: Deserializer<'de>,
        {
            struct StatisticsVisitor<'a> {
                budget: &'a mut DecimalByteBudget,
            }
            impl<'de> Visitor<'de> for StatisticsVisitor<'_> {
                type Value = FourFaam6Statistics;
                fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    formatter.write_str("versioned concrete 4Faam6 probability statistics")
                }
                fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
                where
                    A: MapAccess<'de>,
                {
                    let mut version = None;
                    let mut joint = None;
                    let mut initial = None;
                    let mut failure_mass = None;
                    let mut expected_direct = None;
                    let mut expected_saving_throw = None;
                    let mut usage = None;
                    while let Some(field) = map.next_key::<StatisticsField>()? {
                        match field {
                            StatisticsField::Version => {
                                set_once(&mut version, map.next_value()?, "version")?
                            }
                            StatisticsField::Joint => {
                                if joint.is_some() {
                                    return Err(de::Error::duplicate_field("joint"));
                                }
                                joint = Some(map.next_value_seed(JointSeed {
                                    budget: self.budget,
                                })?);
                            }
                            StatisticsField::Initial => {
                                if initial.is_some() {
                                    return Err(de::Error::duplicate_field("initial"));
                                }
                                initial = Some(map.next_value_seed(TierMassesSeed {
                                    budget: self.budget,
                                })?);
                            }
                            StatisticsField::FailureMass => {
                                if failure_mass.is_some() {
                                    return Err(de::Error::duplicate_field("failure_mass"));
                                }
                                failure_mass = Some(map.next_value_seed(FractionSeed {
                                    budget: self.budget,
                                })?);
                            }
                            StatisticsField::ExpectedDirectPercentage => {
                                if expected_direct.is_some() {
                                    return Err(de::Error::duplicate_field(
                                        "expected_direct_percentage",
                                    ));
                                }
                                expected_direct = Some(map.next_value_seed(FractionSeed {
                                    budget: self.budget,
                                })?);
                            }
                            StatisticsField::ExpectedSavingThrowPercentage => {
                                if expected_saving_throw.is_some() {
                                    return Err(de::Error::duplicate_field(
                                        "expected_saving_throw_percentage",
                                    ));
                                }
                                expected_saving_throw =
                                    Some(map.next_value_seed(FractionSeed {
                                        budget: self.budget,
                                    })?);
                            }
                            StatisticsField::Usage => {
                                set_once(&mut usage, map.next_value()?, "usage")?
                            }
                        }
                    }
                    finish_statistics::<A::Error>(
                        version,
                        joint,
                        initial,
                        failure_mass,
                        expected_direct,
                        expected_saving_throw,
                        usage,
                    )
                }
                fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
                where
                    A: SeqAccess<'de>,
                {
                    let version = sequence.next_element::<u16>()?;
                    let joint = sequence.next_element_seed(JointSeed {
                        budget: self.budget,
                    })?;
                    let initial = sequence.next_element_seed(TierMassesSeed {
                        budget: self.budget,
                    })?;
                    let failure_mass = sequence.next_element_seed(FractionSeed {
                        budget: self.budget,
                    })?;
                    let expected_direct = sequence.next_element_seed(FractionSeed {
                        budget: self.budget,
                    })?;
                    let expected_saving_throw = sequence.next_element_seed(FractionSeed {
                        budget: self.budget,
                    })?;
                    let usage = sequence.next_element::<ProbabilityUsage>()?;
                    reject_extra(
                        &mut sequence,
                        "4Faam6 statistics have extra positional fields",
                    )?;
                    finish_statistics::<A::Error>(
                        version,
                        joint,
                        initial,
                        failure_mass,
                        expected_direct,
                        expected_saving_throw,
                        usage,
                    )
                }
            }
            let mut budget = DecimalByteBudget::new();
            deserializer.deserialize_struct(
                "FourFaam6Statistics",
                &[
                    "version",
                    "joint",
                    "initial",
                    "failure_mass",
                    "expected_direct_percentage",
                    "expected_saving_throw_percentage",
                    "usage",
                ],
                StatisticsVisitor {
                    budget: &mut budget,
                },
            )
        }
    }

    fn finish_statistics<E: de::Error>(
        version: Option<u16>,
        joint: Option<Joint>,
        initial: Option<TierMasses>,
        failure_mass: Option<ExactProbability>,
        expected_direct: Option<BigRational>,
        expected_saving_throw: Option<BigRational>,
        usage: Option<ProbabilityUsage>,
    ) -> Result<FourFaam6Statistics, E> {
        check_version(version.ok_or_else(|| E::missing_field("version"))?)?;
        FourFaam6Statistics::from_serde_parts(
            joint.ok_or_else(|| E::missing_field("joint"))?,
            initial.ok_or_else(|| E::missing_field("initial"))?,
            failure_mass.ok_or_else(|| E::missing_field("failure_mass"))?,
            expected_direct.ok_or_else(|| E::missing_field("expected_direct_percentage"))?,
            expected_saving_throw
                .ok_or_else(|| E::missing_field("expected_saving_throw_percentage"))?,
            usage.ok_or_else(|| E::missing_field("usage"))?,
        )
        .map_err(E::custom)
    }
}

#[cfg(all(test, feature = "expressions"))]
mod tests {
    use alloc::string::ToString;

    use super::{DecimalByteBudget, expressions::ProfileValuesSeed};
    use core::cell::Cell;
    use serde::de::{DeserializeSeed, SeqAccess};

    #[test]
    fn profile_value_cap_rejects_an_extra_payload_before_decoding_it() {
        struct PayloadDeserializer<'a>(&'a Cell<bool>);
        impl<'de> serde::Deserializer<'de> for PayloadDeserializer<'_> {
            type Error = serde_json::Error;
            fn deserialize_any<V>(self, _visitor: V) -> Result<V::Value, Self::Error>
            where
                V: serde::de::Visitor<'de>,
            {
                self.0.set(true);
                Err(serde::de::Error::custom(
                    "excess profile scalar was decoded",
                ))
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes
                byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct map struct
                enum identifier ignored_any
            }
        }

        struct ValuesDeserializer<'a> {
            index: usize,
            payload_touched: &'a Cell<bool>,
        }
        impl<'de> serde::Deserializer<'de> for ValuesDeserializer<'_> {
            type Error = serde_json::Error;
            fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
            where
                V: serde::de::Visitor<'de>,
            {
                self.deserialize_seq(visitor)
            }
            fn deserialize_seq<V>(self, visitor: V) -> Result<V::Value, Self::Error>
            where
                V: serde::de::Visitor<'de>,
            {
                visitor.visit_seq(self)
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes
                byte_buf option unit unit_struct newtype_struct tuple tuple_struct map struct
                enum identifier ignored_any
            }
        }
        impl<'de> SeqAccess<'de> for ValuesDeserializer<'_> {
            type Error = serde_json::Error;
            fn next_element_seed<S>(&mut self, seed: S) -> Result<Option<S::Value>, Self::Error>
            where
                S: DeserializeSeed<'de>,
            {
                if self.index == 8 {
                    self.index += 1;
                    return seed
                        .deserialize(PayloadDeserializer(self.payload_touched))
                        .map(Some);
                }
                if self.index > 8 {
                    return Ok(None);
                }
                self.index += 1;
                seed.deserialize(serde_json::json!({"integer": "0"}))
                    .map(Some)
            }
            fn size_hint(&self) -> Option<usize> {
                Some(usize::MAX)
            }
        }

        let payload_touched = Cell::new(false);
        let error = ProfileValuesSeed {
            budget: &mut DecimalByteBudget::new(),
        }
        .deserialize(ValuesDeserializer {
            index: 0,
            payload_touched: &payload_touched,
        })
        .unwrap_err();
        assert!(error.to_string().contains("eight-scalar limit"));
        assert!(!payload_touched.get());
    }
}
