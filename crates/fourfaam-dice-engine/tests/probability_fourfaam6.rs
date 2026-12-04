#![cfg(all(feature = "probability", feature = "expressions"))]

#[path = "support/fourfaam6_reference.rs"]
mod fourfaam6_reference;

use fourfaam_dice_engine::fourfaam6::{
    CombinedShiftLimit, FourFaam6Options, NaturalCriticalEvent, OutcomePercentages, OutcomeTable,
    RollerTier, standard_profile,
};
use fourfaam_dice_engine::probability::{
    BigInt, ExactProbability, ProbabilityControl, ProbabilityLimits, fourfaam6_statistics,
};
use fourfaam6_reference::resolve as reference_resolve;

const ROLL_COUNT: u64 = 1_296;

const NATURAL_EVENTS: [NaturalCriticalEvent; 3] = [
    NaturalCriticalEvent::Failure,
    NaturalCriticalEvent::None,
    NaturalCriticalEvent::Success,
];

const TIERS: [RollerTier; 8] = [
    RollerTier::CriticalFailure,
    RollerTier::NegativeFailure,
    RollerTier::NeutralFailure,
    RollerTier::PositiveFailure,
    RollerTier::NegativeSuccess,
    RollerTier::NeutralSuccess,
    RollerTier::PositiveSuccess,
    RollerTier::CriticalSuccess,
];

// Retained calibration tables from fourfaam6_reference.rs' exact analysis fixture.
const CUSTOM_DIRECT_PERCENT: [i128; 8] = [-37, 0, 123, -5, 200, 17, -80, 46];
const CUSTOM_SAVE_PERCENT: [i128; 8] = [91, -120, 0, 44, -33, 180, 7, -4];

#[derive(Clone, Copy)]
struct ReferenceConfig<'a> {
    td: i32,
    modifiers: &'a [i32],
    advantage_sources: &'a [i32],
    independent_shifts: &'a [i32],
    natural_criticals_enabled: bool,
    combined_shift_limit: Option<(i32, i32)>,
}

impl ReferenceConfig<'static> {
    const fn baseline() -> Self {
        Self {
            td: 14,
            modifiers: &[],
            advantage_sources: &[],
            independent_shifts: &[],
            natural_criticals_enabled: true,
            combined_shift_limit: None,
        }
    }

    const fn double_advantage() -> Self {
        Self {
            advantage_sources: &[2],
            ..Self::baseline()
        }
    }
}

struct ReferenceStatistics {
    natural_event_by_final_tier: [[u64; 8]; 3],
    natural_event_counts: [u64; 3],
    initial_tier_counts: [u64; 8],
    final_tier_counts: [u64; 8],
    direct_percentage_numerator: BigInt,
    saving_throw_percentage_numerator: BigInt,
}

fn percentage_mean(numerator: &BigInt) -> ExactProbability {
    ExactProbability::new(numerator.clone(), BigInt::from(ROLL_COUNT))
}

fn mass(count: u64) -> ExactProbability {
    ExactProbability::new(BigInt::from(count), BigInt::from(ROLL_COUNT))
}

/// Construct every expectation solely by enumerating the reference resolver's
/// ordered `[Gold, White, Black, Red]` results, never through production resolve.
fn reference_statistics(
    config: ReferenceConfig<'_>,
    direct_percentages: &[i128; 8],
    saving_throw_percentages: &[i128; 8],
) -> ReferenceStatistics {
    let mut result = ReferenceStatistics {
        natural_event_by_final_tier: [[0; 8]; 3],
        natural_event_counts: [0; 3],
        initial_tier_counts: [0; 8],
        final_tier_counts: [0; 8],
        direct_percentage_numerator: BigInt::from(0),
        saving_throw_percentage_numerator: BigInt::from(0),
    };

    for gold in 1_u8..=6 {
        for white in 1_u8..=6 {
            for black in 1_u8..=6 {
                for red in 1_u8..=6 {
                    let roll = reference_resolve(
                        [gold, white, black, red],
                        config.td,
                        config.modifiers,
                        config.advantage_sources,
                        config.independent_shifts,
                        config.natural_criticals_enabled,
                        config.combined_shift_limit,
                    );
                    let event_index = match roll.natural_critical {
                        -1 => 0,
                        0 => 1,
                        1 => 2,
                        event => panic!("unexpected natural critical event {event}"),
                    };
                    let initial_index = usize::from(roll.initial_tier - 1);
                    let final_index = usize::from(roll.final_tier - 1);
                    result.natural_event_by_final_tier[event_index][final_index] += 1;
                    result.natural_event_counts[event_index] += 1;
                    result.initial_tier_counts[initial_index] += 1;
                    result.final_tier_counts[final_index] += 1;
                    result.direct_percentage_numerator +=
                        BigInt::from(direct_percentages[final_index]);
                    result.saving_throw_percentage_numerator +=
                        BigInt::from(saving_throw_percentages[final_index]);
                }
            }
        }
    }

    result
}

