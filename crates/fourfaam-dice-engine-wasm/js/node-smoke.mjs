import assert from 'node:assert/strict';
import { webcrypto } from 'node:crypto';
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

// A tiny import-free ABI stub returns one deterministic response fixture so
// the public JS decoder can be tested against counters native Serde rejects.
function wasmUnsignedLeb(value) {
  const bytes = [];
  let remaining = value;
  do {
    let byte = remaining % 128;
    remaining = Math.floor(remaining / 128);
    if (remaining !== 0) byte |= 0x80;
    bytes.push(byte);
  } while (remaining !== 0);
  return bytes;
}

function wasmSignedLeb(value) {
  const bytes = [];
  let remaining = value;
  while (true) {
    let byte = remaining & 0x7f;
    remaining >>= 7;
    const done = (remaining === 0 && (byte & 0x40) === 0) ||
      (remaining === -1 && (byte & 0x40) !== 0);
    if (!done) byte |= 0x80;
    bytes.push(byte);
    if (done) return bytes;
  }
}

function wasmVector(values) {
  return [...wasmUnsignedLeb(values.length), ...values.flat()];
}

function wasmSection(id, payload) {
  return [id, ...wasmUnsignedLeb(payload.length), ...payload];
}

function wasmName(value) {
  const bytes = encoder.encode(value);
  return [...wasmUnsignedLeb(bytes.length), ...bytes];
}

