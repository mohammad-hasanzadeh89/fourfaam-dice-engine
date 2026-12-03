//! Versioned, owned diagnostic snapshots of generic FDN profile results.
//!
//! Snapshots retain facts and the existing canonical expression traces. They
//! are not live evaluation objects and cannot be rebound to a definition.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use serde::de::{
    self, Deserialize, DeserializeSeed, Deserializer, EnumAccess, MapAccess, SeqAccess,
    VariantAccess, Visitor,
};
use serde::ser::{Serialize, SerializeSeq, SerializeStruct, Serializer};

use super::definition::{
    DerivedId, IntegerRange, MAX_PROFILE_DERIVED, MAX_PROFILE_LIST_LENGTH, MAX_PROFILE_OUTPUTS,
    MAX_PROFILE_SAMPLE_VALUES, MAX_PROFILE_SAMPLES, MAX_PROFILE_WORK_UNITS, Profile,
    ProfileIdentity, PureOperation, ValueRef,
};
use super::pure::{ProfileEvaluation, ProfileValue};
use super::sampling::ProfileSampled;
use crate::budget::BudgetUsage;
use crate::exact::ExactRational;
use crate::fdn::eval::serde_trace::snapshot_trace_units;
use crate::fdn::{
    DieLineage, DieState, EvaluationTrace, PoolReduction, ScalarOperation, TraceUsage,
};

/// Stable engine-owned version for generic profile result snapshots.
pub const PROFILE_RESULTS_SCHEMA_VERSION: u16 = 1;

/// Maximum aggregate retained units in one profile result snapshot.
///
/// Evaluation snapshots charge one unit for each derived/output slot (including
/// an unevaluated derived slot) and every retained list value. Sampling
/// snapshots charge one unit for each raw-value pool, raw face value, trace,
/// and logical entry in every nested FDN trace. The cap is independent of
/// profile runtime limits and is applied while decoding nested sequences.
pub const MAX_SERDE_PROFILE_RESULT_UNITS: usize = 1_000_000;

/// Failure while capturing or structurally validating an owned result snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileSnapshotError {
    /// A snapshot exceeded its aggregate retained-unit bound.
    ResourceLimit { limit: usize, attempted: usize },
    /// A snapshot violated a local structural invariant.
    InvalidStructure { reason: &'static str },
    /// A bounded owned collection could not reserve memory fallibly.
    AllocationFailed { collection: &'static str },
}

impl fmt::Display for ProfileSnapshotError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ResourceLimit { limit, attempted } => write!(
                formatter,
                "profile result snapshot exceeds {limit} aggregate units (attempted {attempted})"
            ),
            Self::InvalidStructure { reason } => formatter.write_str(reason),
            Self::AllocationFailed { collection } => {
                write!(
                    formatter,
                    "unable to reserve {collection} for profile snapshot"
                )
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for ProfileSnapshotError {}

/// Owned value retained in a diagnostic profile evaluation snapshot.
///
/// The wire enum is externally tagged. `IntegerList` owns copied values;
/// optional `None` remains a value distinct from an unevaluated derived slot,
/// represented by the outer `Option` in [`ProfileEvaluationSnapshot`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProfileValueSnapshot {
    /// Signed integer.
    Integer(i128),
    /// Ordered signed integer list.
    IntegerList(Vec<i128>),
    /// Boolean.
    Boolean(bool),
    /// Nullable signed integer.
    OptionalInteger(Option<i128>),
    /// Nullable inclusive signed range.
    OptionalIntegerRange(Option<IntegerRange>),
}

/// Owned, versioned diagnostics copied from a borrowed generic profile result.
///
/// Derived slots and outputs preserve declaration order. An outer `None` in
/// `derived_values` means the lazy evaluator did not compute that slot; an
/// `OptionalInteger(None)` (or optional range `None`) is a computed nullable
/// value. This snapshot does not contain a profile definition and cannot
/// reconstruct a live pointer-bound [`ProfileEvaluation`].
#[derive(Debug, Eq, PartialEq)]
pub struct ProfileEvaluationSnapshot {
    profile_identity: ProfileIdentity,
    derived_values: Vec<Option<ProfileValueSnapshot>>,
    outputs: Vec<ProfileValueSnapshot>,
    work_units: u64,
}

impl ProfileEvaluationSnapshot {
    /// Copy an evaluated result into bounded, owned diagnostics.
    pub fn capture(evaluation: &ProfileEvaluation<'_, '_>) -> Result<Self, ProfileSnapshotError> {
        let profile = evaluation.profile();
        let mut remaining = MAX_SERDE_PROFILE_RESULT_UNITS;
        let identities = collect_derived_identities(profile)?;

        let mut derived_values = Vec::new();
        derived_values
            .try_reserve_exact(profile.derived().len())
            .map_err(|_| ProfileSnapshotError::AllocationFailed {
                collection: "derived diagnostic slots",
            })?;
        for (index, identity) in identities.into_iter().enumerate() {
            charge_capture(&mut remaining, 1)?;
            let value = match identity {
                Some(identity) => evaluation.derived_value(identity),
                None => None,
            };
            derived_values.push(match value {
                Some(value) => Some(copy_profile_value(value, &mut remaining)?),
                None => None,
            });
            debug_assert_eq!(index, derived_values.len() - 1);
        }

        let mut outputs = Vec::new();
        outputs
            .try_reserve_exact(evaluation.outputs().len())
            .map_err(|_| ProfileSnapshotError::AllocationFailed {
                collection: "profile diagnostic outputs",
            })?;
        for &value in evaluation.outputs() {
            charge_capture(&mut remaining, 1)?;
            outputs.push(copy_profile_value(value, &mut remaining)?);
        }

        let snapshot = Self {
            profile_identity: try_copy_identity(profile.identity())?,
            derived_values,
            outputs,
            work_units: evaluation.work_units(),
        };
        snapshot.validate_structure()?;
        Ok(snapshot)
    }

    /// Engine-owned result snapshot schema version.
    #[must_use]
    pub const fn schema_version(&self) -> u16 {
        PROFILE_RESULTS_SCHEMA_VERSION
    }

    /// Stable caller-owned identity of the evaluated profile.
    #[must_use]
    pub const fn profile_identity(&self) -> &ProfileIdentity {
        &self.profile_identity
    }

    /// Derived slots in deterministic declaration order.
    #[must_use]
    pub fn derived_values(&self) -> &[Option<ProfileValueSnapshot>] {
        &self.derived_values
    }

    /// Materialized outputs in deterministic declaration order.
    #[must_use]
    pub fn outputs(&self) -> &[ProfileValueSnapshot] {
        &self.outputs
    }

    /// Pure deterministic work units charged by the original evaluation.
    #[must_use]
    pub const fn work_units(&self) -> u64 {
        self.work_units
    }

    /// Validate local structure and aggregate retained-unit bounds.
    ///
    /// This does not establish that the diagnostics correspond to a profile
    /// definition not included in the snapshot.
    pub fn validate_structure(&self) -> Result<(), ProfileSnapshotError> {
        if self.derived_values.len() > MAX_PROFILE_DERIVED as usize {
            return Err(invalid(
                "derived diagnostic slot count exceeds the profile hard ceiling",
            ));
        }
        if self.outputs.len() > MAX_PROFILE_OUTPUTS as usize {
            return Err(invalid(
                "profile diagnostic output count exceeds the profile hard ceiling",
            ));
        }
        if self.work_units > MAX_PROFILE_WORK_UNITS {
            return Err(invalid(
                "profile diagnostic work count exceeds the profile hard ceiling",
            ));
        }
        let mut units = 0_usize;
        for value in &self.derived_values {
            add_snapshot_units(&mut units, 1)?;
            if let Some(value) = value {
                validate_value(value, &mut units)?;
            }
        }
        for value in &self.outputs {
            add_snapshot_units(&mut units, 1)?;
            validate_value(value, &mut units)?;
        }
        if units > MAX_SERDE_PROFILE_RESULT_UNITS {
            return Err(ProfileSnapshotError::ResourceLimit {
                limit: MAX_SERDE_PROFILE_RESULT_UNITS,
                attempted: units,
            });
        }
        Ok(())
    }
}

/// Owned, versioned diagnostics copied from one canonical profile sampling call.
///
/// Raw values and canonical FDN traces use sample declaration order. Shared
/// `BudgetUsage` and `TraceUsage` remain batch-wide, not per-expression
/// counters. This snapshot cannot reconstruct a live pointer-bound
/// [`ProfileSampled`] result or its profile definition.
#[derive(Debug, Eq, PartialEq)]
pub struct ProfileSampledSnapshot {
    profile_identity: ProfileIdentity,
    raw_values: Vec<Vec<i128>>,
    traces: Vec<EvaluationTrace>,
    budget_usage: BudgetUsage,
    trace_usage: TraceUsage,
}

impl ProfileSampledSnapshot {
    /// Copy canonical profile samples into bounded, owned diagnostics.
    pub fn capture(sampled: &ProfileSampled<'_>) -> Result<Self, ProfileSnapshotError> {
        validate_sampled_parts(
            sampled.raw_values(),
            sampled.traces(),
            sampled.budget_usage(),
            sampled.trace_usage(),
        )?;
        let mut remaining = MAX_SERDE_PROFILE_RESULT_UNITS;

        let mut raw_values = Vec::new();
        raw_values
            .try_reserve_exact(sampled.raw_values().len())
            .map_err(|_| ProfileSnapshotError::AllocationFailed {
                collection: "sampled raw-value pools",
            })?;
        for values in sampled.raw_values() {
            let attempted = values
                .len()
                .checked_add(1)
                .ok_or_else(|| invalid("sampled raw-value unit count overflow"))?;
            charge_capture(&mut remaining, attempted)?;
            raw_values.push(try_copy_slice(values, "sampled raw values")?);
        }

        let mut traces = Vec::new();
        traces
            .try_reserve_exact(sampled.traces().len())
            .map_err(|_| ProfileSnapshotError::AllocationFailed {
                collection: "sampled evaluation traces",
            })?;
        for trace in sampled.traces() {
            let units = snapshot_trace_units(trace)
                .map_err(|_| invalid("sampled trace unit count overflow"))?;
            let attempted = units
                .checked_add(1)
                .ok_or_else(|| invalid("sampled trace unit count overflow"))?;
            charge_capture(&mut remaining, attempted)?;
            traces.push(try_clone_trace(trace)?);
        }

        let snapshot = Self {
            profile_identity: try_copy_identity(sampled.profile().identity())?,
            raw_values,
            traces,
            budget_usage: sampled.budget_usage(),
            trace_usage: sampled.trace_usage(),
        };
        snapshot.validate_structure()?;
        Ok(snapshot)
    }

    /// Engine-owned result snapshot schema version.
    #[must_use]
    pub const fn schema_version(&self) -> u16 {
        PROFILE_RESULTS_SCHEMA_VERSION
    }

    /// Stable caller-owned identity of the sampled profile.
    #[must_use]
    pub const fn profile_identity(&self) -> &ProfileIdentity {
        &self.profile_identity
    }

    /// Raw face values in sample declaration order.
    #[must_use]
    pub fn raw_values(&self) -> &[Vec<i128>] {
        &self.raw_values
    }

    /// Canonical detailed FDN traces in sample declaration order.
    #[must_use]
    pub fn traces(&self) -> &[EvaluationTrace] {
        &self.traces
    }

    /// Shared batch-wide work, logical draws, and provider calls.
    #[must_use]
    pub const fn budget_usage(&self) -> BudgetUsage {
        self.budget_usage
    }

    /// Shared batch-wide retained-trace usage.
    #[must_use]
    pub const fn trace_usage(&self) -> TraceUsage {
        self.trace_usage
    }

    /// Validate local trace/raw agreement, counter coverage, and aggregate bounds.
    ///
    /// Validation is structural only; it is not RNG replay or proof against an
    /// absent profile definition.
    pub fn validate_structure(&self) -> Result<(), ProfileSnapshotError> {
        validate_sampled_parts(
            &self.raw_values,
            &self.traces,
            self.budget_usage,
            self.trace_usage,
        )
    }
}

impl Serialize for ProfileValueSnapshot {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Integer(value) => serializer.serialize_newtype_variant(
                "ProfileValueSnapshot",
                0,
                "integer",
                &DecimalI128(*value),
            ),
            Self::IntegerList(values) => serializer.serialize_newtype_variant(
                "ProfileValueSnapshot",
                1,
                "integer_list",
                &DecimalI128Values(values),
            ),
            Self::Boolean(value) => {
                serializer.serialize_newtype_variant("ProfileValueSnapshot", 2, "boolean", value)
            }
            Self::OptionalInteger(value) => serializer.serialize_newtype_variant(
                "ProfileValueSnapshot",
                3,
                "optional_integer",
                &OptionalDecimalI128(*value),
            ),
            Self::OptionalIntegerRange(value) => serializer.serialize_newtype_variant(
                "ProfileValueSnapshot",
                4,
                "optional_integer_range",
                &OptionalIntegerRangeRef(*value),
            ),
        }
    }
}

impl<'de> Deserialize<'de> for ProfileValueSnapshot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        ValueSnapshotSeed {
            maximum_units: MAX_SERDE_PROFILE_RESULT_UNITS,
        }
        .deserialize(deserializer)
        .map(|(value, _)| value)
    }
}

