// @ts-check
// layer: domain
// file: notes.js
// expect: 9: import '../gymRuntime.js' is not a domain import
// expect: 10: import '../../journal/domain/page.js' is not a domain import
// expect: 11: import '../../../platform/sync/engine.js' is not a domain import
// expect: 12: import '../../../platform/sync/react.js' is not a domain import
// expect: 13: import '../../../../../packages/api-contract/sync/reference/core/jcs.js' is not a domain import
import { createGymApi } from '../gymRuntime.js';
import { Page } from '../../journal/domain/page.js';
import { BrowserSyncEngine } from '../../../platform/sync/engine.js';
import { useSyncEngine } from '../../../platform/sync/react.js';
import { jcs } from '../../../../../packages/api-contract/sync/reference/core/jcs.js';
export const all = [createGymApi, Page, BrowserSyncEngine, useSyncEngine, jcs];
