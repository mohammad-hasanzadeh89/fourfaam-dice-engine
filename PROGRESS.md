# Resume checkpoint

Status: Phase 1 accepted by the owner at candidate `2fd8877` and archived. Phase 2 implementation is authorized.

Current phase: 02 — FDN language.
Next: implement the lexer/parser against the verified typed AST while the independent exact arithmetic work proceeds; then build bounded evaluation and formatting/tooling on the committed contracts. No production probability or later-phase rule/profile implementation.

| Phase | Status |
|---|---|
| 01 | Accepted (`2fd8877`) |
| 02 | In progress |
| 03 | Pending |
| 04 | Pending |
| 05 | Pending |
| 06 | Pending |
| 07 | Pending |
| 08 | Pending |
| 09 | Pending |
| 10 | Pending |

## Phase 1 preflight checkpoint

- Initial scaffold: `000ddc2`. Phase 1 delegation baseline: `cf5e6fe` on `dev`, clean at dispatch. P01-A foundation candidate: `76fdd8b` (`pi-agent-c5d8dceb-9fe4-494`).
- `bash scripts/preflight.sh`: exit 0, including both spec checksums and Cargo metadata. Rust/Cargo 1.100.0 and `wasm32-unknown-unknown` were present.
- `cargo test --workspace`: exit 0; scaffold only, 0 tests. `cargo check --workspace --target wasm32-unknown-unknown`: exit 0; compile check only, no WASM runtime test.
- `pi --list-models luna`: registered `openai/gpt-6-luna`. The worker and reviewer no-code smoke checks (`78f5ca6d-f83d-4cc`, `b61bda03-92d8-4a8`) both reported `openai/gpt-6-luna max` and detached `cf5e6fe` in distinct `/tmp/pi-agent-*` Git worktrees. No fallback or tracked edits.
- P01-A foundation: isolated worker `c5d8dceb-9fe4-494`; independent reviewer `fb8457ba-6692-408` found no concrete foundation API/accounting defect and independently passed the candidate's format, native tests, all three Clippy presets, and default/minimal WASM compile checks. Integrated `76fdd8b` as the shared contract baseline.
- Coordinator verified exported `76fdd8b`: `cargo fmt --all -- --check`; `cargo test --workspace --locked` (7), with `--no-default-features` (6), and with `--no-default-features --features full` (7); `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo check --workspace --locked --target wasm32-unknown-unknown` with and without `--no-default-features`: all exit 0. No WASM runtime check yet.
- P01-A repair 1: integrated `d1e1a9d`. Independent §13 review admitted Unicode-3.0 only for `unicode-ident`; its upstream notice is retained and other required SPDX terms passed locked-metadata review. CI explicitly invokes `check` with `--all-features` as supported by the upstream action. Local `cargo deny --version` exited 101 (tool not installed); automated policy check remains unverified.
- P01-B: candidate `062ccea` integrated as `c6806b7` after coordinator diff inspection. The worktree was isolated and tool transcript reports `openai/gpt-6-luna`, `max`. Worker passed fmt, default/full native tests, default Clippy, targeted feature tests/checks and default/minimal WASM compile. Opt-in entropy/full are explicitly unsupported on bare WASM (getrandom compile failure, exit 101); no runtime WASM test yet.
- Dispatched from clean `dev` at `93aea57`: P01-A repair `d9d5a40a-0c98-4e4` (dependency policy and notices), P01-B `dc914ddf-d00a-499` (RNG, seeds, streams and snapshots), P01-C `7b9803ae-7126-493` (universal dice and sampling). Write sets do not overlap.
- Dispatched P01-D1 independent RNG golden vectors to worker `4b5327bf-ab1b-460` from clean `dev` at `9df9b0b`. Coordinator checks at that baseline: format, locked default native tests (18), locked full native tests (20), default strict Clippy and default bare-WASM compile all exit 0.
- P01-C: `be6f099` inspected and cherry-picked as `9f40d1f` to establish the committed sampling API baseline. Exported candidate native tests passed (default 30; minimal 29) and default/minimal WASM compiled. `cargo fmt --all -- --check` exited 1 (two expressions in `dice.rs`); strict default/minimal Clippy exited 101 (`random.rs:406`, `clippy::len_zero`). Coordinator inspection additionally found known minimum raw calls not preflighted for nondegenerate operations; this can advance RNG/mutate shuffle despite a statically insufficient cap. Repair 1 is needed before gate verification.
- Dispatched from clean `dev` at `9617dbf`: P01-C repair 1 (`f764a86a-1258-430`, known minimum raw calls, fmt, lint) and P01-D3 (`8209aec1-90dc-444`, native-versus-Node bare WASM runtime smoke). Independent RNG golden vectors P01-D1 were assigned separately.
- P01-D1: `383cb0b` integrated as `34104e1`. Standalone Python generator uses no production code; documented BLAKE3 fixture self-checks and fixed vectors cover canonical seed frames, stream zero/nonzero, odd-position restoration, and wrap. Coordinator reran `cargo test -p fourfaam-dice-engine --locked --test rng_golden --quiet`: exit 0, 7 tests passed.
- Dispatched P01-D2 (`49dfdc65-7908-466`) from clean `404c598`, for independent sampling-boundary/probability reasoning and fixed public API vectors; no production probability feature.
- P01-C repair 1: `efbe61f` integrated as `a069793`. It preflights known minimum raw calls without changing sampling v1 acceptance/mapping; regression tests distinguish static no-advance errors from runtime rejection and partial shuffle swaps. Coordinator reran locked default/minimal/full native tests (53/34/55), fmt, default/full strict Clippy, default/minimal WASM compile, and strict rustdoc on `a069793`: exit 0. Minimal strict Clippy alone exited 101 because the independent RNG golden test imports `Seed256` when neither feature is enabled. This is a separate P01-D1 test-target issue, not a sampling defect.
- P01-D1 repair 1: candidate `c100ca7` from `bf8913ec-66a4-4ce` integrated as `ca6aa0d`. Only the minimal-config test import was gated; no vector or production changes. Worker reproduced zero lint failures in minimal configuration.
- P01-D2: `0ae4616` integrated as `9d88b45`. Four fixed/scripted and independent interval-based tests, including reduced-width exhaustive equal-preimage counts and full-width rejection/mapping boundaries; no production probability code.
- P01-D3: `e8e8a56` integrated as `46bdf51`. Coordinator ran `./scripts/phase-1-wasm-smoke.sh`: exit 0. Node v26.13.0 executed bare `wasm32-unknown-unknown`; native and WASM matched all 433 report bytes (dice, seed/stream, rejection and snapshot continuation). Worker separately verified mismatch detection (exit 1 for a deliberately changed native report). Browser, WASM entropy, official bindings and non-Linux-x86-64 native targets were not tested.
- P01-R: isolated independent reviewer `8f051664-782c-4c3` reviewed committed `9283dc4`. At that commit the coordinator's final matrix passed default/full tests (57/59), default/full strict Clippy, fmt, strict docs, default/minimal/chacha8-only/seed-derivation-only WASM compile, Node runtime smoke, reference generator, locked metadata/dependency tree, and unchanged-spec/diff checks. Minimal and three individual-feature workspace tests plus minimal strict Clippy exited 101: Cargo auto-discovers the WASM smoke example without its required ChaCha8/seed-derivation features (`E0432`/`E0599`). Core minimal WASM compile passed; this is a workspace example target defect.
- P01-D3 repair 1: integrated `2fd8877` from `d62d78ca-822c-47f`. Scope: test example `required-features = ["chacha8", "seed-derivation"]` and smoke doc; no production feature definitions/dependencies changed. Worker transcript confirms `openai/gpt-6-luna`, `max`, isolated checkout. Reviewer was given the exact committed delta `9283dc4..2fd8877`.
- The owner selects the coordinator model and reasoning level through Pi and authorized the current session.

