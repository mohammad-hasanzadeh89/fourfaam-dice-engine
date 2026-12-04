//! Immutable, ordered profile identity, schema, sampled declarations, and typed IR.

use alloc::string::String;
use alloc::vec::Vec;
use core::num::NonZeroU32;

use super::error::ProfileError;
use super::validation::{infer_operation, validate_value_ref};
use crate::fdn::{DicePool, Expression, PoolFaces};

/// Stable hard ceilings for profile definitions; policy limits may be lower.
pub const MAX_PROFILE_INPUTS: u32 = 64;
/// Stable hard ceiling for declared dice-pool sample roles.
pub const MAX_PROFILE_SAMPLES: u32 = 32;
/// Stable hard ceiling for typed derived operations.
pub const MAX_PROFILE_DERIVED: u32 = 1_024;
/// Stable hard ceiling for exposed output facts.
pub const MAX_PROFILE_OUTPUTS: u32 = 128;
/// Stable hard ceiling for any caller-supplied list slot.
pub const MAX_PROFILE_LIST_LENGTH: u64 = 4_096;
/// Stable hard ceiling for all fixed sample values declared by one profile.
pub const MAX_PROFILE_SAMPLE_VALUES: u64 = 65_536;
/// Stable hard ceiling for aggregate input-list values.
pub const MAX_PROFILE_INPUT_LIST_VALUES: u64 = 65_536;
/// Stable hard ceiling for pure evaluation work.
pub const MAX_PROFILE_WORK_UNITS: u64 = 1_000_000;

/// Value type carried by an immutable profile slot or reference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueType {
    /// A signed checked `i128` integer.
    Integer,
    /// A borrowed ordered list of signed checked integers.
    IntegerList,
    /// A Boolean value.
    Boolean,
    /// An optional signed checked integer.
    OptionalInteger,
    /// An optional inclusive signed integer range.
    OptionalIntegerRange,
}

/// Schema for one immutable, caller-supplied profile input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputType {
    /// A signed integer.
    Integer,
    /// An ordered signed integer list with this slot's maximum length.
    IntegerList { max_len: u64 },
    /// A Boolean.
    Boolean,
    /// An optional signed integer.
    OptionalInteger,
    /// An optional inclusive range. `must_contain_zero` marks a shift-limit
    /// input and causes preflight to reject ranges that exclude zero.
    OptionalIntegerRange { must_contain_zero: bool },
}

impl InputType {
    /// The value kind supplied by this schema.
    #[must_use]
    pub const fn value_type(self) -> ValueType {
        match self {
            Self::Integer => ValueType::Integer,
            Self::IntegerList { .. } => ValueType::IntegerList,
            Self::Boolean => ValueType::Boolean,
            Self::OptionalInteger => ValueType::OptionalInteger,
            Self::OptionalIntegerRange { .. } => ValueType::OptionalIntegerRange,
        }
    }
}

/// An immutable input value. List values are borrowed and are never copied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputValue<'a> {
    /// Signed integer.
    Integer(i128),
    /// Borrowed ordered signed integer list.
    IntegerList(&'a [i128]),
    /// Boolean.
    Boolean(bool),
    /// Optional signed integer.
    OptionalInteger(Option<i128>),
    /// Optional inclusive range.
    OptionalIntegerRange(Option<IntegerRange>),
}

impl InputValue<'_> {
    /// Runtime type of this value, for preflight diagnostics.
    #[must_use]
    pub const fn value_type(self) -> ValueType {
        match self {
            Self::Integer(_) => ValueType::Integer,
            Self::IntegerList(_) => ValueType::IntegerList,
            Self::Boolean(_) => ValueType::Boolean,
            Self::OptionalInteger(_) => ValueType::OptionalInteger,
            Self::OptionalIntegerRange(_) => ValueType::OptionalIntegerRange,
        }
    }
}

/// Inclusive signed integer range, ordered at construction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IntegerRange {
    lower: i128,
    upper: i128,
}

impl IntegerRange {
    /// Construct a valid inclusive range; return `None` when it is inverted.
    #[must_use]
    pub const fn new(lower: i128, upper: i128) -> Option<Self> {
        if lower <= upper {
            Some(Self { lower, upper })
        } else {
            None
        }
    }

    /// Inclusive lower bound.
    #[must_use]
    pub const fn lower(self) -> i128 {
        self.lower
    }

    /// Inclusive upper bound.
    #[must_use]
    pub const fn upper(self) -> i128 {
        self.upper
    }

    /// Whether this inclusive range contains zero.
    #[must_use]
    pub const fn contains_zero(self) -> bool {
        self.lower <= 0 && self.upper >= 0
    }
}

/// Stable profile identity. Namespace and identifier are caller-chosen data,
/// not process-local counters or hash-map keys.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileIdentity {
    namespace: String,
    identifier: String,
    version: NonZeroU32,
}

impl ProfileIdentity {
    /// Construct a validated caller-chosen profile identity.
    pub fn new(
        namespace: impl Into<String>,
        identifier: impl Into<String>,
        version: u32,
    ) -> Result<Self, ProfileError> {
        let namespace = namespace.into();
        let identifier = identifier.into();
        if !valid_identity_part(&namespace) || !valid_identity_part(&identifier) {
            return Err(ProfileError::InvalidIdentity);
        }
        let version = NonZeroU32::new(version).ok_or(ProfileError::ZeroVersion)?;
        Ok(Self {
            namespace,
            identifier,
            version,
        })
    }

    /// Caller namespace, stable across processes and serialization formats.
    #[must_use]
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// Caller profile identifier within the namespace.
    #[must_use]
    pub fn identifier(&self) -> &str {
        &self.identifier
    }

    /// Nonzero immutable profile-definition version.
    #[must_use]
    pub const fn version(&self) -> NonZeroU32 {
        self.version
    }
}

/// Bounded definition and evaluation policy for one profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProfileLimits {
    max_inputs: u32,
    max_samples: u32,
    max_derived: u32,
    max_outputs: u32,
    max_list_length: u64,
    max_sample_values: u64,
    max_input_list_values: u64,
    max_work_units: u64,
}

impl ProfileLimits {
    /// Create limits no greater than the profile v1 hard ceilings.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        max_inputs: u32,
        max_samples: u32,
        max_derived: u32,
        max_outputs: u32,
        max_list_length: u64,
        max_sample_values: u64,
        max_input_list_values: u64,
        max_work_units: u64,
    ) -> Result<Self, ProfileError> {
        if max_inputs > MAX_PROFILE_INPUTS
            || max_samples > MAX_PROFILE_SAMPLES
            || max_derived > MAX_PROFILE_DERIVED
            || max_outputs > MAX_PROFILE_OUTPUTS
            || max_list_length == 0
            || max_list_length > MAX_PROFILE_LIST_LENGTH
            || max_sample_values == 0
            || max_sample_values > MAX_PROFILE_SAMPLE_VALUES
            || max_input_list_values == 0
            || max_input_list_values > MAX_PROFILE_INPUT_LIST_VALUES
            || max_work_units == 0
            || max_work_units > MAX_PROFILE_WORK_UNITS
        {
            return Err(ProfileError::InvalidLimits);
        }
        Ok(Self {
            max_inputs,
            max_samples,
            max_derived,
            max_outputs,
            max_list_length,
            max_sample_values,
            max_input_list_values,
            max_work_units,
        })
    }

    /// Maximum declared input slots.
    #[must_use]
    pub const fn max_inputs(self) -> u32 {
        self.max_inputs
    }

    /// Maximum ordered sample declarations.
    #[must_use]
    pub const fn max_samples(self) -> u32 {
        self.max_samples
    }

    /// Maximum derived operation slots.
    #[must_use]
    pub const fn max_derived(self) -> u32 {
        self.max_derived
    }

    /// Maximum named output slots.
    #[must_use]
    pub const fn max_outputs(self) -> u32 {
        self.max_outputs
    }

    /// Maximum list length accepted for any declared list input or operation scan.
    #[must_use]
    pub const fn max_list_length(self) -> u64 {
        self.max_list_length
    }

    /// Maximum total fixed die values across all sample declarations.
    #[must_use]
    pub const fn max_sample_values(self) -> u64 {
        self.max_sample_values
    }

    /// Maximum aggregate input list values in one preflight.
    #[must_use]
    pub const fn max_input_list_values(self) -> u64 {
        self.max_input_list_values
    }

    /// Maximum work units for manual binding validation and pure evaluation.
    #[must_use]
    pub const fn max_work_units(self) -> u64 {
        self.max_work_units
    }
}

impl Default for ProfileLimits {
    fn default() -> Self {
        Self {
            max_inputs: 32,
            max_samples: 8,
            max_derived: 256,
            max_outputs: 64,
            max_list_length: 1_024,
            max_sample_values: 4_096,
            max_input_list_values: 4_096,
            max_work_units: 100_000,
        }
    }
}

/// Stable input-slot identity, positional in the immutable ordered schema.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InputId(u32);

impl InputId {
    /// Zero-based slot in [`Profile::inputs`].
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// Stable ordered sampled-role identity.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SampleId(u32);

impl SampleId {
    /// Zero-based slot in [`Profile::samples`].
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// Stable derived-value identity, assigned by declaration order.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DerivedId(u32);

impl DerivedId {
    /// Zero-based slot in [`Profile::derived`].
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// Stable exposed-output identity, assigned by declaration order.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct OutputId(u32);

impl OutputId {
    /// Zero-based slot in [`Profile::outputs`].
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// A typed reference into immutable profile inputs, samples, or earlier derived
/// slots. IDs are positional within their named profile definition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueRef {
    /// Caller-supplied input slot.
    Input(InputId),
    /// Entire ordered raw sequence from one declared sampled pool.
    SampleList(SampleId),
    /// One zero-based face in a declared sampled pool.
    SampleIndex { sample: SampleId, index: u64 },
    /// Earlier derived operation. Forward and cyclic references are invalid.
    Derived(DerivedId),
}

/// Integer comparison used by pure typed profile operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntegerComparison {
    /// Equality.
    Equal,
    /// Inequality.
    NotEqual,
    /// Strictly less.
    Less,
    /// Less than or equal.
    LessOrEqual,
    /// Strictly greater.
    Greater,
    /// Greater than or equal.
    GreaterOrEqual,
}

impl IntegerComparison {
    pub(crate) const fn matches(self, left: i128, right: i128) -> bool {
        match self {
            Self::Equal => left == right,
            Self::NotEqual => left != right,
            Self::Less => left < right,
            Self::LessOrEqual => left <= right,
            Self::Greater => left > right,
            Self::GreaterOrEqual => left >= right,
        }
    }
}

/// One ordered condition/result pair in a finite, nonrecursive decision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecisionCase {
    /// Boolean condition; cases are tested in declaration order.
    pub condition: ValueRef,
    /// Result reference evaluated only when this case is selected.
    pub result: ValueRef,
}

/// A reusable, restricted pure typed operation. Every operation is fixed and
/// has finite, statically validated references; no callbacks or scripting exist.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PureOperation {
    /// Sum all signed integers in a borrowed input or sampled list.
    Sum { values: ValueRef },
    /// Return a fixed zero-based element of an integer list.
    Index { values: ValueRef, index: u64 },
    /// Checked signed addition.
    Add { left: ValueRef, right: ValueRef },
    /// Checked signed subtraction.
    Subtract { left: ValueRef, right: ValueRef },
    /// Checked signed multiplication.
    Multiply { left: ValueRef, right: ValueRef },
    /// Checked signum (`-1`, `0`, or `1`).
    Sign { value: ValueRef },
    /// Checked absolute value (`i128::MIN` is an error).
    Absolute { value: ValueRef },
    /// Compare signed integers.
    Compare {
        left: ValueRef,
        comparison: IntegerComparison,
        right: ValueRef,
    },
    /// Inclusive `lower <= value <= upper` comparison.
    InInclusiveRange {
        value: ValueRef,
        lower: ValueRef,
        upper: ValueRef,
    },
    /// Clamp a signed integer to an inclusive range.
    Clamp {
        value: ValueRef,
        lower: ValueRef,
        upper: ValueRef,
    },
    /// Apply an optional inclusive range; `None` leaves the value unchanged.
    ClampOptionalRange { value: ValueRef, range: ValueRef },
    /// Boolean negation.
    BooleanNot { value: ValueRef },
    /// Eager Boolean conjunction. Use a finite decision for lazy guards.
    BooleanAnd { left: ValueRef, right: ValueRef },
    /// Eager Boolean disjunction. Use a finite decision for lazy guards.
    BooleanOr { left: ValueRef, right: ValueRef },
    /// Inspect whether an optional integer has a value.
    OptionalIntegerIsSome { value: ValueRef },
    /// Extract an optional integer, failing if it is absent.
    OptionalIntegerExtract { value: ValueRef },
    /// Use the fallback only when the optional integer is absent.
    OptionalIntegerOr { value: ValueRef, fallback: ValueRef },
    /// First true condition wins; only its result is evaluated. `fallback` is
    /// mandatory, making the finite decision complete for every input.
    Decision {
        cases: Vec<DecisionCase>,
        fallback: ValueRef,
    },
    /// Find a unique distinct list value occurring at least `minimum` times;
    /// no qualifying value produces `None`, multiple values are an error.
    UniqueFrequency { values: ValueRef, minimum: u64 },
    /// Find the first maximal list element among candidate indices in explicit
    /// priority order. The returned optional integer is the selected list index.
    FirstMaximum {
        values: ValueRef,
        priority_indices: Vec<u32>,
    },
}

/// Immutable declaration for one role-addressable fixed pool.
#[derive(Debug)]
pub struct SampleDeclaration {
    name: String,
    expression: Expression,
}

impl SampleDeclaration {
    /// Stable role name within the profile.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Existing, already validated FDN expression retained by this declaration.
    #[must_use]
    pub const fn expression(&self) -> &Expression {
        &self.expression
    }

    /// The fixed, unmodified underlying pool.
    #[must_use]
    pub fn pool(&self) -> &DicePool {
        let crate::fdn::ScalarNode::DicePool(pool) = &self.expression.nodes()[0] else {
            unreachable!("sample expressions are validated at profile construction")
        };
        pool
    }

    /// Required number of raw face values in its external ordered binding.
    #[must_use]
    pub fn expected_value_count(&self) -> u64 {
        self.pool().count
    }

    /// Typed value exposed by this sample role.
    #[must_use]
    pub const fn expected_type(&self) -> ValueType {
        ValueType::IntegerList
    }

    /// Borrow the ordered face definition used for manual membership checks.
    #[must_use]
    pub fn faces(&self) -> &PoolFaces {
        &self.pool().faces
    }
}

/// One typed input field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InputDefinition {
    name: String,
    input_type: InputType,
}

impl InputDefinition {
    /// Stable schema name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Immutable expected input type and slot list cap.
    #[must_use]
    pub const fn input_type(&self) -> InputType {
        self.input_type
    }
}

/// One derived operation and its statically inferred result type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DerivedDefinition {
    name: String,
    operation: PureOperation,
    value_type: ValueType,
    list_bound: Option<u64>,
}

impl DerivedDefinition {
    /// Stable derived fact name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Typed declarative operation, inspectable without mutability.
    #[must_use]
    pub const fn operation(&self) -> &PureOperation {
        &self.operation
    }

    /// Statically validated result type.
    #[must_use]
    pub const fn value_type(&self) -> ValueType {
        self.value_type
    }

    pub(crate) const fn list_bound(&self) -> Option<u64> {
        self.list_bound
    }
}