async function engineWithProfileResponse(result) {
  const response = encoder.encode(JSON.stringify({ abi_version: 1, ok: true, result }));
  assert.ok(response.length <= 65_536);
  const functionExports = [
    ['fourfaam_wasm_abi_version', 0],
    ['fourfaam_wasm_input_ptr', 1],
    ['fourfaam_wasm_input_capacity', 2],
    ['fourfaam_wasm_output_ptr', 3],
    ['fourfaam_wasm_output_capacity', 4],
    ['fourfaam_wasm_response_len', 5],
    ['fourfaam_wasm_execute', 6],
  ];
  const types = wasmVector([
    [0x60, 0x00, 0x01, 0x7f],
    [0x60, 0x01, 0x7f, 0x01, 0x7f],
  ]);
  const functions = wasmVector([[0], [0], [0], [0], [0], [0], [1]]);
  const memory = wasmVector([[0x00, ...wasmUnsignedLeb(2)]]);
  const exports = wasmVector([
    ...functionExports.map(([name, index]) => [...wasmName(name), 0x00, ...wasmUnsignedLeb(index)]),
    [...wasmName('memory'), 0x02, 0x00],
  ]);
  const functionBody = (value) => {
    const body = [0x00, 0x41, ...wasmSignedLeb(value), 0x0b];
    return [...wasmUnsignedLeb(body.length), ...body];
  };
  const code = wasmVector([
    functionBody(1),
    functionBody(0),
    functionBody(65_536),
    functionBody(65_536),
    functionBody(65_536),
    functionBody(response.length),
    functionBody(0),
  ]);
  const data = wasmVector([[
    0x00, 0x41, ...wasmSignedLeb(65_536), 0x0b,
    ...wasmUnsignedLeb(response.length), ...response,
  ]]);
  const bytes = Uint8Array.from([
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
    ...wasmSection(1, types),
    ...wasmSection(3, functions),
    ...wasmSection(5, memory),
    ...wasmSection(7, exports),
    ...wasmSection(10, code),
    ...wasmSection(11, data),
  ]);
  const module = await WebAssembly.compile(bytes);
  assert.deepEqual(WebAssembly.Module.imports(module), []);
  return createFourFaamDiceEngine(module);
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
const exactRounding = engine.roundExact({ numerator: 9_007_199_254_740_993n, denominator: 1n });
assert.equal(exactRounding, 9_007_199_254_740_993n);
const tieRounding = engine.roundExact(
  { numerator: -5n, denominator: 2n },
  { mode: 'half_down', convention: 'directional' },
);
assert.equal(tieRounding, -3n);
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

const exactInput = (numerator, denominator = 1n) => ({ numerator, denominator });
const exactOutput = (numerator, denominator = 1n) => ({ numerator, denominator });
assert.deepEqual(
  engine.calculateExact({ add: { left: exactInput(1n, 3n), right: exactInput(1n, 6n) } }),
  exactOutput(1n, 2n),
);
assert.deepEqual(
  engine.calculateExact({ subtract: { left: exactInput(-1n, 3n), right: exactInput(-5n, 6n) } }),
  exactOutput(1n, 2n),
);
assert.deepEqual(
  engine.calculateExact({ multiply: { left: exactInput(3n, 7n), right: exactInput(7n, 9n) } }),
  exactOutput(1n, 3n),
);
assert.deepEqual(
  engine.calculateExact({ divide: { left: exactInput(3n, 7n), right: exactInput(-9n, 14n) } }),
  exactOutput(-2n, 3n),
);
assert.deepEqual(
  engine.calculateExact({ remainder: { left: exactInput(-17n, 3n), right: exactInput(2n) } }),
  exactOutput(-5n, 3n),
);
assert.deepEqual(
  engine.calculateExact({ negate: { value: exactInput(-17n, 5n) } }),
  exactOutput(17n, 5n),
);
assert.deepEqual(
  engine.calculateExact({ absolute: { value: exactInput(-9n, 4n) } }),
  exactOutput(9n, 4n),
);
assert.deepEqual(
  engine.calculateExact({ scale: { value: exactInput(3n, 7n), multiplier: exactInput(7n, 9n) } }),
  exactOutput(1n, 3n),
);
assert.deepEqual(
  engine.calculateExact({ scale_percent: { value: exactInput(1n, 3n), percentage: 50n } }),
  exactOutput(1n, 6n),
  'percentage scaling preserves an unrounded rational result',
);
assert.deepEqual(
  engine.calculateExact({ scale_percent: { value: exactInput(2n, 3n), percentage: -150n } }),
  exactOutput(-1n),
);
const exactI128Max = (1n << 127n) - 1n;
const exactU128Max = (1n << 128n) - 1n;
assert.deepEqual(
  engine.calculateExact({ absolute: { value: exactInput(exactI128Max) } }),
  exactOutput(exactI128Max),
);
assert.deepEqual(
  engine.calculateExact({ absolute: { value: exactInput(1n, exactU128Max) } }),
  exactOutput(1n, exactU128Max),
  'wide denominator retains a tiny nonzero rational exactly',
);
assert.throws(
  () => engine.calculateExact({ add: { left: exactInput(exactI128Max), right: exactInput(1n) } }),
  (error) => error instanceof FourFaamWasmError && error.code === 'arithmetic_overflow',
);
assert.throws(
  () => engine.calculateExact({ divide: { left: exactInput(1n), right: exactInput(0n) } }),
  (error) => error instanceof FourFaamWasmError && error.code === 'division_by_zero',
);
assert.throws(
  () => engine.calculateExact({ negate: { value: exactInput(2n, 4n) } }),
  (error) => error instanceof FourFaamWasmError && error.code === 'invalid_rational',
  'the Rust core rejects unreduced operands',
);
assert.throws(
  () => engine.calculateExact({ negate: { value: exactInput(1n), extra: true } }),
  TypeError,
);
assert.throws(
  () => engine.calculateExact({ add: { left: exactInput(1n), right: exactInput(1n) }, negate: { value: exactInput(1n) } }),
  TypeError,
);
assert.throws(
  () => engine.calculateExact({ absolute: { value: exactInput(1n, 0n) } }),
  RangeError,
);

const seed = Uint8Array.from({ length: 32 }, (_, index) => index);
const initial = engine.createSnapshot(seed);
assert.deepEqual(Array.from(initial.seed), Array.from(seed));
assert.equal(initial.stream, 0n);
assert.equal(initial.word_position, 0n);

// Entropy is explicit and uses the caller-supplied official Node Web Crypto API.
const nodeEntropy = engine.createEntropySnapshot({ crypto: webcrypto, stream: 23n });
assert.equal(nodeEntropy.seed.byteLength, 32);
assert.equal(nodeEntropy.snapshot.stream, 23n);
assert.equal(nodeEntropy.snapshot.word_position, 0n);
assert.notStrictEqual(nodeEntropy.seed, nodeEntropy.snapshot.seed);
const entropyRoll = engine.rollDice(nodeEntropy.snapshot, 4n, 6n);
const entropyReplay = engine.rollDice(
  engine.createSnapshot(nodeEntropy.seed, nodeEntropy.snapshot.stream),
  4n,
  6n,
);
const nodeEntropyReplayOkay = entropyRoll.values.every(
  (value, index) => value === entropyReplay.values[index],
) && entropyRoll.snapshot.word_position === entropyReplay.snapshot.word_position;
assert.equal(nodeEntropyReplayOkay, true);

const fakeSeed = Uint8Array.from({ length: 32 }, (_, index) => 255 - index);
let fakeCalls = 0;
let fakeMethodReads = 0;
let providerBuffer;
const fakeProvider = {
  get getRandomValues() {
    fakeMethodReads += 1;
    return function (array) {
      fakeCalls += 1;
      assert.strictEqual(this, fakeProvider, 'provider receiver must be preserved');
      assert.ok(array instanceof Uint8Array);
      assert.equal(array.byteLength, 32);
      providerBuffer = array;
      array.set(fakeSeed);
      return array;
    };
  },
};
let fakeCryptoOptionReads = 0;
const fakeOptions = {
  stream: 42n,
  get crypto() {
    fakeCryptoOptionReads += 1;
    return fakeProvider;
  },
};
const fakeEntropy = engine.createEntropySnapshot(fakeOptions);
assert.equal(fakeCalls, 1);
assert.equal(fakeMethodReads, 1);
assert.equal(fakeCryptoOptionReads, 1);
assert.deepEqual(Array.from(fakeEntropy.seed), Array.from(fakeSeed));
assert.deepEqual(Array.from(fakeEntropy.snapshot.seed), Array.from(fakeSeed));
assert.notStrictEqual(fakeEntropy.seed, fakeEntropy.snapshot.seed);
assert.equal(fakeEntropy.snapshot.stream, 42n);
providerBuffer.fill(0);
assert.deepEqual(Array.from(fakeEntropy.seed), Array.from(fakeSeed));
fakeEntropy.snapshot.seed[0] ^= 0xff;
assert.equal(fakeEntropy.seed[0], fakeSeed[0]);

let invalidStreamCryptoReads = 0;
let invalidStreamReads = 0;
const invalidStreamOptions = {
  get stream() {
    invalidStreamReads += 1;
    return -1n;
  },
  get crypto() {
    invalidStreamCryptoReads += 1;
    return fakeProvider;
  },
};
assert.throws(() => engine.createEntropySnapshot(invalidStreamOptions), RangeError);
assert.equal(invalidStreamReads, 1, 'stream option getters must be read once');
assert.equal(invalidStreamCryptoReads, 0, 'invalid streams must not inspect entropy providers');
assert.equal(fakeCalls, 1);
const assertEntropyError = (operation, code) => {
  assert.throws(operation, (error) =>
    error instanceof FourFaamWasmError &&
    error.code === code &&
    !Object.hasOwn(error, 'seed') &&
    !Object.hasOwn(error, 'snapshot'));
};
assertEntropyError(() => engine.createEntropySnapshot({ crypto: null }), 'entropy_unavailable');
assertEntropyError(() => engine.createEntropySnapshot({ crypto: {} }), 'entropy_unavailable');
assertEntropyError(() => engine.createEntropySnapshot({
  get crypto() { throw new Error('test crypto getter'); },
}), 'entropy_acquisition_failed');
assertEntropyError(() => engine.createEntropySnapshot({
  crypto: {
    get getRandomValues() { throw new Error('test method getter'); },
  },
}), 'entropy_acquisition_failed');
assertEntropyError(() => engine.createEntropySnapshot({
  crypto: {
    getRandomValues() { throw new Error('test provider failure'); },
  },
}), 'entropy_acquisition_failed');
// Deterministic entry points remain fully usable independently of host entropy.
assert.deepEqual(engine.rollDice(initial, 4n, 6n).values, [3n, 2n, 2n, 5n]);

// H5A official universal exact-probability bindings delegate to the same
// release WASM transport and retain all wide values and physical slots.
const standardD6Pmf = engine.probabilityStandardDice(1n, 6n);
assert.equal(standardD6Pmf.probability_version, 1);
assert.deepEqual(standardD6Pmf.rows, Array.from({ length: 6 }, (_, index) => ({
  outcome: BigInt(index + 1),
  mass: { numerator: 1n, denominator: 6n },
})), 'a standard d6 has six equiprobable exact outcomes');
assert.deepEqual(standardD6Pmf.failure_mass, { numerator: 0n, denominator: 1n });
assert.ok(Object.isFrozen(standardD6Pmf));
assert.ok(Object.isFrozen(standardD6Pmf.rows));
assert.ok(Object.isFrozen(standardD6Pmf.rows[0].mass));
assert.ok(Object.values(standardD6Pmf.usage).every((counter) => typeof counter === 'bigint'));
const standard2d3 = engine.probabilityStandardDice(2n, 3n);
assert.deepEqual(standard2d3.rows, [
  { outcome: 2n, mass: { numerator: 1n, denominator: 9n } },
  { outcome: 3n, mass: { numerator: 2n, denominator: 9n } },
  { outcome: 4n, mass: { numerator: 1n, denominator: 3n } },
  { outcome: 5n, mass: { numerator: 2n, denominator: 9n } },
  { outcome: 6n, mass: { numerator: 1n, denominator: 9n } },
]);
const duplicateNumericFaces = engine.probabilityNumericFaces(1n, [-1n, -1n, 2n]);
assert.deepEqual(duplicateNumericFaces.rows, [
  { outcome: -1n, mass: { numerator: 2n, denominator: 3n } },
  { outcome: 2n, mass: { numerator: 1n, denominator: 3n } },
], 'equal numeric face slots retain their duplicate physical mass');
const duplicateNumericSum = engine.probabilityNumericFaces(2n, [-1n, -1n, 2n]);
assert.deepEqual(duplicateNumericSum.rows, [
  { outcome: -2n, mass: { numerator: 4n, denominator: 9n } },
  { outcome: 1n, mass: { numerator: 4n, denominator: 9n } },
  { outcome: 4n, mass: { numerator: 1n, denominator: 9n } },
]);
const weightedSlots = [
  { value: 2n, weight: 1n },
  { value: 2n, weight: 2n },
  { value: -1n, weight: 1n },
];
const weightedSums = engine.probabilityWeightedNumericDice(2n, weightedSlots);
assert.deepEqual(weightedSums.rows, [
  { outcome: -2n, mass: { numerator: 1n, denominator: 16n } },
  { outcome: 1n, mass: { numerator: 3n, denominator: 8n } },
  { outcome: 4n, mass: { numerator: 9n, denominator: 16n } },
]);
const weightedPositions = engine.probabilityWeightedFacePositions(weightedSlots);
assert.deepEqual(weightedPositions.rows, [
  { outcome: 0n, mass: { numerator: 1n, denominator: 4n } },
  { outcome: 1n, mass: { numerator: 1n, denominator: 2n } },
  { outcome: 2n, mass: { numerator: 1n, denominator: 4n } },
], 'weighted equal-valued positions remain distinct and in physical order');
const wideProbabilityOutcome = engine.probabilityNumericFaces(
  1n,
  [9_007_199_254_740_993n],
);
assert.deepEqual(wideProbabilityOutcome.rows, [
  { outcome: 9_007_199_254_740_993n, mass: { numerator: 1n, denominator: 1n } },
]);
assert.ok(wideProbabilityOutcome.rows[0].outcome > BigInt(Number.MAX_SAFE_INTEGER));
const arbitraryWidthMassPmf = engine.probabilityStandardDice(129n, 2n);
const arbitraryWidthTail = arbitraryWidthMassPmf.rows.find((row) => row.outcome === 130n);
assert.deepEqual(arbitraryWidthTail.mass, {
  numerator: 129n,
  denominator: 1n << 129n,
});
assert.ok(arbitraryWidthTail.mass.denominator > exactU128Max);

const assertProbabilityFailure = (operation, code) => assert.throws(operation, (error) =>
  error instanceof FourFaamWasmError && error.code === code);
assertProbabilityFailure(
  () => engine.probabilityStandardDice(2n, 6n, { max_distribution_entries: 0n }),
  'resource_limit_exceeded',
);
const oversizedProbabilityFaces = Array.from({ length: 1_024 }, (_, index) => BigInt(index));
assertProbabilityFailure(
  () => engine.probabilityNumericFaces(1n, oversizedProbabilityFaces),
  'resource_limit_exceeded',
);
assert.deepEqual(engine.probabilityStandardDice(1n, 2n).rows, [
  { outcome: 1n, mass: { numerator: 1n, denominator: 2n } },
  { outcome: 2n, mass: { numerator: 1n, denominator: 2n } },
], 'the engine remains usable after a no-partial-result response overflow');

assert.throws(() => engine.probabilityStandardDice(1, 6n), TypeError);
assert.throws(() => engine.probabilityStandardDice(0n, 6n), RangeError);
assert.throws(() => engine.probabilityStandardDice(1n, 1n << 64n), RangeError);
assert.throws(() => engine.probabilityStandardDice(1n, 6n, null), TypeError);
assert.throws(() => engine.probabilityStandardDice(1n, 6n, { unknown: 1n }), TypeError);
assert.throws(() => engine.probabilityStandardDice(1n, 6n, { max_distribution_entries: 1 }), TypeError);
assert.throws(() => engine.probabilityStandardDice(1n, 6n, { max_distribution_entries: undefined }), TypeError);
assert.throws(() => engine.probabilityStandardDice(1n, 6n, { max_distribution_entries: -1n }), RangeError);
assert.throws(() => engine.probabilityStandardDice(1n, 6n, { max_distribution_entries: 1n << 64n }), RangeError);
const symbolLimits = { max_distribution_entries: 1n, [Symbol('unknown')]: 2n };
assert.throws(() => engine.probabilityStandardDice(1n, 6n, symbolLimits), TypeError);
assert.throws(() => engine.probabilityNumericFaces(1n, []), RangeError);
assert.throws(() => engine.probabilityNumericFaces(1n, '1'), TypeError);
assert.throws(() => engine.probabilityNumericFaces(1n, [1]), TypeError);
assert.throws(() => engine.probabilityNumericFaces(1n, [-(1n << 63n) - 1n]), RangeError);
assert.throws(() => engine.probabilityNumericFaces(1n, [1n << 63n]), RangeError);
assert.throws(() => engine.probabilityNumericFaces(1n, new Array(1)), TypeError);
assertProbabilityFailure(
  () => engine.probabilityNumericFaces(1n, Array(1_025).fill(1n)),
  'resource_limit_exceeded',
);
assert.throws(() => engine.probabilityWeightedNumericDice(1n, []), RangeError);
assert.throws(() => engine.probabilityWeightedNumericDice(1n, [[1n, 2n]]), TypeError);
assert.throws(() => engine.probabilityWeightedNumericDice(1n, [{ value: 1n }]), TypeError);
assert.throws(() => engine.probabilityWeightedNumericDice(1n, [{ value: 1n, weight: 1n, extra: true }]), TypeError);
assert.throws(() => engine.probabilityWeightedNumericDice(1n, [{ value: 1n, weight: 0n }]), RangeError);
assert.throws(() => engine.probabilityWeightedNumericDice(1n, [{ value: 1, weight: 1n }]), TypeError);
assert.throws(() => engine.probabilityWeightedNumericDice(1n, [{ value: 1n, weight: 1 }]), TypeError);
assert.throws(() => engine.probabilityWeightedNumericDice(1n, [
  { value: 1n, weight: exactU128Max },
  { value: 2n, weight: 1n },
]), RangeError);
assert.throws(() => engine.probabilityWeightedFacePositions([{ value: 1n, weight: 1n, [Symbol('extra')]: 0n }]), TypeError);

const probabilityWireFixture = {
  probability_version: 1,
  rows: [{ outcome: '1', mass: { numerator: '1', denominator: '1' } }],
  failure_mass: { numerator: '0', denominator: '1' },
  usage: {
    peak_distribution_entries: '1',
    peak_intermediate_states: '1',
    elementary_operations: '1',
    peak_estimated_memory_bytes: '1',
  },
};
const probabilityFixtureEngine = await engineWithProfileResponse(probabilityWireFixture);
assert.deepEqual(
  await probabilityFixtureEngine.probabilityStandardDice(1n, 1n),
  {
    probability_version: 1,
    rows: [{ outcome: 1n, mass: { numerator: 1n, denominator: 1n } }],
    failure_mass: { numerator: 0n, denominator: 1n },
    usage: {
      peak_distribution_entries: 1n,
      peak_intermediate_states: 1n,
      elementary_operations: 1n,
      peak_estimated_memory_bytes: 1n,
    },
  },
);
const assertInvalidProbabilityWire = async (result, message) => {
  const fixtureEngine = await engineWithProfileResponse(result);
  assert.throws(() => fixtureEngine.probabilityStandardDice(1n, 1n), message);
};
await assertInvalidProbabilityWire(
  { ...probabilityWireFixture, probability_version: 2 },
  /probability result version is unsupported/,
);
await assertInvalidProbabilityWire(
  { ...probabilityWireFixture, extra: true },
  /unknown field extra/,
);
await assertInvalidProbabilityWire({
  ...probabilityWireFixture,
  rows: [{ outcome: '1', mass: { numerator: '2', denominator: '4' } }],
}, /canonical probability fraction/);
await assertInvalidProbabilityWire({
  ...probabilityWireFixture,
  failure_mass: { numerator: '0', denominator: '0' },
}, /canonical probability fraction/);
await assertInvalidProbabilityWire({
  ...probabilityWireFixture,
  rows: [{ outcome: '2', mass: { numerator: '1', denominator: '1' } }],
}, /outside the supported result range/);
await assertInvalidProbabilityWire({
  ...probabilityWireFixture,
  usage: { ...probabilityWireFixture.usage, elementary_operations: '18446744073709551616' },
}, /usage\.elementary_operations exceeds its supported range/);

// H5B scalar and analytical bindings delegate to the H3 WASM operations,
// preserve exact rational order and values, and retain H5A transport checks.
const scalarPmf = engine.probabilityFiniteExpression({ source: '1d4/2' });
assert.deepEqual(scalarPmf.rows, [
  { outcome: { numerator: 1n, denominator: 2n }, mass: { numerator: 1n, denominator: 4n } },
  { outcome: { numerator: 1n, denominator: 1n }, mass: { numerator: 1n, denominator: 4n } },
  { outcome: { numerator: 3n, denominator: 2n }, mass: { numerator: 1n, denominator: 4n } },
  { outcome: { numerator: 2n, denominator: 1n }, mass: { numerator: 1n, denominator: 4n } },
], 'finite scalar outcomes are returned in exact rational numeric order');
assert.deepEqual(scalarPmf.failure_mass, { numerator: 0n, denominator: 1n });
assert.ok(Object.isFrozen(scalarPmf));
assert.ok(Object.isFrozen(scalarPmf.rows));
assert.ok(Object.isFrozen(scalarPmf.rows[0].outcome));
assert.ok(Object.isFrozen(scalarPmf.failure_mass));
const scalarAstJson = engine.parseExpression('1d4/2');
const scalarAstPmf = engine.probabilityFiniteExpression({ ast_json: scalarAstJson });
assert.deepEqual(scalarAstPmf.rows, scalarPmf.rows, 'source and opaque-AST finite scalar PMFs agree');
assert.deepEqual(scalarAstPmf.failure_mass, scalarPmf.failure_mass);
const failingScalarPmf = engine.probabilityFiniteExpression({ source: '1d2/(1d2-1)' });
assert.deepEqual(failingScalarPmf.rows, [
  { outcome: { numerator: 1n, denominator: 1n }, mass: { numerator: 1n, denominator: 4n } },
  { outcome: { numerator: 2n, denominator: 1n }, mass: { numerator: 1n, denominator: 4n } },
]);
assert.deepEqual(failingScalarPmf.failure_mass, { numerator: 1n, denominator: 2n },
  'sample-dependent division-by-zero probability remains explicit');
const defaultRoundedScalar = engine.probabilityFiniteExpression({ source: 'round(1d4/2)' });
assert.deepEqual(defaultRoundedScalar.rows, [
  { outcome: { numerator: 1n, denominator: 1n }, mass: { numerator: 1n, denominator: 2n } },
  { outcome: { numerator: 2n, denominator: 1n }, mass: { numerator: 1n, denominator: 2n } },
]);
const explicitDefaultRounding = engine.probabilityFiniteExpression(
  { source: 'round(1d4/2)' },
  {},
);
assert.deepEqual(explicitDefaultRounding.rows, defaultRoundedScalar.rows);
const roundedDownScalar = engine.probabilityFiniteExpression(
  { source: 'round(1d4/2)' },
  { mode: 'down' },
);
assert.deepEqual(roundedDownScalar.rows, [
  { outcome: { numerator: 0n, denominator: 1n }, mass: { numerator: 1n, denominator: 4n } },
  { outcome: { numerator: 1n, denominator: 1n }, mass: { numerator: 1n, denominator: 2n } },
  { outcome: { numerator: 2n, denominator: 1n }, mass: { numerator: 1n, denominator: 4n } },
]);
assertProbabilityFailure(
  () => engine.probabilityFiniteExpression(
    { source: '1d2' },
    undefined,
    { max_distribution_entries: 0n },
  ),
  'resource_limit_exceeded',
);
const exactExplodingExpectation = engine.probabilityExplodingDie(
  { sides: 2n },
  { query: 'expectation' },
);
assert.deepEqual(exactExplodingExpectation, {
  probability_version: 1,
  range: { minimum: 1n, maximum: null },
  value: { numerator: 3n, denominator: 1n },
}, 'analytical expectations are exact fractions and may exceed one');
const hugeExplodingPoint = engine.probabilityExplodingDie(
  { sides: 2n },
  { query: 'probability_of', outcome: 257n },
);
assert.deepEqual(hugeExplodingPoint.value, { numerator: 1n, denominator: 1n << 129n });
assert.ok(hugeExplodingPoint.value.denominator > exactU128Max);
assert.deepEqual(
  engine.probabilityExplodingDie({ source: '1d6!' }, { query: 'probability_of', outcome: 4n }).value,
  { numerator: 1n, denominator: 6n },
);
const explodingAstJson = engine.parseExpression('1d6!');
assert.deepEqual(
  engine.probabilityExplodingDie({ ast_json: explodingAstJson }, {
    query: 'cumulative_probability', outcome: 9n,
  }).value,
  engine.probabilityExplodingDie({ source: '1d6!' }, {
    query: 'cumulative_probability', outcome: 9n,
  }).value,
  'source and opaque-AST analytical queries agree',
);
assert.deepEqual(
  engine.probabilityExplodingDie({ sides: 6n }, {
    query: 'cumulative_probability', outcome: 0n,
  }).value,
  { numerator: 0n, denominator: 1n },
);

// H5C profile and typed-statistics bindings reuse the versioned probability
// bridge and Phase 8 input/configuration marshallers without reevaluating laws.
const typedProbabilityProfileJson = `{
  "profile_ir_version": 1,
  "identity": {"namespace": "transport.tests", "identifier": "typed-probability", "version": 1},
  "limits": {
    "max_inputs": 32, "max_samples": 8, "max_derived": 256, "max_outputs": 64,
    "max_list_length": 1024, "max_sample_values": 4096,
    "max_input_list_values": 4096, "max_work_units": 100000
  },
  "declarations": [
    {"input": {"name": "wide", "input_type": {"type": "integer"}}},
    {"input": {"name": "optional", "input_type": {"type": "optional_integer"}}},
    {"input": {"name": "flag", "input_type": {"type": "boolean"}}},
    {"sample": {"name": "coin", "expression": {
      "schema_version": 1, "fdn_version": 1, "root": 0,
      "entries": [{"node": {"id": 0, "kind": {
        "dice_pool": {"count": 1, "faces": {"standard": {"sides": 2}}}
      }}}]
    }}},
    {"output": {"name": "coin", "source": {"type": "sample_index", "sample": 0, "index": 0}}},
    {"output": {"name": "wide", "source": {"type": "input", "slot": 0}}},
    {"output": {"name": "optional", "source": {"type": "input", "slot": 1}}},
    {"output": {"name": "flag", "source": {"type": "input", "slot": 2}}}
  ]
}`;
const typedProfileInputs = [
  { integer: -(1n << 127n) },
  { optional_integer: null },
  { boolean: false },
];
const typedProfileProbability = engine.probabilityFiniteProfile(
  typedProbabilityProfileJson,
  typedProfileInputs,
  [0, 1, 2, 3, 0],
);
assert.deepEqual(typedProfileProbability.rows, [
  {
    outcome: [
      { integer: 1n }, { integer: -(1n << 127n) }, { optional_integer: null },
      { boolean: false }, { integer: 1n },
    ],
    mass: { numerator: 1n, denominator: 2n },
  },
  {
    outcome: [
      { integer: 2n }, { integer: -(1n << 127n) }, { optional_integer: null },
      { boolean: false }, { integer: 2n },
    ],
    mass: { numerator: 1n, denominator: 2n },
  },
], 'profile output order retains wide scalars, explicit null, and repeated native IDs');
assert.deepEqual(typedProfileProbability.failure_mass, { numerator: 0n, denominator: 1n });
assert.ok(Object.isFrozen(typedProfileProbability.rows[0].outcome));
assert.ok(Object.isFrozen(typedProfileProbability.rows[0].outcome[2]));
const presentOptionalProbability = engine.probabilityFiniteProfile(
  typedProbabilityProfileJson,
  [typedProfileInputs[0], { optional_integer: (1n << 127n) - 1n }, typedProfileInputs[2]],
  [2],
);
assert.deepEqual(presentOptionalProbability.rows[0].outcome, [
  { optional_integer: (1n << 127n) - 1n },
]);
const failingTypedProfileJson = `{
  "profile_ir_version": 1,
  "identity": {"namespace": "transport.tests", "identifier": "typed-failure", "version": 1},
  "limits": {
    "max_inputs": 32, "max_samples": 8, "max_derived": 256, "max_outputs": 64,
    "max_list_length": 1024, "max_sample_values": 4096,
    "max_input_list_values": 4096, "max_work_units": 100000
  },
  "declarations": [
    {"input": {"name": "wide", "input_type": {"type": "integer"}}},
    {"sample": {"name": "coin", "expression": {
      "schema_version": 1, "fdn_version": 1, "root": 0,
      "entries": [{"node": {"id": 0, "kind": {
        "dice_pool": {"count": 1, "faces": {"standard": {"sides": 2}}}
      }}}]
    }}},
    {"derived": {"name": "product", "operation": {
      "multiply": {
        "left": {"type": "input", "slot": 0},
        "right": {"type": "sample_index", "sample": 0, "index": 0}
      }
    }}},
    {"output": {"name": "product", "source": {"type": "derived", "slot": 0}}}
  ]
}`;
const numericalFailureProfile = engine.probabilityFiniteProfile(
  failingTypedProfileJson,
  [{ integer: (1n << 127n) - 1n }],
  [0],
);
assert.deepEqual(numericalFailureProfile.rows, [{
  outcome: [{ integer: (1n << 127n) - 1n }],
  mass: { numerator: 1n, denominator: 2n },
}]);
assert.deepEqual(numericalFailureProfile.failure_mass, { numerator: 1n, denominator: 2n },
  'sample-dependent checked profile arithmetic remains explicit numerical failure mass');
assertProbabilityFailure(
  () => engine.probabilityFiniteProfile(typedProbabilityProfileJson, typedProfileInputs, [4]),
  'invalid_probability_input',
);
assertProbabilityFailure(
  () => engine.probabilityFiniteProfile(
    typedProbabilityProfileJson, typedProfileInputs, [0], { max_distribution_entries: 0n },
  ),
  'resource_limit_exceeded',
);
assert.throws(() => engine.probabilityFiniteProfile('x'.repeat(32 * 1024 + 1), [], [0]),
  (error) => error instanceof FourFaamWasmError && error.code === 'resource_limit_exceeded');
assert.throws(() => engine.probabilityFiniteProfile(typedProbabilityProfileJson, Array(65).fill({ boolean: true }), [0]),
  (error) => error instanceof FourFaamWasmError && error.code === 'resource_limit_exceeded');
assert.throws(() => engine.probabilityFiniteProfile(typedProbabilityProfileJson, typedProfileInputs, Array(9).fill(0)),
  (error) => error instanceof FourFaamWasmError && error.code === 'resource_limit_exceeded');
assert.throws(() => engine.probabilityFiniteProfile(typedProbabilityProfileJson, typedProfileInputs, []), RangeError);
assert.throws(() => engine.probabilityFiniteProfile(typedProbabilityProfileJson, typedProfileInputs, [0, , 1]), TypeError);
assert.throws(() => engine.probabilityFiniteProfile(typedProbabilityProfileJson, typedProfileInputs, ['0']), TypeError);
assert.throws(() => engine.probabilityFiniteProfile(typedProbabilityProfileJson, typedProfileInputs, [2 ** 32]), RangeError);
assert.throws(() => engine.probabilityFiniteProfile(typedProbabilityProfileJson, [
  { integer: 1n << 127n }, typedProfileInputs[1], typedProfileInputs[2],
], [0]), RangeError);

const probabilityFourFaam6Configuration = {
  target_difficulty: 14n,
  modifiers: [],
  advantage_sources: [],
  independent_shifts: [],
  natural_criticals_enabled: true,
  combined_shift_limit: null,
};
const baselineFourFaam6Statistics = engine.probabilityFourFaam6Statistics(
  probabilityFourFaam6Configuration,
);
assert.deepEqual(baselineFourFaam6Statistics.natural, [
  { numerator: 65n, denominator: 72n },
  { numerator: 7n, denominator: 144n },
  { numerator: 7n, denominator: 144n },
]);
assert.deepEqual(baselineFourFaam6Statistics.initial, [
  { numerator: 7n, denominator: 144n }, { numerator: 181n, denominator: 1296n },
  { numerator: 43n, denominator: 324n }, { numerator: 163n, denominator: 1296n },
  { numerator: 109n, denominator: 648n }, { numerator: 109n, denominator: 648n },
  { numerator: 109n, denominator: 648n }, { numerator: 7n, denominator: 144n },
]);
assert.deepEqual(baselineFourFaam6Statistics.final, baselineFourFaam6Statistics.initial);
assert.deepEqual(baselineFourFaam6Statistics.failure_mass, { numerator: 0n, denominator: 1n });
assert.deepEqual(baselineFourFaam6Statistics.expected_direct_percentage, {
  numerator: 54805n, denominator: 648n,
});
assert.deepEqual(baselineFourFaam6Statistics.expected_saving_throw_percentage, {
  numerator: 52085n, denominator: 648n,
});
assert.equal(baselineFourFaam6Statistics.joint.length, 3);
assert.ok(baselineFourFaam6Statistics.joint.every((row) => row.length === 8));
assert.equal(baselineFourFaam6Statistics.initial.length, 8);
assert.ok(Object.isFrozen(baselineFourFaam6Statistics.joint[0]));
const independentPercentageTables = {
  direct: [-37n, 0n, 123n, -5n, 200n, 17n, -80n, 46n],
  saving_throw: [91n, -120n, 0n, 44n, -33n, 180n, 7n, -4n],
};
const customFourFaam6Statistics = engine.probabilityFourFaam6Statistics(
  probabilityFourFaam6Configuration,
  independentPercentageTables,
);
assert.deepEqual(customFourFaam6Statistics.expected_direct_percentage, {
  numerator: 25387n, denominator: 648n,
});
assert.deepEqual(customFourFaam6Statistics.expected_saving_throw_percentage, {
  numerator: 24505n, denominator: 1296n,
}, 'saving throw expectation uses its own final-tier table, not a direct-table inversion');
const i128Maximum = (1n << 127n) - 1n;
const i128Minimum = -(1n << 127n);
const extremePercentageTable = Array.from({ length: 8 }, (_, index) =>
  index % 2 === 0 ? i128Maximum : i128Minimum);
const extremeFourFaam6Statistics = engine.probabilityFourFaam6Statistics(
  probabilityFourFaam6Configuration,
  {
    direct: extremePercentageTable,
    saving_throw: extremePercentageTable.map((value) => -value - 1n),
  },
);
assert.deepEqual(extremeFourFaam6Statistics.expected_direct_percentage, {
  numerator: 2608831479727194886552538656976889620939n,
  denominator: 432n,
});
assert.deepEqual(extremeFourFaam6Statistics.expected_saving_throw_percentage, {
  numerator: -2608831479727194886552538656976889621371n,
  denominator: 432n,
}, 'mixed i128 extrema retain signed expectations beyond the i128 component domain');
assertProbabilityFailure(
  () => engine.probabilityFourFaam6Statistics(
    probabilityFourFaam6Configuration,
    undefined,
    { max_distribution_entries: 0n },
  ),
  'resource_limit_exceeded',
);
assert.throws(() => engine.probabilityFourFaam6Statistics(undefined), TypeError);
assert.throws(() => engine.probabilityFourFaam6Statistics(probabilityFourFaam6Configuration, null), TypeError);
assert.throws(() => engine.probabilityFourFaam6Statistics(
  probabilityFourFaam6Configuration,
  { direct: Array(8).fill(0n), saving_throw: Array(7).fill(0n) },
), RangeError);
assert.throws(() => engine.probabilityFourFaam6Statistics(
  probabilityFourFaam6Configuration,
  independentPercentageTables,
  null,
), TypeError);

const profileScalarMass = { numerator: '1', denominator: '6' };
const profileScalarWireRows = [
  [{ integer: '-1' }], [{ integer: '0' }],
  [{ boolean: false }], [{ boolean: true }],
  [{ optional_integer: null }], [{ optional_integer: '-1' }],
].map((outcome) => ({ outcome, mass: profileScalarMass }));
const profileScalarFixtureEngine = await engineWithProfileResponse({
  ...probabilityWireFixture,
  rows: profileScalarWireRows,
});
const profileScalarFixture = profileScalarFixtureEngine.probabilityFiniteProfile('{}', [], [0]);
assert.deepEqual(profileScalarFixture.rows.map((row) => row.outcome), [
  [{ integer: -1n }], [{ integer: 0n }],
  [{ boolean: false }], [{ boolean: true }],
  [{ optional_integer: null }], [{ optional_integer: -1n }],
], 'typed profile rows follow Rust variant order and each scalar value order');
const reverseProfileFixtureEngine = await engineWithProfileResponse({
  ...probabilityWireFixture,
  rows: profileScalarWireRows.slice().reverse(),
});
assert.throws(
  () => reverseProfileFixtureEngine.probabilityFiniteProfile('{}', [], [0]),
  /strictly ascending outcome order/,
);
const wrongArityProfileEngine = await engineWithProfileResponse({
  ...probabilityWireFixture,
  rows: [{ outcome: [], mass: { numerator: '1', denominator: '1' } }],
});
assert.throws(
  () => wrongArityProfileEngine.probabilityFiniteProfile('{}', [], [0]),
  /requested profile output arity/,
);
const inconsistentRepeatedProfileOutputEngine = await engineWithProfileResponse({
  ...probabilityWireFixture,
  rows: [{
    outcome: [{ integer: '1' }, { integer: '2' }],
    mass: { numerator: '1', denominator: '1' },
  }],
});
assert.throws(
  () => inconsistentRepeatedProfileOutputEngine.probabilityFiniteProfile('{}', [], [0, 0]),
  /inconsistent values for repeated profile output ID 0/,
);
const statisticsWireFixture = {
  probability_version: 1,
  joint: Array.from({ length: 3 }, () => Array(8).fill({ numerator: '0', denominator: '1' })),
  natural: Array(3).fill({ numerator: '0', denominator: '1' }),
  initial: Array(8).fill({ numerator: '0', denominator: '1' }),
  final: Array(8).fill({ numerator: '0', denominator: '1' }),
  failure_mass: { numerator: '0', denominator: '1' },
  expected_direct_percentage: { numerator: '-3', denominator: '2' },
  expected_saving_throw_percentage: { numerator: '5', denominator: '3' },
  usage: probabilityWireFixture.usage,
};
const wideExpectedNumerator = (1n << 129n) + 3n;
const wideExpectedDenominator = (1n << 129n) + 1n;
const wideStatisticsFixtureEngine = await engineWithProfileResponse({
  ...statisticsWireFixture,
  expected_direct_percentage: {
    numerator: (-wideExpectedNumerator).toString(),
    denominator: wideExpectedDenominator.toString(),
  },
  expected_saving_throw_percentage: {
    numerator: wideExpectedNumerator.toString(),
    denominator: wideExpectedDenominator.toString(),
  },
});
const wideStatisticsFixture = wideStatisticsFixtureEngine.probabilityFourFaam6Statistics(
  probabilityFourFaam6Configuration,
);
assert.deepEqual(wideStatisticsFixture.expected_direct_percentage, {
  numerator: -wideExpectedNumerator,
  denominator: wideExpectedDenominator,
});
assert.deepEqual(wideStatisticsFixture.expected_saving_throw_percentage, {
  numerator: wideExpectedNumerator,
  denominator: wideExpectedDenominator,
}, 'signed expectation decoder accepts canonical components wider than i128/u128');
const malformedStatisticsEngine = await engineWithProfileResponse({
  ...statisticsWireFixture,
  joint: Array.from({ length: 3 }, () => Array(7).fill({ numerator: '0', denominator: '1' })),
});
assert.throws(
  () => malformedStatisticsEngine.probabilityFourFaam6Statistics(probabilityFourFaam6Configuration),
  /exactly 8 entries/,
);
const noncanonicalExpectationEngine = await engineWithProfileResponse({
  ...statisticsWireFixture,
  expected_direct_percentage: { numerator: '-0', denominator: '1' },
});
assert.throws(
  () => noncanonicalExpectationEngine.probabilityFourFaam6Statistics(probabilityFourFaam6Configuration),
  /canonical signed decimal/,
);
const invalidProfileMassEngine = await engineWithProfileResponse({
  ...probabilityWireFixture,
  rows: [{ outcome: [{ integer: '1' }], mass: { numerator: '2', denominator: '1' } }],
});
assert.throws(
  () => invalidProfileMassEngine.probabilityFiniteProfile('{}', [], [0]),
  /canonical probability fraction/,
);

assert.throws(() => engine.probabilityFiniteExpression({ source: '1', ast_json: '{}' }), TypeError);
assert.throws(() => engine.probabilityFiniteExpression({ source: '1', extra: true }), TypeError);
assert.throws(() => engine.probabilityFiniteExpression({}), TypeError);
assert.throws(() => engine.probabilityFiniteExpression({ ast_json: {} }), TypeError);
assert.throws(() => engine.probabilityFiniteExpression(null), TypeError);
assert.throws(() => engine.probabilityFiniteExpression({ source: 'é'.repeat(2_049) }),
  (error) => error instanceof FourFaamWasmError && error.code === 'resource_limit_exceeded');
assert.throws(() => engine.probabilityFiniteExpression({ ast_json: '💩'.repeat(8_193) }),
  (error) => error instanceof FourFaamWasmError && error.code === 'resource_limit_exceeded');
assert.throws(() => engine.probabilityFiniteExpression({ source: '1' }, null), TypeError);
assert.throws(() => engine.probabilityFiniteExpression({ source: '1' }, { mode: 'HalfUp' }), TypeError);
assert.throws(() => engine.probabilityFiniteExpression({ source: '1' }, { convention: null }), TypeError);
assert.throws(() => engine.probabilityFiniteExpression({ source: '1' }, { unknown: 'value' }), TypeError);
const roundingWithSymbol = { mode: 'half_up', [Symbol('extra')]: true };
assert.throws(() => engine.probabilityFiniteExpression({ source: '1' }, roundingWithSymbol), TypeError);
assert.throws(() => engine.probabilityExplodingDie({ sides: 1n }, { query: 'expectation' }), RangeError);
assert.throws(() => engine.probabilityExplodingDie({ sides: 1 }, { query: 'expectation' }), TypeError);
assert.throws(() => engine.probabilityExplodingDie({ sides: 1n << 64n }, { query: 'expectation' }), RangeError);
assert.throws(() => engine.probabilityExplodingDie({ source: '1d6!', ast_json: explodingAstJson }, {
  query: 'expectation',
}), TypeError);
assert.throws(() => engine.probabilityExplodingDie({ sides: 6n, unknown: true }, {
  query: 'expectation',
}), TypeError);
assert.throws(() => engine.probabilityExplodingDie({ sides: 6n }, { query: 'survival', outcome: 1n }), TypeError);
assert.throws(() => engine.probabilityExplodingDie({ sides: 6n }, {
  query: 'expectation', outcome: 1n,
}), TypeError);
assert.throws(() => engine.probabilityExplodingDie({ sides: 6n }, { query: 'probability_of' }), TypeError);
assert.throws(() => engine.probabilityExplodingDie({ sides: 6n }, {
  query: 'probability_of', outcome: null,
}), TypeError);
assert.throws(() => engine.probabilityExplodingDie({ sides: 6n }, {
  query: 'probability_of', outcome: -1n,
}), RangeError);
assert.throws(() => engine.probabilityExplodingDie({ sides: 6n }, {
  query: 'probability_of', outcome: 1n << 128n,
}), RangeError);
assert.throws(() => engine.probabilityExplodingDie({ sides: 6n }, { query: 'expectation' }, null), TypeError);
assertProbabilityFailure(
  () => engine.probabilityExplodingDie({ sides: 6n }, { query: 'probability_of', outcome: 4n }, {
    max_numerator_denominator_bits: 0n,
  }),
  'resource_limit_exceeded',
);
const scalarRationalWireFixture = {
  ...probabilityWireFixture,
  rows: [
    { outcome: { numerator: '1', denominator: '3' }, mass: { numerator: '1', denominator: '2' } },
    { outcome: { numerator: '1', denominator: '2' }, mass: { numerator: '1', denominator: '2' } },
  ],
};
const scalarRationalFixtureEngine = await engineWithProfileResponse(scalarRationalWireFixture);
assert.deepEqual(
  scalarRationalFixtureEngine.probabilityFiniteExpression({ source: '1' }).rows.map((row) => row.outcome),
  [exactOutput(1n, 3n), exactOutput(1n, 2n)],
  'rational row order uses exact cross multiplication rather than lexicographic fields',
);
const reverseScalarFixtureEngine = await engineWithProfileResponse({
  ...scalarRationalWireFixture,
  rows: scalarRationalWireFixture.rows.slice().reverse(),
});
assert.throws(
  () => reverseScalarFixtureEngine.probabilityFiniteExpression({ source: '1' }),
  /strictly ascending outcome order/,
);
const analyticalWireFixture = await engineWithProfileResponse({
  probability_version: 1,
  range: { minimum: '1', maximum: null },
  value: { numerator: '3', denominator: '1' },
});
assert.deepEqual(
  analyticalWireFixture.probabilityExplodingDie({ sides: 2n }, { query: 'expectation' }).value,
  { numerator: 3n, denominator: 1n },
);
const invalidPointValueFixture = await engineWithProfileResponse({
  probability_version: 1,
  range: { minimum: '1', maximum: null },
  value: { numerator: '3', denominator: '1' },
});
assert.throws(
  () => invalidPointValueFixture.probabilityExplodingDie(
    { sides: 2n },
    { query: 'probability_of', outcome: 1n },
  ),
  /canonical probability fraction/,
);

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

// P08-C FDN golden. The source also has a hand-checkable trace: first d6
// samples [3,2,2,5], rerolls [2,6], then kh3 retains [3,5,6].
const fdnSource = '4d6ro2kh3+1/3';
const fdn = engine.rollExpression(initial, fdnSource);
assert.deepEqual(fdn.value, { numerator: 43n, denominator: 3n });
assert.deepEqual(fdn.trace.final_value, { numerator: '43', denominator: '3' });
assert.equal(fdn.snapshot.word_position, 12n);
assert.deepEqual(fdn.budget_usage, {
  work_units: 171n,
  logical_draws: 6n,
  raw_rng_calls: 6n,
});
const fdnSamples = fdn.trace.entries
  .filter((entry) => 'sample' in entry)
  .map((entry) => entry.sample.sampled_value);
assert.deepEqual(fdnSamples, ['3', '2', '2', '5', '2', '6']);
assert.ok(fdn.trace.entries.some((entry) =>
  'modifier' in entry && 'keep_highest' in entry.modifier.modifier,
));

// Continuation starts from the explicit result snapshot, not hidden instance state.
const fdnContinuation = engine.rollExpression(fdn.snapshot, '2d6');
assert.deepEqual(fdnContinuation.value, { numerator: 10n, denominator: 1n });
assert.deepEqual(
  fdnContinuation.trace.entries
    .filter((entry) => 'sample' in entry)
    .map((entry) => entry.sample.sampled_value),
  ['4', '6'],
);
assert.equal(fdnContinuation.snapshot.word_position, 16n);

// The parsed native AST is deliberately opaque at the JS boundary. AST-based
// rolling uses the same canonical result and deterministic continuation as text.
const fdnAstJson = engine.parseExpression(fdnSource);
assert.equal(typeof fdnAstJson, 'string');
assert.equal(engine.validateExpressionAst(fdnAstJson), undefined);
const fdnAstRoll = engine.rollExpressionAst(initial, fdnAstJson);
assert.deepEqual(fdnAstRoll, fdn);
assert.equal(fdnAstRoll.snapshot.word_position, 12n);
const fdnAstContinuation = engine.rollExpressionAst(
  fdnAstRoll.snapshot,
  engine.parseExpression('2d6'),
);
assert.deepEqual(fdnAstContinuation, fdnContinuation);
assert.equal(fdnAstContinuation.snapshot.word_position, 16n);

// The native Phase 7 JSON text uses the minimal fixed-pool nodes from the
// profile-Serde example; it is passed to WASM as text, not parsed/re-encoded.
const nativeProfileJson = `{
  "profile_ir_version": 1,
  "identity": {"namespace": "transport.tests", "identifier": "ordered-pools", "version": 7},
  "limits": {
    "max_inputs": 32, "max_samples": 8, "max_derived": 256, "max_outputs": 64,
    "max_list_length": 1024, "max_sample_values": 4096,
    "max_input_list_values": 4096, "max_work_units": 100000
  },
  "declarations": [
    {"input": {"name": "wide", "input_type": {"type": "integer"}}},
    {"sample": {"name": "first", "expression": {
      "schema_version": 1, "fdn_version": 1, "root": 0,
      "entries": [{"node": {"id": 0, "kind": {
        "dice_pool": {"count": 2, "faces": {"standard": {"sides": 6}}}
      }}}]
    }}},
    {"sample": {"name": "second", "expression": {
      "schema_version": 1, "fdn_version": 1, "root": 0,
      "entries": [{"node": {"id": 0, "kind": {
        "dice_pool": {"count": 1, "faces": {"standard": {"sides": 4}}}
      }}}]
    }}},
    {"derived": {"name": "total", "operation": {
      "sum": {"values": {"type": "sample_list", "sample": 0}}
    }}},
    {"output": {"name": "first", "source": {"type": "sample_list", "sample": 0}}},
    {"output": {"name": "second", "source": {"type": "sample_list", "sample": 1}}},
    {"output": {"name": "total", "source": {"type": "derived", "slot": 0}}},
    {"output": {"name": "wide", "source": {"type": "input", "slot": 0}}}
  ]
}`;
const profileInput = [{ integer: -(1n << 127n) }];
const profileRoll = engine.rollProfile(initial, nativeProfileJson, profileInput);
assert.equal(profileRoll.evaluation.schema_version, 1);
assert.deepEqual(profileRoll.evaluation.profile_identity, {
  namespace: 'transport.tests', identifier: 'ordered-pools', version: 7,
});
assert.deepEqual(profileRoll.sampling.raw_values, [[3n, 2n], [2n]]);
assert.deepEqual(profileRoll.evaluation.derived_values, [{ integer: 5n }]);
assert.deepEqual(profileRoll.evaluation.outputs, [
  { integer_list: [3n, 2n] },
  { integer_list: [2n] },
  { integer: 5n },
  { integer: -(1n << 127n) },
]);
assert.equal(typeof profileRoll.evaluation.work_units, 'bigint');
assert.equal(profileRoll.sampling.traces.length, 2);
assert.equal(profileRoll.sampling.traces[0].schema_version, '1');
assert.equal(profileRoll.sampling.traces[0].fdn_version, '1');
assert.equal(typeof profileRoll.sampling.budget_usage.raw_rng_calls, 'bigint');
assert.equal(typeof profileRoll.sampling.trace_usage.entries, 'bigint');
assertNoJsonNumbers(profileRoll.sampling.traces);
assert.equal(profileRoll.snapshot.word_position, 6n);

const profileCounterIdentity = {
  namespace: 'transport.tests', identifier: 'profile-counter-validation', version: '7',
};
function profileCounterTrace(values, sides = '6') {
  const total = values.reduce((sum, value) => sum + BigInt(value), 0n).toString();
  const rational = { numerator: total, denominator: '1' };
  return {
    schema_version: '1',
    fdn_version: '1',
    root: '0',
    final_value: rational,
    entries: [
      { node: { node: '0', operation: 'dice_pool', value: rational, reference_count: '0' } },
      { pool: {
        owner_node: '0', face_kind: { standard: { sides } }, reduction: 'sum',
        scalar_result: rational, sample_count: String(values.length), modifier_count: '0',
        final_active_count: String(values.length),
      } },
      ...values.map((value, index) => ({ sample: {
        owner_node: '0', position: String(index), id: String(index), root_id: String(index),
        parent_id: null, lineage: 'initial', is_initial: true,
        face_index: String(Number(value) - 1),
        sampled_value: value, value, state: 'active',
      } })),
      ...values.map((value, index) => ({ final_snapshot: {
        owner_node: '0', position: String(index), id: String(index), value,
      } })),
    ],
  };
}
function profileCounterEvaluation(workUnits = '0') {
  return {
    schema_version: '1', profile_identity: profileCounterIdentity,
    derived_values: [], outputs: [], work_units: workUnits,
  };
}
function profileCounterResult(sampling, evaluationWorkUnits = '0') {
  return {
    evaluation: profileCounterEvaluation(evaluationWorkUnits),
    sampling: {
      schema_version: '1', profile_identity: profileCounterIdentity, ...sampling,
    },
    snapshot: {
      schema_version: 1, rng_version: 1, sampling_version: 1,
      seed: Array(32).fill(0), stream: '0', word_position: '0',
    },
  };
}
function emptyProfileSampling(
  logicalDraws = '0', rawRngCalls = '0', traceEntries = '2', workUnits = '0',
) {
  return {
    raw_values: [[]], traces: [profileCounterTrace([])],
    budget_usage: { work_units: workUnits, logical_draws: logicalDraws, raw_rng_calls: rawRngCalls },
    trace_usage: { entries: traceEntries },
  };
}
function emptyTraceProfileSampling(
  logicalDraws = '0', traceEntries = '0', workUnits = '0', rawRngCalls = '0',
) {
  return {
    ...emptyProfileSampling(logicalDraws, rawRngCalls, traceEntries, workUnits),
    traces: [{ ...profileCounterTrace([]), entries: [] }],
  };
}
const emptyPoolResult = await (await engineWithProfileResponse(
  profileCounterResult(emptyProfileSampling()),
)).rollProfile(initial, '{}', []);
assert.deepEqual(emptyPoolResult.sampling.raw_values, [[]]);
assert.deepEqual(emptyPoolResult.sampling.budget_usage, {
  work_units: 0n, logical_draws: 0n, raw_rng_calls: 0n,
});
assert.equal(emptyPoolResult.sampling.trace_usage.entries, 2n);
const emptyBatchResult = await (await engineWithProfileResponse(profileCounterResult({
  raw_values: [], traces: [],
  budget_usage: { work_units: '0', logical_draws: '0', raw_rng_calls: '0' },
  trace_usage: { entries: '0' },
}))).rollProfile(initial, '{}', []);
assert.deepEqual(emptyBatchResult.sampling.raw_values, []);
assert.deepEqual(emptyBatchResult.sampling.traces, []);
assert.equal(emptyBatchResult.sampling.trace_usage.entries, 0n);
const atCapProfileResult = await (await engineWithProfileResponse(profileCounterResult(
  emptyTraceProfileSampling('0', '0', '1000000', '100000'),
  '100000',
))).rollProfile(initial, '{}', []);
assert.equal(atCapProfileResult.sampling.budget_usage.work_units, 1_000_000n);
assert.equal(atCapProfileResult.sampling.budget_usage.raw_rng_calls, 100_000n);
assert.equal(atCapProfileResult.evaluation.work_units, 100_000n);
const oneSidedDieSampling = {
  raw_values: [['1']], traces: [profileCounterTrace(['1'], '1')],
  budget_usage: { work_units: '0', logical_draws: '1', raw_rng_calls: '0' },
  trace_usage: { entries: '4' },
};
const oneSidedDieResult = await (await engineWithProfileResponse(
  profileCounterResult(oneSidedDieSampling),
)).rollProfile(initial, '{}', []);
assert.deepEqual(oneSidedDieResult.sampling.raw_values, [[1n]]);
assert.equal(oneSidedDieResult.sampling.budget_usage.logical_draws, 1n);
assert.equal(oneSidedDieResult.sampling.budget_usage.raw_rng_calls, 0n);
assert.equal(oneSidedDieResult.sampling.trace_usage.entries, 4n);
const assertProfileFixtureRejected = async (sampling, message) => {
  const fixtureEngine = await engineWithProfileResponse(profileCounterResult(sampling));
  assert.throws(() => fixtureEngine.rollProfile(initial, '{}', []), message);
};
await assertProfileFixtureRejected(
  emptyTraceProfileSampling('257', '4097'),
  /profile logical draw usage exceeds the web draw limit/,
);
await assertProfileFixtureRejected(
  emptyTraceProfileSampling('0', '4097'),
  /profile sampling\.trace_usage\.entries exceeds its supported range/,
);
await assertProfileFixtureRejected(
  emptyTraceProfileSampling('0', '0', '1000001'),
  /profile sampling\.budget_usage\.work_units exceeds its supported range/,
);
await assertProfileFixtureRejected(
  emptyTraceProfileSampling('0', '0', '0', '100001'),
  /profile sampling\.budget_usage\.raw_rng_calls exceeds its supported range/,
);
await assertProfileFixtureRejected(
  emptyTraceProfileSampling('1'),
  /profile logical draw usage differs from retained raw values/,
);
await assertProfileFixtureRejected(
  emptyTraceProfileSampling('0', '1'),
  /profile trace usage differs from retained trace entries/,
);
const cumulativeProfileSampling = {
  raw_values: [[], ['3']],
  traces: [profileCounterTrace([]), profileCounterTrace(['3'])],
  budget_usage: { work_units: '0', logical_draws: '1', raw_rng_calls: '2' },
  trace_usage: { entries: '6' },
};
const cumulativeProfileResult = await (await engineWithProfileResponse(
  profileCounterResult(cumulativeProfileSampling),
)).rollProfile(initial, '{}', []);
assert.deepEqual(cumulativeProfileResult.sampling.raw_values, [[], [3n]]);
assert.equal(cumulativeProfileResult.sampling.budget_usage.logical_draws, 1n);
assert.equal(cumulativeProfileResult.sampling.budget_usage.raw_rng_calls, 2n);
assert.equal(cumulativeProfileResult.sampling.trace_usage.entries, 6n);
assert.deepEqual(cumulativeProfileResult.sampling.traces.map((trace) => trace.entries.length), [2, 4]);
const overCapEvaluationEngine = await engineWithProfileResponse({
  evaluation: profileCounterEvaluation('100001'),
});
assert.throws(
  () => overCapEvaluationEngine.evaluateProfile('{}', [], []),
  /profile evaluation\.work_units exceeds its supported range/,
);
const atCapEvaluationEngine = await engineWithProfileResponse({
  evaluation: profileCounterEvaluation('100000'),
});
assert.equal(atCapEvaluationEngine.evaluateProfile('{}', [], []).evaluation.work_units, 100_000n);
const manualProfile = engine.evaluateProfile(
  nativeProfileJson,
  profileInput,
  profileRoll.sampling.raw_values,
);
assert.deepEqual(manualProfile.evaluation, profileRoll.evaluation);
assert.deepEqual(Object.keys(manualProfile), ['evaluation']);
// A full-u64 face count stays exact inside the primitive native definition text.
const fullU64ProfileJson = nativeProfileJson.replace(
  '"sides": 6',
  '"sides": 18446744073709551615',
);
const fullU64ProfileRoll = engine.rollProfile(initial, fullU64ProfileJson, profileInput);
assert.equal(
  fullU64ProfileRoll.sampling.traces[0].entries.find((entry) => 'pool' in entry)
    .pool.face_kind.standard.sides,
  '18446744073709551615',
);
const profileContinuation = engine.rollProfile(profileRoll.snapshot, nativeProfileJson, profileInput);
const repeatedProfileContinuation = engine.rollProfile(profileRoll.snapshot, nativeProfileJson, profileInput);
assert.deepEqual(profileContinuation, repeatedProfileContinuation);
assert.equal(profileContinuation.snapshot.word_position, 12n);
assert.ok(profileContinuation.snapshot.word_position > profileRoll.snapshot.word_position);
assert.throws(
  () => engine.evaluateProfile(nativeProfileJson, [{ boolean: true }], [[], []]),
  (error) => error instanceof FourFaamWasmError && error.code === 'invalid_inputs',
);
assert.throws(() => engine.evaluateProfile(nativeProfileJson, [{ integer: 1 }], [[], []]), TypeError);
assert.throws(() => engine.evaluateProfile(nativeProfileJson, [{ integer: 1n, boolean: false }], [[], []]), TypeError);
assert.throws(() => engine.evaluateProfile(nativeProfileJson, [{ unknown: true }], [[], []]), TypeError);
assert.throws(() => engine.evaluateProfile(nativeProfileJson, new Array(1), [[], []]), TypeError);
assert.throws(
  () => engine.evaluateProfile(nativeProfileJson, Array.from({ length: 65 }, () => ({ integer: 1n })), []),
  (error) => error instanceof FourFaamWasmError && error.code === 'resource_limit_exceeded',
);
assert.throws(
  () => engine.evaluateProfile(nativeProfileJson, [{ integer_list: Array(257).fill(1n) }], []),
  (error) => error instanceof FourFaamWasmError && error.code === 'resource_limit_exceeded',
);
assert.throws(
  () => engine.evaluateProfile(nativeProfileJson, profileInput, Array.from({ length: 33 }, () => [])),
  (error) => error instanceof FourFaamWasmError && error.code === 'resource_limit_exceeded',
);
assert.throws(
  () => engine.evaluateProfile(nativeProfileJson, profileInput, [Array(257).fill(1n)]),
  (error) => error instanceof FourFaamWasmError && error.code === 'resource_limit_exceeded',
);
const exactProfileLimit = nativeProfileJson + ' '.repeat(32_768 - encoder.encode(nativeProfileJson).byteLength);
assert.equal(encoder.encode(exactProfileLimit).byteLength, 32_768);
assert.deepEqual(
  engine.evaluateProfile(exactProfileLimit, profileInput, profileRoll.sampling.raw_values),
  manualProfile,
);
function assertProfileLimit(operation) {
  assert.throws(operation, (error) =>
    error instanceof FourFaamWasmError && error.code === 'resource_limit_exceeded');
}
assertProfileLimit(() => engine.evaluateProfile('x'.repeat(32_769), profileInput, [[], []]));
const multibyteOversizedProfile = '💩'.repeat(8_193);
assert.ok(multibyteOversizedProfile.length < 32_768);
assert.ok(encoder.encode(multibyteOversizedProfile).byteLength > 32_768);
assertProfileLimit(() => engine.evaluateProfile(multibyteOversizedProfile, profileInput, [[], []]));

// FDN's flat trace keeps every integer as a decimal string, including wide
// standard-die bounds and sample values. The actual typed result remains bigint.
function assertNoJsonNumbers(value) {
  if (typeof value === 'number') assert.fail('lossless FDN trace contains a JSON Number');
  if (Array.isArray(value)) {
    value.forEach(assertNoJsonNumbers);
  } else if (value !== null && typeof value === 'object') {
    Object.values(value).forEach(assertNoJsonNumbers);
  }
}
const maxU64 = '18446744073709551615';
const wideTraceRoll = engine.rollExpression(initial, `d${maxU64}`);
assertNoJsonNumbers(wideTraceRoll.trace);
assert.equal(
  wideTraceRoll.trace.entries.find((entry) => 'pool' in entry).pool.face_kind.standard.sides,
  maxU64,
);
const wideSample = wideTraceRoll.trace.entries.find((entry) => 'sample' in entry).sample;
assert.equal(wideSample.sampled_value, '7686257455104398656');
const wideAstJson = engine.parseExpression(`d${maxU64}`);
assert.ok(wideAstJson.includes('"sides":18446744073709551615'));
assert.ok(!wideAstJson.includes('"sides":"18446744073709551615"'));
engine.validateExpressionAst(wideAstJson);
assert.deepEqual(engine.rollExpressionAst(initial, wideAstJson), wideTraceRoll);
const orderedCustomSource = '4d[3,1,3]';
const orderedCustomAst = engine.parseExpression(orderedCustomSource);
assert.match(
  orderedCustomAst,
  /"position":0,"value":"3".*"position":1,"value":"1".*"position":2,"value":"3"/,
  'repeated custom faces retain their native order',
);
assert.deepEqual(
  engine.rollExpressionAst(initial, orderedCustomAst),
  engine.rollExpression(initial, orderedCustomSource),
);

const wideDescription = engine.describeExpressionAst(wideAstJson);
assert.equal(wideDescription.fdn_version, 1);
assert.equal(wideDescription.nodes[0].kind, 'dice_pool');
assert.equal(wideDescription.nodes[0].data.dice_pool.faces.standard.sides, maxU64);
assert.deepEqual(wideDescription.measurements, {
  structural_nodes: 1n,
  scalar_depth: 1n,
  minimum_logical_draws: 1n,
  minimum_raw_rng_calls: 1n,
  maximum_logical_draws: 1n,
});
assert.ok(Object.values(wideDescription.measurements).every((value) => typeof value === 'bigint'));
const unboundedDescription = engine.describeExpressionAst(engine.parseExpression('1d6!'));
assert.equal(unboundedDescription.measurements.maximum_logical_draws, null);
const unaryDescription = engine.describeExpressionAst(engine.parseExpression('-(1)'));
assert.equal(unaryDescription.nodes[1].kind, 'unary');
assert.deepEqual(unaryDescription.nodes[1].data, {
  unary: { operator: 'minus', operand: '0' },
});
assert.equal(unaryDescription.nodes[1].children[0].node, 0);
const binaryDescription = engine.describeExpressionAst(engine.parseExpression('10-3'));
assert.equal(binaryDescription.nodes[2].kind, 'binary');
assert.deepEqual(binaryDescription.nodes[2].data, {
  binary: { operator: 'subtract', left: '0', right: '1' },
});
assert.equal(binaryDescription.nodes[2].children[1].role, 'binary_right');
const functionDescription = engine.describeExpressionAst(
  engine.parseExpression('min(3, clamp(2, 1, 4))'),
);
assert.deepEqual(functionDescription.nodes[5].data, { function_call: { function: 'min' } });
assert.deepEqual(functionDescription.nodes[5].details, [
  { argument: { owner: '5', position: '0', child: '0' } },
  { argument: { owner: '5', position: '1', child: '4' } },
]);
const customDescription = engine.describeExpressionAst(orderedCustomAst);
assert.deepEqual(
  customDescription.nodes[0].details.map((detail) => detail.custom_face.value),
  ['3', '1', '3'],
);
assert.deepEqual(
  customDescription.nodes[0].details.map((detail) => detail.custom_face.position),
  ['0', '1', '2'],
);
const vocabulary = engine.expressionVocabulary();
const explosionVocabulary = vocabulary.entries.find((entry) => entry.token === '!');
assert.equal(explosionVocabulary.category, 'explosion');
assert.deepEqual(explosionVocabulary.operands, ['condition', 'unsigned_integer']);
assert.deepEqual(explosionVocabulary.operand_cardinalities, ['optional', 'optional']);
assert.equal(explosionVocabulary.min_arity, 0);
assert.equal(explosionVocabulary.max_arity, 2);
assert.deepEqual(explosionVocabulary.aliases, [
  '!N means explode on equality with N',
  '!!=N means explode on not-equal N',
]);
const faceListVocabulary = vocabulary.entries.find((entry) => entry.token === '[');
assert.deepEqual(faceListVocabulary.operands, ['signed_integer']);
assert.deepEqual(faceListVocabulary.operand_cardinalities, ['one_or_more']);
assert.equal(faceListVocabulary.min_arity, 1);
assert.equal(faceListVocabulary.max_arity, null);
assert.equal(engine.describeExpressionAst(engine.parseExpression('1')).nodes[0].data.integer.value, '1');
assert.ok(BigInt(wideSample.sampled_value) > BigInt(Number.MAX_SAFE_INTEGER));
assert.equal(wideTraceRoll.value.numerator, 7_686_257_455_104_398_656n);

// P08-D 4Faam6 uses the same standard seed vector and validates manual versus
// sampled diagnostics, independent table indexing, and exact i128 values.
const fourfaam6Configuration = {
  target_difficulty: 14n,
  modifiers: [],
  advantage_sources: [],
  independent_shifts: [],
  natural_criticals_enabled: true,
  combined_shift_limit: null,
};
const fourfaam6Faces = [3, 2, 2, 5];
const i128Max = (1n << 127n) - 1n;
const i128Min = -(1n << 127n);
const fourfaam6Percentages = {
  direct: Array.from({ length: 8 }, (_, index) => i128Max - BigInt(index)),
  saving_throw: Array.from({ length: 8 }, (_, index) => i128Min + BigInt(index)),
};
const fourfaam6Manual = engine.resolveFourFaam6(
  fourfaam6Faces,
  fourfaam6Configuration,
  fourfaam6Percentages,
);
assert.equal(Object.hasOwn(fourfaam6Manual, 'snapshot'), false);
assert.equal(fourfaam6Manual.details.sampling, null);
assert.deepEqual(fourfaam6Manual.details.faces, {
  gold: '3', white: '2', black: '2', red: '5',
});
assert.equal(fourfaam6Manual.details.raw_total, '12');
assert.equal(fourfaam6Manual.details.tier_index, String(fourfaam6Manual.tierIndex));
assertNoJsonNumbers(fourfaam6Manual.details);
assert.equal(
  fourfaam6Manual.directPercentage,
  fourfaam6Percentages.direct[fourfaam6Manual.tierIndex],
);
assert.equal(
  fourfaam6Manual.savingThrowPercentage,
  fourfaam6Percentages.saving_throw[fourfaam6Manual.tierIndex],
);
assert.ok(fourfaam6Manual.directPercentage > BigInt(Number.MAX_SAFE_INTEGER));
assert.ok(fourfaam6Manual.savingThrowPercentage < -BigInt(Number.MAX_SAFE_INTEGER));
const fourfaam6Defaults = engine.resolveFourFaam6(fourfaam6Faces, fourfaam6Configuration);
assert.equal(fourfaam6Defaults.tierIndex, fourfaam6Manual.tierIndex);
assert.equal(fourfaam6Defaults.directPercentage, 75n);
assert.equal(fourfaam6Defaults.savingThrowPercentage, 90n);
const fourfaam6Roll = engine.rollFourFaam6(
  initial,
  fourfaam6Configuration,
  fourfaam6Percentages,
);
assert.equal(fourfaam6Roll.tierNumber, fourfaam6Manual.tierNumber);
assert.equal(fourfaam6Roll.tierIndex, fourfaam6Manual.tierIndex);
assert.equal(fourfaam6Roll.directPercentage, fourfaam6Manual.directPercentage);
assert.equal(fourfaam6Roll.savingThrowPercentage, fourfaam6Manual.savingThrowPercentage);
assert.deepEqual(fourfaam6Roll.details.sampling.raw_values, ['3', '2', '2', '5']);
assert.equal(fourfaam6Roll.details.sampling.budget_usage.logical_draws, '4');
assert.equal(fourfaam6Roll.details.sampling.trace_usage.entries, '10');
assert.equal(fourfaam6Roll.snapshot.word_position, 8n);
assertNoJsonNumbers(fourfaam6Roll.details);
const fourfaam6Continuation = engine.rollDice(fourfaam6Roll.snapshot, 2n, 6n);
assert.deepEqual(fourfaam6Continuation.values, [2n, 6n]);
assert.equal(fourfaam6Continuation.snapshot.word_position, 12n);
assert.throws(
  () => engine.resolveFourFaam6([3, 0, 2, 5], fourfaam6Configuration),
  RangeError,
);
assert.throws(
  () => engine.resolveFourFaam6(fourfaam6Faces, fourfaam6Configuration, null),
  TypeError,
);
assert.throws(
  () => engine.rollFourFaam6(initial, {
    ...fourfaam6Configuration,
    target_difficulty: 14,
  }),
  TypeError,
);

// Match the exact JSON-safe output summary checked by browser-smoke.html.
const nodeOutput = {
  ok: true,
  abiVersion: engine.abiVersion,
  exactRounding: exactRounding.toString(),
  tieRounding: tieRounding.toString(),
  diceValues: first.values.map(String),
  diceTotal: first.total.toString(),
  diceWordPosition: first.snapshot.word_position.toString(),
  continuationValues: continuation.values.map(String),
  continuationTotal: continuation.total.toString(),
  continuationWordPosition: continuation.snapshot.word_position.toString(),
  fdnValue: `${fdn.value.numerator}/${fdn.value.denominator}`,
  fdnSamples,
  fdnWordPosition: fdn.snapshot.word_position.toString(),
  fdnContinuationSamples: fdnContinuation.trace.entries
    .filter((entry) => 'sample' in entry)
    .map((entry) => entry.sample.sampled_value),
  fdnContinuationWordPosition: fdnContinuation.snapshot.word_position.toString(),
  wideSides: wideTraceRoll.trace.entries.find((entry) => 'pool' in entry)
    .pool.face_kind.standard.sides,
  wideSampledValue: wideSample.sampled_value,
  fourfaam6Tier: fourfaam6Manual.tierNumber,
  fourfaam6TierIndex: fourfaam6Manual.tierIndex,
  fourfaam6DirectPercentage: fourfaam6Manual.directPercentage.toString(),
  fourfaam6SavingThrowPercentage: fourfaam6Manual.savingThrowPercentage.toString(),
  fourfaam6ManualSamplingNull: fourfaam6Manual.details.sampling === null,
  fourfaam6RawValues: fourfaam6Roll.details.sampling.raw_values,
  fourfaam6TraceEntries: fourfaam6Roll.details.sampling.trace_usage.entries,
  fourfaam6WordPosition: fourfaam6Roll.snapshot.word_position.toString(),
  fourfaam6ContinuationValues: fourfaam6Continuation.values.map(String),
  fourfaam6ContinuationWordPosition: fourfaam6Continuation.snapshot.word_position.toString(),
};
assert.deepEqual(nodeOutput, {
  ok: true,
  abiVersion: 1,
  exactRounding: '9007199254740993',
  tieRounding: '-3',
  diceValues: ['3', '2', '2', '5'],
  diceTotal: '12',
  diceWordPosition: '8',
  continuationValues: ['2', '6'],
  continuationTotal: '8',
  continuationWordPosition: '12',
  fdnValue: '43/3',
  fdnSamples: ['3', '2', '2', '5', '2', '6'],
  fdnWordPosition: '12',
  fdnContinuationSamples: ['4', '6'],
  fdnContinuationWordPosition: '16',
  wideSides: '18446744073709551615',
  wideSampledValue: '7686257455104398656',
  fourfaam6Tier: 4,
  fourfaam6TierIndex: 3,
  fourfaam6DirectPercentage: '170141183460469231731687303715884105724',
  fourfaam6SavingThrowPercentage: '-170141183460469231731687303715884105725',
  fourfaam6ManualSamplingNull: true,
  fourfaam6RawValues: ['3', '2', '2', '5'],
  fourfaam6TraceEntries: '10',
  fourfaam6WordPosition: '8',
  fourfaam6ContinuationValues: ['2', '6'],
  fourfaam6ContinuationWordPosition: '12',
});

// A source diagnostic's half-open span is measured in UTF-8 bytes, not UTF-16
// code units. A failed operation returns no snapshot; retrying the original
// explicit state deterministically reproduces the golden result.
const initialPortableJson = JSON.stringify(toPortableSnapshot(initial));
assert.throws(
  () => engine.rollExpression(initial, '1 + 💩'),
  (error) => {
    assert.ok(error instanceof FourFaamWasmError);
    assert.equal(error.code, 'invalid_expression');
    assert.deepEqual(error.span, { start_byte: 4, end_byte: 8 });
    assert.ok(!error.message.includes('💩'));
    return true;
  },
);
assert.equal(initial.word_position, 0n);
assert.equal(JSON.stringify(toPortableSnapshot(initial)), initialPortableJson);
assert.deepEqual(engine.rollExpression(initial, fdnSource), fdn);

function assertHostSourceLimit(operation) {
  assert.throws(operation, (error) => {
    assert.ok(error instanceof FourFaamWasmError);
    assert.equal(error.code, 'resource_limit_exceeded');
    assert.ok(!Object.hasOwn(error, 'span'));
    return true;
  });
}
const oversizedAsciiSource = '1'.repeat(inputCapacity + 1);
const oversizedMultibyteSource = '💩'.repeat(1_025);
assert.ok(oversizedAsciiSource.length > inputCapacity);
assert.ok(oversizedMultibyteSource.length < 4_096);
assert.ok(encoder.encode(oversizedMultibyteSource).byteLength > 4_096);
for (const oversizedSource of [oversizedAsciiSource, oversizedMultibyteSource]) {
  assertHostSourceLimit(() => engine.formatExpression(oversizedSource));
  assertHostSourceLimit(() => engine.parseExpression(oversizedSource));
  assertHostSourceLimit(() => engine.rollExpression(initial, oversizedSource));
}
assert.throws(() => engine.formatExpression(new String('1')), TypeError);
assert.throws(() => engine.parseExpression(new String('1')), TypeError);
assert.throws(() => engine.rollExpression(initial, 1), TypeError);
assert.equal(JSON.stringify(toPortableSnapshot(initial)), initialPortableJson);

const assertAstLimit = (operation) => {
  assert.throws(operation, (error) =>
    error instanceof FourFaamWasmError && error.code === 'resource_limit_exceeded');
};
for (const operation of [
  () => engine.validateExpressionAst('x'.repeat(32_769)),
  () => engine.describeExpressionAst('x'.repeat(32_769)),
  () => engine.rollExpressionAst(initial, 'x'.repeat(32_769)),
]) {
  assertAstLimit(operation);
}
const multibyteOversizedAst = '💩'.repeat(8_193);
assert.ok(multibyteOversizedAst.length < 32_768);
assert.ok(encoder.encode(multibyteOversizedAst).byteLength > 32_768);
for (const operation of [
  () => engine.validateExpressionAst(multibyteOversizedAst),
  () => engine.rollExpressionAst(initial, multibyteOversizedAst),
]) {
  assertAstLimit(operation);
}
const transportOversizedAst = '"'.repeat(32_768);
assertAstLimit(() => engine.validateExpressionAst(transportOversizedAst));
assertAstLimit(() => engine.parseExpression('1+'.repeat(511) + '1'));
assert.throws(
  () => engine.validateExpressionAst(new String('{}')),
  TypeError,
);
for (const operation of [
  () => engine.validateExpressionAst('{}'),
  () => engine.describeExpressionAst('{}'),
  () => engine.rollExpressionAst(initial, '{}'),
]) {
  assert.throws(operation, (error) =>
    error instanceof FourFaamWasmError && error.code === 'invalid_expression');
}
assert.equal(JSON.stringify(toPortableSnapshot(initial)), initialPortableJson);
const astAtLimitBase = engine.parseExpression('1');
const astAtLimit = astAtLimitBase + ' '.repeat(32_768 - encoder.encode(astAtLimitBase).byteLength);
assert.equal(encoder.encode(astAtLimit).byteLength, 32_768);
engine.validateExpressionAst(astAtLimit);
const oversizedAstOutputEngine = await engineWithProfileResponse({ ast_json: 'x'.repeat(32_769) });
assertAstLimit(() => oversizedAstOutputEngine.parseExpression('1'));

const exactSourceLimit = `1${' '.repeat(4_095)}`;
assert.equal(encoder.encode(exactSourceLimit).byteLength, 4_096);
assert.equal(engine.formatExpression(exactSourceLimit), '1');
assert.equal(engine.parseExpression(exactSourceLimit), engine.parseExpression('1'));
const exactSourceLimitRoll = engine.rollExpression(initial, exactSourceLimit);
assert.deepEqual(exactSourceLimitRoll.value, { numerator: 1n, denominator: 1n });
assert.equal(exactSourceLimitRoll.snapshot.word_position, 0n);
assert.equal(JSON.stringify(toPortableSnapshot(initial)), initialPortableJson);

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
console.log('PASS bare WASM ABI v1, dice/FDN goldens, trace precision, continuation, failures, limits');
