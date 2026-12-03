# Phase 9 — Exact probability foundation (P09-A)

P09-A adds exact probability primitives only; it is not the Phase 9 dice or
expression solver. Its boundary follows technical spec v3 §§8 and 13. Nothing
here approximates, samples, or consumes RNG state.

## Public API and mass contract

The optional `probability` feature exposes `BigInt` and
`ExactProbability` (`num_rational::BigRational`), plus `FinitePmf<T>`,
`PmfRow`, `ProbabilityLimits`, `ProbabilityUsage`, `ProbabilityControl`,
`ProbabilityProgress`, `ProbabilityResource`, `ProbabilityInvalidInput`, and
`ProbabilityError`. The useful operations on `FinitePmf<T: Ord>` are
`try_new(rows, failure_mass, limits, control)`, `rows()`, `failure_mass()`,
`mass_of(&outcome)`, and `usage()`.

`try_new` takes exact rational masses. It accepts raw/unreduced `BigRational`
representations too, but checks and canonicalizes each mass before retaining
it; denominator zero and negative successful/failure mass are rejected. Zero
successful masses are omitted; duplicate outcomes are summed exactly, then
rows are sorted by the outcome's `Ord` ordering. Callers must supply a stable
total order. The `failure_mass` argument is one explicit aggregate mass for
failure/no-success outcomes; it is not silently discarded or spread among
successful outcomes. The positive successful masses plus that failure mass
must equal exactly one. No implicit renormalization occurs: a total other than
one returns `InvalidInput { field: "total_mass", reason:
TotalMassMustEqualOne }`. The public integration test checks that a `1/2` success
with zero failure is rejected rather than rescaled. Budget, cancellation,
timeout, arithmetic, allocation, and other invalid-input failures are `Err`s,
not probability mass, and no partial PMF is returned.

This compact example uses the same duplicate-input case exercised by the
public integration test `probability_foundation.rs`:

```rust
use fourfaam_dice_engine::{
    ExactProbability, FinitePmf, ProbabilityControl, ProbabilityLimits,
};

fn q(n: i64, d: i64) -> ExactProbability {
    ExactProbability::new(n.into(), d.into())
}

let pmf = FinitePmf::try_new(
    [(2, q(1, 4)), (1, q(1, 2)), (2, q(1, 4))],
    q(0, 1),
    ProbabilityLimits::default(),
    ProbabilityControl::new(),
)
.unwrap();
assert_eq!(pmf.mass_of(&2), Some(&q(1, 2)));
assert_eq!(pmf.failure_mass(), &q(0, 1));
```

The `BigRational` alias is exact and arbitrary precision; this API performs no
floating-point conversion. Publicly constructed raw ratios are subject to
input-width preflight before normalization, so the bit cap applies to the
provided numerator and denominator as well as checked intermediate bounds.

`ProbabilityError` distinguishes `BudgetExceeded` (resource, limit, attempted
amount), `Cancelled`, `TimedOut`, `InvalidInput`, `Unsupported`,
`ArithmeticOverflow`, and `AllocationFailed`. `ProbabilityLimits::default()`
uses the provisional §8 policy values below; setting a limit to `None`, or
using `ProbabilityLimits::unlimited()`, disables that policy cap only. Checked
counter, size, and arithmetic representability checks still apply.

## Feature boundary

| Configuration | Probability availability |
|---|---|
| Default features | Not enabled (`std`, `chacha8`, `seed-derivation`, and `expressions` are enabled by default). |
| `--no-default-features --features probability` | Foundation available with `alloc`; `std` is not required. |
| Default plus `probability` | Default capabilities plus the foundation. |
| `full` | Includes `probability`, `serde`, expressions, and the other preset capabilities. |

The `probability` feature enables only `num-bigint`, `num-rational`, and
`num-traits`; the crate module and root re-exports are `cfg(feature =
"probability")`. The module is independent of `std`, FDN expressions,
4Faam6, and Serde. Serde does not enable probability, and this slice does not
provide Serde implementations for its probability types. There is no
probability solver, WASM/JavaScript probability transport, or probability
`web` feature in this slice. A bare-WASM compile check is compile evidence
only, not a browser API or runtime-support claim.

## Resource limits and accounting

The §8 defaults are provisional policy caps, not measured performance or
memory guarantees. In `FinitePmf::try_new`, each resource has the following
meaning:

| Limit / public field (`ProbabilityResource`) | What is counted or checked in this foundation |
|---|---|
| Distribution entries / `max_distribution_entries` (`DistributionEntries`), 100,000 | Peak number of distinct positive successful rows after duplicate aggregation. Zero masses do not create an entry. |
| Intermediate states / `max_intermediate_states` (`IntermediateStates`), 1,000,000 | Peak raw input rows admitted, before aggregation; duplicate and zero-mass input rows count. |
| Elementary operations / `max_elementary_operations` (`ElementaryOperations`), 10,000,000 | Cumulative deterministic engine work units, charged before the corresponding work: one per input row; one per input numerator/denominator normalization width product; one per `Ord` comparison in sorting/aggregation; and one per checked rational add/product/divide. The public PMF builder currently performs addition, not multiplication/division. These are engine units, not CPU instructions or elapsed work. |
| Numerator/denominator bits / `max_numerator_denominator_bits` (`IntegerBits`), 65,536 each | Width of each supplied numerator and denominator and prospective intermediate widths before exact arithmetic. With equal denominators, addition checks the actual unreduced numerator-sum width, after preflighting memory for a bounded one-bit carry temporary: `1/3 + 2/3` therefore fits a two-bit cap. If unequal denominators divide exactly, addition scales only the numerator paired with the smaller denominator and checks the actual intermediate/result widths after bounded memory preflight. Nondivisible pairs retain the conservative unreduced cross-product width bound and can reject an operation whose reduced answer would fit. |
| Estimated working memory / `max_estimated_memory_bytes` (`EstimatedMemoryBytes`), 64 MiB | Conservative estimate of engine-owned live/transient data. Vector inline storage uses actual reserved capacity; preflights include old and new live buffers. Rational estimates include inline `BigRational` plus twice the numerator/denominator payload estimate for capacity slack. Normalization and arithmetic also preflight scratch allowances. |
| Elapsed time / `max_elapsed` (not a `ProbabilityResource`), disabled | Optional `Duration` checked at operation checkpoints, only when a caller provides a monotonic clock. |

`ProbabilityUsage` on a successful PMF reports peak distribution entries,
peak intermediate states, cumulative elementary work units, and peak estimated
memory. It is not process RSS and does not report a bit-width high-water mark.
The memory estimate excludes caller-owned outcome data, allocator metadata or
unreported over-allocation, and allocations internal to numeric dependencies;
it is not a process-wide hard cap. Fallible reservations of engine-owned
vectors return `AllocationFailed` when reservation fails. A failed operation
returns no PMF/usage object, although a progress callback may already have
received usage snapshots.

## Progress, cancellation, deadlines, and synchronous WASM

`ProbabilityControl::new()` supplies neither callback nor clock.
`with_progress` accepts a synchronous callback receiving a one-based checkpoint
and `ProbabilityUsage`; returning `ControlFlow::Break(())` cooperatively stops
at a checkpoint with `Cancelled`. The engine creates no thread and requires no
async runtime. `with_monotonic_clock` accepts a caller-owned clock in
nanoseconds from a consistent monotonic timebase. A configured `max_elapsed`
checks elapsed time at checkpoints: equality with the limit times out. A
missing/unavailable clock returns `Unsupported`, and a clock moving backwards
returns `InvalidInput`; the engine does not read an implicit OS clock.

These controls are cooperative, not preemptive. Callbacks and caller-provided
`Ord` code execute synchronously on the operation's calling thread, and their
latency is not bounded. In a synchronous bare-WASM call, main-thread messages
cannot service cancellation until that call yields; an application needing
responsive cancellation must arrange its own mechanism (for example, run the
call in an application-managed worker). This slice provides no such worker,
async runtime, or JS hook.

## Internal extension point

`ProbabilityTracker` is crate-private and operation-local. It carries the
limits, cumulative/peak usage, callbacks, optional start tick, live-memory
estimate, and checkpoint count. `FinitePmf::try_new` uses that shared tracker
through normalization, sorting, aggregation, and total validation; future
probability algorithms in the crate can share the same accounting/checkpoint
contract rather than silently starting independent counters. The crate-private
checked exact addition/multiplication/division helpers and memory estimators
are reusable internal seams, not additional public API. The tracker only
publishes a completed PMF on success.

## Dependency and license record

The checked graph for the opt-in feature is:

```text
cargo tree --locked --offline -p fourfaam-dice-engine \
  --no-default-features --features probability -e normal,build
```

The checked offline graph is:

```text
fourfaam-dice-engine v0.1.0
├── num-bigint v0.4.8
│   ├── num-integer v0.1.47
│   │   └── num-traits v0.2.19
│   │       [build-dependencies]
│   │       └── autocfg v1.5.1
│   └── num-traits v0.2.19 (*)
├── num-rational v0.4.2
│   ├── num-bigint v0.4.8 (*)
│   ├── num-integer v0.1.47 (*)
│   └── num-traits v0.2.19 (*)
├── num-traits v0.2.19 (*)
└── rand_core v0.9.5
```

At this lockfile, the probability path selects `num-bigint 0.4.8`,
`num-rational 0.4.2`, `num-integer 0.1.47`, and `num-traits 0.2.19`; the latter
uses build-only `autocfg 1.5.1`. `rand_core 0.9.5` also appears as the crate's
existing unconditional core dependency, not as a probability-feature edge.
The cached package manifests declare
`MIT OR Apache-2.0` for the four `num-*` packages and `Apache-2.0 OR MIT` for
`autocfg`; this distribution records the selected MIT alternatives. The
verbatim upstream MIT texts, including their original copyright lines, are
preserved in `docs/third-party-notices/num-rust-mit.txt` and
`docs/third-party-notices/autocfg-mit.txt`.

This is a scoped, manual review of the five packages newly selected by the
probability feature, not a workspace/npm-wide audit. The displayed graph also
shows the pre-existing `rand_core` dependency, which this feature does not add
and which is not part of these new notice texts. `cargo-deny` was unavailable
in this checkout, so no automated license-gate result is claimed. This does not
replace §13's required automated dependency policy checks. The project remains MIT-only as
declared by workspace metadata; this P09-A notice does not invent or complete
the project copyright attribution left for the owner in
`LICENSE-MIT.template`, and does not grant rights to separately controlled
games, artwork, lore, logos, or trademarks.

## Verification boundary

On committed `253b35e`, the coordinator verified fmt/diff, locked offline
workspace tests and native probability-only, default-plus-probability, and full
tests; strict all-targets Clippy passed for the workspace, no-default-features
plus probability, and full configurations. The bare-WASM
(`wasm32-unknown-unknown`) probability-only compile also passed. These checks do
not claim browser runtime support, benchmarking, or release readiness. The §8
defaults still require performance validation before being treated as measured
recommendations.
