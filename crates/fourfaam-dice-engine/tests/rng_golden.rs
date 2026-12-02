#[cfg(any(feature = "chacha8", feature = "seed-derivation"))]
use fourfaam_dice_engine::rng::Seed256;

#[cfg(feature = "seed-derivation")]
fn seed_from_hex(hex: &str) -> Seed256 {
    assert_eq!(hex.len(), 64, "a Seed256 vector has 64 hexadecimal digits");
    let mut bytes = [0_u8; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).unwrap();
    }
    Seed256::from_bytes(bytes)
}

#[cfg(feature = "chacha8")]
mod chacha8_vectors {
    use super::*;
    use fourfaam_dice_engine::rng::{ChaCha8Rng, RawU64Rng};

    const HIGH_STREAM: u64 = 0xfedc_ba98_7654_3210;
    const WORD_POSITION_PERIOD: u128 = 1_u128 << 68;

    fn raw_seed() -> Seed256 {
        Seed256::from_bytes(core::array::from_fn(|index| index as u8))
    }

    #[test]
    fn stream_zero_matches_independent_chacha8_words() {
        let expected = [
            0x6aab_126e_8fb2_1540,
            0x3312_c531_7b66_e8d9,
            0x4fd9_b290_2717_8ff7,
            0xcbbe_bcff_d72e_6b32,
            0x3bce_895f_36ad_9eff,
            0xfd90_9d75_bc55_406f,
            0x93df_b0c7_271d_838f,
            0xd656_a238_82ed_b9b3,
        ];
        let mut rng = ChaCha8Rng::with_stream(raw_seed(), 0);
        for word in expected {
            assert_eq!(rng.next_raw_u64(), word);
        }
        assert_eq!(rng.word_position(), 16);
    }

    #[test]
    fn nonzero_high_stream_matches_independent_chacha8_words() {
        let expected = [
            0x930e_5d91_7b82_ba6a,
            0xe4ee_e6e8_a9c5_0b65,
            0xd42f_ca42_9bb3_7e3a,
            0xa74e_a871_039f_0072,
            0x454d_7c98_9eef_dd5b,
            0xc0ae_fea0_1654_87dd,
            0x672b_809f_23a9_d04f,
            0xe76f_cf73_288a_761e,
        ];
        let mut rng = ChaCha8Rng::with_stream(raw_seed(), HIGH_STREAM);
        for word in expected {
            assert_eq!(rng.next_raw_u64(), word);
        }
        assert_eq!(rng.stream_id(), HIGH_STREAM);
        assert_eq!(rng.word_position(), 16);

        let mut repeat = ChaCha8Rng::with_stream(raw_seed(), HIGH_STREAM);
        for word in expected {
            assert_eq!(repeat.next_raw_u64(), word);
        }
    }

    #[test]
    fn restoring_odd_nonzero_position_continues_reference_sequence() {
        let mut snapshot = ChaCha8Rng::with_stream(raw_seed(), HIGH_STREAM).snapshot();
        assert_eq!(snapshot.schema_version, 1);
        assert_eq!(snapshot.rng_version, 1);
        assert_eq!(snapshot.sampling_version, 1);
        assert_eq!(snapshot.seed, raw_seed());
        assert_eq!(snapshot.stream, HIGH_STREAM);
        snapshot.word_position = 37;

        let expected = [
            0xaeda_6cf2_8eb9_e913,
            0x2873_f078_0c0a_9194,
            0x1ad9_c009_8322_7f66,
            0xa573_4d5c_2349_bb9b,
            0x39c5_f2e4_7651_368f,
        ];
        let mut restored = ChaCha8Rng::restore(&snapshot).unwrap();
        assert_eq!(restored.word_position(), 37);
        for word in expected {
            assert_eq!(restored.next_raw_u64(), word);
        }
        assert_eq!(restored.word_position(), 47);
    }

    #[test]
    fn final_counter_block_wraps_and_continues_at_position_zero() {
        let mut snapshot = ChaCha8Rng::with_stream(raw_seed(), HIGH_STREAM).snapshot();
        snapshot.word_position = WORD_POSITION_PERIOD - 2;
        let mut restored = ChaCha8Rng::restore(&snapshot).unwrap();

        assert_eq!(restored.next_raw_u64(), 0x2a04_909c_2843_c974);
        assert_eq!(restored.word_position(), 0);
        assert_eq!(restored.next_raw_u64(), 0x930e_5d91_7b82_ba6a);
        assert_eq!(restored.word_position(), 2);
    }
}

#[cfg(feature = "seed-derivation")]
mod seed_derivation_vectors {
    use super::*;

    #[test]
    fn integer_and_utf8_seed_frames_match_independent_blake3_vectors() {
        assert_eq!(
            Seed256::from_u64(0x0123_4567_89ab_cdef),
            seed_from_hex("cfc2eed5629ddaca37762fb7a5d4f81891d528cb1f8803a5e3e845a6c227ef43")
        );
        assert_eq!(
            Seed256::from_utf8(""),
            seed_from_hex("da60ec283f0bd53fb717add57fe932e8e0b6463bb161e2456a1649895d27459f")
        );
        assert_eq!(
            Seed256::from_utf8("dice\0☃é"),
            seed_from_hex("aed8250c391821a9f624d58ff05b3e96f9149bcd5b9ea2f8ad57ef0bc259a46d")
        );
    }

    #[test]
    fn raw_parent_child_frame_preserves_exact_bytes_and_utf8_length() {
        let raw_parent = Seed256::from_bytes(core::array::from_fn(|index| index as u8));
        assert_eq!(
            raw_parent.derive_child("branch\0雪"),
            seed_from_hex("1efd630968b982f377f8ce776b40e9f7f4b75c95d5a294b800255d5229027abf")
        );
        assert_eq!(
            raw_parent.as_bytes(),
            &core::array::from_fn::<_, 32, _>(|index| index as u8)
        );
    }

    #[test]
    fn hierarchical_children_are_repeatable_and_order_independent() {
        let root = Seed256::from_utf8("campaign-root");
        assert_eq!(
            root,
            seed_from_hex("9e880c3c414a1fb82eae001092a8b625ded5ccf3b423219055fababb8f7a9c7f")
        );

        let town = root.derive_child("town/é\0");
        let combat = root.derive_child("combat");
        let combat_again = root.derive_child("combat");
        let town_again = root.derive_child("town/é\0");
        assert_eq!(combat, combat_again);
        assert_eq!(town, town_again);
        assert_eq!(
            town,
            seed_from_hex("fdcb8426bcf6a3dc189d527195deaae3681b35e164a0cff5b832a0dc2fbf428e")
        );
        assert_eq!(
            combat,
            seed_from_hex("2c95d44167e2afd4d18cb4d9ff1660169d27aae0fbd6aa00616ef8c2df8b2330")
        );

        let encounter_round_1 = town.derive_child("round-1");
        assert_eq!(
            encounter_round_1,
            seed_from_hex("90b55c05df7a2989b1f0bfe59a40d82cadbcafac27105d0e1f354b455e3000c4")
        );
        assert_ne!(encounter_round_1, root.derive_child("round-1"));
        assert_eq!(root, Seed256::from_utf8("campaign-root"));
    }
}
