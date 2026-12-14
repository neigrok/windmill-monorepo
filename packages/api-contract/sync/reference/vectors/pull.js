// pull/serve.json: §6.7 pages the server answers for a request, after its scopes' beforePull commands,
// and §9.2 hello. A vector may shrink PULL_PAGE_BYTES through `input.limits` to show paging, or
// PULL_MAX_BYTES to show the body bound.

import { CONSTANTS } from '../core/constants.js';
import { encode64 } from '../core/encoding.js';
import { jcs } from '../core/jcs.js';
import { Cursor } from '../core/wire.js';
import { TICK_AFTER_MS } from '../probe/product.js';
import { hello, pull } from '../server/pull.js';
import { ServerState } from '../server/state.js';
import { overlayScope, product, productScope, registry, registryAt, row, serverState, st, treeScope, vector, windmill } from './fixtures.js';

const NOW = 1_000_000;
const PROBE_A = 'acct:A/probe';
const BOARD = 'b_00000001';
const TREE = `tree:${BOARD}`;
const OVERLAY_A = `acct:A/overlay/${BOARD}`;
const SRV = (ms) => `${ms}:0:srv`;

// expect.state and expect.live appear when a beforePull admission changed the state.
function pulled(name, { state, account, credential, request, serverNow = NOW, limits }) {
  const input = { state, account, request, serverNow };
  if (credential) input.credential = credential;
  if (limits) input.limits = limits;
  const out = pull({ state: new ServerState(state), registry, product, account, credential, request, serverNow, limits: { ...CONSTANTS, ...(limits ?? {}) } });
  const expect = { response: out.response };
  const after = out.state.toJSON();
  if (JSON.stringify(after) !== JSON.stringify(new ServerState(state).toJSON())) expect.state = after;
  if (out.live.length) expect.live = out.live;
  return vector(name, input, expect);
}

// `version`, when given, composes the probe registry at that version; `composition`, when given, serves the
// composition that manifest names in the probe's place.
function helloed(name, { state, account, credential, serverTime = NOW, version, composition }) {
  const input = { state, account, serverTime };
  if (credential) input.credential = credential;
  if (version !== undefined) input.version = version;
  if (composition !== undefined) input.composition = composition;
  const composed = composition !== undefined ? windmill : version === undefined ? registry : registryAt(version);
  return vector(name, input, { response: hello({ state: new ServerState(state), registry: composed, account, credential, serverTime }) });
}

// A's product scope: three alive cards, a run, a spent card, and the board of A's tree. The tree holds
// its meta, an alive and a dead tag, and a dead link; A's overlay holds one mark. `visibility` opens it.
function state({ visibility, dead = false } = {}) {
  const meta = { title: ['Plan', st(2000)] };
  if (visibility) meta.visibility = [visibility, SRV(2500)];
  const deadScope = dead ? { state: 'dead', deadAt: 9000 } : {};
  return serverState({
    scopes: { [PROBE_A]: productScope('A'), [TREE]: treeScope('A', BOARD, deadScope), [OVERLAY_A]: overlayScope('A', BOARD, deadScope) },
    rows: {
      [PROBE_A]: [
        row({ t: 'card', id: 'card0001', life: ['alive', st(1000)], born: st(1000), f: { title: ['One', st(1000)] }, seq: 1 }),
        row({ t: 'board', id: BOARD, life: dead ? ['dead', st(9000)] : ['alive', st(2000)], born: st(2000), seq: dead ? 7 : 2 }),
        row({ t: 'card', id: 'card0003', life: ['alive', st(3000)], born: st(3000), f: { title: ['Three', st(3000)] }, seq: 4 }),
        row({ t: 'run', id: 'run00001', life: ['alive', SRV(3500)], born: SRV(3500), f: { startedAt: [NOW - 1000, SRV(3500)] }, seq: 4 }),
        row({ t: 'card', id: 'card0002', life: ['alive', st(2500)], born: st(2500), f: { title: ['Two', st(4000)] }, seq: 5 }),
      ],
      [TREE]: [
        row({ t: 'meta', id: 'meta', f: meta, seq: 1 }),
        row({ t: 'tag', id: 'oak', life: ['alive', st(2100)], born: st(2100), f: { label: ['Oak', st(2100)] }, seq: 2 }),
        row({ t: 'tag', id: 'elm', life: ['dead', st(2700)], born: st(2200), f: { label: ['Elm', st(2200)] }, seq: 3 }),
        row({ t: 'link', id: ['oak', 'elm'], life: ['dead', st(2800)], seq: 4 }),
      ],
      [OVERLAY_A]: [row({ t: 'mark', id: 'oak', f: { done: [true, st(2400)] }, seq: 1 })],
    },
    spent: { [PROBE_A]: [{ t: 'card', id: 'card0009', born: st(1500), lifeStamp: st(2600), seq: 3 }] },
  });
}

