//! Stable, bounded Serde contract for immutable validated FDN profiles.
//!
//! The caller-owned profile version is data inside the identity. The separate
//! `profile_ir_version` identifies this engine-owned wire representation.
//! Deserialization rebuilds every slot through `ProfileBuilder`; inferred
//! types, list shapes, and aggregate sample counts are never trusted from wire.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use core::marker::PhantomData;
use serde::de::{
    self, Deserialize, DeserializeSeed, Deserializer, EnumAccess, MapAccess, SeqAccess,
    VariantAccess, Visitor,
};
use serde::ser::{Serialize, SerializeSeq, SerializeStruct, Serializer};

use super::definition::{
    DecisionCase, DerivedId, InputId, InputType, IntegerComparison, PreflightLimits, Profile,
    ProfileBuilder, ProfileIdentity, ProfileLimits, PureOperation, SampleId, ValueRef,
};
use super::error::ProfileError;
use crate::fdn::{Expression, PoolFaces, ScalarNode};

/// Stable engine-owned version for the serialized generic profile IR envelope.
///
/// This is deliberately separate from [`ProfileIdentity::version`], which is
/// arbitrary caller-owned definition version data.
pub const PROFILE_IR_VERSION: u16 = 1;

/// Maximum aggregate units retained from one profile definition on the wire.
///
/// One unit is charged for each declaration, decision case, priority index,
/// and embedded expression AST entry (including custom faces, modifiers and
/// function arguments). Each nested collection is also independently bounded,
/// and declaration categories cannot exceed the profile v1 hard ceilings.
pub const MAX_SERDE_PROFILE_UNITS: usize = 1_000_000;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireProfileLimits {
    max_inputs: u32,
    max_samples: u32,
    max_derived: u32,
    max_outputs: u32,
    max_list_length: u64,
    max_sample_values: u64,
    max_input_list_values: u64,
    max_work_units: u64,
}

impl From<ProfileLimits> for WireProfileLimits {
    fn from(value: ProfileLimits) -> Self {
        Self {
            max_inputs: value.max_inputs(),
            max_samples: value.max_samples(),
            max_derived: value.max_derived(),
            max_outputs: value.max_outputs(),
            max_list_length: value.max_list_length(),
            max_sample_values: value.max_sample_values(),
            max_input_list_values: value.max_input_list_values(),
            max_work_units: value.max_work_units(),
        }
    }
}

