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
assert.ok(BigInt(wideSample.sampled_value) > BigInt(Number.MAX_SAFE_INTEGER));
assert.equal(wideTraceRoll.value.numerator, 7_686_257_455_104_398_656n);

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
  assertHostSourceLimit(() => engine.rollExpression(initial, oversizedSource));
}
assert.throws(() => engine.formatExpression(new String('1')), TypeError);
assert.throws(() => engine.rollExpression(initial, 1), TypeError);
assert.equal(JSON.stringify(toPortableSnapshot(initial)), initialPortableJson);

const exactSourceLimit = `1${' '.repeat(4_095)}`;
assert.equal(encoder.encode(exactSourceLimit).byteLength, 4_096);
assert.equal(engine.formatExpression(exactSourceLimit), '1');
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
