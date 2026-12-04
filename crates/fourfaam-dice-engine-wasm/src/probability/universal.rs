//! Strict ABI v1 transport extensions for exact universal numeric dice laws.
//!
//! Faces are retained in input order and passed to the canonical native
//! probability solvers. Intake is incrementally capped before a 1,025th item is
//! deserialized, and PMF rows are serialized directly into the fixed response
//! writer without staging per-row strings.

use core::convert::Infallible;
use core::fmt::Display;
use core::marker::PhantomData;

use fourfaam_dice_engine::dice::{NumericFaces, WeightedFace, WeightedFaces};
use fourfaam_dice_engine::probability::{
    FinitePmf, ProbabilityControl, numeric_faces, weighted_face_positions, weighted_numeric_dice,
};
use fourfaam_dice_engine::{Error as DiceError, Limits};
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeSeq, SerializeStruct};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;

use super::{
    ABI_VERSION, OptionalRawValue, PROBABILITY_VERSION, ProbabilityUsageResult, Response,
    decode_limits, probability_error,
};

const MAX_INTAKE_FACES: usize = 1_024;
const EXCESS_ITEM_MARKER: &str = "universal probability face intake limit exceeded";
const INTAKE_ALLOCATION_MARKER: &str = "universal probability face intake allocation failed";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NumericFacesRequest<'a> {
    abi_version: u32,
    op: String,
    probability_version: u32,
    count: String,
    #[serde(borrow)]
    faces: &'a RawValue,
    #[serde(default)]
    limits: OptionalRawValue,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WeightedNumericDiceRequest<'a> {
    abi_version: u32,
    op: String,
    probability_version: u32,
    count: String,
    #[serde(borrow)]
    faces: &'a RawValue,
    #[serde(default)]
    limits: OptionalRawValue,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WeightedFacePositionsRequest<'a> {
    abi_version: u32,
    op: String,
    probability_version: u32,
    #[serde(borrow)]
    faces: &'a RawValue,
    #[serde(default)]
    limits: OptionalRawValue,
}

#[derive(Debug)]
struct WeightedFaceRequest {
    value: String,
    weight: String,
}

impl<'de> Deserialize<'de> for WeightedFaceRequest {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct WeightedFaceVisitor;

        impl<'de> Visitor<'de> for WeightedFaceVisitor {
            type Value = WeightedFaceRequest;

            fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                formatter.write_str("an object with exactly string fields `value` and `weight`")
            }

            fn visit_map<M>(self, mut map: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let mut value = None;
                let mut weight = None;
                while let Some(field) = map.next_key::<String>()? {
                    match field.as_str() {
                        "value" => {
                            if value.is_some() {
                                return Err(serde::de::Error::duplicate_field("value"));
                            }
                            value = Some(map.next_value::<String>()?);
                        }
                        "weight" => {
                            if weight.is_some() {
                                return Err(serde::de::Error::duplicate_field("weight"));
                            }
                            weight = Some(map.next_value::<String>()?);
                        }
                        _ => {
                            return Err(serde::de::Error::unknown_field(
                                &field,
                                &["value", "weight"],
                            ));
                        }
                    }
                }
                Ok(WeightedFaceRequest {
                    value: value.ok_or_else(|| serde::de::Error::missing_field("value"))?,
                    weight: weight.ok_or_else(|| serde::de::Error::missing_field("weight"))?,
                })
            }
        }

        // `deserialize_map` rejects positional JSON arrays, unlike the default
        // derived representation for a Serde struct.
        deserializer.deserialize_map(WeightedFaceVisitor)
    }
}

struct CappedSequence<T>(Vec<T>);

impl<'de, T> Deserialize<'de> for CappedSequence<T>
where
    T: Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct CappedSequenceVisitor<T>(PhantomData<T>);

        impl<'de, T> Visitor<'de> for CappedSequenceVisitor<T>
        where
            T: Deserialize<'de>,
        {
            type Value = CappedSequence<T>;

            fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                formatter.write_str("an array of at most 1,024 ordered face entries")
            }

            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut values = Vec::new();
                loop {
                    if values.len() == MAX_INTAKE_FACES {
                        // Do not trust size_hint and do not deserialize item 1,025.
                        // SeqAccess checks for `]` before invoking this seed; for
                        // an extra item the seed fails without consuming its value.
                        let _: Option<Infallible> = sequence.next_element_seed(RejectExcessItem)?;
                        break;
                    }
                    let Some(value) = sequence.next_element::<T>()? else {
                        break;
                    };
                    if values.len() == values.capacity() {
                        values
                            .try_reserve(1)
                            .map_err(|_| serde::de::Error::custom(INTAKE_ALLOCATION_MARKER))?;
                    }
                    values.push(value);
                }
                Ok(CappedSequence(values))
            }
        }

        deserializer.deserialize_seq(CappedSequenceVisitor(PhantomData))
    }
}

struct RejectExcessItem;

impl<'de> DeserializeSeed<'de> for RejectExcessItem {
    type Value = Infallible;

    fn deserialize<D>(self, _deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Err(serde::de::Error::custom(EXCESS_ITEM_MARKER))
    }
}

#[derive(Debug)]
enum IntakeError {
    Invalid,
    TooMany,
    AllocationFailed,
}

fn decode_capped_sequence<T>(raw: &RawValue) -> Result<Vec<T>, IntakeError>
where
    T: for<'de> Deserialize<'de>,
{
    serde_json::from_str::<CappedSequence<T>>(raw.get())
        .map(|sequence| sequence.0)
        .map_err(|error| {
            let message = error.to_string();
            if message.contains(EXCESS_ITEM_MARKER) {
                IntakeError::TooMany
            } else if message.contains(INTAKE_ALLOCATION_MARKER) {
                IntakeError::AllocationFailed
            } else {
                IntakeError::Invalid
            }
        })
}

pub(crate) enum ProbabilitySuccessResponse {
    Signed(SignedSuccessResponse),
    Positions(PositionsSuccessResponse),
}

impl Serialize for ProbabilitySuccessResponse {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Signed(response) => response.serialize(serializer),
            Self::Positions(response) => response.serialize(serializer),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct SignedSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: ProbabilityResult<i128>,
}

#[derive(Serialize)]
pub(crate) struct PositionsSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: ProbabilityResult<usize>,
}

struct ProbabilityResult<T> {
    pmf: FinitePmf<T>,
    usage: ProbabilityUsageResult,
}

impl<T> Serialize for ProbabilityResult<T>
where
    T: Display + Ord,
{
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut result = serializer.serialize_struct("ProbabilityResult", 4)?;
        result.serialize_field("probability_version", &PROBABILITY_VERSION)?;
        result.serialize_field("rows", &Rows(&self.pmf))?;
        result.serialize_field("failure_mass", &super::Fraction(self.pmf.failure_mass()))?;
        result.serialize_field("usage", &self.usage)?;
        result.end()
    }
}

struct Rows<'a, T>(&'a FinitePmf<T>);

impl<T> Serialize for Rows<'_, T>
where
    T: Display + Ord,
{
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut rows = serializer.serialize_seq(Some(self.0.rows().len()))?;
        for (outcome, mass) in self.0.rows() {
            rows.serialize_element(&ProbabilityRow { outcome, mass })?;
        }
        rows.end()
    }
}

struct ProbabilityRow<'a, T> {
    outcome: &'a T,
    mass: &'a fourfaam_dice_engine::probability::ExactProbability,
}

impl<T> Serialize for ProbabilityRow<'_, T>
where
    T: Display,
{
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut row = serializer.serialize_struct("ProbabilityRow", 2)?;
        row.serialize_field("outcome", &DecimalOutcome(self.outcome))?;
        row.serialize_field("mass", &super::Fraction(self.mass))?;
        row.end()
    }
}

struct DecimalOutcome<'a, T>(&'a T);

impl<T> Serialize for DecimalOutcome<'_, T>
where
    T: Display,
{
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0.to_string())
    }
}

pub(super) fn execute(input: &[u8], operation: &str) -> Response {
    if !has_json_object_root(input) {
        return invalid_request("probability request must be a strict JSON object");
    }
    match operation {
        "probability_numeric_faces" => execute_numeric_faces(input),
        "probability_weighted_numeric_dice" => execute_weighted_numeric_dice(input),
        "probability_weighted_face_positions" => execute_weighted_face_positions(input),
        _ => invalid_request("operation does not match a universal probability schema"),
    }
}

fn execute_numeric_faces(input: &[u8]) -> Response {
    let request: NumericFacesRequest<'_> = match serde_json::from_slice(input) {
        Ok(request) => request,
        Err(_) => {
            return invalid_request(
                "request does not match the strict probability_numeric_faces schema",
            );
        }
    };
    if request.op != "probability_numeric_faces" {
        return invalid_request("op does not match the probability schema");
    }
    if let Err(error) = super::super::check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    if request.probability_version != PROBABILITY_VERSION {
        return Response::failure(
            "unsupported_probability_version",
            "probability request version is unsupported",
        );
    }
    let Some(count) = super::super::parse_u64_decimal(&request.count) else {
        return invalid_probability_input("count must be a canonical unsigned u64 decimal string");
    };
    let values = match decode_capped_sequence::<String>(request.faces) {
        Ok(values) => values,
        Err(error) => return intake_error(error),
    };
    let mut faces = Vec::new();
    if faces.try_reserve_exact(values.len()).is_err() {
        return resource_limit("face list could not be allocated within the intake cap");
    }
    for value in values {
        let Some(value) = parse_i64_decimal(&value) else {
            return invalid_probability_input(
                "each face must be a canonical signed i64 decimal string",
            );
        };
        faces.push(value);
    }
    let faces = match NumericFaces::new(faces, Limits::default()) {
        Ok(faces) => faces,
        Err(error) => return face_constructor_error(error),
    };
    let limits = match decode_limits(request.limits) {
        Ok(limits) => limits,
        Err(error) => return Response::failure_body(error),
    };

    match numeric_faces(count, &faces, limits, ProbabilityControl::default()) {
        Ok(pmf) => signed_success(pmf),
        Err(error) => probability_error(error),
    }
}

fn execute_weighted_numeric_dice(input: &[u8]) -> Response {
    let request: WeightedNumericDiceRequest<'_> = match serde_json::from_slice(input) {
        Ok(request) => request,
        Err(_) => {
            return invalid_request(
                "request does not match the strict probability_weighted_numeric_dice schema",
            );
        }
    };
    if request.op != "probability_weighted_numeric_dice" {
        return invalid_request("op does not match the probability schema");
    }
    if let Err(error) = super::super::check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    if request.probability_version != PROBABILITY_VERSION {
        return Response::failure(
            "unsupported_probability_version",
            "probability request version is unsupported",
        );
    }
    let Some(count) = super::super::parse_u64_decimal(&request.count) else {
        return invalid_probability_input("count must be a canonical unsigned u64 decimal string");
    };
    let entries = match decode_capped_sequence::<WeightedFaceRequest>(request.faces) {
        Ok(entries) => entries,
        Err(error) => return intake_error(error),
    };
    let mut faces = Vec::new();
    if faces.try_reserve_exact(entries.len()).is_err() {
        return resource_limit("face list could not be allocated within the intake cap");
    }
    for entry in entries {
        let Some(value) = parse_i64_decimal(&entry.value) else {
            return invalid_probability_input(
                "each weighted value must be a canonical signed i64 decimal string",
            );
        };
        let Some(weight) = super::super::parse_u64_decimal(&entry.weight) else {
            return invalid_probability_input(
                "each weight must be a canonical positive u64 decimal string",
            );
        };
        let face = match WeightedFace::new(value, weight) {
            Ok(face) => face,
            Err(_) => {
                return invalid_probability_input("each weighted face weight must be positive");
            }
        };
        faces.push(face);
    }
    let faces = match WeightedFaces::new(faces, Limits::default()) {
        Ok(faces) => faces,
        Err(error) => return face_constructor_error(error),
    };
    let limits = match decode_limits(request.limits) {
        Ok(limits) => limits,
        Err(error) => return Response::failure_body(error),
    };

    match weighted_numeric_dice(count, &faces, limits, ProbabilityControl::default()) {
        Ok(pmf) => signed_success(pmf),
        Err(error) => probability_error(error),
    }
}

