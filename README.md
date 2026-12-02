# 4Faam Dice Engine

Target public release: 0.1.0. **Scaffold only; no dice functionality implemented.**

Standalone Rust and WASM dice engine. Universal dice and FDN are the foundation; 4Faam6 is a versioned FDN rule profile. Production exact probability analysis is phase 9, not a prerequisite for local game integration.

## Start here

- `docs/specs/` contains the two authoritative, unchanged source documents.
- `AGENTS.md` describes shared rules and the coordinator/worker division.
- `docs/ROADMAP.md` defines the ordered milestones; `task/` holds pending work.
- `PROGRESS.md` is the restart checkpoint. `docs/DECISIONS.md` records version-sensitive implementation decisions.
- `docs/PI-SETUP.md` gives Pop!_OS, Pi and worktree setup steps.
- `START-PHASE-1.md` is the first coordinator prompt.

The workspace intentionally has no dependencies and no production implementation. The WASM wrapper is added when useful, with early core WASM smoke tests. MIT-only licensing is approved; the actual copyright attribution must be supplied by the owner before publication. Do not publish from this scaffold (`publish = false`).
