import test from 'node:test';
import assert from 'node:assert/strict';
import { editorOf } from '../../../../src/products/roadmap/room/useViewMode.js';

const owner = { shared: false, demotion: null, knownReader: false, owner: true };

test('the editor follows the window\'s band: a desktop window keeps the desktop editor, a tablet window the owner\'s touch editing, a phone window neither, and never both', () => {
  assert.deepEqual(['desktop', 'tablet', 'phone'].map((band) => editorOf(band, owner)), ['desktop', 'tablet', null]);
});

test('the desktop editor stands for a roadmap still loading and stands down for a share, a demoted owner and a roadmap that loaded as someone else\'s', () => {
  const desktop = (who) => editorOf('desktop', { ...owner, ...who });
  assert.deepEqual({
    loading: desktop({ owner: false }),
    shared: desktop({ shared: true, owner: false }),
    demoted: desktop({ demotion: { edits: 0 }, owner: false }),
    reader: desktop({ knownReader: true, owner: false }),
  }, { loading: 'desktop', shared: null, demoted: null, reader: null });
});

test('the tablet\'s touch editing is the owner\'s alone', () => {
  assert.deepEqual({
    owner: editorOf('tablet', owner),
    loading: editorOf('tablet', { ...owner, owner: false }),
    reader: editorOf('tablet', { ...owner, knownReader: true, owner: false }),
  }, { owner: 'tablet', loading: null, reader: null });
});
