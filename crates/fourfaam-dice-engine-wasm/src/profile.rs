//! Strict ABI v1 transport for native generic FDN profile definitions.

use fourfaam_dice_engine::Error as DiceError;
use fourfaam_dice_engine::fdn::profile::{
    self, InputType, InputValue, IntegerRange, PreflightLimits, Profile, ProfileError,
    ProfileEvaluationSnapshot, ProfileSampledSnapshot, ProfileSamplingError, ProfileSnapshotError,
    SampleBinding, ValueType,
};
use fourfaam_dice_engine::fdn::{
    EvaluationConfig, EvaluationErrorKind, ExpressionLimits, FdnError,
};
use fourfaam_dice_engine::rng::{ChaCha8Rng, RngSnapshot};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};

const MAX_PROFILE_JSON_BYTES: usize = 32 * 1024;
const MAX_PROFILE_SAMPLE_VALUES: u64 = 256;
const MAX_PROFILE_INPUT_LIST_VALUES: u64 = 256;
const MAX_PROFILE_WORK_UNITS: u64 = 100_000;
const MAX_PROFILE_EVALUATION_DIAGNOSTIC_UNITS: usize = 8_192;
const MAX_PROFILE_DIAGNOSTIC_LIST_LEN: usize = 256;

#[derive(Debug)]
pub(super) struct TransportError {
    pub(super) code: &'static str,
    pub(super) message: &'static str,
}

impl TransportError {
    pub(super) const fn new(code: &'static str, message: &'static str) -> Self {
        Self { code, message }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EvaluateProfileRequest {
    abi_version: u32,
    op: String,
    profile_json: String,
    inputs: Vec<InputWire>,
    bindings: Vec<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RollProfileRequest<'a> {
    abi_version: u32,
    op: String,
    profile_json: String,
    inputs: Vec<InputWire>,
    #[serde(borrow)]
    snapshot: &'a RawValue,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum InputWire {
    Integer(String),
    IntegerList(Vec<String>),
    Boolean(bool),
    OptionalInteger(Option<String>),
    OptionalIntegerRange(Option<IntegerRangeWire>),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IntegerRangeWire {
    lower: String,
    upper: String,
}

#[derive(Debug)]
pub(super) enum OwnedInputValue {
    Integer(i128),
    IntegerList(Vec<i128>),
    Boolean(bool),
    OptionalInteger(Option<i128>),
    OptionalIntegerRange(Option<IntegerRange>),
}

impl OwnedInputValue {
    pub(super) fn as_input_value(&self) -> InputValue<'_> {
        match self {
            Self::Integer(value) => InputValue::Integer(*value),
            Self::IntegerList(values) => InputValue::IntegerList(values),
            Self::Boolean(value) => InputValue::Boolean(*value),
            Self::OptionalInteger(value) => InputValue::OptionalInteger(*value),
            Self::OptionalIntegerRange(value) => InputValue::OptionalIntegerRange(*value),
        }
    }
}

pub(super) fn evaluate(input: &[u8]) -> Result<Value, TransportError> {
    let request: EvaluateProfileRequest = serde_json::from_slice(input).map_err(|_| {
        TransportError::new(
            "invalid_request",
            "request does not match the strict evaluate_profile schema",
        )
    })?;
    check_request_header(request.abi_version, &request.op, "evaluate_profile")?;

    let profile = decode_profile(&request.profile_json)?;
    let owned_inputs = decode_inputs(&request.inputs, &profile)?;
    let inputs: Vec<InputValue<'_>> = owned_inputs
        .iter()
        .map(OwnedInputValue::as_input_value)
        .collect();
    let limits = preflight_limits()?;
    let preflight = profile.preflight(&inputs, limits).map_err(profile_error)?;
    ensure_diagnostic_budget(&profile)?;

    let raw_bindings = decode_bindings(&request.bindings, &profile)?;
    let bindings: Vec<SampleBinding<'_>> = raw_bindings
        .iter()
        .map(|values| SampleBinding::new(values))
        .collect();
    let evaluation = preflight.evaluate(&bindings).map_err(profile_error)?;
    capture_evaluation(&evaluation)
}

pub(super) fn roll(input: &[u8]) -> Result<Value, TransportError> {
    let request: RollProfileRequest<'_> = serde_json::from_slice(input).map_err(|_| {
        TransportError::new(
            "invalid_request",
            "request does not match the strict roll_profile schema",
        )
    })?;
    check_request_header(request.abi_version, &request.op, "roll_profile")?;