// A private board of the account spelled with a precomposed Å, with its tree (§9.1 byte-exact ids).
function lookalike() {
  const owner = '\u00c5sa';
  return serverState({
    accounts: { [owner]: { name: 'Owner' }, 'A\u030asa': { name: 'Lookalike' } },
    scopes: { [`acct:${owner}/probe`]: productScope(owner), [TREE]: treeScope(owner, BOARD) },
    rows: {
      [`acct:${owner}/probe`]: [row({ t: 'board', id: BOARD, life: ['alive', st(2000)], born: st(2000), seq: 1 })],
      [TREE]: [row({ t: 'meta', id: 'meta', f: { title: ['Plan', st(2000)] }, seq: 1 })],
    },
  });
}

// Two open runs in A's product scope: one started TICK_AFTER_MS before NOW, one a second ago.
function ticking() {
  return serverState({
    scopes: { [PROBE_A]: productScope('A') },
    rows: {
      [PROBE_A]: [
        row({ t: 'run', id: 'run0000st', life: ['alive', SRV(NOW - TICK_AFTER_MS)], born: SRV(NOW - TICK_AFTER_MS), f: { startedAt: [NOW - TICK_AFTER_MS, SRV(NOW - TICK_AFTER_MS)] }, seq: 1 }),
        row({ t: 'run', id: 'run0000fr', life: ['alive', SRV(NOW - 1000)], born: SRV(NOW - 1000), f: { startedAt: [NOW - 1000, SRV(NOW - 1000)] }, seq: 2 }),
      ],
    },
    clock: { ms: NOW - 1000, counter: 0 },
  });
}

// A keyed day that died (a spent row without born) after an alive one was written.
function days() {
  return serverState({
    scopes: { [PROBE_A]: productScope('A') },
    rows: { [PROBE_A]: [row({ t: 'day', id: '2026-09-01', life: ['alive', st(1000)], f: { score: [7, st(1000)] }, seq: 1 })] },
    spent: { [PROBE_A]: [{ t: 'day', id: '2026-09-02', lifeStamp: st(1200), seq: 2 }] },
  });
}

// Three cards in A's product scope, the last two sharing the head seq.
function sharedHead() {
  return serverState({
    scopes: { [PROBE_A]: productScope('A') },
    rows: {
      [PROBE_A]: [
        row({ t: 'card', id: 'card0001', life: ['alive', st(1000)], born: st(1000), f: { title: ['Big task', st(1000)] }, seq: 1 }),
        row({ t: 'card', id: 'card0002', life: ['alive', st(2000)], born: st(2000), f: { title: ['Small task', st(2000)] }, seq: 2 }),
        row({ t: 'card', id: 'card0003', life: ['alive', st(2000)], born: st(2000), f: { title: ['Other task', st(2000)] }, seq: 2 }),
      ],
    },
  });
}

// One alive card at seq 1, then rows a boot keeps none of up to the head: a spent card and a dead board.
function unkeptAbove() {
  return serverState({
    scopes: { [PROBE_A]: productScope('A') },
    rows: {
      [PROBE_A]: [
        row({ t: 'card', id: 'card0001', life: ['alive', st(1000)], born: st(1000), f: { title: ['Big task', st(1000)] }, seq: 1 }),
        row({ t: 'board', id: BOARD, life: ['dead', st(3000)], born: st(1500), seq: 3 }),
      ],
    },
    spent: { [PROBE_A]: [{ t: 'card', id: 'card0002', born: st(1200), lifeStamp: st(2000), seq: 2 }] },
  });
}

// The tree of an owner the state holds no account row for.
function ownerWithoutAccount() {
  return serverState({
    scopes: { [TREE]: treeScope('C', BOARD) },
    rows: { [TREE]: [row({ t: 'meta', id: 'meta', f: { title: ['Plan', st(2000)] }, seq: 1 })] },
  });
}

function cursor(fields) {
  return Cursor.encode(fields);
}

// Each page of a paged pull, requested with the cursor the previous page answered.
function chain(name, { state: at, account, scope, start, limits }) {
  const vectors = [];
  let current = start;
  for (let page = 1; page <= 8; page += 1) {
    const out = pulled(`${name}, page ${page}`, { state: at, account, request: { scopes: [{ scope, cursor: current }] }, limits });
    vectors.push(out);
    const answered = out.expect.response.body.pages[0];
    if (!answered.more) break;
    current = answered.cursor;
  }
  return vectors;
}

