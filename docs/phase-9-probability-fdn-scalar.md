# Phase 9 — Finite scalar FDN probability slice (P09-E2D1)

`finite_expression` computes an exact finite probability mass function (PMF) for
validated scalar FDN expressions with unmodified dice pools, per-face `mi`/`ma`
bounds, keep/drop selection, once-only and terminating recursive rerolls, a
single bounded explosion, and an optional terminal `cs`/`cf` count modifier.
Rerolls compose with all four selection operators in written order. Those mixed
compositions use a budgeted ordered-state frontier so selection ties and
reroll replacement order remain exact while the active cardinality changes.
One bounded explosion composes with written-order face bounds and terminal
counts, but not with rerolls, selection, or another explosion. Unbounded
explosions and unsupported compositions return structured `Unsupported`
errors. This is an ideal mathematical analysis, not a roll: it consumes no RNG,
does not call the runtime evaluator, and does not model whether a runtime draw
budget would allow a roll to finish. Results are exact or the call returns a
structured error; there is no approximation, truncation, or Monte Carlo
fallback.

This slice extends the unmodified-pool, bounds/count, scalar-expression,
keep/drop, fixed-cardinality reroll, and verified ordered-reroll bases with a
bounded-explosion ordered frontier. Technical spec v3 §§16.3–16.4 and 16.8
define modifier semantics and the broader analysis target; reroll/explosion,
selection/explosion, and repeated-explosion compositions remain outside this
slice.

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

A pool count must be positive. Face-bound modifiers `mi`/`ma`, once-only or
terminating recursive rerolls, and the four selection modifiers `kh`, `kl`,
`dh`, and `dl` may be composed in any valid written order when no explosion is
present. Any pool containing both reroll and selection uses an ordered-state
frontier, including when a particular reroll condition is unreachable; pure
reroll pools retain their fixed-cardinality single-die fast path, and pure
selection pools retain their histogram/ordered selection paths. A single
bounded explosion may instead be combined with face bounds and a terminal count;
it cannot be combined with rerolls, selection, or another explosion. Each
modifier acts on the current active pool: a face bound changes current numeric
values, and keep/drop chooses by those current values.
Keep-highest/lowest retain the requested number of values; drop-highest/lowest
remove that number. The runtime validates selection counts against the known active pool; zero is
legal where valid. When values tie, original creation order ranks earlier dice
first; retained values preserve their original relative creation order for
later modifiers. Thus a bound before selection can change which dice rank as
highest or lowest, while a later bound changes values only after the earlier
selection.

An optional `CountSuccess(C)` or `CountFailure(C)` may follow the supported
bound/selection sequence, or the supported single bounded-explosion/bounds
sequence, as the final pool modifier. The result is the nonnegative number of
active faces matching condition `C`. In particular `cf` counts matches to its
own condition; it does not count the complement of `cs`. A count modifier is
terminal. Repeated custom-list slots remain separate
equal-probability physical faces throughout, including after bounds collapse
slots to equal values. For example, `[-1, -1, 2]` gives probability `2/3` to
`-1` on one draw, not `1/2`.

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
nine, so the exact probability is `4/9`. The bounds fixtures verify the
binomial count distribution for `8d10>=7` (support `0..=8`, expectation
`16/5`), direct `cf` matching, written-order bounds, bounds before counting,
duplicate physical slots, and bound-result overflow failure mass. The bounded
explosion fixtures verify original-max triggers, duplicate physical face
weights, pre/post-bound order, terminal counts, cap-zero behavior, and
roots-first checked-sum order against an independent physical-slot oracle. The selection
fixtures additionally compare keep/drop, bounds, and terminal counts against
ordered runtime-reference histories, including ties and checked-sum failures;
they cover histogram efficiency, both selection directions, and cancellation
and resource limits.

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

- an `i128` overflow while summing an unmodified, face-bounded,
  keep/drop-selected, or bounded-explosion pool;
- division, remainder, or a checked exact arithmetic operation failing on a
  reachable scalar combination;
- a checked function failure, such as a `clamp` with reversed bounds.

Unmodified and bounds-only pool sums are convolved with checked `i128`
addition. The selection histogram path is used only when checked prefix sums
are proved safe, while ordered reroll and explosion paths check each
post-modifier addition in runtime order. In each case, reachable overflow is
retained and converted into explicit PMF failure mass, rather than wrapped,
omitted, or used to renormalize successful outcomes. For each scalar operator/function, the solver
calls the shared FDN checked value helper on each combination of successful
child values; a checked helper error marks that combination as failure. The
expression shape has already been validated, so an inconsistent internal
operand shape is instead an `AnalysisInvariant` error. `round(...)` receives
the supplied rounding configuration.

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