fn execute_weighted_face_positions(input: &[u8]) -> Response {
    let request: WeightedFacePositionsRequest<'_> = match serde_json::from_slice(input) {
        Ok(request) => request,
        Err(_) => {
            return invalid_request(
                "request does not match the strict probability_weighted_face_positions schema",
            );
        }
    };
    if request.op != "probability_weighted_face_positions" {
        return invalid_request("op does not match the probability schema");
    }
    if let Err(error) = super::super::check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    if request.probability_version != PROBABILITY_VERSION {
        return Response::failure(
            "unsupported_probability_version",
            "probability request version is unsupported",
        );
    }
    let entries = match decode_capped_sequence::<WeightedFaceRequest>(request.faces) {
        Ok(entries) => entries,
        Err(error) => return intake_error(error),
    };
    let mut faces = Vec::new();
    if faces.try_reserve_exact(entries.len()).is_err() {
        return resource_limit("face list could not be allocated within the intake cap");
    }
    for entry in entries {
        let Some(weighted_face) = parse_weighted_face(entry) else {
            return invalid_probability_input(
                "weighted faces require canonical signed i64 values and positive u64 weights",
            );
        };
        faces.push(weighted_face);
    }
    let faces = match WeightedFaces::new(faces, Limits::default()) {
        Ok(faces) => faces,
        Err(error) => return face_constructor_error(error),
    };
    let limits = match decode_limits(request.limits) {
        Ok(limits) => limits,
        Err(error) => return Response::failure_body(error),
    };

    match weighted_face_positions(&faces, limits, ProbabilityControl::default()) {
        Ok(pmf) => positions_success(pmf),
        Err(error) => probability_error(error),
    }
}

fn parse_weighted_face(entry: WeightedFaceRequest) -> Option<WeightedFace<i64>> {
    let value = parse_i64_decimal(&entry.value)?;
    let weight = super::super::parse_u64_decimal(&entry.weight)?;
    WeightedFace::new(value, weight).ok()
}

fn signed_success(pmf: FinitePmf<i128>) -> Response {
    let usage = ProbabilityUsageResult::from(pmf.usage());
    Response::UniversalProbabilitySuccess(ProbabilitySuccessResponse::Signed(
        SignedSuccessResponse {
            abi_version: ABI_VERSION,
            ok: true,
            result: ProbabilityResult { pmf, usage },
        },
    ))
}

fn positions_success(pmf: FinitePmf<usize>) -> Response {
    let usage = ProbabilityUsageResult::from(pmf.usage());
    Response::UniversalProbabilitySuccess(ProbabilitySuccessResponse::Positions(
        PositionsSuccessResponse {
            abi_version: ABI_VERSION,
            ok: true,
            result: ProbabilityResult { pmf, usage },
        },
    ))
}

fn parse_i64_decimal(value: &str) -> Option<i64> {
    if !canonical_signed_decimal(value) {
        return None;
    }
    value.parse().ok()
}

fn canonical_signed_decimal(value: &str) -> bool {
    if let Some(magnitude) = value.strip_prefix('-') {
        magnitude != "0" && super::super::canonical_unsigned_decimal(magnitude)
    } else {
        super::super::canonical_unsigned_decimal(value)
    }
}

fn has_json_object_root(input: &[u8]) -> bool {
    input
        .iter()
        .copied()
        .find(|byte| !matches!(byte, b' ' | b'\n' | b'\r' | b'\t'))
        == Some(b'{')
}

