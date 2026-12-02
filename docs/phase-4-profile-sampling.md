# Phase 4 generic profile sampling

This document covers the reusable sampler for generic FDN profile v1. It does
not define the standard 4Faam6 profile, a typed roller, serialization, or a
probability API. The sampler uses the existing FDN parser/AST, canonical FDN
evaluator, Phase 1 RNG and budgets, and the same pure profile evaluator used
for manual raw bindings.

## Public API

A caller builds and validates an immutable profile as usual, then creates a
`ProfilePreflight` with its typed options before sampling. The public entry
point is:

```rust
fdn::profile::sample(&preflight, &mut rng, fdn::EvaluationConfig::default())
```

It returns `ProfileSampled`, which exposes:

- `raw_values()` / `raw_values_for(index)`: owned, ordered `i128` values for
each declaration, in declaration order. The values come from the canonical
FDN die trace's `sampled_value` (the face selected before any later value
transformation; profile v1 declarations themselves are fixed, unmodified
pools).
- `traces()`: the original `fdn::EvaluationTrace` for each expression, in the
same order. Trace die IDs and work/call accounting belong to one shared batch.
- `budget_usage()` and `trace_usage()`: cumulative FDN usage across the entire
sampling call, not per-expression counters.
- `bindings(&preflight)`: borrowed `SampleBinding`s in declaration order. This
requires the same immutable `Profile` instance that was preflighted and
sampled; it does not bind data to a different definition merely because its
identity strings happen to match.

Use those bindings with the same pure evaluation path as manually supplied
values:

```rust,ignore
let preflight = profile.preflight(&inputs, PreflightLimits::default())?;
let sampled = profile::sample(&preflight, &mut rng, EvaluationConfig::default())?;
let bindings = sampled.bindings(&preflight)?;
let result = preflight.reborrow().evaluate(&bindings)?;
```

`ProfilePreflight::reborrow` shortens the validated input/plan borrow so it can
share a lifetime with the sample-owned values and binding slice. No self-
referential owner or alternate profile resolver is used. Retain `sampled` and
`bindings` for as long as a `ProfileEvaluation` borrows the raw values.

## Sampling order and FDN semantics

The sampler reads expressions from the already validated plan and invokes the
canonical FDN evaluator exactly once for each declaration, in declaration
order. The evaluator preserves its own expression-child, pool-index,
modifier, reroll and explosion order. Profile v1 currently permits a sample
declaration only for one fixed unmodified pool; the sampler returns its
individual values rather than the pool sum. Reads, bindings, and pure profile
evaluation do not invoke the RNG or resample a declaration.

The FDN implementation uses one batch `Budget`, one shared trace-entry
budget, and one die-ID sequence for the ordered expression set. Thus logical
draws, work, raw RNG calls (including rejected range-reduction candidates),
trace entries and global FDN limits continue across declaration boundaries.
The profile preflight separately checks the total declared sample-value shape
against the profile's collective sample limit.

## Static failures and RNG consumption

Before the first raw RNG call, the batch:

1. Revalidates **every** expression under the requested `EvaluationConfig`.
2. Sums and checks provable minimum logical draws, raw RNG calls, structural
   and arithmetic work, and mandatory trace entries across all declarations.
3. Checks the collective minimum against logical-draw, raw-call, work, and
   trace-entry policies, as well as each expression's own configured limits.

Therefore an invalid later expression or a collective minimum-limit failure
is reported before any declaration consumes randomness. A trace cap is checked
against the aggregate minimum, not independently reset per expression. Any
remaining deterministic work and trace storage are charged through the same
runtime counters.

Rejection sampling, recursive/reroll behavior, conditional draws, and other
runtime-dependent work can exceed their static minima. These are charged when
they occur against the shared budgets. A runtime error may follow earlier
successful declarations and may advance a BYOR provider; there is no implicit
RNG-state rollback. `ProfileSamplingError::Evaluation` includes the failing
declaration index when the failure is expression-specific; aggregate preflight
failures have no single index. If a later expression fails at runtime, values
from earlier expressions are discarded with the failed result, but their RNG
consumption is not undone.

A one-face pool still creates one logical die/draw and produces one raw pool
value, while requiring zero raw RNG provider calls. Rejection candidates each
consume a raw call and remain charged even though they are not trace samples.
Allocation or an unexpected internal trace-shape failure is also surfaced as a
structured error rather than silently truncating values.

## Scope and limitations

This API is generic across the allowed profile v1 sample declarations. It does
not create a second FDN evaluator, encode 4Faam6 semantics, infer bindings from
names, run arbitrary callbacks, serialize profiles, analyze probabilities, or
own application/game-state rules. Callers remain responsible for building the
profile, preflighting typed options, selecting the RNG/config, and invoking the
pure profile evaluator with the returned bindings. Manual bindings are
validated by that same pure evaluator, including pool shape and physical face
membership.
