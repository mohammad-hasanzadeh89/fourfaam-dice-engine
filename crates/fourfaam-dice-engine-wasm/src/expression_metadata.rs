//! Stable ABI v1 JSON forms for native FDN descriptions and vocabulary.
//!
//! The output is deliberately projected from `fdn::describe`, the accepted
//! `Expression` Serde serializer, and `fdn::vocabulary`; this module does not
//! reconstruct the FDN grammar or AST payloads.

use fourfaam_dice_engine::fdn::{
    self, ChildRole, Expression, OperandCardinality, OperandType, ScalarNode, VocabularyCategory,
};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
pub(super) struct DescriptionResult {
    fdn_version: u16,
    root: u32,
    measurements: MeasurementsResult,
    nodes: Vec<NodeResult>,
}

#[derive(Serialize)]
struct MeasurementsResult {
    structural_nodes: String,
    scalar_depth: String,
    minimum_logical_draws: String,
    minimum_raw_rng_calls: String,
    maximum_logical_draws: Option<String>,
}

#[derive(Serialize)]
struct NodeResult {
    id: u32,
    kind: &'static str,
    children: Vec<ChildResult>,
    /// Web-only diagnostics; this is not native AST interchange data.
    data: Value,
    /// Web-only ordered auxiliary diagnostics; these are not native AST interchange data.
    details: Vec<Value>,
}

#[derive(Serialize)]
struct ChildResult {
    node: u32,
    role: &'static str,
    argument_index: Option<usize>,
}

/// Project the canonical native FDN description and serialized AST details
/// into the web-only diagnostic shape.
pub(super) fn describe(expression: &Expression) -> Result<DescriptionResult, ()> {
    let description = fdn::describe(expression);
    // Expression's accepted Serde serializer is the source of truth for node
    // payloads and auxiliary entries. This expression was decoded under the
    // strict AST byte bound and validated under default bounded limits.
    let wire_ast = serde_json::to_value(expression).map_err(|_| ())?;
    let flat_entries = wire_ast
        .get("entries")
        .and_then(Value::as_array)
        .ok_or(())?;
    let mut flat_entries = flat_entries.iter().peekable();
    let mut nodes = Vec::new();

    for described in description.nodes() {
        let id = described.id().as_u32();
        let kind = node_kind(described.node());
        let mut data = node_data(flat_entries.next().ok_or(())?, id, kind)?;
        super::decimalize_trace_numbers(&mut data)?;

        let mut details = Vec::new();
        let mut next_positions = [0_u64; 3];
        while let Some(entry) = flat_entries.peek() {
            let (tag, _) = tagged_object(entry)?;
            if tag == "node" {
                break;
            }

            let entry = flat_entries.next().ok_or(())?;
            let position_index = match (described.node(), tag) {
                (ScalarNode::DicePool(_), "custom_face") => 0,
                (ScalarNode::DicePool(_), "modifier") => 1,
                (ScalarNode::FunctionCall { .. }, "argument") => 2,
                _ => return Err(()),
            };
            let position = detail_entry_position(entry, id, tag)?;
            if position != next_positions[position_index] {
                return Err(());
            }
            next_positions[position_index] =
                next_positions[position_index].checked_add(1).ok_or(())?;

            let mut detail = entry.clone();
            super::decimalize_trace_numbers(&mut detail)?;
            details.push(detail);
        }

        nodes.push(NodeResult {
            id,
            kind,
            children: described
                .children()
                .map(|child| {
                    let (role, argument_index) = child_role(child.role());
                    ChildResult {
                        node: child.node().as_u32(),
                        role,
                        argument_index,
                    }
                })
                .collect(),
            data,
            details,
        });
    }
    if flat_entries.next().is_some() {
        return Err(());
    }

    let measurements = description.measurements();
    Ok(DescriptionResult {
        fdn_version: description.version(),
        root: description.root().as_u32(),
        measurements: MeasurementsResult {
            structural_nodes: measurements.structural_nodes().to_string(),
            scalar_depth: measurements.scalar_depth().to_string(),
            minimum_logical_draws: measurements.minimum_logical_draws().to_string(),
            minimum_raw_rng_calls: measurements.minimum_raw_rng_calls().to_string(),
            maximum_logical_draws: measurements
                .maximum_logical_draws()
                .map(|value| value.to_string()),
        },
        nodes,
    })
}

fn tagged_object(value: &Value) -> Result<(&str, &Value), ()> {
    let object = value.as_object().ok_or(())?;
    if object.len() != 1 {
        return Err(());
    }
    object
        .iter()
        .next()
        .map(|(tag, value)| (tag.as_str(), value))
        .ok_or(())
}

fn node_data(entry: &Value, id: u32, expected_kind: &str) -> Result<Value, ()> {
    let (tag, payload) = tagged_object(entry)?;
    if tag != "node" {
        return Err(());
    }
    let payload = payload.as_object().ok_or(())?;
    if payload.len() != 2 || payload.get("id").and_then(Value::as_u64) != Some(u64::from(id)) {
        return Err(());
    }
    let (kind, data) = tagged_object(payload.get("kind").ok_or(())?)?;
    if kind != expected_kind || !data.is_object() {
        return Err(());
    }
    Ok(Value::Object(serde_json::Map::from_iter([(
        kind.to_owned(),
        data.clone(),
    )])))
}

