# Phase 9 — Analytic infinite probability slice (P09-D)

P09-D adds exact scalar queries for one ordinary standard die that explodes on
its maximum face. It implements the initial supported infinite-support case in
technical spec v3 §§8 and 16.8–16.9. The die is mathematical analysis only: it
does not consume RNG state or runtime draw budget, and it does not truncate an
infinite tail into a finite PMF.

## Public API

With the optional `probability` feature enabled, the API is
`fourfaam_dice_engine::probability::ExplodingStandardDie`:

```rust
use fourfaam_dice_engine::{ExactProbability, ProbabilityControl, ProbabilityLimits};
use fourfaam_dice_engine::probability::ExplodingStandardDie;

let die = ExplodingStandardDie::new(6)?;
assert_eq!(die.sides(), 6);
assert_eq!(die.range(), (1, None)); // no finite maximum
assert_eq!(
    die.probability_of(17, ProbabilityLimits::default(), ProbabilityControl::new())?,
    ExactProbability::new(1.into(), 216.into()),
);
assert_eq!(
    die.expectation(ProbabilityLimits::default(), ProbabilityControl::new())?,
    ExactProbability::new(21.into(), 5.into()),
);
# Ok::<(), fourfaam_dice_engine::ProbabilityError>(())
```

`new(sides)` rejects `sides <= 1`; `sides()` is an immutable accessor, and
`range()` returns `(minimum, optional maximum)`, with `(1, None)` denoting an
unbounded upper range. The range endpoints do not imply contiguous support:
positive multiples of the side count have zero point mass.

The three analytical queries are:

```rust,ignore
probability_of(outcome: u128, limits, control) -> Result<ExactProbability, ProbabilityError>
cumulative_probability(at_most: u128, limits, control) -> Result<ExactProbability, ProbabilityError>
expectation(limits, control) -> Result<ExactProbability, ProbabilityError>
```

Every query constructs one fresh shared `ProbabilityTracker` and returns either
a complete exact rational or a structured error. There is no public complete
PMF for this infinite distribution. The standalone solver has no universal
finite-distribution path, approximation, sampling, or RNG integration; the
narrow validated FDN linkage is documented below.

## Exact mathematics

For `Y = sides`, write a nonnegative integer as `x = kY + r`, with
`0 <= r < Y`. The first roll is uniform on `1..=Y`; each further roll is made
only after a maximum and adds `Y`. Therefore:

- `P(x) = 0` when `r == 0`;
- `P(x) = 1 / Y^(k+1)` otherwise;
- for `x = kY`, the inclusive CDF is `1 - 1/Y^k` (with `CDF(0) = 0`);
- for `r > 0`, `CDF(x) = 1 - (Y-r)/Y^(k+1)`;
- `E[X] = Y(Y+1)/(2(Y-1))`.

The CDF uses the reduced tail form at multiples of `Y` instead of forming and
then cancelling an unnecessary factor of `Y`. The expectation uses checked
`u128` products before conversion to arbitrary-precision integers and canonical
rational reduction. Results are exact, including support holes; no finite
cutoff or tail-mass redistribution occurs.

## Budgets, work and large queries

The public `ProbabilityLimits` defaults remain the provisional §8 values: up
to 65,536 bits per numerator/denominator, 10,000,000 elementary work units,
and 64 MiB estimated working memory. Policy caps are independent and may be
disabled, but checked representability and counter arithmetic remain active.

For this scalar analytic solver:

| Resource | Accounting |
|---|---|
| `IntegerBits` | Checks the power bound before exponentiation, checked intermediate and final integer widths, expectation operands, and rational operands/results. The integer-only upper bound for `Y^e` is `e * bit_length(Y)`. It avoids floating-point logarithms and may conservatively exceed the actual power width. A configured bit cap can therefore reject an operation whose reduced final fraction might fit. For bounds wider than the public `u64` attempted-value field, the reported attempted count saturates at `u64::MAX`; no narrowing cast is used. |
| `ElementaryOperations` | BigInt multiplication charges the product of the operand bit widths before allocation/work; cumulative-tail subtraction charges its bit width; rational normalization charges the numerator-width/denominator-width product; the checked fixed-width expectation arithmetic charges one unit per operation. These are deterministic engine work units, not CPU instructions. |
| `EstimatedMemoryBytes` | Before power construction, multiplication, subtraction and rational normalization, the engine preflights conservative inline/payload estimates for live integers, outputs and scratch. BigInt library-internal allocations are not fallible through its public API and cannot be measured exactly; estimates are policy accounting, not an allocator or process-wide hard cap. |
| `DistributionEntries`, `IntermediateStates` | Not applicable: these scalar queries do not construct support rows, intermediate outcome states, or a finite PMF. |
| Deadline and cancellation | A supplied monotonic clock is checked at tracker checkpoints. Progress/cancellation checkpoints occur inside binary exponentiation, before each BigInt multiplication, as well as around scalar/result work. Controls are cooperative and synchronous. |

Power exponents remain `u128` throughout; they are never blindly cast to
`usize` or `u32`. Bit bounds, memory estimates, and per-multiplication work
are checked before the corresponding potentially large arithmetic. Thus
`u128::MAX` query arguments fail quickly under default limits instead of
attempting impossible powers. `u64::MAX` sides remain usable for small
queries and expectation. With caps set to `None`, the caller explicitly
accepts potentially very large, representable BigInt work and allocation risk;
there is no additional undocumented workload cutoff. BigInt's allocator
failure behavior is controlled by the dependency and cannot be converted into
an engine `AllocationFailed` for scalar limb allocations.

Canonical zero results follow the same result-budget contract: they check the
zero numerator (0 bits) and canonical denominator (1 bit), charge one elementary
operation for minimal canonical-rational work, and preflight the exact rational
output-storage estimate before constructing the result.

Callbacks run synchronously in the calling thread. On bare synchronous WASM,
a main-thread message cannot service cancellation until the call yields; an
application requiring responsive cancellation must arrange its own worker or
other host mechanism. This implementation supplies no worker, async runtime,
WASM bindings, or browser-runtime support claim.

## Validation and scope

The independent integration references cover `1d6!` point masses at 4, 9,
and 17; the support hole at 6; expectation `21/5`; inclusive CDF prefixes at
0, 5, 6, and 7 from an independently listed prefix; d2 geometric masses and
expectation; a denominator above 128 bits; invalid side counts; `u64::MAX`
sides; huge `u128` queries; independent bit/work/memory caps; cancellation;
and deadline behavior.

This slice supports only one standard die exploding on its maximum for more
than one side. It does not implement a finite distribution for the infinite
die, bounded explosions, arbitrary trigger faces, multiple exploding dice,
compositions, approximate probability, or probability bindings.

## P09-E2D3: validated FDN linkage

With both `probability` and `expressions` enabled,
`ExplodingStandardDie::from_expression(&Expression, ExpressionLimits)` links
the validated FDN shape `1dY!` to this same analytic distribution. It first
revalidates the complete canonical AST under the supplied expression limits;
validation failures, including resource-limit failures, take precedence over
shape classification. The constructor then performs constant-time shape
classification: only a one-node expression containing one standard die with
count one and exactly one unbounded `Explode` modifier is accepted. The
condition must be omitted (the FDN maximum-face default) or select exactly the
maximum physical face. For `Y > 1`, accepted explicit comparisons include
`=Y`, `>=Y`, and `>Y-1`; for `Y=2`, `!=1` is also equivalent. Comparison
recognition uses the full `u64` side count without face enumeration or narrowing.

A bounded explosion, any other modifier or face variant, a pool count other
than one, multiple explosion stages, or any scalar composition is returned as
`Unsupported { capability: "analytical FDN exploding die", .. }` after AST
validation. This is intentionally not general expression simplification: even
an unreachable or otherwise equivalent nonmaximum trigger is unsupported.
Canonical FDN validation rejects a provably nonterminating unbounded trigger
(such as `1d1!`) before this shape check. Safe builders, parsing, and AST
deserialization cannot produce an invalid expression for a constructor caller.

The returned type owns no FDN expression and adds no second solver: its existing
point-mass, CDF, expectation, and range methods provide the results. The
constructor accepts only `ExpressionLimits`; each subsequent analytic query
continues to own its own `ProbabilityLimits` and `ProbabilityControl`. Those
mathematical queries describe infinite support independently of finite runtime
draw limits and never produce a finite PMF or consume RNG state. In particular,
`finite_expression` remains unchanged and continues to reject `1dY!` because a
finite PMF cannot represent its infinite support. Focused integration coverage
is in `tests/probability_fdn_infinite.rs`.
