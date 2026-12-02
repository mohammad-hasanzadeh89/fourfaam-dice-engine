# Phase 2 exact arithmetic and rounding primitives

`fourfaam_dice_engine::exact` is an always-available, reusable module that uses
only `core` and requires neither `std` nor allocation. It is intentionally
independent of FDN's AST and evaluator.

## Public API

Evaluator-facing signatures (all methods below are on `ExactRational`):

```rust
new(numerator: i128, denominator: i128) -> Result<Self, ExactError>
from_parts(numerator: i128, denominator: u128) -> Result<Self, ExactError>
from_integer(value: i128) -> Self
checked_add(self, rhs: Self) -> Result<Self, ExactError>
checked_sub(self, rhs: Self) -> Result<Self, ExactError>
checked_mul(self, rhs: Self) -> Result<Self, ExactError>
checked_div(self, rhs: Self) -> Result<Self, ExactError>
checked_rem(self, rhs: Self) -> Result<Self, ExactError>
unary_plus(self) -> Self
checked_neg(self) -> Result<Self, ExactError>
checked_abs(self) -> Result<Self, ExactError>
floor(self) -> Result<i128, ExactError>
ceil(self) -> Result<i128, ExactError>
trunc(self) -> Result<i128, ExactError>
round(self, config: RoundingConfig) -> Result<i128, ExactError>
clamp(self, lower: Self, upper: Self) -> Result<Self, ExactError>
```

`Ord`/`PartialOrd` provide `min` and `max`; `numerator() -> i128`,
`denominator() -> u128`, and `is_zero() -> bool` are accessors. `RoundingConfig`
contains `mode: RoundingMode`, `convention: RoundingConvention`, and
`minimum_magnitude: Option<u128>`.

`ExactRational::new` accepts a signed denominator; `from_parts` accepts an
unsigned positive denominator. Both reject zero denominators. `from_integer`
is infallible.
- `numerator() -> i128`, `denominator() -> u128`, `is_zero() -> bool` expose the
  canonical value. Zero is `0/1`; every nonzero fraction is reduced and has a
  positive denominator. Every `i128` integer, including `i128::MIN`, is
  representable.
- `checked_add`, `checked_sub`, `checked_mul`, `checked_div`, and `checked_rem`
  return `Result<ExactRational, ExactError>`. Remainder is
  `A - trunc(A / B) * B`, with the sign of `A`; division and remainder reject a
  zero right operand.
- `unary_plus()` is the identity for `+A`. `checked_neg` and `checked_abs` are
  fallible because the positive magnitude of `i128::MIN` is not an `i128`
  numerator. `floor`, `ceil`, and `trunc` return
  exact `i128` results and do not take or apply a rounding minimum.
- `Ord`/`PartialOrd` provide exact overflow-free ordering. `min` and `max` are
  available through `Ord`; `clamp(lower, upper)` returns `ReversedBounds` if
  `lower > upper`.
- `round(RoundingConfig) -> Result<i128, ExactError>` accepts the four
  `RoundingMode` values (`Down`, `Up`, `HalfDown`, `HalfUp`), either
  `RoundingConvention` (`Directional` or `Magnitude`), and an optional
  nonnegative `u128` minimum magnitude.

`RoundingConfig::default()` is generic **Half Up, magnitude convention, no
minimum magnitude**. It is not the 4Faam6 default. Directional Down/Up are
floor/ceiling; directional half ties select the lower/higher integer. Magnitude
rounding rounds the absolute value and restores its sign: Down/Up mean toward /
away from zero, and Half Down/Up ties mean toward / away from zero. The minimum
is applied after rounding only for nonzero input, preserving the original sign;
genuine zero remains zero. Explicit floor, ceiling, and truncation never apply
this minimum. Midpoints are decided by integer remainder comparisons, without
floating point or doubled-value overflow.

## Errors and numeric bounds

`ExactError` distinguishes `DivisionByZero`, `ReversedBounds`, and structured
`Overflow { operation, stage }`. Overflow stages identify a checked `u128`
intermediate, a reduced numerator outside `i128`, a denominator outside
`u128`, or a rounded integer/minimum outside `i128`. A positive denominator may
range through `u128::MAX`, which also permits the magnitude of an
`i128::MIN` signed denominator. The numerator is always restricted to `i128`.

Arithmetic cancels common factors before checked products. Addition/subtraction
and remainder form scaled integer intermediates; if one of these checked
`u128` intermediates overflows, the operation returns `Overflow` even in the
unusual case where a wider-intermediate calculation might later reduce to a
representable final fraction. Reduced output denominator products are checked
as well. This bounded-intermediate behavior is explicit rather than wrapping,
truncating, approximating, or silently clamping. Multiplication and division
cancel cross-factors before multiplication. Ordering does not cross-multiply:
it compares continued-fraction quotients and remainders, so values near the
`i128`/`u128` boundaries remain exactly orderable.

## Test contract

`crates/fourfaam-dice-engine/tests/exact.rs` contains independent fixed-vector
checks for normalization/signs, `i128::MIN`, checked arithmetic and overflow,
continued-fraction ordering, signed rational remainder, explicit integer
rounding, both convention tables and all tie modes, and the post-round minimum
rule. These tests invoke only the public `exact` API and do not depend on FDN.
