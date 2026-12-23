// A.3 one day as the device holds it. Its writing stands in parts, each holding only what was written in it: the page, or
// the unsent page over it, and then the day's claims in the order they were written. The screen draws the parts as one
// text, an edit goes to the part it was made in, and they go to the service one after the other.

import { bodyBefore, claimEdited, isClaimKey, reconciledClaim } from "./claims.js";
import { BLANK_DOCUMENT, DOCUMENT_FIELDS, PageJoin, argsDocument, isBlank, normalized, rowDocument } from "./join.js";
import { compareDocumentStamps } from "./product.js";
import { UnsentPage, unsentPageKey } from "./unsent.js";

const BREAK = "\n\n";
const SCALES = DOCUMENT_FIELDS.filter((name) => name !== "body");

// Whether the store keeps unsent pages, as journal's own does. In a store it shares, a day is drawn from one claim, the
// first by key that no refusal ended, and only without one from its page.
export const keepsUnsentPages = (registry) => registry.products.journal.device.unsentPage !== undefined;

// The page of a day among the scope's confirmed rows, or null: its document, its content stamp, its body's rev, and on a page
// cleared from version 17 on what its clearing had seen.
export function confirmedPage(rows, day) {
  const row = rows.find(({ t, id }) => t === "page" && id === day);
  return row === undefined ? null : { document: rowDocument(row), stamp: row.f.documentStamp[0], rev: row.x.body.rev, clearedOver: row.f.clearedOver?.[0] ?? null };
}

export class DayWriting {
  constructor({ entries, rows, confirmed, notices, epoch }, day, registry) {
    const commands = entries.filter(({ intent }) => intent.cmd?.args.day === day);
    const saves = commands.filter(({ intent }) => intent.cmd.name === "journal.savePage");
    const queued = saves.at(-1)?.intent.cmd.args;
    const row = rows[unsentPageKey(day)];

    this.rows = rows;
    this.join = new PageJoin(registry);
    this.isShared = !keepsUnsentPages(registry);
    this.unsentSaves = saves.filter(({ state }) => state === "ready");
    this.awaitsSave = saves.some(({ state }) => state !== "acked");
    this.confirmed = confirmedPage(confirmed, day);
    this.page = queued ? { document: argsDocument(queued), stamp: queued.stamp } : this.confirmed;
    this.unsent = row && new UnsentPage(row);
    this.refusedSave = notices.map(({ content }) => content?.cmd).filter((cmd) => cmd?.name === "journal.savePage" && cmd.args.day === day)
      .map(({ args }) => args).filter(({ stamp }) => [this.page, this.unsent].every((other) => !other || compareDocumentStamps(other.stamp, stamp) < 0)).at(-1);

    const claims = Object.entries(rows).filter(([key, claim]) => isClaimKey(key) && claim.day === day).map(([key, claim]) => {
      const entry = commands.find(({ intent }) => intent.cmd.args.claimId === claim.claimId);
      const isOut = entry ? entry.state !== "ready" : claim.claimResult?.epoch === epoch;
      const { claimResult } = claim;
      // What this epoch answered, then what an earlier one did, then what waits: each was written before the next.
      const order = claimResult === null ? [2, entry?.commitOrder ?? 0] : [claimResult.epoch === epoch ? 0 : 1, claimResult.seq];
      return { ...claim, key, order, isUnderWay: claim.refusal === null && isOut };
    });
    const byKey = (a, b) => (a.key < b.key ? -1 : 1);
    this.claims = this.isShared
      ? claims.sort((a, b) => (a.refusal !== null) - (b.refusal !== null) || byKey(a, b)).slice(0, 1)
      : claims.sort((a, b) => a.order[0] - b.order[0] || a.order[1] - b.order[1] || byKey(a, b));
  }

  get isHeld() {
    return this.page !== null || this.unsent !== undefined || this.refusedSave !== undefined || this.claims.length > 0;
  }

  get claimUnderWay() {
    return this.claims.find(({ isUnderWay }) => isUnderWay);
  }

  // The claim the service may be asked next: the first that no refusal ended, once nothing written before it waits.
  get claimInTurn() {
    return this.unsent || this.awaitsSave ? undefined : this.claims.find(({ refusal }) => refusal === null);
  }

  // The page with the claims it already ends with taken out again, and those claims. A shared store draws none beside it.
  get account() {
    return this.isShared ? { landed: [], page: this.page } : this.pageWithout(this.claims);
  }

  pageWithout(claims) {
    const landed = [];
    let body = this.page?.document.body ?? "";
    for (const claim of [...claims].reverse()) {
      const before = claim.refusal === null ? bodyBefore(claim, body) : null;
      if (before === null) continue;
      landed.unshift(claim);
      body = before;
    }
    return { landed, page: landed.length === 0 ? this.page : { document: { ...this.page.document, body } } };
  }

