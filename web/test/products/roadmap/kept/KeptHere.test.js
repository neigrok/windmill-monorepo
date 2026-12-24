// Kept on this browser beside every room: roadmap's notices in every scope offered as the account menu's row while the
// list shows a change, the row's count the list's count, withdrawn once the last change is discarded, and each notice
// told once.

import test from 'node:test';
import assert from 'node:assert/strict';
import { BrowserSyncEngine } from '../../../../src/platform/sync/engine.js';
import { roadmap as registry } from '../../../platform/sync/registries.js';
import { environment, heldReplicas } from '../../../platform/sync/fakes.js';
import { signIn } from '../../../platform/sync/signIn.js';
import { browserWith, loadScreen, provideReplicas, renderHook, settle } from '../../gym/harness.mjs';

const stamp = '1000:0:r_aaaaaaaaaaaa';
// A signed-in account's roadmap replica in a real browser engine, which every render of the test reads.
async function roadmapAccount(t) {
  const { options } = environment();
  const engine = await BrowserSyncEngine.open({ ...options, registry });
  t.after(() => engine.close());

  await signIn(engine, 'A');
  provideReplicas(t, heldReplicas(engine, { signedIn: true, account: 'A' }));
  return engine;
}
const notice = (n, scope, d, code = 'scope-dead') => ({ id: `notice:g${n}/0`, scope, code, content: { d }, at: 1800000000000 });
// The list Kept on this browser renders, null while it is closed.
const listIn = (tree) => tree && tree.props.children;

test('the account menu is offered Kept here with the count of changes the list shows, the list opens from it, and the row leaves with the last change', async (t) => {
  browserWith();
  Object.assign(globalThis.window, { setTimeout: () => 0, clearTimeout: () => {} });
  const engine = await roadmapAccount(t);
  await engine.write(null, (device) => device.activeReplica.notices.push(
    notice(1, 'tree/t_0000000000000001', [{ t: 'node', id: 'a', f: { label: ['Read the wind', stamp], description: ['Spot the shifts.', stamp] } }]),
    notice(2, 'self/overlay/t_0000000000000001', [{ t: 'progress', id: 'a', f: { mark: [{ status: 'complete', outOfOrder: false }, stamp] } }]),
    notice(3, 'tree/t_0000000000000001', [{ t: 'node', id: 'b', f: { label: ['Odd', stamp] } }], 'invalid'),
    notice(4, 'self/gym', [{ t: 'routine', id: 'r1', f: { name: ['Push', stamp] } }]),
  ));
  const { useOfferedAccountRows } = await loadScreen('shell/ProductSessions.jsx');
  const { KeptHere } = await loadScreen('products/roadmap/kept/KeptHere.jsx');
  const menu = renderHook(t, () => useOfferedAccountRows(), { live: true });
  const kept = renderHook(t, () => KeptHere(), { live: true });
  await settle();
  assert.deepEqual(menu.tree.map(({ label, count }) => ({ label, count })), [{ label: 'Kept on this browser', count: 1 }]);
  assert.deepEqual(JSON.parse(globalThis.window.localStorage.getItem('windmill:roadmap:kept-told')), ['notice:g1/0', 'notice:g2/0', 'notice:g3/0'],
    'every notice of roadmap\'s is told or reported once, a change that cannot land whether or not the list shows it');
  assert.equal(listIn(kept.tree), null);

  menu.tree[0].onSelect();
  const list = listIn(kept.tree);
  assert.equal(list.type.name, 'KeptList');
  assert.deepEqual(list.props.notices.map(({ id }) => id), ['notice:g1/0', 'notice:g2/0', 'notice:g3/0']);

  await engine.dismissNotices(['notice:g1/0']);
  await settle();
  assert.deepEqual(menu.tree, [], 'a list with nothing to show offers no row');
});
