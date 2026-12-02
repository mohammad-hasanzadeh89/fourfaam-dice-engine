#!/usr/bin/env python3
"""Independent Phase 1 RNG/seed vector generator (Python standard library only).

The ChaCha8 reference below follows the original 64-bit block-counter,
64-bit stream-ID state layout specified for rand_chacha's ChaCha8 (constants,
256-bit key, counter low/high, stream low/high), with eight rounds and the
standard add/XOR/rotate operations. It does not import or call project code or
rand_chacha.

The BLAKE3 reference implements the unkeyed, one-chunk compression path from
the BLAKE3 specification. This is enough for the short, explicitly framed
seed inputs in this file (all <= 1024 bytes). Its empty and "abc" outputs are
checked against the published BLAKE3 test vectors before any seed values are
printed. The project/runtime BLAKE3 crate is not called. This deliberately
small routine does not claim support for multi-chunk BLAKE3 inputs.

Run from the repository root:
    python3 scripts/reference/phase-1-rng-vectors.py
"""

from __future__ import annotations

import json

MASK32 = 0xFFFFFFFF
CHACHA_PERIOD_WORDS = 1 << 68
BLAKE3_IV = (
    0x6A09E667,
    0xBB67AE85,
    0x3C6EF372,
    0xA54FF53A,
    0x510E527F,
    0x9B05688C,
    0x1F83D9AB,
    0x5BE0CD19,
)
BLAKE3_MESSAGE_PERMUTATION = (2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8)
BLAKE3_CHUNK_START = 1
BLAKE3_CHUNK_END = 2
BLAKE3_ROOT = 8


def _rotate_left32(value: int, count: int) -> int:
    return ((value << count) | (value >> (32 - count))) & MASK32


def _chacha_quarter_round(state: list[int], a: int, b: int, c: int, d: int) -> None:
    state[a] = (state[a] + state[b]) & MASK32
    state[d] = _rotate_left32(state[d] ^ state[a], 16)
    state[c] = (state[c] + state[d]) & MASK32
    state[b] = _rotate_left32(state[b] ^ state[c], 12)
    state[a] = (state[a] + state[b]) & MASK32
    state[d] = _rotate_left32(state[d] ^ state[a], 8)
    state[c] = (state[c] + state[d]) & MASK32
    state[b] = _rotate_left32(state[b] ^ state[c], 7)


def chacha8_block(seed: bytes, stream: int, counter: int) -> tuple[int, ...]:
    if len(seed) != 32:
        raise ValueError("ChaCha8 key must contain exactly 32 bytes")
    if not 0 <= stream < (1 << 64) or not 0 <= counter < (1 << 64):
        raise ValueError("ChaCha8 stream and block counter are unsigned 64-bit values")
    constants = (0x61707865, 0x3320646E, 0x79622D32, 0x6B206574)
    key_words = tuple(int.from_bytes(seed[i : i + 4], "little") for i in range(0, 32, 4))
    initial = [
        *constants,
        *key_words,
        counter & MASK32,
        counter >> 32,
        stream & MASK32,
        stream >> 32,
    ]
    state = initial.copy()
    for _ in range(4):
        _chacha_quarter_round(state, 0, 4, 8, 12)
        _chacha_quarter_round(state, 1, 5, 9, 13)
        _chacha_quarter_round(state, 2, 6, 10, 14)
        _chacha_quarter_round(state, 3, 7, 11, 15)
        _chacha_quarter_round(state, 0, 5, 10, 15)
        _chacha_quarter_round(state, 1, 6, 11, 12)
        _chacha_quarter_round(state, 2, 7, 8, 13)
        _chacha_quarter_round(state, 3, 4, 9, 14)
    return tuple((state[i] + initial[i]) & MASK32 for i in range(16))


def chacha8_raw_u64(seed: bytes, stream: int, first_word_position: int) -> int:
    """Return next_u64 at a 32-bit-word position; first word is low half."""
    words = []
    for position in (first_word_position, first_word_position + 1):
        position %= CHACHA_PERIOD_WORDS
        block_counter, word_offset = divmod(position, 16)
        words.append(chacha8_block(seed, stream, block_counter)[word_offset])
    return words[0] | (words[1] << 32)


def chacha8_raw_sequence(seed: bytes, stream: int, word_position: int, count: int) -> list[int]:
    return [
        chacha8_raw_u64(seed, stream, word_position + 2 * index)
        for index in range(count)
    ]


def _blake3_g(state: list[int], a: int, b: int, c: int, d: int, mx: int, my: int) -> None:
    state[a] = (state[a] + state[b] + mx) & MASK32
    state[d] = _rotate_right32(state[d] ^ state[a], 16)
    state[c] = (state[c] + state[d]) & MASK32
    state[b] = _rotate_right32(state[b] ^ state[c], 12)
    state[a] = (state[a] + state[b] + my) & MASK32
    state[d] = _rotate_right32(state[d] ^ state[a], 8)
    state[c] = (state[c] + state[d]) & MASK32
    state[b] = _rotate_right32(state[b] ^ state[c], 7)


def _rotate_right32(value: int, count: int) -> int:
    return ((value >> count) | (value << (32 - count))) & MASK32


def _blake3_compress(
    chaining_value: tuple[int, ...],
    block_words: tuple[int, ...],
    counter: int,
    block_len: int,
    flags: int,
) -> tuple[int, ...]:
    state = [
        *chaining_value,
        *BLAKE3_IV[:4],
        counter & MASK32,
        (counter >> 32) & MASK32,
        block_len,
        flags,
    ]
    message = list(block_words)
    for _ in range(7):
        _blake3_g(state, 0, 4, 8, 12, message[0], message[1])
        _blake3_g(state, 1, 5, 9, 13, message[2], message[3])
        _blake3_g(state, 2, 6, 10, 14, message[4], message[5])
        _blake3_g(state, 3, 7, 11, 15, message[6], message[7])
        _blake3_g(state, 0, 5, 10, 15, message[8], message[9])
        _blake3_g(state, 1, 6, 11, 12, message[10], message[11])
        _blake3_g(state, 2, 7, 8, 13, message[12], message[13])
        _blake3_g(state, 3, 4, 9, 14, message[14], message[15])
        message = [message[index] for index in BLAKE3_MESSAGE_PERMUTATION]
    return tuple(
        [state[i] ^ state[i + 8] for i in range(8)]
        + [state[i + 8] ^ chaining_value[i] for i in range(8)]
    )


def _block_words(block: bytes) -> tuple[int, ...]:
    padded = block + bytes(64 - len(block))
    return tuple(int.from_bytes(padded[i : i + 4], "little") for i in range(0, 64, 4))


def blake3_one_chunk(data: bytes) -> bytes:
    """Unkeyed BLAKE3 hash for one <=1024-byte chunk, 32-byte output."""
    if len(data) > 1024:
        raise ValueError("reference intentionally supports only one BLAKE3 chunk")
    blocks = [data[i : i + 64] for i in range(0, len(data), 64)] or [b""]
    chaining_value = BLAKE3_IV
    for block_index, block in enumerate(blocks[:-1]):
        flags = BLAKE3_CHUNK_START if block_index == 0 else 0
        result = _blake3_compress(
            chaining_value,
            _block_words(block),
            0,
            len(block),
            flags,
        )
        chaining_value = result[:8]
    final_block_index = len(blocks) - 1
    final_flags = BLAKE3_CHUNK_END
    if final_block_index == 0:
        final_flags |= BLAKE3_CHUNK_START
    root_words = _blake3_compress(
        chaining_value,
        _block_words(blocks[-1]),
        0,
        len(blocks[-1]),
        final_flags | BLAKE3_ROOT,
    )
    return b"".join(word.to_bytes(4, "little") for word in root_words)[:32]


def derivation_frame(tag: int, payload: bytes) -> bytes:
    return b"fourfaam-dice-engine/seed\0" + (1).to_bytes(2, "little") + bytes((tag,)) + payload


