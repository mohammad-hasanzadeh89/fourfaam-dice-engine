#!/usr/bin/env node
// Standalone public-JS-API benchmark for an explicit release bare-WASM artifact.
// Setup and validation/reporting are outside each synchronous call timer.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { createFourFaamDiceEngine, FourFaamWasmError } from './index.mjs';

const WARMUP_RUNS = 3;
const MEASURED_RUNS = 15;
const MAX_WASM_BYTES = 128 * 1024 * 1024;
const MAX_MANIFEST_BYTES = 4 * 1024 * 1024;
const DEFAULT_LIMITS = Object.freeze({
  max_distribution_entries: 100_000n,
  max_intermediate_states: 1_000_000n,
  max_elementary_operations: 10_000_000n,
  max_numerator_denominator_bits: 65_536n,
  max_estimated_memory_bytes: 64n * 1024n * 1024n,
});
const USAGE_LIMIT_KEYS = Object.freeze({
  peak_distribution_entries: 'max_distribution_entries',
  peak_intermediate_states: 'max_intermediate_states',
  elementary_operations: 'max_elementary_operations',
  peak_estimated_memory_bytes: 'max_estimated_memory_bytes',
});

function usage() {
  return 'usage: node probability-benchmark-node.mjs --wasm FILE --manifest FILE';
}

function parseArgs(argv) {
  const parsed = new Map();
  for (let index = 0; index < argv.length; index += 1) {
    const option = argv[index];
    if (!['--wasm', '--manifest'].includes(option) || parsed.has(option)) {
      throw new Error(`${usage()}\nunknown or repeated option: ${option}`);
    }
    const value = argv[index + 1];
    if (!value || value.startsWith('--')) throw new Error(`${usage()}\nmissing value for ${option}`);
    parsed.set(option, value);
    index += 1;
  }
  if (!parsed.has('--wasm') || !parsed.has('--manifest')) throw new Error(usage());
  return {
    wasmPath: resolve(parsed.get('--wasm')),
    manifestPath: resolve(parsed.get('--manifest')),
  };
}

function sha256(bytes) {
  return createHash('sha256').update(bytes).digest('hex');
}

function decimalObject(value) {
  return Object.fromEntries(Object.entries(value).map(([key, amount]) => [key, amount.toString(10)]));
}

function fraction(value, label, { nonnegative = true } = {}) {
  assert.ok(value !== null && typeof value === 'object', `${label} must be a typed exact fraction`);
  assert.equal(typeof value.numerator, 'bigint', `${label}.numerator must be bigint`);
  assert.equal(typeof value.denominator, 'bigint', `${label}.denominator must be bigint`);
  assert.ok(value.denominator > 0n, `${label}.denominator must be positive`);
  if (nonnegative) assert.ok(value.numerator >= 0n, `${label}.numerator must be nonnegative`);
  return { numerator: value.numerator, denominator: value.denominator };
}

function gcd(left, right) {
  let a = left < 0n ? -left : left;
  let b = right < 0n ? -right : right;
  while (b !== 0n) [a, b] = [b, a % b];
  return a;
}

function addFractions(left, right) {
  const numerator = left.numerator * right.denominator + right.numerator * left.denominator;
  const denominator = left.denominator * right.denominator;
  const divisor = gcd(numerator, denominator);
  return { numerator: numerator / divisor, denominator: denominator / divisor };
}

function assertFractionEquals(actual, numerator, denominator, label) {
  const value = fraction(actual, label, { nonnegative: numerator >= 0n });
  assert.equal(value.numerator * denominator, numerator * value.denominator, `${label}.numerator`);
}

function assertFractionSumEquals(values, numerator, denominator, label) {
  const sum = values.reduce(
    (total, value, index) => addFractions(total, fraction(value, `${label}[${index}]`)),
    { numerator: 0n, denominator: 1n },
  );
  assert.equal(sum.numerator * denominator, numerator * sum.denominator, `${label} exact total`);
}

function assertUsage(usage, limits, label) {
  assert.ok(usage !== null && typeof usage === 'object', `${label} usage must be present`);
  for (const [counter, limitKey] of Object.entries(USAGE_LIMIT_KEYS)) {
    assert.equal(typeof usage[counter], 'bigint', `${label}.usage.${counter} must be bigint`);
    assert.ok(usage[counter] >= 0n, `${label}.usage.${counter} must be nonnegative`);
    assert.ok(usage[counter] <= limits[limitKey], `${label}.usage.${counter} must fit ${limitKey}`);
  }
  return decimalObject(usage);
}

