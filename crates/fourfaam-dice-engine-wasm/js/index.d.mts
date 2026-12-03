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

/** Exact values and losslessly typed per-operation core budget counters. */
export interface NumericDiceRoll {
  readonly values: readonly bigint[];
  readonly total: bigint;
  readonly snapshot: RngSnapshot;
  readonly usage: BudgetUsage;
}

export interface BudgetUsage {
  readonly work_units: bigint;
  readonly logical_draws: bigint;
  readonly raw_rng_calls: bigint;
}

/** Structured error returned by a failed request in the versioned WASM protocol. */
export class FourFaamWasmError extends Error {
  constructor(code: string, message: string);
  readonly code: string;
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
  /** Validate and round-trip either typed state or its Phase 7 JSON-compatible form. */
  validateSnapshot(snapshot: SnapshotInput): RngSnapshot;
  /** Roll 1..=1024 dice with full-u64 sides and explicit, immutable input state. */
  rollDice(snapshot: SnapshotInput, count: bigint, sides: bigint): NumericDiceRoll;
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
