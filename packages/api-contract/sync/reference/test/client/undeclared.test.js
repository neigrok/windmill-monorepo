// A store whose registry declares fewer products than its rows hold (§7.4, §7.5, §7.9, §7.10): between two runs of a carry
// the shared store belongs to gym, and journal's share of it stays as it was written.

import assert from 'node:assert/strict';
import test from 'node:test';
import { Scenario } from '../../vectors/carry-scenario.js';

const OLDER = { build: 'older' };
const SCOPE = 'self/journal';

// A phone signed in with a confirmed page, an unsent save of it and an unsent weigh-in, whose next build declares gym alone.
function phoneBetweenRuns() {
  const phone = new Scenario().elsewhere('Morning walk').signIn('shared', OLDER).sync('shared', OLDER);
  phone.write('Morning walk then tea', OLDER).weighIn(80, OLDER);
  return phone;
}

const journalsShare = (device) => device.replicas.filter((replica) => replica.confirmedRows(SCOPE).length || replica.entries(SCOPE).length)
  .map((replica) => [replica.meta.state, replica.confirmedRows(SCOPE).map(({ x }) => x.body.text), replica.cursorOf(SCOPE).cursor,
    replica.entries(SCOPE).map(({ intent, state }) => [intent.cmd.args.body, state])]);

test('§7.4: a store passes over an undeclared product\'s entries, and a sent one gives its number back with every later one', () => {
  const phone = phoneBetweenRuns();
  phone.push('shared', { ...OLDER, isLost: true });
  const { shared } = phone.stores;
  const numbered = () => shared.activeReplica.entries().map(({ scope, state, n }) => [scope, state, n]);
  assert.deepEqual(numbered(), [[SCOPE, 'sent', 1], ['self/gym', 'ready', undefined]]);

  const request = phone.step({ op: 'push', store: 'shared' });
  assert.deepEqual(request.intents.map(({ n, d }) => [n, d[0].t]), [[1, 'weighin']]);
  assert.deepEqual(numbered(), [[SCOPE, 'ready', undefined], ['self/gym', 'sent', 1]]);
});

test('§7.5, §7.9: another server\'s epoch and a reconcile leave an undeclared product\'s rows and cursor alone', () => {
  const phone = phoneBetweenRuns();
  const before = journalsShare(phone.stores.shared);

  phone.switched().sync('shared');

  assert.equal(phone.stores.shared.activeReplica.meta.serverEpoch, 'ep-gym');
  assert.deepEqual(journalsShare(phone.stores.shared), before);
});

test('§7.10: a sign-out with Keep or Discard and a sign-in leave an undeclared product\'s work where it was written', () => {
  const kept = ['Morning walk', 'Morning walk then tea'];
  const words = (device) => device.replicas.flatMap((replica) => [replica.confirmedRows(SCOPE).map(({ x }) => x.body.text), replica.entries(SCOPE).map(({ intent }) => intent.cmd.args.body)]).flat();
  for (const choice of ['keep', 'discard']) {
    const phone = phoneBetweenRuns().signOut('shared', choice);
    const { shared } = phone.stores;
    assert.deepEqual(words(shared), kept, choice);
    assert.deepEqual(shared.replicas.map((replica) => [replica.meta.state, replica.entries('self/gym').length]), [['anon', 0], ['dormant', choice === 'keep' ? 1 : 0]], choice);

    phone.signIn('shared');
    assert.deepEqual(words(shared), kept, `${choice}, signed in`);
  }

  const phone = new Scenario().write('Signed out words', OLDER);
  phone.signIn('shared');
  const { shared } = phone.stores;
  assert.deepEqual(shared.replicas.map((replica) => [replica.meta.state, replica.entries(SCOPE).length]).sort(), [['anon', 1], ['bound', 0]]);
});