fn intake_error(error: IntakeError) -> Response {
    match error {
        IntakeError::Invalid => invalid_request(
            "faces must be a nonempty array of valid numeric values or weighted objects",
        ),
        IntakeError::TooMany => resource_limit("face intake exceeds the 1,024-slot transport cap"),
        IntakeError::AllocationFailed => {
            resource_limit("face intake could not be allocated within the transport cap")
        }
    }
}

fn face_constructor_error(error: DiceError) -> Response {
    match error {
        DiceError::AllocationFailed { .. } | DiceError::LimitExceeded { .. } => {
            resource_limit("face definition exceeds a bounded transport resource")
        }
        DiceError::InvalidInput { .. } | DiceError::ArithmeticOverflow { .. } => {
            invalid_probability_input("face definition is empty or has an invalid total weight")
        }
        DiceError::UnsupportedVersion { .. } => Response::failure(
            "probability_execution_error",
            "face definition requires an unsupported engine version",
        ),
    }
}

fn invalid_probability_input(message: &'static str) -> Response {
    Response::failure("invalid_probability_input", message)
}

fn invalid_request(message: &'static str) -> Response {
    Response::failure("invalid_request", message)
}

fn resource_limit(message: &'static str) -> Response {
    Response::failure("resource_limit_exceeded", message)
}

#[cfg(test)]
mod tests {
    use std::format;

    use serde_json::{Value, json};

    use crate::{BUFFER_CAPACITY, Buffers, execute_json};

    fn request(input: Value) -> Value {
        let bytes = serde_json::to_vec(&input).unwrap();
        response(&bytes)
    }

    fn response(input: &[u8]) -> Value {
        serde_json::to_value(execute_json(input)).unwrap()
    }

    fn raw_request(input: &[u8]) -> Value {
        response(input)
    }

    fn numeric_request(count: &str, faces: Value) -> Value {
        json!({
            "abi_version": 1,
            "op": "probability_numeric_faces",
            "probability_version": 1,
            "count": count,
            "faces": faces,
        })
    }

    fn weighted_request(op: &str, count: Option<&str>, faces: Value) -> Value {
        let mut request = json!({
            "abi_version": 1,
            "op": op,
            "probability_version": 1,
            "faces": faces,
        });
        if let Some(count) = count {
            request["count"] = json!(count);
        }
        request
    }

    fn signed_face(value: &str, weight: &str) -> Value {
        json!({"value":value,"weight":weight})
    }

    #[test]
    fn numeric_faces_preserve_signed_duplicate_physical_slot_law() {
        let output = request(numeric_request("2", json!(["-1", "-1", "2"])));
        assert_eq!(output["ok"], true, "{output}");
        assert_eq!(
            output["result"]["rows"],
            json!([
                {"outcome":"-2","mass":{"numerator":"4","denominator":"9"}},
                {"outcome":"1","mass":{"numerator":"4","denominator":"9"}},
                {"outcome":"4","mass":{"numerator":"1","denominator":"9"}}
            ])
        );
        assert_eq!(
            output["result"]["failure_mass"],
            json!({"numerator":"0","denominator":"1"})
        );
    }

    #[test]
    fn weighted_numeric_law_preserves_duplicate_slot_weights_and_wide_sums() {
        let faces = json!([
            signed_face("2", "1"),
            signed_face("2", "2"),
            signed_face("-1", "1"),
        ]);
        let output = request(weighted_request(
            "probability_weighted_numeric_dice",
            Some("2"),
            faces,
        ));
        assert_eq!(output["ok"], true);
        assert_eq!(
            output["result"]["rows"],
            json!([
                {"outcome":"-2","mass":{"numerator":"1","denominator":"16"}},
                {"outcome":"1","mass":{"numerator":"3","denominator":"8"}},
                {"outcome":"4","mass":{"numerator":"9","denominator":"16"}}
            ])
        );

        let wide = request(weighted_request(
            "probability_weighted_numeric_dice",
            Some("2"),
            json!([signed_face(&i64::MAX.to_string(), "18446744073709551615")]),
        ));
        assert_eq!(wide["ok"], true);
        assert_eq!(wide["result"]["rows"][0]["outcome"], "18446744073709551614");
        assert_eq!(
            wide["result"]["rows"][0]["mass"],
            json!({"numerator":"1","denominator":"1"})
        );
    }

