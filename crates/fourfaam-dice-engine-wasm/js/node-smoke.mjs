import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import {
  createFourFaamDiceEngine,
  FourFaamWasmError,
  toPortableSnapshot,
} from './index.mjs';

const wasmPath = process.argv[2];
if (!wasmPath) {
  throw new Error('usage: node node-smoke.mjs path/to/fourfaam_dice_engine_wasm.wasm');
}
const bytes = await readFile(wasmPath);
const module = await WebAssembly.compile(bytes);
assert.deepEqual(WebAssembly.Module.imports(module), [], 'deterministic bare WASM has no imports');
assert.ok(WebAssembly.Module.exports(module).some(({ name }) => name === 'memory'));

// Exercise the actual exported memory ABI directly, including hostile inputs.
const rawInstance = await WebAssembly.instantiate(module, {});
const raw = rawInstance.exports;
assert.equal(raw.fourfaam_wasm_abi_version(), 1);
const inputPointer = raw.fourfaam_wasm_input_ptr();
const inputCapacity = raw.fourfaam_wasm_input_capacity();
const outputPointer = raw.fourfaam_wasm_output_ptr();
const outputCapacity = raw.fourfaam_wasm_output_capacity();
assert.equal(inputCapacity, 65_536);
assert.equal(outputCapacity, 65_536);
assert.ok(inputPointer + inputCapacity <= raw.memory.buffer.byteLength);
assert.ok(outputPointer + outputCapacity <= raw.memory.buffer.byteLength);
assert.ok(inputPointer + inputCapacity <= outputPointer || outputPointer + outputCapacity <= inputPointer);

const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8', { fatal: true });
function rawRequest(text) {
  const encoded = encoder.encode(text);
  assert.ok(encoded.byteLength <= inputCapacity);
  new Uint8Array(raw.memory.buffer, inputPointer, encoded.byteLength).set(encoded);
  assert.equal(raw.fourfaam_wasm_execute(encoded.byteLength), 0);
  const length = raw.fourfaam_wasm_response_len();
  assert.ok(length > 0 && length <= outputCapacity);
  return JSON.parse(decoder.decode(new Uint8Array(raw.memory.buffer, outputPointer, length)));
}
const invalidRational = rawRequest(
  '{"abi_version":1,"op":"round_exact","numerator":"1","denominator":"0","mode":"HalfUp","convention":"Magnitude","minimum_magnitude":null}',
);
assert.equal(invalidRational.ok, false);
assert.equal(invalidRational.error.code, 'invalid_rational');
const malformed = rawRequest('{not-json');
assert.equal(malformed.ok, false);
assert.equal(malformed.error.code, 'invalid_request');
assert.equal(raw.fourfaam_wasm_execute(inputCapacity + 1), 0);
const oversizedLength = raw.fourfaam_wasm_response_len();
const oversized = JSON.parse(
  decoder.decode(new Uint8Array(raw.memory.buffer, outputPointer, oversizedLength)),
);
assert.equal(oversized.error.code, 'request_too_large');

// The public ESM API is independent of Node globals and runs the same artifact.
const engine = await createFourFaamDiceEngine(bytes);
assert.equal(engine.abiVersion, 1);
assert.equal(
  engine.roundExact({ numerator: 9_007_199_254_740_993n, denominator: 1n }),
  9_007_199_254_740_993n,
);
assert.equal(
  engine.roundExact(
    { numerator: 5n, denominator: 2n },
    { mode: 'half_down', convention: 'magnitude' },
  ),
  2n,
);
assert.equal(
  engine.roundExact(
    { numerator: 5n, denominator: 2n },
    { mode: 'half_up', convention: 'magnitude' },
  ),
  3n,
);
assert.equal(
  engine.roundExact(
    { numerator: -5n, denominator: 2n },
    { mode: 'half_down', convention: 'directional' },
  ),
  -3n,
);
assert.equal(
  engine.roundExact(
    { numerator: 1n, denominator: 100n },
    { mode: 'down', minimumMagnitude: 2n },
  ),
  2n,
);
assert.equal(
  engine.roundExact(
    { numerator: 0n, denominator: 1n },
    { mode: 'up', minimumMagnitude: 2n },
  ),
  0n,
);
assert.throws(
  () => engine.roundExact({ numerator: 1n, denominator: 0n }),
  RangeError,
);
assert.throws(
  () => engine.roundExact({ numerator: 9_007_199_254_740_993, denominator: 1n }),
  TypeError,
);

const seed = Uint8Array.from({ length: 32 }, (_, index) => index);
const initial = engine.createSnapshot(seed);
assert.deepEqual(Array.from(initial.seed), Array.from(seed));
assert.equal(initial.stream, 0n);
assert.equal(initial.word_position, 0n);

