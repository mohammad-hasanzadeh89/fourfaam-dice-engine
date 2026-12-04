# Phase 9 H7 — probability benchmark and parity record

This page records the H7 native and Node/WASM timing reports and the H6B
Node/Firefox parity report supplied for this checkout. These are local
measurements and checks, not performance guarantees or a tuning recommendation.
They do not constitute a phase/release acceptance decision, a support statement
for other platforms, an automated licensing result, or a publication claim.

## Reproducing the local run

Run from the repository root with the locked Rust dependencies already
available in Cargo's local cache, Node.js, and (for browser parity) Firefox
already present. Cargo is instructed to stay offline; these commands do not
install packages or fetch dependencies. `manifest-v1.json` is the H6A native
fixture consumed by the JavaScript tools, not either benchmark report.

```sh
OUT=/tmp/fourfaam-p09-validation
mkdir -p "$OUT"

# Deterministic native semantic fixture (fixture_version 1, 15 cases).
cargo run --locked --offline --release \
  -p fourfaam-dice-engine-wasm --example probability_parity \
  > "$OUT/manifest-v1.json"

# Direct native core-solver timings.
cargo run --locked --offline --release \
  -p fourfaam-dice-engine-wasm --example probability_benchmark \
  > "$OUT/native-benchmark.json"

# Explicit release bare-WASM artifact for the Node and Firefox runs.
cargo build --locked --offline --release \
  --target wasm32-unknown-unknown -p fourfaam-dice-engine-wasm --lib

node crates/fourfaam-dice-engine-wasm/js/probability-benchmark-node.mjs \
  --wasm target/wasm32-unknown-unknown/release/fourfaam_dice_engine_wasm.wasm \
  --manifest "$OUT/manifest-v1.json" \
  > "$OUT/node-benchmark.json"

node crates/fourfaam-dice-engine-wasm/js/probability-parity-node.mjs \
  --wasm target/wasm32-unknown-unknown/release/fourfaam_dice_engine_wasm.wasm \
  --manifest "$OUT/manifest-v1.json" --firefox firefox \
  > "$OUT/node-firefox-parity.json"
```

The `probability-parity-node.mjs` command executes the Node checks and runs a
fresh headless Firefox profile against the same manifest and WASM bytes. An
explicit Firefox executable can replace `firefox`. The reports below are from
the actual files named in their provenance record, not from a rerun of the
commands above.

### Recorded artifacts and local versions

| Record | Source file | SHA-256 / identity |
|---|---|---|
| H6B Node/Firefox parity report | `/tmp/fourfaam-p09-h6b.g8ZJwp/report.json` | `f48b0aed06611bc279e155bdf796f6a15127cafe6a9eec2f4e667db3db488b8b` |
| H6A fixture manifest used by parity and Node timing | `/tmp/fourfaam-p09-h6b.g8ZJwp/native.json` | `691fd0f9f1832e52a2d5c5c5432bf5e6848cf65b6a0031dbbeec07dbf718d4c6`; fixture version 1, 15 cases |
| H7A native timing JSON | `/tmp/fourfaam-p09-h7a.aUOqJf/native.json` | `c6938a88dcf6f4154487c44ad323a8da7d7bcece63c9893c39f249a32113dbd2` |
| H7B Node timing JSON | `/tmp/fourfaam-p09-h7b.MKsObP/node.json` | `8efeab56a16564fddecd0679a0290369f4f21d25e25e5981db61e0e27a3a664e` |
| WASM measured by H7B and H6B | release `wasm32-unknown-unknown` artifact | SHA-256 `d5b4894f7c1ae2f11bc36d68cc4fb3f0b53de5c62cf6afe9ff2af4c2f31467be`; 2,462,028 bytes; zero imports |

The local environment was Linux x86-64: `rustc 1.100.0
(0ef1bc386 2026-11-09)`, Cargo `1.100.0`, Node.js `v26.13.0`, V8
`14.6.202.34-node.40`, and Mozilla Firefox `160.0.1`. The WASM target was
installed. The H7A JSON itself reports its clock and measurements but does not
record Rust or Cargo versions; the Rust toolchain versions here were checked
separately in the local environment. These observations cover this environment
only.

