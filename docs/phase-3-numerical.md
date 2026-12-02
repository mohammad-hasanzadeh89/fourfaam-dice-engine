# Phase 3 numerical utilities

The always-available `fourfaam_dice_engine::exact` module supplies bounded,
checked rational arithmetic and exact integer rounding without floating point.
The rational representation stores a reduced `i128` numerator and a positive
`u128` denominator. Intermediate bounds and structured errors are described in
[`phase-2-exact.md`](phase-2-exact.md); Phase 3 extends that accepted API rather
than replacing its arithmetic or rounding implementation.

## Exact scaling

`ExactRational::checked_mul` is the checked exact multiplier operation.
`ExactRational::checked_scale(multiplier)` is its named scaling form, and
`ExactRational::checked_scale_percent(percentage: i128)` scales by a signed
integer percentage, where 100 means 100%. For example:

```rust
use fourfaam_dice_engine::exact::ExactRational;

let base = ExactRational::from_integer(10);
let unrounded = base.checked_scale_percent(75)?;
assert_eq!(unrounded.to_string(), "15/2");
```

Both scaling methods return an `ExactRational` and never quantize. Percentages
are reduced as an exact ratio before using the existing checked multiplication;
negative percentages are supported as general numerical scaling, not as a
special effect rule. Zero remains zero, cancellation is performed by the
existing multiplier, and overflow reports the existing `ExactError` operation
and stage. Arithmetic is bounded by the rational's `i128`/`u128` representation
and checked intermediate products; it does not approximate values that exceed
those bounds.

Callers can chain scaling methods while retaining each fractional result, then
round once at the stage where an integer is needed. No scaling method applies
4Faam6 rules, mitigation, or any effect logic.

## Rounding policies

`ExactRational::round(RoundingConfig)` is the single rounding implementation.
It supports Down, Up, Half Down and Half Up under both directional and
magnitude conventions. `RoundingConfig::default()` remains the generic FDN
policy: Half Up, magnitude convention, and no minimum. In particular, generic
`round(1/10)` returns zero.

`FOURFAAM6_ROUNDING_CONFIG` is the separate, explicit standard 4Faam6 effect
policy: Half Up, magnitude convention, with minimum magnitude one for nonzero
inputs. Genuine zero remains zero. For example, applying it to exact 3/10
returns 1; it does not change the stored rational before `round` is requested.
The caller selects this policy at the integer-quantization point. FDN itself
continues to use the generic default unless its `EvaluationConfig.rounding` is
explicitly set to this constant.

## Verification

`tests/numerical.rs` adds independently specified conventional rounding
vectors, including ties and both signs; zero and minimum behavior; integer
rounding overflow; the functional 4Faam6 effect examples; 30%, 75%, 150%, zero,
negative and custom percentages; signed integer endpoints and structured
scaling overflow; a chained-fraction case that fails if an intermediate is
quantized; and FDN checks comparing the generic default with the explicit
4Faam6 configuration. Existing `tests/exact.rs` Phase 2 checks remain intact.
