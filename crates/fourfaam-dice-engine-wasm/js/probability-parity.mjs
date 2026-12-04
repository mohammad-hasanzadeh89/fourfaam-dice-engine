import { FourFaamWasmError } from './index.mjs';

const USAGE_KEYS = Object.freeze([
  'peak_distribution_entries',
  'peak_intermediate_states',
  'elementary_operations',
  'peak_estimated_memory_bytes',
]);
const USAGE_LIMITS = Object.freeze({
  peak_distribution_entries: 100_000n,
  peak_intermediate_states: 1_000_000n,
  elementary_operations: 10_000_000n,
  peak_estimated_memory_bytes: 64n * 1024n * 1024n,
});
const U64_MAX = (1n << 64n) - 1n;

function invariant(condition, message) {
  if (!condition) throw new Error(`probability parity: ${message}`);
}

function object(value, label) {
  invariant(value !== null && typeof value === 'object' && !Array.isArray(value), `${label} must be an object`);
  return value;
}

function canonicalInteger(value, label, signed = false) {
  invariant(typeof value === 'string', `${label} must use a decimal string`);
  invariant(
    (signed ? /^(?:0|[1-9][0-9]*|-[1-9][0-9]*)$/ : /^(?:0|[1-9][0-9]*)$/).test(value),
    `${label} is not a canonical decimal integer`,
  );
  return BigInt(value);
}

function limitsFromWire(limits) {
  if (limits === undefined) return undefined;
  return Object.fromEntries(Object.entries(object(limits, 'limits')).map(([key, value]) => [
    key,
    canonicalInteger(value, `limits.${key}`),
  ]));
}

function typedProfileInputs(inputs) {
  invariant(Array.isArray(inputs), 'profile inputs must be an array');
  return inputs.map((input, index) => {
    object(input, `inputs[${index}]`);
    const keys = Object.keys(input);
    invariant(keys.length === 1, `inputs[${index}] must have one tag`);
    const [kind] = keys;
    if (kind === 'integer' || kind === 'optional_integer') {
      return { [kind]: input[kind] === null ? null : canonicalInteger(input[kind], `inputs[${index}].${kind}`, true) };
    }
    if (kind === 'integer_list') {
      invariant(Array.isArray(input[kind]), `inputs[${index}].integer_list must be an array`);
      return { [kind]: input[kind].map((value, valueIndex) => canonicalInteger(value, `inputs[${index}].integer_list[${valueIndex}]`, true)) };
    }
    if (kind === 'optional_integer_range') {
      const range = object(input[kind], `inputs[${index}].optional_integer_range`);
      return { [kind]: {
        start: range.start === null ? null : canonicalInteger(range.start, `inputs[${index}].range.start`, true),
        end: range.end === null ? null : canonicalInteger(range.end, `inputs[${index}].range.end`, true),
      } };
    }
    if (kind === 'boolean') return { boolean: input.boolean };
    throw new Error(`probability parity: unknown profile input tag ${kind}`);
  });
}

function typedFourFaam6Configuration(configuration) {
  const value = object(configuration, 'configuration');
  const output = { ...value };
  output.target_difficulty = canonicalInteger(value.target_difficulty, 'configuration.target_difficulty', true);
  for (const field of ['modifiers', 'advantage_sources', 'independent_shifts']) {
    invariant(Array.isArray(value[field]), `configuration.${field} must be an array`);
    output[field] = value[field].map((entry, index) => canonicalInteger(entry, `configuration.${field}[${index}]`, true));
  }
  if (value.combined_shift_limit !== null) {
    const limit = object(value.combined_shift_limit, 'configuration.combined_shift_limit');
    output.combined_shift_limit = { ...limit };
    for (const key of ['maximum', 'lower', 'upper']) {
      if (Object.hasOwn(limit, key)) {
        output.combined_shift_limit[key] = canonicalInteger(limit[key], `configuration.combined_shift_limit.${key}`, true);
      }
    }
  }
  return output;
}

