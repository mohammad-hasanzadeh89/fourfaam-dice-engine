export type RoundingMode = 'down' | 'up' | 'half_down' | 'half_up';
export type RoundingConvention = 'directional' | 'magnitude';

/** A rational supplied losslessly as bigint fields; denominator must be positive. */
export interface ExactRational {
  readonly numerator: bigint;
  readonly denominator: bigint;
}

/** One strict externally tagged exact operation; all rational fields use bigint. */
type ExactCalculationPayloadByTag = {
  readonly add: { readonly left: ExactRational; readonly right: ExactRational };
  readonly subtract: { readonly left: ExactRational; readonly right: ExactRational };
  readonly multiply: { readonly left: ExactRational; readonly right: ExactRational };
  readonly divide: { readonly left: ExactRational; readonly right: ExactRational };
  readonly remainder: { readonly left: ExactRational; readonly right: ExactRational };
  readonly negate: { readonly value: ExactRational };
  readonly absolute: { readonly value: ExactRational };
  readonly scale: { readonly value: ExactRational; readonly multiplier: ExactRational };
  readonly scale_percent: { readonly value: ExactRational; readonly percentage: bigint };
};

// Optional never fields make each known tag exclusive even after assignment to a variable.
// Without exactOptionalPropertyTypes, another tag may still be set to undefined; runtime rejects it.
export type ExactCalculation = {
  [Tag in keyof ExactCalculationPayloadByTag]:
    { readonly [Key in Tag]: ExactCalculationPayloadByTag[Tag] } &
    { readonly [Key in Exclude<keyof ExactCalculationPayloadByTag, Tag>]?: never };
}[keyof ExactCalculationPayloadByTag];

/** Generic exact rounding policy. Omitted values use Half Up / magnitude / no minimum. */
export interface RoundingConfig {
  readonly mode?: RoundingMode;
  readonly convention?: RoundingConvention;
  /** Applied after rounding only to nonzero input; must be in the u128 range. */
  readonly minimumMagnitude?: bigint | null;
}

/** Typed snapshot values use Uint8Array and bigint at the JavaScript boundary. */
export interface RngSnapshot {
  readonly schema_version: number;
  readonly rng_version: number;
  readonly sampling_version: number;
  readonly seed: Uint8Array;
  readonly stream: bigint;
  readonly word_position: bigint;
}

/**
 * JSON-compatible form matching the native Phase 7 Serde snapshot schema.
 * `seed` is exactly 32 byte values; wide counters are canonical decimal strings.
 */
export interface PortableRngSnapshot {
  readonly schema_version: number;
  readonly rng_version: number;
  readonly sampling_version: number;
  readonly seed: readonly number[];
  readonly stream: string;
  readonly word_position: string;
}

export type SnapshotInput = RngSnapshot | PortableRngSnapshot;

/** A host Web Crypto provider with the standard getRandomValues contract. */
export type EntropyCryptoProvider = Pick<Crypto, 'getRandomValues'>;

/** Optional host-entropy controls. Explicit `crypto: null` disables entropy. */
export interface EntropySnapshotOptions {
  readonly crypto?: EntropyCryptoProvider | null;
  readonly stream?: bigint;
}

/** Caller-owned replay bytes and an independent initial deterministic snapshot. */
export interface EntropySnapshotResult {
  readonly seed: Uint8Array;
  readonly snapshot: RngSnapshot;
}

/** Exact values and losslessly typed per-operation core budget counters. */
export interface NumericDiceRoll {
  readonly values: readonly bigint[];
  readonly total: bigint;
  readonly snapshot: RngSnapshot;
  readonly usage: BudgetUsage;
}

/** JSON-compatible immutable values used inside the lossless flat FDN trace. */
export type FdnTraceJsonValue =
  | null
  | boolean
  | string
  | readonly FdnTraceJsonValue[]
  | { readonly [key: string]: FdnTraceJsonValue };

/**
 * Phase 7 native flat trace envelope adapted losslessly for JavaScript.
 * Every integer token, including versions and structural IDs, is a canonical
 * decimal string; exact rational fields remain canonical decimal strings.
 */
