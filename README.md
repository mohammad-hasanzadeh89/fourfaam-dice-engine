# 4Faam Dice Engine

Target version: `0.1.0`. **Phases 1–9 are accepted; Phase 10 (release validation and packaging) is open.** This is not a release-readiness or platform-support claim. No package has been published.

A deterministic Rust dice engine with FDN evaluation, the versioned 4Faam6 profile, exact probability analysis, and a private bare-WASM/JavaScript interface. 4Faam6 is a declarative FDN profile over the common evaluator, not a second resolver. The optional probability feature covers universal dice, finite FDN expressions, analytical exploding dice, generic profiles, and typed 4Faam6 statistics; the private JS/TS API exposes eight probability operations. Probability analysis is exact and separate from rolling: it consumes no RNG state and does not approximate.

## Start here

- [`docs/ROADMAP.md`](docs/ROADMAP.md) — ordered milestones.
- [`PROGRESS.md`](PROGRESS.md) — acceptance checkpoint and recorded verification.
- [`docs/DECISIONS.md`](docs/DECISIONS.md) — distinct deterministic, schema, and ABI version contracts.
- [`docs/PI-SETUP.md`](docs/PI-SETUP.md) — local development setup (not a release-support matrix).
- [`docs/specs/`](docs/specs/) — authoritative specifications; unchanged by Phase 10 documentation work.

## Capabilities and local guides

- Core RNG, unbiased sampling, dice, resource budgets and portable snapshots: [foundation](docs/phase-1-foundation.md), [RNG](docs/phase-1-rng.md), [sampling](docs/phase-1-sampling.md), [bare-WASM smoke](docs/phase-1-wasm-smoke.md).
- FDN v1 parsing, exact evaluation, formatting and bounded traces: [grammar](docs/phase-2-fdn-grammar.md), [evaluation](docs/phase-2-fdn-evaluation.md), [tooling](docs/phase-2-fdn-tooling.md).
- Exact numerical policy and 4Faam6: [numerical utilities](docs/phase-3-numerical.md), [4Faam6 profile](docs/phase-4-fourfaam6-profile.md), [unified API](docs/phase-6-unified-api.md), [portable Serde contracts](docs/phase-7-foundation-serde.md).
- Private WASM/JS/TS interface and its bounded compatibility evidence: [ABI and transport](docs/phase-8-wasm-transport.md), [Phase 9 probability APIs](docs/phase-9-probability-wasm.md), [local parity and benchmark record](docs/phase-9-probability-validation.md).
- Phase 10 evidence and reproducible local checks: [release validation](docs/release-validation.md).

The `probability` Cargo feature is opt-in in the core crate; `full` includes it. The private WASM wrapper enables probability and its fixed feature set. Wrapper code is not an npm package and remains `publish = false`; both crates are currently configured `publish = false`.

## Focused local checks

Run from the repository root with the locked Rust dependencies already cached. These commands do not install dependencies or establish support beyond the environment where they run:

```sh
cargo fmt --all -- --check
cargo test --workspace --locked --offline
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
```

For the private WASM wrapper and the existing Node smoke (requires the target and Node already available):

```sh
cargo build --locked --offline --release \
  --target wasm32-unknown-unknown -p fourfaam-dice-engine-wasm --lib
node crates/fourfaam-dice-engine-wasm/js/node-smoke.mjs \
  target/wasm32-unknown-unknown/release/fourfaam_dice_engine_wasm.wasm
```

## Compatibility and release status

Deterministic output, seed derivation, die sampling, FDN notation, profile schema, and snapshots are distinct versioned contracts; WASM ABI v1 and probability wire version 1 are separately versioned again. See [`docs/DECISIONS.md`](docs/DECISIONS.md) and the [compatibility record](docs/release-validation.md). Local Node/Firefox evidence is Linux x86-64 only. Native Linux ARM64, Windows, macOS, a broader browser/runtime matrix, remote CI, a complete automated dependency/legal audit, and distribution packaging remain unverified. Correct owner-supplied copyright attribution, legal notices in artifacts, and any package identity are unresolved. Do not treat the current local artifacts as release-ready or publish them.
