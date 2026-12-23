// A.3 on the device: the claims of anonymous writing, the one writer of a page, and the steps that settle a day over the
// page its server holds.

import { commit, CommitError } from "../client/commit.js";
import { turnEntriesIntoRows } from "../client/lifecycle.js";
import { onPushResponse } from "../client/sender.js";
import { firstPullComplete } from "../client/subscriptions.js";
import { sameJson } from "../core/jcs.js";
import { utf8 } from "../core/encoding.js";
import { Cursor } from "../core/wire.js";
import { EDITOR_DRAFT_KEY, isClaimKey, pendingClaimKey, reconciledClaim, recoveryKey } from "./claims.js";
import { DayWriting, keepsUnsentPages } from "./day.js";
import { journalHooks } from "./hooks.js";
import { BLANK_DOCUMENT, DOCUMENT_FIELDS as fields, argsDocument as document, isBlank, rowDocument } from "./join.js";
import { MAX_PAGE_BYTES, nextDocumentStamp } from "./product.js";
import { UnsentPage, dayOfUnsentPage, isUnsentPageKey, unsentPageKey } from "./unsent.js";

export const SCOPE = "self/journal";

const isTooLong = ({ body }) => utf8(body).length > MAX_PAGE_BYTES;
const dayWriting = (replica, registry, day) => new DayWriting(replica.holding("journal"), day, registry);

const prediction = (day, { body, mood, energy, source }, from) => [
  { op: "write", t: "page", id: day, f: { mood, energy, source }, x: { body: from === undefined ? body : { text: body, from } } },
];

// What a writing of `day` leaves of the editor's draft: a draft of the day gives way, and keeps its words apart where they
// are not the ones written.
function draftGivenWay(rows, day, written) {
  const draft = rows[EDITOR_DRAFT_KEY];
  if (draft?.day !== day) return {};
  return { [EDITOR_DRAFT_KEY]: null, ...(sameJson(draft.document, written) ? {} : { [recoveryKey(draft)]: draft }) };
}

export function queueClaim(replica, ctx, args, changes = [], supersede = []) {
  if (replica.meta.state !== "anon") throw new CommitError("claims are queued while anonymous");
  const local = draftGivenWay(replica.deviceRows("journal"), args.day, document(args));
  for (const gesture of supersede) {
    const old = replica.entries(SCOPE).find((e) => e.gestureId === gesture);
    if (old?.intent.cmd?.name === "journal.claimPage")
      local[pendingClaimKey(old.intent.cmd.args.claimId)] = null;
  }
  local[pendingClaimKey(args.claimId)] = {
    day: args.day, claimId: args.claimId,
    base: document(args), latest: document(args), touched: [],
    retirements: Object.assign({}, ...changes.filter((c) => c.t === "journalState").map((c) => c.f)),
    claimResult: null, refusal: null,
  };
  return commit(replica, ctx, SCOPE, changes, {
    cmd: { name: "journal.claimPage", args },
    predict: prediction(args.day, args), supersede, local,
  });
}

export function editPendingClaim(replica, ctx, claimId, edits, retirements = {}) {
  const key = pendingClaimKey(claimId);
  const pending = structuredClone(replica.deviceRows("journal")[key]);
  if (!pending) throw new CommitError("missing pending journal claim");
  for (const name of Object.keys(edits)) {
    if (!fields.includes(name)) throw new CommitError(`unknown document field ${name}`);
    pending.latest[name] = edits[name];
  }
  pending.touched = fields.filter((name) => pending.touched.includes(name) || Object.hasOwn(edits, name));
  pending.retirements = { ...pending.retirements, ...retirements };
  return commit(replica, ctx, SCOPE, [], { local: { [key]: pending } });
}

// What a room writes: signed out, a whole claim in place of the day's last; otherwise an edit of the day as it is drawn.
// `claimId` names a claim this writing may make.
export function writePage(replica, ctx, day, written, { claimId, retirements = {} } = {}) {
  const changes = Object.keys(retirements).length ? [{ op: "write", t: "journalState", id: "journalState", f: retirements }] : [];
  if (replica.meta.state === "anon") {
    const earlier = replica.entries(SCOPE).filter(({ intent }) => intent.cmd?.name === "journal.claimPage" && intent.cmd.args.day === day);
    return queueClaim(replica, ctx, { day, ...written, claimId }, changes, earlier.map(({ gestureId }) => gestureId));
  }

  const local = draftGivenWay(replica.deviceRows("journal"), day, written);
  const { first, claims } = dayWriting(replica, ctx.registry, day).edited(written);
  const last = Object.keys(claims).at(-1);
  if (last === undefined) return saveDocument(replica, ctx, day, first, { changes, local });

  Object.assign(local, claims, { [last]: { ...claims[last], retirements: { ...claims[last].retirements, ...retirements } } });
  return first ? saveDocument(replica, ctx, day, first, { local }) : commit(replica, ctx, SCOPE, [], { local });
}

