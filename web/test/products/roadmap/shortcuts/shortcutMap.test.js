import { test } from 'node:test';
import assert from 'node:assert/strict';
import { keyLabel, visibleGroups, detectPlatform, graphOnlyKey, boardKey, GRAPH_SHORTCUT_GROUPS, BOARD_SHORTCUT_GROUPS } from '../../../../src/products/roadmap/shortcuts/shortcutMap.js';

test('Board groups follow the drawn order and the reader has only navigation and help', () => {
  assert.equal(visibleGroups(false, 'board'), BOARD_SHORTCUT_GROUPS);
  const rows = (readOnly) => visibleGroups(readOnly, 'board').map(({ title, rows }) => ({
    title, rows: rows.map(({ label, chords }) => [label, chords.map((chord) => chord.map(({ label }) => label))]),
  }));
  assert.deepEqual(rows(false), [
    { title: 'Board', rows: [
      ['Find a step', [['/']]], ['Move between steps', [['↑', '↓']]],
      ['Move between columns', [['←', '→']]], ['Open step', [['⏎']]],
      ['Close step', [['esc']]], ['Complete step', [['C']]], ['Delete step', [['⌫']]],
      ['Board / Graph', [['G']]],
    ] },
    { title: 'Edit', rows: [['Ask AI', [['⌘', 'K']]], ['Paste a plan', [['⌘', 'V']]]] },
    { title: 'History', rows: [['Undo', [['⌘', 'Z']]], ['Redo', [['⇧', '⌘', 'Z']]]] },
    { title: 'View', rows: [['Keyboard shortcuts', [['?']]]] },
  ]);
  assert.deepEqual(rows(true), [
    { title: 'Board', rows: [
      ['Find a step', [['/']]], ['Move between steps', [['↑', '↓']]],
      ['Move between columns', [['←', '→']]], ['Open step', [['⏎']]],
      ['Close step', [['esc']]], ['Board / Graph', [['G']]],
    ] },
    { title: 'View', rows: [['Keyboard shortcuts', [['?']]]] },
  ]);
});

test('Board delete is unmodified and yields to typing and every covering layer', () => {
  for (const key of ['Backspace', 'Delete']) {
    assert.equal(boardKey({ key }), 'delete');
    for (const modifier of ['metaKey', 'ctrlKey', 'altKey']) assert.equal(boardKey({ key, [modifier]: true }), null);
    assert.deepEqual([
      boardKey({ key }, { typing: true }), boardKey({ key }, { covered: true }),
    ], [null, null]);
  }
});

test('keyLabel swaps the four platform keys on Windows', () => {
  assert.equal(keyLabel('⌘', 'windows'), 'Ctrl');
  assert.equal(keyLabel('⌥', 'windows'), 'Alt');
  assert.equal(keyLabel('⌫', 'windows'), 'Delete');
  assert.equal(keyLabel('⏎', 'windows'), 'Enter');
});

test('keyLabel leaves shared keys untouched on Windows', () => {
  assert.equal(keyLabel('⇧', 'windows'), '⇧');
  assert.equal(keyLabel('A', 'windows'), 'A');
  assert.equal(keyLabel('esc', 'windows'), 'esc');
  assert.equal(keyLabel('?', 'windows'), '?');
});

test('keyLabel returns every key unchanged on Mac', () => {
  assert.equal(keyLabel('⌘', 'mac'), '⌘');
  assert.equal(keyLabel('⌥', 'mac'), '⌥');
  assert.equal(keyLabel('⌫', 'mac'), '⌫');
  assert.equal(keyLabel('⏎', 'mac'), '⏎');
  assert.equal(keyLabel('A', 'mac'), 'A');
});

test('visibleGroups keeps every group when editable', () => {
  assert.deepEqual(visibleGroups(false).map((group) => group.title), ['Navigate', 'Select', 'Edit', 'History', 'View']);
  assert.equal(visibleGroups(false), GRAPH_SHORTCUT_GROUPS);
});

test('visibleGroups drops editing groups when read-only', () => {
  assert.deepEqual(visibleGroups(true).map((group) => group.title), ['Navigate', 'View']);
});

test('a row marked for owners shows only to owners, with or without the desktop editor', () => {
  const labels = (...args) => visibleGroups(...args).flatMap(({ rows }) => rows.map(({ label }) => label));
  assert.deepEqual([
    labels(true, 'graph', false).includes('Activity feed'),
    labels(true, 'graph', true).includes('Activity feed'),
    labels(true, 'board', false).includes('Complete step'),
    labels(true, 'board', true).includes('Complete step'),
    labels(true, 'board', true).includes('Paste a plan'),
  ], [false, true, false, true, false]);
});

test('detectPlatform defaults to Mac when no Windows platform is present', () => {
  assert.equal(detectPlatform(), 'mac');
});

test('graphOnlyKey — select all, delete, the activity feed, Focus, All steps, the legend and the minimap belong to the Graph; the rest pass to the Board', () => {
  const keys = [
    [{ key: 'a', metaKey: true }, true],
    [{ key: 'A', ctrlKey: true }, true],
    [{ key: 'Backspace' }, true],
    [{ key: 'Delete' }, true],
    [{ key: 'Backspace', metaKey: true }, true],
    [{ key: 'a' }, true],
    [{ key: 'f' }, true],
    [{ key: 'F' }, true],
    [{ key: '0' }, true],
    [{ key: 'l' }, true],
    [{ key: 'M' }, true],
    [{ key: 'm', metaKey: true }, false],
    [{ key: 'A' }, false],
    [{ key: 'f', altKey: true }, false],
    [{ key: 'z', metaKey: true }, false],
    [{ key: 'Escape' }, false],
    [{ key: '?' }, false],
    [{ key: 'k', metaKey: true }, false],
  ];
  assert.deepEqual(keys.map(([event]) => graphOnlyKey(event)), keys.map(([, graphOnly]) => graphOnly));
});

test('boardKey — / finds, G switches and C completes, unmodified and never while typing in a field; ⌘K stays Ask AI', () => {
  const keys = [
    [{ key: '/' }, false, 'find'],
    [{ key: 'g' }, false, 'switch'],
    [{ key: 'G' }, false, 'switch'],
    [{ key: 'c' }, false, 'complete'],
    [{ key: 'C' }, false, 'complete'],
    [{ key: 'c' }, true, null],
    [{ key: 'c', ctrlKey: true }, false, null],
    [{ key: 'c', metaKey: true }, false, null],
    [{ key: 'c', altKey: true }, false, null],
    [{ key: '/' }, true, null],
    [{ key: 'g' }, true, null],
    [{ key: '/', metaKey: true }, false, null],
    [{ key: 'g', ctrlKey: true }, false, null],
    [{ key: 'g', altKey: true }, false, null],
    [{ key: 'k', metaKey: true }, false, null],
    [{ key: 'f' }, false, null],
  ];
  assert.deepEqual(keys.map(([event, typing]) => boardKey(event, { typing })), keys.map(([, , action]) => action));
  assert.deepEqual([boardKey({ key: '/' }, { covered: true }), boardKey({ key: 'g' }, { covered: true }), boardKey({ key: 'c' }, { covered: true })], [null, null, null]);
});

