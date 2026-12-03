# Phase 8 — exact math through WASM

`engine.calculateExact(calculation)` exposes the checked exact-rational core to
JavaScript. It is stateless: it takes no RNG snapshot and does not roll dice,
calculate probabilities, or provide other game features. The request is one
strict, one-key operation; every rational uses `{ numerator: bigint,
denominator: bigint }`.

| Key | Operands | Operation |
|---|---|---|
| `add` | `left`, `right` | sum |
| `subtract` | `left`, `right` | difference |
| `multiply` | `left`, `right` | product |
| `divide` | `left`, `right` | quotient |
| `remainder` | `left`, `right` | remainder (sign follows the left operand) |
| `negate` | `value` | negation |
| `absolute` | `value` | absolute value |
| `scale` | `value`, `multiplier` (rational) | rational product |
| `scale_percent` | `value`, `percentage` (signed `bigint`) | value × percentage / 100 |

Every input rational must already be reduced, with a positive denominator;
zero is `0n/1n`. Numerators are in the signed i128 range, denominators in
`1..=u128::MAX`, and `scale_percent.percentage` is an i128-range bigint. The
wrapper requires bigint values (not JavaScript Numbers), checks these ranges,
and rejects malformed shapes/types (`TypeError`) or out-of-range values
(`RangeError`) before calling WASM. The exact result is a reduced rational with an i128-range bigint numerator and
a positive denominator no greater than `u128::MAX`; it is not rounded.

The core checks arithmetic and representational intermediates rather than
wrapping, approximating, or silently truncating. Division/remainder by zero
and arithmetic overflow are structured `FourFaamWasmError`s with codes
`division_by_zero` and `arithmetic_overflow`; non-reduced rational operands
report `invalid_rational`. Core arithmetic can overflow even
when a hypothetical wider intermediate might later reduce into range.

Rounding is a separate, optional operation. For example, a caller may round an
unrounded result with its own policy:

```js
const exact = engine.calculateExact({
  scale_percent: {
    value: { numerator: 1n, denominator: 3n },
    percentage: -50n,
  },
}); // { numerator: -1n, denominator: 6n }
const rounded = engine.roundExact(exact, {
  mode: 'half_down',
  convention: 'directional',
});
```

`roundExact(value, config?)` accepts optional, independent rounding options:
`mode` is `down`, `up`, `half_down`, or `half_up`; `convention` is `directional`
or `magnitude`; `minimumMagnitude` is optional bigint in `0..=u128::MAX`,
applied after rounding only for a nonzero input. Omitting the config uses
half-up, magnitude convention, and no minimum. The calculator never applies
those options implicitly; rounding and its possible range errors belong to the
separate `roundExact` call.
