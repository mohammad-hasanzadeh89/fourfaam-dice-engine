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

/** Structured error returned by a failed request in the versioned WASM protocol. */
export class FourFaamWasmError extends Error {
  constructor(code: string, message: string);
  readonly code: string;
}

/**
 * Host-neutral wrapper instance. The exact rounding operation delegates to the
 * core `ExactRational` and `RoundingConfig` implementation.
 */
export interface FourFaamDiceEngine {
  readonly abiVersion: 1;
  roundExact(value: ExactRational, config?: RoundingConfig): bigint;
}

/**
 * Instantiate the same bare-WASM artifact in browsers and Node.js. The module
 * must have no imports and export the version 1 transport ABI.
 */
export function createFourFaamDiceEngine(
  source: ArrayBuffer | Uint8Array | WebAssembly.Module,
): Promise<FourFaamDiceEngine>;
