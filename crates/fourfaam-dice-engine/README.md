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

## License and contributions

This crate is licensed under the MIT License, Copyright (c) 2026 Mohammad Hasanzadeh. The complete license text is included as `LICENSE` in this crate package. Contributions accepted into this project are licensed under these same MIT terms; contributors should submit only material they have the right to contribute. No separate contributor license agreement or additional ownership claim is made here.

## Release status

**Phase 10 remains open.** This crate package is prepared and checked locally only; it is not published and this README does not declare release readiness. External release gates, including remote CI execution and the remaining platform validation, are still pending. The files in `third-party-notices/` preserve selected third-party notice text and do not replace the respective upstream license obligations.

## Warranty, Liability and Support

Fourfaam Dice Engine is an independently developed open-source software project distributed under the MIT License.

The software is provided on an "AS IS" and "AS AVAILABLE" basis.

- No warranty, guarantee of correctness, or fitness for any particular purpose is provided. No guarantee of reliability is provided.
- No commitment is made to ongoing development, maintenance, technical support, security updates, bug fixes, or backward compatibility.
- The maintainer may modify, discontinue, archive, or cease maintaining the project at any time.
- Users are responsible for independently evaluating, testing, validating, and determining the suitability of the software for their intended applications. Users are also responsible for complying with applicable regulations.
- The software has not been certified for safety-critical, regulated, financial, gambling, medical, or other high-risk applications.
- No service-level agreement or contractual support arrangement is provided.
- Contributions, issue reports, and feature requests may be accepted or declined at the maintainer's discretion.

Nothing in this notice modifies the permissions granted by the MIT License or excludes liability that cannot lawfully be excluded.

All disclaimers in this notice apply only to the extent permitted by applicable law.

See the LICENSE file for the applicable licensing terms.
