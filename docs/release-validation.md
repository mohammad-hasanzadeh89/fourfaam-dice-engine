# Local release validation and compatibility

**Status: Phase 10 remains open and is not accepted.** Phases 1–9 are accepted, but this record is not a release approval, supported-platform declaration, or publication authorization. It records successful local packaging, audit, and runtime checks alongside unresolved local review, CI/platform, and attribution/legal gates. The original package and runtime checkpoint below was verified against source commit `6a65779de7f56276cb1a3fbd03dd2e6f9113bf87`; its local artifacts are under the ignored `target/p10-local.9ww7Eho0/` directory. The subsequent web packaging and CI audit checkpoint is recorded separately below. No registry package has been published.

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

The Phase 9 acceptance record (`PROGRESS.md`, D050) reports Linux x86-64 results using Rust/Cargo 1.100.0, Node.js 26.13.0, and Firefox 160.0.1:

- 507 locked/offline workspace tests, formatting, strict workspace Clippy and Rustdoc passed. Its broader recorded matrix includes 22 core native test/strict-Clippy configurations and 20 bare-WASM **compile-only** configurations.
- The legacy bare-WASM Node smoke matched its 433-byte native report. A separate actual Node and Firefox run matched 15 native-reference cases across eight probability operations; usage counters were validated independently rather than compared byte-for-byte across target layouts. The report SHA-256 is `f48b0aed06611bc279e155bdf796f6a15127cafe6a9eec2f4e667db3db488b8b`.
- The release WASM artifact used for that parity report had zero imports, size 2,462,028 bytes, and SHA-256 `d5b4894f7c1ae2f11bc36d68cc4fb3f0b53de5c62cf6afe9ff2af4c2f31467be`. Strict TypeScript checks passed in both optional-property modes. Benchmark and fixture details, limits, and reproduction commands are in the [Phase 9 validation record](phase-9-probability-validation.md).

These results are local observations, not evidence for other operating systems, processor architectures, browsers, or runtime versions. Compile-only target checks do not establish runtime support.

## P10 local packaging and verification

All paths and SHA-256 values below identify local, non-published artifacts from the stated verified source commit. The npm candidate remains explicitly private and `UNLICENSED`; neither artifact is a final distribution package.

### Rust workspace, native feature checks, and WASM compilation

On Linux x86-64 with Rust/Cargo 1.100.0, the locked/offline workspace test run passed all 507 tests. The core test counts were 187 for default, 62 for minimal, and 435 for full; strict Clippy passed for all three core presets. Formatting and strict Rustdoc passed. Bare `wasm32-unknown-unknown` default and minimal core configurations compiled. The native `rng_entropy` test passed with `entropy`, combined `chacha8,entropy` (one comma-joined feature list), and `full` configurations. These are native tests on one host; the bare-WASM checks are compile-only.

### Verified package and staging artifacts

- **Core Cargo archive:** `target/p10-local.9ww7Eho0/cargo-target/package/fourfaam-dice-engine-0.1.0.crate`, SHA-256 `97c910881737d7df5070935eecf79c81b7e58d01ec0fffca2eaab9e051a9c702`. Locked/offline package listing and verification passed. The archive has 115 files, including its self-contained README and byte-identical copies of the three tracked third-party notices. It does **not** contain a final project MIT file or confirmed project attribution. The core crate remains `publish = false`. The package was listed and verified using `cargo package --locked --offline --list -p fourfaam-dice-engine` and `cargo package --locked --offline -p fourfaam-dice-engine`.
- **Private npm candidate:** `target/p10-local.9ww7Eho0/fourfaam-npm-candidate.BdODJGvQ/fourfaam-dice-engine-0.1.0.tgz`, SHA-256 `0d6b92bb4542e6e0088fa99b486af3d2fe83aad5127fddf1f35032d966b0f2f8`. The packed archive contains exactly nine files: `package.json`, README, ESM implementation, `.d.mts` declarations, WASM, local-candidate notice and the three third-party notices. Its synchronized `0.1.0` manifest has `private: true`, `UNLICENSED`, root exports for `.mjs`/`.d.mts`, and the explicit `./wasm` export. The package lock remains source-only and is not in the tarball. The owner selected the npm name `fourfaam-dice-engine`; that does not make the private artifact publishable.
- **Web staging manifest:** `target/p10-local.9ww7Eho0/fourfaam-web-candidate.bQLwGQSH/SHA256SUMS`, SHA-256 `d5c8d2a0d8a8b2b426fd33bc7d31497aa248e0b52a0eb16b18355f054b5e6801`. The staged release WASM SHA-256 is `d5b4894f7c1ae2f11bc36d68cc4fb3f0b53de5c62cf6afe9ff2af4c2f31467be`. Staging is a local candidate only and includes no npm metadata or project license.

