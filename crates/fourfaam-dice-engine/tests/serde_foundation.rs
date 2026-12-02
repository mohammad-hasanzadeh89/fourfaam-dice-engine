#![cfg(feature = "serde")]

use fourfaam_dice_engine::budget::BudgetUsage;
use fourfaam_dice_engine::dice::{
    NumericFaces, NumericFacesRoll, NumericRoll, WeightedFace, WeightedFaces, WeightedRoll,
};
use fourfaam_dice_engine::exact::{
    ExactRational, RoundingConfig, RoundingConvention, RoundingMode,
};
use fourfaam_dice_engine::limits::Limits;
use fourfaam_dice_engine::random;
use fourfaam_dice_engine::rng::{RawU64Rng, Seed256};

#[derive(Debug)]
struct OneRng;

impl RawU64Rng for OneRng {
    fn next_raw_u64(&mut self) -> u64 {
        1
    }
}

#[test]
fn seed_is_an_exact_fixed_length_byte_array() {
    let seed = Seed256::from_bytes(core::array::from_fn(|index| index as u8));
    let encoded = serde_json::to_string(&seed).unwrap();
    assert_eq!(
        encoded,
        format!(
            "[{}]",
            (0_u8..32)
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(",")
        )
    );
    assert_eq!(serde_json::from_str::<Seed256>(&encoded).unwrap(), seed);
    assert!(serde_json::from_str::<Seed256>(&format!("[{}]", vec!["0"; 31].join(","))).is_err());
    assert!(serde_json::from_str::<Seed256>(&format!("[{}]", vec!["0"; 33].join(","))).is_err());
    assert!(
        serde_json::from_str::<Seed256>(&format!("[{},{}]", vec!["0"; 31].join(","), "256"))
            .is_err()
    );
}

#[test]
fn exact_rational_round_trips_wide_endpoints_and_rejects_noncanonical_parts() {
    let minimum = ExactRational::from_parts(i128::MIN, u128::MAX).unwrap();
    let maximum = ExactRational::from_parts(i128::MAX, u128::MAX).unwrap();
    for value in [ExactRational::ZERO, minimum, maximum] {
        let encoded = serde_json::to_string(&value).unwrap();
        assert_eq!(
            serde_json::from_str::<ExactRational>(&encoded).unwrap(),
            value
        );
        assert_eq!(
            serde_json::from_value::<ExactRational>(serde_json::to_value(value).unwrap()).unwrap(),
            value
        );
    }

    let minimum_text = format!(
        r#"{{"numerator":"{}","denominator":"{}"}}"#,
        i128::MIN,
        u128::MAX
    );
    assert_eq!(serde_json::to_string(&minimum).unwrap(), minimum_text);
    let minimum_value = serde_json::to_value(minimum).unwrap();
    assert_eq!(minimum_value["numerator"], i128::MIN.to_string());
    assert_eq!(minimum_value["denominator"], u128::MAX.to_string());

    let maximum_value = serde_json::to_value(maximum).unwrap();
    assert_eq!(maximum_value["numerator"], i128::MAX.to_string());
    assert_eq!(maximum_value["denominator"], u128::MAX.to_string());

    for malformed in [
        r#"{"numerator":"1","denominator":"0"}"#,
        r#"{"numerator":"2","denominator":"4"}"#,
        r#"{"numerator":"0","denominator":"2"}"#,
        r#"{"numerator":"-0","denominator":"1"}"#,
        r#"{"numerator":"00","denominator":"1"}"#,
        r#"{"numerator":"+1","denominator":"1"}"#,
        r#"{"numerator":"-01","denominator":"1"}"#,
        r#"{"numerator":"170141183460469231731687303715884105728","denominator":"1"}"#,
        r#"{"numerator":"1","denominator":"340282366920938463463374607431768211456"}"#,
        r#"{"numerator":1,"denominator":"1"}"#,
        r#"{"numerator":"1","denominator":"1","extra":0}"#,
    ] {
        assert!(
            serde_json::from_str::<ExactRational>(malformed).is_err(),
            "{malformed}"
        );
    }
}

