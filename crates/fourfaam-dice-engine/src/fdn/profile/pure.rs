//! Bounded RNG-free evaluation of validated profile IR and explicit raw bindings.

use alloc::vec::Vec;

use super::analysis_meter::{
    ProfileAllocationAcquired, ProfileAllocationPlan, ProfileAllocationRelease,
    ProfileAnalysisBuffer, ProfileAnalysisError, ProfileAnalysisMeter, ProfileAnalysisWorkKind,
};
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

    /// Run a synchronous, owned projection through the canonical evaluator.
    ///
    /// The projection observes the evaluation while its retained vectors are
    /// live and must return owned data; it cannot return a borrow of evaluator
    /// storage. Those vectors are dropped before this call reports their exact
    /// releases to the same meter. This also happens when the projection
    /// returns an error or unwinds. The meter remains mutably borrowed for the
    /// whole scope, so another meter cannot be substituted for the acquiring
    /// meter and cannot be used until all release events have completed.
    ///
    /// An allocation rejected by `before_allocation` was not acquired and is
    /// not released. If `allocation_acquired` rejects after reserve succeeds,
    /// this scope drops the newly allocated vector and reports its actual
    /// capacity before returning `MeterInterrupted`; the adapter must retain
    /// its exact latched cause across that cleanup.
    #[cfg(feature = "probability")]
    // P09-F2 is the production caller; remove this temporary allowance when wired.
    #[allow(dead_code)]
    pub(crate) fn evaluate_with_meter<T, E>(
        self,
        bindings: &'a [SampleBinding<'a>],
        meter: &mut dyn ProfileAnalysisMeter,
        project: impl FnOnce(&ProfileEvaluation<'p, 'a>) -> Result<T, E>,
    ) -> Result<Result<T, E>, ProfileAnalysisError> {
        let (evaluation, retained) = evaluate_preflight_inner(self, bindings, Some(meter))?;
        let guard = ProfileMeteredEvaluationGuard {
            evaluation: Some(evaluation),
            retained,
            meter,
        };
        let projected = project(
            guard
                .evaluation
                .as_ref()
                .expect("metered evaluation guard owns an evaluation"),
        );
        drop(guard);
        Ok(projected)
    }
}

/// Scoped owner for successful evaluator allocations. Its destructor drops the
/// vectors before returning their retained capacity to the exact acquiring
/// meter, including when a projection exits early or unwinds.
#[cfg(feature = "probability")]
struct ProfileMeteredEvaluationGuard<'m, 'p, 'a> {
    evaluation: Option<ProfileEvaluation<'p, 'a>>,
    retained: [Option<ProfileAllocationRelease>; 2],
    meter: &'m mut dyn ProfileAnalysisMeter,
}

#[cfg(feature = "probability")]
impl Drop for ProfileMeteredEvaluationGuard<'_, '_, '_> {
    fn drop(&mut self) {
        drop(self.evaluation.take());
        for allocation in self.retained.into_iter().flatten() {
            self.meter.allocation_released(allocation);
        }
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
    evaluate_preflight_inner(preflight, bindings, None)
        .map(|(evaluation, _)| evaluation)
        .map_err(ProfileAnalysisError::into_profile_error)
}

fn evaluate_preflight_inner<'p, 'a>(
    preflight: ProfilePreflight<'p, 'a>,
    bindings: &'a [SampleBinding<'a>],
    meter: Option<&mut dyn ProfileAnalysisMeter>,
) -> Result<
    (
        ProfileEvaluation<'p, 'a>,
        [Option<ProfileAllocationRelease>; 2],
    ),
    ProfileAnalysisError,
> {
    let profile = preflight.profile;
    if bindings.len() != profile.samples().len() {
        return Err(ProfileError::SampleBindingCount {
            expected: profile.samples().len(),
            actual: bindings.len(),
        }
        .into());
    }
    let mut work = Work::new(
        preflight.work_limit,
        meter,
        ProfileAnalysisWorkKind::EvaluationProfileUnits,
    );
    validate_sample_bindings(profile, bindings, &mut work)?;

    let mut derived = Vec::new();
    let mut stack = Vec::new();
    let mut outputs = Vec::new();
    let result = (|| {
        work.reserve_vec(
            &mut derived,
            profile.derived().len(),
            true,
            ProfileAnalysisBuffer::EvaluationDerived,
            "derived evaluation cache",
        )?;
        work.charge_structure(usize_as_u64(profile.derived().len()))?;
        derived.resize(profile.derived().len(), None);

        work.reserve_vec(
            &mut stack,
            profile.derived().len(),
            true,
            ProfileAnalysisBuffer::EvaluationStack,
            "iterative evaluation stack",
        )?;

        work.reserve_vec(
            &mut outputs,
            profile.outputs().len(),
            true,
            ProfileAnalysisBuffer::EvaluationOutputs,
            "profile outputs",
        )?;

        for output in profile.outputs() {
            work.charge_structure(1)?;
            let value = evaluate_reference(
                output.source(),
                profile,
                preflight.inputs,
                bindings,
                &mut derived,
                &mut stack,
                &mut work,
            )?;
            work.reserve_vec(
                &mut outputs,
                1,
                false,
                ProfileAnalysisBuffer::EvaluationOutputs,
                "profile outputs",
            )?;
            outputs.push(value);
        }
        Ok(())
    })();

    let stack_allocation = work.take_allocation(ProfileAnalysisBuffer::EvaluationStack);
    drop(stack);
    if let Some(allocation) = stack_allocation {
        work.release(allocation);
    }

    if let Err(error) = result {
        let derived_allocation = work.take_allocation(ProfileAnalysisBuffer::EvaluationDerived);
        let outputs_allocation = work.take_allocation(ProfileAnalysisBuffer::EvaluationOutputs);
        drop(outputs);
        drop(derived);
        if let Some(allocation) = outputs_allocation {
            work.release(allocation);
        }
        if let Some(allocation) = derived_allocation {
            work.release(allocation);
        }
        return Err(error);
    }

    let retained = [
        work.take_allocation(ProfileAnalysisBuffer::EvaluationDerived),
        work.take_allocation(ProfileAnalysisBuffer::EvaluationOutputs),
    ];
    Ok((
        ProfileEvaluation {
            profile,
            derived,
            outputs,
            work_units: work.used,
        },
        retained,
    ))
}

