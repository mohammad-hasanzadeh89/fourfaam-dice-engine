//! Stable, bounded Serde support for FDN evaluation configuration and traces.
//!
//! Trace records use one flat, ordered sequence. Every operation, reference,
//! pool, sample, modifier, snapshot, and lifecycle reference consumes one unit
//! of the aggregate wire cap; the decoder never trusts nested size hints.

use alloc::vec::Vec;
use core::fmt;

use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{Serialize, SerializeSeq, SerializeStruct, Serializer};

use crate::budget::BudgetUsage;
use crate::exact::{ExactRational, RoundingConfig, RoundingConvention, RoundingMode};
use crate::fdn::ast::{
    BinaryOperator, Comparison, Condition, Expression, FaceBound, Function, NodeId, PoolFaces,
    PoolModifier, RerollMode, ScalarNode, UnaryOperator,
};
use crate::fdn::limits::ExpressionLimits;

use super::{
    DieId, DieLineage, DieState, DieTrace, DieValueSnapshot, EvaluationConfig, EvaluationResult,
    EvaluationTrace, ModifierTrace, NodeTrace, PoolFaceKind, PoolReduction, PoolTrace,
    ScalarOperation, TraceUsage,
};

/// Stable schema version for FDN evaluation configuration and trace data.
pub const FDN_TRACE_SCHEMA_VERSION: u16 = 1;

/// Maximum aggregate number of trace records and references decoded or encoded.
///
/// This is a hard Serde safety bound, independent of runtime evaluation limits.
/// A flat sequence makes the limit aggregate while reading instead of allowing
/// many individually capped nested vectors to multiply their allocations.
pub const MAX_SERDE_TRACE_UNITS: usize = 1_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TraceValidationError {
    reason: &'static str,
}

impl TraceValidationError {
    const fn new(reason: &'static str) -> Self {
        Self { reason }
    }

    /// Stable diagnostic describing the first structural mismatch found.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        self.reason
    }
}

impl fmt::Display for TraceValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.reason)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for TraceValidationError {}

