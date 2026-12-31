// The journal's service at the other end of the cable, as far as a phone syncs its pages with it. It is the engine's own
// reference server over the journal's registry, so a page is taken, refused and given back here as it is anywhere.

import { readFileSync } from 'node:fs';

import { Registry } from '../../../packages/api-contract/sync/reference/core/registry.js';
import { JournalProduct } from '../../../packages/api-contract/sync/reference/journal/product.js';
import { principalOf } from '../../../packages/api-contract/sync/reference/server/credentials.js';
import { hello, pull } from '../../../packages/api-contract/sync/reference/server/pull.js';
import { push } from '../../../packages/api-contract/sync/reference/server/push.js';
import { ServerState } from '../../../packages/api-contract/sync/reference/server/state.js';
import { SESSION, USER } from './account.mjs';

const REGISTRY = new URL('../../../packages/api-contract/journal/sync/journal.registry.json', import.meta.url);

export class JournalRecords {
  #registry = new Registry(JSON.parse(readFileSync(REGISTRY, 'utf8')));
  #product = new JournalProduct();
  #state = ServerState.empty({ epoch: 'drive', accounts: { [USER.id]: { name: USER.name } } });

  // None where it is asked for something that is not its records. It has no live line, so a phone asks for changes by itself.
  answer(method, path, body, headers) {
    const { account, credential } = principalOf(Object.entries(headers), { [SESSION]: USER.id });
    const asked = { state: this.#state, registry: this.#registry, product: this.#product, account, credential };
    const serverNow = Date.now();

    const request = `${method} ${path}`;
    if (request === 'GET /journal/v1/sync/hello') return this.#told(hello({ ...asked, serverTime: serverNow }));
    if (request === 'POST /journal/v1/sync/pull') return this.#kept(pull({ ...asked, request: JSON.parse(body), serverNow }));
    if (request === 'POST /journal/v1/sync/push') return this.#kept(push({ ...asked, request: JSON.parse(body), serverNow }));
    if (request === 'GET /journal/v1/sync/live') return { status: 503, told: { error: 'unavailable' } };
    return null;
  }

  // The pages that stand here, by their day.
  get pages() {
    const rows = this.#state.rowsOf(`acct:${USER.id}/journal`).filter((row) => row.t === 'page');
    return Object.fromEntries(rows.map((row) => [row.id, row.x.body.text]));
  }

  #kept({ state, response }) {
    this.#state = state;
    return this.#told(response);
  }

  #told({ status, body }) {
    return { status, told: body };
  }
}
