//! Strict ABI v1 transport for typed exact 4Faam6 statistics.
//!
//! Configuration and percentage objects are decoded through the existing
//! native codecs from their original request bytes. The response borrows the
//! canonical analyzer's exact cells and streams them into the fixed ABI writer.

use fourfaam_dice_engine::fourfaam6::{
    FourFaam6Error, NaturalCriticalEvent, RollerTier, standard_profile,
};
use fourfaam_dice_engine::probability::{
    FourFaam6Statistics, ProbabilityControl, ProbabilityError, fourfaam6_statistics,
};
use serde::ser::{SerializeSeq, SerializeStruct};
use serde::{Deserialize as DeriveDeserialize, Serialize, Serializer};
use serde_json::value::RawValue;

use crate::{ABI_VERSION, OptionalRawValue, Response, check_abi_version, decode_request};

use super::{
    PROBABILITY_VERSION, ProbabilityUsageResult, decode_limits, has_json_object_root,
    probability_error,
};

const NATURAL_EVENTS: [NaturalCriticalEvent; 3] = [
    NaturalCriticalEvent::None,
    NaturalCriticalEvent::Failure,
    NaturalCriticalEvent::Success,
];

const ROLLER_TIERS: [RollerTier; 8] = [
    RollerTier::CriticalFailure,
    RollerTier::NegativeFailure,
    RollerTier::NeutralFailure,
    RollerTier::PositiveFailure,
    RollerTier::NegativeSuccess,
    RollerTier::NeutralSuccess,
    RollerTier::PositiveSuccess,
    RollerTier::CriticalSuccess,
];

#[derive(Debug, DeriveDeserialize)]
#[serde(deny_unknown_fields)]
struct FourFaam6StatisticsRequest<'a> {
    abi_version: u32,
    op: String,
    probability_version: u32,
    #[serde(borrow)]
    configuration: &'a RawValue,
    #[serde(default)]
    percentages: OptionalRawValue,
    #[serde(default)]
    limits: OptionalRawValue,
}

/// The streamed 4Faam6 probability success envelope.
#[derive(Serialize)]
pub struct FourFaam6StatisticsSuccessResponse {
    abi_version: u32,
    ok: bool,
    result: FourFaam6StatisticsResult,
}

struct FourFaam6StatisticsResult {
    statistics: FourFaam6Statistics,
    usage: ProbabilityUsageResult,
}

impl Serialize for FourFaam6StatisticsResult {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut result = serializer.serialize_struct("FourFaam6StatisticsResult", 9)?;
        result.serialize_field("probability_version", &PROBABILITY_VERSION)?;
        result.serialize_field("joint", &Joint(&self.statistics))?;
        result.serialize_field("natural", &Natural(&self.statistics))?;
        result.serialize_field("initial", &Initial(&self.statistics))?;
        result.serialize_field("final", &Final(&self.statistics))?;
        result.serialize_field(
            "failure_mass",
            &super::Fraction(self.statistics.failure_mass()),
        )?;
        result.serialize_field(
            "expected_direct_percentage",
            &super::Fraction(self.statistics.expected_direct_percentage()),
        )?;
        result.serialize_field(
            "expected_saving_throw_percentage",
            &super::Fraction(self.statistics.expected_saving_throw_percentage()),
        )?;
        result.serialize_field("usage", &self.usage)?;
        result.end()
    }
}

struct Joint<'a>(&'a FourFaam6Statistics);

impl Serialize for Joint<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut rows = serializer.serialize_seq(Some(NATURAL_EVENTS.len()))?;
        for event in NATURAL_EVENTS {
            rows.serialize_element(&TierRow(self.0, event))?;
        }
        rows.end()
    }
}

struct TierRow<'a>(&'a FourFaam6Statistics, NaturalCriticalEvent);

impl Serialize for TierRow<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut cells = serializer.serialize_seq(Some(ROLLER_TIERS.len()))?;
        for tier in ROLLER_TIERS {
            cells.serialize_element(&super::Fraction(self.0.joint_mass(self.1, tier)))?;
        }
        cells.end()
    }
}

struct Natural<'a>(&'a FourFaam6Statistics);

impl Serialize for Natural<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut values = serializer.serialize_seq(Some(NATURAL_EVENTS.len()))?;
        for event in NATURAL_EVENTS {
            values.serialize_element(&super::Fraction(self.0.natural_mass(event)))?;
        }
        values.end()
    }
}

