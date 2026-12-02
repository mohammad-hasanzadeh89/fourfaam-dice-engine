# 4Faam Dice Engine

Target public release: 0.1.0. **Phase 1 implementation includes deterministic RNG, seeds/streams/snapshots, universal dice/sampling, budgets, and a bare-WASM runtime smoke test; Phase 1 acceptance is still pending.**

Standalone Rust and WASM dice engine. Universal dice and FDN are the foundation; 4Faam6 is a versioned FDN rule profile. Production exact probability analysis is phase 9, not a prerequisite for local game integration.

## Start here

- `docs/specs/` contains the two authoritative, unchanged source documents.
- `AGENTS.md` describes shared rules and the coordinator/worker division.
- `docs/ROADMAP.md` defines the ordered milestones; `task/` holds pending work.
- `PROGRESS.md` is the restart checkpoint. `docs/DECISIONS.md` records version-sensitive implementation decisions.
- `docs/PI-SETUP.md` gives Pop!_OS, Pi and worktree setup steps.
- `START-PHASE-1.md` is the first coordinator prompt.

Phase 1 implements the raw-u64 BYOR contract, ChaCha8, deterministic seed derivation, streams, typed snapshots, universal dice and unbiased sampling, shared errors, and checked limits/budget accounting. See the [foundation contract](docs/phase-1-foundation.md), [RNG contract](docs/phase-1-rng.md), [sampling contract](docs/phase-1-sampling.md), and [bare-WASM runtime smoke test](docs/phase-1-wasm-smoke.md). The smoke test executes the default core on native and bare `wasm32-unknown-unknown` in Node.js; it is not an official web binding or browser-support claim. Phase 1 acceptance remains pending review and required gates. FDN, 4Faam6, production probability analysis, and official WASM/JavaScript/TypeScript bindings are not implemented. Host entropy is opt-in and target-dependent. MIT-only licensing is approved; the actual copyright attribution must be supplied by the owner before publication. The crate remains `publish = false`.
