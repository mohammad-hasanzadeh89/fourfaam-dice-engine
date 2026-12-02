# Implementation decision log

Record implementation-sensitive decisions here with rationale, spec section, version and test evidence. Never reinterpret the normative standard rules. Entries distinguish scaffold decisions from implemented versioned contracts.

- D000: Initial Cargo workspace with one empty core member, edition 2024/resolver 3; MSRV and toolchain pin to be decided/tested in phase 1. No dependency versions or feature flags selected yet. WASM wrapper deferred until needed; early target checks still required.
- D001: MIT-only licensing per specification; copyright attribution reserved. `publish = false` until owner approval.
- D002: Local project Pi agents and isolated worktrees. No modification to global settings. Agent IDs resolved locally and explicitly pinned before use.

- D003 (Phase 1 foundation): `RawU64Rng` is the BYOR seam; the rand_core adapter makes exactly one provider `next_u64` call per raw request. Checked per-operation counters separate logical draws, raw candidates (including rejects), and work. Default features omit opt-in native entropy, so the bare default/minimal WASM core has no JS backend. See `docs/phase-1-foundation.md` and `76fdd8b`.
- D004 (Phase 1 license review): under §13, admit `Unicode-3.0` only for `unicode-ident`, retain its upstream notice, and re-review on lockfile version changes. Locked metadata and independent license-text review are evidence; automated `cargo-deny` remains unverified locally. See `d1e1a9d`.
- D005 (Phase 1 RNG/derivation/snapshot v1): raw seeds are exact 32-byte values; integer, UTF-8 and child seeds use separately tagged, domain-prefixed BLAKE3 inputs with fixed little-endian lengths/integers. Numeric ChaCha streams do not modify the seed. A raw word consumes two little-first 32-bit words; typed snapshots record version IDs, seed, stream and a validated position modulo `2^68`. Opt-in host entropy returns recordable bytes or a structured error; bare WASM has no entropy backend. See `docs/phase-1-rng.md`, `c6806b7`, and the forthcoming independent vector results.

## Entry template

- ID / date / phase / status:
- Decision / alternatives / rationale:
- Applicable specification sections:
- Observable determinism or API impact / version:
- Evidence / tests / unresolved limitations:
