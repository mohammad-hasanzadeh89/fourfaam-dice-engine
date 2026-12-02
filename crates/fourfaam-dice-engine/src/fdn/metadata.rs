//! Borrowed expression descriptions and the structured FDN v1 vocabulary.
//!
//! Descriptions reuse the immutable AST's typed nodes directly. Child iteration
//! follows each node variant's declared semantic order and allocates nothing.

use core::slice;

use super::FDN_VERSION;
use super::ast::{Expression, NodeId, ScalarNode};
use super::validate::ValidationReport;

/// The semantic role of one ordered scalar child reference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChildRole {
    /// Operand of a unary `+` or `-` operation.
    UnaryOperand,
    /// Left operand of a binary operation.
    BinaryLeft,
    /// Right operand of a binary operation.
    BinaryRight,
    /// Zero-based argument of a fixed function call.
    FunctionArgument(usize),
}

/// One borrowed child link in an expression node's declared evaluation order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TypedChild {
    role: ChildRole,
    node: NodeId,
}

impl TypedChild {
    /// Semantic position of the child link.
    #[must_use]
    pub const fn role(self) -> ChildRole {
        self.role
    }

    /// Referenced scalar node identity.
    #[must_use]
    pub const fn node(self) -> NodeId {
        self.node
    }
}

/// Allocation-free iterator over a node's typed children in declared order.
#[derive(Clone, Debug)]
pub struct TypedChildren<'a> {
    inner: TypedChildrenInner<'a>,
}

#[derive(Clone, Debug)]
enum TypedChildrenInner<'a> {
    Empty,
    Unary(Option<NodeId>),
    Binary {
        left: NodeId,
        right: NodeId,
        position: u8,
    },
    Arguments {
        arguments: &'a [NodeId],
        position: usize,
    },
}

impl Iterator for TypedChildren<'_> {
    type Item = TypedChild;

    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.inner {
            TypedChildrenInner::Empty => None,
            TypedChildrenInner::Unary(operand) => operand.take().map(|node| TypedChild {
                role: ChildRole::UnaryOperand,
                node,
            }),
            TypedChildrenInner::Binary {
                left,
                right,
                position,
            } => {
                let child = match *position {
                    0 => TypedChild {
                        role: ChildRole::BinaryLeft,
                        node: *left,
                    },
                    1 => TypedChild {
                        role: ChildRole::BinaryRight,
                        node: *right,
                    },
                    _ => return None,
                };
                *position += 1;
                Some(child)
            }
            TypedChildrenInner::Arguments {
                arguments,
                position,
            } => {
                let index = *position;
                let node = *arguments.get(index)?;
                *position += 1;
                Some(TypedChild {
                    role: ChildRole::FunctionArgument(index),
                    node,
                })
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = match &self.inner {
            TypedChildrenInner::Empty => 0,
            TypedChildrenInner::Unary(operand) => usize::from(operand.is_some()),
            TypedChildrenInner::Binary { position, .. } => {
                usize::from(2_u8.saturating_sub(*position))
            }
            TypedChildrenInner::Arguments {
                arguments,
                position,
            } => arguments.len().saturating_sub(*position),
        };
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for TypedChildren<'_> {}

/// Borrowed description of one validated AST node.
#[derive(Clone, Copy, Debug)]
pub struct DescribedNode<'a> {
    id: NodeId,
    node: &'a ScalarNode,
}

impl<'a> DescribedNode<'a> {
    /// Stable node identity in the expression's local arena.
    #[must_use]
    pub const fn id(self) -> NodeId {
        self.id
    }

    /// Typed operation and its immutable parameters.
    #[must_use]
    pub const fn node(self) -> &'a ScalarNode {
        self.node
    }

    /// Ordered, typed child links for this node.
    #[must_use]
    pub fn children(self) -> TypedChildren<'a> {
        typed_children(self.node)
    }
}

/// Allocation-free iterator over an expression's nodes in arena order.
#[derive(Clone, Debug)]
pub struct DescriptionNodes<'a> {
    inner: core::iter::Enumerate<slice::Iter<'a, ScalarNode>>,
}

impl<'a> Iterator for DescriptionNodes<'a> {
    type Item = DescribedNode<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let (index, node) = self.inner.next()?;
        let Ok(index) = u32::try_from(index) else {
            // Valid expressions cannot exceed the u32 NodeId domain.
            return None;
        };
        Some(DescribedNode {
            id: NodeId::from_index(index),
            node,
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl ExactSizeIterator for DescriptionNodes<'_> {}

/// Read-only, borrowed structural description of a validated expression.
///
/// The description does not copy or rebuild the AST. `nodes()` iterates the
/// flat arena in its stored postorder; use each node's `children()` for
/// semantic left-to-right/function-argument order, which can differ from raw
/// arena order in programmatically built expressions.
#[derive(Clone, Copy, Debug)]
pub struct ExpressionDescription<'a> {
    version: u16,
    root: NodeId,
    nodes: &'a [ScalarNode],
    measurements: ValidationReport,
}

impl<'a> ExpressionDescription<'a> {
    /// FDN notation version used by this expression.
    #[must_use]
    pub const fn version(self) -> u16 {
        self.version
    }

    /// Stable root node identity.
    #[must_use]
    pub const fn root(self) -> NodeId {
        self.root
    }

    /// Number of scalar nodes in arena storage.
    #[must_use]
    pub fn scalar_node_count(self) -> usize {
        self.nodes.len()
    }

    /// Nodes in stable arena/postorder storage.
    #[must_use]
    pub fn nodes(self) -> DescriptionNodes<'a> {
        DescriptionNodes {
            inner: self.nodes.iter().enumerate(),
        }
    }

    /// Borrow one typed node by its expression-local identity.
    #[must_use]
    pub fn node(self, id: NodeId) -> Option<&'a ScalarNode> {
        self.nodes.get(id.index())
    }

    /// Ordered typed children for a node, or `None` for an invalid identity.
    #[must_use]
    pub fn children(self, id: NodeId) -> Option<TypedChildren<'a>> {
        self.node(id).map(typed_children)
    }

    /// Static structural facts measured when this expression was validated.
    #[must_use]
    pub const fn measurements(self) -> ValidationReport {
        self.measurements
    }
}

/// Borrow a read-only structural description without copying the AST.
#[must_use]
pub fn describe(expression: &Expression) -> ExpressionDescription<'_> {
    ExpressionDescription {
        version: expression.version(),
        root: expression.root(),
        nodes: expression.nodes(),
        measurements: expression.validation_report(),
    }
}

/// Return an allocation-free iterator over one node's ordered typed children.
#[must_use]
pub fn children(expression: &Expression, id: NodeId) -> Option<TypedChildren<'_>> {
    expression.node(id).map(typed_children)
}

fn typed_children(node: &ScalarNode) -> TypedChildren<'_> {
    let inner = match node {
        ScalarNode::Integer(_) | ScalarNode::DicePool(_) => TypedChildrenInner::Empty,
        ScalarNode::Unary { operand, .. } => TypedChildrenInner::Unary(Some(*operand)),
        ScalarNode::Binary { left, right, .. } => TypedChildrenInner::Binary {
            left: *left,
            right: *right,
            position: 0,
        },
        ScalarNode::FunctionCall { arguments, .. } => TypedChildrenInner::Arguments {
            arguments,
            position: 0,
        },
    };
    TypedChildren { inner }
}

/// Operand domain used in structured vocabulary metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperandType {
    /// Nonnegative decimal integer fitting `u64`.
    UnsignedInteger,
    /// Signed decimal integer fitting `i128`.
    SignedInteger,
    /// One FDN comparison condition over a signed integer.
    Condition,
    /// One complete scalar numeric expression.
    NumericExpression,
    /// Standard, percentile, Fate, or custom ordered numeric faces.
    FaceDefinition,
    /// A one-or-more ordered signed-integer face list.
    FaceList,
}

