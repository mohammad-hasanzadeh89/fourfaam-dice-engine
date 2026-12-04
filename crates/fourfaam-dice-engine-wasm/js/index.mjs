const ABI_VERSION = 1;
const MAX_INPUT_BYTES = 65_536;
const MAX_LOGICAL_DRAWS = 1_024n;
const MAX_PROBABILITY_FACE_SLOTS = 1_024;
const PROBABILITY_LIMIT_KEYS = Object.freeze([
  'max_distribution_entries',
  'max_intermediate_states',
  'max_elementary_operations',
  'max_numerator_denominator_bits',
  'max_estimated_memory_bytes',
]);
const MAX_FDN_SOURCE_BYTES = 4_096;
const MAX_FDN_LOGICAL_DRAWS = 256n;
const MAX_FDN_TRACE_ENTRIES = 4_096n;
const MAX_PROFILE_JSON_BYTES = 32 * 1024;
const MAX_EXPRESSION_AST_JSON_BYTES = 32 * 1024;
const MAX_PROFILE_INPUTS = 64;
const MAX_PROFILE_BINDINGS = 32;
const MAX_PROFILE_VALUES = 256;
const MAX_PROFILE_OUTPUT_IDS = 8;
const MAX_PROFILE_SAMPLE_WORK_UNITS = 1_000_000n;
const MAX_PROFILE_SAMPLE_RAW_RNG_CALLS = 100_000n;
const MAX_PROFILE_EVALUATION_WORK_UNITS = 100_000n;
const MAX_FOURFAAM6_SOURCE_VALUES = 256;
const I64_MIN = -(1n << 63n);
const I64_MAX = (1n << 63n) - 1n;
const I128_MIN = -(1n << 127n);
const I128_MAX = (1n << 127n) - 1n;
const U64_MAX = (1n << 64n) - 1n;
const U32_MAX = (1n << 32n) - 1n;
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
const FOURFAAM6_TIERS = Object.freeze([
  'critical_failure',
  'negative_failure',
  'neutral_failure',
  'positive_failure',
  'negative_success',
  'neutral_success',
  'positive_success',
  'critical_success',
]);
const FOURFAAM6_ROLES = new Set(['gold', 'white', 'black', 'red']);
const FOURFAAM6_ADVANTAGE_STATES = new Set([
  'double_disadvantage', 'disadvantage', 'normal', 'advantage', 'double_advantage',
]);
const FOURFAAM6_NATURAL_CRITICAL_EVENTS = new Set(['none', 'failure', 'success']);

