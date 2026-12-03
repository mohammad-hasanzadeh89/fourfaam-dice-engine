# Phase 08 — WASM and JS/TS rolling bindings

Status: accepted under standing owner authorization at `32659ee57cc0cdf5201cd10bdc447872ba9f86ed`. See `PROGRESS.md` for gate evidence.

Source: technical spec v3 §§4–5, 11–12, 14.1.

## Scope and acceptance
Wrapper crate, browser and Node.js rolling/math/profile/snapshot bindings, typed declarations and precision-preserving values. Native/WASM golden vectors. No probability methods yet.

Verify the official wrapper in actual browser and Node.js runtimes, including deterministic native/WASM golden parity and precision-preserving interchange. Configure opt-in host entropy for supported browser and Node.js hosts, test acquisition and replay from the resulting seed, and document supported feature/target combinations and how entropy failures are reported. Phase 1 verified only the default core scenario in bare WASM under Node; it did not verify browser execution or a WASM entropy backend. Preserve deterministic, entropy-free builds without mandatory JS in the core.

Apply AGENTS.md and §14.3. Delegate implementation and independent verification; record the integrated candidate, actual results, decisions, and limitations. After all applicable gates pass, accept under the standing owner authorization, archive this task, and continue in order.
