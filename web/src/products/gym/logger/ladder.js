import { WeightLadder } from '../domain/units.js';
import { SetRules } from '../domain/training.js';
import { decimalText } from '../../../platform/i18n/index.js';

export function steps(weight, lightening = false) {
  const { small, large } = WeightLadder.steps(Math.abs(weight), lightening);
  return [small, large];
}

export const round = WeightLadder.round;
export const snap = WeightLadder.onGrid;
export const bump = WeightLadder.bump;
export const bumpReps = WeightLadder.bumpReps;

// The rack's four steps as a lifter reads them, `−10 −2.5 +2.5 +10`: the domain's steps in the formatting locale's
// decimals.
export function ladderLabels(weight) {
  const down = WeightLadder.steps(Math.abs(weight), weight > 0);
  const up = WeightLadder.steps(Math.abs(weight), weight < 0);
  return [`−${decimalText(down.large)}`, `−${decimalText(down.small)}`, `+${decimalText(up.small)}`, `+${decimalText(up.large)}`];
}

// DOM order; the inner pair is the small step.
export const LADDER_KEYS = [
  { direction: -1, big: true, weight: 'outer' },
  { direction: -1, big: false, weight: 'inner' },
  { direction: 1, big: false, weight: 'inner' },
  { direction: 1, big: true, weight: 'outer' },
];

export const REPS_FLOOR = SetRules.reps.min;
