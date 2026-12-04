import {
  createFourFaamDiceEngine,
  toPortableSnapshot,
  type EntropyCryptoProvider,
  type EntropySnapshotOptions,
  type EntropySnapshotResult,
  type ExactCalculation,
  type ExactRational,
  type ExpressionRoll,
  type FourFaam6Configuration,
  type FourFaam6Details,
  type FourFaam6OutcomePercentages,
  type FourFaam6Resolution,
  type FourFaam6Roll,
  type FdnEvaluationTrace,
  type FdnExpressionDescription,
  type FdnExpressionNode,
  type FdnExpressionVocabulary,
  type FdnOperandCardinality,
  type FdnTraceJsonValue,
  type ExplodingDieInput,
  type ExplodingDieProbabilityQuery,
  type ExplodingDieProbabilityResult,
  type FiniteProbabilityExpression,
  type FiniteProbabilityResult,
  type FourFaam6ProbabilityStatistics,
  type NumericDiceRoll,
  type PortableRngSnapshot,
  type ProbabilityFraction,
  type ProbabilityLimits,
  type ProbabilityProfileScalar,
  type ProbabilityUsage,
  type ProfileEvaluationResult,
  type ProfileEvaluationSnapshot,
  type ProfileEvaluationValue,
  type ProfileInput,
  type ProfileRollResult,
  type ProfileSamplingSnapshot,
  type RngSnapshot,
  type RoundingConfig,
  type SourceSpan,
  type WeightedProbabilityFace,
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
  const exactCalculation: ExactCalculation = {
    scale_percent: { value, percentage: -50n },
  };
  const validNegationInput = { negate: { value } };
  const exactNegation: ExactCalculation = validNegationInput;
  const bothKnownOperations = { add: { left: value, right: value }, negate: { value } };
  // @ts-expect-error An exact calculation cannot combine known operation tags.
  const invalidFreshCalculation: ExactCalculation = { add: { left: value, right: value }, negate: { value } };
  // @ts-expect-error Exclusivity must also reject a variable, not just a fresh literal.
  const invalidAssignedCalculation: ExactCalculation = bothKnownOperations;
  const exactResult: ExactRational = engine.calculateExact(exactCalculation);
  const exactNumerator: bigint = exactResult.numerator;
  const exactScale: ExactRational = engine.calculateExact({
    scale: { value, multiplier: { numerator: 1n, denominator: 3n } },
  });
  const snapshot: RngSnapshot = engine.createSnapshot(seed);
  const webCryptoProvider: EntropyCryptoProvider = globalThis.crypto;
  const entropyOptions: EntropySnapshotOptions = { crypto: webCryptoProvider, stream: 7n };
  const disabledEntropyOptions: EntropySnapshotOptions = { crypto: null };
  const entropy: EntropySnapshotResult = engine.createEntropySnapshot(entropyOptions);
  const entropySeed: Uint8Array = entropy.seed;
  const entropyStream: bigint = entropy.snapshot.stream;
  const nextSnapshot: RngSnapshot = engine.validateSnapshot(snapshot);
  const portable: PortableRngSnapshot = toPortableSnapshot(nextSnapshot);
  const imported: RngSnapshot = engine.validateSnapshot(portable);
  const result: NumericDiceRoll = engine.rollDice(imported, 4n, 6n);
  const total: bigint = result.total;
  const draws: bigint = result.usage.logical_draws;
  const rawCalls: bigint = result.usage.raw_rng_calls;
  const first: bigint = result.values[0];
  const probabilityLimits: ProbabilityLimits = {
    max_distribution_entries: 0n,
    max_elementary_operations: 10_000n,
  };
  const standardPmf: FiniteProbabilityResult<bigint> = engine.probabilityStandardDice(
    2n,
    6n,
    probabilityLimits,
  );
  const numericPmf = engine.probabilityNumericFaces(2n, [-1n, -1n, 2n]);
  const weightedFaces: readonly WeightedProbabilityFace[] = [
    { value: 2n, weight: 1n },
    { value: 2n, weight: 3n },
    { value: -1n, weight: 1n },
  ];
  const weightedPmf: FiniteProbabilityResult<bigint> = engine.probabilityWeightedNumericDice(
    2n,
    weightedFaces,
  );
  const positionPmf = engine.probabilityWeightedFacePositions(weightedFaces, {});
  const probabilityMass: ProbabilityFraction = standardPmf.rows[0].mass;
  const probabilityUsage: ProbabilityUsage = standardPmf.usage;
  const exactOutcome: bigint = numericPmf.rows[0].outcome;
  const exactMassNumerator: bigint = probabilityMass.numerator;
  const exactMassDenominator: bigint = probabilityMass.denominator;
  const exactProbabilityCounter: bigint = probabilityUsage.elementary_operations;
  const physicalPosition: bigint = positionPmf.rows[0].outcome;
  const finiteExpressionInput: FiniteProbabilityExpression = { source: '1d4/2' };
  const finiteExpressionAst: FiniteProbabilityExpression = { ast_json: engine.parseExpression('1d4/2') };
  const finiteScalar: FiniteProbabilityResult<ExactRational> = engine.probabilityFiniteExpression(
    finiteExpressionInput,
    config,
    probabilityLimits,
  );
  const scalarOutcome: ExactRational = finiteScalar.rows[0].outcome;
  const pointQuery: ExplodingDieProbabilityQuery = { query: 'probability_of', outcome: 257n };
  const cdfQuery: ExplodingDieProbabilityQuery = { query: 'cumulative_probability', outcome: 257n };
  const expectationQuery: ExplodingDieProbabilityQuery = { query: 'expectation' };
  const explodingResult: ExplodingDieProbabilityResult = engine.probabilityExplodingDie(
    { sides: 2n },
    expectationQuery,
    probabilityLimits,
  );
  const probabilityProfileJson = '{"profile_ir_version":1}';
  const profileProbabilityInputs: readonly ProfileInput[] = [
    { integer: -(1n << 127n) },
    { boolean: true },
    { optional_integer: null },
  ];
  const profileProbability: FiniteProbabilityResult<readonly ProbabilityProfileScalar[]> =
    engine.probabilityFiniteProfile(probabilityProfileJson, profileProbabilityInputs, [2, 0, 2], probabilityLimits);
  const selectedOptional: ProbabilityProfileScalar | undefined = profileProbability.rows[0]?.outcome[0];
  const integerProbabilityScalar: ProbabilityProfileScalar = { integer: 1n };
  const booleanProbabilityScalar: ProbabilityProfileScalar = { boolean: true };
  const optionalIntegerProbabilityScalar: ProbabilityProfileScalar = { optional_integer: null };
  const conflictingProbabilityScalars = { integer: 1n, boolean: true } as const;
  // @ts-expect-error Profile scalar alternatives cannot combine valid known keys through a variable.
  const invalidConflictingProbabilityScalar: ProbabilityProfileScalar = conflictingProbabilityScalars;
  const analyticalMinimum: bigint = explodingResult.range.minimum;
  const analyticalMaximum: null = explodingResult.range.maximum;
  const analyticalNumerator: bigint = explodingResult.value.numerator;
  const sourceDie: ExplodingDieInput = { source: '1d6!' };
  const astDie: ExplodingDieInput = { ast_json: engine.parseExpression('1d6!') };
  void [
    weightedPmf, exactOutcome, exactMassNumerator, exactMassDenominator,
    exactProbabilityCounter, physicalPosition, finiteExpressionAst, scalarOutcome,
    pointQuery, cdfQuery, analyticalMinimum, analyticalMaximum, analyticalNumerator,
    sourceDie, astDie, selectedOptional, integerProbabilityScalar, booleanProbabilityScalar,
    optionalIntegerProbabilityScalar, invalidConflictingProbabilityScalar,
  ];
  // @ts-expect-error Finite scalar input must select exactly one opaque/native representation.
  const bothFiniteInputs: FiniteProbabilityExpression = { source: '1', ast_json: '{}' };
  // @ts-expect-error Finite scalar input must include one recognized discriminant.
  const missingFiniteInput: FiniteProbabilityExpression = {};
  // @ts-expect-error Exploding die source input cannot also supply sides.
  const conflictingDie: ExplodingDieInput = { sides: 6n, source: '1d6!' };
  // @ts-expect-error Expectation queries forbid the point/CDF outcome.
  const invalidExpectationQuery: ExplodingDieProbabilityQuery = { query: 'expectation', outcome: 1n };
  // @ts-expect-error Probability point queries require an exact bigint outcome.
  const missingPointOutcome: ExplodingDieProbabilityQuery = { query: 'probability_of' };
  // @ts-expect-error Analytical range maximum is always explicitly unbounded.
  const invalidAnalyticalMaximum: bigint = explodingResult.range.maximum;
  void [bothFiniteInputs, missingFiniteInput, conflictingDie, invalidExpectationQuery, missingPointOutcome, invalidAnalyticalMaximum];
  // @ts-expect-error Profile output IDs are numeric u32s, not decimal strings.
  engine.probabilityFiniteProfile(probabilityProfileJson, profileProbabilityInputs, ['2']);
  // @ts-expect-error Statistics configuration is required.
  engine.probabilityFourFaam6Statistics();
  // @ts-expect-error Explicit null is not omission for percentage tables.
  engine.probabilityFourFaam6Statistics(fourfaam6Configuration, null);
  // @ts-expect-error Profile projections expose only their typed scalar forms.
  const invalidProfileScalar: ProbabilityProfileScalar = { integer_list: [1n] };
  void invalidProfileScalar;
  // @ts-expect-error The analytical query name is a closed discriminant union.
  engine.probabilityExplodingDie({ sides: 6n }, { query: 'survival', outcome: 2n });
  // @ts-expect-error Exploding-die discriminants cannot be supplemented by unknown fields.
  engine.probabilityExplodingDie({ sides: 6n, extra: true }, expectationQuery);
  // @ts-expect-error Finite scalar AST input remains opaque text, not parsed JSON objects.
  engine.probabilityFiniteExpression({ ast_json: { root: 0 } });
  // @ts-expect-error Probability limits are exact bigint values.
  engine.probabilityStandardDice(2n, 6n, { max_distribution_entries: 100 });
  // @ts-expect-error Explicit null is not omission for probability limits.
  engine.probabilityStandardDice(2n, 6n, null);
  // @ts-expect-error Universal probability counts are bigint, not Number.
  engine.probabilityNumericFaces(2, [-1n, 2n]);
  // @ts-expect-error Numeric face values are bigint, not Number.
  engine.probabilityNumericFaces(2n, [-1, 2n]);
  // @ts-expect-error Weighted input slots use exact bigint fields.
  engine.probabilityWeightedNumericDice(1n, [{ value: 1n, weight: 1 }]);
  // @ts-expect-error Returned exact probability counters are bigint.
  const lossyProbabilityCounter: number = probabilityUsage.peak_intermediate_states;
  void lossyProbabilityCounter;

  const nativeAstJson: string = engine.parseExpression('4d6ro2kh3+1/3');
  const validationResult: void = engine.validateExpressionAst(nativeAstJson);
  const description: FdnExpressionDescription = engine.describeExpressionAst(nativeAstJson);
  const firstDescriptionNode: FdnExpressionNode | undefined = description.nodes[0];
  const structuralNodes: bigint = description.measurements.structural_nodes;
  const maximumDraws: bigint | null = description.measurements.maximum_logical_draws;
  if (firstDescriptionNode?.kind === 'dice_pool') {
    const poolCount: string = firstDescriptionNode.data.dice_pool.count;
    if (typeof firstDescriptionNode.data.dice_pool.faces !== 'string') {
      const exactSides: string = firstDescriptionNode.data.dice_pool.faces.standard.sides;
      void exactSides;
    }
    void poolCount;
  }
  const vocabulary: FdnExpressionVocabulary = engine.expressionVocabulary();
  const faceList = vocabulary.entries.find((entry) => entry.token === '[');
  const faceListCardinality: FdnOperandCardinality | undefined = faceList?.operand_cardinalities[0];
  const explosionMaxArity: number | null | undefined = vocabulary.entries.find(
    (entry) => entry.token === '!',
  )?.max_arity;
  const astExpression: ExpressionRoll = engine.rollExpressionAst(imported, nativeAstJson);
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

  const profileJson = '{"profile_ir_version":1}';
  const profileInputs: readonly ProfileInput[] = [
    { integer: -(1n << 127n) },
    { integer_list: [1n, -2n] },
    { boolean: true },
    { optional_integer: null },
    { optional_integer_range: null },
    { optional_integer_range: { lower: -2n, upper: 4n } },
  ];
  const orderedBindings: readonly (readonly bigint[])[] = [[3n, 2n], [2n]];
  const profileEvaluation: ProfileEvaluationResult = engine.evaluateProfile(
    profileJson,
    profileInputs,
    orderedBindings,
  );
  const evaluationSnapshot: ProfileEvaluationSnapshot = profileEvaluation.evaluation;
  const evaluationSchema: 1 = evaluationSnapshot.schema_version;
  const profileIdentityVersion: number = evaluationSnapshot.profile_identity.version;
  const profileWork: bigint = evaluationSnapshot.work_units;
  const unevaluatedDerived: ProfileEvaluationValue | null = evaluationSnapshot.derived_values[0];
  const profileRoll: ProfileRollResult = engine.rollProfile(imported, profileJson, profileInputs);
  const profileSampling: ProfileSamplingSnapshot = profileRoll.sampling;
  const profileRawValue: bigint | undefined = profileSampling.raw_values[0]?.[0];
  const profileTrace: FdnEvaluationTrace | undefined = profileSampling.traces[0];
  const profileRawCalls: bigint = profileSampling.budget_usage.raw_rng_calls;
  const profileTraceEntries: bigint = profileSampling.trace_usage.entries;
  const profileNextSnapshot: RngSnapshot = profileRoll.snapshot;
  void [
    evaluationSchema,
    profileIdentityVersion,
    profileWork,
    unevaluatedDerived,
    profileRawValue,
    profileTrace,
    profileRawCalls,
    profileTraceEntries,
    profileNextSnapshot,
  ];
  // @ts-expect-error Profile i128 values must remain bigint.
  engine.evaluateProfile(profileJson, [{ integer: 1 }], []);
  // @ts-expect-error Integer lists accept readonly bigint arrays only.
  engine.evaluateProfile(profileJson, [{ integer_list: [1] }], []);
  // @ts-expect-error A sampled profile result always contains its sampling snapshot.
  const profileWithoutSampling: ProfileSamplingSnapshot = profileEvaluation.sampling;
  // @ts-expect-error Result schema version is the exact supported literal 1.
  const wrongProfileSchema: 2 = evaluationSnapshot.schema_version;
  void [profileWithoutSampling, wrongProfileSchema];

  const fourfaam6Faces: readonly [number, number, number, number] = [3, 2, 2, 5];
  const fourfaam6Configuration: FourFaam6Configuration = {
    target_difficulty: 14n,
    modifiers: [],
    advantage_sources: [],
    independent_shifts: [],
    natural_criticals_enabled: true,
    combined_shift_limit: null,
  };
  const fourfaam6Percentages: FourFaam6OutcomePercentages = {
    direct: [1n, 2n, 3n, 4n, 5n, 6n, 7n, 8n],
    saving_throw: [8n, 7n, 6n, 5n, 4n, 3n, 2n, 1n],
  };
  const statistics: FourFaam6ProbabilityStatistics = engine.probabilityFourFaam6Statistics(
    fourfaam6Configuration,
    fourfaam6Percentages,
    probabilityLimits,
  );
  const statisticsCell = statistics.joint[2][7];
  const directExpectationNumerator: bigint = statistics.expected_direct_percentage.numerator;
  const savingExpectationDenominator: bigint = statistics.expected_saving_throw_percentage.denominator;
  const manualFourFaam6: FourFaam6Resolution = engine.resolveFourFaam6(
    fourfaam6Faces,
    fourfaam6Configuration,
    fourfaam6Percentages,
  );
  const sampledFourFaam6: FourFaam6Roll = engine.rollFourFaam6(
    imported,
    fourfaam6Configuration,
  );
  const fourfaam6DirectPercentage: bigint = manualFourFaam6.directPercentage;
  const fourfaam6Tier: number = sampledFourFaam6.tierNumber;
  const fourfaam6Detail: FourFaam6Details = sampledFourFaam6.details;
  const fourfaam6RawFace: string = fourfaam6Detail.faces.gold;
  const fourfaam6TierIndex: string = fourfaam6Detail.tier_index;
  const fourfaam6Sample: string | undefined = fourfaam6Detail.sampling?.raw_values[0];
  void [
    statisticsCell,
    directExpectationNumerator,
    savingExpectationDenominator,
    fourfaam6DirectPercentage,
    fourfaam6Tier,
    fourfaam6RawFace,
    fourfaam6TierIndex,
    fourfaam6Sample,
  ];
  // @ts-expect-error Manual resolution has no next snapshot.
  const manualFourFaam6Snapshot: RngSnapshot = manualFourFaam6.snapshot;
  // @ts-expect-error Optional percentages reject explicit null.
  engine.resolveFourFaam6(fourfaam6Faces, fourfaam6Configuration, null);
  // @ts-expect-error FourFaam6 wide input options use bigint, not Number.
  engine.resolveFourFaam6(fourfaam6Faces, { ...fourfaam6Configuration, target_difficulty: 14 });
  // @ts-expect-error Outcome percentage table values use bigint, not Number.
  engine.resolveFourFaam6(fourfaam6Faces, fourfaam6Configuration, { direct: [1], saving_throw: [] });
  void manualFourFaam6Snapshot;

  void [
    disabledEntropyOptions,
    entropySeed,
    entropyStream,
    rounded,
    exactNumerator,
    exactNegation,
    invalidFreshCalculation,
    invalidAssignedCalculation,
    exactScale,
    total,
    draws,
    rawCalls,
    first,
    nativeAstJson,
    validationResult,
    firstDescriptionNode,
    structuralNodes,
    maximumDraws,
    faceListCardinality,
    explosionMaxArity,
    astExpression,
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
  // @ts-expect-error Exact operation numerators must be bigint.
  engine.calculateExact({ negate: { value: { numerator: 1, denominator: 1n } } });
  // @ts-expect-error The exact operation must be one known discriminator.
  engine.calculateExact({ unknown: { value } });
  // @ts-expect-error Binary operations require both rational operands.
  engine.calculateExact({ add: { left: value } });
  // @ts-expect-error Seed bytes have to be an explicit Uint8Array.
  engine.createSnapshot([0, 1, 2]);
  // @ts-expect-error Entropy stream identifiers are bigint, not Number.
  engine.createEntropySnapshot({ stream: 7 });
  // @ts-expect-error Entropy providers have to implement Web Crypto getRandomValues.
  engine.createEntropySnapshot({ crypto: {} });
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
  // @ts-expect-error FDN source must be a primitive string.
  engine.parseExpression(new String('1'));
  // @ts-expect-error AST interchange accepts primitive native JSON text only.
  engine.validateExpressionAst({});
  // @ts-expect-error AST rolling requires explicit snapshot state.
  engine.rollExpressionAst(nativeAstJson, imported);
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
