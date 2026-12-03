#![cfg(feature = "probability")]

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use fourfaam_dice_engine::probability::{
    BigInt, ExactProbability, FinitePmf, ProbabilityControl, ProbabilityError, ProbabilityLimits,
    ProbabilityProgress, ProbabilityResource, numeric_faces, standard_dice,
    weighted_face_positions, weighted_numeric_dice,
};
use fourfaam_dice_engine::{Limits, NumericFaces, WeightedFace, WeightedFaces};

fn q(numerator: impl Into<BigInt>, denominator: impl Into<BigInt>) -> ExactProbability {
    ExactProbability::new(numerator.into(), denominator.into())
}

fn rows<T: Ord + Copy>(pmf: &FinitePmf<T>) -> Vec<(T, ExactProbability)> {
    pmf.rows()
        .map(|(outcome, mass)| (*outcome, mass.clone()))
        .collect()
}

fn brute_force(entries: &[(i128, u64)], count: u64) -> BTreeMap<i128, u128> {
    fn visit(
        entries: &[(i128, u64)],
        remaining: u64,
        sum: i128,
        weight: u128,
        totals: &mut BTreeMap<i128, u128>,
    ) {
        if remaining == 0 {
            *totals.entry(sum).or_default() += weight;
            return;
        }
        for &(value, face_weight) in entries {
            visit(
                entries,
                remaining - 1,
                sum + value,
                weight * u128::from(face_weight),
                totals,
            );
        }
    }

    let mut totals = BTreeMap::new();
    visit(entries, count, 0, 1, &mut totals);
    totals
}

fn assert_matches_brute(pmf: &FinitePmf<i128>, expected: &BTreeMap<i128, u128>, denominator: u128) {
    let actual = rows(pmf);
    let expected_rows: Vec<_> = expected
        .iter()
        .map(|(&outcome, &mass)| (outcome, q(mass, denominator)))
        .collect();
    assert_eq!(actual, expected_rows);
    assert_eq!(pmf.failure_mass(), &q(0_u8, 1_u8));
}

#[test]
fn one_bit_weights_cover_deterministic_standard_and_custom_supports() {
    let mut limits = ProbabilityLimits::unlimited();
    limits.max_numerator_denominator_bits = Some(1);

    let standard = standard_dice(1, 1, limits, ProbabilityControl::new()).unwrap();
    assert_eq!(rows(&standard), vec![(1, q(1, 1))]);

    let faces = WeightedFaces::new(
        vec![WeightedFace::new(7_i64, 1).unwrap()],
        Limits::unlimited(),
    )
    .unwrap();
    let custom = weighted_numeric_dice(1, &faces, limits, ProbabilityControl::new()).unwrap();
    assert_eq!(rows(&custom), vec![(7, q(1, 1))]);

    let two_bit_faces = WeightedFaces::new(
        vec![WeightedFace::new(7_i64, 2).unwrap()],
        Limits::unlimited(),
    )
    .unwrap();
    assert!(matches!(
        weighted_numeric_dice(1, &two_bit_faces, limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntegerBits,
            limit: 1,
            attempted: 2,
        })
    ));
}