fn assert_production_matches_reference(
    config: ReferenceConfig<'_>,
    percentages: &OutcomePercentages,
) -> ReferenceStatistics {
    let profile = standard_profile().expect("standard profile builds");
    let modifiers: Vec<i64> = config.modifiers.iter().copied().map(i64::from).collect();
    let advantage_sources: Vec<i64> = config
        .advantage_sources
        .iter()
        .copied()
        .map(i64::from)
        .collect();
    let independent_shifts: Vec<i64> = config
        .independent_shifts
        .iter()
        .copied()
        .map(i64::from)
        .collect();
    let options = FourFaam6Options::new(i64::from(config.td))
        .with_modifiers(&modifiers)
        .with_advantage_sources(&advantage_sources)
        .with_independent_shifts(&independent_shifts)
        .with_natural_criticals_enabled(config.natural_criticals_enabled)
        .with_combined_shift_limit(config.combined_shift_limit.map(|(lower, upper)| {
            CombinedShiftLimit::asymmetric(i64::from(lower), i64::from(upper))
                .expect("reference shift limit is valid")
        }));

    let expected = reference_statistics(
        config,
        percentages.direct().as_array(),
        percentages.saving_throw().as_array(),
    );
    let limits = ProbabilityLimits::default();
    let actual = fourfaam6_statistics(
        &profile,
        options,
        percentages,
        limits,
        ProbabilityControl::new(),
    )
    .expect("exhaustive 4Faam6 statistics succeed within default limits");

    for (event_index, event) in NATURAL_EVENTS.into_iter().enumerate() {
        assert_eq!(
            actual.natural_mass(event),
            &mass(expected.natural_event_counts[event_index]),
            "natural event {event:?}"
        );
        for (tier_index, tier) in TIERS.into_iter().enumerate() {
            assert_eq!(
                actual.joint_mass(event, tier),
                &mass(expected.natural_event_by_final_tier[event_index][tier_index]),
                "natural event {event:?}, final tier {tier:?}"
            );
        }
    }
    for (tier_index, tier) in TIERS.into_iter().enumerate() {
        assert_eq!(
            actual.initial_tier_mass(tier),
            &mass(expected.initial_tier_counts[tier_index]),
            "initial tier {tier:?}"
        );
        assert_eq!(
            actual.final_tier_mass(tier),
            &mass(expected.final_tier_counts[tier_index]),
            "final tier {tier:?}"
        );
    }

    // Every one of the 1,296 reference histories resolves successfully.
    assert_eq!(actual.failure_mass(), &mass(0));
    assert_eq!(
        actual.expected_direct_percentage(),
        &percentage_mean(&expected.direct_percentage_numerator)
    );
    assert_eq!(
        actual.expected_saving_throw_percentage(),
        &percentage_mean(&expected.saving_throw_percentage_numerator)
    );

    // Check that reported accounting respects the configured policy without
    // coupling the test to particular implementation work-unit counts.
    let usage = actual.usage();
    assert!(usage.peak_distribution_entries <= limits.max_distribution_entries.unwrap());
    assert!(usage.peak_intermediate_states <= limits.max_intermediate_states.unwrap());
    assert!(usage.elementary_operations <= limits.max_elementary_operations.unwrap());
    assert!(usage.peak_estimated_memory_bytes <= limits.max_estimated_memory_bytes.unwrap());

    expected
}

#[test]
fn baseline_statistics_match_exhaustive_reference_and_calibrated_marginals() {
    let percentages = OutcomePercentages::default();
    let expected = assert_production_matches_reference(ReferenceConfig::baseline(), &percentages);

    let baseline = [63, 181, 172, 163, 218, 218, 218, 63];
    assert_eq!(expected.initial_tier_counts, baseline);
    assert_eq!(expected.final_tier_counts, baseline);
    assert_eq!(expected.natural_event_counts, [63, 1_170, 63]);
    assert_eq!(expected.final_tier_counts.iter().sum::<u64>(), ROLL_COUNT);
}

#[test]
fn double_advantage_keeps_natural_events_separate_from_effective_critical_tiers() {
    let percentages = OutcomePercentages::default();
    let expected =
        assert_production_matches_reference(ReferenceConfig::double_advantage(), &percentages);

    assert_eq!(
        expected.natural_event_by_final_tier,
        [
            [0, 63, 0, 0, 0, 0, 0, 0],
            [0, 0, 93, 88, 83, 306, 302, 298],
            [0, 0, 0, 0, 0, 0, 0, 63],
        ]
    );
    // Initial tiers include the ordinary double-advantage modifier; its separate
    // tier shift is applied afterward. This marginal is independently frozen by
    // the reference resolver's advantage-state table.
    assert_eq!(
        expected.initial_tier_counts,
        [63, 93, 88, 83, 306, 302, 298, 63]
    );
    assert_eq!(
        expected.final_tier_counts,
        [0, 63, 93, 88, 83, 306, 302, 361]
    );
    assert_eq!(expected.direct_percentage_numerator, BigInt::from(143_475));
    assert_eq!(
        expected.saving_throw_percentage_numerator,
        BigInt::from(73_785)
    );
}

#[test]
fn disabled_criticals_mixed_sources_and_combined_cap_match_reference() {
    let percentages = OutcomePercentages::default();
    let mixed = ReferenceConfig {
        td: 13,
        modifiers: &[2, -1],
        advantage_sources: &[2, 1, -1],
        independent_shifts: &[1, -2, 4],
        natural_criticals_enabled: false,
        combined_shift_limit: Some((-1, 2)),
    };

    let expected = assert_production_matches_reference(mixed, &percentages);
    assert_eq!(expected.natural_event_counts[0], 0);
    assert_eq!(expected.natural_event_counts[2], 0);
    assert_eq!(expected.natural_event_counts[1], ROLL_COUNT);
}

#[test]
fn default_and_custom_percentage_expectations_use_final_roller_tier_rows() {
    let config = ReferenceConfig::double_advantage();
    let defaults = OutcomePercentages::default();
    let default_expected = assert_production_matches_reference(config, &defaults);
    assert_eq!(
        default_expected.direct_percentage_numerator,
        BigInt::from(143_475)
    );
    assert_eq!(
        default_expected.saving_throw_percentage_numerator,
        BigInt::from(73_785)
    );

    let custom = OutcomePercentages::new(
        OutcomeTable::new(CUSTOM_DIRECT_PERCENT),
        OutcomeTable::new(CUSTOM_SAVE_PERCENT),
    );
    let custom_expected = assert_production_matches_reference(config, &custom);
    assert_eq!(
        custom_expected.direct_percentage_numerator,
        BigInt::from(25_247)
    );
    assert_eq!(
        custom_expected.saving_throw_percentage_numerator,
        BigInt::from(49_323)
    );

    let reversed_save_numerator: i64 = custom_expected
        .final_tier_counts
        .iter()
        .enumerate()
        .map(|(index, count)| {
            i64::try_from(*count).unwrap() * i64::try_from(CUSTOM_SAVE_PERCENT[7 - index]).unwrap()
        })
        .sum();
    assert_eq!(reversed_save_numerator, 14_540);
    assert_ne!(
        custom_expected.saving_throw_percentage_numerator,
        BigInt::from(reversed_save_numerator)
    );
}

#[test]
fn large_signed_percentage_tables_remain_exact_under_exhaustive_weighting() {
    let large_direct = [
        i128::MAX,
        i128::MIN,
        1_i128 << 100,
        -(1_i128 << 100),
        i128::MAX / 2,
        i128::MIN / 2,
        -17,
        29,
    ];
    let large_save = [
        i128::MIN,
        i128::MAX,
        -(1_i128 << 99),
        1_i128 << 99,
        -i128::MAX / 3,
        i128::MAX / 3,
        31,
        -43,
    ];
    let percentages = OutcomePercentages::new(
        OutcomeTable::new(large_direct),
        OutcomeTable::new(large_save),
    );

    let expected = assert_production_matches_reference(ReferenceConfig::baseline(), &percentages);
    assert_ne!(expected.direct_percentage_numerator, BigInt::from(0));
    assert_ne!(expected.saving_throw_percentage_numerator, BigInt::from(0));
}