struct Initial<'a>(&'a FourFaam6Statistics);

impl Serialize for Initial<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut values = serializer.serialize_seq(Some(ROLLER_TIERS.len()))?;
        for tier in ROLLER_TIERS {
            values.serialize_element(&super::Fraction(self.0.initial_tier_mass(tier)))?;
        }
        values.end()
    }
}

struct Final<'a>(&'a FourFaam6Statistics);

impl Serialize for Final<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut values = serializer.serialize_seq(Some(ROLLER_TIERS.len()))?;
        for tier in ROLLER_TIERS {
            values.serialize_element(&super::Fraction(self.0.final_tier_mass(tier)))?;
        }
        values.end()
    }
}

pub(super) fn execute(input: &[u8]) -> Response {
    if !has_json_object_root(input) {
        return Response::failure(
            "invalid_request",
            "probability request must be a strict JSON object",
        );
    }
    let request: FourFaam6StatisticsRequest<'_> = match decode_request(input) {
        Ok(request) => request,
        Err(error) => return Response::failure_body(error),
    };
    if request.op != "probability_fourfaam6_statistics" {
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

    if !has_json_object_root(request.configuration.get().as_bytes()) {
        return Response::failure(
            "invalid_configuration",
            "configuration must be a strict native 4Faam6 configuration object",
        );
    }
    let configuration = match crate::decode_fourfaam6_configuration(request.configuration) {
        Ok(configuration) => configuration,
        Err(error) => return Response::failure_body(error),
    };

    if let OptionalRawValue::Value(raw) = &request.percentages
        && !has_json_object_root(raw.get().as_bytes())
    {
        return Response::failure(
            "invalid_percentages",
            "percentages must be a strict native 4Faam6 percentage object",
        );
    }
    let percentages = match crate::decode_fourfaam6_percentages(request.percentages) {
        Ok(percentages) => percentages,
        Err(error) => return Response::failure_body(error),
    };
    let limits = match decode_limits(request.limits) {
        Ok(limits) => limits,
        Err(error) => return Response::failure_body(error),
    };

    let profile = match standard_profile() {
        Ok(profile) => profile,
        Err(_) => {
            return Response::failure(
                "profile_unavailable",
                "canonical standard 4Faam6 profile could not be constructed",
            );
        }
    };
    let statistics = match fourfaam6_statistics(
        &profile,
        configuration.as_options(),
        &percentages,
        limits,
        ProbabilityControl::default(),
    ) {
        Ok(statistics) => statistics,
        Err(ProbabilityError::FourFaam6(FourFaam6Error::Options(_))) => {
            return Response::failure(
                "invalid_configuration",
                "configuration is not valid for the standard 4Faam6 profile",
            );
        }
        Err(error) => return probability_error(error),
    };
    let usage = ProbabilityUsageResult::from(statistics.usage());
    Response::FourFaam6StatisticsProbabilitySuccess(Box::new(FourFaam6StatisticsSuccessResponse {
        abi_version: ABI_VERSION,
        ok: true,
        result: FourFaam6StatisticsResult { statistics, usage },
    }))
}

#[cfg(test)]
mod tests {
    use fourfaam_dice_engine::probability::{BigInt, ExactProbability};
    use serde_json::{Value, json};

    use crate::{BUFFER_CAPACITY, Buffers, Response, execute_json};

    const ROLL_COUNT: i128 = 1_296;
    const BASELINE_TIERS: [i128; 8] = [63, 181, 172, 163, 218, 218, 218, 63];
    const DOUBLE_ADVANTAGE_JOINT: [[i128; 8]; 3] = [
        [0, 0, 93, 88, 83, 306, 302, 298],
        [0, 63, 0, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 63],
    ];
    const CUSTOM_DIRECT: [i128; 8] = [-37, 0, 123, -5, 200, 17, -80, 46];
    const CUSTOM_SAVE: [i128; 8] = [91, -120, 0, 44, -33, 180, 7, -4];

    fn config(advantage_sources: &[&str]) -> Value {
        json!({
            "target_difficulty": "14",
            "modifiers": [],
            "advantage_sources": advantage_sources,
            "independent_shifts": [],
            "natural_criticals_enabled": true,
            "combined_shift_limit": null,
        })
    }

