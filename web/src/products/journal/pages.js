import { ReplicaChanged } from '../../platform/sync/engine.js';
import { compareDocumentStamps } from '../../platform/sync/core/content.js';
import { recordKey } from '../../../../packages/api-contract/sync/reference/core/rows.js';
import { jcs } from '../../../../packages/api-contract/sync/reference/core/jcs.js';
import { ActionRunner, EngineReplica } from '../../platform/domain-kit/runner.js';
import { Decision, decision } from '../../platform/domain-kit/actions.js';
import { JournalRoom, PageDocument } from './domain/page.js';
import { LocalDay } from '../../platform/domain-kit/time.js';
import { EditorDraft, JournalWriteState, JournalWriting, PreserveEditorDraft, ReconcileClaim, RetireJournalInvitation, SavePage } from './domain/writing.js';
import { captureError } from '../../telemetry/sentry.js';
import { track } from '../../telemetry/beacon.js';

export const SCOPE = 'self/journal';
export const isWritten = (page) => new PageDocument(page).isWritten;
export const pendingClaimWork = (product, rows) => JournalWriting.pendingWork(product, rows);
export function adoptDeviceRows(product, incoming, kept) {
  if (product !== 'journal') return undefined;
  const rows = { ...incoming, ...kept };
  const { current, recovered } = EditorDraft.adopt(
    incoming[EditorDraft.key] ? EditorDraft.fromJSON(incoming[EditorDraft.key]) : null,
    kept[EditorDraft.key] ? EditorDraft.fromJSON(kept[EditorDraft.key]) : null);
  if (current) rows[EditorDraft.key] = current.json;
  if (recovered) EditorDraft.retain(rows, recovered);
  return rows;
}
const pendingClaimKey = (claimId) => `pendingClaim:${claimId}`;
const deviceZone = { offsetSeconds: (instant) => -new Date(instant.ms).getTimezoneOffset() * 60 };

// The journal's runner over the engine, fenced on the binding (`activeBinding()`) its writer planned under: a write that
// lands after a sign-in or a sign-out moved the seat, another tab's or the one that binds the anon replica in place
// included, throws `ReplicaChanged` and writes nothing; a re-identify moves nothing.
export function journalRunner(engine, binding = engine.activeBinding(), snapshot) {
  const port = new EngineReplica(engine);
  return new ActionRunner({
    commit: (scope, body) => port.commit(scope, (views) => {
      if (views.binding !== binding) throw new ReplicaChanged();
      return body(views);
    }),
    read: (scope) => {
      const views = port.read(scope);
      if (!snapshot) return views;
      const keyed = (rows) => new Map(rows.map((row) => [recordKey(row.t, row.id), row]));
      return { ...views, drawn: keyed(snapshot.drawn), stored: keyed(snapshot.stored ?? snapshot.drawn), firstPullComplete: snapshot.firstPullComplete };
    },
    mintId: (type, taken) => port.mintId(type, taken),
    opaqueID: () => port.opaqueID(),
    physNow: () => port.physNow(),
    cancelHeld: (id) => port.cancelHeld(id),
    dismissNotice: (id) => port.dismissNotice(id),
    dismissNotices: (scope, ids, when) => port.dismissNotices(scope, ids, (metadata) => metadata.binding === binding && when(metadata)),
  }, engine.registry, deviceZone);
}