fn detail_entry_position(entry: &Value, id: u32, tag: &str) -> Result<u64, ()> {
    let (actual_tag, payload) = tagged_object(entry)?;
    if actual_tag != tag {
        return Err(());
    }
    let payload = payload.as_object().ok_or(())?;
    let value_field = match tag {
        "custom_face" => "value",
        "modifier" => "modifier",
        "argument" => "child",
        _ => return Err(()),
    };
    if payload.len() != 3
        || payload.get("owner").and_then(Value::as_u64) != Some(u64::from(id))
        || !payload.contains_key(value_field)
    {
        return Err(());
    }
    let position = payload.get("position").and_then(Value::as_u64).ok_or(())?;
    match tag {
        "custom_face" if !payload.get("value").is_some_and(Value::is_string) => return Err(()),
        "modifier" if !payload.get("modifier").is_some_and(Value::is_object) => return Err(()),
        "argument" => {
            let child = payload.get("child").and_then(Value::as_u64).ok_or(())?;
            if child >= u64::from(id) {
                return Err(());
            }
        }
        _ => {}
    }
    Ok(position)
}

fn node_kind(node: &ScalarNode) -> &'static str {
    match node {
        ScalarNode::Integer(_) => "integer",
        ScalarNode::DicePool(_) => "dice_pool",
        ScalarNode::Unary { .. } => "unary",
        ScalarNode::Binary { .. } => "binary",
        ScalarNode::FunctionCall { .. } => "function_call",
    }
}

fn child_role(role: ChildRole) -> (&'static str, Option<usize>) {
    match role {
        ChildRole::UnaryOperand => ("unary_operand", None),
        ChildRole::BinaryLeft => ("binary_left", None),
        ChildRole::BinaryRight => ("binary_right", None),
        ChildRole::FunctionArgument(index) => ("function_argument", Some(index)),
    }
}

#[derive(Serialize)]
pub(super) struct VocabularyResult {
    fdn_version: u16,
    entries: Vec<VocabularyEntryResult>,
}

#[derive(Serialize)]
struct VocabularyEntryResult {
    token: &'static str,
    category: &'static str,
    operands: Vec<&'static str>,
    operand_cardinalities: Vec<&'static str>,
    min_arity: u8,
    max_arity: Option<u8>,
    precedence: Option<u8>,
    aliases: Vec<&'static str>,
    contextual: bool,
    description: &'static str,
}

/// Project all canonical native FDN vocabulary entries in their declared order.
pub(super) fn vocabulary() -> VocabularyResult {
    let vocabulary = fdn::vocabulary();
    VocabularyResult {
        fdn_version: vocabulary.version(),
        entries: vocabulary
            .iter()
            .copied()
            .map(|entry| VocabularyEntryResult {
                token: entry.token(),
                category: category_name(entry.category()),
                operands: entry.operands().iter().copied().map(operand_name).collect(),
                operand_cardinalities: entry
                    .operand_cardinalities()
                    .iter()
                    .copied()
                    .map(cardinality_name)
                    .collect(),
                min_arity: entry.min_arity(),
                max_arity: entry.max_arity(),
                precedence: entry.precedence(),
                aliases: entry.aliases().to_vec(),
                contextual: entry.is_contextual(),
                description: entry.description(),
            })
            .collect(),
    }
}

fn category_name(category: VocabularyCategory) -> &'static str {
    match category {
        VocabularyCategory::Literal => "literal",
        VocabularyCategory::DicePool => "dice_pool",
        VocabularyCategory::FaceDefinition => "face_definition",
        VocabularyCategory::Selection => "selection",
        VocabularyCategory::Reroll => "reroll",
        VocabularyCategory::Explosion => "explosion",
        VocabularyCategory::FaceBound => "face_bound",
        VocabularyCategory::Counting => "counting",
        VocabularyCategory::Comparison => "comparison",
        VocabularyCategory::CountShorthand => "count_shorthand",
        VocabularyCategory::Arithmetic => "arithmetic",
        VocabularyCategory::Function => "function",
        VocabularyCategory::Delimiter => "delimiter",
        VocabularyCategory::Whitespace => "whitespace",
    }
}

fn operand_name(operand: OperandType) -> &'static str {
    match operand {
        OperandType::UnsignedInteger => "unsigned_integer",
        OperandType::SignedInteger => "signed_integer",
        OperandType::Condition => "condition",
        OperandType::NumericExpression => "numeric_expression",
        OperandType::FaceDefinition => "face_definition",
        OperandType::FaceList => "face_list",
    }
}

fn cardinality_name(cardinality: OperandCardinality) -> &'static str {
    match cardinality {
        OperandCardinality::Required => "required",
        OperandCardinality::Optional => "optional",
        OperandCardinality::OneOrMore => "one_or_more",
        OperandCardinality::ZeroOrMore => "zero_or_more",
    }
}
