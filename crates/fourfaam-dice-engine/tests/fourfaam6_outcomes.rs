#![cfg(feature = "expressions")]

use fourfaam_dice_engine::exact::{ExactRational, FOURFAAM6_ROUNDING_CONFIG};
use fourfaam_dice_engine::fourfaam6::{
    DEFAULT_DIRECT_PERCENTAGES, DEFAULT_SAVING_THROW_PERCENTAGES, FourFaam6Options,
    NaturalCriticalEvent, Outcome, OutcomePercentages, OutcomeTable, RollerTier, standard_profile,
};

const TIERS: [RollerTier; 8] = [
    RollerTier::CriticalFailure,
    RollerTier::NegativeFailure,
    RollerTier::NeutralFailure,
    RollerTier::PositiveFailure,
    RollerTier::NegativeSuccess,
    RollerTier::NeutralSuccess,
    RollerTier::PositiveSuccess,
    RollerTier::CriticalSuccess,
];

#[test]
fn defaults_and_all_final_tiers_select_independent_table_rows() {
    let profile = standard_profile().expect("standard profile builds");
    let percentages = OutcomePercentages::default();
    assert_eq!(percentages.direct().as_array(), &DEFAULT_DIRECT_PERCENTAGES);
    assert_eq!(
        percentages.saving_throw().as_array(),
        &DEFAULT_SAVING_THROW_PERCENTAGES
    );
    assert_eq!(
        DEFAULT_DIRECT_PERCENTAGES,
        [30, 45, 60, 75, 90, 100, 120, 150]
    );
    assert_eq!(
        DEFAULT_SAVING_THROW_PERCENTAGES,
        [150, 120, 100, 90, 75, 60, 45, 30]
    );

    let rows = OutcomeTable::new([
        "one", "two", "three", "four", "five", "six", "seven", "eight",
    ]);
    for (offset, expected_tier) in TIERS.into_iter().enumerate() {
        let requested_tier = i64::try_from(offset + 1).expect("tier fits i64");
        // The shared profile resolves this ordinary tier-4 case before applying
        // the independent shift that selects every final tier, including clamps.
        let shifts = [requested_tier - 4];
        let result = profile
            .resolve(
                [4, 3, 2, 3],
                FourFaam6Options::new(14).with_independent_shifts(&shifts),
            )
            .expect("manual profile resolution succeeds");

        assert_eq!(result.final_roller_tier, expected_tier);
        assert_eq!(result.tier_index.as_usize(), offset);
        assert_eq!(expected_tier.number(), u8::try_from(offset + 1).unwrap());
        assert_eq!(
            *percentages.direct().get_tier(expected_tier),
            DEFAULT_DIRECT_PERCENTAGES[offset]
        );
        assert_eq!(
            *percentages.direct().get_index(result.tier_index),
            DEFAULT_DIRECT_PERCENTAGES[offset]
        );
        assert_eq!(
            result.direct_percentage(&percentages),
            DEFAULT_DIRECT_PERCENTAGES[offset]
        );
        assert_eq!(
            result.saving_throw_percentage(&percentages),
            DEFAULT_SAVING_THROW_PERCENTAGES[offset]
        );
        assert_eq!(
            *result.table_entry(&rows),
            [
                "one", "two", "three", "four", "five", "six", "seven", "eight"
            ][offset]
        );
        assert_eq!(
            *result.compatibility_effect_entry(&rows),
            [
                "eight", "seven", "six", "five", "four", "three", "two", "one"
            ][offset]
        );
        assert_eq!(
            result.compatibility_effect_tier.number(),
            9 - expected_tier.number()
        );
    }
}

#[test]
fn custom_percentages_are_independent_and_save_lookup_is_not_inverted() {
    let profile = standard_profile().expect("standard profile builds");
    let mut percentages = OutcomePercentages::default();
    let custom_direct = OutcomeTable::new([0_i128, 11, 22, 33, 44, 55, 66, 77]);
    percentages.set_direct(custom_direct);

    // Replacing direct leaves every independently stored save row unchanged.
    assert_eq!(
        percentages.direct().as_array(),
        &[0, 11, 22, 33, 44, 55, 66, 77]
    );
    assert_eq!(
        percentages.saving_throw().as_array(),
        &DEFAULT_SAVING_THROW_PERCENTAGES
    );

    let custom_save = OutcomeTable::new([8_i128, 18, 28, 38, 48, 58, 68, 78]);
    percentages.set_saving_throw(custom_save);
    assert_eq!(
        percentages.direct().as_array(),
        &[0, 11, 22, 33, 44, 55, 66, 77]
    );
    assert_eq!(
        percentages.saving_throw().as_array(),
        &[8, 18, 28, 38, 48, 58, 68, 78]
    );

    let result = profile
        .resolve([4, 3, 2, 3], FourFaam6Options::new(14))
        .expect("manual profile resolution succeeds");
    assert_eq!(result.final_roller_tier, RollerTier::PositiveFailure);
    assert_eq!(
        result.compatibility_effect_tier,
        RollerTier::NegativeSuccess
    );
    assert_eq!(result.direct_percentage(&percentages), 33);
    // Index 3 (final roller tier), not compatibility effect index 4.
    assert_eq!(result.saving_throw_percentage(&percentages), 38);

    let zero_save = OutcomePercentages::default()
        .with_saving_throw(OutcomeTable::new([0_i128, 1, 2, 3, 4, 5, 6, 7]));
    assert_eq!(zero_save.direct().as_array(), &DEFAULT_DIRECT_PERCENTAGES);
    assert_eq!(
        zero_save.saving_throw().as_array(),
        &[0, 1, 2, 3, 4, 5, 6, 7]
    );
}

