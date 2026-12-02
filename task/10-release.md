# Phase 10 — Release validation and packaging

Status: pending; do not start until previous phase accepted.

Source: technical spec v3 §§12–14, 18.

## Scope and acceptance
Feature/target matrix, independent correctness and deterministic checks, benchmarks, license audit, documentation and packaging. Owner supplies copyright, selects npm name and authorizes publication; no publication automatically.

Before release, run and record the actual supported platform and feature matrix, including native Linux x86-64/ARM64, Windows, macOS, browser WASM and Node.js WASM, with deterministic vectors and supported entropy configurations. Do not infer platform support from compile-only or one-host tests. Run the automated `cargo-deny` (or equivalent) audit across direct, transitive, development, build and target-specific Rust dependencies and the npm license audit; verify the CI jobs actually execute and pass, review new licenses and retain all required notices. Phase 1 ran locked graph and manual license-text review, not the automated audit or remote CI.

Apply AGENTS.md and §14.3. Delegate implementation and independent verification; record the integrated candidate, actual results, decisions, and limitations. After all applicable gates pass, accept under the standing owner authorization, archive this task, and continue in order.
