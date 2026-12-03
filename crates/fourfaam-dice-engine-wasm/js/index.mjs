const ABI_VERSION = 1;
const MAX_INPUT_BYTES = 65_536;
const I128_MIN = -(1n << 127n);
const I128_MAX = (1n << 127n) - 1n;
const U128_MAX = (1n << 128n) - 1n;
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

function requireBigInt(value, label, min, max) {
  if (typeof value !== 'bigint') {
    throw new TypeError(`${label} must be a bigint`);
  }
  if (value < min || value > max) {
    throw new RangeError(`${label} is outside the supported integer range`);
  }
  return value.toString(10);
}

function responseError(response) {
  if (
    response === null ||
    typeof response !== 'object' ||
    response.abi_version !== ABI_VERSION ||
    response.ok !== false ||
    response.error === null ||
    typeof response.error !== 'object' ||
    typeof response.error.code !== 'string' ||
    typeof response.error.message !== 'string'
  ) {
    throw new Error('WASM returned an invalid version 1 error response');
  }
  throw new FourFaamWasmError(response.error.code, response.error.message);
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
    if (decoded === null || typeof decoded !== 'object' || decoded.abi_version !== ABI_VERSION) {
      throw new Error('WASM returned an invalid response envelope');
    }
    if (decoded.ok !== true) {
      responseError(decoded);
    }
    if (
      decoded.result === null ||
      typeof decoded.result !== 'object' ||
      typeof decoded.result.value !== 'string' ||
      !/^(?:0|-[1-9][0-9]*|[1-9][0-9]*)$/.test(decoded.result.value)
    ) {
      throw new Error('WASM returned an invalid exact integer result');
    }
    return BigInt(decoded.result.value);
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
      const wireMode = MODE_TO_WIRE[mode];
      const wireConvention = CONVENTION_TO_WIRE[convention];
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
      return request({
        abi_version: ABI_VERSION,
        op: 'round_exact',
        numerator,
        denominator,
        mode: wireMode,
        convention: wireConvention,
        minimum_magnitude: minimumMagnitude,
      });
    },
  });
}
