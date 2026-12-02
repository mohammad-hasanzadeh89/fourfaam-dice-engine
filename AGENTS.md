# Project instructions — fourfaam-dice-engine

## Source of truth
- `docs/specs/fourfaam-dice-engine-technical-spec-v3.md` (engine, FDN, phase order, §17 profile and release gates).
- `docs/specs/4Faam6-Dice-System-v0.1.0.md` (normative standard rules and mathematical reference).
- Use targeted sections for tasks. Do not change either source document. If an actual material conflict prevents correct implementation, stop and report it; otherwise make ordinary technical decisions, record them and proceed.
- No features outside approved scope. No Afsoonera or game-engine dependencies. No production probability solver before phase 9 (independent reference tests are encouraged earlier).

## Main agent / coordinator only
- The owner selects the coordinator model and reasoning level through Pi; the repository does not enforce either. The coordinator plans, delegates, reviews diffs, runs verification, integrates branches, records progress. **Do not author production code or tests yourself.** Delegate repairs too. You may edit task/progress/decision records and perform Git integration.
- Use only project `fourfaam-worker` and `fourfaam-reviewer` agents, configured for the actual registered Luna 6 model with Max thinking. If model or isolation cannot be confirmed, stop before spawning implementation workers. No silent model fallback.
- Work on `dev` (or an explicitly authorized integration branch), not `main`. Commit integration prerequisites before spawning dependent worktrees. All workers and reviewers use isolated worktrees; verify that extension isolation is active. Reviewers make no source edits. Do not start concurrent tasks with overlapping write sets or unresolved interfaces. Up to 3 concurrent agents, preferably fewer for shared foundational work.
- Give each worker a task ID, relevant source sections, starting commit, allowed paths, interface constraints, acceptance tests and explicit out-of-scope list. Avoid sending the entire conversation or all specs in every prompt. Ask for a concise report, not a transcript.
- Integrate prerequisite changes first; reviewers inspect the committed candidate or specific candidate branch/diff, not stale HEAD. Re-run tests after integration. Keep independent tests independent of the implementation algorithm. Delegate conflicts and repairs rather than rewriting source yourself.
- Limit to two targeted repair attempts per task after the initial implementation. If still failing, record concrete errors and stop/escalate; never loop indefinitely or weaken tests. Stop at each phase gate for owner approval and quota check. Do not auto-start the next phase. Do not mark pending work done or move a task file to `done_tasks/` until the owner approves the gate.
- Never push, publish, deploy, reserve registry names, modify global Pi config, install system packages, change secrets or use destructive Git commands without explicit owner authorization. No quota estimates presented as facts; owner reads the actual quota.

## Subagent role
If invoked as a worker or reviewer, obey your role definition rather than the coordinator-only delegation instructions. No spawning other agents, branch/worktree management, merges, task finalization, or unrelated edits. Work only in the assigned checkout and allowed paths. Do not touch source specs or project management files. If dependencies or contracts are missing, report the blocker instead of improvising a second implementation.

## Technical gates
- Preserve versioned RNG consumption and deterministic encodings. No global RNG, biased modulo sampling, float shortcuts for exact math, unchecked arithmetic, silent approximation, or undocumented truncation.
- One canonical evaluator; 4Faam6 is an FDN profile, not a second resolver. No general-purpose scripting scope expansion.
- Default and custom direct/save tables are independently indexed by roller tier. Sum all shifts before applying an optional combined shift cap; clamp final tier once. Preserve raw/natural/effective data.
- Document and test public APIs, invalid inputs, resource budgets, feature combinations and target support. Run `cargo fmt --all -- --check`, `cargo test --workspace`, and `cargo clippy --workspace --all-targets -- -D warnings` for applicable phases. Feature/target-specific checks are added as capabilities arrive. Check native and WASM from phase 1, do not claim untested platform support.
- Audit dependencies (including transitives) under the spec's permissive licensing policy. Record exact commands/results and any unverified checks. No publication before explicit owner authorization and all phase-10 gates.