function assertFiniteResult(result, label) {
  assert.equal(result.probability_version, 1, `${label} probability version`);
  assert.ok(Array.isArray(result.rows), `${label}.rows must be an array`);
  assert.ok(result.rows.length > 0, `${label}.rows must not be empty`);
  fraction(result.failure_mass, `${label}.failure_mass`);
  for (let index = 0; index < result.rows.length; index += 1) {
    fraction(result.rows[index].mass, `${label}.rows[${index}].mass`);
  }
  assertFractionSumEquals(
    [...result.rows.map(({ mass }) => mass), result.failure_mass],
    1n,
    1n,
    `${label} successful plus failure mass`,
  );
}

function expectSuccess(observed, validate) {
  assert.equal(observed.error, undefined, `public API unexpectedly failed: ${observed.error?.stack || observed.error}`);
  validate(observed.value);
  return observed.value;
}

function expectWasmError(observed, { code, message }, label) {
  assert.equal(observed.value, undefined, `${label} unexpectedly succeeded`);
  assert.ok(observed.error instanceof FourFaamWasmError, `${label} must be a FourFaamWasmError`);
  assert.equal(observed.error.code, code, `${label} error code`);
  assert.equal(observed.error.message, message, `${label} error kind/message`);
  return { code: observed.error.code, message: observed.error.message };
}

function timedCall(call) {
  let value;
  let error;
  const start = process.hrtime.bigint();
  try {
    value = call();
  } catch (caught) {
    error = caught;
  }
  const elapsed = process.hrtime.bigint() - start;
  return { value, error, elapsed };
}

function timingSummary(samples) {
  assert.equal(samples.length, MEASURED_RUNS, 'measured sample count');
  const sorted = [...samples].sort((left, right) => (left < right ? -1 : left > right ? 1 : 0));
  return {
    unit: 'ns',
    min: sorted[0].toString(10),
    median: sorted[Math.floor(sorted.length / 2)].toString(10),
    max: sorted[sorted.length - 1].toString(10),
  };
}

function benchmarkSuccess({ call, validate }) {
  const samples = [];
  let last;
  for (let index = 0; index < WARMUP_RUNS + MEASURED_RUNS; index += 1) {
    const observed = timedCall(call);
    last = expectSuccess(observed, validate);
    if (index >= WARMUP_RUNS) samples.push(observed.elapsed);
  }
  return { last, timing_ns: timingSummary(samples) };
}

function reportBudgets(supplied = undefined) {
  const effective = { ...DEFAULT_LIMITS, ...(supplied || {}) };
  return {
    effective: decimalObject(effective),
    supplied_to_call: supplied === undefined ? null : decimalObject(supplied),
  };
}

function assertStandard2d6(result) {
  assertFiniteResult(result, '2d6');
  assert.equal(result.rows.length, 11, '2d6 support size');
  const masses = [
    [1n, 36n], [1n, 18n], [1n, 12n], [1n, 9n], [5n, 36n], [1n, 6n],
    [5n, 36n], [1n, 9n], [1n, 12n], [1n, 18n], [1n, 36n],
  ];
  result.rows.forEach((row, index) => {
    assert.equal(row.outcome, BigInt(index + 2), `2d6 outcome[${index}]`);
    assertFractionEquals(row.mass, masses[index][0], masses[index][1], `2d6 mass[${index}]`);
  });
  assertFractionEquals(result.failure_mass, 0n, 1n, '2d6 failure mass');
}

function assertComposedScalar(result) {
  assertFiniteResult(result, 'composed scalar');
  assert.equal(result.rows.length, 2, 'composed scalar support size');
  assert.deepEqual(result.rows.map(({ outcome }) => outcome), [
    { numerator: 0n, denominator: 1n },
    { numerator: 1n, denominator: 1n },
  ], 'composed scalar sorted exact outcomes');
  assertFractionEquals(result.rows[0].mass, 1n, 4n, 'composed scalar mass at zero');
  assertFractionEquals(result.rows[1].mass, 3n, 4n, 'composed scalar mass at one');
  assertFractionEquals(result.failure_mass, 0n, 1n, 'composed scalar failure mass');
}

function assertExplodingD2Point257(result) {
  assert.equal(result.probability_version, 1, 'exploding d2 probability version');
  assert.equal(result.range.minimum, 1n, 'exploding d2 minimum');
  assert.equal(result.range.maximum, null, 'exploding d2 is unbounded');
  // d2 point 257 has 128 added explosions and the final one, hence 2^-129.
  assertFractionEquals(result.value, 1n, 1n << 129n, 'exploding d2 point 257');
}

