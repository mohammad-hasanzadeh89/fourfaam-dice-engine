//! Small, deterministic, host-neutral WASM request transport.
//!
//! The ABI uses one fixed-size request region and one fixed-size response
//! region owned by this module instance. Hosts transfer UTF-8 bytes through the
//! exported linear memory, then invoke a synchronous request function. There is
//! no JavaScript import, allocator hand-off, global RNG, or pointer dereference
//! in Rust's transport code.
#![deny(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::io::{self, Write};

use fourfaam_dice_engine::exact::{
    ExactRational, RoundingConfig, RoundingConvention, RoundingMode,
};
use fourfaam_dice_engine::rng::{ChaCha8Rng, RngSnapshot, Seed256};
use fourfaam_dice_engine::{Budget, BudgetUsage, Error as DiceError, Limits, dice};
use serde::de::Deserialize;
use serde::{Deserialize as DeriveDeserialize, Serialize};
use serde_json::value::RawValue;

/// The ABI and JSON envelope version implemented by this crate.
pub const ABI_VERSION: u32 = 1;
/// Maximum UTF-8 request and response buffer size in bytes.
pub const BUFFER_CAPACITY: usize = 65_536;
/// Maximum number of dice in one web transport operation.
pub const MAX_LOGICAL_DRAWS: u64 = 1_024;
/// Status returned when the response buffer can be read.
pub const STATUS_READY: u32 = 0;
/// Status returned if a request is attempted while this instance is busy.
pub const STATUS_BUSY: u32 = 1;

const FALLBACK_RESPONSE: &[u8] =
    br#"{"abi_version":1,"ok":false,"error":{"code":"internal_error","message":"response encoding failed"}}"#;

#[derive(Debug, DeriveDeserialize)]
struct OperationRequest {
    op: String,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct RoundExactRequest {
    abi_version: u32,
    op: String,
    numerator: String,
    denominator: String,
    mode: RoundingMode,
    convention: RoundingConvention,
    #[serde(default)]
    minimum_magnitude: RequiredNullableString,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct CreateSnapshotRequest {
    abi_version: u32,
    op: String,
    seed: [u8; 32],
    stream: String,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct ValidateSnapshotRequest<'a> {
    abi_version: u32,
    op: String,
    #[serde(borrow)]
    snapshot: &'a RawValue,
}

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct RollDiceRequest<'a> {
    abi_version: u32,
    op: String,
    #[serde(borrow)]
    snapshot: &'a RawValue,
    count: String,
    sides: String,
}

/// An Option field wrapper which does not make an omitted field default to None.
#[derive(Debug, Default)]
enum RequiredNullableString {
    #[default]
    Missing,
    Null,
    Value(String),
}

impl<'de> Deserialize<'de> for RequiredNullableString {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct NullableStringVisitor;

        impl<'de> serde::de::Visitor<'de> for NullableStringVisitor {
            type Value = RequiredNullableString;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("null or a decimal string")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(RequiredNullableString::Null)
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(RequiredNullableString::Null)
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                String::deserialize(deserializer).map(RequiredNullableString::Value)
            }
        }

        deserializer.deserialize_option(NullableStringVisitor)
    }
}

#[derive(Serialize)]
#[serde(untagged)]
enum Response {
    RoundSuccess(RoundSuccessResponse),
    SnapshotSuccess(SnapshotSuccessResponse),
    DiceSuccess(DiceSuccessResponse),
    Failure(FailureResponse),
}

#[derive(Serialize)]
struct RoundSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: RoundedResult,
}

#[derive(Serialize)]
struct RoundedResult {
    value: String,
}

#[derive(Serialize)]
struct SnapshotSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: SnapshotResult,
}

#[derive(Serialize)]
struct SnapshotResult {
    snapshot: RngSnapshot,
}

#[derive(Serialize)]
struct DiceSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: DiceResult,
}