    #[test]
    fn weighted_positions_keep_equal_values_as_distinct_decimal_indexes() {
        let output = request(weighted_request(
            "probability_weighted_face_positions",
            None,
            json!([
                signed_face("7", "2"),
                signed_face("7", "3"),
                signed_face("-5", "5"),
            ]),
        ));
        assert_eq!(output["ok"], true);
        assert_eq!(
            output["result"]["rows"],
            json!([
                {"outcome":"0","mass":{"numerator":"1","denominator":"5"}},
                {"outcome":"1","mass":{"numerator":"3","denominator":"10"}},
                {"outcome":"2","mass":{"numerator":"1","denominator":"2"}}
            ])
        );
    }

    #[test]
    fn weighted_maximum_single_weight_is_valid_but_checked_total_overflow_fails() {
        let max_weight = request(weighted_request(
            "probability_weighted_face_positions",
            None,
            json!([signed_face("0", "18446744073709551615")]),
        ));
        assert_eq!(max_weight["ok"], true);
        assert_eq!(
            max_weight["result"]["rows"][0]["mass"],
            json!({"numerator":"1","denominator":"1"})
        );

        let overflowing = request(weighted_request(
            "probability_weighted_face_positions",
            None,
            json!([
                signed_face("0", "18446744073709551615"),
                signed_face("1", "1"),
            ]),
        ));
        assert_eq!(overflowing["error"]["code"], "invalid_probability_input");
    }

    #[test]
    fn intake_and_solver_limits_have_distinct_structured_failures() {
        let empty = request(numeric_request("1", json!([])));
        assert_eq!(empty["error"]["code"], "invalid_probability_input");

        let cap = request(numeric_request("1", json!(vec!["0"; 1_024])));
        assert_eq!(cap["ok"], true);
        let over_cap = request(numeric_request("1", json!(vec!["0"; 1_025])));
        assert_eq!(over_cap["error"]["code"], "resource_limit_exceeded");

        let weighted_cap = request(weighted_request(
            "probability_weighted_face_positions",
            None,
            json!(vec![signed_face("0", "1"); 1_024]),
        ));
        assert_eq!(weighted_cap["ok"], true);
        let weighted_over_cap = request(weighted_request(
            "probability_weighted_face_positions",
            None,
            json!(vec![signed_face("0", "1"); 1_025]),
        ));
        assert_eq!(
            weighted_over_cap["error"]["code"],
            "resource_limit_exceeded"
        );

        for field in [
            "max_distribution_entries",
            "max_intermediate_states",
            "max_elementary_operations",
            "max_numerator_denominator_bits",
            "max_estimated_memory_bytes",
        ] {
            let mut limited = numeric_request("1", json!(["0", "1"]));
            limited["limits"] = json!({field:"0"});
            let exhausted = request(limited);
            assert_eq!(
                exhausted["error"]["code"], "resource_limit_exceeded",
                "{field}"
            );
            assert!(exhausted.get("result").is_none());
        }
    }

