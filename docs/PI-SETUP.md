# Local setup — Pop!_OS, Oh My Zsh, Pi

From `/mnt/wd/workspace/fourfaam-dice-engine`:

1. Inspect tools with `command -v git rustup cargo rustc pi node npm python3`. Use Rust stable (edition 2024) and install `rustfmt`, `clippy`, `wasm32-unknown-unknown` with `rustup component add rustfmt clippy` and `rustup target add wasm32-unknown-unknown`. If needed, install Rust via the official rustup instructions; system package changes are owner-controlled. Do not reinstall Pi/Node if already working.
2. Keep the installed `@tintinweb/pi-subagents` extension. Do not install Gotgenes or a second worktree extension. Tintinweb provides worktree isolation itself.
3. Project agents pin `openai/gpt-6-luna` with Max thinking and `isolation: worktree`. Confirm actual resolution and effective thinking in `/agents`. In project Settings, keep worktree isolation enabled, disable default agents and scheduling where available, and cap foreground/background concurrency at three (coordinator must also enforce three total). Do not use fallback agent/model. Run a no-code smoke delegation before development; these controls are not a security sandbox.
4. `bash scripts/preflight.sh`, then `cargo test --workspace` and `cargo check --workspace --target wasm32-unknown-unknown`. An empty baseline test is only a smoke test. If Rust components are missing, fix them before development.
5. From the new repo only: `git init -b main`, `git add .`, `git commit -m 'chore: prepare dice engine development workspace'`, `git switch -c dev`. If Git requires identity, configure your own local name/email before committing. Do not overwrite an existing repo. Worktree agents require a committed HEAD. Do not run implementation on main.
6. Start `pi` on dev; select the coordinator model and reasoning level in Pi. The repository does not restrict those settings. Confirm the worker/reviewer models, reasoning and worktree provider with a small smoke delegation that writes no production code. Only after this is correct, paste `START-PHASE-1.md` into Pi. Optional VS Code: `code .`.

The coordinator may use up to three independent, nonoverlapping isolated subagents. Follow the standing authorization in `AGENTS.md`: verify and record each applicable gate, accept and archive the completed milestone, and continue in order unless genuinely blocked. Do not use sudo, modify global Pi config, publish packages, or push. Resume an existing project from `PROGRESS.md`, not the initial bootstrap prompt.

Reference: https://github.com/tintinweb/pi-subagents