#[derive(Serialize)]
struct DiceResult {
    values: Vec<String>,
    total: String,
    snapshot: RngSnapshot,
    usage: UsageResult,
}

#[derive(Serialize)]
struct UsageResult {
    work_units: String,
    logical_draws: String,
    raw_rng_calls: String,
}

impl From<BudgetUsage> for UsageResult {
    fn from(usage: BudgetUsage) -> Self {
        Self {
            work_units: usage.work_units.to_string(),
            logical_draws: usage.logical_draws.to_string(),
            raw_rng_calls: usage.raw_rng_calls.to_string(),
        }
    }
}

#[derive(Serialize)]
struct FailureResponse {
    abi_version: u32,
    ok: bool,
    error: ErrorBody,
}

#[derive(Serialize)]
struct ErrorBody {
    code: &'static str,
    message: &'static str,
}

impl Response {
    fn failure(code: &'static str, message: &'static str) -> Self {
        Self::failure_body(ErrorBody { code, message })
    }

    fn failure_body(error: ErrorBody) -> Self {
        Self::Failure(FailureResponse {
            abi_version: ABI_VERSION,
            ok: false,
            error,
        })
    }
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

fn parse_u64_decimal(value: &str) -> Option<u64> {
    if !canonical_unsigned_decimal(value) {
        return None;
    }
    value.parse().ok()
}

fn execute_json(input: &[u8]) -> Response {
    let request: OperationRequest = match serde_json::from_slice(input) {
        Ok(request) => request,
        Err(_) => {
            return Response::failure(
                "invalid_request",
                "request must be valid JSON matching a strict version 1 operation schema",
            );
        }
    };

    match request.op.as_str() {
        "round_exact" => execute_round_exact(input),
        "create_snapshot" => execute_create_snapshot(input),
        "validate_snapshot" => execute_validate_snapshot(input),
        "roll_dice" => execute_roll_dice(input),
        _ => Response::failure(
            "unknown_operation",
            "operation is not supported by ABI version 1",
        ),
    }
}

fn decode_request<'de, T: DeriveDeserialize<'de>>(request: &'de [u8]) -> Result<T, ErrorBody> {
    serde_json::from_slice(request).map_err(|_| ErrorBody {
        code: "invalid_request",
        message: "request does not match its strict operation schema",
    })
}

fn check_abi_version(version: u32) -> Result<(), ErrorBody> {
    if version == ABI_VERSION {
        Ok(())
    } else {
        Err(ErrorBody {
            code: "unsupported_version",
            message: "request ABI version is unsupported",
        })
    }
}

fn execute_round_exact(input: &[u8]) -> Response {
    let request: RoundExactRequest = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "round_exact" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }

    if !canonical_signed_decimal(&request.numerator)
        || !canonical_unsigned_decimal(&request.denominator)
    {
        return Response::failure(
            "invalid_rational",
            "numerator and denominator must be canonical decimal strings",
        );
    }
    let numerator = match request.numerator.parse::<i128>() {
        Ok(value) => value,
        Err(_) => {
            return Response::failure(
                "invalid_rational",
                "rational is outside the supported range",
            );
        }
    };
    let denominator = match request.denominator.parse::<u128>() {
        Ok(value) if value != 0 => value,
        _ => return Response::failure("invalid_rational", "denominator must be positive u128"),
    };
    let minimum_magnitude = match request.minimum_magnitude {
        RequiredNullableString::Missing => {
            return Response::failure(
                "invalid_request",
                "minimum_magnitude is a required nullable field",
            );
        }
        RequiredNullableString::Null => None,
        RequiredNullableString::Value(value) if canonical_unsigned_decimal(&value) => {
            match value.parse::<u128>() {
                Ok(value) => Some(value),
                Err(_) => {
                    return Response::failure(
                        "invalid_rounding_config",
                        "minimum_magnitude is outside the supported range",
                    );
                }
            }
        }
        RequiredNullableString::Value(_) => {
            return Response::failure(
                "invalid_rounding_config",
                "minimum_magnitude must be null or a canonical unsigned decimal string",
            );
        }
    };

