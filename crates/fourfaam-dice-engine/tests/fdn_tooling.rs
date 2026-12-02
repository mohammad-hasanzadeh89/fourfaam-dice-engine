#![cfg(feature = "expressions")]

use fourfaam_dice_engine::fdn::{
    BinaryOperator, ChildRole, Comparison, Condition, EvaluationConfig, ExpressionBuilder,
    ExpressionLimits, FormatErrorKind, FormatRepresentability, Function, HARD_NESTING_LIMIT,
    OperandCardinality, OperandType, PoolFaces, PoolModifier, RerollMode, ScalarNode,
    UnaryOperator, VocabularyCategory, describe, evaluate, format_canonical, parse,
    parse_with_limits, vocabulary,
};
use fourfaam_dice_engine::rng::RawU64Rng;

fn reparse_canonical(source: &str) -> String {
    let original = parse(source).unwrap_or_else(|error| panic!("{source:?}: {error:?}"));
    let canonical = format_canonical(&original).expect("ordinary expression formats");
    let reparsed = parse_with_limits(&canonical, ExpressionLimits::unlimited())
        .unwrap_or_else(|error| panic!("canonical {canonical:?}: {error:?}"));
    assert_eq!(
        format_canonical(&reparsed).expect("reparsed expression formats"),
        canonical,
        "canonical output must be idempotent for {source:?}"
    );
    canonical
}

#[test]
fn grammar_vocabulary_forms_canonicalize_and_round_trip() {
    // Covers every arithmetic/function token, all face shapes and delimiters,
    // all six conditions, every pool modifier family, and contextual `!`/`!=`.
    let sources = [
        "min(+d6,-2*3)+max(4/2,5%2)",
        "clamp(abs(-2),floor(2/3),ceil(4/3))",
        "trunc(5/2)+round(7/2)",
        "2d%+dF+3d[0,0,-1,+2]",
        "4d6kh3kl2dh1dl0",
        "4d6r=1ro!=2",
        "4d6r>1ro>=2r<3ro<=4",
        "4d6!+2",
        "4d6!{0}",
        "4d6!5{2}",
        "4d6!!=-2{1}",
        "4d6!>=-2{3}",
        "4d6!(-2)",
        "4d6mi-2ma+3",
        "4d6cs!=2",
        "4d6cf<-1",
        "4d6!=2",
        "(1+2)*3",
        "d% % 7",
        "2 d 6 kh 1",
    ];
    let canonical: Vec<_> = sources
        .iter()
        .map(|source| reparse_canonical(source))
        .collect();
    assert!(canonical.iter().any(|text| text.contains("!!=")));
    assert!(canonical.iter().any(|text| text.contains("d%%")));
    assert!(canonical.iter().any(|text| text.contains("cf<")));
    assert!(canonical.iter().any(|text| text.contains("ro!=")));

    let vocab = vocabulary();
    assert_eq!(vocab.version(), fourfaam_dice_engine::fdn::FDN_VERSION);
    assert!(vocab.entries().len() >= 40);
    assert!(vocab
        .iter()
        .any(|entry| entry.category() == VocabularyCategory::Explosion && entry.is_contextual()));
    assert!(vocab.iter().any(|entry| {
        entry.token() == "min"
            && entry.category() == VocabularyCategory::Function
            && entry.min_arity() == 2
            && entry.max_arity() == Some(2)
            && entry.precedence().is_some()
    }));
    assert!(vocab.iter().any(|entry| {
        entry.token() == "%" && entry.category() == VocabularyCategory::FaceDefinition
    }));
    for entry in vocab.iter() {
        assert!(entry.min_arity() <= entry.max_arity().unwrap_or(u8::MAX));
        assert!(!entry.description().is_empty());
        let _ = (entry.operands(), entry.aliases());
    }
}

#[test]
fn vocabulary_operand_positions_cardinality_and_aggregate_arity_agree() {
    let vocab = vocabulary();
    let entry = |token: &str, category| {
        vocab
            .iter()
            .find(|entry| entry.token() == token && entry.category() == category)
            .unwrap_or_else(|| panic!("missing vocabulary entry {token:?} ({category:?})"))
    };

    let dice = entry("d", VocabularyCategory::DicePool);
    assert_eq!(
        dice.operands(),
        &[OperandType::UnsignedInteger, OperandType::FaceDefinition]
    );
    assert_eq!(
        dice.operand_cardinalities(),
        &[OperandCardinality::Optional, OperandCardinality::Required]
    );
    assert_eq!((dice.min_arity(), dice.max_arity()), (1, Some(2)));

    let explosion = entry("!", VocabularyCategory::Explosion);
    assert_eq!(
        explosion.operands(),
        &[OperandType::Condition, OperandType::UnsignedInteger]
    );
    assert_eq!(
        explosion.operand_cardinalities(),
        &[OperandCardinality::Optional, OperandCardinality::Optional]
    );
    assert_eq!((explosion.min_arity(), explosion.max_arity()), (0, Some(2)));

    let faces = entry("[", VocabularyCategory::FaceDefinition);
    assert_eq!(faces.operands(), &[OperandType::SignedInteger]);
    assert_eq!(
        faces.operand_cardinalities(),
        &[OperandCardinality::OneOrMore]
    );
    assert_eq!((faces.min_arity(), faces.max_arity()), (1, None));

    for entry in vocab.iter() {
        let operands = entry.operands();
        let cardinalities = entry.operand_cardinalities();
        assert_eq!(
            operands.len(),
            cardinalities.len(),
            "operand positions must be aligned for {:?}",
            entry.token()
        );
        let minimum = cardinalities
            .iter()
            .filter(|cardinality| {
                matches!(
                    cardinality,
                    OperandCardinality::Required | OperandCardinality::OneOrMore
                )
            })
            .count() as u8;
        let maximum = if cardinalities.iter().any(|cardinality| {
            matches!(
                cardinality,
                OperandCardinality::OneOrMore | OperandCardinality::ZeroOrMore
            )
        }) {
            None
        } else {
            Some(cardinalities.len() as u8)
        };
        assert_eq!(
            entry.min_arity(),
            minimum,
            "minimum arity for {:?}",
            entry.token()
        );
        assert_eq!(
            entry.max_arity(),
            maximum,
            "maximum arity for {:?}",
            entry.token()
        );
    }
}

#[test]
fn parser_accepts_optional_dice_count_and_explosion_positions() {
    for (source, count, condition, bound) in [
        ("d6", 1, None, None),
        ("4d6", 4, None, None),
        ("d6!", 1, None, None),
        ("d6!1", 1, Some(1), None),
        ("d6!{1}", 1, None, Some(1)),
        ("d6!1{1}", 1, Some(1), Some(1)),
    ] {
        let expression = parse(source).unwrap_or_else(|error| panic!("{source:?}: {error:?}"));
        let Some(ScalarNode::DicePool(pool)) = expression.node(expression.root()) else {
            panic!("{source:?} should produce a dice-pool root")
        };
        assert_eq!(pool.count, count, "count for {source:?}");
        assert_eq!(pool.faces, PoolFaces::Standard { sides: 6 });
        match (condition, bound, pool.modifiers.as_slice()) {
            (None, None, []) => {}
            (
                condition,
                bound,
                [
                    PoolModifier::Explode {
                        condition: actual,
                        max_extra_rolls,
                    },
                ],
            ) => {
                assert_eq!(
                    actual.map(|condition| condition.value),
                    condition,
                    "condition for {source:?}"
                );
                assert_eq!(*max_extra_rolls, bound, "bound for {source:?}");
            }
            _ => panic!("unexpected modifiers for {source:?}: {:?}", pool.modifiers),
        }
    }
}

