// §7.11: every write of a device that a product's corpus admits is admitted once more, at once, as a phone set up from
// that device sends it. The second time changes nothing.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { CONSTANTS } from '../../core/constants.js';
import { jcs, sameJson } from '../../core/jcs.js';
import { admit } from '../../server/admit.js';
import { ServerState } from '../../server/state.js';
import { gymProduct, gymRegistry } from '../../vectors/gym.js';
import { journalProduct, journalRegistry } from '../../vectors/journal.js';
import { roadmapProduct, roadmapRegistry } from '../../vectors/roadmap.js';

const PRODUCTS = [
  { name: 'gym', registry: gymRegistry, product: gymProduct },
  { name: 'journal', registry: journalRegistry, product: journalProduct },
  { name: 'roadmap', registry: roadmapRegistry, product: roadmapProduct },
];
const OTHER_PHONE = 'rp_0000000000000000000000000000000c';
const NOTHING = 'nothing changes';
// The two exceptions of §7.11, both of a text: the first its client mends by itself (§7.7), the second is known (§6.11).
const FORGOTTEN_BASE = 'the server has let go of the text it was written over';
const WORDS_TWICE = 'its words stand twice beside another side\'s edits';

const withoutTexts = (rows) => Object.values(rows).flat().map(({ x, seq, ru, ...row }) => row);

// The text writes of an intent, each with whether it was written over other words than stood.
function textWrites({ state, intent }) {
  const rows = Object.values(state.rows ?? {}).flat();
  return (intent.d ?? []).flatMap(({ t, id, x = {} }) => Object.entries(x).map(([field, { base }]) => {
    const { text, rev } = rows.find((row) => row.t === t && sameJson(row.id, id))?.x?.[field] ?? { text: '', rev: 0 };
    return { isOverOtherWords: base.rev === undefined ? base.text !== text : base.rev !== rev };
  }));
}

function secondTime({ registry, product }, { input, expect }) {
  const { result, state } = admit({
    state: new ServerState(expect.state), registry, product, origin: { ...input.origin, replica: OTHER_PHONE },
    intent: input.intent, serverNow: input.serverNow + 1, limits: CONSTANTS,
  });
  const { rows } = state.toJSON();
  const texts = textWrites(input);

  if (result.s === 'ok' && sameJson(rows, expect.state.rows)) return NOTHING;
  if (result.code === 'base-unknown' && texts.length > 0) return FORGOTTEN_BASE;
  const isOnlyTexts = sameJson(withoutTexts(rows), withoutTexts(expect.state.rows));
  if (result.s === 'ok' && isOnlyTexts && texts.some((write) => write.isOverOtherWords)) return WORDS_TWICE;
  return result.s === 'ok' ? 'the rows change' : jcs(result);
}

test('an accepted write sent again at once by another phone is ok and changes nothing, but for the two exceptions of a text', () => {
  const met = new Map();
  for (const { name, ...binding } of PRODUCTS) {
    const vectors = JSON.parse(readFileSync(new URL(`../../../../${name}/sync/corpus/admit.json`, import.meta.url), 'utf8'));
    for (const vector of vectors) {
      if (vector.input.origin.kind !== 'replica' || vector.expect.result.s !== 'ok') continue;
      const came = secondTime(binding, vector);
      met.set(came, [...(met.get(came) ?? []), `${name} · ${vector.name}`]);
    }
  }

  const unnamed = Object.fromEntries([...met].filter(([came]) => ![NOTHING, FORGOTTEN_BASE, WORDS_TWICE].includes(came)));
  assert.deepEqual(unnamed, {});
  assert.deepEqual([...met.keys()].sort(), [NOTHING, FORGOTTEN_BASE, WORDS_TWICE].sort());
});
