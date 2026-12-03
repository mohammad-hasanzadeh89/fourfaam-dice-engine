const ABI_VERSION = 1;
const MAX_INPUT_BYTES = 65_536;
const MAX_LOGICAL_DRAWS = 1_024n;
const I128_MIN = -(1n << 127n);
const I128_MAX = (1n << 127n) - 1n;
const U64_MAX = (1n << 64n) - 1n;
const U128_MAX = (1n << 128n) - 1n;
const SNAPSHOT_POSITION_LIMIT = 1n << 68n;
const MODE_TO_WIRE = Object.freeze({
  down: 'Down',
  up: 'Up',
  half_down: 'HalfDown',
  half_up: 'HalfUp',
});
const CONVENTION_TO_WIRE = Object.freeze({
  directional: 'Directional',
  magnitude: 'Magnitude',
});
const SNAPSHOT_KEYS = [
  'schema_version',
  'rng_version',
  'sampling_version',
  'seed',
  'stream',
  'word_position',
];

/** An error returned by the versioned WASM transport. */
export class FourFaamWasmError extends Error {
  constructor(code, message) {
    super(message);
    this.name = 'FourFaamWasmError';
    this.code = code;
  }
}

function requireObject(value, label) {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) {
    throw new TypeError(`${label} must be an object`);
  }
  return value;
}

function rejectUnknownKeys(value, allowed, label) {
  for (const key of Object.keys(value)) {
    if (!allowed.includes(key)) {
      throw new TypeError(`${label} contains unknown field ${key}`);
    }
  }
}

function assertExactKeys(value, expected, label) {
  rejectUnknownKeys(value, expected, label);
  for (const key of expected) {
    if (!Object.hasOwn(value, key)) {
      throw new Error(`${label} is missing field ${key}`);
    }
  }
}

function requireBigInt(value, label, min, max) {
  if (typeof value !== 'bigint') {
    throw new TypeError(`${label} must be a bigint`);
  }
  if (value < min || value > max) {
    throw new RangeError(`${label} is outside the supported integer range`);
  }
  return value.toString(10);
}

function parseCanonicalUnsigned(value, label, max) {
  if (typeof value !== 'string' || !/^(?:0|[1-9][0-9]*)$/.test(value)) {
    throw new Error(`${label} is not a canonical unsigned decimal string`);
  }
  const parsed = BigInt(value);
  if (parsed > max) {
    throw new Error(`${label} exceeds its supported range`);
  }
  return parsed;
}

function responseError(response) {
  try {
    assertExactKeys(response, ['abi_version', 'ok', 'error'], 'WASM error response');
    const error = requireObject(response.error, 'WASM error');
    assertExactKeys(error, ['code', 'message'], 'WASM error');
    if (
      response.abi_version !== ABI_VERSION ||
      response.ok !== false ||
      typeof error.code !== 'string' ||
      typeof error.message !== 'string'
    ) {
      throw new Error('invalid error fields');
    }
    throw new FourFaamWasmError(error.code, error.message);
  } catch (error) {
    if (error instanceof FourFaamWasmError) throw error;
    throw new Error('WASM returned an invalid version 1 error response');
  }
}

function checkedRegion(pointer, capacity, memoryBytes, label) {
  if (
    !Number.isInteger(pointer) ||
    !Number.isInteger(capacity) ||
    pointer < 0 ||
    capacity <= 0 ||
    pointer + capacity > memoryBytes
  ) {
    throw new Error(`WASM ${label} buffer is outside linear memory`);
  }
  return [pointer, pointer + capacity];
}

function checkExports(exports) {
  const requiredFunctions = [
    'fourfaam_wasm_abi_version',
    'fourfaam_wasm_input_ptr',
    'fourfaam_wasm_input_capacity',
    'fourfaam_wasm_output_ptr',
    'fourfaam_wasm_output_capacity',
    'fourfaam_wasm_response_len',
    'fourfaam_wasm_execute',
  ];
  if (!(exports.memory instanceof WebAssembly.Memory)) {
    throw new Error('WASM module must export linear memory');
  }
  for (const name of requiredFunctions) {
    if (typeof exports[name] !== 'function') {
      throw new Error(`WASM module is missing export ${name}`);
    }
  }
  if (exports.fourfaam_wasm_abi_version() !== ABI_VERSION) {
    throw new Error('WASM ABI version is unsupported');
  }
  const inputCapacity = exports.fourfaam_wasm_input_capacity();
  const outputCapacity = exports.fourfaam_wasm_output_capacity();
  if (inputCapacity !== MAX_INPUT_BYTES || outputCapacity !== MAX_INPUT_BYTES) {
    throw new Error('WASM transport buffer capacities do not match ABI version 1');
  }
  return { inputCapacity, outputCapacity };
}

