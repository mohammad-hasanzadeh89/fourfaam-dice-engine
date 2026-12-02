# Phase 1 foundation contract

This note records the shared prerequisites for the later Phase 1 RNG and dice workers. It intentionally does not implement ChaCha8, seeds/derivation, snapshots, dice-sampling algorithms, or dice APIs.

## Provider contract

The public BYOR seam is:

```rust
pub trait RawU64Rng {
    fn next_raw_u64(&mut self) -> u64;
}
```

A provider returns one raw 64-bit word per call; it does not apply engine range reduction. Later samplers must own and version rejection mapping, evaluation order, and any no-RNG degenerate cases. Provider output quality and deterministic equivalence are the provider's responsibility. The core imposes no cloning, seeding, serialization, stream, cryptographic, or `std` requirement on a custom provider.

`RandCoreAdapter<R>` adapts a `rand_core::RngCore` by making exactly one `RngCore::next_u64` call per `RawU64Rng::next_raw_u64` call. `R` may be a provider or `&mut Provider`, so callers retain ownership and can use existing provider state. A standard provider's internal implementation details are not part of the engine's raw-call count: one call across this adapter boundary counts as one raw call.

Sampling code must use `Budget::next_raw_u64` for every provider call (including rejected candidates) and call `Budget::begin_draw` once per logical sample after static validation. A logical draw and a raw call are distinct: a rejected candidate adds a raw call but does not begin a second logical draw. Static errors should be returned before beginning a draw whenever possible. A failure after a draw or provider call does not roll back either the provider state or counters.

## Budget and validation API

`Limits` supplies independent optional maxima for work units, logical draws, raw RNG calls, sides per die, and custom face-list length. `None` disables a policy cap for trusted work, but checked arithmetic and representability checks remain active. Defaults are 1,000,000 work units, 10,000 logical draws, 100,000 raw calls, `u64::MAX` sides, and 100,000 face-list entries. These are initial policy defaults, not measured hard-memory guarantees. `Limits::validate_sides(u64)` preserves the entire positive `u64` side-count domain; no `i64` conversion is part of the interface. `validate_face_list_len` is intended to be called before list allocation/iteration where possible.

`Budget` is per operation/evaluation. Its counters are checked `u64`s. Limit/counter errors leave the failed increment unapplied; successful accounting is charged before the corresponding work/provider invocation. The crate provides primitives and consistent error shapes; future workers define which domain operations charge work units and must use the shared counters rather than private/unbounded rejection loops.

Shared errors are `Error::{InvalidInput, LimitExceeded, ArithmeticOverflow, UnsupportedVersion}`. The error carries a machine-readable input reason, resource/counter identity, limit and attempted value, or contract name/version; `std::error::Error` is implemented only with the `std` feature.

## Deterministic contract names

`version.rs` publishes version 1 constants for RNG output, seed derivation, die sampling, mathematical rules, FDN notation, FDN profile schema, and snapshot schema, following v3 §11. The FDN and snapshot constants reserve names only: a constant does not imply those later-phase contracts or implementations are complete. Sampling workers must freeze the raw-word consumption/rejection contract under `DICE_SAMPLING_VERSION` before shipping their implementation.

## Cargo features and platform edges

| Feature | Default | Dependency/edge | Foundation status |
|---|---:|---|---|
| `std` | yes | `rand_core/std` and optional dependency `std` edges | Standard error integration; foundation modules also compile without it. |
| `chacha8` | yes | optional `rand_chacha` | Dependency edge reserved; generator implementation intentionally not present. |
| `seed-derivation` | yes | optional `blake3` | Dependency edge reserved; seed formats/derivation intentionally not present. |
| `entropy` | no | `rand_core/os_rng` → `getrandom` | Native host entropy dependency edge reserved; seed API not present. Not supported on `wasm32-unknown-unknown` in this foundation. |
| `serde` | no | optional `serde` | Dependency edge reserved; no Serde integrations are present. |
| `full` | no | all foundation feature edges above | Convenience preset for this foundation only; it is not a claim that later expression, FDN, 4Faam6, or probability features exist. |

Default features intentionally omit host entropy, so normal core checks do not silently select a JS entropy backend and `wasm32-unknown-unknown` can compile without JavaScript dependencies. Entropy is an opt-in native capability edge; a later WASM wrapper may select/configure a supported entropy backend separately. No mandatory JS dependency is present in core. `--no-default-features` is the minimal foundation build. This feature list can grow additively as later implementations arrive.

## Dependencies and license policy

Direct dependencies are `rand_core` 0.9.x (MIT OR Apache-2.0), optional `rand_chacha` 0.9.x (MIT OR Apache-2.0), `blake3` 1.8.x (Apache-2.0 is an available permissive licensing alternative), `getrandom` through the optional `rand_core/os_rng` edge (MIT OR Apache-2.0), and optional `serde` 1.x (MIT OR Apache-2.0). `Cargo.lock` records resolved versions, including build and target-specific packages. The allowlist in `deny.toml` is MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, and Zlib; it does not globally admit CC0, copyleft, unknown, or proprietary terms. Dependencies whose SPDX expression offers an allowlisted alternative are accepted under that alternative; obligations/notices still apply.

**Metadata/source review (not an automated license-check result):** Locked Cargo metadata identifies `unicode-ident` 1.0.27 from crates.io with SPDX expression `(MIT OR Apache-2.0) AND Unicode-3.0`; `Cargo.lock` records package checksum `a2c754d6c33795a1c324727428e5a7dedb5b06195f9890bdbcba760d3e246563`. The existing MIT/Apache alternatives satisfy the first part of the expression; the separately required Unicode-3.0 term was reviewed and is admitted only by the crate-scoped `licenses.exceptions` entry for `unicode-ident`. The global allowlist remains unchanged. The dependency is permissively licensed, but its Unicode notice and conditions remain applicable: the copyright and permission notice must accompany copies/data/software or associated documentation, and a copyright holder's name may not be used to promote dealings without prior written authorization. The notice, including the warranty/liability disclaimer, is preserved verbatim in [`docs/third-party-notices/unicode-ident-1.0.27.txt`](third-party-notices/unicode-ident-1.0.27.txt). The configuration exception is scoped to the crate name, not a particular version; re-review it and the notice if the locked crate version changes. No copyleft, unknown, or proprietary terms were added to the allowlist or exception.

**Automated policy-check status:** CI explicitly invokes the cargo-deny `check` command with all features. The local `cargo-deny` executable is unavailable (`cargo deny --version` returned exit 101), so cargo-deny itself was not run locally; neither the automated license gate nor the full advisories/bans/sources check is claimed as passing here. The baseline dependency review found no other mandatory unallowlisted term, but the CI result remains outstanding until that workflow executes. The repository's MIT metadata is not the final owner attribution: publication remains blocked until the owner provides the correct copyright holder/year and complete MIT text. No owner attribution is invented here.