export function journalRoom(engine, snapshot = engine.observe(SCOPE).getSnapshot()) {
  return journalRunner(engine, engine.activeBinding(), snapshot).read(SCOPE, (read) => new JournalRoom(read));
}
export function normalizePage(raw) {
  const score = (value) => Number.isInteger(value) && value >= 0 && value <= 10 ? value : null;
  return { day: String(raw?.day ?? ''), body: typeof raw?.body === 'string' ? raw.body : '',
    mood: score(raw?.mood), energy: score(raw?.energy), source: raw?.source === 'spoken' ? 'spoken' : 'typed', stamp: raw?.stamp ?? '' };
}
export function pagesOf(engine, snapshot = engine.observe(SCOPE).getSnapshot()) {
  const pages = new Map(journalRoom(engine, snapshot).pages.map((page) => {
    const day = page.day.text;
    const updated = engine.device.activeReplica.confirmedRow(SCOPE, 'page', day)?.ru;
    return [day, { day, ...page.document.fields(), updatedAt: updated ? new Date(updated).toISOString() : undefined }];
  }));
  // A refused save leaves the outbox, but its full document remains durable in the notice; a claim's words live in its row.
  const replica = engine.device.activeReplica;
  const rows = engine.readDeviceRows('journal');
  for (const notice of snapshot.notices) {
    const cmd = notice.content.cmd;
    if (notice.dismissed || cmd?.name !== 'journal.savePage') continue;
    const args = cmd.args;
    if (Object.values(rows).some((row) => row?.claimId && row.day === args.day)) continue;
    const newer = [replica.confirmedRow(SCOPE, 'page', args.day)?.f.documentStamp?.[0],
      ...replica.entries(SCOPE).filter((entry) => entry.intent.cmd?.name === 'journal.savePage' && entry.intent.cmd.args.day === args.day)
        .map((entry) => entry.intent.cmd.args.stamp)].filter(Boolean);
    if (newer.some((stamp) => compareDocumentStamps(stamp, args.stamp) >= 0)) continue;
    pages.set(args.day, normalizePage(args));
  }
  const draft = rows[EditorDraft.key];
  if (draft) {
    const retained = EditorDraft.fromJSON(draft);
    pages.set(retained.day.text, { day: retained.day.text, ...retained.document.fields() });
  }
  return [...pages.values()].sort((a, b) => a.day < b.day ? -1 : a.day > b.day ? 1 : 0);
}
// The page of `day` the editor draws where it is not the account's own, which what is typed over it joins; null where it is.
export function claimedPage(engine, day) {
  const claimed = journalRunner(engine).read(SCOPE, (read) => new JournalWriteState(read, LocalDay.parse(day)).claimed);
  return claimed && { day, ...claimed.fields() };
}
// Saves `doc`, the day's page as the editor holds it. `typedOver` is the claimed page its words were typed over, none where
// they stand over the account's own, and what it answers is that page for the words typed next, which the save after this one
// takes: a save that joined the account's page leaves its own words there, so the next replace them and never join again.
export async function savePage(engine, doc, { binding = engine.activeBinding(), priorDraft = null, typedOver = null } = {}) {
  const action = new SavePage({ day: doc.day, document: doc, typedOver: typedOver?.day === doc.day ? typedOver : null });
  const runner = journalRunner(engine, binding);
  const observed = engine.observe(SCOPE);
  const notices = observed.getSnapshot().notices
    .filter((notice) => !notice.dismissed && notice.content.cmd?.args.day === doc.day).map((notice) => notice.id);
  observed.release();
  const outcome = await runner.run({
    scope: SCOPE, refusals: action.refusals, load: (read) => {
      const retained = read.device(EditorDraft.key);
      if (priorDraft && jcs(retained) !== jcs(priorDraft)) throw new Error('journal-draft-changed');
      return { state: action.load(read), retained };
    },
    decide: ({ state: loaded, retained }, ids) => {
      // The editor types: the page it writes over keeps its source when Talk has written into it.
      const typed = new SavePage({ day: action.day, document: action.document.keepingSpoken(loaded.held), typedOver: action.typedOver });
      const saved = decision(typed, loaded, ids);
      if (saved.kind !== 'refuse') {
        if (retained && saved.kind === 'write') {
          const draft = EditorDraft.fromJSON(retained);
          if (draft.day.text !== doc.day || !draft.document.equals(action.document)) saved.plan.device(draft.recoveryKey, draft.json);
        }
        if (priorDraft && saved.kind === 'write' && !loaded.hasEditorDraft) saved.plan.device(EditorDraft.key, null);
        return { ...saved, result: { typedOver: typed.leavesClaimed(loaded) ? doc : null } };
      }
      if (retained && retained.day !== doc.day && !priorDraft) return saved;
      const preserved = new PreserveEditorDraft({ day: doc.day, document: doc }).decide(null, ids);
      if (retained && retained.day !== doc.day) {
        const draft = EditorDraft.fromJSON(retained);
        preserved.plan.device(draft.recoveryKey, draft.json);
      }
      return Decision.write(preserved.plan, { refusal: saved.refusal });
    },
  });
  const refusal = outcome.kind === 'refused' ? outcome.refusal : outcome.result?.refusal;
  if (refusal) throw Object.assign(new Error('journal-local-refusal'), { refusal });
  const { typedOver: next } = outcome.result;
  if (!notices.length) return next;
  // The day's words are kept, so the refusal notices it held before stop speaking, all in one write that reads whether a
  // refused claim of the day still speaks for its words.
  try {
    await runner.dismissNotices(SCOPE, notices, ({ devices = {} }) => !JournalWriting.keepsRefusalNotices(devices, action.day));
  } catch (error) { captureError('journal', 'journal-notice-cleanup', error?.stack ?? '', '/journal'); }
  return next;
}

