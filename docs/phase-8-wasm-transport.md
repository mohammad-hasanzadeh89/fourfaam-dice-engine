# Phase 8 WASM transport foundation

This is the initial Phase 8 wrapper foundation, not the complete rolling API.
The wrapper package is MIT, `publish = false`, version-synchronized through
workspace metadata, and builds as both `cdylib` and `rlib`. It depends only on
the existing core with `std` and `serde`, plus the already-locked Serde/JSON
crates. The deterministic base has no JS imports, host entropy, global RNG,
network access, or wrapper-side random state. No npm name or package metadata is
reserved.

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
Every request field is required, unknown fields and unknown operation/mode
values are rejected, and malformed UTF-8/JSON, noncanonical decimal strings,
zero denominators, out-of-range values and unsupported versions produce a
bounded JSON error with a stable `code` and message. Input and output never
silently truncate. The only implemented operation is `round_exact`; its input
is an `i128` numerator string, positive `u128` denominator string, core rounding
mode/convention, and required nullable `minimum_magnitude` (`null` or a
canonical unsigned `u128` decimal string). Output is a canonical decimal string
for the rounded `i128`. Exact arithmetic and tie behavior delegate to core
`ExactRational` and `RoundingConfig`; no float conversion is performed.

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
through `JSON.parse` and `Number` would lose values above `2^53 - 1`. The
wrapper's downstream adapter plan is to define typed wrapper DTOs that decode
those fields into Rust integer types and expose them to JS as bigint; where a
JSON-compatible string boundary is needed, adapt the wrapper DTO to canonical
decimal strings **before** handing data to JavaScript. Never parse native wide
Serde integers through a JS number, mutate core wire contracts, or guess from a
lossy parsed value. Phase 7 decimal-string rational and snapshot fields already
retain precision. This foundation implements only the exact-rounding slice,
not the broader snapshot/request adapters.

## Verification boundary

`js/node-smoke.mjs` exercises the compiled bare-WASM module in Node, including
no imports, ABI/version and buffer checks, structured malformed/oversize input
errors, exact values above `2^53`, positive/negative ties, minimum magnitude,
and zero. `js/index.mjs` is written for browser and Node parity, but this initial
slice is not a claim that the full Phase 8 browser API or all supported browser
versions have been verified. See the implementation test report for the actual
runtime checks performed.
