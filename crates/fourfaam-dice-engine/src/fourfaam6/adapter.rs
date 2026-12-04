//! Ergonomic typed 4Faam6 entry points over the canonical standard FDN profile.

use alloc::vec::Vec;
use core::convert::TryFrom;
use core::fmt;

use crate::budget::BudgetUsage;
use crate::exact::{ExactError, ExactRational};
use crate::fdn::profile::{
    self, InputValue, IntegerRange, PreflightLimits, ProfileError, ProfileEvaluation,
    ProfileIdentity, ProfileSamplingError, ProfileValue, SampleBinding,
};
use crate::fdn::{EvaluationConfig, EvaluationTrace, TraceUsage};
#[cfg(all(feature = "expressions", feature = "probability"))]
use crate::probability::ProbabilityError;
#[cfg(all(feature = "expressions", feature = "probability"))]
use crate::probability::budget::ProbabilityTracker;
#[cfg(all(feature = "expressions", feature = "probability"))]
use crate::probability::memory::{MemoryOwner, MemorySlot};
use crate::rng::RawU64Rng;

use super::outcomes::{OutcomePercentages, OutcomeTable};
use super::standard::{MAX_SOURCE_VALUES_PER_LIST, StandardOutput, StandardProfile};

/// Which ordered application-owned source list exceeded its bounded profile
/// input length.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceListRole {
    /// Ordinary additive modifiers.
    Modifiers,
    /// Eligible advantage/disadvantage sources.
    AdvantageSources,
    /// Independent tier shifts.
    IndependentShifts,
}

/// A statically invalid typed option list. This check is repeated before any
/// adapter allocation or RNG use, even though list setters are infallible.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OptionsError {
    /// One source list exceeds the bundled profile's maximum length.
    TooManySourceValues {
        /// The ordered list that exceeded its limit.
        role: SourceListRole,
        /// Maximum permitted number of entries.
        maximum: usize,
        /// Supplied number of entries.
        actual: usize,
    },
    /// The fixed profile limit could not be represented by this target's `usize`.
    LimitNotRepresentable,
    /// A range validated by the public constructor became inverted internally.
    InvalidStoredShiftRange,
}

impl fmt::Display for OptionsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManySourceValues {
                role,
                maximum,
                actual,
            } => write!(
                formatter,
                "{role:?} contains {actual} values, above the maximum {maximum}"
            ),
            Self::LimitNotRepresentable => {
                formatter.write_str("profile source limit does not fit usize")
            }
            Self::InvalidStoredShiftRange => {
                formatter.write_str("validated shift range became inverted")
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for OptionsError {}

/// Failure while constructing a validated optional combined-shift range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShiftLimitError {
    /// A symmetric maximum must be nonnegative.
    NegativeSymmetricMaximum { maximum: i64 },
    /// The asymmetric inclusive range is inverted.
    InvertedRange { lower: i64, upper: i64 },
    /// The asymmetric inclusive range must contain zero.
    RangeExcludesZero { lower: i64, upper: i64 },
}

impl fmt::Display for ShiftLimitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NegativeSymmetricMaximum { maximum } => {
                write!(formatter, "symmetric shift maximum {maximum} is negative")
            }
            Self::InvertedRange { lower, upper } => {
                write!(formatter, "shift range {lower}..={upper} is inverted")
            }
            Self::RangeExcludesZero { lower, upper } => {
                write!(formatter, "shift range {lower}..={upper} excludes zero")
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for ShiftLimitError {}

/// A validated optional inclusive combined shift cap.
///
/// Both constructors validate before any roll can be requested. A symmetric
/// limit of zero is valid, and every asymmetric limit contains zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CombinedShiftLimit {
    lower: i64,
    upper: i64,
    symmetric_maximum: Option<i64>,
}

impl CombinedShiftLimit {
    /// Construct the inclusive symmetric range `-maximum..=maximum`.
    pub const fn symmetric(maximum: i64) -> Result<Self, ShiftLimitError> {
        if maximum < 0 {
            return Err(ShiftLimitError::NegativeSymmetricMaximum { maximum });
        }
        Ok(Self {
            lower: -maximum,
            upper: maximum,
            symmetric_maximum: Some(maximum),
        })
    }

    /// Construct an inclusive asymmetric range that is ordered and contains
    /// zero, for example `-1..=3`.
    pub const fn asymmetric(lower: i64, upper: i64) -> Result<Self, ShiftLimitError> {
        if lower > upper {
            return Err(ShiftLimitError::InvertedRange { lower, upper });
        }
        if lower > 0 || upper < 0 {
            return Err(ShiftLimitError::RangeExcludesZero { lower, upper });
        }
        Ok(Self {
            lower,
            upper,
            symmetric_maximum: None,
        })
    }

    /// Inclusive lower bound.
    #[must_use]
    pub const fn lower(self) -> i64 {
        self.lower
    }

    /// Inclusive upper bound.
    #[must_use]
    pub const fn upper(self) -> i64 {
        self.upper
    }

    /// Return the symmetric maximum for a symmetric limit, including zero.
    #[must_use]
    pub const fn symmetric_maximum(self) -> Option<i64> {
        self.symmetric_maximum
    }

    fn profile_range(self) -> Result<IntegerRange, FourFaam6Error> {
        // Every stored range was validated at construction and i64 widens
        // exactly to the generic profile's signed i128 range.
        IntegerRange::new(i128::from(self.lower), i128::from(self.upper)).ok_or(
            FourFaam6Error::Options(OptionsError::InvalidStoredShiftRange),
        )
    }
}

