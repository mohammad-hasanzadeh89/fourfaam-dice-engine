# Phase 01 — deterministic RNG and universal dice

Status: accepted by the owner at candidate `2fd8877` and archived. See the Phase 1 gate report in `PROGRESS.md`. Source: v3 §§3–5, 7, 9–11, 13–14.1, 14.3, 16.2.

## Delivery sequence
1. Worker establishes minimal workspace/features, shared errors, RNG/BYOR contracts, checked bounds, versioned deterministic interfaces and license/CI policy; coordinator reviews and commits before dependent tasks. Choose maintained compatible dependencies; record versions and contract decisions. No need to settle all future API signatures now.
2. Split nonoverlapping work after shared interfaces are committed: built-in ChaCha8, seed derivation, streams and snapshot primitives; unbiased integer/dice sampling and random utilities (including custom numeric and programmatic weighted/symbolic faces); independent scripted-provider and mathematical test vectors. Further split if needed; never duplicate sampling code. Include integer ranges, exact-ratio chances, choose/weighted choose/shuffle and validation. Keep raw RNG call/rejection limits and draw accounting shared. Host entropy must be optional/configured for supported targets.
3. Integrate; independent review of seed encoding, draw order, unbiased boundary/rejection cases, errors, overflow, snapshots, determinism and feature independence. Run Rust native checks and WASM target check/smoke test, report what was actually verified. CI and license policy established, not a claim all targets tested.

## Gate
- Explicit-RNG/BYOR and basic stateful engine calls work; arbitrary positive die sizes (including d1, d32) and custom/weighted faces validated; sampling unbiased and deterministic under documented versioned algorithm.
- Integer/string/raw/entropy seeds, independent numeric streams, stateless hierarchical derivation and portable snapshot/restore primitives; verify order independence and exact continuation.
- Structured errors and checked limits; static invalid inputs do not consume RNG where possible; runtime consumption documented.
- Golden vectors independently verified; native tests, format and lint pass; supported feature checks and initial WASM verification recorded. No hidden randomness or global state.
- No FDN parser, 4Faam6, final serde bindings, production probability module or release publishing in this phase. Small necessary prerequisites only.
- Owner approval required before closing phase and beginning phase 2.
