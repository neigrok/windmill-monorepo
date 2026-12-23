// Appendix A.3: a page's text, ratings and older versions, its first run, and the pages of a signed-out device.

import { CONSTANTS } from '../core/constants.js';
import { replaceRow } from '../core/digest.js';
import { compactRow } from '../core/rows.js';
import { Device, Replica } from '../client/replica.js';
import { JournalProduct } from '../journal/product.js';
import { admit } from '../server/admit.js';
import { hello } from '../server/pull.js';
import { keptRevisions } from '../server/revisions.js';
import { ServerState } from '../server/state.js';
import { OTHER, productRegistry, st, vector } from './fixtures.js';
import { Session } from './steps.js';

export const journalRegistry = productRegistry('journal');
export const journalProduct = new JournalProduct();

const SCOPE = 'self/journal';
const KEY = 'acct:A/journal';
const DAY = '2026-10-01';
const NEXT_DAY = '2026-10-02';
const A = { kind: 'replica', account: 'A', replica: 'rp_0000000000000000000000000000000a', n: 1 };
const RETIRED = { placeholder: 'retired', privacyLine: 'retired', firstPage: 'retired' };

const registers = (values, stamp) => Object.fromEntries(Object.entries(values).map(([name, value]) => [name, [value, stamp]]));
const text = (words, rev, merged = false) => ({ body: { text: words, rev, merged } });
const page = (seq, { id = DAY, words, rated, merged } = {}) => compactRow({
  t: 'page', id, ...(rated ? { f: registers(rated, st(1000 * seq)) } : {}), ...(words === undefined ? {} : { x: text(words, seq, merged) }), seq, rc: 1000, ru: 1000 * seq,
});
const older = (rev, words, id = DAY) => ({ t: 'page', id, field: 'body', rev, text: words, archivedAt: 1000 * rev });

export function journalState(rows = [], revisions = []) {
  const state = ServerState.empty({ epoch: 'ep-1', accounts: { A: { name: 'Ann' } } });
  const scope = state.insertScope(KEY, { kind: 'product', owner: 'A' });
  for (const row of rows) {
    state.putRow(KEY, row);
    scope.digest = replaceRow(scope.digest, undefined, state.row(KEY, row.t, row.id));
  }
  scope.seq = Math.max(0, ...rows.map((row) => row.seq));
  if (revisions.length > 0) state.revisions[KEY] = revisions;
  return state.toJSON();
}

function admitted(name, state, deltas, { origin = A, cmd } = {}) {
  const input = { state, origin, intent: { scope: SCOPE, d: deltas, ...(cmd ? { cmd } : {}) }, serverNow: 9000 };
  const outcome = admit({ ...input, state: new ServerState(input.state), registry: journalRegistry, product: journalProduct, limits: CONSTANTS });
  return vector(name, input, { result: outcome.result, state: outcome.state.toJSON() });
}

