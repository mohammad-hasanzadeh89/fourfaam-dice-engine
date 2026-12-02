#![cfg(feature = "expressions")]

use fourfaam_dice_engine::fdn::{
    BinaryOperator, Comparison, Condition, Expression, ExpressionLimit, ExpressionLimits,
    FaceBound, FdnError, HARD_NESTING_LIMIT, ParseErrorKind, PoolFaces, PoolModifier, RerollMode,
    ScalarNode, UnaryOperator, parse, parse_with_limits,
};

fn parse_ok(source: &str) -> Expression {
    parse(source).unwrap_or_else(|error| panic!("{source:?}: {error:?}"))
}

fn pool(expression: &Expression, index: usize) -> &fourfaam_dice_engine::fdn::DicePool {
    match &expression.nodes()[index] {
        ScalarNode::DicePool(pool) => pool,
        node => panic!("expected a pool at {index}, got {node:?}"),
    }
}

#[test]
fn arithmetic_precedence_associativity_grouping_and_signed_literal_normalization() {
    let expression = parse_ok("10-3-2*4%3");
    assert!(matches!(
        expression.node(expression.root()),
        Some(ScalarNode::Binary {
            operator: BinaryOperator::Subtract,
            ..
        })
    ));
    let ScalarNode::Binary { left, right, .. } = expression.node(expression.root()).expect("root")
    else {
        panic!("expected subtraction")
    };
    assert!(matches!(
        expression.node(*left),
        Some(ScalarNode::Binary {
            operator: BinaryOperator::Subtract,
            ..
        })
    ));
    assert!(matches!(
        expression.node(*right),
        Some(ScalarNode::Binary {
            operator: BinaryOperator::Remainder,
            ..
        })
    ));

    let grouped = parse_ok("(1+2)*3");
    assert!(matches!(
        grouped.node(grouped.root()),
        Some(ScalarNode::Binary {
            operator: BinaryOperator::Multiply,
            ..
        })
    ));
    let signed = parse_ok("-1 + +2");
    assert!(matches!(signed.nodes()[0], ScalarNode::Integer(-1)));
    assert!(matches!(signed.nodes()[1], ScalarNode::Integer(2)));
    assert!(
        !signed
            .nodes()
            .iter()
            .any(|node| matches!(node, ScalarNode::Unary { .. }))
    );

    let signed_pool = parse_ok("-2d6");
    assert!(matches!(
        signed_pool.node(signed_pool.root()),
        Some(ScalarNode::Unary {
            operator: UnaryOperator::Minus,
            ..
        })
    ));
}

#[test]
fn dice_face_forms_and_ordered_custom_faces_are_typed_without_deduplication() {
    let expression = parse_ok("d20 + 2d% + 4dF + 2d[-1,0,1,1]");
    let pools: Vec<_> = expression
        .nodes()
        .iter()
        .filter_map(|node| match node {
            ScalarNode::DicePool(pool) => Some(pool),
            _ => None,
        })
        .collect();
    assert_eq!(pools.len(), 4);
    assert_eq!(pools[0].count, 1);
    assert_eq!(pools[0].faces, PoolFaces::Standard { sides: 20 });
    assert_eq!(pools[1].count, 2);
    assert_eq!(pools[1].faces, PoolFaces::Percentile);
    assert_eq!(pools[2].faces, PoolFaces::Fate);
    assert_eq!(pools[3].faces, PoolFaces::Custom(vec![-1, 0, 1, 1]));

    let all_standard_sizes = parse_ok("1d1 + 1d18446744073709551615");
    assert_eq!(
        pool(&all_standard_sizes, 0).faces,
        PoolFaces::Standard { sides: 1 }
    );
    assert_eq!(
        pool(&all_standard_sizes, 1).faces,
        PoolFaces::Standard { sides: u64::MAX }
    );
}

#[test]
fn modifiers_keep_source_order_and_disambiguation_rules_coexist() {
    let expression = parse_ok(
        "8d10ro1kh5!>=10{2}mi-1cs!=7 + 4d6!!=5 + d6!+2 + d6!-2 + d6!(=-1) + d6!=5 + 2d6>=-1",
    );
    let first = pool(&expression, 0);
    assert_eq!(
        first.modifiers,
        vec![
            PoolModifier::Reroll {
                mode: RerollMode::Once,
                condition: Condition::equal(1),
            },
            PoolModifier::KeepHighest(5),
            PoolModifier::Explode {
                condition: Some(Condition::new(Comparison::GreaterOrEqual, 10)),
                max_extra_rolls: Some(2),
            },
            PoolModifier::FaceBound(FaceBound::Minimum(-1)),
            PoolModifier::CountSuccess(Condition::new(Comparison::NotEqual, 7)),
        ]
    );
    assert_eq!(
        pool(&expression, 1).modifiers,
        vec![PoolModifier::Explode {
            condition: Some(Condition::new(Comparison::NotEqual, 5)),
            max_extra_rolls: None,
        }]
    );
    assert_eq!(
        pool(&expression, 3).modifiers,
        vec![PoolModifier::Explode {
            condition: None,
            max_extra_rolls: None,
        }]
    );
    assert_eq!(
        pool(&expression, 11).modifiers,
        vec![PoolModifier::Explode {
            condition: Some(Condition::equal(-1)),
            max_extra_rolls: None,
        }]
    );
    assert_eq!(
        pool(&expression, 13).modifiers,
        vec![PoolModifier::CountSuccess(Condition::new(
            Comparison::NotEqual,
            5
        ))]
    );
    assert_eq!(
        pool(&expression, 15).modifiers,
        vec![PoolModifier::CountSuccess(Condition::new(
            Comparison::GreaterOrEqual,
            -1
        ))]
    );
    let explicit_signed_comparison = parse_ok("d6!<=-1");
    assert_eq!(
        pool(&explicit_signed_comparison, 0).modifiers,
        vec![PoolModifier::Explode {
            condition: Some(Condition::new(Comparison::LessOrEqual, -1)),
            max_extra_rolls: None,
        }]
    );
    let bare_explosion = parse_ok("d6!5");
    assert_eq!(
        pool(&bare_explosion, 0).modifiers,
        vec![PoolModifier::Explode {
            condition: Some(Condition::equal(5)),
            max_extra_rolls: None,
        }]
    );
    // `d6!+2` is explosion followed by addition, while `d6!-2` is
    // explosion followed by subtraction. Bare `!=` remains success counting.
    assert!(expression.nodes().iter().any(|node| matches!(
        node,
        ScalarNode::Binary {
            operator: BinaryOperator::Add,
            ..
        }
    )));
    assert!(expression.nodes().iter().any(|node| matches!(
        node,
        ScalarNode::Binary {
            operator: BinaryOperator::Subtract,
            ..
        }
    )));
}

#[test]
fn recursive_reroll_failure_count_and_explicit_comparison_conditions_parse() {
    let expression = parse_ok("3d8r=1cf<=2");
    assert_eq!(
        pool(&expression, 0).modifiers,
        vec![
            PoolModifier::Reroll {
                mode: RerollMode::Recursive,
                condition: Condition::equal(1),
            },
            PoolModifier::CountFailure(Condition::new(Comparison::LessOrEqual, 2)),
        ]
    );
    let equivalent = parse_ok("3d8r1");
    assert_eq!(
        pool(&equivalent, 0).modifiers[0],
        PoolModifier::Reroll {
            mode: RerollMode::Recursive,
            condition: Condition::equal(1),
        }
    );
}

#[test]
fn fixed_function_vocabulary_and_exact_arity_are_enforced() {
    for (name, arity) in [
        ("min", 2),
        ("max", 2),
        ("clamp", 3),
        ("abs", 1),
        ("floor", 1),
        ("ceil", 1),
        ("trunc", 1),
        ("round", 1),
    ] {
        let args = (0..arity).map(|_| "1").collect::<Vec<_>>().join(",");
        let expression = parse_ok(&format!("{name}({args})"));
        assert!(matches!(
            expression.node(expression.root()),
            Some(ScalarNode::FunctionCall { .. })
        ));
    }
    let cases = ["min(1)", "abs(1,2)", "clamp(1,2)", "max(1,2,3)"];
    for source in cases {
        let error = parse(source).unwrap_err();
        assert!(
            matches!(error.kind(), ParseErrorKind::FunctionArity { .. }),
            "{source}: {error:?}"
        );
    }
    assert!(matches!(
        parse("MIN(1,2)").unwrap_err().kind(),
        ParseErrorKind::UnknownIdentifier
    ));
}

#[test]
fn signed_literal_and_condition_i128_edges_are_preserved() {
    let min = parse_ok("-170141183460469231731687303715884105728");
    assert!(matches!(min.nodes(), [ScalarNode::Integer(i128::MIN)]));
    let max = parse_ok("170141183460469231731687303715884105727");
    assert!(matches!(max.nodes(), [ScalarNode::Integer(i128::MAX)]));
    let custom = parse_ok(
        "d[-170141183460469231731687303715884105728,170141183460469231731687303715884105727]",
    );
    assert_eq!(
        pool(&custom, 0).faces,
        PoolFaces::Custom(vec![i128::MIN, i128::MAX])
    );
    let condition = parse_ok("dFcs>=-170141183460469231731687303715884105728");
    assert_eq!(
        pool(&condition, 0).modifiers,
        vec![PoolModifier::CountSuccess(Condition::new(
            Comparison::GreaterOrEqual,
            i128::MIN
        ))]
    );

    assert!(matches!(
        parse("170141183460469231731687303715884105728")
            .unwrap_err()
            .kind(),
        ParseErrorKind::IntegerOutOfRange(_)
    ));
    assert!(matches!(
        parse("-170141183460469231731687303715884105729")
            .unwrap_err()
            .kind(),
        ParseErrorKind::IntegerOutOfRange(_)
    ));
}

#[test]
fn lexical_syntax_and_semantic_errors_have_utf8_byte_ranges() {
    let invalid_char = parse("1 + é").unwrap_err();
    assert_eq!(invalid_char.span().start_byte(), 4);
    assert_eq!(invalid_char.span().end_byte(), 6);
    assert!(matches!(
        invalid_char.kind(),
        ParseErrorKind::UnexpectedCharacter('é')
    ));

    let trailing = parse("1 2").unwrap_err();
    assert_eq!(trailing.kind(), ParseErrorKind::TrailingInput);
    assert_eq!(trailing.span().start_byte(), 2);
    assert_eq!(trailing.span().end_byte(), 3);

    let zero_count = parse("0d6").unwrap_err();
    assert_eq!(zero_count.span().start_byte(), 0);
    assert_eq!(zero_count.span().end_byte(), 1);
    assert!(matches!(
        zero_count.kind(),
        ParseErrorKind::Ast(FdnError::Core(_))
    ));

    let bad_sides = parse("d0").unwrap_err();
    assert_eq!(bad_sides.span().start_byte(), 1);
    assert_eq!(bad_sides.span().end_byte(), 2);

    let empty_faces = parse("d[]").unwrap_err();
    assert!(matches!(empty_faces.kind(), ParseErrorKind::Ast(_)));
    assert_eq!(empty_faces.span().start_byte(), 1);
    assert_eq!(empty_faces.span().end_byte(), 3);

    let oversized_count = parse("18446744073709551616d6").unwrap_err();
    assert!(matches!(
        oversized_count.kind(),
        ParseErrorKind::IntegerOutOfRange(fourfaam_dice_engine::fdn::IntegerDomain::Unsigned64)
    ));
}

#[test]
fn malformed_and_incompatible_notation_is_rejected() {
    for source in [
        "",
        "1+",
        "d",
        "d %",
        "d[]",
        "d[1,]",
        "d[1 2]",
        "1.5",
        "2^3",
        "(1+2",
        "min(1,)",
        "nope(1)",
        "(2+3)d6",
        "d(2+3)",
        "2d6kh(1)",
        "2d6r",
        "2d6ro>=",
        "2d6!{",
        "2d6!{1",
        "2d6cs1kh1",
        "2d6!(-1+2)",
        "2d6==1",
    ] {
        assert!(parse(source).is_err(), "accepted malformed FDN {source:?}");
    }
    // Function arity is a separate, intentional structured diagnostic.
    assert!(matches!(
        parse("abs()").unwrap_err().kind(),
        ParseErrorKind::FunctionArity { .. }
    ));
}

#[test]
fn precedence_of_remainder_and_percentile_marker_is_contextual() {
    let expression = parse_ok("2d% % 3 + 4");
    let Some(ScalarNode::Binary {
        operator: BinaryOperator::Add,
        left,
        ..
    }) = expression.node(expression.root())
    else {
        panic!("expected addition root")
    };
    assert!(matches!(
        expression.node(*left),
        Some(ScalarNode::Binary {
            operator: BinaryOperator::Remainder,
            ..
        })
    ));
    assert_eq!(pool(&expression, 0).faces, PoolFaces::Percentile);
}

#[test]
fn iterative_parser_preserves_mixed_precedence_and_error_boundaries() {
    let source = "1+2*3-4%3/2";
    let mut limits = ExpressionLimits::unlimited();
    limits.max_source_bytes = Some(u64::try_from(source.len()).expect("source length fits u64"));
    limits.max_nodes = Some(11);
    limits.max_depth = Some(4);
    let expression = parse_with_limits(source, limits).expect("bounded mixed precedence parses");
    let Some(ScalarNode::Binary {
        operator: BinaryOperator::Subtract,
        left,
        right,
    }) = expression.node(expression.root())
    else {
        panic!("expected subtraction at the root")
    };
    assert!(matches!(
        expression.node(*left),
        Some(ScalarNode::Binary {
            operator: BinaryOperator::Add,
            ..
        })
    ));
    let Some(ScalarNode::Binary {
        operator: BinaryOperator::Divide,
        left: remainder,
        ..
    }) = expression.node(*right)
    else {
        panic!("expected remainder/division on the right")
    };
    assert!(matches!(
        expression.node(*remainder),
        Some(ScalarNode::Binary {
            operator: BinaryOperator::Remainder,
            ..
        })
    ));

    let error = parse("min(1 2)").unwrap_err();
    assert_eq!(error.kind(), ParseErrorKind::Expected("`,` or `)`"));
    assert_eq!(error.span().start_byte(), 6);
    assert_eq!(error.span().end_byte(), 7);

    let error = parse("((1)").unwrap_err();
    assert_eq!(error.kind(), ParseErrorKind::Expected("`)`"));
    assert_eq!(error.span().start_byte(), 4);
    assert_eq!(error.span().end_byte(), 4);

    let error = parse("-").unwrap_err();
    assert_eq!(error.kind(), ParseErrorKind::Expected("an expression"));
    assert_eq!(error.span().start_byte(), 1);
    assert_eq!(error.span().end_byte(), 1);

    let mut limits = ExpressionLimits::unlimited();
    limits.max_depth = Some(1);

    // Integer/dice disambiguation looks one token ahead, so this malformed
    // token is diagnosed before the product's right operand can be reduced.
    let error = parse_with_limits("1*2é", limits).unwrap_err();
    assert_eq!(error.kind(), ParseErrorKind::UnexpectedCharacter('é'));
    assert_eq!(error.span().start_byte(), 3);
    assert_eq!(error.span().end_byte(), 5);

    // Once the grouped RHS is complete, product reduction retains priority
    // over a malformed trailing token; additive reduction does not.
    let error = parse_with_limits("1*(2)é", limits).unwrap_err();
    assert!(matches!(
        error.kind(),
        ParseErrorKind::Ast(FdnError::ExpressionLimitExceeded {
            resource: ExpressionLimit::Depth,
            limit: 1,
            attempted: 2,
        })
    ));
    assert_eq!(error.span().start_byte(), 1);
    assert_eq!(error.span().end_byte(), 2);

    let error = parse_with_limits("1+(2)é", limits).unwrap_err();
    assert_eq!(error.kind(), ParseErrorKind::UnexpectedCharacter('é'));
    assert_eq!(error.span().start_byte(), 5);
    assert_eq!(error.span().end_byte(), 7);
}

