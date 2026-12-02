# Phase 1 RNG and seed-derivation golden vectors

These fixed vectors exercise the v1 contract documented in [the Phase 1 RNG
contract](phase-1-rng.md) and technical specification v3 §§3, 5, 11, and
14.3. They are intentionally not built by asking the production constructors
for their own expected values. The test file `crates/fourfaam-dice-engine/tests/rng_golden.rs`
checks the public `Seed256`, `ChaCha8Rng`, `RngSnapshot`, and `RawU64Rng` APIs
against the values below.

## Independent reference and regeneration

From the repository root, run:

```sh
python3 scripts/reference/phase-1-rng-vectors.py
```

The generator uses only Python's standard library and does not import the Rust
crate or `rand_chacha`. It constructs the seed derivation byte frames itself.
Its ChaCha8 routine directly implements the original 64-bit block-counter,
64-bit stream-ID state layout (the last four state words are counter-low,
counter-high, stream-low, stream-high), the standard ChaCha quarter rounds,
eight rounds total, and little-endian `next_u64` composition (first 32-bit word
is the low half). For BLAKE3 it includes a separate, readable one-chunk
compression implementation. Every input frame in this document is shorter
than one 1024-byte BLAKE3 chunk. The routine checks its empty-input and `abc`
outputs against the published BLAKE3 test vectors (the official
[BLAKE3 test-vector file](https://github.com/BLAKE3-team/BLAKE3/blob/master/test_vectors/test_vectors.json));
it explicitly rejects longer inputs rather than pretending to implement the
BLAKE3 tree path. The Python routine is an audit/reference helper, not a
runtime dependency or performance implementation.

No `b3sum` executable, Python BLAKE3 package, or OpenSSL BLAKE3 digest was
available in the task environment. Accordingly, the BLAKE3 evidence is the
independent standard-library implementation, its checks against the published
empty and `abc` hash fixtures, and the explicit frame hex below. The generator
prints all vectors as JSON so the expected values can be regenerated and
reviewed without invoking an engine constructor. The repository's BLAKE3
crate is not called by that generator.

## ChaCha8 raw `u64` vectors

Input seed (the raw 32 bytes `00` through `1f`, with no derivation):

```text
000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f
```

Each entry is one `next_raw_u64` call. It consumes words at the given
32-bit-word position and the following position, low word first, and advances
the snapshot position by two.

| Initial stream | Initial word position | Expected raw `u64`s, in order |
|---|---:|---|
| `0x0000000000000000` | 0 | `6aab126e8fb21540`, `3312c5317b66e8d9`, `4fd9b29027178ff7`, `cbbebcffd72e6b32`, `3bce895f36ad9eff`, `fd909d75bc55406f`, `93dfb0c7271d838f`, `d656a23882edb9b3` |
| `0xfedcba9876543210` | 0 | `930e5d917b82ba6a`, `e4eee6e8a9c50b65`, `d42fca429bb37e3a`, `a74ea871039f0072`, `454d7c989eefdd5b`, `c0aefea0165487dd`, `672b809f23a9d04f`, `e76fcf73288a761e` |
| `0xfedcba9876543210` | 37 (restored snapshot) | `aeda6cf28eb9e913`, `2873f0780c0a9194`, `1ad9c00983227f66`, `a5734d5c2349bb9b`, `39c5f2e47651368f` |
| `0xfedcba9876543210` | `2^68 - 2` (restored snapshot) | `2a04909c2843c974`, `930e5d917b82ba6a` |

The position-37 vector starts at an odd word position, not at a `u64`
alignment boundary. Its five raw calls leave position 47. For the wrap vector,
the first call consumes the last two words of the final 64-bit counter block
(counter `u64::MAX`, words 14 and 15) and wraps position from `2^68 - 2` to
zero. The next call is therefore the stream-zero-position value for this same
nonzero stream and leaves position 2. Snapshot v1 vector metadata is
`schema_version = 1`, `rng_version = 1`, and `sampling_version = 1`.

## Seed derivation v1 vectors

The complete domain prefix and version prefix are the hex bytes:

```text
fourfaam-dice-engine/seed\0 = 666f75726661616d2d646963652d656e67696e652f7365656400
version 1, u16 little endian = 0100
```

The tag follows those bytes: `01` for integer, `02` for root UTF-8 string,
`03` for child derivation. String payloads begin with the exact UTF-8 byte
length as `u64` little-endian. The `frame hex` below is the whole concatenated
BLAKE3 input, including domain, version, tag, length fields, and payload. The
32-byte result is the BLAKE3 hash, copied directly to `Seed256`.

| Operation | Exact payload | Complete frame hex | Expected `Seed256` bytes (hex) |
|---|---|---|---|
| `from_u64(0x0123456789abcdef)` | `efcdab8967452301` (8-byte LE) | `666f75726661616d2d646963652d656e67696e652f7365656400010001efcdab8967452301` | `cfc2eed5629ddaca37762fb7a5d4f81891d528cb1f8803a5e3e845a6c227ef43` |
| `from_utf8("")` | empty byte string; length 0 | `666f75726661616d2d646963652d656e67696e652f73656564000100020000000000000000` | `da60ec283f0bd53fb717add57fe932e8e0b6463bb161e2456a1649895d27459f` |
| `from_utf8("dice\0☃é")` | UTF-8 `6469636500e29883c3a9`; byte length 10 | `666f75726661616d2d646963652d656e67696e652f73656564000100020a000000000000006469636500e29883c3a9` | `aed8250c391821a9f624d58ff05b3e96f9149bcd5b9ea2f8ad57ef0bc259a46d` |
| `bytes(00..1f).derive_child("branch\0雪")` | raw parent `000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`; name UTF-8 `6272616e636800e99baa`, byte length 10 | `666f75726661616d2d646963652d656e67696e652f7365656400010003000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f0a000000000000006272616e636800e99baa` | `1efd630968b982f377f8ce776b40e9f7f4b75c95d5a294b800255d5229027abf` |
| `from_utf8("campaign-root")` | UTF-8 `63616d706169676e2d726f6f74`; byte length 13 | `666f75726661616d2d646963652d656e67696e652f73656564000100020d0000000000000063616d706169676e2d726f6f74` | `9e880c3c414a1fb82eae001092a8b625ded5ccf3b423219055fababb8f7a9c7f` |

The hierarchy tests exercise stateless, repeatable derivation of siblings in
both orders and derivation from an intermediate child:

| Child operation | Expected `Seed256` bytes (hex) |
|---|---|
| `root.derive_child("town/é\0")` | `fdcb8426bcf6a3dc189d527195deaae3681b35e164a0cff5b832a0dc2fbf428e` |
| `root.derive_child("combat")` | `2c95d44167e2afd4d18cb4d9ff1660169d27aae0fbd6aa00616ef8c2df8b2330` |
| `root.derive_child("town/é\0").derive_child("round-1")` | `90b55c05df7a2989b1f0bfe59a40d82cadbcafac27105d0e1f354b455e3000c4` |

The hierarchy's intermediate operation uses exactly the child frame described
above, with the parent's expected 32 raw bytes and the named child's UTF-8
byte length and bytes. `town/é\0` is encoded as UTF-8 bytes
`746f776e2fc3a900`, with byte length 8. `round-1` is 7 bytes. Repeating a
sibling derivation and changing sibling call order do not alter any vector;
`root.derive_child("round-1")` is distinct from the grandchild shown above.

The tests deliberately check fixed output values rather than only checking
that two calls agree with one another. The RNG tests also exercise the public
snapshot restore path for an odd, nonzero position and the 68-bit wrap boundary.