function serve() {
  const plain = state();
  const open = state({ visibility: 'public' });
  const dead = state({ dead: true });
  const deadOpen = state({ visibility: 'public', dead: true });
  const request = (scope, at = null) => ({ scopes: [{ scope, cursor: at }] });
  return [
    pulled('a boot answers every alive row up to asOf with total and ends live at the head', { state: plain, account: 'A', request: request('self/probe') }),
    ...chain('a paged boot keeps its asOf and pages by (seq, type, id)', { state: plain, account: 'A', scope: 'self/probe', start: null, limits: { PULL_PAGE_BYTES: 400 } }),
    pulled('a boot cursor below the head ends live at its asOf with more', {
      state: plain,
      account: 'A',
      request: request('self/probe', cursor({ e: 'ep-1', m: 'boot', s: 1, k: ['card', 'card0001'], a: 2 })),
    }),
    pulled('a live page answers rows above the cursor, dead ones thin, spent ids included', { state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 2 })) }),
    ...chain('a paged live pull ends a page inside a seq with a key', { state: plain, account: 'A', scope: 'self/probe', start: cursor({ e: 'ep-1', m: 'live', s: 3 }), limits: { PULL_PAGE_BYTES: 150 } }),
    pulled('a live page with no rows after a keyed cursor keeps its seq and drops its key', {
      state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 5, k: ['card', 'card0002'] })),
    }),
    pulled('a boot cursor without a key resumes after every row of its seq', {
      state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'boot', s: 4, a: 5 })),
    }),
    pulled('a live pull at the head answers no rows and no more', { state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 5 })) }),
    pulled('a tree boot sends a dead derived row thin and leaves out a dead keyed row, with the header', { state: plain, account: 'A', request: request(`tree/${BOARD}`) }),
    pulled('a tree live pull sends the dead keyed row thin', { state: plain, account: 'A', request: request(`tree/${BOARD}`, cursor({ e: 'ep-1', m: 'live', s: 1 })) }),
    pulled('an overlay boot answers its rows', { state: plain, account: 'A', request: request(`self/overlay/${BOARD}`) }),
    pulled('one request pulls several scopes, each from its own cursor', {
      state: plain,
      account: 'A',
      request: { scopes: [{ scope: 'self/probe', cursor: cursor({ e: 'ep-1', m: 'live', s: 4 }) }, { scope: `tree/${BOARD}`, cursor: null }] },
    }),
    pulled('a cursor of another epoch is reset', { state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-0', m: 'live', s: 2 })) }),
    pulled('a cursor ahead of the scope seq is reset', { state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 6 })) }),
    pulled('an undecodable cursor is reset', { state: plain, account: 'A', request: request('self/probe', 'not-a-cursor') }),
    pulled('a boot cursor without asOf is reset', { state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'boot', s: 1, k: ['card', 'card0001'] })) }),
    pulled('a boot cursor whose asOf is below its seq is reset', { state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'boot', s: 2, k: ['board', BOARD], a: 1 })) }),
    pulled('a live cursor carrying asOf is reset', { state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 2, a: 2 })) }),
    pulled('a cursor whose key is not [type, id] is reset', { state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 1, k: 'zz' })) }),
    pulled('a cursor key holds any record id: a nested tuple id resumes after it in UTF-8 byte order of its JCS', {
      state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 4, k: ['card', [['card0003'], 'x']] })),
    }),
    pulled('a cursor key naming a type the registry does not declare is reset', { state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 1, k: ['zz', 'x'] })) }),
    pulled('a cursor holding an escaped lone surrogate is reset, as a body holding one is malformed', {
      state: plain, account: 'A', request: request('self/probe', encode64('{"e":"ep-1","k":["card","\\ud800"],"m":"live","s":1}')),
    }),
    pulled('a cursor with a negative seq is reset', { state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: -3 })) }),
    pulled('a cursor with an unknown field is reset', { state: plain, account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 2, x: 1 })) }),
    pulled('a padded encoding of a valid cursor is reset', { state: plain, account: 'A', request: request('self/probe', `${Buffer.from('{"e":"ep-1","m":"live","s":2}').toString('base64')}`) }),
    pulled('an absent tree is not-found', { state: plain, account: 'A', request: request('tree/b_0000000f') }),
    pulled('a tree reference whose id is outside the governing pattern is not-found', { state: plain, account: 'A', request: request('tree/B_00000001') }),
    pulled('a tree reference whose id holds U+0000 names no scope and is not-found', { state: plain, account: 'A', request: request('tree/b_0000\u000001') }),
    pulled('an account canonically equivalent to the owner, but not byte-equal, reads a private tree as not-found', {
      state: lookalike(), account: 'A\u030asa', request: request(`tree/${BOARD}`),
    }),
    pulled('a private tree of another account is not-found', { state: plain, account: 'B', request: request(`tree/${BOARD}`) }),
    pulled('an overlay of another account private tree is not-found', { state: plain, account: 'B', request: request(`self/overlay/${BOARD}`) }),
    pulled('a public tree is readable by another account, with the header', { state: open, account: 'B', request: request(`tree/${BOARD}`) }),
    pulled('an absent overlay of a readable alive tree is an empty live page at seq 0', { state: open, account: 'B', request: request(`self/overlay/${BOARD}`) }),
    pulled('a dead tree is gone to its owner', { state: dead, account: 'A', request: request(`tree/${BOARD}`) }),
    pulled('a dead tree is not-found to another account', { state: dead, account: 'B', request: request(`tree/${BOARD}`) }),
    pulled('an overlay of a dead tree is gone to its owner', { state: dead, account: 'A', request: request(`self/overlay/${BOARD}`) }),
    pulled('another account\'s overlay of a dead public tree answers as the tree does to it: not-found', { state: deadOpen, account: 'B', request: request(`self/overlay/${BOARD}`) }),
    pulled('an absent product scope is an empty live page at seq 0 with digest 0', { state: plain, account: 'B', request: request('self/probe') }),
    pulled('an absent product scope with a cursor past seq 0 is reset', { state: plain, account: 'B', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 3 })) }),
    pulled('beforePull: probe.tick ends a run started TICK_AFTER_MS ago before the page, and leaves a fresh one open', {
      state: ticking(),
      account: 'A',
      request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 2 })),
    }),
    pulled('a tree has no beforePull command in the probe: another account\'s public tree is served as it is', { state: open, account: 'B', request: request(`tree/${BOARD}`) }),
    pulled('a live page carries a keyed spent row thin, without a born', { state: days(), account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 1 })) }),
    pulled('a boot leaves out a keyed spent row', { state: days(), account: 'A', request: request('self/probe') }),
    pulled('a request of more than PULL_MAX_SCOPES scopes is malformed', {
      state: plain,
      account: 'A',
      request: { scopes: Array.from({ length: CONSTANTS.PULL_MAX_SCOPES + 1 }, (_, i) => ({ scope: `tree/b_${String(i).padStart(8, '0')}`, cursor: null })) },
    }),
    pulled('a pull body over PULL_MAX_BYTES is 413, before its shape is read', {
      state: plain, account: 'A', limits: { PULL_MAX_BYTES: 32 }, request: { scopes: [{ scope: 'self/probe' }] },
    }),
    pulled('a pull body of exactly PULL_MAX_BYTES is served', {
      state: plain, account: 'A', limits: { PULL_MAX_BYTES: Buffer.byteLength(jcs(request('self/probe'))) }, request: request('self/probe'),
    }),
    pulled('a live page that ends inside the head seq carries a key, so it has more', {
      state: sharedHead(), account: 'A', limits: { PULL_PAGE_BYTES: 150 }, request: request('self/probe', cursor({ e: 'ep-1', m: 'live', s: 1 })),
    }),
    pulled('a boot page past the last kept row ends live at asOf, the rows above it up to asOf being kept none', {
      state: unkeptAbove(), account: 'A', request: request('self/probe', cursor({ e: 'ep-1', m: 'boot', s: 1, k: ['card', 'card0001'], a: 3 })),
    }),
    pulled('a tree whose owner has no account row names its owner as empty', { state: ownerWithoutAccount(), account: 'C', request: request(`tree/${BOARD}`) }),
    pulled('a credential that no longer resolves, a session of A revoked, answers 401: it is never served as A', {
      state: plain, account: 'A', credential: 'unresolved', request: request('self/probe'),
    }),
    pulled('a pull body other than {scopes: [{scope, cursor}]} is 400 malformed', { state: plain, account: 'A', request: { scopes: [{ scope: 'self/probe' }] } }),
    pulled('a sent credential that resolves to no account answers 401, never the anonymous answer: no page, and no beforePull runs', {
      state: plain,
      account: null,
      credential: 'unresolved',
      request: { scopes: [{ scope: 'self/probe', cursor: null }, { scope: `tree/${BOARD}`, cursor: null }] },
    }),
    pulled('a request with no credential is served as anonymous, as null: it reads a public tree and nothing of its own', {
      state: open,
      account: null,
      request: { scopes: [{ scope: `tree/${BOARD}`, cursor: null }, { scope: 'self/probe', cursor: null }] },
    }),
  ];
}

function hellos() {
  const withRun = serverState({
    scopes: { 'acct:B/probe': productScope('B') },
    rows: { 'acct:B/probe': [row({ t: 'run', id: 'run00002', life: ['alive', SRV(3500)], born: SRV(3500), f: { startedAt: [3500, SRV(3500)] }, seq: 1 })] },
  });
  const deadBoard = serverState({
    scopes: { 'acct:B/probe': productScope('B') },
    rows: { 'acct:B/probe': [row({ t: 'board', id: 'b_0000000b', life: ['dead', st(2600)], born: st(1500), seq: 2 })] },
  });
  const aliveBoard = serverState({
    scopes: { 'acct:B/probe': productScope('B') },
    rows: { 'acct:B/probe': [row({ t: 'board', id: 'b_0000000b', life: ['alive', st(1500)], born: st(1500), seq: 1 })] },
  });
  const deadCard = serverState({
    scopes: { 'acct:B/probe': productScope('B') },
    rows: { 'acct:B/probe': [] },
    spent: { 'acct:B/probe': [{ t: 'card', id: 'card0008', born: st(1500), lifeStamp: st(2600), seq: 1 }] },
  });
  const editedCard = serverState({
    scopes: { 'acct:B/probe': productScope('B') },
    rows: {
      'acct:B/probe': [
        row({ t: 'card', id: 'card0005', life: ['alive', st(4000)], born: st(4000), f: { title: ['Five', st(4000)] }, seq: 1, rc: 4000, ru: 4000 }),
        row({ t: 'card', id: 'card0004', life: ['alive', st(1000)], born: st(1000), f: { title: ['Four again', st(6000)] }, seq: 2, rc: 1000, ru: 6000 }),
      ],
    },
  });
  const JOURNAL_A = 'acct:A/journal';
  const page = (id, body, seq) => row({ t: 'page', id, x: { body: { text: body, rev: 1, merged: false } }, seq });
  const blankPage = serverState({
    scopes: { [JOURNAL_A]: productScope('A') },
    rows: { [JOURNAL_A]: [page('2026-01-02', ' \u00a0\n', 1)] },
  });
  const writtenPage = serverState({
    scopes: { [JOURNAL_A]: productScope('A') },
    rows: { [JOURNAL_A]: [page('2026-01-01', 'Big day', 1), page('2026-01-02', ' \u00a0\n', 2)] },
  });
  return [
    helloed('an account holding an alive primary record holds records', { state: state(), account: 'A' }),
    helloed('a journal page without life whose visibleWhen body is blank is not visible: the account holds none', {
      state: blankPage, account: 'A', composition: 'windmill',
    }),
    helloed('a written page is counted and a blank one is not, though the blank one was written last; a product without a headline has no holdings', {
      state: writtenPage, account: 'A', composition: 'windmill',
    }),
    helloed('a sent credential that resolves to no account answers 401', { state: state(), account: null, credential: 'unresolved' }),
    helloed('a credential that resolves to an account id over ACCOUNT_ID_BYTES answers 401', { state: state(), account: 'a'.repeat(65) }),
    helloed('a credential that resolves to an account id holding / answers 401, since a scope key\'s / ends its account', { state: state(), account: 'A/overlay' }),
    helloed('an account holding only a non-primary record holds none', { state: withRun, account: 'B' }),
    helloed('an account whose primary records are dead holds none', { state: deadCard, account: 'B' }),
    helloed('a kept dead row of a primary type is not visible, so the account holds none', { state: deadBoard, account: 'B' }),
    helloed('an alive row of the governing primary type holds records', { state: aliveBoard, account: 'B' }),
    helloed('an account without a product scope holds none', { state: state(), account: 'B' }),
    helloed('holdings name the last write: a card made first and edited since outranks a card made later', { state: editedCard, account: 'B' }),
    helloed('a hello with no credential is served as anonymous, as null, with no holdsRecords', { state: state(), account: null }),
    helloed('from composition version 17 a hello names the composition it serves', { state: state(), account: 'A', version: 17 }),
    helloed('a hello served as anonymous names the composition too', { state: state(), account: null, version: 17 }),
    helloed('below composition version 17 a hello names no composition', { state: state(), account: 'A', version: 16 }),
    helloed('a 401 names no composition: it is the error envelope', { state: state(), account: null, credential: 'unresolved', version: 17 }),
  ];
}

export function files() {
  return { 'pull/serve.json': serve(), 'pull/hello.json': hellos() };
}
