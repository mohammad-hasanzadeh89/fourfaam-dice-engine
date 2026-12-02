//! Independent, test-only 4Faam6 reference resolver.
//!
//! This file deliberately uses only plain Rust values and does not import the
//! engine crate. It is an executable oracle for the 4Faam6 rules in §§2–3, 5,
//! and 7 of the standalone specification and §17.3 of the engine specification.
//!
//! `resolve` expects valid die faces (1..=6), modest source lists, and—when a
//! combined shift range is supplied—an inclusive range containing zero. The
//! standard inputs used by the conformance fixtures are small enough that the
//! `i64` aggregate fields do not overflow. An asymmetric range is applied once
//! to the combined double-advantage/disadvantage and independent shift sum.

/// Resolve one ordered `[Gold, White, Black, Red]` four-die result.
///
/// The result intentionally remains a small, copyable value record. Role
/// indexes are `0 = Gold`, `1 = White`, and `2 = Black`; Red is not an
/// orientation candidate. `natural_critical` is an event code: `-1` for a
/// natural critical failure, `0` for no natural critical event, and `1` for a
/// natural critical success. Tier fields are one-based ordinal tiers.
/// `advantage_state` is the five-state clamped level in `-2..=2`.
///
/// `raw_advantage`, `net_modifier`, `independent_shift`, `combined_shift`, and
/// `limited_shift` retain the relevant aggregate stages. `applied_shift` is
/// `final_tier - initial_tier`, after the final 1..=8 tier clamp. A supplied
/// shift range is inclusive and must have `minimum <= 0 <= maximum`.
pub fn resolve<'a>(
    faces: [u8; 4],
    td: i32,
    modifiers: &'a [i32],
    advantage_sources: &'a [i32],
    independent_shifts: &'a [i32],
    natural_criticals_enabled: bool,
    combined_shift_limit: Option<(i32, i32)>,
) -> ReferenceResult<'a> {
    assert!(faces.iter().all(|face| (1..=6).contains(face)));
    if let Some((minimum, maximum)) = combined_shift_limit {
        assert!(minimum <= 0 && 0 <= maximum && minimum <= maximum);
    }

    let raw_total = faces.iter().map(|&face| i32::from(face)).sum::<i32>();
    let net_modifier = modifiers.iter().map(|&value| i64::from(value)).sum::<i64>();
    let raw_advantage = advantage_sources
        .iter()
        .map(|&value| i64::from(value))
        .sum::<i64>();
    let advantage_state = raw_advantage.clamp(-2, 2) as i8;
    let advantage_modifier = match advantage_state.cmp(&0) {
        core::cmp::Ordering::Less => -2,
        core::cmp::Ordering::Equal => 0,
        core::cmp::Ordering::Greater => 2,
    };
    let advantage_shift = if advantage_state == -2 {
        -1
    } else if advantage_state == 2 {
        1
    } else {
        0
    };
    let total_modifier = net_modifier + i64::from(advantage_modifier);
    let modified_total = i64::from(raw_total) + total_modifier;
    let independent_shift = independent_shifts
        .iter()
        .map(|&value| i64::from(value))
        .sum::<i64>();
    let combined_shift = i64::from(advantage_shift) + independent_shift;
    let limited_shift = match combined_shift_limit {
        Some((minimum, maximum)) => combined_shift.clamp(i64::from(minimum), i64::from(maximum)),
        None => combined_shift,
    };

    // Count each possible face explicitly: exactly one face can have a
    // multiplicity of at least three in a four-die roll.
    let mut matching_face = None;
    for face in 1..=6 {
        let multiplicity = faces.iter().filter(|&&rolled| rolled == face).count();
        if multiplicity >= 3 {
            matching_face = Some(face);
            break;
        }
    }

    let natural_critical = if natural_criticals_enabled {
        match matching_face {
            Some(1..=3) => -1_i8,
            Some(4..=6) => 1_i8,
            _ => 0_i8,
        }
    } else {
        0_i8
    };

    let orientation_role = if natural_critical != 0 {
        None
    } else {
        let highest = faces[..3].iter().copied().max().unwrap();
        let priority = if faces[3] <= 3 {
            [2_usize, 1, 0] // Black, White, Gold
        } else {
            [0_usize, 1, 2] // Gold, White, Black
        };
        Some(
            priority
                .into_iter()
                .find(|&role| faces[role] == highest)
                .unwrap() as u8,
        )
    };

    // Use a direct role-to-tier ordinal table for ordinary outcomes rather
    // than deriving an orientation offset arithmetically.
    let initial_tier = match natural_critical {
        -1 => 1,
        1 => 8,
        _ => {
            let ordinary_tier_by_role = if modified_total >= i64::from(td) {
                [7_u8, 6, 5] // Gold, White, Black
            } else {
                [4_u8, 3, 2]
            };
            ordinary_tier_by_role[usize::from(orientation_role.unwrap())]
        }
    };

    let unclamped_tier = i64::from(initial_tier) + limited_shift;
    let final_tier = unclamped_tier.clamp(1, 8) as u8;

    ReferenceResult {
        faces,
        td,
        modifiers,
        advantage_sources,
        independent_shifts,
        combined_shift_limit,
        raw_total,
        net_modifier,
        raw_advantage,
        advantage_state,
        advantage_modifier,
        total_modifier,
        modified_total,
        matching_face,
        natural_criticals_enabled,
        natural_critical,
        orientation_role,
        initial_tier,
        advantage_shift,
        independent_shift,
        combined_shift,
        limited_shift,
        applied_shift: i8::try_from(i16::from(final_tier) - i16::from(initial_tier)).unwrap(),
        final_tier,
        tier_index: final_tier - 1,
        effective_critical_tier: matches!(final_tier, 1 | 8),
        final_success: final_tier >= 5,
    }
}