impl Serialize for ProfileEvaluationSnapshot {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.validate_structure()
            .map_err(serde::ser::Error::custom)?;
        let mut structure = serializer.serialize_struct("ProfileEvaluationSnapshot", 5)?;
        structure.serialize_field("schema_version", &PROFILE_RESULTS_SCHEMA_VERSION)?;
        structure.serialize_field("profile_identity", &self.profile_identity)?;
        structure.serialize_field("derived_values", &self.derived_values)?;
        structure.serialize_field("outputs", &self.outputs)?;
        structure.serialize_field("work_units", &self.work_units)?;
        structure.end()
    }
}

impl<'de> Deserialize<'de> for ProfileEvaluationSnapshot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_struct(
            "ProfileEvaluationSnapshot",
            &[
                "schema_version",
                "profile_identity",
                "derived_values",
                "outputs",
                "work_units",
            ],
            EvaluationSnapshotVisitor,
        )
    }
}

impl Serialize for ProfileSampledSnapshot {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.validate_structure()
            .map_err(serde::ser::Error::custom)?;
        let mut structure = serializer.serialize_struct("ProfileSampledSnapshot", 6)?;
        structure.serialize_field("schema_version", &PROFILE_RESULTS_SCHEMA_VERSION)?;
        structure.serialize_field("profile_identity", &self.profile_identity)?;
        structure.serialize_field("raw_values", &RawPoolsRef(&self.raw_values))?;
        structure.serialize_field("traces", &self.traces)?;
        structure.serialize_field("budget_usage", &self.budget_usage)?;
        structure.serialize_field("trace_usage", &self.trace_usage)?;
        structure.end()
    }
}

impl<'de> Deserialize<'de> for ProfileSampledSnapshot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_struct(
            "ProfileSampledSnapshot",
            &[
                "schema_version",
                "profile_identity",
                "raw_values",
                "traces",
                "budget_usage",
                "trace_usage",
            ],
            SampledSnapshotVisitor,
        )
    }
}

struct DecimalI128(i128);

impl Serialize for DecimalI128 {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        crate::serialization::decimal_i128::serialize(&self.0, serializer)
    }
}

struct DecimalI128Values<'a>(&'a [i128]);

impl Serialize for DecimalI128Values<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut sequence = serializer.serialize_seq(Some(self.0.len()))?;
        for &value in self.0 {
            sequence.serialize_element(&DecimalI128(value))?;
        }
        sequence.end()
    }
}

struct RawPoolsRef<'a>(&'a [Vec<i128>]);

impl Serialize for RawPoolsRef<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut sequence = serializer.serialize_seq(Some(self.0.len()))?;
        for values in self.0 {
            sequence.serialize_element(&DecimalI128Values(values))?;
        }
        sequence.end()
    }
}

struct OptionalDecimalI128(Option<i128>);

impl Serialize for OptionalDecimalI128 {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self.0 {
            Some(value) => serializer.serialize_some(&DecimalI128(value)),
            None => serializer.serialize_none(),
        }
    }
}

struct RangeRef(IntegerRange);

impl Serialize for RangeRef {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut structure = serializer.serialize_struct("IntegerRange", 2)?;
        structure.serialize_field("lower", &DecimalI128(self.0.lower()))?;
        structure.serialize_field("upper", &DecimalI128(self.0.upper()))?;
        structure.end()
    }
}

struct OptionalIntegerRangeRef(Option<IntegerRange>);

impl Serialize for OptionalIntegerRangeRef {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self.0 {
            Some(range) => serializer.serialize_some(&RangeRef(range)),
            None => serializer.serialize_none(),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireIntegerRange {
    #[serde(with = "crate::serialization::decimal_i128")]
    lower: i128,
    #[serde(with = "crate::serialization::decimal_i128")]
    upper: i128,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum ValueSnapshotKind {
    Integer,
    IntegerList,
    Boolean,
    OptionalInteger,
    OptionalIntegerRange,
}

struct I128Seed;

impl<'de> DeserializeSeed<'de> for I128Seed {
    type Value = i128;

    fn deserialize<D>(self, deserializer: D) -> Result<i128, D::Error>
    where
        D: Deserializer<'de>,
    {
        crate::serialization::decimal_i128::deserialize(deserializer)
    }
}

struct OptionalI128Seed;

impl<'de> DeserializeSeed<'de> for OptionalI128Seed {
    type Value = Option<i128>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_option(OptionalI128Visitor)
    }
}

struct OptionalI128Visitor;

impl<'de> Visitor<'de> for OptionalI128Visitor {
    type Value = Option<i128>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("null or a canonical signed decimal string")
    }

    fn visit_none<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(None)
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(None)
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        I128Seed.deserialize(deserializer).map(Some)
    }
}

struct I128ValuesSeed {
    maximum: usize,
    enforce_profile_list_ceiling: bool,
}

impl<'de> DeserializeSeed<'de> for I128ValuesSeed {
    type Value = (Vec<i128>, usize);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_seq(I128ValuesVisitor {
            maximum: if self.enforce_profile_list_ceiling {
                self.maximum.min(MAX_PROFILE_LIST_LENGTH as usize)
            } else {
                self.maximum
            },
        })
    }
}

struct I128ValuesVisitor {
    maximum: usize,
}

impl<'de> Visitor<'de> for I128ValuesVisitor {
    type Value = (Vec<i128>, usize);

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "at most {} signed profile values", self.maximum)
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut values = Vec::new();
        while values.len() < self.maximum {
            let Some(value) = sequence.next_element_seed(I128Seed)? else {
                let units = values.len();
                return Ok((values, units));
            };
            values.try_reserve(1).map_err(|_| {
                de::Error::custom("unable to reserve bounded profile integer-list values")
            })?;
            values.push(value);
        }
        if sequence.next_element_seed(I128Seed)?.is_some() {
            return Err(de::Error::custom(
                "profile integer list exceeds its remaining snapshot units or list ceiling",
            ));
        }
        let units = values.len();
        Ok((values, units))
    }
}

struct ValueSnapshotSeed {
    maximum_units: usize,
}

impl<'de> DeserializeSeed<'de> for ValueSnapshotSeed {
    type Value = (ProfileValueSnapshot, usize);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_enum(
            "ProfileValueSnapshot",
            &[
                "integer",
                "integer_list",
                "boolean",
                "optional_integer",
                "optional_integer_range",
            ],
            ValueSnapshotVisitor {
                maximum_units: self.maximum_units,
            },
        )
    }
}

struct ValueSnapshotVisitor {
    maximum_units: usize,
}