impl Serialize for EvaluationConfig {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        WireEvaluationConfig::from(*self).serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for EvaluationConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        WireEvaluationConfig::deserialize(deserializer).map(Into::into)
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireRoundingMode {
    Down,
    Up,
    HalfDown,
    HalfUp,
}

impl From<RoundingMode> for WireRoundingMode {
    fn from(value: RoundingMode) -> Self {
        match value {
            RoundingMode::Down => Self::Down,
            RoundingMode::Up => Self::Up,
            RoundingMode::HalfDown => Self::HalfDown,
            RoundingMode::HalfUp => Self::HalfUp,
        }
    }
}

impl From<WireRoundingMode> for RoundingMode {
    fn from(value: WireRoundingMode) -> Self {
        match value {
            WireRoundingMode::Down => Self::Down,
            WireRoundingMode::Up => Self::Up,
            WireRoundingMode::HalfDown => Self::HalfDown,
            WireRoundingMode::HalfUp => Self::HalfUp,
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireRoundingConvention {
    Directional,
    Magnitude,
}

impl From<RoundingConvention> for WireRoundingConvention {
    fn from(value: RoundingConvention) -> Self {
        match value {
            RoundingConvention::Directional => Self::Directional,
            RoundingConvention::Magnitude => Self::Magnitude,
        }
    }
}

impl From<WireRoundingConvention> for RoundingConvention {
    fn from(value: WireRoundingConvention) -> Self {
        match value {
            WireRoundingConvention::Directional => Self::Directional,
            WireRoundingConvention::Magnitude => Self::Magnitude,
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireRoundingConfig {
    mode: WireRoundingMode,
    convention: WireRoundingConvention,
    #[serde(
        serialize_with = "crate::serialization::option_decimal_u128::serialize",
        deserialize_with = "deserialize_required_option_decimal_u128"
    )]
    minimum_magnitude: Option<u128>,
}

fn deserialize_required_option_decimal_u128<'de, D>(
    deserializer: D,
) -> Result<Option<u128>, D::Error>
where
    D: Deserializer<'de>,
{
    crate::serialization::deserialize_required_option(deserializer).and_then(
        |value: Option<alloc::string::String>| {
            value
                .as_deref()
                .map(crate::serialization::decimal_u128::parse)
                .transpose()
                .map_err(de::Error::custom)
        },
    )
}

impl From<RoundingConfig> for WireRoundingConfig {
    fn from(value: RoundingConfig) -> Self {
        Self {
            mode: value.mode.into(),
            convention: value.convention.into(),
            minimum_magnitude: value.minimum_magnitude,
        }
    }
}

impl From<WireRoundingConfig> for RoundingConfig {
    fn from(value: WireRoundingConfig) -> Self {
        Self {
            mode: value.mode.into(),
            convention: value.convention.into(),
            minimum_magnitude: value.minimum_magnitude,
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireEvaluationConfig {
    expression_limits: ExpressionLimits,
    rounding: WireRoundingConfig,
    #[serde(deserialize_with = "crate::serialization::deserialize_required_option")]
    max_trace_entries: Option<u64>,
}

impl From<EvaluationConfig> for WireEvaluationConfig {
    fn from(value: EvaluationConfig) -> Self {
        Self {
            expression_limits: value.expression_limits,
            rounding: value.rounding.into(),
            max_trace_entries: value.max_trace_entries,
        }
    }
}

impl From<WireEvaluationConfig> for EvaluationConfig {
    fn from(value: WireEvaluationConfig) -> Self {
        Self {
            expression_limits: value.expression_limits,
            rounding: value.rounding.into(),
            max_trace_entries: value.max_trace_entries,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireRational {
    #[serde(with = "crate::serialization::decimal_i128")]
    numerator: i128,
    #[serde(with = "crate::serialization::decimal_u128")]
    denominator: u128,
}

impl From<ExactRational> for WireRational {
    fn from(value: ExactRational) -> Self {
        Self {
            numerator: value.numerator(),
            denominator: value.denominator(),
        }
    }
}

impl WireRational {
    fn into_exact(self) -> Result<ExactRational, &'static str> {
        let value = ExactRational::from_parts(self.numerator, self.denominator)
            .map_err(|_| "invalid exact rational denominator")?;
        if value.numerator() != self.numerator || value.denominator() != self.denominator {
            return Err("exact rational must be in canonical reduced form");
        }
        Ok(value)
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireComparison {
    Equal,
    NotEqual,
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
}

impl From<Comparison> for WireComparison {
    fn from(value: Comparison) -> Self {
        match value {
            Comparison::Equal => Self::Equal,
            Comparison::NotEqual => Self::NotEqual,
            Comparison::Greater => Self::Greater,
            Comparison::GreaterOrEqual => Self::GreaterOrEqual,
            Comparison::Less => Self::Less,
            Comparison::LessOrEqual => Self::LessOrEqual,
        }
    }
}

impl From<WireComparison> for Comparison {
    fn from(value: WireComparison) -> Self {
        match value {
            WireComparison::Equal => Self::Equal,
            WireComparison::NotEqual => Self::NotEqual,
            WireComparison::Greater => Self::Greater,
            WireComparison::GreaterOrEqual => Self::GreaterOrEqual,
            WireComparison::Less => Self::Less,
            WireComparison::LessOrEqual => Self::LessOrEqual,
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireCondition {
    comparison: WireComparison,
    #[serde(with = "crate::serialization::decimal_i128")]
    value: i128,
}

impl From<Condition> for WireCondition {
    fn from(value: Condition) -> Self {
        Self {
            comparison: value.comparison.into(),
            value: value.value,
        }
    }
}

impl From<WireCondition> for Condition {
    fn from(value: WireCondition) -> Self {
        Self::new(value.comparison.into(), value.value)
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireRerollMode {
    Once,
    Recursive,
}

impl From<RerollMode> for WireRerollMode {
    fn from(value: RerollMode) -> Self {
        match value {
            RerollMode::Once => Self::Once,
            RerollMode::Recursive => Self::Recursive,
        }
    }
}

impl From<WireRerollMode> for RerollMode {
    fn from(value: WireRerollMode) -> Self {
        match value {
            WireRerollMode::Once => Self::Once,
            WireRerollMode::Recursive => Self::Recursive,
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WireFaceBound {
    Minimum {
        #[serde(with = "crate::serialization::decimal_i128")]
        value: i128,
    },
    Maximum {
        #[serde(with = "crate::serialization::decimal_i128")]
        value: i128,
    },
}

impl From<FaceBound> for WireFaceBound {
    fn from(value: FaceBound) -> Self {
        match value {
            FaceBound::Minimum(value) => Self::Minimum { value },
            FaceBound::Maximum(value) => Self::Maximum { value },
        }
    }
}

impl From<WireFaceBound> for FaceBound {
    fn from(value: WireFaceBound) -> Self {
        match value {
            WireFaceBound::Minimum { value } => Self::Minimum(value),
            WireFaceBound::Maximum { value } => Self::Maximum(value),
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireBinaryOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
}

impl From<BinaryOperator> for WireBinaryOperator {
    fn from(value: BinaryOperator) -> Self {
        match value {
            BinaryOperator::Add => Self::Add,
            BinaryOperator::Subtract => Self::Subtract,
            BinaryOperator::Multiply => Self::Multiply,
            BinaryOperator::Divide => Self::Divide,
            BinaryOperator::Remainder => Self::Remainder,
        }
    }
}

impl From<WireBinaryOperator> for BinaryOperator {
    fn from(value: WireBinaryOperator) -> Self {
        match value {
            WireBinaryOperator::Add => Self::Add,
            WireBinaryOperator::Subtract => Self::Subtract,
            WireBinaryOperator::Multiply => Self::Multiply,
            WireBinaryOperator::Divide => Self::Divide,
            WireBinaryOperator::Remainder => Self::Remainder,
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireUnaryOperator {
    Plus,
    Minus,
}

impl From<UnaryOperator> for WireUnaryOperator {
    fn from(value: UnaryOperator) -> Self {
        match value {
            UnaryOperator::Plus => Self::Plus,
            UnaryOperator::Minus => Self::Minus,
        }
    }
}

impl From<WireUnaryOperator> for UnaryOperator {
    fn from(value: WireUnaryOperator) -> Self {
        match value {
            WireUnaryOperator::Plus => Self::Plus,
            WireUnaryOperator::Minus => Self::Minus,
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireFunction {
    Min,
    Max,
    Clamp,
    Abs,
    Floor,
    Ceil,
    Trunc,
    Round,
}

impl From<Function> for WireFunction {
    fn from(value: Function) -> Self {
        match value {
            Function::Min => Self::Min,
            Function::Max => Self::Max,
            Function::Clamp => Self::Clamp,
            Function::Abs => Self::Abs,
            Function::Floor => Self::Floor,
            Function::Ceil => Self::Ceil,
            Function::Trunc => Self::Trunc,
            Function::Round => Self::Round,
        }
    }
}

impl From<WireFunction> for Function {
    fn from(value: WireFunction) -> Self {
        match value {
            WireFunction::Min => Self::Min,
            WireFunction::Max => Self::Max,
            WireFunction::Clamp => Self::Clamp,
            WireFunction::Abs => Self::Abs,
            WireFunction::Floor => Self::Floor,
            WireFunction::Ceil => Self::Ceil,
            WireFunction::Trunc => Self::Trunc,
            WireFunction::Round => Self::Round,
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WireModifier {
    KeepHighest {
        count: u64,
    },
    KeepLowest {
        count: u64,
    },
    DropHighest {
        count: u64,
    },
    DropLowest {
        count: u64,
    },
    Reroll {
        mode: WireRerollMode,
        condition: WireCondition,
    },
    Explode {
        #[serde(deserialize_with = "crate::serialization::deserialize_required_option")]
        condition: Option<WireCondition>,
        #[serde(deserialize_with = "crate::serialization::deserialize_required_option")]
        max_extra_rolls: Option<u64>,
    },
    FaceBound {
        bound: WireFaceBound,
    },
    CountSuccess {
        condition: WireCondition,
    },
    CountFailure {
        condition: WireCondition,
    },
}

impl From<&PoolModifier> for WireModifier {
    fn from(value: &PoolModifier) -> Self {
        match value {
            PoolModifier::KeepHighest(count) => Self::KeepHighest { count: *count },
            PoolModifier::KeepLowest(count) => Self::KeepLowest { count: *count },
            PoolModifier::DropHighest(count) => Self::DropHighest { count: *count },
            PoolModifier::DropLowest(count) => Self::DropLowest { count: *count },
            PoolModifier::Reroll { mode, condition } => Self::Reroll {
                mode: (*mode).into(),
                condition: (*condition).into(),
            },
            PoolModifier::Explode {
                condition,
                max_extra_rolls,
            } => Self::Explode {
                condition: condition.map(Into::into),
                max_extra_rolls: *max_extra_rolls,
            },
            PoolModifier::FaceBound(bound) => Self::FaceBound {
                bound: (*bound).into(),
            },
            PoolModifier::CountSuccess(condition) => Self::CountSuccess {
                condition: (*condition).into(),
            },
            PoolModifier::CountFailure(condition) => Self::CountFailure {
                condition: (*condition).into(),
            },
        }
    }
}

impl From<WireModifier> for PoolModifier {
    fn from(value: WireModifier) -> Self {
        match value {
            WireModifier::KeepHighest { count } => Self::KeepHighest(count),
            WireModifier::KeepLowest { count } => Self::KeepLowest(count),
            WireModifier::DropHighest { count } => Self::DropHighest(count),
            WireModifier::DropLowest { count } => Self::DropLowest(count),
            WireModifier::Reroll { mode, condition } => Self::Reroll {
                mode: mode.into(),
                condition: condition.into(),
            },
            WireModifier::Explode {
                condition,
                max_extra_rolls,
            } => Self::Explode {
                condition: condition.map(Into::into),
                max_extra_rolls,
            },
            WireModifier::FaceBound { bound } => Self::FaceBound(bound.into()),
            WireModifier::CountSuccess { condition } => Self::CountSuccess(condition.into()),
            WireModifier::CountFailure { condition } => Self::CountFailure(condition.into()),
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WirePoolFaceKind {
    Standard { sides: u64 },
    Percentile,
    Fate,
    Custom { entries: u64 },
}

impl From<PoolFaceKind> for WirePoolFaceKind {
    fn from(value: PoolFaceKind) -> Self {
        match value {
            PoolFaceKind::Standard { sides } => Self::Standard { sides },
            PoolFaceKind::Percentile => Self::Percentile,
            PoolFaceKind::Fate => Self::Fate,
            PoolFaceKind::Custom { entries } => Self::Custom { entries },
        }
    }
}

impl From<WirePoolFaceKind> for PoolFaceKind {
    fn from(value: WirePoolFaceKind) -> Self {
        match value {
            WirePoolFaceKind::Standard { sides } => Self::Standard { sides },
            WirePoolFaceKind::Percentile => Self::Percentile,
            WirePoolFaceKind::Fate => Self::Fate,
            WirePoolFaceKind::Custom { entries } => Self::Custom { entries },
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WirePoolReduction {
    Sum,
    CountSuccess { condition: WireCondition },
    CountFailure { condition: WireCondition },
}

impl From<PoolReduction> for WirePoolReduction {
    fn from(value: PoolReduction) -> Self {
        match value {
            PoolReduction::Sum => Self::Sum,
            PoolReduction::CountSuccess(condition) => Self::CountSuccess {
                condition: condition.into(),
            },
            PoolReduction::CountFailure(condition) => Self::CountFailure {
                condition: condition.into(),
            },
        }
    }
}

impl From<WirePoolReduction> for PoolReduction {
    fn from(value: WirePoolReduction) -> Self {
        match value {
            WirePoolReduction::Sum => Self::Sum,
            WirePoolReduction::CountSuccess { condition } => Self::CountSuccess(condition.into()),
            WirePoolReduction::CountFailure { condition } => Self::CountFailure(condition.into()),
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireLineage {
    Initial,
    Reroll,
    Explosion,
}

impl From<DieLineage> for WireLineage {
    fn from(value: DieLineage) -> Self {
        match value {
            DieLineage::Initial => Self::Initial,
            DieLineage::Reroll => Self::Reroll,
            DieLineage::Explosion => Self::Explosion,
        }
    }
}

impl From<WireLineage> for DieLineage {
    fn from(value: WireLineage) -> Self {
        match value {
            WireLineage::Initial => Self::Initial,
            WireLineage::Reroll => Self::Reroll,
            WireLineage::Explosion => Self::Explosion,
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireDieState {
    Active,
    Replaced,
    Dropped,
}

impl From<DieState> for WireDieState {
    fn from(value: DieState) -> Self {
        match value {
            DieState::Active => Self::Active,
            DieState::Replaced => Self::Replaced,
            DieState::Dropped => Self::Dropped,
        }
    }
}

impl From<WireDieState> for DieState {
    fn from(value: WireDieState) -> Self {
        match value {
            WireDieState::Active => Self::Active,
            WireDieState::Replaced => Self::Replaced,
            WireDieState::Dropped => Self::Dropped,
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WireOperation {
    Integer {
        #[serde(with = "crate::serialization::decimal_i128")]
        value: i128,
    },
    DicePool,
    Unary {
        operator: WireUnaryOperator,
    },
    Binary {
        operator: WireBinaryOperator,
    },
    Function {
        function: WireFunction,
    },
}

impl From<&ScalarOperation> for WireOperation {
    fn from(value: &ScalarOperation) -> Self {
        match value {
            ScalarOperation::Integer { value } => Self::Integer { value: *value },
            ScalarOperation::DicePool => Self::DicePool,
            ScalarOperation::Unary { operator, .. } => Self::Unary {
                operator: (*operator).into(),
            },
            ScalarOperation::Binary { operator, .. } => Self::Binary {
                operator: (*operator).into(),
            },
            ScalarOperation::Function { function, .. } => Self::Function {
                function: (*function).into(),
            },
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WireEntry {
    Node {
        node: u32,
        operation: WireOperation,
        value: WireRational,
        reference_count: u32,
    },
    NodeReference {
        owner_node: u32,
        position: u32,
        child: u32,
    },
    Pool {
        owner_node: u32,
        face_kind: WirePoolFaceKind,
        reduction: WirePoolReduction,
        scalar_result: WireRational,
        sample_count: u32,
        modifier_count: u32,
        final_active_count: u32,
    },
    Sample {
        owner_node: u32,
        position: u32,
        id: u64,
        root_id: u64,
        #[serde(deserialize_with = "crate::serialization::deserialize_required_option")]
        parent_id: Option<u64>,
        lineage: WireLineage,
        is_initial: bool,
        face_index: u64,
        #[serde(with = "crate::serialization::decimal_i128")]
        sampled_value: i128,
        #[serde(with = "crate::serialization::decimal_i128")]
        value: i128,
        state: WireDieState,
    },
    Modifier {
        owner_node: u32,
        modifier_index: u32,
        modifier: WireModifier,
        #[serde(deserialize_with = "crate::serialization::deserialize_required_option")]
        scalar_result: Option<WireRational>,
        before_count: u32,
        after_count: u32,
        dropped_count: u32,
        replaced_count: u32,
    },
    ModifierSnapshot {
        owner_node: u32,
        modifier_index: u32,
        stage: WireSnapshotStage,
        position: u32,
        id: u64,
        #[serde(with = "crate::serialization::decimal_i128")]
        value: i128,
    },
    ModifierIdentity {
        owner_node: u32,
        modifier_index: u32,
        kind: WireIdentityKind,
        position: u32,
        id: u64,
    },
    FinalSnapshot {
        owner_node: u32,
        position: u32,
        id: u64,
        #[serde(with = "crate::serialization::decimal_i128")]
        value: i128,
    },
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireSnapshotStage {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireIdentityKind {
    Dropped,
    Replaced,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireTraceBody {
    root: u32,
    final_value: WireRational,
    #[serde(deserialize_with = "deserialize_entries")]
    entries: Vec<WireEntry>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireEvaluationTrace {
    schema_version: u16,
    fdn_version: u16,
    root: u32,
    final_value: WireRational,
    #[serde(deserialize_with = "deserialize_entries")]
    entries: Vec<WireEntry>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireEvaluationResult {
    schema_version: u16,
    fdn_version: u16,
    value: WireRational,
    trace: WireTraceBody,
    budget_usage: BudgetUsage,
    trace_usage: TraceUsage,
}

fn deserialize_entries<'de, D>(deserializer: D) -> Result<Vec<WireEntry>, D::Error>
where
    D: Deserializer<'de>,
{
    crate::serialization::deserialize_bounded_vec(deserializer, MAX_SERDE_TRACE_UNITS)
}

/// A private aggregate-headroom bridge for profile sampled-result decoding.
/// The result includes this trace's retained unit count so the containing
/// snapshot can charge it against its own shared budget before retaining it.
pub(crate) struct LimitedTraceSeed {
    maximum_units: usize,
}

impl EvaluationTrace {
    pub(crate) fn limited_serde_seed(maximum_units: usize) -> LimitedTraceSeed {
        LimitedTraceSeed { maximum_units }
    }
}

impl<'de> DeserializeSeed<'de> for LimitedTraceSeed {
    type Value = (EvaluationTrace, usize);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_struct(
            "EvaluationTrace",
            &[
                "schema_version",
                "fdn_version",
                "root",
                "final_value",
                "entries",
            ],
            LimitedTraceVisitor {
                maximum_units: self.maximum_units,
            },
        )
    }
}

struct LimitedTraceVisitor {
    maximum_units: usize,
}

#[derive(serde::Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum LimitedTraceField {
    SchemaVersion,
    FdnVersion,
    Root,
    FinalValue,
    Entries,
}

struct LimitedEntriesSeed {
    maximum_units: usize,
}

impl<'de> DeserializeSeed<'de> for LimitedEntriesSeed {
    type Value = Vec<WireEntry>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_seq(LimitedEntriesVisitor {
            maximum_units: self.maximum_units,
        })
    }
}

struct LimitedEntriesVisitor {
    maximum_units: usize,
}

struct RejectExtraTraceEntrySeed;

impl<'de> DeserializeSeed<'de> for RejectExtraTraceEntrySeed {
    type Value = ();

    fn deserialize<D>(self, _deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Err(de::Error::custom(
            "FDN trace exceeds the remaining profile snapshot Serde units",
        ))
    }
}

impl<'de> Visitor<'de> for LimitedEntriesVisitor {
    type Value = Vec<WireEntry>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "at most {} FDN trace entries",
            self.maximum_units
        )
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut entries = Vec::new();
        while entries.len() < self.maximum_units {
            entries
                .try_reserve(1)
                .map_err(|_| de::Error::custom("unable to reserve bounded FDN trace entries"))?;
            match sequence.next_element()? {
                Some(entry) => entries.push(entry),
                None => return Ok(entries),
            }
        }
        if sequence
            .next_element_seed(RejectExtraTraceEntrySeed)?
            .is_some()
        {
            return Err(de::Error::custom(
                "FDN trace exceeds the remaining profile snapshot Serde units",
            ));
        }
        Ok(entries)
    }
}

impl LimitedTraceVisitor {
    fn finish<E>(
        schema_version: Option<u16>,
        fdn_version: Option<u16>,
        root: Option<u32>,
        final_value: Option<WireRational>,
        entries: Option<Vec<WireEntry>>,
        maximum_units: usize,
    ) -> Result<(EvaluationTrace, usize), E>
    where
        E: de::Error,
    {
        let schema_version = schema_version.ok_or_else(|| E::missing_field("schema_version"))?;
        let fdn_version = fdn_version.ok_or_else(|| E::missing_field("fdn_version"))?;
        check_versions(schema_version, fdn_version).map_err(E::custom)?;
        let trace = decode_trace_body(WireTraceBody {
            root: root.ok_or_else(|| E::missing_field("root"))?,
            final_value: final_value.ok_or_else(|| E::missing_field("final_value"))?,
            entries: entries.ok_or_else(|| E::missing_field("entries"))?,
        })
        .map_err(E::custom)?;
        let units = trace_units(&trace).map_err(E::custom)?;
        if units > maximum_units {
            return Err(E::custom(
                "FDN trace exceeds the remaining profile snapshot Serde units",
            ));
        }
        Ok((trace, units))
    }
}

impl<'de> Visitor<'de> for LimitedTraceVisitor {
    type Value = (EvaluationTrace, usize);

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a bounded versioned FDN evaluation trace")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut schema_version = None;
        let mut fdn_version = None;
        let mut root = None;
        let mut final_value = None;
        let mut entries = None;
        while let Some(field) = map.next_key::<LimitedTraceField>()? {
            match field {
                LimitedTraceField::SchemaVersion => {
                    if schema_version.is_some() {
                        return Err(de::Error::duplicate_field("schema_version"));
                    }
                    schema_version = Some(map.next_value::<u16>()?);
                }
                LimitedTraceField::FdnVersion => {
                    if fdn_version.is_some() {
                        return Err(de::Error::duplicate_field("fdn_version"));
                    }
                    fdn_version = Some(map.next_value::<u16>()?);
                }
                LimitedTraceField::Root => {
                    if root.is_some() {
                        return Err(de::Error::duplicate_field("root"));
                    }
                    root = Some(map.next_value::<u32>()?);
                }
                LimitedTraceField::FinalValue => {
                    if final_value.is_some() {
                        return Err(de::Error::duplicate_field("final_value"));
                    }
                    final_value = Some(map.next_value::<WireRational>()?);
                }
                LimitedTraceField::Entries => {
                    if entries.is_some() {
                        return Err(de::Error::duplicate_field("entries"));
                    }
                    entries = Some(map.next_value_seed(LimitedEntriesSeed {
                        maximum_units: self.maximum_units,
                    })?);
                }
            }
        }
        Self::finish(
            schema_version,
            fdn_version,
            root,
            final_value,
            entries,
            self.maximum_units,
        )
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let schema_version = sequence.next_element::<u16>()?;
        let fdn_version = sequence.next_element::<u16>()?;
        let root = sequence.next_element::<u32>()?;
        let final_value = sequence.next_element::<WireRational>()?;
        let entries = sequence.next_element_seed(LimitedEntriesSeed {
            maximum_units: self.maximum_units,
        })?;
        Self::finish(
            schema_version,
            fdn_version,
            root,
            final_value,
            entries,
            self.maximum_units,
        )
    }
}

pub(crate) fn snapshot_trace_units(trace: &EvaluationTrace) -> Result<usize, &'static str> {
    trace_units(trace)
}

impl Serialize for EvaluationTrace {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        validate_trace(self).map_err(serde::ser::Error::custom)?;
        let mut structure = serializer.serialize_struct("EvaluationTrace", 5)?;
        structure.serialize_field("schema_version", &FDN_TRACE_SCHEMA_VERSION)?;
        structure.serialize_field("fdn_version", &crate::version::FDN_NOTATION_VERSION)?;
        structure.serialize_field("root", &self.root.as_u32())?;
        structure.serialize_field("final_value", &WireRational::from(self.final_value))?;
        structure.serialize_field("entries", &FlatEntries(self))?;
        structure.end()
    }
}

impl<'de> serde::Deserialize<'de> for EvaluationTrace {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = WireEvaluationTrace::deserialize(deserializer)?;
        check_versions(wire.schema_version, wire.fdn_version).map_err(de::Error::custom)?;
        decode_trace_body(WireTraceBody {
            root: wire.root,
            final_value: wire.final_value,
            entries: wire.entries,
        })
        .map_err(de::Error::custom)
    }
}

impl Serialize for EvaluationResult {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.validate_structure()
            .map_err(serde::ser::Error::custom)?;
        let mut structure = serializer.serialize_struct("EvaluationResult", 6)?;
        structure.serialize_field("schema_version", &FDN_TRACE_SCHEMA_VERSION)?;
        structure.serialize_field("fdn_version", &crate::version::FDN_NOTATION_VERSION)?;
        structure.serialize_field("value", &WireRational::from(self.value))?;
        structure.serialize_field("trace", &TraceBodyRef(&self.trace))?;
        structure.serialize_field("budget_usage", &self.budget_usage)?;
        structure.serialize_field("trace_usage", &self.trace_usage)?;
        structure.end()
    }
}

impl<'de> serde::Deserialize<'de> for EvaluationResult {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = WireEvaluationResult::deserialize(deserializer)?;
        check_versions(wire.schema_version, wire.fdn_version).map_err(de::Error::custom)?;
        let value = wire.value.into_exact().map_err(de::Error::custom)?;
        let trace = decode_trace_body(wire.trace).map_err(de::Error::custom)?;
        let result = Self {
            value,
            trace,
            budget_usage: wire.budget_usage,
            trace_usage: wire.trace_usage,
        };
        result.validate_structure().map_err(de::Error::custom)?;
        Ok(result)
    }
}

struct TraceBodyRef<'a>(&'a EvaluationTrace);

impl Serialize for TraceBodyRef<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut structure = serializer.serialize_struct("TraceBody", 3)?;
        structure.serialize_field("root", &self.0.root.as_u32())?;
        structure.serialize_field("final_value", &WireRational::from(self.0.final_value))?;
        structure.serialize_field("entries", &FlatEntries(self.0))?;
        structure.end()
    }
}

struct FlatEntries<'a>(&'a EvaluationTrace);

impl Serialize for FlatEntries<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let units = trace_units(self.0).map_err(serde::ser::Error::custom)?;
        if units > MAX_SERDE_TRACE_UNITS {
            return Err(serde::ser::Error::custom(
                "FDN trace exceeds the aggregate Serde trace-unit limit",
            ));
        }
        let mut sequence = serializer.serialize_seq(Some(units))?;
        for node in &self.0.node_evaluations {
            let reference_count = to_u32(
                operation_reference_count(&node.operation),
                "operation reference count",
            )
            .map_err(serde::ser::Error::custom)?;
            sequence.serialize_element(&WireEntry::Node {
                node: node.node.as_u32(),
                operation: (&node.operation).into(),
                value: node.value.into(),
                reference_count,
            })?;
            for (position, child) in operation_references_iter(&node.operation).enumerate() {
                sequence.serialize_element(&WireEntry::NodeReference {
                    owner_node: node.node.as_u32(),
                    position: to_u32(position, "operation reference position")
                        .map_err(serde::ser::Error::custom)?,
                    child: child.as_u32(),
                })?;
            }
            if let Some(pool) = &node.pool {
                sequence.serialize_element(&WireEntry::Pool {
                    owner_node: pool.node.as_u32(),
                    face_kind: pool.face_kind.into(),
                    reduction: pool.reduction.into(),
                    scalar_result: pool.scalar_result.into(),
                    sample_count: to_u32(pool.samples.len(), "pool sample count")
                        .map_err(serde::ser::Error::custom)?,
                    modifier_count: to_u32(pool.modifiers.len(), "pool modifier count")
                        .map_err(serde::ser::Error::custom)?,
                    final_active_count: to_u32(pool.final_active.len(), "final active count")
                        .map_err(serde::ser::Error::custom)?,
                })?;
                for (position, sample) in pool.samples.iter().enumerate() {
                    sequence.serialize_element(&WireEntry::Sample {
                        owner_node: pool.node.as_u32(),
                        position: to_u32(position, "sample position")
                            .map_err(serde::ser::Error::custom)?,
                        id: sample.id.0,
                        root_id: sample.root_id.0,
                        parent_id: sample.parent_id.map(|id| id.0),
                        lineage: sample.lineage.into(),
                        is_initial: sample.is_initial,
                        face_index: sample.face_index,
                        sampled_value: sample.sampled_value,
                        value: sample.value,
                        state: sample.state.into(),
                    })?;
                }
                for (position, modifier) in pool.modifiers.iter().enumerate() {
                    let modifier_index =
                        to_u32(position, "modifier index").map_err(serde::ser::Error::custom)?;
                    sequence.serialize_element(&WireEntry::Modifier {
                        owner_node: pool.node.as_u32(),
                        modifier_index,
                        modifier: (&modifier.modifier).into(),
                        scalar_result: modifier.scalar_result.map(Into::into),
                        before_count: to_u32(modifier.before.len(), "modifier before count")
                            .map_err(serde::ser::Error::custom)?,
                        after_count: to_u32(modifier.after.len(), "modifier after count")
                            .map_err(serde::ser::Error::custom)?,
                        dropped_count: to_u32(modifier.dropped_ids.len(), "dropped id count")
                            .map_err(serde::ser::Error::custom)?,
                        replaced_count: to_u32(modifier.replaced_ids.len(), "replaced id count")
                            .map_err(serde::ser::Error::custom)?,
                    })?;
                    for (stage, snapshots) in [
                        (WireSnapshotStage::Before, &modifier.before),
                        (WireSnapshotStage::After, &modifier.after),
                    ] {
                        for (snapshot_position, snapshot) in snapshots.iter().enumerate() {
                            sequence.serialize_element(&WireEntry::ModifierSnapshot {
                                owner_node: pool.node.as_u32(),
                                modifier_index,
                                stage,
                                position: to_u32(snapshot_position, "snapshot position")
                                    .map_err(serde::ser::Error::custom)?,
                                id: snapshot.id.0,
                                value: snapshot.value,
                            })?;
                        }
                    }
                    for (kind, identities) in [
                        (WireIdentityKind::Dropped, &modifier.dropped_ids),
                        (WireIdentityKind::Replaced, &modifier.replaced_ids),
                    ] {
                        for (id_position, id) in identities.iter().enumerate() {
                            sequence.serialize_element(&WireEntry::ModifierIdentity {
                                owner_node: pool.node.as_u32(),
                                modifier_index,
                                kind,
                                position: to_u32(id_position, "modifier identity position")
                                    .map_err(serde::ser::Error::custom)?,
                                id: id.0,
                            })?;
                        }
                    }
                }
                for (position, snapshot) in pool.final_active.iter().enumerate() {
                    sequence.serialize_element(&WireEntry::FinalSnapshot {
                        owner_node: pool.node.as_u32(),
                        position: to_u32(position, "final snapshot position")
                            .map_err(serde::ser::Error::custom)?,
                        id: snapshot.id.0,
                        value: snapshot.value,
                    })?;
                }
            }
        }
        sequence.end()
    }
}

impl EvaluationTrace {
    /// Check only structural coherence, references, ownership, chronology,
    /// lineage, and root/final agreement; this does not replay dice or prove
    /// that an RNG generated the supplied samples.
    pub fn validate_structure(&self) -> Result<(), TraceValidationError> {
        validate_trace(self)
    }

    /// Check that this trace's node operations, pool definitions, face mapping,
    /// and modifier records refer to one immutable expression. This is
    /// diagnostic validation, not evaluator replay or RNG authentication.
    pub fn validate_against_expression(
        &self,
        expression: &Expression,
    ) -> Result<(), TraceValidationError> {
        validate_trace_against_expression(self, expression)
    }
}

impl EvaluationResult {
    /// Check trace structure and retained usage counters. For ordered internal
    /// multi-expression evaluation, usage counters are cumulative across the
    /// batch, so they may exceed this result's local trace units and draws.
    pub fn validate_structure(&self) -> Result<(), TraceValidationError> {
        validate_trace(&self.trace)?;
        if self.value != self.trace.final_value {
            return Err(TraceValidationError::new(
                "evaluation result value differs from trace final value",
            ));
        }
        let units = trace_units(&self.trace)
            .map_err(|_| TraceValidationError::new("trace usage count overflow"))?;
        let units = u64::try_from(units)
            .map_err(|_| TraceValidationError::new("trace usage count is not representable"))?;
        if self.trace_usage.entries < units {
            return Err(TraceValidationError::new(
                "trace usage is smaller than the retained trace records",
            ));
        }
        let samples = sample_count(&self.trace)?;
        let samples = u64::try_from(samples)
            .map_err(|_| TraceValidationError::new("trace sample count is not representable"))?;
        if self.budget_usage.logical_draws < samples {
            return Err(TraceValidationError::new(
                "logical draw usage is smaller than the retained sample count",
            ));
        }
        Ok(())
    }

    /// Check the trace against an immutable expression and its result/counters.
    /// This does not replay operations or authenticate the RNG source.
    pub fn validate_against_expression(
        &self,
        expression: &Expression,
    ) -> Result<(), TraceValidationError> {
        self.validate_structure()?;
        validate_trace_against_expression(&self.trace, expression)
    }
}

fn check_versions(schema_version: u16, fdn_version: u16) -> Result<(), &'static str> {
    if schema_version != FDN_TRACE_SCHEMA_VERSION {
        return Err("unsupported FDN trace schema version");
    }
    if fdn_version != crate::version::FDN_NOTATION_VERSION {
        return Err("unsupported FDN notation version in trace");
    }
    Ok(())
}

fn decode_trace_body(wire: WireTraceBody) -> Result<EvaluationTrace, &'static str> {
    let final_value = wire.final_value.into_exact()?;
    let root = NodeId::from_index(wire.root);
    let mut entries = wire.entries.into_iter();
    let mut remaining = entries.len();
    let mut node_evaluations = Vec::new();

    while remaining != 0 {
        let entry = next_entry(&mut entries, &mut remaining)?;
        let WireEntry::Node {
            node,
            operation,
            value,
            reference_count,
        } = entry
        else {
            return Err("FDN trace node entry must begin each scalar record group");
        };
        let expected_references = match operation {
            WireOperation::Unary { .. } => 1,
            WireOperation::Binary { .. } => 2,
            WireOperation::Function { .. } => reference_count,
            WireOperation::Integer { .. } | WireOperation::DicePool => 0,
        };
        if expected_references != reference_count {
            return Err("FDN trace operation reference count is invalid");
        }
        if usize::try_from(reference_count).map_err(|_| "FDN trace reference count overflow")?
            > remaining
        {
            return Err("FDN trace operation references exceed remaining entries");
        }
        let mut references = Vec::new();
        for position in 0..reference_count {
            let entry = next_entry(&mut entries, &mut remaining)?;
            let WireEntry::NodeReference {
                owner_node,
                position: actual_position,
                child,
            } = entry
            else {
                return Err("FDN trace operation reference entry is missing");
            };
            if owner_node != node || actual_position != position {
                return Err("FDN trace operation reference owner or order is invalid");
            }
            reserve_one(&mut references)?;
            references.push(NodeId::from_index(child));
        }
        let operation = match operation {
            WireOperation::Integer { value } => ScalarOperation::Integer { value },
            WireOperation::DicePool => ScalarOperation::DicePool,
            WireOperation::Unary { operator } => ScalarOperation::Unary {
                operator: operator.into(),
                operand: references[0],
            },
            WireOperation::Binary { operator } => ScalarOperation::Binary {
                operator: operator.into(),
                left: references[0],
                right: references[1],
            },
            WireOperation::Function { function } => ScalarOperation::Function {
                function: function.into(),
                arguments: references,
            },
        };
        let pool = if matches!(operation, ScalarOperation::DicePool) {
            Some(decode_pool(node, &mut entries, &mut remaining)?)
        } else {
            None
        };
        reserve_one(&mut node_evaluations)?;
        node_evaluations.push(NodeTrace {
            node: NodeId::from_index(node),
            operation,
            value: value.into_exact()?,
            pool,
        });
    }

    let trace = EvaluationTrace {
        root,
        node_evaluations,
        final_value,
    };
    validate_trace(&trace).map_err(|error| error.reason)?;
    Ok(trace)
}

fn decode_pool(
    owner: u32,
    entries: &mut alloc::vec::IntoIter<WireEntry>,
    remaining: &mut usize,
) -> Result<PoolTrace, &'static str> {
    let entry = next_entry(entries, remaining)?;
    let WireEntry::Pool {
        owner_node,
        face_kind,
        reduction,
        scalar_result,
        sample_count,
        modifier_count,
        final_active_count,
    } = entry
    else {
        return Err("FDN dice-pool operation has no pool record");
    };
    if owner_node != owner {
        return Err("FDN trace pool owner does not match its node");
    }
    let minimum_entries = usize::try_from(sample_count)
        .ok()
        .and_then(|samples| samples.checked_add(usize::try_from(modifier_count).ok()?))
        .and_then(|count| count.checked_add(usize::try_from(final_active_count).ok()?))
        .ok_or("FDN trace pool entry count overflow")?;
    if minimum_entries > *remaining {
        return Err("FDN trace pool counts exceed remaining bounded entries");
    }
    let mut samples = Vec::new();
    for position in 0..sample_count {
        let entry = next_entry(entries, remaining)?;
        let WireEntry::Sample {
            owner_node,
            position: actual_position,
            id,
            root_id,
            parent_id,
            lineage,
            is_initial,
            face_index,
            sampled_value,
            value,
            state,
        } = entry
        else {
            return Err("FDN trace sample entry is missing");
        };
        if owner_node != owner || actual_position != position {
            return Err("FDN trace sample owner or order is invalid");
        }
        reserve_one(&mut samples)?;
        samples.push(DieTrace {
            id: DieId(id),
            root_id: DieId(root_id),
            parent_id: parent_id.map(DieId),
            lineage: lineage.into(),
            is_initial,
            face_index,
            sampled_value,
            value,
            state: state.into(),
        });
    }

    let mut modifiers = Vec::new();
    for expected_index in 0..modifier_count {
        let entry = next_entry(entries, remaining)?;
        let WireEntry::Modifier {
            owner_node,
            modifier_index,
            modifier,
            scalar_result,
            before_count,
            after_count,
            dropped_count,
            replaced_count,
        } = entry
        else {
            return Err("FDN trace modifier entry is missing");
        };
        if owner_node != owner || modifier_index != expected_index {
            return Err("FDN trace modifier owner or order is invalid");
        }
        let nested_count = usize::try_from(before_count)
            .ok()
            .and_then(|before| before.checked_add(usize::try_from(after_count).ok()?))
            .and_then(|count| count.checked_add(usize::try_from(dropped_count).ok()?))
            .and_then(|count| count.checked_add(usize::try_from(replaced_count).ok()?))
            .ok_or("FDN trace modifier entry count overflow")?;
        if nested_count > *remaining {
            return Err("FDN trace modifier counts exceed remaining bounded entries");
        }
        let before = decode_modifier_snapshots(
            owner,
            modifier_index,
            WireSnapshotStage::Before,
            before_count,
            entries,
            remaining,
        )?;
        let after = decode_modifier_snapshots(
            owner,
            modifier_index,
            WireSnapshotStage::After,
            after_count,
            entries,
            remaining,
        )?;
        let dropped_ids = decode_modifier_ids(
            owner,
            modifier_index,
            WireIdentityKind::Dropped,
            dropped_count,
            entries,
            remaining,
        )?;
        let replaced_ids = decode_modifier_ids(
            owner,
            modifier_index,
            WireIdentityKind::Replaced,
            replaced_count,
            entries,
            remaining,
        )?;
        reserve_one(&mut modifiers)?;
        modifiers.push(ModifierTrace {
            modifier_index: usize::try_from(modifier_index)
                .map_err(|_| "FDN modifier index is not representable on this target")?,
            modifier: modifier.into(),
            before,
            after,
            dropped_ids,
            replaced_ids,
            scalar_result: scalar_result.map(WireRational::into_exact).transpose()?,
        });
    }
    let mut final_active = Vec::new();
    for position in 0..final_active_count {
        let entry = next_entry(entries, remaining)?;
        let WireEntry::FinalSnapshot {
            owner_node,
            position: actual_position,
            id,
            value,
        } = entry
        else {
            return Err("FDN trace final active snapshot is missing");
        };
        if owner_node != owner || actual_position != position {
            return Err("FDN trace final active owner or order is invalid");
        }
        reserve_one(&mut final_active)?;
        final_active.push(DieValueSnapshot {
            id: DieId(id),
            value,
        });
    }

    Ok(PoolTrace {
        node: NodeId::from_index(owner),
        face_kind: face_kind.into(),
        samples,
        modifiers,
        final_active,
        reduction: reduction.into(),
        scalar_result: scalar_result.into_exact()?,
    })
}

fn decode_modifier_snapshots(
    owner: u32,
    modifier_index: u32,
    expected_stage: WireSnapshotStage,
    count: u32,
    entries: &mut alloc::vec::IntoIter<WireEntry>,
    remaining: &mut usize,
) -> Result<Vec<DieValueSnapshot>, &'static str> {
    let mut snapshots = Vec::new();
    for position in 0..count {
        let entry = next_entry(entries, remaining)?;
        let WireEntry::ModifierSnapshot {
            owner_node,
            modifier_index: actual_index,
            stage,
            position: actual_position,
            id,
            value,
        } = entry
        else {
            return Err("FDN trace modifier snapshot entry is missing");
        };
        if owner_node != owner
            || actual_index != modifier_index
            || stage as u8 != expected_stage as u8
            || actual_position != position
        {
            return Err("FDN trace modifier snapshot owner or order is invalid");
        }
        reserve_one(&mut snapshots)?;
        snapshots.push(DieValueSnapshot {
            id: DieId(id),
            value,
        });
    }
    Ok(snapshots)
}

fn decode_modifier_ids(
    owner: u32,
    modifier_index: u32,
    expected_kind: WireIdentityKind,
    count: u32,
    entries: &mut alloc::vec::IntoIter<WireEntry>,
    remaining: &mut usize,
) -> Result<Vec<DieId>, &'static str> {
    let mut ids = Vec::new();
    for position in 0..count {
        let entry = next_entry(entries, remaining)?;
        let WireEntry::ModifierIdentity {
            owner_node,
            modifier_index: actual_index,
            kind,
            position: actual_position,
            id,
        } = entry
        else {
            return Err("FDN trace modifier identity entry is missing");
        };
        if owner_node != owner
            || actual_index != modifier_index
            || kind as u8 != expected_kind as u8
            || actual_position != position
        {
            return Err("FDN trace modifier identity owner or order is invalid");
        }
        reserve_one(&mut ids)?;
        ids.push(DieId(id));
    }
    Ok(ids)
}

fn next_entry(
    entries: &mut alloc::vec::IntoIter<WireEntry>,
    remaining: &mut usize,
) -> Result<WireEntry, &'static str> {
    let entry = entries
        .next()
        .ok_or("FDN trace flat entry sequence is truncated")?;
    *remaining = remaining
        .checked_sub(1)
        .ok_or("FDN trace flat entry counter underflow")?;
    Ok(entry)
}

fn reserve_one<T>(values: &mut Vec<T>) -> Result<(), &'static str> {
    values
        .try_reserve(1)
        .map_err(|_| "unable to reserve bounded FDN trace collection")
}

fn to_u32(value: usize, field: &'static str) -> Result<u32, &'static str> {
    u32::try_from(value).map_err(|_| field)
}

fn operation_reference_count(operation: &ScalarOperation) -> usize {
    match operation {
        ScalarOperation::Unary { .. } => 1,
        ScalarOperation::Binary { .. } => 2,
        ScalarOperation::Function { arguments, .. } => arguments.len(),
        ScalarOperation::Integer { .. } | ScalarOperation::DicePool => 0,
    }
}

fn trace_units(trace: &EvaluationTrace) -> Result<usize, &'static str> {
    let mut total = 0_usize;
    for node in &trace.node_evaluations {
        let mut add = 1_usize;
        let refs = match &node.operation {
            ScalarOperation::Unary { .. } => 1,
            ScalarOperation::Binary { .. } => 2,
            ScalarOperation::Function { arguments, .. } => arguments.len(),
            ScalarOperation::Integer { .. } | ScalarOperation::DicePool => 0,
        };
        add = add
            .checked_add(refs)
            .ok_or("FDN trace unit count overflow")?;
        if let Some(pool) = &node.pool {
            add = add
                .checked_add(1)
                .and_then(|n| n.checked_add(pool.samples.len()))
                .and_then(|n| n.checked_add(pool.modifiers.len()))
                .and_then(|n| n.checked_add(pool.final_active.len()))
                .ok_or("FDN trace unit count overflow")?;
            for modifier in &pool.modifiers {
                add = add
                    .checked_add(modifier.before.len())
                    .and_then(|n| n.checked_add(modifier.after.len()))
                    .and_then(|n| n.checked_add(modifier.dropped_ids.len()))
                    .and_then(|n| n.checked_add(modifier.replaced_ids.len()))
                    .ok_or("FDN trace unit count overflow")?;
            }
        }
        total = total
            .checked_add(add)
            .ok_or("FDN trace unit count overflow")?;
    }
    Ok(total)
}

fn sample_count(trace: &EvaluationTrace) -> Result<usize, TraceValidationError> {
    trace
        .node_evaluations
        .iter()
        .try_fold(0_usize, |count, node| {
            count
                .checked_add(node.pool.as_ref().map_or(0, |pool| pool.samples.len()))
                .ok_or(TraceValidationError::new("FDN sample count overflow"))
        })
}

// The binary operation has two non-contiguous fields; keep serialization
// reference access allocation-free by handling it separately in FlatEntries.
fn validate_trace(trace: &EvaluationTrace) -> Result<(), TraceValidationError> {
    if trace.node_evaluations.is_empty() {
        return Err(TraceValidationError::new(
            "FDN trace contains no scalar nodes",
        ));
    }
    let units = trace_units(trace)
        .map_err(|_| TraceValidationError::new("FDN trace unit count overflow"))?;
    if units > MAX_SERDE_TRACE_UNITS {
        return Err(TraceValidationError::new(
            "FDN trace exceeds the aggregate Serde trace-unit limit",
        ));
    }
    if trace.node_evaluations.last().map(|node| node.node) != Some(trace.root) {
        return Err(TraceValidationError::new(
            "FDN trace root is not the final evaluated scalar node",
        ));
    }
    let node_count = trace.node_evaluations.len();
    let mut ordered_nodes = Vec::new();
    ordered_nodes
        .try_reserve_exact(node_count)
        .map_err(|_| TraceValidationError::new("unable to reserve bounded trace node index"))?;
    for (position, node) in trace.node_evaluations.iter().enumerate() {
        ordered_nodes.push((node.node.as_u32(), position));
        if matches!(node.operation, ScalarOperation::DicePool) != node.pool.is_some() {
            return Err(TraceValidationError::new(
                "FDN pool operation and pool record presence disagree",
            ));
        }
    }
    ordered_nodes.sort_unstable_by_key(|(id, _)| *id);
    for (expected, (id, _)) in ordered_nodes.iter().enumerate() {
        if usize::try_from(*id).ok() != Some(expected) {
            return Err(TraceValidationError::new(
                "FDN trace node ids must be unique and contiguous",
            ));
        }
    }
    for (position, node) in trace.node_evaluations.iter().enumerate() {
        for child in operation_references_iter(&node.operation) {
            let Ok(index) = ordered_nodes.binary_search_by_key(&child.as_u32(), |(id, _)| *id)
            else {
                return Err(TraceValidationError::new(
                    "FDN trace operation references an absent node",
                ));
            };
            if ordered_nodes[index].1 >= position {
                return Err(TraceValidationError::new(
                    "FDN trace child is not evaluated before its parent",
                ));
            }
        }
    }
    let root_node = trace.node_evaluations.last().expect("nonempty trace");
    if root_node.value != trace.final_value {
        return Err(TraceValidationError::new(
            "FDN trace final value differs from the root node value",
        ));
    }
    let mut previous_die_id = None;
    for node in &trace.node_evaluations {
        if let Some(pool) = &node.pool {
            if pool.node != node.node || node.value != pool.scalar_result {
                return Err(TraceValidationError::new(
                    "FDN pool ownership or scalar result disagrees with its node",
                ));
            }
            validate_pool(pool, &mut previous_die_id)?;
        }
    }
    Ok(())
}

fn operation_references_iter(operation: &ScalarOperation) -> OperationReferences<'_> {
    match operation {
        ScalarOperation::Unary { operand, .. } => OperationReferences::One(Some(operand)),
        ScalarOperation::Binary { left, right, .. } => {
            OperationReferences::Two(Some(left), Some(right))
        }
        ScalarOperation::Function { arguments, .. } => OperationReferences::Slice(arguments.iter()),
        ScalarOperation::Integer { .. } | ScalarOperation::DicePool => {
            OperationReferences::One(None)
        }
    }
}

enum OperationReferences<'a> {
    One(Option<&'a NodeId>),
    Two(Option<&'a NodeId>, Option<&'a NodeId>),
    Slice(core::slice::Iter<'a, NodeId>),
}

impl<'a> Iterator for OperationReferences<'a> {
    type Item = &'a NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::One(value) => value.take(),
            Self::Two(left, right) => left.take().or_else(|| right.take()),
            Self::Slice(values) => values.next(),
        }
    }
}

fn validate_pool(
    pool: &PoolTrace,
    previous_die_id: &mut Option<u64>,
) -> Result<(), TraceValidationError> {
    if pool.samples.is_empty() {
        return Err(TraceValidationError::new(
            "FDN pool trace has no initial samples",
        ));
    }
    if matches!(pool.face_kind, PoolFaceKind::Standard { sides: 0 })
        || matches!(pool.face_kind, PoolFaceKind::Custom { entries: 0 })
    {
        return Err(TraceValidationError::new(
            "FDN trace has an empty face definition",
        ));
    }
    let mut sample_index = Vec::new();
    sample_index
        .try_reserve_exact(pool.samples.len())
        .map_err(|_| TraceValidationError::new("unable to reserve bounded sample index"))?;
    let mut initial_prefix = true;
    let mut initial_count = 0_usize;
    for (position, sample) in pool.samples.iter().enumerate() {
        if let Some(previous) = previous_die_id
            && sample.id.0 <= *previous
        {
            return Err(TraceValidationError::new(
                "FDN sample ids must increase in global evaluation creation order",
            ));
        }
        *previous_die_id = Some(sample.id.0);
        if sample.is_initial {
            if !initial_prefix || sample.lineage != DieLineage::Initial {
                return Err(TraceValidationError::new(
                    "FDN initial samples must precede all lineage descendants",
                ));
            }
            initial_count = initial_count
                .checked_add(1)
                .ok_or(TraceValidationError::new(
                    "FDN initial sample count overflow",
                ))?;
            if sample.parent_id.is_some() || sample.root_id != sample.id {
                return Err(TraceValidationError::new(
                    "FDN initial sample has invalid parent or root identity",
                ));
            }
        } else {
            initial_prefix = false;
            if sample.lineage == DieLineage::Initial || sample.parent_id.is_none() {
                return Err(TraceValidationError::new(
                    "FDN lineage sample has no valid parent",
                ));
            }
        }
        validate_face_sample(pool.face_kind, sample)?;
        sample_index.push((sample.id.0, position));
    }
    if initial_count == 0 {
        return Err(TraceValidationError::new(
            "FDN pool trace has no initial dice",
        ));
    }
    for sample in &pool.samples {
        if sample.lineage == DieLineage::Initial {
            continue;
        }
        let parent = sample.parent_id.expect("lineage parent checked");
        let parent_position = find_sample(&sample_index, parent.0)?;
        let parent_sample = &pool.samples[parent_position];
        let root_position = find_sample(&sample_index, sample.root_id.0)?;
        if !pool.samples[root_position].is_initial
            || pool.samples[root_position].id != sample.root_id
            || parent_sample.root_id != sample.root_id
            || parent.0 >= sample.id.0
        {
            return Err(TraceValidationError::new(
                "FDN sample parent/root lineage reference is invalid",
            ));
        }
        if sample.lineage == DieLineage::Reroll && parent_sample.state != DieState::Replaced {
            return Err(TraceValidationError::new(
                "FDN reroll parent is not marked replaced",
            ));
        }
    }

    if pool.reduction == PoolReduction::Sum && pool.scalar_result.denominator() != 1 {
        return Err(TraceValidationError::new(
            "FDN sum pool result is not an exact integer",
        ));
    }
    let is_count_reduction = matches!(
        pool.reduction,
        PoolReduction::CountSuccess(_) | PoolReduction::CountFailure(_)
    );
    if let Some(last) = pool.modifiers.last() {
        for modifier in &pool.modifiers[..pool.modifiers.len() - 1] {
            if matches!(
                modifier.modifier,
                PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_)
            ) {
                return Err(TraceValidationError::new(
                    "FDN count modifier is not terminal in trace",
                ));
            }
        }
        match (&pool.reduction, &last.modifier) {
            (PoolReduction::CountSuccess(left), PoolModifier::CountSuccess(right))
            | (PoolReduction::CountFailure(left), PoolModifier::CountFailure(right))
                if left == right => {}
            (PoolReduction::Sum, PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_)) => {
                return Err(TraceValidationError::new(
                    "FDN pool reduction contradicts its terminal count modifier",
                ));
            }
            (PoolReduction::CountSuccess(_) | PoolReduction::CountFailure(_), _) => {
                return Err(TraceValidationError::new(
                    "FDN count reduction has no matching terminal modifier",
                ));
            }
            _ => {}
        }
    } else if is_count_reduction {
        return Err(TraceValidationError::new(
            "FDN count reduction has no terminal modifier",
        ));
    }
    if is_count_reduction && pool.scalar_result.numerator() < 0 {
        return Err(TraceValidationError::new("FDN count result is negative"));
    }

    let initial: Vec<DieValueSnapshot> = pool
        .samples
        .iter()
        .filter(|sample| sample.is_initial)
        .map(|sample| DieValueSnapshot {
            id: sample.id,
            value: sample.sampled_value,
        })
        .collect();
    let mut prior_after: Option<&[DieValueSnapshot]> = None;
    let mut dropped_records = Vec::new();
    let mut replaced_records = Vec::new();
    for (expected_index, modifier) in pool.modifiers.iter().enumerate() {
        if modifier.modifier_index != expected_index {
            return Err(TraceValidationError::new(
                "FDN modifier indexes are not contiguous source order",
            ));
        }
        validate_snapshots(&modifier.before, &sample_index)?;
        validate_snapshots(&modifier.after, &sample_index)?;
        if let Some(previous) = prior_after {
            if previous != modifier.before.as_slice() {
                return Err(TraceValidationError::new(
                    "FDN modifier before values do not continue the preceding after values",
                ));
            }
        } else if initial.as_slice() != modifier.before.as_slice() {
            return Err(TraceValidationError::new(
                "FDN first modifier does not start from the initial pool",
            ));
        }
        validate_modifier_transition(modifier, &sample_index)?;
        for id in &modifier.dropped_ids {
            push_identity_once(
                &mut dropped_records,
                id.0,
                "FDN dropped identity is repeated",
            )?;
        }
        for id in &modifier.replaced_ids {
            push_identity_once(
                &mut replaced_records,
                id.0,
                "FDN replaced identity is repeated",
            )?;
        }
        prior_after = Some(&modifier.after);
    }
    validate_snapshots(&pool.final_active, &sample_index)?;
    if let Some(after) = prior_after {
        if after != pool.final_active.as_slice() {
            return Err(TraceValidationError::new(
                "FDN final active values differ from the final modifier output",
            ));
        }
    } else if initial.as_slice() != pool.final_active.as_slice() {
        return Err(TraceValidationError::new(
            "FDN unmodified final values differ from the initial samples",
        ));
    }
    for sample in &pool.samples {
        let is_final = pool
            .final_active
            .iter()
            .any(|snapshot| snapshot.id == sample.id);
        match sample.state {
            DieState::Active if !is_final => {
                return Err(TraceValidationError::new(
                    "FDN active sample is absent from final active values",
                ));
            }
            DieState::Dropped if is_final || !dropped_records.contains(&sample.id.0) => {
                return Err(TraceValidationError::new(
                    "FDN dropped sample has inconsistent active or modifier references",
                ));
            }
            DieState::Replaced if is_final || !replaced_records.contains(&sample.id.0) => {
                return Err(TraceValidationError::new(
                    "FDN replaced sample has inconsistent active or modifier references",
                ));
            }
            _ => {}
        }
    }
    for modifier in &pool.modifiers {
        match (&modifier.modifier, modifier.scalar_result) {
            (PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_), Some(value))
                if value.denominator() == 1 && value.numerator() >= 0 => {}
            (PoolModifier::CountSuccess(_) | PoolModifier::CountFailure(_), _) => {
                return Err(TraceValidationError::new(
                    "FDN count modifier is missing a nonnegative exact scalar result",
                ));
            }
            (_, None) => {}
            (_, Some(_)) => {
                return Err(TraceValidationError::new(
                    "non-count FDN modifier has a scalar result",
                ));
            }
        }
    }
    if let Some(last) = pool.modifiers.last()
        && let Some(value) = last.scalar_result
        && value != pool.scalar_result
    {
        return Err(TraceValidationError::new(
            "FDN terminal count result differs from the pool result",
        ));
    }
    Ok(())
}

fn validate_face_sample(
    face_kind: PoolFaceKind,
    sample: &DieTrace,
) -> Result<(), TraceValidationError> {
    let expected = match face_kind {
        PoolFaceKind::Standard { sides } if sample.face_index < sides => {
            Some(i128::from(sample.face_index + 1))
        }
        PoolFaceKind::Percentile if sample.face_index < 100 => {
            Some(i128::from(sample.face_index + 1))
        }
        PoolFaceKind::Fate => match sample.face_index {
            0 => Some(-1),
            1 => Some(0),
            2 => Some(1),
            _ => None,
        },
        PoolFaceKind::Custom { entries } if sample.face_index < entries => None,
        _ => {
            return Err(TraceValidationError::new(
                "FDN sample face index is outside its recorded face shape",
            ));
        }
    };
    if expected.is_some_and(|value| value != sample.sampled_value) {
        return Err(TraceValidationError::new(
            "FDN sampled value disagrees with its standard face index",
        ));
    }
    Ok(())
}

fn find_sample(index: &[(u64, usize)], id: u64) -> Result<usize, TraceValidationError> {
    index
        .binary_search_by_key(&id, |(sample_id, _)| *sample_id)
        .map(|position| index[position].1)
        .map_err(|_| TraceValidationError::new("FDN lineage references an absent sample"))
}

fn validate_snapshots(
    snapshots: &[DieValueSnapshot],
    sample_index: &[(u64, usize)],
) -> Result<(), TraceValidationError> {
    let mut previous = None;
    for snapshot in snapshots {
        if previous.is_some_and(|id| snapshot.id.0 <= id) {
            return Err(TraceValidationError::new(
                "FDN active snapshots are not in unique creation order",
            ));
        }
        find_sample(sample_index, snapshot.id.0)?;
        previous = Some(snapshot.id.0);
    }
    Ok(())
}

fn validate_modifier_transition(
    modifier: &ModifierTrace,
    sample_index: &[(u64, usize)],
) -> Result<(), TraceValidationError> {
    let before = &modifier.before;
    let after = &modifier.after;
    let mut missing = Vec::new();
    let mut added = Vec::new();
    for old in before {
        if !after.iter().any(|new| new.id == old.id) {
            reserve_one(&mut missing).map_err(TraceValidationError::new)?;
            missing.push(old.id);
        }
    }
    for new in after {
        if !before.iter().any(|old| old.id == new.id) {
            reserve_one(&mut added).map_err(TraceValidationError::new)?;
            added.push(new.id);
        }
    }
    match modifier.modifier {
        PoolModifier::KeepHighest(count)
        | PoolModifier::KeepLowest(count)
        | PoolModifier::DropHighest(count)
        | PoolModifier::DropLowest(count) => {
            if !added.is_empty()
                || !modifier.replaced_ids.is_empty()
                || modifier.dropped_ids.as_slice() != missing.as_slice()
                || u64::try_from(before.len()).map_or(true, |length| count > length)
            {
                return Err(TraceValidationError::new(
                    "FDN selection modifier transition references are inconsistent",
                ));
            }
            for old in before {
                if let Some(new) = after.iter().find(|new| new.id == old.id)
                    && new.value != old.value
                {
                    return Err(TraceValidationError::new(
                        "FDN selection changed a retained sample value",
                    ));
                }
            }
        }
        PoolModifier::Reroll { .. } => {
            if !modifier.dropped_ids.is_empty()
                || missing.iter().any(|id| !modifier.replaced_ids.contains(id))
            {
                return Err(TraceValidationError::new(
                    "FDN reroll transition references are inconsistent",
                ));
            }
            for id in &modifier.replaced_ids {
                let position = find_sample(sample_index, id.0)?;
                let sample = sample_index[position].1;
                let _ = sample;
            }
        }
        PoolModifier::Explode { .. } => {
            if !modifier.dropped_ids.is_empty()
                || !modifier.replaced_ids.is_empty()
                || !missing.is_empty()
                || added.iter().any(|id| {
                    let position = sample_index
                        .binary_search_by_key(&id.0, |(sample_id, _)| *sample_id)
                        .ok()
                        .map(|position| sample_index[position].1);
                    position.is_none()
                })
            {
                return Err(TraceValidationError::new(
                    "FDN explosion transition references are inconsistent",
                ));
            }
            for old in before {
                if let Some(new) = after.iter().find(|new| new.id == old.id)
                    && new.value != old.value
                {
                    return Err(TraceValidationError::new(
                        "FDN explosion changed an existing sample value",
                    ));
                }
            }
        }
        PoolModifier::FaceBound(_)
        | PoolModifier::CountSuccess(_)
        | PoolModifier::CountFailure(_) => {
            if !added.is_empty()
                || !missing.is_empty()
                || !modifier.dropped_ids.is_empty()
                || !modifier.replaced_ids.is_empty()
            {
                return Err(TraceValidationError::new(
                    "FDN value/reduction modifier changed active sample identities",
                ));
            }
        }
    }
    Ok(())
}

fn push_identity_once(
    values: &mut Vec<u64>,
    id: u64,
    reason: &'static str,
) -> Result<(), TraceValidationError> {
    if values.contains(&id) {
        return Err(TraceValidationError::new(reason));
    }
    reserve_one(values).map_err(TraceValidationError::new)?;
    values.push(id);
    Ok(())
}

fn validate_trace_against_expression(
    trace: &EvaluationTrace,
    expression: &Expression,
) -> Result<(), TraceValidationError> {
    validate_trace(trace)?;
    if expression.version() != crate::version::FDN_NOTATION_VERSION {
        return Err(TraceValidationError::new(
            "trace expression uses an unsupported FDN notation version",
        ));
    }
    if trace.node_evaluations.len() != expression.nodes().len() || trace.root != expression.root() {
        return Err(TraceValidationError::new(
            "trace node count or root differs from its expression",
        ));
    }
    for traced in &trace.node_evaluations {
        let node = expression
            .node(traced.node)
            .ok_or(TraceValidationError::new(
                "trace references a node absent from its expression",
            ))?;
        match (node, &traced.operation, &traced.pool) {
            (ScalarNode::Integer(value), ScalarOperation::Integer { value: actual }, None)
                if value == actual => {}
            (ScalarNode::DicePool(pool), ScalarOperation::DicePool, Some(trace_pool)) => {
                validate_pool_against_expression(trace_pool, pool)?;
            }
            (
                ScalarNode::Unary { operator, operand },
                ScalarOperation::Unary {
                    operator: actual_operator,
                    operand: actual_operand,
                },
                None,
            ) if operator == actual_operator && operand == actual_operand => {}
            (
                ScalarNode::Binary {
                    operator,
                    left,
                    right,
                },
                ScalarOperation::Binary {
                    operator: actual_operator,
                    left: actual_left,
                    right: actual_right,
                },
                None,
            ) if operator == actual_operator && left == actual_left && right == actual_right => {}
            (
                ScalarNode::FunctionCall {
                    function,
                    arguments,
                },
                ScalarOperation::Function {
                    function: actual_function,
                    arguments: actual_arguments,
                },
                None,
            ) if function == actual_function && arguments == actual_arguments => {}
            _ => {
                return Err(TraceValidationError::new(
                    "trace operation does not match its expression node",
                ));
            }
        }
    }
    Ok(())
}

fn validate_pool_against_expression(
    trace: &PoolTrace,
    pool: &crate::fdn::ast::DicePool,
) -> Result<(), TraceValidationError> {
    let faces_match = match (&pool.faces, trace.face_kind) {
        (PoolFaces::Standard { sides: expected }, PoolFaceKind::Standard { sides }) => {
            expected == &sides
        }
        (PoolFaces::Percentile, PoolFaceKind::Percentile)
        | (PoolFaces::Fate, PoolFaceKind::Fate) => true,
        (PoolFaces::Custom(values), PoolFaceKind::Custom { entries }) => {
            u64::try_from(values.len()).ok() == Some(entries)
        }
        _ => false,
    };
    if !faces_match || trace.modifiers.len() != pool.modifiers.len() {
        return Err(TraceValidationError::new(
            "trace pool face shape or modifier count differs from its expression",
        ));
    }
    let expected_initial = usize::try_from(pool.count).map_err(|_| {
        TraceValidationError::new("expression initial dice count is not representable")
    })?;
    if trace
        .samples
        .iter()
        .take_while(|sample| sample.is_initial)
        .count()
        != expected_initial
    {
        return Err(TraceValidationError::new(
            "trace initial sample count differs from its expression pool",
        ));
    }
    for sample in &trace.samples {
        let expected_value = match &pool.faces {
            PoolFaces::Standard { sides } if sample.face_index < *sides => {
                i128::from(sample.face_index + 1)
            }
            PoolFaces::Percentile if sample.face_index < 100 => i128::from(sample.face_index + 1),
            PoolFaces::Fate => match sample.face_index {
                0 => -1,
                1 => 0,
                2 => 1,
                _ => {
                    return Err(TraceValidationError::new(
                        "trace Fate face position is outside the expression shape",
                    ));
                }
            },
            PoolFaces::Custom(values) => {
                let index = usize::try_from(sample.face_index).map_err(|_| {
                    TraceValidationError::new("custom face index is not representable")
                })?;
                *values.get(index).ok_or(TraceValidationError::new(
                    "trace custom face position is outside the expression shape",
                ))?
            }
            _ => {
                return Err(TraceValidationError::new(
                    "trace face position is outside the expression shape",
                ));
            }
        };
        if sample.sampled_value != expected_value {
            return Err(TraceValidationError::new(
                "trace sampled value differs from the exact expression face",
            ));
        }
    }
    for (position, (actual, expected)) in trace.modifiers.iter().zip(&pool.modifiers).enumerate() {
        if actual.modifier_index != position || &actual.modifier != expected {
            return Err(TraceValidationError::new(
                "trace modifier record differs from its expression modifier",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod unit_tests {
    use alloc::format;
    use alloc::string::ToString;

    use super::{LimitedTraceSeed, MAX_SERDE_TRACE_UNITS, WireRational};
    use crate::exact::ExactRational;
    use serde::de::DeserializeSeed;

    #[test]
    fn rational_wire_is_canonical_and_preserves_wide_parts() {
        let rational = ExactRational::from_parts(i128::MIN, u128::MAX).unwrap();
        let wire = WireRational::from(rational);
        assert_eq!(wire.numerator, i128::MIN);
        assert_eq!(wire.denominator, u128::MAX);
        assert_eq!(wire.into_exact().unwrap(), rational);
        assert_eq!(MAX_SERDE_TRACE_UNITS, 1_000_000);
    }

    #[test]
    fn limited_trace_entries_admit_headroom_then_reject_extra_before_payload() {
        let entry = r#"{"node":{"node":0,"operation":{"integer":{"value":"1"}},"value":{"numerator":"1","denominator":"1"},"reference_count":0}}"#;
        let trace = format!(
            r#"{{"schema_version":1,"fdn_version":1,"root":0,"final_value":{{"numerator":"1","denominator":"1"}},"entries":[{entry}]}}"#
        );
        let mut deserializer = serde_json::Deserializer::from_str(&trace);
        let (decoded, units) = LimitedTraceSeed { maximum_units: 1 }
            .deserialize(&mut deserializer)
            .unwrap();
        assert_eq!(units, 1);
        assert_eq!(decoded.final_value, ExactRational::from_integer(1));

        let over_headroom = trace.replace(
            &format!("[{entry}]"),
            &format!("[{entry},{{\"node\":{{\"malformed_payload\":true}}}}]"),
        );
        let mut deserializer = serde_json::Deserializer::from_str(&over_headroom);
        let error = LimitedTraceSeed { maximum_units: 1 }
            .deserialize(&mut deserializer)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("FDN trace exceeds the remaining profile snapshot Serde units"),
            "unexpected error: {error}"
        );
    }
}
