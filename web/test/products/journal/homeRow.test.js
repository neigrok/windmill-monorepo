import test from 'node:test';
import assert from 'node:assert/strict';

import { loadScreen, provideReplicas, renderHook, browserWith } from '../gym/harness.mjs';
import { daysBefore, localDay } from '../../../src/platform/localDay.js';
import { PageDocument } from '../../../src/products/journal/domain/page.js';
import { savePage } from '../../../src/products/journal/pages.js';
import { heldReplicas } from '../../platform/sync/face.js';
import { openJournal } from './harness.mjs';

test('today’s page on Home is one to start until it holds a word, then one to keep writing, and is never quoted', async (t) => {
  browserWith();
  const { engine } = await openJournal(t, { day: localDay() });
  provideReplicas(t, heldReplicas('journal', engine, { signedIn: false }));
  const { HomeRow } = await loadScreen('products/journal/HomeRow.jsx');
  const row = renderHook(t, () => HomeRow(), { live: true });
  const write = (day, body) => savePage(engine, { day, document: new PageDocument({ body }), typedOver: new PageDocument({}) });
  const shown = () => {
    const { href, line, meta, awaitsWords = false } = row.tree.props;
    return { href, line, meta, awaitsWords };
  };
  const reads = [shown()];

  await write(daysBefore(localDay(), 1), 'Private words of yesterday');
  row.redraw();
  reads.push(shown());
  await write(localDay(), 'Private words of today');
  row.redraw();
  reads.push(shown());

  assert.deepEqual(reads, [
    { href: '#/journal', line: 'Start writing', meta: 'Journal', awaitsWords: true },
    { href: '#/journal', line: 'Start writing', meta: 'Today’s page', awaitsWords: true },
    { href: '#/journal', line: 'Keep writing', meta: 'Today’s page', awaitsWords: false },
  ]);
});
