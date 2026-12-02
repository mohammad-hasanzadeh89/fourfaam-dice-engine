//! Canonical declarative 4Faam6 rules, version 1.
//!
//! [`standard_profile`] constructs a reusable immutable FDN profile in the
//! reserved `fourfaam.engine` namespace. The constructor parses the embedded
//! `4d6` expression once; preflight and evaluation thereafter operate only on
//! its retained typed expression and declarative pure-operation IR.

use alloc::vec::Vec;

use crate::fdn::{parse, profile};
use profile::{
    DecisionCase, DerivedId, InputType, InputValue, IntegerComparison, OutputId, PreflightLimits,
    Profile, ProfileBuilder, ProfileError, ProfileEvaluation, ProfileLimits, PureOperation,
    ValueRef,
};

/// Stable reserved namespace for the engine-bundled ruleset.
pub const PROFILE_NAMESPACE: &str = "fourfaam.engine";
/// Stable identifier of the canonical standard 4Faam6 profile.
pub const PROFILE_IDENTIFIER: &str = "4faam6";
/// Initial standard-profile definition version.
pub const PROFILE_VERSION: u32 = 1;
/// Maximum number of values accepted in each of the three source lists.
pub const MAX_SOURCE_VALUES_PER_LIST: u64 = 256;

const STANDARD_OUTPUT_COUNT: usize = 33;
const MAX_INPUTS: u32 = 6;
const MAX_SAMPLES: u32 = 1;
const MAX_DERIVED: u32 = 128;
const MAX_OUTPUTS: u32 = STANDARD_OUTPUT_COUNT as u32;
const MAX_LIST_LENGTH: u64 = MAX_SOURCE_VALUES_PER_LIST;
const MAX_SAMPLE_VALUES: u64 = 4;
const MAX_AGGREGATE_INPUT_LIST_VALUES: u64 = MAX_SOURCE_VALUES_PER_LIST * 4;
const MAX_WORK_UNITS: u64 = 100_000;

/// Stable output slots in the order returned by generic profile evaluation.
///
/// Role indexes use `0 = Gold`, `1 = White`, and `2 = Black`; Red is a
/// tie-breaker, not an orientation candidate. `natural_critical` is encoded as
/// `-1` for natural failure, `0` for no event (including disabled criticals),
/// and `1` for natural success. Tier values are one-based; tier indexes are
/// zero-based. Optional matching face and orientation are represented as
/// `OptionalInteger` values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum StandardOutput {
    /// All four ordered raw faces `[Gold, White, Black, Red]`.
    Faces = 0,
    /// Raw Gold / positive-orientation face.
    Gold = 1,
    /// Raw White / neutral-orientation face.
    White = 2,
    /// Raw Black / negative-orientation face.
    Black = 3,
    /// Raw Red tie-breaker face.
    Red = 4,
    /// Required target difficulty.
    TargetDifficulty = 5,
    /// Supplied ordinary additive modifier values, in input order.
    Modifiers = 6,
    /// Supplied eligible advantage/disadvantage source values, in input order.
    AdvantageSources = 7,
    /// Supplied independent tier-shift values, in input order.
    IndependentShifts = 8,
    /// Natural-critical policy supplied for this resolution.
    NaturalCriticalEnabled = 9,
    /// Optional inclusive combined-shift range, which must contain zero.
    CombinedShiftLimit = 10,
    /// Sum of all four ordered raw faces.
    RawTotal = 11,
    /// Sum of ordinary additive modifier values.
    NetModifier = 12,
    /// Uncapped sum of eligible advantage/disadvantage sources.
    RawAdvantage = 13,
    /// Five-state advantage level, clamped to `-2..=2`.
    AdvantageState = 14,
    /// Additive advantage modifier: `-2`, `0`, or `2`.
    AdvantageModifier = 15,
    /// Double-advantage/disadvantage tier shift: `-1`, `0`, or `1`.
    AdvantageShift = 16,
    /// Ordinary modifier plus additive advantage modifier.
    TotalModifier = 17,
    /// Raw total plus total modifier; retained even for natural criticals.
    ModifiedTotal = 18,
    /// Face value occurring at least three times, or none.
    MatchingFace = 19,
    /// Natural event code: `-1` failure, `0` none, `1` success.
    NaturalCritical = 20,
    /// Optional normal orientation role: `0` Gold, `1` White, `2` Black.
    OrientationRole = 21,
    /// Initial roller tier, before any combined shift.
    InitialTier = 22,
    /// Sum of independent tier-shift sources.
    IndependentShift = 23,
    /// Advantage shift plus independent shift sources.
    CombinedShift = 24,
    /// Combined shift after its optional inclusive range is applied.
    LimitedShift = 25,
    /// Actual final-tier displacement after clamping the tier to `1..=8`.
    AppliedShift = 26,
    /// Final one-based roller tier.
    FinalRollerTier = 27,
    /// Final zero-based roller-tier index.
    TierIndex = 28,
    /// Whether the final effective tier is critical failure or success.
    EffectiveCriticalTier = 29,
    /// Whether final roller tier is a success (`tier >= 5`).
    FinalSuccess = 30,
    /// Standard harmful-effect compatibility tier (`9 - roller tier`).
    HarmfulEffectTier = 31,
    /// Standard harmful-effect compatibility index (`effect tier - 1`).
    HarmfulEffectIndex = 32,
}