## Phase 1 gate report

- Starting scaffold `000ddc2`; clean delegation baseline `cf5e6fe`; reviewed and verified candidate `2fd8877e8cc2434b4cb9807b703d34c35d347f7c` on `dev`.
- P01-R independent reviewer `8f051664-782c-4c3` inspected the full assembled `9283dc4`, then the exact delta `9283dc4..2fd8877`. No additional substantive findings; example feature requirements match the APIs and resolve the known preset blocker. Reviewer builds were at `9283dc4`; coordinator ran the repaired candidate matrix below.
- Scope: deterministic ChaCha8/BYOR, raw/integer/UTF-8/native entropy seeds, named derivation and numeric streams, typed portable snapshots, universal and custom/weighted dice, random utilities, checked budgets and stateful/explicit APIs, independent vectors, and bare WASM execution. Versioned decisions are in `docs/DECISIONS.md` D003–D007. No FDN, 4Faam6, final Serde integration, production probability, or official bindings.
- Owner approval: accepted candidate `2fd8877` and authorized Phase 2. Quota values were not supplied. Task archived to `done_tasks/01-rng-universal-dice.md`. Outstanding browser/WASM entropy requirements are tracked in `task/08-wasm.md`; release platform and automated license audits in `task/10-release.md`. Owner confirmed these are not Phase 1 blockers. No push or publication.