    let profile = decode_profile(&request.profile_json)?;
    let owned_inputs = decode_inputs(&request.inputs, &profile)?;
    let inputs: Vec<InputValue<'_>> = owned_inputs
        .iter()
        .map(OwnedInputValue::as_input_value)
        .collect();
    let limits = preflight_limits()?;
    let preflight = profile.preflight(&inputs, limits).map_err(profile_error)?;
    ensure_diagnostic_budget(&profile)?;

    let native_snapshot: RngSnapshot =
        serde_json::from_str(request.snapshot.get()).map_err(|_| {
            TransportError::new(
                "invalid_snapshot",
                "RNG snapshot schema or contract is invalid",
            )
        })?;
    let mut rng = ChaCha8Rng::restore(&native_snapshot)
        .map_err(|_| TransportError::new("invalid_snapshot", "RNG snapshot cannot be restored"))?;

    let mut expression_limits = ExpressionLimits::default();
    expression_limits.dice.max_logical_draws = Some(256);
    let mut evaluation_config = EvaluationConfig::with_limits(expression_limits);
    evaluation_config.max_trace_entries = Some(4_096);
    let sampled =
        profile::sample(&preflight, &mut rng, evaluation_config).map_err(sampling_error)?;
    let bindings = sampled.bindings(&preflight).map_err(sampling_error)?;
    let evaluation = preflight
        .reborrow()
        .evaluate(&bindings)
        .map_err(profile_error)?;

    let evaluation = capture_evaluation_snapshot(&evaluation)?;
    let sampling = ProfileSampledSnapshot::capture(&sampled).map_err(snapshot_error)?;
    let mut evaluation = serde_json::to_value(evaluation).map_err(|_| {
        TransportError::new(
            "internal_error",
            "profile evaluation diagnostic conversion failed",
        )
    })?;
    let mut sampling = serde_json::to_value(sampling).map_err(|_| {
        TransportError::new(
            "internal_error",
            "profile sampling diagnostic conversion failed",
        )
    })?;
    decimalize_numbers(&mut evaluation)?;
    decimalize_numbers(&mut sampling)?;

    let result = serde_json::json!({
        "evaluation": evaluation,
        "sampling": sampling,
        "snapshot": rng.snapshot(),
    });
    Ok(result)
}

fn check_request_header(
    abi_version: u32,
    op: &str,
    expected_op: &'static str,
) -> Result<(), TransportError> {
    if abi_version != 1 {
        return Err(TransportError::new(
            "unsupported_version",
            "request ABI version is unsupported",
        ));
    }
    if op != expected_op {
        return Err(TransportError::new(
            "invalid_request",
            "op does not match the operation schema",
        ));
    }
    Ok(())
}

pub(super) fn decode_profile(profile_json: &str) -> Result<Profile, TransportError> {
    if profile_json.len() > MAX_PROFILE_JSON_BYTES {
        return Err(TransportError::new(
            "resource_limit_exceeded",
            "profile_json exceeds the 32 KiB UTF-8 limit",
        ));
    }
    // Decode the original native Phase 7 JSON text directly into the typed
    // definition. Do not route it through serde_json::Value: exact u64 fields
    // and duplicate-field rejection are part of this transport contract.
    serde_json::from_str(profile_json).map_err(|_| {
        TransportError::new(
            "invalid_profile",
            "profile_json is not a valid native FDN profile definition",
        )
    })
}