/// Cardinality of one ordered operand position in a vocabulary form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperandCardinality {
    /// Exactly one operand is required at this position.
    Required,
    /// This operand position may be omitted.
    Optional,
    /// One or more operands are accepted at this position.
    OneOrMore,
    /// Zero or more operands are accepted at this position.
    ZeroOrMore,
}

/// Structured role/category of an FDN token or lexical form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VocabularyCategory {
    /// Decimal integer syntax.
    Literal,
    /// Die-pool constructor marker.
    DicePool,
    /// Standard, percentile, Fate, or custom face syntax.
    FaceDefinition,
    /// Keep/drop pool operation.
    Selection,
    /// Once-only or recursive reroll.
    Reroll,
    /// Recursive or bounded explosion.
    Explosion,
    /// Per-face minimum or maximum.
    FaceBound,
    /// Terminal success/failure counting.
    Counting,
    /// Comparison used in a condition.
    Comparison,
    /// Bare-pool success-count shorthand.
    CountShorthand,
    /// Unary/binary scalar arithmetic or remainder.
    Arithmetic,
    /// Fixed pure mathematical function.
    Function,
    /// Parentheses, brackets, braces, or punctuation.
    Delimiter,
    /// Ignored ASCII whitespace.
    Whitespace,
}

/// Static metadata for one lexical token, token form, or contextual role.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VocabularyEntry {
    token: &'static str,
    category: VocabularyCategory,
    operands: &'static [OperandType],
    operand_cardinalities: &'static [OperandCardinality],
    precedence: Option<u8>,
    aliases: &'static [&'static str],
    contextual: bool,
    description: &'static str,
}

impl VocabularyEntry {
    /// Canonical token spelling or lexical form (for example `uint`).
    #[must_use]
    pub const fn token(self) -> &'static str {
        self.token
    }

    /// Structured semantic category.
    #[must_use]
    pub const fn category(self) -> VocabularyCategory {
        self.category
    }

    /// Ordered operand-domain descriptors.
    #[must_use]
    pub const fn operands(self) -> &'static [OperandType] {
        self.operands
    }

    /// Cardinality of each operand position, parallel to [`Self::operands`].
    ///
    /// The aggregate arity accessors are derived from these cardinalities, so
    /// optional or repeated positions cannot disagree with the reported arity.
    #[must_use]
    pub const fn operand_cardinalities(self) -> &'static [OperandCardinality] {
        self.operand_cardinalities
    }

    /// Minimum number of operands/parameters accepted by this form.
    #[must_use]
    pub const fn min_arity(self) -> u8 {
        let mut arity = 0;
        let mut index = 0;
        while index < self.operand_cardinalities.len() {
            match self.operand_cardinalities[index] {
                OperandCardinality::Required | OperandCardinality::OneOrMore => arity += 1,
                OperandCardinality::Optional | OperandCardinality::ZeroOrMore => {}
            }
            index += 1;
        }
        arity
    }

    /// Maximum number of operands/parameters, or `None` when unbounded.
    #[must_use]
    pub const fn max_arity(self) -> Option<u8> {
        let mut arity = 0;
        let mut index = 0;
        while index < self.operand_cardinalities.len() {
            match self.operand_cardinalities[index] {
                OperandCardinality::Required | OperandCardinality::Optional => arity += 1,
                OperandCardinality::OneOrMore | OperandCardinality::ZeroOrMore => return None,
            }
            index += 1;
        }
        Some(arity)
    }

    /// Binding precedence; a larger value binds more tightly. `None` means
    /// the item is not a scalar operator with expression precedence.
    #[must_use]
    pub const fn precedence(self) -> Option<u8> {
        self.precedence
    }

    /// Equivalent source forms and contextual shorthand forms.
    #[must_use]
    pub const fn aliases(self) -> &'static [&'static str] {
        self.aliases
    }

    /// Whether surrounding syntax determines this token's role.
    #[must_use]
    pub const fn is_contextual(self) -> bool {
        self.contextual
    }

    /// Short explanation of the token's FDN v1 role.
    #[must_use]
    pub const fn description(self) -> &'static str {
        self.description
    }
}

