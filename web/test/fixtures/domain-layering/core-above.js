// @ts-check
// layer: kit
// file: core/records.js
// expect: 7: import '../values.js' is not a kit import
// expect: 8: import '../../../../../packages/api-contract/sync/reference/core/rows.js' is not a kit import
import { jcs } from './jcs.js';
import { Path } from '../values.js';
import { recordKey } from '../../../../../packages/api-contract/sync/reference/core/rows.js';
export const all = [jcs, Path, recordKey];