    fn request(configuration: Value) -> Value {
        json!({
            "abi_version": 1,
            "op": "probability_fourfaam6_statistics",
            "probability_version": 1,
            "configuration": configuration,
        })
    }

    fn response(raw: &[u8]) -> Value {
        serde_json::to_value(execute_json(raw)).unwrap()
    }

    fn fraction(numerator: i128, denominator: i128) -> Value {
        fraction_big(BigInt::from(numerator), BigInt::from(denominator))
    }

    fn fraction_big(numerator: BigInt, denominator: BigInt) -> Value {
        let value = ExactProbability::new(numerator, denominator);
        json!({
            "numerator": value.numer().to_str_radix(10),
            "denominator": value.denom().to_str_radix(10),
        })
    }

    fn probability_count(value: &Value) -> i128 {
        let numerator: i128 = value["numerator"].as_str().unwrap().parse().unwrap();
        let denominator: i128 = value["denominator"].as_str().unwrap().parse().unwrap();
        assert_eq!(ROLL_COUNT % denominator, 0);
        numerator * (ROLL_COUNT / denominator)
    }

    fn assert_fraction(value: &Value, numerator: i128, denominator: i128) {
        assert_eq!(value, &fraction(numerator, denominator));
    }

    fn sum_counts(values: &[Value]) -> i128 {
        values.iter().map(probability_count).sum()
    }

    fn baseline_request() -> Vec<u8> {
        serde_json::to_vec(&request(config(&[]))).unwrap()
    }

    #[test]
    fn standalone_default_matches_frozen_baseline_counts_and_exact_marginals() {
        let output = response(&baseline_request());
        assert_eq!(output["ok"], true, "{output}");
        let result = &output["result"];
        assert_eq!(
            result
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            [
                "expected_direct_percentage",
                "expected_saving_throw_percentage",
                "failure_mass",
                "final",
                "initial",
                "joint",
                "natural",
                "probability_version",
                "usage",
            ]
        );
        assert_eq!(result["probability_version"], 1);
        assert_eq!(result["joint"].as_array().unwrap().len(), 3);
        for row in result["joint"].as_array().unwrap() {
            assert_eq!(row.as_array().unwrap().len(), 8);
        }
        assert_eq!(result["natural"].as_array().unwrap().len(), 3);
        assert_eq!(result["initial"].as_array().unwrap().len(), 8);
        assert_eq!(result["final"].as_array().unwrap().len(), 8);
        assert!(result.get("final_tier").is_none());
        for forbidden in ["schema_version", "pmf", "rows", "snapshot", "faces"] {
            assert!(
                result.get(forbidden).is_none(),
                "unexpected field {forbidden}"
            );
        }

        // The baseline marginal counts are fixed by the independent exhaustive
        // reference fixture, not inferred from the production statistics.
        for (index, count) in [1_170_i128, 63, 63].into_iter().enumerate() {
            assert_fraction(&result["natural"][index], count, ROLL_COUNT);
        }
        for (index, count) in BASELINE_TIERS.into_iter().enumerate() {
            assert_fraction(&result["initial"][index], count, ROLL_COUNT);
            assert_fraction(&result["final"][index], count, ROLL_COUNT);
        }
        let joint = result["joint"].as_array().unwrap();
        for natural_index in 0..3 {
            assert_eq!(
                sum_counts(joint[natural_index].as_array().unwrap()),
                [1_170_i128, 63, 63][natural_index]
            );
        }
        for tier_index in 0..8 {
            let marginal = (0..3)
                .map(|natural_index| probability_count(&joint[natural_index][tier_index]))
                .sum::<i128>();
            assert_eq!(marginal, BASELINE_TIERS[tier_index]);
        }
        assert_fraction(&result["failure_mass"], 0, 1);
        assert_fraction(&result["expected_direct_percentage"], 109_610, ROLL_COUNT);
        assert_fraction(
            &result["expected_saving_throw_percentage"],
            104_170,
            ROLL_COUNT,
        );
        assert_eq!(result["usage"].as_object().unwrap().len(), 4);
        for key in [
            "peak_distribution_entries",
            "peak_intermediate_states",
            "elementary_operations",
            "peak_estimated_memory_bytes",
        ] {
            assert!(result["usage"][key].as_str().is_some());
        }
    }

    #[test]
    fn nondefault_joint_and_custom_tables_match_frozen_independent_counts() {
        let mut input = request(config(&["2"]));
        input["percentages"] = json!({
            "direct": CUSTOM_DIRECT.map(|value| value.to_string()),
            "saving_throw": CUSTOM_SAVE.map(|value| value.to_string()),
        });
        let output = response(&serde_json::to_vec(&input).unwrap());
        assert_eq!(output["ok"], true, "{output}");
        let result = &output["result"];
        let joint = result["joint"].as_array().unwrap();
        for natural_index in 0..3 {
            for tier_index in 0..8 {
                assert_fraction(
                    &joint[natural_index][tier_index],
                    DOUBLE_ADVANTAGE_JOINT[natural_index][tier_index],
                    ROLL_COUNT,
                );
            }
        }
        let expected_natural = [1_170_i128, 63, 63];
        for (index, count) in expected_natural.into_iter().enumerate() {
            assert_fraction(&result["natural"][index], count, ROLL_COUNT);
            assert_eq!(
                sum_counts(joint[index].as_array().unwrap()),
                count,
                "natural axis index {index}"
            );
        }
        let expected_initial = [63_i128, 93, 88, 83, 306, 302, 298, 63];
        let expected_final = [0_i128, 63, 93, 88, 83, 306, 302, 361];
        for tier_index in 0..8 {
            assert_fraction(
                &result["initial"][tier_index],
                expected_initial[tier_index],
                ROLL_COUNT,
            );
            assert_fraction(
                &result["final"][tier_index],
                expected_final[tier_index],
                ROLL_COUNT,
            );
            let joint_marginal = (0..3)
                .map(|natural_index| probability_count(&joint[natural_index][tier_index]))
                .sum::<i128>();
            assert_eq!(joint_marginal, expected_final[tier_index]);
        }
        assert_fraction(&result["failure_mass"], 0, 1);
        assert_fraction(&result["expected_direct_percentage"], 25_247, ROLL_COUNT);
        assert_fraction(
            &result["expected_saving_throw_percentage"],
            49_323,
            ROLL_COUNT,
        );
    }

    #[test]
    fn full_width_signed_tables_remain_exact_in_both_expectations() {
        let direct = [
            i128::MAX,
            i128::MIN,
            1_i128 << 100,
            -(1_i128 << 100),
            i128::MAX / 2,
            i128::MIN / 2,
            -17,
            29,
        ];
        let saving = [
            i128::MIN,
            i128::MAX,
            -(1_i128 << 99),
            1_i128 << 99,
            -i128::MAX / 3,
            i128::MAX / 3,
            31,
            -43,
        ];
        let mut input = request(config(&[]));
        input["percentages"] = json!({
            "direct": direct.map(|value| value.to_string()),
            "saving_throw": saving.map(|value| value.to_string()),
        });
        let output = response(&serde_json::to_vec(&input).unwrap());
        assert_eq!(output["ok"], true, "{output}");
        let direct_numerator = BASELINE_TIERS
            .iter()
            .zip(direct)
            .fold(BigInt::from(0), |sum, (count, value)| {
                sum + BigInt::from(*count) * BigInt::from(value)
            });
        let saving_numerator = BASELINE_TIERS
            .iter()
            .zip(saving)
            .fold(BigInt::from(0), |sum, (count, value)| {
                sum + BigInt::from(*count) * BigInt::from(value)
            });
        assert_eq!(
            output["result"]["expected_direct_percentage"],
            fraction_big(direct_numerator, BigInt::from(ROLL_COUNT))
        );
        assert_eq!(
            output["result"]["expected_saving_throw_percentage"],
            fraction_big(saving_numerator, BigInt::from(ROLL_COUNT))
        );
        assert!(
            output["result"]["expected_direct_percentage"]["numerator"]
                .as_str()
                .unwrap()
                .len()
                > 39
        );
    }