impl<'de> Visitor<'de> for ValueSnapshotVisitor {
    type Value = (ProfileValueSnapshot, usize);

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an externally tagged typed FDN profile value")
    }

    fn visit_enum<A>(self, data: A) -> Result<Self::Value, A::Error>
    where
        A: EnumAccess<'de>,
    {
        let (kind, variant) = data.variant::<ValueSnapshotKind>()?;
        if self.maximum_units == 0 {
            return Err(de::Error::custom(
                "profile value exceeds the remaining snapshot Serde units",
            ));
        }
        Ok(match kind {
            ValueSnapshotKind::Integer => (
                ProfileValueSnapshot::Integer(variant.newtype_variant_seed(I128Seed)?),
                1,
            ),
            ValueSnapshotKind::IntegerList => {
                let (values, units) = variant.newtype_variant_seed(I128ValuesSeed {
                    maximum: self.maximum_units - 1,
                    enforce_profile_list_ceiling: true,
                })?;
                (ProfileValueSnapshot::IntegerList(values), units + 1)
            }
            ValueSnapshotKind::Boolean => (
                ProfileValueSnapshot::Boolean(variant.newtype_variant::<bool>()?),
                1,
            ),
            ValueSnapshotKind::OptionalInteger => (
                ProfileValueSnapshot::OptionalInteger(
                    variant.newtype_variant_seed(OptionalI128Seed)?,
                ),
                1,
            ),
            ValueSnapshotKind::OptionalIntegerRange => {
                let value = variant.newtype_variant::<Option<WireIntegerRange>>()?;
                let range = value
                    .map(|range| {
                        IntegerRange::new(range.lower, range.upper).ok_or_else(|| {
                            de::Error::custom(
                                "profile result range lower bound exceeds upper bound",
                            )
                        })
                    })
                    .transpose()?;
                (ProfileValueSnapshot::OptionalIntegerRange(range), 1)
            }
        })
    }
}

struct OptionalValueSeed {
    maximum_units: usize,
}

impl<'de> DeserializeSeed<'de> for OptionalValueSeed {
    type Value = (Option<ProfileValueSnapshot>, usize);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_option(OptionalValueVisitor {
            maximum_units: self.maximum_units,
        })
    }
}

struct OptionalValueVisitor {
    maximum_units: usize,
}

impl<'de> Visitor<'de> for OptionalValueVisitor {
    type Value = (Option<ProfileValueSnapshot>, usize);

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("null for an unevaluated derived slot or a typed profile value")
    }

    fn visit_none<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        if self.maximum_units == 0 {
            return Err(E::custom("derived slot exceeds remaining snapshot units"));
        }
        Ok((None, 1))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        self.visit_none()
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        ValueSnapshotSeed {
            maximum_units: self.maximum_units,
        }
        .deserialize(deserializer)
        .map(|(value, units)| (Some(value), units))
    }
}

struct RejectExtraSeed;

impl<'de> DeserializeSeed<'de> for RejectExtraSeed {
    type Value = ();

    fn deserialize<D>(self, _deserializer: D) -> Result<(), D::Error>
    where
        D: Deserializer<'de>,
    {
        Err(de::Error::custom(
            "sequence exceeds the profile snapshot limit",
        ))
    }
}

struct DerivedValuesSeed {
    maximum_units: usize,
}

impl<'de> DeserializeSeed<'de> for DerivedValuesSeed {
    type Value = (Vec<Option<ProfileValueSnapshot>>, usize);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_seq(DerivedValuesVisitor {
            maximum_units: self.maximum_units,
        })
    }
}

struct DerivedValuesVisitor {
    maximum_units: usize,
}

impl<'de> Visitor<'de> for DerivedValuesVisitor {
    type Value = (Vec<Option<ProfileValueSnapshot>>, usize);

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "at most {MAX_PROFILE_DERIVED} derived profile slots"
        )
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut values = Vec::new();
        let mut remaining = self.maximum_units;
        while values.len() < MAX_PROFILE_DERIVED as usize {
            values.try_reserve(1).map_err(|_| {
                de::Error::custom("unable to reserve bounded profile derived slots")
            })?;
            let Some((value, units)) = sequence.next_element_seed(OptionalValueSeed {
                maximum_units: remaining,
            })?
            else {
                return Ok((values, self.maximum_units - remaining));
            };
            remaining = remaining.checked_sub(units).ok_or_else(|| {
                de::Error::custom("derived slots exceed remaining snapshot Serde units")
            })?;
            values.push(value);
        }
        if sequence.next_element_seed(RejectExtraSeed)?.is_some() {
            return Err(de::Error::custom("too many derived profile slots"));
        }
        Ok((values, self.maximum_units - remaining))
    }
}

struct OutputValuesSeed {
    maximum_units: usize,
}

impl<'de> DeserializeSeed<'de> for OutputValuesSeed {
    type Value = (Vec<ProfileValueSnapshot>, usize);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_seq(OutputValuesVisitor {
            maximum_units: self.maximum_units,
        })
    }
}

struct OutputValuesVisitor {
    maximum_units: usize,
}

impl<'de> Visitor<'de> for OutputValuesVisitor {
    type Value = (Vec<ProfileValueSnapshot>, usize);

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "at most {MAX_PROFILE_OUTPUTS} profile outputs")
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut values = Vec::new();
        let mut remaining = self.maximum_units;
        while values.len() < MAX_PROFILE_OUTPUTS as usize {
            values
                .try_reserve(1)
                .map_err(|_| de::Error::custom("unable to reserve bounded profile outputs"))?;
            let Some((value, units)) = sequence.next_element_seed(ValueSnapshotSeed {
                maximum_units: remaining,
            })?
            else {
                return Ok((values, self.maximum_units - remaining));
            };
            remaining = remaining.checked_sub(units).ok_or_else(|| {
                de::Error::custom("outputs exceed remaining snapshot Serde units")
            })?;
            values.push(value);
        }
        if sequence.next_element_seed(RejectExtraSeed)?.is_some() {
            return Err(de::Error::custom("too many profile output slots"));
        }
        Ok((values, self.maximum_units - remaining))
    }
}

struct RawPoolSeed {
    maximum_units: usize,
}

impl<'de> DeserializeSeed<'de> for RawPoolSeed {
    type Value = (Vec<i128>, usize);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        if self.maximum_units == 0 {
            return Err(de::Error::custom(
                "raw-value pool exceeds remaining snapshot Serde units",
            ));
        }
        I128ValuesSeed {
            maximum: self.maximum_units - 1,
            enforce_profile_list_ceiling: false,
        }
        .deserialize(deserializer)
        .map(|(values, units)| (values, units + 1))
    }
}

struct RawValuesSeed {
    maximum_units: usize,
}

impl<'de> DeserializeSeed<'de> for RawValuesSeed {
    type Value = (Vec<Vec<i128>>, usize);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_seq(RawValuesVisitor {
            maximum_units: self.maximum_units,
        })
    }
}

struct RawValuesVisitor {
    maximum_units: usize,
}

impl<'de> Visitor<'de> for RawValuesVisitor {
    type Value = (Vec<Vec<i128>>, usize);

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "at most {MAX_PROFILE_SAMPLES} sampled raw-value pools"
        )
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut values = Vec::new();
        let mut remaining = self.maximum_units;
        while values.len() < MAX_PROFILE_SAMPLES as usize {
            values.try_reserve(1).map_err(|_| {
                de::Error::custom("unable to reserve bounded sampled raw-value pools")
            })?;
            let Some((pool, units)) = sequence.next_element_seed(RawPoolSeed {
                maximum_units: remaining,
            })?
            else {
                return Ok((values, self.maximum_units - remaining));
            };
            remaining = remaining.checked_sub(units).ok_or_else(|| {
                de::Error::custom("raw values exceed remaining snapshot Serde units")
            })?;
            values.push(pool);
        }
        if sequence.next_element_seed(RejectExtraSeed)?.is_some() {
            return Err(de::Error::custom("too many sampled raw-value pools"));
        }
        Ok((values, self.maximum_units - remaining))
    }
}

struct TracesSeed {
    maximum_units: usize,
}

impl<'de> DeserializeSeed<'de> for TracesSeed {
    type Value = (Vec<EvaluationTrace>, usize);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_seq(TracesVisitor {
            maximum_units: self.maximum_units,
        })
    }
}

struct TracesVisitor {
    maximum_units: usize,
}

impl<'de> Visitor<'de> for TracesVisitor {
    type Value = (Vec<EvaluationTrace>, usize);

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "at most {MAX_PROFILE_SAMPLES} FDN sample traces")
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut traces = Vec::new();
        let mut remaining = self.maximum_units;
        while traces.len() < MAX_PROFILE_SAMPLES as usize {
            traces
                .try_reserve(1)
                .map_err(|_| de::Error::custom("unable to reserve bounded sampled FDN traces"))?;
            let Some((trace, units)) = sequence.next_element_seed(
                EvaluationTrace::limited_serde_seed(remaining.saturating_sub(1)),
            )?
            else {
                return Ok((traces, self.maximum_units - remaining));
            };
            let charged = units.checked_add(1).ok_or_else(|| {
                de::Error::custom("trace unit count overflow in profile snapshot")
            })?;
            remaining = remaining
                .checked_sub(charged)
                .ok_or_else(|| de::Error::custom("traces exceed remaining snapshot Serde units"))?;
            traces.push(trace);
        }
        if sequence.next_element_seed(RejectExtraSeed)?.is_some() {
            return Err(de::Error::custom("too many FDN sample traces"));
        }
        Ok((traces, self.maximum_units - remaining))
    }
}

#[derive(serde::Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum EvaluationSnapshotField {
    SchemaVersion,
    ProfileIdentity,
    DerivedValues,
    Outputs,
    WorkUnits,
}

struct EvaluationSnapshotVisitor;

impl EvaluationSnapshotVisitor {
    fn finish<E>(
        version: Option<u16>,
        identity: Option<ProfileIdentity>,
        derived_values: Option<Vec<Option<ProfileValueSnapshot>>>,
        outputs: Option<Vec<ProfileValueSnapshot>>,
        work_units: Option<u64>,
    ) -> Result<ProfileEvaluationSnapshot, E>
    where
        E: de::Error,
    {
        let version = version.ok_or_else(|| E::missing_field("schema_version"))?;
        check_snapshot_version::<E>(version)?;
        let snapshot = ProfileEvaluationSnapshot {
            profile_identity: identity.ok_or_else(|| E::missing_field("profile_identity"))?,
            derived_values: derived_values.ok_or_else(|| E::missing_field("derived_values"))?,
            outputs: outputs.ok_or_else(|| E::missing_field("outputs"))?,
            work_units: work_units.ok_or_else(|| E::missing_field("work_units"))?,
        };
        snapshot.validate_structure().map_err(E::custom)?;
        Ok(snapshot)
    }
}

impl<'de> Visitor<'de> for EvaluationSnapshotVisitor {
    type Value = ProfileEvaluationSnapshot;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a versioned owned FDN profile evaluation snapshot")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut version = None;
        let mut identity = None;
        let mut derived_values = None;
        let mut outputs = None;
        let mut work_units = None;
        let mut remaining = MAX_SERDE_PROFILE_RESULT_UNITS;
        while let Some(field) = map.next_key::<EvaluationSnapshotField>()? {
            match field {
                EvaluationSnapshotField::SchemaVersion => {
                    if version.is_some() {
                        return Err(de::Error::duplicate_field("schema_version"));
                    }
                    version = Some(map.next_value::<u16>()?);
                }
                EvaluationSnapshotField::ProfileIdentity => {
                    if identity.is_some() {
                        return Err(de::Error::duplicate_field("profile_identity"));
                    }
                    identity = Some(map.next_value::<ProfileIdentity>()?);
                }
                EvaluationSnapshotField::DerivedValues => {
                    if derived_values.is_some() {
                        return Err(de::Error::duplicate_field("derived_values"));
                    }
                    let (values, units) = map.next_value_seed(DerivedValuesSeed {
                        maximum_units: remaining,
                    })?;
                    remaining = remaining.checked_sub(units).ok_or_else(|| {
                        de::Error::custom("derived values exceed snapshot Serde limit")
                    })?;
                    derived_values = Some(values);
                }
                EvaluationSnapshotField::Outputs => {
                    if outputs.is_some() {
                        return Err(de::Error::duplicate_field("outputs"));
                    }
                    let (values, units) = map.next_value_seed(OutputValuesSeed {
                        maximum_units: remaining,
                    })?;
                    remaining = remaining
                        .checked_sub(units)
                        .ok_or_else(|| de::Error::custom("outputs exceed snapshot Serde limit"))?;
                    outputs = Some(values);
                }
                EvaluationSnapshotField::WorkUnits => {
                    if work_units.is_some() {
                        return Err(de::Error::duplicate_field("work_units"));
                    }
                    work_units = Some(map.next_value::<u64>()?);
                }
            }
        }
        Self::finish(version, identity, derived_values, outputs, work_units)
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let version = sequence.next_element::<u16>()?;
        let identity = sequence.next_element::<ProfileIdentity>()?;
        let mut remaining = MAX_SERDE_PROFILE_RESULT_UNITS;
        let derived_values = sequence
            .next_element_seed(DerivedValuesSeed {
                maximum_units: remaining,
            })?
            .map(|(values, units)| {
                remaining = remaining.saturating_sub(units);
                values
            });
        let outputs = sequence
            .next_element_seed(OutputValuesSeed {
                maximum_units: remaining,
            })?
            .map(|(values, units)| {
                remaining = remaining.saturating_sub(units);
                values
            });
        let work_units = sequence.next_element::<u64>()?;
        Self::finish(version, identity, derived_values, outputs, work_units)
    }
}