## Coordinator verification of candidate `2fd8877`

All commands below exited 0 on Linux x86-64:

| Check | Command / result |
|---|---|
| Formatting | `cargo fmt --all -- --check` |
| Native Rust tests | `cargo test --workspace --locked` (57); `--no-default-features` (38); `--no-default-features --features full` (59); isolated `--no-default-features --features chacha8` (49), `seed-derivation` (45), or `entropy` (39) |
| Strict Clippy | `cargo clippy --workspace --all-targets --locked -- -D warnings`, and the same command with `--no-default-features` or `--no-default-features --features full` before `--` |
| WASM compilation | `cargo check --workspace --locked --target wasm32-unknown-unknown`, also with `--no-default-features`, and with `--no-default-features --features chacha8` or `seed-derivation` |
| WASM execution | `./scripts/phase-1-wasm-smoke.sh`; Node v26.13.0 matched the native 433-byte runtime report |
| Docs and reference | `env RUSTDOCFLAGS=-Dwarnings cargo doc --workspace --locked --no-deps`; `python3 scripts/reference/phase-1-rng-vectors.py` |
| Locked dependency graph | `cargo metadata --locked --format-version 1 --all-features`; `cargo tree --locked --workspace --all-features --target all` |
| Source-of-truth and whitespace | `git diff --exit-code 000ddc2 -- docs/specs`; `git diff --check 000ddc2..HEAD` |

Limits of verification: `cargo-deny` is not installed and remote CI has not executed; locked-metadata and manual license-text review are not an automated audit. Bare WASM entropy/full is unsupported; browser execution, other native OS/architectures, and official bindings are not claimed. No Phase 2 work was included in this candidate; no publication.

## Phase 2 checkpoint