/// Required input and optional standard-profile configuration for one
/// resolution. Source lists are borrowed, ordered signed `i64` values; each is
/// bounded to 256 entries before the adapter allocates its widened `i128`
/// profile binding.
#[derive(Clone, Copy, Debug)]
pub struct FourFaam6Options<'a> {
    target_difficulty: i64,
    modifiers: &'a [i64],
    advantage_sources: &'a [i64],
    independent_shifts: &'a [i64],
    natural_criticals_enabled: bool,
    combined_shift_limit: Option<CombinedShiftLimit>,
}

impl<'a> FourFaam6Options<'a> {
    /// Start with the required target difficulty. The standard defaults are
    /// empty source lists, natural criticals enabled, and an unlimited shift.
    #[must_use]
    pub const fn new(target_difficulty: i64) -> Self {
        Self {
            target_difficulty,
            modifiers: &[],
            advantage_sources: &[],
            independent_shifts: &[],
            natural_criticals_enabled: true,
            combined_shift_limit: None,
        }
    }

    /// Supply ordinary additive modifiers in their stable input order.
    #[must_use]
    pub const fn with_modifiers(mut self, values: &'a [i64]) -> Self {
        self.modifiers = values;
        self
    }

    /// Supply eligible advantage/disadvantage sources in input order.
    #[must_use]
    pub const fn with_advantage_sources(mut self, values: &'a [i64]) -> Self {
        self.advantage_sources = values;
        self
    }

    /// Supply independent tier-shift sources in input order.
    #[must_use]
    pub const fn with_independent_shifts(mut self, values: &'a [i64]) -> Self {
        self.independent_shifts = values;
        self
    }

    /// Set the natural-critical policy. It defaults to `true`.
    #[must_use]
    pub const fn with_natural_criticals_enabled(mut self, enabled: bool) -> Self {
        self.natural_criticals_enabled = enabled;
        self
    }

    /// Set the optional validated combined shift cap. It defaults to unlimited.
    #[must_use]
    pub const fn with_combined_shift_limit(mut self, limit: Option<CombinedShiftLimit>) -> Self {
        self.combined_shift_limit = limit;
        self
    }

    /// Required target difficulty.
    #[must_use]
    pub const fn target_difficulty(self) -> i64 {
        self.target_difficulty
    }

    /// Ordinary modifiers, preserving caller order.
    #[must_use]
    pub const fn modifiers(self) -> &'a [i64] {
        self.modifiers
    }

    /// Eligible advantage/disadvantage sources, preserving caller order.
    #[must_use]
    pub const fn advantage_sources(self) -> &'a [i64] {
        self.advantage_sources
    }

    /// Independent tier shifts, preserving caller order.
    #[must_use]
    pub const fn independent_shifts(self) -> &'a [i64] {
        self.independent_shifts
    }

    /// Natural-critical policy.
    #[must_use]
    pub const fn natural_criticals_enabled(self) -> bool {
        self.natural_criticals_enabled
    }

    /// Validated optional inclusive combined-shift cap.
    #[must_use]
    pub const fn combined_shift_limit(self) -> Option<CombinedShiftLimit> {
        self.combined_shift_limit
    }
}

/// Named sequence roles for the ordered raw `[Gold, White, Black, Red]` faces.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FourFaam6Faces {
    /// Gold / positive-orientation face.
    pub gold: u8,
    /// White / neutral-orientation face.
    pub white: u8,
    /// Black / negative-orientation face.
    pub black: u8,
    /// Red / tie-priority face; never an orientation candidate.
    pub red: u8,
}

impl FourFaam6Faces {
    /// Return the face for a named die role.
    #[must_use]
    pub const fn get(self, role: FaceRole) -> u8 {
        match role {
            FaceRole::Gold => self.gold,
            FaceRole::White => self.white,
            FaceRole::Black => self.black,
            FaceRole::Red => self.red,
        }
    }

    /// Return the fixed sample order `[Gold, White, Black, Red]`.
    #[must_use]
    pub const fn ordered(self) -> [u8; 4] {
        [self.gold, self.white, self.black, self.red]
    }
}

/// Named role in the fixed 4d6 sample declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum FaceRole {
    /// Gold / positive-orientation role.
    Gold,
    /// White / neutral-orientation role.
    White,
    /// Black / negative-orientation role.
    Black,
    /// Red tie-priority role.
    Red,
}

/// Five-state capped advantage/disadvantage state from -2 through +2.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum AdvantageState {
    /// Double disadvantage.
    DoubleDisadvantage,
    /// Disadvantage.
    Disadvantage,
    /// Neither advantage nor disadvantage.
    Normal,
    /// Advantage.
    Advantage,
    /// Double advantage.
    DoubleAdvantage,
}

impl AdvantageState {
    /// Signed capped state (`-2..=2`).
    #[must_use]
    pub const fn value(self) -> i8 {
        match self {
            Self::DoubleDisadvantage => -2,
            Self::Disadvantage => -1,
            Self::Normal => 0,
            Self::Advantage => 1,
            Self::DoubleAdvantage => 2,
        }
    }

    fn from_profile(value: i128, output: StandardOutput) -> Result<Self, FourFaam6Error> {
        match value {
            -2 => Ok(Self::DoubleDisadvantage),
            -1 => Ok(Self::Disadvantage),
            0 => Ok(Self::Normal),
            1 => Ok(Self::Advantage),
            2 => Ok(Self::DoubleAdvantage),
            _ => Err(output_value_error(
                output,
                "advantage state is outside -2..=2",
            )),
        }
    }
}

/// Natural critical result from the profile. `None` includes disabled natural
/// criticals even when a matching face remains available diagnostically.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum NaturalCriticalEvent {
    /// No active natural critical event.
    None,
    /// Active natural critical failure.
    Failure,
    /// Active natural critical success.
    Success,
}

/// Named 4Faam6 outcome at a one-based roller or compatibility tier.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Outcome {
    /// Critical failure.
    CriticalFailure,
    /// Negative failure.
    NegativeFailure,
    /// Neutral failure.
    NeutralFailure,
    /// Positive failure.
    PositiveFailure,
    /// Negative success.
    NegativeSuccess,
    /// Neutral success.
    NeutralSuccess,
    /// Positive success.
    PositiveSuccess,
    /// Critical success.
    CriticalSuccess,
}

/// One-based 4Faam6 tier. Its variant identifies the tier outcome.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum RollerTier {
    /// Tier 1, critical failure.
    CriticalFailure,
    /// Tier 2, negative failure.
    NegativeFailure,
    /// Tier 3, neutral failure.
    NeutralFailure,
    /// Tier 4, positive failure.
    PositiveFailure,
    /// Tier 5, negative success.
    NegativeSuccess,
    /// Tier 6, neutral success.
    NeutralSuccess,
    /// Tier 7, positive success.
    PositiveSuccess,
    /// Tier 8, critical success.
    CriticalSuccess,
}

impl RollerTier {
    /// One-based numeric tier (`1..=8`).
    #[must_use]
    pub const fn number(self) -> u8 {
        match self {
            Self::CriticalFailure => 1,
            Self::NegativeFailure => 2,
            Self::NeutralFailure => 3,
            Self::PositiveFailure => 4,
            Self::NegativeSuccess => 5,
            Self::NeutralSuccess => 6,
            Self::PositiveSuccess => 7,
            Self::CriticalSuccess => 8,
        }
    }

    /// Zero-based index for eight-entry tier data (`0..=7`).
    #[must_use]
    pub const fn index(self) -> TierIndex {
        TierIndex(self.number() - 1)
    }

    /// Typed outcome label for this tier.
    #[must_use]
    pub const fn outcome(self) -> Outcome {
        match self {
            Self::CriticalFailure => Outcome::CriticalFailure,
            Self::NegativeFailure => Outcome::NegativeFailure,
            Self::NeutralFailure => Outcome::NeutralFailure,
            Self::PositiveFailure => Outcome::PositiveFailure,
            Self::NegativeSuccess => Outcome::NegativeSuccess,
            Self::NeutralSuccess => Outcome::NeutralSuccess,
            Self::PositiveSuccess => Outcome::PositiveSuccess,
            Self::CriticalSuccess => Outcome::CriticalSuccess,
        }
    }

    fn from_profile(value: i128, output: StandardOutput) -> Result<Self, FourFaam6Error> {
        match value {
            1 => Ok(Self::CriticalFailure),
            2 => Ok(Self::NegativeFailure),
            3 => Ok(Self::NeutralFailure),
            4 => Ok(Self::PositiveFailure),
            5 => Ok(Self::NegativeSuccess),
            6 => Ok(Self::NeutralSuccess),
            7 => Ok(Self::PositiveSuccess),
            8 => Ok(Self::CriticalSuccess),
            _ => Err(output_value_error(output, "tier is outside 1..=8")),
        }
    }
}

/// Zero-based index for the eight roller/effect tiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TierIndex(u8);

impl TierIndex {
    /// Construct a tier index only when `index` is in the valid range `0..=7`.
    #[must_use]
    pub const fn new(index: u8) -> Option<Self> {
        if index <= 7 { Some(Self(index)) } else { None }
    }

    /// Return the zero-based index (`0..=7`).
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self.0
    }

    /// Return the index as a collection position.
    #[must_use]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }

    fn from_profile(value: i128, output: StandardOutput) -> Result<Self, FourFaam6Error> {
        match value {
            0..=7 => Ok(Self(value as u8)),
            _ => Err(output_value_error(output, "tier index is outside 0..=7")),
        }
    }
}

/// Typed adapter failure. Profile and sampler failures preserve their
/// structured canonical causes; output errors indicate an internal mismatch
/// between this translation layer and the bundled standard schema.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FourFaam6Error {
    /// A source list exceeded its static profile bound.
    Options(OptionsError),
    /// Generic FDN option preflight or manual binding/evaluation rejected data.
    Profile(ProfileError),
    /// Canonical ordered FDN sampling failed.
    Sampling(ProfileSamplingError),
    /// A generic output did not match the typed standard-profile schema.
    OutputInvariant {
        /// The stable standard output which failed translation.
        output: StandardOutput,
        /// Static invariant explanation.
        reason: &'static str,
    },
}