fn decode_inputs(
    wire: &[InputWire],
    profile: &Profile,
) -> Result<Vec<OwnedInputValue>, TransportError> {
    if wire.len() != profile.inputs().len() {
        return Err(TransportError::new(
            "invalid_inputs",
            "inputs must contain exactly one value per ordered profile input",
        ));
    }
    let mut list_values = 0_usize;
    for value in wire {
        if let InputWire::IntegerList(values) = value {
            list_values = list_values.checked_add(values.len()).ok_or_else(|| {
                TransportError::new("resource_limit_exceeded", "input-list value count overflow")
            })?;
        }
    }
    if list_values > MAX_PROFILE_INPUT_LIST_VALUES as usize {
        return Err(TransportError::new(
            "resource_limit_exceeded",
            "aggregate profile input-list values exceed the 256-value web limit",
        ));
    }

    let mut owned = Vec::new();
    owned.try_reserve_exact(wire.len()).map_err(|_| {
        TransportError::new("resource_limit_exceeded", "profile input allocation failed")
    })?;
    for (value, declaration) in wire.iter().zip(profile.inputs()) {
        let parsed = match value {
            InputWire::Integer(value) => {
                OwnedInputValue::Integer(parse_i128(value, "invalid_inputs")?)
            }
            InputWire::IntegerList(values) => {
                let mut parsed = Vec::new();
                parsed.try_reserve_exact(values.len()).map_err(|_| {
                    TransportError::new(
                        "resource_limit_exceeded",
                        "profile input-list allocation failed",
                    )
                })?;
                for value in values {
                    parsed.push(parse_i128(value, "invalid_inputs")?);
                }
                OwnedInputValue::IntegerList(parsed)
            }
            InputWire::Boolean(value) => OwnedInputValue::Boolean(*value),
            InputWire::OptionalInteger(value) => OwnedInputValue::OptionalInteger(
                value
                    .as_deref()
                    .map(|value| parse_i128(value, "invalid_inputs"))
                    .transpose()?,
            ),
            InputWire::OptionalIntegerRange(value) => {
                let range = value
                    .as_ref()
                    .map(|range| {
                        let lower = parse_i128(&range.lower, "invalid_inputs")?;
                        let upper = parse_i128(&range.upper, "invalid_inputs")?;
                        IntegerRange::new(lower, upper).ok_or_else(|| {
                            TransportError::new(
                                "invalid_inputs",
                                "optional_integer_range lower must not exceed upper",
                            )
                        })
                    })
                    .transpose()?;
                OwnedInputValue::OptionalIntegerRange(range)
            }
        };
        if !matches_input_type(declaration.input_type(), &parsed) {
            return Err(TransportError::new(
                "invalid_inputs",
                "an input value tag does not match its declared profile input type",
            ));
        }
        owned.push(parsed);
    }
    Ok(owned)
}

pub(super) fn matches_input_type(input_type: InputType, value: &OwnedInputValue) -> bool {
    matches!(
        (input_type, value),
        (InputType::Integer, OwnedInputValue::Integer(_))
            | (
                InputType::IntegerList { .. },
                OwnedInputValue::IntegerList(_)
            )
            | (InputType::Boolean, OwnedInputValue::Boolean(_))
            | (
                InputType::OptionalInteger,
                OwnedInputValue::OptionalInteger(_)
            )
            | (
                InputType::OptionalIntegerRange { .. },
                OwnedInputValue::OptionalIntegerRange(_)
            )
    )
}