    let rational = match ExactRational::from_parts(numerator, denominator) {
        Ok(value) => value,
        Err(_) => return Response::failure("invalid_rational", "denominator must be positive"),
    };
    let config = RoundingConfig {
        mode: request.mode,
        convention: request.convention,
        minimum_magnitude,
    };
    match rational.round(config) {
        Ok(value) => Response::RoundSuccess(RoundSuccessResponse {
            abi_version: ABI_VERSION,
            ok: true,
            result: RoundedResult {
                value: value.to_string(),
            },
        }),
        Err(_) => Response::failure(
            "rounding_overflow",
            "rounded integer is outside the supported i128 range",
        ),
    }
}

fn execute_create_snapshot(input: &[u8]) -> Response {
    let request: CreateSnapshotRequest = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "create_snapshot" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    let Some(stream) = parse_u64_decimal(&request.stream) else {
        return Response::failure(
            "invalid_snapshot",
            "stream must be a canonical unsigned u64 decimal string",
        );
    };
    let rng = ChaCha8Rng::with_stream(Seed256::from_bytes(request.seed), stream);
    snapshot_success(rng.snapshot())
}

fn execute_validate_snapshot(input: &[u8]) -> Response {
    let request: ValidateSnapshotRequest<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "validate_snapshot" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    let snapshot = match decode_snapshot(request.snapshot) {
        Ok(snapshot) => snapshot,
        Err(error) => return Response::failure_body(error),
    };
    snapshot_success(snapshot)
}

fn execute_roll_dice(input: &[u8]) -> Response {
    let request: RollDiceRequest<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "roll_dice" {
        return Response::failure("invalid_request", "op does not match the operation schema");
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    let Some(count) = parse_u64_decimal(&request.count) else {
        return Response::failure(
            "invalid_dice_request",
            "count must be a canonical unsigned u64 decimal string",
        );
    };
    let Some(sides) = parse_u64_decimal(&request.sides) else {
        return Response::failure(
            "invalid_dice_request",
            "sides must be a canonical unsigned u64 decimal string",
        );
    };
    let snapshot = match decode_snapshot(request.snapshot) {
        Ok(snapshot) => snapshot,
        Err(error) => return Response::failure_body(error),
    };
    let mut rng = match ChaCha8Rng::restore(&snapshot) {
        Ok(rng) => rng,
        Err(_) => {
            return Response::failure("invalid_snapshot", "RNG snapshot cannot be restored");
        }
    };

    let limits = Limits {
        max_logical_draws: Some(MAX_LOGICAL_DRAWS),
        ..Limits::default()
    };
    let mut budget = Budget::new(limits);
    match dice::roll_dice_with_budget(&mut rng, count, sides, &mut budget) {
        Ok(roll) => Response::DiceSuccess(DiceSuccessResponse {
            abi_version: ABI_VERSION,
            ok: true,
            result: DiceResult {
                values: roll.values().iter().map(u64::to_string).collect(),
                total: roll.total().to_string(),
                snapshot: rng.snapshot(),
                usage: budget.usage().into(),
            },
        }),
        Err(error) => dice_error(error),
    }
}

fn decode_snapshot(value: &RawValue) -> Result<RngSnapshot, ErrorBody> {
    serde_json::from_str(value.get()).map_err(|_| ErrorBody {
        code: "invalid_snapshot",
        message: "RNG snapshot schema or contract is invalid",
    })
}

fn snapshot_success(snapshot: RngSnapshot) -> Response {
    Response::SnapshotSuccess(SnapshotSuccessResponse {
        abi_version: ABI_VERSION,
        ok: true,
        result: SnapshotResult { snapshot },
    })
}

fn dice_error(error: DiceError) -> Response {
    match error {
        DiceError::LimitExceeded { .. } => Response::failure(
            "resource_limit_exceeded",
            "dice operation exceeded a configured core or WASM resource limit",
        ),
        DiceError::AllocationFailed { .. } => Response::failure(
            "resource_limit_exceeded",
            "dice operation could not allocate its bounded result trace",
        ),
        DiceError::InvalidInput { .. } => Response::failure(
            "invalid_dice_request",
            "dice request has an invalid count or sides value",
        ),
        DiceError::ArithmeticOverflow { .. } => Response::failure(
            "arithmetic_overflow",
            "dice operation exceeded a checked arithmetic boundary",
        ),
        DiceError::UnsupportedVersion { .. } => Response::failure(
            "unsupported_version",
            "dice operation requires an unsupported deterministic contract",
        ),
    }
}

/// A writer that never accepts more than the fixed response capacity.
struct FixedWriter<'a> {
    buffer: &'a mut [u8],
    len: usize,
}

