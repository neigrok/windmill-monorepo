// §7.5 the puller: pages, in one local transaction or in chunks, and frames, in one each; boots into
// staging, settling and the digest check. The client reads its cursors' mode, key and seq, which §7.5
// needs.

import { RowHashes, ZERO_DIGEST } from '../core/digest.js';
import { moveEntry } from '../core/machines.js';
import { compactRow, isAlive, recordKey, stampsOf } from '../core/rows.js';
import { Cursor } from '../core/wire.js';
import { deltasOf } from './dependents.js';
import { forgetJournalScope } from './journal.js';
import { CONSTANTS } from '../core/constants.js';
import { epochChange } from './lifecycle.js';
import { joinedPredictions, rebaseJoined } from './refusal.js';
import { drawn, stored } from './views.js';

// §7.9: a tree or overlay scope whose governing record's create is still in the outbox, held, ready or
// sent, by a delta or a prediction, is neither pulled nor subscribed live, and a `not-found` for it is
// ignored: the server holds no such scope yet.
function awaitsGoverningCreate(replica, registry, scope) {
  const kind = registry.scopeKindOf(scope);
  if (kind !== 'tree' && kind !== 'overlay') return false;
  const governing = registry.governingType;
  const tree = scope.split('/').pop();
  const creates = (delta) => delta.t === governing.type && delta.id === tree && delta.life?.[0] === 'alive' && delta.born === delta.life[1];
  return replica.entries().some((entry) => ['held', 'ready', 'sent'].includes(entry.state) && deltasOf(entry).some(creates));
}

// §7.9: the replica holds a tree or overlay scope's governing record alive, in `drawn` or in `stored`
// (§7.6): its create is in the outbox, held to acked, or the record is confirmed. The server holds the
// scope then, or is about to, so a `not-found` for it was written before the create reached the server.
function holdsGoverningRecord(replica, registry, scope) {
  const kind = registry.scopeKindOf(scope);
  if (kind !== 'tree' && kind !== 'overlay') return false;
  const governing = registry.governingType;
  const productScope = `self/${registry.productOfScopeKind(governing.scope)}`;
  const key = recordKey(governing.type, scope.split('/').pop());
  return [drawn(replica, registry, productScope), stored(replica, registry, productScope)].some((view) => view.get(key)?.life?.[0] === 'alive');
}

// §7.5: the end of a scope a client does not apply: any `gone` or `not-found` for a product scope, and a
// `not-found` for a scope that waits for its governing record's create or whose governing record the
// replica holds alive (§7.9). The product-scope ignore is defence in depth: the server answers one only
// to a request served as anonymous, which a bound replica has already handled as a 401 (§9.1), so no
// described path reaches it. It stays.
function ignoresEnd(replica, registry, scope, kind) {
  if (registry.scopeKindOf(scope)?.startsWith('product:')) return true;
  return kind === 'not-found' && (awaitsGoverningCreate(replica, registry, scope) || holdsGoverningRecord(replica, registry, scope));
}

// A pull of `scopes` under their stored cursors, leaving out the scopes that wait for their governing
// record's create; null when none is left, and nothing is sent.
export function pullRequest(replica, registry, scopes) {
  const pulled = scopes.filter((scope) => !awaitsGoverningCreate(replica, registry, scope));
  if (pulled.length === 0) return null;
  return { scopes: pulled.map((scope) => ({ scope, cursor: replica.cursorOf(scope).cursor })) };
}

// §7.5 step 2: the scope's stored cursor covers an acked entry of the same epoch whose seq it has received
// whole, cleanSeq: the cursor's seq, one less while it carries a key, and none while booting or without
// a cursor. A joined projection the cursor covers first rebases what later entries carry of it (§7.7).
function covers(replica, registry, entry) {
  if (entry.predictions) {
    if (entry.state !== 'acked' || entry.resultEpoch !== replica.meta.serverEpoch) return false;
    for (const projection of entry.predictions) {
      const cursor = Cursor.decode(replica.cursorOf(projection.scope).cursor);
      const cleanSeq = cursor?.m === 'live' ? cursor.s - (cursor.k === undefined ? 0 : 1) : -1;
      if (replica.known[projection.scope] === 'gone') projection.covered = true;
      else if (projection.resultSeq <= cleanSeq) {
        if (!projection.covered) rebaseJoined(replica, registry, entry, projection.scope);
        projection.covered = true;
      }
    }
    return entry.predictions.every((projection) => projection.covered);
  }
  const cursor = Cursor.decode(replica.cursorOf(entry.scope).cursor);
  if (cursor === null || cursor.m !== 'live') return false;
  const cleanSeq = cursor.k === undefined ? cursor.s : cursor.s - 1;
  return entry.state === 'acked' && entry.resultEpoch === replica.meta.serverEpoch && entry.resultSeq <= cleanSeq;
}

