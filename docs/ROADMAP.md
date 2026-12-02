# Development roadmap

Authoritative sequence: technical spec v3 §14. Each phase is independently usable, but is not a complete public release. Tests, documentation, limits, compatibility and licensing run throughout. Only one phase is authorized at a time by default.

| Phase | Deliverable | Gate / local use |
|---|---|---|
| 01 | RNG + universal dice | Deterministic, unbiased rolling and randomness; local game integration possible |
| 02 | FDN language | Composable expressions, exact primitives, operators, traces |
| 03 | Numerical utilities | Shared scaling and full rounding policies |
| 04 | FDN-defined 4Faam6 | Canonical profile; exhaustive independent conformance |
| 05 | Outcome tables | Independent tables, generic mapping, combat foundation |
| 06 | Polymorphic API | Consistent explicit-RNG and stateful interfaces |
| 07 | Serialization | Versioned snapshots and validated portable public data |
| 08 | WASM/JS/TS | Browser/Node rolling, profile and state parity |
| 09 | Exact probability | Exact finite and required infinite queries, budgets, web parity |
| 10 | Release | Full acceptance gates; owner authorizes publication |

Phase 2 introduces minimum exact arithmetic and rounding primitives required by FDN. Phase 1 includes snapshot primitives and WASM compile checks; phase 7 completes serialization. Establish a small stable contract before parallel work. Use local Cargo path dependencies or pinned source revisions after accepted milestones.
