# Phase 2 FDN evaluation

`expressions` enables the bounded deterministic evaluator at
`fourfaam_dice_engine::fdn::evaluate`. It accepts an immutable validated
[`Expression`](../crates/fourfaam-dice-engine/src/fdn/ast.rs), any
[`RawU64Rng`](../crates/fourfaam-dice-engine/src/rng.rs), and an
[`EvaluationConfig`](../crates/fourfaam-dice-engine/src/fdn/eval.rs):

```rust,ignore
let expression = fourfaam_dice_engine::fdn::parse("4d6ro1kh3+2")?;
let mut rng = my_rng;
let result = fourfaam_dice_engine::fdn::evaluate(
    &expression,
    &mut rng,
    fourfaam_dice_engine::fdn::EvaluationConfig::default(),
)?;
let exact_value = result.value;
let phase1_usage = result.budget_usage;
let detailed_trace = result.trace;
```

The returned scalar is an `ExactRational`; division is retained exactly until
an explicit `floor`, `ceil`, `trunc`, or configured `round` function converts
it to an integer. The result also contains a complete ordered trace, shared
Phase 1 [`BudgetUsage`](../crates/fourfaam-dice-engine/src/budget.rs), and
separate [`TraceUsage`](../crates/fourfaam-dice-engine/src/fdn/eval.rs).
The evaluator works without `std`; it does not own, reseed, or roll back the
caller-provided RNG.

## Validation and budgets

Before a raw RNG call, `evaluate` revalidates the expression under
`config.expression_limits`, so an expression built under permissive limits can
be evaluated under stricter ones. It preflights the expression's statically
known minimum logical draws, raw calls, structural work, and mandatory trace
entries. The shared `Budget` is then used for the entire expression. Every
logical sample, raw provider call (including rejected candidates), and charged
work unit is accounted by Phase 1. Samples use the shared version-1
`sample_below` mapping: multiply-high range reduction with rejection; no
modulo bias or evaluator-specific sampling path is introduced.

The shared work counter also pays for structural validation/inspection,
modifier records and scans, condition checks and chain iterations, custom-face
access and custom maximum-face scans, exact arithmetic dispatch, pool
aggregation, active-value snapshots, and trace elements. Keep/drop ordering
uses fallibly allocated index scratch and an iterative in-place heapsort. For
`n >= 2`, selection/order sorting is charged the conservative bound
`n * (4 * ceil(log2(n)) + 4)` before sorting; the sort has no hidden scratch
allocation or recursive call stack. All result/scratch vectors use checked,
fallible reservation. A disabled policy cap does not disable checked counters,
representational bounds, allocation errors, or iterative traversal.

`EvaluationConfig::max_trace_entries` independently caps retained logical
trace elements (default: 100,000; `None` disables this policy cap). One entry
is charged for each scalar operation, child-node reference stored in that
operation, pool record, sample record, modifier record, before/after active
snapshot, dropped identity, and replaced identity. This is a measurable count
of retained vector elements, not a byte estimate. Vector capacity may exceed
its logical length; backing allocations remain fallible. The evaluator
preflights the statically mandatory trace count. Dynamic snapshots and
condition-dependent draws are charged immediately before recording them. A
runtime work, draw, raw-call, allocation, or trace failure returns a structured
error; it may follow already-consumed RNG words. There is no implicit RNG
rollback.

A successful `d1` contributes one logical draw and a sample trace but needs no
raw RNG call. Full-width standard dice through `d(u64::MAX)` are supported;
the sampled face index and one-based value are kept without narrowing the
side count to a signed integer. Repeated custom face values remain separate
physical outcomes, with their original zero-based ordered face-list positions
in `DieTrace::face_index`.

Static modifier analysis retains conservative current-value extrema across
`mi`/`ma` and later modifiers, while separately using the original die face
domain for reroll replacements and explosion-chain continuation samples.
Bounded-explosion minimums therefore distinguish a certain first trigger from
whether the raw domain can force further rolls. Recursive nontermination is
rejected only when every raw sample matches and entry into the recursive
modifier is provable after preceding transforms. For sparse transformed
custom domains, extrema can fail to prove a reachable interior value; the
validator deliberately leaves such uncertain cases to runtime draw budgets
rather than using a whole-expression reachability or probability solver.

## Deterministic evaluation order