/// Versioned, static FDN vocabulary suitable for UI and editor discovery.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Vocabulary {
    version: u16,
    entries: &'static [VocabularyEntry],
}

impl Vocabulary {
    /// FDN notation version described by this vocabulary.
    #[must_use]
    pub const fn version(self) -> u16 {
        self.version
    }

    /// All recognized v1 lexical forms and contextual roles in stable order.
    #[must_use]
    pub const fn entries(self) -> &'static [VocabularyEntry] {
        self.entries
    }

    /// Iterate over entries in stable vocabulary order.
    pub fn iter(self) -> slice::Iter<'static, VocabularyEntry> {
        self.entries.iter()
    }
}

const NO_OPERANDS: &[OperandType] = &[];
const ONE_UINT: &[OperandType] = &[OperandType::UnsignedInteger];
const ONE_SIGNED: &[OperandType] = &[OperandType::SignedInteger];
const ONE_CONDITION: &[OperandType] = &[OperandType::Condition];
const ONE_EXPR: &[OperandType] = &[OperandType::NumericExpression];
const TWO_EXPR: &[OperandType] = &[
    OperandType::NumericExpression,
    OperandType::NumericExpression,
];
const THREE_EXPR: &[OperandType] = &[
    OperandType::NumericExpression,
    OperandType::NumericExpression,
    OperandType::NumericExpression,
];
const POOL_OPERANDS: &[OperandType] = &[OperandType::UnsignedInteger, OperandType::FaceDefinition];
const OPTIONAL_EXPLOSION_OPERANDS: &[OperandType] =
    &[OperandType::Condition, OperandType::UnsignedInteger];
const FACE_LIST_OPERAND: &[OperandType] = &[OperandType::SignedInteger];
const NO_CARDINALITIES: &[OperandCardinality] = &[];
const ONE_REQUIRED: &[OperandCardinality] = &[OperandCardinality::Required];
const TWO_REQUIRED: &[OperandCardinality] =
    &[OperandCardinality::Required, OperandCardinality::Required];
const THREE_REQUIRED: &[OperandCardinality] = &[
    OperandCardinality::Required,
    OperandCardinality::Required,
    OperandCardinality::Required,
];
const POOL_CARDINALITIES: &[OperandCardinality] =
    &[OperandCardinality::Optional, OperandCardinality::Required];
const OPTIONAL_EXPLOSION_CARDINALITIES: &[OperandCardinality] =
    &[OperandCardinality::Optional, OperandCardinality::Optional];
const REPEATED_FACE_LIST_CARDINALITIES: &[OperandCardinality] = &[OperandCardinality::OneOrMore];
const NO_ALIASES: &[&str] = &[];
const DIE_COUNT_ALIASES: &[&str] = &["dY has the same meaning as 1dY"];
const COUNT_ALIASES: &[&str] = &["bare comparison C = csC"];
const OMITTED_CONDITION_ALIASES: &[&str] = &["rN = r=N", "roN = ro=N"];
const CONDITION_ALIASES: &[&str] = &["N means =N"];
const BARE_COUNT_ALIASES: &[&str] = &["csC with the comparator written directly after a pool"];
const EXPLOSION_ALIASES: &[&str] = &[
    "!N means explode on equality with N",
    "!!=N means explode on not-equal N",
];
const PERCENTILE_ALIASES: &[&str] = &["d100 has the same ordered outcomes as d%"];
const FATE_ALIASES: &[&str] = &["d[-1,0,1] has the same ordered outcomes as dF"];

