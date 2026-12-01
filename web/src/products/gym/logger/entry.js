// A PERFORMED SET's bands, read off what a lifter typed: a set that was performed may name 1–99
// reps. The ROUTINE TARGET's band is 1–100 and lives in routines.js, which enforces it for the
// target sheet.

import { t } from '../i18n/index.js';
import { fmtKg } from '../log.js';
import { round } from './ladder.js';
import { parseDecimal } from '../../../platform/i18n/index.js';

export const LOGGER_REPS_MIN = 1;
export const LOGGER_REPS_MAX = 99;

// The line under a valid weight is the unit and nothing else: both separators are accepted, so there
// is nothing to explain.
export const WEIGHT_UNIT = t('gym.logger.weightUnit');
export const REPS_HINT = t('gym.logger.repsHint');

// In the same words the target sheet uses, with this screen's
// own rep band in the one sentence that names a band.
export const ONE_DECIMAL = t('gym.planning.oneDecimal');
export const NOT_A_NUMBER = t('gym.planning.notANumber');
export const REPS_BAND = t('gym.logger.repsBand');

export function parseEntry(pad, mode, current) {
  const raw = pad.text.trim();
  if (raw === '' || raw === '-') {
    return { valid: false, value: null, message: t('gym.logger.enterNumber', { weight: fmtKg(current) }) };
  }
  if ((raw.match(/[.,]/g) || []).length > 1) {
    return { valid: false, value: null, message: ONE_DECIMAL };
  }
  const value = parseDecimal(raw);
  if (!Number.isFinite(value)) {
    return { valid: false, value: null, message: NOT_A_NUMBER };
  }
  // The server refuses reps < 1.
  if (mode === 'reps' && (value < LOGGER_REPS_MIN || value > LOGGER_REPS_MAX || value % 1 !== 0)) {
    return { valid: false, value: null, message: REPS_BAND };
  }
  if (mode === 'weight') return { valid: true, value: round(value), message: WEIGHT_UNIT };
  return { valid: true, value, message: REPS_HINT };
}