impl fmt::Display for FourFaam6Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Options(error) => error.fmt(formatter),
            Self::Profile(error) => error.fmt(formatter),
            Self::Sampling(error) => error.fmt(formatter),
            Self::OutputInvariant { output, reason } => {
                write!(
                    formatter,
                    "typed 4Faam6 output {output:?} is invalid: {reason}"
                )
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for FourFaam6Error {}

/// Typed result of sampled or manually supplied 4Faam6 faces.
///
/// Numeric derived values are signed `i128` because they represent the common
/// profile evaluator's checked facts. The typed input API is signed `i64`.
#[derive(Debug)]
pub struct FourFaam6Result<'a, 'p> {
    /// Ordered sample faces with named roles.
    pub faces: FourFaam6Faces,
    /// Required supplied target difficulty.
    pub target_difficulty: i64,
    /// Supplied ordinary modifiers in caller order.
    pub modifiers: &'a [i64],
    /// Supplied eligible advantage sources in caller order.
    pub advantage_sources: &'a [i64],
    /// Supplied independent tier shifts in caller order.
    pub independent_shifts: &'a [i64],
    /// Supplied natural-critical policy.
    pub natural_criticals_enabled: bool,
    /// Supplied validated combined shift cap (`None` is unlimited).
    pub combined_shift_limit: Option<CombinedShiftLimit>,
    /// FDN profile identity and version used for this result.
    pub profile_identity: &'p ProfileIdentity,
    /// Sum of all four ordered faces.
    pub raw_total: i128,
    /// Sum of ordinary modifiers.
    pub net_modifier: i128,
    /// Uncapped sum of eligible advantage sources.
    pub raw_advantage: i128,
    /// Capped five-state advantage/disadvantage.
    pub advantage_state: AdvantageState,
    /// Additive advantage modifier (`-2`, `0`, or `2`).
    pub advantage_modifier: i128,
    /// Double-state tier shift (`-1`, `0`, or `1`).
    pub advantage_shift: i128,
    /// Ordinary plus additive advantage modifier.
    pub total_modifier: i128,
    /// Raw face sum plus total modifier.
    pub modified_total: i128,
    /// Face occurring at least three times, retained even if policy disables
    /// natural criticals.
    pub matching_face: Option<u8>,
    /// Natural event, distinct from an effective final critical tier.
    pub natural_critical_event: NaturalCriticalEvent,
    /// Ordinary orientation selected by the profile, or none for an active
    /// natural critical.
    pub orientation: Option<FaceRole>,
    /// One-based tier before combined shifts.
    pub initial_tier: RollerTier,
    /// Sum of independent tier-shift sources.
    pub independent_shift: i128,
    /// Advantage shift plus independent shifts, before optional cap.
    pub combined_shift: i128,
    /// Combined shift after optional inclusive cap.
    pub limited_shift: i128,
    /// Actual final-tier displacement after the final tier clamp.
    pub applied_shift: i128,
    /// Final one-based roller tier.
    pub final_roller_tier: RollerTier,
    /// Final zero-based roller-tier index.
    pub tier_index: TierIndex,
    /// Whether final tier is effective critical failure or success.
    pub effective_critical_tier: bool,
    /// Whether final roller tier is success (`tier >= 5`).
    pub final_success: bool,
    /// Standard compatibility inversion for effect-perspective tables.
    pub compatibility_effect_tier: RollerTier,
    /// Zero-based compatibility effect index.
    pub compatibility_effect_index: TierIndex,
    sampled: Option<profile::ProfileSampled<'p>>,
}

impl FourFaam6Result<'_, '_> {
    /// Zero-based index of the initial roller tier.
    #[must_use]
    pub const fn initial_tier_index(&self) -> TierIndex {
        self.initial_tier.index()
    }

    /// Typed 4Faam6 outcome corresponding to the final roller tier.
    #[must_use]
    pub const fn outcome(&self) -> Outcome {
        self.final_roller_tier.outcome()
    }

    /// Borrow the table entry selected by this result's final roller tier.
    ///
    /// This is the intended lookup for direct tables, save-percentage tables,
    /// and roller-perspective consequence tables. In particular, custom save
    /// tables use the final roller index here and are not compatibility-inverted.
    #[must_use]
    pub fn table_entry<'t, T>(&self, table: &'t OutcomeTable<T>) -> &'t T {
        table.get_index(self.tier_index)
    }

    /// Borrow an explicitly effect-perspective consequence row using the
    /// original compatibility inversion (`9 - final roller tier`).
    ///
    /// Opt in only when the table itself is authored in effect-tier order. Do
    /// not use this for direct or saving-throw percentage tables: both of those
    /// are indexed by final roller tier through [`Self::table_entry`].
    #[must_use]
    pub fn compatibility_effect_entry<'t, T>(&self, table: &'t OutcomeTable<T>) -> &'t T {
        table.get_index(self.compatibility_effect_index)
    }

    /// Direct-effect percentage selected by the final roller tier.
    #[must_use]
    pub fn direct_percentage(&self, percentages: &OutcomePercentages) -> i128 {
        *self.table_entry(percentages.direct())
    }

    /// Saving-throw percentage selected by the final roller tier, without a
    /// second tier inversion.
    #[must_use]
    pub fn saving_throw_percentage(&self, percentages: &OutcomePercentages) -> i128 {
        *self.table_entry(percentages.saving_throw())
    }

    /// Exactly scale `amount` by the selected direct-effect percentage.
    ///
    /// The returned rational is unrounded. If integer magnitude is required,
    /// the caller chooses when to call [`ExactRational::round`] and may reuse
    /// [`crate::exact::FOURFAAM6_ROUNDING_CONFIG`] for standard 4Faam6 rounding.
    /// No mitigation or minimum effect is applied here.
    pub fn scale_direct(
        &self,
        amount: ExactRational,
        percentages: &OutcomePercentages,
    ) -> Result<ExactRational, ExactError> {
        percentages
            .direct()
            .checked_scale_index(amount, self.tier_index)
    }

    /// Exactly scale `amount` by the selected saving-throw percentage using
    /// the final roller tier index, without applying compatibility inversion.
    ///
    /// The returned rational is unrounded. If integer magnitude is required,
    /// the caller chooses when to call [`ExactRational::round`] and may reuse
    /// [`crate::exact::FOURFAAM6_ROUNDING_CONFIG`] for standard 4Faam6 rounding.
    /// No mitigation or minimum effect is applied here.
    pub fn scale_saving_throw(
        &self,
        amount: ExactRational,
        percentages: &OutcomePercentages,
    ) -> Result<ExactRational, ExactError> {
        percentages
            .saving_throw()
            .checked_scale_index(amount, self.tier_index)
    }

    /// Original canonical FDN trace for sampled results; `None` for manual
    /// resolutions because no random expression was evaluated.
    #[must_use]
    pub fn trace(&self) -> Option<&EvaluationTrace> {
        self.sampled
            .as_ref()
            .and_then(|sampled| sampled.traces().first())
    }

    /// Raw G/W/B/R values retained by the sampler, or `None` for manual input.
    #[must_use]
    pub fn sampled_raw_faces(&self) -> Option<&[i128]> {
        self.sampled
            .as_ref()
            .and_then(|sampled| sampled.raw_values_for(0))
    }

    /// Cumulative shared sampling work/draw/raw-call budget, or `None` for a
    /// manual resolution that made no sampling call.
    #[must_use]
    pub const fn sampling_budget_usage(&self) -> Option<BudgetUsage> {
        match &self.sampled {
            Some(sampled) => Some(sampled.budget_usage()),
            None => None,
        }
    }

    /// Cumulative retained trace-storage usage, or `None` for manual input.
    #[must_use]
    pub const fn sampling_trace_usage(&self) -> Option<TraceUsage> {
        match &self.sampled {
            Some(sampled) => Some(sampled.trace_usage()),
            None => None,
        }
    }

    /// Borrow the complete generic sampling result for replay diagnostics and
    /// future consumers that need raw traces, budgets, or bindings.
    #[must_use]
    pub const fn profile_sample(&self) -> Option<&profile::ProfileSampled<'_>> {
        self.sampled.as_ref()
    }
}

impl StandardProfile {
    /// Sample the bundled `4d6` expression exactly once and resolve it through
    /// the pure standard-profile evaluator using default FDN sampling config.
    pub fn roll<'a, 'p, R: RawU64Rng + ?Sized>(
        &'p self,
        options: FourFaam6Options<'a>,
        rng: &mut R,
    ) -> Result<FourFaam6Result<'a, 'p>, FourFaam6Error> {
        self.roll_with_config(options, rng, EvaluationConfig::default())
    }

    /// Configurable explicit-RNG sampled resolution. Typed options are checked
    /// and widened, and standard profile preflight completes, before the first
    /// raw RNG call. FDN runtime failures follow the canonical BYOR no-rollback
    /// contract.
    pub fn roll_with_config<'a, 'p, R: RawU64Rng + ?Sized>(
        &'p self,
        options: FourFaam6Options<'a>,
        rng: &mut R,
        config: EvaluationConfig,
    ) -> Result<FourFaam6Result<'a, 'p>, FourFaam6Error> {
        let prepared = PreparedInputs::new(options)?;
        let inputs = prepared.input_values(options)?;
        let (sampled, facts, profile_identity) = {
            let preflight = self
                .preflight(&inputs, PreflightLimits::default())
                .map_err(FourFaam6Error::Profile)?;

            let sampled =
                profile::sample(&preflight, rng, config).map_err(FourFaam6Error::Sampling)?;
            let bindings = sampled
                .bindings(&preflight)
                .map_err(FourFaam6Error::Sampling)?;
            let evaluation = preflight
                .reborrow()
                .evaluate(&bindings)
                .map_err(FourFaam6Error::Profile)?;
            let facts = map_outputs(self, &evaluation, options)?;
            let profile_identity = evaluation.profile().identity();

            // The returned facts own their values or refer to the caller's i64
            // slices, so all borrows into prepared/sample data end with this scope.
            (sampled, facts, profile_identity)
        };
        Ok(facts.into_result(options, profile_identity, Some(sampled)))
    }

    /// Resolve explicit ordered raw `[Gold, White, Black, Red]` faces without
    /// an RNG. The same standard preflight and generic pure profile evaluator
    /// are used as on the sampled path; face membership is validated there.
    pub fn resolve<'a, 'p>(
        &'p self,
        faces: [u8; 4],
        options: FourFaam6Options<'a>,
    ) -> Result<FourFaam6Result<'a, 'p>, FourFaam6Error> {
        let prepared = PreparedInputs::new(options)?;
        let inputs = prepared.input_values(options)?;
        let preflight = self
            .preflight(&inputs, PreflightLimits::default())
            .map_err(FourFaam6Error::Profile)?;

        let widened_faces = faces.map(i128::from);
        let bindings = [SampleBinding::new(&widened_faces)];
        let evaluation = preflight
            .evaluate(&bindings)
            .map_err(FourFaam6Error::Profile)?;
        let facts = map_outputs(self, &evaluation, options)?;
        let profile_identity = evaluation.profile().identity();

        drop(evaluation);
        Ok(facts.into_result(options, profile_identity, None))
    }
}

pub(crate) struct PreparedInputs {
    modifiers: Vec<i128>,
    advantage_sources: Vec<i128>,
    independent_shifts: Vec<i128>,
}

impl PreparedInputs {
    fn new(options: FourFaam6Options<'_>) -> Result<Self, FourFaam6Error> {
        // Check every list before reserving any converted input storage.
        validate_source_lists(options)?;
        Ok(Self {
            modifiers: widen_values(options.modifiers, "ordinary modifier values")?,
            advantage_sources: widen_values(options.advantage_sources, "advantage source values")?,
            independent_shifts: widen_values(
                options.independent_shifts,
                "independent tier-shift values",
            )?,
        })
    }

    #[cfg(all(feature = "expressions", feature = "probability"))]
    pub(crate) fn new_probability(
        options: FourFaam6Options<'_>,
        owner: &mut MemoryOwner,
        tracker: &mut ProbabilityTracker<'_>,
    ) -> Result<Self, ProbabilityError> {
        // Validate all source lengths before the first converted-input reserve,
        // matching the typed roll path's option-error precedence.
        probability_step(tracker)?;
        let maximum = source_list_maximum().map_err(ProbabilityError::FourFaam6)?;
        probability_step(tracker)?;
        check_source_length(SourceListRole::Modifiers, options.modifiers, maximum)
            .map_err(ProbabilityError::FourFaam6)?;
        probability_step(tracker)?;
        check_source_length(
            SourceListRole::AdvantageSources,
            options.advantage_sources,
            maximum,
        )
        .map_err(ProbabilityError::FourFaam6)?;
        probability_step(tracker)?;
        check_source_length(
            SourceListRole::IndependentShifts,
            options.independent_shifts,
            maximum,
        )
        .map_err(ProbabilityError::FourFaam6)?;

        let mut prepared = Self {
            modifiers: Vec::new(),
            advantage_sources: Vec::new(),
            independent_shifts: Vec::new(),
        };
        widen_values_probability(
            options.modifiers,
            &mut prepared.modifiers,
            MemorySlot::FourFaam6Modifiers,
            "ordinary modifier values",
            owner,
            tracker,
        )?;
        widen_values_probability(
            options.advantage_sources,
            &mut prepared.advantage_sources,
            MemorySlot::FourFaam6AdvantageSources,
            "advantage source values",
            owner,
            tracker,
        )?;
        widen_values_probability(
            options.independent_shifts,
            &mut prepared.independent_shifts,
            MemorySlot::FourFaam6IndependentShifts,
            "independent tier-shift values",
            owner,
            tracker,
        )?;
        Ok(prepared)
    }

    pub(crate) fn input_values<'a>(
        &'a self,
        options: FourFaam6Options<'_>,
    ) -> Result<[InputValue<'a>; 6], FourFaam6Error> {
        Ok([
            InputValue::Integer(i128::from(options.target_difficulty)),
            InputValue::IntegerList(&self.modifiers),
            InputValue::IntegerList(&self.advantage_sources),
            InputValue::IntegerList(&self.independent_shifts),
            InputValue::Boolean(options.natural_criticals_enabled),
            InputValue::OptionalIntegerRange(
                options
                    .combined_shift_limit
                    .map(CombinedShiftLimit::profile_range)
                    .transpose()?,
            ),
        ])
    }
}

fn source_list_maximum() -> Result<usize, FourFaam6Error> {
    usize::try_from(MAX_SOURCE_VALUES_PER_LIST)
        .map_err(|_| FourFaam6Error::Options(OptionsError::LimitNotRepresentable))
}

fn validate_source_lists(options: FourFaam6Options<'_>) -> Result<(), FourFaam6Error> {
    let maximum = source_list_maximum()?;
    check_source_length(SourceListRole::Modifiers, options.modifiers, maximum)?;
    check_source_length(
        SourceListRole::AdvantageSources,
        options.advantage_sources,
        maximum,
    )?;
    check_source_length(
        SourceListRole::IndependentShifts,
        options.independent_shifts,
        maximum,
    )
}

fn check_source_length(
    role: SourceListRole,
    values: &[i64],
    maximum: usize,
) -> Result<(), FourFaam6Error> {
    if values.len() > maximum {
        return Err(FourFaam6Error::Options(OptionsError::TooManySourceValues {
            role,
            maximum,
            actual: values.len(),
        }));
    }
    Ok(())
}

fn widen_values(values: &[i64], collection: &'static str) -> Result<Vec<i128>, FourFaam6Error> {
    let mut widened = Vec::new();
    widened
        .try_reserve_exact(values.len())
        .map_err(|_| FourFaam6Error::Profile(ProfileError::AllocationFailed { collection }))?;
    widened.extend(values.iter().copied().map(widen_value));
    Ok(widened)
}

fn widen_value(value: i64) -> i128 {
    i128::from(value)
}

#[cfg(all(feature = "expressions", feature = "probability"))]
fn widen_values_probability(
    values: &[i64],
    widened: &mut Vec<i128>,
    slot: MemorySlot,
    collection: &'static str,
    owner: &mut MemoryOwner,
    tracker: &mut ProbabilityTracker<'_>,
) -> Result<(), ProbabilityError> {
    owner.reserve_vec(slot, widened, values.len(), collection, tracker)?;
    for value in values {
        probability_step(tracker)?;
        widened.push(widen_value(*value));
    }
    Ok(())
}

#[cfg(all(feature = "expressions", feature = "probability"))]
fn probability_step(tracker: &mut ProbabilityTracker<'_>) -> Result<(), ProbabilityError> {
    tracker.checkpoint()?;
    tracker.charge_operations(1)
}

/// Shared typed interpretation of the three integer codes projected by exact
/// 4Faam6 statistics. The canonical profile remains the only rules evaluator.
#[cfg(all(feature = "expressions", feature = "probability"))]
pub(crate) fn interpret_probability_codes(
    natural_critical: i128,
    initial_tier: i128,
    final_roller_tier: i128,
) -> Result<(NaturalCriticalEvent, RollerTier, RollerTier), FourFaam6Error> {
    Ok((
        natural_critical_from_profile(natural_critical, StandardOutput::NaturalCritical)?,
        RollerTier::from_profile(initial_tier, StandardOutput::InitialTier)?,
        RollerTier::from_profile(final_roller_tier, StandardOutput::FinalRollerTier)?,
    ))
}

struct MappedFacts {
    faces: FourFaam6Faces,
    target_difficulty: i64,
    raw_total: i128,
    net_modifier: i128,
    raw_advantage: i128,
    advantage_state: AdvantageState,
    advantage_modifier: i128,
    advantage_shift: i128,
    total_modifier: i128,
    modified_total: i128,
    matching_face: Option<u8>,
    natural_critical_event: NaturalCriticalEvent,
    orientation: Option<FaceRole>,
    initial_tier: RollerTier,
    independent_shift: i128,
    combined_shift: i128,
    limited_shift: i128,
    applied_shift: i128,
    final_roller_tier: RollerTier,
    tier_index: TierIndex,
    effective_critical_tier: bool,
    final_success: bool,
    compatibility_effect_tier: RollerTier,
    compatibility_effect_index: TierIndex,
    combined_shift_limit: Option<CombinedShiftLimit>,
}

impl MappedFacts {
    fn into_result<'a, 'p>(
        self,
        options: FourFaam6Options<'a>,
        profile_identity: &'p ProfileIdentity,
        sampled: Option<profile::ProfileSampled<'p>>,
    ) -> FourFaam6Result<'a, 'p> {
        FourFaam6Result {
            faces: self.faces,
            target_difficulty: self.target_difficulty,
            modifiers: options.modifiers,
            advantage_sources: options.advantage_sources,
            independent_shifts: options.independent_shifts,
            natural_criticals_enabled: options.natural_criticals_enabled,
            combined_shift_limit: self.combined_shift_limit,
            profile_identity,
            raw_total: self.raw_total,
            net_modifier: self.net_modifier,
            raw_advantage: self.raw_advantage,
            advantage_state: self.advantage_state,
            advantage_modifier: self.advantage_modifier,
            advantage_shift: self.advantage_shift,
            total_modifier: self.total_modifier,
            modified_total: self.modified_total,
            matching_face: self.matching_face,
            natural_critical_event: self.natural_critical_event,
            orientation: self.orientation,
            initial_tier: self.initial_tier,
            independent_shift: self.independent_shift,
            combined_shift: self.combined_shift,
            limited_shift: self.limited_shift,
            applied_shift: self.applied_shift,
            final_roller_tier: self.final_roller_tier,
            tier_index: self.tier_index,
            effective_critical_tier: self.effective_critical_tier,
            final_success: self.final_success,
            compatibility_effect_tier: self.compatibility_effect_tier,
            compatibility_effect_index: self.compatibility_effect_index,
            sampled,
        }
    }
}

fn map_outputs(
    standard: &StandardProfile,
    evaluation: &ProfileEvaluation<'_, '_>,
    options: FourFaam6Options<'_>,
) -> Result<MappedFacts, FourFaam6Error> {
    let outputs = OutputReader {
        standard,
        evaluation,
    };
    let ordered_faces = outputs.integer_list(StandardOutput::Faces)?;
    if ordered_faces.len() != 4 {
        return Err(output_value_error(
            StandardOutput::Faces,
            "sample must contain exactly four ordered faces",
        ));
    }
    let face_values = [
        face_from_profile(ordered_faces[0], StandardOutput::Faces)?,
        face_from_profile(ordered_faces[1], StandardOutput::Faces)?,
        face_from_profile(ordered_faces[2], StandardOutput::Faces)?,
        face_from_profile(ordered_faces[3], StandardOutput::Faces)?,
    ];
    let roles = FourFaam6Faces {
        gold: face_from_profile(outputs.integer(StandardOutput::Gold)?, StandardOutput::Gold)?,
        white: face_from_profile(
            outputs.integer(StandardOutput::White)?,
            StandardOutput::White,
        )?,
        black: face_from_profile(
            outputs.integer(StandardOutput::Black)?,
            StandardOutput::Black,
        )?,
        red: face_from_profile(outputs.integer(StandardOutput::Red)?, StandardOutput::Red)?,
    };
    if roles.ordered() != face_values {
        return Err(output_value_error(
            StandardOutput::Faces,
            "named role outputs differ from ordered sample output",
        ));
    }

    let td = i64::try_from(outputs.integer(StandardOutput::TargetDifficulty)?)
        .map_err(|_| output_value_error(StandardOutput::TargetDifficulty, "TD does not fit i64"))?;
    if td != options.target_difficulty {
        return Err(output_value_error(
            StandardOutput::TargetDifficulty,
            "TD output differs from supplied typed input",
        ));
    }
    outputs.validate_source_output(StandardOutput::Modifiers, options.modifiers)?;
    outputs.validate_source_output(StandardOutput::AdvantageSources, options.advantage_sources)?;
    outputs.validate_source_output(
        StandardOutput::IndependentShifts,
        options.independent_shifts,
    )?;
    let natural_criticals_enabled = outputs.boolean(StandardOutput::NaturalCriticalEnabled)?;
    if natural_criticals_enabled != options.natural_criticals_enabled {
        return Err(output_value_error(
            StandardOutput::NaturalCriticalEnabled,
            "natural-critical policy output differs from supplied input",
        ));
    }
    let mapped_shift_limit = outputs.optional_range(StandardOutput::CombinedShiftLimit)?;
    let same_shift_bounds = match (mapped_shift_limit, options.combined_shift_limit) {
        (None, None) => true,
        (Some(mapped), Some(supplied)) => {
            mapped.lower == supplied.lower && mapped.upper == supplied.upper
        }
        _ => false,
    };
    if !same_shift_bounds {
        return Err(output_value_error(
            StandardOutput::CombinedShiftLimit,
            "combined shift cap output differs from supplied input",
        ));
    }
    let combined_shift_limit = options.combined_shift_limit;

    let matching_face = outputs
        .optional_integer(StandardOutput::MatchingFace)?
        .map(|value| face_from_profile(value, StandardOutput::MatchingFace))
        .transpose()?;
    let natural_critical_event = natural_critical_from_profile(
        outputs.integer(StandardOutput::NaturalCritical)?,
        StandardOutput::NaturalCritical,
    )?;
    let orientation = outputs
        .optional_integer(StandardOutput::OrientationRole)?
        .map(|value| match value {
            0 => Ok(FaceRole::Gold),
            1 => Ok(FaceRole::White),
            2 => Ok(FaceRole::Black),
            _ => Err(output_value_error(
                StandardOutput::OrientationRole,
                "orientation role is not Gold, White, or Black",
            )),
        })
        .transpose()?;

    Ok(MappedFacts {
        faces: roles,
        target_difficulty: td,
        raw_total: outputs.integer(StandardOutput::RawTotal)?,
        net_modifier: outputs.integer(StandardOutput::NetModifier)?,
        raw_advantage: outputs.integer(StandardOutput::RawAdvantage)?,
        advantage_state: AdvantageState::from_profile(
            outputs.integer(StandardOutput::AdvantageState)?,
            StandardOutput::AdvantageState,
        )?,
        advantage_modifier: outputs.integer(StandardOutput::AdvantageModifier)?,
        advantage_shift: outputs.integer(StandardOutput::AdvantageShift)?,
        total_modifier: outputs.integer(StandardOutput::TotalModifier)?,
        modified_total: outputs.integer(StandardOutput::ModifiedTotal)?,
        matching_face,
        natural_critical_event,
        orientation,
        initial_tier: RollerTier::from_profile(
            outputs.integer(StandardOutput::InitialTier)?,
            StandardOutput::InitialTier,
        )?,
        independent_shift: outputs.integer(StandardOutput::IndependentShift)?,
        combined_shift: outputs.integer(StandardOutput::CombinedShift)?,
        limited_shift: outputs.integer(StandardOutput::LimitedShift)?,
        applied_shift: outputs.integer(StandardOutput::AppliedShift)?,
        final_roller_tier: RollerTier::from_profile(
            outputs.integer(StandardOutput::FinalRollerTier)?,
            StandardOutput::FinalRollerTier,
        )?,
        tier_index: TierIndex::from_profile(
            outputs.integer(StandardOutput::TierIndex)?,
            StandardOutput::TierIndex,
        )?,
        effective_critical_tier: outputs.boolean(StandardOutput::EffectiveCriticalTier)?,
        final_success: outputs.boolean(StandardOutput::FinalSuccess)?,
        compatibility_effect_tier: RollerTier::from_profile(
            outputs.integer(StandardOutput::HarmfulEffectTier)?,
            StandardOutput::HarmfulEffectTier,
        )?,
        compatibility_effect_index: TierIndex::from_profile(
            outputs.integer(StandardOutput::HarmfulEffectIndex)?,
            StandardOutput::HarmfulEffectIndex,
        )?,
        combined_shift_limit,
    })
}

struct OutputReader<'s, 'e, 'p, 'a> {
    standard: &'s StandardProfile,
    evaluation: &'e ProfileEvaluation<'p, 'a>,
}

impl OutputReader<'_, '_, '_, '_> {
    fn value(&self, output: StandardOutput) -> Result<ProfileValue<'_>, FourFaam6Error> {
        self.evaluation
            .output(self.standard.output_id(output))
            .ok_or_else(|| output_value_error(output, "standard output slot is missing"))
    }

    fn integer(&self, output: StandardOutput) -> Result<i128, FourFaam6Error> {
        match self.value(output)? {
            ProfileValue::Integer(value) => Ok(value),
            _ => Err(output_value_error(output, "expected integer output")),
        }
    }

    fn integer_list(&self, output: StandardOutput) -> Result<&[i128], FourFaam6Error> {
        match self.value(output)? {
            ProfileValue::IntegerList(values) => Ok(values),
            _ => Err(output_value_error(
                output,
                "expected ordered integer-list output",
            )),
        }
    }

    fn boolean(&self, output: StandardOutput) -> Result<bool, FourFaam6Error> {
        match self.value(output)? {
            ProfileValue::Boolean(value) => Ok(value),
            _ => Err(output_value_error(output, "expected Boolean output")),
        }
    }

    fn optional_integer(&self, output: StandardOutput) -> Result<Option<i128>, FourFaam6Error> {
        match self.value(output)? {
            ProfileValue::OptionalInteger(value) => Ok(value),
            _ => Err(output_value_error(
                output,
                "expected optional integer output",
            )),
        }
    }

    fn optional_range(
        &self,
        output: StandardOutput,
    ) -> Result<Option<CombinedShiftLimit>, FourFaam6Error> {
        let range = match self.value(output)? {
            ProfileValue::OptionalIntegerRange(value) => value,
            _ => return Err(output_value_error(output, "expected optional range output")),
        };
        let Some(range) = range else {
            return Ok(None);
        };
        let lower = i64::try_from(range.lower())
            .map_err(|_| output_value_error(output, "range lower bound does not fit i64"))?;
        let upper = i64::try_from(range.upper())
            .map_err(|_| output_value_error(output, "range upper bound does not fit i64"))?;
        let typed = if lower == -upper {
            CombinedShiftLimit::symmetric(upper).map_err(|_| {
                output_value_error(output, "profile emitted invalid symmetric range")
            })?
        } else {
            CombinedShiftLimit::asymmetric(lower, upper).map_err(|_| {
                output_value_error(output, "profile emitted invalid asymmetric range")
            })?
        };
        Ok(Some(typed))
    }

    fn validate_source_output(
        &self,
        output: StandardOutput,
        supplied: &[i64],
    ) -> Result<(), FourFaam6Error> {
        let values = self.integer_list(output)?;
        if values.len() != supplied.len()
            || values
                .iter()
                .zip(supplied)
                .any(|(actual, expected)| *actual != i128::from(*expected))
        {
            return Err(output_value_error(
                output,
                "ordered list output differs from supplied typed input",
            ));
        }
        Ok(())
    }
}

fn natural_critical_from_profile(
    value: i128,
    output: StandardOutput,
) -> Result<NaturalCriticalEvent, FourFaam6Error> {
    match value {
        -1 => Ok(NaturalCriticalEvent::Failure),
        0 => Ok(NaturalCriticalEvent::None),
        1 => Ok(NaturalCriticalEvent::Success),
        _ => Err(output_value_error(
            output,
            "natural event code is not -1, 0, or 1",
        )),
    }
}

fn face_from_profile(value: i128, output: StandardOutput) -> Result<u8, FourFaam6Error> {
    let face =
        u8::try_from(value).map_err(|_| output_value_error(output, "face does not fit u8"))?;
    if !(1..=6).contains(&face) {
        return Err(output_value_error(output, "face is outside 1..=6"));
    }
    Ok(face)
}

fn output_value_error(output: StandardOutput, reason: &'static str) -> FourFaam6Error {
    FourFaam6Error::OutputInvariant { output, reason }
}