This finite scalar entry point supports unmodified pools; any valid written
sequence of per-face minimum/maximum bounds and keep/drop selection; and an
optional terminal success/failure count after that sequence. The supported
selection forms are `KeepHighest`, `KeepLowest`, `DropHighest`, and
`DropLowest`. Counts are validated against the active pool before analysis;
invalid selection counts or nonterminal count modifiers fail AST validation.
The complete canonical AST is validated before unsupported modifier
compositions are rejected with `ProbabilityError::Unsupported`. In particular,
a supported bound/selection prefix never masks a later unsupported modifier,
including when that later modifier occurs in another pool of the expression.
No unsupported operator is silently ignored.

Finite pools support unmodified dice, bounds, keep/drop selection, and
terminal counts. The reroll slice supports once-only and recursively terminating
rerolls both with and without selection, retaining the written modifier order
in an ordered-state frontier when selection is present. The explosion slice
supports one bounded explosion composed only with face bounds and an optional
terminal count. A pool containing both a reroll and an explosion returns
`Unsupported` with the existing capability string
`FDN reroll with selection or explosion`; the string is retained as emitted
even though reroll/selection composition is supported. A bounded explosion
combined with selection or another explosion returns `Unsupported` with
capability `finite FDN pool modifiers`. A pool explosion with
`max_extra_rolls: None` and no reroll or other unsupported composition has its
more specific unsupported capability, `unbounded exploding FDN pools`, because
an unbounded explosion may have infinite support. No unsupported operator is
silently ignored.

For the supported explosion shape, a cap of zero is a no-op. A positive cap is
also treated as a no-op when no original root can satisfy the trigger after
bounds written before the explosion. Default `!` tests against the maximum of
the original die definition, even if an earlier bound changed the root value.
When an explosion is active, initial roots retain pool order. Each root's chain
is then resolved in creation order, with every extra sampled from the original
physical face slots (including duplicate custom entries) and appended after all
initial roots and after earlier chains' extras. Pre-explosion bounds affect
initial roots but not sampled extras; post-explosion bounds apply to every root
and extra. The cap is per chain and includes the final extra even if that extra
still satisfies the trigger. Terminal `cs`/`cf` tests each individual active
value after all bounds; otherwise values are summed left-to-right with checked
`i128` prefix arithmetic. Any checked-prefix overflow contributes its complete
history mass to explicit failure mass.

The finite-explosion solver maintains a weighted ordered frontier of complete
pool histories plus the pending-chain state. It expands one extra-roll level
for the chains that still match, aggregates only identical ordered histories,
and scores histories using their actual draw counts. It does not enumerate
nonexistent draws for chains that stop early, approximate long chains, or
truncate at a probability budget. A known no-op is recognized before building
face tables, powers, or frontiers, so an unreachable trigger with a large cap
does not induce a loop proportional to that cap. Reachable large explosions
can still have a large ordered frontier; state, distribution-entry, operation,
integer-width, estimated-memory, cancellation, deadline, and allocation
controls may reject them with `Err`.

Bounds and rerolls are applied to each physical die in written order. Equal
numeric values are aggregated only after retaining their exact physical slot
weights. A replacement always samples the pool's original face set, even when
an earlier bound changed the initial value. Once-only reroll keeps that one
replacement even if it still matches. Recursive reroll uses the exact
conditional distribution of original physical slots that do not match; it does
not truncate reroll histories or renormalize away runtime-domain failures. If a
trigger is unreachable in the current per-die distribution, it performs no
replacement. If it is reachable but no original face can terminate the
recursive reroll, eager validation rejects it as proven nontermination.

A terminal count derives the exact matching probability from the transformed
single-die support and convolves a weighted Bernoulli distribution; `cs` and
`cf` both count their own condition, rather than one being the complement of
the other. When every checked prefix is proved safe, or all possible values
have one sign (where overflow is order-independent), sums retain the efficient
weighted single-die transform and convolution. These fast paths do not enumerate
ordered histories.

If that proof fails for a sum, the analyzer replays the pool from the physical
initial dice in an ordered-state frontier. Each state is the current active
value sequence plus its exact integer history weight. Initial ordered products
use each unique numeric face with its original physical-slot multiplicity;
identical ordered sequences are aggregated. Bounds map each sequence in
place, and after every stage equivalent ordered sequences are sorted and
coalesced without confusing a histogram with an ordered state.

