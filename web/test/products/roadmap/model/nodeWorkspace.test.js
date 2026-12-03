import test from 'node:test';
import assert from 'node:assert/strict';

import { arcFraction, emptyWorkspace, workspaceLink } from '../../../../src/products/roadmap/model/NodeWorkspace.js';

function threeTasks() {
  return {
    subtasks: [
      { id: 's1', label: 'Draft', done: false },
      { id: 's2', label: 'Review', done: true },
      { id: 's3', label: 'Ship', done: false },
    ],
    note: 'the note',
    links: [{ id: 'l1', url: 'https://example.com/', title: 'example.com', domain: 'example.com' }],
  };
}

test('an empty workspace is three empty fields, freshly allocated each time', () => {
  assert.deepEqual(emptyWorkspace(), { subtasks: [], note: '', links: [] });
  assert.notEqual(emptyWorkspace().subtasks, emptyWorkspace().subtasks);
  assert.notEqual(emptyWorkspace().links, emptyWorkspace().links);
});

test('an address read as a link takes https:// where it has no scheme, keeps the one it has, and names its domain without www.', () => {
  assert.deepEqual([
    workspaceLink('  example.com/docs  '),
    workspaceLink('https://www.example.com/a?b=1#c'),
    workspaceLink('http://localhost:8088/tree'),
    workspaceLink({ url: ' https://www.example.org/guide ', title: ' Wind guide ' }),
    workspaceLink({ url: 'example.org', title: ' ' }),
  ], [
    { url: 'https://example.com/docs', title: '', domain: 'example.com' },
    { url: 'https://www.example.com/a?b=1#c', title: '', domain: 'example.com' },
    { url: 'http://localhost:8088/tree', title: '', domain: 'localhost' },
    { url: 'https://www.example.org/guide', title: 'Wind guide', domain: 'example.org' },
    { url: 'https://example.org/', title: '', domain: 'example.org' },
  ]);
});

test('text that names no address is no link', () => {
  assert.deepEqual(['not a url', '', '   ', '::::'].map((value) => workspaceLink(value)), [null, null, null, null]);
});

test('arcFraction is null with no sub-tasks — no gauge is drawn at all', () => {
  assert.equal(arcFraction(emptyWorkspace()), null);
  assert.equal(arcFraction({ subtasks: [], note: 'x', links: [] }), null);
});

test('arcFraction is done over total once there are sub-tasks', () => {
  assert.equal(arcFraction(threeTasks()), 1 / 3);
  assert.equal(arcFraction({ subtasks: [{ id: 'a', label: 'a', done: false }] }), 0);
  assert.equal(arcFraction({ subtasks: [{ id: 'a', label: 'a', done: true }] }), 1);
  assert.equal(
    arcFraction({
      subtasks: [
        { id: 'a', label: 'a', done: true },
        { id: 'b', label: 'b', done: false },
        { id: 'c', label: 'c', done: true },
        { id: 'd', label: 'd', done: true },
      ],
    }),
    0.75,
  );
});