def utf8_payload(value: str) -> bytes:
    encoded = value.encode("utf-8")
    return len(encoded).to_bytes(8, "little") + encoded


def seed_hash(frame: bytes) -> bytes:
    return blake3_one_chunk(frame)


def _hex_words(words: list[int]) -> list[str]:
    return [f"0x{word:016x}" for word in words]


def main() -> None:
    known_hashes = {
        b"": "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        b"abc": "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85",
    }
    for message, expected in known_hashes.items():
        actual = blake3_one_chunk(message).hex()
        if actual != expected:
            raise AssertionError(f"BLAKE3 published fixture mismatch for {message!r}: {actual}")

    raw_seed = bytes(range(32))
    high_stream = 0xFEDCBA9876543210
    integer = 0x0123456789ABCDEF
    unicode_nul = "dice\0☃é"
    child_name = "branch\0雪"

    frames = {
        "from_u64_0123456789abcdef": derivation_frame(0x01, integer.to_bytes(8, "little")),
        "from_utf8_empty": derivation_frame(0x02, utf8_payload("")),
        "from_utf8_nul_multibyte": derivation_frame(0x02, utf8_payload(unicode_nul)),
        "raw_parent_child_nul_multibyte": derivation_frame(
            0x03, raw_seed + utf8_payload(child_name)
        ),
        "hierarchy_root_campaign_root": derivation_frame(
            0x02, utf8_payload("campaign-root")
        ),
    }
    root_seed = seed_hash(frames["hierarchy_root_campaign_root"])
    hierarchy = {
        "root": root_seed,
        "town": seed_hash(derivation_frame(0x03, root_seed + utf8_payload("town/é\0"))),
        "combat": seed_hash(derivation_frame(0x03, root_seed + utf8_payload("combat"))),
    }
    hierarchy["encounter_round_1"] = seed_hash(
        derivation_frame(0x03, hierarchy["town"] + utf8_payload("round-1"))
    )

    rng = {
        "raw_seed_hex": raw_seed.hex(),
        "stream_0": {
            "stream": "0x0000000000000000",
            "word_position": 0,
            "next_u64": _hex_words(chacha8_raw_sequence(raw_seed, 0, 0, 8)),
        },
        "stream_high": {
            "stream": f"0x{high_stream:016x}",
            "word_position": 0,
            "next_u64": _hex_words(chacha8_raw_sequence(raw_seed, high_stream, 0, 8)),
        },
        "snapshot_odd_position": {
            "stream": f"0x{high_stream:016x}",
            "word_position": 37,
            "next_u64": _hex_words(chacha8_raw_sequence(raw_seed, high_stream, 37, 5)),
        },
        "counter_wrap": {
            "stream": f"0x{high_stream:016x}",
            "word_position": CHACHA_PERIOD_WORDS - 2,
            "next_u64": _hex_words(
                chacha8_raw_sequence(raw_seed, high_stream, CHACHA_PERIOD_WORDS - 2, 2)
            ),
            "position_after_calls": [0, 2],
        },
    }
    seed_vectors = {
        name: {"frame_hex": frame.hex(), "seed_hex": seed_hash(frame).hex()}
        for name, frame in frames.items()
    }
    seed_vectors["raw_parent_child_nul_multibyte"]["parent_seed_hex"] = raw_seed.hex()
    seed_vectors["raw_parent_child_nul_multibyte"]["child_name_utf8_hex"] = child_name.encode(
        "utf-8"
    ).hex()
    seed_vectors["from_utf8_nul_multibyte"]["text_utf8_hex"] = unicode_nul.encode("utf-8").hex()
    seed_vectors["from_utf8_empty"]["text_utf8_hex"] = ""
    result = {
        "reference": "standalone Python 3; ChaCha8 direct 8-round block function; BLAKE3 one-chunk reference",
        "rng": rng,
        "seed_derivation_v1": seed_vectors,
        "hierarchy": {
            name: value.hex() for name, value in hierarchy.items()
        },
        "published_blake3_checks": {message.decode("ascii"): expected for message, expected in known_hashes.items()},
    }
    print(json.dumps(result, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