impl Write for FixedWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let remaining = self.buffer.len().saturating_sub(self.len);
        if remaining == 0 {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "fixed WASM response buffer is full",
            ));
        }
        let written = bytes.len().min(remaining);
        self.buffer[self.len..self.len + written].copy_from_slice(&bytes[..written]);
        self.len += written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Buffers {
    input: Vec<u8>,
    output: Vec<u8>,
    output_len: usize,
}

impl Buffers {
    fn new() -> Self {
        Self {
            input: vec![0; BUFFER_CAPACITY],
            output: vec![0; BUFFER_CAPACITY],
            output_len: 0,
        }
    }

    fn write_response(&mut self, response: &Response) {
        let result = {
            let mut writer = FixedWriter {
                buffer: &mut self.output,
                len: 0,
            };
            serde_json::to_writer(&mut writer, response).map(|()| writer.len)
        };
        match result {
            Ok(encoded_len) => self.output_len = encoded_len,
            Err(_) => {
                self.output[..FALLBACK_RESPONSE.len()].copy_from_slice(FALLBACK_RESPONSE);
                self.output_len = FALLBACK_RESPONSE.len();
            }
        }
    }

    fn execute(&mut self, input_len: u32) {
        let response = if input_len as usize > BUFFER_CAPACITY {
            Response::failure(
                "request_too_large",
                "request length exceeds the fixed transport buffer",
            )
        } else {
            execute_json(&self.input[..input_len as usize])
        };
        self.write_response(&response);
    }
}

thread_local! {
    /// Per-instance buffers; every WASM instance gets independent transport state.
    static BUFFERS: RefCell<Buffers> = RefCell::new(Buffers::new());
}

fn with_buffers<R>(operation: impl FnOnce(&Buffers) -> R) -> Option<R> {
    BUFFERS
        .try_with(|buffers| buffers.try_borrow().ok().map(|buffers| operation(&buffers)))
        .ok()
        .flatten()
}

/// Return the address of this instance's input buffer in its exported memory.
/// The host may write at most [`fourfaam_wasm_input_capacity`] bytes there.
/// The exclusive buffer borrow ends before this function returns; the address
/// remains valid for this instance because the input allocation is not resized.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_input_ptr() -> u32 {
    BUFFERS
        .try_with(|buffers| {
            buffers
                .try_borrow_mut()
                .ok()
                .map(|mut buffers| buffers.input.as_mut_ptr() as usize as u32)
        })
        .ok()
        .flatten()
        .unwrap_or(0)
}

/// Return the fixed request-buffer capacity in bytes.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_input_capacity() -> u32 {
    BUFFER_CAPACITY as u32
}

/// Return the address of this instance's response buffer in its exported memory.
/// The host must treat this region as read-only; Rust writes responses there.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_output_ptr() -> u32 {
    with_buffers(|buffers| buffers.output.as_ptr() as usize as u32).unwrap_or(0)
}

/// Return the fixed response-buffer capacity in bytes.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_output_capacity() -> u32 {
    BUFFER_CAPACITY as u32
}