/// Plain expected-result facts retained for independent conformance checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReferenceResult<'a> {
    /// Ordered raw faces as `[Gold, White, Black, Red]`.
    pub faces: [u8; 4],
    pub td: i32,
    /// Original ordinary additive modifier values, retained by reference.
    pub modifiers: &'a [i32],
    /// Original advantage/disadvantage source values, retained by reference.
    pub advantage_sources: &'a [i32],
    /// Original independent tier-shift source values, retained by reference.
    pub independent_shifts: &'a [i32],
    /// Optional inclusive range applied to the combined shift.
    pub combined_shift_limit: Option<(i32, i32)>,
    pub raw_total: i32,
    /// Sum of ordinary additive modifiers, before the advantage modifier.
    pub net_modifier: i64,
    /// Uncapped sum of eligible advantage/disadvantage levels.
    pub raw_advantage: i64,
    /// Five-state clamped advantage level, from -2 through +2.
    pub advantage_state: i8,
    /// Advantage's additive total modifier: -2, 0, or +2.
    pub advantage_modifier: i8,
    /// Sum of the ordinary and advantage additive total modifiers.
    pub total_modifier: i64,
    pub modified_total: i64,
    /// Any face occurring at least three times, even when criticals are off.
    pub matching_face: Option<u8>,
    pub natural_criticals_enabled: bool,
    /// Natural event code: -1 failure, 0 none/disabled, +1 success.
    pub natural_critical: i8,
    /// `Some(0)` Gold, `Some(1)` White, `Some(2)` Black; `None` for a natural critical.
    pub orientation_role: Option<u8>,
    /// Initial roller tier before any combined shift.
    pub initial_tier: u8,
    /// Double advantage/disadvantage shift: -1, 0, or +1.
    pub advantage_shift: i8,
    /// Sum of independent shift sources before combining with advantage.
    pub independent_shift: i64,
    /// Advantage's double-state shift plus independent shift sources.
    pub combined_shift: i64,
    /// Combined shift after its optional inclusive range is applied.
    pub limited_shift: i64,
    /// Actual final-tier displacement after clamping the tier to 1..=8.
    pub applied_shift: i8,
    /// Final one-based roller tier.
    pub final_tier: u8,
    /// Zero-based index corresponding to `final_tier - 1`.
    pub tier_index: u8,
    /// Whether the final effective tier is critical failure or success (1 or 8).
    pub effective_critical_tier: bool,
    /// Success is determined from the final roller tier (tier 5 or higher).
    pub final_success: bool,
}