function snapshotInputToWire(value) {
  const snapshot = requireObject(value, 'snapshot');
  rejectUnknownKeys(snapshot, SNAPSHOT_KEYS, 'snapshot');
  for (const key of SNAPSHOT_KEYS) {
    if (!Object.hasOwn(snapshot, key)) {
      throw new TypeError(`snapshot is missing field ${key}`);
    }
  }

  const version = (field) => {
    const current = snapshot[field];
    if (!Number.isInteger(current) || current < 0 || current > 0xffff) {
      throw new RangeError(`snapshot.${field} must be an unsigned 16-bit integer`);
    }
    return current;
  };
  const seedValue = snapshot.seed;
  let seed;
  if (seedValue instanceof Uint8Array) {
    if (seedValue.byteLength !== 32) {
      throw new RangeError('snapshot.seed must contain exactly 32 bytes');
    }
    seed = Array.from(seedValue);
  } else if (Array.isArray(seedValue)) {
    if (
      seedValue.length !== 32 ||
      seedValue.some((byte) => !Number.isInteger(byte) || byte < 0 || byte > 0xff)
    ) {
      throw new RangeError('snapshot.seed must contain exactly 32 unsigned byte values');
    }
    seed = seedValue.slice();
  } else {
    throw new TypeError('snapshot.seed must be a Uint8Array or a 32-byte array');
  }

  const wideField = (field, max) => {
    const current = snapshot[field];
    if (typeof current === 'bigint') {
      return requireBigInt(current, `snapshot.${field}`, 0n, max);
    }
    // Canonical strings are accepted to import an unchanged Phase 7 JSON snapshot.
    parseCanonicalUnsigned(current, `snapshot.${field}`, max);
    return current;
  };
  const stream = wideField('stream', U64_MAX);
  const wordPosition = wideField('word_position', U128_MAX);
  return {
    schema_version: version('schema_version'),
    rng_version: version('rng_version'),
    sampling_version: version('sampling_version'),
    seed,
    stream,
    word_position: wordPosition,
  };
}

function typedSnapshotFromWire(value) {
  const snapshot = requireObject(value, 'WASM snapshot');
  assertExactKeys(snapshot, SNAPSHOT_KEYS, 'WASM snapshot');
  const seed = snapshot.seed;
  if (
    !Array.isArray(seed) ||
    seed.length !== 32 ||
    seed.some((byte) => !Number.isInteger(byte) || byte < 0 || byte > 0xff)
  ) {
    throw new Error('WASM returned an invalid 32-byte snapshot seed');
  }
  for (const field of ['schema_version', 'rng_version', 'sampling_version']) {
    if (!Number.isInteger(snapshot[field]) || snapshot[field] < 0 || snapshot[field] > 0xffff) {
      throw new Error(`WASM returned an invalid snapshot ${field}`);
    }
  }
  const stream = parseCanonicalUnsigned(snapshot.stream, 'snapshot.stream', U64_MAX);
  const wordPosition = parseCanonicalUnsigned(
    snapshot.word_position,
    'snapshot.word_position',
    U128_MAX,
  );
  if (wordPosition >= SNAPSHOT_POSITION_LIMIT) {
    throw new Error('WASM returned an invalid ChaCha8 word position');
  }
  return {
    schema_version: snapshot.schema_version,
    rng_version: snapshot.rng_version,
    sampling_version: snapshot.sampling_version,
    seed: Uint8Array.from(seed),
    stream,
    word_position: wordPosition,
  };
}

function requireSuccess(response) {
  const value = requireObject(response, 'WASM response');
  if (value.abi_version !== ABI_VERSION) {
    throw new Error('WASM returned an invalid response envelope');
  }
  if (value.ok === false) responseError(value);
  if (value.ok !== true) throw new Error('WASM returned an invalid response envelope');
  assertExactKeys(value, ['abi_version', 'ok', 'result'], 'WASM success response');
  return value.result;
}

