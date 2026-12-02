//! Bounded RNG-free evaluation of validated profile IR and explicit raw bindings.

use alloc::vec::Vec;

use super::definition::{
    DerivedId, InputValue, IntegerRange, OutputId, PreflightLimits, Profile, ProfilePreflight,
    PureOperation, SampleBinding, ValueRef, ValueType,
};
use super::error::{ProfileError, SampleBindingProblem};
use crate::fdn::PoolFaces;

/// Borrowed or scalar value emitted by a pure profile evaluation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileValue<'a> {
    /// Signed integer.
    Integer(i128),
    /// Borrowed ordered integer sequence (never copied by evaluation).
    IntegerList(&'a [i128]),
    /// Boolean.
    Boolean(bool),
    /// Optional signed integer.
    OptionalInteger(Option<i128>),
    /// Optional inclusive range.
    OptionalIntegerRange(Option<IntegerRange>),
}

impl<'a> ProfileValue<'a> {
    /// Static runtime kind.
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

    /// Return the integer payload if this is an integer value.
    #[must_use]
    pub const fn as_integer(self) -> Option<i128> {
        if let Self::Integer(value) = self {
            Some(value)
        } else {
            None
        }
    }

    /// Borrow the list payload if this is an integer list.
    #[must_use]
    pub const fn as_integer_list(self) -> Option<&'a [i128]> {
        if let Self::IntegerList(values) = self {
            Some(values)
        } else {
            None
        }
    }

    /// Return the Boolean payload if this is a Boolean value.
    #[must_use]
    pub const fn as_boolean(self) -> Option<bool> {
        if let Self::Boolean(value) = self {
            Some(value)
        } else {
            None
        }
    }

    /// Return the optional-integer payload if this is that type.
    #[must_use]
    pub const fn as_optional_integer(self) -> Option<Option<i128>> {
        if let Self::OptionalInteger(value) = self {
            Some(value)
        } else {
            None
        }
    }
}

/// Successful pure profile result. Output declarations are materialized in
/// order; intermediate derived values are inspectable when demanded by outputs.
#[derive(Debug)]
pub struct ProfileEvaluation<'p, 'a> {
    profile: &'p Profile,
    derived: Vec<Option<ProfileValue<'a>>>,
    outputs: Vec<ProfileValue<'a>>,
    work_units: u64,
}

impl<'p, 'a> ProfileEvaluation<'p, 'a> {
    /// Stable profile identity used to evaluate these facts.
    #[must_use]
    pub const fn profile(&self) -> &'p Profile {
        self.profile
    }

    /// Borrow all outputs in declaration order.
    #[must_use]
    pub fn outputs(&self) -> &[ProfileValue<'a>] {
        &self.outputs
    }

    /// Get a typed named output by stable declaration slot.
    #[must_use]
    pub fn output(&self, id: OutputId) -> Option<ProfileValue<'a>> {
        self.outputs.get(id.index() as usize).copied()
    }

    /// Get the value of a demanded derived node. A `None` result means the
    /// node was a result of an unselected lazy decision branch and was not run.
    #[must_use]
    pub fn derived_value(&self, id: DerivedId) -> Option<ProfileValue<'a>> {
        self.derived.get(id.index() as usize).copied().flatten()
    }

    /// Work units charged for manual membership validation and pure evaluation.
    #[must_use]
    pub const fn work_units(&self) -> u64 {
        self.work_units
    }
}

impl<'p, 'a> ProfilePreflight<'p, 'a> {
    /// Bind one external face sequence per declared sample and execute all
    /// requested outputs through the canonical RNG-free pure evaluator.
    pub fn evaluate(
        self,
        bindings: &'a [SampleBinding<'a>],
    ) -> Result<ProfileEvaluation<'p, 'a>, ProfileError> {
        evaluate_preflight(self, bindings)
    }
}

impl Profile {
    /// Convenience path for explicitly bound raw values. Call [`Profile::preflight`]
    /// separately when options must be rejected before external sampling.
    pub fn evaluate<'p, 'a>(
        &'p self,
        inputs: &'a [InputValue<'a>],
        bindings: &'a [SampleBinding<'a>],
    ) -> Result<ProfileEvaluation<'p, 'a>, ProfileError> {
        self.preflight(inputs, PreflightLimits::default())?
            .evaluate(bindings)
    }
}

fn evaluate_preflight<'p, 'a>(
    preflight: ProfilePreflight<'p, 'a>,
    bindings: &'a [SampleBinding<'a>],
) -> Result<ProfileEvaluation<'p, 'a>, ProfileError> {
    let profile = preflight.profile;
    if bindings.len() != profile.samples().len() {
        return Err(ProfileError::SampleBindingCount {
            expected: profile.samples().len(),
            actual: bindings.len(),
        });
    }
    let mut work = Work::new(preflight.work_limit);
    validate_sample_bindings(profile, bindings, &mut work)?;

    let mut derived = Vec::new();
    derived
        .try_reserve_exact(profile.derived().len())
        .map_err(|_| ProfileError::AllocationFailed {
            collection: "derived evaluation cache",
        })?;
    derived.resize(profile.derived().len(), None);

    let mut stack = Vec::new();
    stack
        .try_reserve_exact(profile.derived().len())
        .map_err(|_| ProfileError::AllocationFailed {
            collection: "iterative evaluation stack",
        })?;

    let mut outputs = Vec::new();
    outputs
        .try_reserve_exact(profile.outputs().len())
        .map_err(|_| ProfileError::AllocationFailed {
            collection: "profile outputs",
        })?;

    for output in profile.outputs() {
        let value = evaluate_reference(
            output.source(),
            profile,
            preflight.inputs,
            bindings,
            &mut derived,
            &mut stack,
            &mut work,
        )?;
        outputs.push(value);
    }
    Ok(ProfileEvaluation {
        profile,
        derived,
        outputs,
        work_units: work.used,
    })
}

fn validate_sample_bindings(
    profile: &Profile,
    bindings: &[SampleBinding<'_>],
    work: &mut Work,
) -> Result<(), ProfileError> {
    for (sample_index, (declaration, binding)) in profile.samples().iter().zip(bindings).enumerate()
    {
        let expected = declaration.expected_value_count();
        if u64::try_from(binding.values().len()).unwrap_or(u64::MAX) != expected {
            return Err(ProfileError::InvalidSampleBinding {
                sample: sample_index as u32,
                problem: SampleBindingProblem::Length,
                value: None,
            });
        }
        for &value in binding.values() {
            work.charge(1)?;
            let valid = match declaration.faces() {
                PoolFaces::Standard { sides } => value >= 1 && value <= i128::from(*sides),
                PoolFaces::Percentile => (1..=100).contains(&value),
                PoolFaces::Fate => matches!(value, -1..=1),
                PoolFaces::Custom(faces) => {
                    let mut found = false;
                    for face in faces {
                        work.charge(1)?;
                        if *face == value {
                            found = true;
                            break;
                        }
                    }
                    found
                }
            };
            if !valid {
                let problem = if matches!(
                    declaration.faces(),
                    PoolFaces::Standard { .. } | PoolFaces::Percentile
                ) {
                    SampleBindingProblem::OutOfRange
                } else {
                    SampleBindingProblem::FaceNotDeclared
                };
                return Err(ProfileError::InvalidSampleBinding {
                    sample: sample_index as u32,
                    problem,
                    value: Some(value),
                });
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Work {
    used: u64,
    limit: u64,
}

impl Work {
    const fn new(limit: u64) -> Self {
        Self { used: 0, limit }
    }

    fn charge(&mut self, amount: u64) -> Result<(), ProfileError> {
        let attempted = self
            .used
            .checked_add(amount)
            .ok_or(ProfileError::WorkLimit {
                limit: self.limit,
                attempted: u64::MAX,
            })?;
        if attempted > self.limit {
            return Err(ProfileError::WorkLimit {
                limit: self.limit,
                attempted,
            });
        }
        self.used = attempted;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct EvalFrame {
    node: usize,
    phase: u8,
    cursor: usize,
    case_index: usize,
    selected: Option<ValueRef>,
}

impl EvalFrame {
    const fn new(node: usize) -> Self {
        Self {
            node,
            phase: 0,
            cursor: 0,
            case_index: 0,
            selected: None,
        }
    }
}

#[derive(Clone, Copy)]
enum PreflightValue<'a> {
    Unknown,
    Known(ProfileValue<'a>),
}

#[derive(Clone, Copy)]
enum PreflightState<'a> {
    Unvisited,
    Visiting,
    Done(PreflightValue<'a>),
}

/// Prove input-only failures and a conservative lower bound for all outputs,
/// while deferring branches whose conditions depend on sampled values.
/// Known eager operations go through `apply_eager`, the evaluator's canonical
/// operation implementation. Unknown values carry no fabricated sample data.
pub(crate) fn preflight_work<'a>(
    profile: &Profile,
    inputs: &[InputValue<'a>],
    work_limit: u64,
) -> Result<u64, ProfileError> {
    let mut work = Work::new(work_limit);
    charge_repeated(&mut work, profile.sample_value_count())?;

    let mut states = Vec::new();
    states
        .try_reserve_exact(profile.derived().len())
        .map_err(|_| ProfileError::AllocationFailed {
            collection: "preflight abstract-value states",
        })?;
    states.resize(profile.derived().len(), PreflightState::Unvisited);

    let mut known_values = Vec::new();
    known_values
        .try_reserve_exact(profile.derived().len())
        .map_err(|_| ProfileError::AllocationFailed {
            collection: "preflight known-value cache",
        })?;
    known_values.resize(profile.derived().len(), None);

    let mut stack = Vec::new();
    stack
        .try_reserve_exact(profile.derived().len())
        .map_err(|_| ProfileError::AllocationFailed {
            collection: "preflight analysis stack",
        })?;

    for output in profile.outputs() {
        let source = output.source();
        push_preflight_dependency(source, &mut states, &mut stack)?;
        preflight_stack(
            profile,
            inputs,
            &mut states,
            &mut known_values,
            &mut stack,
            &mut work,
        )?;
    }
    Ok(work.used)
}

fn preflight_stack<'a>(
    profile: &Profile,
    inputs: &[InputValue<'a>],
    states: &mut [PreflightState<'a>],
    known_values: &mut [Option<ProfileValue<'a>>],
    stack: &mut Vec<EvalFrame>,
    work: &mut Work,
) -> Result<(), ProfileError> {
    while let Some(mut frame) = stack.last().copied() {
        let operation = profile.derived()[frame.node].operation();
        match frame.phase {
            0 => {
                frame.phase = match operation {
                    PureOperation::Decision { .. } => 10,
                    PureOperation::OptionalIntegerOr { .. } => 20,
                    _ => 1,
                };
                *stack.last_mut().expect("preflight stack is nonempty") = frame;
            }
            1 => {
                if let Some(dependency) = eager_dependency(operation, frame.cursor) {
                    frame.cursor += 1;
                    *stack.last_mut().expect("preflight stack is nonempty") = frame;
                    push_preflight_dependency(dependency, states, stack)?;
                } else {
                    let value = preflight_eager_value(
                        operation,
                        profile,
                        inputs,
                        states,
                        known_values,
                        work,
                    )?;
                    states[frame.node] = PreflightState::Done(value);
                    known_values[frame.node] = match value {
                        PreflightValue::Known(value) => Some(value),
                        PreflightValue::Unknown => None,
                    };
                    stack.pop();
                }
            }
            10 => {
                if frame.selected.is_none() {
                    let PureOperation::Decision { cases, fallback } = operation else {
                        return Err(ProfileError::InvalidDefinition {
                            reason: "preflight decision changed operation kind",
                        });
                    };
                    if frame.case_index >= cases.len() {
                        frame.selected = Some(*fallback);
                        *stack.last_mut().expect("preflight stack is nonempty") = frame;
                        continue;
                    }
                    let condition_ref = cases[frame.case_index].condition;
                    if !preflight_reference_ready(condition_ref, states)? {
                        *stack.last_mut().expect("preflight stack is nonempty") = frame;
                        push_preflight_dependency(condition_ref, states, stack)?;
                        continue;
                    }
                    work.charge(1)?;
                    match known_preflight_value(condition_ref, inputs, states)? {
                        Some(ProfileValue::Boolean(true)) => {
                            frame.selected = Some(cases[frame.case_index].result);
                            *stack.last_mut().expect("preflight stack is nonempty") = frame;
                        }
                        Some(ProfileValue::Boolean(false)) => {
                            frame.case_index += 1;
                            *stack.last_mut().expect("preflight stack is nonempty") = frame;
                        }
                        None => {
                            // The condition is demanded, but neither this case's
                            // result nor later cases are guaranteed to be selected.
                            // A successful decision always incurs its final unit.
                            work.charge(1)?;
                            states[frame.node] = PreflightState::Done(PreflightValue::Unknown);
                            stack.pop();
                        }
                        Some(_) => {
                            return Err(ProfileError::InvalidDefinition {
                                reason: "validated decision condition is not Boolean",
                            });
                        }
                    }
                } else {
                    frame.phase = 11;
                    *stack.last_mut().expect("preflight stack is nonempty") = frame;
                }
            }
            11 => {
                let selected = frame.selected.ok_or(ProfileError::InvalidDefinition {
                    reason: "preflight decision has no selected result",
                })?;
                if !preflight_reference_ready(selected, states)? {
                    push_preflight_dependency(selected, states, stack)?;
                    continue;
                }
                let value = known_preflight_value(selected, inputs, states)?
                    .map_or(PreflightValue::Unknown, PreflightValue::Known);
                work.charge(1)?;
                states[frame.node] = PreflightState::Done(value);
                known_values[frame.node] = match value {
                    PreflightValue::Known(value) => Some(value),
                    PreflightValue::Unknown => None,
                };
                stack.pop();
            }
            20 => {
                let PureOperation::OptionalIntegerOr { value, fallback } = operation else {
                    return Err(ProfileError::InvalidDefinition {
                        reason: "preflight optional fallback changed operation kind",
                    });
                };
                if !preflight_reference_ready(*value, states)? {
                    *stack.last_mut().expect("preflight stack is nonempty") = frame;
                    push_preflight_dependency(*value, states, stack)?;
                    continue;
                }
                match known_preflight_value(*value, inputs, states)? {
                    Some(ProfileValue::OptionalInteger(Some(value))) => {
                        work.charge(1)?;
                        states[frame.node] = PreflightState::Done(PreflightValue::Known(
                            ProfileValue::Integer(value),
                        ));
                        known_values[frame.node] = Some(ProfileValue::Integer(value));
                        stack.pop();
                    }
                    Some(ProfileValue::OptionalInteger(None)) => {
                        frame.phase = 21;
                        frame.selected = Some(*fallback);
                        *stack.last_mut().expect("preflight stack is nonempty") = frame;
                    }
                    None => {
                        // The fallback is lazy and may not be demanded at runtime.
                        work.charge(1)?;
                        states[frame.node] = PreflightState::Done(PreflightValue::Unknown);
                        stack.pop();
                    }
                    Some(_) => {
                        return Err(ProfileError::InvalidDefinition {
                            reason: "validated optional fallback source is not optional",
                        });
                    }
                }
            }
            21 => {
                let fallback = frame.selected.ok_or(ProfileError::InvalidDefinition {
                    reason: "preflight optional fallback reference is absent",
                })?;
                if !preflight_reference_ready(fallback, states)? {
                    push_preflight_dependency(fallback, states, stack)?;
                    continue;
                }
                let value = known_preflight_value(fallback, inputs, states)?
                    .map_or(PreflightValue::Unknown, PreflightValue::Known);
                work.charge(1)?;
                states[frame.node] = PreflightState::Done(value);
                known_values[frame.node] = match value {
                    PreflightValue::Known(value) => Some(value),
                    PreflightValue::Unknown => None,
                };
                stack.pop();
            }
            _ => {
                return Err(ProfileError::InvalidDefinition {
                    reason: "invalid preflight analysis frame state",
                });
            }
        }
    }
    Ok(())
}

fn preflight_eager_value<'a>(
    operation: &PureOperation,
    profile: &Profile,
    inputs: &[InputValue<'a>],
    states: &[PreflightState<'a>],
    known_values: &[Option<ProfileValue<'a>>],
    work: &mut Work,
) -> Result<PreflightValue<'a>, ProfileError> {
    let mut cursor = 0;
    let mut all_known = true;
    while let Some(dependency) = eager_dependency(operation, cursor) {
        cursor += 1;
        if known_preflight_value(dependency, inputs, states)?.is_none() {
            all_known = false;
        }
    }
    if !all_known {
        let lower_bound = unknown_operation_work(operation, profile, inputs)?;
        charge_repeated(work, lower_bound)?;
        work.charge(1)?;
        return Ok(PreflightValue::Unknown);
    }

    // Run the canonical eager operation with only the remaining preflight
    // budget. The separate counter bounds analysis work and is never reported
    // as evaluation usage.
    let remaining = work.limit - work.used;
    let mut operation_work = Work::new(remaining);
    let result = apply_eager(operation, inputs, &[], known_values, &mut operation_work);
    work.charge(operation_work.used)?;
    match result {
        Ok(value) => {
            work.charge(1)?;
            Ok(PreflightValue::Known(value))
        }
        Err(ProfileError::WorkLimit { .. }) => {
            // Every eager evaluator charge is one unit. The local counter
            // consumed the remaining budget, so this maps to the global first
            // rejected unit without changing runtime usage accounting.
            Err(ProfileError::WorkLimit {
                limit: work.limit,
                attempted: work.used.saturating_add(1),
            })
        }
        Err(error) => Err(error),
    }
}

fn charge_repeated(work: &mut Work, amount: u64) -> Result<(), ProfileError> {
    for _ in 0..amount {
        work.charge(1)?;
    }
    Ok(())
}

fn unknown_operation_work(
    operation: &PureOperation,
    profile: &Profile,
    inputs: &[InputValue<'_>],
) -> Result<u64, ProfileError> {
    match operation {
        PureOperation::Sum { values } => preflight_list_length(*values, profile, inputs),
        PureOperation::Index { .. } => Ok(1),
        PureOperation::UniqueFrequency { values, .. } => {
            let length = preflight_list_length(*values, profile, inputs)?;
            length
                .checked_mul(length)
                .ok_or(ProfileError::ArithmeticOverflow {
                    operation: "unique-frequency preflight work",
                })
        }
        PureOperation::FirstMaximum {
            values,
            priority_indices,
        } => {
            let length = preflight_list_length(*values, profile, inputs)?;
            let mut work = 0_u64;
            for index in priority_indices {
                work += 1;
                if u64::from(*index) >= length {
                    break;
                }
            }
            Ok(work)
        }
        _ => Ok(0),
    }
}

fn preflight_list_length(
    reference: ValueRef,
    profile: &Profile,
    inputs: &[InputValue<'_>],
) -> Result<u64, ProfileError> {
    match reference {
        ValueRef::Input(id) => match inputs.get(id.index() as usize) {
            Some(InputValue::IntegerList(values)) => {
                Ok(u64::try_from(values.len()).unwrap_or(u64::MAX))
            }
            _ => Err(ProfileError::InvalidDefinition {
                reason: "validated list operation has a non-list input",
            }),
        },
        ValueRef::SampleList(id) => profile
            .samples()
            .get(id.index() as usize)
            .map(|sample| sample.expected_value_count())
            .ok_or(ProfileError::InvalidReference {
                reason: "preflight sample list is outside the profile",
            }),
        _ => Err(ProfileError::InvalidDefinition {
            reason: "validated profile list operation has an unsupported list source",
        }),
    }
}

fn push_preflight_dependency<'a>(
    reference: ValueRef,
    states: &mut [PreflightState<'a>],
    stack: &mut Vec<EvalFrame>,
) -> Result<(), ProfileError> {
    if let ValueRef::Derived(id) = reference {
        let index = id.index() as usize;
        match states
            .get_mut(index)
            .ok_or(ProfileError::InvalidReference {
                reason: "preflight derived reference is outside the profile",
            })? {
            PreflightState::Unvisited => {
                stack
                    .try_reserve(1)
                    .map_err(|_| ProfileError::AllocationFailed {
                        collection: "preflight analysis stack",
                    })?;
                states[index] = PreflightState::Visiting;
                stack.push(EvalFrame::new(index));
            }
            PreflightState::Visiting => {
                return Err(ProfileError::InvalidDefinition {
                    reason: "cycle encountered in validated preflight dependencies",
                });
            }
            PreflightState::Done(_) => {}
        }
    }
    Ok(())
}

fn preflight_reference_ready(
    reference: ValueRef,
    states: &[PreflightState<'_>],
) -> Result<bool, ProfileError> {
    match reference {
        ValueRef::Derived(id) => states
            .get(id.index() as usize)
            .map(|state| matches!(state, PreflightState::Done(_)))
            .ok_or(ProfileError::InvalidReference {
                reason: "preflight derived reference is outside the profile",
            }),
        _ => Ok(true),
    }
}

fn known_preflight_value<'a>(
    reference: ValueRef,
    inputs: &[InputValue<'a>],
    states: &[PreflightState<'a>],
) -> Result<Option<ProfileValue<'a>>, ProfileError> {
    match reference {
        ValueRef::Input(id) => match inputs.get(id.index() as usize).copied() {
            Some(InputValue::Integer(value)) => Ok(Some(ProfileValue::Integer(value))),
            Some(InputValue::IntegerList(values)) => Ok(Some(ProfileValue::IntegerList(values))),
            Some(InputValue::Boolean(value)) => Ok(Some(ProfileValue::Boolean(value))),
            Some(InputValue::OptionalInteger(value)) => {
                Ok(Some(ProfileValue::OptionalInteger(value)))
            }
            Some(InputValue::OptionalIntegerRange(value)) => {
                Ok(Some(ProfileValue::OptionalIntegerRange(value)))
            }
            None => Err(ProfileError::InvalidReference {
                reason: "preflight input reference is outside validated inputs",
            }),
        },
        ValueRef::SampleList(_) | ValueRef::SampleIndex { .. } => Ok(None),
        ValueRef::Derived(id) => match states.get(id.index() as usize).copied() {
            Some(PreflightState::Done(PreflightValue::Known(value))) => Ok(Some(value)),
            Some(PreflightState::Done(PreflightValue::Unknown)) => Ok(None),
            Some(PreflightState::Unvisited | PreflightState::Visiting) => {
                Err(ProfileError::InvalidDefinition {
                    reason: "preflight derived dependency was not completed",
                })
            }
            None => Err(ProfileError::InvalidReference {
                reason: "preflight derived reference is outside the profile",
            }),
        },
    }
}

fn evaluate_reference<'a>(
    reference: ValueRef,
    profile: &Profile,
    inputs: &[InputValue<'a>],
    bindings: &[SampleBinding<'a>],
    cache: &mut [Option<ProfileValue<'a>>],
    stack: &mut Vec<EvalFrame>,
    work: &mut Work,
) -> Result<ProfileValue<'a>, ProfileError> {
    if let ValueRef::Derived(id) = reference {
        let index = id.index() as usize;
        if cache.get(index).is_none() {
            return Err(ProfileError::InvalidReference {
                reason: "derived reference is outside the validated profile",
            });
        }
        if cache[index].is_none() {
            stack.push(EvalFrame::new(index));
            evaluate_stack(profile, inputs, bindings, cache, stack, work)?;
        }
    }
    resolve(reference, inputs, bindings, cache)
}

fn evaluate_stack<'a>(
    profile: &Profile,
    inputs: &[InputValue<'a>],
    bindings: &[SampleBinding<'a>],
    cache: &mut [Option<ProfileValue<'a>>],
    stack: &mut Vec<EvalFrame>,
    work: &mut Work,
) -> Result<(), ProfileError> {
    while let Some(mut frame) = stack.last().copied() {
        if cache[frame.node].is_some() {
            stack.pop();
            continue;
        }
        let operation = profile.derived()[frame.node].operation();
        match frame.phase {
            0 => {
                frame.phase = match operation {
                    PureOperation::Decision { .. } => 10,
                    PureOperation::OptionalIntegerOr { .. } => 20,
                    _ => 1,
                };
                *stack.last_mut().expect("evaluation stack is nonempty") = frame;
            }
            1 => {
                if let Some(dependency) = eager_dependency(operation, frame.cursor) {
                    frame.cursor += 1;
                    *stack.last_mut().expect("evaluation stack is nonempty") = frame;
                    ensure_dependency(dependency, cache, stack)?;
                } else {
                    let value = apply_eager(operation, inputs, bindings, cache, work)?;
                    work.charge(1)?;
                    cache[frame.node] = Some(value);
                    stack.pop();
                }
            }
            10 => {
                if frame.selected.is_none() {
                    let PureOperation::Decision { cases, fallback } = operation else {
                        return Err(ProfileError::InvalidDefinition {
                            reason: "validated lazy decision changed operation kind",
                        });
                    };
                    if frame.case_index >= cases.len() {
                        frame.selected = Some(*fallback);
                    } else {
                        let condition_ref = cases[frame.case_index].condition;
                        if !dependency_ready(condition_ref, cache)? {
                            *stack.last_mut().expect("evaluation stack is nonempty") = frame;
                            push_dependency(condition_ref, stack)?;
                            continue;
                        }
                        work.charge(1)?;
                        let condition =
                            expect_bool(resolve(condition_ref, inputs, bindings, cache)?)?;
                        if condition {
                            frame.selected = Some(cases[frame.case_index].result);
                        } else {
                            frame.case_index += 1;
                        }
                    }
                    *stack.last_mut().expect("evaluation stack is nonempty") = frame;
                } else {
                    frame.phase = 11;
                    *stack.last_mut().expect("evaluation stack is nonempty") = frame;
                }
            }
            11 => {
                let selected = frame.selected.ok_or(ProfileError::InvalidDefinition {
                    reason: "complete decision has no selected result",
                })?;
                if !dependency_ready(selected, cache)? {
                    push_dependency(selected, stack)?;
                    continue;
                }
                let value = resolve(selected, inputs, bindings, cache)?;
                work.charge(1)?;
                cache[frame.node] = Some(value);
                stack.pop();
            }
            20 => {
                let PureOperation::OptionalIntegerOr { value, fallback } = operation else {
                    return Err(ProfileError::InvalidDefinition {
                        reason: "validated optional fallback changed operation kind",
                    });
                };
                if !dependency_ready(*value, cache)? {
                    *stack.last_mut().expect("evaluation stack is nonempty") = frame;
                    push_dependency(*value, stack)?;
                    continue;
                }
                match resolve(*value, inputs, bindings, cache)? {
                    ProfileValue::OptionalInteger(Some(value)) => {
                        work.charge(1)?;
                        cache[frame.node] = Some(ProfileValue::Integer(value));
                        stack.pop();
                    }
                    ProfileValue::OptionalInteger(None) => {
                        frame.phase = 21;
                        frame.selected = Some(*fallback);
                        *stack.last_mut().expect("evaluation stack is nonempty") = frame;
                    }
                    _ => return Err(type_invariant(ValueType::OptionalInteger)),
                }
            }
            21 => {
                let fallback = frame.selected.ok_or(ProfileError::InvalidDefinition {
                    reason: "optional integer fallback reference is absent",
                })?;
                if !dependency_ready(fallback, cache)? {
                    push_dependency(fallback, stack)?;
                    continue;
                }
                let value = resolve(fallback, inputs, bindings, cache)?;
                work.charge(1)?;
                cache[frame.node] = Some(value);
                stack.pop();
            }
            _ => {
                return Err(ProfileError::InvalidDefinition {
                    reason: "invalid evaluator frame state",
                });
            }
        }
    }
    Ok(())
}

fn eager_dependency(operation: &PureOperation, index: usize) -> Option<ValueRef> {
    match operation {
        PureOperation::Sum { values }
        | PureOperation::Index { values, .. }
        | PureOperation::UniqueFrequency { values, .. }
        | PureOperation::FirstMaximum { values, .. }
            if index == 0 =>
        {
            Some(*values)
        }
        PureOperation::Add { left, right }
        | PureOperation::Subtract { left, right }
        | PureOperation::Multiply { left, right }
        | PureOperation::Compare { left, right, .. }
        | PureOperation::BooleanAnd { left, right }
        | PureOperation::BooleanOr { left, right } => match index {
            0 => Some(*left),
            1 => Some(*right),
            _ => None,
        },
        PureOperation::Sign { value }
        | PureOperation::Absolute { value }
        | PureOperation::BooleanNot { value }
        | PureOperation::OptionalIntegerIsSome { value }
        | PureOperation::OptionalIntegerExtract { value }
            if index == 0 =>
        {
            Some(*value)
        }
        PureOperation::InInclusiveRange {
            value,
            lower,
            upper,
        }
        | PureOperation::Clamp {
            value,
            lower,
            upper,
        } => match index {
            0 => Some(*value),
            1 => Some(*lower),
            2 => Some(*upper),
            _ => None,
        },
        PureOperation::ClampOptionalRange { value, range } => match index {
            0 => Some(*value),
            1 => Some(*range),
            _ => None,
        },
        PureOperation::Decision { .. } | PureOperation::OptionalIntegerOr { .. } => None,
        _ => None,
    }
}

fn ensure_dependency(
    reference: ValueRef,
    cache: &[Option<ProfileValue<'_>>],
    stack: &mut Vec<EvalFrame>,
) -> Result<(), ProfileError> {
    if !dependency_ready(reference, cache)? {
        push_dependency(reference, stack)?;
    }
    Ok(())
}

fn dependency_ready(
    reference: ValueRef,
    cache: &[Option<ProfileValue<'_>>],
) -> Result<bool, ProfileError> {
    match reference {
        ValueRef::Derived(id) => cache.get(id.index() as usize).map(Option::is_some).ok_or(
            ProfileError::InvalidReference {
                reason: "derived reference is outside the validated profile",
            },
        ),
        _ => Ok(true),
    }
}

fn push_dependency(reference: ValueRef, stack: &mut Vec<EvalFrame>) -> Result<(), ProfileError> {
    if let ValueRef::Derived(id) = reference {
        stack
            .try_reserve(1)
            .map_err(|_| ProfileError::AllocationFailed {
                collection: "iterative evaluation stack",
            })?;
        stack.push(EvalFrame::new(id.index() as usize));
    }
    Ok(())
}

fn apply_eager<'a>(
    operation: &PureOperation,
    inputs: &[InputValue<'a>],
    bindings: &[SampleBinding<'a>],
    cache: &[Option<ProfileValue<'a>>],
    work: &mut Work,
) -> Result<ProfileValue<'a>, ProfileError> {
    let int = |reference| expect_integer(resolve(reference, inputs, bindings, cache)?);
    match operation {
        PureOperation::Sum { values } => {
            let values = expect_list(resolve(*values, inputs, bindings, cache)?)?;
            let mut total = 0_i128;
            for value in values {
                work.charge(1)?;
                total = total
                    .checked_add(*value)
                    .ok_or(ProfileError::ArithmeticOverflow {
                        operation: "integer list sum",
                    })?;
            }
            Ok(ProfileValue::Integer(total))
        }
        PureOperation::Index { values, index } => {
            work.charge(1)?;
            let list = expect_list(resolve(*values, inputs, bindings, cache)?)?;
            let position =
                usize::try_from(*index).map_err(|_| ProfileError::ListIndexOutOfBounds {
                    index: *index,
                    length: list.len(),
                })?;
            list.get(position)
                .copied()
                .map(ProfileValue::Integer)
                .ok_or(ProfileError::ListIndexOutOfBounds {
                    index: *index,
                    length: list.len(),
                })
        }
        PureOperation::Add { left, right } => Ok(ProfileValue::Integer(
            int(*left)?
                .checked_add(int(*right)?)
                .ok_or(ProfileError::ArithmeticOverflow {
                    operation: "signed addition",
                })?,
        )),
        PureOperation::Subtract { left, right } => Ok(ProfileValue::Integer(
            int(*left)?
                .checked_sub(int(*right)?)
                .ok_or(ProfileError::ArithmeticOverflow {
                    operation: "signed subtraction",
                })?,
        )),
        PureOperation::Multiply { left, right } => Ok(ProfileValue::Integer(
            int(*left)?
                .checked_mul(int(*right)?)
                .ok_or(ProfileError::ArithmeticOverflow {
                    operation: "signed multiplication",
                })?,
        )),
        PureOperation::Sign { value } => Ok(ProfileValue::Integer(int(*value)?.signum())),
        PureOperation::Absolute { value } => {
            Ok(ProfileValue::Integer(int(*value)?.checked_abs().ok_or(
                ProfileError::ArithmeticOverflow {
                    operation: "absolute value",
                },
            )?))
        }
        PureOperation::Compare {
            left,
            comparison,
            right,
        } => Ok(ProfileValue::Boolean(
            comparison.matches(int(*left)?, int(*right)?),
        )),
        PureOperation::InInclusiveRange {
            value,
            lower,
            upper,
        } => {
            let value = int(*value)?;
            let lower = int(*lower)?;
            let upper = int(*upper)?;
            if lower > upper {
                return Err(ProfileError::InvertedRange);
            }
            Ok(ProfileValue::Boolean(lower <= value && value <= upper))
        }
        PureOperation::Clamp {
            value,
            lower,
            upper,
        } => clamp(int(*value)?, int(*lower)?, int(*upper)?),
        PureOperation::ClampOptionalRange { value, range } => {
            let value = int(*value)?;
            match resolve(*range, inputs, bindings, cache)? {
                ProfileValue::OptionalIntegerRange(Some(range)) => {
                    clamp(value, range.lower(), range.upper())
                }
                ProfileValue::OptionalIntegerRange(None) => Ok(ProfileValue::Integer(value)),
                _ => Err(type_invariant(ValueType::OptionalIntegerRange)),
            }
        }
        PureOperation::BooleanNot { value } => Ok(ProfileValue::Boolean(!expect_bool(resolve(
            *value, inputs, bindings, cache,
        )?)?)),
        PureOperation::BooleanAnd { left, right } => Ok(ProfileValue::Boolean(
            expect_bool(resolve(*left, inputs, bindings, cache)?)?
                && expect_bool(resolve(*right, inputs, bindings, cache)?)?,
        )),
        PureOperation::BooleanOr { left, right } => Ok(ProfileValue::Boolean(
            expect_bool(resolve(*left, inputs, bindings, cache)?)?
                || expect_bool(resolve(*right, inputs, bindings, cache)?)?,
        )),
        PureOperation::OptionalIntegerIsSome { value } => {
            match resolve(*value, inputs, bindings, cache)? {
                ProfileValue::OptionalInteger(value) => Ok(ProfileValue::Boolean(value.is_some())),
                _ => Err(type_invariant(ValueType::OptionalInteger)),
            }
        }
        PureOperation::OptionalIntegerExtract { value } => {
            match resolve(*value, inputs, bindings, cache)? {
                ProfileValue::OptionalInteger(Some(value)) => Ok(ProfileValue::Integer(value)),
                ProfileValue::OptionalInteger(None) => Err(ProfileError::MissingOptionalInteger),
                _ => Err(type_invariant(ValueType::OptionalInteger)),
            }
        }
        PureOperation::Decision { .. } | PureOperation::OptionalIntegerOr { .. } => {
            Err(ProfileError::InvalidDefinition {
                reason: "lazy operation reached the eager evaluator",
            })
        }
        PureOperation::UniqueFrequency { values, minimum } => {
            unique_frequency(*values, *minimum, inputs, bindings, cache, work)
        }
        PureOperation::FirstMaximum {
            values,
            priority_indices,
        } => first_maximum(*values, priority_indices, inputs, bindings, cache, work),
    }
}

fn unique_frequency<'a>(
    reference: ValueRef,
    minimum: u64,
    inputs: &[InputValue<'a>],
    bindings: &[SampleBinding<'a>],
    cache: &[Option<ProfileValue<'a>>],
    work: &mut Work,
) -> Result<ProfileValue<'a>, ProfileError> {
    let values = expect_list(resolve(reference, inputs, bindings, cache)?)?;
    let mut found = None;
    for candidate in values {
        let mut frequency = 0_u64;
        for value in values {
            work.charge(1)?;
            if value == candidate {
                frequency = frequency
                    .checked_add(1)
                    .ok_or(ProfileError::ArithmeticOverflow {
                        operation: "frequency count",
                    })?;
            }
        }
        if frequency >= minimum {
            match found {
                Some(previous) if previous != *candidate => {
                    return Err(ProfileError::AmbiguousFrequency);
                }
                _ => found = Some(*candidate),
            }
        }
    }
    Ok(ProfileValue::OptionalInteger(found))
}

fn first_maximum<'a>(
    reference: ValueRef,
    priority_indices: &[u32],
    inputs: &[InputValue<'a>],
    bindings: &[SampleBinding<'a>],
    cache: &[Option<ProfileValue<'a>>],
    work: &mut Work,
) -> Result<ProfileValue<'a>, ProfileError> {
    let values = expect_list(resolve(reference, inputs, bindings, cache)?)?;
    let mut selected: Option<(usize, i128)> = None;
    for &candidate in priority_indices {
        work.charge(1)?;
        let index = usize::try_from(candidate).map_err(|_| ProfileError::ListIndexOutOfBounds {
            index: u64::from(candidate),
            length: values.len(),
        })?;
        let value = values
            .get(index)
            .copied()
            .ok_or(ProfileError::ListIndexOutOfBounds {
                index: u64::from(candidate),
                length: values.len(),
            })?;
        if selected.is_none_or(|(_, current)| value > current) {
            selected = Some((index, value));
        }
    }
    let selected = match selected {
        Some((index, _)) => {
            Some(
                i128::try_from(index).map_err(|_| ProfileError::InvalidDefinition {
                    reason: "maximum-selection index is outside the signed result domain",
                })?,
            )
        }
        None => None,
    };
    Ok(ProfileValue::OptionalInteger(selected))
}

fn clamp<'a>(value: i128, lower: i128, upper: i128) -> Result<ProfileValue<'a>, ProfileError> {
    if lower > upper {
        return Err(ProfileError::InvertedRange);
    }
    Ok(ProfileValue::Integer(value.clamp(lower, upper)))
}

fn resolve<'a>(
    reference: ValueRef,
    inputs: &[InputValue<'a>],
    bindings: &[SampleBinding<'a>],
    cache: &[Option<ProfileValue<'a>>],
) -> Result<ProfileValue<'a>, ProfileError> {
    match reference {
        ValueRef::Input(id) => match inputs.get(id.index() as usize).copied() {
            Some(InputValue::Integer(value)) => Ok(ProfileValue::Integer(value)),
            Some(InputValue::IntegerList(values)) => Ok(ProfileValue::IntegerList(values)),
            Some(InputValue::Boolean(value)) => Ok(ProfileValue::Boolean(value)),
            Some(InputValue::OptionalInteger(value)) => Ok(ProfileValue::OptionalInteger(value)),
            Some(InputValue::OptionalIntegerRange(value)) => {
                Ok(ProfileValue::OptionalIntegerRange(value))
            }
            None => Err(ProfileError::InvalidReference {
                reason: "input reference is outside validated input values",
            }),
        },
        ValueRef::SampleList(sample) => bindings
            .get(sample.index() as usize)
            .map(|binding| ProfileValue::IntegerList(binding.values()))
            .ok_or(ProfileError::InvalidReference {
                reason: "sample reference is outside validated bindings",
            }),
        ValueRef::SampleIndex { sample, index } => {
            let values = bindings
                .get(sample.index() as usize)
                .ok_or(ProfileError::InvalidReference {
                    reason: "sample reference is outside validated bindings",
                })?
                .values();
            let position =
                usize::try_from(index).map_err(|_| ProfileError::ListIndexOutOfBounds {
                    index,
                    length: values.len(),
                })?;
            values
                .get(position)
                .copied()
                .map(ProfileValue::Integer)
                .ok_or(ProfileError::ListIndexOutOfBounds {
                    index,
                    length: values.len(),
                })
        }
        ValueRef::Derived(id) => cache.get(id.index() as usize).copied().flatten().ok_or(
            ProfileError::InvalidReference {
                reason: "derived value was not evaluated before use",
            },
        ),
    }
}

fn expect_integer(value: ProfileValue<'_>) -> Result<i128, ProfileError> {
    if let ProfileValue::Integer(value) = value {
        Ok(value)
    } else {
        Err(type_invariant(ValueType::Integer))
    }
}

fn expect_bool(value: ProfileValue<'_>) -> Result<bool, ProfileError> {
    if let ProfileValue::Boolean(value) = value {
        Ok(value)
    } else {
        Err(type_invariant(ValueType::Boolean))
    }
}

fn expect_list<'a>(value: ProfileValue<'a>) -> Result<&'a [i128], ProfileError> {
    if let ProfileValue::IntegerList(values) = value {
        Ok(values)
    } else {
        Err(type_invariant(ValueType::IntegerList))
    }
}

fn type_invariant(_expected: ValueType) -> ProfileError {
    ProfileError::InvalidDefinition {
        reason: "statically validated profile value had an impossible runtime type",
    }
}
