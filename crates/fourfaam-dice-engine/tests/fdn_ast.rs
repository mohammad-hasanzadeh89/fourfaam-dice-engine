#![cfg(feature = "expressions")]

use fourfaam_dice_engine::Limits;
use fourfaam_dice_engine::error::{Error, ResourceLimit};
use fourfaam_dice_engine::fdn::{
    BinaryOperator, Comparison, Condition, DicePool, Expression, ExpressionBuilder,
    ExpressionLimit, ExpressionLimits, ExpressionProblem, FaceBound, FdnError, Function,
    NonTerminatingModifier, PoolFaces, PoolModifier, RerollMode, ScalarNode, SourceSpan,
    UnaryOperator, ValidationReport,
};

fn assert_core_limit(error: FdnError, resource: ResourceLimit) {
    match error {
        fourfaam_dice_engine::fdn::FdnError::Core(Error::LimitExceeded {
            resource: actual,
            ..
        }) => assert_eq!(actual, resource),
        other => panic!("expected {resource:?} limit error, got {other:?}"),
    }
}

fn pool_expr(
    limits: ExpressionLimits,
    count: u64,
    faces: PoolFaces,
    modifiers: Vec<PoolModifier>,
) -> Result<fourfaam_dice_engine::fdn::Expression, fourfaam_dice_engine::fdn::FdnError> {
    let mut builder = ExpressionBuilder::with_limits(limits);
    let root = builder.pool(count, faces, modifiers)?;
    builder.build(root)
}

#[test]
fn programmatic_scalar_tree_is_versioned_flat_postorder_and_numeric() {
    let mut builder = ExpressionBuilder::new();
    let pool = builder
        .pool(
            8,
            PoolFaces::Standard { sides: 10 },
            vec![
                PoolModifier::Reroll {
                    mode: RerollMode::Once,
                    condition: Condition::equal(1),
                },
                PoolModifier::KeepHighest(5),
                PoolModifier::CountSuccess(Condition::new(Comparison::GreaterOrEqual, 7)),
            ],
        )
        .unwrap();
    let offset = builder.integer(2).unwrap();
    let root = builder.binary(BinaryOperator::Add, pool, offset).unwrap();
    let expression = builder.build(root).unwrap();

    assert_eq!(expression.version(), 1);
    assert_eq!(expression.root().as_u32(), 2);
    assert_eq!(expression.scalar_node_count(), 3);
    assert_eq!(expression.nodes().len(), 3);
    assert_eq!(
        expression.node(pool).unwrap().value_kind(),
        fourfaam_dice_engine::fdn::ValueKind::Number
    );
    assert!(matches!(
        expression.node(root),
        Some(ScalarNode::Binary { .. })
    ));
    assert_eq!(expression.validation_report().minimum_logical_draws(), 8);
    assert_eq!(
        expression.validation_report().maximum_logical_draws(),
        Some(16)
    );
    assert_eq!(
        expression
            .validate(ExpressionLimits::default())
            .unwrap()
            .structural_nodes(),
        6
    );
}

#[test]
fn full_u64_sides_and_ordered_repeated_custom_faces_are_preserved() {
    let expression = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: u64::MAX },
        vec![],
    )
    .unwrap();
    assert!(matches!(
        expression.node(expression.root()),
        Some(ScalarNode::DicePool(DicePool {
            faces: PoolFaces::Standard { sides: u64::MAX },
            ..
        }))
    ));

    let values = vec![3, -1, 3, 0];
    let expression = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Custom(values.clone()),
        vec![],
    )
    .unwrap();
    match expression.node(expression.root()).unwrap() {
        ScalarNode::DicePool(pool) => {
            assert_eq!(pool.faces.custom_values(), Some(values.as_slice()))
        }
        _ => panic!("expected pool node"),
    }
    assert_eq!(expression.validation_report().structural_nodes(), 5);
    assert_eq!(expression.validation_report().minimum_raw_rng_calls(), 1);
}

#[test]
fn builder_aggregates_guaranteed_logical_and_raw_bounds_independently() {
    let deterministic_modifiers = || {
        vec![
            PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(2),
            },
            PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(2),
            },
        ]
    };
    let always_matches = || {
        vec![
            PoolModifier::Explode {
                condition: Some(Condition::new(Comparison::GreaterOrEqual, 1)),
                max_extra_rolls: Some(2),
            },
            PoolModifier::Explode {
                condition: Some(Condition::new(Comparison::GreaterOrEqual, 1)),
                max_extra_rolls: Some(2),
            },
        ]
    };
    let mut limits = ExpressionLimits::default();
    limits.dice.max_logical_draws = Some(27);
    limits.dice.max_raw_rng_calls = Some(18);
    let mut builder = ExpressionBuilder::with_limits(limits);
    let d1 = builder
        .pool(
            1,
            PoolFaces::Standard { sides: 1 },
            deterministic_modifiers(),
        )
        .unwrap();
    let d2 = builder
        .pool(2, PoolFaces::Standard { sides: 2 }, always_matches())
        .unwrap();
    let root = builder.binary(BinaryOperator::Add, d1, d2).unwrap();
    let expression = builder.build(root).unwrap();
    assert_eq!(expression.validation_report().minimum_logical_draws(), 27);
    assert_eq!(expression.validation_report().minimum_raw_rng_calls(), 18);

    // Repeated custom values remain separate physical face slots: even though
    // their numeric values coincide, d[4,4] requires a provider call.
    let mut limits = ExpressionLimits::default();
    limits.dice.max_raw_rng_calls = Some(0);
    assert!(matches!(
        pool_expr(limits, 1, PoolFaces::Custom(vec![4, 4]), vec![]),
        Err(fourfaam_dice_engine::fdn::FdnError::Core(
            Error::LimitExceeded {
                resource: ResourceLimit::RawRngCalls,
                limit: 0,
                attempted: 1,
            }
        ))
    ));
}

#[test]
fn positive_count_sides_and_nonempty_custom_faces_are_required() {
    let mut builder = ExpressionBuilder::new();
    assert!(matches!(
        builder.pool(0, PoolFaces::Standard { sides: 6 }, vec![]),
        Err(fourfaam_dice_engine::fdn::FdnError::Core(
            Error::InvalidInput {
                field: "dice count",
                ..
            }
        ))
    ));
    assert!(matches!(
        builder.pool(1, PoolFaces::Standard { sides: 0 }, vec![]),
        Err(fourfaam_dice_engine::fdn::FdnError::Core(
            Error::InvalidInput { field: "sides", .. }
        ))
    ));
    assert!(matches!(
        builder.pool(1, PoolFaces::Custom(vec![]), vec![]),
        Err(fourfaam_dice_engine::fdn::FdnError::InvalidExpression {
            problem: ExpressionProblem::EmptyCustomFaces,
            ..
        })
    ));
}

#[test]
fn function_arity_is_checked_and_all_functions_are_typed_numeric_nodes() {
    let mut builder = ExpressionBuilder::new();
    let one = builder.integer(1).unwrap();
    assert!(matches!(
        builder.function(Function::Clamp, vec![one]),
        Err(fourfaam_dice_engine::fdn::FdnError::FunctionArity {
            function: Function::Clamp,
            expected: 3,
            actual: 1,
        })
    ));

    let mut builder = ExpressionBuilder::new();
    let low = builder.integer(-3).unwrap();
    let high = builder.integer(3).unwrap();
    let root = builder.function(Function::Max, vec![low, high]).unwrap();
    let expression = builder.build(root).unwrap();
    assert!(matches!(
        expression.node(root),
        Some(ScalarNode::FunctionCall {
            function: Function::Max,
            arguments
        }) if arguments.len() == 2
    ));
    assert_eq!(
        expression.node(root).unwrap().value_kind(),
        fourfaam_dice_engine::fdn::ValueKind::Number
    );
}

#[test]
fn terminal_reducers_and_known_selection_bounds_are_validated() {
    let terminal_error = pool_expr(
        ExpressionLimits::default(),
        4,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::CountSuccess(Condition::equal(6)),
            PoolModifier::KeepHighest(1),
        ],
    )
    .unwrap_err();
    assert!(matches!(
        terminal_error,
        fourfaam_dice_engine::fdn::FdnError::InvalidExpression {
            problem: ExpressionProblem::NonTerminalReducer { modifier_index: 0 },
            ..
        }
    ));

    let selection_error = pool_expr(
        ExpressionLimits::default(),
        4,
        PoolFaces::Standard { sides: 6 },
        vec![PoolModifier::KeepHighest(5)],
    )
    .unwrap_err();
    assert!(matches!(
        selection_error,
        fourfaam_dice_engine::fdn::FdnError::InvalidExpression {
            problem: ExpressionProblem::SelectionExceedsKnownPool {
                requested: 5,
                maximum_active: 4,
                ..
            },
            ..
        }
    ));

    let maximum = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(4),
            },
            PoolModifier::KeepHighest(5),
        ],
    )
    .unwrap();
    assert_eq!(maximum.validation_report().maximum_logical_draws(), Some(5));
}

