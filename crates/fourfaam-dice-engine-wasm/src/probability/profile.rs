//! Strict ABI v1 transport for exact generic FDN profile projections.
//!
//! The transport bounds input and projection intake before decoding excess
//! values, reuses the native profile decoder and input checks, and streams the
//! canonical finite profile PMF directly to the fixed response writer.

use core::convert::Infallible;
use core::marker::PhantomData;

use fourfaam_dice_engine::fdn::profile::{
    IntegerRange, OutputId, PreflightLimits, Profile, ProfileError,
};
use fourfaam_dice_engine::probability::{
    FinitePmf, ProbabilityControl, ProbabilityError, ProfileOutcome, ProfileScalar, finite_profile,
};
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeSeq, SerializeStruct};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;

use crate::profile::{self as profile_transport, OwnedInputValue, TransportError};
use crate::{ABI_VERSION, OptionalRawValue, Response, check_abi_version, decode_request};

use super::{
    PROBABILITY_VERSION, ProbabilityUsageResult, decode_limits, has_json_object_root,
    probability_error,
};

const MAX_INPUTS: usize = 64;
const MAX_INPUT_LIST_VALUES: usize = 256;
const MAX_OUTPUT_IDS: usize = 8;
const TOO_MANY_MARKER: &str = "finite profile intake limit exceeded";
const ALLOCATION_MARKER: &str = "finite profile intake allocation failed";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FiniteProfileRequest<'a> {
    abi_version: u32,
    op: String,
    probability_version: u32,
    profile_json: String,
    #[serde(borrow)]
    inputs: &'a RawValue,
    #[serde(borrow)]
    output_ids: &'a RawValue,
    #[serde(default)]
    limits: OptionalRawValue,
}

/// The streamed finite profile PMF success envelope.
#[derive(Serialize)]
pub struct FiniteProfileSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: FiniteProfileResult,
}

struct FiniteProfileResult {
    pmf: FinitePmf<ProfileOutcome>,
    usage: ProbabilityUsageResult,
}

impl Serialize for FiniteProfileResult {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut result = serializer.serialize_struct("FiniteProfileResult", 4)?;
        result.serialize_field("probability_version", &PROBABILITY_VERSION)?;
        result.serialize_field("rows", &Rows(&self.pmf))?;
        result.serialize_field("failure_mass", &super::Fraction(self.pmf.failure_mass()))?;
        result.serialize_field("usage", &self.usage)?;
        result.end()
    }
}

struct Rows<'a>(&'a FinitePmf<ProfileOutcome>);

impl Serialize for Rows<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut rows = serializer.serialize_seq(Some(self.0.rows().len()))?;
        for (outcome, mass) in self.0.rows() {
            rows.serialize_element(&ProfileProbabilityRow { outcome, mass })?;
        }
        rows.end()
    }
}

struct ProfileProbabilityRow<'a> {
    outcome: &'a ProfileOutcome,
    mass: &'a super::ExactProbability,
}

impl Serialize for ProfileProbabilityRow<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut row = serializer.serialize_struct("ProfileProbabilityRow", 2)?;
        row.serialize_field("outcome", &ProfileOutcomeWire(self.outcome))?;
        row.serialize_field("mass", &super::Fraction(self.mass))?;
        row.end()
    }
}

struct ProfileOutcomeWire<'a>(&'a ProfileOutcome);

impl Serialize for ProfileOutcomeWire<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let values = self.0.values();
        let mut sequence = serializer.serialize_seq(Some(values.len()))?;
        for value in values {
            sequence.serialize_element(&ProfileScalarWire(*value))?;
        }
        sequence.end()
    }
}

struct ProfileScalarWire(ProfileScalar);

impl Serialize for ProfileScalarWire {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self.0 {
            ProfileScalar::Integer(value) => {
                let mut scalar = serializer.serialize_struct("ProfileInteger", 1)?;
                scalar.serialize_field("integer", &value.to_string())?;
                scalar.end()
            }
            ProfileScalar::Boolean(value) => {
                let mut scalar = serializer.serialize_struct("ProfileBoolean", 1)?;
                scalar.serialize_field("boolean", &value)?;
                scalar.end()
            }
            ProfileScalar::OptionalInteger(value) => {
                let value = value.map(|value| value.to_string());
                let mut scalar = serializer.serialize_struct("ProfileOptionalInteger", 1)?;
                scalar.serialize_field("optional_integer", &value)?;
                scalar.end()
            }
        }
    }
}

