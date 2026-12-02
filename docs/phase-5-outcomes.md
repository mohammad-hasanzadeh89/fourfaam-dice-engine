# Phase 5 — Outcome tables and effect helpers

Phase 5 adds outcome selection and exact numeric application on top of the
canonical typed 4Faam6 result. It does not resolve a roll, consume randomness,
round automatically, or apply game-specific mitigation.

## Tables and tier perspectives

`fourfaam6::OutcomeTable<T>` contains exactly eight entries, in tier order. Its
array constructor makes cardinality a compile-time shape rather than a runtime
input-validation concern. Payloads need not implement `Copy`; borrowed lookups
are available by `RollerTier`, `TierIndex`, or typed `Outcome`.

`OutcomePercentages::default()` owns two separately stored tables:

- Direct, indexed by final roller tier: `[30, 45, 60, 75, 90, 100, 120, 150]`.
- Harmful saving throw, also indexed by final roller tier:
  `[150, 120, 100, 90, 75, 60, 45, 30]`.

Replace these independently with `set_direct` / `set_saving_throw` or the
`with_direct` / `with_saving_throw` builders. The save table is not computed
through the compatibility inversion; custom save values always use the result's
final `tier_index`.

`FourFaam6Result::table_entry` selects a caller-owned table at the final roller
tier. For an ability consequence table intentionally authored in the effect
perspective, explicitly use `compatibility_effect_entry`; that selects the
existing `compatibility_effect_index` (`9 - final roller tier`). Do not use the
compatibility accessor for direct or save percentages, and do not infer natural
critical status from a selected row. Table helpers leave the result's natural,
initial, final, and trace facts untouched.

## Exact scaling and rounding

`OutcomeTable<i128>::checked_scale_tier` / `checked_scale_index` and the result's
`scale_direct` / `scale_saving_throw` helpers delegate to
`ExactRational::checked_scale_percent`. Scaling is signed, checked, and exact;
the returned value remains fractional. No helper rounds, enforces minimum
magnitude, or applies mitigation.

Rounding is an explicit caller choice. When standard integer effect magnitude
is required, round once at the application-defined stage with
`ExactRational::round(FOURFAAM6_ROUNDING_CONFIG)`. This is Half Up,
magnitude-based rounding with a minimum magnitude of 1 only for nonzero input;
genuine zero remains zero. Effects may also remain fractional when appropriate.

Example:

```rust,ignore
let percentages = OutcomePercentages::default();
let unrounded = result.scale_direct(ExactRational::ONE, &percentages)?;
let integer_magnitude = unrounded.round(FOURFAAM6_ROUNDING_CONFIG)?;
```

The caller owns the chosen table, rounding point, effect direction, mitigation,
status riders, and any handling of arithmetic errors. Tables perform pure
lookups and require no RNG. Tests resolve manually supplied faces through the
same shared standard profile evaluator as ordinary results, then exercise all
eight selected tiers, custom table asymmetry, compatibility rows, exact
fractions, signed percentages, zero, and shifted natural-critical facts.