#[test]
fn raw_call_validation_waits_for_face_shape_and_aggregates_guaranteed_draws() {
    let mut limits = ExpressionLimits::default();
    limits.dice.max_logical_draws = Some(9);
    limits.dice.max_raw_rng_calls = Some(0);
    let deterministic = parse_with_limits("d1!{2}!{2}", limits).unwrap();
    assert_eq!(deterministic.validation_report().minimum_logical_draws(), 9);
    assert_eq!(deterministic.validation_report().minimum_raw_rng_calls(), 0);

    let source = "d1!{2}!{2}+2d2!>=1{2}!>=1{2}";
    let mut limits = ExpressionLimits::default();
    limits.dice.max_logical_draws = Some(27);
    limits.dice.max_raw_rng_calls = Some(18);
    let mixed = parse_with_limits(source, limits).unwrap();
    assert_eq!(mixed.validation_report().minimum_logical_draws(), 27);
    assert_eq!(mixed.validation_report().minimum_raw_rng_calls(), 18);

    let mut limits = ExpressionLimits::default();
    limits.dice.max_raw_rng_calls = Some(0);
    let source = "d[4,4]";
    let error = parse_with_limits(source, limits).unwrap_err();
    assert_eq!(error.span().start_byte(), 0);
    assert_eq!(error.span().end_byte(), source.len() as u64);
    assert!(matches!(
        error.kind(),
        ParseErrorKind::Ast(FdnError::Core(
            fourfaam_dice_engine::error::Error::LimitExceeded {
                resource: fourfaam_dice_engine::error::ResourceLimit::RawRngCalls,
                limit: 0,
                attempted: 1,
            }
        ))
    ));
}

#[test]
fn policy_caps_and_unlimited_parser_remain_stack_safe_and_iterative() {
    let limits = ExpressionLimits {
        max_source_bytes: Some(3),
        ..ExpressionLimits::default()
    };
    assert!(parse_with_limits("1+2", limits).is_ok());
    let error = parse_with_limits("1+2 ", limits).unwrap_err();
    assert!(matches!(
        error.kind(),
        ParseErrorKind::Ast(FdnError::ExpressionLimitExceeded {
            resource: ExpressionLimit::SourceBytes,
            limit: 3,
            attempted: 4,
        })
    ));
    assert_eq!(error.span().start_byte(), 0);
    assert_eq!(error.span().end_byte(), 4);
    let invalid_and_oversized = parse_with_limits("éé", limits).unwrap_err();
    assert!(matches!(
        invalid_and_oversized.kind(),
        ParseErrorKind::Ast(FdnError::ExpressionLimitExceeded { .. })
    ));

    let mut limits = ExpressionLimits::unlimited();
    limits.max_nodes = Some(2);
    let error = parse_with_limits("1+2", limits).unwrap_err();
    assert!(matches!(
        error.kind(),
        ParseErrorKind::Ast(FdnError::ExpressionLimitExceeded {
            resource: ExpressionLimit::Nodes,
            limit: 2,
            attempted: 3,
        })
    ));

    let mut limits = ExpressionLimits::unlimited();
    limits.max_depth = Some(2);
    assert!(parse_with_limits("1+2", limits).is_ok());
    let error = parse_with_limits("1+2+3", limits).unwrap_err();
    assert!(matches!(
        error.kind(),
        ParseErrorKind::Ast(FdnError::ExpressionLimitExceeded {
            resource: ExpressionLimit::Depth,
            limit: 2,
            attempted: 3,
        })
    ));
    assert_eq!(error.span().start_byte(), 3);
    assert_eq!(error.span().end_byte(), 4);

    let error = parse_with_limits("(((1)))", limits).unwrap_err();
    assert!(matches!(
        error.kind(),
        ParseErrorKind::Ast(FdnError::ExpressionLimitExceeded {
            resource: ExpressionLimit::Depth,
            limit: 2,
            attempted: 3,
        })
    ));
    assert_eq!(error.span().start_byte(), 2);
    assert_eq!(error.span().end_byte(), 3);

    let mut hostile_limits = ExpressionLimits::unlimited();
    hostile_limits.max_depth = None;
    hostile_limits.max_nodes = None;
    hostile_limits.max_source_bytes = None;
    let hostile = "+".repeat(usize::try_from(HARD_NESTING_LIMIT).unwrap() + 2) + "1";
    let error = parse_with_limits(&hostile, hostile_limits).unwrap_err();
    assert_eq!(
        error.kind(),
        ParseErrorKind::HardNestingLimit {
            limit: HARD_NESTING_LIMIT
        }
    );
}

