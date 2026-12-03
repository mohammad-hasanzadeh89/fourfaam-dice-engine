//! Owned, validated Serde snapshots for detailed typed 4Faam6 results.
//!
//! Snapshots preserve diagnostic facts and the original FDN trace. Structural
//! validation does not replay a sampled trace or authenticate its RNG source.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use serde::de::{self, Deserializer};

use crate::budget::BudgetUsage;
use crate::exact::ExactRational;
use crate::fdn::profile::{ProfileError, ProfileIdentity};
use crate::fdn::{
    DieTrace, EvaluationResult, EvaluationTrace, ModifierTrace, NodeTrace, PoolFaceKind,
    PoolReduction, PoolTrace, ScalarOperation, TraceUsage,
};

use super::adapter::{
    AdvantageState, FaceRole, FourFaam6Error, FourFaam6Faces, FourFaam6Result,
    NaturalCriticalEvent, RollerTier, TierIndex,
};
use super::serde_config::{FourFaam6Configuration, FourFaam6ConfigurationError};
use super::standard::standard_profile;

/// Stable owned-result snapshot schema version.
pub const FOURFAAM6_RESULT_SCHEMA_VERSION: u16 = 1;

/// Error while capturing or validating an owned detailed-result snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FourFaam6ResultSnapshotError {
    /// Supplied options could not be copied into the owned configuration.
    Configuration(FourFaam6ConfigurationError),
    /// Fallible owned snapshot storage could not be reserved.
    AllocationFailed {
        /// The bounded collection that could not be allocated.
        collection: &'static str,
    },
    /// The bundled FDN profile could not be constructed for validation.
    Profile(ProfileError),
    /// The canonical typed resolver rejected the preserved result inputs.
    Resolve(FourFaam6Error),
    /// The snapshot contains an unsupported version or contradictory facts.
    InvalidSnapshot(&'static str),
}

impl fmt::Display for FourFaam6ResultSnapshotError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(error) => error.fmt(formatter),
            Self::AllocationFailed { collection } => {
                write!(formatter, "unable to allocate owned {collection}")
            }
            Self::Profile(error) => error.fmt(formatter),
            Self::Resolve(error) => error.fmt(formatter),
            Self::InvalidSnapshot(reason) => formatter.write_str(reason),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for FourFaam6ResultSnapshotError {}

/// An owned, versioned diagnostic snapshot of a detailed 4Faam6 resolution.
///
/// Both manually resolved and sampled results are supported. Capture validates
/// and copies borrowed options, identity, all typed result facts, and (when
/// sampled) the original raw pool values, complete FDN trace, and work
/// counters. Deserialization checks the schema/profile domains, recomputes
/// typed result facts through the canonical standard resolver, and checks
/// sampled trace structure and agreement with the bundled `4d6` declaration.
/// It does not replay FDN operators or prove that an RNG generated the samples.
///
/// Wide exact result values and supplied `i64` options use canonical decimal
/// strings. The three configuration lists retain their order and the existing
/// 256-entry per-list bound. FDN trace input uses its existing aggregate
/// `MAX_SERDE_TRACE_UNITS` cap and flat checked decoder.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(transparent)]
pub struct FourFaam6ResultSnapshot(SnapshotData);

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SnapshotData {
    schema_version: u16,
    fdn_version: u16,
    faces: FourFaam6Faces,
    configuration: FourFaam6Configuration,
    profile_identity: ProfileIdentity,
    #[serde(with = "crate::serialization::decimal_i128")]
    raw_total: i128,
    #[serde(with = "crate::serialization::decimal_i128")]
    net_modifier: i128,
    #[serde(with = "crate::serialization::decimal_i128")]
    raw_advantage: i128,
    advantage_state: AdvantageState,
    #[serde(with = "crate::serialization::decimal_i128")]
    advantage_modifier: i128,
    #[serde(with = "crate::serialization::decimal_i128")]
    advantage_shift: i128,
    #[serde(with = "crate::serialization::decimal_i128")]
    total_modifier: i128,
    #[serde(with = "crate::serialization::decimal_i128")]
    modified_total: i128,
    #[serde(deserialize_with = "deserialize_required_option")]
    matching_face: Option<u8>,
    natural_critical_event: NaturalCriticalEvent,
    #[serde(deserialize_with = "deserialize_required_option")]
    orientation: Option<FaceRole>,
    initial_tier: RollerTier,
    #[serde(with = "crate::serialization::decimal_i128")]
    independent_shift: i128,
    #[serde(with = "crate::serialization::decimal_i128")]
    combined_shift: i128,
    #[serde(with = "crate::serialization::decimal_i128")]
    limited_shift: i128,
    #[serde(with = "crate::serialization::decimal_i128")]
    applied_shift: i128,
    final_roller_tier: RollerTier,
    tier_index: TierIndex,
    effective_critical_tier: bool,
    final_success: bool,
    compatibility_effect_tier: RollerTier,
    compatibility_effect_index: TierIndex,
    #[serde(deserialize_with = "deserialize_required_option")]
    sampling: Option<SampledSnapshot>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SampledSnapshot {
    #[serde(with = "decimal_i128_array4")]
    raw_values: [i128; 4],
    trace: EvaluationTrace,
    budget_usage: BudgetUsage,
    trace_usage: TraceUsage,
}

impl<'de> serde::Deserialize<'de> for FourFaam6ResultSnapshot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let data = <SnapshotData as serde::Deserialize>::deserialize(deserializer)?;
        validate_snapshot(&data).map_err(de::Error::custom)?;
        Ok(Self(data))
    }
}