/// A reusable, validated immutable instance of the bundled `4faam6@1` profile.
///
/// The result-slot IDs are private positional details. Consumers map a
/// [`StandardOutput`] to the corresponding generic typed output with
/// [`output_id`](Self::output_id), keeping adapter code independent of raw slot
/// construction.
#[derive(Debug)]
pub struct StandardProfile {
    profile: Profile,
    output_ids: [OutputId; STANDARD_OUTPUT_COUNT],
}

impl StandardProfile {
    /// Borrow the reusable validated generic FDN profile definition.
    #[must_use]
    pub const fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Get the generic output slot corresponding to a stable standard output.
    #[must_use]
    pub const fn output_id(&self, output: StandardOutput) -> OutputId {
        self.output_ids[output as usize]
    }

    /// Stable ordered schema name for a standard output slot.
    #[must_use]
    pub fn output_name(&self, output: StandardOutput) -> &str {
        self.profile.outputs()[self.output_id(output).index() as usize].name()
    }

    /// Reusable no-RNG validation before sampling or manual face binding.
    pub fn preflight<'p, 'a>(
        &'p self,
        inputs: &'a [InputValue<'a>],
        limits: PreflightLimits,
    ) -> Result<profile::ProfilePreflight<'p, 'a>, ProfileError> {
        self.profile.preflight(inputs, limits)
    }

    /// Evaluate an already-bounded manual raw-face binding without any RNG.
    pub fn evaluate<'p, 'a>(
        &'p self,
        inputs: &'a [InputValue<'a>],
        bindings: &'a [profile::SampleBinding<'a>],
    ) -> Result<ProfileEvaluation<'p, 'a>, ProfileError> {
        self.profile.evaluate(inputs, bindings)
    }
}

