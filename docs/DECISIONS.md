# Implementation decision log

Record implementation-sensitive decisions here with rationale, spec section, version and test evidence. Never reinterpret the normative standard rules. Entries distinguish scaffold decisions from implemented versioned contracts.

- D000: Initial Cargo workspace with one empty core member, edition 2024/resolver 3; MSRV and toolchain pin to be decided/tested in phase 1. No dependency versions or feature flags selected yet. WASM wrapper deferred until needed; early target checks still required.
- D001: MIT-only licensing per specification; copyright attribution reserved. `publish = false` until owner approval.
- D002: Local project Pi agents and isolated worktrees. No modification to global settings. Agent IDs resolved locally and explicitly pinned before use.

- D003 (Phase 1 foundation): `RawU64Rng` is the BYOR seam; the rand_core adapter makes exactly one provider `next_u64` call per raw request. Checked per-operation counters separate logical draws, raw candidates (including rejects), and work. Default features omit opt-in native entropy, so the bare default/minimal WASM core has no JS backend. See `docs/phase-1-foundation.md` and `76fdd8b`.
- D004 (Phase 1 license review): under §13, admit `Unicode-3.0` only for `unicode-ident`, retain its upstream notice, and re-review on lockfile version changes. Locked metadata and independent license-text review are evidence; automated `cargo-deny` remains unverified locally. See `d1e1a9d`.
- D005 (Phase 1 RNG/derivation/snapshot v1): raw seeds are exact 32-byte values; integer, UTF-8 and child seeds use separately tagged, domain-prefixed BLAKE3 inputs with fixed little-endian lengths/integers. Numeric ChaCha streams do not modify the seed. A raw word consumes two little-first 32-bit words; typed snapshots record version IDs, seed, stream and a validated position modulo `2^68`. Opt-in host entropy returns recordable bytes or a structured error; bare WASM has no entropy backend. See `docs/phase-1-rng.md`, `c6806b7`, and `docs/phase-1-rng-vectors.md` (`34104e1`).

- D006 (Phase 1 sampling v1): for bound `n` in `1..=2^64`, return the high half of `raw*n` only when the low half is at least `2^64 mod n`. One logical draw spans all of its candidates; deterministic outcomes skip raw calls, and each attempted raw candidate charges work, with actual provider calls separately counted. Bulk operations preflight known minima before RNG; no rollback after runtime failure. Weighted mapping follows input order; Fisher–Yates consumes choices in descending index order. See `docs/phase-1-sampling.md`, `a069793`, and the independent equal-preimage/boundary tests in `9d88b45`.
- D007 (Phase 1 target verification): bare `wasm32-unknown-unknown` runs the same default-core scenario as the native build via a test-only Node harness, without JS entropy or official bindings. Compare complete reports, not just module load; see `docs/phase-1-wasm-smoke.md` and `46bdf51`.

- D008 (Phase 2 FDN v1): one immutable flat typed AST for parsed and programmatic expressions, iterative parsing/evaluation under resource caps, typed child order for RNG, lossless canonical spelling (or explicit representability error), checked bounded rational results, and explicit trace accounting. See the Phase 2 grammar/AST/evaluation/tooling docs and accepted `6ea7aea`.
- D009 (Phase 3 numerical policy): percentage is an exact signed integer over 100, reduced before the existing checked multiplication. Both scale helpers return an unrounded rational; the caller explicitly quantizes. `FOURFAAM6_ROUNDING_CONFIG` uses Half Up by magnitude with minimum 1 for nonzero values; generic FDN remains Half Up by magnitude without a minimum. This shares one rounding implementation and leaves game effect policy outside the core. See technical §§6, 14.1, 16.5 and 17.4, functional §4.1, `docs/phase-3-numerical.md`, and accepted `4b07f3a`.

- D010 (Phase 4 FDN profile v1): reusable immutable typed IR owns bounded, fixed unmodified FDN pool declarations; preview necessarily demanded pure work and known input errors without evaluating unknown lazy branches. Ordered declarations share the canonical FDN sampling/trace counters and feed the same binding evaluator as manual values. `fourfaam.engine/4faam6@1` is one retained `4d6` AST with declarative ordered G/W/B/R roles and 33 shared outputs; the typed adapter widens bounded `i64` options into the generic `i128` profile and maps facts, never recomputing rules. Natural critical, effective critical tier, and original harmful effect coordinates are distinct. See technical §17, `docs/phase-4-*.md`, and the accepted `d72cb12` conformance and smoke evidence in `PROGRESS.md`. Official interchange and bindings remain later milestones.

- D011 (Phase 5 outcome tables): `OutcomeTable<T>` contains `[T; 8]`, so safe construction enforces cardinality without requiring `Copy` or heap allocation. Direct/save percentage tables have separate defaults and replacement methods; both select the final roller tier index. Explicit compatibility lookup alone selects the inverted effect coordinates. Exact scaling delegates to Phase 3 and requires explicit quantization; neither lookup nor scaling rerolls or changes critical facts. See v3 §§17.4–5, `docs/phase-5-outcomes.md`, and accepted `32964d52`.

- D012 (Phase 6 roll request dispatch): sealed static `RollRequest` preserves each operation's result/error types. Explicit and stateful entry points use the same path and reuse borrowed definitions. For each shared dice cap, `None` is unbounded and the strictest present bound wins across request/config/engine without replacing expression, trace, or rounding options. Generic profile sampling remains an explicit first stage before the pure borrowed binding evaluator; manual resolution and table selection remain RNG-free. See technical §10, `docs/phase-6-unified-api.md`, and accepted `01a1c77`.

## Entry template

- ID / date / phase / status:
- Decision / alternatives / rationale:
- Applicable specification sections:
- Observable determinism or API impact / version:
- Evidence / tests / unresolved limitations:
