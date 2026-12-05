# 4Faam Dice Engine

Target version: `0.1.0`. **Phases 1–9 are accepted; Phase 10 (release validation and packaging) remains open.** Local package, audit, and runtime checks have passed as recorded below, but this is not public-release authorization or a supported-platform declaration. No package has been published; local candidates remain for validation only while external release gates are pending.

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
- Phase 10 package, audit, compatibility and release-gate evidence: [release validation](docs/release-validation.md).

The `probability` Cargo feature is opt-in in the core crate; `full` includes it. The WASM wrapper Cargo crate remains `publish = false`. The local npm candidate is `private: true` and is for validation only. Both Cargo crates remain configured `publish = false`.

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

Deterministic output, seed derivation, die sampling, FDN notation, profile schema, and snapshots are distinct versioned contracts; WASM ABI v1 and probability wire version 1 are separately versioned again. See [`docs/DECISIONS.md`](docs/DECISIONS.md) and the [compatibility record](docs/release-validation.md).

## License and contributions

The core library and official wrapper are licensed under the MIT License. The complete license and copyright notice are in [`LICENSE`](LICENSE). Contributions accepted into this project are licensed under these same MIT terms; contributors should submit only material they have the right to contribute. No separate contributor license agreement or additional ownership claim is made here.

On Linux x86-64, the recorded local verification includes Rust/Cargo 1.100.0 feature tests and strict lint/documentation checks; `cargo-deny` 0.22.3 checks for advisories, bans, licenses and sources; and actual pinned Node.js 22.14.0, npm 10.9.2, Firefox 160.0.1, and TypeScript 5.9.3 package/runtime checks. The JavaScript dependency graph had zero third-party dependencies; these policy checks do not replace legal review of third-party obligations. Native Linux ARM64, Windows, macOS, remote CI execution, and broader browser/runtime support have not been verified. The project MIT license and owner-provided attribution are now included in the repository and local package candidates; this does not authorize public release. The owner selected the npm name `fourfaam-dice-engine`; an anonymous registry 404 observation is neither a reservation nor an availability guarantee. See the [release validation record](docs/release-validation.md) for hashes, command details, historical P10-A findings and remaining external gates. Do not publish these artifacts or claim support beyond the runs recorded there.

## Warranty, Liability and Support

Fourfaam Dice Engine is an independently developed open-source software project distributed under the MIT License.

The software is provided on an "AS IS" and "AS AVAILABLE" basis.

- No warranty, guarantee of correctness, or fitness for any particular purpose is provided. No guarantee of reliability is provided.
- No commitment is made to ongoing development, maintenance, technical support, security updates, bug fixes, or backward compatibility.
- The maintainer may modify, discontinue, archive, or cease maintaining the project at any time.
- Users are responsible for independently evaluating, testing, validating, and determining the suitability of the software for their intended applications. Users are also responsible for complying with applicable regulations.
- The software has not been certified for safety-critical, regulated, financial, gambling, medical, or other high-risk applications.
- No service-level agreement or contractual support arrangement is provided.
- Contributions, issue reports, and feature requests may be accepted or declined at the maintainer's discretion.

Nothing in this notice modifies the permissions granted by the MIT License or excludes liability that cannot lawfully be excluded.

All disclaimers in this notice apply only to the extent permitted by applicable law.

See the LICENSE file for the applicable licensing terms.
