// A.3 the unsent page: a day's writing in journal's own store from the bind or the carry (§7.13) until the page the service
// holds is known. Its row is `unsentPage:<day>`.

import { BLANK_DOCUMENT, isBlank, normalized } from "./join.js";
import { compareDocumentStamps, nextDocumentStamp } from "./product.js";

const PREFIX = "unsentPage:";
export const unsentPageKey = (day) => `${PREFIX}${day}`;
export const isUnsentPageKey = (key) => key.startsWith(PREFIX);
export const dayOfUnsentPage = (key) => key.slice(PREFIX.length);

const holdsStamp = (stamps, stamp) => stamps.some((known) => compareDocumentStamps(known, stamp) === 0);
const union = (stamps, more) => [...stamps, ...more.filter((stamp) => !holdsStamp(stamps, stamp))];

// `latest` is the document as last written and `stamp` its content stamp. `seen` are the content stamps of the pages whose
// writing it holds: the confirmed one it was written over, and its own saves, which a server may have admitted. `over` are
// the texts it was written over, each as a prediction keeps its base: by its rev, or whole. A device that held no page of the
// day has written over none.
export class UnsentPage {
  constructor({ latest, stamp, seen, over }) {
    Object.assign(this, { latest, stamp, seen, over });
  }

  // The day written over `page` as the device holds it and draws it, `earlier` unsent writing included. A device that holds
  // no page of the day has seen none.
  static writtenOver(page, earlier, latest, stamp) {
    const seen = earlier?.seen ?? [];
    return new UnsentPage({
      latest, stamp,
      seen: page?.stamp ? union(seen, [page.stamp]) : seen,
      over: page ? [{ text: page.document.body }] : earlier?.over ?? [],
    });
  }

  // Takes in a queued save of the day.
  withSave(document, stamp) {
    const written = compareDocumentStamps(this.stamp, stamp) < 0 ? { latest: document, stamp } : { latest: this.latest, stamp: this.stamp };
    return new UnsentPage({ ...written, seen: union(this.seen, [stamp]), over: this.over });
  }

  // Whether this row was written with the other's writing before it.
  hasSeen(other) {
    return [other.stamp, ...other.seen].every((stamp) => holdsStamp([this.stamp, ...this.seen], stamp));
  }

  // Two rows of one day: the one here takes in a later run's. The one that has seen the other stands. Where neither has, the
  // texts are joined, and a clearing takes nothing. A text neither row held was never sent, so it takes the next content stamp.
  joinedWith(late, join) {
    if (this.hasSeen(late)) return this;
    if (late.hasSeen(this)) return late;

    const latest = join.both(this.latest, late.latest);
    const last = compareDocumentStamps(this.stamp, late.stamp) < 0 ? late : this;
    const holder = [last, this, late].find((row) => row.latest.body === latest.body);
    return new UnsentPage({
      latest,
      stamp: holder?.stamp ?? nextDocumentStamp({ pair: last.stamp, now: last.stamp.ms, actor: last.stamp.actor }),
      seen: union(this.seen, late.seen),
      over: [...this.over, ...late.over],
    });
  }

  // The settle table: what the day becomes over `page`, as `confirmedPage` reads it or null for none. The first line that fits
  // decides.
  settledOver(page, join) {
    const latest = normalized(this.latest);
    if (page === null || (page.stamp && holdsStamp(this.seen, page.stamp))) return { outcome: "saved", document: latest };

    const { document, stamp, rev, clearedOver } = page;
    // A clearing takes this writing only where it was made on it. One that names nothing takes what was written before it over a
    // page the device held, and no words of a day it held nothing for.
    const isEarlier = stamp && compareDocumentStamps(this.stamp, stamp) < 0;
    const isTaken = clearedOver ? compareDocumentStamps(this.stamp, clearedOver) === 0 : isEarlier && this.over.length > 0;
    if (isBlank(document.body) && isTaken) return { outcome: "cleared", document };

    const isTextSeen = this.over.some((base) => (base.rev === undefined ? base.text === document.body : base.rev === rev));
    if (isTextSeen) return { outcome: "saved", document: normalized({ ...join.document(document, latest), body: latest.body }) };

    // Nobody deletes words they never saw.
    if (isBlank(latest.body)) return { outcome: "unseen", document };

    return { outcome: join.holds(document.body, latest.body) ? "held" : "joined", document: normalized(join.both(document, latest)) };
  }
}