fn validate_sample_bindings(
    profile: &Profile,
    bindings: &[SampleBinding<'_>],
    work: &mut Work<'_>,
) -> Result<(), ProfileAnalysisError> {
    for (sample_index, (declaration, binding)) in profile.samples().iter().zip(bindings).enumerate()
    {
        work.charge_structure(1)?;
        let expected = declaration.expected_value_count();
        if u64::try_from(binding.values().len()).unwrap_or(u64::MAX) != expected {
            return Err(ProfileError::InvalidSampleBinding {
                sample: sample_index as u32,
                problem: SampleBindingProblem::Length,
                value: None,
            }
            .into());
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
                }
                .into());
            }
        }
    }
    Ok(())
}

struct Work<'m> {
    used: u64,
    limit: u64,
    meter: Option<&'m mut dyn ProfileAnalysisMeter>,
    kind: ProfileAnalysisWorkKind,
    allocations: [Option<ProfileAllocationRelease>; 6],
}

impl<'m> Work<'m> {
    fn new(
        limit: u64,
        meter: Option<&'m mut dyn ProfileAnalysisMeter>,
        kind: ProfileAnalysisWorkKind,
    ) -> Self {
        Self {
            used: 0,
            limit,
            meter,
            kind,
            allocations: [None; 6],
        }
    }

    fn charge(&mut self, amount: u64) -> Result<(), ProfileAnalysisError> {
        self.charge_external(amount)?;
        self.charge_local(amount)
    }

    fn charge_external(&mut self, amount: u64) -> Result<(), ProfileAnalysisError> {
        if let Some(meter) = self.meter.as_deref_mut()
            && !meter.charge_work(self.kind, amount)
        {
            return Err(ProfileAnalysisError::MeterInterrupted);
        }
        Ok(())
    }

    fn charge_structure(&mut self, amount: u64) -> Result<(), ProfileAnalysisError> {
        let kind = if self.kind == ProfileAnalysisWorkKind::PreflightMinimumWork {
            ProfileAnalysisWorkKind::PreflightStructure
        } else {
            ProfileAnalysisWorkKind::EvaluationStructure
        };
        if let Some(meter) = self.meter.as_deref_mut()
            && !meter.charge_work(kind, amount)
        {
            return Err(ProfileAnalysisError::MeterInterrupted);
        }
        Ok(())
    }

    fn charge_local(&mut self, amount: u64) -> Result<(), ProfileAnalysisError> {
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
            }
            .into());
        }
        self.used = attempted;
        Ok(())
    }

    fn reserve_vec<T>(
        &mut self,
        vector: &mut Vec<T>,
        additional: usize,
        exact: bool,
        buffer: ProfileAnalysisBuffer,
        collection: &'static str,
    ) -> Result<(), ProfileAnalysisError> {
        let required = vector
            .len()
            .checked_add(additional)
            .ok_or(ProfileError::AllocationFailed { collection })?;
        if required <= vector.capacity() {
            return Ok(());
        }
        let previous_capacity_bytes = capacity_bytes::<T>(vector.capacity(), collection)?;
        let planned_capacity_bytes = capacity_bytes::<T>(required, collection)?;
        let plan = ProfileAllocationPlan {
            buffer,
            planned_capacity_bytes,
            replacement_overlap_bytes: previous_capacity_bytes,
        };
        if let Some(meter) = self.meter.as_deref_mut()
            && !meter.before_allocation(plan)
        {
            return Err(ProfileAnalysisError::MeterInterrupted);
        }
        let reserve_result = if exact {
            vector.try_reserve_exact(additional)
        } else {
            vector.try_reserve(additional)
        };
        if reserve_result.is_err() {
            if let Some(meter) = self.meter.as_deref_mut() {
                meter.allocation_cancelled(plan);
            }
            return Err(ProfileError::AllocationFailed { collection }.into());
        }
        let actual_capacity_bytes = capacity_bytes::<T>(vector.capacity(), collection)?;
        let acquired = ProfileAllocationAcquired {
            buffer,
            planned_capacity_bytes,
            replaced_capacity_bytes: previous_capacity_bytes,
            actual_capacity_bytes,
        };
        self.record_allocation(ProfileAllocationRelease {
            buffer,
            actual_capacity_bytes,
        });
        if let Some(meter) = self.meter.as_deref_mut()
            && !meter.allocation_acquired(acquired)
        {
            return Err(ProfileAnalysisError::MeterInterrupted);
        }
        Ok(())
    }

    fn record_allocation(&mut self, allocation: ProfileAllocationRelease) {
        if let Some(slot) = self
            .allocations
            .iter_mut()
            .find(|slot| slot.is_some_and(|existing| existing.buffer == allocation.buffer))
        {
            *slot = Some(allocation);
        } else if let Some(slot) = self.allocations.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(allocation);
        } else {
            unreachable!("profile has at most six metered buffers")
        }
    }

    fn take_allocation(
        &mut self,
        buffer: ProfileAnalysisBuffer,
    ) -> Option<ProfileAllocationRelease> {
        let slot = self
            .allocations
            .iter_mut()
            .find(|slot| slot.is_some_and(|allocation| allocation.buffer == buffer))?;
        slot.take()
    }

    fn release(&mut self, allocation: ProfileAllocationRelease) {
        if let Some(meter) = self.meter.as_deref_mut() {
            meter.allocation_released(allocation);
        }
    }
}

