import test from 'node:test';
import assert from 'node:assert/strict';
import { BoardQuery } from '../../../../src/products/roadmap/board/Board.js';
import { BoundaryFailure } from '../../../../src/products/roadmap/reportFailure.js';
import { closuresIn } from '../sourceClosures.js';

const verbs = await closuresIn('room/useRowVerbs.js');

test('Graph Find hands the same query to the Board and retains field focus', () => {
  for (const [boardActive, search] of [[false, 'wind'], [false, ''], [true, 'wind']]) {
    const calls = [];
    const query = new BoardQuery({ search });
    const onQuery = verbs.callback('onIdentityQuery', {
      requestNavigation: ({ run }) => run({}),
      boardActive, boardQueryRef: { current: new BoardQuery() },
      setBoardQuery: (next) => calls.push(['query', next]),
      switchView: (view, options) => calls.push(['switch', view, options.keepFocus]),
      track: (name, props) => calls.push(['event', name, { ...props }]),
    });
    onQuery(() => query);
    const handoff = !boardActive && query.searching;
    assert.deepEqual(calls, [
      ['query', query],
      ...(handoff ? [['switch', 'board', true], ['event', 'roadmap_graph_find', { step: 'handoff' }]] : []),
    ]);
  }
});

test('a row is renamed and its deletion held on the device’s copy, and a name not written is a failure', async () => {
  const calls = [];
  const writes = {
    renameRoadmap: async (id, title) => { calls.push(['rename', id, title]); return title !== 'Refused'; },
    deleteRoadmap: async (id) => { calls.push(['delete', id]); return { held: id }; },
  };
  const room = { BoundaryFailure, replicaRef: { current: { writes } } };
  const onRename = verbs.property('onRename', room);
  const onDelete = verbs.property('onDelete', room);
  assert.deepEqual({
    renamed: await onRename('knot', 'Learn to knot'),
    refused: await onRename('sail', 'Refused').catch((error) => ({ handled: error instanceof BoundaryFailure, message: error.message })),
    deleted: await onDelete('sail'),
    calls,
  }, {
    renamed: undefined, refused: { handled: true, message: 'The name was not written' }, deleted: { held: 'sail' },
    calls: [['rename', 'knot', 'Learn to knot'], ['rename', 'sail', 'Refused'], ['delete', 'sail']],
  });
});