#[test]
fn rounding_and_policy_models_round_trip() {
    let rounding = RoundingConfig {
        mode: RoundingMode::HalfDown,
        convention: RoundingConvention::Directional,
        minimum_magnitude: Some(u128::MAX),
    };
    let rounding_value = serde_json::to_value(rounding).unwrap();
    assert_eq!(rounding_value["minimum_magnitude"], u128::MAX.to_string());
    assert_eq!(
        serde_json::from_value::<RoundingConfig>(rounding_value).unwrap(),
        rounding
    );
    assert_eq!(
        serde_json::from_str::<RoundingConfig>(&serde_json::to_string(&rounding).unwrap()).unwrap(),
        rounding
    );
    let no_minimum = RoundingConfig::default();
    let no_minimum_value = serde_json::to_value(no_minimum).unwrap();
    assert!(no_minimum_value["minimum_magnitude"].is_null());
    assert_eq!(
        serde_json::from_value::<RoundingConfig>(no_minimum_value).unwrap(),
        no_minimum
    );
    for malformed in ["-0", "00", "+1", "340282366920938463463374607431768211456"] {
        let mut value = serde_json::to_value(no_minimum).unwrap();
        value["minimum_magnitude"] = serde_json::Value::String(malformed.to_owned());
        assert!(
            serde_json::from_value::<RoundingConfig>(value).is_err(),
            "{malformed}"
        );
    }

    for limits in [
        Limits::default(),
        Limits::unlimited(),
        Limits {
            max_work_units: Some(0),
            max_logical_draws: Some(7),
            max_raw_rng_calls: None,
            max_die_sides: Some(u64::MAX),
            max_face_list_len: Some(42),
        },
    ] {
        assert_eq!(
            serde_json::from_str::<Limits>(&serde_json::to_string(&limits).unwrap()).unwrap(),
            limits
        );
    }
    let unlimited_limits = Limits::unlimited();
    let unlimited_value = serde_json::to_value(unlimited_limits).unwrap();
    let cap_fields = [
        "max_work_units",
        "max_logical_draws",
        "max_raw_rng_calls",
        "max_die_sides",
        "max_face_list_len",
    ];
    for field in cap_fields {
        assert!(unlimited_value[field].is_null(), "{field}");
        let mut missing = unlimited_value.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<Limits>(missing).is_err(),
            "omitted Limits.{field} was accepted"
        );
    }
    assert_eq!(
        serde_json::from_value::<Limits>(unlimited_value).unwrap(),
        unlimited_limits
    );
    let usage = BudgetUsage {
        work_units: u64::MAX,
        logical_draws: 17,
        raw_rng_calls: 19,
    };
    assert_eq!(
        serde_json::from_str::<BudgetUsage>(&serde_json::to_string(&usage).unwrap()).unwrap(),
        usage
    );
}

#[test]
fn dice_definitions_and_roll_traces_round_trip_reconstructing_cached_totals() {
    let faces = NumericFaces::new(vec![-5, 0, 9, -5], Limits::unlimited()).unwrap();
    let decoded_faces: NumericFaces =
        serde_json::from_str(&serde_json::to_string(&faces).unwrap()).unwrap();
    assert_eq!(decoded_faces, faces);

    let mut rng = OneRng;
    let numeric: NumericRoll = fourfaam_dice_engine::dice::roll_dice(&mut rng, 3, 6).unwrap();
    let numeric_decoded: NumericRoll =
        serde_json::from_str(&serde_json::to_string(&numeric).unwrap()).unwrap();
    assert_eq!(numeric_decoded, numeric);
    assert_eq!(numeric_decoded.values(), [1, 1, 1]);
    assert_eq!(numeric_decoded.total(), 3);

    let custom_roll: NumericFacesRoll =
        fourfaam_dice_engine::dice::roll_numeric_faces(&mut rng, 2, &faces).unwrap();
    let custom_decoded: NumericFacesRoll =
        serde_json::from_str(&serde_json::to_string(&custom_roll).unwrap()).unwrap();
    assert_eq!(custom_decoded, custom_roll);
    assert_eq!(custom_decoded.face_indices(), [0, 0]);
    assert_eq!(custom_decoded.values(), [-5, -5]);
    assert_eq!(custom_decoded.total(), -10);

    let weighted = WeightedFaces::new(
        vec![
            WeightedFace::new(String::from("red"), 2).unwrap(),
            WeightedFace::new(String::from("青"), 3).unwrap(),
        ],
        Limits::unlimited(),
    )
    .unwrap();
    let weighted_decoded: WeightedFaces<String> =
        serde_json::from_str(&serde_json::to_string(&weighted).unwrap()).unwrap();
    assert_eq!(weighted_decoded, weighted);
    assert_eq!(weighted_decoded.total_weight(), 5);

    let weighted_roll: WeightedRoll = random::roll_weighted(&mut rng, 2, &weighted).unwrap();
    let weighted_roll_decoded: WeightedRoll =
        serde_json::from_str(&serde_json::to_string(&weighted_roll).unwrap()).unwrap();
    assert_eq!(weighted_roll_decoded, weighted_roll);
    assert_eq!(weighted_roll_decoded.face_indices(), [0, 0]);
    assert_eq!(
        weighted_roll_decoded.face_at(&weighted_decoded, 1).unwrap(),
        "red"
    );
}