function pageVectors() {
  const write = ({ id = DAY, words, base, rated, at = 8000 }) => ({
    t: 'page', id, ...(rated ? { f: registers(rated, st(at)) } : {}), ...(words === undefined ? {} : { x: { body: { text: words, base } } }),
  });
  const kept = [older(1, 'Had tea.'), older(2, 'Slept late.', NEXT_DAY)];
  const written = (words) => journalState([page(3, { words, rated: { mood: 6, energy: 3, source: 'spoken' } }), page(4, { id: NEXT_DAY, words: 'Slept well.' })], kept);
  const deleted = { words: '', rated: { mood: null, energy: null, source: 'typed' } };
  const invitations = (values, at) => ({ t: 'journalState', id: 'journalState', f: registers(values, st(at)) });
  const long = 'x'.repeat(131_066);
  return [
    admitted('a day\'s first page comes with its ratings and its invitations', journalState(), [
      write({ words: 'Had tea.\n', base: { text: '' }, rated: { mood: 0, source: 'spoken' } }), invitations(RETIRED, 8000),
    ]),
    admitted('a rating alone moves no text and keeps no older version', written('Had tea. Read.'), [write({ rated: { mood: 0 } })]),
    admitted('null takes an answer back', written('Had tea. Read.'), [write({ rated: { mood: null } })]),
    admitted('an earlier answer loses to the one that stands', written('Had tea. Read.'), [write({ rated: { mood: 9, energy: 9 }, at: 2000 })]),
    admitted('ratings on a day without words make no page that shows', journalState(), [write({ rated: { mood: 7 } })]),
    admitted('an edit over the page as it stands keeps the page it replaces', written('Had tea. Read.'), [write({ words: 'Had tea. Read a book.', base: { rev: 3 } })]),
    admitted('two edits of one day made apart both stay', written('Had tea. Read.'), [write({ words: 'Walked home. Had tea.', base: { rev: 1 } })]),
    admitted('a delete forgets the day\'s older versions and no other day\'s', written('Had tea. Read.'), [write({ ...deleted, base: { rev: 3 } })]),
    admitted('a delete made without seeing the last edit leaves that edit\'s words alone', written('Had tea. Read.'), [write({ ...deleted, base: { rev: 1 } })]),
    admitted('an edit made without seeing the delete names a version that is gone', journalState([page(3, { words: '', rated: deleted.rated })]), [
      write({ words: 'Had tea. Read.', base: { rev: 1 } }),
    ]),
    admitted('sent again over its text, that edit leaves its own words alone', journalState([page(3, { words: '', rated: deleted.rated })]), [
      write({ words: 'Had tea. Read.', base: { text: 'Had tea.' } }),
    ]),
    admitted('a page signed-out work joins has the account\'s words first, and its answers where that work gave none', written('Had tea. Read.'), [
      write({ words: 'Walked home.', base: { text: '' }, rated: { energy: 8 } }),
    ]),
    admitted('signed-out words that hold the account\'s page say it once', written('Had tea.'), [write({ words: 'Walked home. Had tea.', base: { text: '' } })]),
    admitted('a page of 131072 bytes', journalState([page(3, { words: 'Read.' })]), [write({ words: long.slice(1), base: { text: '' } })]),
    admitted('two texts whose page is past 131072 bytes', journalState([page(3, { words: 'Read.' })]), [write({ words: long, base: { text: '' } })]),
    admitted('an invitation that retired does not come back', journalState([{ ...invitations(RETIRED, 1000), seq: 1, rc: 1000, ru: 1000 }]), [
      invitations({ firstPage: 'pending', scales: 'pending' }, 8000),
    ]),
    ...['0000-01-01', '1900-02-29', '2026-02-29', '2026-04-31', '2026-13-01', '2026-1-01'].map((id) => (
      admitted(`${id} is no day`, journalState(), [write({ id, words: 'Had tea.', base: { text: '' } })]))),
    ...['0001-01-01', '2000-02-29', '9999-12-31'].map((id) => (
      admitted(`${id} is a day`, journalState(), [write({ id, words: 'Had tea.', base: { text: '' } })]))),
    ...[{ mood: 1.5 }, { energy: 11 }, { source: 'sung' }].map((rated) => (
      admitted(`${JSON.stringify(rated)} is off its domain`, written('Had tea.'), [write({ rated })]))),
    admitted('no server writes a page', journalState(), [{ t: 'page', id: DAY, x: { body: { text: 'Had tea.', base: { text: '' } } } }], { origin: { kind: 'server', account: 'A' } }),
    admitted('no command writes a page', journalState(), [], { cmd: { name: 'journal.savePage', args: { day: DAY, body: 'Had tea.' } } }),
  ];
}

function revisionVectors() {
  const NOW = 90 * 86_400_000 + 1000;
  const days = (count, bytes) => Array.from({ length: count }, (_, k) => ({ day: `day${k}`, rev: k + 1, bytes, archivedAt: NOW - k }));
  const ofOneDay = (day, count, archivedAt) => Array.from({ length: count }, (_, k) => ({ day, rev: k + 1, bytes: 4, archivedAt }));
  return [
    ['a day keeps its newest ten', ofOneDay(DAY, 12, NOW), [DAY]],
    ['a day this save leaves alone is not cut to ten', ofOneDay(NEXT_DAY, 12, NOW), [DAY]],
    ['an account keeps its newest 500', days(502, 1), ['day0']],
    ['an account keeps 8388608 bytes', days(65, 131_072), ['day0']],
    ['a page replaced 90 days ago stays, and one a moment older goes', [
      { day: DAY, rev: 2, bytes: 4, archivedAt: 1000 },
      { day: DAY, rev: 1, bytes: 4, archivedAt: 999 },
    ], [DAY]],
    ['a save that replaces nothing drops nothing', days(502, 1), []],
  ].map(([name, revisions, replaced]) => {
    const held = revisions.map(({ day, rev, bytes, archivedAt }) => ({ ...older(rev, 'x'.repeat(bytes), day), archivedAt }));
    const kept = replaced.length === 0 ? held : keptRevisions(held, held.filter(({ id }) => replaced.includes(id)), journalProduct.revisionsKept, NOW);
    return vector(name, { revisions, replaced, serverNow: NOW }, { kept: kept.map(({ rev }) => rev) });
  });
}