The local npm consumer check used actual pinned Node.js 22.14.0 and npm 10.9.2 to install the packed archive offline with scripts disabled. The installed package passed the ABI and exact-`bigint` smoke checks. Broader checks used that installed package: the full TypeScript smoke, with its import rewritten to the package name, passed both strict optional-property modes using TypeScript 5.9.3; the full Node smoke and Web Crypto checks passed; and the browser smoke ran through loopback in Firefox 160.0.1 and validated Web Crypto replay. Node and Firefox also matched all 15 native-reference parity cases. The legacy Node smoke matched its 433-byte native report. All browser and runtime observations are Linux x86-64 only.

### Automated dependency and license inventory

- Isolated `cargo-deny` 0.22.3, invoked as `cargo-deny --locked --offline --all-features check`, passed the unified advisory, ban, license and source checks under the existing lockfile and policy. The wrapper's core dependency now has the exact `=0.1.0` requirement; the path, features, lockfile and `publish = false` are retained. The audit emitted unused allowlist warnings for BSD-3-Clause, ISC and Zlib; no policy was broadened. This is local automated Rust dependency-policy evidence, not a remote CI result or project legal clearance; a policy pass is not an attribution review.
- `license-checker-rseidelsohn` was isolated locally; its installed manifest reports 5.0.1 while its CLI help banner says 4.4.2. The actual installed npm package graph reported only root `UNLICENSED`. An audit using the allowlist MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC and Zlib, excluding only the private root package, passed and found zero JavaScript dependencies. This inventories the dependency graph only; it does not license the project, clear its root `UNLICENSED` metadata, establish final attribution, or replace review of final distribution contents. The §13-required CI npm dependency-license gate definition (P10-G3) and completeness of third-party notices for dependencies linked into WASM (P10-G4) are being checked separately; passing Rust or npm policy audits is not attribution review.

### Updated web package and local CI audit checkpoint

At `70161eee7654496f8803d931412cf90792f8f2db`, the private web archive gained a grouped record preserving upstream MIT text for linked Cargo dependencies and conservative proc-macro coverage. The Node 22.14.0/npm 10.9.2 stage, pack and installed-graph audit passed locally. The updated ten-file archive is `target/p10-g3-g4a.CEVfF39E/fourfaam-npm-candidate.wprQ0CiH/fourfaam-dice-engine-0.1.0.tgz`, SHA-256 `22183fc809d8189838a24cd3941d3fccf49edd857d04c8ef7fe8e68166527052`; its stage manifest is `target/p10-g3-g4a.CEVfF39E/fourfaam-web-candidate.Au1G3aqV/SHA256SUMS`, SHA-256 `c2d69d56f9445f2331e5ebd073777e9d6baf4dbe148fa237c1a9c32e30171b99`. The WASM bytes are unchanged. The release workflow now defines the offline audit step; no remote run was performed. Independent candidate review and separate Rust sysroot notice review remain open.

### Historical P10-A preflight (superseded where noted)

P10-A was an initial preflight before P10-E through P10-G. Its findings remain historically accurate for that earlier package state, not the current local evidence: the then-verified core archive had 111 files and lacked README and third-party notice copies; there was no npm manifest or lockfile; `cargo-deny` was not installed; and a wrapper Cargo package attempt failed because the core path dependency was unversioned. P10-E superseded the core archive omissions with the 115-file README-and-notices package above. P10-F added and tested the private npm candidate. P10-G added isolated audits, and P10-G1 fixed the wildcard dependency finding with exact `=0.1.0` without changing features, lockfile, or publication flags. The historical Cargo packaging failure is not evidence that the private wrapper is a distribution-ready Cargo crate.

P10-A also had no runtime evidence for native Linux ARM64, Windows, or macOS and no remote CI result. Those gaps remain open; the additional local Linux x86-64 results above do not supersede them.

## Reproducible focused local checks

Run from the repository root with locked dependencies already cached. These commands do not install dependencies or establish support beyond the environment where they run.

```sh
cargo fmt --all -- --check
cargo test --workspace --locked --offline
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
RUSTDOCFLAGS='-D warnings' cargo doc --locked --offline --workspace --no-deps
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

For local web staging and npm candidate packing, first build the release WASM. Both scripts require caller-provided base directories that already exist and create fresh private child directories; they do not publish:

```sh
./scripts/stage-web-candidate.sh \
  target/wasm32-unknown-unknown/release/fourfaam_dice_engine_wasm.wasm \
  "$EXISTING_STAGE_BASE"
./scripts/pack-web-candidate.sh "$VERIFIED_STAGE_DIRECTORY" \
  "$EXISTING_ARTIFACT_BASE"
```

With a TypeScript compiler already available, check the source declaration fixture:

```sh
tsc --noEmit --strict --target ES2022 --module NodeNext \
  --moduleResolution NodeNext \
  crates/fourfaam-dice-engine-wasm/js/type-smoke.mts
```

The offline consumer install above exercised the packed tarball through its installed package exports. TypeScript resolved the declarations from the installed package; Node and Firefox smoke and parity used its installed WASM. For Phase 9 probability parity and benchmark commands, see the linked [Phase 9 validation record](phase-9-probability-validation.md); those require the indicated runtimes. Running any command on another host creates evidence only for that run and does not by itself revise support claims.

## Remaining release gates and next steps

1. Obtain owner confirmation of the exact copyright holder and literal attribution for the approved 2026 MIT text. Do not copy the unresolved `[COPYRIGHT HOLDER]` placeholder. Regenerate and re-verify licensed core and npm artifacts with the approved text and retained third-party notices. Until then, the current verified artifacts are not distributable.
2. The owner selected `fourfaam-dice-engine`, but no registry identity is reserved. Anonymous root registry GETs to npm and crates.io returned HTTP 404 on 2026-12-04 22:31 UTC. This is a time-bound observation, not a guarantee of availability or reservation. Both Cargo crates remain `publish = false`; no publication is authorized.
3. When `.github/workflows/release-validation.yml` is available on the default branch in an authorized repository, dispatch it against the exact final commit SHA. Its 12 native preset jobs (Linux x64, Linux ARM64, Windows x64, and macOS ARM64, each with default/minimal/full core presets) are defined but have not run remotely. Require the actual pinned Node.js 22.14.0 and Firefox web evidence from the workflow as well; a workflow definition or local Linux run is not remote evidence.
4. On that same exact SHA, obtain a passing run of the existing [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) Rust and dependency-policy checks. Supplement the defined release matrix with evidence for supported native entropy variants and the browser-smoke Web Crypto/replay path. Keep every operating-system, architecture, browser and runtime claim limited to actual successful runs.
5. Complete and verify the §13-required CI npm dependency-license gate definition (P10-G3), separately from the successful local npm graph audit. The gate must check the actual installed packed graph and fail closed as specified; its definition and behavior remain under separate review.
6. Complete the separate P10-G4 review of third-party notice completeness for Rust dependencies linked into the WASM artifact. Passing the Rust license-policy audit and finding no third-party JavaScript dependencies do not establish complete linked-WASM attribution or notice coverage.

No remote CI execution, registry reservation, deployment, package publication, or public release is authorized or recorded. Phase 10 and the publication decision remain open.