// Writing the device's own rules refused, kept as the editor's draft. A draft of another day keeps its words apart.
export function keepDraft(replica, ctx, day, written) {
  const draft = replica.deviceRows("journal")[EDITOR_DRAFT_KEY];
  const apart = draft && draft.day !== day ? { [recoveryKey(draft)]: draft } : {};
  return commit(replica, ctx, SCOPE, [], { local: { ...apart, [EDITOR_DRAFT_KEY]: { day, document: written } } });
}

// The one writer of a bound replica's page: the editor, Talk, and a claim or an unsent page settled here. `first` is the
// day's first part, and it goes as a `savePage` with the claims the page already ends with. In journal's own store it goes to
// the day's unsent page until the first pull is complete, while the day's row stands, and while a claim of the day is on its
// way, since the service stamps a claim above every save it finds. The row first takes in what is queued for the day.
// `local` and `changes` go in the same transaction.
function saveDocument(replica, ctx, day, first, { changes = [], local = {} } = {}) {
  const { registry } = ctx;
  const left = () => {
    const holding = replica.holding("journal");
    const rows = Object.fromEntries(Object.entries({ ...holding.rows, ...local }).filter(([, row]) => row !== null));
    return new DayWriting({ ...holding, rows }, day, registry);
  };
  const { unsent, claimUnderWay } = left();
  const goesToRow = keepsUnsentPages(registry) && (!firstPullComplete(replica, SCOPE, [SCOPE]) || unsent !== undefined || claimUnderWay !== undefined);
  const key = unsentPageKey(day);
  if (goesToRow) turnEntriesIntoRows(replica, { ...ctx, ...journalHooks(registry) }, "journal", { [key]: null });

  const writing = left();
  const { page } = writing.account;
  const stamp = nextDocumentStamp({
    pair: replica.deviceRows("journal").contentClock,
    observed: writing.confirmed?.stamp,
    now: ctx.deviceNow + replica.meta.serverOffsetMs, actor: ctx.actor,
  });
  const contentClock = { ms: stamp.ms, counter: stamp.counter };
  if (goesToRow) {
    const row = { ...UnsentPage.writtenOver(page, writing.unsent, first, stamp) };
    return commit(replica, ctx, SCOPE, changes, { local: { ...local, [key]: row, contentClock } });
  }
  const written = writing.pageWith(first);
  return commit(replica, ctx, SCOPE, changes, {
    cmd: { name: "journal.savePage", args: { day, ...written, stamp } },
    predict: prediction(day, written, keepsUnsentPages(registry) ? page?.document.body ?? "" : undefined),
    local: { ...local, contentClock },
  });
}

// The product hook and the generic result handling belong to the same local transaction.
export function onClaimPushResponse(replica, ctx, request, response, timing) {
  if (response.status === 200 && !replica.isUnauthenticated(response)) {
    for (const result of response.body.results) {
      const entry = replica.entries(SCOPE).find((e) => e.state === "sent" && e.n === result.n);
      if (entry?.intent.cmd?.name !== "journal.claimPage") continue;
      const pending = replica.deviceRows("journal")[pendingClaimKey(entry.intent.cmd.args.claimId)];
      if (!pending) continue;
      if (result.s === "ok") pending.claimResult = { seq: result.seq, epoch: response.body.epoch };
      if (result.s === "refused" && !["clock-skew", "base-unknown"].includes(result.code))
        pending.refusal = result.code;
    }
  }
  return onPushResponse(replica, ctx, request, response, timing);
}

// Whether the replica holds the scope's whole page of rows, checked, in its server's epoch.
function holdsWholePage(replica) {
  const record = replica.cursorOf(SCOPE);
  const cursor = Cursor.decode(record.cursor);
  return cursor !== null && cursor.m === "live" && cursor.k === undefined && !record.behind && record.digestStop === undefined &&
    !record.mismatchReset && !replica.staging[SCOPE] && cursor.e === replica.meta.serverEpoch;
}