fn decode_bindings(
    wire: &[Vec<String>],
    profile: &Profile,
) -> Result<Vec<Vec<i128>>, TransportError> {
    if wire.len() != profile.samples().len() {
        return Err(TransportError::new(
            "invalid_bindings",
            "bindings must contain exactly one ordered list per sample declaration",
        ));
    }
    let mut total_values = 0_usize;
    for values in wire {
        total_values = total_values.checked_add(values.len()).ok_or_else(|| {
            TransportError::new("resource_limit_exceeded", "binding value count overflow")
        })?;
    }
    if total_values > MAX_PROFILE_SAMPLE_VALUES as usize {
        return Err(TransportError::new(
            "resource_limit_exceeded",
            "aggregate binding values exceed the 256-value web limit",
        ));
    }
    for (values, declaration) in wire.iter().zip(profile.samples()) {
        if values.len() as u64 != declaration.expected_value_count() {
            return Err(TransportError::new(
                "invalid_bindings",
                "a binding list does not match its declared fixed pool length",
            ));
        }
    }

    let mut bindings = Vec::new();
    bindings.try_reserve_exact(wire.len()).map_err(|_| {
        TransportError::new(
            "resource_limit_exceeded",
            "profile binding allocation failed",
        )
    })?;
    for values in wire {
        let mut parsed = Vec::new();
        parsed.try_reserve_exact(values.len()).map_err(|_| {
            TransportError::new(
                "resource_limit_exceeded",
                "profile binding allocation failed",
            )
        })?;
        for value in values {
            parsed.push(parse_i128(value, "invalid_bindings")?);
        }
        bindings.push(parsed);
    }
    Ok(bindings)
}

pub(super) fn parse_i128(value: &str, error_code: &'static str) -> Result<i128, TransportError> {
    if !canonical_signed_decimal(value) {
        return Err(TransportError::new(
            error_code,
            "signed integer values must be canonical decimal i128 strings",
        ));
    }
    value.parse().map_err(|_| {
        TransportError::new(error_code, "signed integer value is outside the i128 range")
    })
}

fn canonical_unsigned_decimal(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes == b"0" {
        return true;
    }
    !bytes.is_empty()
        && bytes[0].is_ascii_digit()
        && bytes[0] != b'0'
        && bytes.iter().all(u8::is_ascii_digit)
}

fn canonical_signed_decimal(value: &str) -> bool {
    if let Some(magnitude) = value.strip_prefix('-') {
        magnitude != "0" && canonical_unsigned_decimal(magnitude)
    } else {
        canonical_unsigned_decimal(value)
    }
}

fn preflight_limits() -> Result<PreflightLimits, TransportError> {
    PreflightLimits::new(
        MAX_PROFILE_SAMPLE_VALUES,
        MAX_PROFILE_INPUT_LIST_VALUES,
        MAX_PROFILE_WORK_UNITS,
    )
    .map_err(|_| TransportError::new("internal_error", "profile web limits are invalid"))
}

fn ensure_diagnostic_budget(profile: &Profile) -> Result<(), TransportError> {
    let slot_count = profile
        .derived()
        .len()
        .checked_add(profile.outputs().len())
        .ok_or_else(|| {
            TransportError::new(
                "resource_limit_exceeded",
                "profile diagnostic slot count overflow",
            )
        })?;
    let list_slots = profile
        .derived()
        .iter()
        .filter(|value| value.value_type() == ValueType::IntegerList)
        .count()
        + profile
            .outputs()
            .iter()
            .filter(|value| value.value_type() == ValueType::IntegerList)
            .count();
    let list_units = list_slots
        .checked_mul(MAX_PROFILE_DIAGNOSTIC_LIST_LEN)
        .ok_or_else(|| {
            TransportError::new(
                "resource_limit_exceeded",
                "profile diagnostic list-unit count overflow",
            )
        })?;
    let estimated_units = slot_count.checked_add(list_units).ok_or_else(|| {
        TransportError::new(
            "resource_limit_exceeded",
            "profile diagnostic unit count overflow",
        )
    })?;
    if estimated_units > MAX_PROFILE_EVALUATION_DIAGNOSTIC_UNITS {
        return Err(TransportError::new(
            "resource_limit_exceeded",
            "profile evaluation diagnostic copy budget exceeds 8192 units",
        ));
    }
    Ok(())
}