The validated AST is flat postorder storage, but its arena order does not
define evaluation order. The evaluator uses an explicit stack and follows each
typed child field: unary operand, binary left then right, and function
arguments left-to-right. A `NodeTrace` is emitted when that scalar node has
completed, so child results appear before the operation that consumes them.
Each distinct syntactic occurrence is evaluated exactly once; AST validation
rejects shared child nodes. A dice occurrence rolls its initial dice in pool
index order.

Pool modifiers run in written left-to-right order:

1. Keep/drop, reroll, explosion, face-bound, and count operations see the
   current active numeric values.
2. Reroll candidates are the active values at modifier start, visited in
   creation order. A once-only replacement is not tested again by its own
   modifier. A recursive replacement is tested again until it no longer
   matches or a budget fails. Replaced samples remain in the trace and keep
   their original sample and lineage.
3. An explosion processes exactly the active roots present when that modifier
   starts, in creation order. Each chain is resolved before the next root;
   extra samples are appended individually to the pool. A bounded `N` allows
   up to `N` additional samples per root chain, including a final sample that
   still matches. `N = 0` adds none. The default trigger is the maximum numeric
   face in the original die definition, even if an earlier `mi`/`ma` changed
   active values. As with all other conditions, the first trigger is compared
   with the current active value; every continuation sample is compared using
   its original sampled numeric face. Thus an active value that certainly
   triggers guarantees a first additional roll even when the raw sampling
   domain can stop the chain, while raw faces that can never retrigger limit
   the chain to one extra roll.
4. For every keep/drop selection, equal values are ranked by earlier stable
   creation ID first. No selection count is clamped: a runtime-dependent
   request larger than the current active pool is a structured
   `InvalidSelection`. Survivors are retained in creation order for following
   modifiers.
5. `mi`/`ma` change an active value only; `sampled_value` and `face_index`
   remain the original physical outcome. Later conditions inspect the changed
   active numeric value.
6. `csC` counts active values matching `C`; `cfC` separately counts active
   values satisfying its explicit failure condition `C` (it is not the
   complement of success). A count modifier is terminal. Without a count
   modifier, the active values are summed; an empty active pool sums to zero.

Reroll/explosion samples have stable `DieId`s assigned in actual sample
creation/RNG-consumption order across the full expression. Every initial value
is its own lineage root. A replacement/explosion value records its immediate
`parent_id` and root ID; an explosion chain therefore links each additional
sample to the sample that triggered the next roll. Final sample state is
`Active`, `Replaced`, or `Dropped`.

## Interpreting the trace

`EvaluationTrace::node_evaluations` gives the scalar operation, exact value,
and optional pool trace for every evaluated node. Operation records preserve
operator/function and child-node identities. Because the trace is postorder,
operand node results are already present when a consumer is read.

Each `PoolTrace` includes its face-definition shape, samples in creation order,
all modifiers, final active values in creation order, reduction kind, and
exact scalar reduction. For custom face values, the immutable expression's
pool node is the source of the complete ordered list; each sample trace gives
both selected list index and sampled numeric value. Each `ModifierTrace`
records the modifier and ordered active values before and after it, plus
explicit dropped/replaced identities and a terminal count result where
applicable. These records make drops, replacements, face-bound changes,
explosion additions, and terminal reduction inspectable without inferring the
mechanics from the final scalar alone.

## Arithmetic and errors

Binary arithmetic uses checked exact rational add/subtract/multiply/divide and
remainder. Remainder is `A - trunc(A / B) * B`, with the sign of `A`. Unary
minus, `abs`, conversions, and configured rounding preserve the exact module's
structured overflow behavior. `min`, `max`, inclusive `clamp`, `abs`, `floor`,
`ceil`, `trunc`, and `round` are the approved fixed pure functions. The
`round` function alone applies `EvaluationConfig::rounding`; its generic
default is Half Up, magnitude convention, and no minimum magnitude (not a
4Faam6 profile default). Floor, ceiling, and truncation never apply a rounding
minimum.

`EvaluationError` contains an `EvaluationErrorKind`, optional expression node,
and optional zero-based pool modifier index. It distinguishes revalidation,
shared resource/allocation errors, exact arithmetic/domain errors, runtime
selection overflow, trace-cap exhaustion, and hard representation limits.
Division/remainder by zero, reversed clamp bounds, rational overflow, pool-sum
overflow, invalid policy, and exhausted budgets do not panic or silently
truncate a result. Provably nonterminating recursive rerolls and unbounded
explosions are rejected by expression validation when their unchanged finite
face domain proves every possible sample triggers; other recursive mechanics
are governed by the runtime budgets.