// Independent raw ChaCha8 vectors in docs/phase-1-rng-vectors.md, combined
// with the separately specified sampling-v1 multiply-high mapping, give these
// exact native/WASM dice values and continuation.
const first = engine.rollDice(initial, 4n, 6n);
assert.deepEqual(first.values, [3n, 2n, 2n, 5n]);
const secondInstance = await createFourFaamDiceEngine(module);
assert.deepEqual(secondInstance.rollDice(initial, 4n, 6n).values, first.values);
assert.equal(first.total, 12n);
assert.equal(first.snapshot.word_position, 8n);
assert.deepEqual(first.usage, {
  work_units: 4n,
  logical_draws: 4n,
  raw_rng_calls: 4n,
});
const continuation = engine.rollDice(first.snapshot, 2n, 6n);
assert.deepEqual(continuation.values, [2n, 6n]);
assert.equal(continuation.snapshot.word_position, 12n);

// Identical raw seed and operation sequence use distinct numeric streams.
const highStream = 0xfedcba9876543210n;
const otherStream = engine.createSnapshot(seed, highStream);
assert.equal(otherStream.stream, highStream);
assert.deepEqual(engine.rollDice(otherStream, 4n, 6n).values, [4n, 6n, 5n, 4n]);
assert.notDeepEqual(engine.rollDice(initial, 4n, 6n).values, engine.rollDice(otherStream, 4n, 6n).values);

// The Phase 7 portable JSON shape round-trips decimal u64/u128 fields exactly.
const portable = toPortableSnapshot({
  schema_version: 1,
  rng_version: 1,
  sampling_version: 1,
  seed,
  stream: (1n << 64n) - 1n,
  word_position: (1n << 68n) - 1n,
});
assert.equal(portable.stream, '18446744073709551615');
assert.equal(portable.word_position, '295147905179352825855');
const imported = engine.validateSnapshot(JSON.parse(JSON.stringify(portable)));
assert.equal(imported.stream, (1n << 64n) - 1n);
assert.equal(imported.word_position, (1n << 68n) - 1n);
assert.deepEqual(Array.from(imported.seed), Array.from(seed));
const wrapped = engine.rollDice(imported, 1n, 6n);
assert.equal(wrapped.snapshot.word_position, 1n);

// Full u64 sides, a >u64 exact sum, and all counters use bigint at the host.
const wideRoll = engine.rollDice(initial, 1024n, (1n << 64n) - 1n);
assert.equal(wideRoll.values.length, 1024);
assert.ok(wideRoll.values.every((value) => typeof value === 'bigint'));
assert.ok(wideRoll.total > (1n << 64n));
assert.equal(typeof wideRoll.total, 'bigint');
assert.deepEqual(wideRoll.usage, {
  work_units: 1024n,
  logical_draws: 1024n,
  raw_rng_calls: 1024n,
});
assert.equal(wideRoll.snapshot.word_position, 2048n);

for (const malformedSnapshot of [
  { ...portable, rng_version: 2 },
  { ...portable, word_position: (1n << 68n).toString() },
]) {
  assert.throws(
    () => engine.validateSnapshot(malformedSnapshot),
    (error) => error instanceof FourFaamWasmError && error.code === 'invalid_snapshot',
  );
}
assert.throws(() => engine.rollDice(initial, 1025n, 6n), RangeError);
const rawResourceLimit = rawRequest(JSON.stringify({
  abi_version: 1,
  op: 'roll_dice',
  snapshot: toPortableSnapshot(initial),
  count: '1025',
  sides: '6',
}));
assert.equal(rawResourceLimit.ok, false);
assert.equal(rawResourceLimit.error.code, 'resource_limit_exceeded');
assert.throws(() => engine.createSnapshot(new Uint8Array(31)), RangeError);
assert.throws(() => engine.createSnapshot(seed, 1), TypeError);
assert.throws(() => engine.rollDice(initial, 1, 6n), TypeError);
assert.throws(
  () => engine.validateSnapshot({ ...initial, typo: 1 }),
  TypeError,
);

const rawInvalidSnapshot = rawRequest(
  `{"abi_version":1,"op":"validate_snapshot","snapshot":{"schema_version":1,"rng_version":1,"sampling_version":1,"seed":[${Array.from(seed)}],"stream":"0","word_position":"295147905179352825856"}}`,
);
assert.equal(rawInvalidSnapshot.ok, false);
assert.equal(rawInvalidSnapshot.error.code, 'invalid_snapshot');

// Stateless calls are replayable even after a failing request.
const repeated = engine.rollDice(initial, 4n, 6n);
assert.deepEqual(repeated.values, first.values);
console.log('PASS bare WASM ABI v1, deterministic dice/snapshots, continuation, precision, limits');
