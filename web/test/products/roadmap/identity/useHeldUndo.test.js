import test from 'node:test';
import assert from 'node:assert/strict';
import { heldActs } from '../../../../src/products/roadmap/identity/heldActs.js';
import { useHeldUndo } from '../../../../src/products/roadmap/identity/useHeldUndo.js';
import { useRoadmapToast } from '../../../../src/products/roadmap/room/useRoadmapToast.js';
import { renderHook } from '../../gym/harness.mjs';

test('the newest held act stands with its Undo, the one before it once that one is taken back, and each only while the engine offers it', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  t.after(() => heldActs.forget());
  const offers = new Set(['first', 'second']);
  const takenBack = [];
  const answers = { first: false, second: true };
  const hook = renderHook(t, () => {
    const slot = useRoadmapToast();
    const offerUndo = useHeldUndo({
      readingRef: { current: { undoOffers: () => offers } },
      undoOf: ({ actId }) => ({ words: `${actId} deleted`, act: 'delete', late: `Too late for the ${actId}`, back: () => takenBack.push(actId), run: async () => {
        if (answers[actId]) offers.delete(actId);
        return answers[actId];
      } }),
      showToast: slot.showToast, endToastIf: slot.endToastIf, say: (words, options) => slot.showToast(words, { ...options, waits: true }),
    });
    return { ...slot, offerUndo };
  });
  const hold = (actId) => {
    heldActs.keep({ actId });
    hook.tree.offerUndo();
  };
  const undo = async () => {
    hook.tree.runToastAction(hook.tree.toast);
    const next = hook.tree.toast?.message ?? null;
    await new Promise((settle) => setImmediate(settle));
    return next;
  };

  hold('first');
  hold('second');
  hook.tree.toastShown(hook.tree.toast.key);
  t.mock.timers.tick(60_000);
  assert.equal(hook.tree.toast.message, 'second deleted');

  assert.deepEqual([await undo(), takenBack], ['first deleted', ['second']]);

  await undo();
  assert.equal(hook.tree.toast.message, 'first deleted', 'an Undo that failed while the act is held is offered again');

  hook.tree.showToast('Moved to Land', { waits: true });
  assert.equal(hook.tree.toast.message, 'first deleted');
  offers.clear();
  hook.tree.offerUndo();
  assert.equal(hook.tree.toast.message, 'Moved to Land', 'what waited stands once nothing is held');

  hold('first');
  assert.equal(hook.tree.toast.message, 'Moved to Land', 'an act the engine does not offer is not offered');

  offers.add('first');
  hold('first');
  offers.clear();
  await undo();
  assert.equal(hook.tree.toast.message, 'Too late for the first');
});