fn capacity_bytes<T>(
    capacity: usize,
    collection: &'static str,
) -> Result<u64, ProfileAnalysisError> {
    let bytes = capacity
        .checked_mul(core::mem::size_of::<T>())
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or(ProfileError::AllocationFailed { collection })?;
    Ok(bytes)
}

fn usize_as_u64(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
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
pub(crate) fn preflight_work_metered<'a>(
    profile: &Profile,
    inputs: &[InputValue<'a>],
    work_limit: u64,
    meter: Option<&mut dyn ProfileAnalysisMeter>,
) -> Result<u64, ProfileAnalysisError> {
    let mut work = Work::new(
        work_limit,
        meter,
        ProfileAnalysisWorkKind::PreflightMinimumWork,
    );
    let mut states = Vec::new();
    let mut known_values = Vec::new();
    let mut stack = Vec::new();
    let result: Result<(), ProfileAnalysisError> = (|| {
        charge_repeated(&mut work, profile.sample_value_count())?;

        work.reserve_vec(
            &mut states,
            profile.derived().len(),
            true,
            ProfileAnalysisBuffer::PreflightStates,
            "preflight abstract-value states",
        )?;
        work.charge_structure(usize_as_u64(profile.derived().len()))?;
        states.resize(profile.derived().len(), PreflightState::Unvisited);

        work.reserve_vec(
            &mut known_values,
            profile.derived().len(),
            true,
            ProfileAnalysisBuffer::PreflightKnownValues,
            "preflight known-value cache",
        )?;
        work.charge_structure(usize_as_u64(profile.derived().len()))?;
        known_values.resize(profile.derived().len(), None);

        work.reserve_vec(
            &mut stack,
            profile.derived().len(),
            true,
            ProfileAnalysisBuffer::PreflightStack,
            "preflight analysis stack",
        )?;

        for output in profile.outputs() {
            work.charge_structure(1)?;
            let source = output.source();
            push_preflight_dependency(source, &mut states, &mut stack, &mut work)?;
            preflight_stack(
                profile,
                inputs,
                &mut states,
                &mut known_values,
                &mut stack,
                &mut work,
            )?;
        }
        Ok(())
    })();
    let stack_allocation = work.take_allocation(ProfileAnalysisBuffer::PreflightStack);
    let known_values_allocation = work.take_allocation(ProfileAnalysisBuffer::PreflightKnownValues);
    let states_allocation = work.take_allocation(ProfileAnalysisBuffer::PreflightStates);
    drop(stack);
    drop(known_values);
    drop(states);
    for allocation in [stack_allocation, known_values_allocation, states_allocation]
        .into_iter()
        .flatten()
    {
        work.release(allocation);
    }
    result?;
    Ok(work.used)
}

fn preflight_stack<'a>(
    profile: &Profile,
    inputs: &[InputValue<'a>],
    states: &mut [PreflightState<'a>],
    known_values: &mut [Option<ProfileValue<'a>>],
    stack: &mut Vec<EvalFrame>,
    work: &mut Work<'_>,
) -> Result<(), ProfileAnalysisError> {
    while let Some(mut frame) = stack.last().copied() {
        work.charge_structure(1)?;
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
                    push_preflight_dependency(dependency, states, stack, work)?;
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
                        }
                        .into());
                    };
                    if frame.case_index >= cases.len() {
                        frame.selected = Some(*fallback);
                        *stack.last_mut().expect("preflight stack is nonempty") = frame;
                        continue;
                    }
                    let condition_ref = cases[frame.case_index].condition;
                    if !preflight_reference_ready(condition_ref, states)? {
                        *stack.last_mut().expect("preflight stack is nonempty") = frame;
                        push_preflight_dependency(condition_ref, states, stack, work)?;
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
                            }
                            .into());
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
                    push_preflight_dependency(selected, states, stack, work)?;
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
                    }
                    .into());
                };
                if !preflight_reference_ready(*value, states)? {
                    *stack.last_mut().expect("preflight stack is nonempty") = frame;
                    push_preflight_dependency(*value, states, stack, work)?;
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
                        }
                        .into());
                    }
                }
            }
            21 => {
                let fallback = frame.selected.ok_or(ProfileError::InvalidDefinition {
                    reason: "preflight optional fallback reference is absent",
                })?;
                if !preflight_reference_ready(fallback, states)? {
                    push_preflight_dependency(fallback, states, stack, work)?;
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
                }
                .into());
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
    work: &mut Work<'_>,
) -> Result<PreflightValue<'a>, ProfileAnalysisError> {
    let mut cursor = 0;
    let mut all_known = true;
    loop {
        work.charge_structure(1)?;
        let Some(dependency) = eager_dependency(operation, cursor) else {
            break;
        };
        cursor += 1;
        if known_preflight_value(dependency, inputs, states)?.is_none() {
            all_known = false;
        }
    }
    if !all_known {
        let lower_bound = unknown_operation_work(operation, profile, inputs, work)?;
        charge_repeated(work, lower_bound)?;
        work.charge(1)?;
        return Ok(PreflightValue::Unknown);
    }

    // Run the canonical eager operation with only the remaining preflight
    // budget. The separate counter bounds analysis work and is never reported
    // as evaluation usage.
    let remaining = work.limit - work.used;
    work.charge_external(1)?;
    let operation_meter = work.meter.take();
    let mut operation_work = Work::new(
        remaining,
        operation_meter,
        ProfileAnalysisWorkKind::PreflightMinimumWork,
    );
    let result = apply_eager(operation, inputs, &[], known_values, &mut operation_work);
    let operation_units = operation_work.used;
    work.meter = operation_work.meter.take();
    work.charge_local(operation_units)?;
    match result {
        Ok(value) => {
            work.charge_local(1)?;
            Ok(PreflightValue::Known(value))
        }
        Err(ProfileAnalysisError::Profile(ProfileError::WorkLimit { .. })) => {
            // Every eager evaluator charge is one unit. The local counter
            // consumed the remaining budget, so this maps to the global first
            // rejected unit without changing runtime usage accounting.
            Err(ProfileError::WorkLimit {
                limit: work.limit,
                attempted: work.used.saturating_add(1),
            }
            .into())
        }
        Err(error) => Err(error),
    }
}

fn charge_repeated(work: &mut Work<'_>, amount: u64) -> Result<(), ProfileAnalysisError> {
    for _ in 0..amount {
        work.charge(1)?;
    }
    Ok(())
}

fn unknown_operation_work(
    operation: &PureOperation,
    profile: &Profile,
    inputs: &[InputValue<'_>],
    work: &mut Work<'_>,
) -> Result<u64, ProfileAnalysisError> {
    match operation {
        PureOperation::Sum { values } => Ok(preflight_list_length(*values, profile, inputs)?),
        PureOperation::Index { .. } => Ok(1),
        PureOperation::UniqueFrequency { values, .. } => {
            let length = preflight_list_length(*values, profile, inputs)?;
            Ok(length
                .checked_mul(length)
                .ok_or(ProfileError::ArithmeticOverflow {
                    operation: "unique-frequency preflight work",
                })?)
        }
        PureOperation::FirstMaximum {
            values,
            priority_indices,
        } => {
            let length = preflight_list_length(*values, profile, inputs)?;
            let mut estimate = 0_u64;
            for index in priority_indices {
                work.charge_structure(1)?;
                estimate += 1;
                if u64::from(*index) >= length {
                    break;
                }
            }
            Ok(estimate)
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
    work: &mut Work<'_>,
) -> Result<(), ProfileAnalysisError> {
    if let ValueRef::Derived(id) = reference {
        let index = id.index() as usize;
        match states
            .get_mut(index)
            .ok_or(ProfileError::InvalidReference {
                reason: "preflight derived reference is outside the profile",
            })? {
            PreflightState::Unvisited => {
                work.reserve_vec(
                    stack,
                    1,
                    false,
                    ProfileAnalysisBuffer::PreflightStack,
                    "preflight analysis stack",
                )?;
                states[index] = PreflightState::Visiting;
                stack.push(EvalFrame::new(index));
            }
            PreflightState::Visiting => {
                return Err(ProfileError::InvalidDefinition {
                    reason: "cycle encountered in validated preflight dependencies",
                }
                .into());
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
    work: &mut Work<'_>,
) -> Result<ProfileValue<'a>, ProfileAnalysisError> {
    if let ValueRef::Derived(id) = reference {
        let index = id.index() as usize;
        if cache.get(index).is_none() {
            return Err(ProfileError::InvalidReference {
                reason: "derived reference is outside the validated profile",
            }
            .into());
        }
        if cache[index].is_none() {
            work.reserve_vec(
                stack,
                1,
                false,
                ProfileAnalysisBuffer::EvaluationStack,
                "iterative evaluation stack",
            )?;
            stack.push(EvalFrame::new(index));
            evaluate_stack(profile, inputs, bindings, cache, stack, work)?;
        }
    }
    Ok(resolve(reference, inputs, bindings, cache)?)
}

fn evaluate_stack<'a>(
    profile: &Profile,
    inputs: &[InputValue<'a>],
    bindings: &[SampleBinding<'a>],
    cache: &mut [Option<ProfileValue<'a>>],
    stack: &mut Vec<EvalFrame>,
    work: &mut Work<'_>,
) -> Result<(), ProfileAnalysisError> {
    while let Some(mut frame) = stack.last().copied() {
        work.charge_structure(1)?;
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
                    ensure_dependency(dependency, cache, stack, work)?;
                } else {
                    work.charge_external(1)?;
                    let value = apply_eager(operation, inputs, bindings, cache, work)?;
                    work.charge_local(1)?;
                    cache[frame.node] = Some(value);
                    stack.pop();
                }
            }
            10 => {
                if frame.selected.is_none() {
                    let PureOperation::Decision { cases, fallback } = operation else {
                        return Err(ProfileError::InvalidDefinition {
                            reason: "validated lazy decision changed operation kind",
                        }
                        .into());
                    };
                    if frame.case_index >= cases.len() {
                        frame.selected = Some(*fallback);
                    } else {
                        let condition_ref = cases[frame.case_index].condition;
                        if !dependency_ready(condition_ref, cache)? {
                            *stack.last_mut().expect("evaluation stack is nonempty") = frame;
                            push_dependency(condition_ref, stack, work)?;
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
                    push_dependency(selected, stack, work)?;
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
                    }
                    .into());
                };
                if !dependency_ready(*value, cache)? {
                    *stack.last_mut().expect("evaluation stack is nonempty") = frame;
                    push_dependency(*value, stack, work)?;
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
                    _ => return Err(type_invariant(ValueType::OptionalInteger).into()),
                }
            }
            21 => {
                let fallback = frame.selected.ok_or(ProfileError::InvalidDefinition {
                    reason: "optional integer fallback reference is absent",
                })?;
                if !dependency_ready(fallback, cache)? {
                    push_dependency(fallback, stack, work)?;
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
                }
                .into());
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
    work: &mut Work<'_>,
) -> Result<(), ProfileAnalysisError> {
    if !dependency_ready(reference, cache)? {
        push_dependency(reference, stack, work)?;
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

fn push_dependency(
    reference: ValueRef,
    stack: &mut Vec<EvalFrame>,
    work: &mut Work<'_>,
) -> Result<(), ProfileAnalysisError> {
    if let ValueRef::Derived(id) = reference {
        work.reserve_vec(
            stack,
            1,
            false,
            ProfileAnalysisBuffer::EvaluationStack,
            "iterative evaluation stack",
        )?;
        stack.push(EvalFrame::new(id.index() as usize));
    }
    Ok(())
}

fn apply_eager<'a>(
    operation: &PureOperation,
    inputs: &[InputValue<'a>],
    bindings: &[SampleBinding<'a>],
    cache: &[Option<ProfileValue<'a>>],
    work: &mut Work<'_>,
) -> Result<ProfileValue<'a>, ProfileAnalysisError> {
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
            Ok(list
                .get(position)
                .copied()
                .map(ProfileValue::Integer)
                .ok_or(ProfileError::ListIndexOutOfBounds {
                    index: *index,
                    length: list.len(),
                })?)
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
                return Err(ProfileError::InvertedRange.into());
            }
            Ok(ProfileValue::Boolean(lower <= value && value <= upper))
        }
        PureOperation::Clamp {
            value,
            lower,
            upper,
        } => Ok(clamp(int(*value)?, int(*lower)?, int(*upper)?)?),
        PureOperation::ClampOptionalRange { value, range } => {
            let value = int(*value)?;
            match resolve(*range, inputs, bindings, cache)? {
                ProfileValue::OptionalIntegerRange(Some(range)) => {
                    Ok(clamp(value, range.lower(), range.upper())?)
                }
                ProfileValue::OptionalIntegerRange(None) => Ok(ProfileValue::Integer(value)),
                _ => Err(type_invariant(ValueType::OptionalIntegerRange).into()),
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
                _ => Err(type_invariant(ValueType::OptionalInteger).into()),
            }
        }
        PureOperation::OptionalIntegerExtract { value } => {
            match resolve(*value, inputs, bindings, cache)? {
                ProfileValue::OptionalInteger(Some(value)) => Ok(ProfileValue::Integer(value)),
                ProfileValue::OptionalInteger(None) => {
                    Err(ProfileError::MissingOptionalInteger.into())
                }
                _ => Err(type_invariant(ValueType::OptionalInteger).into()),
            }
        }
        PureOperation::Decision { .. } | PureOperation::OptionalIntegerOr { .. } => {
            Err(ProfileError::InvalidDefinition {
                reason: "lazy operation reached the eager evaluator",
            }
            .into())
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
    work: &mut Work<'_>,
) -> Result<ProfileValue<'a>, ProfileAnalysisError> {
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
                    return Err(ProfileError::AmbiguousFrequency.into());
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
    work: &mut Work<'_>,
) -> Result<ProfileValue<'a>, ProfileAnalysisError> {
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

#[cfg(all(test, feature = "probability", feature = "expressions"))]
mod meter_tests {
    extern crate std;

    use alloc::rc::Rc;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::cell::RefCell;

    use super::super::analysis_meter::{
        ProfileAllocationAcquired, ProfileAllocationPlan, ProfileAllocationRelease,
        ProfileAnalysisBuffer, ProfileAnalysisError, ProfileAnalysisMeter, ProfileAnalysisWorkKind,
    };
    use super::super::definition::ProfilePreflight;
    use super::super::error::ProfileError;
    use super::{ProfileEvaluation, ProfileValue};
    use crate::fdn::parse;
    use crate::fdn::profile::{
        DecisionCase, InputType, InputValue, PreflightLimits, Profile, ProfileBuilder,
        PureOperation, SampleBinding, ValueRef,
    };

    #[derive(Default)]
    struct MeterState {
        work: Vec<(ProfileAnalysisWorkKind, u64)>,
        plans: Vec<ProfileAllocationPlan>,
        acquired: Vec<ProfileAllocationAcquired>,
        cancelled: Vec<ProfileAllocationPlan>,
        released: Vec<ProfileAllocationRelease>,
        active: Vec<ProfileAllocationRelease>,
        live_bytes: u64,
        reject_plan: Option<ProfileAnalysisBuffer>,
        reject_acquired: Option<ProfileAnalysisBuffer>,
        latched_cause: Option<&'static str>,
    }

    #[derive(Clone, Default)]
    struct RecordingMeter {
        state: Rc<RefCell<MeterState>>,
    }

    impl RecordingMeter {
        fn work_units(&self, kind: ProfileAnalysisWorkKind) -> u64 {
            self.state
                .borrow()
                .work
                .iter()
                .filter(|(recorded, _)| *recorded == kind)
                .map(|(_, units)| *units)
                .sum()
        }

        fn assert_released(&self) {
            let state = self.state.borrow();
            assert_eq!(state.live_bytes, 0);
            assert!(state.active.is_empty());
            assert_eq!(state.acquired.len(), state.released.len());
            for allocation in &state.acquired {
                assert!(state.released.iter().any(|release| {
                    release.buffer == allocation.buffer
                        && release.actual_capacity_bytes == allocation.actual_capacity_bytes
                }));
            }
        }
    }

    impl ProfileAnalysisMeter for RecordingMeter {
        fn charge_work(&mut self, kind: ProfileAnalysisWorkKind, units: u64) -> bool {
            self.state.borrow_mut().work.push((kind, units));
            true
        }

        fn before_allocation(&mut self, plan: ProfileAllocationPlan) -> bool {
            let mut state = self.state.borrow_mut();
            state.plans.push(plan);
            if state.reject_plan == Some(plan.buffer) {
                state.latched_cause = Some("planned allocation rejected");
                false
            } else {
                true
            }
        }

        fn allocation_acquired(&mut self, allocation: ProfileAllocationAcquired) -> bool {
            let mut state = self.state.borrow_mut();
            state.acquired.push(allocation);
            state.live_bytes = state
                .live_bytes
                .saturating_sub(allocation.replaced_capacity_bytes)
                .saturating_add(allocation.actual_capacity_bytes);
            if allocation.replaced_capacity_bytes != 0 {
                state
                    .active
                    .retain(|active| active.buffer != allocation.buffer);
            }
            state.active.push(ProfileAllocationRelease {
                buffer: allocation.buffer,
                actual_capacity_bytes: allocation.actual_capacity_bytes,
            });
            if state.reject_acquired == Some(allocation.buffer) {
                state.latched_cause = Some("acquired allocation rejected");
                false
            } else {
                true
            }
        }

        fn allocation_cancelled(&mut self, plan: ProfileAllocationPlan) {
            self.state.borrow_mut().cancelled.push(plan);
        }

        fn allocation_released(&mut self, allocation: ProfileAllocationRelease) {
            let mut state = self.state.borrow_mut();
            let index = state
                .active
                .iter()
                .position(|active| *active == allocation)
                .expect("release must match live capacity on the same meter");
            state.active.remove(index);
            state.live_bytes -= allocation.actual_capacity_bytes;
            state.released.push(allocation);
        }
    }

    fn profile_with_integer_and_sample() -> Profile {
        let mut builder = ProfileBuilder::new("meter.tests", "integer-and-sample", 1).unwrap();
        let number = builder.add_input("number", InputType::Integer).unwrap();
        let sample = builder
            .add_sample("faces", parse("2d[1,4,9]").unwrap())
            .unwrap();
        let doubled = builder
            .add_derived(
                "doubled",
                PureOperation::Add {
                    left: ValueRef::Input(number),
                    right: ValueRef::Input(number),
                },
            )
            .unwrap();
        builder
            .add_output("doubled", ValueRef::Derived(doubled))
            .unwrap();
        builder
            .add_output("faces", ValueRef::SampleList(sample))
            .unwrap();
        builder.build().unwrap()
    }

    fn metered_preflight<'p, 'a>(
        profile: &'p Profile,
        inputs: &'a [InputValue<'a>],
        limits: PreflightLimits,
        meter: &mut dyn ProfileAnalysisMeter,
    ) -> Result<ProfilePreflight<'p, 'a>, ProfileAnalysisError> {
        super::super::preflight_with_meter(profile, inputs, limits, meter)
    }

    fn assert_live_evaluation(state: &Rc<RefCell<MeterState>>) {
        let state = state.borrow();
        assert!(state.live_bytes > 0);
        assert!(
            state.active.iter().any(|allocation| {
                allocation.buffer == ProfileAnalysisBuffer::EvaluationDerived
            })
        );
        assert!(
            state.active.iter().any(|allocation| {
                allocation.buffer == ProfileAnalysisBuffer::EvaluationOutputs
            })
        );
        assert!(state.released.iter().all(|allocation| {
            !matches!(
                allocation.buffer,
                ProfileAnalysisBuffer::EvaluationDerived | ProfileAnalysisBuffer::EvaluationOutputs
            )
        }));
    }

    #[test]
    fn successful_scoped_projection_keeps_capacity_live_then_releases_to_acquiring_meter() {
        let profile = profile_with_integer_and_sample();
        let inputs = [InputValue::Integer(7)];
        let raw = [1, 4];
        let bindings = [SampleBinding::new(&raw)];
        let mut meter = RecordingMeter::default();
        let plan =
            metered_preflight(&profile, &inputs, PreflightLimits::default(), &mut meter).unwrap();
        let minimum = plan.minimum_work_units();
        assert!(meter.work_units(ProfileAnalysisWorkKind::PreflightStructure) > 0);
        assert!(meter.work_units(ProfileAnalysisWorkKind::PreflightMinimumWork) >= minimum);
        assert_released_after_preflight(&meter);

        let state = Rc::clone(&meter.state);
        let projected = plan
            .evaluate_with_meter(&bindings, &mut meter, |evaluation| {
                assert_live_evaluation(&state);
                Ok::<_, ()>(evaluation.outputs().to_vec())
            })
            .unwrap();
        assert_eq!(
            projected,
            Ok(vec![
                ProfileValue::Integer(14),
                ProfileValue::IntegerList(&raw)
            ])
        );
        assert!(meter.work_units(ProfileAnalysisWorkKind::EvaluationStructure) > 0);
        assert_eq!(
            meter.work_units(ProfileAnalysisWorkKind::EvaluationProfileUnits),
            6
        );
        assert_released_after_preflight(&meter);
        meter.assert_released();
        assert!(meter.state.borrow().cancelled.is_empty());
    }

    fn assert_released_after_preflight(meter: &RecordingMeter) {
        let state = meter.state.borrow();
        assert!(state.active.iter().all(|allocation| !matches!(
            allocation.buffer,
            ProfileAnalysisBuffer::EvaluationDerived | ProfileAnalysisBuffer::EvaluationOutputs
        )));
    }

    #[test]
    fn projection_error_and_unwind_release_after_the_scoped_projection() {
        let profile = profile_with_integer_and_sample();
        let inputs = [InputValue::Integer(7)];
        let raw = [1, 4];
        let bindings = [SampleBinding::new(&raw)];

        let mut error_meter = RecordingMeter::default();
        let plan = metered_preflight(
            &profile,
            &inputs,
            PreflightLimits::default(),
            &mut error_meter,
        )
        .unwrap();
        let state = Rc::clone(&error_meter.state);
        let result = plan.evaluate_with_meter(&bindings, &mut error_meter, |_| {
            assert_live_evaluation(&state);
            Err::<(), _>("projection failed")
        });
        assert_eq!(result, Ok(Err("projection failed")));
        error_meter.assert_released();

        let mut panic_meter = RecordingMeter::default();
        let plan = metered_preflight(
            &profile,
            &inputs,
            PreflightLimits::default(),
            &mut panic_meter,
        )
        .unwrap();
        let state = Rc::clone(&panic_meter.state);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = plan.evaluate_with_meter(&bindings, &mut panic_meter, |_| -> Result<(), ()> {
                assert_live_evaluation(&state);
                panic!("projection unwind")
            });
        }));
        assert!(panic.is_err());
        panic_meter.assert_released();
    }

    #[test]
    fn allocation_rejections_preserve_cause_and_roll_back_actual_acquisitions() {
        let profile = profile_with_integer_and_sample();
        let inputs = [InputValue::Integer(7)];
        let raw = [1, 4];
        let bindings = [SampleBinding::new(&raw)];

        let mut planned_preflight = RecordingMeter::default();
        planned_preflight.state.borrow_mut().reject_plan =
            Some(ProfileAnalysisBuffer::PreflightStates);
        assert_eq!(
            metered_preflight(
                &profile,
                &inputs,
                PreflightLimits::default(),
                &mut planned_preflight,
            )
            .unwrap_err(),
            ProfileAnalysisError::MeterInterrupted
        );
        assert_eq!(
            planned_preflight.state.borrow().latched_cause,
            Some("planned allocation rejected")
        );
        assert!(planned_preflight.state.borrow().acquired.is_empty());
        assert!(planned_preflight.state.borrow().released.is_empty());
        assert!(planned_preflight.state.borrow().cancelled.is_empty());
        planned_preflight.assert_released();

        let mut planned_evaluation = RecordingMeter::default();
        planned_evaluation.state.borrow_mut().reject_plan =
            Some(ProfileAnalysisBuffer::EvaluationDerived);
        let plan = profile
            .preflight(&inputs, PreflightLimits::default())
            .unwrap();
        assert_eq!(
            plan.evaluate_with_meter(&bindings, &mut planned_evaluation, |_| Ok::<_, ()>(())),
            Err(ProfileAnalysisError::MeterInterrupted)
        );
        assert_eq!(
            planned_evaluation.state.borrow().latched_cause,
            Some("planned allocation rejected")
        );
        assert!(planned_evaluation.state.borrow().acquired.is_empty());
        assert!(planned_evaluation.state.borrow().released.is_empty());
        planned_evaluation.assert_released();

        let mut acquired_preflight = RecordingMeter::default();
        acquired_preflight.state.borrow_mut().reject_acquired =
            Some(ProfileAnalysisBuffer::PreflightStates);
        assert_eq!(
            metered_preflight(
                &profile,
                &inputs,
                PreflightLimits::default(),
                &mut acquired_preflight,
            )
            .unwrap_err(),
            ProfileAnalysisError::MeterInterrupted
        );
        assert_eq!(
            acquired_preflight.state.borrow().latched_cause,
            Some("acquired allocation rejected")
        );
        assert!(!acquired_preflight.state.borrow().acquired.is_empty());
        acquired_preflight.assert_released();

        let mut acquired_evaluation = RecordingMeter::default();
        acquired_evaluation.state.borrow_mut().reject_acquired =
            Some(ProfileAnalysisBuffer::EvaluationDerived);
        let plan = profile
            .preflight(&inputs, PreflightLimits::default())
            .unwrap();
        assert_eq!(
            plan.evaluate_with_meter(&bindings, &mut acquired_evaluation, |_| Ok::<_, ()>(())),
            Err(ProfileAnalysisError::MeterInterrupted)
        );
        assert_eq!(
            acquired_evaluation.state.borrow().latched_cause,
            Some("acquired allocation rejected")
        );
        assert!(!acquired_evaluation.state.borrow().acquired.is_empty());
        acquired_evaluation.assert_released();
    }

    #[test]
    fn sample_dependent_overflow_keeps_charged_work_and_releases_all_capacity() {
        let mut builder = ProfileBuilder::new("meter.tests", "sample-overflow", 1).unwrap();
        let sample = builder
            .add_sample(
                "faces",
                parse("2d[1,170141183460469231731687303715884105727]").unwrap(),
            )
            .unwrap();
        let sum = builder
            .add_derived(
                "sum",
                PureOperation::Sum {
                    values: ValueRef::SampleList(sample),
                },
            )
            .unwrap();
        builder.add_output("sum", ValueRef::Derived(sum)).unwrap();
        let profile = builder.build().unwrap();
        let raw = [i128::MAX, 1];
        let bindings = [SampleBinding::new(&raw)];
        let plan = profile.preflight(&[], PreflightLimits::default()).unwrap();
        let mut meter = RecordingMeter::default();
        assert_eq!(
            plan.evaluate_with_meter(&bindings, &mut meter, |_| Ok::<_, ()>(())),
            Err(ProfileAnalysisError::Profile(
                ProfileError::ArithmeticOverflow {
                    operation: "integer list sum"
                }
            ))
        );
        assert!(meter.work_units(ProfileAnalysisWorkKind::EvaluationProfileUnits) > 0);
        assert!(
            meter
                .state
                .borrow()
                .acquired
                .iter()
                .any(|allocation| allocation.buffer == ProfileAnalysisBuffer::EvaluationDerived)
        );
        meter.assert_released();
    }

    #[test]
    fn partial_custom_face_validation_charges_only_visited_membership_work() {
        let mut builder = ProfileBuilder::new("meter.tests", "partial-custom-face", 1).unwrap();
        let sample = builder
            .add_sample("faces", parse("2d[1,4,9]").unwrap())
            .unwrap();
        builder
            .add_output("faces", ValueRef::SampleList(sample))
            .unwrap();
        let profile = builder.build().unwrap();
        let invalid = [1, 2];
        let bindings = [SampleBinding::new(&invalid)];
        let expected = profile
            .preflight(&[], PreflightLimits::default())
            .unwrap()
            .evaluate(&bindings)
            .unwrap_err();
        assert_eq!(
            expected,
            ProfileError::InvalidSampleBinding {
                sample: 0,
                problem: super::super::error::SampleBindingProblem::FaceNotDeclared,
                value: Some(2),
            }
        );

        let mut meter = RecordingMeter::default();
        let plan =
            metered_preflight(&profile, &[], PreflightLimits::default(), &mut meter).unwrap();
        assert_eq!(
            plan.evaluate_with_meter(&bindings, &mut meter, |_| Ok::<_, ()>(())),
            Err(ProfileAnalysisError::Profile(expected))
        );
        assert_eq!(
            meter.work_units(ProfileAnalysisWorkKind::EvaluationProfileUnits),
            6
        );
        assert!(meter.state.borrow().acquired.is_empty());
        meter.assert_released();
    }

    #[test]
    fn skipped_decision_branch_does_not_run_expensive_unique_frequency_work() {
        let mut builder = ProfileBuilder::new("meter.tests", "lazy-branch", 1).unwrap();
        let choose = builder.add_input("choose", InputType::Boolean).unwrap();
        let fallback = builder
            .add_input("fallback", InputType::OptionalInteger)
            .unwrap();
        let sample = builder.add_sample("faces", parse("3d6").unwrap()).unwrap();
        let expensive = builder
            .add_derived(
                "frequency",
                PureOperation::UniqueFrequency {
                    values: ValueRef::SampleList(sample),
                    minimum: 2,
                },
            )
            .unwrap();
        let decision = builder
            .add_derived(
                "decision",
                PureOperation::Decision {
                    cases: vec![DecisionCase {
                        condition: ValueRef::Input(choose),
                        result: ValueRef::Derived(expensive),
                    }],
                    fallback: ValueRef::Input(fallback),
                },
            )
            .unwrap();
        builder
            .add_output("decision", ValueRef::Derived(decision))
            .unwrap();
        let profile = builder.build().unwrap();
        let inputs = [
            InputValue::Boolean(false),
            InputValue::OptionalInteger(Some(17)),
        ];
        let raw = [1, 2, 3];
        let bindings = [SampleBinding::new(&raw)];
        let mut meter = RecordingMeter::default();
        let plan =
            metered_preflight(&profile, &inputs, PreflightLimits::default(), &mut meter).unwrap();
        let result = plan
            .evaluate_with_meter(&bindings, &mut meter, |evaluation| {
                assert_eq!(evaluation.derived_value(expensive), None);
                Ok::<_, ()>(evaluation.outputs().first().copied())
            })
            .unwrap()
            .unwrap();
        assert_eq!(result, Some(ProfileValue::OptionalInteger(Some(17))));
        assert!(meter.work_units(ProfileAnalysisWorkKind::EvaluationProfileUnits) < 13);
        meter.assert_released();
    }

    #[test]
    fn preflight_charges_structure_minimum_and_eager_work_and_rejects_expensive_minimum() {
        let profile = profile_with_integer_and_sample();
        let inputs = [InputValue::Integer(8)];
        let mut meter = RecordingMeter::default();
        let plan =
            metered_preflight(&profile, &inputs, PreflightLimits::default(), &mut meter).unwrap();
        assert!(plan.minimum_work_units() > 0);
        assert!(meter.work_units(ProfileAnalysisWorkKind::PreflightStructure) > 0);
        assert!(meter.work_units(ProfileAnalysisWorkKind::PreflightMinimumWork) > 0);
        meter.assert_released();

        let mut builder = ProfileBuilder::new("meter.tests", "unique-minimum", 1).unwrap();
        let sample = builder.add_sample("faces", parse("3d6").unwrap()).unwrap();
        let unique = builder
            .add_derived(
                "frequency",
                PureOperation::UniqueFrequency {
                    values: ValueRef::SampleList(sample),
                    minimum: 2,
                },
            )
            .unwrap();
        builder
            .add_output("frequency", ValueRef::Derived(unique))
            .unwrap();
        let expensive = builder.build().unwrap();
        let limits = PreflightLimits::new(65_536, 65_536, 12).unwrap();
        let mut rejection_meter = RecordingMeter::default();
        assert_eq!(
            metered_preflight(&expensive, &[], limits, &mut rejection_meter).unwrap_err(),
            ProfileAnalysisError::Profile(ProfileError::WorkLimit {
                limit: 12,
                attempted: 13,
            })
        );
        assert!(rejection_meter.work_units(ProfileAnalysisWorkKind::PreflightMinimumWork) > 0);
        assert_eq!(
            rejection_meter.work_units(ProfileAnalysisWorkKind::EvaluationProfileUnits),
            0
        );
        rejection_meter.assert_released();
    }

    #[test]
    fn metered_and_ordinary_successes_and_sample_errors_agree() {
        let profile = profile_with_integer_and_sample();
        let inputs = [InputValue::Integer(11)];
        let raw = [1, 9];
        let bindings = [SampleBinding::new(&raw)];
        let ordinary_preflight = profile
            .preflight(&inputs, PreflightLimits::default())
            .unwrap();
        let ordinary_minimum = ordinary_preflight.minimum_work_units();
        let ordinary: ProfileEvaluation<'_, '_> = ordinary_preflight.evaluate(&bindings).unwrap();

        let mut meter = RecordingMeter::default();
        let metered_plan =
            metered_preflight(&profile, &inputs, PreflightLimits::default(), &mut meter).unwrap();
        assert_eq!(metered_plan.minimum_work_units(), ordinary_minimum);
        let metered = metered_plan
            .evaluate_with_meter(&bindings, &mut meter, |evaluation| {
                Ok::<_, ()>(evaluation.outputs().to_vec())
            })
            .unwrap()
            .unwrap();
        assert_eq!(metered.as_slice(), ordinary.outputs());
        assert_eq!(
            meter.work_units(ProfileAnalysisWorkKind::EvaluationProfileUnits),
            ordinary.work_units()
        );
        meter.assert_released();

        let invalid = [1, 2];
        let invalid_bindings = [SampleBinding::new(&invalid)];
        let expected = profile
            .preflight(&inputs, PreflightLimits::default())
            .unwrap()
            .evaluate(&invalid_bindings)
            .unwrap_err();
        let plan = profile
            .preflight(&inputs, PreflightLimits::default())
            .unwrap();
        let mut error_meter = RecordingMeter::default();
        assert_eq!(
            plan.evaluate_with_meter(&invalid_bindings, &mut error_meter, |_| Ok::<_, ()>(())),
            Err(ProfileAnalysisError::Profile(expected))
        );
        error_meter.assert_released();
    }
}
