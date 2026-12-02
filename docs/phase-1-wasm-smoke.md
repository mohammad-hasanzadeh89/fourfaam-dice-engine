# Phase 1 bare-WASM runtime smoke test

This test executes the default core crate's example on the host and as an actual
`wasm32-unknown-unknown` WebAssembly module, then compares the same deterministic
scenario's report byte-for-byte in Node.js. It complements (not replaces) the
independent seed, RNG, sampling and dice test vectors. The report's native and
WASM equality is a runtime parity check, not an independent golden oracle.

## Run

Prerequisites are the Rust toolchain, the already-installed
`wasm32-unknown-unknown` target, Node.js, and the locked Cargo dependencies
already present in the local cache. The example requires the `chacha8` and
`seed-derivation` Cargo features; the core crate's `std` feature is not
required. The default feature set includes both requirements. This script does
not install anything or download executables/dependencies; Cargo is run in
offline mode. From the repository root:

```sh
rustc --version
cargo --version
node --version
./scripts/phase-1-wasm-smoke.sh
```

The script performs the equivalent steps below. The example is declared in
the manifest with its required features; this test does not modify production
feature definitions or source.

```sh
export CARGO_NET_OFFLINE=true
cargo run --quiet --locked --package fourfaam-dice-engine \
  --example phase_1_wasm_smoke > /tmp/phase-1-native-report.txt
cargo rustc --quiet --locked --package fourfaam-dice-engine \
  --example phase_1_wasm_smoke \
  --target wasm32-unknown-unknown \
  --release \
  -- \
  -C panic=abort \
  -C link-arg=--no-entry \
  -C link-arg=--export=phase1_wasm_smoke_report_len \
  -C link-arg=--export=phase1_wasm_smoke_report_byte
node scripts/phase-1-wasm-smoke.mjs \
  /tmp/phase-1-native-report.txt \
  target/wasm32-unknown-unknown/release/examples/phase_1_wasm_smoke.wasm
```

The shell script uses a temporary native report and removes it on exit. Node
instantiates the bare module with an empty import object, reads the report using
the test-only exported byte functions, and checks exact equality with native
output. It also checks the report header and success marker, validates the
reported 4d6 and d20 values/totals, and checks snapshot continuation and
scripted rejection/budget counts. A missing export, module instantiation error,
failed Rust scenario, mismatch, malformed output, or unexpected report causes a
nonzero exit. For example, changing the expected native report causes the exact
native/WASM equality assertion to fail before the test can print `PASS`.

## Scenario coverage

One Rust scenario uses the default features and includes:

- A BLAKE3-derived built-in `Seed256::from_u64` seed on ChaCha stream 17 and a
  directly observed raw word.
- Four d6 and one d20 rolls, with reported values, totals and shared budget
  accounting.
- A typed RNG snapshot taken after those dice, followed by two raw words from
  the original and a restored RNG; the scenario requires exact continuation.
- A controlled `sample_below(3)` rejection sequence (`0`, then `u64::MAX`),
  which must return 2 and account for one logical draw, two work units and two
  raw calls.

The WASM functions are a minimal smoke-test ABI only: a report-length export and
a report-byte export. They recompute the short report for each read instead of
using mutable globals. They use no `wasm-bindgen`, wrapper crate, production
binding, or imported JavaScript API. Node's built-in `WebAssembly.instantiate`
executes this bare module; this does **not** test browsers, official web
bindings, host entropy, browser APIs, or JavaScript/TypeScript conversions and
does not claim support for those targets. The smoke check covers this target
and the host on which the script is run; other native operating systems and
architectures need separate verification. Phase 1 acceptance remains pending
until its full gate and required test matrix are reviewed.
