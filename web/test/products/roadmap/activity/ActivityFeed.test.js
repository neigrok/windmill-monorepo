import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
import { readFileSync } from 'node:fs';

register('../../../jsxLoader.mjs', import.meta.url);
const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { ActivityEvent } = await import('../../../../src/products/roadmap/activity/ActivityLog.js');
const { ActivityFeed } = await import('../../../../src/products/roadmap/activity/ActivityFeed.jsx');

test('ActivityFeed — the feed is Activity alone, without a live dot', () => {
  const feed = React.createElement(ActivityFeed, { groups: [], count: 0, nodesById: new Map() });
  assert.equal(renderToStaticMarkup(feed), readFileSync(new URL('./ActivityFeed.html', import.meta.url), 'utf8').trimEnd());
});

test('ActivityFeed — a row names its steps as they stand now, answers a hover over any of them, and opens the first that still stands', () => {
  const big = { nodeId: 'big', label: 'Big task', kind: 'sky' };
  const small = { nodeId: 'small', label: 'Small task', kind: 'plum' };
  const event = new ActivityEvent({ id: 'act', actor: 'Big laptop', at: 0, changes: [
    { verb: 'removed', count: 1, named: [{ nodeId: 'old', label: 'Old task', kind: 'gold' }] },
    { verb: 'described', count: 2, named: [big, small] },
    { verb: 'linked', count: 1, named: [{ ...small, from: big }] },
  ] });
  const nodesById = new Map([['big', { id: 'big', label: 'Bigger task', color: 'sky' }], ['small', { id: 'small', label: 'Small task', color: 'plum' }]]);
  const feed = (hoveredId) => renderToStaticMarkup(React.createElement(ActivityFeed, { groups: [{ label: 'Today', events: [event] }], count: 1, nodesById, now: 0, hoveredId }));
  const row = (html) => html.match(/<button type="button" class="(st-event[^"]*)".*?<span class="st-event-text">(.*?)<\/span><span class="st-event-time">/).slice(1)
    .map((part) => part.replaceAll(/<[^>]*>/g, '').replaceAll(/\s+/g, ' ').trim());

  const said = 'Big laptop · Old task removed · 2 descriptions changed · New link Bigger task → Small task';
  assert.deepEqual([null, 'small', 'other'].map((hovered) => row(feed(hovered))), [
    ['st-event st-event--several', said],
    ['st-event st-event--several st-event--rel', said],
    ['st-event st-event--several', said],
  ]);
  assert.equal(event.standingStep(nodesById).id, 'big');
  assert.equal(event.standingStep(new Map()), null);
});
