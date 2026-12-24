import test from 'node:test';
import assert from 'node:assert/strict';

import { journalRoutes } from '../../../src/products/journal/routes.js';
import { journal as registry } from '../../platform/sync/registries.js';

test('journal registers its one settings section, lazily, with its rail mark, its export and the browser\'s own copy', () => {
  const { section, icon, exports, signedOut } = journalRoutes.settingsSections;
  assert.deepEqual({ section: typeof section, icon: icon.displayName, exports, signedOut }, { section: 'object', icon: 'BookOpen', exports: true, signedOut: true });
});

test('a sign-in question counts the journal\'s pages', () => {
  const { sync } = journalRoutes;
  assert.deepEqual(Object.keys(sync), ['signOutBegins', 'seatWillChange', 'adoptionAnswer', 'adoptionCount', 'signedOutWork']);
  const { counted, ...nouns } = sync.signedOutWork;
  assert.deepEqual(nouns, { type: 'page', many: 'pages' });
  assert.deepEqual([counted(0), counted(1), counted(3)], ['0 pages', '1 page', '3 pages']);
});

test('every account change forgets Talk’s standing', (t) => {
  const data = new Map(Object.entries({ journalTalkStanding: JSON.stringify({ account: 'A', quick: true }), other: 'kept' }));
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: { getItem: (name) => data.get(name) ?? null,
    setItem: (name, value) => data.set(name, value), removeItem: (name) => data.delete(name) } });
  t.after(() => {
    if (previous) Object.defineProperty(globalThis, 'localStorage', previous);
    else delete globalThis.localStorage;
  });

  journalRoutes.forgetDevice({ previous: 'A', next: null });
  assert.deepEqual([...data], [['other', 'kept']]);
});

test('a journal without a written page joins an account unasked, one with writing waits for the person, asked of its written pages alone', () => {
  const answered = { t: 'page', id: '2026-10-01', x: { body: ' \n\u00a0\ufeff' }, f: { mood: [0], energy: [10], source: ['spoken'] } };
  const written = { t: 'page', id: '2026-10-02', x: { body: 'Kept words' }, f: {} };
  const asked = (drawn) => {
    const snapshot = { drawn, stored: drawn, notices: [], loaded: true, firstPullComplete: true };
    const engine = { registry, now: () => Date.parse('2026-10-02T12:00:00Z'), activeReplica: () => 'replica', activeBinding: () => 'binding',
      readMetadata: () => ({ devices: {}, confirmed: new Map(), firstPullComplete: true, commands: [],
        actor: 'writer', isAnonymous: true, checkpoint: { epoch: null, cleanSeq: null } }),
      observe: () => ({ getSnapshot: () => snapshot, release() {} }), device: { activeReplica: { meta: { state: 'anon', serverOffsetMs: 0 }, confirmedRow: () => null } } };
    return [journalRoutes.sync.adoptionAnswer(engine), journalRoutes.sync.adoptionCount(engine)];
  };
  assert.deepEqual([asked([]), asked([answered]), asked([answered, written])], [['add', 0], ['add', 0], [null, 1]]);
});