test('boardKey — Share open over the Board is a modal layer, so / and G stand aside while it is', async () => {
  const { register } = await import('node:module');
  register('../../../jsxLoader.mjs', import.meta.url);
  const React = (await import('react')).default;
  const { renderToStaticMarkup } = await import('react-dom/server');
  const { ShareDialog } = await import('../../../../src/products/roadmap/share/ShareDialog.jsx');
  const [held, heldDocument] = [globalThis.window, globalThis.document];
  globalThis.window = { location: { origin: 'https://windmill.works' } };
  globalThis.document = { activeElement: null };
  try {
    const share = (open) => renderToStaticMarkup(React.createElement(ShareDialog, { open, treeId: 't_sail', visibility: 'public', mine: true, onClose() {} }));
    const covered = (markup) => markup.includes('aria-modal="true"');
    assert.deepEqual(
      [true, false].map((open) => [boardKey({ key: '/' }, { covered: covered(share(open)) }), boardKey({ key: 'g' }, { covered: covered(share(open)) })]),
      [[null, null], ['find', 'switch']],
    );
  } finally {
    globalThis.window = held;
    globalThis.document = heldDocument;
  }
});

test('the Graph\'s View names L for the legend and M for the minimap, for an owner and a reader alike', () => {
  const view = (readOnly) => visibleGroups(readOnly, 'graph', !readOnly).find(({ title }) => title === 'View').rows
    .map(({ label, chords }) => [label, chords.map((chord) => chord.map(({ label }) => label))]);
  assert.deepEqual(view(false), [['Keyboard shortcuts', [['?']]], ['Activity feed', [['A']]], ['Legend', [['L']]], ['Minimap', [['M']]]]);
  assert.deepEqual(view(true), [['Keyboard shortcuts', [['?']]], ['Legend', [['L']]], ['Minimap', [['M']]]]);
});

test('the Graph groups read slash as Find a step and leave Ask AI on ⌘K', () => {
  const rows = (title) => GRAPH_SHORTCUT_GROUPS.find((group) => group.title === title).rows;
  assert.deepEqual(rows('Navigate').at(-1), { label: 'Find a step', chords: [[{ kind: 'key', label: '/' }]] });
  assert.deepEqual(rows('Edit').find(({ label }) => label === 'Ask AI').chords, [[{ kind: 'key', label: '⌘' }, { kind: 'key', label: 'K' }]]);
  assert.deepEqual(visibleGroups(true, 'graph').map(({ title }) => title), ['Navigate', 'View']);
});

test('where Coach stands in the room ⌘K is its row under View, for an owner and a reader on either view, and Ask AI has none', () => {
  const chord = [[{ kind: 'key', label: '⌘' }, { kind: 'key', label: 'K' }]];
  const labels = (groups) => groups.flatMap((group) => group.rows.filter((row) => JSON.stringify(row.chords) === JSON.stringify(chord)).map((row) => `${group.title}: ${row.label}`));
  assert.deepEqual([
    labels(visibleGroups(false, 'graph', true, true, true)), labels(visibleGroups(true, 'graph', false, true, true)),
    labels(visibleGroups(false, 'board', true, true, true)), labels(visibleGroups(true, 'board', false, true, true)),
    labels(visibleGroups(false, 'graph')), labels(visibleGroups(true, 'board', false)),
  ], [['View: Coach'], ['View: Coach'], ['View: Coach'], ['View: Coach'], ['Edit: Ask AI'], []]);
});

test('boardKey gives Activity one unmodified owner-neutral key result for host capability checks', () => {
  assert.deepEqual(['a', 'A'].map((key) => boardKey({ key })), ['activity', 'activity']);
  for (const guard of [{ typing: true }, { covered: true }]) {
    assert.equal(boardKey({ key: 'a' }, guard), null);
  }
  for (const modifier of ['metaKey', 'ctrlKey', 'altKey']) {
    assert.equal(boardKey({ key: 'a', [modifier]: true }), null);
  }
});


test('Board help without the Graph omits only the unavailable G switch', () => {
  for (const readOnly of [true, false]) {
    for (const owner of [true, false]) {
      assert.deepEqual(visibleGroups(readOnly, 'board', owner, false), visibleGroups(readOnly, 'board', owner).map((group) => ({
        ...group, rows: group.rows.filter((row) => row.label !== 'Board / Graph'),
      })));
    }
  }
});