For each reroll stage, every current sequence is visited in active order. Its
nontrigger values form the leading survivor prefix, in their prior relative
order; replacement values are then appended in trigger order. Once-only
replacements branch over the original raw physical slots, retaining duplicate
slot weights and allowing a replacement to match without rerolling again.
Recursive replacements branch over the exact original nonmatching-slot
weights, so no rejected reroll history is enumerated. The common transition
denominator is multiplied by the per-root physical face count for `ro`, or by
the exact conditional nonmatching-slot weight for `r`, once for every active
root. If no trigger is reachable, the modifier is a no-op and a recursive
conditional denominator is not needed. A reachable recursive trigger with no
accepted slot returns the existing typed proven-nontermination error.

After reroll modifiers, each ordered sequence is summed left-to-right with
checked i128 addition, exactly matching runtime prefix order. Any prefix
overflow puts that complete history weight into explicit failure mass;
successful histories remain present and are not renormalized. The ordered
reroll frontier aggregates only identical ordered sequences, never unordered
histograms. Its initial frontier
can contain up to `distinct_face_values^pool_count` states. A reroll transition
with `t` triggering roots and `m` accepted raw numeric values can emit up to
`m^t` candidates per input state; sorting and coalescing cost up to
`O(C log C * pool_count)` comparisons for `C` candidates, with
`O(C * pool_count)` value storage while old and new frontiers overlap. Thus it
can approach raw-history scale and may be rejected by configured state,
operation, bit, memory, cancellation, deadline, or allocation limits. It never
truncates the frontier or silently falls back to iid reduction. Fast iid sum
reduction remains in use whenever the checked-prefix proof succeeds, and the
terminal-count path remains independent of sum order.

Selection pools use one of two exact frontiers. When all checked pool-sum
prefixes are proved safe regardless of draw order—or when the terminal
modifier is a count, so no sum is computed—the analyzer uses a weighted
histogram frontier. It enumerates combinations of category multiplicities,
not every raw ordered draw history; binomial weights preserve the exact number
of histories. Bounds and selection are applied to the histogram in written
order, retaining multiplicity when equal-valued slots tie. This is generally
the compact path, but the number of histograms can still grow with pool size
and face categories, so distribution-entry, state, operation, integer-width,
and estimated-memory limits still apply.

If checked `i128` prefix-sum safety cannot be proved, the analyzer uses an
ordered-state frontier instead. It retains the ordered sequence of current
values (and its exact history weight), coalescing identical sequences, then
applies the modifiers and checked left-to-right sum in runtime order. This
preserves selection tie-breaking by original creation order and records
reachable sum overflow as failure mass. The ordered frontier may be far larger
than the histogram frontier and in difficult cases can approach raw-history
scale; intermediate-state, operation, bit-width, memory, cancellation, deadline,
and allocation controls can therefore reject work with a structured error.
There is no truncation or partial PMF on such failure. Both paths use the same
operation-local tracker as the rest of `finite_expression`.

One intentionally conservative ordered-path preflight remains: the mixed-sign
four-die selection fixture uses the ordered denominator `4^4 = 256`. Its
exponentiation-by-squaring step forms `16 * 16`; the preflight adds the two
five-bit operand widths and therefore requires 10 bits, although the actual
product 256 is nine bits. Thus a nine-bit cap still rejects with attempted 10
at that multiplication, before rational PMF normalization. This is a
conservative intermediate-width check, not a mathematical intermediate wider
than the final denominator. Both cap 9 and cap 8 currently reject there with
attempted 10; cap 8 is below the denominator's actual nine-bit requirement.
The cap-16 acceptance check and cap-8 rejection remain the fixture gates; the
selection multiplication preflight is not broadened solely to make cap 9 pass.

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
| `IntermediateStates` | Peak admitted raw face/support rows, convolution Cartesian candidates before aggregation, selection histogram or ordered-state candidates, ordered reroll initial products and transition candidates, bounded-explosion initial products and per-chain expansion candidates before aggregation, scalar Cartesian child-distribution combinations, or raw PMF-builder rows. This is a peak, not cumulative total history count. |
| `ElementaryOperations` | Cumulative charges for expression-node visits; face-row and bound/count scans; selection category transforms, histogram/ordered-state transitions, selection and aggregation comparisons; ordered reroll product construction, trigger/slot scans, candidate traversal, ordered-state comparisons and coalescing; bounded-explosion root/chain scans, frontier candidate traversal, ordering comparisons, coalescing, and score traversal; non-deterministic convolution layer lower bounds, pair weight products, duplicate aggregation and sort comparisons; precharged scalar Cartesian passes and child-row rational-width preflight scans; child-row inspections during scalar passes; checked probability-mass arithmetic; and PMF normalization, row aggregation, sorting, and total validation. Units are implementation-defined deterministic work charges, not timings or CPU instructions. |
| `IntegerBits` | Supplied, retained, and prospective exact probability-mass numerator/denominator widths and conservative intermediate bounds. It is not a limit on scalar outcome width; scalar outcomes are independently checked in FDN's bounded `ExactRational` domain. Conservative preflight widths can reject before an exact intermediate is formed. Rational addition uses the actual intermediate widths when denominators are equal or one exactly divides the other; nondivisible denominators retain conservative cross-product bounds. Ordered-selection integer products still use conservative sum-of-input-bit-width bounds. |
| `EstimatedMemoryBytes` | Estimates of simultaneously live engine-owned storage: node-distribution slots, retained child PMFs, pool support and convolution candidates, selection category/histogram or ordered-state frontiers, ordered reroll and bounded-explosion value-vector frontiers, overlapping candidate buffers, aggregation-weight scratch, raw/initial explosion face supports, PMF rows, rational/BigInt payloads, and known arithmetic scratch. It is based on vector capacities and conservative payload allowances, not measured process memory. |