#[test]
fn standard_two_d6_matches_the_complete_hand_reference_vector() {
    let pmf = standard_dice(
        2,
        6,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let expected = [
        (2, 1),
        (3, 2),
        (4, 3),
        (5, 4),
        (6, 5),
        (7, 6),
        (8, 5),
        (9, 4),
        (10, 3),
        (11, 2),
        (12, 1),
    ];
    assert_eq!(
        pmf.rows()
            .map(|(outcome, mass)| (*outcome, mass.clone()))
            .collect::<Vec<_>>(),
        expected
            .into_iter()
            .map(|(outcome, numerator)| (outcome, q(numerator, 36)))
            .collect::<Vec<_>>()
    );
    assert_eq!(pmf.failure_mass(), &q(0_u8, 1_u8));
}

#[test]
fn ten_d10_matches_independent_stars_and_bars_coefficients() {
    fn choose(n: u32, k: u32) -> u128 {
        let k = k.min(n - k);
        (1..=k).fold(1_u128, |value, step| {
            value * u128::from(n - k + step) / u128::from(step)
        })
    }

    let pmf = standard_dice(
        10,
        10,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let denominator = 10_u128.pow(10);
    let expected: Vec<_> = (10_u32..=100)
        .map(|sum| {
            let shifted = sum - 10;
            let mut coefficient = 0_i128;
            for j in 0..=shifted / 10 {
                let term = choose(10, j) * choose(sum - 1 - 10 * j, 9);
                if j % 2 == 0 {
                    coefficient += i128::try_from(term).unwrap();
                } else {
                    coefficient -= i128::try_from(term).unwrap();
                }
            }
            (u128::from(sum), q(coefficient, denominator))
        })
        .collect();
    let actual: Vec<_> = pmf
        .rows()
        .map(|(outcome, mass)| (*outcome, mass.clone()))
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(pmf.mass_of(&55), Some(&q(432_457_640_u128, denominator)));
    assert_eq!(pmf.failure_mass(), &q(0_u8, 1_u8));
}

#[test]
fn d1000_is_uniform_and_has_the_reference_range_and_mean() {
    let pmf = standard_dice(
        1,
        1_000,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    assert_eq!(pmf.rows().len(), 1_000);
    assert_eq!(pmf.mass_of(&1), Some(&q(1_u8, 1_000_u16)));
    assert_eq!(pmf.mass_of(&1_000), Some(&q(1_u8, 1_000_u16)));
    assert_eq!(pmf.rows().next().unwrap().0, &1);
    assert_eq!(pmf.rows().next_back().unwrap().0, &1_000);
    let mean: ExactProbability = pmf
        .rows()
        .map(|(outcome, mass)| ExactProbability::from_integer((*outcome).into()) * mass)
        .sum();
    assert_eq!(mean, q(1_001_u16, 2_u8));
}

#[test]
fn tiny_standard_and_signed_custom_dice_match_exhaustive_history_oracle() {
    let standard = standard_dice(
        3,
        4,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let standard_entries = [(1_i128, 1), (2, 1), (3, 1), (4, 1)];
    let expected_standard = brute_force(&standard_entries, 3);
    let actual_standard: Vec<_> = standard
        .rows()
        .map(|(outcome, mass)| (i128::try_from(*outcome).unwrap(), mass.clone()))
        .collect();
    let expected_standard_rows: Vec<_> = expected_standard
        .iter()
        .map(|(&outcome, &mass)| (outcome, q(mass, 4_u128.pow(3))))
        .collect();
    assert_eq!(actual_standard, expected_standard_rows);
    assert_eq!(standard.failure_mass(), &q(0_u8, 1_u8));

    let faces = NumericFaces::new(vec![-2, -2, 1, 3], Limits::unlimited()).unwrap();
    let custom = numeric_faces(
        3,
        &faces,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let custom_entries = [(-2_i128, 1), (-2, 1), (1, 1), (3, 1)];
    assert_matches_brute(&custom, &brute_force(&custom_entries, 3), 4_u128.pow(3));
}

#[test]
fn weighted_duplicate_numeric_values_add_mass_and_match_exhaustive_oracle() {
    let faces = WeightedFaces::new(
        vec![
            WeightedFace::new(-3_i64, 2).unwrap(),
            WeightedFace::new(-3_i64, 1).unwrap(),
            WeightedFace::new(4_i64, 2).unwrap(),
        ],
        Limits::unlimited(),
    )
    .unwrap();
    let pmf = weighted_numeric_dice(
        3,
        &faces,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let entries = [(-3_i128, 2), (-3, 1), (4, 2)];
    assert_matches_brute(&pmf, &brute_force(&entries, 3), 5_u128.pow(3));
}

#[test]
fn symbolic_weighted_slots_keep_physical_identity_without_cloning_payloads() {
    struct NotClone(&'static str);

    let faces = WeightedFaces::new(
        vec![
            WeightedFace::new(NotClone("same"), 2).unwrap(),
            WeightedFace::new(NotClone("same"), 3).unwrap(),
            WeightedFace::new(NotClone("other"), 1).unwrap(),
        ],
        Limits::unlimited(),
    )
    .unwrap();
    let pmf = weighted_face_positions(
        &faces,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    assert_eq!(rows(&pmf), vec![(0, q(1, 3)), (1, q(1, 2)), (2, q(1, 6))]);
    assert_eq!(faces.face(0).unwrap().0, "same");
    assert_eq!(faces.face(1).unwrap().0, "same");
    assert_eq!(pmf.failure_mass(), &q(0_u8, 1_u8));
}

#[test]
fn exact_integer_masses_exceed_u128_without_losing_the_small_tail() {
    let pmf = standard_dice(
        130,
        2,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let minimum_mass = pmf.mass_of(&130).unwrap();
    assert_eq!(minimum_mass, &q(1_u8, BigInt::from(1_u8) << 130_usize));
    assert!(minimum_mass.denom().bits() > 128);
    assert_eq!(pmf.rows().len(), 131);
    assert_eq!(pmf.failure_mass(), &q(0_u8, 1_u8));
}

#[test]
fn deterministic_support_handles_u64_max_count_in_constant_support_space() {
    let standard = standard_dice(
        u64::MAX,
        1,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    assert_eq!(rows(&standard), vec![(u128::from(u64::MAX), q(1_u8, 1_u8))]);

    let faces = NumericFaces::new(vec![i64::MIN, i64::MIN], Limits::unlimited()).unwrap();
    let custom = numeric_faces(
        u64::MAX,
        &faces,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let expected = i128::from(i64::MIN) * i128::from(u64::MAX);
    assert_eq!(rows(&custom), vec![(expected, q(1_u8, 1_u8))]);
}

#[test]
fn invalid_inputs_and_independent_policy_caps_are_structured() {
    assert_eq!(
        standard_dice(
            0,
            6,
            ProbabilityLimits::default(),
            ProbabilityControl::new()
        ),
        Err(ProbabilityError::InvalidInput {
            field: "count",
            reason: fourfaam_dice_engine::ProbabilityInvalidInput::MustBePositive,
        })
    );
    assert_eq!(
        standard_dice(
            1,
            0,
            ProbabilityLimits::default(),
            ProbabilityControl::new()
        ),
        Err(ProbabilityError::InvalidInput {
            field: "sides",
            reason: fourfaam_dice_engine::ProbabilityInvalidInput::MustBePositive,
        })
    );

    let mut limits = ProbabilityLimits::unlimited();
    limits.max_distribution_entries = Some(2);
    assert!(matches!(
        standard_dice(2, 2, limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::DistributionEntries,
            limit: 2,
            attempted: 3,
        })
    ));

    let mut limits = ProbabilityLimits::unlimited();
    limits.max_intermediate_states = Some(3);
    assert!(matches!(
        standard_dice(2, 2, limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntermediateStates,
            limit: 3,
            attempted: 4,
        })
    ));

    let mut limits = ProbabilityLimits::unlimited();
    limits.max_elementary_operations = Some(1);
    assert!(matches!(
        standard_dice(1, 2, limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::ElementaryOperations,
            limit: 1,
            attempted: 2,
        })
    ));

    let mut limits = ProbabilityLimits::unlimited();
    limits.max_numerator_denominator_bits = Some(1);
    assert!(matches!(
        standard_dice(1, 2, limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::IntegerBits,
            limit: 1,
            ..
        })
    ));

    let mut limits = ProbabilityLimits::unlimited();
    limits.max_estimated_memory_bytes = Some(1);
    assert!(matches!(
        standard_dice(1, 2, limits, ProbabilityControl::new()),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::EstimatedMemoryBytes,
            limit: 1,
            ..
        })
    ));

    assert!(matches!(
        standard_dice(
            1,
            u64::MAX,
            ProbabilityLimits::default(),
            ProbabilityControl::new()
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::DistributionEntries,
            attempted: u64::MAX,
            ..
        })
    ));
}

#[test]
fn huge_nondeterministic_counts_fail_before_entering_a_long_solve() {
    assert!(matches!(
        standard_dice(
            100_000_000,
            2,
            ProbabilityLimits::default(),
            ProbabilityControl::new()
        ),
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::ElementaryOperations,
            ..
        })
    ));
    assert!(matches!(
        standard_dice(
            u64::MAX,
            2,
            ProbabilityLimits::default(),
            ProbabilityControl::new()
        ),
        Err(ProbabilityError::ArithmeticOverflow { .. })
    ));
}

#[test]
fn cancellation_is_observed_during_convolution_and_final_pmf_publication() {
    let mut cancel_solver = |progress: ProbabilityProgress| {
        if progress.usage.peak_intermediate_states >= 36 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    assert_eq!(
        standard_dice(
            2,
            6,
            ProbabilityLimits::default(),
            ProbabilityControl::new().with_progress(&mut cancel_solver),
        ),
        Err(ProbabilityError::Cancelled)
    );

    let mut observed = Vec::new();
    let mut record = |progress: ProbabilityProgress| {
        observed.push(progress);
        ControlFlow::Continue(())
    };
    standard_dice(
        3,
        6,
        ProbabilityLimits::default(),
        ProbabilityControl::new().with_progress(&mut record),
    )
    .unwrap();
    let final_checkpoint = observed.last().unwrap().checkpoint;
    assert!(final_checkpoint > 4);

    let stop_at = final_checkpoint - 2;
    let mut cancel_finalization = |progress: ProbabilityProgress| {
        if progress.checkpoint == stop_at {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    assert_eq!(
        standard_dice(
            3,
            6,
            ProbabilityLimits::default(),
            ProbabilityControl::new().with_progress(&mut cancel_finalization),
        ),
        Err(ProbabilityError::Cancelled)
    );
}