impl WireProfileLimits {
    fn validated(self) -> Result<ProfileLimits, ProfileError> {
        ProfileLimits::new(
            self.max_inputs,
            self.max_samples,
            self.max_derived,
            self.max_outputs,
            self.max_list_length,
            self.max_sample_values,
            self.max_input_list_values,
            self.max_work_units,
        )
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WirePreflightLimits {
    max_sample_values: u64,
    max_input_list_values: u64,
    max_work_units: u64,
}

impl From<PreflightLimits> for WirePreflightLimits {
    fn from(value: PreflightLimits) -> Self {
        Self {
            max_sample_values: value.max_sample_values(),
            max_input_list_values: value.max_input_list_values(),
            max_work_units: value.max_work_units(),
        }
    }
}

impl WirePreflightLimits {
    fn validated(self) -> Result<PreflightLimits, ProfileError> {
        PreflightLimits::new(
            self.max_sample_values,
            self.max_input_list_values,
            self.max_work_units,
        )
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireIdentity {
    #[serde(deserialize_with = "deserialize_identity_part")]
    namespace: String,
    #[serde(deserialize_with = "deserialize_identity_part")]
    identifier: String,
    version: u32,
}

impl WireIdentity {
    fn validated(self) -> Result<ProfileIdentity, ProfileError> {
        ProfileIdentity::new(self.namespace, self.identifier, self.version)
    }
}

#[derive(serde::Serialize)]
struct IdentityRef<'a> {
    namespace: &'a str,
    identifier: &'a str,
    version: u32,
}

impl<'a> From<&'a ProfileIdentity> for IdentityRef<'a> {
    fn from(identity: &'a ProfileIdentity) -> Self {
        Self {
            namespace: identity.namespace(),
            identifier: identity.identifier(),
            version: identity.version().get(),
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum WireInputType {
    Integer,
    IntegerList { max_len: u64 },
    Boolean,
    OptionalInteger,
    OptionalIntegerRange { must_contain_zero: bool },
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireInputTypeKind {
    Integer,
    IntegerList,
    Boolean,
    OptionalInteger,
    OptionalIntegerRange,
}

#[derive(serde::Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum WireInputTypeField {
    Type,
    MaxLen,
    MustContainZero,
}

struct WireInputTypeVisitor;

impl<'de> Visitor<'de> for WireInputTypeVisitor {
    type Value = WireInputType;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a type-tagged FDN profile input type")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut kind = None;
        let mut max_len = None;
        let mut must_contain_zero = None;
        while let Some(field) = map.next_key::<WireInputTypeField>()? {
            match field {
                WireInputTypeField::Type => {
                    if kind.is_some() {
                        return Err(de::Error::duplicate_field("type"));
                    }
                    kind = Some(map.next_value::<WireInputTypeKind>()?);
                }
                WireInputTypeField::MaxLen => {
                    if max_len.is_some() {
                        return Err(de::Error::duplicate_field("max_len"));
                    }
                    max_len = Some(map.next_value::<u64>()?);
                }
                WireInputTypeField::MustContainZero => {
                    if must_contain_zero.is_some() {
                        return Err(de::Error::duplicate_field("must_contain_zero"));
                    }
                    must_contain_zero = Some(map.next_value::<bool>()?);
                }
            }
        }

        let kind = kind.ok_or_else(|| de::Error::missing_field("type"))?;
        let reject_unused = |present, message| {
            if present {
                Err(de::Error::custom(message))
            } else {
                Ok(())
            }
        };
        Ok(match kind {
            WireInputTypeKind::Integer => {
                reject_unused(max_len.is_some(), "max_len is not valid for integer")?;
                reject_unused(
                    must_contain_zero.is_some(),
                    "must_contain_zero is not valid for integer",
                )?;
                WireInputType::Integer
            }
            WireInputTypeKind::IntegerList => {
                reject_unused(
                    must_contain_zero.is_some(),
                    "must_contain_zero is not valid for integer_list",
                )?;
                WireInputType::IntegerList {
                    max_len: max_len.ok_or_else(|| de::Error::missing_field("max_len"))?,
                }
            }
            WireInputTypeKind::Boolean => {
                reject_unused(max_len.is_some(), "max_len is not valid for boolean")?;
                reject_unused(
                    must_contain_zero.is_some(),
                    "must_contain_zero is not valid for boolean",
                )?;
                WireInputType::Boolean
            }
            WireInputTypeKind::OptionalInteger => {
                reject_unused(
                    max_len.is_some(),
                    "max_len is not valid for optional_integer",
                )?;
                reject_unused(
                    must_contain_zero.is_some(),
                    "must_contain_zero is not valid for optional_integer",
                )?;
                WireInputType::OptionalInteger
            }
            WireInputTypeKind::OptionalIntegerRange => {
                reject_unused(
                    max_len.is_some(),
                    "max_len is not valid for optional_integer_range",
                )?;
                WireInputType::OptionalIntegerRange {
                    must_contain_zero: must_contain_zero
                        .ok_or_else(|| de::Error::missing_field("must_contain_zero"))?,
                }
            }
        })
    }
}

impl<'de> Deserialize<'de> for WireInputType {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(WireInputTypeVisitor)
    }
}

impl From<InputType> for WireInputType {
    fn from(value: InputType) -> Self {
        match value {
            InputType::Integer => Self::Integer,
            InputType::IntegerList { max_len } => Self::IntegerList { max_len },
            InputType::Boolean => Self::Boolean,
            InputType::OptionalInteger => Self::OptionalInteger,
            InputType::OptionalIntegerRange { must_contain_zero } => {
                Self::OptionalIntegerRange { must_contain_zero }
            }
        }
    }
}

impl From<WireInputType> for InputType {
    fn from(value: WireInputType) -> Self {
        match value {
            WireInputType::Integer => Self::Integer,
            WireInputType::IntegerList { max_len } => Self::IntegerList { max_len },
            WireInputType::Boolean => Self::Boolean,
            WireInputType::OptionalInteger => Self::OptionalInteger,
            WireInputType::OptionalIntegerRange { must_contain_zero } => {
                Self::OptionalIntegerRange { must_contain_zero }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum WireValueRef {
    Input { slot: u32 },
    SampleList { sample: u32 },
    SampleIndex { sample: u32, index: u64 },
    Derived { slot: u32 },
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireValueRefKind {
    Input,
    SampleList,
    SampleIndex,
    Derived,
}

#[derive(serde::Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum WireValueRefField {
    Type,
    Slot,
    Sample,
    Index,
}

struct WireValueRefVisitor;

impl<'de> Visitor<'de> for WireValueRefVisitor {
    type Value = WireValueRef;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a type-tagged FDN profile value reference")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut kind = None;
        let mut slot = None;
        let mut sample = None;
        let mut index = None;
        while let Some(field) = map.next_key::<WireValueRefField>()? {
            match field {
                WireValueRefField::Type => {
                    if kind.is_some() {
                        return Err(de::Error::duplicate_field("type"));
                    }
                    kind = Some(map.next_value::<WireValueRefKind>()?);
                }
                WireValueRefField::Slot => {
                    if slot.is_some() {
                        return Err(de::Error::duplicate_field("slot"));
                    }
                    slot = Some(map.next_value::<u32>()?);
                }
                WireValueRefField::Sample => {
                    if sample.is_some() {
                        return Err(de::Error::duplicate_field("sample"));
                    }
                    sample = Some(map.next_value::<u32>()?);
                }
                WireValueRefField::Index => {
                    if index.is_some() {
                        return Err(de::Error::duplicate_field("index"));
                    }
                    index = Some(map.next_value::<u64>()?);
                }
            }
        }

        let kind = kind.ok_or_else(|| de::Error::missing_field("type"))?;
        let reject_unused = |present, message| {
            if present {
                Err(de::Error::custom(message))
            } else {
                Ok(())
            }
        };
        Ok(match kind {
            WireValueRefKind::Input => {
                reject_unused(sample.is_some(), "sample is not valid for input")?;
                reject_unused(index.is_some(), "index is not valid for input")?;
                WireValueRef::Input {
                    slot: slot.ok_or_else(|| de::Error::missing_field("slot"))?,
                }
            }
            WireValueRefKind::SampleList => {
                reject_unused(slot.is_some(), "slot is not valid for sample_list")?;
                reject_unused(index.is_some(), "index is not valid for sample_list")?;
                WireValueRef::SampleList {
                    sample: sample.ok_or_else(|| de::Error::missing_field("sample"))?,
                }
            }
            WireValueRefKind::SampleIndex => {
                reject_unused(slot.is_some(), "slot is not valid for sample_index")?;
                WireValueRef::SampleIndex {
                    sample: sample.ok_or_else(|| de::Error::missing_field("sample"))?,
                    index: index.ok_or_else(|| de::Error::missing_field("index"))?,
                }
            }
            WireValueRefKind::Derived => {
                reject_unused(sample.is_some(), "sample is not valid for derived")?;
                reject_unused(index.is_some(), "index is not valid for derived")?;
                WireValueRef::Derived {
                    slot: slot.ok_or_else(|| de::Error::missing_field("slot"))?,
                }
            }
        })
    }
}

impl<'de> Deserialize<'de> for WireValueRef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(WireValueRefVisitor)
    }
}

impl From<ValueRef> for WireValueRef {
    fn from(value: ValueRef) -> Self {
        match value {
            ValueRef::Input(id) => Self::Input { slot: id.index() },
            ValueRef::SampleList(id) => Self::SampleList { sample: id.index() },
            ValueRef::SampleIndex { sample, index } => Self::SampleIndex {
                sample: sample.index(),
                index,
            },
            ValueRef::Derived(id) => Self::Derived { slot: id.index() },
        }
    }
}

impl WireValueRef {
    fn resolve(
        self,
        inputs: &[InputId],
        samples: &[SampleId],
        derived: &[DerivedId],
    ) -> Result<ValueRef, DecodeError> {
        let invalid = || DecodeError::Invalid("profile reference names an undeclared slot");
        match self {
            Self::Input { slot } => inputs
                .get(slot as usize)
                .copied()
                .map(ValueRef::Input)
                .ok_or_else(invalid),
            Self::SampleList { sample } => samples
                .get(sample as usize)
                .copied()
                .map(ValueRef::SampleList)
                .ok_or_else(invalid),
            Self::SampleIndex { sample, index } => samples
                .get(sample as usize)
                .copied()
                .map(|sample| ValueRef::SampleIndex { sample, index })
                .ok_or_else(invalid),
            Self::Derived { slot } => derived
                .get(slot as usize)
                .copied()
                .map(ValueRef::Derived)
                .ok_or_else(invalid),
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireDecisionCase {
    condition: WireValueRef,
    result: WireValueRef,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireComparison {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl From<IntegerComparison> for WireComparison {
    fn from(value: IntegerComparison) -> Self {
        match value {
            IntegerComparison::Equal => Self::Equal,
            IntegerComparison::NotEqual => Self::NotEqual,
            IntegerComparison::Less => Self::Less,
            IntegerComparison::LessOrEqual => Self::LessOrEqual,
            IntegerComparison::Greater => Self::Greater,
            IntegerComparison::GreaterOrEqual => Self::GreaterOrEqual,
        }
    }
}

impl From<WireComparison> for IntegerComparison {
    fn from(value: WireComparison) -> Self {
        match value {
            WireComparison::Equal => Self::Equal,
            WireComparison::NotEqual => Self::NotEqual,
            WireComparison::Less => Self::Less,
            WireComparison::LessOrEqual => Self::LessOrEqual,
            WireComparison::Greater => Self::Greater,
            WireComparison::GreaterOrEqual => Self::GreaterOrEqual,
        }
    }
}

#[derive(Debug)]
enum WireOperation {
    Sum {
        values: WireValueRef,
    },
    Index {
        values: WireValueRef,
        index: u64,
    },
    Add {
        left: WireValueRef,
        right: WireValueRef,
    },
    Subtract {
        left: WireValueRef,
        right: WireValueRef,
    },
    Multiply {
        left: WireValueRef,
        right: WireValueRef,
    },
    Sign {
        value: WireValueRef,
    },
    Absolute {
        value: WireValueRef,
    },
    Compare {
        left: WireValueRef,
        comparison: WireComparison,
        right: WireValueRef,
    },
    InInclusiveRange {
        value: WireValueRef,
        lower: WireValueRef,
        upper: WireValueRef,
    },
    Clamp {
        value: WireValueRef,
        lower: WireValueRef,
        upper: WireValueRef,
    },
    ClampOptionalRange {
        value: WireValueRef,
        range: WireValueRef,
    },
    BooleanNot {
        value: WireValueRef,
    },
    BooleanAnd {
        left: WireValueRef,
        right: WireValueRef,
    },
    BooleanOr {
        left: WireValueRef,
        right: WireValueRef,
    },
    OptionalIntegerIsSome {
        value: WireValueRef,
    },
    OptionalIntegerExtract {
        value: WireValueRef,
    },
    OptionalIntegerOr {
        value: WireValueRef,
        fallback: WireValueRef,
    },
    Decision {
        cases: Vec<WireDecisionCase>,
        fallback: WireValueRef,
    },
    UniqueFrequency {
        values: WireValueRef,
        minimum: u64,
    },
    FirstMaximum {
        values: WireValueRef,
        priority_indices: Vec<u32>,
    },
}

macro_rules! operation_payload {
    ($name:ident { $($field:ident: $field_type:ty),+ $(,)? }) => {
        #[derive(Debug, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct $name { $($field: $field_type),+ }
    };
}

operation_payload!(SumPayload {
    values: WireValueRef
});
operation_payload!(IndexPayload {
    values: WireValueRef,
    index: u64
});
operation_payload!(AddPayload {
    left: WireValueRef,
    right: WireValueRef
});
operation_payload!(SubtractPayload {
    left: WireValueRef,
    right: WireValueRef
});
operation_payload!(MultiplyPayload {
    left: WireValueRef,
    right: WireValueRef
});
operation_payload!(SignPayload {
    value: WireValueRef
});
operation_payload!(AbsolutePayload {
    value: WireValueRef
});
operation_payload!(ComparePayload {
    left: WireValueRef,
    comparison: WireComparison,
    right: WireValueRef
});
operation_payload!(InInclusiveRangePayload {
    value: WireValueRef,
    lower: WireValueRef,
    upper: WireValueRef
});
operation_payload!(ClampPayload {
    value: WireValueRef,
    lower: WireValueRef,
    upper: WireValueRef
});
operation_payload!(ClampOptionalRangePayload {
    value: WireValueRef,
    range: WireValueRef
});
operation_payload!(BooleanNotPayload {
    value: WireValueRef
});
operation_payload!(BooleanAndPayload {
    left: WireValueRef,
    right: WireValueRef
});
operation_payload!(BooleanOrPayload {
    left: WireValueRef,
    right: WireValueRef
});
operation_payload!(OptionalIntegerIsSomePayload {
    value: WireValueRef
});
operation_payload!(OptionalIntegerExtractPayload {
    value: WireValueRef
});
operation_payload!(OptionalIntegerOrPayload {
    value: WireValueRef,
    fallback: WireValueRef
});
operation_payload!(UniqueFrequencyPayload {
    values: WireValueRef,
    minimum: u64
});

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireOperationKind {
    Sum,
    Index,
    Add,
    Subtract,
    Multiply,
    Sign,
    Absolute,
    Compare,
    InInclusiveRange,
    Clamp,
    ClampOptionalRange,
    BooleanNot,
    BooleanAnd,
    BooleanOr,
    OptionalIntegerIsSome,
    OptionalIntegerExtract,
    OptionalIntegerOr,
    Decision,
    UniqueFrequency,
    FirstMaximum,
}

const WIRE_OPERATION_VARIANTS: &[&str] = &[
    "sum",
    "index",
    "add",
    "subtract",
    "multiply",
    "sign",
    "absolute",
    "compare",
    "in_inclusive_range",
    "clamp",
    "clamp_optional_range",
    "boolean_not",
    "boolean_and",
    "boolean_or",
    "optional_integer_is_some",
    "optional_integer_extract",
    "optional_integer_or",
    "decision",
    "unique_frequency",
    "first_maximum",
];

struct BoundedVecSeed<T> {
    maximum: usize,
    marker: PhantomData<T>,
}

impl<T> BoundedVecSeed<T> {
    fn new(maximum: usize) -> Self {
        Self {
            maximum,
            marker: PhantomData,
        }
    }
}

impl<'de, T> DeserializeSeed<'de> for BoundedVecSeed<T>
where
    T: Deserialize<'de>,
{
    type Value = Vec<T>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_seq(BoundedVecVisitor::<T> {
            maximum: self.maximum,
            marker: PhantomData,
        })
    }
}

struct BoundedVecVisitor<T> {
    maximum: usize,
    marker: PhantomData<T>,
}

impl<'de, T> Visitor<'de> for BoundedVecVisitor<T>
where
    T: Deserialize<'de>,
{
    type Value = Vec<T>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "a bounded sequence of at most {} profile units",
            self.maximum
        )
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut values = Vec::new();
        loop {
            let remaining = self.maximum.saturating_sub(values.len());
            let Some(value) = sequence.next_element_seed(BoundedElementSeed::<T> {
                remaining,
                marker: PhantomData,
            })?
            else {
                break;
            };
            values
                .try_reserve(1)
                .map_err(|_| de::Error::custom("unable to reserve bounded FDN profile values"))?;
            values.push(value);
        }
        Ok(values)
    }
}

struct BoundedElementSeed<T> {
    remaining: usize,
    marker: PhantomData<T>,
}

impl<'de, T> DeserializeSeed<'de> for BoundedElementSeed<T>
where
    T: Deserialize<'de>,
{
    type Value = T;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        if self.remaining == 0 {
            return Err(de::Error::custom(
                "FDN profile exceeds its aggregate Serde structure limit",
            ));
        }
        T::deserialize(deserializer)
    }
}

struct DecisionPayload {
    cases: Vec<WireDecisionCase>,
    fallback: WireValueRef,
}

struct DecisionPayloadSeed {
    remaining: usize,
}

impl<'de> DeserializeSeed<'de> for DecisionPayloadSeed {
    type Value = DecisionPayload;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_struct(
            "DecisionOperation",
            &["cases", "fallback"],
            DecisionPayloadVisitor {
                remaining: self.remaining,
            },
        )
    }
}

struct DecisionPayloadVisitor {
    remaining: usize,
}

impl<'de> Visitor<'de> for DecisionPayloadVisitor {
    type Value = DecisionPayload;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a decision operation payload")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut cases = None;
        let mut fallback = None;
        while let Some(field) = map.next_key::<DecisionField>()? {
            match field {
                DecisionField::Cases => set_profile_once(
                    &mut cases,
                    map.next_value_seed(BoundedVecSeed::<WireDecisionCase>::new(self.remaining))?,
                    "cases",
                )?,
                DecisionField::Fallback => {
                    set_profile_once(&mut fallback, map.next_value()?, "fallback")?
                }
            }
        }
        Ok(DecisionPayload {
            cases: cases.ok_or_else(|| de::Error::missing_field("cases"))?,
            fallback: fallback.ok_or_else(|| de::Error::missing_field("fallback"))?,
        })
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let cases = sequence
            .next_element_seed(BoundedVecSeed::<WireDecisionCase>::new(self.remaining))?
            .ok_or_else(|| de::Error::invalid_length(0, &self))?;
        let fallback = sequence
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(1, &self))?;
        Ok(DecisionPayload { cases, fallback })
    }
}

#[derive(serde::Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum DecisionField {
    Cases,
    Fallback,
}

struct FirstMaximumPayload {
    values: WireValueRef,
    priority_indices: Vec<u32>,
}

struct FirstMaximumPayloadSeed {
    remaining: usize,
}

impl<'de> DeserializeSeed<'de> for FirstMaximumPayloadSeed {
    type Value = FirstMaximumPayload;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_struct(
            "FirstMaximumOperation",
            &["values", "priority_indices"],
            FirstMaximumPayloadVisitor {
                remaining: self.remaining,
            },
        )
    }
}