#[derive(serde::Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum SampledSnapshotField {
    SchemaVersion,
    ProfileIdentity,
    RawValues,
    Traces,
    BudgetUsage,
    TraceUsage,
}

struct SampledSnapshotVisitor;

impl SampledSnapshotVisitor {
    fn finish<E>(
        version: Option<u16>,
        identity: Option<ProfileIdentity>,
        raw_values: Option<Vec<Vec<i128>>>,
        traces: Option<Vec<EvaluationTrace>>,
        budget_usage: Option<BudgetUsage>,
        trace_usage: Option<TraceUsage>,
    ) -> Result<ProfileSampledSnapshot, E>
    where
        E: de::Error,
    {
        let version = version.ok_or_else(|| E::missing_field("schema_version"))?;
        check_snapshot_version::<E>(version)?;
        let snapshot = ProfileSampledSnapshot {
            profile_identity: identity.ok_or_else(|| E::missing_field("profile_identity"))?,
            raw_values: raw_values.ok_or_else(|| E::missing_field("raw_values"))?,
            traces: traces.ok_or_else(|| E::missing_field("traces"))?,
            budget_usage: budget_usage.ok_or_else(|| E::missing_field("budget_usage"))?,
            trace_usage: trace_usage.ok_or_else(|| E::missing_field("trace_usage"))?,
        };
        snapshot.validate_structure().map_err(E::custom)?;
        Ok(snapshot)
    }
}

impl<'de> Visitor<'de> for SampledSnapshotVisitor {
    type Value = ProfileSampledSnapshot;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a versioned owned FDN profile sampling snapshot")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut version = None;
        let mut identity = None;
        let mut raw_values = None;
        let mut traces = None;
        let mut budget_usage = None;
        let mut trace_usage = None;
        let mut remaining = MAX_SERDE_PROFILE_RESULT_UNITS;
        while let Some(field) = map.next_key::<SampledSnapshotField>()? {
            match field {
                SampledSnapshotField::SchemaVersion => {
                    if version.is_some() {
                        return Err(de::Error::duplicate_field("schema_version"));
                    }
                    version = Some(map.next_value::<u16>()?);
                }
                SampledSnapshotField::ProfileIdentity => {
                    if identity.is_some() {
                        return Err(de::Error::duplicate_field("profile_identity"));
                    }
                    identity = Some(map.next_value::<ProfileIdentity>()?);
                }
                SampledSnapshotField::RawValues => {
                    if raw_values.is_some() {
                        return Err(de::Error::duplicate_field("raw_values"));
                    }
                    let (values, units) = map.next_value_seed(RawValuesSeed {
                        maximum_units: remaining,
                    })?;
                    remaining = remaining.checked_sub(units).ok_or_else(|| {
                        de::Error::custom("raw values exceed snapshot Serde limit")
                    })?;
                    raw_values = Some(values);
                }
                SampledSnapshotField::Traces => {
                    if traces.is_some() {
                        return Err(de::Error::duplicate_field("traces"));
                    }
                    let (values, units) = map.next_value_seed(TracesSeed {
                        maximum_units: remaining,
                    })?;
                    remaining = remaining
                        .checked_sub(units)
                        .ok_or_else(|| de::Error::custom("traces exceed snapshot Serde limit"))?;
                    traces = Some(values);
                }
                SampledSnapshotField::BudgetUsage => {
                    if budget_usage.is_some() {
                        return Err(de::Error::duplicate_field("budget_usage"));
                    }
                    budget_usage = Some(map.next_value::<BudgetUsage>()?);
                }
                SampledSnapshotField::TraceUsage => {
                    if trace_usage.is_some() {
                        return Err(de::Error::duplicate_field("trace_usage"));
                    }
                    trace_usage = Some(map.next_value::<TraceUsage>()?);
                }
            }
        }
        Self::finish(
            version,
            identity,
            raw_values,
            traces,
            budget_usage,
            trace_usage,
        )
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let version = sequence.next_element::<u16>()?;
        let identity = sequence.next_element::<ProfileIdentity>()?;
        let mut remaining = MAX_SERDE_PROFILE_RESULT_UNITS;
        let raw_values = sequence
            .next_element_seed(RawValuesSeed {
                maximum_units: remaining,
            })?
            .map(|(values, units)| {
                remaining = remaining.saturating_sub(units);
                values
            });
        let traces = sequence
            .next_element_seed(TracesSeed {
                maximum_units: remaining,
            })?
            .map(|(values, units)| {
                remaining = remaining.saturating_sub(units);
                values
            });
        let budget_usage = sequence.next_element::<BudgetUsage>()?;
        let trace_usage = sequence.next_element::<TraceUsage>()?;
        Self::finish(
            version,
            identity,
            raw_values,
            traces,
            budget_usage,
            trace_usage,
        )
    }
}

fn check_snapshot_version<E: de::Error>(version: u16) -> Result<(), E> {
    if version != PROFILE_RESULTS_SCHEMA_VERSION {
        return Err(E::custom(
            "unsupported FDN profile result snapshot schema version",
        ));
    }
    Ok(())
}

fn collect_derived_identities(
    profile: &Profile,
) -> Result<Vec<Option<DerivedId>>, ProfileSnapshotError> {
    let mut identities = Vec::new();
    identities
        .try_reserve_exact(profile.derived().len())
        .map_err(|_| ProfileSnapshotError::AllocationFailed {
            collection: "derived declaration identity map",
        })?;
    identities.resize(profile.derived().len(), None);
    for definition in profile.derived() {
        visit_operation_refs(definition.operation(), &mut |reference| {
            if let ValueRef::Derived(identity) = reference {
                record_derived_identity(&mut identities, identity)?;
            }
            Ok(())
        })?;
    }
    for output in profile.outputs() {
        if let ValueRef::Derived(identity) = output.source() {
            record_derived_identity(&mut identities, identity)?;
        }
    }
    Ok(identities)
}

fn record_derived_identity(
    identities: &mut [Option<DerivedId>],
    identity: DerivedId,
) -> Result<(), ProfileSnapshotError> {
    let index = usize::try_from(identity.index())
        .map_err(|_| invalid("derived identity is not representable"))?;
    let slot = identities
        .get_mut(index)
        .ok_or_else(|| invalid("derived identity lies outside the profile declaration"))?;
    if slot.is_some_and(|existing| existing != identity) {
        return Err(invalid("derived slot has conflicting stable identities"));
    }
    *slot = Some(identity);
    Ok(())
}

