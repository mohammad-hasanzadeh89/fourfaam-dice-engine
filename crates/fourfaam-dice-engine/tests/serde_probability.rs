#![cfg(all(feature = "probability", feature = "serde"))]

use std::time::Duration;

use fourfaam_dice_engine::{
    BigInt, ExactProbability, FinitePmf, ProbabilityControl, ProbabilityLimits, ProbabilityUsage,
};
use serde::{Deserialize, Serialize};

fn q(numerator: i64, denominator: i64) -> ExactProbability {
    ExactProbability::new(numerator.into(), denominator.into())
}

fn usage_wire(rows: u64) -> String {
    format!(
        r#"{{"schema_version":1,"peak_distribution_entries":"{rows}","peak_intermediate_states":"{rows}","elementary_operations":"0","peak_estimated_memory_bytes":"0"}}"#
    )
}

fn valid_pmf_wire() -> String {
    format!(
        r#"{{"schema_version":1,"rows":[{{"outcome":7,"mass":{{"numerator":"1","denominator":"2"}}}}],"failure_mass":{{"numerator":"1","denominator":"2"}},"usage":{}}}"#,
        usage_wire(1)
    )
}

#[derive(Debug, Serialize, Deserialize)]
struct FractionField {
    #[serde(with = "fourfaam_dice_engine::probability::serde_fraction")]
    value: ExactProbability,
}

