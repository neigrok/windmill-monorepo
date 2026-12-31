import test from 'node:test';
import assert from 'node:assert/strict';

import { SkillTree } from '../../../../src/products/roadmap/model/SkillTree.js';
import { ActivityLog, ActivityEvent } from '../../../../src/products/roadmap/activity/ActivityLog.js';

const HOUR = 3600000;
const NOW = Date.UTC(2026, 7, 22, 12, 0, 0);

const tree = new SkillTree({
  id: 't',
  title: 'T',
  nodes: [
    { id: 'a', label: 'A', prerequisites: [] },
    { id: 'b', label: 'B', prerequisites: ['a'] },
    { id: 'c', label: 'C', prerequisites: ['b'] },
  ],
});
const allComplete = new Map([['a', 'complete'], ['b', 'complete'], ['c', 'complete']]);

test('a seeded completion carries the stamp the completion was recorded at', () => {
  const log = ActivityLog.fromTree(tree, allComplete, { a: NOW - 50 * HOUR, b: NOW - 26 * HOUR, c: NOW - 2 * HOUR });

  assert.deepEqual(log.events.map((event) => [event.changes[0].named[0].nodeId, event.at]), [
    ['a', NOW - 50 * HOUR],
    ['b', NOW - 26 * HOUR],
    ['c', NOW - 2 * HOUR],
  ]);
  assert.deepEqual(log.events.map((event) => event.actor), [null, null, null]);
});

test('a completion we hold no stamp for is undated, and sorts oldest in dependency order', () => {
  const log = ActivityLog.fromTree(tree, allComplete, { c: NOW - 2 * HOUR });

  assert.deepEqual(log.events.map((event) => [event.changes[0].named[0].nodeId, event.at]), [
    ['a', null],
    ['b', null],
    ['c', NOW - 2 * HOUR],
  ]);
});

test('the day groups read newest first and undated deeds fall under Earlier, last', () => {
  const log = ActivityLog.fromTree(tree, allComplete, { b: NOW - 26 * HOUR, c: NOW - 2 * HOUR });

  assert.deepEqual(
    log.groupedByDay(NOW).map((group) => [group.label, group.events.map((event) => event.changes[0].named[0].nodeId)]),
    [['Today', ['c']], ['Yesterday', ['b']], ['Earlier', ['a']]],
  );
});

test('the log orders a mixed seed and server history by instant, whatever order it is handed', () => {
  const server = new ActivityEvent({ id: 'op-1', actor: 'Guest 2', verb: 'linked', nodeId: 'c', at: NOW - 10 * HOUR });
  const seeded = ActivityLog.fromTree(tree, allComplete, { a: NOW - 50 * HOUR, b: NOW - 26 * HOUR, c: NOW - 2 * HOUR }).events;

  const log = new ActivityLog([server, ...seeded]);

  assert.deepEqual(log.events.map((event) => event.id), ['seed-a', 'seed-b', 'op-1', 'seed-c']);
});

test('per-step day groups use the same day labels, tell alike deeds in a row once with their count, and leave the roadmap groups as they were', () => {
  const events = [
    new ActivityEvent({ id: 'a1', nodeId: 'a', verb: 'added', at: null }),
    new ActivityEvent({ id: 'a2', nodeId: 'a', verb: 'renamed', at: NOW - 26 * HOUR }),
    new ActivityEvent({ id: 'b1', nodeId: 'b', verb: 'completed', at: NOW - HOUR }),
    new ActivityEvent({ id: 'a4', nodeId: 'a', actor: 'You', verb: 'described', at: NOW - 3 * HOUR }),
    new ActivityEvent({ id: 'a5', nodeId: 'a', actor: 'You', verb: 'described', at: NOW - 2 * HOUR }),
    new ActivityEvent({ id: 'a3', nodeId: 'a', verb: 'completed', at: NOW }),
  ];
  const log = new ActivityLog(events);
  const original = log.groupedByDay(NOW);
  assert.deepEqual(log.groupedForNode('a', NOW), [
    { label: 'Today', runs: [{ event: events[5], count: 1 }, { event: events[4], count: 2 }] },
    { label: 'Yesterday', runs: [{ event: events[1], count: 1 }] },
    { label: 'Earlier', runs: [{ event: events[0], count: 1 }] },
  ]);
  assert.deepEqual(log.groupedForNode('missing', NOW), []);
  const [today] = new ActivityLog([events[3], new ActivityEvent({ id: 'a6', nodeId: 'a', actor: 'You', verb: 'renamed', at: NOW - 2 * HOUR })]).groupedForNode('a', NOW);
  assert.deepEqual(today.runs.map((run) => [run.event.verb, run.count]), [['renamed', 1], ['described', 1]]);
  assert.deepEqual(log.groupedByDay(NOW), original);
});

test("a step's history tells what each act did to that step, a link from either end, and nothing of the others", () => {
  const a = { nodeId: 'a', label: 'A', kind: 'sky' };
  const b = { nodeId: 'b', label: 'B', kind: 'sky' };
  const act = new ActivityEvent({ id: 'act', actor: 'Big laptop', at: NOW, changes: [
    { verb: 'added', count: 1, named: [a] },
    { verb: 'described', count: 2, named: [a, b] },
    { verb: 'linked', count: 1, named: [{ ...b, from: a }] },
    { verb: 'changed-guide', count: 1, named: [{ label: '', kind: '' }] },
  ] });
  const log = new ActivityLog([act]);

  assert.deepEqual(log.forNode('a').map((event) => event.changes), [[
    { verb: 'added', count: 1, named: [a] },
    { verb: 'described', count: 1, named: [a] },
    { verb: 'linked', count: 1, named: [{ ...b, from: a }] },
  ]]);
  assert.deepEqual(log.forNode('b').map((event) => event.changes), [[
    { verb: 'described', count: 1, named: [b] },
    { verb: 'linked', count: 1, named: [{ ...b, from: a }] },
  ]]);
  assert.deepEqual(log.forNode('c'), []);
});