struct FirstMaximumPayloadVisitor {
    remaining: usize,
}

impl<'de> Visitor<'de> for FirstMaximumPayloadVisitor {
    type Value = FirstMaximumPayload;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a first-maximum operation payload")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut values = None;
        let mut priority_indices = None;
        while let Some(field) = map.next_key::<FirstMaximumField>()? {
            match field {
                FirstMaximumField::Values => {
                    set_profile_once(&mut values, map.next_value()?, "values")?
                }
                FirstMaximumField::PriorityIndices => set_profile_once(
                    &mut priority_indices,
                    map.next_value_seed(BoundedVecSeed::<u32>::new(
                        self.remaining.min(
                            usize::try_from(super::definition::MAX_PROFILE_LIST_LENGTH)
                                .expect("profile list ceiling fits usize"),
                        ),
                    ))?,
                    "priority_indices",
                )?,
            }
        }
        Ok(FirstMaximumPayload {
            values: values.ok_or_else(|| de::Error::missing_field("values"))?,
            priority_indices: priority_indices
                .ok_or_else(|| de::Error::missing_field("priority_indices"))?,
        })
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let values = sequence
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(0, &self))?;
        let priority_indices = sequence
            .next_element_seed(BoundedVecSeed::<u32>::new(
                self.remaining.min(
                    usize::try_from(super::definition::MAX_PROFILE_LIST_LENGTH)
                        .expect("profile list ceiling fits usize"),
                ),
            ))?
            .ok_or_else(|| de::Error::invalid_length(1, &self))?;
        Ok(FirstMaximumPayload {
            values,
            priority_indices,
        })
    }
}

#[derive(serde::Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum FirstMaximumField {
    Values,
    PriorityIndices,
}