/// Construct one validated reusable copy of the canonical standard profile.
///
/// All options are explicit profile inputs; callers represent absent source
/// lists as empty slices and an unlimited combined-shift cap as `None`. The
/// parsed `4d6` declaration is retained by the returned definition and is not
/// reparsed by its preflight or evaluation methods.
pub fn standard_profile() -> Result<StandardProfile, ProfileError> {
    let limits = ProfileLimits::new(
        MAX_INPUTS,
        MAX_SAMPLES,
        MAX_DERIVED,
        MAX_OUTPUTS,
        MAX_LIST_LENGTH,
        MAX_SAMPLE_VALUES,
        MAX_AGGREGATE_INPUT_LIST_VALUES,
        MAX_WORK_UNITS,
    )?;
    let mut builder = ProfileBuilder::with_limits(
        PROFILE_NAMESPACE,
        PROFILE_IDENTIFIER,
        PROFILE_VERSION,
        limits,
    )?;

    // Inputs are required, ordered and have no implicit defaults.
    let td = builder.add_input("td", InputType::Integer)?;
    let modifiers = builder.add_input(
        "modifiers",
        InputType::IntegerList {
            max_len: MAX_SOURCE_VALUES_PER_LIST,
        },
    )?;
    let advantage_sources = builder.add_input(
        "advantage_sources",
        InputType::IntegerList {
            max_len: MAX_SOURCE_VALUES_PER_LIST,
        },
    )?;
    let independent_shifts = builder.add_input(
        "independent_shifts",
        InputType::IntegerList {
            max_len: MAX_SOURCE_VALUES_PER_LIST,
        },
    )?;
    let natural_criticals_enabled =
        builder.add_input("natural_criticals_enabled", InputType::Boolean)?;
    let combined_shift_limit = builder.add_input(
        "combined_shift_limit",
        InputType::OptionalIntegerRange {
            must_contain_zero: true,
        },
    )?;

    // This is the one declared pool. It is parsed once while this reusable
    // profile instance is built, retained as typed FDN data, and bound in G/W/B/R
    // order by future samplers or manual callers.
    let expression = parse("4d6").map_err(|_| ProfileError::InvalidDefinition {
        reason: "bundled 4d6 sample expression is invalid",
    })?;
    let faces = builder.add_sample("faces", expression)?;

    let face_list = ValueRef::SampleList(faces);
    let gold = add_derived(
        &mut builder,
        "gold",
        PureOperation::Index {
            values: face_list,
            index: 0,
        },
    )?;
    let white = add_derived(
        &mut builder,
        "white",
        PureOperation::Index {
            values: face_list,
            index: 1,
        },
    )?;
    let black = add_derived(
        &mut builder,
        "black",
        PureOperation::Index {
            values: face_list,
            index: 2,
        },
    )?;
    let red = add_derived(
        &mut builder,
        "red",
        PureOperation::Index {
            values: face_list,
            index: 3,
        },
    )?;

    // The closed profile IR intentionally has no numeric-literal operation.
    // Since a validated 4d6 face is always positive, its sign supplies one;
    // all subsequent finite tier/rule constants are pure checked arithmetic.
    let one = add_derived(
        &mut builder,
        "internal_constant_one",
        PureOperation::Sign {
            value: ValueRef::Derived(gold),
        },
    )?;
    let zero = add_derived(
        &mut builder,
        "internal_constant_zero",
        PureOperation::Subtract {
            left: ValueRef::Derived(one),
            right: ValueRef::Derived(one),
        },
    )?;
    let two = add_derived(
        &mut builder,
        "internal_constant_two",
        PureOperation::Add {
            left: ValueRef::Derived(one),
            right: ValueRef::Derived(one),
        },
    )?;
    let three = add_derived(
        &mut builder,
        "internal_constant_three",
        PureOperation::Add {
            left: ValueRef::Derived(two),
            right: ValueRef::Derived(one),
        },
    )?;
    let four = constant_after(&mut builder, "internal_constant_four", three, one)?;
    let five = constant_after(&mut builder, "internal_constant_five", four, one)?;
    let six = constant_after(&mut builder, "internal_constant_six", five, one)?;
    let seven = constant_after(&mut builder, "internal_constant_seven", six, one)?;
    let eight = constant_after(&mut builder, "internal_constant_eight", seven, one)?;
    let nine = constant_after(&mut builder, "internal_constant_nine", eight, one)?;
    let minus_one = add_derived(
        &mut builder,
        "internal_constant_minus_one",
        PureOperation::Subtract {
            left: ValueRef::Derived(zero),
            right: ValueRef::Derived(one),
        },
    )?;
    let minus_two = add_derived(
        &mut builder,
        "internal_constant_minus_two",
        PureOperation::Subtract {
            left: ValueRef::Derived(zero),
            right: ValueRef::Derived(two),
        },
    )?;

    let raw_total = add_derived(
        &mut builder,
        "raw_total",
        PureOperation::Sum { values: face_list },
    )?;
    let net_modifier = add_derived(
        &mut builder,
        "net_modifier",
        PureOperation::Sum {
            values: ValueRef::Input(modifiers),
        },
    )?;
    let raw_advantage = add_derived(
        &mut builder,
        "raw_advantage",
        PureOperation::Sum {
            values: ValueRef::Input(advantage_sources),
        },
    )?;
    let advantage_state = add_derived(
        &mut builder,
        "advantage_state",
        PureOperation::Clamp {
            value: ValueRef::Derived(raw_advantage),
            lower: ValueRef::Derived(minus_two),
            upper: ValueRef::Derived(two),
        },
    )?;
    let advantage_sign = add_derived(
        &mut builder,
        "internal_advantage_sign",
        PureOperation::Sign {
            value: ValueRef::Derived(advantage_state),
        },
    )?;
    let advantage_modifier = add_derived(
        &mut builder,
        "advantage_modifier",
        PureOperation::Multiply {
            left: ValueRef::Derived(advantage_sign),
            right: ValueRef::Derived(two),
        },
    )?;
    let absolute_advantage = add_derived(
        &mut builder,
        "internal_absolute_advantage_state",
        PureOperation::Absolute {
            value: ValueRef::Derived(advantage_state),
        },
    )?;
    let is_double_advantage = add_derived(
        &mut builder,
        "internal_is_double_advantage_state",
        PureOperation::Compare {
            left: ValueRef::Derived(absolute_advantage),
            comparison: IntegerComparison::Equal,
            right: ValueRef::Derived(two),
        },
    )?;
    let advantage_shift = add_derived(
        &mut builder,
        "advantage_shift",
        PureOperation::Decision {
            cases: alloc::vec![DecisionCase {
                condition: ValueRef::Derived(is_double_advantage),
                result: ValueRef::Derived(advantage_sign),
            }],
            fallback: ValueRef::Derived(zero),
        },
    )?;
    let total_modifier = add_derived(
        &mut builder,
        "total_modifier",
        PureOperation::Add {
            left: ValueRef::Derived(net_modifier),
            right: ValueRef::Derived(advantage_modifier),
        },
    )?;
    let modified_total = add_derived(
        &mut builder,
        "modified_total",
        PureOperation::Add {
            left: ValueRef::Derived(raw_total),
            right: ValueRef::Derived(total_modifier),
        },
    )?;

    let matching_face = add_derived(
        &mut builder,
        "matching_face",
        PureOperation::UniqueFrequency {
            values: face_list,
            minimum: 3,
        },
    )?;
    let matching_face_exists = add_derived(
        &mut builder,
        "internal_matching_face_exists",
        PureOperation::OptionalIntegerIsSome {
            value: ValueRef::Derived(matching_face),
        },
    )?;
    let safe_matching_face = add_derived(
        &mut builder,
        "internal_matching_face_or_zero",
        PureOperation::OptionalIntegerOr {
            value: ValueRef::Derived(matching_face),
            fallback: ValueRef::Derived(zero),
        },
    )?;
    let match_is_critical_range = add_derived(
        &mut builder,
        "internal_matching_face_is_critical_range",
        PureOperation::Compare {
            left: ValueRef::Derived(safe_matching_face),
            comparison: IntegerComparison::LessOrEqual,
            right: ValueRef::Derived(three),
        },
    )?;
    let critical_active = add_derived(
        &mut builder,
        "internal_natural_critical_active",
        PureOperation::BooleanAnd {
            left: ValueRef::Input(natural_criticals_enabled),
            right: ValueRef::Derived(matching_face_exists),
        },
    )?;
    let critical_failure = add_derived(
        &mut builder,
        "internal_natural_critical_failure",
        PureOperation::BooleanAnd {
            left: ValueRef::Derived(critical_active),
            right: ValueRef::Derived(match_is_critical_range),
        },
    )?;
    let natural_critical = add_derived(
        &mut builder,
        "natural_critical",
        PureOperation::Decision {
            cases: alloc::vec![
                DecisionCase {
                    condition: ValueRef::Derived(critical_failure),
                    result: ValueRef::Derived(minus_one),
                },
                DecisionCase {
                    condition: ValueRef::Derived(critical_active),
                    result: ValueRef::Derived(one),
                },
            ],
            fallback: ValueRef::Derived(zero),
        },
    )?;
    let has_natural_critical = add_derived(
        &mut builder,
        "internal_has_natural_critical",
        PureOperation::Compare {
            left: ValueRef::Derived(natural_critical),
            comparison: IntegerComparison::NotEqual,
            right: ValueRef::Derived(zero),
        },
    )?;

    let red_low = add_derived(
        &mut builder,
        "internal_red_uses_low_face_priority",
        PureOperation::Compare {
            left: ValueRef::Derived(red),
            comparison: IntegerComparison::LessOrEqual,
            right: ValueRef::Derived(three),
        },
    )?;
    let low_red_orientation = add_derived(
        &mut builder,
        "internal_orientation_black_white_gold",
        PureOperation::FirstMaximum {
            values: face_list,
            priority_indices: alloc::vec![2, 1, 0],
        },
    )?;
    let high_red_orientation = add_derived(
        &mut builder,
        "internal_orientation_gold_white_black",
        PureOperation::FirstMaximum {
            values: face_list,
            priority_indices: alloc::vec![0, 1, 2],
        },
    )?;
    let no_orientation = add_derived(
        &mut builder,
        "internal_no_orientation_for_natural_critical",
        PureOperation::FirstMaximum {
            values: face_list,
            priority_indices: Vec::new(),
        },
    )?;
    let orientation_role = add_derived(
        &mut builder,
        "orientation_role",
        PureOperation::Decision {
            cases: alloc::vec![
                DecisionCase {
                    condition: ValueRef::Derived(has_natural_critical),
                    result: ValueRef::Derived(no_orientation),
                },
                DecisionCase {
                    condition: ValueRef::Derived(red_low),
                    result: ValueRef::Derived(low_red_orientation),
                },
            ],
            fallback: ValueRef::Derived(high_red_orientation),
        },
    )?;

    let total_meets_td = add_derived(
        &mut builder,
        "internal_modified_total_meets_td",
        PureOperation::Compare {
            left: ValueRef::Derived(modified_total),
            comparison: IntegerComparison::GreaterOrEqual,
            right: ValueRef::Input(td),
        },
    )?;
    let ordinary_orientation = add_derived(
        &mut builder,
        "internal_orientation_role_or_zero",
        PureOperation::OptionalIntegerOr {
            value: ValueRef::Derived(orientation_role),
            fallback: ValueRef::Derived(zero),
        },
    )?;
    let role_gold = compare_derived(
        &mut builder,
        "internal_orientation_is_gold",
        ordinary_orientation,
        IntegerComparison::Equal,
        zero,
    )?;
    let role_white = compare_derived(
        &mut builder,
        "internal_orientation_is_white",
        ordinary_orientation,
        IntegerComparison::Equal,
        one,
    )?;
    let role_black = compare_derived(
        &mut builder,
        "internal_orientation_is_black",
        ordinary_orientation,
        IntegerComparison::Equal,
        two,
    )?;
    let total_below_td = add_derived(
        &mut builder,
        "internal_modified_total_below_td",
        PureOperation::BooleanNot {
            value: ValueRef::Derived(total_meets_td),
        },
    )?;
    let success_gold = and_derived(
        &mut builder,
        "internal_success_gold_orientation",
        total_meets_td,
        role_gold,
    )?;
    let success_white = and_derived(
        &mut builder,
        "internal_success_white_orientation",
        total_meets_td,
        role_white,
    )?;
    let success_black = and_derived(
        &mut builder,
        "internal_success_black_orientation",
        total_meets_td,
        role_black,
    )?;
    let failure_gold = and_derived(
        &mut builder,
        "internal_failure_gold_orientation",
        total_below_td,
        role_gold,
    )?;
    let failure_white = and_derived(
        &mut builder,
        "internal_failure_white_orientation",
        total_below_td,
        role_white,
    )?;
    let ordinary_tier = add_derived(
        &mut builder,
        "internal_ordinary_initial_tier",
        PureOperation::Decision {
            cases: alloc::vec![
                DecisionCase {
                    condition: ValueRef::Derived(success_gold),
                    result: ValueRef::Derived(seven),
                },
                DecisionCase {
                    condition: ValueRef::Derived(success_white),
                    result: ValueRef::Derived(six),
                },
                DecisionCase {
                    condition: ValueRef::Derived(success_black),
                    result: ValueRef::Derived(five),
                },
                DecisionCase {
                    condition: ValueRef::Derived(failure_gold),
                    result: ValueRef::Derived(four),
                },
                DecisionCase {
                    condition: ValueRef::Derived(failure_white),
                    result: ValueRef::Derived(three),
                },
            ],
            fallback: ValueRef::Derived(two),
        },
    )?;
    let natural_failure_event = compare_derived(
        &mut builder,
        "internal_natural_critical_failure_event",
        natural_critical,
        IntegerComparison::Equal,
        minus_one,
    )?;
    let natural_success_event = compare_derived(
        &mut builder,
        "internal_natural_critical_success_event",
        natural_critical,
        IntegerComparison::Equal,
        one,
    )?;
    let initial_tier = add_derived(
        &mut builder,
        "initial_tier",
        PureOperation::Decision {
            cases: alloc::vec![
                DecisionCase {
                    condition: ValueRef::Derived(natural_failure_event),
                    result: ValueRef::Derived(one),
                },
                DecisionCase {
                    condition: ValueRef::Derived(natural_success_event),
                    result: ValueRef::Derived(eight),
                },
            ],
            fallback: ValueRef::Derived(ordinary_tier),
        },
    )?;

    let independent_shift = add_derived(
        &mut builder,
        "independent_shift",
        PureOperation::Sum {
            values: ValueRef::Input(independent_shifts),
        },
    )?;
    let combined_shift = add_derived(
        &mut builder,
        "combined_shift",
        PureOperation::Add {
            left: ValueRef::Derived(advantage_shift),
            right: ValueRef::Derived(independent_shift),
        },
    )?;
    let limited_shift = add_derived(
        &mut builder,
        "limited_shift",
        PureOperation::ClampOptionalRange {
            value: ValueRef::Derived(combined_shift),
            range: ValueRef::Input(combined_shift_limit),
        },
    )?;
    let shifted_tier = add_derived(
        &mut builder,
        "internal_initial_tier_plus_limited_shift",
        PureOperation::Add {
            left: ValueRef::Derived(initial_tier),
            right: ValueRef::Derived(limited_shift),
        },
    )?;
    let final_tier = add_derived(
        &mut builder,
        "final_roller_tier",
        PureOperation::Clamp {
            value: ValueRef::Derived(shifted_tier),
            lower: ValueRef::Derived(one),
            upper: ValueRef::Derived(eight),
        },
    )?;
    let tier_index = add_derived(
        &mut builder,
        "tier_index",
        PureOperation::Subtract {
            left: ValueRef::Derived(final_tier),
            right: ValueRef::Derived(one),
        },
    )?;
    let harmful_effect_tier = add_derived(
        &mut builder,
        "harmful_effect_tier",
        PureOperation::Subtract {
            left: ValueRef::Derived(nine),
            right: ValueRef::Derived(final_tier),
        },
    )?;
    let harmful_effect_index = add_derived(
        &mut builder,
        "harmful_effect_index",
        PureOperation::Subtract {
            left: ValueRef::Derived(harmful_effect_tier),
            right: ValueRef::Derived(one),
        },
    )?;
    let final_is_critical_failure = compare_derived(
        &mut builder,
        "internal_final_tier_is_critical_failure",
        final_tier,
        IntegerComparison::Equal,
        one,
    )?;
    let final_is_critical_success = compare_derived(
        &mut builder,
        "internal_final_tier_is_critical_success",
        final_tier,
        IntegerComparison::Equal,
        eight,
    )?;
    let effective_critical_tier = add_derived(
        &mut builder,
        "effective_critical_tier",
        PureOperation::BooleanOr {
            left: ValueRef::Derived(final_is_critical_failure),
            right: ValueRef::Derived(final_is_critical_success),
        },
    )?;
    let final_success = add_derived(
        &mut builder,
        "final_success",
        PureOperation::Compare {
            left: ValueRef::Derived(final_tier),
            comparison: IntegerComparison::GreaterOrEqual,
            right: ValueRef::Derived(five),
        },
    )?;
    let applied_shift = add_derived(
        &mut builder,
        "applied_shift",
        PureOperation::Subtract {
            left: ValueRef::Derived(final_tier),
            right: ValueRef::Derived(initial_tier),
        },
    )?;

    let mut output_ids = Vec::new();
    output_ids
        .try_reserve_exact(STANDARD_OUTPUT_COUNT)
        .map_err(|_| ProfileError::AllocationFailed {
            collection: "standard profile output identifiers",
        })?;
    add_output(&mut builder, &mut output_ids, "faces", face_list)?;
    add_output(
        &mut builder,
        &mut output_ids,
        "gold",
        ValueRef::Derived(gold),
    )?;
    add_output(
        &mut builder,
        &mut output_ids,
        "white",
        ValueRef::Derived(white),
    )?;
    add_output(
        &mut builder,
        &mut output_ids,
        "black",
        ValueRef::Derived(black),
    )?;
    add_output(&mut builder, &mut output_ids, "red", ValueRef::Derived(red))?;
    add_output(&mut builder, &mut output_ids, "td", ValueRef::Input(td))?;
    add_output(
        &mut builder,
        &mut output_ids,
        "modifiers",
        ValueRef::Input(modifiers),
    )?;
    add_output(
        &mut builder,
        &mut output_ids,
        "advantage_sources",
        ValueRef::Input(advantage_sources),
    )?;
    add_output(
        &mut builder,
        &mut output_ids,
        "independent_shifts",
        ValueRef::Input(independent_shifts),
    )?;
    add_output(
        &mut builder,
        &mut output_ids,
        "natural_criticals_enabled",
        ValueRef::Input(natural_criticals_enabled),
    )?;
    add_output(
        &mut builder,
        &mut output_ids,
        "combined_shift_limit",
        ValueRef::Input(combined_shift_limit),
    )?;
    add_derived_output(&mut builder, &mut output_ids, "raw_total", raw_total)?;
    add_derived_output(&mut builder, &mut output_ids, "net_modifier", net_modifier)?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "raw_advantage",
        raw_advantage,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "advantage_state",
        advantage_state,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "advantage_modifier",
        advantage_modifier,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "advantage_shift",
        advantage_shift,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "total_modifier",
        total_modifier,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "modified_total",
        modified_total,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "matching_face",
        matching_face,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "natural_critical",
        natural_critical,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "orientation_role",
        orientation_role,
    )?;
    add_derived_output(&mut builder, &mut output_ids, "initial_tier", initial_tier)?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "independent_shift",
        independent_shift,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "combined_shift",
        combined_shift,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "limited_shift",
        limited_shift,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "applied_shift",
        applied_shift,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "final_roller_tier",
        final_tier,
    )?;
    add_derived_output(&mut builder, &mut output_ids, "tier_index", tier_index)?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "effective_critical_tier",
        effective_critical_tier,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "final_success",
        final_success,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "harmful_effect_tier",
        harmful_effect_tier,
    )?;
    add_derived_output(
        &mut builder,
        &mut output_ids,
        "harmful_effect_index",
        harmful_effect_index,
    )?;

    let output_ids: [OutputId; STANDARD_OUTPUT_COUNT] =
        output_ids
            .try_into()
            .map_err(|_| ProfileError::InvalidDefinition {
                reason: "standard output-slot mapping does not match the stable schema",
            })?;
    Ok(StandardProfile {
        profile: builder.build()?,
        output_ids,
    })
}

