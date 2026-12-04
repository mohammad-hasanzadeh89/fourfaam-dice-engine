# Fourfaam Dice Engine

The `fourfaam-dice-engine` core crate is a deterministic Rust dice and mathematics library. This README describes this crate as it exists in the local source package; it is not an installation guide for a published package.

## Core capabilities

- Roll standard, signed numeric-face, and weighted-face dice using caller-owned random sources. Optional capabilities provide the built-in ChaCha8 generator, deterministic seed derivation, and host entropy.
- Parse, validate, evaluate, and format FDN expressions under configurable resource limits. The bundled 4Faam6 rules are an FDN profile evaluated by the common profile engine, not a separate resolver.
- Use exact numerical utilities, structured errors, and explicit limits. Optional Serde support provides serialization for supported public data.
- Analyze probabilities separately from rolling. The opt-in `probability` feature provides exact rational distributions and structured budget, cancellation, and error handling; probability analysis consumes no RNG state and does not silently approximate.

## Cargo features

Default features are `std`, `chacha8`, `seed-derivation`, and `expressions`. `entropy`, `serde`, and `probability` are optional; `full` enables the complete feature set. FDN and 4Faam6 expression analysis through the probability API is available when both `probability` and `expressions` are enabled. The probability module itself can also be used without the expression or standard-library features.

In a local workspace checkout, enable exact probability analysis with:

```sh
cargo check --locked --offline -p fourfaam-dice-engine --features probability
```

This small Rust example uses that opt-in feature to calculate the exact sum distribution for two six-sided dice:

```rust
use fourfaam_dice_engine::probability::{
    standard_dice, ProbabilityControl, ProbabilityLimits,
};

fn main() {
    let distribution = standard_dice(
        2,
        6,
        ProbabilityLimits::default(),
        ProbabilityControl::new(),
    )
    .expect("the small exact distribution fits the default budget");

    assert_eq!(distribution.rows().count(), 11);
}
```

## Local validation

From the source workspace root, the following commands use the lockfile and cached dependencies only; they do not install dependencies or access the network:

```sh
cargo fmt --all -- --check
cargo test --workspace --locked --offline
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --locked --offline -p fourfaam-dice-engine --features probability
```

These are local checks, not a claim of support across untested targets or runtimes. This README contains no download or publication instructions.

## Phase 10 and legal status

**Phase 10 remains open.** This crate package is being prepared and checked locally only; it is not published and is not declared release-ready. The final project MIT license text and correct owner-supplied copyright attribution and year are still pending. The dependency notice files in `third-party-notices/` preserve selected third-party notice text for local package validation; they do not provide or resolve the project's own final license text or attribution.