export interface FdnEvaluationTrace {
  readonly schema_version: string;
  readonly fdn_version: string;
  readonly root: string;
  readonly final_value: { readonly numerator: string; readonly denominator: string };
  readonly entries: readonly FdnTraceJsonValue[];
}

/** One of the core's canonical FDN scalar node kinds. */
export type FdnExpressionNodeKind = 'integer' | 'dice_pool' | 'unary' | 'binary' | 'function_call';

/**
 * Core-projected diagnostic payloads. Exact values and embedded node IDs stay
 * decimal strings here; these are not an AST interchange or evaluator model.
 */
export interface FdnExpressionNodeDataByKind {
  readonly integer: { readonly value: string };
  readonly dice_pool: {
    readonly count: string;
    readonly faces: 'custom' | { readonly standard: { readonly sides: string } };
  };
  readonly unary: { readonly operator: 'plus' | 'minus'; readonly operand: string };
  readonly binary: {
    readonly operator: 'add' | 'subtract' | 'multiply' | 'divide' | 'remainder';
    readonly left: string;
    readonly right: string;
  };
  readonly function_call: {
    readonly function: 'min' | 'max' | 'clamp' | 'abs' | 'floor' | 'ceil' | 'trunc' | 'round';
  };
}

export type FdnExpressionNodeData = {
  [Kind in FdnExpressionNodeKind]: { readonly [Tag in Kind]: FdnExpressionNodeDataByKind[Kind] };
}[FdnExpressionNodeKind];

export interface FdnExpressionChild {
  /** Safe JavaScript Number node index. */
  readonly node: number;
  readonly role: 'unary_operand' | 'binary_left' | 'binary_right' | 'function_argument';
  /** Null for unary/binary children; a safe Number for a function argument. */
  readonly argument_index: number | null;
}

/** Ordered web diagnostics retain native decimal strings and tagged detail kinds. */
export type FdnExpressionDetail =
  | { readonly custom_face: { readonly owner: string; readonly position: string; readonly value: string } }
  | {
      readonly modifier: {
        readonly owner: string;
        readonly position: string;
        readonly modifier: FdnTraceJsonValue;
      };
    }
  | { readonly argument: { readonly owner: string; readonly position: string; readonly child: string } };

/** Node row discriminants and diagnostic data tags correspond exactly. */
export type FdnExpressionNode = {
  [Kind in FdnExpressionNodeKind]: {
    readonly id: number;
    readonly kind: Kind;
    readonly children: readonly FdnExpressionChild[];
    readonly data: { readonly [Tag in Kind]: FdnExpressionNodeDataByKind[Kind] };
    readonly details: readonly FdnExpressionDetail[];
  };
}[FdnExpressionNodeKind];

/** Canonical structural and logical-draw measurements from the native core. */
export interface FdnExpressionMeasurements {
  readonly structural_nodes: bigint;
  readonly scalar_depth: bigint;
  readonly minimum_logical_draws: bigint;
  readonly minimum_raw_rng_calls: bigint;
  readonly maximum_logical_draws: bigint | null;
}

/** Native core description; IDs and versions are safe Numbers, measurements are bigint. */
export interface FdnExpressionDescription {
  readonly fdn_version: number;
  readonly root: number;
  readonly measurements: FdnExpressionMeasurements;
  readonly nodes: readonly FdnExpressionNode[];
}

export type FdnVocabularyCategory =
  | 'literal' | 'dice_pool' | 'face_definition' | 'selection' | 'reroll' | 'explosion'
  | 'face_bound' | 'counting' | 'comparison' | 'count_shorthand' | 'arithmetic'
  | 'function' | 'delimiter' | 'whitespace';
export type FdnVocabularyOperand =
  | 'unsigned_integer' | 'signed_integer' | 'condition' | 'numeric_expression' | 'face_definition' | 'face_list';
export type FdnOperandCardinality = 'required' | 'optional' | 'one_or_more' | 'zero_or_more';

/** One canonical ordered vocabulary signature supplied by the core. */
export interface FdnVocabularyEntry {
  readonly token: string;
  readonly category: FdnVocabularyCategory;
  readonly operands: readonly FdnVocabularyOperand[];
  readonly operand_cardinalities: readonly FdnOperandCardinality[];
  readonly min_arity: number;
  readonly max_arity: number | null;
  readonly precedence: number | null;
  readonly aliases: readonly string[];
  readonly contextual: boolean;
  readonly description: string;
}

/** Ordered core vocabulary; no signatures or aliases are inferred by JavaScript. */
export interface FdnExpressionVocabulary {
  readonly fdn_version: number;
  readonly entries: readonly FdnVocabularyEntry[];
}

/** Exact FDN v1 result; unlike the trace, primary rational/counter fields are bigint. */
export interface ExpressionRoll {
  readonly value: ExactRational;
  readonly snapshot: RngSnapshot;
  readonly budget_usage: BudgetUsage;
  readonly trace_usage: { readonly entries: bigint };
  readonly trace: FdnEvaluationTrace;
}

/** Ordered typed input values accepted by generic FDN profiles. */
export type ProfileInput =
  | { readonly integer: bigint }
  | { readonly integer_list: readonly bigint[] }
  | { readonly boolean: boolean }
  | { readonly optional_integer: bigint | null }
  | {
      readonly optional_integer_range:
        | null
        | { readonly lower: bigint; readonly upper: bigint };
    };

/** One externally tagged typed profile value with exact wide integers as bigint. */
export type ProfileEvaluationValue =
  | { readonly integer: bigint }
  | { readonly integer_list: readonly bigint[] }
  | { readonly boolean: boolean }
  | { readonly optional_integer: bigint | null }
  | {
      readonly optional_integer_range:
        | null
        | { readonly lower: bigint; readonly upper: bigint };
    };

/** Caller-owned identity; the u32 version is exactly represented as a Number. */
export interface ProfileIdentity {
  readonly namespace: string;
  readonly identifier: string;
  readonly version: number;
}

/** Typed Phase 7 evaluation snapshot, retaining null unevaluated derived slots. */
export interface ProfileEvaluationSnapshot {
  /** Engine result schema version; v1 is exposed as the literal number 1. */
  readonly schema_version: 1;
  readonly profile_identity: ProfileIdentity;
  readonly derived_values: readonly (ProfileEvaluationValue | null)[];
  readonly outputs: readonly ProfileEvaluationValue[];
  readonly work_units: bigint;
}

/** Typed sample snapshot with ordered raw values and complete decimal-string FDN traces. */
export interface ProfileSamplingSnapshot {
  /** Engine result schema version; v1 is exposed as the literal number 1. */
  readonly schema_version: 1;
  readonly profile_identity: ProfileIdentity;
  readonly raw_values: readonly (readonly bigint[])[];
  readonly traces: readonly FdnEvaluationTrace[];
  readonly budget_usage: BudgetUsage;
  readonly trace_usage: { readonly entries: bigint };
}

/** Public manual profile result wrapper matching the native `{ evaluation }` shape. */
export interface ProfileEvaluationResult {
  readonly evaluation: ProfileEvaluationSnapshot;
}

/** Public sampled profile result wrapper matching the native wire member names. */
export interface ProfileRollResult extends ProfileEvaluationResult {
  readonly sampling: ProfileSamplingSnapshot;
  readonly snapshot: RngSnapshot;
}

export type FourFaam6FaceRole = 'gold' | 'white' | 'black' | 'red';
export type FourFaam6Tier =
  | 'critical_failure'
  | 'negative_failure'
  | 'neutral_failure'
  | 'positive_failure'
  | 'negative_success'
  | 'neutral_success'
  | 'positive_success'
  | 'critical_success';
export type FourFaam6AdvantageState =
  | 'double_disadvantage'
  | 'disadvantage'
  | 'normal'
  | 'advantage'
  | 'double_advantage';
export type FourFaam6NaturalCriticalEvent = 'none' | 'failure' | 'success';

/** Exact standard-profile options; all signed wide input values are bigint. */
export interface FourFaam6Configuration {
  readonly target_difficulty: bigint;
  readonly modifiers: readonly bigint[];
  readonly advantage_sources: readonly bigint[];
  readonly independent_shifts: readonly bigint[];
  readonly natural_criticals_enabled: boolean;
  readonly combined_shift_limit:
    | null
    | { readonly kind: 'symmetric'; readonly maximum: bigint }
    | { readonly kind: 'asymmetric'; readonly lower: bigint; readonly upper: bigint };
}

/** Independently indexed direct and saving-throw tables, each with eight tiers. */
export interface FourFaam6OutcomePercentages {
  readonly direct: readonly bigint[];
  readonly saving_throw: readonly bigint[];
}

/** Exact diagnostic snapshot schema; all integer fields are decimal strings. */
export interface FourFaam6Details {
  readonly schema_version: string;
  readonly fdn_version: string;
  readonly faces: {
    readonly gold: string;
    readonly white: string;
    readonly black: string;
    readonly red: string;
  };
  readonly configuration: {
    readonly target_difficulty: string;
    readonly modifiers: readonly string[];
    readonly advantage_sources: readonly string[];
    readonly independent_shifts: readonly string[];
    readonly natural_criticals_enabled: boolean;
    readonly combined_shift_limit:
      | null
      | { readonly kind: 'symmetric'; readonly maximum: string }
      | { readonly kind: 'asymmetric'; readonly lower: string; readonly upper: string };
  };
  readonly profile_identity: {
    readonly namespace: string;
    readonly identifier: string;
    readonly version: string;
  };
  readonly raw_total: string;
  readonly net_modifier: string;
  readonly raw_advantage: string;
  readonly advantage_state: FourFaam6AdvantageState;
  readonly advantage_modifier: string;
  readonly advantage_shift: string;
  readonly total_modifier: string;
  readonly modified_total: string;
  readonly matching_face: string | null;
  readonly natural_critical_event: FourFaam6NaturalCriticalEvent;
  readonly orientation: FourFaam6FaceRole | null;
  readonly initial_tier: FourFaam6Tier;
  readonly independent_shift: string;
  readonly combined_shift: string;
  readonly limited_shift: string;
  readonly applied_shift: string;
  readonly final_roller_tier: FourFaam6Tier;
  readonly tier_index: string;
  readonly effective_critical_tier: boolean;
  readonly final_success: boolean;
  readonly compatibility_effect_tier: FourFaam6Tier;
  readonly compatibility_effect_index: string;
  readonly sampling: null | {
    readonly raw_values: readonly [string, string, string, string];
    readonly trace: FdnEvaluationTrace;
    readonly budget_usage: {
      readonly work_units: string;
      readonly logical_draws: string;
      readonly raw_rng_calls: string;
    };
    readonly trace_usage: { readonly entries: string };
  };
}

export interface FourFaam6Resolution {
  readonly tierNumber: number;
  readonly tierIndex: number;
  readonly directPercentage: bigint;
  readonly savingThrowPercentage: bigint;
  readonly details: FourFaam6Details;
}

/** Sampled 4Faam6 resolution with the exact next RNG state. */
export interface FourFaam6Roll extends FourFaam6Resolution {
  readonly snapshot: RngSnapshot;
}

export interface BudgetUsage {
  readonly work_units: bigint;
  readonly logical_draws: bigint;
  readonly raw_rng_calls: bigint;
}

/** Optional u64 H1 budgets; supplied bigint values can only tighten native defaults. */
export interface ProbabilityLimits {
  readonly max_distribution_entries?: bigint;
  readonly max_intermediate_states?: bigint;
  readonly max_elementary_operations?: bigint;
  readonly max_numerator_denominator_bits?: bigint;
  readonly max_estimated_memory_bytes?: bigint;
}

/** Canonical nonnegative exact fraction with unbounded-width components. */
export interface ProbabilityFraction {
  readonly numerator: bigint;
  readonly denominator: bigint;
}