pub(super) fn execute(input: &[u8]) -> Response {
    if !has_json_object_root(input) {
        return Response::failure(
            "invalid_request",
            "probability request must be a strict JSON object",
        );
    }
    let request: FiniteProfileRequest<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "probability_finite_profile" {
        return Response::failure(
            "invalid_request",
            "op does not match the probability schema",
        );
    }
    if let Err(error) = check_abi_version(request.abi_version) {
        return Response::failure_body(error);
    }
    if request.probability_version != PROBABILITY_VERSION {
        return Response::failure(
            "unsupported_probability_version",
            "probability request version is unsupported",
        );
    }

    let profile = match profile_transport::decode_profile(&request.profile_json) {
        Ok(profile) => profile,
        Err(error) if error.code == "resource_limit_exceeded" => {
            return Response::failure(error.code, error.message);
        }
        Err(_) => {
            return Response::failure(
                "invalid_probability_input",
                "profile_json is not a valid native FDN profile definition",
            );
        }
    };
    let owned_inputs = match decode_inputs(request.inputs, &profile) {
        Ok(inputs) => inputs,
        Err(error) => return Response::failure(error.code, error.message),
    };
    let requested_ids = match decode_output_ids(request.output_ids) {
        Ok(ids) => ids,
        Err(error) => return Response::failure(error.code, error.message),
    };
    let output_ids = match native_output_ids(&profile, &requested_ids) {
        Ok(ids) => ids,
        Err(error) => return Response::failure(error.code, error.message),
    };
    let inputs = owned_inputs
        .iter()
        .map(OwnedInputValue::as_input_value)
        .collect::<Vec<_>>();
    let limits = match decode_limits(request.limits) {
        Ok(limits) => limits,
        Err(error) => return Response::failure_body(error),
    };

    match finite_profile(
        &profile,
        &inputs,
        &output_ids,
        PreflightLimits::default(),
        limits,
        ProbabilityControl::default(),
    ) {
        Ok(pmf) => {
            let usage = ProbabilityUsageResult::from(pmf.usage());
            Response::FiniteProfileProbabilitySuccess(FiniteProfileSuccessResponse {
                abi_version: ABI_VERSION,
                ok: true,
                result: FiniteProfileResult { pmf, usage },
            })
        }
        Err(error) => profile_probability_error(error),
    }
}

fn decode_inputs(
    raw: &RawValue,
    profile: &Profile,
) -> Result<Vec<OwnedInputValue>, TransportError> {
    let wire = decode_capped_sequence::<Box<RawValue>>(raw, MAX_INPUTS).map_err(intake_error)?;
    let mut list_values = 0_usize;
    let mut owned = Vec::new();
    owned.try_reserve_exact(wire.len()).map_err(|_| {
        TransportError::new("resource_limit_exceeded", "profile input allocation failed")
    })?;
    for (index, value) in wire.iter().enumerate() {
        let parsed = decode_input(value, &mut list_values)?;
        if let Some(declaration) = profile.inputs().get(index)
            && !profile_transport::matches_input_type(declaration.input_type(), &parsed)
        {
            return Err(TransportError::new(
                "invalid_probability_input",
                "an input value tag does not match its declared profile input type",
            ));
        }
        owned.push(parsed);
    }
    Ok(owned)
}