These §8 defaults and counters are policy, not benchmark-derived performance
guarantees. Selection and explosion state have different resource costs by
path: histogram analysis retains category counts and compact frequency
allocations, while the ordered paths retain value sequences, exact weights,
candidate states, and per-stage scratch. Bounded explosion also retains the raw
and pre-bounded face supports while expanding roots and chains. These ordered
paths can use much more memory and work when many ordered sequences remain
distinct.

Bounded explosion uses a scoped, fixed-slot memory owner. Its named components
cover external retained inputs, raw and pre-bounded face supports, current and
next ordered frontiers, producer captures/rows, and the shared PMF builder's
failure mass, raw rows/payloads, aggregates, scratch, and returned PMF. An
update to one component is checked against the sum of its live siblings; it
does not reset the other components' charges. Additional allocations are
preflighted against that composed total. Vector growth reserves with the old
and requested capacities simultaneously included, then reconciles the
reported capacity. Consumed buffers/payloads are released or transferred only
at their ownership handoff. The score producer and PMF builder share this
owner, so replacing a denominator/capture at a longer history length remains
composed with raw PMF vector capacity and already-retained raw mass payloads.
Errors and cooperative cancellation return no partial PMF; operation-local
owner values then leave scope while the tracker's historical peak remains
monotonic.

The BigInt multiplication helper's three-times upper-result payload allowance
is inclusive: it covers a suitably bounded returned result plus conservative
operation scratch during that multiplication. The returned BigInt is not then
charged as a second temporary on top of that same allowance. After the helper
returns, the result is transitioned into its persistent owner component, while
other live rows/frontiers remain accounted. This is an engine estimate of the
helper's working set, not instrumentation of `num-bigint`'s allocator.

The memory limit is an engine estimate, **not** a hard process or allocator
cap: it cannot account for allocator metadata/over-allocation or all internal
allocations in `num-bigint` / `num-rational`; caller-owned expression and face
data are not engine-owned working buffers. BigInt internals do not provide the
engine a fallible reserve interface. Engine-owned vectors use fallible
reservations, but preflight cannot promise recovery from every host allocator
failure. The reported `peak_estimated_memory_bytes` is therefore not RSS and
does not imply a process-wide memory bound. For FDN node accounting, the PMF
builder's retained estimate (actual row-vector capacity plus rational payload
estimates) is cached in each private node slot. Live retained storage is
updated incrementally in constant time rather than rescanning all node slots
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

Run the focused integration fixtures from the workspace root with the lockfile
and cached dependencies:

```sh
cargo test --locked --offline --no-default-features -p fourfaam-dice-engine \
  --features probability,expressions --test probability_fdn_explosion
cargo test --locked --offline --no-default-features -p fourfaam-dice-engine \
  --features probability,expressions --test probability_fdn_bounds
cargo test --locked --offline --no-default-features -p fourfaam-dice-engine \
  --features probability,expressions --test probability_fdn_scalar
cargo test --locked --offline --no-default-features -p fourfaam-dice-engine \
  --features probability,expressions --test probability_fdn_reroll
cargo test --locked --offline --no-default-features -p fourfaam-dice-engine \
  --features probability,expressions --test probability_fdn_selection
```

These targeted no-default-feature commands enable the probability APIs and
FDN expressions while verifying bounded explosions, bounds/counts, scalar
composition, rerolls, and selection integration. They are not claims of strict Clippy or
formatting cleanliness, benchmarking, browser/WASM runtime support, web
bindings, or full release-gate coverage. The §8 defaults remain provisional
until benchmarked on supported targets.