/** Exact H1 probability-analysis resource counters. */
export interface ProbabilityUsage {
  readonly peak_distribution_entries: bigint;
  readonly peak_intermediate_states: bigint;
  readonly elementary_operations: bigint;
  readonly peak_estimated_memory_bytes: bigint;
}

/** Exact finite probability mass function, including reachable checked-failure mass. */
export interface FiniteProbabilityResult<T> {
  readonly probability_version: 1;
  readonly rows: readonly {
    readonly outcome: T;
    readonly mass: ProbabilityFraction;
  }[];
  readonly failure_mass: ProbabilityFraction;
  readonly usage: ProbabilityUsage;
}

/** One strict scalar kind supported by exact finite profile projection. */
type ProbabilityProfileScalarPayloadByKind = {
  readonly integer: bigint;
  readonly boolean: boolean;
  readonly optional_integer: bigint | null;
};

export type ProbabilityProfileScalar = {
  [Kind in keyof ProbabilityProfileScalarPayloadByKind]:
    { readonly [Key in Kind]: ProbabilityProfileScalarPayloadByKind[Kind] } &
    { readonly [Key in Exclude<keyof ProbabilityProfileScalarPayloadByKind, Kind>]?: never };
}[keyof ProbabilityProfileScalarPayloadByKind];

/** Canonical signed exact fraction used for typed percentage expectations. */
export interface SignedProbabilityFraction {
  readonly numerator: bigint;
  readonly denominator: bigint;
}

type FourFaam6ProbabilityTierRow = readonly [
  ProbabilityFraction, ProbabilityFraction, ProbabilityFraction, ProbabilityFraction,
  ProbabilityFraction, ProbabilityFraction, ProbabilityFraction, ProbabilityFraction,
];
type FourFaam6ProbabilityJoint = readonly [
  FourFaam6ProbabilityTierRow,
  FourFaam6ProbabilityTierRow,
  FourFaam6ProbabilityTierRow,
];

/** Exact typed 4Faam6 statistics in natural-event and ascending-tier axis order. */
export interface FourFaam6ProbabilityStatistics {
  readonly probability_version: 1;
  readonly joint: FourFaam6ProbabilityJoint;
  readonly natural: readonly [ProbabilityFraction, ProbabilityFraction, ProbabilityFraction];
  readonly initial: FourFaam6ProbabilityTierRow;
  readonly final: FourFaam6ProbabilityTierRow;
  readonly failure_mass: ProbabilityFraction;
  readonly expected_direct_percentage: SignedProbabilityFraction;
  readonly expected_saving_throw_percentage: SignedProbabilityFraction;
  readonly usage: ProbabilityUsage;
}

/** One strict source-or-opaque-AST request for finite FDN scalar analysis. */
export type FiniteProbabilityExpression =
  | { readonly source: string; readonly ast_json?: never }
  | { readonly ast_json: string; readonly source?: never };

/** One strict source, opaque AST, or standard-side input for exploding-die analysis. */
export type ExplodingDieInput =
  | { readonly sides: bigint; readonly source?: never; readonly ast_json?: never }
  | { readonly source: string; readonly sides?: never; readonly ast_json?: never }
  | { readonly ast_json: string; readonly sides?: never; readonly source?: never };

type ExplodingDieProbabilityQueryPayloadByKind = {
  readonly probability_of: { readonly outcome: bigint };
  readonly cumulative_probability: { readonly outcome: bigint };
  readonly expectation: { readonly outcome?: never };
};

/** Exact analytical query with an outcome only for point probability or CDF. */
export type ExplodingDieProbabilityQuery = {
  [Kind in keyof ExplodingDieProbabilityQueryPayloadByKind]:
    { readonly query: Kind } & ExplodingDieProbabilityQueryPayloadByKind[Kind] &
    { readonly [Key in Exclude<keyof ExplodingDieProbabilityQueryPayloadByKind, Kind>]?: never };
}[keyof ExplodingDieProbabilityQueryPayloadByKind];