fn add_derived(
    builder: &mut ProfileBuilder,
    name: &'static str,
    operation: PureOperation,
) -> Result<DerivedId, ProfileError> {
    builder.add_derived(name, operation)
}

fn constant_after(
    builder: &mut ProfileBuilder,
    name: &'static str,
    previous: DerivedId,
    one: DerivedId,
) -> Result<DerivedId, ProfileError> {
    add_derived(
        builder,
        name,
        PureOperation::Add {
            left: ValueRef::Derived(previous),
            right: ValueRef::Derived(one),
        },
    )
}

fn compare_derived(
    builder: &mut ProfileBuilder,
    name: &'static str,
    left: DerivedId,
    comparison: IntegerComparison,
    right: DerivedId,
) -> Result<DerivedId, ProfileError> {
    add_derived(
        builder,
        name,
        PureOperation::Compare {
            left: ValueRef::Derived(left),
            comparison,
            right: ValueRef::Derived(right),
        },
    )
}

fn and_derived(
    builder: &mut ProfileBuilder,
    name: &'static str,
    left: DerivedId,
    right: DerivedId,
) -> Result<DerivedId, ProfileError> {
    add_derived(
        builder,
        name,
        PureOperation::BooleanAnd {
            left: ValueRef::Derived(left),
            right: ValueRef::Derived(right),
        },
    )
}

fn add_output(
    builder: &mut ProfileBuilder,
    output_ids: &mut Vec<OutputId>,
    name: &'static str,
    source: ValueRef,
) -> Result<(), ProfileError> {
    output_ids.push(builder.add_output(name, source)?);
    Ok(())
}

fn add_derived_output(
    builder: &mut ProfileBuilder,
    output_ids: &mut Vec<OutputId>,
    name: &'static str,
    value: DerivedId,
) -> Result<(), ProfileError> {
    add_output(builder, output_ids, name, ValueRef::Derived(value))
}
