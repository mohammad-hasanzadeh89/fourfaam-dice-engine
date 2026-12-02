# Implementation decision log

Record implementation-sensitive decisions here with rationale, spec section, version and test evidence. Never reinterpret the normative standard rules. Entries below describe the scaffold, not finalized runtime contracts.

- D000: Initial Cargo workspace with one empty core member, edition 2024/resolver 3; MSRV and toolchain pin to be decided/tested in phase 1. No dependency versions or feature flags selected yet. WASM wrapper deferred until needed; early target checks still required.
- D001: MIT-only licensing per specification; copyright attribution reserved. `publish = false` until owner approval.
- D002: Local project Pi agents and isolated worktrees. No modification to global settings. Agent IDs resolved locally and explicitly pinned before use.

## Entry template

- ID / date / phase / status:
- Decision / alternatives / rationale:
- Applicable specification sections:
- Observable determinism or API impact / version:
- Evidence / tests / unresolved limitations:
