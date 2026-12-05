# Local release validation and compatibility

**Status: Phase 10 remains open and is not accepted.** Phases 1–9 are accepted, but this record is not a release approval, supported-platform declaration, or publication authorization. The [current MIT-licensed local candidate](#current-mit-licensed-local-candidate-p10-i) includes the warranty, liability and support notice in both packaged READMEs. External platform, remote CI and supplemental entropy gates remain unverified. The original package and runtime checkpoint below was verified against source commit `6a65779de7f56276cb1a3fbd03dd2e6f9113bf87`; its local artifacts are under the ignored `target/p10-local.9ww7Eho0/` directory. The subsequent web packaging and CI audit checkpoint is recorded separately below. No registry package has been published.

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

## Historical P10 local packaging and verification before owner attribution

These paths and SHA-256 values identify the original local, unpublished artifacts from the stated checkpoint. Its npm candidate was explicitly private and `UNLICENSED`; these older artifacts lack the approved project license and must not be used as the licensed candidate.

### Rust workspace, native feature checks, and WASM compilation

On Linux x86-64 with Rust/Cargo 1.100.0, the locked/offline workspace test run passed all 507 tests. The core test counts were 187 for default, 62 for minimal, and 435 for full; strict Clippy passed for all three core presets. Formatting and strict Rustdoc passed. Bare `wasm32-unknown-unknown` default and minimal core configurations compiled. The native `rng_entropy` test passed with `entropy`, combined `chacha8,entropy` (one comma-joined feature list), and `full` configurations. These are native tests on one host; the bare-WASM checks are compile-only.

### Verified package and staging artifacts

- **Core Cargo archive:** `target/p10-local.9ww7Eho0/cargo-target/package/fourfaam-dice-engine-0.1.0.crate`, SHA-256 `97c910881737d7df5070935eecf79c81b7e58d01ec0fffca2eaab9e051a9c702`. Locked/offline package listing and verification passed. The archive has 115 files, including its self-contained README and byte-identical copies of the three tracked third-party notices. It does **not** contain a final project MIT file or confirmed project attribution. The core crate remains `publish = false`. The package was listed and verified using `cargo package --locked --offline --list -p fourfaam-dice-engine` and `cargo package --locked --offline -p fourfaam-dice-engine`.
- **Private npm candidate:** `target/p10-local.9ww7Eho0/fourfaam-npm-candidate.BdODJGvQ/fourfaam-dice-engine-0.1.0.tgz`, SHA-256 `0d6b92bb4542e6e0088fa99b486af3d2fe83aad5127fddf1f35032d966b0f2f8`. The packed archive contains exactly nine files: `package.json`, README, ESM implementation, `.d.mts` declarations, WASM, local-candidate notice and the three third-party notices. Its synchronized `0.1.0` manifest has `private: true`, `UNLICENSED`, root exports for `.mjs`/`.d.mts`, and the explicit `./wasm` export. The package lock remains source-only and is not in the tarball. The owner selected the npm name `fourfaam-dice-engine`; that does not make the private artifact publishable.
- **Web staging manifest:** `target/p10-local.9ww7Eho0/fourfaam-web-candidate.bQLwGQSH/SHA256SUMS`, SHA-256 `d5c8d2a0d8a8b2b426fd33bc7d31497aa248e0b52a0eb16b18355f054b5e6801`. The staged release WASM SHA-256 is `d5b4894f7c1ae2f11bc36d68cc4fb3f0b53de5c62cf6afe9ff2af4c2f31467be`. Staging is a local candidate only and includes no npm metadata or project license.

The local npm consumer check used actual pinned Node.js 22.14.0 and npm 10.9.2 to install the packed archive offline with scripts disabled. The installed package passed the ABI and exact-`bigint` smoke checks. Broader checks used that installed package: the full TypeScript smoke, with its import rewritten to the package name, passed both strict optional-property modes using TypeScript 5.9.3; the full Node smoke and Web Crypto checks passed; and the browser smoke ran through loopback in Firefox 160.0.1 and validated Web Crypto replay. Node and Firefox also matched all 15 native-reference parity cases. The legacy Node smoke matched its 433-byte native report. All browser and runtime observations are Linux x86-64 only.

### Automated dependency and license inventory

- Isolated `cargo-deny` 0.22.3, invoked as `cargo-deny --locked --offline --all-features check`, passed the unified advisory, ban, license and source checks under the existing lockfile and policy. The wrapper's core dependency now has the exact `=0.1.0` requirement; the path, features, lockfile and `publish = false` are retained. The audit emitted unused allowlist warnings for BSD-3-Clause, ISC and Zlib; no policy was broadened. This is local automated Rust dependency-policy evidence, not a remote CI result or project legal clearance; a policy pass is not an attribution review.
- `license-checker-rseidelsohn` was isolated locally; its installed manifest reports 5.0.1 while its CLI help banner says 4.4.2. The actual installed npm package graph reported only root `UNLICENSED`. An audit using the allowlist MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC and Zlib, excluding only the private root package, passed and found zero JavaScript dependencies. This inventories the dependency graph only; it does not license the project, clear its root `UNLICENSED` metadata, establish final attribution, or replace review of final distribution contents. The §13-required CI npm dependency-license gate definition (P10-G3) and the separate P10-G4 notice work were independently verified at the later checkpoints below; no remote CI passed or legal clearance is implied.

### Updated web package and local CI audit checkpoint

At `70161eee7654496f8803d931412cf90792f8f2db`, the private web archive gained a grouped record preserving upstream MIT text for linked Cargo dependencies and conservative proc-macro coverage. The Node 22.14.0/npm 10.9.2 stage, pack and installed-graph audit passed locally. The updated ten-file archive is `target/p10-g3-g4a.CEVfF39E/fourfaam-npm-candidate.wprQ0CiH/fourfaam-dice-engine-0.1.0.tgz`, SHA-256 `22183fc809d8189838a24cd3941d3fccf49edd857d04c8ef7fe8e68166527052`; its stage manifest is `target/p10-g3-g4a.CEVfF39E/fourfaam-web-candidate.Au1G3aqV/SHA256SUMS`, SHA-256 `c2d69d56f9445f2331e5ebd073777e9d6baf4dbe148fa237c1a9c32e30171b99`. The WASM bytes are unchanged. The release workflow now defines the offline audit step; no remote run was performed. Independent review of this checkpoint found no actionable defects and verified the grouped upstream Cargo license bytes, actual archive and offline graph audit.

### Updated private candidate with Rust runtime notices

At `df51a93be7f69206c34582857e942318399a19aa`, the web package also carries six verbatim files from the installed Rust 1.100.0 standard-library materials plus their provenance record. The official copyright inventory is broader than the linked WASM; preserving it does not assert that every listed component was linked. These runtime notices are separate from the Cargo dependency notices and the still-missing project MIT license. The upstream HTML’s original whitespace is retained for byte identity.

| Local artifact (under `target/p10-private-final.gbx9PMwK/`) | SHA-256 |
|---|---|
| `cargo-target/package/fourfaam-dice-engine-0.1.0.crate` | `152fffbca0c5e0461004914d4e4f6dd491d2e97f30b5e8f99897b204e164e19b` |
| `fourfaam-npm-candidate.ghH1VcJG/fourfaam-dice-engine-0.1.0.tgz` | `6466b65681bdf6730e68ea2c98a97d2f4983fdce5b44ca18ab3cf8420ec6ebff` |
| `fourfaam-web-candidate.r8ZQEjBg/SHA256SUMS` | `92159c244c9e9a5b0efe73ae0c13b5b73c01bcb8e65de1c9bc998190990f32df` |

Offline verified Cargo packaging (115 files), private npm packaging (17 files), installed npm graph audit, all-features `cargo-deny`, workspace tests (507), strict Clippy and Rustdoc, and formatting passed. The six packed Rust runtime files match the installed upstream sources byte-for-byte. The installed WASM digest is unchanged; Node 22.14.0 smoke, both strict TypeScript modes, Node/Firefox 15-case native parity, and 433-byte legacy Node parity passed. Logs are adjacent to the artifacts. Independent review found no defects: it reproduced the offline build, stage, pack and installed npm audit; compared all six official files and their hash pins; and rejected a staged notice mutation even after its stage manifest digest was regenerated. The reviewer did not run TypeScript; the coordinator ran both strict modes. Neither package is distributable.

## Current MIT-licensed local candidate (P10-I)

**Frozen for handoff.** Local development is stopped. Resume Phase 10 with external verification only, using the [instructions below](#remaining-release-gates-and-next-steps). Do not use the tip of `dev` as the candidate: commits after the source SHA below update records only.

**Candidate source:** `d5016beb6163097a5111afe43ee6f69372b68274`. This documentation-only candidate supersedes P10-H. The repository, Rust package, and npm package READMEs carry identical “Warranty, Liability and Support” sections. The documentation review clarified that `wasm32-unknown-unknown` is the build target in the npm instructions, not a platform support commitment. No other statement requiring correction was found in the reviewed guides and release records. The MIT license and approved copyright text are unchanged; both Cargo packages still have `publish = false` and npm remains `private: true`.

| Artifact under `target/p10-docs.oRl03nLq/first/` | SHA-256 |
|---|---|
| `cargo-target/package/fourfaam-dice-engine-0.1.0.crate` | `65dca82c2bacbfa3a4d635ff2fcdc7f07eed10c42a4a38abf69c96c514b4820a` |
| `fourfaam-npm-candidate.D7CJgbyq/fourfaam-dice-engine-0.1.0.tgz` | `bf933e3a22befd7428ceb8ca664462b73e36ae9daee3311513a64020572e92a7` |
| `fourfaam-web-candidate.evKPmiEG/SHA256SUMS` | `10090c0b05f0d9991416f7a3aa7d69d56a61073771da5f2c787bf150c050f1eb` |
| `fourfaam-web-candidate.evKPmiEG/fourfaam_dice_engine_wasm.wasm` | `d5b4894f7c1ae2f11bc36d68cc4fb3f0b53de5c62cf6afe9ff2af4c2f31467be` |

Paths in the table are relative to the indicated directory at the repository root. `target/` is Git-ignored: retain the artifact directory and its logs separately if moving the checkout or cleaning build outputs. The approved notice is `Copyright (c) 2026 Mohammad Hasanzadeh`; the unchanged complete MIT license has SHA-256 `dd6ad6256a55755238ff359ef15b82d25d88dfc3fe383b98996c3a84e7dd9784`. The README disclaimer does not modify MIT or add usage restrictions.

With Rust/Cargo 1.100.0, Node 22.14.0, npm 10.9.2, and TypeScript 5.9.3, the locked/offline WASM build, `cargo package --locked --offline --list -p fourfaam-dice-engine`, verified `cargo package --locked --offline -p fourfaam-dice-engine`, web stage/pack, staged checksum validation and offline installed npm audit passed. Both archives and the stage manifests reproduced byte-for-byte across the two runs. Comparison to P10-H showed that only the README and embedded Git SHA changed in the 116-file Rust archive; only the README changed in the 18-file npm archive. Archived READMEs exactly match their source copies. The MIT license, third-party notices and WASM are unchanged, as is the web stage checksum manifest (the npm README is added at pack time). npm's packed ESM/raw WASM/ABI and TypeScript checks passed, and the isolated installed dependency graph still contains zero third-party packages. Logs and repeat archives are under `target/p10-docs.oRl03nLq/`. No general audit or implementation phase was repeated.

## Historical MIT licensing checkpoint (P10-H)

These earlier MIT-licensed artifacts predate the warranty, liability and support notice. Use P10-I for external release verification.

**Candidate source:** `9e3b315b42ebdaf580b0bf7ac692fb39e3ff7f69`. The approved copyright notice is `Copyright (c) 2026 Mohammad Hasanzadeh`. The root and core `LICENSE` files match the unchanged MIT template with only its attribution placeholder replaced (SHA-256 `dd6ad6256a55755238ff359ef15b82d25d88dfc3fe383b98996c3a84e7dd9784`). Both crates declare `MIT` with `publish = false`; npm declares `MIT` in its manifest and lock, remains private at `0.1.0`, and retains its zero-dependency ESM/TypeScript/raw-WASM exports. Do not publish this candidate.

| Artifact under `target/p10-licensed.0Rt4inBc/first/` | SHA-256 |
|---|---|
| `cargo-target/package/fourfaam-dice-engine-0.1.0.crate` | `b21385a7db74a1aa1343c9ff261f890c1bfc570c0c3384df75f786dd4b6f2992` |
| `fourfaam-npm-candidate.thw60QSO/fourfaam-dice-engine-0.1.0.tgz` | `84dad2eb58e7b67a99292eb5d4e169025551c0104c15ca748dee635e8399a2e7` |
| `fourfaam-web-candidate.gZEQN9mP/SHA256SUMS` | `10090c0b05f0d9991416f7a3aa7d69d56a61073771da5f2c787bf150c050f1eb` |

Using Rust/Cargo 1.100.0, Node 22.14.0, npm 10.9.2, and TypeScript 5.9.3, two locked/offline Cargo package builds and two independently staged offline npm packs produced byte-identical corresponding archives and stage manifests. The verified `.crate` contains 116 files and records the candidate source SHA; its package metadata, exact MIT text and three notices match the repository. The 18-file `.tgz` preserves the exact MIT text and 11 notice/provenance records. The offline installed npm audit verified the MIT metadata and license bytes and found zero third-party dependency nodes. The packed consumer ESM, raw WASM, ABI and TypeScript checks passed. The release WASM is byte-identical to the previous verified candidate (`d5b4894f7c1ae2f11bc36d68cc4fb3f0b53de5c62cf6afe9ff2af4c2f31467be`). A staged license mutation with an updated checksum and the older archive lacking `LICENSE` were rejected. Logs and repeat archives are adjacent to the first-run directory. No broader test matrix was repeated for this licensing-only change.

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

1. On resumption, use a checkout or authorized branch/tag at source SHA `d5016beb6163097a5111afe43ee6f69372b68274`. Verify `git rev-parse HEAD` against that SHA before testing and verify the retained artifacts against the table above. No Git remote is configured in the handoff checkout; remote access and execution must come from an authorized operator. Subsequent record-only commits and earlier package checkpoints are not the candidate.
2. The owner selected `fourfaam-dice-engine`, but no registry identity is reserved. Anonymous root registry GETs to npm and crates.io returned HTTP 404 on 2026-12-04 22:31 UTC. This is a time-bound observation, not a guarantee of availability or reservation. Both Cargo crates remain `publish = false`; no publication is authorized.
3. In an authorized repository where the dispatch workflow exists on the default branch, run `gh workflow run release-validation.yml --ref <authorized-branch-or-tag-at-final-commit>`. Verify that the run’s head SHA is the intended final commit. Keep logs for all 12 native preset jobs (Linux x64, Linux ARM64, Windows x64, and macOS ARM64, each with default/minimal/full core presets) and the Linux x64 web job, including actual Node 22.14.0, Firefox, both parity checks and installed npm graph audit. No remote run has been observed.
4. On that same exact SHA, obtain a passing run of the existing [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) Rust and dependency-policy checks. Supplement with native entropy runs on each supported native host: `cargo test --locked -p fourfaam-dice-engine --no-default-features --features <features> --test rng_entropy` with `entropy`, `chacha8,entropy` and `full` separately. Run `js/browser-smoke.html` through loopback against the final WASM on each claimed browser/runtime and retain the successful Web Crypto replay report; the Node smoke already exercises real Node Web Crypto. Keep claims limited to actual successful runs.
5. Retain the verified notices with the artifacts. If packaging inputs or toolchain change, recheck notice scope, upstream bytes and package contents for the new candidate. Dependency-policy checks and an empty JS graph do not establish legal clearance.

Record the same-SHA workflow run URLs/results, actual platform and runtime versions, and supplemental entropy logs in this document and `PROGRESS.md`. Keep Phase 10 open and unarchived if any required evidence is missing or fails; acceptance can proceed only once all required evidence passes. The handoff does not authorize or record remote CI execution, registry reservation, deployment, package publication, or a public release. Keep both Cargo packages non-publishable and npm private; publication requires separate owner authorization.