#[test]
fn nested_groups_functions_and_unaries_are_safe_on_a_64k_stack() {
    std::thread::Builder::new()
        .name("fdn-parser-64k-stack".to_owned())
        .stack_size(64 * 1024)
        .spawn(|| {
            let limits = ExpressionLimits::unlimited();

            for source in [
                "((((1))))".to_owned(),
                "abs(abs(1))".to_owned(),
                "---d6".to_owned(),
            ] {
                assert!(parse_with_limits(&source, limits).is_ok(), "{source:?}");
            }

            let groups = "(".repeat(usize::try_from(HARD_NESTING_LIMIT).unwrap());
            let group_closes = ")".repeat(usize::try_from(HARD_NESTING_LIMIT).unwrap());
            let at_cap = format!("{groups}1{group_closes}");
            assert!(parse_with_limits(&at_cap, limits).is_ok());
            let over_cap = format!("({at_cap})");
            let error = parse_with_limits(&over_cap, limits).unwrap_err();
            assert_eq!(
                error.kind(),
                ParseErrorKind::HardNestingLimit {
                    limit: HARD_NESTING_LIMIT
                }
            );
            assert_eq!(error.span().start_byte(), HARD_NESTING_LIMIT);
            assert_eq!(error.span().end_byte(), HARD_NESTING_LIMIT + 1);

            let nested_functions = "abs(".repeat(usize::try_from(HARD_NESTING_LIMIT).unwrap());
            let function_closes = ")".repeat(usize::try_from(HARD_NESTING_LIMIT).unwrap());
            let at_cap = format!("{nested_functions}1{function_closes}");
            assert!(parse_with_limits(&at_cap, limits).is_ok());
            let over_cap = format!("abs({at_cap})");
            let error = parse_with_limits(&over_cap, limits).unwrap_err();
            assert_eq!(
                error.kind(),
                ParseErrorKind::HardNestingLimit {
                    limit: HARD_NESTING_LIMIT
                }
            );
            assert_eq!(error.span().start_byte(), 4 * HARD_NESTING_LIMIT);
            assert_eq!(error.span().end_byte(), 4 * HARD_NESTING_LIMIT + 3);

            let unary_at_cap = format!(
                "{}d6",
                "-".repeat(usize::try_from(HARD_NESTING_LIMIT).unwrap())
            );
            assert!(parse_with_limits(&unary_at_cap, limits).is_ok());
            let unary_over_cap = format!("-{unary_at_cap}");
            let error = parse_with_limits(&unary_over_cap, limits).unwrap_err();
            assert_eq!(
                error.kind(),
                ParseErrorKind::HardNestingLimit {
                    limit: HARD_NESTING_LIMIT
                }
            );
            assert_eq!(error.span().start_byte(), HARD_NESTING_LIMIT);
            assert_eq!(error.span().end_byte(), HARD_NESTING_LIMIT + 1);
        })
        .expect("spawn 64 KiB parser test thread")
        .join()
        .expect("64 KiB parser test thread did not panic");
}

#[test]
fn node_source_and_dice_policy_limits_apply_before_large_pool_scratch_growth() {
    let mut limits = ExpressionLimits::unlimited();
    limits.dice.max_face_list_len = Some(2);
    let error = parse_with_limits("d[1,2,3]", limits).unwrap_err();
    assert!(matches!(
        error.kind(),
        ParseErrorKind::Ast(FdnError::Core(_))
    ));
    assert_eq!(error.span().start_byte(), 6);
    assert_eq!(error.span().end_byte(), 7);

    let mut limits = ExpressionLimits::unlimited();
    limits.max_nodes = Some(2);
    let error = parse_with_limits("d[1,2]", limits).unwrap_err();
    assert!(matches!(
        error.kind(),
        ParseErrorKind::Ast(FdnError::ExpressionLimitExceeded {
            resource: ExpressionLimit::Nodes,
            limit: 2,
            attempted: 3,
        })
    ));
}

#[test]
fn whitespace_can_separate_tokens_but_does_not_split_numbers_or_operators() {
    let spaced = parse_ok(" 2 d 6 kh 1 + min ( 3 , 4 ) \n");
    assert_eq!(pool(&spaced, 0).count, 2);
    assert!(parse("2d6 > = 3").is_err());
    assert!(parse("1 2").is_err());
    assert!(parse("d% ").is_ok());
}
