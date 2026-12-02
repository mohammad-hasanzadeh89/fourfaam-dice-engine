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
use serde::de::{self, Deserialize, Deserializer, IgnoredAny, SeqAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, SerializeSeq, SerializeStruct, Serializer};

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

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum WireInputType {
    Integer,
    IntegerList { max_len: u64 },
    Boolean,
    OptionalInteger,
    OptionalIntegerRange { must_contain_zero: bool },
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum WireValueRef {
    Input { slot: u32 },
    SampleList { sample: u32 },
    SampleIndex { sample: u32, index: u64 },
    Derived { slot: u32 },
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

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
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
        #[serde(deserialize_with = "deserialize_decision_cases")]
        cases: Vec<WireDecisionCase>,
        fallback: WireValueRef,
    },
    UniqueFrequency {
        values: WireValueRef,
        minimum: u64,
    },
    FirstMaximum {
        values: WireValueRef,
        #[serde(deserialize_with = "deserialize_priority_indices")]
        priority_indices: Vec<u32>,
    },
}

fn deserialize_decision_cases<'de, D>(deserializer: D) -> Result<Vec<WireDecisionCase>, D::Error>
where
    D: Deserializer<'de>,
{
    crate::serialization::deserialize_bounded_vec(
        deserializer,
        usize::try_from(super::definition::MAX_PROFILE_WORK_UNITS)
            .expect("profile work ceiling fits usize"),
    )
}

fn deserialize_priority_indices<'de, D>(deserializer: D) -> Result<Vec<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    crate::serialization::deserialize_bounded_vec(
        deserializer,
        usize::try_from(super::definition::MAX_PROFILE_LIST_LENGTH)
            .expect("profile list ceiling fits usize"),
    )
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

struct OperationRef<'a>(&'a PureOperation);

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

