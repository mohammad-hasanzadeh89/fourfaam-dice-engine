# 4Faam Dice Engine

Deterministic dice rolling, programmable dice expressions and exact probability analysis for Rust and WebAssembly.

4Faam Dice Engine is a reusable toolkit for games, tabletop RPG tools, procedural generation, simulations and balance analysis. Use ordinary dice or custom faces, evaluate FourFaam Dice Notation (FDN), or resolve the bundled eight-tier 4Faam6 system through the same declarative rule-profile evaluator.

**Version 0.1.1 — released December 19, 2026.** MIT licensed. The Rust crate is on [crates.io](https://crates.io/crates/fourfaam-dice-engine/0.1.1) as a documentation-only update over v0.1.0; the unchanged web artifact remains [npm 0.1.0](https://www.npmjs.com/package/fourfaam-dice-engine/v/0.1.0). Both v0.1.0 public archives match the verified release checksums. See [release verification](docs/release-validation.md#public-registry-release-2026-12-05).

## Features

- Standard, custom and weighted dice; unbiased sampling and exact chance helpers.
- ChaCha8 with reproducible seeds, independent numeric streams, named child seeds, portable snapshots and bring-your-own RNG.
- FDN expressions with arithmetic, custom faces, keep/drop, rerolls, explosions, success counting and numerical functions.
- Typed, validated rule profiles, including the canonical 4Faam6 profile; manual resolution and sampled resolution share pure semantics.
- Eight outcome tiers, stacked advantage and tier shifts, configurable direct/save tables, and exact rounding/scaling utilities.
- Exact finite probability distributions and supported analytical exploding-dice queries, with configurable resource budgets and structured errors instead of silent approximation.
- Optional Serde, a lightweight `no_std + alloc` core, and a separate ESM/TypeScript WebAssembly interface.

## Getting started

Install the Rust core from crates.io:

```bash
cargo add fourfaam-dice-engine@0.1.1
```

Install the WebAssembly-backed ESM package for JavaScript and TypeScript:

```bash
npm install fourfaam-dice-engine@0.1.0
```

For local development, a Cargo path dependency is also supported.

### Rust quick start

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

The manual 4Faam6 example uses Gold/White/Black/Red faces in that order. At target difficulty 14, the raw total of 12 and Gold orientation yield Positive Failure (tier 4). Manual resolution consumes no RNG.

### FDN examples

| Expression | Meaning |
| --- | --- |
| `2d6` | Sum two six-sided dice. |
| `1d20+5` | Roll a d20 and add five. |
| `4d6kh3` | Keep the three highest of four dice. |
| `2d10+2d4` | Add two different dice pools. |
| `1d100-1d8` | Subtract one roll from another. |
| `4d6ro2kh3+1/3` | Reroll twos once, keep the highest three, then add an exact third. |

See the [FDN grammar](docs/phase-2-fdn-grammar.md) for the full syntax and operator order. Exact analysis can reject unsupported expressions or exhausted budgets; it never silently approximates.

### Reproducible random streams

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

### Exact probabilities

Enable the opt-in `probability` feature in your Cargo dependency. Probability analysis does not advance RNG state.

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

### JavaScript and TypeScript

The ESM package ships the WASM module and TypeScript declarations. See the [web package guide](crates/fourfaam-dice-engine-wasm/npm/README.md) for registry installation, local packaging and a complete Node.js example. The web API accepts explicit snapshots and uses `bigint` for wide values.

## Cargo features

| Feature | Purpose | Default |
| --- | --- | --- |
| `std` | Standard-library integrations | Yes |
| `chacha8` | Built-in deterministic RNG | Yes |
| `seed-derivation` | BLAKE3 seed derivation | Yes |
| `expressions` | FDN and 4Faam6 profiles | Yes |
| `serde` | Serialization | No |
| `entropy` | Native host entropy | No |
| `probability` | Exact probability analysis | No |
| `full` | All core capabilities | No |

## Documentation

- [RNG, streams and snapshots](docs/phase-1-rng.md)
- [FDN grammar](docs/phase-2-fdn-grammar.md), [evaluation](docs/phase-2-fdn-evaluation.md) and [tooling](docs/phase-2-fdn-tooling.md)
- [4Faam6 rules](docs/specs/4Faam6-Dice-System-v0.1.0.md), [profile and API](docs/phase-4-fourfaam6-api.md) and [outcome tables](docs/phase-5-outcomes.md)
- [Numerical utilities](docs/phase-3-numerical.md) and [unified API](docs/phase-6-unified-api.md)
- [Serde foundation](docs/phase-7-foundation-serde.md) and [profile serialization](docs/phase-7-fdn-profile-serde.md)
- [WASM transport](docs/phase-8-wasm-transport.md) and [web probability APIs](docs/phase-9-probability-wasm.md)
- [Technical specification](docs/specs/fourfaam-dice-engine-technical-spec-v3.md), [design decisions](docs/DECISIONS.md), [progress](PROGRESS.md) and [release validation](docs/release-validation.md)

## Development and verification

With the locked dependencies already cached, run:

```sh
cargo test --workspace --locked --offline
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test -p fourfaam-dice-engine --no-default-features --locked --offline
```

The release source passed all 7 ordinary CI jobs and 21 release-validation jobs, covering Linux x86-64/ARM64, Windows x64, macOS ARM64, Node.js and Firefox WASM, including supported entropy configurations. Both public packages were downloaded and their SHA-256 digests matched the verified owner-local artifacts. See the [release record](docs/release-validation.md) for exact evidence and limitations. These observed results are not a platform support promise.

To compile and execute the six standalone Rust programs and the Node.js example extracted from the three READMEs, pass an already packed local npm tarball to the [README example guard](scripts/check-readme-examples.sh). It uses fresh temporary consumers and locked/offline Cargo/npm operations:

```sh
scripts/check-readme-examples.sh /path/to/fourfaam-dice-engine-0.1.0.tgz
# For a public-mode tarball prepared by the owner-authorized workflow:
scripts/check-readme-examples.sh --public /path/to/fourfaam-dice-engine-0.1.0.tgz
```

This guard only installs the supplied archive locally and runs examples; it does not access a registry or publish anything. To verify the original v0.1.0 public archive against its exact packaged README bytes, run the guard from the [published source commit](https://github.com/mohammad-hasanzadeh89/fourfaam-dice-engine/commit/ab1c3630a1f2c39c3cdfdc7c2819d8a8b44717a0), not this post-publication documentation revision.

## License and contributions

MIT. See [LICENSE](LICENSE) and the applicable third-party notices. Contributions accepted into this project are licensed under the same MIT terms; submit only material you have the right to contribute. No separate contributor license agreement or additional ownership claim is made here.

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
