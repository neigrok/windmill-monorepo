import test from 'node:test';
import assert from 'node:assert/strict';

import { journalRoutes } from '../../../src/products/journal/routes.js';
import { CarryLedger, OldStore, Seat } from '../../../src/products/journal/domain/carry.js';
import { EditorDraft, PendingClaim } from '../../../src/products/journal/domain/writing.js';
import { registry } from '../../../src/products/journal/registry.js';

test('journal registers its one settings section, lazily, with its rail mark, its export and the browser\'s own copy', () => {
  const { section, icon, exports, signedOut } = journalRoutes.settingsSections;
  assert.deepEqual({ section: typeof section, icon: icon.displayName, exports, signedOut }, { section: 'object', icon: 'BookOpen', exports: true, signedOut: true });
});

test('journal hands the engine its claim hooks, and a sign-in question counts its pages', () => {
  const { sync } = journalRoutes;
  assert.deepEqual(Object.keys(sync).sort(), ['adoptDeviceRows', 'adoptionAnswer', 'adoptionCount', 'onPushResult', 'pendingDeviceWork', 'prepare', 'seatWillChange', 'signedOutWork']);
  const document = { body: 'words', mood: null, energy: null, source: 'typed' };
  const pending = new PendingClaim({ day: '2026-10-01', claimId: 'c1', document });
  pending.edit({ ...document, body: 'later words' });
  const rows = {
    'pendingClaim:c1': pending.json,
    'pendingClaim:c2': new PendingClaim({ day: '2026-10-01', claimId: 'c2', document }).json,
    [EditorDraft.key]: new EditorDraft({ day: '2026-10-01', document }).json,
    contentClock: { ms: 1, counter: 0 },
  };
  assert.deepEqual(sync.pendingDeviceWork('journal', rows), [EditorDraft.key, 'pendingClaim:c1']);
  assert.deepEqual(sync.pendingDeviceWork('gym', rows), []);
  const { counted, ...nouns } = sync.signedOutWork;
  assert.deepEqual(nouns, { type: 'page', many: 'pages' });
  assert.deepEqual([counted(0), counted(1), counted(3)], ['0 pages', '1 page', '3 pages']);
});

test('before the seat changes, the old pages its replica\'s ledger records leave this browser\'s storage, and the rest wait', (t) => {
  const key = 'wm.journal.v2.pages.u.A';
  const entry = (day, body) => ({ [day]: { page: { day, body, mood: null, energy: null, source: 'typed', stamp: '' }, needsPush: true, read: false } });
  const [carried] = OldStore.read(key, JSON.stringify(entry('2026-10-01', 'carried'))).pages;
  const data = new Map([[key, JSON.stringify({ ...entry('2026-10-01', 'carried'), ...entry('2026-10-02', 'not carried yet') })]]);
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: { get length() { return data.size; }, key: (index) => [...data.keys()][index] ?? null,
    getItem: (name) => data.get(name) ?? null, setItem: (name, value) => data.set(name, value), removeItem: (name) => data.delete(name) } });
  t.after(() => {
    if (previous) Object.defineProperty(globalThis, 'localStorage', previous);
    else delete globalThis.localStorage;
  });
  const engine = { closed: false, device: { activeReplica: { meta: { state: 'bound', account: 'A' } } },
    readDeviceRows: (product) => (product === 'journal' ? { [CarryLedger.key(Seat.of('A'))]: { pages: [carried.digest] } } : {}) };
  journalRoutes.sync.seatWillChange(engine);
  assert.deepEqual([...data.entries()], [[key, JSON.stringify(entry('2026-10-02', 'not carried yet'))]]);
});

test('every account change forgets Talk’s standing and the old pages no account can be shown to own, those the journal\'s replica kept among them, and keeps those its account still owns, and a closure takes them all from this browser', async (t) => {
  const page = (day, body) => JSON.stringify({ [day]: { page: { day, body, mood: null, energy: null, source: 'typed', stamp: '' }, needsPush: true, read: false } });
  const kept = { 'wm.journal.v2.pages.anon': page('2026-10-03', 'written signed out') };
  const owned = { 'wm.journal.v2.pages.u.A': page('2026-10-01', 'not carried yet'), 'wm.journal.pages.u.A': page('2026-10-02', 'first version') };
  const unattributed = { 'wm.journal.pages': page('2026-10-04', 'first version, unscoped'),
    'wm.journal.v2.pages.unclaimed': page('2026-10-05', 'unattributed'), 'wm.journal.v2.pages.unclaimed.0123456789abcdef': page('2026-10-06', 'returned') };
  const standing = { journalTalkStanding: JSON.stringify({ account: 'A', quick: true }) };
  const data = new Map(Object.entries({ ...kept, ...owned, ...unattributed, ...standing }));
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: { get length() { return data.size; }, key: (index) => [...data.keys()][index] ?? null,
    getItem: (name) => data.get(name) ?? null, setItem: (name, value) => data.set(name, value), removeItem: (name) => data.delete(name) } });
  t.after(() => {
    if (previous) Object.defineProperty(globalThis, 'localStorage', previous);
    else delete globalThis.localStorage;
  });
  const engine = { closed: false, device: { meta: { journalUnclaimed: [{ day: '2026-10-07', body: 'kept by the replica' }], authGeneration: 1 } },
    write: async (operation, change) => change(engine.device) };

  await journalRoutes.forgetDevice({ previous: 'A', next: null }, engine);
  assert.deepEqual({ data: Object.fromEntries(data), meta: engine.device.meta }, { data: { ...kept, ...owned }, meta: { authGeneration: 1 } });

  for (const [key, value] of Object.entries({ ...unattributed, ...standing })) data.set(key, value);
  await journalRoutes.forgetDevice({ previous: 'A', next: 'B' }, engine);
  assert.deepEqual(Object.fromEntries(data), { ...kept, ...owned });

  data.set('journalTalkStanding', standing.journalTalkStanding);
  await journalRoutes.forgetDevice({ previous: 'A', next: null, closed: true }, engine);
  assert.deepEqual(Object.fromEntries(data), kept);
});

test('only unwritten journal work is adopted without a personal-data question', () => {
  const day = '2026-10-01';
  const blank = { body: ' \n\u00a0\ufeff', mood: 0, energy: 10, source: 'spoken' };
  const written = { ...blank, body: 'Kept words' };
  const draft = new EditorDraft({ day, document: written });
  const cases = [
    { devices: {}, answer: 'add' },
    { devices: { 'pendingClaim:blank': new PendingClaim({ day, claimId: 'blank', document: blank }).json }, answer: 'add' },
    { devices: { 'pendingClaim:written': new PendingClaim({ day, claimId: 'written', document: written }).json }, answer: null },
    { devices: { [EditorDraft.key]: draft.json }, answer: null },
    { devices: { [draft.recoveryKey]: draft.json }, answer: null },
    { devices: {
      'pendingClaim:blank': new PendingClaim({ day: '2026-09-30', claimId: 'blank', document: blank }).json,
      'pendingClaim:written': new PendingClaim({ day, claimId: 'written', document: written }).json,
      [EditorDraft.key]: draft.json,
    }, answer: null },
  ];
  for (const { devices, answer } of cases) {
    const snapshot = { drawn: [], stored: [], notices: [], loaded: true, firstPullComplete: true };
    const engine = { registry, now: () => Date.parse(`${day}T12:00:00Z`), activeReplica: () => 'replica', activeBinding: () => 'binding',
      readMetadata: () => ({ devices, confirmed: new Map(), firstPullComplete: true, commands: [],
        actor: 'writer', isAnonymous: true, checkpoint: { epoch: null, cleanSeq: null } }),
      readDeviceRows: () => devices,
      observe: () => ({ getSnapshot: () => snapshot, release() {} }), device: { activeReplica: {
        meta: { state: 'anon', serverOffsetMs: 0 }, confirmedRow: () => null,
      } } };
    assert.equal(journalRoutes.sync.adoptionAnswer(engine), answer);
    assert.equal(journalRoutes.sync.adoptionCount(engine), answer === 'add' ? 0 : 1);
  }
});