fn decode_input(
    raw: &RawValue,
    aggregate_list_values: &mut usize,
) -> Result<OwnedInputValue, TransportError> {
    let tagged: TaggedInput<'_> = serde_json::from_str(raw.get()).map_err(|_| {
        TransportError::new(
            "invalid_request",
            "each profile input must be a strict one-key tagged object",
        )
    })?;
    match tagged.tag.as_str() {
        "integer" => {
            let value = decode_string(tagged.value)?;
            Ok(OwnedInputValue::Integer(profile_transport::parse_i128(
                &value,
                "invalid_probability_input",
            )?))
        }
        "integer_list" => {
            let remaining = MAX_INPUT_LIST_VALUES.saturating_sub(*aggregate_list_values);
            let values =
                decode_capped_sequence::<String>(tagged.value, remaining).map_err(intake_error)?;
            *aggregate_list_values =
                aggregate_list_values
                    .checked_add(values.len())
                    .ok_or_else(|| {
                        TransportError::new(
                            "resource_limit_exceeded",
                            "aggregate profile input-list value count overflow",
                        )
                    })?;
            let mut parsed = Vec::new();
            parsed.try_reserve_exact(values.len()).map_err(|_| {
                TransportError::new(
                    "resource_limit_exceeded",
                    "profile input-list allocation failed",
                )
            })?;
            for value in values {
                parsed.push(profile_transport::parse_i128(
                    &value,
                    "invalid_probability_input",
                )?);
            }
            Ok(OwnedInputValue::IntegerList(parsed))
        }
        "boolean" => serde_json::from_str::<bool>(tagged.value.get())
            .map(OwnedInputValue::Boolean)
            .map_err(|_| invalid_tag_value()),
        "optional_integer" => {
            let value = serde_json::from_str::<Option<String>>(tagged.value.get())
                .map_err(|_| invalid_tag_value())?;
            let parsed = value
                .as_deref()
                .map(|value| profile_transport::parse_i128(value, "invalid_probability_input"))
                .transpose()?;
            Ok(OwnedInputValue::OptionalInteger(parsed))
        }
        "optional_integer_range" => {
            let range = serde_json::from_str::<Option<ObjectIntegerRange>>(tagged.value.get())
                .map_err(|_| invalid_tag_value())?;
            let range = range
                .map(|range| {
                    let lower =
                        profile_transport::parse_i128(&range.lower, "invalid_probability_input")?;
                    let upper =
                        profile_transport::parse_i128(&range.upper, "invalid_probability_input")?;
                    IntegerRange::new(lower, upper).ok_or_else(|| {
                        TransportError::new(
                            "invalid_probability_input",
                            "optional_integer_range lower must not exceed upper",
                        )
                    })
                })
                .transpose()?;
            Ok(OwnedInputValue::OptionalIntegerRange(range))
        }
        _ => Err(TransportError::new(
            "invalid_request",
            "profile input tag is not supported by the native profile schema",
        )),
    }
}

fn decode_string(raw: &RawValue) -> Result<String, TransportError> {
    serde_json::from_str(raw.get()).map_err(|_| invalid_tag_value())
}

fn invalid_tag_value() -> TransportError {
    TransportError::new(
        "invalid_request",
        "profile input tag value has the wrong JSON type",
    )
}

struct TaggedInput<'a> {
    tag: String,
    value: &'a RawValue,
}

impl<'de: 'a, 'a> Deserialize<'de> for TaggedInput<'a> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct TaggedInputVisitor;

        impl<'de> Visitor<'de> for TaggedInputVisitor {
            type Value = TaggedInput<'de>;

            fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                formatter.write_str("an object with exactly one profile input tag")
            }

            fn visit_map<M>(self, mut map: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let tag = map
                    .next_key::<String>()?
                    .ok_or_else(|| serde::de::Error::custom("missing profile input tag"))?;
                let value = map.next_value::<&'de RawValue>()?;
                if map.next_key::<String>()?.is_some() {
                    return Err(serde::de::Error::custom(
                        "profile input requires exactly one tag",
                    ));
                }
                Ok(TaggedInput { tag, value })
            }
        }

        deserializer.deserialize_map(TaggedInputVisitor)
    }
}

struct ObjectIntegerRange {
    lower: String,
    upper: String,
}

impl<'de> Deserialize<'de> for ObjectIntegerRange {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct RangeVisitor;

        impl<'de> Visitor<'de> for RangeVisitor {
            type Value = ObjectIntegerRange;

            fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                formatter.write_str("an object with lower and upper decimal-string fields")
            }

            fn visit_map<M>(self, mut map: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let mut lower = None;
                let mut upper = None;
                while let Some(field) = map.next_key::<String>()? {
                    match field.as_str() {
                        "lower" => {
                            if lower.is_some() {
                                return Err(serde::de::Error::duplicate_field("lower"));
                            }
                            lower = Some(map.next_value::<String>()?);
                        }
                        "upper" => {
                            if upper.is_some() {
                                return Err(serde::de::Error::duplicate_field("upper"));
                            }
                            upper = Some(map.next_value::<String>()?);
                        }
                        _ => {
                            return Err(serde::de::Error::unknown_field(
                                &field,
                                &["lower", "upper"],
                            ));
                        }
                    }
                }
                Ok(ObjectIntegerRange {
                    lower: lower.ok_or_else(|| serde::de::Error::missing_field("lower"))?,
                    upper: upper.ok_or_else(|| serde::de::Error::missing_field("upper"))?,
                })
            }
        }

        deserializer.deserialize_map(RangeVisitor)
    }
}

struct RejectExcessItem;

impl<'de> DeserializeSeed<'de> for RejectExcessItem {
    type Value = Infallible;

    fn deserialize<D>(self, _deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Err(serde::de::Error::custom(TOO_MANY_MARKER))
    }
}

#[derive(Clone, Copy)]
struct BoundedSequenceSeed<T> {
    maximum: usize,
    marker: PhantomData<T>,
}

impl<'de, T> DeserializeSeed<'de> for BoundedSequenceSeed<T>
where
    T: Deserialize<'de>,
{
    type Value = Vec<T>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct SequenceVisitor<T> {
            maximum: usize,
            marker: PhantomData<T>,
        }

        impl<'de, T> Visitor<'de> for SequenceVisitor<T>
        where
            T: Deserialize<'de>,
        {
            type Value = Vec<T>;

            fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                write!(formatter, "an array of at most {} values", self.maximum)
            }

            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut values = Vec::new();
                loop {
                    if values.len() == self.maximum {
                        let _: Option<Infallible> = sequence.next_element_seed(RejectExcessItem)?;
                        break;
                    }
                    let Some(value) = sequence.next_element::<T>()? else {
                        break;
                    };
                    if values.len() == values.capacity() {
                        values
                            .try_reserve(1)
                            .map_err(|_| serde::de::Error::custom(ALLOCATION_MARKER))?;
                    }
                    values.push(value);
                }
                Ok(values)
            }
        }

        deserializer.deserialize_seq(SequenceVisitor {
            maximum: self.maximum,
            marker: PhantomData,
        })
    }
}

fn decode_capped_sequence<T>(raw: &RawValue, maximum: usize) -> Result<Vec<T>, IntakeError>
where
    T: for<'de> Deserialize<'de>,
{
    let mut deserializer = serde_json::Deserializer::from_str(raw.get());
    let values = BoundedSequenceSeed {
        maximum,
        marker: PhantomData,
    }
    .deserialize(&mut deserializer)
    .map_err(intake_error_from_serde)?;
    deserializer.end().map_err(|_| IntakeError::Invalid)?;
    Ok(values)
}

#[derive(Debug)]
enum IntakeError {
    Invalid,
    TooMany,
    AllocationFailed,
}

fn intake_error(error: IntakeError) -> TransportError {
    match error {
        IntakeError::Invalid => TransportError::new(
            "invalid_request",
            "profile inputs and output_ids must be arrays of their required types",
        ),
        IntakeError::TooMany => TransportError::new(
            "resource_limit_exceeded",
            "profile input, aggregate list, or output_ids web intake limit was exceeded",
        ),
        IntakeError::AllocationFailed => TransportError::new(
            "resource_limit_exceeded",
            "bounded profile input intake allocation failed",
        ),
    }
}

fn intake_error_from_serde(error: serde_json::Error) -> IntakeError {
    let message = error.to_string();
    if message.contains(TOO_MANY_MARKER) {
        IntakeError::TooMany
    } else if message.contains(ALLOCATION_MARKER) {
        IntakeError::AllocationFailed
    } else {
        IntakeError::Invalid
    }
}

fn decode_output_ids(raw: &RawValue) -> Result<Vec<u32>, TransportError> {
    decode_capped_sequence::<u32>(raw, MAX_OUTPUT_IDS).map_err(intake_error)
}

/// Map zero-based wire indexes to IDs from the already-decoded native profile.
/// The order and repetitions in `requested` are retained exactly.
fn native_output_ids(
    profile: &Profile,
    requested: &[u32],
) -> Result<Vec<OutputId>, TransportError> {
    let mut selected = Vec::new();
    selected.try_reserve_exact(requested.len()).map_err(|_| {
        TransportError::new(
            "resource_limit_exceeded",
            "requested profile output ID allocation failed",
        )
    })?;
    for &index in requested {
        selected.push(profile.output_id(index).ok_or_else(|| {
            TransportError::new(
                "invalid_probability_input",
                "output_ids contains an ID outside the native profile outputs",
            )
        })?);
    }
    Ok(selected)
}

fn profile_probability_error(error: ProbabilityError) -> Response {
    match error {
        ProbabilityError::Profile(
            ProfileError::InputCount { .. }
            | ProfileError::InputType { .. }
            | ProfileError::InvalidInputRange { .. }
            | ProfileError::InvalidInput { .. }
            | ProfileError::InvalidSampleBinding { .. }
            | ProfileError::ListIndexOutOfBounds { .. }
            | ProfileError::InvertedRange
            | ProfileError::MissingOptionalInteger,
        ) => Response::failure(
            "invalid_probability_input",
            "profile inputs do not satisfy the native profile preflight",
        ),
        ProbabilityError::Profile(
            ProfileError::InputListLimit { .. }
            | ProfileError::DefinitionLimit { .. }
            | ProfileError::WorkLimit { .. }
            | ProfileError::AllocationFailed { .. },
        ) => Response::failure(
            "resource_limit_exceeded",
            "profile probability preflight exceeded a configured resource limit",
        ),
        error => probability_error(error),
    }
}

