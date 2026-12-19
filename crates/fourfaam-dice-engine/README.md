# Fourfaam Dice Engine

Deterministic dice rolling, FourFaam Dice Notation (FDN), 4Faam6 rule profiles, exact arithmetic and optional exact probability analysis for Rust.

[Source repository and documentation](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine) · [Release verification](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/blob/main/docs/release-validation.md)

**Version 0.1.1 — released December 19, 2026.** [crates.io package](https://crates.io/crates/fourfaam-dice-engine/0.1.1). Documentation-only update over [v0.1.0](https://crates.io/crates/fourfaam-dice-engine/0.1.0) (released December 5, 2026); engine behavior, APIs and the release-verification record are unchanged.

## Quick start

Install the published core with `cargo add fourfaam-dice-engine@0.1.1`. Local path dependencies remain supported for development.

```rust
use fourfaam_dice_engine::{DiceEngine, DiceRequest, ExpressionRequest, fdn};
use fourfaam_dice_engine::rng::ChaCha8Rng;
use fourfaam_dice_engine::fourfaam6::{standard_profile, FourFaam6Options};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut engine = DiceEngine::new(ChaCha8Rng::from_u64(42));

    let dice = engine.roll(DiceRequest::new(2, 6))?;
    println!("{:?} = {}", dice.values(), dice.total());

    let expression = fdn::parse("4d6kh3")?;
    let result = engine.roll(ExpressionRequest::new(&expression))?;
    println!("{}/{}", result.value.numerator(), result.value.denominator());

    let profile = standard_profile()?;
    let resolved = profile.resolve([4, 3, 2, 3], FourFaam6Options::new(14))?;
    assert_eq!(resolved.final_roller_tier.number(), 4);
    Ok(())
}
```

FDN supports expressions such as `2d6`, `1d20+5`, `4d6kh3`, `2d10+2d4` and `1d100-1d8`. The 4Faam6 profile uses the common FDN evaluator and returns typed outcome tiers, not a second independent rules implementation.

## Deterministic streams and replay

```rust
use fourfaam_dice_engine::rng::{ChaCha8Rng, Seed256};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Seed256::from_u64(42);
    let mut combat = ChaCha8Rng::from_seed(root.derive_child("combat"));
    let _loot = ChaCha8Rng::from_seed(root.derive_child("loot"));
    let saved = combat.snapshot();
    let mut restored = ChaCha8Rng::restore(&saved)?;
    use fourfaam_dice_engine::RawU64Rng;
    assert_eq!(combat.next_raw_u64(), restored.next_raw_u64());
    Ok(())
}
```

## Exact probability

Enable the `probability` feature in your Cargo dependency. For a released package, use `cargo add fourfaam-dice-engine@0.1.1 --features probability`.

```rust
use fourfaam_dice_engine::probability::{
    standard_dice, ProbabilityControl, ProbabilityLimits,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pmf = standard_dice(2, 6, ProbabilityLimits::default(), ProbabilityControl::new())?;
    assert_eq!(pmf.rows().count(), 11);
    Ok(())
}
```

Probability operations return exact fractions or explicit errors, never approximate results. They consume no RNG state.

## Features

Default: `std`, `chacha8`, `seed-derivation`, `expressions`. Optional: `entropy`, `serde`, `probability`; `full` enables all. Core rolling supports caller-owned RNGs. Use `probability` together with `expressions` for FDN and 4Faam6 analysis. The probability module itself can be used without expressions or std.

## Local validation

From the repository root with dependencies cached:

```sh
cargo fmt --all -- --check
cargo test -p fourfaam-dice-engine --locked --offline
cargo test -p fourfaam-dice-engine --no-default-features --locked --offline
cargo test -p fourfaam-dice-engine --features probability --locked --offline
```

The repository-level [README example guard](../../scripts/check-readme-examples.sh) extracts and compiles/runs this README's three Rust programs as part of its six Rust examples, then executes the npm README quick start from an installed local candidate tarball. See the [web package guide](../fourfaam-dice-engine-wasm/npm/README.md) for private and owner-prepared public-mode candidate commands.

See the linked release record for actual verification and platform limits. External release gates remain open.

## License and contributions

MIT; see the included `LICENSE` and `third-party-notices/`. Contributions accepted into this project are licensed under these same MIT terms; submit only material you have the right to contribute. No separate contributor license agreement or additional ownership claim is made here.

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