#[test]
fn guaranteed_bounded_explosions_accumulate_minimum_active_dice_and_draws() {
    let modifiers = || {
        vec![
            PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(2),
            },
            PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(2),
            },
        ]
    };

    let mut limits = ExpressionLimits::default();
    limits.dice.max_logical_draws = Some(9);
    let expression = pool_expr(limits, 1, PoolFaces::Standard { sides: 1 }, modifiers()).unwrap();
    assert_eq!(expression.validation_report().minimum_logical_draws(), 9);
    assert_eq!(
        expression.validation_report().maximum_logical_draws(),
        Some(9)
    );

    let mut limits = ExpressionLimits::default();
    limits.dice.max_logical_draws = Some(8);
    assert!(matches!(
        pool_expr(limits, 1, PoolFaces::Standard { sides: 1 }, modifiers(),),
        Err(fourfaam_dice_engine::fdn::FdnError::Core(
            Error::LimitExceeded {
                resource: ResourceLimit::LogicalDraws,
                limit: 8,
                attempted: 9,
            }
        ))
    ));

    let mut limits = ExpressionLimits::default();
    limits.dice.max_logical_draws = Some(9);
    limits.dice.max_raw_rng_calls = Some(0);
    let deterministic =
        pool_expr(limits, 1, PoolFaces::Standard { sides: 1 }, modifiers()).unwrap();
    assert_eq!(deterministic.validation_report().minimum_logical_draws(), 9);
    assert_eq!(deterministic.validation_report().minimum_raw_rng_calls(), 0);

    let always_matches = || {
        vec![
            PoolModifier::Explode {
                condition: Some(Condition::new(Comparison::GreaterOrEqual, 1)),
                max_extra_rolls: Some(2),
            },
            PoolModifier::Explode {
                condition: Some(Condition::new(Comparison::GreaterOrEqual, 1)),
                max_extra_rolls: Some(2),
            },
        ]
    };
    let mut limits = ExpressionLimits::default();
    limits.dice.max_logical_draws = Some(9);
    limits.dice.max_raw_rng_calls = Some(8);
    assert!(matches!(
        pool_expr(
            limits,
            1,
            PoolFaces::Standard { sides: 2 },
            always_matches(),
        ),
        Err(fourfaam_dice_engine::fdn::FdnError::Core(
            Error::LimitExceeded {
                resource: ResourceLimit::RawRngCalls,
                limit: 8,
                attempted: 9,
            }
        ))
    ));

    let conditional = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 6 },
        vec![PoolModifier::Explode {
            condition: Some(Condition::equal(1)),
            max_extra_rolls: Some(2),
        }],
    )
    .unwrap();
    assert_eq!(conditional.validation_report().minimum_logical_draws(), 1);
    assert_eq!(
        conditional.validation_report().maximum_logical_draws(),
        Some(3)
    );

    let disabled = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 1 },
        vec![PoolModifier::Explode {
            condition: None,
            max_extra_rolls: Some(0),
        }],
    )
    .unwrap();
    assert_eq!(disabled.validation_report().minimum_logical_draws(), 1);
    assert_eq!(
        disabled.validation_report().maximum_logical_draws(),
        Some(1)
    );

    assert!(matches!(
        pool_expr(
            ExpressionLimits::unlimited(),
            u64::MAX,
            PoolFaces::Standard { sides: 1 },
            vec![PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(1),
            }],
        ),
        Err(fourfaam_dice_engine::fdn::FdnError::Core(
            Error::ArithmeticOverflow { .. }
        ))
    ));
}

#[test]
fn recursive_nontermination_proof_is_local_and_respects_unreachable_modifiers() {
    let reroll = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 1 },
        vec![PoolModifier::Reroll {
            mode: RerollMode::Recursive,
            condition: Condition::equal(1),
        }],
    )
    .unwrap_err();
    assert!(matches!(
        reroll,
        fourfaam_dice_engine::fdn::FdnError::InvalidExpression {
            problem: ExpressionProblem::ProvenNonTermination {
                modifier: NonTerminatingModifier::RecursiveReroll,
                ..
            },
            ..
        }
    ));

    let explosion = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Custom(vec![4, 4, 4]),
        vec![PoolModifier::Explode {
            condition: None,
            max_extra_rolls: None,
        }],
    )
    .unwrap_err();
    assert!(matches!(
        explosion,
        fourfaam_dice_engine::fdn::FdnError::InvalidExpression {
            problem: ExpressionProblem::ProvenNonTermination {
                modifier: NonTerminatingModifier::UnboundedExplosion,
                ..
            },
            ..
        }
    ));

    let unreachable = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 1 },
        vec![
            PoolModifier::KeepHighest(0),
            PoolModifier::Reroll {
                mode: RerollMode::Recursive,
                condition: Condition::equal(1),
            },
        ],
    )
    .unwrap();
    assert_eq!(unreachable.validation_report().minimum_logical_draws(), 1);
}

