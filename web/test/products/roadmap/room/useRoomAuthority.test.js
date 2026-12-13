import test from 'node:test';
import assert from 'node:assert/strict';
import { provideReplicas, renderHook } from '../../gym/harness.mjs';
import { useRoomHolder } from '../../../../src/products/roadmap/room/useRoomAuthority.js';
import { registry } from '../../../../src/platform/sync/schema.js';
import { SyncReplicas, SyncSession } from '../../../../src/platform/sync/session.js';
import { StoreName } from '../../../../src/platform/sync/store.js';

test('the engine’s binding says who holds the room, offline and before the server answers for the account too', (t) => {
  const engine = { state: 'anon', observeEngine: () => () => {}, getSnapshot: () => ({ state: engine.state }) };
  const session = new SyncSession({ registry, storeName: StoreName.shared(), base: '', products: Object.keys(registry.products) });
  session.publish({ engine, ready: true, signedIn: false });
  provideReplicas(t, new SyncReplicas([session]));

  const room = { owner: true, account: null };
  const hook = renderHook(t, () => useRoomHolder({ ...room }));
  const holderAt = (changes) => {
    Object.assign(room, changes);
    hook.redraw();
    return hook.tree;
  };

  assert.deepEqual(hook.tree, { place: 'device' }, 'a roadmap of the browser’s anon replica is whoever’s at the device');
  engine.state = 'bound';
  session.publish({ signedIn: true });
  assert.deepEqual(holderAt({ account: { id: 'u_olya' } }), { place: 'account', account: 'u_olya' });
  assert.equal(holderAt({ owner: false }), null, 'a reader holds nothing');
});
