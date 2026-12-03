import {
  createFourFaamDiceEngine,
  toPortableSnapshot,
  type ExactRational,
  type ExpressionRoll,
  type FdnEvaluationTrace,
  type FdnTraceJsonValue,
  type NumericDiceRoll,
  type PortableRngSnapshot,
  type RngSnapshot,
  type RoundingConfig,
  type SourceSpan,
} from './index.mjs';

const value: ExactRational = {
  numerator: 9_007_199_254_740_993n,
  denominator: 3n,
};
const config: RoundingConfig = {
  mode: 'half_up',
  convention: 'magnitude',
  minimumMagnitude: 2n,
};
const seed = new Uint8Array(32);
const expectedSpan: SourceSpan = { start_byte: 4, end_byte: 8 };

async function checkPublicTypes(source: ArrayBuffer): Promise<void> {
  const engine = await createFourFaamDiceEngine(source);
  const rounded: bigint = engine.roundExact(value, config);
  const snapshot: RngSnapshot = engine.createSnapshot(seed);
  const nextSnapshot: RngSnapshot = engine.validateSnapshot(snapshot);
  const portable: PortableRngSnapshot = toPortableSnapshot(nextSnapshot);
  const imported: RngSnapshot = engine.validateSnapshot(portable);
  const result: NumericDiceRoll = engine.rollDice(imported, 4n, 6n);
  const total: bigint = result.total;
  const draws: bigint = result.usage.logical_draws;
  const rawCalls: bigint = result.usage.raw_rng_calls;
  const first: bigint = result.values[0];

  const expression: ExpressionRoll = engine.rollExpression(imported, '4d6ro2kh3+1/3');
  const expressionNumerator: bigint = expression.value.numerator;
  const expressionDenominator: bigint = expression.value.denominator;
  const expressionWork: bigint = expression.budget_usage.work_units;
  const expressionTraceEntries: bigint = expression.trace_usage.entries;
  const trace: FdnEvaluationTrace = expression.trace;
  const traceSchemaVersion: string = trace.schema_version;
  const traceRoot: string = trace.root;
  const traceFinalNumerator: string = trace.final_value.numerator;
  const flatTraceEntries: readonly FdnTraceJsonValue[] = trace.entries;
  const parseStartByte: number = expectedSpan.start_byte;
  const parseEndByte: number = expectedSpan.end_byte;
  void [
    rounded,
    total,
    draws,
    rawCalls,
    first,
    expressionNumerator,
    expressionDenominator,
    expressionWork,
    expressionTraceEntries,
    traceSchemaVersion,
    traceRoot,
    traceFinalNumerator,
    flatTraceEntries,
    parseStartByte,
    parseEndByte,
  ];

  // @ts-expect-error Wide integer inputs must not pass through Number.
  engine.roundExact({ numerator: 9_007_199_254_740_992, denominator: 1n });
  // @ts-expect-error Seed bytes have to be an explicit Uint8Array.
  engine.createSnapshot([0, 1, 2]);
  // @ts-expect-error Stream identifiers are bigint, not Number.
  engine.createSnapshot(seed, 1);
  // @ts-expect-error Dice counts are bigint, not Number.
  engine.rollDice(snapshot, 4, 6n);
  // @ts-expect-error Die sides are bigint, not Number.
  engine.rollDice(snapshot, 4n, 6);
  // @ts-expect-error Exact totals are bigint, not Number.
  const lossyTotal: number = result.total;
  // @ts-expect-error Recorded counters remain bigint at the JS API.
  const lossyCounter: number = result.usage.raw_rng_calls;
  // @ts-expect-error FDN result rational values are bigint.
  const lossyExpressionValue: number = expression.value.numerator;
  // @ts-expect-error FDN counters remain bigint at the JS API.
  const lossyFdnCounter: number = expression.trace_usage.entries;
  // @ts-expect-error Embedded trace integers are decimal strings, never Number.
  const lossyTraceInteger: number = trace.final_value.numerator;
  // @ts-expect-error Flat trace JSON excludes Number values.
  const numericTraceValue: FdnTraceJsonValue = 7;
  // @ts-expect-error Parse spans use safe UTF-8 byte offsets as Number.
  const wrongSpanOffset: bigint = expectedSpan.start_byte;
  void [
    lossyTotal,
    lossyCounter,
    lossyExpressionValue,
    lossyFdnCounter,
    lossyTraceInteger,
    numericTraceValue,
    wrongSpanOffset,
  ];
}

void checkPublicTypes;
