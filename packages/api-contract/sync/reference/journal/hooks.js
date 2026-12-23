// What the engine asks of journal (§7.4, §7.10, §7.13): its pending work, its device rows merged when two replicas or two
// stores meet, its queued saves as unsent pages, and the claims that wait their turn.

import { jcs } from "../core/jcs.js";
import { EDITOR_DRAFT_KEY, claimEdited, draftWords, isClaimKey, isDraftKey, newDraft, recoveryKey } from "./claims.js";
import { DayWriting, confirmedPage, keepsUnsentPages } from "./day.js";
import { PageJoin } from "./join.js";
import { compareDocumentStamps } from "./product.js";
import { UnsentPage, isUnsentPageKey, unsentPageKey } from "./unsent.js";

const laterClock = (a, b) => ((b.ms - a.ms || b.counter - a.counter) > 0 ? { ms: b.ms, counter: b.counter } : a);
const heardAt = ({ sessions }) => Math.max(0, ...sessions.map((session) => session.heardAt));

// The device rows that hold work no entry carries, by key.
export const pendingJournalWork = (product, rows) => product !== "journal" ? [] : Object.entries(rows)
  .filter(([key, row]) => isDraftKey(key) || isUnsentPageKey(key)
    || (isClaimKey(key) && (row.touched.length > 0 || Object.keys(row.retirements).length > 0)))
  .map(([key]) => key);

// §7.10's merge of device rows: what is here stays current, and no writing of what comes in is dropped.
function adoptedRows(incoming, kept, registry) {
  const rows = { ...incoming, ...kept };
  const met = Object.keys(incoming).filter((key) => Object.hasOwn(kept, key) && jcs(incoming[key]) !== jcs(kept[key]));
  const [draft, late] = [kept, incoming].map((side) => side[EDITOR_DRAFT_KEY]);
  if (draft && late && draftWords(draft) !== draftWords(late)) rows[recoveryKey(late)] = late;
  if (!keepsUnsentPages(registry)) return rows;

  const join = new PageJoin(registry);
  for (const key of met) {
    const here = kept[key];
    const late = incoming[key];
    if (isUnsentPageKey(key)) {
      rows[key] = { ...new UnsentPage(here).joinedWith(new UnsentPage(late), join) };
      rows.contentClock = laterClock(rows.contentClock, rows[key].stamp);
    }
    if (isClaimKey(key) && late.touched.length > 0) rows[key] = claimEdited(here, here.touched.length > 0 ? join.both(here.latest, late.latest) : late.latest);
    if (key === "contentClock") rows[key] = laterClock(rows[key], late);
    // A device runs one take at a time, so the one heard later is the one still open.
    if (key === "talkTake" && heardAt(late) > heardAt(here)) rows[key] = late;
  }
  return rows;
}

// The unsent pages of a replica's queued saves (§7.13), in place of the saves: what else an entry holds stays. Where
// `meeting` is given, only the days it names. A draft of version 16 says with null that it was typed over the account's own
// page, which may move on from here, so it names that page as the device holds it.
function rowsOfEntries(holding, registry) {
  const { entries, rows, confirmed, meeting } = holding;
  const next = structuredClone(rows);
  for (const [key, { day, document, typedOver }] of Object.entries(rows))
    if (isDraftKey(key) && typedOver === null) next[key] = newDraft(day, document, new DayWriting(holding, day, registry).document);

  const intents = {};
  for (const entry of entries) {
    const { localId, intent: { cmd, ...rest }, predict } = entry;
    const key = cmd?.name === "journal.savePage" ? unsentPageKey(cmd.args.day) : null;
    if (key === null || (meeting && !Object.hasOwn(meeting, key))) continue;

    const { stamp } = cmd.args;
    // A save that left the text alone predicts none, and was written over what it holds.
    const base = predict?.[0]?.x?.body.base ?? { text: cmd.args.body };
    const page = confirmedPage(confirmed, cmd.args.day);
    // An older build's save names no page: it was written over the confirmed one where that holds its base.
    const isOver = page !== null && (base.rev === undefined ? base.text === page.document.body : base.rev === page.rev)
      && compareDocumentStamps(page.stamp, stamp) < 0;
    const { over = isOver ? page.stamp : null } = cmd.args;
    // A prediction over no page keeps a blank base.
    const texts = base.text === "" ? [] : [base];
    // The claims the save was sent with stand beside the row.
    const { document: latest } = new DayWriting({ entries: [entry], rows, confirmed, notices: [], epoch: null }, cmd.args.day, registry).account.page;
    next[key] = { ...(next[key] ? new UnsentPage(next[key]).withSave(latest, stamp)
      : new UnsentPage({ latest, stamp, seen: over === null ? [stamp] : [over, stamp], over: texts })) };
    intents[localId] = rest;
  }
  return { rows: next, intents };
}

// The claims by key, each with the id of the entry that sends it, or null.
function claimEntries({ entries, rows }) {
  const sent = new Map(entries.map(({ localId, intent }) => [intent.cmd?.args.claimId, localId]));
  return Object.fromEntries(Object.entries(rows).filter(([key]) => isClaimKey(key)).map(([key, { claimId }]) => [key, sent.get(claimId) ?? null]));
}

// The hooks of a store under `registry`. Only journal's own store keeps unsent pages and sends a day's claims in turn.
export function journalHooks(registry) {
  const hooks = {
    pendingDeviceWork: pendingJournalWork,
    adoptDeviceRows: (product, incoming, kept) => (product === "journal" ? adoptedRows(incoming, kept, registry) : undefined),
  };
  if (!keepsUnsentPages(registry)) return hooks;
  return {
    ...hooks,
    mintedRows: (product, holding) => (product === "journal" ? claimEntries(holding) : undefined),
    entriesToRows: (product, holding) => (product === "journal" ? rowsOfEntries(holding, registry) : undefined),
    waitsItsTurn: (product, { intent }, holding) => product === "journal" && intent.cmd?.name === "journal.claimPage"
      && new DayWriting(holding, intent.cmd.args.day, registry).claimInTurn?.claimId !== intent.cmd.args.claimId,
  };
}
