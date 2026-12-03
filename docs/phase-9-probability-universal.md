# Phase 9 — Universal finite probability slice (P09-C)

The optional `probability` feature now provides exact finite distributions for
standard dice, signed numeric faces, weighted numeric faces, and one draw over
weighted physical face positions. These functions model ideal independent draws
mathematically. They do not use RNG state, runtime draw budgets, or a runtime
roll engine; policy limits below are probability-analysis limits only.

## Public API

```rust
use fourfaam_dice_engine::probability::{
    standard_dice, BigInt, ExactProbability, ProbabilityControl, ProbabilityLimits,
};

let pmf = standard_dice(
    2,
    6,
    ProbabilityLimits::default(),
    ProbabilityControl::new(),
)?;
assert_eq!(
    pmf.mass_of(&7),
    Some(&ExactProbability::new(BigInt::from(1), BigInt::from(6)))
);
# Ok::<(), fourfaam_dice_engine::ProbabilityError>(())
```

The module-level functions are:

```rust,ignore
standard_dice(count: u64, sides: u64, limits, control)
    -> Result<FinitePmf<u128>, ProbabilityError>
numeric_faces(count: u64, faces: &NumericFaces, limits, control)
    -> Result<FinitePmf<i128>, ProbabilityError>
weighted_numeric_dice(count: u64, faces: &WeightedFaces<i64>, limits, control)
    -> Result<FinitePmf<i128>, ProbabilityError>
weighted_face_positions<T>(faces: &WeightedFaces<T>, limits, control)
    -> Result<FinitePmf<usize>, ProbabilityError>
```

`limits` is a `ProbabilityLimits` value and `control` is a
`ProbabilityControl<'_>`. Standard sides and all die counts must be positive.
`NumericFaces` and `WeightedFaces` are already-validated, nonempty runtime
face lists. Their numeric domains match the universal roll layer: standard sums
are `u128`, signed custom/weighted sums are `i128`. Checked endpoint and
convolution arithmetic returns `ArithmeticOverflow` instead of wrapping.

All successful results have an explicit zero `failure_mass`; universal dice
have no mathematical failure outcomes. Invalid input, configured resource
exhaustion, cancellation, timeout, arithmetic preflight, and allocation errors
are returned as `Err`, never encoded as probability mass. No partial PMF is
returned. Exact fractions are exposed through `FinitePmf::rows`, `mass_of`,
and `failure_mass`; there is no float conversion or implicit renormalization.

`numeric_faces` adds the equal mass of repeated physical numeric faces to the
same numeric result. `weighted_numeric_dice` adds the exact integer weights of
slots with the same signed value before convolution. In contrast,
`weighted_face_positions` returns one row per physical slot (`0..faces.len()`);
equal payloads do not collapse. It borrows no payload in its result, imposes
no `Clone` or callback bound on `T`, and lets the caller map a returned slot's
mass to a symbolic payload.

## Exact algorithm

Each one-die distribution is represented internally as a sorted vector of
`(outcome, positive BigInt weight)` rows. A probability is the row's integer
weight divided by the sum of all weights. Standard faces have unit weight;
equal numeric faces are aggregated by summing their slot weights; weighted
numeric faces begin with their supplied positive `u64` weights. The solver
convolves the current aggregated support with one die's support for each later
draw. It does not enumerate ordered roll histories and it does not calculate
with floating point.

For one convolution, it preflights the Cartesian pair count, reserves one
candidate vector, emits each checked outcome sum and BigInt weight product,
sorts the vector in place by outcome, and combines duplicate outcomes by exact
integer addition. The old support layer is dropped once its pairs have been
consumed; an oversized candidate allocation is compacted into a smaller next
frontier when the accounted temporary memory permits. The one-die weighted
support remains live while later layers are built. At the end, coefficients are
summed for a common exact denominator and passed as raw exact rationals to the
shared `FinitePmf` builder. That builder uses the *same* operation-local
tracker for normalization, row aggregation, total-mass validation, progress,
cancellation, timeout, and all resource counters; it does not renew or reset a
budget with `FinitePmf::try_new`.

For a one-outcome one-die distribution, checked endpoint scaling returns a
single unit-mass row directly. This handles huge counts in constant convolution
space (after processing the supplied face list); for example, `u64::MAX` d1 is
supported without iterating once per die. For non-deterministic distributions,
the solver charges the minimum number of additional die layers before cloning
or entering the loop. A count that cannot fit configured work budgets therefore
fails before a potentially enormous solve. Huge support sizes are preflighted
against entry/state limits, checked `usize` conversion, and estimated memory
before allocating face/support vectors. Exact support growth can still exhaust
any configured cap; there is no approximation, truncation, or cutoff.

The coefficient representation also avoids repeated rational cross-products
inside convolution. Its final integers and common denominator remain arbitrary
precision and are checked against the configured per-integer bit limit. The
130d2 minimum tail, for instance, is retained exactly as `1 / 2^130`, rather
than being rounded or lost to a fixed-width counter.

## Budgets, progress, and estimated memory

The provisional defaults are those in technical spec v3 §8. Every cap can be
configured independently or disabled with `None`; disabling policy caps does
not disable checked counters, arithmetic, `usize` conversions, or fallible
engine-owned vector reservations. For this slice, the resource accounting is:

| Resource | Universal-solver accounting |
|---|---|
| `DistributionEntries` | Peak distinct positive outcomes in one-die/aggregated convolution support and the final PMF. Repeated numeric values are counted after aggregation. |
| `IntermediateStates` | Peak raw face rows admitted, Cartesian convolution candidates before duplicate aggregation, or raw PMF rows admitted during final publication. |
| `ElementaryOperations` | Charged input/face rows, sorted-key comparisons, candidate weight products, duplicate-weight sums, denominator sums, PMF normalization/addition/sort/validation operations, and a lower-bound charge for later die layers. These are deterministic engine work units, not CPU instructions. |
| `IntegerBits` | Actual stored/input numerator or denominator widths and checked coefficient/product/sum widths; conservative upper widths also guide scratch-memory preflight. Each input `u64` weight is checked at its actual bit width before conversion to `BigInt`. |
| `EstimatedMemoryBytes` | Simultaneously live vector capacities and estimated BigInt/rational payloads: current and one-die layers, candidate rows, compaction buffers when present, denominator copies, PMF-builder raw/aggregated rows and known arithmetic scratch. Sorting is allocation-free and has no separate scratch estimate. |

Before large vector allocations, the solver checks candidate counts, estimated
inline capacity, and maximum coefficient payloads. Before BigInt product/sum
operations it checks a bounded scratch allowance. Final PMF publication adds
the still-live integer support and common-denominator copies to the builder's
own simultaneous live-row estimate. All vector reservations owned by the
engine are fallible and return `AllocationFailed` on reservation failure.

These byte totals are conservative engine estimates, **not** a hard process or
allocator memory cap. The estimate uses vector capacity and a two-times payload
allowance for integer/rational limb storage, and accounts for known arithmetic
scratch. Initial support memory preflight conservatively reserves a maximum-width
`u64` payload for each physical input weight even though `IntegerBits` checks
that weight's actual width before allocating its `BigInt`; the memory estimate
is independent of the integer-bit policy. The in-place heapsort checks and
charges each comparison before invoking it and allocates no sort stack or other
scratch buffer. The estimate cannot observe allocator metadata/over-allocation
or all internal temporary allocations in `num-bigint`/`num-rational`; public
input objects and their payloads are caller-owned and excluded. BigInt library
allocations themselves do not expose fallible reserve APIs, so preflight reduces
avoidable allocation risk but cannot promise recovery from every host allocator
failure. The default values remain provisional policy, not measured performance
or a process-wide memory guarantee.

A single `ProbabilityControl` is shared from face-support construction through
convolution and final PMF publication. Progress is synchronous and
cooperative; returning `ControlFlow::Break(())` from the callback returns
`Cancelled` at the next checkpoint. Deadline checks require a caller-supplied
monotonic clock. There is no implicit OS clock, async runtime, or WASM worker.
A long synchronous WASM call cannot service main-thread messages while it is
running unless the application supplies an appropriate worker mechanism.

## Validation references and scope

The integration tests include a complete hand-vector for 2d6, an independent
stars-and-bars vector for 10d10, the complete uniform d1000 vector/range/mean,
and exhaustive tiny-history oracles for standard, duplicate signed, and
weighted signed faces. They also cover duplicate weighted numeric values,
physical symbolic-slot identity, signed outcomes, a probability denominator
above 128 bits, deterministic huge counts, zero inputs, large supports,
independently configured resource caps, and cancellation during both
convolution and final PMF publication.

This slice does not implement FDN expressions/operators, exploding dice,
infinite-support queries, failure-producing runtime expressions, profiles,
Serde probability transport, WASM/JavaScript bindings, approximate analysis,
or benchmarks. No platform/runtime claim follows from a compile check alone.
