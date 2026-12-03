export type RoundingMode = 'down' | 'up' | 'half_down' | 'half_up';
export type RoundingConvention = 'directional' | 'magnitude';

/** A rational supplied losslessly as bigint fields; denominator must be positive. */
export interface ExactRational {
  readonly numerator: bigint;
  readonly denominator: bigint;
}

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

/** Exact FDN v1 result; unlike the trace, primary rational/counter fields are bigint. */
export interface ExpressionRoll {
  readonly value: ExactRational;
  readonly snapshot: RngSnapshot;
  readonly budget_usage: BudgetUsage;
  readonly trace_usage: { readonly entries: bigint };
  readonly trace: FdnEvaluationTrace;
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
  /**
   * Parse and canonically format FDN v1 without consuming random state.
   * Host preflight rejects sources above 4096 UTF-8 bytes with no parse span.
   */
  formatExpression(source: string): string;
  /**
   * Evaluate FDN v1 with core default bounds, a 256-draw / 4096-trace-entry
   * web policy, and default Half Up / magnitude rounding. Host preflight rejects
   * sources above 4096 UTF-8 bytes with no parse span; errors return no next snapshot.
   */
  rollExpression(snapshot: SnapshotInput, source: string): ExpressionRoll;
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