/// Return the number of response bytes produced by the most recent request.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_response_len() -> u32 {
    with_buffers(|buffers| buffers.output_len as u32).unwrap_or(0)
}

/// Return the transport envelope version.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_abi_version() -> u32 {
    ABI_VERSION
}

/// Process `input_len` bytes previously written to this instance's input buffer.
///
/// `STATUS_READY` means a response is available, including structured errors
/// for malformed/oversize requests. `STATUS_BUSY` means a reentrant call could
/// not borrow the instance buffer state; in that case response length is zero.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn fourfaam_wasm_execute(input_len: u32) -> u32 {
    let result = BUFFERS.try_with(|buffers| {
        buffers
            .try_borrow_mut()
            .ok()
            .map(|mut buffers| buffers.execute(input_len))
    });
    match result {
        Ok(Some(())) => STATUS_READY,
        Ok(None) | Err(_) => STATUS_BUSY,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{ABI_VERSION, BUFFER_CAPACITY, Buffers, Response, STATUS_READY, execute_json};

    fn response(input: Value) -> Value {
        let request = serde_json::to_vec(&input).unwrap();
        response_raw(&request)
    }

    fn response_raw(input: &[u8]) -> Value {
        let response = execute_json(input);
        match response {
            Response::RoundSuccess(success) => serde_json::to_value(success).unwrap(),
            Response::SnapshotSuccess(success) => serde_json::to_value(success).unwrap(),
            Response::DiceSuccess(success) => serde_json::to_value(success).unwrap(),
            Response::Failure(failure) => serde_json::to_value(failure).unwrap(),
        }
    }

    fn snapshot(seed: Value, stream: &str, position: &str) -> Value {
        json!({
            "schema_version": 1,
            "rng_version": 1,
            "sampling_version": 1,
            "seed": seed,
            "stream": stream,
            "word_position": position,
        })
    }

    fn raw_seed() -> Value {
        Value::Array((0..32).map(|byte| json!(byte)).collect())
    }

    fn round_request(numerator: &str, denominator: &str, mode: &str, convention: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "round_exact",
            "numerator": numerator,
            "denominator": denominator,
            "mode": mode,
            "convention": convention,
            "minimum_magnitude": null,
        })
    }

    fn roll_request(snapshot: Value, count: &str, sides: &str) -> Value {
        json!({
            "abi_version": 1,
            "op": "roll_dice",
            "snapshot": snapshot,
            "count": count,
            "sides": sides,
        })
    }

    #[test]
    fn exact_rounding_abi_v1_shape_and_precision_remain_unchanged() {
        let output = response(round_request(
            "9007199254740993",
            "1",
            "HalfUp",
            "Magnitude",
        ));
        assert_eq!(output["abi_version"], ABI_VERSION);
        assert_eq!(output["ok"], true);
        assert_eq!(output["result"]["value"], "9007199254740993");
    }

    #[test]
    fn exact_rounding_ties_and_strict_request_validation_remain_unchanged() {
        let cases = [
            ("5", "2", "HalfDown", "Magnitude", "2"),
            ("5", "2", "HalfUp", "Magnitude", "3"),
            ("-5", "2", "HalfDown", "Magnitude", "-2"),
            ("-5", "2", "HalfUp", "Magnitude", "-3"),
            ("-5", "2", "HalfDown", "Directional", "-3"),
            ("-5", "2", "HalfUp", "Directional", "-2"),
        ];
        for (numerator, denominator, mode, convention, expected) in cases {
            let output = response(round_request(numerator, denominator, mode, convention));
            assert_eq!(output["ok"], true);
            assert_eq!(output["result"]["value"], expected);
        }

        for invalid in [
            json!({"abi_version":1,"op":"round_exact"}),
            round_request("-0", "1", "HalfUp", "Magnitude"),
            round_request("1", "0", "HalfUp", "Magnitude"),
            round_request("01", "1", "HalfUp", "Magnitude"),
            json!({"abi_version":1,"op":"round_exact","numerator":"1","denominator":"1","mode":"HalfUp","convention":"Magnitude","minimum_magnitude":null,"other":true}),
        ] {
            assert_eq!(response(invalid)["ok"], false);
        }
    }

    #[test]
    fn raw_duplicate_request_and_snapshot_fields_are_rejected() {
        let duplicate_rounding_field = br#"{"abi_version":1,"op":"round_exact","numerator":"1","numerator":"5","denominator":"2","mode":"HalfUp","convention":"Magnitude","minimum_magnitude":null}"#;
        let rounding = response_raw(duplicate_rounding_field);
        assert_eq!(rounding["ok"], false);
        assert_eq!(rounding["error"]["code"], "invalid_request");

        let duplicate_nested_snapshot_field = br#"{"abi_version":1,"op":"validate_snapshot","snapshot":{"schema_version":1,"rng_version":1,"rng_version":1,"sampling_version":1,"seed":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31],"stream":"0","word_position":"0"}}"#;
        let snapshot = response_raw(duplicate_nested_snapshot_field);
        assert_eq!(snapshot["ok"], false);
        assert_eq!(snapshot["error"]["code"], "invalid_snapshot");
    }

    #[test]
    fn version_unknown_operation_and_oversize_length_handling_are_stable() {
        let mut other_version = round_request("1", "1", "HalfUp", "Magnitude");
        other_version["abi_version"] = json!(2);
        assert_eq!(
            response(other_version)["error"]["code"],
            "unsupported_version"
        );
        assert_eq!(
            response(json!({"abi_version":1,"op":"future_op"}))["error"]["code"],
            "unknown_operation"
        );

        let mut buffers = Buffers::new();
        buffers.execute((BUFFER_CAPACITY as u32) + 1);
        assert!(buffers.output_len > 0);
        let output: Value = serde_json::from_slice(&buffers.output[..buffers.output_len]).unwrap();
        assert_eq!(output["error"]["code"], "request_too_large");
        assert_eq!(STATUS_READY, 0);
    }

    #[test]
    fn snapshot_creation_and_portable_round_trip_preserve_wide_fields() {
        let high_stream = "18446744073709551615";
        let position = ((1_u128 << 68) - 1).to_string();
        let portable = snapshot(raw_seed(), high_stream, &position);
        let imported = json!({
            "abi_version":1,
            "op":"validate_snapshot",
            "snapshot":portable,
        });
        let output = response(imported);
        assert_eq!(output["ok"], true);
        assert_eq!(output["result"]["snapshot"]["stream"], high_stream);
        assert_eq!(output["result"]["snapshot"]["word_position"], position);
        assert_eq!(output["result"]["snapshot"]["seed"], raw_seed());

        let created = response(json!({
            "abi_version":1,
            "op":"create_snapshot",
            "seed":raw_seed(),
            "stream":high_stream,
        }));
        assert_eq!(created["ok"], true);
        assert_eq!(created["result"]["snapshot"]["stream"], high_stream);
        assert_eq!(created["result"]["snapshot"]["word_position"], "0");
        assert_eq!(created["result"]["snapshot"]["schema_version"], 1);
    }

    #[test]
    fn malformed_snapshots_and_unknown_fields_are_rejected_without_state() {
        let valid_seed = raw_seed();
        let mut invalids = Vec::new();

        let mut bad_seed = valid_seed.clone();
        bad_seed.as_array_mut().unwrap().pop();
        invalids.push(snapshot(bad_seed, "0", "0"));

        let mut unknown = snapshot(valid_seed.clone(), "0", "0");
        unknown["extra"] = json!(true);
        invalids.push(unknown);

        let mut unsupported = snapshot(valid_seed.clone(), "0", "0");
        unsupported["rng_version"] = json!(2);
        invalids.push(unsupported);
        invalids.push(snapshot(valid_seed.clone(), "00", "0"));
        invalids.push(snapshot(valid_seed.clone(), "0", "295147905179352825856"));

        for snapshot in invalids {
            let invalid = response(json!({
                "abi_version":1,
                "op":"validate_snapshot",
                "snapshot":snapshot,
            }));
            assert_eq!(invalid["ok"], false);
            assert_eq!(invalid["error"]["code"], "invalid_snapshot");
        }

        let initial = roll_request(snapshot(valid_seed, "0", "0"), "4", "6");
        let first = response(initial.clone());
        assert_eq!(first["result"]["values"], json!(["3", "2", "2", "5"]));
        assert_eq!(
            response(initial)["result"]["values"],
            first["result"]["values"]
        );
    }

    #[test]
    fn dice_golden_and_explicit_snapshot_continuation_match_phase_one_reference() {
        // Independent Phase 1 vectors use seed bytes 00..1f. Their raw stream-zero
        // words map under sampling v1 to 3, 2, 2, 5 for four d6, then 2, 6.
        let first = response(roll_request(snapshot(raw_seed(), "0", "0"), "4", "6"));
        assert_eq!(first["ok"], true);
        assert_eq!(first["result"]["values"], json!(["3", "2", "2", "5"]));
        assert_eq!(first["result"]["total"], "12");
        assert_eq!(first["result"]["snapshot"]["word_position"], "8");
        assert_eq!(first["result"]["usage"]["logical_draws"], "4");
        assert_eq!(first["result"]["usage"]["raw_rng_calls"], "4");
        assert_eq!(first["result"]["usage"]["work_units"], "4");

        let next = response(roll_request(first["result"]["snapshot"].clone(), "2", "6"));
        assert_eq!(next["result"]["values"], json!(["2", "6"]));
        assert_eq!(next["result"]["snapshot"]["word_position"], "12");
    }

    #[test]
    fn same_seed_separate_streams_are_independent_and_large_dice_are_exact() {
        let zero_stream = response(roll_request(snapshot(raw_seed(), "0", "0"), "4", "6"));
        let high_stream = response(roll_request(
            snapshot(raw_seed(), "18364758544493064720", "0"),
            "4",
            "6",
        ));
        assert_eq!(zero_stream["result"]["values"], json!(["3", "2", "2", "5"]));
        assert_eq!(high_stream["result"]["values"], json!(["4", "6", "5", "4"]));
        assert_ne!(
            zero_stream["result"]["values"],
            high_stream["result"]["values"]
        );

        let extreme = response(roll_request(
            snapshot(raw_seed(), "0", ((1_u128 << 68) - 1).to_string().as_str()),
            "1024",
            "18446744073709551615",
        ));
        assert_eq!(extreme["ok"], true);
        let total: u128 = extreme["result"]["total"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(total > u128::from(u64::MAX));
        assert_eq!(extreme["result"]["values"].as_array().unwrap().len(), 1024);
        assert_eq!(extreme["result"]["usage"]["logical_draws"], "1024");
        assert_eq!(extreme["result"]["usage"]["raw_rng_calls"], "1024");
        assert_eq!(extreme["result"]["usage"]["work_units"], "1024");
        assert_eq!(extreme["result"]["snapshot"]["stream"], "0");
        assert_eq!(extreme["result"]["snapshot"]["word_position"], "2047");
    }

    #[test]
    fn logical_draw_cap_returns_structured_error_without_mutable_rng_state() {
        let initial_snapshot = snapshot(raw_seed(), "7", "20");
        let over_limit = response(roll_request(initial_snapshot.clone(), "1025", "6"));
        assert_eq!(over_limit["ok"], false);
        assert_eq!(over_limit["error"]["code"], "resource_limit_exceeded");

        let replay = response(roll_request(initial_snapshot, "1", "6"));
        assert_eq!(replay["result"]["snapshot"]["word_position"], "22");
    }
}
