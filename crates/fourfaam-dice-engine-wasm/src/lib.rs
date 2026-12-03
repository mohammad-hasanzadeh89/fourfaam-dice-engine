//! Small, deterministic, host-neutral WASM request transport.
//!
//! The ABI uses one fixed-size request region and one fixed-size response
//! region owned by this module instance. Hosts transfer UTF-8 bytes through the
//! exported linear memory, then invoke a synchronous request function. There is
//! no JavaScript import, allocator hand-off, RNG, or pointer dereference in
//! Rust's transport code.
#![deny(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;

use fourfaam_dice_engine::exact::{
    ExactRational, RoundingConfig, RoundingConvention, RoundingMode,
};
use serde::de::Deserialize;
use serde::{Deserialize as DeriveDeserialize, Serialize};

/// The ABI and JSON envelope version implemented by this crate.
pub const ABI_VERSION: u32 = 1;
/// Maximum UTF-8 request and response buffer size in bytes.
pub const BUFFER_CAPACITY: usize = 65_536;
/// Status returned when the response buffer can be read.
pub const STATUS_READY: u32 = 0;
/// Status returned if a request is attempted while this instance is busy.
pub const STATUS_BUSY: u32 = 1;

const FALLBACK_RESPONSE: &[u8] =
    br#"{"abi_version":1,"ok":false,"error":{"code":"internal_error","message":"response encoding failed"}}"#;

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    abi_version: u32,
    op: Operation,
    numerator: String,
    denominator: String,
    mode: RoundingMode,
    convention: RoundingConvention,
    #[serde(default)]
    minimum_magnitude: RequiredNullableString,
}

#[derive(Debug, DeriveDeserialize)]
enum Operation {
    #[serde(rename = "round_exact")]
    RoundExact,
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
    Success(SuccessResponse),
    Failure(FailureResponse),
}

#[derive(Serialize)]
struct SuccessResponse {
    abi_version: u32,
    ok: bool,
    result: RoundedResult,
}

#[derive(Serialize)]
struct RoundedResult {
    value: String,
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
        Self::Failure(FailureResponse {
            abi_version: ABI_VERSION,
            ok: false,
            error: ErrorBody { code, message },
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

fn execute_json(input: &[u8]) -> Response {
    let request: Request = match serde_json::from_slice(input) {
        Ok(request) => request,
        Err(_) => {
            return Response::failure(
                "invalid_request",
                "request must match the strict version 1 request schema",
            );
        }
    };
    if request.abi_version != ABI_VERSION {
        return Response::failure("unsupported_version", "request ABI version is unsupported");
    }
    match request.op {
        Operation::RoundExact => {}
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
        Ok(value) => Response::Success(SuccessResponse {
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
        let encoded = serde_json::to_vec(response).unwrap_or_else(|_| FALLBACK_RESPONSE.to_vec());
        let bytes = if encoded.len() <= BUFFER_CAPACITY {
            encoded.as_slice()
        } else {
            FALLBACK_RESPONSE
        };
        self.output[..bytes.len()].copy_from_slice(bytes);
        self.output_len = bytes.len();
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
    /// Per-instance buffers; every WASM instance gets an independent transport state.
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
    use serde_json::Value;

    use super::{ABI_VERSION, BUFFER_CAPACITY, Buffers, Response, STATUS_READY, execute_json};

    fn request(numerator: &str, denominator: &str, mode: &str, convention: &str) -> String {
        format!(
            r#"{{"abi_version":1,"op":"round_exact","numerator":"{numerator}","denominator":"{denominator}","mode":"{mode}","convention":"{convention}","minimum_magnitude":null}}"#
        )
    }

    fn response(input: &[u8]) -> Value {
        match execute_json(input) {
            Response::Success(success) => serde_json::to_value(success).unwrap(),
            Response::Failure(failure) => serde_json::to_value(failure).unwrap(),
        }
    }

    #[test]
    fn exact_rounding_preserves_values_beyond_javascript_number_precision() {
        let output = response(request("9007199254740993", "1", "HalfUp", "Magnitude").as_bytes());
        assert_eq!(output["abi_version"], ABI_VERSION);
        assert_eq!(output["ok"], true);
        assert_eq!(output["result"]["value"], "9007199254740993");
    }

    #[test]
    fn ties_follow_core_exact_rounding_for_positive_negative_and_directional_values() {
        let cases = [
            ("5", "2", "HalfDown", "Magnitude", "2"),
            ("5", "2", "HalfUp", "Magnitude", "3"),
            ("-5", "2", "HalfDown", "Magnitude", "-2"),
            ("-5", "2", "HalfUp", "Magnitude", "-3"),
            ("-5", "2", "HalfDown", "Directional", "-3"),
            ("-5", "2", "HalfUp", "Directional", "-2"),
        ];
        for (numerator, denominator, mode, convention, expected) in cases {
            let output = response(request(numerator, denominator, mode, convention).as_bytes());
            assert_eq!(output["ok"], true);
            assert_eq!(output["result"]["value"], expected);
        }
    }

    #[test]
    fn malformed_schema_and_noncanonical_or_zero_denominators_are_structured_errors() {
        for input in [
            br#"{"abi_version":1,"op":"round_exact"}"#.as_slice(),
            request("-0", "1", "HalfUp", "Magnitude").as_bytes(),
            request("1", "0", "HalfUp", "Magnitude").as_bytes(),
            request("01", "1", "HalfUp", "Magnitude").as_bytes(),
            br#"{"abi_version":1,"op":"round_exact","numerator":"1","denominator":"1","mode":"HalfUp","convention":"Magnitude","minimum_magnitude":null,"other":true}"#.as_slice(),
        ] {
            assert_eq!(response(input)["ok"], false);
        }
    }

    #[test]
    fn required_nullable_field_and_unsupported_versions_are_rejected() {
        let missing_nullable = br#"{"abi_version":1,"op":"round_exact","numerator":"1","denominator":"1","mode":"HalfUp","convention":"Magnitude"}"#;
        assert_eq!(
            response(missing_nullable)["error"]["code"],
            "invalid_request"
        );

        let other_version = request("1", "1", "HalfUp", "Magnitude")
            .replace("\"abi_version\":1", "\"abi_version\":2");
        assert_eq!(
            response(other_version.as_bytes())["error"]["code"],
            "unsupported_version"
        );
    }

    #[test]
    fn version_and_oversize_length_handling_are_stable() {
        assert_eq!(ABI_VERSION, 1);
        let mut buffers = Buffers::new();
        buffers.execute((BUFFER_CAPACITY as u32) + 1);
        assert!(buffers.output_len > 0);
        let output: Value = serde_json::from_slice(&buffers.output[..buffers.output_len]).unwrap();
        assert_eq!(output["error"]["code"], "request_too_large");
        assert_eq!(STATUS_READY, 0);
    }
}
