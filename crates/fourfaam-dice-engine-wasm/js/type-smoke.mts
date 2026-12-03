import {
  createFourFaamDiceEngine,
  toPortableSnapshot,
  type ExactRational,
  type NumericDiceRoll,
  type PortableRngSnapshot,
  type RngSnapshot,
  type RoundingConfig,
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
  const first: bigint = result.values[0];
  void [rounded, total, draws, first];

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
  void [lossyTotal, lossyCounter];
}

void checkPublicTypes;