    #[test]
    fn request_version_and_canonical_numeric_syntax_are_enforced() {
        assert_eq!(
            request(
                json!({"abi_version":2,"op":"probability_numeric_faces","probability_version":1,"count":"1","faces":["1"]})
            )["error"]["code"],
            "unsupported_version"
        );
        assert_eq!(
            request(
                json!({"abi_version":1,"op":"probability_numeric_faces","probability_version":2,"count":"1","faces":["1"]})
            )["error"]["code"],
            "unsupported_probability_version"
        );

        let invalid = [
            numeric_request("0", json!(["1"])),
            numeric_request("01", json!(["1"])),
            numeric_request("18446744073709551616", json!(["1"])),
            numeric_request("1", json!(["+1"])),
            numeric_request("1", json!(["-0"])),
            numeric_request("1", json!(["01"])),
            numeric_request("1", json!(["9223372036854775808"])),
            numeric_request("1", json!(["-9223372036854775809"])),
        ];
        for input in invalid {
            assert_eq!(request(input)["error"]["code"], "invalid_probability_input");
        }
        for input in [
            json!({"abi_version":1,"op":"probability_weighted_numeric_dice","probability_version":1,"count":"0","faces":[signed_face("1","1")]}),
            json!({"abi_version":1,"op":"probability_weighted_numeric_dice","probability_version":1,"count":"01","faces":[signed_face("1","1")]}),
            json!({"abi_version":1,"op":"probability_weighted_numeric_dice","probability_version":1,"count":"18446744073709551616","faces":[signed_face("1","1")]}),
        ] {
            assert_eq!(request(input)["error"]["code"], "invalid_probability_input");
        }
        assert_eq!(
            request(
                json!({"abi_version":1,"op":"probability_numeric_faces","count":"1","faces":["1"]})
            )["error"]["code"],
            "invalid_request",
        );
    }

    #[test]
    fn strict_object_schemas_reject_duplicates_unknowns_and_positional_entries() {
        let invalid_json = [
            r#"{"abi_version":1,"op":"probability_numeric_faces","probability_version":1,"count":"1","faces":["1"],"count":"2"}"#,
            r#"{"abi_version":1,"op":"probability_numeric_faces","probability_version":1,"count":"1","faces":["1"],"extra":true}"#,
            r#"{"abi_version":1,"op":"probability_numeric_faces","probability_version":1,"count":"1","faces":[1]}"#,
            r#"{"abi_version":1,"op":"probability_weighted_numeric_dice","probability_version":1,"count":"1","faces":[["1","2"]]}"#,
            r#"{"abi_version":1,"op":"probability_weighted_numeric_dice","probability_version":1,"count":"1","faces":[{"value":"1","value":"2","weight":"1"}]}"#,
            r#"{"abi_version":1,"op":"probability_weighted_numeric_dice","probability_version":1,"count":"1","faces":[{"value":"1","weight":"1","extra":true}]}"#,
            r#"{"abi_version":1,"op":"probability_weighted_face_positions","probability_version":1,"count":"1","faces":[{"value":"1","weight":"1"}]}"#,
            r#"{"abi_version":1,"op":"probability_weighted_numeric_dice","probability_version":1,"count":"1","faces":[{"value":"1"}]}"#,
            r#"{"abi_version":1,"op":"probability_weighted_face_positions","probability_version":1,"faces":{"value":"1","weight":"1"}}"#,
            r#"{"abi_version":1,"op":"probability_weighted_face_positions","probability_version":1,"faces":[{"value":"1","weight":"1"}],"limits":["0"]}"#,
        ];
        for input in invalid_json {
            assert_eq!(
                raw_request(input.as_bytes())["error"]["code"],
                "invalid_request",
                "{input}"
            );
        }

        for (value, weight, expected) in [
            ("0", "0", "invalid_probability_input"),
            ("0", "01", "invalid_probability_input"),
            ("0", "18446744073709551616", "invalid_probability_input"),
            ("9223372036854775808", "1", "invalid_probability_input"),
        ] {
            let output = request(weighted_request(
                "probability_weighted_face_positions",
                None,
                json!([signed_face(value, weight)]),
            ));
            assert_eq!(output["error"]["code"], expected);
        }
    }

