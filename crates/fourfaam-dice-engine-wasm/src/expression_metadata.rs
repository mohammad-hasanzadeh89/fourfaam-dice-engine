//! Stable ABI v1 JSON forms for native FDN descriptions and vocabulary.
//!
//! The output is deliberately projected from `fdn::describe` and
//! `fdn::vocabulary`; this module does not reconstruct or interpret the FDN
//! grammar or AST wire representation.

use fourfaam_dice_engine::fdn::{
    self, ChildRole, Expression, OperandCardinality, OperandType, ScalarNode, VocabularyCategory,
};
use serde::Serialize;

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
}

#[derive(Serialize)]
struct ChildResult {
    node: u32,
    role: &'static str,
    argument_index: Option<usize>,
}

/// Project the canonical native FDN description into its stable ABI shape.
pub(super) fn describe(expression: &Expression) -> DescriptionResult {
    let description = fdn::describe(expression);
    let measurements = description.measurements();
    DescriptionResult {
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
        nodes: description
            .nodes()
            .map(|described| NodeResult {
                id: described.id().as_u32(),
                kind: node_kind(described.node()),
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
            })
            .collect(),
    }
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
