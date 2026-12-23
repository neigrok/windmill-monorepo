// Journal's composition: the types and commands its replica and the journal service sync.

import journal from '../../../../packages/api-contract/sync/journal.registry.json' with { type: 'json' };
import { composeRegistry } from '../../../../packages/api-contract/sync/reference/core/composition.js';
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';

const composition = { composition: 'journal', registries: ['journal.registry.json'] };
export const registry = new Registry(composeRegistry(composition, { 'journal.registry.json': journal }));