impl Serialize for OperationRef<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut map = serializer.serialize_map(None)?;
        macro_rules! field {
            ($name:literal, $value:expr) => {
                map.serialize_entry($name, $value)?
            };
        }
        match self.0 {
            PureOperation::Sum { values } => {
                field!("type", "sum");
                field!("values", &WireValueRef::from(*values));
            }
            PureOperation::Index { values, index } => {
                field!("type", "index");
                field!("values", &WireValueRef::from(*values));
                field!("index", index);
            }
            PureOperation::Add { left, right } => {
                field!("type", "add");
                field!("left", &WireValueRef::from(*left));
                field!("right", &WireValueRef::from(*right));
            }
            PureOperation::Subtract { left, right } => {
                field!("type", "subtract");
                field!("left", &WireValueRef::from(*left));
                field!("right", &WireValueRef::from(*right));
            }
            PureOperation::Multiply { left, right } => {
                field!("type", "multiply");
                field!("left", &WireValueRef::from(*left));
                field!("right", &WireValueRef::from(*right));
            }
            PureOperation::Sign { value } => {
                field!("type", "sign");
                field!("value", &WireValueRef::from(*value));
            }
            PureOperation::Absolute { value } => {
                field!("type", "absolute");
                field!("value", &WireValueRef::from(*value));
            }
            PureOperation::Compare {
                left,
                comparison,
                right,
            } => {
                field!("type", "compare");
                field!("left", &WireValueRef::from(*left));
                field!("comparison", &WireComparison::from(*comparison));
                field!("right", &WireValueRef::from(*right));
            }
            PureOperation::InInclusiveRange {
                value,
                lower,
                upper,
            } => {
                field!("type", "in_inclusive_range");
                field!("value", &WireValueRef::from(*value));
                field!("lower", &WireValueRef::from(*lower));
                field!("upper", &WireValueRef::from(*upper));
            }
            PureOperation::Clamp {
                value,
                lower,
                upper,
            } => {
                field!("type", "clamp");
                field!("value", &WireValueRef::from(*value));
                field!("lower", &WireValueRef::from(*lower));
                field!("upper", &WireValueRef::from(*upper));
            }
            PureOperation::ClampOptionalRange { value, range } => {
                field!("type", "clamp_optional_range");
                field!("value", &WireValueRef::from(*value));
                field!("range", &WireValueRef::from(*range));
            }
            PureOperation::BooleanNot { value } => {
                field!("type", "boolean_not");
                field!("value", &WireValueRef::from(*value));
            }
            PureOperation::BooleanAnd { left, right } => {
                field!("type", "boolean_and");
                field!("left", &WireValueRef::from(*left));
                field!("right", &WireValueRef::from(*right));
            }
            PureOperation::BooleanOr { left, right } => {
                field!("type", "boolean_or");
                field!("left", &WireValueRef::from(*left));
                field!("right", &WireValueRef::from(*right));
            }
            PureOperation::OptionalIntegerIsSome { value } => {
                field!("type", "optional_integer_is_some");
                field!("value", &WireValueRef::from(*value));
            }
            PureOperation::OptionalIntegerExtract { value } => {
                field!("type", "optional_integer_extract");
                field!("value", &WireValueRef::from(*value));
            }
            PureOperation::OptionalIntegerOr { value, fallback } => {
                field!("type", "optional_integer_or");
                field!("value", &WireValueRef::from(*value));
                field!("fallback", &WireValueRef::from(*fallback));
            }
            PureOperation::Decision { cases, fallback } => {
                field!("type", "decision");
                field!("cases", &DecisionCasesRef(cases));
                field!("fallback", &WireValueRef::from(*fallback));
            }
            PureOperation::UniqueFrequency { values, minimum } => {
                field!("type", "unique_frequency");
                field!("values", &WireValueRef::from(*values));
                field!("minimum", minimum);
            }
            PureOperation::FirstMaximum {
                values,
                priority_indices,
            } => {
                field!("type", "first_maximum");
                field!("values", &WireValueRef::from(*values));
                field!("priority_indices", priority_indices);
            }
        }
        map.end()
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum WireDeclaration {
    Input {
        #[serde(deserialize_with = "deserialize_slot_name")]
        name: String,
        input_type: WireInputType,
    },
    Sample {
        #[serde(deserialize_with = "deserialize_slot_name")]
        name: String,
        expression: Expression,
    },
    Derived {
        #[serde(deserialize_with = "deserialize_slot_name")]
        name: String,
        operation: WireOperation,
    },
    Output {
        #[serde(deserialize_with = "deserialize_slot_name")]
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
#[serde(deny_unknown_fields)]
struct WireProfile {
    profile_ir_version: u16,
    identity: WireIdentity,
    limits: WireProfileLimits,
    #[serde(deserialize_with = "deserialize_profile_declarations")]
    declarations: Vec<WireDeclaration>,
}

fn deserialize_profile_declarations<'de, D>(
    deserializer: D,
) -> Result<Vec<WireDeclaration>, D::Error>
where
    D: Deserializer<'de>,
{
    struct DeclarationsVisitor;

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
            let mut category_counts = [0_usize; 4];
            let mut units = 0_usize;
            let mut declarations = Vec::new();
            loop {
                if units >= MAX_SERDE_PROFILE_UNITS {
                    if sequence.next_element::<IgnoredAny>()?.is_some() {
                        return Err(de::Error::custom(
                            "FDN profile exceeds its aggregate Serde structure limit",
                        ));
                    }
                    return Ok(declarations);
                }
                let Some(declaration) = sequence.next_element::<WireDeclaration>()? else {
                    return Ok(declarations);
                };
                let category = usize::from(declaration.category());
                category_counts[category] += 1;
                if category_counts[category] > hard_limits[category] {
                    return Err(de::Error::custom(
                        "FDN profile declaration category exceeds its hard Serde limit",
                    ));
                }
                let added = 1_usize
                    .checked_add(declaration.nested_cost().map_err(de::Error::custom)?)
                    .ok_or_else(|| de::Error::custom("FDN profile structure count overflow"))?;
                units = units
                    .checked_add(added)
                    .ok_or_else(|| de::Error::custom("FDN profile structure count overflow"))?;
                if units > MAX_SERDE_PROFILE_UNITS {
                    return Err(de::Error::custom(
                        "FDN profile exceeds its aggregate Serde structure limit",
                    ));
                }
                declarations.try_reserve(1).map_err(|_| {
                    de::Error::custom("unable to reserve bounded FDN profile declarations")
                })?;
                declarations.push(declaration);
            }
        }
    }

    deserializer.deserialize_seq(DeclarationsVisitor)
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

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
struct InputDeclarationRef<'a> {
    kind: &'static str,
    name: &'a str,
    input_type: WireInputType,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
struct SampleDeclarationRef<'a> {
    kind: &'static str,
    name: &'a str,
    expression: &'a Expression,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
struct DerivedDeclarationRef<'a> {
    kind: &'static str,
    name: &'a str,
    operation: OperationRef<'a>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
struct OutputDeclarationRef<'a> {
    kind: &'static str,
    name: &'a str,
    source: WireValueRef,
}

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
            sequence.serialize_element(&InputDeclarationRef {
                kind: "input",
                name: input.name(),
                input_type: input.input_type().into(),
            })?;
        }
        for sample in profile.samples() {
            sequence.serialize_element(&SampleDeclarationRef {
                kind: "sample",
                name: sample.name(),
                expression: sample.expression(),
            })?;
        }
        for derived in profile.derived() {
            sequence.serialize_element(&DerivedDeclarationRef {
                kind: "derived",
                name: derived.name(),
                operation: OperationRef(derived.operation()),
            })?;
        }
        for output in profile.outputs() {
            sequence.serialize_element(&OutputDeclarationRef {
                kind: "output",
                name: output.name(),
                source: output.source().into(),
            })?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for Profile {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = WireProfile::deserialize(deserializer)?;
        if wire.profile_ir_version != PROFILE_IR_VERSION {
            return Err(de::Error::custom(format!(
                "unsupported FDN profile IR version {}; supported version is {}",
                wire.profile_ir_version, PROFILE_IR_VERSION
            )));
        }
        decode_profile(wire).map_err(de::Error::custom)
    }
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
