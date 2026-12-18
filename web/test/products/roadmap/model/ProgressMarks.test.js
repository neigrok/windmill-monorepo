import test from 'node:test';
import assert from 'node:assert/strict';

import { ProgressLattice } from '../../../../src/products/roadmap/model/ProgressMarks.js';
import { ProgressStore } from '../../../../src/products/roadmap/persistence/ProgressStore.js';

const frame = (...rows) => ({ marks: rows });
const row = (node, status, at, markedAt) => (markedAt === undefined
  ? { node, status, at }
  : { node, status, at, markedAt });

test('a later stamp wins and brings its own receipt instant', () => {
  const lattice = new ProgressLattice();

  lattice.join(frame(row('a', 'active', '500:0:r_phone', 1000)));
  lattice.join(frame(row('a', 'complete', '900:0:r_desk', 2000)));

  assert.deepEqual(lattice.overlay(), {
    completed: new Set(['a']),
    completedAt: { a: 2000 },
  });
});

test('an older stamp arriving late changes nothing — not the status, not the date', () => {
  const lattice = new ProgressLattice();
  lattice.join(frame(row('a', 'complete', '900:0:r_desk', 2000)));

  lattice.join(frame(row('a', 'none', '500:0:r_phone', 9999)));

  assert.deepEqual(lattice.overlay(), {
    completed: new Set(['a']),
    completedAt: { a: 2000 },
  });
});

test('a clear is a value, so a step cleared elsewhere stays cleared instead of resurrecting', () => {
  const lattice = new ProgressLattice();
  lattice.join(frame(row('a', 'complete', '500:0:r_here', 1000)));

  lattice.join(frame(row('a', 'none', '900:0:r_phone', 2000)));

  assert.deepEqual(lattice.overlay(), {
    completed: new Set(),
    completedAt: {},
  });
});

test('joining the same frame twice is the same lattice — a replayed echo is not a second mark', () => {
  const lattice = new ProgressLattice();
  const echo = frame(row('a', 'complete', '900:0:r_desk', 2000));

  lattice.join(echo);
  const once = lattice.toFrame();
  lattice.join(echo);

  assert.deepEqual(lattice.toFrame(), once);
});

test('two replicas that see the same frames in opposite orders agree', () => {
  const first = frame(row('a', 'active', '500:0:r_phone', 1000), row('b', 'complete', '600:0:r_phone', 1100));
  const second = frame(row('a', 'complete', '900:0:r_desk', 2000), row('c', 'none', '400:0:r_desk', 900));

  const forward = new ProgressLattice();
  forward.join(first);
  forward.join(second);
  const backward = new ProgressLattice();
  backward.join(second);
  backward.join(first);

  assert.deepEqual(backward.toFrame(), forward.toFrame());
});

test('legacy active marks become not started while completed dates remain intact', () => {
  const lattice = new ProgressLattice();

  lattice.join(frame(row('running', 'active', '500:0:r_a', 1000), row('done', 'complete', '600:0:r_a', 1100)));

  assert.deepEqual(lattice.overlay(), {
    completed: new Set(['done']),
    completedAt: { done: 1100 },
  });
});

test('a register the server has not dated stays undated rather than guessing', () => {
  const lattice = new ProgressLattice();

  lattice.join(frame(row('a', 'complete', '900:0:r_elsewhere')));

  assert.deepEqual(lattice.overlay().completedAt, {});
  assert.deepEqual(lattice.overlay().completed, new Set(['a']));
});

test('the stored blob carries the receipt instants back, unlike the wire delta', () => {
  const lattice = new ProgressLattice();
  lattice.join(frame(row('a', 'complete', '900:0:r_a', 2000)));

  const reloaded = new ProgressLattice();
  reloaded.join(lattice.toFrame());

  assert.deepEqual(reloaded.overlay().completedAt, { a: 2000 });
});

test('malformed progress rows leave valid rows before and after them intact', () => {
  const lattice = new ProgressLattice();
  const skipped = [];
  const marks = [
    row('a', 'complete', '900:0:r_a', 2000),
    { node: 'invalid-status', status: 'finished', at: '960:0:r_a' },
    row('b', 'none', '950:0:r_a', 2001),
    { status: 'complete', at: '970:0:r_a' },
    row('c', 'complete', '980:0:r_a', 2002),
  ];
  assert.doesNotThrow(() => lattice.join({ marks }, (...args) => skipped.push(args)));
  assert.deepEqual(lattice.toFrame(), { marks: [marks[0], marks[2], marks[4]] });
  assert.deepEqual(skipped, [[], []]);
});

test('an equal-stamp frame with no instant leaves the one already held alone', () => {
  const lattice = new ProgressLattice();
  lattice.join(frame(row('a', 'complete', '900:0:r_a', 4321)));

  lattice.join(frame(row('a', 'complete', '900:0:r_a')));

  assert.deepEqual(lattice.overlay().completedAt, { a: 4321 });
});