/** Exact analytical result; expectation may be greater than one. */
export interface ExplodingDieProbabilityResult {
  readonly probability_version: 1;
  readonly range: { readonly minimum: bigint; readonly maximum: null };
  readonly value: ProbabilityFraction;
}

/** One ordered weighted numeric face slot; repeated values remain distinct slots. */
export interface WeightedProbabilityFace {
  readonly value: bigint;
  readonly weight: bigint;
}

/** Structured error returned by a failed request in the versioned WASM protocol. */
export interface SourceSpan {
  /** Inclusive UTF-8 byte offset in the original FDN source. */
  readonly start_byte: number;
  /** Exclusive UTF-8 byte offset in the original FDN source. */
  readonly end_byte: number;
}

export class FourFaamWasmError extends Error {
  constructor(code: string, message: string, span?: SourceSpan);
  readonly code: string;
  /** Present for FDN parse errors; coordinates refer to UTF-8 source bytes. */
  readonly span?: SourceSpan;
}

/**
 * Host-neutral wrapper instance. Every rolling call takes and returns explicit
 * snapshot state; no RNG state is retained between calls.
 */
export interface FourFaamDiceEngine {
  readonly abiVersion: 1;
  roundExact(value: ExactRational, config?: RoundingConfig): bigint;
  /** Return the checked exact result; inputs must be reduced and are never rounded. */
  calculateExact(calculation: ExactCalculation): ExactRational;
  /** Start a ChaCha8 snapshot from exactly 32 raw seed bytes; stream defaults to 0n. */
  createSnapshot(seed: Uint8Array, stream?: bigint): RngSnapshot;
  /**
   * Opt in to one 32-byte Web Crypto acquisition. `crypto` defaults to
   * `globalThis.crypto`; explicit null disables acquisition. The returned seed
   * is caller-owned and separate from the snapshot's mutable seed bytes.
   */
  createEntropySnapshot(options?: EntropySnapshotOptions): EntropySnapshotResult;
  /** Validate and round-trip either typed state or its Phase 7 JSON-compatible form. */
  validateSnapshot(snapshot: SnapshotInput): RngSnapshot;
  /** Roll 1..=1024 dice with full-u64 sides and explicit, immutable input state. */
  rollDice(snapshot: SnapshotInput, count: bigint, sides: bigint): NumericDiceRoll;
  /** Exact PMF for equally likely standard dice; counts and sides are positive u64 values. */
  probabilityStandardDice(
    count: bigint,
    sides: bigint,
    limits?: ProbabilityLimits,
  ): FiniteProbabilityResult<bigint>;
  /** Exact sum PMF for ordered physical numeric-face slots (at most 1,024). */
  probabilityNumericFaces(
    count: bigint,
    faces: readonly bigint[],
    limits?: ProbabilityLimits,
  ): FiniteProbabilityResult<bigint>;
  /** Exact sum PMF for ordered weighted numeric-face slots (at most 1,024). */
  probabilityWeightedNumericDice(
    count: bigint,
    faces: readonly WeightedProbabilityFace[],
    limits?: ProbabilityLimits,
  ): FiniteProbabilityResult<bigint>;
  /** Exact per-position mass for ordered weighted face slots (at most 1,024). */
  probabilityWeightedFacePositions(
    faces: readonly WeightedProbabilityFace[],
    limits?: ProbabilityLimits,
  ): FiniteProbabilityResult<bigint>;
  /** Exact finite scalar PMF from exactly one FDN source or opaque Phase 7 AST. */
  probabilityFiniteExpression(
    expression: FiniteProbabilityExpression,
    rounding?: RoundingConfig,
    limits?: ProbabilityLimits,
  ): FiniteProbabilityResult<ExactRational>;
  /** Exact point, inclusive cumulative, or expectation query for a supported exploding die. */
  probabilityExplodingDie(
    die: ExplodingDieInput,
    query: ExplodingDieProbabilityQuery,
    limits?: ProbabilityLimits,
  ): ExplodingDieProbabilityResult;
  /** Exact finite PMF for ordered selected integer, Boolean, and optional-integer profile outputs. */
  probabilityFiniteProfile(
    profileJson: string,
    inputs: readonly ProfileInput[],
    outputIds: readonly number[],
    limits?: ProbabilityLimits,
  ): FiniteProbabilityResult<readonly ProbabilityProfileScalar[]>;
  /** Exact standard-profile 4Faam6 statistics with independently indexed percentage tables. */
  probabilityFourFaam6Statistics(
    configuration: FourFaam6Configuration,
    percentages?: FourFaam6OutcomePercentages,
    limits?: ProbabilityLimits,
  ): FourFaam6ProbabilityStatistics;
  /**
   * Parse and canonically format FDN v1 without consuming random state.
   * Host preflight rejects sources above 4096 UTF-8 bytes with no parse span.
   */
  formatExpression(source: string): string;
  /**
   * Parse FDN v1 and return the native Phase 7 AST JSON text unchanged.
   * Host preflight rejects sources above 4096 UTF-8 bytes.
   */
  parseExpression(source: string): string;
  /**
   * Validate unchanged native Phase 7 AST JSON text. Host preflight rejects
   * AST strings above 32 KiB of UTF-8 before marshalling.
   */
  validateExpressionAst(astJson: string): void;
  /**
   * Return the core's canonical description of unchanged native AST JSON.
   * Host preflight rejects AST strings above 32 KiB of UTF-8. Diagnostic values
   * remain decimal strings; exact measurements are returned as bigint.
   */
  describeExpressionAst(astJson: string): FdnExpressionDescription;
  /** Return ordered native FDN signatures, aliases, arities and cardinalities. */
  expressionVocabulary(): FdnExpressionVocabulary;
  /** Roll an unchanged native Phase 7 AST with explicit snapshot state. */
  rollExpressionAst(snapshot: SnapshotInput, astJson: string): ExpressionRoll;
  /**
   * Evaluate FDN v1 with core default bounds, a 256-draw / 4096-trace-entry
   * web policy, and default Half Up / magnitude rounding. Host preflight rejects
   * sources above 4096 UTF-8 bytes with no parse span; errors return no next snapshot.
   */
  rollExpression(snapshot: SnapshotInput, source: string): ExpressionRoll;
  /**
   * Evaluate a native Phase 7 profile definition supplied as unchanged JSON text.
   * Host preflight limits this primitive string to 32 KiB of UTF-8 before the
   * normal 64 KiB WASM request envelope is encoded. Accepts at most 64 ordered
   * inputs, 32 ordered bindings and 256 aggregate input-list/binding values.
   * Signed i128 values must be bigint. `bindings` follows sample declaration order.
   */
  evaluateProfile(
    profileJson: string,
    inputs: readonly ProfileInput[],
    bindings: readonly (readonly bigint[])[],
  ): ProfileEvaluationResult;
  /** Sample a native profile from explicit state; failures return no next snapshot. */
  rollProfile(
    snapshot: SnapshotInput,
    profileJson: string,
    inputs: readonly ProfileInput[],
  ): ProfileRollResult;
  /** Resolve ordered [Gold, White, Black, Red] faces without sampling. */
  resolveFourFaam6(
    faces: readonly [number, number, number, number],
    configuration: FourFaam6Configuration,
    percentages?: FourFaam6OutcomePercentages,
  ): FourFaam6Resolution;
  /** Roll the standard four-d6 pool from explicit snapshot state. */
  rollFourFaam6(
    snapshot: SnapshotInput,
    configuration: FourFaam6Configuration,
    percentages?: FourFaam6OutcomePercentages,
  ): FourFaam6Roll;
}

/**
 * Instantiate the same bare-WASM artifact in browsers and Node.js. The module
 * must have no imports and export the version 1 transport ABI.
 */
export function createFourFaamDiceEngine(
  source: ArrayBuffer | Uint8Array | WebAssembly.Module,
): Promise<FourFaamDiceEngine>;

/** Convert typed or imported snapshot state to the exact Phase 7 JSON DTO shape. */
export function toPortableSnapshot(snapshot: SnapshotInput): PortableRngSnapshot;