function typedPercentages(percentages) {
  if (percentages === undefined) return undefined;
  const value = object(percentages, 'percentages');
  const output = {};
  for (const field of ['direct', 'saving_throw']) {
    invariant(Array.isArray(value[field]), `percentages.${field} must be an array`);
    output[field] = value[field].map((entry, index) => canonicalInteger(entry, `percentages.${field}[${index}]`, true));
  }
  return output;
}

function invoke(engine, testCase) {
  const args = object(testCase.args, `${testCase.id}.args`);
  const limits = limitsFromWire(args.limits);
  switch (testCase.op) {
    case 'probability_standard_dice':
      return engine.probabilityStandardDice(
        canonicalInteger(args.count, `${testCase.id}.count`),
        canonicalInteger(args.sides, `${testCase.id}.sides`),
        limits,
      );
    case 'probability_numeric_faces':
      return engine.probabilityNumericFaces(
        canonicalInteger(args.count, `${testCase.id}.count`),
        args.faces.map((value, index) => canonicalInteger(value, `${testCase.id}.faces[${index}]`, true)),
        limits,
      );
    case 'probability_weighted_numeric_dice':
      return engine.probabilityWeightedNumericDice(
        canonicalInteger(args.count, `${testCase.id}.count`),
        args.faces.map((face, index) => ({
          value: canonicalInteger(face.value, `${testCase.id}.faces[${index}].value`, true),
          weight: canonicalInteger(face.weight, `${testCase.id}.faces[${index}].weight`),
        })),
        limits,
      );
    case 'probability_weighted_face_positions':
      return engine.probabilityWeightedFacePositions(
        args.faces.map((face, index) => ({
          value: canonicalInteger(face.value, `${testCase.id}.faces[${index}].value`, true),
          weight: canonicalInteger(face.weight, `${testCase.id}.faces[${index}].weight`),
        })),
        limits,
      );
    case 'probability_finite_expression': {
      const expression = Object.hasOwn(args, 'source')
        ? { source: args.source }
        : { ast_json: args.ast_json };
      return engine.probabilityFiniteExpression(expression, undefined, limits);
    }
    case 'probability_exploding_die': {
      const query = { query: args.query };
      if (Object.hasOwn(args, 'outcome')) query.outcome = canonicalInteger(args.outcome, `${testCase.id}.outcome`);
      return engine.probabilityExplodingDie(
        { sides: canonicalInteger(args.sides, `${testCase.id}.sides`) },
        query,
        limits,
      );
    }
    case 'probability_finite_profile':
      return engine.probabilityFiniteProfile(
        args.profile_json,
        typedProfileInputs(args.inputs),
        args.output_ids,
        limits,
      );
    case 'probability_fourfaam6_statistics':
      return engine.probabilityFourFaam6Statistics(
        typedFourFaam6Configuration(args.configuration),
        typedPercentages(args.percentages),
        limits,
      );
    default:
      throw new Error(`probability parity: unsupported operation ${testCase.op}`);
  }
}

function usageFor(value, label) {
  object(value, `${label}.usage`);
  const keys = Object.keys(value).sort();
  invariant(JSON.stringify(keys) === JSON.stringify([...USAGE_KEYS].sort()), `${label}.usage has an unexpected shape`);
  const counters = {};
  for (const key of USAGE_KEYS) {
    const counter = value[key];
    invariant(typeof counter === 'bigint' && counter >= 0n && counter <= U64_MAX, `${label}.usage.${key} is not a u64 bigint`);
    invariant(counter <= USAGE_LIMITS[key], `${label}.usage.${key} exceeds the documented default budget`);
    counters[key] = counter.toString(10);
  }
  return counters;
}

function jsonSafe(value, omitUsage = false) {
  if (typeof value === 'bigint') return value.toString(10);
  if (value === null || typeof value === 'string' || typeof value === 'boolean') return value;
  if (typeof value === 'number') {
    invariant(Number.isSafeInteger(value), 'result contains a non-safe JSON number');
    return value;
  }
  if (Array.isArray(value)) return value.map((entry) => jsonSafe(entry, omitUsage));
  object(value, 'result value');
  const output = {};
  for (const key of Object.keys(value)) {
    if (omitUsage && key === 'usage') continue;
    output[key] = jsonSafe(value[key], omitUsage);
  }
  return output;
}

function stable(value) {
  if (Array.isArray(value)) return `[${value.map(stable).join(',')}]`;
  if (value !== null && typeof value === 'object') {
    return `{${Object.keys(value).sort().map((key) => `${JSON.stringify(key)}:${stable(value[key])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

function compare(actual, expected, label) {
  invariant(stable(actual) === stable(expected), `${label} differs from the native fixture`);
}

function checkUsage(result, op, label) {
  const hasUsage = Object.hasOwn(object(result, label), 'usage');
  const expectedUsage = op !== 'probability_exploding_die';
  invariant(hasUsage === expectedUsage, `${label} has an unexpected usage-presence shape`);
  return hasUsage
    ? {
      checked: true,
      fields: USAGE_KEYS.slice(),
      ranges: Object.fromEntries(USAGE_KEYS.map((key) => [key, { minimum: '0', maximum: USAGE_LIMITS[key].toString(10) }])),
      counters: usageFor(result.usage, label),
    }
    : { checked: true, fields: [], ranges: {}, counters: {} };
}

function checkPmfLaw(result, label) {
  invariant(result.probability_version === 1, `${label} has the wrong probability version`);
  invariant(Array.isArray(result.rows), `${label}.rows must be an array`);
  const checkFraction = (fraction, name) => {
    object(fraction, name);
    invariant(
      typeof fraction.numerator === 'bigint' && typeof fraction.denominator === 'bigint' && fraction.denominator > 0n,
      `${name} must use typed exact integers with a positive denominator`,
    );
  };
  checkFraction(result.failure_mass, `${label}.failure_mass`);
  for (let index = 0; index < result.rows.length; index += 1) {
    checkFraction(result.rows[index].mass, `${label}.rows[${index}].mass`);
  }
}

function checkStatisticsLaw(result, label) {
  invariant(result.probability_version === 1, `${label} has the wrong probability version`);
  const checkArray = (entries, length, name) => {
    invariant(Array.isArray(entries) && entries.length === length, `${name} must contain ${length} values`);
    entries.forEach((entry, index) => {
      object(entry, `${name}[${index}]`);
      invariant(
        typeof entry.numerator === 'bigint' && typeof entry.denominator === 'bigint' && entry.denominator > 0n,
        `${name}[${index}] must use typed exact integers with a positive denominator`,
      );
    });
  };
  invariant(Array.isArray(result.joint) && result.joint.length === 3, `${label}.joint must have three natural-event rows`);
  result.joint.forEach((row, index) => checkArray(row, 8, `${label}.joint[${index}]`));
  checkArray(result.natural, 3, `${label}.natural`);
  checkArray(result.initial, 8, `${label}.initial`);
  checkArray(result.final, 8, `${label}.final`);
  checkArray([result.failure_mass], 1, `${label}.failure_mass`);
  checkArray([result.expected_direct_percentage], 1, `${label}.expected_direct_percentage`);
  checkArray([result.expected_saving_throw_percentage], 1, `${label}.expected_saving_throw_percentage`);
}

function callOversizedResponse(engine) {
  const faces = Array.from({ length: 1_024 }, (_, index) => BigInt(index));
  try {
    engine.probabilityNumericFaces(1n, faces);
  } catch (error) {
    invariant(error instanceof FourFaamWasmError, 'oversized response did not use FourFaamWasmError');
    invariant(error.code === 'resource_limit_exceeded', `oversized response returned ${error.code}, expected resource_limit_exceeded`);
    const recovery = engine.probabilityStandardDice(1n, 2n);
    checkUsage(recovery, 'probability_standard_dice', 'oversized-response recovery');
    const semantic = jsonSafe(recovery, true);
    const expected = {
      probability_version: 1,
      rows: [
        { outcome: '1', mass: { numerator: '1', denominator: '2' } },
        { outcome: '2', mass: { numerator: '1', denominator: '2' } },
      ],
      failure_mass: { numerator: '0', denominator: '1' },
    };
    compare(semantic, expected, 'oversized-response recovery result');
    return {
      oversized_response_error: { code: error.code, bounded: true },
      recovery: { status: 'matched', result: semantic },
    };
  }
  throw new Error('probability parity: oversized response unexpectedly succeeded');
}

function legacySentinel(engine) {
  const seed = Uint8Array.from({ length: 32 }, (_, index) => index);
  const initial = engine.createSnapshot(seed);
  const rolled = engine.rollDice(initial, 4n, 6n);
  const values = rolled.values.map((value) => value.toString(10));
  const expected = ['3', '2', '2', '5'];
  compare(values, expected, 'legacy deterministic roll sentinel');
  invariant(initial.word_position === 0n && initial.stream === 0n, 'legacy input snapshot was unexpectedly mutated');
  return {
    status: 'matched',
    operation: 'rollDice(4d6)',
    seed_hex: Array.from(seed, (byte) => byte.toString(16).padStart(2, '0')).join(''),
    stream: '0',
    values,
    input_snapshot_unchanged: true,
  };
}

/** Run H6A native semantic cases through the public host-neutral WASM bindings. */
export function runProbabilityParity(engine, manifest) {
  invariant(engine && typeof engine === 'object', 'engine binding is missing');
  invariant(manifest?.fixture_version === 1 && Array.isArray(manifest.cases), 'unsupported native fixture manifest');
  const seen = new Set();
  const cases = manifest.cases.map((testCase) => {
    object(testCase, 'fixture case');
    invariant(typeof testCase.id === 'string' && testCase.id.length > 0, 'fixture case has no id');
    invariant(!seen.has(testCase.id), `duplicate fixture case id ${testCase.id}`);
    seen.add(testCase.id);
    object(testCase.expected, `${testCase.id}.expected`);
    if (Object.hasOwn(testCase.expected, 'error_code')) {
      invariant(Object.keys(testCase.expected).length === 1, `${testCase.id} has malformed expected error`);
      try {
        invoke(engine, testCase);
      } catch (error) {
        invariant(error instanceof FourFaamWasmError, `${testCase.id} did not return FourFaamWasmError`);
        invariant(error.code === testCase.expected.error_code, `${testCase.id} returned ${error.code}, expected ${testCase.expected.error_code}`);
        return {
          id: testCase.id,
          op: testCase.op,
          status: 'matched',
          expected_error_code: testCase.expected.error_code,
          actual_error_code: error.code,
        };
      }
      throw new Error(`probability parity: ${testCase.id} unexpectedly succeeded`);
    }
    invariant(Object.keys(testCase.expected).length === 1 && Object.hasOwn(testCase.expected, 'result'), `${testCase.id} has malformed expected result`);
    const typed = invoke(engine, testCase);
    const usage = checkUsage(typed, testCase.op, testCase.id);
    if (testCase.op === 'probability_fourfaam6_statistics') checkStatisticsLaw(typed, testCase.id);
    else if (testCase.op !== 'probability_exploding_die') checkPmfLaw(typed, testCase.id);
    const semantic = jsonSafe(typed, true);
    compare(semantic, testCase.expected.result, testCase.id);
    return {
      id: testCase.id,
      op: testCase.op,
      status: 'matched',
      expected: testCase.expected.result,
      actual: semantic,
      usage,
    };
  });
  const transport = callOversizedResponse(engine);
  const legacy = legacySentinel(engine);
  return {
    runner_version: 1,
    fixture_version: manifest.fixture_version,
    fixture_case_count: cases.length,
    cases,
    oversized_response: transport.oversized_response_error,
    oversized_response_recovery: transport.recovery,
    legacy_deterministic_sentinel: legacy,
  };
}