    #[test]
    fn strict_original_byte_shapes_versions_and_zero_limit_are_enforced() {
        let valid = String::from_utf8(baseline_request()).unwrap();
        let cases = [
            ("[]", "invalid_request"),
            ("null", "invalid_request"),
            (
                r#"{"abi_version":1,"op":"probability_fourfaam6_statistics","probability_version":1,"configuration":{}}"#,
                "invalid_configuration",
            ),
            (
                r#"{"abi_version":1,"op":"probability_fourfaam6_statistics","probability_version":1,"configuration":null}"#,
                "invalid_configuration",
            ),
        ];
        for (request, code) in cases {
            let output = response(request.as_bytes());
            assert_eq!(output["error"]["code"], code, "{request}: {output}");
        }

        let positional = format!(
            r#"[1,"probability_fourfaam6_statistics",1,{},null,null]"#,
            serde_json::to_string(&config(&[])).unwrap()
        );
        let positional_response =
            serde_json::to_value(super::execute(positional.as_bytes())).unwrap();
        assert_eq!(positional_response["error"]["code"], "invalid_request");
        let missing_configuration =
            r#"{"abi_version":1,"op":"probability_fourfaam6_statistics","probability_version":1}"#;
        assert_eq!(
            response(missing_configuration.as_bytes())["error"]["code"],
            "invalid_request"
        );
        let duplicate = valid.replacen(
            "\"probability_version\":1}",
            "\"probability_version\":1,\"probability_version\":1}",
            1,
        );
        assert_eq!(
            response(duplicate.as_bytes())["error"]["code"],
            "invalid_request",
            "{duplicate}"
        );
        let unknown = valid.replacen("\"configuration\":", "\"extra\":true,\"configuration\":", 1);
        assert_eq!(
            response(unknown.as_bytes())["error"]["code"],
            "invalid_request"
        );
        let duplicate_configuration = r#"{"abi_version":1,"op":"probability_fourfaam6_statistics","probability_version":1,"configuration":{"target_difficulty":"14","target_difficulty":"14","modifiers":[],"advantage_sources":[],"independent_shifts":[],"natural_criticals_enabled":true,"combined_shift_limit":null}}"#;
        assert_eq!(
            response(duplicate_configuration.as_bytes())["error"]["code"],
            "invalid_configuration"
        );
        let duplicate_percentages = r#"{"abi_version":1,"op":"probability_fourfaam6_statistics","probability_version":1,"configuration":{"target_difficulty":"14","modifiers":[],"advantage_sources":[],"independent_shifts":[],"natural_criticals_enabled":true,"combined_shift_limit":null},"percentages":{"direct":["0","0","0","0","0","0","0","0"],"direct":["0","0","0","0","0","0","0","0"],"saving_throw":["0","0","0","0","0","0","0","0"]}}"#;
        assert_eq!(
            response(duplicate_percentages.as_bytes())["error"]["code"],
            "invalid_percentages"
        );

        let mut wrong_abi = request(config(&[]));
        wrong_abi["abi_version"] = json!(2);
        assert_eq!(
            response(&serde_json::to_vec(&wrong_abi).unwrap())["error"]["code"],
            "unsupported_version"
        );
        let mut wrong_probability = request(config(&[]));
        wrong_probability["probability_version"] = json!(2);
        assert_eq!(
            response(&serde_json::to_vec(&wrong_probability).unwrap())["error"]["code"],
            "unsupported_probability_version"
        );

        let mut null_percentages = request(config(&[]));
        null_percentages["percentages"] = Value::Null;
        assert_eq!(
            response(&serde_json::to_vec(&null_percentages).unwrap())["error"]["code"],
            "invalid_percentages"
        );
        let mut array_percentages = request(config(&[]));
        array_percentages["percentages"] = json!([]);
        assert_eq!(
            response(&serde_json::to_vec(&array_percentages).unwrap())["error"]["code"],
            "invalid_percentages"
        );
        let array_configuration = request(json!([]));
        assert_eq!(
            response(&serde_json::to_vec(&array_configuration).unwrap())["error"]["code"],
            "invalid_configuration"
        );

        let mut zero_limit = request(config(&[]));
        zero_limit["limits"] = json!({"max_distribution_entries":"0"});
        assert_eq!(
            response(&serde_json::to_vec(&zero_limit).unwrap())["error"]["code"],
            "resource_limit_exceeded"
        );

        let mut buffers = Buffers::new();
        assert!(valid.len() <= BUFFER_CAPACITY);
        buffers.input[..valid.len()].copy_from_slice(valid.as_bytes());
        buffers.execute(valid.len() as u32);
        let buffered: Value =
            serde_json::from_slice(&buffers.output[..buffers.output_len]).unwrap();
        assert_eq!(buffered, response(valid.as_bytes()));

        let direct = crate::probability::fourfaam6::execute(valid.as_bytes());
        assert!(matches!(
            direct,
            Response::FourFaam6StatisticsProbabilitySuccess(_)
        ));
    }
}