// Settles a claim over the page it landed in, once its answer and that page are both here. An unsent page of the day settles
// with it, and a day too long to join keeps both.
export function reconcilePendingClaim(replica, ctx, claimId) {
  const key = pendingClaimKey(claimId);
  const pending = replica.deviceRows("journal")[key];
  if (!pending || pending.refusal || !pending.claimResult) return null;
  const outstanding = replica.entries(SCOPE).find((e) => e.intent.cmd?.name === "journal.claimPage" &&
    e.intent.cmd.args.claimId === claimId);
  if (replica.meta.serverEpoch !== null && pending.claimResult.epoch !== replica.meta.serverEpoch) {
    // Beside another claim of the day the earlier answer stays until the new one, and keeps this claim before that one.
    const keepsPlace = dayWriting(replica, ctx.registry, pending.day).claims.length > 1;
    if (keepsPlace && outstanding) return null;
    return commit(replica, ctx, SCOPE, [], {
      ...(outstanding ? {} : { cmd: { name: "journal.claimPage", args: {
        day: pending.day, ...pending.base, claimId,
      } } }),
      ...(keepsPlace ? {} : { local: { [key]: { ...pending, claimResult: null } } }),
    });
  }
  // A claim that waits to be sent anew has no answer yet: the one it holds is of the server its store left (§7.13).
  if (outstanding && outstanding.state !== "acked") return null;
  if (!holdsWholePage(replica) || Cursor.decode(replica.cursorOf(SCOPE).cursor).s < pending.claimResult.seq) return null;
  const row = replica.confirmedRow(SCOPE, "page", pending.day);
  if (!row) return null;

  const changes = Object.keys(pending.retirements ?? {}).length ? [{
    op: "write", t: "journalState", id: "journalState", f: pending.retirements,
  }] : [];
  const writing = dayWriting(replica, ctx.registry, pending.day);
  if (!pending.touched.length && !writing.unsent)
    return commit(replica, ctx, SCOPE, changes, { local: { [key]: null } });
  const reconciled = writing.isShared ? reconciledClaim(writing.join, rowDocument(row), pending) : writing.settledWith(key);
  if (!writing.isShared && isTooLong(reconciled)) return null;
  const isSettled = writing.unsent && firstPullComplete(replica, SCOPE, [SCOPE]);
  return saveDocument(replica, ctx, pending.day, reconciled, { changes, local: { [key]: null, ...(isSettled ? { [unsentPageKey(pending.day)]: null } : {}) } });
}

// Settles each unsent page over the page the service holds, once the first pull under its epoch is complete: one local
// transaction a day. A day whose claim is on its way settles with that claim. Answers each day's outcome.
export function settleUnsentPages(replica, ctx) {
  if (replica.meta.state !== "bound" || !firstPullComplete(replica, SCOPE, [SCOPE]) || !holdsWholePage(replica)) return [];
  const days = Object.keys(replica.deviceRows("journal")).filter(isUnsentPageKey).map(dayOfUnsentPage).sort();
  return days.flatMap((day) => {
    const writing = dayWriting(replica, ctx.registry, day);
    if (writing.claimUnderWay) return [];

    const { outcome, document: first } = writing.unsent.settledOver(writing.account.page, writing.join);
    const written = writing.pageWith(first);
    const isSame = sameJson(written, writing.confirmed?.document ?? BLANK_DOCUMENT);
    if (isSame) commit(replica, ctx, SCOPE, [], { local: { [unsentPageKey(day)]: null } });
    else if (isTooLong(written)) return [{ day, outcome: "too-long" }];
    else saveDocument(replica, ctx, day, first, { local: { [unsentPageKey(day)]: null } });
    return [{ day, outcome: isSame && outcome === "saved" ? "already" : outcome }];
  });
}

// The pages a person sees, by day, and where each is read from: the editor's draft of the day, and otherwise its writing on
// the device drawn as one text.
export function drawnPages(replica, registry) {
  const rows = replica.deviceRows("journal");
  const draft = rows[EDITOR_DRAFT_KEY];
  const days = new Set([
    ...replica.confirmedRows(SCOPE).filter(({ t }) => t === "page").map(({ id }) => id),
    ...[...replica.entries(SCOPE).map(({ intent }) => intent.cmd), ...replica.notices.map(({ content }) => content?.cmd)].flatMap((cmd) => (cmd ? [cmd.args.day] : [])),
    ...Object.entries(rows).flatMap(([key, row]) => (isClaimKey(key) ? [row.day] : isUnsentPageKey(key) ? [dayOfUnsentPage(key)] : [])),
    ...(draft ? [draft.day] : []),
  ]);
  return [...days].sort().map((day) => {
    if (draft?.day === day) return { day, from: "draft", ...draft.document };
    const { claims, refusedSave, unsent, document: drawn } = dayWriting(replica, registry, day);
    const from = claims.length > 0 ? "pendingClaim" : refusedSave ? "refused" : unsent ? "unsentPage" : "page";
    return { day, from, ...drawn };
  }).filter(({ body }) => !isBlank(body));
}