#[test]
fn face_bound_extrema_distinguish_active_triggers_from_raw_replacements() {
    let always_active_but_raw_can_stop = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(6)),
            PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(2),
            },
        ],
    )
    .unwrap();
    assert_eq!(
        always_active_but_raw_can_stop
            .validation_report()
            .minimum_logical_draws(),
        2,
        "the active value guarantees one extra sample even though raw d6 can stop"
    );
    assert_eq!(
        always_active_but_raw_can_stop
            .validation_report()
            .maximum_logical_draws(),
        Some(3)
    );
    assert_eq!(
        always_active_but_raw_can_stop
            .validation_report()
            .minimum_raw_rng_calls(),
        2
    );

    let guaranteed_once_reroll = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(6)),
            PoolModifier::Reroll {
                mode: RerollMode::Once,
                condition: Condition::new(Comparison::GreaterOrEqual, 1),
            },
        ],
    )
    .unwrap();
    assert_eq!(
        guaranteed_once_reroll
            .validation_report()
            .minimum_logical_draws(),
        2
    );
    assert_eq!(
        guaranteed_once_reroll
            .validation_report()
            .maximum_logical_draws(),
        Some(2)
    );

    let raw_never_retriggers = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(7)),
            PoolModifier::Explode {
                condition: Some(Condition::new(Comparison::GreaterOrEqual, 7)),
                max_extra_rolls: Some(2),
            },
        ],
    )
    .unwrap();
    assert_eq!(
        raw_never_retriggers
            .validation_report()
            .minimum_logical_draws(),
        2
    );
    assert_eq!(
        raw_never_retriggers
            .validation_report()
            .maximum_logical_draws(),
        Some(2)
    );

    let raw_always_retriggers = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(6)),
            PoolModifier::Explode {
                condition: Some(Condition::new(Comparison::GreaterOrEqual, 1)),
                max_extra_rolls: Some(2),
            },
        ],
    )
    .unwrap();
    assert_eq!(
        raw_always_retriggers
            .validation_report()
            .minimum_logical_draws(),
        3
    );
    assert_eq!(
        raw_always_retriggers
            .validation_report()
            .maximum_logical_draws(),
        Some(3)
    );

    let active_never_triggers = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::FaceBound(FaceBound::Maximum(5)),
            PoolModifier::Explode {
                condition: None,
                max_extra_rolls: Some(2),
            },
        ],
    )
    .unwrap();
    assert_eq!(
        active_never_triggers
            .validation_report()
            .minimum_logical_draws(),
        1
    );
    assert_eq!(
        active_never_triggers
            .validation_report()
            .maximum_logical_draws(),
        Some(1)
    );
}

#[test]
fn transformed_recursive_proofs_require_entry_and_raw_all_match() {
    let certain_entry = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(6)),
            PoolModifier::Reroll {
                mode: RerollMode::Recursive,
                condition: Condition::new(Comparison::GreaterOrEqual, 1),
            },
        ],
    )
    .unwrap_err();
    assert!(matches!(
        certain_entry,
        fourfaam_dice_engine::fdn::FdnError::InvalidExpression {
            problem: ExpressionProblem::ProvenNonTermination {
                modifier: NonTerminatingModifier::RecursiveReroll,
                ..
            },
            ..
        }
    ));

    // The trigger is reached after mi, but the original d6 domain contains
    // nonmatching faces, so recursive reroll can terminate.
    let transformed_match_can_stop = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(6)),
            PoolModifier::Reroll {
                mode: RerollMode::Recursive,
                condition: Condition::equal(6),
            },
        ],
    )
    .unwrap();
    assert_eq!(
        transformed_match_can_stop
            .validation_report()
            .minimum_logical_draws(),
        2
    );
    assert_eq!(
        transformed_match_can_stop
            .validation_report()
            .maximum_logical_draws(),
        None
    );

    // Raw faces all satisfy >=6, but ma5 makes every current value a
    // nonmatch. A raw-domain-only proof would reject this incorrectly.
    let transformed_nonmatch = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Custom(vec![6, 7]),
        vec![
            PoolModifier::FaceBound(FaceBound::Maximum(5)),
            PoolModifier::Reroll {
                mode: RerollMode::Recursive,
                condition: Condition::new(Comparison::GreaterOrEqual, 6),
            },
        ],
    )
    .unwrap();
    assert_eq!(
        transformed_nonmatch
            .validation_report()
            .maximum_logical_draws(),
        Some(1)
    );
}

#[test]
fn composed_selection_reroll_and_second_explosion_bounds_are_conservative() {
    let expression = pool_expr(
        ExpressionLimits::default(),
        4,
        PoolFaces::Standard { sides: 6 },
        vec![
            PoolModifier::FaceBound(FaceBound::Minimum(6)),
            PoolModifier::KeepHighest(2),
            PoolModifier::Reroll {
                mode: RerollMode::Once,
                condition: Condition::new(Comparison::GreaterOrEqual, 1),
            },
            PoolModifier::FaceBound(FaceBound::Minimum(6)),
            PoolModifier::Explode {
                condition: Some(Condition::new(Comparison::GreaterOrEqual, 6)),
                max_extra_rolls: Some(2),
            },
            PoolModifier::Explode {
                condition: Some(Condition::new(Comparison::GreaterOrEqual, 6)),
                max_extra_rolls: Some(1),
            },
        ],
    )
    .unwrap();
    assert_eq!(expression.validation_report().minimum_logical_draws(), 8);
    assert_eq!(
        expression.validation_report().maximum_logical_draws(),
        Some(16)
    );
    assert_eq!(expression.validation_report().minimum_raw_rng_calls(), 8);
}

#[test]
fn partial_recursive_triggers_are_validated_but_left_to_runtime_budget() {
    let expression = pool_expr(
        ExpressionLimits::default(),
        1,
        PoolFaces::Standard { sides: 6 },
        vec![PoolModifier::Reroll {
            mode: RerollMode::Recursive,
            condition: Condition::equal(1),
        }],
    )
    .unwrap();
    assert_eq!(expression.validation_report().minimum_logical_draws(), 1);
    assert_eq!(expression.validation_report().maximum_logical_draws(), None);
}

#[test]
fn expression_and_phase_one_caps_are_checked_during_construction() {
    let mut limits = ExpressionLimits::unlimited();
    limits.max_nodes = Some(2);
    let mut builder = ExpressionBuilder::with_limits(limits);
    assert!(matches!(
        builder.pool(1, PoolFaces::Custom(vec![1, 1]), vec![]),
        Err(
            fourfaam_dice_engine::fdn::FdnError::ExpressionLimitExceeded {
                resource: ExpressionLimit::Nodes,
                limit: 2,
                attempted: 3,
            }
        )
    ));

    let mut limits = ExpressionLimits::unlimited();
    limits.max_depth = Some(2);
    let mut builder = ExpressionBuilder::with_limits(limits);
    let node = builder.integer(1).unwrap();
    let node = builder.unary(UnaryOperator::Minus, node).unwrap();
    assert!(matches!(
        builder.unary(UnaryOperator::Minus, node),
        Err(
            fourfaam_dice_engine::fdn::FdnError::ExpressionLimitExceeded {
                resource: ExpressionLimit::Depth,
                limit: 2,
                attempted: 3,
            }
        )
    ));

    let mut limits = ExpressionLimits::unlimited();
    limits.dice = Limits {
        max_work_units: Some(10),
        max_logical_draws: Some(1),
        max_raw_rng_calls: Some(1),
        max_die_sides: Some(6),
        max_face_list_len: Some(2),
    };
    let mut builder = ExpressionBuilder::with_limits(limits);
    assert_core_limit(
        builder
            .pool(2, PoolFaces::Standard { sides: 6 }, vec![])
            .unwrap_err(),
        ResourceLimit::LogicalDraws,
    );
    assert!(
        builder
            .pool(1, PoolFaces::Standard { sides: 7 }, vec![])
            .is_err()
    );
    assert!(
        builder
            .pool(1, PoolFaces::Custom(vec![1, 2, 3]), vec![])
            .is_err()
    );

    let mut limits = ExpressionLimits::unlimited();
    limits.dice.max_work_units = Some(2);
    let mut builder = ExpressionBuilder::with_limits(limits);
    assert_core_limit(
        builder
            .pool(2, PoolFaces::Standard { sides: 6 }, vec![])
            .unwrap_err(),
        ResourceLimit::WorkUnits,
    );
}