#[test]
fn invalid_dice_definitions_and_roll_invariants_are_rejected() {
    assert!(serde_json::from_str::<NumericFaces>(r#"{"values":[]}"#).is_err());
    assert!(serde_json::from_str::<NumericRoll>(r#"{"sides":0,"values":[1]}"#).is_err());
    assert!(serde_json::from_str::<NumericRoll>(r#"{"sides":6,"values":[]}"#).is_err());
    assert!(serde_json::from_str::<NumericRoll>(r#"{"sides":6,"values":[0]}"#).is_err());
    assert!(serde_json::from_str::<NumericRoll>(r#"{"sides":6,"values":[7]}"#).is_err());
    assert!(
        serde_json::from_str::<NumericFacesRoll>(r#"{"face_indices":[0],"values":[1,2]}"#).is_err()
    );
    assert!(serde_json::from_str::<WeightedFace<String>>(r#"{"value":"x","weight":0}"#).is_err());
    assert!(serde_json::from_str::<WeightedFaces<String>>(r#"{"faces":[]}"#).is_err());
    assert!(
        serde_json::from_str::<WeightedFaces<String>>(
            r#"{"faces":[{"value":"a","weight":18446744073709551615},{"value":"b","weight":1}]}"#
        )
        .is_err()
    );
    assert!(serde_json::from_str::<WeightedRoll>(r#"{"face_indices":[]}"#).is_err());
    assert!(serde_json::from_str::<WeightedRoll>(r#"{"face_indices":[100000]}"#).is_err());
}

#[test]
fn bounded_wire_collections_accept_the_cap_and_reject_larger_data() {
    let at_cap = vec!["0"; fourfaam_dice_engine::serialization::MAX_SERDE_FACE_ENTRIES].join(",");
    let decoded: NumericFaces =
        serde_json::from_str(&format!(r#"{{"values":[{at_cap}]}}"#)).unwrap();
    assert_eq!(
        decoded.len(),
        fourfaam_dice_engine::serialization::MAX_SERDE_FACE_ENTRIES
    );

    let over_cap =
        vec!["0"; fourfaam_dice_engine::serialization::MAX_SERDE_FACE_ENTRIES + 1].join(",");
    assert!(
        serde_json::from_str::<NumericFaces>(&format!(r#"{{"values":[{over_cap}]}}"#)).is_err()
    );

    let oversized = NumericFaces::new(
        vec![0; fourfaam_dice_engine::serialization::MAX_SERDE_FACE_ENTRIES + 1],
        Limits::unlimited(),
    )
    .unwrap();
    assert!(serde_json::to_string(&oversized).is_err());
}

#[cfg(feature = "chacha8")]
mod snapshots {
    use super::*;
    use fourfaam_dice_engine::rng::{ChaCha8Rng, RngSnapshot, SnapshotError};
    use fourfaam_dice_engine::version::{
        DICE_SAMPLING_VERSION, RNG_CONTRACT_VERSION, SNAPSHOT_SCHEMA_VERSION,
    };

    #[test]
    fn snapshot_restores_heterogeneous_continuation_and_maximum_independent_stream() {
        let seed = Seed256::from_bytes(core::array::from_fn(|index| (index * 7) as u8));
        let mut rng = ChaCha8Rng::with_stream(seed, u64::MAX);
        let _ = rng.next_raw_u64();
        let mut limits = Limits::unlimited();
        limits.max_face_list_len = Some(8);
        let custom = NumericFaces::new(vec![-3, 0, 11], limits).unwrap();
        let _custom_roll =
            fourfaam_dice_engine::dice::roll_numeric_faces(&mut rng, 3, &custom).unwrap();
        let weighted = WeightedFaces::new(
            vec![
                WeightedFace::new("low", 1).unwrap(),
                WeightedFace::new("high", 4).unwrap(),
            ],
            limits,
        )
        .unwrap();
        let _weighted_roll = random::roll_weighted(&mut rng, 4, &weighted).unwrap();
        let _standard_roll = fourfaam_dice_engine::dice::roll_dice(&mut rng, 5, 17).unwrap();

        let snapshot = rng.snapshot();
        assert_eq!(snapshot.schema_version, SNAPSHOT_SCHEMA_VERSION);
        assert_eq!(snapshot.rng_version, RNG_CONTRACT_VERSION);
        assert_eq!(snapshot.sampling_version, DICE_SAMPLING_VERSION);
        assert_eq!(snapshot.stream, u64::MAX);
        assert!(snapshot.word_position > 0);
        let encoded = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(encoded["stream"], u64::MAX.to_string());
        assert_eq!(encoded["word_position"], snapshot.word_position.to_string());
        let decoded: RngSnapshot = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, snapshot);

        let expected = (0..32).map(|_| rng.next_raw_u64()).collect::<Vec<_>>();
        let mut restored = ChaCha8Rng::restore(&decoded).unwrap();
        let actual = (0..32).map(|_| restored.next_raw_u64()).collect::<Vec<_>>();
        assert_eq!(actual, expected);

        let mut other_stream = ChaCha8Rng::with_stream(seed, u64::MAX - 1);
        let mut original_stream = ChaCha8Rng::with_stream(seed, u64::MAX);
        assert_ne!(other_stream.next_raw_u64(), original_stream.next_raw_u64());
    }

    #[test]
    fn maximum_valid_word_position_round_trips_and_restores() {
        let snapshot = RngSnapshot {
            schema_version: SNAPSHOT_SCHEMA_VERSION,
            rng_version: RNG_CONTRACT_VERSION,
            sampling_version: DICE_SAMPLING_VERSION,
            seed: Seed256::from_bytes([0xA5; 32]),
            stream: u64::MAX,
            word_position: (1_u128 << 68) - 1,
        };
        let encoded = serde_json::to_string(&snapshot).unwrap();
        assert!(encoded.contains(&format!("\"word_position\":\"{}\"", snapshot.word_position)));
        let decoded: RngSnapshot = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, snapshot);
        let mut restored = ChaCha8Rng::restore(&decoded).unwrap();
        assert_eq!(restored.snapshot(), decoded);
        let _ = restored.next_raw_u64();
        assert_eq!(restored.word_position(), 1);
    }

    #[test]
    fn unsupported_versions_and_impossible_positions_are_explicit_errors() {
        let valid = RngSnapshot {
            schema_version: SNAPSHOT_SCHEMA_VERSION,
            rng_version: RNG_CONTRACT_VERSION,
            sampling_version: DICE_SAMPLING_VERSION,
            seed: Seed256::from_bytes([7; 32]),
            stream: 9,
            word_position: 0,
        };
        let mut schema = valid.clone();
        schema.schema_version = u16::MAX;
        assert!(matches!(
            ChaCha8Rng::restore(&schema),
            Err(SnapshotError::UnsupportedSchemaVersion {
                found: u16::MAX,
                supported: SNAPSHOT_SCHEMA_VERSION,
            })
        ));
        let mut rng = valid.clone();
        rng.rng_version = u16::MAX;
        assert!(matches!(
            ChaCha8Rng::restore(&rng),
            Err(SnapshotError::UnsupportedRngVersion { .. })
        ));
        let mut sampling = valid.clone();
        sampling.sampling_version = u16::MAX;
        assert!(matches!(
            ChaCha8Rng::restore(&sampling),
            Err(SnapshotError::UnsupportedSamplingVersion { .. })
        ));
        let mut position = valid.clone();
        position.word_position = 1_u128 << 68;
        assert!(matches!(
            ChaCha8Rng::restore(&position),
            Err(SnapshotError::InvalidWordPosition { .. })
        ));

        for (field, bad) in [
            ("schema_version", serde_json::json!(u16::MAX)),
            ("rng_version", serde_json::json!(u16::MAX)),
            ("sampling_version", serde_json::json!(u16::MAX)),
            (
                "word_position",
                serde_json::json!((1_u128 << 68).to_string()),
            ),
        ] {
            let mut value = serde_json::to_value(&valid).unwrap();
            value[field] = bad;
            assert!(
                serde_json::from_value::<RngSnapshot>(value).is_err(),
                "{field}"
            );
        }
        for malformed in ["00", "-1", "+1", "1.0", "295147905179352825856"] {
            let mut value = serde_json::to_value(&valid).unwrap();
            value["word_position"] = serde_json::Value::String(malformed.to_owned());
            assert!(
                serde_json::from_value::<RngSnapshot>(value).is_err(),
                "{malformed}"
            );
        }
        let mut value = serde_json::to_value(&valid).unwrap();
        value["stream"] = serde_json::Value::Number(u64::MAX.into());
        assert!(serde_json::from_value::<RngSnapshot>(value).is_err());
    }
}