struct OperationSeed {
    remaining: usize,
}

impl<'de> DeserializeSeed<'de> for OperationSeed {
    type Value = WireOperation;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_enum(
            "WireOperation",
            WIRE_OPERATION_VARIANTS,
            OperationVisitor {
                remaining: self.remaining,
            },
        )
    }
}

struct OperationVisitor {
    remaining: usize,
}

impl<'de> Visitor<'de> for OperationVisitor {
    type Value = WireOperation;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an externally tagged FDN profile operation")
    }

    fn visit_enum<A>(self, data: A) -> Result<Self::Value, A::Error>
    where
        A: EnumAccess<'de>,
    {
        let (kind, variant) = data.variant::<WireOperationKind>()?;
        Ok(match kind {
            WireOperationKind::Sum => {
                let p = variant.newtype_variant::<SumPayload>()?;
                WireOperation::Sum { values: p.values }
            }
            WireOperationKind::Index => {
                let p = variant.newtype_variant::<IndexPayload>()?;
                WireOperation::Index {
                    values: p.values,
                    index: p.index,
                }
            }
            WireOperationKind::Add => {
                let p = variant.newtype_variant::<AddPayload>()?;
                WireOperation::Add {
                    left: p.left,
                    right: p.right,
                }
            }
            WireOperationKind::Subtract => {
                let p = variant.newtype_variant::<SubtractPayload>()?;
                WireOperation::Subtract {
                    left: p.left,
                    right: p.right,
                }
            }
            WireOperationKind::Multiply => {
                let p = variant.newtype_variant::<MultiplyPayload>()?;
                WireOperation::Multiply {
                    left: p.left,
                    right: p.right,
                }
            }
            WireOperationKind::Sign => {
                let p = variant.newtype_variant::<SignPayload>()?;
                WireOperation::Sign { value: p.value }
            }
            WireOperationKind::Absolute => {
                let p = variant.newtype_variant::<AbsolutePayload>()?;
                WireOperation::Absolute { value: p.value }
            }
            WireOperationKind::Compare => {
                let p = variant.newtype_variant::<ComparePayload>()?;
                WireOperation::Compare {
                    left: p.left,
                    comparison: p.comparison,
                    right: p.right,
                }
            }
            WireOperationKind::InInclusiveRange => {
                let p = variant.newtype_variant::<InInclusiveRangePayload>()?;
                WireOperation::InInclusiveRange {
                    value: p.value,
                    lower: p.lower,
                    upper: p.upper,
                }
            }
            WireOperationKind::Clamp => {
                let p = variant.newtype_variant::<ClampPayload>()?;
                WireOperation::Clamp {
                    value: p.value,
                    lower: p.lower,
                    upper: p.upper,
                }
            }
            WireOperationKind::ClampOptionalRange => {
                let p = variant.newtype_variant::<ClampOptionalRangePayload>()?;
                WireOperation::ClampOptionalRange {
                    value: p.value,
                    range: p.range,
                }
            }
            WireOperationKind::BooleanNot => {
                let p = variant.newtype_variant::<BooleanNotPayload>()?;
                WireOperation::BooleanNot { value: p.value }
            }
            WireOperationKind::BooleanAnd => {
                let p = variant.newtype_variant::<BooleanAndPayload>()?;
                WireOperation::BooleanAnd {
                    left: p.left,
                    right: p.right,
                }
            }
            WireOperationKind::BooleanOr => {
                let p = variant.newtype_variant::<BooleanOrPayload>()?;
                WireOperation::BooleanOr {
                    left: p.left,
                    right: p.right,
                }
            }
            WireOperationKind::OptionalIntegerIsSome => {
                let p = variant.newtype_variant::<OptionalIntegerIsSomePayload>()?;
                WireOperation::OptionalIntegerIsSome { value: p.value }
            }
            WireOperationKind::OptionalIntegerExtract => {
                let p = variant.newtype_variant::<OptionalIntegerExtractPayload>()?;
                WireOperation::OptionalIntegerExtract { value: p.value }
            }
            WireOperationKind::OptionalIntegerOr => {
                let p = variant.newtype_variant::<OptionalIntegerOrPayload>()?;
                WireOperation::OptionalIntegerOr {
                    value: p.value,
                    fallback: p.fallback,
                }
            }
            WireOperationKind::Decision => {
                let p = variant.newtype_variant_seed(DecisionPayloadSeed {
                    remaining: self.remaining,
                })?;
                WireOperation::Decision {
                    cases: p.cases,
                    fallback: p.fallback,
                }
            }
            WireOperationKind::UniqueFrequency => {
                let p = variant.newtype_variant::<UniqueFrequencyPayload>()?;
                WireOperation::UniqueFrequency {
                    values: p.values,
                    minimum: p.minimum,
                }
            }
            WireOperationKind::FirstMaximum => {
                let p = variant.newtype_variant_seed(FirstMaximumPayloadSeed {
                    remaining: self.remaining,
                })?;
                WireOperation::FirstMaximum {
                    values: p.values,
                    priority_indices: p.priority_indices,
                }
            }
        })
    }
}

impl WireOperation {
    fn cost(&self) -> Result<usize, DecodeError> {
        match self {
            Self::Decision { cases, .. } => Ok(cases.len()),
            Self::FirstMaximum {
                priority_indices, ..
            } => Ok(priority_indices.len()),
            _ => Ok(0),
        }
    }

    fn resolve(
        self,
        inputs: &[InputId],
        samples: &[SampleId],
        derived: &[DerivedId],
    ) -> Result<PureOperation, DecodeError> {
        let reference = |value: WireValueRef| value.resolve(inputs, samples, derived);
        Ok(match self {
            Self::Sum { values } => PureOperation::Sum {
                values: reference(values)?,
            },
            Self::Index { values, index } => PureOperation::Index {
                values: reference(values)?,
                index,
            },
            Self::Add { left, right } => PureOperation::Add {
                left: reference(left)?,
                right: reference(right)?,
            },
            Self::Subtract { left, right } => PureOperation::Subtract {
                left: reference(left)?,
                right: reference(right)?,
            },
            Self::Multiply { left, right } => PureOperation::Multiply {
                left: reference(left)?,
                right: reference(right)?,
            },
            Self::Sign { value } => PureOperation::Sign {
                value: reference(value)?,
            },
            Self::Absolute { value } => PureOperation::Absolute {
                value: reference(value)?,
            },
            Self::Compare {
                left,
                comparison,
                right,
            } => PureOperation::Compare {
                left: reference(left)?,
                comparison: comparison.into(),
                right: reference(right)?,
            },
            Self::InInclusiveRange {
                value,
                lower,
                upper,
            } => PureOperation::InInclusiveRange {
                value: reference(value)?,
                lower: reference(lower)?,
                upper: reference(upper)?,
            },
            Self::Clamp {
                value,
                lower,
                upper,
            } => PureOperation::Clamp {
                value: reference(value)?,
                lower: reference(lower)?,
                upper: reference(upper)?,
            },
            Self::ClampOptionalRange { value, range } => PureOperation::ClampOptionalRange {
                value: reference(value)?,
                range: reference(range)?,
            },
            Self::BooleanNot { value } => PureOperation::BooleanNot {
                value: reference(value)?,
            },
            Self::BooleanAnd { left, right } => PureOperation::BooleanAnd {
                left: reference(left)?,
                right: reference(right)?,
            },
            Self::BooleanOr { left, right } => PureOperation::BooleanOr {
                left: reference(left)?,
                right: reference(right)?,
            },
            Self::OptionalIntegerIsSome { value } => PureOperation::OptionalIntegerIsSome {
                value: reference(value)?,
            },
            Self::OptionalIntegerExtract { value } => PureOperation::OptionalIntegerExtract {
                value: reference(value)?,
            },
            Self::OptionalIntegerOr { value, fallback } => PureOperation::OptionalIntegerOr {
                value: reference(value)?,
                fallback: reference(fallback)?,
            },
            Self::Decision { cases, fallback } => {
                let mut resolved = Vec::new();
                resolved.try_reserve_exact(cases.len()).map_err(|_| {
                    DecodeError::Profile(ProfileError::AllocationFailed {
                        collection: "profile decision cases",
                    })
                })?;
                for case in cases {
                    resolved.push(DecisionCase {
                        condition: reference(case.condition)?,
                        result: reference(case.result)?,
                    });
                }
                PureOperation::Decision {
                    cases: resolved,
                    fallback: reference(fallback)?,
                }
            }
            Self::UniqueFrequency { values, minimum } => PureOperation::UniqueFrequency {
                values: reference(values)?,
                minimum,
            },
            Self::FirstMaximum {
                values,
                priority_indices,
            } => PureOperation::FirstMaximum {
                values: reference(values)?,
                priority_indices,
            },
        })
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum OperationRef<'a> {
    Sum {
        values: WireValueRef,
    },
    Index {
        values: WireValueRef,
        index: u64,
    },
    Add {
        left: WireValueRef,
        right: WireValueRef,
    },
    Subtract {
        left: WireValueRef,
        right: WireValueRef,
    },
    Multiply {
        left: WireValueRef,
        right: WireValueRef,
    },
    Sign {
        value: WireValueRef,
    },
    Absolute {
        value: WireValueRef,
    },
    Compare {
        left: WireValueRef,
        comparison: WireComparison,
        right: WireValueRef,
    },
    InInclusiveRange {
        value: WireValueRef,
        lower: WireValueRef,
        upper: WireValueRef,
    },
    Clamp {
        value: WireValueRef,
        lower: WireValueRef,
        upper: WireValueRef,
    },
    ClampOptionalRange {
        value: WireValueRef,
        range: WireValueRef,
    },
    BooleanNot {
        value: WireValueRef,
    },
    BooleanAnd {
        left: WireValueRef,
        right: WireValueRef,
    },
    BooleanOr {
        left: WireValueRef,
        right: WireValueRef,
    },
    OptionalIntegerIsSome {
        value: WireValueRef,
    },
    OptionalIntegerExtract {
        value: WireValueRef,
    },
    OptionalIntegerOr {
        value: WireValueRef,
        fallback: WireValueRef,
    },
    Decision {
        cases: DecisionCasesRef<'a>,
        fallback: WireValueRef,
    },
    UniqueFrequency {
        values: WireValueRef,
        minimum: u64,
    },
    FirstMaximum {
        values: WireValueRef,
        priority_indices: &'a [u32],
    },
}

struct DecisionCasesRef<'a>(&'a [DecisionCase]);

