//! Type/reference validation and no-RNG input/sample-shape preflight.

use super::analysis_meter::{ProfileAnalysisError, ProfileAnalysisMeter, ProfileAnalysisWorkKind};
use super::definition::{
    DerivedDefinition, InputDefinition, InputType, InputValue, IntegerRange, PreflightLimits,
    Profile, ProfileLimits, ProfilePreflight, PureOperation, SampleDeclaration, ValueRef,
    ValueType,
};
use super::error::ProfileError;

/// Infer one operation's result type and validate every referenced input is
/// available earlier with the required static type.
pub(crate) fn infer_operation(
    operation: &PureOperation,
    inputs: &[InputDefinition],
    samples: &[SampleDeclaration],
    derived: &[DerivedDefinition],
    limits: ProfileLimits,
) -> Result<(ValueType, Option<u64>), ProfileError> {
    let integer = ValueType::Integer;
    let boolean = ValueType::Boolean;
    let optional_integer = ValueType::OptionalInteger;
    let integer_list = ValueType::IntegerList;
    let require = |reference, expected| {
        let actual = validate_value_ref(reference, inputs, samples, derived, derived.len())?.0;
        if actual != expected {
            return Err(ProfileError::TypeMismatch { expected, actual });
        }
        Ok(())
    };
    match operation {
        PureOperation::Sum { values } => {
            require_scan_list(*values, inputs, samples, derived, limits)?;
            require(*values, integer_list)?;
            Ok((integer, None))
        }
        PureOperation::Index { values, index } => {
            let (kind, bound) =
                validate_value_ref(*values, inputs, samples, derived, derived.len())?;
            if kind != integer_list {
                return Err(ProfileError::TypeMismatch {
                    expected: integer_list,
                    actual: kind,
                });
            }
            if *index >= bound.unwrap_or(0) {
                return Err(ProfileError::InvalidReference {
                    reason: "fixed list index exceeds the declared maximum list shape",
                });
            }
            Ok((integer, None))
        }
        PureOperation::Add { left, right }
        | PureOperation::Subtract { left, right }
        | PureOperation::Multiply { left, right } => {
            require(*left, integer)?;
            require(*right, integer)?;
            Ok((integer, None))
        }
        PureOperation::Sign { value } | PureOperation::Absolute { value } => {
            require(*value, integer)?;
            Ok((integer, None))
        }
        PureOperation::Compare { left, right, .. } => {
            require(*left, integer)?;
            require(*right, integer)?;
            Ok((boolean, None))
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
        } => {
            require(*value, integer)?;
            require(*lower, integer)?;
            require(*upper, integer)?;
            let result = if matches!(operation, PureOperation::Clamp { .. }) {
                integer
            } else {
                boolean
            };
            Ok((result, None))
        }
        PureOperation::ClampOptionalRange { value, range } => {
            require(*value, integer)?;
            require(*range, ValueType::OptionalIntegerRange)?;
            Ok((integer, None))
        }
        PureOperation::BooleanNot { value } => {
            require(*value, boolean)?;
            Ok((boolean, None))
        }
        PureOperation::BooleanAnd { left, right } | PureOperation::BooleanOr { left, right } => {
            require(*left, boolean)?;
            require(*right, boolean)?;
            Ok((boolean, None))
        }
        PureOperation::OptionalIntegerIsSome { value } => {
            require(*value, optional_integer)?;
            Ok((boolean, None))
        }
        PureOperation::OptionalIntegerExtract { value } => {
            require(*value, optional_integer)?;
            Ok((integer, None))
        }
        PureOperation::OptionalIntegerOr { value, fallback } => {
            require(*value, optional_integer)?;
            require(*fallback, integer)?;
            Ok((integer, None))
        }
        PureOperation::Decision { cases, fallback } => {
            if u64::try_from(cases.len()).unwrap_or(u64::MAX) > limits.max_work_units() {
                return Err(ProfileError::DefinitionLimit {
                    resource: "ordered decision cases",
                    limit: limits.max_work_units(),
                    attempted: cases.len() as u64,
                });
            }
            let result_type =
                validate_value_ref(*fallback, inputs, samples, derived, derived.len())?.0;
            for case in cases {
                require(case.condition, boolean)?;
                let case_type =
                    validate_value_ref(case.result, inputs, samples, derived, derived.len())?.0;
                if case_type != result_type {
                    return Err(ProfileError::TypeMismatch {
                        expected: result_type,
                        actual: case_type,
                    });
                }
            }
            Ok((result_type, None))
        }
        PureOperation::UniqueFrequency { values, minimum } => {
            if *minimum == 0 {
                return Err(ProfileError::InvalidDefinition {
                    reason: "unique-frequency threshold must be positive",
                });
            }
            require_scan_list(*values, inputs, samples, derived, limits)?;
            require(*values, integer_list)?;
            Ok((optional_integer, None))
        }
        PureOperation::FirstMaximum {
            values,
            priority_indices,
        } => {
            let bound = require_scan_list(*values, inputs, samples, derived, limits)?;
            require(*values, integer_list)?;
            if priority_indices.len() as u64 > limits.max_list_length() {
                return Err(ProfileError::DefinitionLimit {
                    resource: "maximum-selection priority candidates",
                    limit: limits.max_list_length(),
                    attempted: priority_indices.len() as u64,
                });
            }
            for (position, candidate) in priority_indices.iter().copied().enumerate() {
                if u64::from(candidate) >= bound {
                    return Err(ProfileError::InvalidReference {
                        reason: "maximum-selection candidate exceeds declared list shape",
                    });
                }
                if priority_indices[..position].contains(&candidate) {
                    return Err(ProfileError::InvalidDefinition {
                        reason: "maximum-selection candidates must be unique",
                    });
                }
            }
            Ok((optional_integer, None))
        }
    }
}