#[cfg(test)]
mod tests {
    use fourfaam_dice_engine::fdn::profile::{InputType, ProfileBuilder, PureOperation, ValueRef};
    use fourfaam_dice_engine::fdn::{
        ExpressionBuilder, ExpressionLimits, PoolFaces, format_canonical, parse,
    };
    use serde_json::{Value, json};

    use crate::{BUFFER_CAPACITY, Buffers, Response};

    fn response(raw: &[u8]) -> Value {
        serde_json::to_value(crate::execute_json(raw)).unwrap()
    }

    fn request(profile_json: &str, inputs: Value, output_ids: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "abi_version": 1,
            "op": "probability_finite_profile",
            "probability_version": 1,
            "profile_json": profile_json,
            "inputs": inputs,
            "output_ids": output_ids,
        }))
        .unwrap()
    }

    fn two_ordered_faces_profile() -> String {
        let mut builder = ProfileBuilder::new("transport.tests", "ordered-probability", 1).unwrap();
        let sample = builder.add_sample("faces", parse("2d2").unwrap()).unwrap();
        let first = builder
            .add_derived(
                "first",
                PureOperation::Index {
                    values: ValueRef::SampleList(sample),
                    index: 0,
                },
            )
            .unwrap();
        let second = builder
            .add_derived(
                "second",
                PureOperation::Index {
                    values: ValueRef::SampleList(sample),
                    index: 1,
                },
            )
            .unwrap();
        builder
            .add_output("first", ValueRef::Derived(first))
            .unwrap();
        builder
            .add_output("second", ValueRef::Derived(second))
            .unwrap();
        serde_json::to_string(&builder.build().unwrap()).unwrap()
    }

    #[test]
    fn ordered_numeric_native_ids_preserve_duplicates_and_typed_scalar_projection() {
        let profile = two_ordered_faces_profile();
        let output = response(&request(&profile, json!([]), json!([1, 0, 1])));
        assert_eq!(output["ok"], true, "{output}");
        assert_eq!(
            output["result"]["rows"],
            json!([
                {"outcome":[{"integer":"1"},{"integer":"1"},{"integer":"1"}],"mass":{"numerator":"1","denominator":"4"}},
                {"outcome":[{"integer":"1"},{"integer":"2"},{"integer":"1"}],"mass":{"numerator":"1","denominator":"4"}},
                {"outcome":[{"integer":"2"},{"integer":"1"},{"integer":"2"}],"mass":{"numerator":"1","denominator":"4"}},
                {"outcome":[{"integer":"2"},{"integer":"2"},{"integer":"2"}],"mass":{"numerator":"1","denominator":"4"}}
            ])
        );
        assert_eq!(
            output["result"]["failure_mass"],
            json!({"numerator":"0","denominator":"1"})
        );
        let usage = output["result"]["usage"].as_object().unwrap();
        assert_eq!(usage.len(), 4);
        for key in [
            "peak_distribution_entries",
            "peak_intermediate_states",
            "elementary_operations",
            "peak_estimated_memory_bytes",
        ] {
            assert!(usage[key].as_str().is_some());
        }
    }

    #[test]
    fn output_id_lookup_accepts_first_and_last_but_rejects_bad_and_huge_ids() {
        let mut builder = ProfileBuilder::new("transport.tests", "output-boundaries", 1).unwrap();
        let first_sample = builder
            .add_sample("first_sample", parse("1d[11]").unwrap())
            .unwrap();
        let last_sample = builder
            .add_sample("last_sample", parse("1d[22]").unwrap())
            .unwrap();
        let first = builder
            .add_derived(
                "first",
                PureOperation::Index {
                    values: ValueRef::SampleList(first_sample),
                    index: 0,
                },
            )
            .unwrap();
        let last = builder
            .add_derived(
                "last",
                PureOperation::Index {
                    values: ValueRef::SampleList(last_sample),
                    index: 0,
                },
            )
            .unwrap();
        builder
            .add_output("first", ValueRef::Derived(first))
            .unwrap();
        builder.add_output("last", ValueRef::Derived(last)).unwrap();
        let profile = serde_json::to_string(&builder.build().unwrap()).unwrap();

        for (id, value) in [(0, "11"), (1, "22")] {
            let output = response(&request(&profile, json!([]), json!([id])));
            assert_eq!(output["ok"], true, "{output}");
            assert_eq!(
                output["result"]["rows"],
                json!([{
                    "outcome": [{"integer": value}],
                    "mass": {"numerator": "1", "denominator": "1"}
                }])
            );
        }
        for id in [2, u32::MAX] {
            let output = response(&request(&profile, json!([]), json!([id])));
            assert_eq!(output["error"]["code"], "invalid_probability_input");
        }
    }

    #[test]
    fn native_profile_with_canonical_source_over_default_parser_limit_is_evaluated() {
        let mut expression_builder = ExpressionBuilder::with_limits(ExpressionLimits::unlimited());
        let root = expression_builder
            .pool(1, PoolFaces::Custom(vec![i128::MAX; 110]), Vec::new())
            .unwrap();
        let expression = expression_builder.build(root).unwrap();
        let canonical = format_canonical(&expression).unwrap();
        // The AST is representable; only its formatted source exceeds the default parser cap.
        assert!(canonical.len() > 4_096);
        assert!(parse(&canonical).is_err());

        let mut builder = ProfileBuilder::new("transport.tests", "native-ast", 1).unwrap();
        let sample = builder.add_sample("native_faces", expression).unwrap();
        let value = builder
            .add_derived(
                "value",
                PureOperation::Index {
                    values: ValueRef::SampleList(sample),
                    index: 0,
                },
            )
            .unwrap();
        builder
            .add_output("value", ValueRef::Derived(value))
            .unwrap();
        let profile = serde_json::to_string(&builder.build().unwrap()).unwrap();
        assert!(profile.len() <= 32 * 1024);
        let raw_request = request(&profile, json!([]), json!([0]));
        assert!(raw_request.len() <= BUFFER_CAPACITY);

        let output = response(&raw_request);
        assert_eq!(output["ok"], true, "{output}");
        assert_eq!(
            output["result"]["rows"],
            json!([{
                "outcome": [{"integer": i128::MAX.to_string()}],
                "mass": {"numerator": "1", "denominator": "1"}
            }])
        );
    }

    #[test]
    fn typed_projection_serializes_boolean_optional_and_full_width_i128() {
        let mut builder = ProfileBuilder::new("transport.tests", "typed-values", 1).unwrap();
        let integer = builder.add_input("integer", InputType::Integer).unwrap();
        let boolean = builder.add_input("boolean", InputType::Boolean).unwrap();
        let optional = builder
            .add_input("optional", InputType::OptionalInteger)
            .unwrap();
        builder
            .add_output("boolean", ValueRef::Input(boolean))
            .unwrap();
        builder
            .add_output("optional", ValueRef::Input(optional))
            .unwrap();
        builder
            .add_output("integer", ValueRef::Input(integer))
            .unwrap();
        let profile = serde_json::to_string(&builder.build().unwrap()).unwrap();
        let output = response(&request(
            &profile,
            json!([
                {"integer": i128::MIN.to_string()},
                {"boolean": true},
                {"optional_integer": null}
            ]),
            json!([0, 1, 2]),
        ));
        assert_eq!(output["ok"], true, "{output}");
        assert_eq!(
            output["result"]["rows"][0]["outcome"],
            json!([
                {"boolean": true},
                {"optional_integer": null},
                {"integer": i128::MIN.to_string()}
            ])
        );
        assert_eq!(output["result"]["failure_mass"]["numerator"], "0");
    }

    #[test]
    fn exact_sample_dependent_profile_failures_remain_explicit_mass() {
        let mut builder = ProfileBuilder::new("transport.tests", "overflow-mass", 1).unwrap();
        let sample = builder
            .add_sample(
                "wide",
                parse("2d[170141183460469231731687303715884105727,0]").unwrap(),
            )
            .unwrap();
        let total = builder
            .add_derived(
                "total",
                PureOperation::Sum {
                    values: ValueRef::SampleList(sample),
                },
            )
            .unwrap();
        builder
            .add_output("total", ValueRef::Derived(total))
            .unwrap();
        let profile = serde_json::to_string(&builder.build().unwrap()).unwrap();
        let output = response(&request(&profile, json!([]), json!([0])));
        assert_eq!(output["ok"], true, "{output}");
        assert_eq!(
            output["result"]["failure_mass"],
            json!({"numerator":"1","denominator":"4"})
        );
        let successful: serde_json::Value = output["result"]["rows"].clone();
        assert_eq!(successful.as_array().unwrap().len(), 2);
    }

    #[test]
    fn unsupported_list_and_optional_range_projections_are_rejected() {
        let mut builder = ProfileBuilder::new("transport.tests", "unsupported", 1).unwrap();
        let list = builder
            .add_input("list", InputType::IntegerList { max_len: 4 })
            .unwrap();
        let range = builder
            .add_input(
                "range",
                InputType::OptionalIntegerRange {
                    must_contain_zero: false,
                },
            )
            .unwrap();
        builder.add_output("list", ValueRef::Input(list)).unwrap();
        builder.add_output("range", ValueRef::Input(range)).unwrap();
        let profile = serde_json::to_string(&builder.build().unwrap()).unwrap();
        for id in [0, 1] {
            let output = response(&request(
                &profile,
                json!([
                    {"integer_list":["1"]},
                    {"optional_integer_range":null}
                ]),
                json!([id]),
            ));
            assert_eq!(output["error"]["code"], "unsupported_probability_analysis");
        }
    }

    #[test]
    fn strict_schema_types_duplicates_ranges_and_aggregate_limits_are_enforced() {
        let mut builder = ProfileBuilder::new("transport.tests", "strict", 1).unwrap();
        let range = builder
            .add_input(
                "range",
                InputType::OptionalIntegerRange {
                    must_contain_zero: false,
                },
            )
            .unwrap();
        builder.add_output("range", ValueRef::Input(range)).unwrap();
        let profile = serde_json::to_string(&builder.build().unwrap()).unwrap();
        for raw in [
            format!(
                r#"{{"abi_version":1,"op":"probability_finite_profile","probability_version":1,"profile_json":{},"inputs":[{{"optional_integer_range":["1","2"]}}],"output_ids":[]}}"#,
                serde_json::to_string(&profile).unwrap()
            ),
            format!(
                r#"{{"abi_version":1,"op":"probability_finite_profile","probability_version":1,"profile_json":{},"inputs":[{{"optional_integer_range":{{"lower":"1","upper":"2","extra":0}}}}],"output_ids":[]}}"#,
                serde_json::to_string(&profile).unwrap()
            ),
            format!(
                r#"{{"abi_version":1,"op":"probability_finite_profile","probability_version":1,"profile_json":{},"inputs":[{{"optional_integer_range":null,"integer":"1"}}],"output_ids":[]}}"#,
                serde_json::to_string(&profile).unwrap()
            ),
            format!(
                r#"{{"abi_version":1,"op":"probability_finite_profile","probability_version":1,"profile_json":{},"inputs":null,"output_ids":[]}}"#,
                serde_json::to_string(&profile).unwrap()
            ),
            format!(
                r#"{{"abi_version":1,"op":"probability_finite_profile","probability_version":1,"profile_json":{},"inputs":[{{"optional_integer_range":{{"lower":"01","upper":"2"}}}}],"output_ids":[]}}"#,
                serde_json::to_string(&profile).unwrap()
            ),
            format!(
                r#"{{"abi_version":1,"op":"probability_finite_profile","probability_version":1,"profile_json":{},"inputs":[{{"optional_integer_range":null}}],"output_ids":null}}"#,
                serde_json::to_string(&profile).unwrap()
            ),
            format!(
                r#"{{"abi_version":1,"op":"probability_finite_profile","probability_version":1,"profile_json":{},"inputs":[{{"optional_integer_range":null}}],"output_ids":["0"]}}"#,
                serde_json::to_string(&profile).unwrap()
            ),
        ] {
            assert_eq!(response(raw.as_bytes())["ok"], false, "{raw}");
        }

        let mut builder = ProfileBuilder::new("transport.tests", "aggregate", 1).unwrap();
        let list = builder
            .add_input("list", InputType::IntegerList { max_len: 300 })
            .unwrap();
        builder.add_output("list", ValueRef::Input(list)).unwrap();
        let list_profile = serde_json::to_string(&builder.build().unwrap()).unwrap();
        let mut values = vec!["0"; 256];
        values.push("not-decimal");
        let raw = request(&list_profile, json!([{"integer_list":values}]), json!([]));
        assert_eq!(response(&raw)["error"]["code"], "resource_limit_exceeded");

        let too_many_inputs = Value::Array(vec![json!({"integer":"0"}); 65]);
        assert_eq!(
            response(&request(&profile, too_many_inputs, json!([])))["error"]["code"],
            "resource_limit_exceeded"
        );
        let too_many_ids = json!([0, 1, 2, 3, 4, 5, 6, 7, "not-u32"]);
        assert_eq!(
            response(&request(
                &profile,
                json!([{"optional_integer_range":null}]),
                too_many_ids
            ))["error"]["code"],
            "resource_limit_exceeded"
        );
    }

    #[test]
    fn limits_null_duplicate_fields_and_native_domain_errors_are_strict() {
        let mut builder = ProfileBuilder::new("transport.tests", "strict-limits", 1).unwrap();
        let range = builder
            .add_input(
                "range",
                InputType::OptionalIntegerRange {
                    must_contain_zero: false,
                },
            )
            .unwrap();
        builder.add_output("range", ValueRef::Input(range)).unwrap();
        let profile = serde_json::to_string(&builder.build().unwrap()).unwrap();
        let mut value: Value = serde_json::from_slice(&request(
            &profile,
            json!([{"optional_integer_range":{"lower":"1","upper":"2"}}]),
            json!([0]),
        ))
        .unwrap();
        value["limits"] = Value::Null;
        assert_eq!(
            response(&serde_json::to_vec(&value).unwrap())["error"]["code"],
            "invalid_request"
        );

        let duplicate = format!(
            r#"{{"abi_version":1,"op":"probability_finite_profile","probability_version":1,"profile_json":{},"inputs":[{{"optional_integer_range":{{"lower":"1","upper":"2"}}}}],"output_ids":[0],"limits":{{"max_distribution_entries":"1","max_distribution_entries":"2"}}}}"#,
            serde_json::to_string(&profile).unwrap()
        );
        assert_eq!(
            response(duplicate.as_bytes())["error"]["code"],
            "invalid_request"
        );

        let domain = response(&request(
            &profile,
            json!([{"optional_integer_range":{"lower":"2","upper":"1"}}]),
            json!([0]),
        ));
        assert_eq!(domain["error"]["code"], "invalid_probability_input");
        let invalid_output = response(&request(
            &profile,
            json!([{"optional_integer_range":null}]),
            json!([7]),
        ));
        assert_eq!(invalid_output["error"]["code"], "invalid_probability_input");
    }

    #[test]
    fn profile_text_cap_and_fixed_response_overflow_return_no_partial_pmf() {
        let too_large = " ".repeat(32 * 1024 + 1);
        let output = response(&request(&too_large, json!([]), json!([0])));
        assert_eq!(output["error"]["code"], "resource_limit_exceeded");

        let mut builder = ProfileBuilder::new("transport.tests", "large-pmf", 1).unwrap();
        let sample = builder
            .add_sample("ordered", parse("2d32").unwrap())
            .unwrap();
        let first = builder
            .add_derived(
                "first",
                PureOperation::Index {
                    values: ValueRef::SampleList(sample),
                    index: 0,
                },
            )
            .unwrap();
        let second = builder
            .add_derived(
                "second",
                PureOperation::Index {
                    values: ValueRef::SampleList(sample),
                    index: 1,
                },
            )
            .unwrap();
        builder
            .add_output("first", ValueRef::Derived(first))
            .unwrap();
        builder
            .add_output("second", ValueRef::Derived(second))
            .unwrap();
        let large_profile = serde_json::to_string(&builder.build().unwrap()).unwrap();
        assert!(large_profile.len() <= 32 * 1024);
        let raw_request = request(&large_profile, json!([]), json!([0, 1]));
        assert!(raw_request.len() <= BUFFER_CAPACITY);

        let full_response = crate::execute_json(&raw_request);
        assert!(
            matches!(&full_response, Response::FiniteProfileProbabilitySuccess(_)),
            "full response was not a successful PMF: {:?}",
            serde_json::to_value(&full_response).unwrap()
        );
        let full_bytes = serde_json::to_vec(&full_response).unwrap();
        assert!(
            full_bytes.len() > BUFFER_CAPACITY,
            "successful full response is only {} bytes (buffer capacity {})",
            full_bytes.len(),
            BUFFER_CAPACITY
        );
        let full_output: Value = serde_json::from_slice(&full_bytes).unwrap();
        assert_eq!(full_output["ok"], true);
        let rows = full_output["result"]["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 32 * 32);
        for (index, row) in rows.iter().enumerate() {
            let first = (index / 32 + 1).to_string();
            let second = (index % 32 + 1).to_string();
            assert_eq!(
                row["outcome"],
                json!([{"integer": first}, {"integer": second}]),
                "ordered tuple at row {index}"
            );
            assert_eq!(
                row["mass"],
                json!({"numerator": "1", "denominator": "1024"}),
                "mass at row {index}"
            );
        }

        let mut buffers = Buffers::new();
        buffers.input[..raw_request.len()].copy_from_slice(&raw_request);
        buffers.execute(raw_request.len() as u32);
        let output: Value = serde_json::from_slice(&buffers.output[..buffers.output_len]).unwrap();
        assert_eq!(output["ok"], false);
        assert_eq!(output["error"]["code"], "resource_limit_exceeded");
        assert!(output.get("result").is_none());
    }
}