/** An error returned by the versioned WASM transport. */
export class FourFaamWasmError extends Error {
  constructor(code, message, span = undefined) {
    super(message);
    this.name = 'FourFaamWasmError';
    this.code = code;
    if (span !== undefined) this.span = Object.freeze(span);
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

function preflightFdnSource(source, encoder) {
  if (typeof source !== 'string') throw new TypeError('source must be a string');
  if (source.length > MAX_FDN_SOURCE_BYTES) {
    throw new FourFaamWasmError(
      'resource_limit_exceeded',
      `FDN source exceeds the ${MAX_FDN_SOURCE_BYTES}-byte limit`,
    );
  }
  if (encoder.encode(source).byteLength > MAX_FDN_SOURCE_BYTES) {
    throw new FourFaamWasmError(
      'resource_limit_exceeded',
      `FDN source exceeds the ${MAX_FDN_SOURCE_BYTES}-byte limit`,
    );
  }
}

function preflightExpressionAstJson(astJson, encoder) {
  if (typeof astJson !== 'string') throw new TypeError('astJson must be a string');
  // UTF-8 output cannot be shorter than the UTF-16 code-unit count. This guard
  // bounds the following encodeInto allocation even for adversarial strings.
  if (astJson.length > MAX_EXPRESSION_AST_JSON_BYTES) {
    throw new FourFaamWasmError(
      'resource_limit_exceeded',
      `astJson exceeds the ${MAX_EXPRESSION_AST_JSON_BYTES}-byte limit`,
    );
  }
  const bounded = new Uint8Array(MAX_EXPRESSION_AST_JSON_BYTES + 1);
  const { read, written } = encoder.encodeInto(astJson, bounded);
  if (read !== astJson.length || written > MAX_EXPRESSION_AST_JSON_BYTES) {
    throw new FourFaamWasmError(
      'resource_limit_exceeded',
      `astJson exceeds the ${MAX_EXPRESSION_AST_JSON_BYTES}-byte UTF-8 limit`,
    );
  }
}

function preflightProfileJson(profileJson, encoder) {
  if (typeof profileJson !== 'string') throw new TypeError('profileJson must be a string');
  // UTF-8 output cannot be shorter than the UTF-16 code-unit count. This guard
  // bounds the following encodeInto allocation even for adversarial strings.
  if (profileJson.length > MAX_PROFILE_JSON_BYTES) {
    throw new FourFaamWasmError(
      'resource_limit_exceeded',
      `profileJson exceeds the ${MAX_PROFILE_JSON_BYTES}-byte limit`,
    );
  }
  const bounded = new Uint8Array(MAX_PROFILE_JSON_BYTES + 1);
  const { read, written } = encoder.encodeInto(profileJson, bounded);
  if (read !== profileJson.length || written > MAX_PROFILE_JSON_BYTES) {
    throw new FourFaamWasmError(
      'resource_limit_exceeded',
      `profileJson exceeds the ${MAX_PROFILE_JSON_BYTES}-byte UTF-8 limit`,
    );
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

function assertExactOwnKeys(value, expected, label) {
  const keys = Reflect.ownKeys(value);
  if (
    keys.length !== expected.length ||
    keys.some((key) => typeof key !== 'string' || !expected.includes(key))
  ) {
    throw new TypeError(`${label} must contain exactly the fields ${expected.join(', ')}`);
  }
  for (const key of expected) {
    if (!Object.hasOwn(value, key)) throw new TypeError(`${label} is missing field ${key}`);
  }
}

function requireDenseArray(value, label) {
  if (!Array.isArray(value)) throw new TypeError(`${label} must be an array`);
  for (let index = 0; index < value.length; index += 1) {
    if (!Object.hasOwn(value, index)) throw new TypeError(`${label} must not contain sparse entries`);
  }
  return value;
}

function profileResourceLimit(message) {
  throw new FourFaamWasmError('resource_limit_exceeded', message);
}

const PROFILE_INPUT_KINDS = new Set([
  'integer',
  'integer_list',
  'boolean',
  'optional_integer',
  'optional_integer_range',
]);

function profileInputsToWire(value) {
  if (!Array.isArray(value)) throw new TypeError('inputs must be an array');
  const inputs = value;
  if (inputs.length > MAX_PROFILE_INPUTS) {
    profileResourceLimit(`inputs exceed the ${MAX_PROFILE_INPUTS}-value profile limit`);
  }
  requireDenseArray(inputs, 'inputs');
  const planned = [];
  let listValues = 0;
  for (let index = 0; index < inputs.length; index += 1) {
    const input = requireObject(inputs[index], `inputs[${index}]`);
    const keys = Reflect.ownKeys(input);
    if (keys.length !== 1 || typeof keys[0] !== 'string' || !PROFILE_INPUT_KINDS.has(keys[0])) {
      throw new TypeError(`inputs[${index}] must be a one-key known profile input value`);
    }
    const kind = keys[0];
    assertExactOwnKeys(input, [kind], `inputs[${index}]`);
    const payload = input[kind];
    if (kind === 'integer_list') {
      if (!Array.isArray(payload)) throw new TypeError(`inputs[${index}].integer_list must be an array`);
      listValues += payload.length;
      if (listValues > MAX_PROFILE_VALUES) {
        profileResourceLimit(`aggregate profile input-list values exceed the ${MAX_PROFILE_VALUES}-value limit`);
      }
    }
    planned.push({ kind, payload, index });
  }

  for (const { kind, payload, index } of planned) {
    if (kind === 'integer_list') requireDenseArray(payload, `inputs[${index}].integer_list`);
  }
  return planned.map(({ kind, payload, index }) => {
    const label = `inputs[${index}].${kind}`;
    switch (kind) {
      case 'integer':
        return { integer: requireBigInt(payload, label, I128_MIN, I128_MAX) };
      case 'integer_list':
        return {
          integer_list: payload.map((entry, itemIndex) =>
            requireBigInt(entry, `${label}[${itemIndex}]`, I128_MIN, I128_MAX)),
        };
      case 'boolean':
        if (typeof payload !== 'boolean') throw new TypeError(`${label} must be a boolean`);
        return { boolean: payload };
      case 'optional_integer':
        return {
          optional_integer: payload === null
            ? null
            : requireBigInt(payload, label, I128_MIN, I128_MAX),
        };
      case 'optional_integer_range':
        if (payload === null) return { optional_integer_range: null };
        {
          const range = requireObject(payload, label);
          assertExactOwnKeys(range, ['lower', 'upper'], label);
          return {
            optional_integer_range: {
              lower: requireBigInt(range.lower, `${label}.lower`, I128_MIN, I128_MAX),
              upper: requireBigInt(range.upper, `${label}.upper`, I128_MIN, I128_MAX),
            },
          };
        }
      default:
        throw new TypeError(`inputs[${index}] has an unknown profile input kind`);
    }
  });
}

function profileBindingsToWire(value) {
  if (!Array.isArray(value)) throw new TypeError('bindings must be an array');
  const bindings = value;
  if (bindings.length > MAX_PROFILE_BINDINGS) {
    profileResourceLimit(`bindings exceed the ${MAX_PROFILE_BINDINGS}-pool profile limit`);
  }
  requireDenseArray(bindings, 'bindings');
  let totalValues = 0;
  for (let index = 0; index < bindings.length; index += 1) {
    const values = bindings[index];
    if (!Array.isArray(values)) throw new TypeError(`bindings[${index}] must be an array`);
    totalValues += values.length;
    if (totalValues > MAX_PROFILE_VALUES) {
      profileResourceLimit(`aggregate profile binding values exceed the ${MAX_PROFILE_VALUES}-value limit`);
    }
  }
  bindings.forEach((values, index) => requireDenseArray(values, `bindings[${index}]`));
  return bindings.map((values, index) => values.map((entry, valueIndex) =>
    requireBigInt(entry, `bindings[${index}][${valueIndex}]`, I128_MIN, I128_MAX)));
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

function entropyUnavailable() {
  return new FourFaamWasmError(
    'entropy_unavailable',
    'Web Crypto-compatible entropy is unavailable',
  );
}

function entropyAcquisitionFailed() {
  return new FourFaamWasmError(
    'entropy_acquisition_failed',
    'Web Crypto entropy acquisition failed',
  );
}

function acquireEntropySeed(cryptoOption) {
  let provider = cryptoOption;
  if (provider === undefined) {
    try {
      provider = globalThis.crypto;
    } catch {
      throw entropyAcquisitionFailed();
    }
  }
  if (
    provider === null ||
    (typeof provider !== 'object' && typeof provider !== 'function')
  ) {
    throw entropyUnavailable();
  }

  let getRandomValues;
  try {
    getRandomValues = provider.getRandomValues;
  } catch {
    throw entropyAcquisitionFailed();
  }
  if (typeof getRandomValues !== 'function') throw entropyUnavailable();

  // Do not expose a buffer the provider might retain or continue mutating.
  const providerSeed = new Uint8Array(32);
  try {
    const returned = Reflect.apply(getRandomValues, provider, [providerSeed]);
    if (returned !== providerSeed) {
      throw new TypeError('getRandomValues must return the supplied byte array');
    }
  } catch {
    throw entropyAcquisitionFailed();
  }
  return Uint8Array.from(providerSeed);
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
    const spanPresent = Object.hasOwn(error, 'span');
    assertExactKeys(error, spanPresent ? ['code', 'message', 'span'] : ['code', 'message'], 'WASM error');
    if (
      response.abi_version !== ABI_VERSION ||
      response.ok !== false ||
      typeof error.code !== 'string' ||
      typeof error.message !== 'string'
    ) {
      throw new Error('invalid error fields');
    }
    let span;
    if (spanPresent) {
      const value = requireObject(error.span, 'WASM error span');
      assertExactKeys(value, ['start_byte', 'end_byte'], 'WASM error span');
      if (
        !Number.isSafeInteger(value.start_byte) ||
        !Number.isSafeInteger(value.end_byte) ||
        value.start_byte < 0 ||
        value.end_byte < value.start_byte
      ) {
        throw new Error('invalid error span fields');
      }
      span = { start_byte: value.start_byte, end_byte: value.end_byte };
    }
    throw new FourFaamWasmError(error.code, error.message, span);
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

function parseCanonicalSigned(value, label, min, max) {
  if (
    typeof value !== 'string' ||
    !/^(?:0|-[1-9][0-9]*|[1-9][0-9]*)$/.test(value)
  ) {
    throw new Error(`${label} is not a canonical signed decimal string`);
  }
  const parsed = BigInt(value);
  if (parsed < min || parsed > max) throw new Error(`${label} exceeds its supported range`);
  return parsed;
}

function fourfaam6FacesToWire(value) {
  if (!Array.isArray(value) || value.length !== 4) {
    throw new TypeError('faces must be an ordered four-element [Gold, White, Black, Red] tuple');
  }
  for (const [index, face] of value.entries()) {
    if (!Number.isInteger(face) || face < 1 || face > 6) {
      throw new RangeError(`faces[${index}] must be a legal d6 face in 1..=6`);
    }
  }
  return value.slice();
}

function fourfaam6ConfigurationToWire(value) {
  const configuration = requireObject(value, 'configuration');
  const keys = [
    'target_difficulty',
    'modifiers',
    'advantage_sources',
    'independent_shifts',
    'natural_criticals_enabled',
    'combined_shift_limit',
  ];
  assertExactKeys(configuration, keys, 'configuration');
  const listToWire = (field) => {
    const values = configuration[field];
    if (!Array.isArray(values)) throw new TypeError(`configuration.${field} must be an array`);
    if (values.length > MAX_FOURFAAM6_SOURCE_VALUES) {
      throw new FourFaamWasmError(
        'resource_limit_exceeded',
        `configuration.${field} exceeds the ${MAX_FOURFAAM6_SOURCE_VALUES}-value limit`,
      );
    }
    return values.map((entry, index) =>
      requireBigInt(entry, `configuration.${field}[${index}]`, I64_MIN, I64_MAX),
    );
  };
  if (typeof configuration.natural_criticals_enabled !== 'boolean') {
    throw new TypeError('configuration.natural_criticals_enabled must be a boolean');
  }

  let combinedShiftLimit;
  if (configuration.combined_shift_limit === null) {
    combinedShiftLimit = null;
  } else {
    const limit = requireObject(configuration.combined_shift_limit, 'configuration.combined_shift_limit');
    if (limit.kind === 'symmetric') {
      assertExactKeys(limit, ['kind', 'maximum'], 'symmetric combined shift limit');
      const maximum = requireBigInt(limit.maximum, 'combined_shift_limit.maximum', 0n, I64_MAX);
      combinedShiftLimit = { kind: 'symmetric', maximum };
    } else if (limit.kind === 'asymmetric') {
      assertExactKeys(limit, ['kind', 'lower', 'upper'], 'asymmetric combined shift limit');
      const lower = requireBigInt(limit.lower, 'combined_shift_limit.lower', I64_MIN, 0n);
      const upper = requireBigInt(limit.upper, 'combined_shift_limit.upper', 0n, I64_MAX);
      combinedShiftLimit = { kind: 'asymmetric', lower, upper };
    } else {
      throw new TypeError('combined_shift_limit.kind must be symmetric or asymmetric');
    }
  }

  return {
    target_difficulty: requireBigInt(
      configuration.target_difficulty,
      'configuration.target_difficulty',
      I64_MIN,
      I64_MAX,
    ),
    modifiers: listToWire('modifiers'),
    advantage_sources: listToWire('advantage_sources'),
    independent_shifts: listToWire('independent_shifts'),
    natural_criticals_enabled: configuration.natural_criticals_enabled,
    combined_shift_limit: combinedShiftLimit,
  };
}

function fourfaam6PercentagesToWire(value) {
  const percentages = requireObject(value, 'percentages');
  assertExactKeys(percentages, ['direct', 'saving_throw'], 'percentages');
  const tableToWire = (field) => {
    const entries = percentages[field];
    if (!Array.isArray(entries) || entries.length !== 8) {
      throw new RangeError(`percentages.${field} must contain exactly eight tier entries`);
    }
    return entries.map((entry, index) =>
      requireBigInt(entry, `percentages.${field}[${index}]`, I128_MIN, I128_MAX),
    );
  };
  return { direct: tableToWire('direct'), saving_throw: tableToWire('saving_throw') };
}

function fourfaam6DetailsFromWire(value) {
  const details = requireObject(value, '4Faam6 details');
  assertExactKeys(details, [
    'schema_version', 'fdn_version', 'faces', 'configuration', 'profile_identity',
    'raw_total', 'net_modifier', 'raw_advantage', 'advantage_state',
    'advantage_modifier', 'advantage_shift', 'total_modifier', 'modified_total',
    'matching_face', 'natural_critical_event', 'orientation', 'initial_tier',
    'independent_shift', 'combined_shift', 'limited_shift', 'applied_shift',
    'final_roller_tier', 'tier_index', 'effective_critical_tier', 'final_success',
    'compatibility_effect_tier', 'compatibility_effect_index', 'sampling',
  ], '4Faam6 details');
  const unsigned = (entry, label, max) => parseCanonicalUnsigned(entry, label, max);
  const signed = (entry, label, min = I128_MIN, max = I128_MAX) =>
    parseCanonicalSigned(entry, label, min, max);
  if (unsigned(details.schema_version, 'details.schema_version', 0xffffn) !== 1n ||
      unsigned(details.fdn_version, 'details.fdn_version', 0xffffn) !== 1n) {
    throw new Error('WASM returned an unsupported 4Faam6 result snapshot version');
  }

  const faces = requireObject(details.faces, '4Faam6 detail faces');
  assertExactKeys(faces, ['gold', 'white', 'black', 'red'], '4Faam6 detail faces');
  for (const role of ['gold', 'white', 'black', 'red']) {
    const face = unsigned(faces[role], `details.faces.${role}`, 6n);
    if (face < 1n) throw new Error(`WASM returned an invalid ${role} face`);
  }

  const configuration = requireObject(details.configuration, '4Faam6 detail configuration');
  assertExactKeys(configuration, [
    'target_difficulty', 'modifiers', 'advantage_sources', 'independent_shifts',
    'natural_criticals_enabled', 'combined_shift_limit',
  ], '4Faam6 detail configuration');
  signed(configuration.target_difficulty, 'details.configuration.target_difficulty', I64_MIN, I64_MAX);
  for (const field of ['modifiers', 'advantage_sources', 'independent_shifts']) {
    if (!Array.isArray(configuration[field]) || configuration[field].length > MAX_FOURFAAM6_SOURCE_VALUES) {
      throw new Error(`WASM returned an invalid details.configuration.${field} list`);
    }
    configuration[field].forEach((entry, index) =>
      signed(entry, `details.configuration.${field}[${index}]`, I64_MIN, I64_MAX));
  }
  if (typeof configuration.natural_criticals_enabled !== 'boolean') {
    throw new Error('WASM returned an invalid natural-critical policy');
  }
  if (configuration.combined_shift_limit !== null) {
    const limit = requireObject(configuration.combined_shift_limit, 'detail combined shift limit');
    if (limit.kind === 'symmetric') {
      assertExactKeys(limit, ['kind', 'maximum'], 'detail symmetric shift limit');
      signed(limit.maximum, 'details.configuration.combined_shift_limit.maximum', 0n, I64_MAX);
    } else if (limit.kind === 'asymmetric') {
      assertExactKeys(limit, ['kind', 'lower', 'upper'], 'detail asymmetric shift limit');
      const lower = signed(limit.lower, 'details.configuration.combined_shift_limit.lower', I64_MIN, 0n);
      const upper = signed(limit.upper, 'details.configuration.combined_shift_limit.upper', 0n, I64_MAX);
      if (lower > upper) throw new Error('WASM returned an inverted asymmetric shift limit');
    } else {
      throw new Error('WASM returned an unknown combined shift limit kind');
    }
  }

  const identity = requireObject(details.profile_identity, '4Faam6 profile identity');
  assertExactKeys(identity, ['namespace', 'identifier', 'version'], '4Faam6 profile identity');
  if (typeof identity.namespace !== 'string' || typeof identity.identifier !== 'string' ||
      unsigned(identity.version, 'details.profile_identity.version', 0xffff_ffffn) === 0n) {
    throw new Error('WASM returned an invalid 4Faam6 profile identity');
  }

  for (const field of [
    'raw_total', 'net_modifier', 'raw_advantage', 'advantage_modifier', 'advantage_shift',
    'total_modifier', 'modified_total', 'independent_shift', 'combined_shift', 'limited_shift',
    'applied_shift',
  ]) signed(details[field], `details.${field}`);
  for (const field of ['matching_face']) {
    if (details[field] !== null) {
      const face = unsigned(details[field], `details.${field}`, 6n);
      if (face < 1n) throw new Error(`WASM returned invalid details.${field}`);
    }
  }
  if (!FOURFAAM6_NATURAL_CRITICAL_EVENTS.has(details.natural_critical_event) ||
      (details.orientation !== null && !FOURFAAM6_ROLES.has(details.orientation)) ||
      !FOURFAAM6_TIERS.includes(details.initial_tier) ||
      !FOURFAAM6_TIERS.includes(details.final_roller_tier) ||
      !FOURFAAM6_TIERS.includes(details.compatibility_effect_tier) ||
      !FOURFAAM6_ADVANTAGE_STATES.has(details.advantage_state)) {
    throw new Error('WASM returned an invalid typed 4Faam6 result enum');
  }
  for (const field of ['tier_index', 'compatibility_effect_index']) {
    if (unsigned(details[field], `details.${field}`, 7n) > 7n) {
      throw new Error(`WASM returned invalid details.${field}`);
    }
  }
  if (typeof details.effective_critical_tier !== 'boolean' || typeof details.final_success !== 'boolean') {
    throw new Error('WASM returned invalid 4Faam6 result flags');
  }

  if (details.sampling !== null) {
    const sampling = requireObject(details.sampling, '4Faam6 sampling diagnostics');
    assertExactKeys(sampling, ['raw_values', 'trace', 'budget_usage', 'trace_usage'], '4Faam6 sampling diagnostics');
    if (!Array.isArray(sampling.raw_values) || sampling.raw_values.length !== 4) {
      throw new Error('WASM returned invalid sampled 4Faam6 raw values');
    }
    sampling.raw_values.forEach((entry, index) => signed(entry, `details.sampling.raw_values[${index}]`));
    const budget = requireObject(sampling.budget_usage, '4Faam6 sampling budget usage');
    assertExactKeys(budget, ['work_units', 'logical_draws', 'raw_rng_calls'], '4Faam6 sampling budget usage');
    for (const field of ['work_units', 'logical_draws', 'raw_rng_calls']) {
      unsigned(budget[field], `details.sampling.budget_usage.${field}`, U64_MAX);
    }
    const traceUsage = requireObject(sampling.trace_usage, '4Faam6 sampling trace usage');
    assertExactKeys(traceUsage, ['entries'], '4Faam6 sampling trace usage');
    unsigned(traceUsage.entries, 'details.sampling.trace_usage.entries', U64_MAX);
    sampling.trace = fdnTraceFromWire(sampling.trace).trace;
  }
  assertLosslessTraceJson(details, '4Faam6 details');
  freezeTraceJson(details);
  return details;
}

function fourfaam6Response(result, isRoll) {
  const body = requireObject(result, 'WASM 4Faam6 result');
  assertExactKeys(body, isRoll
    ? ['tier_number', 'tier_index', 'direct_percentage', 'saving_throw_percentage', 'details', 'snapshot']
    : ['tier_number', 'tier_index', 'direct_percentage', 'saving_throw_percentage', 'details'],
  'WASM 4Faam6 result');
  if (!Number.isSafeInteger(body.tier_number) || body.tier_number < 1 || body.tier_number > 8 ||
      !Number.isSafeInteger(body.tier_index) || body.tier_index < 0 || body.tier_index > 7) {
    throw new Error('WASM returned an invalid 4Faam6 headline tier');
  }
  const directPercentage = parseCanonicalSigned(
    body.direct_percentage, 'direct percentage', I128_MIN, I128_MAX,
  );
  const savingThrowPercentage = parseCanonicalSigned(
    body.saving_throw_percentage, 'saving-throw percentage', I128_MIN, I128_MAX,
  );
  const details = fourfaam6DetailsFromWire(body.details);
  if (FOURFAAM6_TIERS.indexOf(details.final_roller_tier) + 1 !== body.tier_number ||
      BigInt(details.tier_index) !== BigInt(body.tier_index)) {
    throw new Error('WASM 4Faam6 headline and detailed tier disagree');
  }
  const response = {
    tierNumber: body.tier_number,
    tierIndex: body.tier_index,
    directPercentage,
    savingThrowPercentage,
    details,
  };
  if (isRoll) response.snapshot = typedSnapshotFromWire(body.snapshot);
  return Object.freeze(response);
}

function greatestCommonDivisor(left, right) {
  let a = left < 0n ? -left : left;
  let b = right;
  while (b !== 0n) [a, b] = [b, a % b];
  return a;
}

function probabilityLimitsToWire(value) {
  if (value === undefined) return undefined;
  const limits = requireObject(value, 'limits');
  for (const key of Reflect.ownKeys(limits)) {
    if (typeof key !== 'string' || !PROBABILITY_LIMIT_KEYS.includes(key)) {
      throw new TypeError(`limits contains unknown field ${String(key)}`);
    }
  }
  const output = {};
  for (const key of PROBABILITY_LIMIT_KEYS) {
    if (Object.hasOwn(limits, key)) {
      output[key] = requireBigInt(limits[key], `limits.${key}`, 0n, U64_MAX);
    }
  }
  return output;
}

function probabilityFaceArrayToWire(value, label, convert) {
  if (!Array.isArray(value)) throw new TypeError(`${label} must be an array`);
  if (value.length > MAX_PROBABILITY_FACE_SLOTS) {
    throw new FourFaamWasmError(
      'resource_limit_exceeded',
      `${label} exceeds the ${MAX_PROBABILITY_FACE_SLOTS}-slot probability intake limit`,
    );
  }
  if (value.length === 0) throw new RangeError(`${label} must contain at least one face`);
  requireDenseArray(value, label);
  return value.map((entry, index) => convert(entry, `${label}[${index}]`, index));
}

function weightedProbabilityFacesToWire(value) {
  let totalWeight = 0n;
  const faces = probabilityFaceArrayToWire(value, 'faces', (entry, label) => {
    const face = requireObject(entry, label);
    assertExactOwnKeys(face, ['value', 'weight'], label);
    const faceValue = BigInt(requireBigInt(face.value, `${label}.value`, I64_MIN, I64_MAX));
    const weight = BigInt(requireBigInt(face.weight, `${label}.weight`, 1n, U64_MAX));
    totalWeight += weight;
    if (totalWeight > U64_MAX) {
      throw new RangeError('aggregate face weight exceeds the supported u64 range');
    }
    return { value: faceValue, weight };
  });
  return {
    faces: faces.map(({ value: faceValue, weight }) => ({
      value: faceValue.toString(10),
      weight: weight.toString(10),
    })),
    values: faces.map(({ value: faceValue }) => faceValue),
  };
}

function parseCanonicalUnboundedUnsigned(value, label) {
  if (typeof value !== 'string' || !/^(?:0|[1-9][0-9]*)$/.test(value)) {
    throw new Error(`${label} is not a canonical unsigned decimal string`);
  }
  return BigInt(value);
}

function probabilityFractionFromWire(value, label, allowAboveOne = false) {
  const fraction = requireObject(value, label);
  assertExactKeys(fraction, ['numerator', 'denominator'], label);
  const numerator = parseCanonicalUnboundedUnsigned(fraction.numerator, `${label}.numerator`);
  const denominator = parseCanonicalUnboundedUnsigned(fraction.denominator, `${label}.denominator`);
  if (
    denominator === 0n ||
    (!allowAboveOne && numerator > denominator) ||
    greatestCommonDivisor(numerator, denominator) !== 1n
  ) {
    throw new Error(`${label} is not a canonical ${allowAboveOne ? 'exact fraction' : 'probability fraction'}`);
  }
  return Object.freeze({ numerator, denominator });
}

function probabilityUsageFromWire(value) {
  const usage = requireObject(value, 'WASM probability usage');
  const keys = [
    'peak_distribution_entries',
    'peak_intermediate_states',
    'elementary_operations',
    'peak_estimated_memory_bytes',
  ];
  assertExactKeys(usage, keys, 'WASM probability usage');
  return Object.freeze(Object.fromEntries(keys.map((key) => [
    key,
    parseCanonicalUnsigned(usage[key], `usage.${key}`, U64_MAX),
  ])));
}

function finiteProbabilityResultFromWire(
  value,
  parseOutcome,
  minimum,
  maximum,
  compareOutcomes = (left, right) => left < right ? -1 : left > right ? 1 : 0,
) {
  const result = requireObject(value, 'WASM finite probability result');
  assertExactKeys(result, ['probability_version', 'rows', 'failure_mass', 'usage'], 'WASM finite probability result');
  if (result.probability_version !== 1) {
    throw new Error('WASM probability result version is unsupported');
  }
  const wireRows = requireDenseArray(result.rows, 'WASM probability rows');
  let previous;
  const rows = wireRows.map((rowValue, index) => {
    const label = `probability rows[${index}]`;
    const row = requireObject(rowValue, label);
    assertExactKeys(row, ['outcome', 'mass'], label);
    const outcome = parseOutcome(row.outcome, `${label}.outcome`);
    if (
      (minimum !== undefined && compareOutcomes(outcome, minimum) < 0) ||
      (maximum !== undefined && compareOutcomes(outcome, maximum) > 0)
    ) {
      throw new Error(`${label}.outcome is outside the supported result range`);
    }
    if (previous !== undefined && compareOutcomes(outcome, previous) <= 0) {
      throw new Error('WASM probability rows are not in strictly ascending outcome order');
    }
    previous = outcome;
    const mass = probabilityFractionFromWire(row.mass, `${label}.mass`);
    if (mass.numerator === 0n) throw new Error(`${label}.mass must be positive`);
    return Object.freeze({ outcome, mass });
  });
  const failureMass = probabilityFractionFromWire(result.failure_mass, 'failure_mass');
  const usage = probabilityUsageFromWire(result.usage);
  return Object.freeze({
    probability_version: 1,
    rows: Object.freeze(rows),
    failure_mass: failureMass,
    usage,
  });
}

function standardProbabilityOutcome(value, label) {
  const outcome = parseCanonicalUnsigned(value, label, U128_MAX);
  if (outcome === 0n) throw new Error(`${label} must be positive`);
  return outcome;
}

function numericProbabilityOutcome(value, label) {
  return parseCanonicalSigned(value, label, I128_MIN, I128_MAX);
}

function positionProbabilityOutcome(value, label) {
  return parseCanonicalUnsigned(value, label, U64_MAX);
}

function exactRationalToWire(value, label) {
  const rational = requireObject(value, label);
  assertExactOwnKeys(rational, ['numerator', 'denominator'], label);
  return {
    numerator: requireBigInt(rational.numerator, `${label}.numerator`, I128_MIN, I128_MAX),
    denominator: requireBigInt(rational.denominator, `${label}.denominator`, 1n, U128_MAX),
  };
}

function exactRationalFromWire(value, label) {
  const rational = requireObject(value, label);
  assertExactKeys(rational, ['numerator', 'denominator'], label);
  const numerator = parseCanonicalSigned(rational.numerator, `${label}.numerator`, I128_MIN, I128_MAX);
  const denominator = parseCanonicalUnsigned(rational.denominator, `${label}.denominator`, U128_MAX);
  if (denominator === 0n || greatestCommonDivisor(numerator, denominator) !== 1n) {
    throw new Error(`${label} is not a canonical reduced rational`);
  }
  return Object.freeze({ numerator, denominator });
}

function exactRationalCompare(left, right) {
  const leftCross = left.numerator * right.denominator;
  const rightCross = right.numerator * left.denominator;
  return leftCross < rightCross ? -1 : leftCross > rightCross ? 1 : 0;
}

const PROBABILITY_PROFILE_SCALAR_ORDER = Object.freeze({
  integer: 0,
  boolean: 1,
  optional_integer: 2,
});

function probabilityProfileScalarFromWire(value, label) {
  const scalar = requireObject(value, label);
  const keys = Reflect.ownKeys(scalar);
  if (
    keys.length !== 1 ||
    typeof keys[0] !== 'string' ||
    !Object.hasOwn(PROBABILITY_PROFILE_SCALAR_ORDER, keys[0])
  ) {
    throw new Error(`${label} must be a one-key supported profile scalar`);
  }
  const kind = keys[0];
  assertExactKeys(scalar, [kind], label);
  const payload = scalar[kind];
  let parsed;
  if (kind === 'integer') {
    parsed = parseCanonicalSigned(payload, `${label}.integer`, I128_MIN, I128_MAX);
  } else if (kind === 'boolean') {
    if (typeof payload !== 'boolean') throw new Error(`${label}.boolean must be a boolean`);
    parsed = payload;
  } else {
    parsed = payload === null
      ? null
      : parseCanonicalSigned(payload, `${label}.optional_integer`, I128_MIN, I128_MAX);
  }
  return Object.freeze({ [kind]: parsed });
}

function probabilityProfileOutcomeFromWire(value, requestedOutputIds, label) {
  const entries = requireDenseArray(value, label);
  if (entries.length !== requestedOutputIds.length) {
    throw new Error(`${label} does not match the requested profile output arity`);
  }
  const outcome = entries.map((entry, index) =>
    probabilityProfileScalarFromWire(entry, `${label}[${index}]`));
  const firstIndexByOutputId = new Map();
  for (let index = 0; index < requestedOutputIds.length; index += 1) {
    const outputId = requestedOutputIds[index];
    const firstIndex = firstIndexByOutputId.get(outputId);
    if (firstIndex === undefined) {
      firstIndexByOutputId.set(outputId, index);
    } else if (compareProbabilityProfileScalars(outcome[firstIndex], outcome[index]) !== 0) {
      throw new Error(`${label} contains inconsistent values for repeated profile output ID ${outputId}`);
    }
  }
  return Object.freeze(outcome);
}

function compareProbabilityProfileScalars(left, right) {
  const leftKind = Object.keys(left)[0];
  const rightKind = Object.keys(right)[0];
  const leftOrder = PROBABILITY_PROFILE_SCALAR_ORDER[leftKind];
  const rightOrder = PROBABILITY_PROFILE_SCALAR_ORDER[rightKind];
  if (leftOrder !== rightOrder) return leftOrder < rightOrder ? -1 : 1;
  const leftValue = left[leftKind];
  const rightValue = right[rightKind];
  if (leftKind === 'boolean') return leftValue === rightValue ? 0 : leftValue ? 1 : -1;
  if (leftKind === 'optional_integer') {
    if (leftValue === null || rightValue === null) {
      return leftValue === rightValue ? 0 : leftValue === null ? -1 : 1;
    }
  }
  return leftValue < rightValue ? -1 : leftValue > rightValue ? 1 : 0;
}

function compareProbabilityProfileOutcomes(left, right) {
  for (let index = 0; index < left.length; index += 1) {
    const comparison = compareProbabilityProfileScalars(left[index], right[index]);
    if (comparison !== 0) return comparison;
  }
  return 0;
}

function parseCanonicalUnboundedSigned(value, label) {
  if (typeof value !== 'string' || !/^(?:0|-[1-9][0-9]*|[1-9][0-9]*)$/.test(value)) {
    throw new Error(`${label} is not a canonical signed decimal string`);
  }
  return BigInt(value);
}

function signedProbabilityExpectationFromWire(value, label) {
  const fraction = requireObject(value, label);
  assertExactKeys(fraction, ['numerator', 'denominator'], label);
  const numerator = parseCanonicalUnboundedSigned(fraction.numerator, `${label}.numerator`);
  const denominator = parseCanonicalUnboundedUnsigned(fraction.denominator, `${label}.denominator`);
  if (denominator === 0n || greatestCommonDivisor(numerator, denominator) !== 1n) {
    throw new Error(`${label} is not a canonical signed exact fraction`);
  }
  return Object.freeze({ numerator, denominator });
}

function fourFaam6ProbabilityStatisticsFromWire(value) {
  const result = requireObject(value, 'WASM 4Faam6 probability statistics');
  assertExactKeys(result, [
    'probability_version', 'joint', 'natural', 'initial', 'final', 'failure_mass',
    'expected_direct_percentage', 'expected_saving_throw_percentage', 'usage',
  ], 'WASM 4Faam6 probability statistics');
  if (result.probability_version !== 1) {
    throw new Error('WASM probability result version is unsupported');
  }
  const fraction = (entry, label) => probabilityFractionFromWire(entry, label);
  const fixedFractions = (entries, length, label) => {
    const values = requireDenseArray(entries, label);
    if (values.length !== length) throw new Error(`${label} must contain exactly ${length} entries`);
    return Object.freeze(values.map((entry, index) => fraction(entry, `${label}[${index}]`)));
  };
  const jointRows = requireDenseArray(result.joint, 'statistics.joint');
  if (jointRows.length !== 3) throw new Error('statistics.joint must contain exactly three rows');
  const joint = Object.freeze(jointRows.map((row, index) =>
    fixedFractions(row, 8, `statistics.joint[${index}]`)));
  return Object.freeze({
    probability_version: 1,
    joint,
    natural: fixedFractions(result.natural, 3, 'statistics.natural'),
    initial: fixedFractions(result.initial, 8, 'statistics.initial'),
    final: fixedFractions(result.final, 8, 'statistics.final'),
    failure_mass: fraction(result.failure_mass, 'statistics.failure_mass'),
    expected_direct_percentage: signedProbabilityExpectationFromWire(
      result.expected_direct_percentage,
      'statistics.expected_direct_percentage',
    ),
    expected_saving_throw_percentage: signedProbabilityExpectationFromWire(
      result.expected_saving_throw_percentage,
      'statistics.expected_saving_throw_percentage',
    ),
    usage: probabilityUsageFromWire(result.usage),
  });
}

function probabilityProfileOutputIdsToWire(value) {
  if (!Array.isArray(value)) throw new TypeError('outputIds must be an array');
  if (value.length > MAX_PROFILE_OUTPUT_IDS) {
    profileResourceLimit(`outputIds exceed the ${MAX_PROFILE_OUTPUT_IDS}-output profile limit`);
  }
  requireDenseArray(value, 'outputIds');
  if (value.length === 0) throw new RangeError('outputIds must contain at least one output ID');
  return value.map((entry, index) => {
    if (typeof entry !== 'number' || !Number.isInteger(entry)) {
      throw new TypeError(`outputIds[${index}] must be a numeric u32`);
    }
    if (entry < 0 || BigInt(entry) > U32_MAX) {
      throw new RangeError(`outputIds[${index}] is outside the u32 range`);
    }
    return entry;
  });
}

function rejectUnknownProbabilityOwnKeys(value, allowed, label) {
  for (const key of Reflect.ownKeys(value)) {
    if (typeof key !== 'string' || !allowed.includes(key)) {
      throw new TypeError(`${label} contains unknown field ${String(key)}`);
    }
  }
}

function requireEnumerableProbabilityField(value, key, label) {
  if (!Object.prototype.propertyIsEnumerable.call(value, key)) {
    throw new TypeError(`${label}.${key} must be an enumerable own field`);
  }
}

function finiteExpressionInputToWire(value, encoder) {
  const expression = requireObject(value, 'expression');
  const keys = Reflect.ownKeys(expression);
  if (
    keys.length !== 1 ||
    typeof keys[0] !== 'string' ||
    !['source', 'ast_json'].includes(keys[0])
  ) {
    throw new TypeError('expression must contain exactly one of source or ast_json');
  }
  const kind = keys[0];
  assertExactOwnKeys(expression, [kind], 'expression');
  requireEnumerableProbabilityField(expression, kind, 'expression');
  const text = expression[kind];
  if (kind === 'source') preflightFdnSource(text, encoder);
  else preflightExpressionAstJson(text, encoder);
  return { [kind]: text };
}

function explodingDieInputToWire(value, encoder) {
  const die = requireObject(value, 'die');
  const keys = Reflect.ownKeys(die);
  if (
    keys.length !== 1 ||
    typeof keys[0] !== 'string' ||
    !['sides', 'source', 'ast_json'].includes(keys[0])
  ) {
    throw new TypeError('die must contain exactly one of sides, source, or ast_json');
  }
  const kind = keys[0];
  assertExactOwnKeys(die, [kind], 'die');
  requireEnumerableProbabilityField(die, kind, 'die');
  if (kind === 'sides') {
    return { sides: requireBigInt(die.sides, 'die.sides', 2n, U64_MAX) };
  }
  const text = die[kind];
  if (kind === 'source') preflightFdnSource(text, encoder);
  else preflightExpressionAstJson(text, encoder);
  return { [kind]: text };
}

function explodingDieQueryToWire(value) {
  const query = requireObject(value, 'query');
  const kind = query.query;
  if (kind === 'expectation') {
    assertExactOwnKeys(query, ['query'], 'query');
    requireEnumerableProbabilityField(query, 'query', 'query');
    return { query: kind };
  }
  if (kind === 'probability_of' || kind === 'cumulative_probability') {
    assertExactOwnKeys(query, ['query', 'outcome'], 'query');
    requireEnumerableProbabilityField(query, 'query', 'query');
    requireEnumerableProbabilityField(query, 'outcome', 'query');
    return {
      query: kind,
      outcome: requireBigInt(query.outcome, 'query.outcome', 0n, U128_MAX),
    };
  }
  throw new TypeError('query.query must be probability_of, cumulative_probability, or expectation');
}

function roundingConfigToProbabilityWire(value) {
  if (value === undefined) return undefined;
  const config = requireObject(value, 'rounding');
  rejectUnknownProbabilityOwnKeys(config, ['mode', 'convention', 'minimumMagnitude'], 'rounding');
  for (const key of Reflect.ownKeys(config)) {
    requireEnumerableProbabilityField(config, key, 'rounding');
  }
  const modeValue = Object.hasOwn(config, 'mode') ? config.mode : undefined;
  const conventionValue = Object.hasOwn(config, 'convention') ? config.convention : undefined;
  const mode = modeValue === undefined ? 'half_up' : modeValue;
  const convention = conventionValue === undefined ? 'magnitude' : conventionValue;
  const wireMode = typeof mode === 'string' && Object.hasOwn(MODE_TO_WIRE, mode)
    ? MODE_TO_WIRE[mode]
    : undefined;
  const wireConvention = typeof convention === 'string' && Object.hasOwn(CONVENTION_TO_WIRE, convention)
    ? CONVENTION_TO_WIRE[convention]
    : undefined;
  if (wireMode === undefined) {
    throw new TypeError('rounding.mode must be down, up, half_down, or half_up');
  }
  if (wireConvention === undefined) {
    throw new TypeError('rounding.convention must be directional or magnitude');
  }
  const minimumValue = Object.hasOwn(config, 'minimumMagnitude')
    ? config.minimumMagnitude
    : undefined;
  let minimumMagnitude = null;
  if (minimumValue !== undefined && minimumValue !== null) {
    minimumMagnitude = requireBigInt(minimumValue, 'rounding.minimumMagnitude', 0n, U128_MAX);
  }
  return {
    mode: wireMode,
    convention: wireConvention,
    minimum_magnitude: minimumMagnitude,
  };
}

function explodingDieProbabilityResultFromWire(value, query) {
  const result = requireObject(value, 'WASM exploding-die probability result');
  assertExactKeys(result, ['probability_version', 'range', 'value'], 'WASM exploding-die probability result');
  if (result.probability_version !== 1) {
    throw new Error('WASM probability result version is unsupported');
  }
  const range = requireObject(result.range, 'WASM exploding-die probability range');
  assertExactKeys(range, ['minimum', 'maximum'], 'WASM exploding-die probability range');
  const minimum = parseCanonicalUnsigned(range.minimum, 'range.minimum', U128_MAX);
  if (minimum !== 1n || range.maximum !== null) {
    throw new Error('WASM returned an invalid unbounded exploding-die range');
  }
  const fraction = probabilityFractionFromWire(
    result.value,
    'value',
    query === 'expectation',
  );
  return Object.freeze({
    probability_version: 1,
    range: Object.freeze({ minimum, maximum: null }),
    value: fraction,
  });
}

const FDN_TRACE_ENTRY_KINDS = new Set([
  'node',
  'node_reference',
  'pool',
  'sample',
  'modifier',
  'modifier_snapshot',
  'modifier_identity',
  'final_snapshot',
]);

function assertLosslessTraceJson(value, label) {
  if (typeof value === 'number') throw new Error(`${label} contains an unconverted JSON number`);
  if (value === null || typeof value === 'string' || typeof value === 'boolean') return;
  if (Array.isArray(value)) {
    for (const item of value) assertLosslessTraceJson(item, label);
    return;
  }
  const object = requireObject(value, label);
  for (const item of Object.values(object)) assertLosslessTraceJson(item, label);
}

function freezeTraceJson(value) {
  if (value !== null && typeof value === 'object' && !Object.isFrozen(value)) {
    for (const item of Object.values(value)) freezeTraceJson(item);
    Object.freeze(value);
  }
  return value;
}

function fdnTraceFromWire(value) {
  const trace = requireObject(value, 'WASM FDN trace');
  assertExactKeys(trace, ['schema_version', 'fdn_version', 'root', 'final_value', 'entries'], 'WASM FDN trace');
  if (
    parseCanonicalUnsigned(trace.schema_version, 'trace.schema_version', 0xffffn) !== 1n ||
    parseCanonicalUnsigned(trace.fdn_version, 'trace.fdn_version', 0xffffn) !== 1n
  ) {
    throw new Error('WASM FDN trace version is unsupported');
  }
  parseCanonicalUnsigned(trace.root, 'trace.root', 0xffff_ffffn);
  const finalValue = exactRationalFromWire(trace.final_value, 'trace.final_value');
  if (!Array.isArray(trace.entries) || trace.entries.length > Number(MAX_FDN_TRACE_ENTRIES)) {
    throw new Error('WASM FDN trace entries exceed the web trace limit');
  }
  for (const [index, entryValue] of trace.entries.entries()) {
    const entry = requireObject(entryValue, `trace.entries[${index}]`);
    const keys = Object.keys(entry);
    if (keys.length !== 1 || !FDN_TRACE_ENTRY_KINDS.has(keys[0])) {
      throw new Error(`WASM returned an invalid FDN trace entry at index ${index}`);
    }
  }
  assertLosslessTraceJson(trace.entries, 'WASM FDN trace');
  freezeTraceJson(trace);
  return { trace, finalValue };
}

function expressionRollResponse(result) {
  const body = requireObject(result, 'WASM FDN result');
  assertExactKeys(
    body,
    ['schema_version', 'fdn_version', 'value', 'snapshot', 'budget_usage', 'trace_usage', 'trace'],
    'WASM FDN result',
  );
  if (body.schema_version !== 1 || body.fdn_version !== 1) {
    throw new Error('WASM FDN result version is unsupported');
  }
  const value = exactRationalFromWire(body.value, 'FDN value');
  const snapshot = typedSnapshotFromWire(body.snapshot);
  const budgetValue = requireObject(body.budget_usage, 'WASM FDN budget usage');
  const budgetKeys = ['work_units', 'logical_draws', 'raw_rng_calls'];
  assertExactKeys(budgetValue, budgetKeys, 'WASM FDN budget usage');
  const budgetUsage = Object.fromEntries(
    budgetKeys.map((key) => [key, parseCanonicalUnsigned(budgetValue[key], `budget_usage.${key}`, U64_MAX)]),
  );
  if (budgetUsage.logical_draws > MAX_FDN_LOGICAL_DRAWS) {
    throw new Error('WASM FDN draw usage exceeds the web draw limit');
  }
  const traceUsageValue = requireObject(body.trace_usage, 'WASM FDN trace usage');
  assertExactKeys(traceUsageValue, ['entries'], 'WASM FDN trace usage');
  const traceUsage = Object.freeze({
    entries: parseCanonicalUnsigned(traceUsageValue.entries, 'trace_usage.entries', MAX_FDN_TRACE_ENTRIES),
  });
  const { trace, finalValue } = fdnTraceFromWire(body.trace);
  if (
    value.numerator !== finalValue.numerator ||
    value.denominator !== finalValue.denominator
  ) {
    throw new Error('WASM FDN result and trace final value disagree');
  }
  return Object.freeze({
    value,
    snapshot,
    budget_usage: Object.freeze(budgetUsage),
    trace_usage: traceUsage,
    trace,
  });
}

const FDN_NODE_KINDS = new Set(['integer', 'dice_pool', 'unary', 'binary', 'function_call']);
const FDN_UNARY_OPERATORS = new Set(['plus', 'minus']);
const FDN_BINARY_OPERATORS = new Set(['add', 'subtract', 'multiply', 'divide', 'remainder']);
const FDN_FUNCTIONS = new Set(['min', 'max', 'clamp', 'abs', 'floor', 'ceil', 'trunc', 'round']);
const FDN_CHILD_ROLES = new Set(['unary_operand', 'binary_left', 'binary_right', 'function_argument']);
const FDN_VOCABULARY_CATEGORIES = new Set([
  'literal', 'dice_pool', 'face_definition', 'selection', 'reroll', 'explosion',
  'face_bound', 'counting', 'comparison', 'count_shorthand', 'arithmetic', 'function',
  'delimiter', 'whitespace',
]);
const FDN_VOCABULARY_OPERANDS = new Set([
  'unsigned_integer', 'signed_integer', 'condition', 'numeric_expression', 'face_definition', 'face_list',
]);
const FDN_OPERAND_CARDINALITIES = new Set(['required', 'optional', 'one_or_more', 'zero_or_more']);

function metadataIndex(value, label, maximum = 0xffff_ffff) {
  if (!Number.isSafeInteger(value) || value < 0 || value > maximum) {
    throw new Error(`${label} is not a safe unsigned metadata index`);
  }
  return value;
}

function metadataString(value, label) {
  if (typeof value !== 'string') throw new Error(`${label} is not a string`);
  return value;
}

function metadataEnum(value, allowed, label) {
  if (typeof value !== 'string' || !allowed.has(value)) {
    throw new Error(`${label} is not a recognized FDN enum name`);
  }
  return value;
}

function metadataU32Decimal(value, label) {
  return parseCanonicalUnsigned(value, label, 0xffff_ffffn);
}

function expressionNodeDataFromWire(value, kind, label) {
  const tagged = requireObject(value, label);
  assertExactKeys(tagged, [kind], label);
  const payload = requireObject(tagged[kind], `${label}.${kind}`);
  assertLosslessTraceJson(payload, label);
  switch (kind) {
    case 'integer':
      assertExactKeys(payload, ['value'], `${label}.integer`);
      parseCanonicalSigned(payload.value, `${label}.integer.value`, I128_MIN, I128_MAX);
      break;
    case 'dice_pool': {
      assertExactKeys(payload, ['count', 'faces'], `${label}.dice_pool`);
      if (parseCanonicalUnsigned(payload.count, `${label}.dice_pool.count`, U64_MAX) === 0n) {
        throw new Error(`${label}.dice_pool.count must be positive`);
      }
      if (payload.faces !== 'custom') {
        const faces = requireObject(payload.faces, `${label}.dice_pool.faces`);
        assertExactKeys(faces, ['standard'], `${label}.dice_pool.faces`);
        const standard = requireObject(faces.standard, `${label}.dice_pool.faces.standard`);
        assertExactKeys(standard, ['sides'], `${label}.dice_pool.faces.standard`);
        if (parseCanonicalUnsigned(standard.sides, `${label}.dice_pool.faces.standard.sides`, U64_MAX) === 0n) {
          throw new Error(`${label}.dice_pool.faces.standard.sides must be positive`);
        }
      }
      break;
    }
    case 'unary':
      assertExactKeys(payload, ['operator', 'operand'], `${label}.unary`);
      metadataEnum(payload.operator, FDN_UNARY_OPERATORS, `${label}.unary.operator`);
      metadataU32Decimal(payload.operand, `${label}.unary.operand`);
      break;
    case 'binary':
      assertExactKeys(payload, ['operator', 'left', 'right'], `${label}.binary`);
      metadataEnum(payload.operator, FDN_BINARY_OPERATORS, `${label}.binary.operator`);
      metadataU32Decimal(payload.left, `${label}.binary.left`);
      metadataU32Decimal(payload.right, `${label}.binary.right`);
      break;
    case 'function_call':
      assertExactKeys(payload, ['function'], `${label}.function_call`);
      metadataEnum(payload.function, FDN_FUNCTIONS, `${label}.function_call.function`);
      break;
    default:
      throw new Error(`${label} has an unknown FDN node kind`);
  }
  return freezeTraceJson(tagged);
}

function expressionDetailsFromWire(value, kind, nodeId, label) {
  const details = requireDenseArray(value, label);
  const positions = new Map();
  let phase = 0;
  const output = details.map((entryValue, index) => {
    const entry = requireObject(entryValue, `${label}[${index}]`);
    const tags = Object.keys(entry);
    if (tags.length !== 1 || !['custom_face', 'modifier', 'argument'].includes(tags[0])) {
      throw new Error(`${label}[${index}] is not a recognized detail entry`);
    }
    const tag = tags[0];
    const allowed = kind === 'dice_pool'
      ? new Set(['custom_face', 'modifier'])
      : kind === 'function_call'
        ? new Set(['argument'])
        : new Set();
    if (!allowed.has(tag)) throw new Error(`${label}[${index}] is invalid for node kind ${kind}`);
    if (kind === 'dice_pool') {
      const nextPhase = tag === 'custom_face' ? 0 : 1;
      if (nextPhase < phase) throw new Error(`${label} detail kinds are out of native order`);
      phase = nextPhase;
    }

    const payload = requireObject(entry[tag], `${label}[${index}].${tag}`);
    assertLosslessTraceJson(payload, `${label}[${index}]`);
    assertExactKeys(payload, tag === 'custom_face'
      ? ['owner', 'position', 'value']
      : tag === 'modifier'
        ? ['owner', 'position', 'modifier']
        : ['owner', 'position', 'child'], `${label}[${index}].${tag}`);
    if (metadataU32Decimal(payload.owner, `${label}[${index}].owner`) !== BigInt(nodeId)) {
      throw new Error(`${label}[${index}] has the wrong owning node`);
    }
    const position = parseCanonicalUnsigned(payload.position, `${label}[${index}].position`, U64_MAX);
    const expectedPosition = positions.get(tag) ?? 0n;
    if (position !== expectedPosition) throw new Error(`${label}[${index}] has a non-dense detail position`);
    positions.set(tag, expectedPosition + 1n);
    if (tag === 'custom_face') {
      parseCanonicalSigned(payload.value, `${label}[${index}].value`, I128_MIN, I128_MAX);
    } else if (tag === 'argument') {
      metadataU32Decimal(payload.child, `${label}[${index}].child`);
    } else {
      const modifier = requireObject(payload.modifier, `${label}[${index}].modifier`);
      assertLosslessTraceJson(modifier, `${label}[${index}].modifier`);
    }
    return freezeTraceJson(entry);
  });
  return Object.freeze(output);
}

function expressionDescriptionFromWire(value) {
  const body = requireObject(value, 'WASM FDN expression description');
  assertExactKeys(body, ['fdn_version', 'root', 'measurements', 'nodes'], 'WASM FDN expression description');
  const fdnVersion = metadataIndex(body.fdn_version, 'FDN description version', 0xffff);
  if (fdnVersion !== 1) throw new Error('WASM FDN description version is unsupported');
  const measurementsValue = requireObject(body.measurements, 'WASM FDN measurements');
  const measurementKeys = [
    'structural_nodes', 'scalar_depth', 'minimum_logical_draws',
    'minimum_raw_rng_calls', 'maximum_logical_draws',
  ];
  assertExactKeys(measurementsValue, measurementKeys, 'WASM FDN measurements');
  const measurements = Object.freeze(Object.fromEntries(measurementKeys.map((key) => [
    key,
    measurementsValue[key] === null && key === 'maximum_logical_draws'
      ? null
      : parseCanonicalUnsigned(measurementsValue[key], `measurements.${key}`, U64_MAX),
  ])));
  const rows = requireDenseArray(body.nodes, 'WASM FDN description nodes');
  if (rows.length === 0) throw new Error('WASM FDN description has no nodes');
  const nodes = rows.map((rowValue, index) => {
    const label = `FDN description nodes[${index}]`;
    const row = requireObject(rowValue, label);
    assertExactKeys(row, ['id', 'kind', 'children', 'data', 'details'], label);
    const id = metadataIndex(row.id, `${label}.id`);
    if (id !== index) throw new Error('WASM FDN description node IDs are not dense and ordered');
    const kind = metadataEnum(row.kind, FDN_NODE_KINDS, `${label}.kind`);
    const children = requireDenseArray(row.children, `${label}.children`).map((childValue, childIndex) => {
      const childLabel = `${label}.children[${childIndex}]`;
      const child = requireObject(childValue, childLabel);
      assertExactKeys(child, ['node', 'role', 'argument_index'], childLabel);
      const node = metadataIndex(child.node, `${childLabel}.node`);
      const role = metadataEnum(child.role, FDN_CHILD_ROLES, `${childLabel}.role`);
      const argumentIndex = child.argument_index === null
        ? null
        : metadataIndex(child.argument_index, `${childLabel}.argument_index`);
      if ((role === 'function_argument') !== (argumentIndex !== null)) {
        throw new Error(`${childLabel} has an invalid argument index for its role`);
      }
      return Object.freeze({ node, role, argument_index: argumentIndex });
    });
    return Object.freeze({
      id,
      kind,
      children: Object.freeze(children),
      data: expressionNodeDataFromWire(row.data, kind, `${label}.data`),
      details: expressionDetailsFromWire(row.details, kind, id, `${label}.details`),
    });
  });
  const root = metadataIndex(body.root, 'FDN description root');
  if (root >= nodes.length) throw new Error('WASM FDN description root is outside its node list');
  for (const node of nodes) {
    for (const child of node.children) {
      if (child.node >= nodes.length) throw new Error('WASM FDN child is outside its node list');
    }
  }
  return Object.freeze({ fdn_version: fdnVersion, root, measurements, nodes: Object.freeze(nodes) });
}

function expressionVocabularyFromWire(value) {
  const body = requireObject(value, 'WASM FDN expression vocabulary');
  assertExactKeys(body, ['fdn_version', 'entries'], 'WASM FDN expression vocabulary');
  const fdnVersion = metadataIndex(body.fdn_version, 'FDN vocabulary version', 0xffff);
  if (fdnVersion !== 1) throw new Error('WASM FDN vocabulary version is unsupported');
  const entries = requireDenseArray(body.entries, 'WASM FDN vocabulary entries').map((entryValue, index) => {
    const label = `FDN vocabulary entries[${index}]`;
    const entry = requireObject(entryValue, label);
    assertExactKeys(entry, [
      'token', 'category', 'operands', 'operand_cardinalities', 'min_arity', 'max_arity',
      'precedence', 'aliases', 'contextual', 'description',
    ], label);
    const token = metadataString(entry.token, `${label}.token`);
    if (token.length === 0) throw new Error(`${label}.token must not be empty`);
    const category = metadataEnum(entry.category, FDN_VOCABULARY_CATEGORIES, `${label}.category`);
    const operands = requireDenseArray(entry.operands, `${label}.operands`).map((operand, operandIndex) =>
      metadataEnum(operand, FDN_VOCABULARY_OPERANDS, `${label}.operands[${operandIndex}]`));
    const operandCardinalities = requireDenseArray(
      entry.operand_cardinalities,
      `${label}.operand_cardinalities`,
    ).map((cardinality, operandIndex) =>
      metadataEnum(cardinality, FDN_OPERAND_CARDINALITIES, `${label}.operand_cardinalities[${operandIndex}]`));
    if (operands.length !== operandCardinalities.length) {
      throw new Error(`${label} operand and cardinality rows have different lengths`);
    }
    const minArity = metadataIndex(entry.min_arity, `${label}.min_arity`, 0xff);
    const maxArity = entry.max_arity === null
      ? null
      : metadataIndex(entry.max_arity, `${label}.max_arity`, 0xff);
    if (maxArity !== null && maxArity < minArity) throw new Error(`${label} has an invalid arity range`);
    const precedence = entry.precedence === null
      ? null
      : metadataIndex(entry.precedence, `${label}.precedence`, 0xff);
    const aliases = requireDenseArray(entry.aliases, `${label}.aliases`).map((alias, aliasIndex) =>
      metadataString(alias, `${label}.aliases[${aliasIndex}]`));
    if (typeof entry.contextual !== 'boolean') throw new Error(`${label}.contextual is not a boolean`);
    const description = metadataString(entry.description, `${label}.description`);
    return Object.freeze({
      token,
      category,
      operands: Object.freeze(operands),
      operand_cardinalities: Object.freeze(operandCardinalities),
      min_arity: minArity,
      max_arity: maxArity,
      precedence,
      aliases: Object.freeze(aliases),
      contextual: entry.contextual,
      description,
    });
  });
  return Object.freeze({ fdn_version: fdnVersion, entries: Object.freeze(entries) });
}

const PROFILE_VALUE_KINDS = new Set([
  'integer',
  'integer_list',
  'boolean',
  'optional_integer',
  'optional_integer_range',
]);

function profileResultSchemaVersion(value, label) {
  const version = parseCanonicalUnsigned(value, label, 0xffffn);
  if (version !== 1n) throw new Error(`${label} is unsupported`);
  return 1;
}

function profileIdentityFromWire(value) {
  const identity = requireObject(value, 'WASM profile identity');
  assertExactKeys(identity, ['namespace', 'identifier', 'version'], 'WASM profile identity');
  const version = parseCanonicalUnsigned(identity.version, 'profile_identity.version', 0xffff_ffffn);
  if (typeof identity.namespace !== 'string' || typeof identity.identifier !== 'string' || version === 0n) {
    throw new Error('WASM returned an invalid profile identity');
  }
  // The documented u32 caller version is exactly representable as a JS Number.
  return Object.freeze({
    namespace: identity.namespace,
    identifier: identity.identifier,
    version: Number(version),
  });
}

function profileValueFromWire(value, label) {
  const tagged = requireObject(value, label);
  const keys = Object.keys(tagged);
  if (keys.length !== 1 || !PROFILE_VALUE_KINDS.has(keys[0])) {
    throw new Error(`${label} is not a one-key known profile value`);
  }
  const kind = keys[0];
  assertExactKeys(tagged, [kind], label);
  const payload = tagged[kind];
  switch (kind) {
    case 'integer':
      return Object.freeze({ integer: parseCanonicalSigned(payload, `${label}.integer`, I128_MIN, I128_MAX) });
    case 'integer_list': {
      const entries = requireDenseArray(payload, `${label}.integer_list`);
      return Object.freeze({
        integer_list: Object.freeze(entries.map((entry, index) =>
          parseCanonicalSigned(entry, `${label}.integer_list[${index}]`, I128_MIN, I128_MAX))),
      });
    }
    case 'boolean':
      if (typeof payload !== 'boolean') throw new Error(`${label}.boolean is not a boolean`);
      return Object.freeze({ boolean: payload });
    case 'optional_integer':
      return Object.freeze({
        optional_integer: payload === null
          ? null
          : parseCanonicalSigned(payload, `${label}.optional_integer`, I128_MIN, I128_MAX),
      });
    case 'optional_integer_range':
      if (payload === null) return Object.freeze({ optional_integer_range: null });
      {
        const range = requireObject(payload, `${label}.optional_integer_range`);
        assertExactKeys(range, ['lower', 'upper'], `${label}.optional_integer_range`);
        return Object.freeze({
          optional_integer_range: Object.freeze({
            lower: parseCanonicalSigned(range.lower, `${label}.optional_integer_range.lower`, I128_MIN, I128_MAX),
            upper: parseCanonicalSigned(range.upper, `${label}.optional_integer_range.upper`, I128_MIN, I128_MAX),
          }),
        });
      }
    default:
      throw new Error(`${label} has an unknown profile value kind`);
  }
}

function profileEvaluationFromWire(value) {
  const evaluation = requireObject(value, 'WASM profile evaluation');
  assertExactKeys(
    evaluation,
    ['schema_version', 'profile_identity', 'derived_values', 'outputs', 'work_units'],
    'WASM profile evaluation',
  );
  const schemaVersion = profileResultSchemaVersion(
    evaluation.schema_version,
    'profile evaluation.schema_version',
  );
  const derivedValues = requireDenseArray(evaluation.derived_values, 'profile evaluation.derived_values');
  const outputs = requireDenseArray(evaluation.outputs, 'profile evaluation.outputs');
  return Object.freeze({
    schema_version: schemaVersion,
    profile_identity: profileIdentityFromWire(evaluation.profile_identity),
    derived_values: Object.freeze(derivedValues.map((entry, index) =>
      entry === null ? null : profileValueFromWire(entry, `profile evaluation.derived_values[${index}]`))),
    outputs: Object.freeze(outputs.map((entry, index) =>
      profileValueFromWire(entry, `profile evaluation.outputs[${index}]`))),
    work_units: parseCanonicalUnsigned(
      evaluation.work_units,
      'profile evaluation.work_units',
      MAX_PROFILE_EVALUATION_WORK_UNITS,
    ),
  });
}

function profileSamplingFromWire(value) {
  const sampling = requireObject(value, 'WASM profile sampling');
  assertExactKeys(
    sampling,
    ['schema_version', 'profile_identity', 'raw_values', 'traces', 'budget_usage', 'trace_usage'],
    'WASM profile sampling',
  );
  const schemaVersion = profileResultSchemaVersion(sampling.schema_version, 'profile sampling.schema_version');
  const rawPools = requireDenseArray(sampling.raw_values, 'profile sampling.raw_values');
  const rawValues = rawPools.map((pool, poolIndex) => {
    const values = requireDenseArray(pool, `profile sampling.raw_values[${poolIndex}]`);
    return Object.freeze(values.map((entry, valueIndex) =>
      parseCanonicalSigned(entry, `profile sampling.raw_values[${poolIndex}][${valueIndex}]`, I128_MIN, I128_MAX)));
  });
  const traces = requireDenseArray(sampling.traces, 'profile sampling.traces').map((entry) =>
    fdnTraceFromWire(entry).trace);
  const budgetValue = requireObject(sampling.budget_usage, 'profile sampling.budget_usage');
  const budgetKeys = ['work_units', 'logical_draws', 'raw_rng_calls'];
  assertExactKeys(budgetValue, budgetKeys, 'profile sampling.budget_usage');
  const budgetUsage = Object.freeze(Object.fromEntries(
    budgetKeys.map((key) => [key, parseCanonicalUnsigned(
      budgetValue[key],
      `profile sampling.budget_usage.${key}`,
      key === 'work_units'
        ? MAX_PROFILE_SAMPLE_WORK_UNITS
        : key === 'raw_rng_calls'
          ? MAX_PROFILE_SAMPLE_RAW_RNG_CALLS
          : U64_MAX,
    )]),
  ));
  if (budgetUsage.logical_draws > MAX_FDN_LOGICAL_DRAWS) {
    throw new Error('WASM profile logical draw usage exceeds the web draw limit');
  }
  const expectedLogicalDraws = rawValues.reduce(
    (total, pool) => total + BigInt(pool.length),
    0n,
  );
  if (budgetUsage.logical_draws !== expectedLogicalDraws) {
    throw new Error('WASM profile logical draw usage differs from retained raw values');
  }
  const traceUsageValue = requireObject(sampling.trace_usage, 'profile sampling.trace_usage');
  assertExactKeys(traceUsageValue, ['entries'], 'profile sampling.trace_usage');
  const traceEntries = parseCanonicalUnsigned(
    traceUsageValue.entries,
    'profile sampling.trace_usage.entries',
    MAX_FDN_TRACE_ENTRIES,
  );
  // Rust trace units are the flat FDN entries; `root` is only a node ID, not
  // an additional unit. Profile trace usage is cumulative across sample traces.
  const expectedTraceEntries = traces.reduce(
    (total, trace) => total + BigInt(trace.entries.length),
    0n,
  );
  if (traceEntries !== expectedTraceEntries) {
    throw new Error('WASM profile trace usage differs from retained trace entries');
  }
  return Object.freeze({
    schema_version: schemaVersion,
    profile_identity: profileIdentityFromWire(sampling.profile_identity),
    raw_values: Object.freeze(rawValues),
    traces: Object.freeze(traces),
    budget_usage: budgetUsage,
    trace_usage: Object.freeze({
      entries: traceEntries,
    }),
  });
}

function profileEvaluationResponse(result) {
  const body = requireObject(result, 'WASM profile evaluation result');
  assertExactKeys(body, ['evaluation'], 'WASM profile evaluation result');
  return Object.freeze({ evaluation: profileEvaluationFromWire(body.evaluation) });
}

function profileRollResponse(result) {
  const body = requireObject(result, 'WASM profile roll result');
  assertExactKeys(body, ['evaluation', 'sampling', 'snapshot'], 'WASM profile roll result');
  return Object.freeze({
    evaluation: profileEvaluationFromWire(body.evaluation),
    sampling: profileSamplingFromWire(body.sampling),
    snapshot: typedSnapshotFromWire(body.snapshot),
  });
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

  function requestExpressionAst(input) {
    try {
      return request(input);
    } catch (error) {
      if (
        error instanceof RangeError &&
        error.message === 'encoded WASM request exceeds the fixed input buffer'
      ) {
        throw new FourFaamWasmError(
          'resource_limit_exceeded',
          'encoded expression AST request exceeds the fixed input buffer',
        );
      }
      throw error;
    }
  }

  function probabilityRequest(operation, fields, limits) {
    const wireLimits = probabilityLimitsToWire(limits);
    const input = {
      abi_version: ABI_VERSION,
      op: operation,
      probability_version: 1,
      ...fields,
    };
    if (wireLimits !== undefined) input.limits = wireLimits;
    return request(input);
  }

  function createSnapshot(seed, stream = 0n) {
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
  }

  function createEntropySnapshot(options = {}) {
    const config = requireObject(options, 'options');
    rejectUnknownKeys(config, ['crypto', 'stream'], 'options');
    const streamOption = config.stream;
    const stream = streamOption === undefined ? 0n : streamOption;
    // Reject invalid stream values before inspecting a crypto getter or provider.
    requireBigInt(stream, 'stream', 0n, U64_MAX);

    let cryptoOption;
    try {
      cryptoOption = config.crypto;
    } catch {
      throw entropyAcquisitionFailed();
    }
    const seed = acquireEntropySeed(cryptoOption);
    const snapshot = createSnapshot(seed, stream);
    return Object.freeze({ seed, snapshot });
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
    /** Perform one checked, exact rational operation without rounding. */
    calculateExact(calculation) {
      const input = requireObject(calculation, 'calculation');
      const keys = Reflect.ownKeys(input);
      const operations = [
        'add', 'subtract', 'multiply', 'divide', 'remainder',
        'negate', 'absolute', 'scale', 'scale_percent',
      ];
      if (
        keys.length !== 1 ||
        typeof keys[0] !== 'string' ||
        !operations.includes(keys[0])
      ) {
        throw new TypeError('calculation must be a one-key known exact operation');
      }
      const operation = keys[0];
      assertExactOwnKeys(input, [operation], 'calculation');
      const fields = ['add', 'subtract', 'multiply', 'divide', 'remainder'].includes(operation)
        ? ['left', 'right']
        : operation === 'scale'
          ? ['value', 'multiplier']
          : operation === 'scale_percent'
            ? ['value', 'percentage']
            : ['value'];
      const operands = requireObject(input[operation], `calculation.${operation}`);
      assertExactOwnKeys(operands, fields, `calculation.${operation}`);
      const wireOperands = {};
      for (const field of fields) {
        wireOperands[field] = field === 'percentage'
          ? requireBigInt(operands[field], `calculation.${operation}.${field}`, I128_MIN, I128_MAX)
          : exactRationalToWire(operands[field], `calculation.${operation}.${field}`);
      }
      const result = request({
        abi_version: ABI_VERSION,
        op: 'calculate_exact',
        calculation: { [operation]: wireOperands },
      });
      return exactRationalFromWire(result, 'WASM exact calculation result');
    },
    createSnapshot,
    createEntropySnapshot,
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
    /** Analyze the exact finite law of equally likely standard dice. */
    probabilityStandardDice(count, sides, limits) {
      const countText = requireBigInt(count, 'count', 1n, U64_MAX);
      const sidesText = requireBigInt(sides, 'sides', 1n, U64_MAX);
      const countValue = BigInt(countText);
      const sidesValue = BigInt(sidesText);
      const result = probabilityRequest(
        'probability_standard_dice',
        { count: countText, sides: sidesText },
        limits,
      );
      return finiteProbabilityResultFromWire(
        result,
        standardProbabilityOutcome,
        countValue,
        countValue * sidesValue,
      );
    },
    /** Analyze sums over ordered, equally likely numeric face slots. */
    probabilityNumericFaces(count, faces, limits) {
      const countText = requireBigInt(count, 'count', 1n, U64_MAX);
      const faceValues = [];
      const wireFaces = probabilityFaceArrayToWire(faces, 'faces', (entry, label) => {
        const value = BigInt(requireBigInt(entry, label, I64_MIN, I64_MAX));
        faceValues.push(value);
        return value.toString(10);
      });
      const countValue = BigInt(countText);
      const minimumSum = countValue * faceValues.reduce((left, right) => left < right ? left : right);
      const maximumSum = countValue * faceValues.reduce((left, right) => left > right ? left : right);
      const minimum = minimumSum < I128_MIN ? I128_MIN : minimumSum;
      const maximum = maximumSum > I128_MAX ? I128_MAX : maximumSum;
      const result = probabilityRequest(
        'probability_numeric_faces',
        { count: countText, faces: wireFaces },
        limits,
      );
      return finiteProbabilityResultFromWire(result, numericProbabilityOutcome, minimum, maximum);
    },
    /** Analyze sums over ordered weighted numeric face slots. */
    probabilityWeightedNumericDice(count, faces, limits) {
      const countText = requireBigInt(count, 'count', 1n, U64_MAX);
      const plannedFaces = weightedProbabilityFacesToWire(faces);
      const countValue = BigInt(countText);
      const minimumFace = plannedFaces.values.reduce((left, right) => left < right ? left : right);
      const maximumFace = plannedFaces.values.reduce((left, right) => left > right ? left : right);
      const minimumSum = countValue * minimumFace;
      const maximumSum = countValue * maximumFace;
      const minimum = minimumSum < I128_MIN ? I128_MIN : minimumSum;
      const maximum = maximumSum > I128_MAX ? I128_MAX : maximumSum;
      const result = probabilityRequest(
        'probability_weighted_numeric_dice',
        { count: countText, faces: plannedFaces.faces },
        limits,
      );
      return finiteProbabilityResultFromWire(result, numericProbabilityOutcome, minimum, maximum);
    },
    /** Analyze exact probability mass by ordered weighted physical face position. */
    probabilityWeightedFacePositions(faces, limits) {
      const plannedFaces = weightedProbabilityFacesToWire(faces);
      const result = probabilityRequest(
        'probability_weighted_face_positions',
        { faces: plannedFaces.faces },
        limits,
      );
      return finiteProbabilityResultFromWire(
        result,
        positionProbabilityOutcome,
        0n,
        BigInt(plannedFaces.faces.length - 1),
      );
    },
    /** Analyze the exact finite FDN scalar distribution without sampling. */
    probabilityFiniteExpression(expression, rounding, limits) {
      const expressionFields = finiteExpressionInputToWire(expression, encoder);
      const roundingValue = roundingConfigToProbabilityWire(rounding);
      const fields = { ...expressionFields };
      if (roundingValue !== undefined) fields.rounding = roundingValue;
      const result = probabilityRequest('probability_finite_expression', fields, limits);
      return finiteProbabilityResultFromWire(
        result,
        exactRationalFromWire,
        undefined,
        undefined,
        exactRationalCompare,
      );
    },
    /** Query the canonical analytical law for one supported unbounded exploding die. */
    probabilityExplodingDie(die, query, limits) {
      const dieFields = explodingDieInputToWire(die, encoder);
      const queryFields = explodingDieQueryToWire(query);
      const result = probabilityRequest(
        'probability_exploding_die',
        { ...dieFields, ...queryFields },
        limits,
      );
      return explodingDieProbabilityResultFromWire(result, queryFields.query);
    },
    /** Analyze selected typed profile outputs without sampling or reevaluation. */
    probabilityFiniteProfile(profileJson, inputs, outputIds, limits) {
      preflightProfileJson(profileJson, encoder);
      const wireInputs = profileInputsToWire(inputs);
      const wireOutputIds = probabilityProfileOutputIdsToWire(outputIds);
      const result = probabilityRequest(
        'probability_finite_profile',
        { profile_json: profileJson, inputs: wireInputs, output_ids: wireOutputIds },
        limits,
      );
      return finiteProbabilityResultFromWire(
        result,
        (value, label) => probabilityProfileOutcomeFromWire(value, wireOutputIds, label),
        undefined,
        undefined,
        compareProbabilityProfileOutcomes,
      );
    },
    /** Analyze standard-profile 4Faam6 outcomes with exact typed marginals and expectations. */
    probabilityFourFaam6Statistics(configuration, percentages, limits) {
      const fields = { configuration: fourfaam6ConfigurationToWire(configuration) };
      if (percentages !== undefined) fields.percentages = fourfaam6PercentagesToWire(percentages);
      return fourFaam6ProbabilityStatisticsFromWire(
        probabilityRequest('probability_fourfaam6_statistics', fields, limits),
      );
    },
    /** Parse an FDN v1 expression and return its canonical core-formatted notation. */
    formatExpression(source) {
      preflightFdnSource(source, encoder);
      const result = request({ abi_version: ABI_VERSION, op: 'format_expression', source });
      const body = requireObject(result, 'WASM FDN format result');
      assertExactKeys(body, ['canonical'], 'WASM FDN format result');
      if (typeof body.canonical !== 'string') throw new Error('WASM returned a non-string canonical expression');
      return body.canonical;
    },
    /** Parse FDN v1 and return the native Phase 7 AST JSON text unchanged. */
    parseExpression(source) {
      preflightFdnSource(source, encoder);
      const result = request({ abi_version: ABI_VERSION, op: 'parse_expression', source });
      const body = requireObject(result, 'WASM FDN AST parse result');
      assertExactKeys(body, ['ast_json'], 'WASM FDN AST parse result');
      if (typeof body.ast_json !== 'string') {
        throw new Error('WASM returned a non-string native FDN AST');
      }
      preflightExpressionAstJson(body.ast_json, encoder);
      return body.ast_json;
    },
    /** Validate unchanged native Phase 7 AST JSON text. */
    validateExpressionAst(astJson) {
      preflightExpressionAstJson(astJson, encoder);
      const result = requestExpressionAst({
        abi_version: ABI_VERSION,
        op: 'validate_expression_ast',
        ast_json: astJson,
      });
      assertExactKeys(result, [], 'WASM FDN AST validation result');
    },
    /** Describe unchanged native AST JSON; metadata is projected by the core. */
    describeExpressionAst(astJson) {
      preflightExpressionAstJson(astJson, encoder);
      const result = requestExpressionAst({
        abi_version: ABI_VERSION,
        op: 'describe_expression_ast',
        ast_json: astJson,
      });
      return expressionDescriptionFromWire(result);
    },
    /** Return the core's ordered FDN vocabulary and its native signatures. */
    expressionVocabulary() {
      const result = request({ abi_version: ABI_VERSION, op: 'expression_vocabulary' });
      return expressionVocabularyFromWire(result);
    },
    /** Roll an unchanged native Phase 7 AST with explicit snapshot state. */
    rollExpressionAst(snapshot, astJson) {
      preflightExpressionAstJson(astJson, encoder);
      const wireSnapshot = snapshotInputToWire(snapshot);
      const result = requestExpressionAst({
        abi_version: ABI_VERSION,
        op: 'roll_expression_ast',
        ast_json: astJson,
        snapshot: wireSnapshot,
      });
      return expressionRollResponse(result);
    },
    /** Roll FDN with explicit snapshot state; failures return no advanced snapshot. */
    rollExpression(snapshot, source) {
      preflightFdnSource(source, encoder);
      const wireSnapshot = snapshotInputToWire(snapshot);
      const result = request({
        abi_version: ABI_VERSION,
        op: 'roll_expression',
        snapshot: wireSnapshot,
        source,
      });
      return expressionRollResponse(result);
    },
    /** Evaluate an unchanged native Phase 7 profile JSON text with ordered manual bindings. */
    evaluateProfile(profileJson, inputs, bindings) {
      preflightProfileJson(profileJson, encoder);
      const wireInputs = profileInputsToWire(inputs);
      const wireBindings = profileBindingsToWire(bindings);
      const result = request({
        abi_version: ABI_VERSION,
        op: 'evaluate_profile',
        profile_json: profileJson,
        inputs: wireInputs,
        bindings: wireBindings,
      });
      return profileEvaluationResponse(result);
    },
    /** Sample a native Phase 7 profile from explicit snapshot state and return continuation state. */
    rollProfile(snapshot, profileJson, inputs) {
      preflightProfileJson(profileJson, encoder);
      const wireSnapshot = snapshotInputToWire(snapshot);
      const wireInputs = profileInputsToWire(inputs);
      const result = request({
        abi_version: ABI_VERSION,
        op: 'roll_profile',
        profile_json: profileJson,
        inputs: wireInputs,
        snapshot: wireSnapshot,
      });
      return profileRollResponse(result);
    },
    /** Resolve explicit ordered [Gold, White, Black, Red] faces without sampling. */
    resolveFourFaam6(faces, configuration, percentages) {
      const wireRequest = {
        abi_version: ABI_VERSION,
        op: 'resolve_fourfaam6',
        faces: fourfaam6FacesToWire(faces),
        configuration: fourfaam6ConfigurationToWire(configuration),
      };
      if (percentages !== undefined) {
        wireRequest.percentages = fourfaam6PercentagesToWire(percentages);
      }
      return fourfaam6Response(request(wireRequest), false);
    },
    /** Sample the standard 4d6 pool from explicit RNG state and return continuation state. */
    rollFourFaam6(snapshot, configuration, percentages) {
      const wireRequest = {
        abi_version: ABI_VERSION,
        op: 'roll_fourfaam6',
        snapshot: snapshotInputToWire(snapshot),
        configuration: fourfaam6ConfigurationToWire(configuration),
      };
      if (percentages !== undefined) {
        wireRequest.percentages = fourfaam6PercentagesToWire(percentages);
      }
      return fourfaam6Response(request(wireRequest), true);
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