fn capture_evaluation(
    evaluation: &fourfaam_dice_engine::fdn::profile::ProfileEvaluation<'_, '_>,
) -> Result<Value, TransportError> {
    let snapshot = capture_evaluation_snapshot(evaluation)?;
    let mut value = serde_json::to_value(snapshot).map_err(|_| {
        TransportError::new(
            "internal_error",
            "profile evaluation diagnostic conversion failed",
        )
    })?;
    decimalize_numbers(&mut value)?;
    Ok(serde_json::json!({ "evaluation": value }))
}

fn capture_evaluation_snapshot(
    evaluation: &fourfaam_dice_engine::fdn::profile::ProfileEvaluation<'_, '_>,
) -> Result<ProfileEvaluationSnapshot, TransportError> {
    ProfileEvaluationSnapshot::capture(evaluation).map_err(snapshot_error)
}

fn snapshot_error(error: ProfileSnapshotError) -> TransportError {
    match error {
        ProfileSnapshotError::ResourceLimit { .. }
        | ProfileSnapshotError::AllocationFailed { .. } => TransportError::new(
            "resource_limit_exceeded",
            "profile result snapshot exceeds a configured resource limit",
        ),
        ProfileSnapshotError::InvalidStructure { .. } => TransportError::new(
            "internal_error",
            "profile result snapshot failed structural validation",
        ),
    }
}

fn profile_error(error: ProfileError) -> TransportError {
    match error {
        ProfileError::InputCount { .. }
        | ProfileError::InputType { .. }
        | ProfileError::InvalidInputRange { .. }
        | ProfileError::InvalidInput { .. } => TransportError::new(
            "invalid_inputs",
            "profile inputs do not satisfy the typed profile preflight",
        ),
        ProfileError::InputListLimit { .. }
        | ProfileError::DefinitionLimit { .. }
        | ProfileError::WorkLimit { .. }
        | ProfileError::AllocationFailed { .. } => TransportError::new(
            "resource_limit_exceeded",
            "profile preflight or evaluation exceeded a configured resource limit",
        ),
        ProfileError::SampleBindingCount { .. } | ProfileError::InvalidSampleBinding { .. } => {
            TransportError::new(
                "invalid_bindings",
                "sample bindings do not match their declared ordered pool definitions",
            )
        }
        ProfileError::ArithmeticOverflow { .. } => TransportError::new(
            "arithmetic_overflow",
            "profile pure arithmetic exceeded the signed i128 range",
        ),
        ProfileError::AmbiguousFrequency => TransportError::new(
            "ambiguous_frequency",
            "profile frequency selection found more than one matching value",
        ),
        ProfileError::MissingOptionalInteger => TransportError::new(
            "missing_optional_integer",
            "profile attempted to extract an absent optional integer",
        ),
        ProfileError::InvertedRange => TransportError::new(
            "invalid_inputs",
            "profile input produced an inverted inclusive range",
        ),
        ProfileError::ListIndexOutOfBounds { .. } => TransportError::new(
            "invalid_inputs",
            "profile input list does not contain a required indexed value",
        ),
        ProfileError::InvalidDefinition { .. }
        | ProfileError::InvalidReference { .. }
        | ProfileError::TypeMismatch { .. }
        | ProfileError::InvalidIdentity
        | ProfileError::InvalidName
        | ProfileError::ZeroVersion
        | ProfileError::DuplicateName { .. }
        | ProfileError::InvalidLimits => TransportError::new(
            "invalid_profile",
            "profile definition or evaluation contract is invalid",
        ),
    }
}

fn sampling_error(error: ProfileSamplingError) -> TransportError {
    match error {
        ProfileSamplingError::Evaluation { source, .. } => match source.kind {
            EvaluationErrorKind::Validation(FdnError::ExpressionLimitExceeded { .. })
            | EvaluationErrorKind::Validation(FdnError::RepresentationLimit { .. })
            | EvaluationErrorKind::TraceLimitExceeded { .. }
            | EvaluationErrorKind::RepresentationLimit { .. }
            | EvaluationErrorKind::Core(DiceError::LimitExceeded { .. })
            | EvaluationErrorKind::Core(DiceError::AllocationFailed { .. })
            | EvaluationErrorKind::Validation(FdnError::Core(
                DiceError::LimitExceeded { .. } | DiceError::AllocationFailed { .. },
            )) => TransportError::new(
                "resource_limit_exceeded",
                "profile sampling exceeded a configured FDN work, draw, trace, or allocation limit",
            ),
            EvaluationErrorKind::Exact(_) => TransportError::new(
                "arithmetic_overflow",
                "profile FDN sampling arithmetic exceeded a checked boundary",
            ),
            EvaluationErrorKind::Validation(FdnError::InvalidExpression { .. })
            | EvaluationErrorKind::Validation(FdnError::FunctionArity { .. })
            | EvaluationErrorKind::InvalidSelection { .. }
            | EvaluationErrorKind::Validation(FdnError::Core(_))
            | EvaluationErrorKind::Core(_) => TransportError::new(
                "profile_sampling_failed",
                "a declared profile sample could not be evaluated",
            ),
        },
        ProfileSamplingError::Profile(error) => profile_error(error),
        ProfileSamplingError::AllocationFailed { .. } => TransportError::new(
            "resource_limit_exceeded",
            "profile sampling could not reserve bounded result storage",
        ),
        ProfileSamplingError::InvalidTrace { .. } | ProfileSamplingError::ProfileMismatch => {
            TransportError::new(
                "internal_error",
                "profile sampling violated a validated native invariant",
            )
        }
    }
}

