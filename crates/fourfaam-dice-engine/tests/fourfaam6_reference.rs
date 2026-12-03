#[path = "support/fourfaam6_reference.rs"]
mod fourfaam6_reference;

use fourfaam6_reference::resolve;

fn tier_counts(
    td: i32,
    modifiers: &[i32],
    advantage_sources: &[i32],
    independent_shifts: &[i32],
    natural_criticals_enabled: bool,
    combined_shift_limit: Option<(i32, i32)>,
) -> [u32; 8] {
    let mut counts = [0_u32; 8];
    for gold in 1_u8..=6 {
        for white in 1_u8..=6 {
            for black in 1_u8..=6 {
                for red in 1_u8..=6 {
                    let result = resolve(
                        [gold, white, black, red],
                        td,
                        modifiers,
                        advantage_sources,
                        independent_shifts,
                        natural_criticals_enabled,
                        combined_shift_limit,
                    );
                    counts[usize::from(result.final_tier - 1)] += 1;
                }
            }
        }
    }
    counts
}

#[test]
fn exhaustive_natural_critical_baseline_and_diagnostics_match_published_counts() {
    let mut tiers = [0_u32; 8];
    let mut events = [0_u32; 3]; // critical failure, none, critical success
    let mut matching_faces = [0_u32; 6];
    let mut orientations = [0_u32; 3]; // Gold, White, Black among non-critical rolls

    for gold in 1_u8..=6 {
        for white in 1_u8..=6 {
            for black in 1_u8..=6 {
                for red in 1_u8..=6 {
                    let result = resolve([gold, white, black, red], 14, &[], &[], &[], true, None);
                    tiers[usize::from(result.final_tier - 1)] += 1;
                    events[usize::try_from(result.natural_critical + 1).unwrap()] += 1;
                    if let Some(face) = result.matching_face {
                        matching_faces[usize::from(face - 1)] += 1;
                    }
                    if let Some(role) = result.orientation_role {
                        orientations[usize::from(role)] += 1;
                    }
                }
            }
        }
    }

    assert_eq!(tiers, [63, 181, 172, 163, 218, 218, 218, 63]);
    assert_eq!(tiers.iter().sum::<u32>(), 1_296);
    assert_eq!(events, [63, 1_170, 63]);
    assert_eq!(matching_faces, [21; 6]);
    assert_eq!(orientations, [381, 390, 399]);
}

#[test]
fn exhaustive_critical_disabled_baseline_and_advantage_states_match_reference_tables() {
    assert_eq!(
        tier_counts(14, &[], &[], &[], false, None),
        [0, 207, 186, 182, 231, 234, 256, 0]
    );

    // Published §6.1 counts for natural criticals enabled.
    let enabled_rows = [
        [339, 262, 248, 123, 128, 133, 63, 0],
        [63, 276, 262, 248, 123, 128, 133, 63],
        [63, 181, 172, 163, 218, 218, 218, 63],
        [63, 93, 88, 83, 306, 302, 298, 63],
        [0, 63, 93, 88, 83, 306, 302, 361],
    ];
    // Published §6.2 counts for natural criticals disabled.
    let disabled_rows = [
        [306, 280, 275, 132, 140, 163, 0, 0],
        [0, 306, 280, 275, 132, 140, 163, 0],
        [0, 207, 186, 182, 231, 234, 256, 0],
        [0, 115, 99, 96, 323, 321, 342, 0],
        [0, 0, 115, 99, 96, 323, 321, 342],
    ];

    for (index, state) in [-2_i32, -1, 0, 1, 2].into_iter().enumerate() {
        let source = [state];
        assert_eq!(
            tier_counts(14, &[], &source, &[], true, None),
            enabled_rows[index],
            "natural criticals enabled, advantage state {state}"
        );
        assert_eq!(
            tier_counts(14, &[], &source, &[], false, None),
            disabled_rows[index],
            "natural criticals disabled, advantage state {state}"
        );
    }
}

