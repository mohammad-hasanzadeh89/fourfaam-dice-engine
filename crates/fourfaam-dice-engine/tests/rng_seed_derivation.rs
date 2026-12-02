#![cfg(feature = "seed-derivation")]

use fourfaam_dice_engine::rng::Seed256;

#[test]
fn integer_string_and_raw_seed_inputs_are_typed_distinctly() {
    let integer = Seed256::from_u64(42);
    let textual = Seed256::from_utf8("42");
    let raw = Seed256::from_bytes([42; 32]);

    assert_ne!(integer, textual);
    assert_ne!(integer, raw);
    assert_ne!(textual, raw);
    assert_eq!(integer, Seed256::from_u64(42));
    assert_eq!(textual, Seed256::from_utf8("42"));
}

#[test]
fn string_seeds_use_exact_utf8_bytes_and_framing() {
    assert_ne!(Seed256::from_utf8(""), Seed256::from_utf8("\0"));
    assert_ne!(Seed256::from_utf8("é"), Seed256::from_utf8("e\u{301}"));
    assert_ne!(Seed256::from_utf8("a"), Seed256::from_utf8("a\0"),);
}

#[test]
fn named_children_are_stateless_order_independent_and_hierarchical() {
    let parent = Seed256::from_utf8("campaign-root");
    let first_a = parent.derive_child("a");
    let first_b = parent.derive_child("b");
    let second_b = parent.derive_child("b");
    let second_a = parent.derive_child("a");

    assert_eq!(first_a, second_a);
    assert_eq!(first_b, second_b);
    assert_ne!(first_a, first_b);
    assert_eq!(parent, Seed256::from_utf8("campaign-root"));

    let grandchild = first_a.derive_child("encounter");
    assert_eq!(
        grandchild,
        parent.derive_child("a").derive_child("encounter")
    );
    assert_ne!(grandchild, parent.derive_child("encounter"));
}

#[test]
fn raw_seed_bytes_round_trip_without_transformation() {
    let bytes = core::array::from_fn(|index| (index as u8).wrapping_mul(7));
    let seed = Seed256::from_bytes(bytes);
    assert_eq!(seed.as_bytes(), &bytes);
    assert_eq!(seed.into_bytes(), bytes);
}