impl Serialize for DecisionCasesRef<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut sequence = serializer.serialize_seq(Some(self.0.len()))?;
        for case in self.0 {
            sequence.serialize_element(&WireDecisionCase {
                condition: case.condition.into(),
                result: case.result.into(),
            })?;
        }
        sequence.end()
    }
}

impl<'a> From<&'a PureOperation> for OperationRef<'a> {
    fn from(operation: &'a PureOperation) -> Self {
        match operation {
            PureOperation::Sum { values } => Self::Sum {
                values: (*values).into(),
            },
            PureOperation::Index { values, index } => Self::Index {
                values: (*values).into(),
                index: *index,
            },
            PureOperation::Add { left, right } => Self::Add {
                left: (*left).into(),
                right: (*right).into(),
            },
            PureOperation::Subtract { left, right } => Self::Subtract {
                left: (*left).into(),
                right: (*right).into(),
            },
            PureOperation::Multiply { left, right } => Self::Multiply {
                left: (*left).into(),
                right: (*right).into(),
            },
            PureOperation::Sign { value } => Self::Sign {
                value: (*value).into(),
            },
            PureOperation::Absolute { value } => Self::Absolute {
                value: (*value).into(),
            },
            PureOperation::Compare {
                left,
                comparison,
                right,
            } => Self::Compare {
                left: (*left).into(),
                comparison: (*comparison).into(),
                right: (*right).into(),
            },
            PureOperation::InInclusiveRange {
                value,
                lower,
                upper,
            } => Self::InInclusiveRange {
                value: (*value).into(),
                lower: (*lower).into(),
                upper: (*upper).into(),
            },
            PureOperation::Clamp {
                value,
                lower,
                upper,
            } => Self::Clamp {
                value: (*value).into(),
                lower: (*lower).into(),
                upper: (*upper).into(),
            },
            PureOperation::ClampOptionalRange { value, range } => Self::ClampOptionalRange {
                value: (*value).into(),
                range: (*range).into(),
            },
            PureOperation::BooleanNot { value } => Self::BooleanNot {
                value: (*value).into(),
            },
            PureOperation::BooleanAnd { left, right } => Self::BooleanAnd {
                left: (*left).into(),
                right: (*right).into(),
            },
            PureOperation::BooleanOr { left, right } => Self::BooleanOr {
                left: (*left).into(),
                right: (*right).into(),
            },
            PureOperation::OptionalIntegerIsSome { value } => Self::OptionalIntegerIsSome {
                value: (*value).into(),
            },
            PureOperation::OptionalIntegerExtract { value } => Self::OptionalIntegerExtract {
                value: (*value).into(),
            },
            PureOperation::OptionalIntegerOr { value, fallback } => Self::OptionalIntegerOr {
                value: (*value).into(),
                fallback: (*fallback).into(),
            },
            PureOperation::Decision { cases, fallback } => Self::Decision {
                cases: DecisionCasesRef(cases),
                fallback: (*fallback).into(),
            },
            PureOperation::UniqueFrequency { values, minimum } => Self::UniqueFrequency {
                values: (*values).into(),
                minimum: *minimum,
            },
            PureOperation::FirstMaximum {
                values,
                priority_indices,
            } => Self::FirstMaximum {
                values: (*values).into(),
                priority_indices,
            },
        }
    }
}

#[derive(Debug)]
enum WireDeclaration {
    Input {
        name: String,
        input_type: WireInputType,
    },
    Sample {
        name: String,
        expression: Expression,
    },
    Derived {
        name: String,
        operation: WireOperation,
    },
    Output {
        name: String,
        source: WireValueRef,
    },
}

impl WireDeclaration {
    fn category(&self) -> u8 {
        match self {
            Self::Input { .. } => 0,
            Self::Sample { .. } => 1,
            Self::Derived { .. } => 2,
            Self::Output { .. } => 3,
        }
    }

    fn nested_cost(&self) -> Result<usize, DecodeError> {
        match self {
            Self::Sample { expression, .. } => expression_wire_units(expression),
            Self::Derived { operation, .. } => operation.cost(),
            Self::Input { .. } | Self::Output { .. } => Ok(0),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireDeclarationKind {
    Input,
    Sample,
    Derived,
    Output,
}

const WIRE_DECLARATION_VARIANTS: &[&str] = &["input", "sample", "derived", "output"];

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InputDeclarationPayload {
    #[serde(deserialize_with = "deserialize_slot_name")]
    name: String,
    input_type: WireInputType,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OutputDeclarationPayload {
    #[serde(deserialize_with = "deserialize_slot_name")]
    name: String,
    source: WireValueRef,
}

struct BoundedStringSeed {
    purpose: &'static str,
}

impl<'de> DeserializeSeed<'de> for BoundedStringSeed {
    type Value = String;
    fn deserialize<D>(self, deserializer: D) -> Result<String, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserialize_bounded_string(deserializer, self.purpose)
    }
}

struct ExpressionValueSeed {
    remaining: usize,
}

impl<'de> DeserializeSeed<'de> for ExpressionValueSeed {
    type Value = Expression;
    fn deserialize<D>(self, deserializer: D) -> Result<Expression, D::Error>
    where
        D: Deserializer<'de>,
    {
        crate::fdn::serde_ast::deserialize_expression_with_budget(deserializer, self.remaining)
    }
}

struct SampleDeclarationPayload {
    name: String,
    expression: Expression,
}
struct SampleDeclarationSeed {
    remaining: usize,
}

impl<'de> DeserializeSeed<'de> for SampleDeclarationSeed {
    type Value = SampleDeclarationPayload;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_struct(
            "SampleDeclaration",
            &["name", "expression"],
            SampleDeclarationVisitor {
                remaining: self.remaining,
            },
        )
    }
}

struct SampleDeclarationVisitor {
    remaining: usize,
}

impl<'de> Visitor<'de> for SampleDeclarationVisitor {
    type Value = SampleDeclarationPayload;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a sample declaration")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut name = None;
        let mut expression = None;
        while let Some(field) = map.next_key::<SampleField>()? {
            match field {
                SampleField::Name => set_profile_once(
                    &mut name,
                    map.next_value_seed(BoundedStringSeed {
                        purpose: "profile slot name",
                    })?,
                    "name",
                )?,
                SampleField::Expression => set_profile_once(
                    &mut expression,
                    map.next_value_seed(ExpressionValueSeed {
                        remaining: self.remaining,
                    })?,
                    "expression",
                )?,
            }
        }
        Ok(SampleDeclarationPayload {
            name: name.ok_or_else(|| de::Error::missing_field("name"))?,
            expression: expression.ok_or_else(|| de::Error::missing_field("expression"))?,
        })
    }
    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let name = sequence
            .next_element_seed(BoundedStringSeed {
                purpose: "profile slot name",
            })?
            .ok_or_else(|| de::Error::invalid_length(0, &self))?;
        let expression = sequence
            .next_element_seed(ExpressionValueSeed {
                remaining: self.remaining,
            })?
            .ok_or_else(|| de::Error::invalid_length(1, &self))?;
        Ok(SampleDeclarationPayload { name, expression })
    }
}