fn visit_operation_refs(
    operation: &PureOperation,
    visitor: &mut impl FnMut(ValueRef) -> Result<(), ProfileSnapshotError>,
) -> Result<(), ProfileSnapshotError> {
    match operation {
        PureOperation::Sum { values }
        | PureOperation::UniqueFrequency { values, .. }
        | PureOperation::FirstMaximum { values, .. } => visitor(*values),
        PureOperation::Index { values, .. } => visitor(*values),
        PureOperation::Add { left, right }
        | PureOperation::Subtract { left, right }
        | PureOperation::Multiply { left, right }
        | PureOperation::Compare { left, right, .. }
        | PureOperation::BooleanAnd { left, right }
        | PureOperation::BooleanOr { left, right } => {
            visitor(*left)?;
            visitor(*right)
        }
        PureOperation::Sign { value }
        | PureOperation::Absolute { value }
        | PureOperation::BooleanNot { value }
        | PureOperation::OptionalIntegerIsSome { value }
        | PureOperation::OptionalIntegerExtract { value } => visitor(*value),
        PureOperation::InInclusiveRange {
            value,
            lower,
            upper,
        }
        | PureOperation::Clamp {
            value,
            lower,
            upper,
        } => {
            visitor(*value)?;
            visitor(*lower)?;
            visitor(*upper)
        }
        PureOperation::ClampOptionalRange { value, range } => {
            visitor(*value)?;
            visitor(*range)
        }
        PureOperation::OptionalIntegerOr { value, fallback } => {
            visitor(*value)?;
            visitor(*fallback)
        }
        PureOperation::Decision { cases, fallback } => {
            for case in cases {
                visitor(case.condition)?;
                visitor(case.result)?;
            }
            visitor(*fallback)
        }
    }
}

fn copy_profile_value(
    value: ProfileValue<'_>,
    remaining: &mut usize,
) -> Result<ProfileValueSnapshot, ProfileSnapshotError> {
    Ok(match value {
        ProfileValue::Integer(value) => ProfileValueSnapshot::Integer(value),
        ProfileValue::IntegerList(values) => {
            if values.len() > MAX_PROFILE_LIST_LENGTH as usize {
                return Err(invalid(
                    "profile integer list exceeds the hard profile list ceiling",
                ));
            }
            charge_capture(remaining, values.len())?;
            ProfileValueSnapshot::IntegerList(try_copy_slice(values, "profile integer values")?)
        }
        ProfileValue::Boolean(value) => ProfileValueSnapshot::Boolean(value),
        ProfileValue::OptionalInteger(value) => ProfileValueSnapshot::OptionalInteger(value),
        ProfileValue::OptionalIntegerRange(value) => {
            ProfileValueSnapshot::OptionalIntegerRange(value)
        }
    })
}

fn validate_value(
    value: &ProfileValueSnapshot,
    units: &mut usize,
) -> Result<(), ProfileSnapshotError> {
    if let ProfileValueSnapshot::IntegerList(values) = value {
        if values.len() > MAX_PROFILE_LIST_LENGTH as usize {
            return Err(invalid(
                "profile integer list exceeds the hard profile list ceiling",
            ));
        }
        add_snapshot_units(units, values.len())?;
    }
    Ok(())
}

fn validate_sampled_parts(
    raw_values: &[Vec<i128>],
    traces: &[EvaluationTrace],
    budget_usage: BudgetUsage,
    trace_usage: TraceUsage,
) -> Result<(), ProfileSnapshotError> {
    if raw_values.len() > MAX_PROFILE_SAMPLES as usize
        || traces.len() > MAX_PROFILE_SAMPLES as usize
    {
        return Err(invalid(
            "sampled profile declaration count exceeds the profile hard ceiling",
        ));
    }
    if raw_values.len() != traces.len() {
        return Err(invalid("sampled profile raw-value and trace counts differ"));
    }

    let mut units = 0_usize;
    let mut raw_count = 0_usize;
    let mut retained_trace_units = 0_usize;
    for (values, trace) in raw_values.iter().zip(traces) {
        let raw_sum = values.iter().try_fold(0_i128, |sum, value| {
            sum.checked_add(*value)
                .ok_or_else(|| invalid("sampled raw-value sum overflow"))
        })?;
        let expected_total = ExactRational::from_integer(raw_sum);
        raw_count = raw_count
            .checked_add(values.len())
            .ok_or_else(|| invalid("sampled raw-value count overflow"))?;
        if raw_count > MAX_PROFILE_SAMPLE_VALUES as usize {
            return Err(invalid(
                "sampled raw-value count exceeds the profile hard ceiling",
            ));
        }
        add_snapshot_units(&mut units, values.len().saturating_add(1))?;
        trace
            .validate_structure()
            .map_err(|_| invalid("sampled FDN trace is structurally invalid"))?;
        let trace_units = snapshot_trace_units(trace)
            .map_err(|_| invalid("sampled FDN trace unit count overflow"))?;
        retained_trace_units = retained_trace_units
            .checked_add(trace_units)
            .ok_or_else(|| invalid("sampled FDN trace unit count overflow"))?;
        add_snapshot_units(&mut units, trace_units.saturating_add(1))?;
        let [node] = trace.node_evaluations.as_slice() else {
            return Err(invalid(
                "profile sample trace must contain one fixed-pool scalar node",
            ));
        };
        if !matches!(node.operation, ScalarOperation::DicePool) {
            return Err(invalid(
                "profile sample trace root is not a fixed dice pool",
            ));
        }
        let pool = node
            .pool
            .as_ref()
            .ok_or_else(|| invalid("profile sample trace is missing its pool record"))?;
        if !pool.modifiers.is_empty()
            || pool.reduction != PoolReduction::Sum
            || pool.samples.len() != values.len()
            || pool.final_active.len() != values.len()
        {
            return Err(invalid(
                "profile sample trace shape differs from its fixed raw values",
            ));
        }
        for (raw, sampled) in values.iter().zip(&pool.samples) {
            if sampled.sampled_value != *raw
                || sampled.value != *raw
                || sampled.parent_id.is_some()
                || sampled.lineage != DieLineage::Initial
                || sampled.state != DieState::Active
                || !sampled.is_initial
            {
                return Err(invalid(
                    "profile sample raw values disagree with canonical trace samples",
                ));
            }
        }
        for (raw, active) in values.iter().zip(&pool.final_active) {
            if active.value != *raw {
                return Err(invalid(
                    "profile sample raw values disagree with final active trace values",
                ));
            }
        }
        if node.value != expected_total
            || pool.scalar_result != expected_total
            || trace.final_value != expected_total
        {
            return Err(invalid(
                "sampled raw-value sum disagrees with FDN pool, node, or final total",
            ));
        }
    }
    let expected_logical_draws = u64::try_from(raw_count)
        .map_err(|_| invalid("sampled raw-value count is not representable"))?;
    if budget_usage.logical_draws != expected_logical_draws {
        return Err(invalid(
            "shared logical draw counter differs from retained raw values",
        ));
    }
    let expected_trace_entries = u64::try_from(retained_trace_units)
        .map_err(|_| invalid("sampled FDN trace unit count is not representable"))?;
    if trace_usage.entries != expected_trace_entries {
        return Err(invalid(
            "shared trace counter differs from retained sample traces",
        ));
    }
    if units > MAX_SERDE_PROFILE_RESULT_UNITS {
        return Err(ProfileSnapshotError::ResourceLimit {
            limit: MAX_SERDE_PROFILE_RESULT_UNITS,
            attempted: units,
        });
    }
    Ok(())
}

