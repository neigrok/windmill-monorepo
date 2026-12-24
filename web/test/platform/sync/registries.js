// Each product's registry as an engine and the reference server read it, over the one document its `registry.js` holds for
// the kit.

import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';
import { registry as gymDeclared } from '../../../src/products/gym/registry.js';
import { registry as journalDeclared } from '../../../src/products/journal/registry.js';
import { registry as roadmapDeclared } from '../../../src/products/roadmap/registry.js';

export const gym = new Registry(gymDeclared.document);
export const journal = new Registry(journalDeclared.document);
export const roadmap = new Registry(roadmapDeclared.document);