const ENTRIES: &[VocabularyEntry] = &[
    VocabularyEntry {
        token: "uint",
        category: VocabularyCategory::Literal,
        operands: NO_OPERANDS,
        operand_cardinalities: NO_CARDINALITIES,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: false,
        description: "Unsigned decimal integer in the u64 domain.",
    },
    VocabularyEntry {
        token: "signed_int",
        category: VocabularyCategory::Literal,
        operands: ONE_SIGNED,
        operand_cardinalities: ONE_REQUIRED,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Optional sign followed by decimal digits, in the i128 domain.",
    },
    VocabularyEntry {
        token: "d",
        category: VocabularyCategory::DicePool,
        operands: POOL_OPERANDS,
        operand_cardinalities: POOL_CARDINALITIES,
        precedence: Some(4),
        aliases: DIE_COUNT_ALIASES,
        contextual: true,
        description: "Construct a pool; omitted count means one die.",
    },
    VocabularyEntry {
        token: "%",
        category: VocabularyCategory::FaceDefinition,
        operands: NO_OPERANDS,
        operand_cardinalities: NO_CARDINALITIES,
        precedence: Some(4),
        aliases: PERCENTILE_ALIASES,
        contextual: true,
        description: "Percentile face marker only when immediately adjacent after d.",
    },
    VocabularyEntry {
        token: "F",
        category: VocabularyCategory::FaceDefinition,
        operands: NO_OPERANDS,
        operand_cardinalities: NO_CARDINALITIES,
        precedence: Some(4),
        aliases: FATE_ALIASES,
        contextual: false,
        description: "Fate faces in the ordered form [-1,0,1].",
    },
    VocabularyEntry {
        token: "[",
        category: VocabularyCategory::FaceDefinition,
        operands: FACE_LIST_OPERAND,
        operand_cardinalities: REPEATED_FACE_LIST_CARDINALITIES,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: false,
        description: "Open a nonempty ordered custom face list.",
    },
    VocabularyEntry {
        token: "]",
        category: VocabularyCategory::Delimiter,
        operands: NO_OPERANDS,
        operand_cardinalities: NO_CARDINALITIES,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: false,
        description: "Close a custom face list.",
    },
    VocabularyEntry {
        token: ",",
        category: VocabularyCategory::Delimiter,
        operands: NO_OPERANDS,
        operand_cardinalities: NO_CARDINALITIES,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: false,
        description: "Separate custom face values or function arguments.",
    },
    VocabularyEntry {
        token: "kh",
        category: VocabularyCategory::Selection,
        operands: ONE_UINT,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Keep the highest unsigned number of active dice.",
    },
    VocabularyEntry {
        token: "kl",
        category: VocabularyCategory::Selection,
        operands: ONE_UINT,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Keep the lowest unsigned number of active dice.",
    },
    VocabularyEntry {
        token: "dh",
        category: VocabularyCategory::Selection,
        operands: ONE_UINT,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Drop the highest unsigned number of active dice.",
    },
    VocabularyEntry {
        token: "dl",
        category: VocabularyCategory::Selection,
        operands: ONE_UINT,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Drop the lowest unsigned number of active dice.",
    },
    VocabularyEntry {
        token: "r",
        category: VocabularyCategory::Reroll,
        operands: ONE_CONDITION,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: OMITTED_CONDITION_ALIASES,
        contextual: false,
        description: "Recursively reroll values matching a condition.",
    },
    VocabularyEntry {
        token: "ro",
        category: VocabularyCategory::Reroll,
        operands: ONE_CONDITION,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: OMITTED_CONDITION_ALIASES,
        contextual: false,
        description: "Reroll each initially matching value once.",
    },
    VocabularyEntry {
        token: "!",
        category: VocabularyCategory::Explosion,
        operands: OPTIONAL_EXPLOSION_OPERANDS,
        operand_cardinalities: OPTIONAL_EXPLOSION_CARDINALITIES,
        precedence: Some(4),
        aliases: EXPLOSION_ALIASES,
        contextual: true,
        description: "Explode recursively on a condition or the die definition's maximum; optional {N} bounds extra rolls.",
    },
    VocabularyEntry {
        token: "mi",
        category: VocabularyCategory::FaceBound,
        operands: ONE_SIGNED,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Raise active values below a signed bound.",
    },
    VocabularyEntry {
        token: "ma",
        category: VocabularyCategory::FaceBound,
        operands: ONE_SIGNED,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Lower active values above a signed bound.",
    },
    VocabularyEntry {
        token: "cs",
        category: VocabularyCategory::Counting,
        operands: ONE_CONDITION,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: COUNT_ALIASES,
        contextual: false,
        description: "Terminally count active values matching a success condition.",
    },
    VocabularyEntry {
        token: "cf",
        category: VocabularyCategory::Counting,
        operands: ONE_CONDITION,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Terminally count active values matching a failure condition.",
    },
    VocabularyEntry {
        token: "=",
        category: VocabularyCategory::Comparison,
        operands: ONE_SIGNED,
        operand_cardinalities: ONE_REQUIRED,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Equality condition; an omitted comparison also means equality.",
    },
    VocabularyEntry {
        token: "!=",
        category: VocabularyCategory::Comparison,
        operands: ONE_SIGNED,
        operand_cardinalities: ONE_REQUIRED,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Not-equal condition; after a pool it is a bare success-count modifier.",
    },
    VocabularyEntry {
        token: "condition",
        category: VocabularyCategory::Comparison,
        operands: ONE_SIGNED,
        operand_cardinalities: ONE_REQUIRED,
        precedence: None,
        aliases: CONDITION_ALIASES,
        contextual: true,
        description: "Optional comparison followed by one signed integer.",
    },
    VocabularyEntry {
        token: "bare_count",
        category: VocabularyCategory::CountShorthand,
        operands: ONE_CONDITION,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: BARE_COUNT_ALIASES,
        contextual: true,
        description: "Comparison plus signed integer immediately after a pool; equivalent to terminal cs.",
    },
    VocabularyEntry {
        token: ">",
        category: VocabularyCategory::Comparison,
        operands: ONE_SIGNED,
        operand_cardinalities: ONE_REQUIRED,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Greater-than condition; bare pool form counts successes.",
    },
    VocabularyEntry {
        token: ">=",
        category: VocabularyCategory::Comparison,
        operands: ONE_SIGNED,
        operand_cardinalities: ONE_REQUIRED,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Greater-or-equal condition; bare pool form counts successes.",
    },
    VocabularyEntry {
        token: "<",
        category: VocabularyCategory::Comparison,
        operands: ONE_SIGNED,
        operand_cardinalities: ONE_REQUIRED,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Less-than condition; bare pool form counts successes.",
    },
    VocabularyEntry {
        token: "<=",
        category: VocabularyCategory::Comparison,
        operands: ONE_SIGNED,
        operand_cardinalities: ONE_REQUIRED,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Less-or-equal condition; bare pool form counts successes.",
    },
    VocabularyEntry {
        token: "+",
        category: VocabularyCategory::Arithmetic,
        operands: ONE_EXPR,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(3),
        aliases: NO_ALIASES,
        contextual: true,
        description: "Unary positive sign; a signed integer spelling is normalized to an integer literal.",
    },
    VocabularyEntry {
        token: "-",
        category: VocabularyCategory::Arithmetic,
        operands: ONE_EXPR,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(3),
        aliases: NO_ALIASES,
        contextual: true,
        description: "Unary negation; a signed integer spelling is normalized to an integer literal.",
    },
    VocabularyEntry {
        token: "+",
        category: VocabularyCategory::Arithmetic,
        operands: TWO_EXPR,
        operand_cardinalities: TWO_REQUIRED,
        precedence: Some(1),
        aliases: NO_ALIASES,
        contextual: true,
        description: "Binary addition; binary operators associate left-to-right.",
    },
    VocabularyEntry {
        token: "-",
        category: VocabularyCategory::Arithmetic,
        operands: TWO_EXPR,
        operand_cardinalities: TWO_REQUIRED,
        precedence: Some(1),
        aliases: NO_ALIASES,
        contextual: true,
        description: "Binary subtraction; binary operators associate left-to-right.",
    },
    VocabularyEntry {
        token: "*",
        category: VocabularyCategory::Arithmetic,
        operands: TWO_EXPR,
        operand_cardinalities: TWO_REQUIRED,
        precedence: Some(2),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Exact multiplication.",
    },
    VocabularyEntry {
        token: "/",
        category: VocabularyCategory::Arithmetic,
        operands: TWO_EXPR,
        operand_cardinalities: TWO_REQUIRED,
        precedence: Some(2),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Exact division.",
    },
    VocabularyEntry {
        token: "%",
        category: VocabularyCategory::Arithmetic,
        operands: TWO_EXPR,
        operand_cardinalities: TWO_REQUIRED,
        precedence: Some(2),
        aliases: NO_ALIASES,
        contextual: true,
        description: "Toward-zero remainder except when the adjacent d% face marker is used.",
    },
    VocabularyEntry {
        token: "(",
        category: VocabularyCategory::Delimiter,
        operands: NO_OPERANDS,
        operand_cardinalities: NO_CARDINALITIES,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Group an expression, begin a function call, or delimit an explosion condition.",
    },
    VocabularyEntry {
        token: ")",
        category: VocabularyCategory::Delimiter,
        operands: NO_OPERANDS,
        operand_cardinalities: NO_CARDINALITIES,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Close a group, function call, or parenthesized explosion condition.",
    },
    VocabularyEntry {
        token: "{",
        category: VocabularyCategory::Delimiter,
        operands: ONE_UINT,
        operand_cardinalities: ONE_REQUIRED,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Open the unsigned extra-roll bound of an explosion.",
    },
    VocabularyEntry {
        token: "}",
        category: VocabularyCategory::Delimiter,
        operands: NO_OPERANDS,
        operand_cardinalities: NO_CARDINALITIES,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Close an explosion extra-roll bound.",
    },
    VocabularyEntry {
        token: "min",
        category: VocabularyCategory::Function,
        operands: TWO_EXPR,
        operand_cardinalities: TWO_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Return the lesser of two numeric arguments, evaluated left-to-right.",
    },
    VocabularyEntry {
        token: "max",
        category: VocabularyCategory::Function,
        operands: TWO_EXPR,
        operand_cardinalities: TWO_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Return the greater of two numeric arguments, evaluated left-to-right.",
    },
    VocabularyEntry {
        token: "clamp",
        category: VocabularyCategory::Function,
        operands: THREE_EXPR,
        operand_cardinalities: THREE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Clamp the first argument to inclusive ordered bounds.",
    },
    VocabularyEntry {
        token: "abs",
        category: VocabularyCategory::Function,
        operands: ONE_EXPR,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Return the absolute value.",
    },
    VocabularyEntry {
        token: "floor",
        category: VocabularyCategory::Function,
        operands: ONE_EXPR,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Round toward negative infinity.",
    },
    VocabularyEntry {
        token: "ceil",
        category: VocabularyCategory::Function,
        operands: ONE_EXPR,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Round toward positive infinity.",
    },
    VocabularyEntry {
        token: "trunc",
        category: VocabularyCategory::Function,
        operands: ONE_EXPR,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Round toward zero.",
    },
    VocabularyEntry {
        token: "round",
        category: VocabularyCategory::Function,
        operands: ONE_EXPR,
        operand_cardinalities: ONE_REQUIRED,
        precedence: Some(4),
        aliases: NO_ALIASES,
        contextual: false,
        description: "Use the supplied generic rounding configuration.",
    },
    VocabularyEntry {
        token: "ASCII whitespace",
        category: VocabularyCategory::Whitespace,
        operands: NO_OPERANDS,
        operand_cardinalities: NO_CARDINALITIES,
        precedence: None,
        aliases: NO_ALIASES,
        contextual: true,
        description: "Space, tab, LF, CR, form feed, and vertical tab are ignored between tokens.",
    },
];

/// Return the complete static FDN v1 token vocabulary.
#[must_use]
pub const fn vocabulary() -> Vocabulary {
    Vocabulary {
        version: FDN_VERSION,
        entries: ENTRIES,
    }
}