#[derive(serde::Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum SampleField {
    Name,
    Expression,
}

struct DerivedDeclarationPayload {
    name: String,
    operation: WireOperation,
}
struct DerivedDeclarationSeed {
    remaining: usize,
}

impl<'de> DeserializeSeed<'de> for DerivedDeclarationSeed {
    type Value = DerivedDeclarationPayload;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_struct(
            "DerivedDeclaration",
            &["name", "operation"],
            DerivedDeclarationVisitor {
                remaining: self.remaining,
            },
        )
    }
}

struct DerivedDeclarationVisitor {
    remaining: usize,
}

impl<'de> Visitor<'de> for DerivedDeclarationVisitor {
    type Value = DerivedDeclarationPayload;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a derived declaration")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut name = None;
        let mut operation = None;
        while let Some(field) = map.next_key::<DerivedField>()? {
            match field {
                DerivedField::Name => set_profile_once(
                    &mut name,
                    map.next_value_seed(BoundedStringSeed {
                        purpose: "profile slot name",
                    })?,
                    "name",
                )?,
                DerivedField::Operation => set_profile_once(
                    &mut operation,
                    map.next_value_seed(OperationSeed {
                        remaining: self.remaining,
                    })?,
                    "operation",
                )?,
            }
        }
        Ok(DerivedDeclarationPayload {
            name: name.ok_or_else(|| de::Error::missing_field("name"))?,
            operation: operation.ok_or_else(|| de::Error::missing_field("operation"))?,
        })
    }
    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let name = sequence
            .next_element_seed(BoundedStringSeed {
                purpose: "profile slot name",
            })?
            .ok_or_else(|| de::Error::invalid_length(0, &self))?;
        let operation = sequence
            .next_element_seed(OperationSeed {
                remaining: self.remaining,
            })?
            .ok_or_else(|| de::Error::invalid_length(1, &self))?;
        Ok(DerivedDeclarationPayload { name, operation })
    }
}

#[derive(serde::Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum DerivedField {
    Name,
    Operation,
}

struct DeclarationSeed {
    remaining: usize,
    category_remaining: [usize; 4],
}

impl<'de> DeserializeSeed<'de> for DeclarationSeed {
    type Value = WireDeclaration;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        if self.remaining == 0 {
            return Err(de::Error::custom(
                "FDN profile exceeds its aggregate Serde structure limit",
            ));
        }
        deserializer.deserialize_enum(
            "WireDeclaration",
            WIRE_DECLARATION_VARIANTS,
            DeclarationVisitor {
                remaining: self.remaining,
                category_remaining: self.category_remaining,
            },
        )
    }
}

struct DeclarationVisitor {
    remaining: usize,
    category_remaining: [usize; 4],
}

impl<'de> Visitor<'de> for DeclarationVisitor {
    type Value = WireDeclaration;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an externally tagged FDN profile declaration")
    }
    fn visit_enum<A>(self, data: A) -> Result<Self::Value, A::Error>
    where
        A: EnumAccess<'de>,
    {
        let (kind, variant) = data.variant::<WireDeclarationKind>()?;
        let nested_remaining = self.remaining - 1;
        Ok(match kind {
            WireDeclarationKind::Input => {
                if self.category_remaining[0] == 0 {
                    return Err(de::Error::custom(
                        "FDN profile declaration category exceeds its hard Serde limit",
                    ));
                }
                let payload = variant.newtype_variant::<InputDeclarationPayload>()?;
                WireDeclaration::Input {
                    name: payload.name,
                    input_type: payload.input_type,
                }
            }
            WireDeclarationKind::Sample => {
                if self.category_remaining[1] == 0 {
                    return Err(de::Error::custom(
                        "FDN profile declaration category exceeds its hard Serde limit",
                    ));
                }
                let payload = variant.newtype_variant_seed(SampleDeclarationSeed {
                    remaining: nested_remaining,
                })?;
                WireDeclaration::Sample {
                    name: payload.name,
                    expression: payload.expression,
                }
            }
            WireDeclarationKind::Derived => {
                if self.category_remaining[2] == 0 {
                    return Err(de::Error::custom(
                        "FDN profile declaration category exceeds its hard Serde limit",
                    ));
                }
                let payload = variant.newtype_variant_seed(DerivedDeclarationSeed {
                    remaining: nested_remaining,
                })?;
                WireDeclaration::Derived {
                    name: payload.name,
                    operation: payload.operation,
                }
            }
            WireDeclarationKind::Output => {
                if self.category_remaining[3] == 0 {
                    return Err(de::Error::custom(
                        "FDN profile declaration category exceeds its hard Serde limit",
                    ));
                }
                let payload = variant.newtype_variant::<OutputDeclarationPayload>()?;
                WireDeclaration::Output {
                    name: payload.name,
                    source: payload.source,
                }
            }
        })
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum DeclarationRef<'a> {
    Input(InputDeclarationRef<'a>),
    Sample(SampleDeclarationRef<'a>),
    Derived(DerivedDeclarationRef<'a>),
    Output(OutputDeclarationRef<'a>),
}

#[derive(serde::Serialize)]
struct InputDeclarationRef<'a> {
    name: &'a str,
    input_type: WireInputType,
}
#[derive(serde::Serialize)]
struct SampleDeclarationRef<'a> {
    name: &'a str,
    expression: &'a Expression,
}
#[derive(serde::Serialize)]
struct DerivedDeclarationRef<'a> {
    name: &'a str,
    operation: OperationRef<'a>,
}
#[derive(serde::Serialize)]
struct OutputDeclarationRef<'a> {
    name: &'a str,
    source: WireValueRef,
}

struct WireProfile {
    profile_ir_version: u16,
    identity: WireIdentity,
    limits: WireProfileLimits,
    declarations: Vec<WireDeclaration>,
}

struct WireProfileSeed {
    maximum_units: usize,
}

impl<'de> DeserializeSeed<'de> for WireProfileSeed {
    type Value = WireProfile;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_struct(
            "WireProfile",
            &["profile_ir_version", "identity", "limits", "declarations"],
            WireProfileVisitor {
                maximum_units: self.maximum_units.min(MAX_SERDE_PROFILE_UNITS),
            },
        )
    }
}

struct WireProfileVisitor {
    maximum_units: usize,
}

