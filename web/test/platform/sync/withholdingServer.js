// The shared composition's C++ server through roadmap's cut-over: it binds every product, and holds nothing of one it withholds (engine.md §9.2).

import { intentDigest } from '../../../../packages/api-contract/sync/reference/core/wire.js';
import { ComposedProduct } from '../../../../packages/api-contract/sync/reference/server/composed-product.js';
import { hello, pull } from '../../../../packages/api-contract/sync/reference/server/pull.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { GymProduct } from '../../../../packages/api-contract/sync/reference/gym/product.js';
import { JournalProduct } from '../../../../packages/api-contract/sync/reference/journal/product.js';
import { RoadmapProduct } from '../../../../packages/api-contract/sync/reference/roadmap/product.js';

export class WithholdingServer {
  constructor(registry, accounts) {
    this.registry = registry;
    this.product = new ComposedProduct(registry, { gym: new GymProduct(), journal: new JournalProduct(), roadmap: new RoadmapProduct() });
    this.state = ServerState.empty({ epoch: 'ep-1', accounts });
    this.withheld = null;
  }

  withhold(product) {
    this.withheld = product;
  }

  // The refusal admission answers an intent in `scope` before step 3, null for a scope of a product it serves.
  withheldCode(scope) {
    if (this.withheld === null || this.registry.productOfRef(scope) !== this.withheld) return null;
    return scope === `self/${this.withheld}` ? 'forbidden' : 'not-found';
  }

  // The transport's answer to a request to `endpoint` served as `account`, at `now` on its clock and the device's.
  answer(endpoint, request, account, now) {
    const timing = { send: { wall: now, mono: now, boot: 'test' }, recv: { wall: now, mono: now, boot: 'test' } };
    if (endpoint === 'hello') return { response: this.hello(account, now), timing };
    if (endpoint === 'pull') return { response: this.pull(request, account, now), timing };
    return { response: this.push(request, account, now), timing };
  }

  hello(account, serverTime) {
    const response = hello({ state: this.state, registry: this.registry, account, serverTime });
    if (this.withheld === null || !response.body.holdsRecords) return response;

    const body = structuredClone(response.body);
    body.holdsRecords[this.withheld] = false;
    if (body.holdings[this.withheld]) body.holdings[this.withheld] = { count: 0, lastWrittenAt: null };
    return { ...response, body };
  }

  // A withheld scope is pulled as from a server that holds nothing at all: its product scope absent, its trees `not-found`.
  pull(request, account, serverNow) {
    const served = request.scopes.filter(({ scope }) => this.withheldCode(scope) === null);
    const out = pull({ state: this.state, registry: this.registry, product: this.product, account, request: { scopes: served }, serverNow });
    this.state = out.state;
    if (out.response.status !== 200) return out.response;

    const withheld = request.scopes.filter(({ scope }) => this.withheldCode(scope) !== null);
    const nothing = ServerState.empty({ epoch: this.state.epoch, accounts: this.state.accounts });
    const absent = pull({ state: nothing, registry: this.registry, product: this.product, account, request: { scopes: withheld }, serverNow });
    const pages = new Map([...out.response.body.pages, ...absent.response.body.pages].map((page) => [page.scope, page]));
    return { ...out.response, body: { ...out.response.body, pages: request.scopes.map(({ scope }) => pages.get(scope)) } };
  }

  // Intents go one at a time, so a withheld one takes its `n` with its refusal and admission never sees it.
  push(request, account, serverNow) {
    let answered = this.admitted({ ...request, intents: [] }, account, serverNow);
    if (answered.status !== 200) return answered;

    const results = [];
    for (const intent of [...request.intents].sort((a, b) => a.n - b.n)) {
      const code = this.withheldCode(intent.scope);
      if (code !== null && intent.n === this.state.replicas[request.replica].lastN + 1) {
        this.state = this.state.clone();
        this.state.putResult(request.replica, { n: intent.n, digest: intentDigest(intent), result: { s: 'refused', code }, faults: 0 });
        this.state.replicas[request.replica].lastN = intent.n;
        results.push({ n: intent.n, s: 'refused', code });
        continue;
      }

      answered = this.admitted({ ...request, intents: [intent] }, account, serverNow);
      if (answered.status !== 200) return answered;
      results.push(...answered.body.results);
      if (answered.body.retry) break;
    }
    return { ...answered, body: { ...answered.body, lastN: this.state.replicas[request.replica].lastN, results } };
  }

  admitted(request, account, serverNow) {
    const out = push({ state: this.state, registry: this.registry, product: this.product, account, request, serverNow });
    this.state = out.state;
    return out.response;
  }
}