#[test]
fn finite_pmf_roundtrips_with_canonical_ascending_rows_and_exact_failure() {
    let pmf = FinitePmf::try_new(
        vec![(3_i32, q(1, 3)), (1, q(1, 3)), (2, q(1, 3))],
        q(0, 1),
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let encoded = serde_json::to_string(&pmf).unwrap();
    assert!(encoded.starts_with(r#"{"schema_version":1,"rows":[{"outcome":1"#));
    let decoded: FinitePmf<i32> = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, pmf);
    assert_eq!(
        decoded
            .rows()
            .map(|(outcome, _)| *outcome)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert_eq!(decoded.failure_mass(), &q(0, 1));
}

#[test]
fn all_failure_distribution_is_a_valid_empty_pmf() {
    let pmf = FinitePmf::<i32>::try_new(
        core::iter::empty(),
        q(1, 1),
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .unwrap();
    let encoded = serde_json::to_string(&pmf).unwrap();
    let decoded: FinitePmf<i32> = serde_json::from_str(&encoded).unwrap();
    assert!(decoded.rows().next().is_none());
    assert_eq!(decoded.failure_mass(), &q(1, 1));
}

#[test]
fn standalone_fraction_adapter_preserves_signed_wide_exact_values() {
    let numerator = -(BigInt::from(1_u8) << 200_usize);
    let fraction = ExactProbability::new(numerator.clone(), BigInt::from(3_u8));
    let encoded = serde_json::to_string(&FractionField {
        value: fraction.clone(),
    })
    .unwrap();
    assert!(encoded.contains(&format!(r#""numerator":"{numerator}""#)));
    assert!(encoded.contains(r#""denominator":"3""#));
    let decoded: FractionField = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.value, fraction);
}

#[test]
fn positional_struct_sequences_decode_nested_pmf_fraction_usage_and_limits_duration() {
    let fraction: FractionField = serde_json::from_str(r#"{"value":["1","2"]}"#).unwrap();
    assert_eq!(fraction.value, q(1, 2));

    let pmf: FinitePmf<i32> =
        serde_json::from_str(r#"[1,[[7,["1","2"]]],["1","2"],[1,"1","2","3","4"]]"#).unwrap();
    assert_eq!(
        pmf.rows()
            .map(|(outcome, mass)| (*outcome, mass.clone()))
            .collect::<Vec<_>>(),
        [(7, q(1, 2))]
    );
    assert_eq!(pmf.failure_mass(), &q(1, 2));
    assert_eq!(
        pmf.usage(),
        &ProbabilityUsage {
            peak_distribution_entries: 1,
            peak_intermediate_states: 2,
            elementary_operations: 3,
            peak_estimated_memory_bytes: 4,
        }
    );

    let limits: ProbabilityLimits = serde_json::from_str(
        r#"[1,"0",null,"18446744073709551615","65536","7",["9","999999999"]]"#,
    )
    .unwrap();
    assert_eq!(
        limits,
        ProbabilityLimits {
            max_distribution_entries: Some(0),
            max_intermediate_states: None,
            max_elementary_operations: Some(u64::MAX),
            max_numerator_denominator_bits: Some(65_536),
            max_estimated_memory_bytes: Some(7),
            max_elapsed: Some(Duration::new(9, 999_999_999)),
        }
    );
}

#[test]
fn positional_struct_sequences_reject_bad_version_and_truncated_or_extra_arity() {
    let pmf = r#"[1,[[7,["1","2"]]],["1","2"],[1,"1","1","0","0"]]"#;
    for wire in [
        pmf.replacen("[1,", "[2,", 1),
        pmf.replace(r#"[7,["1","2"]]"#, r#"[7]"#),
        pmf.replace(r#"[7,["1","2"]]"#, r#"[7,["1","2"],0]"#),
        pmf.replace(r#",[1,"1","1","0","0"]]"#, "]"),
        pmf.replace(r#",[1,"1","1","0","0"]]"#, r#",[1,"1","1","0","0"],null]"#),
        pmf.replace(r#"[1,"1","1","0","0"]"#, r#"[2,"1","1","0","0"]"#),
    ] {
        assert!(
            serde_json::from_str::<FinitePmf<i32>>(&wire).is_err(),
            "accepted {wire}"
        );
    }

    for wire in [
        r#"[9,null,null,null,null,null,null]"#,
        r#"[1,null,null,null,null,null]"#,
        r#"[1,null,null,null,null,null,null,null]"#,
        r#"[1,null,null,null,null,null,["1"]]"#,
        r#"[1,null,null,null,null,null,["1","0","extra"]]"#,
    ] {
        assert!(
            serde_json::from_str::<ProbabilityLimits>(wire).is_err(),
            "accepted {wire}"
        );
    }

    for wire in [r#"{"value":["1"]}"#, r#"{"value":["1","2","3"]}"#] {
        assert!(serde_json::from_str::<FractionField>(wire).is_err());
    }
}

#[test]
fn fraction_adapter_rejects_raw_noncanonical_values_on_serialize_and_decode() {
    let unreduced = ExactProbability::new_raw(BigInt::from(2_u8), BigInt::from(4_u8));
    assert!(serde_json::to_string(&FractionField { value: unreduced }).is_err());
    let negative_denominator = ExactProbability::new_raw(BigInt::from(1_u8), BigInt::from(-2_i8));
    assert!(
        serde_json::to_string(&FractionField {
            value: negative_denominator
        })
        .is_err()
    );
    let zero_denominator = ExactProbability::new_raw(BigInt::from(1_u8), BigInt::from(0_u8));
    assert!(
        serde_json::to_string(&FractionField {
            value: zero_denominator
        })
        .is_err()
    );

    for wire in [
        r#"{"value":{"numerator":"2","denominator":"4"}}"#,
        r#"{"value":{"numerator":"1","denominator":"-2"}}"#,
        r#"{"value":{"numerator":"1","denominator":"0"}}"#,
        r#"{"value":{"numerator":"0","denominator":"2"}}"#,
        r#"{"value":{"numerator":"-0","denominator":"1"}}"#,
        r#"{"value":{"numerator":"+1","denominator":"1"}}"#,
        r#"{"value":{"numerator":"01","denominator":"1"}}"#,
        r#"{"value":{"numerator":1,"denominator":"1"}}"#,
        r#"{"value":{"numerator":"1"}}"#,
        r#"{"value":{"numerator":"1","denominator":"1","extra":0}}"#,
        r#"{"value":{"numerator":"1","numerator":"1","denominator":"1"}}"#,
    ] {
        assert!(
            serde_json::from_str::<FractionField>(wire).is_err(),
            "accepted {wire}"
        );
    }
}

#[test]
fn limits_keep_full_width_caps_and_required_null_distinct_from_zero() {
    let limits = ProbabilityLimits {
        max_distribution_entries: Some(0),
        max_intermediate_states: Some(u64::MAX),
        max_elementary_operations: None,
        max_numerator_denominator_bits: Some(65_536),
        max_estimated_memory_bytes: Some(u64::MAX),
        max_elapsed: Some(Duration::new(u64::MAX, 999_999_999)),
    };
    let encoded = serde_json::to_string(&limits).unwrap();
    assert!(encoded.contains(r#""max_distribution_entries":"0""#));
    assert!(encoded.contains(r#""max_intermediate_states":"18446744073709551615""#));
    assert!(encoded.contains(r#""max_elementary_operations":null"#));
    assert!(encoded.contains(r#""seconds":"18446744073709551615","nanoseconds":"999999999""#));
    assert_eq!(
        serde_json::from_str::<ProbabilityLimits>(&encoded).unwrap(),
        limits
    );
    let bad_nanos = encoded.replace(
        r#""nanoseconds":"999999999""#,
        r#""nanoseconds":"1000000000""#,
    );
    assert!(serde_json::from_str::<ProbabilityLimits>(&bad_nanos).is_err());

    let unlimited = ProbabilityLimits::unlimited();
    let encoded = serde_json::to_string(&unlimited).unwrap();
    assert!(encoded.contains(r#""max_distribution_entries":null"#));
    assert_eq!(
        serde_json::from_str::<ProbabilityLimits>(&encoded).unwrap(),
        unlimited
    );
    let missing_nullable = encoded.replace(r#","max_elapsed":null"#, "");
    assert!(serde_json::from_str::<ProbabilityLimits>(&missing_nullable).is_err());
}

#[test]
fn usage_roundtrips_full_range_decimal_counters() {
    let usage = ProbabilityUsage {
        peak_distribution_entries: u64::MAX,
        peak_intermediate_states: u64::MAX - 1,
        elementary_operations: u64::MAX - 2,
        peak_estimated_memory_bytes: u64::MAX - 3,
    };
    let encoded = serde_json::to_string(&usage).unwrap();
    assert!(encoded.contains(r#""peak_distribution_entries":"18446744073709551615""#));
    assert_eq!(
        serde_json::from_str::<ProbabilityUsage>(&encoded).unwrap(),
        usage
    );
}

#[test]
fn limits_usage_and_pmf_reject_version_unknown_duplicate_missing_and_wrong_types() {
    let pmf = valid_pmf_wire();
    let cases = [
        pmf.replace(r#""schema_version":1"#, r#""schema_version":2"#),
        pmf.replace(r#""schema_version":1"#, r#""schema_version":1,"extra":0"#),
        pmf.replace(r#""schema_version":1,"rows""#, r#""rows""#),
    ];
    assert!(serde_json::from_str::<FinitePmf<i32>>(&cases[0]).is_err());
    assert!(serde_json::from_str::<FinitePmf<i32>>(&cases[1]).is_err());
    assert!(serde_json::from_str::<FinitePmf<i32>>(&cases[2]).is_err());

    let duplicate = pmf.replace(
        r#""schema_version":1"#,
        r#""schema_version":1,"schema_version":1"#,
    );
    assert!(serde_json::from_str::<FinitePmf<i32>>(&duplicate).is_err());
    let missing_usage = pmf.replace(&format!(r#","usage":{}"#, usage_wire(1)), "");
    assert!(serde_json::from_str::<FinitePmf<i32>>(&missing_usage).is_err());

    let limits = serde_json::to_string(&ProbabilityLimits::default()).unwrap();
    let unsupported = limits.replace(r#""schema_version":1"#, r#""schema_version":9"#);
    assert!(serde_json::from_str::<ProbabilityLimits>(&unsupported).is_err());
    let duplicate = limits.replace(
        r#""schema_version":1"#,
        r#""schema_version":1,"schema_version":1"#,
    );
    assert!(serde_json::from_str::<ProbabilityLimits>(&duplicate).is_err());
    let missing = limits.replace(r#""max_distribution_entries":"100000""#, "");
    assert!(serde_json::from_str::<ProbabilityLimits>(&missing).is_err());

    let usage = serde_json::to_string(&ProbabilityUsage::default()).unwrap();
    let unsupported = usage.replace(r#""schema_version":1"#, r#""schema_version":2"#);
    assert!(serde_json::from_str::<ProbabilityUsage>(&unsupported).is_err());
    let unknown = usage.replace(r#""schema_version":1"#, r#""schema_version":1,"other":0"#);
    assert!(serde_json::from_str::<ProbabilityUsage>(&unknown).is_err());
    let missing = usage.replace(r#","elementary_operations":"0""#, "");
    assert!(serde_json::from_str::<ProbabilityUsage>(&missing).is_err());
}

#[test]
fn pmf_rejects_duplicate_unsorted_invalid_mass_and_wrong_total_rows() {
    let cases = [
        // Duplicate and descending outcomes are not repaired by sorting or aggregation.
        valid_pmf_wire().replace(
            r#""rows":[{"outcome":7,"mass":{"numerator":"1","denominator":"2"}}]"#,
            r#""rows":[{"outcome":7,"mass":{"numerator":"1","denominator":"4"}},{"outcome":7,"mass":{"numerator":"1","denominator":"4"}}]"#,
        ),
        valid_pmf_wire().replace(
            r#""rows":[{"outcome":7,"mass":{"numerator":"1","denominator":"2"}}]"#,
            r#""rows":[{"outcome":8,"mass":{"numerator":"1","denominator":"4"}},{"outcome":7,"mass":{"numerator":"1","denominator":"4"}}]"#,
        ),
        valid_pmf_wire().replace(r#""numerator":"1","denominator":"2"}}],"failure_mass""#, r#""numerator":"0","denominator":"1"}}],"failure_mass""#),
        valid_pmf_wire().replace(r#""numerator":"1","denominator":"2"}}],"failure_mass""#, r#""numerator":"-1","denominator":"2"}}],"failure_mass""#),
        valid_pmf_wire().replace(r#""numerator":"1","denominator":"2"}}],"failure_mass""#, r#""numerator":"1","denominator":"0"}}],"failure_mass""#),
        valid_pmf_wire().replace(r#""numerator":"1","denominator":"2"}}],"failure_mass""#, r#""numerator":"2","denominator":"4"}}],"failure_mass""#),
        valid_pmf_wire().replace(r#""failure_mass":{"numerator":"1","denominator":"2""#, r#""failure_mass":{"numerator":"1","denominator":"3""#),
    ];
    for (index, wire) in cases.iter().enumerate() {
        assert!(
            serde_json::from_str::<FinitePmf<i32>>(wire).is_err(),
            "case {index} accepted"
        );
    }
}

#[test]
fn pmf_fraction_component_bit_and_decimal_caps_are_checked_before_construction() {
    let mut overlong = valid_pmf_wire();
    let long_numerator = "1".repeat(19_731);
    overlong = overlong.replace(
        r#""numerator":"1","denominator":"2""#,
        &format!(r#""numerator":"{long_numerator}","denominator":"2""#),
    );
    assert!(serde_json::from_str::<FinitePmf<i32>>(&overlong).is_err());

    let too_wide = BigInt::from(1_u8) << 65_536_usize;
    let raw = valid_pmf_wire().replace(
        r#""numerator":"1","denominator":"2""#,
        &format!(r#""numerator":"{too_wide}","denominator":"2""#),
    );
    assert!(serde_json::from_str::<FinitePmf<i32>>(&raw).is_err());
}

#[test]
fn encoded_usage_is_preserved_but_cannot_authorize_inconsistent_rows() {
    let decoded: FinitePmf<i32> = serde_json::from_str(&valid_pmf_wire()).unwrap();
    assert_eq!(decoded.usage().peak_distribution_entries, 1);
    let inconsistent = valid_pmf_wire().replace(&usage_wire(1), &usage_wire(0));
    assert!(serde_json::from_str::<FinitePmf<i32>>(&inconsistent).is_err());
}