/// One named typed output, referring to an input, raw sample, or derived fact.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutputDefinition {
    name: String,
    source: ValueRef,
    value_type: ValueType,
}

impl OutputDefinition {
    /// Stable output name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Immutable typed source reference.
    #[must_use]
    pub const fn source(&self) -> ValueRef {
        self.source
    }

    /// Statically validated output type.
    #[must_use]
    pub const fn value_type(&self) -> ValueType {
        self.value_type
    }
}

/// Immutable, validated and inspectable typed FDN rule profile.
#[derive(Debug)]
pub struct Profile {
    identity: ProfileIdentity,
    limits: ProfileLimits,
    inputs: Vec<InputDefinition>,
    samples: Vec<SampleDeclaration>,
    derived: Vec<DerivedDefinition>,
    outputs: Vec<OutputDefinition>,
    sample_value_count: u64,
}

impl Profile {
    /// Stable caller namespace, id, and nonzero profile-definition version.
    #[must_use]
    pub const fn identity(&self) -> &ProfileIdentity {
        &self.identity
    }

    /// Immutable construction and evaluation bounds.
    #[must_use]
    pub const fn limits(&self) -> ProfileLimits {
        self.limits
    }

    /// Ordered borrowed input declarations and expected types.
    #[must_use]
    pub fn inputs(&self) -> &[InputDefinition] {
        &self.inputs
    }

    /// Ordered sampled declarations; bindings use exactly this order.
    #[must_use]
    pub fn samples(&self) -> &[SampleDeclaration] {
        &self.samples
    }

    /// Ordered immutable typed pure-operation IR.
    #[must_use]
    pub fn derived(&self) -> &[DerivedDefinition] {
        &self.derived
    }

    /// Ordered declared outputs, including requested intermediate facts.
    #[must_use]
    pub fn outputs(&self) -> &[OutputDefinition] {
        &self.outputs
    }

    /// Return the stable identity for a declared output's zero-based index.
    ///
    /// Returns `None` when `index` cannot be represented as a platform index or
    /// does not identify a declared output.
    #[must_use]
    pub fn output_id(&self, index: u32) -> Option<OutputId> {
        let slot = usize::try_from(index).ok()?;
        self.outputs.get(slot).map(|_| OutputId(index))
    }

    /// Declared total number of individual raw sample values across pools.
    #[must_use]
    pub const fn sample_value_count(&self) -> u64 {
        self.sample_value_count
    }

    /// Reusable no-RNG validation of typed options and collective input/sample
    /// shape. Invoke before sampling; the returned token carries validated
    /// inputs and may later consume externally evaluated FDN raw sequences.
    pub fn preflight<'p, 'a>(
        &'p self,
        inputs: &'a [InputValue<'a>],
        limits: PreflightLimits,
    ) -> Result<ProfilePreflight<'p, 'a>, ProfileError> {
        super::validation::preflight(self, inputs, limits)
    }
}

/// Per-call caps layered under the immutable profile's own limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreflightLimits {
    max_sample_values: u64,
    max_input_list_values: u64,
    max_work_units: u64,
}

impl PreflightLimits {
    /// Construct per-call caps no greater than profile hard ceilings.
    pub fn new(
        max_sample_values: u64,
        max_input_list_values: u64,
        max_work_units: u64,
    ) -> Result<Self, ProfileError> {
        if max_sample_values == 0
            || max_sample_values > MAX_PROFILE_SAMPLE_VALUES
            || max_input_list_values == 0
            || max_input_list_values > MAX_PROFILE_INPUT_LIST_VALUES
            || max_work_units == 0
            || max_work_units > MAX_PROFILE_WORK_UNITS
        {
            return Err(ProfileError::InvalidLimits);
        }
        Ok(Self {
            max_sample_values,
            max_input_list_values,
            max_work_units,
        })
    }

    /// Per-call maximum total raw sample shape.
    #[must_use]
    pub const fn max_sample_values(self) -> u64 {
        self.max_sample_values
    }