    #[test]
    fn weighted_request_rejects_non_object_roots_and_null_or_loosened_limits() {
        for input in [
            br#"[1,"probability_weighted_face_positions",1,[{"value":"1","weight":"1"}]]"#.as_slice(),
            br#"null"#,
            br#"{"abi_version":1,"op":"probability_weighted_face_positions","probability_version":1,"faces":[{"value":"1","weight":"1"}],"limits":null}"#,
            br#"{"abi_version":1,"op":"probability_weighted_face_positions","probability_version":1,"faces":[{"value":"1","weight":"1"}],"limits":{"max_elapsed":"1"}}"#,
            br#"{"abi_version":1,"op":"probability_weighted_face_positions","probability_version":1,"faces":[{"value":"1","weight":"1"}],"limits":{"max_distribution_entries":null}}"#,
        ] {
            assert_eq!(raw_request(input)["error"]["code"], "invalid_request");
        }

        let zero = request(json!({
            "abi_version":1,
            "op":"probability_weighted_face_positions",
            "probability_version":1,
            "faces":[signed_face("1","1")],
            "limits":{"max_distribution_entries":"0"}
        }));
        assert_eq!(zero["error"]["code"], "resource_limit_exceeded");
    }

    #[test]
    fn streaming_signed_response_overflow_is_resource_error_without_partial_rows() {
        let values = (0..1_024)
            .map(|value| json!(value.to_string()))
            .collect::<Vec<_>>();
        let bytes = serde_json::to_vec(&numeric_request("1", json!(values))).unwrap();
        let full = serde_json::to_vec(&execute_json(&bytes)).unwrap();
        assert!(full.len() > BUFFER_CAPACITY);

        let mut buffers = Buffers::new();
        buffers.input[..bytes.len()].copy_from_slice(&bytes);
        buffers.execute(bytes.len() as u32);
        let output: Value = serde_json::from_slice(&buffers.output[..buffers.output_len]).unwrap();
        assert_eq!(output["error"]["code"], "resource_limit_exceeded");
        assert!(output.get("result").is_none());
    }

    #[test]
    fn probability_outcome_indexes_are_zero_based_decimal_and_repeatable() {
        let faces = json!([signed_face("4", "1"), signed_face("4", "1")]);
        let input = weighted_request("probability_weighted_face_positions", None, faces);
        let first = request(input.clone());
        let second = request(input);
        assert_eq!(first, second);
        assert_eq!(first["result"]["rows"][0]["outcome"], "0");
        assert_eq!(first["result"]["rows"][1]["outcome"], "1");
    }

    #[test]
    fn intake_cap_precedes_decoding_of_the_first_excess_entry() {
        let prefix = format!(
            r#"{{"abi_version":1,"op":"probability_numeric_faces","probability_version":1,"count":"1","faces":[{}"#,
            (0..super::MAX_INTAKE_FACES)
                .map(|_| "\"0\"")
                .collect::<Vec<_>>()
                .join(",")
        );
        let bytes = format!("{prefix},{{this is deliberately not a face value}}]}}");
        assert_eq!(
            raw_request(bytes.as_bytes())["error"]["code"],
            "invalid_request"
        );

        // A syntactically valid excess element reaches the incremental cap
        // marker before being interpreted as an i64 string.
        let mut bytes = prefix;
        bytes.push_str(",{}]}");
        assert_eq!(
            raw_request(bytes.as_bytes())["error"]["code"],
            "resource_limit_exceeded"
        );
    }

    #[test]
    fn all_success_responses_keep_h1_shape_and_usage_fields() {
        for output in [
            request(numeric_request("1", json!(["-8"]))),
            request(weighted_request(
                "probability_weighted_numeric_dice",
                Some("1"),
                json!([signed_face("-8", "3")]),
            )),
            request(weighted_request(
                "probability_weighted_face_positions",
                None,
                json!([signed_face("-8", "3")]),
            )),
        ] {
            assert_eq!(output["result"]["probability_version"], 1);
            assert!(output["result"]["failure_mass"].is_object());
            let usage = output["result"]["usage"].as_object().unwrap();
            assert_eq!(usage.len(), 4);
            assert!(output["result"]["snapshot"].is_null());
        }
    }
}