// One settling transaction of `scope` (§7.5 step 2): the first `count` of the acked entries its stored
// cursor covers now resolve, in commit order. Answers whether covered entries are left.
export function settle(replica, ctx, scope, count) {
  const covered = replica.entries().filter((entry) => (entry.scope === scope || entry.predictions?.some((projection) => projection.scope === scope)) && covers(replica, ctx.registry, entry));
  for (const entry of covered.slice(0, count)) moveEntry(replica, ctx.ended, entry, 'resolve');
  return covered.length > count;
}

// An `ok` whose seq the scope's stored cursor already covers resolves in its result's batch: its own
// entry, and no other (§7.5 step 2).
export function resolveIfCovered(replica, ctx, entry) {
  if (covers(replica, ctx.registry, entry)) moveEntry(replica, ctx.ended, entry, 'resolve');
}

export function endScopeProjections(replica, ctx, scope) {
  for (const entry of replica.entries()) {
    if (entry.state !== 'acked') continue;
    if (!entry.predictions) {
      if (entry.scope === scope) moveEntry(replica, ctx.ended, entry, 'resolve');
      continue;
    }
    for (const projection of entry.predictions) if (projection.scope === scope) projection.covered = true;
    resolveIfCovered(replica, ctx, entry);
  }
}

// §7.7 joined predictions: the puller's bound on a joined scope whose pulls keep failing. Each projection into `scope`
// that holds joined predictions is covered unchanged, as an unobserved scope's is, so what waited on it goes as it
// stands and a server refusal keeps it in a notice; a command resolves once every projection is covered. Answers
// whether one was released.
export function releaseJoined(replica, ctx, scope) {
  const holding = replica.entries().filter((entry) => joinedPredictions(ctx.registry, entry).some((item) => item.scope === scope));
  for (const entry of holding) {
    for (const projection of entry.predictions) if (projection.scope === scope) projection.covered = true;
    resolveIfCovered(replica, ctx, entry);
  }
  return holding.length > 0;
}

// §7.7 the scopes that hold the joined predictions of an acknowledged command, which the puller pulls each in a request
// of its own while they wait.
export function waitingJoins(replica, registry) {
  return new Set(replica.entries().flatMap((entry) => joinedPredictions(registry, entry)).map(({ scope }) => scope));
}

// §7.7 the runs of failed pulls that bound a joined scope's wait, on the engine instance's monotonic clock. Only a pull of
// the scope alone that the server answers 5xx extends its run: a batch's failure may be another scope's, and a 4xx
// (a 429 among them) is no fault of the scope. A run ends at a page of the scope, at a release that committed, and when
// no such failure came for JOINED_PULL_GAP_MS, the pull backoff's ceiling and a margin. A failure that finds the run
// JOINED_PULL_FAULT_MS old while some request was answered 200 since the run began, so the server is up, is due:
// `failed` answers the scope for `releaseJoined`. Held in memory: a new process starts every run afresh.
export class PullFaults {
  constructor(limits = CONSTANTS) {
    this.faultMs = limits.JOINED_PULL_FAULT_MS;
    this.gapMs = limits.JOINED_PULL_GAP_MS;
    this.runs = new Map();
    this.servedAt = null;
  }

  // A hello, push or pull the server answered 200 at `now`.
  served(now) {
    this.servedAt = now;
  }

  // A pull of `scopes` the server answered with `status` at `now`: the scope due for release, or null.
  failed(scopes, status, now) {
    if (scopes.length !== 1 || status < 500 || status > 599) return null;
    const [scope] = scopes;
    const run = this.runs.get(scope);
    if (run === undefined || now - run.last > this.gapMs) {
      this.runs.set(scope, { first: now, last: now });
      return null;
    }
    run.last = now;
    const due = now - run.first >= this.faultMs && this.servedAt !== null && this.servedAt >= run.first;
    return due ? scope : null;
  }

  ended(scope) {
    this.runs.delete(scope);
  }

  // A sign-in, a sign-out or a re-identify of the active replica (§7.12).
  clear() {
    this.runs.clear();
    this.servedAt = null;
  }
}

function observeRows(replica, rows) {
  const stamps = rows.flatMap(stampsOf);
  replica.observe(stamps);
  replica.raiseAdmittedHigh(stamps);
}

function scopeKind(ctx, scope) {
  const kind = ctx.registry.scopeKindOf(scope);
  return kind?.startsWith('product:') ? 'product' : kind;
}

function checkDigest(replica, ctx, scope, received, seq) {
  const record = replica.cursors[scope];
  if (record.digestStop !== undefined) {
    if (record.digestStop === ctx.appVersion) return;
    delete record.digestStop;
  }
  if (record.digest === received) {
    delete record.mismatchReset;
    return;
  }
  ctx.telemetry.push({ event: 'sync-digest-mismatch', kind: scopeKind(ctx, scope), seq });
  if (record.mismatchReset) {
    record.digestStop = ctx.appVersion;
    delete record.mismatchReset;
    return;
  }
  record.cursor = null;
  record.mismatchReset = true;
}

function forget(replica, ctx, scope, kind) {
  const scopes = replica.meta.state === 'bound' && scope.startsWith('tree/')
    ? [scope, `self/overlay/${scope.slice('tree/'.length)}`] : [scope];
  for (const endedScope of scopes) {
    replica.forgetScope(endedScope);
    forgetJournalScope(replica, ctx.ended, endedScope);
    if (replica.known[endedScope] !== 'gone') replica.known[endedScope] = kind;
    endScopeProjections(replica, ctx, endedScope);
  }
}

// A chunk's rows as the replica stores and hashes them (§6.12), each hashed into `hashes`. It reads nothing of the
// replica, so an engine may make them before it takes the writer, and the chunk's transaction hashes none of the rows
// it brings.
export function storedRows(rows, hashes) {
  return rows.map((row) => {
    const stored = compactRow(row);
    hashes.of(stored);
    return stored;
  });
}

// A stored row into a set of rows (confirmed, or a boot's staging) with its digest: replace by seq
// (§3.4), a dead row deletes, a dead derived row adds a spent id. A dead governing record makes its tree
// and overlay known gone, which §7.1 step 2 refuses; an alive one clears a `not-found` record of either,
// so the scope is subscribed and pulled again (§7.9).
function receiveRow(replica, ctx, scope, target, row, hashes) {
  const key = recordKey(row.t, row.id);
  const previous = target.rows[key];
  if (previous && row.seq < previous.seq) return;
  const type = ctx.registry.type(row.t);
  const governed = ctx.registry.governedScopes(row.t, row.id);
  if (row.life && !isAlive(row)) {
    if (type?.identity === 'derived') replica.addSpent(scope, row);
    for (const ref of governed) {
      replica.known[ref] = 'gone';
      forgetJournalScope(replica, ctx.ended, ref);
      endScopeProjections(replica, ctx, ref);
    }
    delete target.rows[key];
    target.digest = hashes.replace(target.digest, previous, undefined);
    return;
  }
  for (const ref of governed) if (replica.known[ref] === 'not-found') delete replica.known[ref];
  target.rows[key] = row;
  target.digest = hashes.replace(target.digest, previous, row);
}