#[test]
fn exhaustive_td_modifiers_cancellation_and_combined_shift_limits() {
    // A constant modifier is equivalent to changing TD while critical checks
    // and orientation still depend on the original faces.
    let td12 = [63, 93, 88, 83, 306, 302, 298, 63];
    let td16 = [63, 276, 262, 248, 123, 128, 133, 63];
    assert_eq!(tier_counts(12, &[], &[], &[], true, None), td12);
    assert_eq!(tier_counts(14, &[2], &[], &[], true, None), td12);
    assert_eq!(tier_counts(16, &[], &[], &[], true, None), td16);
    assert_eq!(tier_counts(14, &[-2], &[], &[], true, None), td16);

    // Excess positive and negative sources cancel before the fixed five-state
    // advantage cap, giving the same exact distribution as ordinary advantage.
    let cancellation = [2, 2, -2, -1];
    assert_eq!(
        tier_counts(14, &[], &cancellation, &[], true, None),
        [63, 93, 88, 83, 306, 302, 298, 63]
    );

    // All 1,296 tuples run through both an unrestricted shift and an inclusive
    // asymmetric cap. A zero cap must not introduce a shift on its own.
    assert_eq!(
        tier_counts(14, &[], &[], &[1], true, None),
        [0, 63, 181, 172, 163, 218, 218, 281]
    );
    assert_eq!(
        tier_counts(14, &[], &[], &[1], true, Some((-1, 0))),
        [63, 181, 172, 163, 218, 218, 218, 63]
    );
    assert_eq!(
        tier_counts(14, &[], &[], &[], true, Some((-1, 3))),
        [63, 181, 172, 163, 218, 218, 218, 63]
    );
}

#[test]
fn representative_rule_cases_retain_intermediate_facts() {
    let normal = resolve([4, 3, 2, 3], 14, &[], &[], &[], true, None);
    assert_eq!(normal.faces, [4, 3, 2, 3]);
    assert_eq!(normal.modifiers, &[]);
    assert_eq!(normal.advantage_sources, &[]);
    assert_eq!(normal.independent_shifts, &[]);
    assert_eq!(normal.combined_shift_limit, None);
    assert_eq!(normal.raw_total, 12);
    assert_eq!(normal.net_modifier, 0);
    assert_eq!(normal.raw_advantage, 0);
    assert_eq!(normal.advantage_state, 0);
    assert_eq!(normal.advantage_modifier, 0);
    assert_eq!(normal.total_modifier, 0);
    assert_eq!(normal.modified_total, 12);
    assert_eq!(normal.initial_tier, 4);
    assert_eq!(normal.orientation_role, Some(0));
    assert_eq!(normal.natural_critical, 0);
    assert_eq!(normal.final_tier, 4);
    assert!(!normal.final_success);

    let advantage = resolve([4, 3, 2, 3], 14, &[], &[1], &[], true, None);
    assert_eq!(advantage.advantage_state, 1);
    assert_eq!(advantage.advantage_modifier, 2);
    assert_eq!(advantage.modified_total, 14);
    assert_eq!(advantage.initial_tier, 7);
    assert_eq!(advantage.final_tier, 7);

    let double_advantage = resolve([4, 3, 2, 3], 14, &[], &[2], &[], true, None);
    assert_eq!(double_advantage.advantage_state, 2);
    assert_eq!(double_advantage.advantage_modifier, 2);
    assert_eq!(double_advantage.advantage_shift, 1);
    assert_eq!(double_advantage.initial_tier, 7);
    assert_eq!(double_advantage.final_tier, 8);
    assert_eq!(double_advantage.tier_index, 7);
    assert!(double_advantage.effective_critical_tier);
    assert_eq!(double_advantage.natural_critical, 0);

    let natural_success = resolve([1, 4, 4, 4], 30, &[], &[], &[], true, None);
    assert_eq!(natural_success.matching_face, Some(4));
    assert_eq!(natural_success.natural_critical, 1);
    assert!(natural_success.effective_critical_tier);
    assert_eq!(natural_success.orientation_role, None);
    assert_eq!(natural_success.initial_tier, 8);

    let disabled_critical = resolve([1, 4, 4, 4], 30, &[], &[], &[], false, None);
    assert_eq!(disabled_critical.matching_face, Some(4));
    assert_eq!(disabled_critical.natural_critical, 0);
    assert_eq!(disabled_critical.orientation_role, Some(1));
    assert_eq!(disabled_critical.initial_tier, 3);

    let two_pairs = resolve([4, 4, 5, 5], 14, &[], &[], &[], true, None);
    assert_eq!(two_pairs.matching_face, None);
    assert_eq!(two_pairs.natural_critical, 0);
    assert_eq!(two_pairs.orientation_role, Some(2));
    assert_eq!(two_pairs.initial_tier, 5);

    let natural_failure_overrides_total = resolve([1, 1, 1, 2], 14, &[100], &[], &[], true, None);
    assert_eq!(natural_failure_overrides_total.modified_total, 105);
    assert!(
        natural_failure_overrides_total.modified_total
            >= i64::from(natural_failure_overrides_total.td)
    );
    assert_eq!(natural_failure_overrides_total.natural_critical, -1);
    assert_eq!(natural_failure_overrides_total.orientation_role, None);
    assert_eq!(natural_failure_overrides_total.initial_tier, 1);

    let low_red_tie = resolve([5, 2, 5, 2], 14, &[], &[], &[], true, None);
    assert_eq!(low_red_tie.orientation_role, Some(2));
    assert_eq!(low_red_tie.initial_tier, 5);
    let high_red_tie = resolve([5, 2, 5, 4], 14, &[], &[], &[], true, None);
    assert_eq!(high_red_tie.orientation_role, Some(0));
    assert_eq!(high_red_tie.initial_tier, 7);

    let natural_failure_shifted = resolve([1, 1, 1, 2], 14, &[], &[2], &[], true, None);
    assert_eq!(natural_failure_shifted.natural_critical, -1);
    assert_eq!(natural_failure_shifted.initial_tier, 1);
    assert_eq!(natural_failure_shifted.combined_shift, 1);
    assert_eq!(natural_failure_shifted.final_tier, 2);

    let shifts_cancel = resolve([4, 3, 2, 3], 14, &[], &[2], &[-1], true, None);
    assert_eq!(shifts_cancel.advantage_shift, 1);
    assert_eq!(shifts_cancel.independent_shift, -1);
    assert_eq!(shifts_cancel.combined_shift, 0);
    assert_eq!(shifts_cancel.final_tier, 7);

    let capped = resolve([4, 3, 2, 3], 14, &[], &[2], &[2], true, Some((0, 0)));
    assert_eq!(capped.combined_shift, 3);
    assert_eq!(capped.limited_shift, 0);
    assert_eq!(capped.final_tier, 7);

    let asymmetric_cap = resolve([4, 3, 2, 3], 14, &[], &[], &[5], true, Some((-1, 3)));
    assert_eq!(asymmetric_cap.independent_shift, 5);
    assert_eq!(asymmetric_cap.combined_shift, 5);
    assert_eq!(asymmetric_cap.limited_shift, 3);
    assert_eq!(asymmetric_cap.initial_tier, 4);
    assert_eq!(asymmetric_cap.final_tier, 7);
    assert_eq!(asymmetric_cap.applied_shift, 3);

    let advantage_cancellation = resolve([4, 3, 2, 3], 14, &[], &[2, 2, -2, -1], &[], true, None);
    assert_eq!(advantage_cancellation.raw_advantage, 1);
    assert_eq!(advantage_cancellation.advantage_state, 1);
    assert_eq!(advantage_cancellation.advantage_modifier, 2);
    assert_eq!(advantage_cancellation.advantage_shift, 0);
    assert_eq!(advantage_cancellation.final_tier, 7);
}

#[test]
fn advantage_source_cancellation_is_summed_before_the_five_state_cap() {
    let examples: [(&[i32], i64, i8); 5] = [
        (&[1, 1, -1], 1, 1),
        (&[2, -2], 0, 0),
        (&[2, 2, -1], 3, 2),
        (&[2, 2, -2, -1], 1, 1),
        (&[-2, -2, 1], -3, -2),
    ];

    for (sources, raw_sum, clamped_state) in examples {
        let result = resolve([4, 3, 2, 3], 14, &[], sources, &[], true, None);
        assert_eq!(result.raw_advantage, raw_sum);
        assert_eq!(result.advantage_state, clamped_state);
    }
}

const EXACT_ROLL_DENOMINATOR: u32 = 1_296;
const DEFAULT_DIRECT_PERCENT: [i32; 8] = [30, 45, 60, 75, 90, 100, 120, 150];
const DEFAULT_SAVE_PERCENT: [i32; 8] = [150, 120, 100, 90, 75, 60, 45, 30];
const CUSTOM_DIRECT_PERCENT: [i32; 8] = [-37, 0, 123, -5, 200, 17, -80, 46];
const CUSTOM_SAVE_PERCENT: [i32; 8] = [91, -120, 0, 44, -33, 180, 7, -4];

/// Exact phase-9 reference facts, independent of any production statistics API.
/// Natural-event rows are Critical Failure, no natural critical, Critical Success;
/// tier columns are final roller tiers 1 through 8. Expected values are sums of
/// integer percentage weights over every raw slot, with denominator 1,296.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ExactAnalysisFixture {
    denominator: u32,
    natural_event_by_final_tier: [[u32; 8]; 3],
    default_direct_percent_numerator: i64,
    default_save_percent_numerator: i64,
    custom_direct_percent_numerator: i64,
    custom_save_percent_numerator: i64,
}

fn exact_analysis_fixture(
    td: i32,
    modifiers: &[i32],
    advantage_sources: &[i32],
    independent_shifts: &[i32],
    natural_criticals_enabled: bool,
    combined_shift_limit: Option<(i32, i32)>,
) -> ExactAnalysisFixture {
    let mut fixture = ExactAnalysisFixture {
        denominator: EXACT_ROLL_DENOMINATOR,
        natural_event_by_final_tier: [[0; 8]; 3],
        default_direct_percent_numerator: 0,
        default_save_percent_numerator: 0,
        custom_direct_percent_numerator: 0,
        custom_save_percent_numerator: 0,
    };

    for gold in 1_u8..=6 {
        for white in 1_u8..=6 {
            for black in 1_u8..=6 {
                for red in 1_u8..=6 {
                    let result = resolve(
                        [gold, white, black, red],
                        td,
                        modifiers,
                        advantage_sources,
                        independent_shifts,
                        natural_criticals_enabled,
                        combined_shift_limit,
                    );
                    let tier_index = usize::from(result.final_tier - 1);
                    let event_row = match result.natural_critical {
                        -1 => 0,
                        0 => 1,
                        1 => 2,
                        event => panic!("unexpected natural critical event {event}"),
                    };
                    fixture.natural_event_by_final_tier[event_row][tier_index] += 1;
                    fixture.default_direct_percent_numerator +=
                        i64::from(DEFAULT_DIRECT_PERCENT[tier_index]);
                    fixture.default_save_percent_numerator +=
                        i64::from(DEFAULT_SAVE_PERCENT[tier_index]);
                    fixture.custom_direct_percent_numerator +=
                        i64::from(CUSTOM_DIRECT_PERCENT[tier_index]);
                    fixture.custom_save_percent_numerator +=
                        i64::from(CUSTOM_SAVE_PERCENT[tier_index]);
                }
            }
        }
    }

    fixture
}

#[test]
fn exact_analysis_fixture_tracks_natural_events_final_tiers_and_table_expectations() {
    // Double advantage adds a tier shift after the roll is resolved. Thus the
    // natural critical event rows must remain distinct from final critical tiers.
    let fixture = exact_analysis_fixture(14, &[], &[2], &[], true, None);
    assert_eq!(fixture.denominator, EXACT_ROLL_DENOMINATOR);
    assert_eq!(
        fixture.natural_event_by_final_tier,
        [
            [0, 63, 0, 0, 0, 0, 0, 0],
            [0, 0, 93, 88, 83, 306, 302, 298],
            [0, 0, 0, 0, 0, 0, 0, 63],
        ]
    );

    let final_tier_counts: [u32; 8] = core::array::from_fn(|tier| {
        fixture
            .natural_event_by_final_tier
            .iter()
            .map(|row| row[tier])
            .sum()
    });
    // Published §6.1 double-advantage marginal, also checked by the existing
    // advantage reference test; this projection calibrates the new joint rows.
    assert_eq!(final_tier_counts, [0, 63, 93, 88, 83, 306, 302, 361]);

    // Natural criticals and effective critical tiers are not interchangeable:
    // 63 natural failures shift to tier 2, while 298 noncritical rolls reach tier 8.
    assert_eq!(fixture.natural_event_by_final_tier[0][1], 63);
    assert_eq!(fixture.natural_event_by_final_tier[1][7], 298);
    assert_eq!(fixture.natural_event_by_final_tier[2][7], 63);

    // These are exact sums of integer percentage weights, not rounded decimal means.
    assert_eq!(fixture.default_direct_percent_numerator, 143_475);
    assert_eq!(fixture.default_save_percent_numerator, 73_785);
    assert_eq!(fixture.custom_direct_percent_numerator, 25_247);
    assert_eq!(fixture.custom_save_percent_numerator, 49_323);

    // Saving-table values are roller-tier indexed, not compatibility effect-tier
    // reversed. This custom nonmonotonic/signed table yields a distinct reverse sum.
    let reversed_save_numerator: i64 = final_tier_counts
        .iter()
        .enumerate()
        .map(|(tier_index, &count)| {
            i64::from(count) * i64::from(CUSTOM_SAVE_PERCENT[7 - tier_index])
        })
        .sum();
    assert_eq!(reversed_save_numerator, 14_540);
    assert_ne!(
        fixture.custom_save_percent_numerator,
        reversed_save_numerator
    );
}

#[test]
fn helper_implements_direct_ordinal_tiers_for_failure_and_success() {
    // Direct role-to-tier expectations: G/W/B map to 4/3/2 on failure and
    // 7/6/5 on success. Each sample has an unambiguous normal orientation.
    let cases = [
        ([6, 1, 2, 1], 30, 0, 4),
        ([1, 6, 2, 1], 30, 1, 3),
        ([1, 2, 6, 1], 30, 2, 2),
        ([6, 1, 2, 1], 8, 0, 7),
        ([1, 6, 2, 1], 8, 1, 6),
        ([1, 2, 6, 1], 8, 2, 5),
    ];
    for (faces, td, expected_role, expected_tier) in cases {
        let result = resolve(faces, td, &[], &[], &[], true, None);
        assert_eq!(result.orientation_role, Some(expected_role));
        assert_eq!(result.initial_tier, expected_tier);
    }
}
