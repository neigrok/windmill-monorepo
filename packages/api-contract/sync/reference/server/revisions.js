// Appendix A G6: the replaced texts a product keeps, the newest `kept` of each field or those within a budget
// {latestPerField, latestPerScope, bytesPerScope, age}. Only an admission that replaces a text drops any.

import { jcs } from '../core/jcs.js';
import { recordKey } from '../core/rows.js';

const fieldKey = (revision) => `${recordKey(revision.t, revision.id)}.${revision.field}`;

// Of texts replaced at one time the highest rev is the newest, then the first by type, id and field.
function newestFirst(a, b) {
  const order = (one, other) => (one < other ? -1 : one > other ? 1 : 0);
  return b.archivedAt - a.archivedAt || b.rev - a.rev || order(a.t, b.t) || order(jcs(a.id), jcs(b.id)) || order(a.field, b.field);
}

// `held` as the admission leaves it, `replaced` among it.
export function keptRevisions(held, replaced, kept, serverNow) {
  const touched = new Set(replaced.map(fieldKey));
  const counts = new Map();
  const isPastField = (revision, latest) => {
    const key = fieldKey(revision);
    if (!touched.has(key)) return false;
    counts.set(key, (counts.get(key) ?? 0) + 1);
    return counts.get(key) > latest;
  };

  if (typeof kept === 'number') {
    const newest = [...held].sort((a, b) => b.rev - a.rev);
    const past = new Set(newest.filter((revision) => isPastField(revision, kept)));
    return held.filter((revision) => !past.has(revision));
  }

  let count = 0;
  let bytes = 0;
  const past = new Set();
  for (const revision of [...held].sort(newestFirst)) {
    if (isPastField(revision, kept.latestPerField)) {
      past.add(revision);
      continue;
    }

    count += 1;
    bytes += Buffer.byteLength(revision.text, 'utf8');
    const expired = revision.archivedAt < serverNow - kept.age;
    if (count > kept.latestPerScope || bytes > kept.bytesPerScope || expired) past.add(revision);
  }
  return held.filter((revision) => !past.has(revision));
}