#[test]
fn generic_tables_support_non_copy_payloads_and_typed_outcome_lookup() {
    let profile = standard_profile().expect("standard profile builds");
    let table = OutcomeTable::new(std::array::from_fn(|index| format!("row-{}", index + 1)));
    let result = profile
        .resolve([4, 3, 2, 3], FourFaam6Options::new(14))
        .expect("manual profile resolution succeeds");

    assert_eq!(result.table_entry(&table), "row-4");
    assert_eq!(table.get_tier(RollerTier::PositiveFailure), "row-4");
    assert_eq!(table.get_index(result.tier_index), "row-4");
    assert_eq!(table.get_outcome(Outcome::PositiveFailure), "row-4");
    assert_eq!(result.compatibility_effect_entry(&table), "row-5");
    assert_eq!(table.into_array()[3], "row-4");
}

#[test]
fn exact_scaling_is_unrounded_and_rounding_is_an_explicit_zero_safe_choice() {
    let profile = standard_profile().expect("standard profile builds");
    let percentages = OutcomePercentages::default();

    let critical_failure = profile
        .resolve([1, 1, 1, 2], FourFaam6Options::new(14))
        .expect("manual natural critical resolution succeeds");
    assert_eq!(
        critical_failure.final_roller_tier,
        RollerTier::CriticalFailure
    );
    let fractional = critical_failure
        .scale_direct(ExactRational::ONE, &percentages)
        .expect("30 percent scales exactly");
    assert_eq!(fractional, ExactRational::from_parts(3, 10).unwrap());
    assert_eq!(fractional.round(FOURFAAM6_ROUNDING_CONFIG), Ok(1));

    let positive_failure = profile
        .resolve([4, 3, 2, 3], FourFaam6Options::new(14))
        .expect("manual positive failure resolution succeeds");
    let three_quarters = positive_failure
        .scale_direct(ExactRational::from_integer(10), &percentages)
        .expect("75 percent scales exactly");
    assert_eq!(three_quarters, ExactRational::from_parts(15, 2).unwrap());
    assert_eq!(three_quarters.round(FOURFAAM6_ROUNDING_CONFIG), Ok(8));

    let zero_percentages = OutcomePercentages::default()
        .with_direct(OutcomeTable::new([0_i128, 45, 60, 75, 90, 100, 120, 150]));
    let zero = critical_failure
        .scale_direct(ExactRational::from_integer(10), &zero_percentages)
        .expect("zero percent scales exactly");
    assert_eq!(zero, ExactRational::ZERO);
    assert_eq!(zero.round(FOURFAAM6_ROUNDING_CONFIG), Ok(0));

    let signed_percentages =
        OutcomePercentages::default().with_direct(OutcomeTable::new([-25_i128; 8]));
    let signed = positive_failure
        .scale_direct(ExactRational::from_integer(-6), &signed_percentages)
        .expect("signed percentage scales exactly");
    assert_eq!(signed, ExactRational::from_parts(3, 2).unwrap());

    let save_scaled = positive_failure
        .scale_saving_throw(ExactRational::from_integer(10), &percentages)
        .expect("saving percentage scales exactly");
    assert_eq!(save_scaled, ExactRational::from_integer(9));
}

#[test]
fn final_selection_does_not_replace_natural_critical_facts() {
    let profile = standard_profile().expect("standard profile builds");
    let shifts = [7_i64];
    let result = profile
        .resolve(
            [1, 1, 1, 2],
            FourFaam6Options::new(14).with_independent_shifts(&shifts),
        )
        .expect("shifted natural critical resolves through standard profile");
    let table = OutcomeTable::new([10, 20, 30, 40, 50, 60, 70, 80]);

    assert_eq!(result.matching_face, Some(1));
    assert_eq!(result.initial_tier, RollerTier::CriticalFailure);
    assert_eq!(result.natural_critical_event, NaturalCriticalEvent::Failure);
    assert_eq!(result.final_roller_tier, RollerTier::CriticalSuccess);
    assert!(result.effective_critical_tier);
    assert_eq!(result.table_entry(&table), &80);
    assert_eq!(result.compatibility_effect_entry(&table), &10);
    // Outcome lookup leaves the profile facts intact.
    assert_eq!(result.natural_critical_event, NaturalCriticalEvent::Failure);
    assert_eq!(result.initial_tier, RollerTier::CriticalFailure);
}