- Clean Phase 2 baseline `ec23d51`; P02-A typed AST, programmatic validation and additive `expressions` feature dispatched to isolated Luna 6 Max worker `a0e6d404-0434-457`. Accepted Phase 1 is not being reopened. Downstream parser and evaluation tasks will use committed interfaces.
- P02-A candidate `4dfbd09` inspected and cherry-picked as `9c325fc`. Coordinator archive checks: minimal native tests (38), minimal strict Clippy, and default/expressions-only WASM compile exit 0. Default and expressions-only tests exit 101 (`fdn_ast.rs` nesting-depth test expects a limit of 3 but configures only the source-byte limit), default/expressions-only strict Clippy exit 101 (`validate.rs` implicit saturating subtraction of abstract lower bound), and fmt exits 1. AST integration notes were missing. Candidate is a committed repair baseline, not a passed prerequisite.
- Clean baseline `c8125bc`: dispatched P02-A repair 1 (`3d1ba022-ee07-4c8`, failing fixture, lint, formatting, AST integration notes) and independent P02-B (`5ac95088-62e8-40e`, checked exact rationals and FDN rounding prerequisites). Paths do not overlap; the numeric primitives do not depend on the AST.
- P02-A repair 1 integrated as `58101a3`; the depth/source test caps are independent, strict lint/fmt fixed, and `docs/phase-2-fdn-ast.md` documents the parser and evaluation seams. Coordinator reran fmt, locked default/minimal/expressions-only workspace tests (69/38/50), default and expressions-only strict Clippy, and default/expressions-only bare WASM checks: all exit 0. Typed AST prerequisite is ready for downstream work.
- P02-C lexer/parser dispatched to isolated Luna 6 Max worker `d714f523-c02d-4da` from clean `68b568a`. Its write set does not overlap P02-B exact primitives.
- P02-B candidate `2fc81e1` inspected and cherry-picked as `199b777`; worker transcript confirms `openai/gpt-6-luna`, Max. See `docs/phase-2-exact.md` for the evaluator API and bounded intermediate domain. Coordinator reran `cargo fmt --all -- --check`, `cargo test --locked --workspace`, and `cargo test --locked -p fourfaam-dice-engine` with `--no-default-features` and with `--no-default-features --features expressions`: all exit 0 (77/46/58 respectively). `cargo clippy --locked --workspace --all-targets -- -D warnings` and equivalent strict crate checks in the two nondefault configurations exit 0. `cargo check --locked --target wasm32-unknown-unknown -p fourfaam-dice-engine --lib` exits 0 in all three configurations; this is compilation, not execution. No new dependencies.
- Dispatched isolated read-only foundation reviewer `a4abcdb7-d32e-4cb` on commit `199b777` to independently inspect exact arithmetic and typed AST contracts while P02-C proceeds. Final Phase 2 candidate still requires review and owner acceptance.
- Foundation review `a4abcdb7-d32e-4cb` (effective Luna 6 Max, isolated commit `199b777`) requested changes: guaranteed bounded explosions add minimum draws but do not update minimum active dice, so `1d1!{2}!{2}` reports a minimum of 5 rather than 9 and passes a cap of 8. Reviewer found no concrete exact-arithmetic defect and requested coverage for left/right references when right is inserted first. Confirmed the stale lower bound in `src/fdn/validate.rs`; dispatched P02-A targeted repair 2 (`88d35f8d-624d-4ed`) from clean `dfe7ef4`, limited to validator and AST tests. Parser write set is disjoint.
- P02-C candidate `5ca2e1c` inspected and cherry-picked as `73603c0`; isolated worker confirmed Luna 6 Max. `fdn::parse` / `parse_with_limits` build the existing validated AST and return UTF-8 byte diagnostics; lexical and limit rules are in `docs/phase-2-fdn-grammar.md`. Coordinator ran `cargo fmt --all -- --check` and the locked workspace test, strict workspace Clippy, and bare `wasm32-unknown-unknown` library check commands from the previous checkpoint, in default/minimal/expressions-only configurations: all exit 0 (tests 89/46/70). This supersedes the worker's outstanding WASM compile and final lint checks; no WASM runtime claim.
- From clean `73603c0`, dispatched bounded evaluator/trace P02-D (`e9beea30-cf8b-459`) and independent read-only parser review (`27dd558d-5891-48a`), both isolated Luna 6 Max. Evaluator writes its module, wiring, tests and docs; active AST repair writes validator and AST tests only. Formatter/metadata remain pending.
- P02-A targeted repair 2 candidate `2bd28b8` inspected and cherry-picked as `abcd303`; transcript confirms the isolated Luna 6 Max worker. Both minimum draws and minimum active dice now increase after a guaranteed bounded explosion. Regression tests cover `1d1!{2}!{2}` min/max 9 and pre-RNG validation rejection with logical or raw-call cap 8, conditional/zero bounds, checked overflow, and reverse arena insertion preserving typed left/right identity. Coordinator reran fmt, locked workspace tests (91 default / 46 minimal / 72 expressions-only), strict workspace Clippy, and bare WASM library compilation in the same three configurations, all exit 0. No API changes; evaluator must still show actual draw order in its scripted tests.
- P02-C parser review `27dd558d-5891-48a` (isolated `73603c0`, transcript confirms Luna 6 Max) found no confirmed lexical/precedence defect; requested repair for input-controlled parser recursion. Disposable probes reproduced a debug native stack abort with four groups on a 64 KiB thread, a debug bare WASM trap at depth 120 with optional limits disabled (below hard cap 128), and a release WASM trap at depth 64 with a 64 KiB linker stack. Prior bare WASM checks were compilation only. Dispatched targeted repair 1 (`cc74728c-6261-4d5`) from clean `b005a1c` for fallible iterative parser frames, constrained-stack regression, and bare WASM runtime probe. Parser repair cannot edit `fdn.rs`; evaluator write set remains disjoint.
- P02-C stack repair candidate `e059457` (isolated Luna 6 Max) cherry-picked as `35bffe8` **as a repair baseline, not a fully verified candidate**. Heap-backed fallible parser frames replace input-controlled recursion. `cargo fmt --all -- --check` exits 0; `cargo test --locked -p fourfaam-dice-engine --test fdn_parser` exits 101 (13 pass, including the 64 KiB native stack test). Failing assertion at `fdn_parser.rs:442` expects an AST depth error for `1*2é`; both parser versions lex past the integer to disambiguate a dice count before that reduction. Coordinator reused the worker's disposable WASM probe from `/tmp/fdn-parser-coordinator-probe.paL8O3`, built with `cargo build --locked --manifest-path <probe>/Cargo.toml --target wasm32-unknown-unknown` and again with `--release` / `RUSTFLAGS='-C link-arg=-zstack-size=65536'`; Node v26.13.0 ran both artifacts successfully (depths 120 and 128 parse, 129 returns `HardNestingLimit`, all with unlimited policy caps). Dispatched targeted repair 2 (`5e4445b4-ccf7-4a6`) from clean `35bffe8` to verify diagnostic ordering against the original and fix the failing regression; then rerun the matrix.

## Gate report template
- Phase / starting and candidate commit:
- Tasks and reviewed worktree branches:
- Implemented scope and out-of-scope work:
- Commands executed / exact exit results:
- Contract decisions recorded:
- Known defects, unverified targets, blockers:
- Quota before/after (owner-provided only):
- Owner approval: pending / approved
- Next task:
