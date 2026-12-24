// The three product services as the browser's stores reach them, each the reference server of its product.

import { GymProduct } from '../../../../packages/api-contract/sync/reference/gym/product.js';
import { JournalProduct } from '../../../../packages/api-contract/sync/reference/journal/product.js';
import { RoadmapProduct } from '../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { hello, pull } from '../../../../packages/api-contract/sync/reference/server/pull.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { gym, journal, roadmap } from '../../platform/sync/registries.js';

// One product's service, over its registry, which answers a request made as `account`, unless it is not `reachable`. `holds` makes its hello
// say the account holds records there, whatever its state does.
class ProductService {
  constructor(registry, product) {
    const state = ServerState.empty({ epoch: 'ep-1', accounts: { A: { name: 'John Doe' }, B: { name: 'Jane Roe' } } });
    Object.assign(this, { registry, product, state, reachable: true, holds: false });
  }

  answer(endpoint, request, { account, now }) {
    if (!this.reachable) throw new Error('out of reach');

    const timing = { send: { wall: now, mono: now, boot: 'test' }, recv: { wall: now, mono: now, boot: 'test' } };
    if (endpoint === 'hello') {
      const response = hello({ state: this.state, registry: this.registry, account, serverTime: now });
      if (this.holds && response.body.holdsRecords) response.body.holdsRecords[this.registry.name] = true;
      return { response, timing };
    }

    const { state, response } = (endpoint === 'push' ? push : pull)({ state: this.state, registry: this.registry, product: this.product,
      account, request, serverNow: now });
    this.state = state;
    return { response, timing };
  }
}

export function productServices() {
  return {
    roadmap: new ProductService(roadmap, new RoadmapProduct()),
    journal: new ProductService(journal, new JournalProduct()),
    gym: new ProductService(gym, new GymProduct()),
  };
}