## What the fixture and parity check cover

The H6A manifest is version 1 and has 15 cases across these eight ABI
operations:

- `probability_standard_dice`
- `probability_numeric_faces`, `probability_weighted_numeric_dice`, and
  `probability_weighted_face_positions`
- `probability_finite_expression` and `probability_exploding_die`
- `probability_finite_profile` and `probability_fourfaam6_statistics`

The fixture checks exact result/error semantics. Fractions and integer outcomes
are exact, not floating-point comparisons. The parity report says all 15 cases
matched in Node and Firefox. Its semantic comparison ignores JSON object-key
order and preserves array order. It does **not** compare usage counters for
exact equality across runtimes: usage is omitted from the semantic equality
view, while each runtime checks available counters independently against the
configured defaults. The recorded report explicitly has
`usage_exact_values_compared: false`. It also records recovery after an
oversized WASM response and a matched legacy deterministic `rollDice(4d6)`
sentinel with the input snapshot unchanged.

### Applicable defaults and unexercised boundaries

The five probability-analysis defaults used by the benchmark and H6B checks are
100,000 distribution entries, 1,000,000 intermediate states, 10,000,000
elementary operations, 65,536 numerator/denominator bits, and 67,108,864
estimated working-memory bytes (64 MiB). `max_elapsed` is disabled by default;
H7A records it as null. These are engine policy/accounting values, not process
RSS or allocator hard limits. The default 4Faam6 percentage tables used by the
TD 14 case are independently indexed by final tier 1–8: direct
`[30, 45, 60, 75, 90, 100, 120, 150]` and saving throw
`[150, 120, 100, 90, 75, 60, 45, 30]`.

The H7A JSON does not expose the expression parser's `ExpressionLimits` or
profile `PreflightLimits`. The benchmark example uses their defaults; their
source definitions set expression source length to 4,096 bytes, structural
nodes to 1,024, scalar depth to 64, and profile preflight to 65,536 total
sample values, 65,536 aggregate input-list values, and 1,000,000 work units.
These are distinct from `ProbabilityLimits`. The H7A JSON also does not emit
those limits as per-case measurements. H7A checks one probability cap at a
boundary (zero distribution entries); H6B also includes a matched
`max_distribution_entries: 1` rejection for `1d2`. The reports do not exercise
boundaries for the other four probability caps, elapsed deadlines, expression
caps, or profile preflight caps. H6B's 1,024-face response case is at the
accepted face-slot intake maximum, but it does not test a 1,025th face.

## Timings

Each timing report used three warmups and 15 measured runs and reports minimum,
median, and maximum. H7A uses `std::time::Instant` and times calls to the direct
native probability solvers, with fixture/setup and JSON reporting outside the
solve interval. H7B uses `process.hrtime.bigint()` and times one total
synchronous public JavaScript API call, including host input encoding, ABI
execution, solve, validation performed inside the public JavaScript API, and
response decoding or structured-error conversion. Benchmark-side result/error
assertions, setup, and reporting are excluded. It has no solver-only breakdown.
Both tables retain the reports' nanosecond units and exact measured values.

For finite results, usage below is `peak distribution entries / peak
intermediate states / elementary operations / peak estimated bytes`. A dash
means that public query did not expose usage or the rejected/overflowed
operation returned no usage; it is not a zero count.

### H7A — direct native core solver

| Case | min / median / max (ns) | Usage tuple or outcome |
|---|---:|---|
| Standard `2d6` | 5,699 / 5,866 / 7,261 | `11 / 36 / 654 / 4,566` |
| `2d[0,1]!{1}kh1` finite scalar | 4,666 / 4,730 / 4,950 | `9 / 9 / 675 / 2,514` |
| Exploding d2 point at 257 | 385 / 397 / 472 | —; analytical query exposes no usage; exact value `1 / 680564733841876926926749214863536422912` |
| Ordered two-output profile from `2d32` | 943,644 / 945,947 / 1,086,117 | `1,024 / 1,024 / 66,878 / 1,210,766` |
| Default TD 14 typed statistics | 4,453,914 / 4,497,326 / 8,494,037 | `8 / 1,296 / 631,170 / 835,840` |
| `2d6`, distribution-entry limit set to zero | 17 / 17 / 39 | Rejected: distribution entries, limit `0`, attempted `6`; no usage result |

The TD 14 case has no modifiers, advantage sources, or independent shifts,
enables natural criticals, has no combined-shift cap, and omits percentage
tables to select the defaults above. Its exact expected percentages are
`54805/648` direct and `52085/648` saving throw.

### H7B — public Node.js API over WASM

| Case | min / median / max (ns) | Usage tuple or outcome |
|---|---:|---|
| Standard `2d6` | 62,581 / 74,148 / 110,557 | `11 / 36 / 654 / 2,726` |
| `2d[0,1]!{1}kh1` finite scalar | 59,136 / 67,655 / 81,652 | `9 / 9 / 675 / 1,610` |
| Exploding d2 point at 257 | 14,167 / 17,753 / 29,028 | —; analytical query exposes no usage |
| H6A repeated-output finite profile | 50,763 / 58,106 / 68,730 | `2 / 3 / 59 / 3,840` |
| Default TD 14 typed statistics | 4,542,663 / 4,650,165 / 4,902,521 | `8 / 1,296 / 631,170 / 835,760` |
| `2d6`, distribution-entry limit set to zero | 7,548 / 8,279 / 16,050 | `resource_limit_exceeded`; rejected analysis returns no usage |
| 1,024-face response overflow | 849,282 / 924,165 / 1,221,552 | Transport overflow, not an analysis-budget result; no usage returned |
| Same-instance recovery with `1d2` after overflow | 12,355 / 14,164 / 23,567 | `2 / 2 / 21 / 560`; two rows, each mass `1/2` |

The two profile timings are intentionally different workloads. H7A times the
direct native `finite_profile` solver on ordered output positions from `2d32`
(1,024 result rows). H7B times the public JS call for the H6A opaque profile
built from `1d[1,1,3]`, passing repeated output IDs `[0,0]` and obtaining two
rows; the profile JSON SHA-256 is
`886ed2f9db8e1f3972d8b409ecc09033d35c6a57b04aa67537567e1bc629073b`. Neither
profile timing is a like-for-like comparison.

Do not infer WASM serialization cost by subtracting H7A from H7B: the former is
a direct core solve, whereas the latter includes the whole public host call.
Likewise, `peak_estimated_memory_bytes` is engine-side accounting, not JS heap,
serialization-buffer, allocator, or process RSS measurement. The reports
provide neither an RSS measurement nor a decomposition of JavaScript/ABI/solve
work. Timings are local observations, not cross-machine comparisons or a
performance guarantee.

## Caps, transport overflow, and cooperative work control

The native H7A cap case is a direct solver budget rejection, with the recorded
resource, limit, and attempted count above. In H7B the same zero-entry setting
is surfaced as `resource_limit_exceeded`, with no usage on the rejected
analysis. Separately, H7B uses 1,024 distinct numeric face slots (`0` through
`1023`), within the input slot cap, to produce a valid 1,024-row law too large
for the fixed 65,536-byte ABI response. It returns
`resource_limit_exceeded` because the encoded response cannot fit; this is not
an analysis-budget rejection, and no truncated law or usage is returned. The
same engine instance then successfully answers `1d2`. H6B likewise records a
matched overflow and same-instance recovery. These outcomes distinguish solver
budget enforcement from bounded transport output.

Native `ProbabilityControl` offers optional synchronous progress/checkpoint
callbacks for cooperative cancellation and a caller-supplied monotonic clock
when a deadline is configured. The engine creates no thread, and elapsed-time
limits are off by default; cancellation is only observed at cooperative
checkpoints. The benchmark examples pass `ProbabilityControl::default()`, so
they do not exercise cancellation or a deadline.

The public JavaScript probability methods used here are synchronous. No
in-call cancellation or async/worker facility was measured or established by
these reports. In Firefox the parity harness runs the work in its page context
on the browser main thread, so a long solve can block that thread; applications
needing UI responsiveness must arrange their own worker strategy. This local
headless Firefox run does not establish a broader browser or platform support
matrix.