    /// Per-call maximum aggregate integer-list input length.
    #[must_use]
    pub const fn max_input_list_values(self) -> u64 {
        self.max_input_list_values
    }

    /// Per-call maximum evaluator work units.
    #[must_use]
    pub const fn max_work_units(self) -> u64 {
        self.max_work_units
    }
}

impl Default for PreflightLimits {
    fn default() -> Self {
        Self {
            max_sample_values: MAX_PROFILE_SAMPLE_VALUES,
            max_input_list_values: MAX_PROFILE_INPUT_LIST_VALUES,
            max_work_units: MAX_PROFILE_WORK_UNITS,
        }
    }
}

/// Successful no-RNG preflight. It proves all input types, slot caps, optional
/// range constraints, collective fixed sample shape, and knowable demanded pure
/// failures before any sampling.
#[derive(Debug)]
pub struct ProfilePreflight<'p, 'a> {
    pub(crate) profile: &'p Profile,
    pub(crate) inputs: &'a [InputValue<'a>],
    pub(crate) work_limit: u64,
    pub(crate) input_list_values: u64,
    pub(crate) minimum_work_units: u64,
}

impl<'p, 'a> ProfilePreflight<'p, 'a> {
    /// Reborrow this validated plan for a shorter-lived set of sampled values.
    ///
    /// This is useful when bindings borrow values owned by a sampling result:
    /// the reborrowed plan and those bindings can share the shorter lifetime
    /// required by [`ProfilePreflight::evaluate`](super::ProfilePreflight::evaluate).
    #[must_use]
    pub fn reborrow<'s>(&'s self) -> ProfilePreflight<'p, 's>
    where
        'a: 's,
    {
        ProfilePreflight {
            profile: self.profile,
            inputs: self.inputs,
            work_limit: self.work_limit,
            input_list_values: self.input_list_values,
            minimum_work_units: self.minimum_work_units,
        }
    }

    /// Exact total fixed raw-value count that subsequent sample bindings must contain.
    #[must_use]
    pub const fn sample_value_count(&self) -> u64 {
        self.profile.sample_value_count
    }

    /// Aggregate count of borrowed input-list values validated by preflight.
    #[must_use]
    pub const fn input_list_value_count(&self) -> u64 {
        self.input_list_values
    }

    /// Conservative lower-bound work needed for declared sample validation and
    /// necessarily demanded pure operations. Shared dependencies are counted
    /// once; sample-dependent lazy edges are deferred. This is not final runtime
    /// usage, which is independently reported by `ProfileEvaluation`.
    #[must_use]
    pub const fn minimum_work_units(&self) -> u64 {
        self.minimum_work_units
    }

    /// Effective work limit, the lower of immutable profile and per-call caps.
    #[must_use]
    pub const fn work_limit(&self) -> u64 {
        self.work_limit
    }
}

/// One explicit external raw face sequence in declaration order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SampleBinding<'a> {
    values: &'a [i128],
}

impl<'a> SampleBinding<'a> {
    /// Bind one borrowed sequence of raw signed face values.
    #[must_use]
    pub const fn new(values: &'a [i128]) -> Self {
        Self { values }
    }

    /// Borrow the supplied values without copying.
    #[must_use]
    pub const fn values(self) -> &'a [i128] {
        self.values
    }
}

/// Builder for one immutable, validated profile v1 definition.
#[derive(Debug)]
pub struct ProfileBuilder {
    identity: ProfileIdentity,
    limits: ProfileLimits,
    inputs: Vec<InputDefinition>,
    samples: Vec<SampleDeclaration>,
    derived: Vec<DerivedDefinition>,
    outputs: Vec<OutputDefinition>,
    sample_value_count: u64,
}

impl ProfileBuilder {
    /// Start a profile with stable caller identity and safe default bounds.
    pub fn new(
        namespace: impl Into<String>,
        identifier: impl Into<String>,
        version: u32,
    ) -> Result<Self, ProfileError> {
        Self::with_limits(namespace, identifier, version, ProfileLimits::default())
    }

    /// Start a profile with stable identity and stricter explicit bounds.
    pub fn with_limits(
        namespace: impl Into<String>,
        identifier: impl Into<String>,
        version: u32,
        limits: ProfileLimits,
    ) -> Result<Self, ProfileError> {
        let identity = ProfileIdentity::new(namespace, identifier, version)?;
        Ok(Self {
            identity,
            limits,
            inputs: Vec::new(),
            samples: Vec::new(),
            derived: Vec::new(),
            outputs: Vec::new(),
            sample_value_count: 0,
        })
    }

    /// Append an ordered typed input slot.
    pub fn add_input(
        &mut self,
        name: impl Into<String>,
        input_type: InputType,
    ) -> Result<InputId, ProfileError> {
        let name = checked_name(name.into())?;
        let attempted = self.inputs.len() as u64 + 1;
        check_definition_limit("input slots", u64::from(self.limits.max_inputs), attempted)?;
        if self.inputs.iter().any(|entry| entry.name == name) {
            return Err(ProfileError::DuplicateName { category: 0 });
        }
        if let InputType::IntegerList { max_len } = input_type
            && max_len > self.limits.max_list_length
        {
            return Err(ProfileError::DefinitionLimit {
                resource: "input list length",
                limit: self.limits.max_list_length,
                attempted: max_len,
            });
        }
        let id = InputId(u32::try_from(self.inputs.len()).map_err(|_| {
            ProfileError::InvalidDefinition {
                reason: "input identity representation exhausted",
            }
        })?);
        self.inputs
            .try_reserve(1)
            .map_err(|_| ProfileError::AllocationFailed {
                collection: "input declarations",
            })?;
        self.inputs.push(InputDefinition { name, input_type });
        Ok(id)
    }

    /// Append an ordered role-addressable FDN sample declaration. The supplied
    /// expression is retained and must be exactly one unmodified fixed pool.
    pub fn add_sample(
        &mut self,
        name: impl Into<String>,
        expression: Expression,
    ) -> Result<SampleId, ProfileError> {
        let name = checked_name(name.into())?;
        check_definition_limit(
            "sample declarations",
            u64::from(self.limits.max_samples),
            self.samples.len() as u64 + 1,
        )?;
        if self.samples.iter().any(|entry| entry.name == name) {
            return Err(ProfileError::DuplicateName { category: 1 });
        }
        let pool = fixed_unmodified_pool(&expression)?;
        let next_total = self.sample_value_count.checked_add(pool.count).ok_or(
            ProfileError::DefinitionLimit {
                resource: "sample values",
                limit: self.limits.max_sample_values,
                attempted: u64::MAX,
            },
        )?;
        check_definition_limit(
            "total fixed sample values",
            self.limits.max_sample_values,
            next_total,
        )?;
        let id = SampleId(u32::try_from(self.samples.len()).map_err(|_| {
            ProfileError::InvalidDefinition {
                reason: "sample identity representation exhausted",
            }
        })?);
        self.samples
            .try_reserve(1)
            .map_err(|_| ProfileError::AllocationFailed {
                collection: "sample declarations",
            })?;
        self.samples.push(SampleDeclaration { name, expression });
        self.sample_value_count = next_total;
        Ok(id)
    }

    /// Append an operation referencing only already-declared input, sample, and
    /// derived slots. Its result type is inferred and fixed immediately.
    pub fn add_derived(
        &mut self,
        name: impl Into<String>,
        operation: PureOperation,
    ) -> Result<DerivedId, ProfileError> {
        let name = checked_name(name.into())?;
        check_definition_limit(
            "derived operations",
            u64::from(self.limits.max_derived),
            self.derived.len() as u64 + 1,
        )?;
        if self.derived.iter().any(|entry| entry.name == name) {
            return Err(ProfileError::DuplicateName { category: 2 });
        }
        let (value_type, list_bound) = infer_operation(
            &operation,
            &self.inputs,
            &self.samples,
            &self.derived,
            self.limits,
        )?;
        let id = DerivedId(u32::try_from(self.derived.len()).map_err(|_| {
            ProfileError::InvalidDefinition {
                reason: "derived identity representation exhausted",
            }
        })?);
        self.derived
            .try_reserve(1)
            .map_err(|_| ProfileError::AllocationFailed {
                collection: "derived declarations",
            })?;
        self.derived.push(DerivedDefinition {
            name,
            operation,
            value_type,
            list_bound,
        });
        Ok(id)
    }

    /// Append a named output that exposes any statically typed profile value.
    pub fn add_output(
        &mut self,
        name: impl Into<String>,
        source: ValueRef,
    ) -> Result<OutputId, ProfileError> {
        let name = checked_name(name.into())?;
        check_definition_limit(
            "output slots",
            u64::from(self.limits.max_outputs),
            self.outputs.len() as u64 + 1,
        )?;
        if self.outputs.iter().any(|entry| entry.name == name) {
            return Err(ProfileError::DuplicateName { category: 3 });
        }
        let value_type = validate_value_ref(
            source,
            &self.inputs,
            &self.samples,
            &self.derived,
            self.derived.len(),
        )?
        .0;
        let id = OutputId(u32::try_from(self.outputs.len()).map_err(|_| {
            ProfileError::InvalidDefinition {
                reason: "output identity representation exhausted",
            }
        })?);
        self.outputs
            .try_reserve(1)
            .map_err(|_| ProfileError::AllocationFailed {
                collection: "output declarations",
            })?;
        self.outputs.push(OutputDefinition {
            name,
            source,
            value_type,
        });
        Ok(id)
    }

    /// Validate completeness and consume the builder into immutable profile data.
    pub fn build(self) -> Result<Profile, ProfileError> {
        if self.outputs.is_empty() {
            return Err(ProfileError::InvalidDefinition {
                reason: "profile must expose at least one typed output",
            });
        }
        // Recheck all output references as a final whole-definition validation.
        for output in &self.outputs {
            let actual = validate_value_ref(
                output.source,
                &self.inputs,
                &self.samples,
                &self.derived,
                self.derived.len(),
            )?
            .0;
            if actual != output.value_type {
                return Err(ProfileError::TypeMismatch {
                    expected: output.value_type,
                    actual,
                });
            }
        }
        Ok(Profile {
            identity: self.identity,
            limits: self.limits,
            inputs: self.inputs,
            samples: self.samples,
            derived: self.derived,
            outputs: self.outputs,
            sample_value_count: self.sample_value_count,
        })
    }
}

pub(crate) fn fixed_unmodified_pool(expression: &Expression) -> Result<&DicePool, ProfileError> {
    if expression.nodes().len() != 1 || expression.root().as_u32() != 0 {
        return Err(ProfileError::InvalidDefinition {
            reason: "sample declaration must contain exactly one fixed dice-pool expression",
        });
    }
    let crate::fdn::ScalarNode::DicePool(pool) = &expression.nodes()[0] else {
        return Err(ProfileError::InvalidDefinition {
            reason: "sample declaration root must be a fixed dice pool",
        });
    };
    if !pool.modifiers.is_empty() {
        return Err(ProfileError::InvalidDefinition {
            reason: "sample declaration pool modifiers are not addressable in profile v1",
        });
    }
    Ok(pool)
}

fn checked_name(name: String) -> Result<String, ProfileError> {
    if !valid_identifier(&name) {
        return Err(ProfileError::InvalidName);
    }
    Ok(name)
}

fn valid_identity_part(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value.as_bytes()[value.len() - 1].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.as_bytes()[0].is_ascii_alphabetic()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn check_definition_limit(
    resource: &'static str,
    limit: u64,
    attempted: u64,
) -> Result<(), ProfileError> {
    if attempted > limit {
        return Err(ProfileError::DefinitionLimit {
            resource,
            limit,
            attempted,
        });
    }
    Ok(())
}