#[test]
fn all_pool_modifiers_conditions_face_order_and_signed_explosion_triggers_survive() {
    let examples = [
        ("4d6kh3", 1),
        ("4d6kl3", 1),
        ("4d6dh1", 1),
        ("4d6dl1", 1),
        ("4d6r!=1", 1),
        ("4d6ro=1", 1),
        ("4d6!", 1),
        ("4d6!{2}", 1),
        ("4d6!(-2)", 1),
        ("4d6!>=-2{3}", 1),
        ("4d6!!=-2{3}", 1),
        ("4d6mi-2", 1),
        ("4d6ma+3", 1),
        ("4d6cs!=2", 1),
        ("4d6cf<=-1", 1),
        ("4d6!=2", 1),
    ];
    for (source, _) in examples {
        reparse_canonical(source);
    }

    let original = parse("2d[3,0,3,-1]ro!=0!(-1){1}kh2mi0ma2cs>=1").unwrap();
    let canonical = format_canonical(&original).unwrap();
    let reparsed = parse_with_limits(&canonical, ExpressionLimits::unlimited()).unwrap();
    let Some(ScalarNode::DicePool(pool)) = reparsed.node(reparsed.root()) else {
        panic!("expected root pool")
    };
    assert_eq!(pool.faces, PoolFaces::Custom(vec![3, 0, 3, -1]));
    assert_eq!(pool.modifiers.len(), 6);
    assert!(matches!(
        pool.modifiers[0],
        PoolModifier::Reroll {
            mode: RerollMode::Once,
            condition: Condition {
                comparison: Comparison::NotEqual,
                value: 0
            }
        }
    ));
    assert!(matches!(
        pool.modifiers[1],
        PoolModifier::Explode {
            condition: Some(Condition {
                comparison: Comparison::Equal,
                value: -1
            }),
            max_extra_rolls: Some(1)
        }
    ));
    assert!(matches!(pool.modifiers[2], PoolModifier::KeepHighest(2)));
    assert!(matches!(
        pool.modifiers[3],
        PoolModifier::FaceBound(fourfaam_dice_engine::fdn::FaceBound::Minimum(0))
    ));
    assert!(matches!(
        pool.modifiers[4],
        PoolModifier::FaceBound(fourfaam_dice_engine::fdn::FaceBound::Maximum(2))
    ));
    assert!(matches!(
        pool.modifiers[5],
        PoolModifier::CountSuccess(Condition {
            comparison: Comparison::GreaterOrEqual,
            value: 1
        })
    ));

    for faces in [
        PoolFaces::Standard { sides: u64::MAX },
        PoolFaces::Percentile,
        PoolFaces::Fate,
        PoolFaces::Custom(vec![i128::MIN, 0, i128::MAX, 0]),
    ] {
        let mut builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
        let root = builder.pool(1, faces.clone(), Vec::new()).unwrap();
        let expression = builder.build(root).unwrap();
        let text = format_canonical(&expression).unwrap();
        let parsed = parse_with_limits(&text, ExpressionLimits::unlimited()).unwrap();
        assert_eq!(
            format_canonical(&parsed).unwrap(),
            text,
            "face shape {faces:?} must be canonical and stable"
        );
    }
}

#[test]
fn programmatic_signed_edges_preserve_literal_and_explicit_unary_nodes() {
    for value in [i128::MIN, i128::MAX, -1, 0, 1] {
        let mut builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
        let root = builder.integer(value).unwrap();
        let expression = builder.build(root).unwrap();
        let text = format_canonical(&expression).unwrap();
        let reparsed = parse_with_limits(&text, ExpressionLimits::unlimited()).unwrap();
        assert!(matches!(
            reparsed.node(reparsed.root()),
            Some(ScalarNode::Integer(parsed)) if *parsed == value
        ));
    }

    for operator in [UnaryOperator::Plus, UnaryOperator::Minus] {
        let mut builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
        let integer = builder.integer(i128::MIN).unwrap();
        let root = builder.unary(operator, integer).unwrap();
        let expression = builder.build(root).unwrap();
        let text = format_canonical(&expression).unwrap();
        assert!(text.contains("(-170141183460469231731687303715884105728)"));
        let reparsed = parse_with_limits(&text, ExpressionLimits::unlimited()).unwrap();
        assert!(matches!(
            reparsed.node(reparsed.root()),
            Some(ScalarNode::Unary { operator: parsed, .. }) if *parsed == operator
        ));
        assert_eq!(format_canonical(&reparsed).unwrap(), text);
    }
}

#[test]
fn checked_arithmetic_tree_grouping_is_not_reassociated() {
    let maximum = i128::MAX.to_string();
    let source = format!("{maximum}+(1-2)");
    let expression = parse_with_limits(&source, ExpressionLimits::unlimited()).unwrap();
    let canonical = format_canonical(&expression).unwrap();
    assert_eq!(canonical, source);
    let reparsed = parse_with_limits(&canonical, ExpressionLimits::unlimited()).unwrap();
    let Some(ScalarNode::Binary {
        operator: BinaryOperator::Add,
        right,
        ..
    }) = reparsed.node(reparsed.root())
    else {
        panic!("right-grouped addition must remain the root operation")
    };
    assert!(matches!(
        reparsed.node(*right),
        Some(ScalarNode::Binary {
            operator: BinaryOperator::Subtract,
            ..
        })
    ));

    let mut left_grouped = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
    let max = left_grouped.integer(i128::MAX).unwrap();
    let one = left_grouped.integer(1).unwrap();
    let overflow = left_grouped.binary(BinaryOperator::Add, max, one).unwrap();
    let two = left_grouped.integer(2).unwrap();
    let root = left_grouped
        .binary(BinaryOperator::Subtract, overflow, two)
        .unwrap();
    let left_grouped = left_grouped.build(root).unwrap();
    let left_text = format_canonical(&left_grouped).unwrap();
    assert_eq!(left_text, format!("{maximum}+1-2"));
    assert_ne!(left_text, canonical);
}

#[derive(Debug)]
struct ScriptedRng {
    words: Vec<u64>,
    calls: usize,
}

impl ScriptedRng {
    fn new(words: &[u64]) -> Self {
        Self {
            words: words.to_vec(),
            calls: 0,
        }
    }
}

impl RawU64Rng for ScriptedRng {
    fn next_raw_u64(&mut self) -> u64 {
        let word = self.words.get(self.calls).copied().unwrap_or(u64::MAX);
        self.calls += 1;
        word
    }
}

#[test]
fn canonical_reparse_keeps_evaluation_result_draw_order_and_ordered_faces() {
    let source = "2d[3,0,3,-1]ro=0!>=3{1}kh2mi0ma2+1d6";
    let original = parse_with_limits(source, ExpressionLimits::unlimited()).unwrap();
    let text = format_canonical(&original).unwrap();
    let reparsed = parse_with_limits(&text, ExpressionLimits::unlimited()).unwrap();
    let words = [u64::MAX, 0, u64::MAX, 1, 0];
    let mut original_rng = ScriptedRng::new(&words);
    let original_result =
        evaluate(&original, &mut original_rng, EvaluationConfig::default()).unwrap();
    let mut canonical_rng = ScriptedRng::new(&words);
    let canonical_result =
        evaluate(&reparsed, &mut canonical_rng, EvaluationConfig::default()).unwrap();
    assert_eq!(original_result.value, canonical_result.value);
    assert_eq!(original_result.budget_usage, canonical_result.budget_usage);
    assert_eq!(original_rng.calls, canonical_rng.calls);
    let original_samples: Vec<_> = original_result
        .trace
        .node_evaluations
        .iter()
        .filter_map(|record| record.pool.as_ref())
        .flat_map(|pool| {
            pool.samples
                .iter()
                .map(|die| (die.lineage, die.face_index, die.sampled_value, die.value))
        })
        .collect();
    let canonical_samples: Vec<_> = canonical_result
        .trace
        .node_evaluations
        .iter()
        .filter_map(|record| record.pool.as_ref())
        .flat_map(|pool| {
            pool.samples
                .iter()
                .map(|die| (die.lineage, die.face_index, die.sampled_value, die.value))
        })
        .collect();
    assert_eq!(original_samples, canonical_samples);
}

#[test]
fn description_borrows_nodes_and_iterates_children_in_declared_order() {
    let mut builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
    let right = builder
        .pool(1, PoolFaces::Standard { sides: 6 }, Vec::new())
        .unwrap();
    let left = builder
        .pool(1, PoolFaces::Standard { sides: 6 }, Vec::new())
        .unwrap();
    let root = builder
        .binary(BinaryOperator::Subtract, left, right)
        .unwrap();
    let expression = builder.build(root).unwrap();
    assert_eq!(right.as_u32(), 0);
    assert_eq!(left.as_u32(), 1);

    let description = describe(&expression);
    assert_eq!(
        description.version(),
        fourfaam_dice_engine::fdn::FDN_VERSION
    );
    assert_eq!(description.root(), root);
    assert_eq!(description.scalar_node_count(), 3);
    assert_eq!(description.measurements().scalar_depth(), 2);
    let node = description.nodes().last().unwrap();
    assert_eq!(node.id(), root);
    assert!(matches!(node.node(), ScalarNode::Binary { .. }));
    let ordered: Vec<_> = node.children().collect();
    assert_eq!(ordered[0].role(), ChildRole::BinaryLeft);
    assert_eq!(ordered[0].node(), left);
    assert_eq!(ordered[1].role(), ChildRole::BinaryRight);
    assert_eq!(ordered[1].node(), right);

    let mut function_builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
    let second = function_builder.integer(2).unwrap();
    let first = function_builder.integer(1).unwrap();
    let third = function_builder.integer(3).unwrap();
    let call = function_builder
        .function(Function::Clamp, vec![first, second, third])
        .unwrap();
    let function = function_builder.build(call).unwrap();
    let children: Vec<_> = describe(&function).children(call).unwrap().collect();
    assert_eq!(
        children
            .iter()
            .map(|child| child.role())
            .collect::<Vec<_>>(),
        [
            ChildRole::FunctionArgument(0),
            ChildRole::FunctionArgument(1),
            ChildRole::FunctionArgument(2)
        ]
    );
    assert_eq!(
        children
            .iter()
            .map(|child| child.node())
            .collect::<Vec<_>>(),
        [first, second, third]
    );
}

#[test]
fn flat_chains_use_no_recursive_formatter_stack_and_hard_nesting_is_reported() {
    let source = core::iter::repeat_n("1", 160).collect::<Vec<_>>().join("+");
    let expression = parse_with_limits(&source, ExpressionLimits::unlimited()).unwrap();
    assert_eq!(format_canonical(&expression).unwrap(), source);
    assert!(
        parse(&source).is_err(),
        "default structural-depth policy is distinct"
    );

    let mut builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
    let mut subtree = builder.integer(1).unwrap();
    for _ in 0..(HARD_NESTING_LIMIT + 2) {
        let left = builder.integer(1).unwrap();
        subtree = builder.binary(BinaryOperator::Add, left, subtree).unwrap();
    }
    let expression = builder.build(subtree).unwrap();
    assert!(matches!(
        format_canonical(&expression).unwrap_err().kind(),
        FormatErrorKind::NotRepresentable {
            reason: FormatRepresentability::ParserNesting,
            limit: HARD_NESTING_LIMIT,
            required
        } if required > HARD_NESTING_LIMIT
    ));
}