function assertRepeatedProfile(result, caseId) {
  assertFiniteResult(result, caseId);
  assert.equal(result.rows.length, 2, 'repeated-output profile row count');
  const [one, three] = result.rows;
  assert.deepEqual(one.outcome, [{ integer: 1n }, { integer: 1n }], 'repeated output value one');
  assert.deepEqual(three.outcome, [{ integer: 3n }, { integer: 3n }], 'repeated output value three');
  assertFractionEquals(one.mass, 2n, 3n, 'repeated-output profile mass at one');
  assertFractionEquals(three.mass, 1n, 3n, 'repeated-output profile mass at three');
  assertFractionEquals(result.failure_mass, 0n, 1n, 'repeated-output profile failure mass');
}

function assertDefaultTd14(result) {
  assert.equal(result.probability_version, 1, 'default TD14 probability version');
  assert.ok(Array.isArray(result.joint) && result.joint.length === 3, 'TD14 joint natural axis');
  result.joint.forEach((row, naturalIndex) => {
    assert.ok(Array.isArray(row) && row.length === 8, `TD14 joint tier axis ${naturalIndex}`);
    row.forEach((mass, tierIndex) => fraction(mass, `TD14 joint[${naturalIndex}][${tierIndex}]`));
  });
  assert.ok(Array.isArray(result.natural) && result.natural.length === 3, 'TD14 natural marginal shape');
  assert.ok(Array.isArray(result.initial) && result.initial.length === 8, 'TD14 initial-tier shape');
  assert.ok(Array.isArray(result.final) && result.final.length === 8, 'TD14 final-tier shape');
  result.natural.forEach((mass, index) => fraction(mass, `TD14 natural[${index}]`));
  result.initial.forEach((mass, index) => fraction(mass, `TD14 initial[${index}]`));
  result.final.forEach((mass, index) => fraction(mass, `TD14 final[${index}]`));
  fraction(result.failure_mass, 'TD14 failure_mass');
  fraction(result.expected_direct_percentage, 'TD14 expected_direct_percentage', { nonnegative: false });
  fraction(result.expected_saving_throw_percentage, 'TD14 expected_saving_throw_percentage', { nonnegative: false });

  // Baseline tier counts are independently fixed by the core exhaustive-reference test.
  const baselineTierCounts = [63n, 181n, 172n, 163n, 218n, 218n, 218n, 63n];
  const baselineRollCount = 1_296n;
  result.initial.forEach((mass, index) => {
    assertFractionEquals(mass, baselineTierCounts[index], baselineRollCount, `TD14 initial-tier count ${index}`);
  });
  result.final.forEach((mass, index) => {
    assertFractionEquals(mass, baselineTierCounts[index], baselineRollCount, `TD14 final-tier count ${index}`);
  });
  assertFractionEquals(
    result.expected_direct_percentage,
    54_805n,
    648n,
    'TD14 expected direct percentage',
  );
  assertFractionEquals(
    result.expected_saving_throw_percentage,
    52_085n,
    648n,
    'TD14 expected saving-throw percentage',
  );

  const jointTotal = result.joint.flat();
  assertFractionSumEquals(jointTotal, 1n, 1n, 'TD14 successful joint mass');
  assertFractionEquals(result.failure_mass, 0n, 1n, 'TD14 failure mass');
  assertFractionSumEquals(result.natural, 1n, 1n, 'TD14 natural marginal');
  assertFractionSumEquals(result.initial, 1n, 1n, 'TD14 initial-tier marginal');
  assertFractionSumEquals(result.final, 1n, 1n, 'TD14 final-tier marginal');
  result.natural.forEach((mass, naturalIndex) => {
    assertFractionSumEquals(result.joint[naturalIndex], mass.numerator, mass.denominator, `TD14 natural marginal ${naturalIndex}`);
  });
  result.final.forEach((mass, tierIndex) => {
    const column = result.joint.map((row) => row[tierIndex]);
    assertFractionSumEquals(column, mass.numerator, mass.denominator, `TD14 final-tier marginal ${tierIndex}`);
  });
}

function usageRecord(result, limits, label) {
  return assertUsage(result.usage, limits, label);
}

function resultOverview(result) {
  return {
    row_count: result.rows.length,
    failure_mass: {
      numerator: result.failure_mass.numerator.toString(10),
      denominator: result.failure_mass.denominator.toString(10),
    },
  };
}