function portableSnapshotResponse(result) {
  const body = requireObject(result, 'WASM snapshot result');
  assertExactKeys(body, ['snapshot'], 'WASM snapshot result');
  return typedSnapshotFromWire(body.snapshot);
}

function rollResponse(result, count, sides) {
  const body = requireObject(result, 'WASM dice result');
  assertExactKeys(body, ['values', 'total', 'snapshot', 'usage'], 'WASM dice result');
  if (!Array.isArray(body.values) || body.values.length !== Number(count)) {
    throw new Error('WASM returned an invalid dice value list');
  }
  const values = body.values.map((value) => {
    const parsed = parseCanonicalUnsigned(value, 'dice value', U64_MAX);
    if (parsed === 0n || parsed > sides) throw new Error('WASM returned a die value outside its sides');
    return parsed;
  });
  const total = parseCanonicalUnsigned(body.total, 'dice total', U128_MAX);
  const calculatedTotal = values.reduce((sum, value) => sum + value, 0n);
  if (calculatedTotal !== total) throw new Error('WASM returned an inconsistent exact dice total');

  const snapshot = typedSnapshotFromWire(body.snapshot);
  const usageValue = requireObject(body.usage, 'WASM budget usage');
  const usageKeys = ['work_units', 'logical_draws', 'raw_rng_calls'];
  assertExactKeys(usageValue, usageKeys, 'WASM budget usage');
  const usage = Object.fromEntries(
    usageKeys.map((key) => [key, parseCanonicalUnsigned(usageValue[key], `usage.${key}`, U64_MAX)]),
  );
  if (usage.logical_draws !== count) throw new Error('WASM returned inconsistent logical draw usage');
  return Object.freeze({ values: Object.freeze(values), total, snapshot, usage: Object.freeze(usage) });
}

/**
 * Instantiate the host-neutral bare-WASM artifact from bytes or a compiled
 * module. Browser and Node.js callers use the same WebAssembly API and file.
 */
export async function createFourFaamDiceEngine(source) {
  let module;
  let instance;
  if (source instanceof WebAssembly.Module) {
    module = source;
    if (WebAssembly.Module.imports(module).length !== 0) {
      throw new Error('WASM module imports are not supported by the deterministic ABI');
    }
    instance = await WebAssembly.instantiate(module, {});
  } else {
    if (!(source instanceof ArrayBuffer) && !(source instanceof Uint8Array)) {
      throw new TypeError('source must be an ArrayBuffer, Uint8Array, or WebAssembly.Module');
    }
    const result = await WebAssembly.instantiate(source, {});
    module = result.module;
    instance = result.instance;
    if (WebAssembly.Module.imports(module).length !== 0) {
      throw new Error('WASM module imports are not supported by the deterministic ABI');
    }
  }
  const exports = instance.exports;
  const { inputCapacity, outputCapacity } = checkExports(exports);
  const encoder = new TextEncoder();
  const decoder = new TextDecoder('utf-8', { fatal: true });

  function request(input) {
    const bytes = encoder.encode(JSON.stringify(input));
    if (bytes.byteLength > inputCapacity) {
      throw new RangeError('encoded WASM request exceeds the fixed input buffer');
    }

    const inputPointer = exports.fourfaam_wasm_input_ptr();
    const outputPointer = exports.fourfaam_wasm_output_ptr();
    const memoryBefore = exports.memory.buffer;
    const inputRegion = checkedRegion(inputPointer, inputCapacity, memoryBefore.byteLength, 'input');
    const outputRegion = checkedRegion(outputPointer, outputCapacity, memoryBefore.byteLength, 'output');
    if (inputRegion[0] < outputRegion[1] && outputRegion[0] < inputRegion[1]) {
      throw new Error('WASM request and response buffers overlap');
    }
    new Uint8Array(memoryBefore, inputPointer, bytes.byteLength).set(bytes);

    const status = exports.fourfaam_wasm_execute(bytes.byteLength);
    if (status !== 0) {
      throw new Error(`WASM request execution failed with transport status ${status}`);
    }
    const responseLength = exports.fourfaam_wasm_response_len();
    const memoryAfter = exports.memory.buffer;
    if (
      !Number.isInteger(responseLength) ||
      responseLength <= 0 ||
      responseLength > outputCapacity
    ) {
      throw new Error('WASM response length is invalid');
    }
    checkedRegion(outputPointer, responseLength, memoryAfter.byteLength, 'response');
    let decoded;
    try {
      decoded = JSON.parse(decoder.decode(new Uint8Array(memoryAfter, outputPointer, responseLength)));
    } catch {
      throw new Error('WASM response is not valid UTF-8 JSON');
    }
    return requireSuccess(decoded);
  }

  return Object.freeze({
    abiVersion: ABI_VERSION,
    roundExact(value, config = {}) {
      requireObject(value, 'value');
      rejectUnknownKeys(value, ['numerator', 'denominator'], 'value');
      const numerator = requireBigInt(value.numerator, 'numerator', I128_MIN, I128_MAX);
      const denominator = requireBigInt(value.denominator, 'denominator', 1n, U128_MAX);

      requireObject(config, 'config');
      rejectUnknownKeys(config, ['mode', 'convention', 'minimumMagnitude'], 'config');
      const mode = config.mode ?? 'half_up';
      const convention = config.convention ?? 'magnitude';
      const wireMode = Object.hasOwn(MODE_TO_WIRE, mode) ? MODE_TO_WIRE[mode] : undefined;
      const wireConvention = Object.hasOwn(CONVENTION_TO_WIRE, convention)
        ? CONVENTION_TO_WIRE[convention]
        : undefined;
      if (wireMode === undefined) {
        throw new TypeError('mode must be down, up, half_down, or half_up');
      }
      if (wireConvention === undefined) {
        throw new TypeError('convention must be directional or magnitude');
      }
      let minimumMagnitude = null;
      if (config.minimumMagnitude !== undefined && config.minimumMagnitude !== null) {
        minimumMagnitude = requireBigInt(
          config.minimumMagnitude,
          'minimumMagnitude',
          0n,
          U128_MAX,
        );
      }
      const result = request({
        abi_version: ABI_VERSION,
        op: 'round_exact',
        numerator,
        denominator,
        mode: wireMode,
        convention: wireConvention,
        minimum_magnitude: minimumMagnitude,
      });
      assertExactKeys(result, ['value'], 'WASM exact-rounding result');
      if (
        typeof result.value !== 'string' ||
        !/^(?:0|-[1-9][0-9]*|[1-9][0-9]*)$/.test(result.value)
      ) {
        throw new Error('WASM returned an invalid exact integer result');
      }
      const rounded = BigInt(result.value);
      if (rounded < I128_MIN || rounded > I128_MAX) {
        throw new Error('WASM returned an exact integer outside the i128 range');
      }
      return rounded;
    },
    createSnapshot(seed, stream = 0n) {
      if (!(seed instanceof Uint8Array)) {
        throw new TypeError('seed must be a Uint8Array');
      }
      if (seed.byteLength !== 32) throw new RangeError('seed must contain exactly 32 bytes');
      const streamText = requireBigInt(stream, 'stream', 0n, U64_MAX);
      const result = request({
        abi_version: ABI_VERSION,
        op: 'create_snapshot',
        seed: Array.from(seed),
        stream: streamText,
      });
      return portableSnapshotResponse(result);
    },
    validateSnapshot(snapshot) {
      const wireSnapshot = snapshotInputToWire(snapshot);
      const result = request({
        abi_version: ABI_VERSION,
        op: 'validate_snapshot',
        snapshot: wireSnapshot,
      });
      return portableSnapshotResponse(result);
    },
    rollDice(snapshot, count, sides) {
      const wireSnapshot = snapshotInputToWire(snapshot);
      const countText = requireBigInt(count, 'count', 1n, MAX_LOGICAL_DRAWS);
      const sidesText = requireBigInt(sides, 'sides', 1n, U64_MAX);
      const result = request({
        abi_version: ABI_VERSION,
        op: 'roll_dice',
        snapshot: wireSnapshot,
        count: countText,
        sides: sidesText,
      });
      return rollResponse(result, count, sides);
    },
  });
}

/** Convert a typed or imported portable snapshot to the Phase 7 JSON DTO shape. */
export function toPortableSnapshot(snapshot) {
  const wire = snapshotInputToWire(snapshot);
  return Object.freeze({
    schema_version: wire.schema_version,
    rng_version: wire.rng_version,
    sampling_version: wire.sampling_version,
    seed: Object.freeze(wire.seed.slice()),
    stream: wire.stream,
    word_position: wire.word_position,
  });
}
