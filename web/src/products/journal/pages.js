// The journal's pages over the engine: the room's reads of them, and the writes its editor makes.

import { ReplicaChanged } from '../../platform/sync/engine.js';
import { recordKey } from '../../../../packages/api-contract/sync/reference/core/rows.js';
import { ActionRunner, EngineReplica } from '../../platform/domain-kit/runner.js';
import { LocalDay } from '../../platform/domain-kit/time.js';
import { captureError } from '../../telemetry/sentry.js';
import { JournalRoom, PageDocument } from './domain/page.js';
import { PageEdit, RetireJournalInvitation, SavePage } from './domain/writing.js';

export const SCOPE = 'self/journal';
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

// The days of the room, oldest first: each `{ day, document, typedOver, refusals }`, the document it shows, the page of the
// device what is typed next is saved over, and the notices of the refused saves shown in it. A refused save has left the page
// and stands only in its notice, so the room joins its words and answers back in, and the next save carries them.
export function pagesOf(engine, snapshot = engine.observe(SCOPE).getSnapshot()) {
  const replica = engine.device.activeReplica;
  const pages = new Map(journalRoom(engine, snapshot).pages
    .map(({ day, document }) => [day.text, { day: day.text, document, typedOver: document, refusals: [] }]));

  for (const { id, dismissed, content } of snapshot.notices) {
    const refused = dismissed ? undefined : content.d?.find((change) => change.t === 'page');
    if (refused === undefined) continue;
    const page = pages.get(refused.id) ?? emptyPage(refused.id);
    const confirmed = replica.confirmedRow(SCOPE, 'page', refused.id)?.x?.body;
    const document = PageEdit.refused(refused, confirmed, page.document).joinedTo(page.document);
    pages.set(refused.id, { ...page, document, refusals: [...page.refusals, id] });
  }
  return [...pages.values()].sort((a, b) => (a.day < b.day ? -1 : 1));
}

// The written pages among them, each a day and its document's fields: what the room lists, search reads and the export writes.
export function writtenPages(pages) {
  return pages.filter(({ document }) => document.isWritten).map(({ day, document }) => ({ day, ...document.fields() }));
}

// The page of a day the device holds none of.
export function emptyPage(day) {
  const document = new PageDocument();
  return { day, document, typedOver: document, refusals: [] };
}

// Saves what an editor holds of a day over the page it was typed over, and answers the document it saved, which the words
// typed next are typed over. The refused saves it showed stop speaking once its own is kept.
export async function savePage(engine, { day, document, typedOver, refusals = [] }, binding = engine.activeBinding()) {
  const runner = journalRunner(engine, binding);
  const save = new SavePage({ day: LocalDay.parse(day), document, typedOver });
  const outcome = await runner.run(save);
  if (outcome.kind === 'refused') throw new LocalRefusal(outcome.refusal);
  if (refusals.length === 0) return save.edit.document;

  try { await runner.dismissNotices(SCOPE, refusals, () => true); }
  catch (error) { captureError('journal', 'journal-notice-cleanup', error?.stack ?? '', '/journal'); }
  return save.edit.document;
}

// A write the journal's own rules refused before it reached the store, with the rule and never the words.
export class LocalRefusal extends Error {
  constructor(refusal) {
    super('journal-local-refusal');
    this.refusal = refusal;
  }

  get isTooLong() { return this.refusal.kind === 'invalid' && this.refusal.violation.reason.kind === 'tooLong'; }
}

export async function retireInvitation(engine, field, binding = engine.activeBinding()) {
  const outcome = await journalRunner(engine, binding).run(new RetireJournalInvitation({ field }));
  if (outcome.kind === 'refused') throw new LocalRefusal(outcome.refusal);
  return outcome;
}

// The editor open in this tab over an engine: its `settle()` saves what it holds unsaved.
const editors = new WeakMap();

// An editor opened over `engine`. It answers what the editor calls as it closes.
export function registerEditor(engine, settle) {
  editors.set(engine, settle);
  return () => { if (editors.get(engine) === settle) editors.delete(engine); };
}

// Saves what this tab's editor over `engine` holds unsaved, where one is open.
export async function settleEditor(engine) {
  await editors.get(engine)?.();
}

export function corpus(session, { account = null } = {}) {
  const { engine } = session;
  if (!engine || !session.getSnapshot().ready) return { pages: [], source: 'failed' };
  const meta = engine.device.activeReplica.meta;
  if ((account ?? null) !== (meta.state === 'bound' ? meta.account : null)) return { pages: [], source: 'failed' };
  const snapshot = engine.observe(SCOPE).getSnapshot();
  return { pages: writtenPages(pagesOf(engine, snapshot)), source: meta.state === 'anon' ? 'device' : snapshot.firstPullComplete ? 'account' : 'failed' };
}
