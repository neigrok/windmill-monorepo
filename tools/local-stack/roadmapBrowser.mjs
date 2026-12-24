// A browser of one account in roadmap, signed in with the session a stack minted. It asks roadmap's service itself, not the
// origin, so it works while a suite has the phone's connection away. `session` is a file holding {account, token, email}.

import { readFileSync } from 'node:fs';
import { registry } from '../../web/src/products/roadmap/registry.js';
import { RoadmapRefusals, RoadmapScopes } from '../../web/src/products/roadmap/domain/roadmapRules.js';
import { ProductBrowser } from './productBrowser.mjs';

export const roadmap = Object.freeze({ registry, scope: RoadmapScopes.account, refusals: RoadmapRefusals });

export class RoadmapBrowser {
  static open({ service, session }) {
    const { account, token } = JSON.parse(readFileSync(session, 'utf8'));
    return ProductBrowser.open({ service, account, token, product: roadmap });
  }
}