function helloVectors() {
  const holding = (name, rows) => {
    const input = { state: journalState(rows), account: 'A', serverTime: 9000 };
    return vector(name, input, { response: hello({ ...input, state: new ServerState(input.state), registry: journalRegistry }) });
  };
  return [
    holding('a page with words counts, with when it was last written', [page(3, { words: 'Had tea.' })]),
    holding('a deleted page, a rating without words and an invitation hold no page', [
      page(3, { words: '', rated: { mood: null } }), page(4, { id: NEXT_DAY, rated: { mood: 7 } }),
      { t: 'journalState', id: 'journalState', f: registers(RETIRED, st(1000)), seq: 5, rc: 1000, ru: 5000 },
    ]),
  ];
}

function clientVectors() {
  const save = (words, deviceNow, { from, rated, invitations, supersede } = {}) => ({
    op: 'commit', scope: SCOPE, deviceNow, opts: supersede ? { supersede } : {},
    changes: [
      { op: 'write', t: 'page', id: DAY, ...(rated ? { f: rated } : {}), x: { body: from === undefined ? words : { text: words, from } } },
      ...(invitations ? [{ op: 'write', t: 'journalState', id: 'journalState', f: invitations }] : []),
    ],
  });
  const remove = (deviceNow) => save('', deviceNow, { rated: { mood: null, energy: null, source: 'typed' } });
  const shown = { op: 'view', scope: SCOPE, withHeld: true };
  const elsewhere = (words, base, rated) => ({
    scope: SCOPE, d: [{ t: 'page', id: DAY, ...(rated ? { f: registers(rated, st(7000, 0, OTHER)) } : {}), x: { body: { text: words, base } } }],
  });
  const account = [page(1, { words: 'Had tea.', rated: { mood: 6, energy: 3, source: 'spoken' } })];
  const session = (rows, bound) => {
    const replica = Replica.fresh({ replica: 'rp_00000000000000000000000000000001', state: bound ? 'bound' : 'anon', ...(bound ? { account: 'A' } : {}) });
    const device = new Device({ active: replica.id, replicas: [replica.toJSON()] }).toJSON();
    const opened = new Session({ device, state: new ServerState(journalState(rows)) }, {}, journalRegistry, journalProduct);
    if (bound) opened.pull([SCOPE]);
    return opened;
  };
  const synced = (opened) => {
    opened.flush();
    opened.pull([SCOPE]);
    return opened.local(shown);
  };

  const first = save('Walked home.', 1000, { rated: { energy: 8 }, invitations: RETIRED });
  const again = save('Walked home. Read.', 2000, { rated: { energy: 8 }, invitations: { ...RETIRED, scales: 'retired' }, supersede: ['g1'] });
  const signIn = (holds, decisions) => ({ op: 'signIn', account: 'A', holdsRecords: { journal: holds }, ...(decisions ? { decisions } : {}) });

  const typedOver = session(account, true).elsewhere(elsewhere('Had tea. Walked home.', { rev: 1 }));
  typedOver.pull([SCOPE]);
  return [
    synced(session([], false).local(first, again, signIn(false))).vector('a signed-out page saved twice reaches an empty account once, as last saved'),
    synced(session(account, false).local(first, again, signIn(true), signIn(true, { journal: 'add' })))
      .vector('a signed-out page joins the account\'s page of its day, whose answers stand where it gave none'),
    synced(typedOver.local(save('Had tea. Read.', 7500, { from: 'Had tea.' }))).vector('words typed over a page another device then wrote on stand beside that device\'s'),
    synced(session(account, true).local(save('Had tea. Read.', 7000), save('Had tea. Read a book.', 7100)).elsewhere(elsewhere('Walked home. Had tea.', { rev: 1 })))
      .vector('two saves made offline are two writes, and each keeps the other device\'s words'),
    synced(session(account, true).local(remove(8000)).elsewhere(elsewhere('Had tea. Walked home.', { rev: 1 }, { mood: 9 })))
      .vector('a delete made offline leaves the words it never saw, alone, and takes the ratings given before it'),
    synced(session(account, true).local(save('Had tea. Read.', 7000)).elsewhere(elsewhere('', { rev: 1 }, { mood: null, energy: null, source: 'typed' })))
      .vector('an edit made offline over a page deleted meanwhile leaves its own words alone'),
  ];
}

export function files() {
  return {
    'admit.json': pageVectors(),
    'client.json': clientVectors(),
    'hello.json': helloVectors(),
    'revisions.json': revisionVectors(),
  };
}