impl<'de> Visitor<'de> for WireProfileVisitor {
    type Value = WireProfile;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a versioned bounded FDN profile")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut profile_ir_version = None;
        let mut identity = None;
        let mut limits = None;
        let mut declarations = None;
        while let Some(field) = map.next_key::<WireProfileField>()? {
            match field {
                WireProfileField::ProfileIrVersion => set_profile_once(
                    &mut profile_ir_version,
                    map.next_value()?,
                    "profile_ir_version",
                )?,
                WireProfileField::Identity => {
                    set_profile_once(&mut identity, map.next_value()?, "identity")?
                }
                WireProfileField::Limits => {
                    set_profile_once(&mut limits, map.next_value()?, "limits")?
                }
                WireProfileField::Declarations => set_profile_once(
                    &mut declarations,
                    map.next_value_seed(DeclarationsSeed {
                        maximum_units: self.maximum_units,
                    })?,
                    "declarations",
                )?,
            }
        }
        Ok(WireProfile {
            profile_ir_version: profile_ir_version
                .ok_or_else(|| de::Error::missing_field("profile_ir_version"))?,
            identity: identity.ok_or_else(|| de::Error::missing_field("identity"))?,
            limits: limits.ok_or_else(|| de::Error::missing_field("limits"))?,
            declarations: declarations.ok_or_else(|| de::Error::missing_field("declarations"))?,
        })
    }
    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let profile_ir_version = sequence
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(0, &self))?;
        let identity = sequence
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(1, &self))?;
        let limits = sequence
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(2, &self))?;
        let declarations = sequence
            .next_element_seed(DeclarationsSeed {
                maximum_units: self.maximum_units,
            })?
            .ok_or_else(|| de::Error::invalid_length(3, &self))?;
        Ok(WireProfile {
            profile_ir_version,
            identity,
            limits,
            declarations,
        })
    }
}

#[derive(serde::Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum WireProfileField {
    ProfileIrVersion,
    Identity,
    Limits,
    Declarations,
}

struct DeclarationsSeed {
    maximum_units: usize,
}

impl<'de> DeserializeSeed<'de> for DeclarationsSeed {
    type Value = Vec<WireDeclaration>;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_seq(DeclarationsVisitor {
            maximum_units: self.maximum_units,
        })
    }
}

struct DeclarationsVisitor {
    maximum_units: usize,
}

impl<'de> Visitor<'de> for DeclarationsVisitor {
    type Value = Vec<WireDeclaration>;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("bounded ordered FDN profile declarations")
    }
    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let hard_limits = [
            super::definition::MAX_PROFILE_INPUTS as usize,
            super::definition::MAX_PROFILE_SAMPLES as usize,
            super::definition::MAX_PROFILE_DERIVED as usize,
            super::definition::MAX_PROFILE_OUTPUTS as usize,
        ];
        let mut category_remaining = hard_limits;
        let mut units = 0_usize;
        let mut declarations = Vec::new();
        loop {
            let remaining = self.maximum_units.saturating_sub(units);
            let Some(declaration) = sequence.next_element_seed(DeclarationSeed {
                remaining,
                category_remaining,
            })?
            else {
                break;
            };
            let category = usize::from(declaration.category());
            let nested = declaration.nested_cost().map_err(de::Error::custom)?;
            let added = 1_usize
                .checked_add(nested)
                .ok_or_else(|| de::Error::custom("FDN profile structure count overflow"))?;
            if added > remaining {
                return Err(de::Error::custom(
                    "FDN profile exceeds its aggregate Serde structure limit",
                ));
            }
            units = units
                .checked_add(added)
                .ok_or_else(|| de::Error::custom("FDN profile structure count overflow"))?;
            category_remaining[category] -= 1;
            declarations.try_reserve(1).map_err(|_| {
                de::Error::custom("unable to reserve bounded FDN profile declarations")
            })?;
            declarations.push(declaration);
        }
        Ok(declarations)
    }
}

fn set_profile_once<T, E>(slot: &mut Option<T>, value: T, field: &'static str) -> Result<(), E>
where
    E: de::Error,
{
    if slot.replace(value).is_some() {
        return Err(E::duplicate_field(field));
    }
    Ok(())
}

fn deserialize_bounded_string<'de, D>(
    deserializer: D,
    purpose: &'static str,
) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    struct BoundedStringVisitor {
        purpose: &'static str,
    }

    impl Visitor<'_> for BoundedStringVisitor {
        type Value = String;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(formatter, "a bounded {purpose}", purpose = self.purpose)
        }

        fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            if value.len() > 64 {
                return Err(E::custom(format!("{0} exceeds 64 bytes", self.purpose)));
            }
            let mut result = String::new();
            result
                .try_reserve_exact(value.len())
                .map_err(|_| E::custom("unable to reserve bounded FDN profile string"))?;
            result.push_str(value);
            Ok(result)
        }

        fn visit_string<E>(self, value: String) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            if value.len() > 64 {
                return Err(E::custom(format!("{0} exceeds 64 bytes", self.purpose)));
            }
            Ok(value)
        }
    }

    deserializer.deserialize_str(BoundedStringVisitor { purpose })
}

fn deserialize_identity_part<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    deserialize_bounded_string(deserializer, "profile identity component")
}

fn deserialize_slot_name<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    deserialize_bounded_string(deserializer, "profile slot name")
}

impl Serialize for ProfileIdentity {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        IdentityRef::from(self).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ProfileIdentity {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        WireIdentity::deserialize(deserializer)?
            .validated()
            .map_err(de::Error::custom)
    }
}

impl Serialize for ProfileLimits {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        WireProfileLimits::from(*self).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ProfileLimits {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        WireProfileLimits::deserialize(deserializer)?
            .validated()
            .map_err(de::Error::custom)
    }
}

impl Serialize for PreflightLimits {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        WirePreflightLimits::from(*self).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PreflightLimits {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        WirePreflightLimits::deserialize(deserializer)?
            .validated()
            .map_err(de::Error::custom)
    }
}

impl Serialize for Profile {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let units = profile_wire_units(self).map_err(serde::ser::Error::custom)?;
        if units > MAX_SERDE_PROFILE_UNITS {
            return Err(serde::ser::Error::custom(
                "FDN profile exceeds its aggregate Serde structure limit",
            ));
        }
        let mut structure = serializer.serialize_struct("Profile", 4)?;
        structure.serialize_field("profile_ir_version", &PROFILE_IR_VERSION)?;
        structure.serialize_field("identity", &IdentityRef::from(self.identity()))?;
        structure.serialize_field("limits", &WireProfileLimits::from(self.limits()))?;
        structure.serialize_field("declarations", &Declarations(self))?;
        structure.end()
    }
}

struct Declarations<'a>(&'a Profile);

impl Serialize for Declarations<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let profile = self.0;
        let count = profile.inputs().len()
            + profile.samples().len()
            + profile.derived().len()
            + profile.outputs().len();
        let mut sequence = serializer.serialize_seq(Some(count))?;
        for input in profile.inputs() {
            sequence.serialize_element(&DeclarationRef::Input(InputDeclarationRef {
                name: input.name(),
                input_type: input.input_type().into(),
            }))?;
        }
        for sample in profile.samples() {
            sequence.serialize_element(&DeclarationRef::Sample(SampleDeclarationRef {
                name: sample.name(),
                expression: sample.expression(),
            }))?;
        }
        for derived in profile.derived() {
            sequence.serialize_element(&DeclarationRef::Derived(DerivedDeclarationRef {
                name: derived.name(),
                operation: OperationRef::from(derived.operation()),
            }))?;
        }
        for output in profile.outputs() {
            sequence.serialize_element(&DeclarationRef::Output(OutputDeclarationRef {
                name: output.name(),
                source: output.source().into(),
            }))?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for Profile {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserialize_profile_with_budget(deserializer, MAX_SERDE_PROFILE_UNITS)
    }
}

fn deserialize_profile_with_budget<'de, D>(
    deserializer: D,
    maximum_units: usize,
) -> Result<Profile, D::Error>
where
    D: Deserializer<'de>,
{
    let wire = WireProfileSeed { maximum_units }.deserialize(deserializer)?;
    if wire.profile_ir_version != PROFILE_IR_VERSION {
        return Err(de::Error::custom(format!(
            "unsupported FDN profile IR version {}; supported version is {}",
            wire.profile_ir_version, PROFILE_IR_VERSION
        )));
    }
    decode_profile(wire).map_err(de::Error::custom)
}

#[derive(Debug)]
enum DecodeError {
    Invalid(&'static str),
    Profile(ProfileError),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(reason) => formatter.write_str(reason),
            Self::Profile(error) => error.fmt(formatter),
        }
    }
}

