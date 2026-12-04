# Local release validation and compatibility

**Status: Phase 10 is open.** Phases 1–9 are accepted, but this record is not a release approval, supported-platform declaration, or publication authorization. It documents already recorded Phase 9 results and the P10-A local preflight; this documentation-only P10-B work adds no external tests and changes no specification.

## Compatibility contracts

Version numbers belong to separate contracts; one version does not imply or substitute for another.

| Contract | Version | Meaning |
|---|---:|---|
| `RNG_CONTRACT_VERSION` | 1 | Raw RNG and generator output behavior. |
| `SEED_DERIVATION_VERSION` | 1 | Canonical seed derivation inputs and encoding. |
| `DICE_SAMPLING_VERSION` | 1 | Integer-to-die mapping and raw-word consumption order. |
| `MATHEMATICAL_RULES_VERSION` | 1 | Engine mathematical evaluation rules. |
| `FDN_NOTATION_VERSION` | 1 | FDN notation semantics. |
| `FDN_RULE_PROFILE_SCHEMA_VERSION` | 1 | Generic FDN rule-profile schema. |
| `SNAPSHOT_SCHEMA_VERSION` | 1 | Portable RNG snapshot data; snapshots also identify their RNG and sampling contract versions. |
| `fourfaam.engine/4faam6@1` | 1 | Bundled 4Faam6 FDN profile identity, evaluated by the common profile engine. |
| WASM `ABI_VERSION` | 1 | Private wrapper transport envelope and operations. |
| Probability `probability_version` | 1 | Probability request/response contract, distinct from ABI version and native Serde schemas. |

Native Serde DTO schemas also have their own versioned contracts. A versioned value is validated as that contract; version labels do not establish that it is compatible with every later schema, codec, platform, or artifact. See [the decision log](DECISIONS.md), [Phase 1 RNG and sampling contracts](phase-1-rng.md), [Phase 7 wire contracts](phase-7-foundation-serde.md), [Phase 8 ABI](phase-8-wasm-transport.md), and [Phase 9 probability ABI](phase-9-probability-wasm.md).

## Accepted Phase 9 evidence

The Phase 9 acceptance record (`PROGRESS.md`, D050) reports, on Linux x86-64, Rust/Cargo 1.100.0, Node.js 26.13.0, and Firefox 160.0.1:

- 507 locked/offline workspace tests, formatting, strict workspace Clippy and Rustdoc passed. The wider recorded matrix includes 22 core native test/strict-Clippy configurations and 20 bare-WASM **compile-only** configurations.
- The legacy bare-WASM Node smoke matched its 433-byte native report. A separate actual Node and Firefox run matched 15 native-reference cases across eight probability operations; usage counters were validated independently rather than compared byte-for-byte across target layouts. The report SHA-256 is `f48b0aed06611bc279e155bdf796f6a15127cafe6a9eec2f4e667db3db488b8b`.
- The release WASM artifact used for that parity report had zero imports, size 2,462,028 bytes, SHA-256 `d5b4894f7c1ae2f11bc36d68cc4fb3f0b53de5c62cf6afe9ff2af4c2f31467be`. Strict TypeScript checks passed in both optional-property modes. Benchmark and fixture details, limits, and reproduction commands are in the [Phase 9 validation record](phase-9-probability-validation.md).

These are local observations, not evidence for other operating systems, processor architectures, browsers, or runtime versions. Compile-only target checks do not establish runtime support.

## P10-A local package preflight

The independent preflight used locked/offline Cargo and local artifacts only (`PROGRESS.md`, last Phase 10 entry; scope in [`task/10-release.md`](../task/10-release.md)). It successfully listed and verified the core Cargo package locally: 111 files, about 2.2 MiB unpacked and 401.4 KiB compressed. The inspected archive does **not** contain final project attribution, third-party notices, a README, or project documentation. Thus successful local core archive verification is not a complete or legally final distribution package.

The WASM/JS wrapper remains private and `publish = false`. Its local Cargo package attempt exits 101 because its core dependency is an unversioned path dependency. This does not make Cargo packaging the intended wrapper distribution form; no npm package form or identity has been selected. P10-A also found no npm metadata/lockfile, no installed `cargo-deny` (`cargo deny check --all-features` exits 101), and no Git remote or remote CI evidence. Its local release WASM build and actual Node smoke passed. These findings do not establish automated auditing, CI, or a full distribution.

## Reproducible focused local checks

Run from the repository root with locked dependencies already cached. Commands below use no package installation or network access; target/runtime commands need those tools already available.

```sh
cargo fmt --all -- --check
cargo test --workspace --locked --offline
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --locked --offline -p fourfaam-dice-engine --features probability
```

The existing bare-WASM deterministic Node smoke and private wrapper Node smoke are:

```sh
./scripts/phase-1-wasm-smoke.sh
cargo build --locked --offline --release --target wasm32-unknown-unknown \
  -p fourfaam-dice-engine-wasm --lib
node crates/fourfaam-dice-engine-wasm/js/node-smoke.mjs \
  target/wasm32-unknown-unknown/release/fourfaam_dice_engine_wasm.wasm
```

With a TypeScript compiler already available, check the declaration fixture:

```sh
tsc --noEmit --strict --target ES2022 --module NodeNext \
  --moduleResolution NodeNext \
  crates/fourfaam-dice-engine-wasm/js/type-smoke.mts
```

For the previously recorded probability parity and benchmark commands, see the linked [Phase 9 validation record](phase-9-probability-validation.md); those require the indicated local Node and Firefox runtimes. Running any command on another host creates evidence only for that run and does not by itself revise support claims.

## Unresolved release gates

- No local runtime evidence for native Linux ARM64, Windows, or macOS; no comprehensive browser/runtime or supported-entropy matrix. Phase 9 runtime parity is limited to the named Linux x86-64 Node and Firefox versions.
- Remote CI has not been observed executing and passing. No complete automated Rust dependency/advisory/license/source audit or npm license audit is recorded; `cargo-deny` is unavailable locally.
- Final MIT attribution/copyright holder and year must come from the owner. Do not invent attribution or treat repository license metadata as final legal text. The core archive must include the final project license and applicable third-party notices and documentation before any distribution decision.
- No npm name is selected or reserved; the wrapper is private. No registry identity, publication, deployment, or public release is authorized by this record.

P10-B did not run new external tests, alter source code, change release claims, or modify either authoritative specification. Phase 10 and the publication decision remain open.
