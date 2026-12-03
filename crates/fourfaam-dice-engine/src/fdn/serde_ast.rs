//! Stable, bounded Serde contract for validated FDN expressions.
//!
//! The wire AST is a flat stream: scalar nodes are followed by ordered
//! face/modifier/argument entries. Every entry consumes one unit of the same
//! hard wire budget, so there are no attacker-sized nested AST collections.

use alloc::vec::Vec;
use core::fmt;
use core::marker::PhantomData;

use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{Serialize, SerializeSeq, SerializeStruct, Serializer};

use super::ast::{
    BinaryOperator, Comparison, Condition, Expression, ExpressionBuilder, FaceBound, Function,
    NodeId, PoolFaces, PoolModifier, RerollMode, ScalarNode, UnaryOperator,
};
use super::limits::ExpressionLimits;

/// Stable schema version for the flat FDN expression wire representation.
pub const FDN_AST_SCHEMA_VERSION: u16 = 1;

/// Maximum aggregate number of scalar nodes, custom-face entries, modifiers,
/// and function-argument references in one serialized FDN expression.
///
/// This is a hard Serde safety bound, independent of configurable expression
/// and dice limits. Each flat entry consumes one unit, preventing a hostile
/// expression from multiplying many individually capped nested sequences.
pub const MAX_SERDE_AST_UNITS: usize = 1_000_000;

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
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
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

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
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

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WireFaceShape {
    Standard { sides: u64 },
    Percentile,
    Fate,
    Custom,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum WireNodeKind {
    Integer {
        #[serde(with = "crate::serialization::decimal_i128")]
        value: i128,
    },
    DicePool {
        count: u64,
        faces: WireFaceShape,
    },
    Unary {
        operator: WireUnaryOperator,
        operand: u32,
    },
    Binary {
        operator: WireBinaryOperator,
        left: u32,
        right: u32,
    },
    FunctionCall {
        function: WireFunction,
    },
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum WireEntry {
    Node {
        id: u32,
        kind: WireNodeKind,
    },
    CustomFace {
        owner: u32,
        position: u64,
        #[serde(with = "crate::serialization::decimal_i128")]
        value: i128,
    },
    Modifier {
        owner: u32,
        position: u64,
        modifier: WireModifier,
    },
    Argument {
        owner: u32,
        position: u64,
        child: u32,
    },
}

struct WireExpression {
    schema_version: u16,
    fdn_version: u16,
    root: NodeId,
    entries: Vec<WireEntry>,
}

struct WireExpressionSeed {
    max_entries: usize,
}

impl<'de> DeserializeSeed<'de> for WireExpressionSeed {
    type Value = WireExpression;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_struct(
            "Expression",
            &["schema_version", "fdn_version", "root", "entries"],
            WireExpressionVisitor {
                max_entries: self.max_entries.min(MAX_SERDE_AST_UNITS),
            },
        )
    }
}

struct WireExpressionVisitor {
    max_entries: usize,
}

impl<'de> Visitor<'de> for WireExpressionVisitor {
    type Value = WireExpression;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a bounded versioned FDN expression")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut schema_version = None;
        let mut fdn_version = None;
        let mut root = None;
        let mut entries = None;
        while let Some(field) = map.next_key::<WireExpressionField>()? {
            match field {
                WireExpressionField::SchemaVersion => {
                    set_once(&mut schema_version, map.next_value()?, "schema_version")?
                }
                WireExpressionField::FdnVersion => {
                    set_once(&mut fdn_version, map.next_value()?, "fdn_version")?;
                }
                WireExpressionField::Root => {
                    set_once(&mut root, map.next_value()?, "root")?;
                }
                WireExpressionField::Entries => {
                    set_once(
                        &mut entries,
                        map.next_value_seed(BoundedVecSeed::<WireEntry> {
                            maximum: self.max_entries,
                            marker: PhantomData,
                        })?,
                        "entries",
                    )?;
                }
            }
        }
        Ok(WireExpression {
            schema_version: schema_version
                .ok_or_else(|| de::Error::missing_field("schema_version"))?,
            fdn_version: fdn_version.ok_or_else(|| de::Error::missing_field("fdn_version"))?,
            root: root.ok_or_else(|| de::Error::missing_field("root"))?,
            entries: entries.ok_or_else(|| de::Error::missing_field("entries"))?,
        })
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let schema_version = sequence
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(0, &self))?;
        let fdn_version = sequence
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(1, &self))?;
        let root = sequence
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(2, &self))?;
        let entries = sequence
            .next_element_seed(BoundedVecSeed::<WireEntry> {
                maximum: self.max_entries,
                marker: PhantomData,
            })?
            .ok_or_else(|| de::Error::invalid_length(3, &self))?;
        Ok(WireExpression {
            schema_version,
            fdn_version,
            root,
            entries,
        })
    }
}

#[derive(serde::Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum WireExpressionField {
    SchemaVersion,
    FdnVersion,
    Root,
    Entries,
}

fn set_once<T, E>(slot: &mut Option<T>, value: T, field: &'static str) -> Result<(), E>
where
    E: de::Error,
{
    if slot.replace(value).is_some() {
        return Err(E::duplicate_field(field));
    }
    Ok(())
}

struct BoundedVecSeed<T> {
    maximum: usize,
    marker: PhantomData<T>,
}

impl<'de, T> DeserializeSeed<'de> for BoundedVecSeed<T>
where
    T: serde::Deserialize<'de>,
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
    T: serde::Deserialize<'de>,
{
    type Value = Vec<T>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "a sequence with at most {} entries",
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
                .map_err(|_| de::Error::custom("unable to reserve bounded FDN AST entries"))?;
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
    T: serde::Deserialize<'de>,
{
    type Value = T;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        if self.remaining == 0 {
            return Err(de::Error::custom(
                "FDN expression exceeds the aggregate Serde AST unit limit",
            ));
        }
        T::deserialize(deserializer)
    }
}

impl Serialize for Expression {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let count = wire_entry_count(self).map_err(serde::ser::Error::custom)?;
        if count > MAX_SERDE_AST_UNITS {
            return Err(serde::ser::Error::custom(
                "FDN expression exceeds the aggregate Serde AST unit limit",
            ));
        }
        let mut structure = serializer.serialize_struct("Expression", 4)?;
        structure.serialize_field("schema_version", &FDN_AST_SCHEMA_VERSION)?;
        structure.serialize_field("fdn_version", &self.version())?;
        structure.serialize_field("root", &self.root())?;
        structure.serialize_field("entries", &FlatEntries(self))?;
        structure.end()
    }
}

struct FlatEntries<'a>(&'a Expression);

impl Serialize for FlatEntries<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let count = wire_entry_count(self.0).map_err(serde::ser::Error::custom)?;
        if count > MAX_SERDE_AST_UNITS {
            return Err(serde::ser::Error::custom(
                "FDN expression exceeds the aggregate Serde AST unit limit",
            ));
        }
        let mut sequence = serializer.serialize_seq(Some(count))?;
        for (index, node) in self.0.nodes().iter().enumerate() {
            let id = u32::try_from(index)
                .map_err(|_| serde::ser::Error::custom("FDN node id exceeds u32"))?;
            let kind = match node {
                ScalarNode::Integer(value) => WireNodeKind::Integer { value: *value },
                ScalarNode::DicePool(pool) => WireNodeKind::DicePool {
                    count: pool.count,
                    faces: match &pool.faces {
                        PoolFaces::Standard { sides } => WireFaceShape::Standard { sides: *sides },
                        PoolFaces::Percentile => WireFaceShape::Percentile,
                        PoolFaces::Fate => WireFaceShape::Fate,
                        PoolFaces::Custom(_) => WireFaceShape::Custom,
                    },
                },
                ScalarNode::Unary { operator, operand } => WireNodeKind::Unary {
                    operator: (*operator).into(),
                    operand: operand.as_u32(),
                },
                ScalarNode::Binary {
                    operator,
                    left,
                    right,
                } => WireNodeKind::Binary {
                    operator: (*operator).into(),
                    left: left.as_u32(),
                    right: right.as_u32(),
                },
                ScalarNode::FunctionCall {
                    function,
                    arguments: _,
                } => WireNodeKind::FunctionCall {
                    function: (*function).into(),
                },
            };
            sequence.serialize_element(&WireEntry::Node { id, kind })?;

            match node {
                ScalarNode::DicePool(pool) => {
                    if let PoolFaces::Custom(values) = &pool.faces {
                        for (position, value) in values.iter().copied().enumerate() {
                            let position = u64::try_from(position).map_err(|_| {
                                serde::ser::Error::custom("custom face position exceeds u64")
                            })?;
                            sequence.serialize_element(&WireEntry::CustomFace {
                                owner: id,
                                position,
                                value,
                            })?;
                        }
                    }
                    for (position, modifier) in pool.modifiers.iter().enumerate() {
                        let position = u64::try_from(position).map_err(|_| {
                            serde::ser::Error::custom("modifier position exceeds u64")
                        })?;
                        sequence.serialize_element(&WireEntry::Modifier {
                            owner: id,
                            position,
                            modifier: modifier.into(),
                        })?;
                    }
                }
                ScalarNode::FunctionCall { arguments, .. } => {
                    for (position, child) in arguments.iter().enumerate() {
                        let position = u64::try_from(position).map_err(|_| {
                            serde::ser::Error::custom("function argument position exceeds u64")
                        })?;
                        sequence.serialize_element(&WireEntry::Argument {
                            owner: id,
                            position,
                            child: child.as_u32(),
                        })?;
                    }
                }
                ScalarNode::Integer(_) | ScalarNode::Unary { .. } | ScalarNode::Binary { .. } => {}
            }
        }
        sequence.end()
    }
}

impl<'de> serde::Deserialize<'de> for Expression {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let expression = deserialize_expression_with_budget(deserializer, MAX_SERDE_AST_UNITS)?;
        Ok(expression)
    }
}

/// Deserialize one embedded expression while respecting its caller's remaining
/// profile-wide structural budget.
pub(crate) fn deserialize_expression_with_budget<'de, D>(
    deserializer: D,
    max_entries: usize,
) -> Result<Expression, D::Error>
where
    D: Deserializer<'de>,
{
    let wire = WireExpressionSeed { max_entries }.deserialize(deserializer)?;
    if wire.schema_version != FDN_AST_SCHEMA_VERSION {
        return Err(de::Error::custom(alloc::format!(
            "unsupported FDN AST schema version {}; supported version is {}",
            wire.schema_version,
            FDN_AST_SCHEMA_VERSION
        )));
    }
    decode_expression(wire).map_err(de::Error::custom)
}

#[derive(Debug)]
enum DecodeError {
    Invalid(&'static str),
    Validation(super::FdnError),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(reason) => formatter.write_str(reason),
            Self::Validation(error) => error.fmt(formatter),
        }
    }
}

fn decode_expression(wire: WireExpression) -> Result<Expression, DecodeError> {
    let mut builder =
        ExpressionBuilder::new_versioned(wire.fdn_version, ExpressionLimits::unlimited())
            .map_err(DecodeError::Validation)?;
    let mut entries = wire.entries.into_iter().peekable();
    let mut next_id = 0_u32;

    while let Some(entry) = entries.next() {
        let WireEntry::Node { id, kind } = entry else {
            return Err(DecodeError::Invalid(
                "FDN AST auxiliary entry must follow its owning node",
            ));
        };
        if id != next_id {
            return Err(DecodeError::Invalid(
                "FDN AST node ids must be contiguous and in postorder",
            ));
        }
        let mut custom_faces = Vec::new();
        let mut modifiers = Vec::new();
        let mut arguments = Vec::new();
        while !matches!(entries.peek(), None | Some(WireEntry::Node { .. })) {
            let entry = entries
                .next()
                .ok_or(DecodeError::Invalid("missing FDN AST entry"))?;
            match entry {
                WireEntry::CustomFace {
                    owner,
                    position,
                    value,
                } => {
                    if owner != id || sequence_position(position, custom_faces.len())? {
                        return Err(DecodeError::Invalid(
                            "FDN custom-face owner or order is invalid",
                        ));
                    }
                    reserve_one(&mut custom_faces, "FDN custom faces")?;
                    custom_faces.push(value);
                }
                WireEntry::Modifier {
                    owner,
                    position,
                    modifier,
                } => {
                    if owner != id || sequence_position(position, modifiers.len())? {
                        return Err(DecodeError::Invalid(
                            "FDN modifier owner or order is invalid",
                        ));
                    }
                    reserve_one(&mut modifiers, "FDN modifiers")?;
                    modifiers.push(modifier.into());
                }
                WireEntry::Argument {
                    owner,
                    position,
                    child,
                } => {
                    if owner != id || sequence_position(position, arguments.len())? {
                        return Err(DecodeError::Invalid(
                            "FDN argument owner or order is invalid",
                        ));
                    }
                    reserve_one(&mut arguments, "FDN arguments")?;
                    arguments.push(NodeId::from_index(child));
                }
                WireEntry::Node { .. } => unreachable!("node handled by outer loop"),
            }
        }

        let actual = match kind {
            WireNodeKind::Integer { value } => {
                no_auxiliary(&custom_faces, &modifiers, &arguments)?;
                builder.integer(value).map_err(DecodeError::Validation)?
            }
            WireNodeKind::DicePool { count, faces } => {
                if !arguments.is_empty() {
                    return Err(DecodeError::Invalid(
                        "FDN dice-pool node cannot have function arguments",
                    ));
                }
                let faces = match faces {
                    WireFaceShape::Standard { sides } => {
                        no_custom_faces(&custom_faces)?;
                        PoolFaces::Standard { sides }
                    }
                    WireFaceShape::Percentile => {
                        no_custom_faces(&custom_faces)?;
                        PoolFaces::Percentile
                    }
                    WireFaceShape::Fate => {
                        no_custom_faces(&custom_faces)?;
                        PoolFaces::Fate
                    }
                    WireFaceShape::Custom => PoolFaces::Custom(custom_faces),
                };
                builder
                    .dice_pool(super::ast::DicePool {
                        count,
                        faces,
                        modifiers,
                    })
                    .map_err(DecodeError::Validation)?
            }
            WireNodeKind::Unary { operator, operand } => {
                no_auxiliary(&custom_faces, &modifiers, &arguments)?;
                builder
                    .unary(operator.into(), NodeId::from_index(operand))
                    .map_err(DecodeError::Validation)?
            }
            WireNodeKind::Binary {
                operator,
                left,
                right,
            } => {
                no_auxiliary(&custom_faces, &modifiers, &arguments)?;
                builder
                    .binary(
                        operator.into(),
                        NodeId::from_index(left),
                        NodeId::from_index(right),
                    )
                    .map_err(DecodeError::Validation)?
            }
            WireNodeKind::FunctionCall { function } => {
                if !custom_faces.is_empty() || !modifiers.is_empty() {
                    return Err(DecodeError::Invalid(
                        "FDN function node has non-argument auxiliary entries",
                    ));
                }
                builder
                    .function(function.into(), arguments)
                    .map_err(DecodeError::Validation)?
            }
        };
        if actual.as_u32() != id {
            return Err(DecodeError::Invalid(
                "FDN AST node id does not match its postorder position",
            ));
        }
        next_id = next_id
            .checked_add(1)
            .ok_or(DecodeError::Invalid("FDN AST node id overflow"))?;
    }

    builder.build(wire.root).map_err(DecodeError::Validation)
}

fn sequence_position(position: u64, current_len: usize) -> Result<bool, DecodeError> {
    let current = u64::try_from(current_len)
        .map_err(|_| DecodeError::Invalid("FDN AST sequence position exceeds u64"))?;
    Ok(position != current)
}

fn reserve_one<T>(values: &mut Vec<T>, collection: &'static str) -> Result<(), DecodeError> {
    values
        .try_reserve(1)
        .map_err(|_| DecodeError::Invalid(collection))
}

fn no_custom_faces(values: &[i128]) -> Result<(), DecodeError> {
    if values.is_empty() {
        Ok(())
    } else {
        Err(DecodeError::Invalid(
            "non-custom FDN face shape has custom-face entries",
        ))
    }
}

fn no_auxiliary(
    custom_faces: &[i128],
    modifiers: &[PoolModifier],
    arguments: &[NodeId],
) -> Result<(), DecodeError> {
    if custom_faces.is_empty() && modifiers.is_empty() && arguments.is_empty() {
        Ok(())
    } else {
        Err(DecodeError::Invalid(
            "non-pool FDN node has auxiliary entries",
        ))
    }
}

fn wire_entry_count(expression: &Expression) -> Result<usize, &'static str> {
    let mut count = expression.nodes().len();
    for node in expression.nodes() {
        let extra = match node {
            ScalarNode::DicePool(pool) => pool
                .modifiers
                .len()
                .checked_add(match &pool.faces {
                    PoolFaces::Custom(values) => values.len(),
                    _ => 0,
                })
                .ok_or("FDN AST wire entry count overflow")?,
            ScalarNode::FunctionCall { arguments, .. } => arguments.len(),
            ScalarNode::Integer(_) | ScalarNode::Unary { .. } | ScalarNode::Binary { .. } => 0,
        };
        count = count
            .checked_add(extra)
            .ok_or("FDN AST wire entry count overflow")?;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::wire_entry_count;
    use crate::fdn::{ExpressionBuilder, ExpressionLimits};

    #[test]
    fn flat_entry_count_includes_all_wire_units() {
        let mut builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
        let leaf = builder.integer(1).unwrap();
        let second = builder.integer(2).unwrap();
        let root = builder
            .function(crate::fdn::Function::Min, alloc::vec![leaf, second])
            .unwrap();
        let expression = builder.build(root).unwrap();
        assert_eq!(wire_entry_count(&expression), Ok(5));
    }
}