// One chunk of a rows page (§7.5 step 2): its rows as `storedRows` makes them, whole and in page order,
// into staging or the confirmed rows with their digest, spent ids and known scopes, their stamps
// observed. The first chunk of a page requested with the null cursor starts a boot's staging afresh,
// and a later boot page's chunks join it. `behind` is the last chunk's to decide; until then the rows
// may be past the cursor. `hashes` holds the rows' hashes, and takes those of the stored rows they
// replace.
export function applyChunk(replica, ctx, requested, page, rows, first, hashes) {
  const { scope } = page;
  const record = replica.cursorOf(scope);
  const booting = requested === null || Cursor.decode(requested).m === 'boot';
  if (first && requested === null && (replica.confirmedRows(scope).length > 0 || replica.cacheSizes?.[scope] > 0)) replica.staging[scope] = { rows: {}, digest: ZERO_DIGEST };
  replica.cursors[scope] = record;
  const confirmed = { rows: replica.confirmed[scope] ?? {}, digest: record.digest };
  const target = booting && replica.staging[scope] ? replica.staging[scope] : confirmed;
  for (const row of rows) receiveRow(replica, ctx, scope, target, row, hashes);
  replica.confirmed[scope] = confirmed.rows;
  record.digest = confirmed.digest;
  record.behind = true;
  observeRows(replica, rows);
}

// A page applied whole, as one transaction with all its settling: a frame's, or a page no process death
// interrupts.
const WHOLE = { chunkRows: Infinity, settle: Infinity, left: Infinity };

// The subscription set as a page's handling reads it when its caller gives none: a known scope is outside
// it (§7.9).
const notKnown = (replica) => (scope) => !replica.known[scope];

// One page, requested with `requested` (the cursor text sent, or null). Answers 'outside' when its scope
// is outside the subscription set `inSet` (§7.5 step 2), which applies nothing and pulls nothing again,
// and 'stale' when the scope's cursor moved since the request, so the scope is pulled again. A rows page
// applies in chunks of `budget.chunkRows` rows, and its last chunk and each settling slice after it
// resolve `budget.settle` of the entries its cursor covers (§7.5 step 2). `budget.left` counts the
// transactions that commit before the process dies (each chunk and settling slice, and each reset or
// applied end): a page it cuts short answers 'partial', and one whose settling it cuts short
// 'unsettled'. Nothing runs between two chunks here, so the stale check the first chunk makes holds for
// every chunk.
export function applyPage(replica, ctx, requested, page, budget = { ...WHOLE }, inSet = notKnown(replica)) {
  const { scope } = page;
  if (!inSet(scope)) return 'outside';
  const record = replica.cursorOf(scope);
  if (requested !== record.cursor) return 'stale';
  if (page.kind === 'reset') {
    replica.cursors[scope] = { ...record, cursor: null };
    delete replica.staging[scope];
    budget.left -= 1;
    return 'reset';
  }
  if (page.kind === 'gone' || page.kind === 'not-found') {
    if (ignoresEnd(replica, ctx.registry, scope, page.kind)) return 'ignored';
    forget(replica, ctx, scope, page.kind);
    budget.left -= 1;
    return page.kind;
  }

  const size = Math.max(1, budget.chunkRows);
  const hashes = new RowHashes();
  let from = 0;
  for (; from + size < page.rows.length; from += size) {
    if (budget.left <= 0) return 'partial';
    applyChunk(replica, ctx, requested, page, storedRows(page.rows.slice(from, from + size), hashes), from === 0, hashes);
    budget.left -= 1;
  }
  if (budget.left <= 0) return 'partial';
  applyChunk(replica, ctx, requested, page, storedRows(page.rows.slice(from), hashes), from === 0, hashes);
  let unsettled = finishPage(replica, ctx, requested, page, budget.settle);
  budget.left -= 1;
  while (unsettled) {
    if (budget.left <= 0) return 'unsettled';
    unsettled = settle(replica, ctx, scope, budget.settle);
    budget.left -= 1;
  }
  return 'applied';
}

// The page's last chunk goes on with what the cursor decides: it stores the cursor, ends a boot (the
// staging swap, booted), settles the first `count` entries the cursor covers and checks the digest.
// A page short of its head leaves the scope behind, and one at its head clears it (§2.5
// CursorRec.behind). Answers whether covered entries are left for settling slices.
export function finishPage(replica, ctx, requested, page, count) {
  const { scope } = page;
  const record = replica.cursors[scope];
  const cursor = Cursor.decode(page.cursor);
  const booting = requested === null || Cursor.decode(requested).m === 'boot';
  record.cursor = page.cursor;
  if (page.more) record.behind = true;
  else delete record.behind;

  if (booting && cursor.m === 'live') {
    const staged = replica.staging[scope];
    if (staged) {
      replica.confirmed[scope] = staged.rows;
      record.digest = staged.digest;
      delete replica.staging[scope];
    }
    record.booted = true;
  }
  const unsettled = settle(replica, ctx, scope, count);
  if (cursor.m === 'live' && cursor.k === undefined && cursor.s === page.seq && !replica.staging[scope]) {
    checkDigest(replica, ctx, scope, page.digest, page.seq);
  }
  return unsettled;
}

// A 401, or a 200 served as anyone but the replica's account, pauses sync and applies nothing (§9.1).
// Rows pages apply in chunks of `chunkRows` rows, and settle `settle` covered entries a transaction; with
// `dieAfter`, the process dies once that many page transactions have committed, and the pages after the
// one it cuts short are not applied. `inSet` tells the scopes of the subscription set (§7.9), a known
// scope never among them.
export function onPullResponse(replica, ctx, request, response, timing, { chunkRows = Infinity, settle: perSlice = Infinity, dieAfter = Infinity, inSet } = {}) {
  const { body } = response;
  if (body?.serverTime !== undefined) replica.takeOffsetSample(body.serverTime, timing, ctx.limits);
  if (replica.isUnauthenticated(response)) {
    replica.meta.authPaused = true;
    return [];
  }
  if (response.status !== 200) return [];
  if (replica.meta.serverEpoch === null) replica.meta.serverEpoch = body.epoch;
  else if (body.epoch !== replica.meta.serverEpoch) epochChange(replica, ctx, body.epoch);
  const budget = { chunkRows, settle: perSlice, left: dieAfter };
  const subscribed = (scope) => notKnown(replica)(scope) && (inSet === undefined || inSet(scope));
  const outcomes = [];
  for (const page of body.pages) {
    if (budget.left <= 0) break;
    const requested = request.scopes.find((entry) => entry.scope === page.scope).cursor;
    outcomes.push({ scope: page.scope, outcome: applyPage(replica, ctx, requested, page, budget, subscribed) });
  }
  return outcomes;
}

// §7.5 step 3: a change frame applies inline iff the cursor is live without a key and not behind, the
// epoch matches, the frame is the next seq and carries its rows. A gone or not-found frame is handled as
// that page kind. Answers 'applied', 'pull', the kind forgotten, 'ignored' (an unknown op, or an end the
// client does not apply), 'outside' (a frame for a scope outside the subscription set `inSet`, which
// applies nothing), or 'paused' (a frame served as anyone but the replica's account, handled as a 401,
// §9.1).
export function onFrame(replica, ctx, frame, inSet) {
  if (!['change', 'gone', 'not-found'].includes(frame.op)) return 'ignored';
  if (replica.servedAsOther(frame.as)) {
    replica.meta.authPaused = true;
    return 'paused';
  }
  const subscribed = (scope) => notKnown(replica)(scope) && (inSet === undefined || inSet(scope));
  if (!subscribed(frame.scope)) return 'outside';
  if (frame.op === 'gone' || frame.op === 'not-found') {
    if (ignoresEnd(replica, ctx.registry, frame.scope, frame.op)) return 'ignored';
    forget(replica, ctx, frame.scope, frame.op);
    return frame.op;
  }
  const record = replica.cursorOf(frame.scope);
  const cursor = Cursor.decode(record.cursor);
  const inline = cursor !== null && cursor.m === 'live' && cursor.k === undefined && !record.behind
    && frame.epoch === replica.meta.serverEpoch && frame.seq === cursor.s + 1 && frame.rows !== undefined;
  if (!inline) return 'pull';
  const page = {
    scope: frame.scope,
    kind: 'rows',
    rows: frame.rows,
    cursor: Cursor.encode({ e: frame.epoch, m: 'live', s: frame.seq }),
    more: false,
    seq: frame.seq,
    digest: frame.digest,
  };
  applyPage(replica, ctx, record.cursor, page);
  return 'applied';
}
