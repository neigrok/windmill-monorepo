import test from 'node:test';
import assert from 'node:assert/strict';
import { renderHook } from '../../gym/harness.mjs';
import { useRoomHolder } from '../../../../src/products/roadmap/room/useRoomAuthority.js';
import { syncSession } from '../../../../src/platform/sync/session.js';

test('the engine’s binding says who holds the room, offline and before the server answers for the account too', (t) => {
  const engine = { state: 'anon', observeEngine: () => () => {}, getSnapshot: () => ({ state: engine.state }) };
  syncSession.publish({ engine, ready: true, signedIn: false });
  t.after(() => syncSession.publish({ engine: null, ready: false, signedIn: false }));
  const room = { owner: true, account: null };
  const hook = renderHook(t, () => useRoomHolder({ ...room }));
  const holderAt = (changes) => {
    Object.assign(room, changes);
    hook.redraw();
    return hook.tree;
  };

  assert.deepEqual(hook.tree, { place: 'device' }, 'a roadmap of the browser’s anon replica is whoever’s at the device');
  engine.state = 'bound';
  syncSession.publish({ signedIn: true });
  assert.deepEqual(holderAt({ account: { id: 'u_olya' } }), { place: 'account', account: 'u_olya' });
  assert.equal(holderAt({ owner: false }), null, 'a reader holds nothing');
});
