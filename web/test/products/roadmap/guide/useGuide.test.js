import test from 'node:test';
import assert from 'node:assert/strict';
import { renderHook } from '../../gym/harness.mjs';
import { GuideDraft, InadmissibleGuide, guideLengthBucket, saveFailureReason } from '../../../../src/products/roadmap/guide/GuideDraft.js';
import { useRoomGuide } from '../../../../src/products/roadmap/guide/useGuide.js';
import { SkillTree } from '../../../../src/products/roadmap/model/SkillTree.js';
import { BoundaryFailure } from '../../../../src/products/roadmap/reportFailure.js';
import { closuresIn } from '../sourceClosures.js';

const guide = await closuresIn('guide/useGuide.js');

// The save as written, its collaborators recorded: what the session took, what reported and what was told. It answers
// null once the session took the guide, else why it did not.
function saveWith({ ready = true, sessionTree = 'sail', owner = true, online = true } = {}) {
  const calls = [];
  const save = guide.callback('save', {
    treeId: 'sail',
    owner,
    text: 'One step a week.',
    ownWrite: { current: null },
    sessionRef: { current: { treeId: sessionTree, setGuide: (next) => {
      calls.push(['session', next]);
      if (ready instanceof Error) throw ready;
      return ready;
    } } },
    BoundaryFailure,
    reportUnexpectedFailure: (operation, error) => calls.push(['report', operation, error.status]),
    track: (name, props) => calls.push(['event', name, { ...props }]),
    guideLengthBucket,
    saveFailureReason,
    navigator: { onLine: online },
  });
  return { save, calls };
}

test('a save goes through the session as a stamped register when it can take the write, and empty is none', async () => {
  const { save, calls } = saveWith();
  assert.equal(await save(new GuideDraft('One step a week.', 'Two steps a week.')), null);
  assert.equal(await save(new GuideDraft('One step a week.', ' \n ')), null);
  assert.deepEqual(calls, [
    ['session', 'Two steps a week.'], ['event', 'roadmap_guide', { step: 'save', outcome: 'saved', length: '1-500' }],
    ['session', ''], ['event', 'roadmap_guide', { step: 'save', outcome: 'cleared', length: '0' }],
  ]);
});

test('an unchanged save writes nothing and says so', async () => {
  const { save, calls } = saveWith();
  assert.equal(await save(new GuideDraft('Old base', 'One step a week.')), null);
  assert.deepEqual(calls, [['event', 'roadmap_guide', { step: 'save', outcome: 'unchanged', length: '1-500' }]]);
});

test('a save the session did not take hands its failure on under its static operation and answers why, the bounded reason its event carries', async () => {
  for (const [options, status, reason] of [
    [{ ready: new InadmissibleGuide() }, undefined, 'refused'],
    [{ ready: false }, undefined, 'device'],
    [{ sessionTree: 'another' }, undefined, 'device'],
  ]) {
    const { save, calls } = saveWith(options);
    assert.equal(await save(new GuideDraft('', 'Written.')), reason);
    assert.deepEqual(calls.filter(([kind]) => kind === 'report' || kind === 'event'), [
      ['report', 'roadmap-guide-save', status],
      ['event', 'roadmap_guide', { step: 'save', outcome: 'failed', length: '1-500', reason }],
    ], reason);
  }
});

test('a save over a guide changed elsewhere since writing began leaves a conflict beside its save', async () => {
  const { save, calls } = saveWith();
  assert.equal(await save(new GuideDraft('The guide writing began from.', 'Mine.')), null);
  assert.deepEqual(calls.slice(1), [
    ['event', 'roadmap_guide', { step: 'save', outcome: 'saved', length: '1-500' }],
    ['event', 'roadmap_guide', { step: 'conflict' }],
  ]);
  const quiet = saveWith();
  await quiet.save(new GuideDraft('One step a week.', 'Mine.'));
  assert.deepEqual(quiet.calls.slice(1), [['event', 'roadmap_guide', { step: 'save', outcome: 'saved', length: '1-500' }]]);
});

test('a save by someone who is not the owner writes nothing and distinguishes the local refusal', async () => {
  const { save, calls } = saveWith({ owner: false });
  assert.equal(await save(new GuideDraft('One step a week.', 'Two steps a week.')), 'not-owner');
  assert.deepEqual(calls, [['event', 'roadmap_guide', { step: 'save', outcome: 'failed', length: '1-500', reason: 'not-owner' }]]);
});

const turn = () => new Promise((resolve) => setImmediate(resolve));
const aboveOf = ({ above, aboveUnread }) => ({ above, aboveUnread });

test('the room’s guide shows its holder the guides above that the roadmap brings from the device’s copy, asks the server for none, and shows a reader none', async (t) => {
  const asked = [];
  const priorFetch = globalThis.fetch;
  globalThis.fetch = async (url) => { asked.push(new URL(url).pathname); return { ok: false, status: 410, json: async () => ({}) }; };
  t.after(() => { globalThis.fetch = priorFetch; });
  const room = { tree: null, held: null, holder: 'u_olya', owner: true };
  const hook = renderHook(t, () => useRoomGuide({
    treeId: 't_sail',
    tree: room.tree,
    who: { owner: room.owner, reader: !room.owner, shared: false, demo: false },
    holder: room.holder,
    deviceLine: null,
    sessionRef: { current: null },
    held: room.held,
  }));
  await turn();
  assert.equal(hook.tree, null);

  room.tree = new SkillTree({ id: 't_sail', title: 'Learn to sail', guide: 'Sundays on the water.', nodes: [] });
  room.held = { guides: [{ treeId: 't_year', title: 'My year', text: 'Three things this year.' }, { treeId: 't_sail', title: 'Learn to sail', text: 'Sundays on the water.' }] };
  hook.redraw();
  await turn();
  assert.deepEqual({ ...aboveOf(hook.tree), text: hook.tree.text, asked },
    { above: [{ treeId: 't_year', title: 'My year', text: 'Three things this year.' }], aboveUnread: false, text: 'Sundays on the water.', asked: [] });

  Object.assign(room, { holder: null, owner: false });
  hook.redraw();
  assert.deepEqual({ ...aboveOf(hook.tree), text: hook.tree.text, asked }, { above: [], aboveUnread: false, text: 'Sundays on the water.', asked: [] });
});
