import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register('../../../jsxLoader.mjs', import.meta.url);

const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { WhatCoachRead, readLine } = await import('../../../../src/products/roadmap/coach/WhatCoachRead.jsx');

const sail = { treeId: 't_sail', outcome: 'ok' };
const titleOf = (treeId) => ({ t_sail: 'Learn to sail', t_knots: 'Learn to knot' })[treeId];
const labels = { wind: 'Read the wind', dock: 'Leave the dock' };

// Each row of What Coach Read, its title and its detail, and the line at its foot.
function drawnRows(calls) {
  const drawn = renderToStaticMarkup(React.createElement(WhatCoachRead, { calls, titleOf, labelOf: (treeId, stepId) => labels[stepId] ?? null }));
  const rows = [...drawn.matchAll(/<span class="st-coach-row-title">([^<]*)<\/span><span class="st-coach-row-detail">([^<]*)<\/span>/g)].map(([, title, detail]) => `${title}: ${detail}`);
  return { rows, foot: /<p class="st-coach-rows-foot">([^<]*)<\/p>/.exec(drawn)[1] };
}

test('the line under an answer says what Coach read: the roadmap and its steps, each once, the person\'s progress where it is their roadmap, the photo first, how many roadmaps where it read several, and nothing where it read none', () => {
  const whole = { ...sail, ability: 'get_tree', steps: 8, fresh: 8, done: 3 };
  const said = (calls, about = {}) => readLine(calls, { titleOf, owner: true, photo: false, ...about });
  assert.deepEqual([
    said([whole]),
    said([whole, { ...whole, fresh: 0 }, { ...sail, ability: 'get_nodes', steps: 1, fresh: 0, nodeIds: ['wind'] }]),
    said([whole], { owner: false }),
    said([whole], { photo: true }),
    said([{ ...sail, ability: 'find_nodes', steps: 1, fresh: 1 }]),
    said([{ ...whole, steps: 0, fresh: 0, done: 0 }]),
    said([{ ...sail, ability: 'get_progress', steps: 3 }], { photo: true }),
    said([{ ability: 'list_trees', treeId: null, outcome: 'ok', steps: 4 }, whole]),
    said([whole, { ...whole, treeId: 't_knots' }]),
    said([{ ...sail, ability: 'get_tree', outcome: 'roadmap-unavailable' }, { ...sail, ability: 'set_progress' }]),
    said(null),
  ], [
    'Read Learn to sail · 8 steps · your progress',
    'Read Learn to sail · 8 steps · your progress',
    'Read Learn to sail · 8 steps',
    'Read the photo · Learn to sail · 8 steps',
    'Read Learn to sail · 1 step',
    'Read Learn to sail',
    'Read the photo · Learn to sail',
    'Read your roadmaps · 4',
    'Read your roadmaps · 2',
    null, null,
  ]);
});

test('a conversation from before Coach read for itself says what its turn was told', () => {
  const calls = [{ ...sail, ability: 'context', steps: 8, done: 3 }, { ...sail, ability: 'get_nodes', steps: 1, nodeIds: ['wind'] }];
  const about = { titleOf, owner: true, photo: false };
  assert.deepEqual({ line: readLine(calls, about), all: readLine([{ ability: 'context', treeId: null, outcome: 'ok', steps: 4 }], about), rows: drawnRows(calls).rows }, {
    line: 'Read Learn to sail · 8 steps · your progress', all: 'Read your roadmaps · 4', rows: ['Learn to sail: 8 steps · 3 done', 'Read the wind: Its line on the Board'] });
});

test('What Coach Read lists each thing Coach used once, in order, in the facts its calls record: a roadmap by its pages or as it was read last, no refused call, no write, no step the room no longer holds', () => {
  assert.deepEqual(drawnRows([
    { ...sail, ability: 'get_tree', steps: 0, fresh: 0, done: 0 },
    { ...sail, ability: 'get_tree', steps: 60, fresh: 60, done: 40 },
    { ...sail, ability: 'get_tree', steps: 20, fresh: 18, done: 5 },
    { ...sail, ability: 'get_progress', steps: 3 },
    { ...sail, ability: 'get_nodes', nodeIds: ['wind', 'gone'], fields: ['description', 'links'] },
    { ...sail, ability: 'get_nodes', nodeIds: ['wind', 'dock'] },
    { ...sail, ability: 'find_nodes', steps: 2, fresh: 0 },
    { ...sail, ability: 'get_diagnostics' },
    { ability: 'list_trees', treeId: null, outcome: 'ok', steps: 2 },
    { ability: 'get_tree', treeId: 't_knots', outcome: 'ok', steps: 5, fresh: 5, done: 1 },
    { ability: 'get_tree', treeId: 't_knots', outcome: 'ok', steps: 5, fresh: 0, done: 2 },
    { ...sail, ability: 'get_tree', outcome: 'unknown-roadmap' },
    { ...sail, ability: 'set_progress' },
  ]), { rows: [
    'Learn to sail: 80 steps · 45 done', 'Your progress: 3 steps done', 'Read the wind: Description · Links', 'Leave the dock: Its line on the Board',
    'A search of your roadmap: 2 steps found', 'Problems in your roadmap: Loops, missing links and smells', 'Your roadmaps: 2 roadmaps', 'Learn to knot: 5 steps · 2 done',
  ], foot: 'A step read twice counts once.' });
  assert.deepEqual(drawnRows([{ ...sail, ability: 'get_tree', steps: 0, fresh: 0, done: 0 }]).rows, ['Learn to sail: Its guides and kinds']);
});