fn try_clone_trace(trace: &EvaluationTrace) -> Result<EvaluationTrace, ProfileSnapshotError> {
    trace
        .validate_structure()
        .map_err(|_| invalid("cannot snapshot a structurally invalid FDN trace"))?;
    let mut node_evaluations = Vec::new();
    node_evaluations
        .try_reserve_exact(trace.node_evaluations.len())
        .map_err(|_| ProfileSnapshotError::AllocationFailed {
            collection: "sampled scalar trace nodes",
        })?;
    for node in &trace.node_evaluations {
        node_evaluations.push(crate::fdn::NodeTrace {
            node: node.node,
            operation: clone_scalar_operation(&node.operation)?,
            value: node.value,
            pool: node.pool.as_ref().map(try_clone_pool).transpose()?,
        });
    }
    Ok(EvaluationTrace {
        root: trace.root,
        node_evaluations,
        final_value: trace.final_value,
    })
}

fn clone_scalar_operation(
    operation: &ScalarOperation,
) -> Result<ScalarOperation, ProfileSnapshotError> {
    Ok(match operation {
        ScalarOperation::Integer { value } => ScalarOperation::Integer { value: *value },
        ScalarOperation::DicePool => ScalarOperation::DicePool,
        ScalarOperation::Unary { operator, operand } => ScalarOperation::Unary {
            operator: *operator,
            operand: *operand,
        },
        ScalarOperation::Binary {
            operator,
            left,
            right,
        } => ScalarOperation::Binary {
            operator: *operator,
            left: *left,
            right: *right,
        },
        ScalarOperation::Function {
            function,
            arguments,
        } => ScalarOperation::Function {
            function: *function,
            arguments: try_copy_slice(arguments, "trace function argument references")?,
        },
    })
}

fn try_clone_pool(
    pool: &crate::fdn::PoolTrace,
) -> Result<crate::fdn::PoolTrace, ProfileSnapshotError> {
    let mut samples = Vec::new();
    samples.try_reserve_exact(pool.samples.len()).map_err(|_| {
        ProfileSnapshotError::AllocationFailed {
            collection: "trace die samples",
        }
    })?;
    samples.extend(pool.samples.iter().cloned());
    let mut modifiers = Vec::new();
    modifiers
        .try_reserve_exact(pool.modifiers.len())
        .map_err(|_| ProfileSnapshotError::AllocationFailed {
            collection: "trace modifiers",
        })?;
    for modifier in &pool.modifiers {
        modifiers.push(crate::fdn::ModifierTrace {
            modifier_index: modifier.modifier_index,
            modifier: modifier.modifier.clone(),
            before: try_copy_slice(&modifier.before, "modifier before snapshots")?,
            after: try_copy_slice(&modifier.after, "modifier after snapshots")?,
            dropped_ids: try_copy_slice(&modifier.dropped_ids, "modifier dropped identities")?,
            replaced_ids: try_copy_slice(&modifier.replaced_ids, "modifier replaced identities")?,
            scalar_result: modifier.scalar_result,
        });
    }
    Ok(crate::fdn::PoolTrace {
        node: pool.node,
        face_kind: pool.face_kind,
        samples,
        modifiers,
        final_active: try_copy_slice(&pool.final_active, "pool final snapshots")?,
        reduction: pool.reduction,
        scalar_result: pool.scalar_result,
    })
}

fn try_copy_identity(identity: &ProfileIdentity) -> Result<ProfileIdentity, ProfileSnapshotError> {
    let namespace = try_copy_string(identity.namespace(), "profile identity namespace")?;
    let identifier = try_copy_string(identity.identifier(), "profile identity identifier")?;
    ProfileIdentity::new(namespace, identifier, identity.version().get())
        .map_err(|_| invalid("profile identity failed its checked constructor"))
}

fn try_copy_string(source: &str, collection: &'static str) -> Result<String, ProfileSnapshotError> {
    let mut value = String::new();
    value
        .try_reserve_exact(source.len())
        .map_err(|_| ProfileSnapshotError::AllocationFailed { collection })?;
    value.push_str(source);
    Ok(value)
}

fn charge_capture(remaining: &mut usize, amount: usize) -> Result<(), ProfileSnapshotError> {
    if amount > *remaining {
        let attempted = MAX_SERDE_PROFILE_RESULT_UNITS
            .saturating_sub(*remaining)
            .saturating_add(amount);
        return Err(ProfileSnapshotError::ResourceLimit {
            limit: MAX_SERDE_PROFILE_RESULT_UNITS,
            attempted,
        });
    }
    *remaining -= amount;
    Ok(())
}

fn add_snapshot_units(total: &mut usize, amount: usize) -> Result<(), ProfileSnapshotError> {
    *total = total
        .checked_add(amount)
        .ok_or_else(|| invalid("profile result snapshot unit count overflow"))?;
    if *total > MAX_SERDE_PROFILE_RESULT_UNITS {
        return Err(ProfileSnapshotError::ResourceLimit {
            limit: MAX_SERDE_PROFILE_RESULT_UNITS,
            attempted: *total,
        });
    }
    Ok(())
}

fn try_copy_slice<T: Copy>(
    values: &[T],
    collection: &'static str,
) -> Result<Vec<T>, ProfileSnapshotError> {
    let mut copied = Vec::new();
    copied
        .try_reserve_exact(values.len())
        .map_err(|_| ProfileSnapshotError::AllocationFailed { collection })?;
    copied.extend_from_slice(values);
    Ok(copied)
}

fn invalid(reason: &'static str) -> ProfileSnapshotError {
    ProfileSnapshotError::InvalidStructure { reason }
}