function statsOverview(result) {
  return {
    shape: { joint: [3, 8], natural: [3], initial: [8], final: [8] },
    failure_mass: {
      numerator: result.failure_mass.numerator.toString(10),
      denominator: result.failure_mass.denominator.toString(10),
    },
    expected_direct_percentage: {
      numerator: result.expected_direct_percentage.numerator.toString(10),
      denominator: result.expected_direct_percentage.denominator.toString(10),
    },
    expected_saving_throw_percentage: {
      numerator: result.expected_saving_throw_percentage.numerator.toString(10),
      denominator: result.expected_saving_throw_percentage.denominator.toString(10),
    },
  };
}

function assertRecovery(result) {
  assertFiniteResult(result, 'same-instance recovery 1d2');
  assert.equal(result.rows.length, 2, 'same-instance recovery row count');
  assert.equal(result.rows[0].outcome, 1n, 'same-instance recovery first outcome');
  assert.equal(result.rows[1].outcome, 2n, 'same-instance recovery second outcome');
  result.rows.forEach((row, index) => assertFractionEquals(row.mass, 1n, 2n, `same-instance recovery mass[${index}]`));
  assertFractionEquals(result.failure_mass, 0n, 1n, 'same-instance recovery failure mass');
}

async function main() {
  const { wasmPath, manifestPath } = parseArgs(process.argv.slice(2));
  const [wasmBytes, manifestBytes] = await Promise.all([readFile(wasmPath), readFile(manifestPath)]);
  assert.ok(wasmBytes.byteLength > 0 && wasmBytes.byteLength <= MAX_WASM_BYTES, 'WASM artifact exceeds local size limit');
  assert.ok(manifestBytes.byteLength > 0 && manifestBytes.byteLength <= MAX_MANIFEST_BYTES, 'H6A manifest exceeds local size limit');
  const manifest = JSON.parse(manifestBytes.toString('utf8'));
  assert.equal(manifest.fixture_version, 1, 'unsupported H6A fixture version');
  assert.ok(Array.isArray(manifest.cases), 'H6A manifest cases must be an array');
  const profileCases = manifest.cases.filter((entry) => entry.id === 'finite-profile-repeated-output-id');
  assert.equal(profileCases.length, 1, 'H6A manifest must contain exactly one repeated-output profile case');
  const profileFixture = profileCases[0];
  assert.equal(profileFixture.op, 'probability_finite_profile', 'H6A repeated-output fixture operation');
  const profileTextHash = sha256(Buffer.from(profileFixture.args.profile_json, 'utf8'));

  const wasmModule = await WebAssembly.compile(wasmBytes);
  assert.deepEqual(WebAssembly.Module.imports(wasmModule), [], 'release bare WASM must be import-free');
  const exports = WebAssembly.Module.exports(wasmModule);
  assert.ok(exports.some(({ name }) => name === 'memory'), 'release bare WASM must export memory');
  const engine = await createFourFaamDiceEngine(wasmModule);

  // Fixed call inputs are prepared before timing. Each validator runs only after
  // the synchronous public API returns (or converts its structured error).
  const scalarInput = { source: '2d[0,1]!{1}kh1' };
  const pointDie = { sides: 2n };
  const pointQuery = { query: 'probability_of', outcome: 257n };
  assert.equal(typeof profileFixture.args.profile_json, 'string', 'H6A opaque profile text');
  assert.deepEqual(profileFixture.args.inputs, [], 'H6A repeated-output profile inputs');
  assert.deepEqual(profileFixture.args.output_ids, [0, 0], 'H6A repeated output IDs');
  const td14Configuration = {
    target_difficulty: 14n,
    modifiers: [],
    advantage_sources: [],
    independent_shifts: [],
    natural_criticals_enabled: true,
    combined_shift_limit: null,
  };
  const standard = benchmarkSuccess({
    call: () => engine.probabilityStandardDice(2n, 6n),
    validate: (value) => {
      assertStandard2d6(value);
      assertUsage(value.usage, DEFAULT_LIMITS, '2d6');
    },
  });
  const scalar = benchmarkSuccess({
    call: () => engine.probabilityFiniteExpression(scalarInput),
    validate: (value) => {
      assertComposedScalar(value);
      assertUsage(value.usage, DEFAULT_LIMITS, 'composed scalar');
    },
  });
  const point = benchmarkSuccess({
    call: () => engine.probabilityExplodingDie(pointDie, pointQuery),
    validate: assertExplodingD2Point257,
  });
  const profile = benchmarkSuccess({
    call: () => engine.probabilityFiniteProfile(
      profileFixture.args.profile_json,
      profileFixture.args.inputs,
      profileFixture.args.output_ids,
    ),
    validate: (value) => {
      assertRepeatedProfile(value, profileFixture.id);
      assertUsage(value.usage, DEFAULT_LIMITS, 'repeated-output profile');
    },
  });
  const td14 = benchmarkSuccess({
    call: () => engine.probabilityFourFaam6Statistics(td14Configuration),
    validate: (value) => {
      assertDefaultTd14(value);
      assertUsage(value.usage, DEFAULT_LIMITS, 'default TD14');
    },
  });

  const zeroLimit = { max_distribution_entries: 0n };
  const capSamples = [];
  let capOutcome;
  for (let index = 0; index < WARMUP_RUNS + MEASURED_RUNS; index += 1) {
    const observed = timedCall(() => engine.probabilityStandardDice(2n, 6n, zeroLimit));
    capOutcome = expectWasmError(observed, {
      code: 'resource_limit_exceeded',
      message: 'probability analysis exceeded a computation or allocation limit',
    }, 'zero distribution-entry budget');
    if (index >= WARMUP_RUNS) capSamples.push(observed.elapsed);
  }

  // H2 explicitly admits 1,024 ordered slots. The distinct values produce a
  // valid 1,024-row law whose encoded response exceeds the fixed 65,536-byte
  // ABI response buffer; this is transport overflow, not a probability budget.
  const overflowFaces = Array.from({ length: 1_024 }, (_, index) => BigInt(index));
  assert.equal(overflowFaces.length, 1_024, 'oversized numeric-face input slot count');
  assert.equal(new Set(overflowFaces).size, 1_024, 'oversized numeric-face slots must be distinct');
  const overflowSamples = [];
  const recoverySamples = [];
  let overflowOutcome;
  let recoveryResult;
  const overflowCall = () => engine.probabilityNumericFaces(1n, overflowFaces);
  const recoveryCall = () => engine.probabilityStandardDice(1n, 2n);
  for (let index = 0; index < WARMUP_RUNS + MEASURED_RUNS; index += 1) {
    const overflowObserved = timedCall(overflowCall);
    overflowOutcome = expectWasmError(overflowObserved, {
      code: 'resource_limit_exceeded',
      message: 'probability response exceeds the fixed ABI response-byte limit',
    }, '1,024-face response-buffer overflow');
    if (index >= WARMUP_RUNS) overflowSamples.push(overflowObserved.elapsed);

    const recoveryObserved = timedCall(recoveryCall);
    recoveryResult = expectSuccess(recoveryObserved, assertRecovery);
    assertUsage(recoveryResult.usage, DEFAULT_LIMITS, 'same-instance recovery 1d2');
    if (index >= WARMUP_RUNS) recoverySamples.push(recoveryObserved.elapsed);
  }

  const profileResult = profile.last;
  const report = {
    benchmark_version: 1,
    abi_version: 1,
    probability_version: 1,
    clock: 'process.hrtime.bigint(); elapsed nanoseconds',
    warmup_runs_per_call: WARMUP_RUNS,
    measured_runs_per_call: MEASURED_RUNS,
    timing_scope: 'One total synchronous public JavaScript API call, including host input encoding, ABI execution, solve, response decoding, or structured error conversion; excludes setup, validation, and report formatting. No solver-only breakdown is inferred.',
    timing_summary: 'min, median, max over measured calls; no cross-machine performance guarantee',
    runtime: {
      node: process.versions.node,
      v8: process.versions.v8,
      platform: process.platform,
      architecture: process.arch,
      operating_system_release: process.release,
    },
    artifact_identity: {
      wasm_path: wasmPath,
      wasm_sha256: sha256(wasmBytes),
      wasm_bytes: wasmBytes.byteLength,
      wasm_import_count: WebAssembly.Module.imports(wasmModule).length,
      wasm_exports: exports.map(({ name }) => name).sort(),
      abi_version: 1,
      transport_request_and_response_capacity_bytes: 65_536,
      manifest_path: manifestPath,
      manifest_sha256: sha256(manifestBytes),
      manifest_fixture_version: manifest.fixture_version,
      manifest_case_count: manifest.cases.length,
    },
    cases: [
      {
        id: 'standard-2d6',
        operation: 'probabilityStandardDice',
        definition: { count: '2', sides: '6' },
        budgets: reportBudgets(),
        outcome: { status: 'success', ...resultOverview(standard.last) },
        usage: usageRecord(standard.last, DEFAULT_LIMITS, '2d6'),
        timing_ns: standard.timing_ns,
      },
      {
        id: 'composed-scalar-2d-custom-exploding-keep-highest',
        operation: 'probabilityFiniteExpression',
        definition: { source: '2d[0,1]!{1}kh1' },
        budgets: reportBudgets(),
        outcome: { status: 'success', ...resultOverview(scalar.last) },
        usage: usageRecord(scalar.last, DEFAULT_LIMITS, 'composed scalar'),
        timing_ns: scalar.timing_ns,
      },
      {
        id: 'exploding-d2-point-257',
        operation: 'probabilityExplodingDie',
        definition: { sides: '2', query: 'probability_of', outcome: '257' },
        budgets: reportBudgets(),
        outcome: {
          status: 'success',
          range: { minimum: point.last.range.minimum.toString(10), maximum: null },
          probability: {
            numerator: point.last.value.numerator.toString(10),
            denominator: point.last.value.denominator.toString(10),
          },
        },
        usage: { status: 'not exposed by this analytical public query' },
        timing_ns: point.timing_ns,
      },
      {
        id: profileFixture.id,
        operation: 'probabilityFiniteProfile',
        definition: {
          source: 'H6A opaque profile JSON; passed unchanged',
          profile_sha256: profileTextHash,
          inputs: profileFixture.args.inputs,
          output_ids: profileFixture.args.output_ids,
        },
        budgets: reportBudgets(),
        outcome: { status: 'success', ...resultOverview(profile.last) },
        usage: usageRecord(profile.last, DEFAULT_LIMITS, 'repeated-output profile'),
        timing_ns: profile.timing_ns,
      },
      {
        id: 'default-td14-typed-statistics',
        operation: 'probabilityFourFaam6Statistics',
        definition: {
          configuration: {
            target_difficulty: '14', modifiers: [], advantage_sources: [], independent_shifts: [],
            natural_criticals_enabled: true, combined_shift_limit: null,
          },
          percentages: 'omitted; native defaults',
          typed_axes: {
            natural: ['none', 'failure', 'success'],
            roller_tiers: ['critical_failure', 'negative_failure', 'neutral_failure', 'positive_failure', 'negative_success', 'neutral_success', 'positive_success', 'critical_success'],
          },
        },
        budgets: reportBudgets(),
        outcome: { status: 'success', ...statsOverview(td14.last) },
        usage: usageRecord(td14.last, DEFAULT_LIMITS, 'default TD14'),
        timing_ns: td14.timing_ns,
      },
      {
        id: 'standard-2d6-zero-distribution-entry-cap',
        operation: 'probabilityStandardDice',
        definition: { count: '2', sides: '6' },
        budgets: reportBudgets(zeroLimit),
        outcome: { status: 'expected_analysis_budget_rejection', error: capOutcome },
        usage: { status: 'not returned for a rejected probability analysis' },
        timing_ns: timingSummary(capSamples),
      },
      {
        id: 'numeric-faces-1024-transport-overflow-and-recovery',
        operation: 'probabilityNumericFaces followed by probabilityStandardDice on the same instance',
        definition: {
          count: '1',
          ordered_distinct_numeric_faces: 1_024,
          face_sequence: { first: '0', step: '1', last: '1023' },
          expected_successful_analysis_rows: 1_024,
          input_is_within_1_024_slot_intake_limit: true,
          response_capacity_bytes: 65_536,
        },
        budgets: reportBudgets(),
        transport_overflow: {
          status: 'expected_transport_response_overflow; not an analysis-budget result',
          error: overflowOutcome,
          usage: { status: 'not returned because the bounded ABI response could not contain the successful law' },
          timing_ns: timingSummary(overflowSamples),
        },
        recovery: {
          status: 'success on the same engine instance after every overflow call',
          definition: { count: '1', sides: '2' },
          outcome: { status: 'success', ...resultOverview(recoveryResult) },
          usage: usageRecord(recoveryResult, DEFAULT_LIMITS, 'same-instance recovery 1d2'),
          timing_ns: timingSummary(recoverySamples),
        },
      },
    ],
  };
  console.log(JSON.stringify(report, null, 2));
}

main().catch((error) => {
  console.error(error?.stack || String(error));
  process.exitCode = 1;
});