impl From<ProfileError> for DecodeError {
    fn from(value: ProfileError) -> Self {
        Self::Profile(value)
    }
}

fn decode_profile(wire: WireProfile) -> Result<Profile, DecodeError> {
    let identity = wire.identity.validated()?;
    let limits = wire.limits.validated()?;
    let mut builder = ProfileBuilder::with_limits(
        identity.namespace(),
        identity.identifier(),
        identity.version().get(),
        limits,
    )?;
    let mut inputs = Vec::new();
    let mut samples = Vec::new();
    let mut derived = Vec::new();
    let mut category = 0_u8;

    for declaration in wire.declarations {
        let next_category = declaration.category();
        if next_category < category {
            return Err(DecodeError::Invalid(
                "profile declarations must be ordered inputs, samples, derived values, then outputs",
            ));
        }
        category = next_category;
        match declaration {
            WireDeclaration::Input { name, input_type } => {
                reserve_one(&mut inputs, "profile input identities")?;
                inputs.push(builder.add_input(name, input_type.into())?);
            }
            WireDeclaration::Sample { name, expression } => {
                reserve_one(&mut samples, "profile sample identities")?;
                samples.push(builder.add_sample(name, expression)?);
            }
            WireDeclaration::Derived { name, operation } => {
                let operation = operation.resolve(&inputs, &samples, &derived)?;
                reserve_one(&mut derived, "profile derived identities")?;
                derived.push(builder.add_derived(name, operation)?);
            }
            WireDeclaration::Output { name, source } => {
                let source = source.resolve(&inputs, &samples, &derived)?;
                builder.add_output(name, source)?;
            }
        }
    }
    Ok(builder.build()?)
}

fn reserve_one<T>(values: &mut Vec<T>, collection: &'static str) -> Result<(), DecodeError> {
    values
        .try_reserve(1)
        .map_err(|_| DecodeError::Profile(ProfileError::AllocationFailed { collection }))
}

fn profile_wire_units(profile: &Profile) -> Result<usize, &'static str> {
    let mut units = 0_usize;
    for _ in profile.inputs() {
        add_units(&mut units, 1)?;
    }
    for sample in profile.samples() {
        add_units(&mut units, 1)?;
        add_units(
            &mut units,
            expression_wire_units(sample.expression())
                .map_err(|_| "FDN expression wire size overflow")?,
        )?;
    }
    for derived in profile.derived() {
        add_units(&mut units, 1)?;
        add_units(&mut units, operation_wire_units(derived.operation())?)?;
    }
    for _ in profile.outputs() {
        add_units(&mut units, 1)?;
    }
    Ok(units)
}

fn operation_wire_units(operation: &PureOperation) -> Result<usize, &'static str> {
    match operation {
        PureOperation::Decision { cases, .. } => Ok(cases.len()),
        PureOperation::FirstMaximum {
            priority_indices, ..
        } => Ok(priority_indices.len()),
        _ => Ok(0),
    }
}

fn expression_wire_units(expression: &Expression) -> Result<usize, DecodeError> {
    let mut units = expression.nodes().len();
    for node in expression.nodes() {
        let additional = match node {
            ScalarNode::DicePool(pool) => {
                let faces = match &pool.faces {
                    PoolFaces::Custom(values) => values.len(),
                    PoolFaces::Standard { .. } | PoolFaces::Percentile | PoolFaces::Fate => 0,
                };
                faces.checked_add(pool.modifiers.len())
            }
            ScalarNode::FunctionCall { arguments, .. } => Some(arguments.len()),
            ScalarNode::Integer(_) | ScalarNode::Unary { .. } | ScalarNode::Binary { .. } => {
                Some(0)
            }
        }
        .ok_or(DecodeError::Invalid("FDN expression wire size overflow"))?;
        units = units
            .checked_add(additional)
            .ok_or(DecodeError::Invalid("FDN expression wire size overflow"))?;
    }
    Ok(units)
}

fn add_units(total: &mut usize, amount: usize) -> Result<(), &'static str> {
    *total = total
        .checked_add(amount)
        .ok_or("FDN profile structure count overflow")?;
    Ok(())
}

#[cfg(test)]
mod streaming_budget_tests {
    use super::{
        DecisionCase, InputType, Profile, ProfileBuilder, PureOperation, ValueRef,
        deserialize_profile_with_budget,
    };
    use crate::fdn::parse;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use serde_json::{Value, json};

    fn decode_with_budget(value: Value, budget: usize) -> Result<Profile, String> {
        deserialize_profile_with_budget(value, budget).map_err(|error| error.to_string())
    }

    #[test]
    fn decision_cases_consume_only_remaining_profile_units() {
        let mut builder = ProfileBuilder::new("budget", "decision", 1).unwrap();
        let flag = builder.add_input("flag", InputType::Boolean).unwrap();
        let yes = builder.add_input("yes", InputType::Integer).unwrap();
        let no = builder.add_input("no", InputType::Integer).unwrap();
        let selected = builder
            .add_derived(
                "selected",
                PureOperation::Decision {
                    cases: vec![
                        DecisionCase {
                            condition: ValueRef::Input(flag),
                            result: ValueRef::Input(yes),
                        },
                        DecisionCase {
                            condition: ValueRef::Input(flag),
                            result: ValueRef::Input(no),
                        },
                    ],
                    fallback: ValueRef::Input(no),
                },
            )
            .unwrap();
        builder
            .add_output("value", ValueRef::Derived(selected))
            .unwrap();
        let mut wire = serde_json::to_value(builder.build().unwrap()).unwrap();
        // Three input declarations and the derived declaration leave space for
        // only one case. The next case is intentionally malformed: the budget
        // error proves it was rejected before value decoding.
        wire["declarations"][3]["derived"]["operation"]["decision"]["cases"][1] =
            json!("not a decision case");
        let error = decode_with_budget(wire, 5).unwrap_err();
        assert!(error.contains("aggregate Serde structure limit"), "{error}");
    }

    #[test]
    fn priority_indices_consume_only_remaining_profile_units() {
        let mut builder = ProfileBuilder::new("budget", "priority", 1).unwrap();
        let sample = builder.add_sample("faces", parse("3d6").unwrap()).unwrap();
        let maximum = builder
            .add_derived(
                "maximum",
                PureOperation::FirstMaximum {
                    values: ValueRef::SampleList(sample),
                    priority_indices: vec![0, 1],
                },
            )
            .unwrap();
        builder
            .add_output("value", ValueRef::Derived(maximum))
            .unwrap();
        let mut wire = serde_json::to_value(builder.build().unwrap()).unwrap();
        // The sample declaration and its one AST entry plus the derived
        // declaration leave only one unit for this two-index vector.
        wire["declarations"][1]["derived"]["operation"]["first_maximum"]["priority_indices"][1] =
            json!("not a u32");
        let error = decode_with_budget(wire, 4).unwrap_err();
        assert!(error.contains("aggregate Serde structure limit"), "{error}");
    }

    #[test]
    fn embedded_ast_uses_remaining_profile_headroom_during_entry_decode() {
        let mut builder = ProfileBuilder::new("budget", "expression", 1).unwrap();
        let sample = builder
            .add_sample("value", parse("4d[3,1,5,5]").unwrap())
            .unwrap();
        builder
            .add_output("value", ValueRef::SampleList(sample))
            .unwrap();
        let mut wire = serde_json::to_value(builder.build().unwrap()).unwrap();

        // One sample declaration leaves six of seven profile units for the
        // five-entry custom-face AST and output declaration: the valid exact
        // boundary must decode successfully.
        assert!(decode_with_budget(wire.clone(), 7).is_ok());

        // With a budget of three, the sample declaration leaves room for only
        // two AST entries. Entry 2 is the first outside that headroom and is
        // deliberately malformed; the aggregate AST limit must win before its
        // entry type is decoded.
        wire["declarations"][0]["sample"]["expression"]["entries"][2] = json!("not an AST entry");
        let error = decode_with_budget(wire, 3).unwrap_err();
        assert!(error.contains("aggregate Serde AST unit limit"), "{error}");
    }
}
