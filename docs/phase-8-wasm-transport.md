# Phase 8 WASM transport and verified host boundary

The Phase 8 wrapper package is MIT, `publish = false`, version-synchronized
through workspace metadata, and builds as both `cdylib` and `rlib`. Its
`Cargo.toml` disables core defaults and enables exactly `std`, `serde`,
`chacha8`, and `expressions`, alongside the locked Serde/JSON dependencies.
The bare-WASM module has no JavaScript imports or native entropy; deterministic
operations use explicit snapshots and retain no global RNG state. The separate
JavaScript host-entropy helper is opt-in; see
[Phase 8 host entropy](phase-8-wasm-entropy.md).

## Bare WASM ABI v1

The module exports its linear memory and these functions:

| Export | Meaning |
|---|---|
| `fourfaam_wasm_abi_version()` | ABI version (`1`). |
| `fourfaam_wasm_input_ptr()` / `fourfaam_wasm_input_capacity()` | Address and capacity of the instance-owned UTF-8 request buffer. |
| `fourfaam_wasm_output_ptr()` / `fourfaam_wasm_output_capacity()` | Address and capacity of the instance-owned response buffer. |
| `fourfaam_wasm_execute(input_len)` | Validate and process the request bytes already copied into the input region. |
| `fourfaam_wasm_response_len()` | Response byte length from the last successful transport call. |

Both buffers have a fixed 65,536-byte capacity. The host obtains addresses and
capacities from the current module instance and checks the ranges against its
`memory.buffer`. The input region is writable by the host: copy request bytes
into it with a typed array before calling `execute`. The output region is
read-only to the host: do not write to it; after `execute`, check status and
response length, then copy/decode its bytes before the next call. The input
address is exported from `Vec::as_mut_ptr` while Rust holds an exclusive
`RefCell` borrow; that borrow ends before the pointer export returns. No Rust
borrow is held while the host accesses linear memory or between exported calls,
and the instance-owned buffer allocations are not resized. `STATUS_READY = 0`
means a response is available, including a structured request error;
`STATUS_BUSY = 1` means the per-instance transport state could not be borrowed
reentrantly and response length is zero. Oversize input is reported as a
structured `request_too_large` error without reading past the input region. The
host-neutral `js/index.mjs` loader validates ABI version, exports, imported
functions (none are accepted), pointer ranges, nonoverlap, response size,
UTF-8, JSON shape, and canonical result strings.

Buffers are owned and initialized by Rust for each instance. Hosts do not pass
foreign allocations or call a Rust allocator, and the transport does not
dereference raw pointers. The returned offsets are only addresses for bulk
access to that instance's exported linear memory; the host may write only the
input region and must treat the output region as read-only. Do not retain offsets
or an instance's memory view across instances; refresh `memory.buffer` after
calls because WebAssembly memory growth can replace the view. Each instance has
independent buffers and no shared request state. Calls are synchronous; one
host should serialize requests to a given instance. The module has no request
cancellation or ambient services.

The strict JSON envelope is versioned independently from native Serde DTOs.
Every request field is required except where an operation explicitly documents a
host helper default; unknown fields and unknown operation/mode values are
rejected, and malformed UTF-8/JSON, noncanonical decimal strings, zero
denominators, out-of-range values and unsupported versions produce a bounded
JSON error with a stable `code` and message. Input and output never silently
truncate. ABI v1 keeps the original flat `round_exact` request/response: its
input is an `i128` numerator string, positive `u128` denominator string, core
rounding mode/convention, and required nullable `minimum_magnitude` (`null` or
a canonical unsigned `u128` decimal string). Output is a canonical decimal
string for the rounded `i128`. Exact arithmetic and tie behavior delegate to
core `ExactRational` and `RoundingConfig`; no float conversion is performed.

The initial explicit-state dice routes are `create_snapshot`,
`validate_snapshot`, and `roll_dice`; their schemas, TypeScript types,
precision-preserving outputs, deterministic vectors, and resource boundaries
are documented in [Phase 8-B dice state](phase-8-wasm-dice-state.md). Snapshot
fields retain the existing Phase 7 native Serde schema. Dice counts, sides,
values, totals, streams, positions, and returned budget counters use canonical
decimal strings at the JSON boundary; the JS API exposes wide values as
`bigint`. Each roll restores only the supplied snapshot into a local provider
and returns its next typed snapshot, with no global or cross-call RNG state.

## JavaScript and precision boundary

`js/index.mjs` is host-neutral ESM: it uses only `WebAssembly`, `TextEncoder`,
`TextDecoder`, and `BigInt`, and has no Node globals or imports. Browsers and
Node use this same loader and `.wasm` artifact; each host supplies bytes/module
(e.g. a browser may fetch its own URL before calling the loader). The declaration
file `js/index.d.mts` matches the directly imported `js/index.mjs` under
TypeScript NodeNext resolution. It requires bigint rational fields and returns
bigint, so a JavaScript `Number` cannot silently pass as a wide integer. The
strict type smoke `js/type-smoke.mts` checks BigInt inputs and outputs and
rejects Number substitutions without adding package dependencies. Bigints are
range checked before their canonical decimal strings enter the JSON transport. The
operation preserves the core generic default (Half Up, magnitude, no minimum)
and accepts all modes, conventions, and the optional minimum policy.

Core native Serde wire remains unchanged. Some Phase 7 DTOs encode `u64` as
JSON integer tokens (for example limits and budget counters); passing these
through `JSON.parse` and `Number` would lose values above `2^53 - 1`. The dice
state adapter emits recorded `BudgetUsage` counters as canonical decimal
strings and converts them to JS `bigint`. Never parse native wide Serde
integers through a JS number, mutate core wire contracts, or guess from a lossy
parsed value. Phase 7 snapshot stream/position fields already use decimal
strings and are passed through the existing core snapshot decoder/validator.

## Verified portability boundary

This matrix records observed test configurations only; it is not a general
compatibility guarantee.

| Environment | Evidence and boundary |
|---|---|
| Native Rust | Coordinator checks ran on Linux x86-64. No other native OS or architecture is established here. |
| Bare WASM and JavaScript | The import-free `wasm32-unknown-unknown` artifact was exercised in Node.js 26.13.0 and actual Firefox 160.0.1. The Node fixture asserts the module has no imports, and the shared loader rejects imported functions. Endpoint fixtures cover deterministic numeric dice and explicit snapshot continuations, FDN text and native-AST rolling, generic profile evaluation/rolling, standard 4Faam6 resolution/rolling, read-only FDN metadata, and exact math. |
| Optional host entropy | Firefox exercised the default `globalThis.crypto` provider; Node exercised an explicitly supplied `node:crypto.webcrypto` provider. Entropy acquisition is a JavaScript host helper, not a WASM import or part of deterministic rolling. No other browser, Node version, or host provider is established. |

The wrapper's runtime evidence is for the fixed core feature set listed above.
Core-only `cargo check` results for other `wasm32-unknown-unknown` feature
combinations in project history are compile-only evidence; they do not describe
additional wrapper configurations or wrapper runtime support. The core
`entropy` feature is a native OS entropy capability, is not enabled by this
wrapper, and is not supported by the bare-WASM target. It is distinct from the
explicit host Web Crypto helper.

Focused endpoint contracts and vectors: [dice and portable state](phase-8-wasm-dice-state.md), [FDN](phase-8-wasm-fdn.md), [native FDN AST](phase-8-wasm-ast.md), [generic profiles](phase-8-wasm-profile.md), [4Faam6](phase-8-wasm-fourfaam6.md), [FDN metadata](phase-8-wasm-metadata.md), [exact math](phase-8-wasm-math.md), and [host entropy](phase-8-wasm-entropy.md).

From the repository root, the existing offline Node fixture can be run with the
locked dependencies and WASM target already available:

```sh
cargo build --offline --locked --release -p fourfaam-dice-engine-wasm --target wasm32-unknown-unknown
node crates/fourfaam-dice-engine-wasm/js/node-smoke.mjs target/wasm32-unknown-unknown/release/fourfaam_dice_engine_wasm.wasm
```

The existing declaration fixture can be checked without a package-manager
command using a TypeScript compiler already supplied by the user (5.9.3 was
used for the recorded check):

```sh
tsc --noEmit --strict --target ES2022 --module NodeNext --moduleResolution NodeNext crates/fourfaam-dice-engine-wasm/js/type-smoke.mts
```