impl FourFaam6ResultSnapshot {
    /// Fallibly copy a borrowed detailed result into a validated owned snapshot.
    pub fn try_capture(
        result: &FourFaam6Result<'_, '_>,
    ) -> Result<Self, FourFaam6ResultSnapshotError> {
        let configuration = FourFaam6Configuration::try_capture(
            super::adapter::FourFaam6Options::new(result.target_difficulty)
                .with_modifiers(result.modifiers)
                .with_advantage_sources(result.advantage_sources)
                .with_independent_shifts(result.independent_shifts)
                .with_natural_criticals_enabled(result.natural_criticals_enabled)
                .with_combined_shift_limit(result.combined_shift_limit),
        )
        .map_err(FourFaam6ResultSnapshotError::Configuration)?;
        let profile_identity = try_clone_identity(result.profile_identity)?;
        if result
            .profile_sample()
            .is_some_and(|sampled| sampled.profile().identity() != result.profile_identity)
        {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "sampled profile identity differs from the typed result identity",
            ));
        }
        let sampling = result
            .profile_sample()
            .map(try_capture_sampling)
            .transpose()?;
        let data = SnapshotData {
            schema_version: FOURFAAM6_RESULT_SCHEMA_VERSION,
            fdn_version: crate::version::FDN_NOTATION_VERSION,
            faces: result.faces,
            configuration,
            profile_identity,
            raw_total: result.raw_total,
            net_modifier: result.net_modifier,
            raw_advantage: result.raw_advantage,
            advantage_state: result.advantage_state,
            advantage_modifier: result.advantage_modifier,
            advantage_shift: result.advantage_shift,
            total_modifier: result.total_modifier,
            modified_total: result.modified_total,
            matching_face: result.matching_face,
            natural_critical_event: result.natural_critical_event,
            orientation: result.orientation,
            initial_tier: result.initial_tier,
            independent_shift: result.independent_shift,
            combined_shift: result.combined_shift,
            limited_shift: result.limited_shift,
            applied_shift: result.applied_shift,
            final_roller_tier: result.final_roller_tier,
            tier_index: result.tier_index,
            effective_critical_tier: result.effective_critical_tier,
            final_success: result.final_success,
            compatibility_effect_tier: result.compatibility_effect_tier,
            compatibility_effect_index: result.compatibility_effect_index,
            sampling,
        };
        validate_snapshot(&data)?;
        Ok(Self(data))
    }

    /// Snapshot schema version (currently [`FOURFAAM6_RESULT_SCHEMA_VERSION`]).
    #[must_use]
    pub const fn schema_version(&self) -> u16 {
        self.0.schema_version
    }

    /// FDN notation version used by the typed profile result.
    #[must_use]
    pub const fn fdn_version(&self) -> u16 {
        self.0.fdn_version
    }

    /// Ordered raw Gold / White / Black / Red faces.
    #[must_use]
    pub const fn faces(&self) -> FourFaam6Faces {
        self.0.faces
    }

    /// Owned validated supplied options.
    #[must_use]
    pub const fn configuration(&self) -> &FourFaam6Configuration {
        &self.0.configuration
    }

    /// FDN profile identity and caller-owned version.
    #[must_use]
    pub const fn profile_identity(&self) -> &ProfileIdentity {
        &self.0.profile_identity
    }

    /// Sum of the four supplied raw faces.
    #[must_use]
    pub const fn raw_total(&self) -> i128 {
        self.0.raw_total
    }

    /// Sum of supplied ordinary modifiers.
    #[must_use]
    pub const fn net_modifier(&self) -> i128 {
        self.0.net_modifier
    }

    /// Uncapped sum of eligible advantage sources.
    #[must_use]
    pub const fn raw_advantage(&self) -> i128 {
        self.0.raw_advantage
    }

    /// Five-state capped advantage/disadvantage state.
    #[must_use]
    pub const fn advantage_state(&self) -> AdvantageState {
        self.0.advantage_state
    }

    /// Additive advantage modifier.
    #[must_use]
    pub const fn advantage_modifier(&self) -> i128 {
        self.0.advantage_modifier
    }

    /// Double-state tier shift.
    #[must_use]
    pub const fn advantage_shift(&self) -> i128 {
        self.0.advantage_shift
    }

    /// Ordinary modifier plus additive advantage modifier.
    #[must_use]
    pub const fn total_modifier(&self) -> i128 {
        self.0.total_modifier
    }

    /// Raw face sum plus total modifier.
    #[must_use]
    pub const fn modified_total(&self) -> i128 {
        self.0.modified_total
    }

    /// Face appearing at least three times, even when natural criticals are disabled.
    #[must_use]
    pub const fn matching_face(&self) -> Option<u8> {
        self.0.matching_face
    }

    /// Natural critical event, distinct from final effective critical tier.
    #[must_use]
    pub const fn natural_critical_event(&self) -> NaturalCriticalEvent {
        self.0.natural_critical_event
    }

    /// Ordinary orientation, or `None` for an active natural critical.
    #[must_use]
    pub const fn orientation(&self) -> Option<FaceRole> {
        self.0.orientation
    }

    /// One-based initial roller tier before combined shifts.
    #[must_use]
    pub const fn initial_tier(&self) -> RollerTier {
        self.0.initial_tier
    }

    /// Sum of independent tier-shift sources.
    #[must_use]
    pub const fn independent_shift(&self) -> i128 {
        self.0.independent_shift
    }

    /// Advantage shift plus independent shifts, before optional cap.
    #[must_use]
    pub const fn combined_shift(&self) -> i128 {
        self.0.combined_shift
    }

    /// Combined shift after the optional cap.
    #[must_use]
    pub const fn limited_shift(&self) -> i128 {
        self.0.limited_shift
    }

    /// Actual final-tier displacement after final tier clamping.
    #[must_use]
    pub const fn applied_shift(&self) -> i128 {
        self.0.applied_shift
    }

    /// Final one-based roller tier.
    #[must_use]
    pub const fn final_roller_tier(&self) -> RollerTier {
        self.0.final_roller_tier
    }

    /// Final zero-based roller-tier index.
    #[must_use]
    pub const fn tier_index(&self) -> TierIndex {
        self.0.tier_index
    }

    /// Whether the final tier is an effective critical failure or success.
    #[must_use]
    pub const fn effective_critical_tier(&self) -> bool {
        self.0.effective_critical_tier
    }

    /// Whether the final roller tier is success (`tier >= 5`).
    #[must_use]
    pub const fn final_success(&self) -> bool {
        self.0.final_success
    }

    /// Compatibility effect tier (`9 - final roller tier`).
    #[must_use]
    pub const fn compatibility_effect_tier(&self) -> RollerTier {
        self.0.compatibility_effect_tier
    }

    /// Compatibility effect index.
    #[must_use]
    pub const fn compatibility_effect_index(&self) -> TierIndex {
        self.0.compatibility_effect_index
    }

    /// Whether this result includes sampled raw values, trace, and counters.
    #[must_use]
    pub const fn is_sampled(&self) -> bool {
        self.0.sampling.is_some()
    }

    /// Ordered raw values retained from the sampled G/W/B/R pool, if sampled.
    #[must_use]
    pub const fn sampled_raw_values(&self) -> Option<&[i128; 4]> {
        match &self.0.sampling {
            Some(sampling) => Some(&sampling.raw_values),
            None => None,
        }
    }

    /// Original FDN evaluation trace, if sampled.
    #[must_use]
    pub const fn sampled_trace(&self) -> Option<&EvaluationTrace> {
        match &self.0.sampling {
            Some(sampling) => Some(&sampling.trace),
            None => None,
        }
    }

    /// Shared deterministic-work, logical-draw, and raw-call counts, if sampled.
    #[must_use]
    pub const fn sampling_budget_usage(&self) -> Option<BudgetUsage> {
        match &self.0.sampling {
            Some(sampling) => Some(sampling.budget_usage),
            None => None,
        }
    }

    /// Retained FDN trace-storage count, if sampled.
    #[must_use]
    pub const fn sampling_trace_usage(&self) -> Option<TraceUsage> {
        match &self.0.sampling {
            Some(sampling) => Some(sampling.trace_usage),
            None => None,
        }
    }
}

fn try_capture_sampling(
    sampled: &crate::fdn::profile::ProfileSampled<'_>,
) -> Result<SampledSnapshot, FourFaam6ResultSnapshotError> {
    if sampled.raw_values().len() != 1 || sampled.traces().len() != 1 {
        return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
            "standard sampled result must retain exactly one sample declaration and trace",
        ));
    }
    let raw = sampled.raw_values()[0].as_slice();
    let [gold, white, black, red] = raw else {
        return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
            "standard sample must retain exactly four raw face values",
        ));
    };
    let trace = try_clone_trace(&sampled.traces()[0])?;
    Ok(SampledSnapshot {
        raw_values: [*gold, *white, *black, *red],
        trace,
        budget_usage: sampled.budget_usage(),
        trace_usage: sampled.trace_usage(),
    })
}

fn validate_snapshot(data: &SnapshotData) -> Result<(), FourFaam6ResultSnapshotError> {
    if data.schema_version != FOURFAAM6_RESULT_SCHEMA_VERSION {
        return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
            "unsupported 4Faam6 result snapshot schema version",
        ));
    }
    if data.fdn_version != crate::version::FDN_NOTATION_VERSION {
        return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
            "unsupported FDN notation version in 4Faam6 result snapshot",
        ));
    }

    let standard = standard_profile().map_err(FourFaam6ResultSnapshotError::Profile)?;
    if data.profile_identity != *standard.profile().identity() {
        return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
            "result profile identity does not match the canonical standard profile",
        ));
    }

    // Derived rule facts are checked only by the existing canonical typed resolver.
    let resolved = standard
        .resolve(data.faces.ordered(), data.configuration.as_options())
        .map_err(FourFaam6ResultSnapshotError::Resolve)?;
    if !matches_result(data, &resolved) {
        return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
            "stored 4Faam6 result facts contradict the canonical resolver",
        ));
    }

    if let Some(sampling) = &data.sampling {
        let expected_raw = data.faces.ordered().map(i128::from);
        if sampling.raw_values != expected_raw {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "sampled raw values differ from the stored ordered faces",
            ));
        }
        let [sample] = standard.profile().samples() else {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical standard profile must declare exactly one sample",
            ));
        };
        let checked_trace = try_clone_trace(&sampling.trace)?;
        let checked_result = EvaluationResult {
            value: sampling.trace.final_value,
            trace: checked_trace,
            budget_usage: sampling.budget_usage,
            trace_usage: sampling.trace_usage,
        };
        if checked_result
            .validate_against_expression(sample.expression())
            .is_err()
        {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "sampled FDN trace or counters disagree with the canonical 4d6 declaration",
            ));
        }

        // The bundled declaration is one unmodified fixed pool. Match the
        // profile sampler's extraction convention: exactly one pool node,
        // then every sample in creation order must be initial.
        let [node] = sampling.trace.node_evaluations.as_slice() else {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 trace must contain exactly one scalar node",
            ));
        };
        if !matches!(node.operation, ScalarOperation::DicePool) {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 trace must contain exactly one fixed-pool operation",
            ));
        }
        let Some(pool) = node.pool.as_ref() else {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 trace must contain a fixed pool",
            ));
        };
        if pool.face_kind != (PoolFaceKind::Standard { sides: 6 })
            || pool.reduction != PoolReduction::Sum
            || !pool.modifiers.is_empty()
            || pool.samples.len() != sampling.raw_values.len()
            || pool.final_active.len() != sampling.raw_values.len()
        {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 trace must be one unmodified four-sample sum pool",
            ));
        }
        let mut trace_raw_values = [0_i128; 4];
        for (index, trace_sample) in pool.samples.iter().enumerate() {
            if !trace_sample.is_initial {
                return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                    "canonical fixed-pool trace contains a non-initial sample",
                ));
            }
            trace_raw_values[index] = trace_sample.sampled_value;
        }
        if trace_raw_values != sampling.raw_values {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "sampled FDN trace values differ from the retained ordered raw values",
            ));
        }
        let trace_raw_total = trace_raw_values
            .into_iter()
            .try_fold(0_i128, i128::checked_add)
            .ok_or(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "sampled FDN trace total overflows i128",
            ))?;
        if trace_raw_total != data.raw_total
            || sampling.trace.final_value != ExactRational::from_integer(trace_raw_total)
        {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "sampled FDN trace total differs from the stored raw total",
            ));
        }

        let sample_count = u64::try_from(pool.samples.len()).map_err(|_| {
            FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 sample count is not representable",
            )
        })?;
        if sampling.budget_usage.logical_draws != sample_count {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 logical draw count must equal its four samples",
            ));
        }
        if sampling.budget_usage.raw_rng_calls < sample_count {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 raw-call count is below the required sampling minimum",
            ));
        }

        // For this single, unmodified `4d6` pool the checked trace consists of
        // one scalar node, one pool record, four samples, and four final-active
        // snapshots. Unlike generic batch results, no other declaration can
        // contribute cumulative trace units here.
        let expected_trace_usage = 2_usize
            .checked_add(pool.samples.len())
            .and_then(|units| units.checked_add(pool.final_active.len()))
            .and_then(|units| u64::try_from(units).ok())
            .ok_or(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 trace usage count overflows",
            ))?;
        if sampling.trace_usage.entries != expected_trace_usage {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 trace usage must exactly match its retained trace",
            ));
        }

        // FDN v1 charges structural nodes, retained trace units, one unit per
        // recorded sample, one per raw range-reduction candidate, and one per
        // active value reduced by this sum pool. This fixed-shape accounting
        // check is not a general evaluator or trace replay.
        let structural_work = sample.expression().validation_report().structural_nodes();
        let final_active_count = u64::try_from(pool.final_active.len()).map_err(|_| {
            FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 active-value count is not representable",
            )
        })?;
        let expected_work = structural_work
            .checked_add(expected_trace_usage)
            .and_then(|work| work.checked_add(sample_count))
            .and_then(|work| work.checked_add(final_active_count))
            .and_then(|work| work.checked_add(sampling.budget_usage.raw_rng_calls))
            .ok_or(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 work count overflows",
            ))?;
        if sampling.budget_usage.work_units != expected_work {
            return Err(FourFaam6ResultSnapshotError::InvalidSnapshot(
                "canonical 4d6 work count disagrees with versioned fixed-pool accounting",
            ));
        }
    }
    Ok(())
}

fn matches_result(data: &SnapshotData, result: &FourFaam6Result<'_, '_>) -> bool {
    data.faces.ordered() == result.faces.ordered()
        && data.configuration.target_difficulty() == result.target_difficulty
        && data.configuration.modifiers() == result.modifiers
        && data.configuration.advantage_sources() == result.advantage_sources
        && data.configuration.independent_shifts() == result.independent_shifts
        && data.configuration.natural_criticals_enabled() == result.natural_criticals_enabled
        && data.configuration.combined_shift_limit() == result.combined_shift_limit
        && data.profile_identity == *result.profile_identity
        && data.raw_total == result.raw_total
        && data.net_modifier == result.net_modifier
        && data.raw_advantage == result.raw_advantage
        && data.advantage_state == result.advantage_state
        && data.advantage_modifier == result.advantage_modifier
        && data.advantage_shift == result.advantage_shift
        && data.total_modifier == result.total_modifier
        && data.modified_total == result.modified_total
        && data.matching_face == result.matching_face
        && data.natural_critical_event == result.natural_critical_event
        && data.orientation == result.orientation
        && data.initial_tier == result.initial_tier
        && data.independent_shift == result.independent_shift
        && data.combined_shift == result.combined_shift
        && data.limited_shift == result.limited_shift
        && data.applied_shift == result.applied_shift
        && data.final_roller_tier == result.final_roller_tier
        && data.tier_index == result.tier_index
        && data.effective_critical_tier == result.effective_critical_tier
        && data.final_success == result.final_success
        && data.compatibility_effect_tier == result.compatibility_effect_tier
        && data.compatibility_effect_index == result.compatibility_effect_index
}

