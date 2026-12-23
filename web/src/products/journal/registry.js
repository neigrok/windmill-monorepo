// Journal's registry: the types its replica and the journal service sync.

import journal from '../../../../packages/api-contract/journal/sync/journal.registry.json' with { type: 'json' };
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';

export const registry = new Registry(journal);