#[test]
fn source_limit_counts_utf8_bytes_and_unknown_versions_are_rejected() {
    let nesting_limits = ExpressionLimits {
        max_depth: Some(3),
        ..ExpressionLimits::default()
    };
    assert_eq!(nesting_limits.validate_nesting_depth(3), Ok(()));
    assert!(matches!(
        nesting_limits.validate_nesting_depth(4),
        Err(
            fourfaam_dice_engine::fdn::FdnError::ExpressionLimitExceeded {
                resource: ExpressionLimit::Depth,
                limit: 3,
                attempted: 4,
            }
        )
    ));

    let source_limits = ExpressionLimits {
        max_source_bytes: Some(3),
        ..ExpressionLimits::default()
    };
    assert_eq!(SourceSpan::new(4, 7).unwrap().start_byte(), 4);
    assert!(SourceSpan::new(8, 7).is_none());
    assert!(Expression::validate_source_bytes("éa".len(), source_limits).is_ok());
    assert!(matches!(
        Expression::validate_source_bytes("éé".len(), source_limits),
        Err(
            fourfaam_dice_engine::fdn::FdnError::ExpressionLimitExceeded {
                resource: ExpressionLimit::SourceBytes,
                limit: 3,
                attempted: 4,
            }
        )
    ));
    assert!(matches!(
        ExpressionBuilder::new_versioned(2, ExpressionLimits::default()),
        Err(fourfaam_dice_engine::fdn::FdnError::Core(
            Error::UnsupportedVersion {
                contract: "FDN notation",
                version: 2,
            }
        ))
    ));
}

#[test]
fn disabling_policy_caps_keeps_deep_construction_validation_and_drop_flat() {
    let mut builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
    let mut node = builder.integer(0).unwrap();
    for _ in 0..2_048 {
        node = builder.unary(UnaryOperator::Plus, node).unwrap();
    }
    let expression = builder.build(node).unwrap();
    assert_eq!(expression.validation_report().scalar_depth(), 2_049);
    drop(expression);
}

#[test]
fn binary_nodes_require_distinct_occurrence_nodes() {
    let mut builder = ExpressionBuilder::new();
    let one = builder.integer(1).unwrap();
    assert!(matches!(
        builder.binary(BinaryOperator::Add, one, one),
        Err(fourfaam_dice_engine::fdn::FdnError::InvalidExpression {
            problem: ExpressionProblem::NodeUsedMoreThanOnce,
            ..
        })
    ));

    let mut builder = ExpressionBuilder::new();
    let one_a = builder.integer(1).unwrap();
    let one_b = builder.integer(1).unwrap();
    let root = builder.binary(BinaryOperator::Add, one_a, one_b).unwrap();
    assert_eq!(builder.build(root).unwrap().scalar_node_count(), 3);
}

#[test]
fn binary_node_preserves_left_right_identity_when_right_is_inserted_first() {
    let mut builder = ExpressionBuilder::new();
    let right = builder.integer(2).unwrap();
    let left = builder.integer(1).unwrap();
    let root = builder
        .binary(BinaryOperator::Subtract, left, right)
        .unwrap();
    let expression = builder.build(root).unwrap();

    assert!(matches!(
        expression.node(root),
        Some(ScalarNode::Binary {
            operator: BinaryOperator::Subtract,
            left: actual_left,
            right: actual_right,
        }) if *actual_left == left && *actual_right == right
    ));
    assert!(matches!(
        expression.node(left),
        Some(ScalarNode::Integer(1))
    ));
    assert!(matches!(
        expression.node(right),
        Some(ScalarNode::Integer(2))
    ));
}

#[test]
fn all_vocabulary_nodes_are_publicly_introspectable() {
    let mut builder = ExpressionBuilder::new();
    let a = builder.integer(i128::MIN).unwrap();
    let b = builder.integer(i128::MAX).unwrap();
    let minimum = builder.function(Function::Min, vec![a, b]).unwrap();
    let root = builder.unary(UnaryOperator::Plus, minimum).unwrap();
    let expression = builder.build(root).unwrap();
    assert!(matches!(
        expression.nodes()[0],
        ScalarNode::Integer(i128::MIN)
    ));
    assert!(matches!(
        expression.nodes()[1],
        ScalarNode::Integer(i128::MAX)
    ));

    let _face_bound = FaceBound::Minimum(-4);
    let _report: ValidationReport = expression.validation_report();
}