/// Resolve a typed reference and return its statically known list bound where applicable.
pub(crate) fn validate_value_ref(
    reference: ValueRef,
    inputs: &[InputDefinition],
    samples: &[SampleDeclaration],
    derived: &[DerivedDefinition],
    available_derived: usize,
) -> Result<(ValueType, Option<u64>), ProfileError> {
    match reference {
        ValueRef::Input(id) => {
            let input = inputs
                .get(id.index() as usize)
                .ok_or(ProfileError::InvalidReference {
                    reason: "input slot is not declared by this profile",
                })?;
            let bound = match input.input_type() {
                InputType::IntegerList { max_len } => Some(max_len),
                _ => None,
            };
            Ok((input.input_type().value_type(), bound))
        }
        ValueRef::SampleList(id) => {
            let sample =
                samples
                    .get(id.index() as usize)
                    .ok_or(ProfileError::InvalidReference {
                        reason: "sample role is not declared by this profile",
                    })?;
            Ok((ValueType::IntegerList, Some(sample.expected_value_count())))
        }
        ValueRef::SampleIndex {
            sample,
            index: face,
        } => {
            let sample =
                samples
                    .get(sample.index() as usize)
                    .ok_or(ProfileError::InvalidReference {
                        reason: "sample role is not declared by this profile",
                    })?;
            if face >= sample.expected_value_count() {
                return Err(ProfileError::InvalidReference {
                    reason: "sample index exceeds its fixed declared pool count",
                });
            }
            Ok((ValueType::Integer, None))
        }
        ValueRef::Derived(id) => {
            let index = id.index() as usize;
            if index >= available_derived {
                return Err(ProfileError::InvalidReference {
                    reason: "derived references must point to an earlier operation",
                });
            }
            let definition = derived.get(index).ok_or(ProfileError::InvalidReference {
                reason: "derived slot is not declared by this profile",
            })?;
            Ok((definition.value_type(), definition.list_bound()))
        }
    }
}

fn require_scan_list(
    reference: ValueRef,
    inputs: &[InputDefinition],
    samples: &[SampleDeclaration],
    derived: &[DerivedDefinition],
    limits: ProfileLimits,
) -> Result<u64, ProfileError> {
    let (kind, bound) = validate_value_ref(reference, inputs, samples, derived, derived.len())?;
    if kind != ValueType::IntegerList {
        return Err(ProfileError::TypeMismatch {
            expected: ValueType::IntegerList,
            actual: kind,
        });
    }
    let bound = bound.unwrap_or(0);
    if bound > limits.max_list_length() {
        return Err(ProfileError::DefinitionLimit {
            resource: "list scan length",
            limit: limits.max_list_length(),
            attempted: bound,
        });
    }
    Ok(bound)
}

