# Phase 9 — Finite scalar FDN probability slice (P09-E2A)

`finite_expression` computes an exact finite probability mass function (PMF) for
validated scalar FDN expressions with unmodified dice pools, any number of
per-face `mi`/`ma` bounds, and an optional terminal `cs`/`cf` count modifier.
Other pool modifiers remain explicitly unsupported. This is an ideal
mathematical analysis, not a roll: it consumes no RNG, does not call the runtime
evaluator, and does not model whether a runtime draw budget would allow a roll
to finish. Results are exact or the call returns a structured error; there is
no approximation, truncation, or Monte Carlo fallback.

This slice extends the unmodified-pool and scalar-expression base. Technical
spec v3 §§16.3–16.4 and 16.8 define the modifier semantics and broader analysis
target; selection, rerolls, and explosions are not implemented here.

## Feature and public API

`probability` is optional and does not itself enable FDN expressions. The FDN
entry point is compiled only when **both** `probability` and `expressions` are
enabled:

| Configuration | `finite_expression` availability |
|---|---|
| Default features | No: defaults include `expressions`, but not `probability`. |
| `--features probability,expressions` | Yes. |
| `--no-default-features --features probability,expressions` | Yes; `std` is not required by this API. |
| `--no-default-features --features probability` | No FDN entry point; the probability foundation and universal finite-dice APIs remain available. |
| `full` | Yes; the preset includes both features. |

The public signature is:

```rust,ignore
fourfaam_dice_engine::probability::finite_expression(
    expression: &fourfaam_dice_engine::fdn::Expression,
    expression_limits: fourfaam_dice_engine::fdn::ExpressionLimits,
    rounding: fourfaam_dice_engine::exact::RoundingConfig,
    limits: fourfaam_dice_engine::ProbabilityLimits,
    control: fourfaam_dice_engine::ProbabilityControl<'_>,
) -> Result<
    fourfaam_dice_engine::FinitePmf<fourfaam_dice_engine::exact::ExactRational>,
    fourfaam_dice_engine::ProbabilityError,
>
```

The result rows are sorted by exact scalar outcome. Read successful rows with
`FinitePmf::rows()` or `mass_of(&outcome)`, checked-domain failure mass with
`failure_mass()`, and successful-call accounting with `usage()`. Successful
masses and failure mass sum to exactly one. A validation, unsupported-feature,
resource, cancellation, timeout, arithmetic-preflight, or allocation error is
an `Err`; it is not folded into the PMF's failure mass, and no partial PMF is
returned.

## Supported expression domain

The function revalidates the complete immutable AST under `expression_limits`
before checking modifier support or starting probability work. It accepts
integer literals, numeric pools with the modifier forms below, and the
canonical scalar operations and functions already defined by FDN:

- unary `+` and `-`;
- binary `+`, `-`, `*`, exact `/`, and `%` with FDN's toward-zero remainder
  convention;
- `min`, `max`, `clamp`, `abs`, `floor`, `ceil`, `trunc`, and `round`.

Scalar operands may themselves be distributions. Each dice occurrence is an
independent draw, and the expression's validated child order determines which
operand is left or right for noncommutative operators.

Pool leaves supported by this slice are:

- standard faces `1..=sides` for positive `sides`;
- percentile faces `1..=100`;
- Fate faces `[-1, 0, 1]`;
- a nonempty ordered custom list of signed `i128` values.

A pool count must be positive. Any sequence of `FaceBound::Minimum` and
`FaceBound::Maximum` modifiers is applied to each physical face in written
order before summing or counting. Bounds can collapse distinct slots to equal
values; their physical multiplicity is retained. For terminal
`CountSuccess(C)` or `CountFailure(C)`, the result is the nonnegative number of
active faces matching the supplied condition `C`. In particular `cf` counts
matches to its own condition; it does not count the complement of `cs`. A count
modifier follows any face bounds and is terminal. Repeated custom-list slots
remain separate equal-probability physical faces throughout. For example,
`[-1, -1, 2]` gives probability `2/3` to `-1` on one draw, not `1/2`.