fn try_clone_identity(
    identity: &ProfileIdentity,
) -> Result<ProfileIdentity, FourFaam6ResultSnapshotError> {
    let namespace = try_clone_string(identity.namespace(), "profile identity namespace")?;
    let identifier = try_clone_string(identity.identifier(), "profile identity identifier")?;
    ProfileIdentity::new(namespace, identifier, identity.version().get())
        .map_err(FourFaam6ResultSnapshotError::Profile)
}

fn try_clone_string(
    value: &str,
    collection: &'static str,
) -> Result<String, FourFaam6ResultSnapshotError> {
    let mut owned = String::new();
    owned
        .try_reserve_exact(value.len())
        .map_err(|_| FourFaam6ResultSnapshotError::AllocationFailed { collection })?;
    owned.push_str(value);
    Ok(owned)
}

fn try_copy_slice<T: Copy>(
    values: &[T],
    collection: &'static str,
) -> Result<Vec<T>, FourFaam6ResultSnapshotError> {
    let mut owned = Vec::new();
    owned
        .try_reserve_exact(values.len())
        .map_err(|_| FourFaam6ResultSnapshotError::AllocationFailed { collection })?;
    owned.extend_from_slice(values);
    Ok(owned)
}

fn try_clone_trace(
    trace: &EvaluationTrace,
) -> Result<EvaluationTrace, FourFaam6ResultSnapshotError> {
    trace
        .validate_structure()
        .map_err(|error| FourFaam6ResultSnapshotError::InvalidSnapshot(error.reason()))?;
    let mut nodes = Vec::new();
    nodes
        .try_reserve_exact(trace.node_evaluations.len())
        .map_err(|_| FourFaam6ResultSnapshotError::AllocationFailed {
            collection: "FDN trace nodes",
        })?;
    for node in &trace.node_evaluations {
        nodes.push(NodeTrace {
            node: node.node,
            operation: try_clone_operation(&node.operation)?,
            value: node.value,
            pool: node.pool.as_ref().map(try_clone_pool).transpose()?,
        });
    }
    Ok(EvaluationTrace {
        root: trace.root,
        node_evaluations: nodes,
        final_value: trace.final_value,
    })
}