/// Validate supplied typed values and all collectively declared work/sample shapes.
pub(crate) fn preflight<'p, 'a>(
    profile: &'p Profile,
    inputs: &'a [InputValue<'a>],
    limits: PreflightLimits,
) -> Result<ProfilePreflight<'p, 'a>, ProfileError> {
    preflight_inner(profile, inputs, limits, None).map_err(ProfileAnalysisError::into_profile_error)
}

#[cfg(feature = "probability")]
// P09-F2 reaches this only through the metered profile preflight wrapper.
#[allow(dead_code)]
pub(crate) fn preflight_with_meter<'p, 'a>(
    profile: &'p Profile,
    inputs: &'a [InputValue<'a>],
    limits: PreflightLimits,
    meter: &mut dyn ProfileAnalysisMeter,
) -> Result<ProfilePreflight<'p, 'a>, ProfileAnalysisError> {
    preflight_inner(profile, inputs, limits, Some(meter))
}

fn preflight_inner<'p, 'a>(
    profile: &'p Profile,
    inputs: &'a [InputValue<'a>],
    limits: PreflightLimits,
    mut meter: Option<&mut dyn ProfileAnalysisMeter>,
) -> Result<ProfilePreflight<'p, 'a>, ProfileAnalysisError> {
    if inputs.len() != profile.inputs().len() {
        return Err(ProfileError::InputCount {
            expected: profile.inputs().len(),
            actual: inputs.len(),
        }
        .into());
    }
    let work_limit = profile
        .limits()
        .max_work_units()
        .min(limits.max_work_units());
    let sample_limit = profile
        .limits()
        .max_sample_values()
        .min(limits.max_sample_values());
    if profile.sample_value_count() > sample_limit {
        return Err(ProfileError::DefinitionLimit {
            resource: "per-call sample values",
            limit: sample_limit,
            attempted: profile.sample_value_count(),
        }
        .into());
    }

    let mut input_list_values = 0_u64;
    for (index, (definition, value)) in profile.inputs().iter().zip(inputs).enumerate() {
        if let Some(meter) = meter.as_deref_mut()
            && !meter.charge_work(ProfileAnalysisWorkKind::PreflightStructure, 1)
        {
            return Err(ProfileAnalysisError::MeterInterrupted);
        }
        let expected = definition.input_type().value_type();
        let actual = value.value_type();
        if actual != expected {
            return Err(ProfileError::InputType {
                input: index as u32,
                expected,
                actual,
            }
            .into());
        }
        match (definition.input_type(), *value) {
            (InputType::IntegerList { max_len }, InputValue::IntegerList(values)) => {
                let length = u64::try_from(values.len()).unwrap_or(u64::MAX);
                if length > max_len {
                    return Err(ProfileError::InputListLimit {
                        input: index as u32,
                        limit: max_len,
                        attempted: length,
                    }
                    .into());
                }
                input_list_values =
                    input_list_values
                        .checked_add(length)
                        .ok_or(ProfileError::InputListLimit {
                            input: u32::MAX,
                            limit: limits.max_input_list_values(),
                            attempted: u64::MAX,
                        })?;
                let aggregate_limit = profile
                    .limits()
                    .max_input_list_values()
                    .min(limits.max_input_list_values());
                if input_list_values > aggregate_limit {
                    return Err(ProfileError::InputListLimit {
                        input: u32::MAX,
                        limit: aggregate_limit,
                        attempted: input_list_values,
                    }
                    .into());
                }
            }
            (
                InputType::OptionalIntegerRange { must_contain_zero },
                InputValue::OptionalIntegerRange(Some(range)),
            ) => validate_range(index, must_contain_zero, range)?,
            _ => {}
        }
    }

    // Charge the unavoidable sample-membership checks and use the same bounded
    // pure-operation semantics as evaluation to prove input-only failures and
    // the minimum work required by every necessarily demanded output.
    let minimum_work = super::pure::preflight_work_metered(profile, inputs, work_limit, meter)?;
    Ok(ProfilePreflight {
        profile,
        inputs,
        work_limit,
        input_list_values,
        minimum_work_units: minimum_work,
    })
}

fn validate_range(
    index: usize,
    must_contain_zero: bool,
    range: IntegerRange,
) -> Result<(), ProfileError> {
    if range.lower() > range.upper() || (must_contain_zero && !range.contains_zero()) {
        return Err(ProfileError::InvalidInputRange {
            input: index as u32,
        });
    }
    Ok(())
}