Pool sums and scalar operations use the same checked value helpers as runtime
FDN evaluation. Scalar values use the bounded exact domain
`ExactRational` (an `i128` numerator and positive `u128` denominator), not
unbounded symbolic rationals. A pool sum that cannot be represented as `i128`,
or a scalar operation that fails in the checked rational domain, contributes
to failure mass for exactly those outcomes. See [Failure mass and checked
operations](#failure-mass-and-checked-operations).

### Verified fixture examples

The repeated-face sum fixture below is exercised by
`probability_fdn_scalar.rs`: both draws must land in either of the first two
physical slots to produce sum `-2`. Those are four ordered histories out of
nine, so the exact probability is `4/9`. The P09-E2A fixtures in
`probability_fdn_bounds.rs` also verify the binomial count distribution for
`8d10>=7` (support `0..=8`, expectation `16/5`), direct `cf` matching,
written-order bounds, bounds before counting, duplicate physical slots, and
bound-result overflow failure mass.

```rust,ignore
use fourfaam_dice_engine::exact::{ExactRational, RoundingConfig};
use fourfaam_dice_engine::fdn::{ExpressionBuilder, ExpressionLimits, PoolFaces};
use fourfaam_dice_engine::probability::{finite_expression, ExactProbability};
use fourfaam_dice_engine::{BigInt, ProbabilityControl, ProbabilityLimits};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut builder = ExpressionBuilder::new();
    let pool = builder
        .pool(2, PoolFaces::Custom(vec![-1, -1, 2]), Vec::new())?;
    let expression = builder.build(pool)?;
    let pmf = finite_expression(
        &expression,
        ExpressionLimits::default(),
        RoundingConfig::default(),
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )?;
    assert_eq!(
        pmf.mass_of(&ExactRational::from_integer(-2)),
        Some(&ExactProbability::new(BigInt::from(4), BigInt::from(9))),
    );
    Ok(())
}
```

## Input validation, limits, and rounding

The two limit arguments have distinct purposes:

- `ExpressionLimits` governs admission and validation of the FDN AST and its
  dice definitions. Its default includes 1,024 structural nodes, depth 64,
  1,000,000 expression work units, 10,000 logical draws, a cap of 100,000
  statically required raw RNG calls, `u64::MAX` sides per die, and 100,000
  custom face-list entries.
  Structural nodes include pool modifiers and custom faces. The default
  `max_source_bytes` is 4,096, but source length is a parser-input limit and
  does not apply to this already-built AST. Revalidation checks the applicable
  structure, pool definitions, and statically knowable runtime draw/raw-call
  minima before starting probability analysis. A stricter expression policy
  can therefore reject an AST before any probability work. Raising or
  disabling relevant policy caps (for example with
  `ExpressionLimits::unlimited()` for a trusted workload) changes that
  validation gate; checked representation and arithmetic remain mandatory.
- `ProbabilityLimits` governs the cost of the analysis itself. Its provisional
  defaults from spec §8 are 100,000 distribution entries, 1,000,000
  intermediate states, 10,000,000 elementary operations, 65,536 bits for a
  probability numerator or denominator, and 64 MiB estimated working memory;
  the deadline is disabled by default. These are configurable independently,
  or disabled with `None` / `ProbabilityLimits::unlimited()`. Disabling a
  policy cap does not disable checked counters, arithmetic, representability,
  or fallible engine-owned vector reservations.

The expression's runtime-domain caps are not probability-work counters.
`finite_expression` does not draw dice or consume a runtime budget. After AST
validation succeeds, `ProbabilityLimits` alone bounds exact analysis work. In
particular, `ProbabilityError::BudgetExceeded` from probability analysis means
the analyzer could not finish within its configured analysis policy; it is not
a dice result. Conversely, passing AST validation does not make runtime budget
exhaustion an analysis outcome. The solver models ideal independent draws and
does not add a probability for runtime logical-draw, raw-RNG-call, trace, or
other runtime-budget exhaustion. This distinction follows spec §§8 and 16.8:
mathematical support and runtime resource exhaustion are separate.

`rounding` is passed to the same checked `round` helper used at runtime. It
matters for the FDN `round(...)` function; it does not round pool sums or the
other scalar operations. `RoundingConfig::default()` is Half Up, magnitude-
based rounding with no minimum magnitude. All probability masses and returned
scalar values remain exact; no floating-point conversion is used.

## Failure mass and checked operations

The returned `failure_mass` represents mathematical checked-domain failures
for otherwise valid successful draw histories. It is not generic solver or
resource failure. Examples include:

- an `i128` overflow while summing an unmodified or face-bounded pool;
- division, remainder, or a checked exact arithmetic operation failing on a
  reachable scalar combination;
- a checked function failure, such as a `clamp` with reversed bounds.

Pool sums are convolved with checked `i128` addition. The internal overflow
state is retained and converted into explicit PMF failure mass, rather than
wrapped, omitted, or used to renormalize successful outcomes. For each scalar
operator/function, the solver calls the shared FDN checked value helper on each
combination of successful child values. A checked helper error marks that
combination as failure; the expression shape has already been validated, so
an inconsistent internal operand shape is instead an
`AnalysisInvariant` error. `round(...)` receives the supplied rounding
configuration.

For independent children with failure masses `f_i`, the probability of at
least one child failure is computed exactly as `1 - product(1 - f_i)`. The
solver then adds operator-failure mass from combinations where all children
succeeded. This arithmetic is checked, and the resulting successful rows plus
failure mass are validated to total exactly one. It never conditions on success
or renormalizes away failed histories. If any eagerly analyzed child has no
successful rows, the scalar result is canonically failure-only; it is built
through the same shared tracked PMF builder without scanning other children for
nonexistent Cartesian combinations. Eager child analysis and the failure-only
builder remain subject to the configured resource controls. For example, the
tested expression `1 / (1d2 - 1)` has success mass `1/2` at value `1` and
failure mass `1/2` from division by zero.

This PMF failure mass does **not** represent invalid ASTs, unsupported
modifiers, probability-budget exhaustion, cancellation, timeout, allocation
failure, or engine invariant errors. Those return `Err` without a PMF.

## Modifier and infinite-support boundary

The syntax catalog in spec §16.3 describes keep/drop, rerolls, explosions,
counts, and per-face minimum/maximum bounds. This finite scalar entry point
supports face bounds and one optional terminal success/failure count; it rejects
all other modifiers and unsupported mixtures with `ProbabilityError::Unsupported`
after full canonical AST validation. No unsupported operator is silently
ignored. A pool explosion with `max_extra_rolls: None` receives a specific
unsupported capability because unbounded explosions can have infinite support,
which a complete finite PMF cannot represent. This finite entry point rejects
that form even if a trigger may be unreachable; it does not prove trigger
unreachability to admit it. Bounded explosions, keep/drop, and
once-only/recursive rerolls remain unsupported; see the broader §16.8 contract.

Bounds-only pools use the shared checked integer-sum convolution. The
transformed physical slots are aggregated by resulting value without assuming
that distinct slots remain distinct, and intermediate left-to-right checked
`i128` overflow is retained as failure mass. A counted pool first computes the
matching fraction from its ordered physical slots (after all bounds), then
convolves the compact weighted Bernoulli support for the requested number of
dice. It does not enumerate raw draw histories. `cs` and `cf` both count slots
matching their own `Condition`; only the modifier tag differs. Work, support,
integer-width, memory, progress, and cancellation accounting remains on the
same shared tracker as the rest of `finite_expression`.

The crate separately exposes `probability::ExplodingStandardDie` for the
currently supported analytical queries on one ordinary standard die exploding
on its maximum. That standalone API returns point probability, cumulative
probability, and expectation; it does not return a finite PMF and is not
integrated with `finite_expression`. Other infinite-support modifiers,
compositions, and queries remain unsupported unless implemented by a specific
exact API. No finite cutoff or lost-tail approximation is used.

## Shared accounting, progress, and memory estimates

After validation and modifier rejection, one operation-local
`ProbabilityTracker` is created and shared through the whole `finite_expression`
call: node traversal, universal pool support/convolution, scalar composition,
and final `FinitePmf` construction. Helpers do not start fresh budgets or reset
progress, cancellation, deadlines, or memory high-water accounting. On success,
`pmf.usage()` reports the operation's peak counters; on failure there is no PMF
or final usage object, although a progress callback may already have observed
snapshots.

Current accounting for this path is deterministic engine work accounting,
not a count of CPU instructions:

| Resource | Current accounting in the FDN finite path |
|---|---|
| `DistributionEntries` | Peak distinct support/result rows after equal outcomes are aggregated, including the final PMF builder's distinct positive rows. The internal pool-sum support can also contain a checked-overflow sentinel row before it is transferred to public failure mass. |
| `IntermediateStates` | Peak admitted raw face/support rows, convolution Cartesian candidates before aggregation, scalar Cartesian child-distribution combinations, or raw PMF-builder rows. This is a peak, not cumulative total history count. |
| `ElementaryOperations` | Cumulative charges for expression-node visits; face-row and bound/count scans; non-deterministic convolution layer lower bounds, pair weight products, duplicate aggregation and sort comparisons; precharged scalar Cartesian passes and child-row rational-width preflight scans; child-row inspections during scalar passes; checked probability-mass arithmetic; and PMF normalization, row aggregation, sorting, and total validation. Units are implementation-defined deterministic work charges, not timings or CPU instructions. |
| `IntegerBits` | Supplied, retained, and prospective exact probability-mass numerator/denominator widths and conservative intermediate bounds. It is not a limit on scalar outcome width; scalar outcomes are independently checked in FDN's bounded `ExactRational` domain. Conservative preflight widths can reject before an exact intermediate is formed. |
| `EstimatedMemoryBytes` | Estimates of simultaneously live engine-owned storage: node-distribution slots, retained child PMFs, pool support and convolution candidates, PMF rows, rational/BigInt payloads, and known arithmetic scratch. It is based on vector capacities and conservative payload allowances, not measured process memory. |

These §8 defaults and counters are policy, not benchmark-derived performance
guarantees. The memory limit is an engine estimate, **not** a hard process or
allocator cap: it cannot account for allocator metadata/over-allocation or all
internal allocations in `num-bigint` / `num-rational`; caller-owned expression
and face data are not engine-owned working buffers. BigInt internals do not
provide the engine a fallible reserve interface. Engine-owned vectors use
fallible reservations, but preflight cannot promise recovery from every host
allocator failure. The reported `peak_estimated_memory_bytes` is therefore not
RSS and does not imply a process-wide memory bound. For FDN node accounting, the
PMF builder's retained estimate (actual row-vector capacity plus rational
payload estimates) is cached in each private node slot. Live retained storage
is updated incrementally in constant time rather than rescanning all node slots
and PMF rows after every node. Consumed child storage remains charged while
composition runs; pool conversion also charges the temporary integer-support
PMF alongside its scalar result. The requested node-slot vector capacity is
preflighted before reserve, then its actual capacity is reconciled with the
budget before slot initialization.

`ProbabilityControl::with_progress` invokes a synchronous cooperative callback;
returning `ControlFlow::Break(())` cancels at a checkpoint. An optional deadline
is checked at checkpoints and requires a caller-supplied monotonic clock; a
configured deadline without an available clock returns `Unsupported`. The
engine creates no thread or async runtime. A long synchronous WASM call cannot
service main-thread cancellation messages unless the application supplies an
appropriate mechanism such as a worker.

## Reproducible verification

Run the targeted integration fixtures from the workspace root with the
lockfile and cached dependencies:

```sh
cargo test --locked --offline -p fourfaam-dice-engine \
  --features probability,expressions --test probability_fdn_scalar
cargo test --locked --offline -p fourfaam-dice-engine \
  --features probability,expressions --test probability_fdn_bounds
```

These targeted commands verify the scalar and P09-E2A modifier integration
suites only. They are not claims of strict Clippy or formatting cleanliness,
benchmarking, browser/WASM runtime support, web bindings, or full release-gate
coverage. The §8 defaults remain provisional until benchmarked on supported
targets.