fn decimalize_numbers(value: &mut Value) -> Result<(), TransportError> {
    match value {
        Value::Number(number) => {
            let decimal = if let Some(value) = number.as_i64() {
                value.to_string()
            } else if let Some(value) = number.as_u64() {
                value.to_string()
            } else {
                return Err(TransportError::new(
                    "internal_error",
                    "profile diagnostic contains a non-integer numeric value",
                ));
            };
            *value = Value::String(decimal);
        }
        Value::Array(values) => {
            for value in values {
                decimalize_numbers(value)?;
            }
        }
        Value::Object(fields) => {
            for value in fields.values_mut() {
                decimalize_numbers(value)?;
            }
        }
        Value::Null | Value::Bool(_) | Value::String(_) => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use fourfaam_dice_engine::fdn::parse;
    use fourfaam_dice_engine::fdn::profile::{InputType, ProfileBuilder, PureOperation, ValueRef};
    use serde_json::{Value, json};

    use super::MAX_PROFILE_JSON_BYTES;

    fn profile_json() -> String {
        let mut builder = ProfileBuilder::new("transport.tests", "ordered-pools", 7).unwrap();
        let wide = builder.add_input("wide", InputType::Integer).unwrap();
        let first = builder.add_sample("first", parse("2d6").unwrap()).unwrap();
        let second = builder.add_sample("second", parse("1d4").unwrap()).unwrap();
        let total = builder
            .add_derived(
                "total",
                PureOperation::Sum {
                    values: ValueRef::SampleList(first),
                },
            )
            .unwrap();
        builder
            .add_output("first", ValueRef::SampleList(first))
            .unwrap();
        builder
            .add_output("second", ValueRef::SampleList(second))
            .unwrap();
        builder
            .add_output("total", ValueRef::Derived(total))
            .unwrap();
        builder.add_output("wide", ValueRef::Input(wide)).unwrap();
        serde_json::to_string(&builder.build().unwrap()).unwrap()
    }

    fn response(request: Value) -> Value {
        serde_json::to_value(crate::execute_json(&serde_json::to_vec(&request).unwrap())).unwrap()
    }

    fn snapshot() -> Value {
        json!({
            "schema_version": 1,
            "rng_version": 1,
            "sampling_version": 1,
            "seed": (0..32).collect::<Vec<u8>>(),
            "stream": "0",
            "word_position": "0"
        })
    }

    fn evaluate_request(profile_json: &str, bindings: Value) -> Value {
        json!({
            "abi_version": 1,
            "op": "evaluate_profile",
            "profile_json": profile_json,
            "inputs": [{"integer": i128::MIN.to_string()}],
            "bindings": bindings
        })
    }

    fn roll_request(profile_json: &str, snapshot: Value) -> Value {
        json!({
            "abi_version": 1,
            "op": "roll_profile",
            "profile_json": profile_json,
            "inputs": [{"integer": i128::MIN.to_string()}],
            "snapshot": snapshot
        })
    }

    #[test]
    fn manual_and_sampled_profile_outputs_match_with_ordered_pools_and_wide_i128() {
        let profile_json = profile_json();
        let rolled = response(roll_request(&profile_json, snapshot()));
        assert_eq!(rolled["ok"], true);
        let sampled = &rolled["result"]["sampling"];
        assert_eq!(sampled["raw_values"][0].as_array().unwrap().len(), 2);
        assert_eq!(sampled["raw_values"][1].as_array().unwrap().len(), 1);
        assert_eq!(sampled["profile_identity"]["identifier"], "ordered-pools");
        assert_eq!(sampled["profile_identity"]["version"], "7");
        assert_eq!(sampled["schema_version"], "1");
        assert_eq!(
            rolled["result"]["evaluation"]["outputs"][3]["integer"],
            i128::MIN.to_string()
        );
        let first_position = rolled["result"]["snapshot"]["word_position"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        assert!(first_position > 0);

        let manual = response(evaluate_request(
            &profile_json,
            sampled["raw_values"].clone(),
        ));
        assert_eq!(manual["ok"], true);
        assert_eq!(
            manual["result"]["evaluation"],
            rolled["result"]["evaluation"]
        );
        assert_eq!(manual["result"].as_object().unwrap().len(), 1);

        let first_continuation = response(roll_request(
            &profile_json,
            rolled["result"]["snapshot"].clone(),
        ));
        let repeated_continuation = response(roll_request(
            &profile_json,
            rolled["result"]["snapshot"].clone(),
        ));
        assert_eq!(first_continuation, repeated_continuation);
        let continued_position = first_continuation["result"]["snapshot"]["word_position"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        assert!(continued_position > first_position);
    }

    #[test]
    fn profile_wire_rejects_duplicate_native_fields_and_noncanonical_or_ambiguous_inputs() {
        let base = profile_json();
        let duplicate = base.replacen(
            "\"profile_ir_version\":1",
            "\"profile_ir_version\":1,\"profile_ir_version\":1",
            1,
        );
        let bad_profile = response(evaluate_request(&duplicate, json!([["1", "2"], ["1"]])));
        assert_eq!(bad_profile["error"]["code"], "invalid_profile");

        let mut bad = evaluate_request(&base, json!([["1", "2"], ["1"]]));
        bad["inputs"] = json!([{"integer": "01"}]);
        let invalid_decimal = response(bad);
        assert_eq!(invalid_decimal["error"]["code"], "invalid_inputs");

        let mut bad = evaluate_request(&base, json!([["1", "2"], ["1"]]));
        bad["inputs"] = json!([{"integer": "1", "boolean": true}]);
        let invalid_tag = response(bad);
        assert_eq!(invalid_tag["error"]["code"], "invalid_request");

        let invalid_binding = response(evaluate_request(&base, json!([["7", "2"], ["1"]])));
        assert_eq!(invalid_binding["error"]["code"], "invalid_bindings");
        let noncanonical_binding = response(evaluate_request(&base, json!([["01", "2"], ["1"]])));
        assert_eq!(noncanonical_binding["error"]["code"], "invalid_bindings");
    }

    #[test]
    fn profile_transport_enforces_collective_sample_input_and_diagnostic_budgets() {
        let mut builder = ProfileBuilder::new("transport.tests", "too-many-samples", 1).unwrap();
        let sample = builder
            .add_sample("large", parse("257d6").unwrap())
            .unwrap();
        builder
            .add_output("large", ValueRef::SampleList(sample))
            .unwrap();
        let too_many_samples = serde_json::to_string(&builder.build().unwrap()).unwrap();
        let failure = response(json!({
            "abi_version": 1,
            "op": "roll_profile",
            "profile_json": too_many_samples,
            "inputs": [],
            "snapshot": snapshot()
        }));
        assert_eq!(failure["error"]["code"], "resource_limit_exceeded");

        let mut builder = ProfileBuilder::new("transport.tests", "list-input", 1).unwrap();
        let values = builder
            .add_input("values", InputType::IntegerList { max_len: 300 })
            .unwrap();
        builder
            .add_output("values", ValueRef::Input(values))
            .unwrap();
        let list_profile = serde_json::to_string(&builder.build().unwrap()).unwrap();
        let values = (0..257).map(|value| value.to_string()).collect::<Vec<_>>();
        let list_request = json!({
            "abi_version": 1,
            "op": "evaluate_profile",
            "profile_json": list_profile,
            "inputs": [{"integer_list": values}],
            "bindings": []
        });
        let failure = response(list_request);
        assert_eq!(failure["error"]["code"], "resource_limit_exceeded");

        let mut builder = ProfileBuilder::new("transport.tests", "too-many-list-slots", 1).unwrap();
        let list = builder
            .add_input("list", InputType::IntegerList { max_len: 256 })
            .unwrap();
        for index in 0..33 {
            builder
                .add_output(format!("values_{index}"), ValueRef::Input(list))
                .unwrap();
        }
        let many_list_outputs = serde_json::to_string(&builder.build().unwrap()).unwrap();
        let input_values = (0..256).map(|value| value.to_string()).collect::<Vec<_>>();
        let diagnostic_request = json!({
            "abi_version": 1,
            "op": "evaluate_profile",
            "profile_json": many_list_outputs,
            "inputs": [{"integer_list": input_values}],
            "bindings": []
        });
        let failure = response(diagnostic_request);
        assert_eq!(failure["error"]["code"], "resource_limit_exceeded");

        let oversized_profile = " ".repeat(MAX_PROFILE_JSON_BYTES + 1);
        let oversized_request = json!({
            "abi_version": 1,
            "op": "evaluate_profile",
            "profile_json": oversized_profile,
            "inputs": [],
            "bindings": []
        });
        let failure = response(oversized_request);
        assert_eq!(failure["error"]["code"], "resource_limit_exceeded");
    }

    #[test]
    fn oversized_profile_result_uses_a_structured_response_byte_limit_error() {
        let mut builder = ProfileBuilder::new("transport.tests", "large-output", 1).unwrap();
        let list = builder
            .add_input("list", InputType::IntegerList { max_len: 256 })
            .unwrap();
        for index in 0..31 {
            builder
                .add_output(format!("values_{index}"), ValueRef::Input(list))
                .unwrap();
        }
        let profile_json = serde_json::to_string(&builder.build().unwrap()).unwrap();
        let input_values = vec![i128::MIN.to_string(); 256];
        let request = json!({
            "abi_version": 1,
            "op": "evaluate_profile",
            "profile_json": profile_json,
            "inputs": [{"integer_list": input_values}],
            "bindings": []
        });
        let bytes = serde_json::to_vec(&request).unwrap();
        assert!(bytes.len() <= crate::BUFFER_CAPACITY);

        let mut buffers = crate::Buffers::new();
        buffers.input[..bytes.len()].copy_from_slice(&bytes);
        buffers.execute(bytes.len() as u32);
        let response: Value =
            serde_json::from_slice(&buffers.output[..buffers.output_len]).unwrap();
        assert_eq!(response["ok"], false);
        assert_eq!(response["error"]["code"], "resource_limit_exceeded");
        assert!(response.get("result").is_none());
    }
}