export function recoveredDrafts(engine) {
  return Object.entries(engine?.readDeviceRows('journal') ?? {})
    .filter(([key]) => key.startsWith(EditorDraft.recoveryPrefix)).map(([key, value]) => {
      const draft = EditorDraft.fromJSON(value);
      return { key, day: draft.day.text, ...draft.document.fields() };
    }).sort((a, b) => a.day.localeCompare(b.day) || a.key.localeCompare(b.key));
}

export async function retireInvitation(engine, field, binding = engine.activeBinding()) {
  const outcome = await journalRunner(engine, binding).run(new RetireJournalInvitation({ field }));
  if (outcome.kind === 'refused') throw Object.assign(new Error('journal-local-refusal'), { refusal: outcome.refusal });
  return outcome;
}

// The account's answer to a save dismisses its day's refusal notices it outdates, and its answer to a claim is kept on
// the claim's pending row, in the transaction that applies it.
export function onSyncResult(answer) {
  const { command, result } = answer;
  if (command?.name === 'journal.savePage' && result.s === 'ok') {
    answer.dismissNotices(({ cmd }) => cmd?.name === 'journal.savePage' && cmd.args.day === command.args.day
      && compareDocumentStamps(cmd.args.stamp, command.args.stamp) <= 0);
  }
  if (command?.name !== 'journal.claimPage') return;
  answer.editDeviceRows('journal', (rows) => {
    const pending = rows[pendingClaimKey(command.args.claimId)];
    if (!pending) return;
    if (result.s === 'ok') pending.claimResult = { seq: result.seq, epoch: answer.epoch };
    if (result.s === 'refused' && !['clock-skew', 'base-unknown'].includes(result.code)) pending.refusal = result.code;
  });
}

// The watch each engine's claims are under, for the editor that holds typing over them.
const watches = new WeakMap();

// Each claim the account answered is reconciled into its day's page once nothing typed is unsaved (`holdClaims`), and a
// refusal's notice goes once its claim has left. A pass a sign-in or a sign-out overtakes is refused (`ReplicaChanged`), which
// the engine told as `not-writable`, and ends quietly: the next seat's publication starts another.
export function watchClaims(engine, { report = (error) => captureError('journal', 'journal-claim-reconcile', error?.stack ?? '', '/journal') } = {}) {
  const observed = engine.observe(SCOPE);
  const watch = { unsaved: false, reconcile };
  let running = false;
  let dirty = false;
  async function reconcile() {
    dirty = true;
    if (running || engine.closed) return;
    running = true;
    try {
      while (dirty && !engine.closed) {
        dirty = false;
        if (engine.device.activeReplica.meta.state !== 'bound') continue;
        const runner = journalRunner(engine);
        const answered = Object.values(engine.readDeviceRows('journal')).filter((row) => row?.claimResult || row?.refusal);
        for (const row of answered) {
          const result = await runner.run(new ReconcileClaim({ day: row.day, claimId: row.claimId, unsaved: watch.unsaved }));
          if (result.kind === 'refused') track('sync_commit', { outcome: 'failed' });
        }

        const rows = engine.readDeviceRows('journal');
        const spent = observed.getSnapshot().notices.filter(({ dismissed, content: { cmd } }) => !dismissed
          && cmd?.name === 'journal.claimPage' && !rows[pendingClaimKey(cmd.args.claimId)]).map((notice) => notice.id);
        if (spent.length) await runner.dismissNotices(SCOPE, spent, () => true);
      }
    } catch (error) {
      if (!(error instanceof ReplicaChanged)) report(error);
    } finally { running = false; }
  }
  watches.set(engine, watch);
  observed.subscribe(reconcile);
  reconcile();
}

// The editor's word on whether it holds typing no save has taken: the claims stay while it does, and are reconciled after.
export function holdClaims(engine, unsaved) {
  const watch = watches.get(engine);
  if (!watch || watch.unsaved === unsaved) return;
  watch.unsaved = unsaved;
  if (!unsaved) watch.reconcile();
}

export function corpus(session, { account = null } = {}) {
  const { engine } = session;
  if (!engine || !session.getSnapshot().ready) return { pages: [], source: 'failed' };
  const meta = engine.device.activeReplica.meta;
  if ((account ?? null) !== (meta.state === 'bound' ? meta.account : null)) return { pages: [], source: 'failed' };
  const snapshot = engine.observe(SCOPE).getSnapshot();
  return { pages: pagesOf(engine, snapshot).filter(isWritten), source: meta.state === 'anon' ? 'device' : snapshot.firstPullComplete ? 'account' : 'failed' };
}
