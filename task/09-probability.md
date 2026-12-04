# Phase 09 — Exact probability analysis

Status: authorized and in progress. P09-E2D3 closed at `4a16e4aedc25c501361af21161055cb55c7c5f3f`; exact profile statistics and numeric mappings are next. See `PROGRESS.md` for evidence. Phase 8 was accepted at `32659ee57cc0cdf5201cd10bdc447872ba9f86ed`.

Source: technical spec v3 §§8, 14.1, 16.8–16.9, 17.6.

## Scope and acceptance
Exact finite and supported infinite queries for universal dice, FDN, and shared profile semantics; budgets, progress/cancellation, failure mass and custom numeric mappings. Serialization and JS/TS probability bindings. No approximation.

Apply AGENTS.md and §14.3. Delegate implementation and independent verification; record the integrated candidate, actual results, decisions, and limitations. After all applicable gates pass, accept under the standing owner authorization, archive this task, and continue in order.

## Implementation sequence

- **P09-A**: Optional `no_std`/alloc exact arithmetic, finite mass representation, shared budget and callback accounting. Start at Phase 8 acceptance record `ffdb5c77`; review the actual dependency graph and licenses before integration.
- **P09-B0**: Extract shared pure scalar arithmetic from canonical FDN evaluation without changing its runtime behavior. Independent of P09-A; start at `ffdb5c77`.
- **Universal and infinite queries**: Use shared exact mass/budgets for standard, custom and weighted dice. Check analytical exploding-die PMF/CDF/expectation/range against §16.9; reject unsupported infinite compositions explicitly.
- **Finite FDN**: Aggregate distributions using the same validated AST and checked runtime numerical domain. Preserve active-pool creation order where later modifiers may depend on it; optimize sum/count paths so large Cartesian enumerations are not the only algorithm. Use finite conditional distributions for recursive reroll, not truncated histories. Distinguish invalid inputs and analysis exhaustion from mathematically reachable roll failure mass.
  - **P09-E1**: Scalar and unmodified pool baseline; closed at `4fdf9d0`.
  - **P09-E2A**: Finite modifier fast path for independent face bounds and terminal success/failure counting, preserving exact physical-slot weights and checked sum failure mass. Do not silently drop unsupported modifiers.
  - **P09-E2B**: Add keep/drop to bounds/count pools. Retain active creation order for checked sums whenever an order-independent reduction has not been justified. Use an order-statistic or aggregated selection path where sound; compare against independent small ordered tuples, including equal faces and prefix overflow.
  - **P09-E2C**: Add once-only and terminating recursive rerolls. Treat recursive results as the conditional distribution of nonmatching physical slots, not a capped history; a kept original value and a replacement have different active positions.
    - **P09-E2C1**: Fixed-cardinality reroll/bound/count and order-independent sums; closed at `1cc9afe`.
    - **P09-E2C2**: Ordered fallback for checked sums without selection; closed at `633a071`. Retains creation order of untouched dice followed by replacement survivors in current trigger order. Existing count/safe-sum paths remain.
    - **P09-E2C3**: Ordered reroll/selection compositions; closed at `f53524f`.
  - **P09-E2D**: Bounded explosions. Extras append in chain order after the original roots and remain individual dice. Keep optimized reductions where sound; use budgeted ordered-state aggregation where order matters.
    - **P09-E2D1**: One bounded explosion stage with face bounds, optional terminal count, and checked sums; closed at `ec76fa8`.
    - **P09-E2D2A**: Repeated bounded explosion and keep/drop without rerolls; closed at `7972570` (guide `11e8455`), D034.
    - **P09-E2D2B**: Add once-only and terminating recursive reroll with variable active cardinality and preserve active order and exact discarded-history mass; closed at `c26e281`, D035.
    - **P09-E2D3**: Link a validated FDN single-standard-die unbounded maximum explosion to the existing analytical `ExplodingStandardDie` queries, separate from finite PMFs; closed at `4a16e4a`, D036.
- **P09-F Profiles**: Preserve ordered raw bindings through the pure evaluator. Report unsupported generic profile queries explicitly.
  - **P09-F1**: Establish private work and temporary-storage instrumentation at canonical profile preflight/evaluation boundaries, including rejected work and sample-dependent failures. Existing ordinary profile APIs and usage contracts unchanged; no statistical solver in this slice.
  - **P09-F2**: `probability::finite_profile(&Profile, &[InputValue], &[OutputId], PreflightLimits, ProbabilityLimits, ProbabilityControl) -> Result<FinitePmf<ProfileOutcome>, ProbabilityError>` under `probability,expressions`. An owned ordered `ProfileOutcome::values() -> &[ProfileScalar]` projects one to eight integer, boolean or optional-integer outputs; invalid selections/unsupported kinds are structured errors. Enumerate validated fixed unmodified sample pools by ordered physical slot, including equal-valued duplicate slots and the empty product. Reuse one canonical preflight and its private meter; retain sample-dependent checked pool-prefix and pure-profile numerical failure mass, never static/analysis/resource failures. No general profile programming or sampling budget approximation.
  - **P09-F3**: `probability::fourfaam6_statistics(&StandardProfile, FourFaam6Options, &OutcomePercentages, ProbabilityLimits, ProbabilityControl) -> Result<FourFaam6Statistics, ProbabilityError>` through F2 and the canonical profile. Typed joint natural-event/final-tier masses, natural-event, initial-tier and final-tier marginals, explicit failure mass, exact signed direct/save percentage-point expectations, and usage. Index both supplied tables by final roller tier independently. Verify production against independent ordered raw-tuple counts and default/custom expectations. Shared limits, memory and cancellation include typed preparation, enumeration and mapping.
- **P09-G Native interchange** (`probability,serde`): add versioned, bounded, exact native probability codecs without changing existing native contracts or requiring a concrete format in production. G1 generic finite PMFs, lossless fraction field codec, limits/usage; G2 concrete profile keys and typed 4Faam6 statistics with validated reconstruction, analytical definitions where applicable. Encoded usage is unauthenticated diagnostics, never a budget/hint/authorization to skip reconstruction checks. Arbitrary generic outcome payloads remain subject to the supplied Serde type's own bounds.
- **P09-H Web and gates**: Add separate versioned official JS/TS probability transport, verify mixed feature configurations, native/WASM parity, actual Node/browser behavior, budgets and provisional defaults via benchmarks. Do not claim process-wide memory bounds or browser cancellation without the required application mechanism.
