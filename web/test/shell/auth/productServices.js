import { GymProduct } from '../../../../packages/api-contract/sync/reference/gym/product.js';
import { JournalProduct } from '../../../../packages/api-contract/sync/reference/journal/product.js';
import { RoadmapProduct } from '../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { FakeTransport } from '../../platform/sync/fakes.js';
import { gym, journal, roadmap } from '../../platform/sync/registries.js';

// The three product services as the browser's stores reach them, each the reference server of its product by the clock `now`.
export function productServices(now) {
  return {
    roadmap: new FakeTransport({ registry: roadmap, product: new RoadmapProduct(), now }),
    journal: new FakeTransport({ registry: journal, product: new JournalProduct(), now }),
    gym: new FakeTransport({ registry: gym, product: new GymProduct(), now }),
  };
}

// The service's hello says the account holds records there, whatever its state does.
export function saysHeld(service) {
  service.on('hello', async (serve) => {
    const answer = await serve();
    if (answer.response.body.holdsRecords) answer.response.body.holdsRecords[service.registry.name] = true;
    return answer;
  });
}

// The service answers nothing, until `comesBack`.
export function isOutOfReach(service) {
  for (const endpoint of ['hello', 'push', 'pull']) service.on(endpoint, () => { throw new TypeError('Failed to fetch'); });
}

export function comesBack(service) {
  for (const endpoint of ['hello', 'push', 'pull']) service.on(endpoint, null);
}
