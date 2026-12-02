# Phase 1 RNG, seeds, streams, and snapshots

This note documents the built-in RNG capability added alongside the unchanged
`RawU64Rng` / `RandCoreAdapter` BYOR seam. It covers the contracts owned by this
module only; unbiased sampling and dice behavior are versioned separately and
are not implemented here.

## Public API and feature boundaries

New items are re-exported from the existing `fourfaam_dice_engine::rng`
module:

```rust
use fourfaam_dice_engine::rng::{ChaCha8Rng, RawU64Rng, Seed256};

let seed = Seed256::from_u64(42); // `seed-derivation`
let mut rng = ChaCha8Rng::with_stream(seed, 7); // `chacha8`
let raw_word = rng.next_raw_u64();
let checkpoint = rng.snapshot();
let restored = ChaCha8Rng::restore(&checkpoint)?;
# Ok::<(), fourfaam_dice_engine::rng::SnapshotError>(())
```

`Seed256` is always available and stores exactly 32 raw bytes:

- `Seed256::from_bytes([u8; 32])`, `as_bytes()`, and `into_bytes()` perform no
  derivation and need no optional capability.
- `Seed256::from_u64(u64)`, `Seed256::from_utf8(&str)`, and
  `Seed256::derive_child(&str)` are present only with `seed-derivation`.
- `Seed256::from_entropy()` is present only with `entropy`; it returns a
  recordable raw seed or an `EntropyError` and never substitutes a fallback.
- `ChaCha8Rng` is present only with `chacha8`. `from_seed` selects numeric
  stream 0; `with_stream(seed, stream)` selects a caller-supplied numeric stream.
  When enabled, `from_u64`, `from_utf8`, and `from_entropy` are conveniences
  composing the corresponding seed constructor with stream 0.
- `snapshot()` captures typed `RngSnapshot` data. `restore(&RngSnapshot)` checks
  the snapshot schema, RNG and sampling versions and position before restoring.
  `RngSnapshot` is not a wire format and has no Serde implementation here.

The existing minimal features remain independent: BYOR/raw seeds require none
of `chacha8`, `seed-derivation`, or `entropy`; `chacha8` does not require seed
derivation or `std`; seed derivation does not require ChaCha8; entropy does not
require either. Default features include `std`, `chacha8`, and
`seed-derivation`; entropy is opt-in. The existing `full` preset includes
entropy and therefore inherits its platform constraints.

## Version 1 seed derivation encoding

All derived seeds are BLAKE3's 32-byte output, copied directly into `Seed256`.
The exact hash input is concatenated without implicit platform formatting:

1. Fixed ASCII domain prefix `fourfaam-dice-engine/seed` followed by one NUL
   byte (`00`).
2. `SEED_DERIVATION_VERSION` encoded as unsigned 16-bit little-endian.
3. One single-byte type tag.
4. The typed payload below.

| Operation | Tag | Payload after tag |
|---|---:|---|
| `Seed256::from_u64(n)` | `01` | `n` as exactly 8 little-endian bytes |
| `Seed256::from_utf8(s)` | `02` | UTF-8 byte length as `u64` little-endian, then exact UTF-8 bytes |
| `parent.derive_child(name)` | `03` | Parent's exact 32 raw bytes, then child's UTF-8 byte length as `u64` little-endian and exact UTF-8 bytes |

Strings are not normalized; distinct UTF-8 sequences remain distinct even if
Unicode considers them canonically equivalent. The length frame is a byte
length, not character count. Rust strings are UTF-8. Supported Rust targets
address at most `u64::MAX` bytes, so their `usize` length has an exact `u64`
encoding.

The tag and fixed domain prevent integer, root-string, and child-seed inputs
from sharing an encoding accidentally. Child derivation is stateless: deriving
siblings in any order yields identical values, and no parent RNG is consulted
or advanced. A hierarchy is made by applying `derive_child` to the prior
`Seed256`; each step creates another independent raw seed. The seed-derivation
feature is not needed to use an already recorded raw seed.

## ChaCha8 raw output and numeric streams

The built-in provider uses `rand_chacha`'s 8-round ChaCha generator and is for
game randomness, not a cryptographic security guarantee. For each engine
`next_raw_u64` call it makes exactly one `rand_core::RngCore::next_u64` call,
with no range reduction. With the current ChaCha8 provider, one raw call
consumes two consecutive 32-bit output words; the first word occupies bits
0–31 and the second bits 32–63 of the returned `u64`. This is one raw provider
call, not a sampler-level logical draw. Sampling and any rejection may make
multiple provider calls according to the separately versioned
`DICE_SAMPLING_VERSION` contract.

A numeric `stream: u64` is ChaCha's stream/nonce selector for one seed. Two
instances with the same seed and stream reproduce the same sequence; different
stream IDs select different sequences. `with_stream` does not hash or otherwise
modify the seed. Named seed derivation and numeric stream selection are
separate mechanisms: derive a child `Seed256` to establish a named independent
seed hierarchy, use a numeric stream to select a ChaCha sequence under one
seed, or combine both deliberately. Applications own this organization; the
engine has no registry, global counter, or automatic stream assignment.

ChaCha positions are measured in 32-bit words. The counter contains 64 bits
and each block contains 16 words, so the valid position domain is
`0 .. 2^68`. Position `2^68` wraps to zero. A `next_raw_u64` call advances two
word positions modulo `2^68`; a snapshot can represent any position in this
domain, including an odd position restored from another operation. The numeric
stream is independently the full `u64` domain. No signed or platform-sized
integer is used in snapshot data.

## Typed portable snapshots

`RngSnapshot` contains fixed-width `schema_version`, `rng_version`, and
`sampling_version` fields, the raw `Seed256`, numeric `stream: u64`, and
`word_position: u128` in 32-bit words. Capture uses the named v1 constants
`SNAPSHOT_SCHEMA_VERSION`, `RNG_CONTRACT_VERSION`, and
`DICE_SAMPLING_VERSION`. Restore rejects unsupported values with a structured
`SnapshotError` and rejects positions at or above `2^68` before setting state.
No unknown version is silently reinterpreted.

Restoration reconstructs the generator from seed, stream and exact word
position; subsequent raw calls continue the same sequence exactly. These are
engine-owned, portable typed state primitives only: no final Serde model, byte
encoding, text encoding, persistence policy, authentication, replay log, or
wire adapter is claimed. Callers must store every field losslessly if they
build their own interchange format. Compatibility is tied to the documented
contract versions; a behavior change that affects a versioned observable must
use a new applicable version.

## Optional host entropy and targets

The `entropy` feature uses `rand_core::OsRng` / the configured `getrandom`
backend to fill all 32 seed bytes. Failure is returned as
`EntropyError::OsRandomUnavailable` (with a machine-readable
`EntropyErrorKind` and the underlying OS error); there is no deterministic
fallback. Once returned, `Seed256::as_bytes()` or `into_bytes()` exposes the
raw value for recording. Later replay from those bytes needs no entropy
feature. Entropy acquisition itself is nondeterministic; deterministic output
begins only after the resulting seed is recorded.

Entropy is opt-in and target-dependent. The configured host backend is
intended for supported native targets; bare `wasm32-unknown-unknown` does not
have a configured OS entropy source here. Builds enabling `entropy` (including
`full`) are unsupported on that target and may fail at compile time. Default
and minimal core builds omit entropy and do not introduce a mandatory JS
entropy backend. A future wrapper can choose and document a suitable
WASM-host-specific source without changing the engine's raw-seeded ChaCha8
contract.