test('legacy progress aliases serialize and replay as none', () => {
  const lattice = new ProgressLattice();
  lattice.join({ marks: [
    { node: 'done', status: 'complete', at: '600:0:r_a', markedAt: 1100 },
    { node: 'old-active', status: 'active', at: '500:0:r_a', markedAt: 1000 },
    { node: 'old-inProgress', status: 'inProgress', at: '550:0:r_a', markedAt: 1050 },
  ] });
  const copy = new ProgressLattice();
  copy.join(lattice.toFrame());

  assert.deepEqual(copy.overlay(), { completed: new Set(['done']), completedAt: { done: 1100 } });
  assert.deepEqual(copy.toFrame(), { marks: [
    { node: 'done', status: 'complete', at: '600:0:r_a', markedAt: 1100 },
    { node: 'old-active', status: 'none', at: '500:0:r_a', markedAt: 1000 },
    { node: 'old-inProgress', status: 'none', at: '550:0:r_a', markedAt: 1050 },
  ] });
});

test('an Undo of Reset is a fresh mark: the step completes at the Undo’s time and heads Done', async () => {
  const { SkillTree } = await import('../../../../src/products/roadmap/model/SkillTree.js');
  const { Board } = await import('../../../../src/products/roadmap/board/Board.js');
  const tree = new SkillTree({ id: 'sail', title: 'Learn to sail', nodes: [
    { id: 'course', label: 'Choose a sailing course', prerequisites: [] },
    { id: 'parts', label: 'Name the boat parts', prerequisites: ['course'] },
    { id: 'rig', label: 'Rig the boat', prerequisites: ['parts'] },
  ] });
  const lattice = new ProgressLattice();
  lattice.join(frame(row('course', 'complete', '100:0:r_a', 100)));
  lattice.join(frame(row('parts', 'complete', '200:0:r_a', 200)));
  lattice.join(frame(row('rig', 'complete', '300:0:r_a', 300)));
  const doneOrder = () => new Board(tree, lattice.overlay()).done.cards.map((card) => card.id);
  assert.deepEqual(doneOrder(), ['rig', 'parts', 'course']);

  lattice.join(frame(row('parts', 'none', '400:0:r_a', 400)));
  lattice.join(frame(row('parts', 'complete', '500:0:r_a', 500)));
  assert.deepEqual([doneOrder(), lattice.overlay().completedAt.parts], [['parts', 'rig', 'course'], 500]);
});

test('a mark at the unset stamp, as the server derives one, joins without a report and advances no frontier', () => {
  const lattice = new ProgressLattice();
  const skipped = [];

  const frontier = lattice.join(frame(row('opens', 'complete', '0:0:', 3000)), (...args) => skipped.push(args));

  assert.deepEqual(lattice.toFrame(), { marks: [{ node: 'opens', status: 'complete', at: '0:0:', markedAt: 3000 }] });
  assert.deepEqual(lattice.overlay(), { completed: new Set(['opens']), completedAt: { opens: 3000 } });
  assert.deepEqual(frontier.toJSON(), {});
  assert.deepEqual(skipped, []);
});

for (const at of [undefined, null, '', 'not-a-stamp', '0:1:', 'NaN:0:r_a', '1:NaN:r_a', 42,
  '01:0:r_a', '1:00:r_a', '-1:0:r_a', '1:-1:r_a', '1.5:0:r_a', '1:1.5:r_a',
  '9007199254740992:0:r_a', '1:4294967296:r_a', '1:0:', `1:0:${'a'.repeat(65)}`, '1:0:with\nline', '1:0:☀']) {
  test(`an invalid progress stamp ${JSON.stringify(at)} is skipped while valid marks still join`, () => {
    const lattice = new ProgressLattice();
    lattice.join({ marks: [{ node: 'held', status: 'complete', at: '5:0:r_a', markedAt: 5 }] });
    const skipped = [];
    assert.doesNotThrow(() => lattice.join({ marks: [
      { node: 'valid-first', status: 'complete', at: '6:0:r_a', markedAt: 6 },
      { node: 'invalid', status: 'complete', at },
      { node: 'valid-last', status: 'none', at: '7:0:r_a', markedAt: 7 },
    ] }, (...args) => skipped.push(args)));
    assert.deepEqual(lattice.toFrame(), { marks: [
      { node: 'held', status: 'complete', at: '5:0:r_a', markedAt: 5 },
      { node: 'valid-first', status: 'complete', at: '6:0:r_a', markedAt: 6 },
      { node: 'valid-last', status: 'none', at: '7:0:r_a', markedAt: 7 },
    ] });
    assert.deepEqual(skipped, [[]]);
  });
}

for (const at of ['0:0:r_a', '1:0:with space', '9007199254740991:4294967295:r:colon', `1:0:${'a'.repeat(64)}`]) {
  test(`a valid boundary progress stamp ${at} round trips unchanged`, () => {
    const lattice = new ProgressLattice();
    const frame = { marks: [{ node: 'root', status: 'complete', at }] };
    lattice.join(frame);
    assert.deepEqual(lattice.toFrame(), frame);
  });
}

test('a malformed progress marks container reports once and preserves the existing valid bank', () => {
  const lattice = new ProgressLattice();
  const before = { marks: [{ node: 'held', status: 'complete', at: '5:0:r_a' }] };
  lattice.join(before);
  const skipped = [];
  assert.doesNotThrow(() => lattice.join({ marks: 'private-invalid-container' }, (...args) => skipped.push(args)));
  assert.deepEqual(lattice.toFrame(), before);
  assert.deepEqual(skipped, [[]]);
});
