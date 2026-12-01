import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register('../../../jsxLoader.mjs', import.meta.url);

const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { WhatCoachRead, readLine } = await import('../../../../src/products/roadmap/coach/WhatCoachRead.jsx');

const context = { ability: 'context', treeId: 't_sail', outcome: 'ok', steps: 8, done: 3 };

test('the line under an answer says what Coach was told: the roadmap and its steps, the person\'s progress where it is their roadmap, the photo first, every roadmap of theirs, and nothing where the turn read no context', () => {
  const said = (calls, about = {}) => readLine(calls, { title: 'Learn to sail', owner: true, photo: false, ...about });
  assert.deepEqual([
    said([context]),
    said([context], { owner: false }),
    said([{ ...context, steps: 1, done: undefined }]),
    said([context], { photo: true }),
    said([{ ability: 'context', treeId: null, outcome: 'ok', steps: 4 }]),
    said([{ ...context, outcome: 'roadmap-unavailable' }]),
    said([{ ability: 'get_tree', treeId: 't_sail', outcome: 'ok', steps: 8 }]),
    said(null),
  ], [
    'Read Learn to sail · 8 steps · your progress',
    'Read Learn to sail · 8 steps',
    'Read Learn to sail · 1 step',
    'Read the photo · Learn to sail · 8 steps',
    'Read your roadmaps · 4',
    null, null, null,
  ]);
});

test('What Coach Read lists each thing Coach used once, in order, in the facts its calls record: no refused call, no write, no step the room no longer holds', () => {
  const calls = [
    context,
    { ability: 'get_progress', treeId: 't_sail', outcome: 'ok', steps: 3 },
    { ability: 'get_nodes', treeId: 't_sail', outcome: 'ok', nodeIds: ['wind', 'gone'], fields: ['description', 'links'] },
    { ability: 'get_nodes', treeId: 't_sail', outcome: 'ok', nodeIds: ['wind', 'dock'] },
    { ability: 'find_nodes', treeId: 't_sail', outcome: 'ok', steps: 2 },
    { ability: 'get_diagnostics', treeId: 't_sail', outcome: 'ok' },
    { ability: 'list_trees', treeId: null, outcome: 'ok', steps: 2 },
    { ability: 'get_tree', treeId: 't_knots', outcome: 'ok', steps: 5 },
    { ability: 'get_tree', treeId: 't_sail', outcome: 'unknown-roadmap' },
    { ability: 'set_progress', treeId: 't_sail', outcome: 'ok' },
  ];
  const labels = { wind: 'Read the wind', dock: 'Leave the dock' };
  const drawn = renderToStaticMarkup(React.createElement(WhatCoachRead, { calls, titleOf: (treeId) => ({ t_sail: 'Learn to sail', t_knots: 'Learn to knot' })[treeId],
    labelOf: (treeId, stepId) => labels[stepId] ?? null }));
  const rows = [...drawn.matchAll(/<span class="st-coach-row-title">([^<]*)<\/span><span class="st-coach-row-detail">([^<]*)<\/span>/g)].map(([, title, detail]) => `${title}: ${detail}`);
  assert.deepEqual({ rows, foot: /<p class="st-coach-rows-foot">([^<]*)<\/p>/.exec(drawn)[1] }, { rows: [
    'Learn to sail: 8 steps · 3 done', 'Your progress: 3 steps done', 'Read the wind: Description · Links', 'Leave the dock: Its line on the Board',
    'A search of your roadmap: 2 steps found', 'Problems in your roadmap: Loops, missing links and smells', 'Your roadmaps: 2 roadmaps', 'Learn to knot: 5 steps',
  ], foot: 'A step read twice counts once.' });
});
