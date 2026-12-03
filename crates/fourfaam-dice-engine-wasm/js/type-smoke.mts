import {
  createFourFaamDiceEngine,
  type ExactRational,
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

async function checkPublicTypes(source: ArrayBuffer): Promise<void> {
  const engine = await createFourFaamDiceEngine(source);
  const result: bigint = engine.roundExact(value, config);

  // @ts-expect-error Wide integer inputs must not pass through Number.
  engine.roundExact({ numerator: 9_007_199_254_740_992, denominator: 1n });
  // @ts-expect-error The exact result is bigint, not Number.
  const lossyResult: number = result;
  void lossyResult;
}

void checkPublicTypes;