fn try_clone_operation(
    operation: &ScalarOperation,
) -> Result<ScalarOperation, FourFaam6ResultSnapshotError> {
    Ok(match operation {
        ScalarOperation::Integer { value } => ScalarOperation::Integer { value: *value },
        ScalarOperation::DicePool => ScalarOperation::DicePool,
        ScalarOperation::Unary { operator, operand } => ScalarOperation::Unary {
            operator: *operator,
            operand: *operand,
        },
        ScalarOperation::Binary {
            operator,
            left,
            right,
        } => ScalarOperation::Binary {
            operator: *operator,
            left: *left,
            right: *right,
        },
        ScalarOperation::Function {
            function,
            arguments,
        } => ScalarOperation::Function {
            function: *function,
            arguments: try_copy_slice(arguments, "FDN trace operation references")?,
        },
    })
}

fn try_clone_pool(pool: &PoolTrace) -> Result<PoolTrace, FourFaam6ResultSnapshotError> {
    let mut samples = Vec::new();
    samples.try_reserve_exact(pool.samples.len()).map_err(|_| {
        FourFaam6ResultSnapshotError::AllocationFailed {
            collection: "FDN trace samples",
        }
    })?;
    samples.extend(pool.samples.iter().map(|sample| DieTrace {
        id: sample.id,
        root_id: sample.root_id,
        parent_id: sample.parent_id,
        lineage: sample.lineage,
        is_initial: sample.is_initial,
        face_index: sample.face_index,
        sampled_value: sample.sampled_value,
        value: sample.value,
        state: sample.state,
    }));

    let mut modifiers = Vec::new();
    modifiers
        .try_reserve_exact(pool.modifiers.len())
        .map_err(|_| FourFaam6ResultSnapshotError::AllocationFailed {
            collection: "FDN trace modifiers",
        })?;
    for modifier in &pool.modifiers {
        modifiers.push(ModifierTrace {
            modifier_index: modifier.modifier_index,
            modifier: modifier.modifier.clone(),
            before: try_copy_slice(&modifier.before, "FDN trace before snapshots")?,
            after: try_copy_slice(&modifier.after, "FDN trace after snapshots")?,
            dropped_ids: try_copy_slice(&modifier.dropped_ids, "FDN trace dropped identities")?,
            replaced_ids: try_copy_slice(&modifier.replaced_ids, "FDN trace replaced identities")?,
            scalar_result: modifier.scalar_result,
        });
    }

    Ok(PoolTrace {
        node: pool.node,
        face_kind: pool.face_kind,
        samples,
        modifiers,
        final_active: try_copy_slice(&pool.final_active, "FDN trace final snapshots")?,
        reduction: pool.reduction,
        scalar_result: pool.scalar_result,
    })
}

fn deserialize_required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(deserializer)
}

mod decimal_i128_array4 {
    use serde::Serializer;
    use serde::de::Deserializer;

    use super::DecimalI128;

    pub(super) fn serialize<S>(values: &[i128; 4], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let wire = core::array::from_fn::<_, 4, _>(|index| DecimalI128(values[index]));
        serde::Serialize::serialize(&wire, serializer)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<[i128; 4], D::Error>
    where
        D: Deserializer<'de>,
    {
        <[DecimalI128; 4] as serde::Deserialize>::deserialize(deserializer)
            .map(|wire| wire.map(|value| value.0))
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct DecimalI128(#[serde(with = "crate::serialization::decimal_i128")] i128);

#[cfg(test)]
mod unit_tests {
    use crate::fdn::eval::serde_trace::MAX_SERDE_TRACE_UNITS;

    #[test]
    fn snapshot_trace_cap_matches_the_canonical_trace_codec() {
        assert_eq!(MAX_SERDE_TRACE_UNITS, 1_000_000);
    }
}
