# Local release validation and compatibility

**Status: v0.1.1 documentation-only release published to crates.io on 2026-12-19; v0.1.0 released to crates.io and npm on 2026-12-05; public archive checksums verified. Phase 10 accepted.** See [registry release](#public-registry-release-2026-12-05), [v0.1.1 record](#v011-documentation-only-release-2026-12-19) and [technical validation](#final-v0100-owner-publication-candidate-p10-k). Earlier failed and frozen candidates below are historical and must not be published.

## v0.1.1 documentation-only release (2026-12-19)

On 2026-12-19 Rust crate v0.1.1 was published to crates.io under owner authorization using the owner's registry credentials. The v0.1.0 archive still carried pre-publication README wording ("release candidate ... not yet published") because it was packaged before the post-publication README correction landed in source. v0.1.1 republishes the same verified engine content with corrected documentation.

- Scope: documentation and version metadata only. No engine code, API, spec, test, dependency or license changes. The npm web artifact is unchanged and remains at 0.1.0.
- Source: commit `b91f125` on branch `release-v0.1.1` (workspace version bump, README corrections, lockfile).
- Local gates: `cargo fmt --all --check`, full `cargo test --workspace --locked`, `cargo package --locked` (archive compiled; embedded README inspected) and `cargo publish --locked --dry-run` all passed before publication.
- Verification: the registry reports v0.1.1 as the latest version; the archive downloaded from `static.crates.io` is byte-identical to the owner-local `target/package/fourfaam-dice-engine-0.1.1.crate`.

| Registry artifact | SHA-256 |
| --- | --- |
| [Rust 0.1.1](https://crates.io/crates/fourfaam-dice-engine/0.1.1) ([download](https://static.crates.io/crates/fourfaam-dice-engine/fourfaam-dice-engine-0.1.1.crate)) | `714be8317e520593e054ef4893b0af9d4531783b6439fc7d3014e02580478694` |

The v0.1.0 archives remain frozen and unchanged; do not republish v0.1.0.

## Public registry release (2026-12-05)

On 2026-12-05 the owner published both v0.1.0 archives. Cargo reported successful publication; npm accepted the authenticated upload after an initial 2FA rejection. The npm website initially displayed a temporary holding version. The owner verified `cargo search`, exact-version `npm view` (MIT and SHA-1 `d63cebc71c2d95500f7ce77c4d2df4633bf7311e`), then downloaded both versioned archives directly from the registries without authentication. Their SHA-256 digests exactly matched the owner-local validated archives. The versioned downloads are the evidence of public availability; npm website refresh and the latest dist-tag were not separately verified.

| Registry artifact | SHA-256 |
| --- | --- |
| [Rust 0.1.0](https://crates.io/crates/fourfaam-dice-engine/0.1.0) ([download](https://static.crates.io/crates/fourfaam-dice-engine/fourfaam-dice-engine-0.1.0.crate)) | `8ff1588a7123aa6d33430c1ace870226c794e5869d3c9695fd9d1f04cdb95658` |
| [npm 0.1.0](https://www.npmjs.com/package/fourfaam-dice-engine/v/0.1.0) ([download](https://registry.npmjs.org/fourfaam-dice-engine/-/fourfaam-dice-engine-0.1.0.tgz)) | `90dec6897897cc385e4c03160f4bf57e661cc8f2288d8b678bcb8380407b9b61` |

Published source: `ab1c3630a1f2c39c3cdfdc7c2819d8a8b44717a0`. Both archives are immutable release artifacts; the post-publication README corrections and acceptance records are documentation-only. Use the exact source checkout for any future verification requiring byte-identical README or package contents. Do not republish v0.1.0. Preserve the frozen P10-I branch and diagnostic history. Phase 10 is accepted under the owner's standing authorization and explicit finalization approval, with the limitations in P10-K retained (including no new independent Luna review of the final repair). No new source or test changes, benchmark runs, registry actions or credential access were performed during finalization.

## Final v0.1.0 owner publication candidate (P10-K)

**Validated source:** [`ab1c3630a1f2c39c3cdfdc7c2819d8a8b44717a0`](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/commit/ab1c3630a1f2c39c3cdfdc7c2819d8a8b44717a0), branch `fix/windows-parser-stack`. This record is a separate documentation checkpoint, not a new source candidate. All earlier candidate artifacts are superseded for publication.

- Windows diagnosis: [debugger run](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47488879554) reproduced the default-feature overflow (the active expression `---d6` is inferred from test order and the captured call path, not directly read from debugger variables), with `Lexer::span` at the exception and large live `parse_operand` and `parse_pool_modifiers` frames (10,032 and 10,000 bytes respectively). The full-feature debugger session did not reproduce the crash. The targeted patch separates modifier decoding from boundary scanning; the original grammar, test, limits and CI configuration remain unchanged. [Both unchanged Windows parser suites](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47489242007) passed 15/15 on `cc17764` without a debugger. The final formatting-only successor passed the complete matrix below.
- Exact-SHA [ordinary CI](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47489444267) passed 7/7 jobs (workspace feature checks, fmt, Clippy, WASM compile, isolated core presets and dependency/license policy). Exact-SHA [release validation](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47489586498) passed 21/21: all five native presets on Linux x64, Linux ARM64, Windows x64/MSVC and macOS ARM64, plus Node 22.14.0/Firefox 161.0 on Linux x64. Logs for all twelve entropy-bearing native jobs confirm 1/2/2 entropy/replay tests for entropy/chacha8-entropy/full on each platform. Web validation includes native parity, actual loopback Web Crypto, Node smoke, public/private packaging and installed dependency/license audit. These are observed results, not a support guarantee.
- Owner local checkout fast-forwarded to the exact validated SHA with clean status. The owner ran `cargo package --locked --registry crates-io -p fourfaam-dice-engine` (116 files, verified compilation), confirmed the embedded Git SHA, repeated with a separate target directory and offline mode, and compared the two archives byte-for-byte. The locked offline remapped release WASM build and stage passed; public npm pack, installed audit, six Rust README examples and the installed npm README quick start passed. Repeat public packing with TypeScript 5.9.3 installed passed consumer declarations and produced byte-identical archives. The first public pack skipped unavailable tsc; its identical repeat closes that gap.
- The owner ran native/Node/Firefox probability parity on the final staged local WASM: all 15 fixture cases matched, including bounded response recovery and deterministic sentinel; usage counters are checked but not compared exactly. Actual Firefox 160.0.1 Linux x64 loopback browser smoke on that same WASM reported `status: passed`, real Web Crypto entropy and replay, ABI v1, exact arithmetic and continuation. The harness terminated Firefox after receiving the successful report (SIGTERM). The CI WASM SHA-256 `070ed9b6b94a92cd1d8712f962a6e72818eb6119d5680c235ce1d75ff871d7ec` differs from the local binary below; cross-host byte identity is not established, and the precise cause of that difference was not investigated. The actual owner artifact passed the local parity and browser checks; no cross-host byte-identical build claim is made.
- Scope/limitations: direct ChatGPT diagnosis and repair were authorized by the owner after Pi exhausted its targeted attempts. No new isolated Luna reviewer was run for this final delta; the earlier independent reviews remain historical evidence. The final candidate has passing automated checks and direct patch inspection, not a fresh independent reviewer report. Earlier accepted benchmark and correctness evidence remains applicable; no new performance benchmark or full re-audit of earlier phases is claimed. Rustdoc was not separately rerun in this final owner session. Local terminal results were supplied by the owner; GitHub results were inspected directly. No new dependencies, license edits, or changes to authoritative specs.

| Owner-local artifact (paths relative to repo root) | SHA-256 |
| --- | --- |
| `target/package/fourfaam-dice-engine-0.1.0.crate` | `8ff1588a7123aa6d33430c1ace870226c794e5869d3c9695fd9d1f04cdb95658` |
| `target/release-v0.1.0.7R1svDuk/artifacts/fourfaam-npm-public.Wtmip2Me/fourfaam-dice-engine-0.1.0.tgz` | `90dec6897897cc385e4c03160f4bf57e661cc8f2288d8b678bcb8380407b9b61` |
| `target/release-v0.1.0.7R1svDuk/staging/fourfaam-web-candidate.XmrnDblV/SHA256SUMS` | `fecf66fc070ff1403e4473082371c9c321831895ddaffae067b9655938da03fb` |
| `target/release-v0.1.0.7R1svDuk/staging/fourfaam-web-candidate.XmrnDblV/fourfaam_dice_engine_wasm.wasm` | `cfdaf13b79b2dc60eb2c1784bd7c51869699987308aaab0a276cd9a7feafd29e` |

**Disposition:** technical release validation and owner artifact checks passed. Owner-only publication remains a separate action; no registry package or GitHub Release has been published by this record. Keep the local checkout at the validated source SHA for Cargo publication, not this records commit. The historical README release-pending wording in the already verified archives is conservative; update public source documentation after actual publication rather than silently changing the verified archives. Keep frozen P10-I and both failed candidates unchanged.

## Windows stack repair attempt 1 (P10-J4)

**Not accepted; do not publish.** At source `c13b58558e127dd621bf6113f6995b07ae6ddc83`, split parser operations into smaller functions without changing the existing test, CI settings or grammar. Independent reviewer `53fb29bc-b659-4b7` found no semantic regression and confirmed 15 parser tests on Linux. Exact-SHA [CI](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47486952991) passed all 7 jobs. [Release validation](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47486952182) still failed Windows x64 [`default`](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47486952182/job/145570690803) and [`full`](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47486952182/job/145570690708) in the unchanged `fdn-parser-64k-stack` thread with `STATUS_STACK_OVERFLOW` (`0xc00000fd`). The Linux x64 web job passed.

Linux x64 local rerun passed the full P10-J checks documented below, including repeat archives, identical native parity manifest, both README-example modes, workspace 507 tests, standalone default/minimal/full 187/62/435, native and browser entropy, formatting, strict Clippy/Rustdoc and dependency policy. Logs and artifacts are under `target/p10-public-prep.ro0AtbgK/j4-r1/`:

| Item | Relative path | SHA-256 |
| --- | --- | --- |
| Core Cargo archive | `native/first/cargo-target/package/fourfaam-dice-engine-0.1.0.crate` | `f7f7eb731cdfde0113f6bf7631129093f65217da43c1b35a9ae4702b0e76b3b3` |
| Public npm tarball | `web/first/fourfaam-npm-public.nDqTfWCo/fourfaam-dice-engine-0.1.0.tgz` | `d49f38f5646fa34e9fdb36feaf4a0b3f13d4de7ee81faa47974423eb4d9e19db` |
| Private npm tarball | `web/first/fourfaam-npm-candidate.DX59wiC6/fourfaam-dice-engine-0.1.0.tgz` | `b5539d35596cf73aaec41c86e61e3076d1ae513463a53051f3de9a0ab0f4c9e6` |
| Shared staged manifest | `web/first/fourfaam-web-candidate.pzFYUpcB/SHA256SUMS` | `3ea7d12e5e22abb6c39200386df736d36d62c69d067b321f00b84b1c53dabf6c` |
| Remapped WASM | `web/fourfaam_dice_engine_wasm.wasm` | `37008a01370b0260b32881db8687efee3dde8ac056ebb2600ea0aefea2fca1d0` |

## Windows stack repair attempt 2 (blocked)

Independent worktree worker `12f05d6f-4f82-406` made no source changes. The unchanged parser test passed all 15 cases in both local Linux x64 default and full; strict Clippy and fmt also passed. Parser nesting uses heap-backed frames and AST validation is iterative. Local Linux debug disassembly measured 30,832 bytes of stack allocation across selected live frames on the `---d6` path, excluding helpers and thread startup. This is neither a complete peak measurement nor a Windows measurement and does not establish a Windows cause. No new candidate was prepared.

**Resumption evidence:** On a Windows x64/MSVC host with Rust 1.100.0 and an available debugger, select the existing test `nested_groups_functions_and_unaries_are_safe_on_a_64k_stack` in the generated `fdn_parser` test executable (`--exact --nocapture --test-threads=1`), separately for default and full. Break on `0xc00000fd` and capture the exception stack, stack bounds and active input as text only (for WinDbg/CDB: `.exr -1`, `.ecxr`, `r @rsp`, `kv`, `!teb`). Do not change the test limit, skip the test or upload binaries. No comparable Windows debug environment is available locally. Both targeted attempts are exhausted; require new evidence and owner authorization before another repair. A successor must pass all packaging and same-SHA remote gates before acceptance.

## v0.1.0 owner publication candidate (P10-J)

**Source:** [`2d8741685f3b5f0fd042439eb42704912f1f3847`](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/commit/2d8741685f3b5f0fd042439eb42704912f1f3847), pushed only to `release-preparation-v0.1.0`. Remote `main` remains the PR #1 merge `2b04cd7cf9f37eedbcbc23a5f52032be5203d366`; `release-candidate-v0.1.0` remains frozen at `d5016beb6163097a5111afe43ee6f69372b68274`. No binaries were uploaded. Engine code, specs, lockfile, dependency policy, MIT text and notices are unchanged from the frozen source.

Paths below are relative to the repository. The artifacts and raw logs are local and Git-ignored; preserve them outside Git if moving machines.

| Item | Path under `target/p10-public-prep.ro0AtbgK/final/` | SHA-256 |
| --- | --- | --- |
| Verified core Cargo archive (116 files) | `native/first/cargo-target/package/fourfaam-dice-engine-0.1.0.crate` | `857b40a0e86bbdf5e62d32f16dd99de9d161145c0f16e6ef140e1033d439d9f4` |
| Public npm tarball (17 files; owner only) | `web/first/fourfaam-npm-public.0rah6mlv/fourfaam-dice-engine-0.1.0.tgz` | `a066bb1bcd9de26a57bf74877dc579d1017b2392b7a21140520503314cf21518` |
| Private npm tarball (18 files; do not publish) | `web/first/fourfaam-npm-candidate.AZnWHoTf/fourfaam-dice-engine-0.1.0.tgz` | `b6dc4ba59f12d3a20d3688e05d554fb40aad19d0841e19b7305ba6369b95668a` |
| Shared staged manifest | `web/first/fourfaam-web-candidate.hiRgxiPD/SHA256SUMS` | `26f036b62e3adebb17475a73ffd180bd2990d5076e8e5206d06f5ae1e55709fd` |
| Remapped WASM (same bytes in both tarballs) | `web/fourfaam_dice_engine_wasm.wasm` | `39aeaf8ca040230dcdf70b54578f4938277e41985f507b52a44bb2fcc02d6095` |

- **Linux x86-64 local:** Rust/Cargo 1.100.0, Node 22.14.0, npm 10.9.2, Firefox 160.0.1, TypeScript 5.9.3, cargo-deny 0.22.3. Locked offline workspace (507 tests), standalone core default/minimal/full (187/62/435), and OS entropy/replay for `entropy`, `chacha8,entropy`, and `full` (1/2/2 tests) passed. Formatting, strict workspace Clippy/Rustdoc and automated advisory/ban/license/source checks passed.
- `cargo package --locked --offline --registry crates-io -p fourfaam-dice-engine` passed twice with identical archive bytes and the exact source SHA in `.cargo_vcs_info.json`. File list, README, MIT bytes and three notice files matched. Core is crates.io-only; the Cargo WASM wrapper remains `publish = false`.
- The `wasm32-unknown-unknown` build used stable path remaps; no local workspace or home prefixes were found in the WASM. Actual Node and Firefox matched the native 15-case probability fixture; loopback Firefox Web Crypto entropy/replay and the 433-byte legacy WASM comparison passed. Both npm packs were byte-identical on repeat. Both contain the same runtime, types and WASM, exact MIT and notice files, and the same npm README. Offline installed dependency/license audit reported zero third-party npm packages and rejected cross-mode archives. Standalone ESM/raw-WASM/ABI and TypeScript smoke (both strict optional-property modes) passed. Both actual tarballs passed the six Rust README programs and the installed npm README quick start using a temporary directory outside the Cargo workspace.
- **Review:** independent P10-J1/J3 review found no discrepancy in the produced tarballs or their pack/audit safeguards. The standalone README example runner does not reject a manually added private marker in an otherwise-public tarball; it tests examples, not admissibility. Run `scripts/audit-web-candidate.sh --public` before trusting a public archive. The packer and required audit both reject that marker in public mode.
- **Remote, same source SHA:** [ordinary CI](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47485855006) passed all 7 jobs, including isolated core feature presets and dependency policy. [Release validation](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47485848964) completed with 19 successes and 2 failures. Linux x64, Linux ARM64 and macOS ARM64 passed all five presets. Windows x64 passed `minimal`, `entropy`, and `chacha8,entropy`; [`default`](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47485848964/job/145567207104) and [`full`](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47485848964/job/145567207107) failed when `fdn-parser-64k-stack` in `fdn_parser` overflowed (`0xc00000fd`) under Rust 1.100.0. Windows `full` did not reach its OS entropy tests. The [Linux x64 web job](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/actions/runs/47485848964/job/145567206793) passed the 433-byte comparison, native parity in Node 22.14.0 and Firefox 161.0, loopback Web Crypto entropy/replay, both npm pack/TypeScript smokes and both offline installed audits. Raw job metadata and key logs are under `final/remote/`. These are test observations, not a platform support promise or a passing release gate. Repair without weakening the 64 KiB test; then regenerate packages and rerun both CI workflows on the new exact SHA.

### Owner-only publication command template — do not run for this failed SHA

This template documents the manual publication boundary. **The paths and SHA below identify the failed candidate and must be replaced with those of an accepted successor. Do not execute it for this candidate.** The owner must use a clean checkout and confirm the same-SHA remote results and acceptance record first. Anonymous npm and crates.io reads returned 404 on 2026-12-05; this neither reserves names nor guarantees availability. Regular user registry auth is outside this handoff. Never run `npm publish` from the checked-in private npm directory or against the private tarball. Cargo publishes by repackaging the clean verified source, not by uploading the saved `.crate` directly.

```bash
set -euo pipefail
test "$(git rev-parse HEAD)" = '2d8741685f3b5f0fd042439eb42704912f1f3847'
test -z "$(git status --porcelain)"
tarball="$PWD/target/p10-public-prep.ro0AtbgK/final/web/first/fourfaam-npm-public.0rah6mlv/fourfaam-dice-engine-0.1.0.tgz"
printf '%s  %s\n' 'a066bb1bcd9de26a57bf74877dc579d1017b2392b7a21140520503314cf21518' "$tarball" | sha256sum --strict --check
./scripts/audit-web-candidate.sh --public "$tarball"
cargo publish --locked --registry crates-io -p fourfaam-dice-engine
npm publish "$tarball" --registry=https://registry.npmjs.org/ --access public --ignore-scripts
```

Only after the respective registry actually lists `0.1.0` may users install the registry packages with `cargo add fourfaam-dice-engine@=0.1.0` or `npm install --save-exact fourfaam-dice-engine@0.1.0`. The GitHub source checkout and offline local tarball are separate installation paths.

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

**Historical frozen handoff.** This candidate and its artifacts are preserved unchanged. Use [P10-J](#v0100-owner-publication-candidate-p10-j) for current validation; do not publish the artifacts below.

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

This section records the original P10-I handoff, not instructions for the superseding P10-J candidate. See the [current candidate and gates](#v0100-owner-publication-candidate-p10-j).

1. On resumption, use a checkout or authorized branch/tag at source SHA `d5016beb6163097a5111afe43ee6f69372b68274`. Verify `git rev-parse HEAD` against that SHA before testing and verify the retained artifacts against the table above. No Git remote is configured in the handoff checkout; remote access and execution must come from an authorized operator. Subsequent record-only commits and earlier package checkpoints are not the candidate.
2. The owner selected `fourfaam-dice-engine`, but no registry identity is reserved. Anonymous root registry GETs to npm and crates.io returned HTTP 404 on 2026-12-04 22:31 UTC. This is a time-bound observation, not a guarantee of availability or reservation. Both Cargo crates remain `publish = false`; no publication is authorized.
3. In an authorized repository where the dispatch workflow exists on the default branch, run `gh workflow run release-validation.yml --ref <authorized-branch-or-tag-at-final-commit>`. Verify that the run’s head SHA is the intended final commit. Keep logs for all 12 native preset jobs (Linux x64, Linux ARM64, Windows x64, and macOS ARM64, each with default/minimal/full core presets) and the Linux x64 web job, including actual Node 22.14.0, Firefox, both parity checks and installed npm graph audit. No remote run has been observed.
4. On that same exact SHA, obtain a passing run of the existing [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) Rust and dependency-policy checks. Supplement with native entropy runs on each supported native host: `cargo test --locked -p fourfaam-dice-engine --no-default-features --features <features> --test rng_entropy` with `entropy`, `chacha8,entropy` and `full` separately. Run `js/browser-smoke.html` through loopback against the final WASM on each claimed browser/runtime and retain the successful Web Crypto replay report; the Node smoke already exercises real Node Web Crypto. Keep claims limited to actual successful runs.
5. Retain the verified notices with the artifacts. If packaging inputs or toolchain change, recheck notice scope, upstream bytes and package contents for the new candidate. Dependency-policy checks and an empty JS graph do not establish legal clearance.

Record the same-SHA workflow run URLs/results, actual platform and runtime versions, and supplemental entropy logs in this document and `PROGRESS.md`. Keep Phase 10 open and unarchived if any required evidence is missing or fails; acceptance can proceed only once all required evidence passes. The handoff does not authorize or record remote CI execution, registry reservation, deployment, package publication, or a public release. Keep both Cargo packages non-publishable and npm private; publication requires separate owner authorization.