  // The document of the first part: a refused save nothing later was written over, else the unsent page over the page, else
  // the page.
  get first() {
    if (this.isShared && this.claims.length > 0) return BLANK_DOCUMENT;
    if (this.refusedSave) return argsDocument(this.refusedSave);
    const { page } = this.account;
    return this.unsent ? this.unsent.settledOver(page, this.join).document : page?.document ?? BLANK_DOCUMENT;
  }

  // The parts that hold text, each as the drawn text has it. The first part names no claim.
  get parts() {
    const parts = [{ body: this.first.body }, ...this.claims.map((claim) => ({ claim, body: claim.latest.body }))].filter(({ body }) => !isBlank(body));
    return parts.map(({ claim, body }, at) => {
      const begun = at === 0 ? body : body.trimStart();
      return { claim, body: at === parts.length - 1 ? begun : begun.trimEnd() };
    });
  }

  // What the parts hold together, the scales of a text that was cleared since among it.
  get held() {
    const { landed } = this.account;
    const scaled = this.claims.reduce((document, claim) => ({
      ...(landed.includes(claim) ? document : this.join.document(document, claim.base)),
      ...Object.fromEntries(claim.touched.map((name) => [name, claim.latest[name]])),
    }), this.first);
    return { ...scaled, body: this.parts.map(({ body }) => body).join(BREAK) };
  }

  get document() {
    return normalized(this.held);
  }

  // An edit of the drawn document: `first`, the first part's new document where the edit changed it, and by key the claims
  // it changed. The parts the text still begins and ends with stay. What lies between them goes to the first part that
  // changed, and any other that did is emptied. The scales and the source go to the last claim, which decides them.
  edited(document) {
    const last = this.claims.at(-1);
    if (last === undefined) return { first: document, claims: {} };

    const changed = this.parts;
    let text = `${BREAK}${document.body}${BREAK}`;
    while (changed.length > 1 && text.startsWith(`${BREAK}${changed[0].body}${BREAK}`)) text = text.slice(BREAK.length + changed.shift().body.length);
    while (changed.length > 1 && text.endsWith(`${BREAK}${changed.at(-1).body}${BREAK}`)) text = text.slice(0, -BREAK.length - changed.pop().body.length);
    const body = text.slice(BREAK.length, -BREAK.length);

    const [target = { claim: last, body: "" }, ...emptied] = changed;
    const bodies = new Map([...(body === target.body ? [] : [[target.claim, body]]), ...emptied.map(({ claim }) => [claim, ""])]);
    const { held } = this;
    const scales = Object.fromEntries(SCALES.filter((name) => document[name] !== held[name]).map((name) => [name, document[name]]));
    const written = this.claims.filter((claim) => bodies.has(claim) || claim === last).map((claim) => {
      const latest = { ...claim.latest, ...(claim === last ? scales : {}), ...(bodies.has(claim) ? { body: bodies.get(claim) } : {}) };
      return [claim.key, claimEdited(this.rows[claim.key], latest)];
    });
    return { first: bodies.has(undefined) ? normalized({ ...this.first, body: bodies.get(undefined) }) : null, claims: Object.fromEntries(written) };
  }

  // The day's document once it takes in `written`, typed over a page the day has moved on from. It keeps what the screen never
  // showed: only the text of `typedOver` gives way, where the day ends with it, and `written` is joined to the rest as an
  // unsent page is.
  workedIn(typedOver, written) {
    const { document, join } = this;
    const rest = { ...document, body: bodyBefore({ base: typedOver }, document.body) ?? document.body };
    if (isBlank(written.body)) return normalized(rest);

    const { body, source } = join.both(rest, written);
    const scale = (name) => (written[name] === typedOver[name] ? document[name] : written[name]);
    return { body, mood: scale("mood"), energy: scale("energy"), source };
  }

  // The first part once a claim is settled into it, and the unsent page before it. The claims written after it stay apart.
  settledWith(key) {
    const at = this.claims.findIndex((claim) => claim.key === key);
    const claim = this.claims[at];
    if (!this.unsent) return reconciledClaim(this.join, this.pageWithout(this.claims.slice(at + 1)).page.document, claim);

    const { landed, page } = this.account;
    const { document } = this.unsent.settledOver(page, this.join);
    return reconciledClaim(this.join, landed.includes(claim) ? this.join.document(document, claim.base) : document, claim);
  }

  // The page the service is to hold for a new first part: the claims the page already ends with stand after it.
  pageWith(first) {
    return this.account.landed.reduce((standing, claim) => this.join.document(standing, claim.base), first);
  }
}
