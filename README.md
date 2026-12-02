# 4Faam Dice Engine

Target public release: 0.1.0. **Phase 1 foundation; dice sampling and generator implementations are in progress.**

Standalone Rust and WASM dice engine. Universal dice and FDN are the foundation; 4Faam6 is a versioned FDN rule profile. Production exact probability analysis is phase 9, not a prerequisite for local game integration.

## Start here

- `docs/specs/` contains the two authoritative, unchanged source documents.
- `AGENTS.md` describes shared rules and the coordinator/worker division.
- `docs/ROADMAP.md` defines the ordered milestones; `task/` holds pending work.
- `PROGRESS.md` is the restart checkpoint. `docs/DECISIONS.md` records version-sensitive implementation decisions.
- `docs/PI-SETUP.md` gives Pop!_OS, Pi and worktree setup steps.
- `START-PHASE-1.md` is the first coordinator prompt.

The Phase 1 foundation exposes the raw-u64 BYOR contract, a `rand_core` adapter, shared errors, checked limits/budget accounting, deterministic contract version names, and a dependency/license policy. See [the foundation contract](docs/phase-1-foundation.md) for feature edges, target support, and accounting rules. Dice sampling, ChaCha8 generation, seeds, derivation, entropy APIs, snapshots, and later engine features are not implemented yet. MIT-only licensing is approved; the actual copyright attribution must be supplied by the owner before publication. The crate remains `publish = false`.
