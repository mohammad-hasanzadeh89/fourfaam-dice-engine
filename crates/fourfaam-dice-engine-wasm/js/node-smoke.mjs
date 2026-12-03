import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { createFourFaamDiceEngine } from './index.mjs';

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
console.log('PASS bare WASM ABI v1, strict errors, bounds, bigint precision, exact rounding');
