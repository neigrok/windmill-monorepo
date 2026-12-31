import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register('../../../jsxLoader.mjs', import.meta.url);
const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { ActivityRows } = await import('../../../../src/products/roadmap/activity/ActivityRows.jsx');
const { ActivityEvent } = await import('../../../../src/products/roadmap/activity/ActivityLog.js');
const { ActorAvatar, EventSentence } = await import('../../../../src/products/roadmap/activity/grammar.jsx');
const { ACTIVITY } = await import('../../../../src/products/roadmap/copy.js');
const render = (component, props) => renderToStaticMarkup(React.createElement(component, props));

test('a completion snapshot names no actor while known actors retain their attribution', () => {
  const completed = (actor) => new ActivityEvent({ verb: 'completed', label: 'Choose a course', actor });
  assert.equal(render(EventSentence, { event: completed(null) }), '<span class="st-event-obj st-event-obj--dead">Choose a course</span> completed');
  assert.equal(render(EventSentence, { event: completed('Ada') }), '<b>Ada</b> completed <span class="st-event-obj st-event-obj--dead">Choose a course</span>');
  assert.equal(render(EventSentence, { event: completed('You') }), '<b>You</b> completed <span class="st-event-obj st-event-obj--dead">Choose a course</span>');
});

test('a row of several changes tells each, a step by the name it stands under now, and wears the mark of the first', () => {
  const big = { nodeId: 'big', label: 'Big task', kind: 'gold' };
  const event = new ActivityEvent({ actor: 'Big laptop', changes: [
    { verb: 'removed', count: 1, named: [{ nodeId: 'old', label: 'Old task', kind: 'plum' }] },
    { verb: 'described', count: 3, named: [big] },
    { verb: 'linked', count: 1, named: [{ ...big, from: { nodeId: 'small', label: 'Small task', kind: 'sky' } }] },
  ] });
  const nodesById = new Map([['big', { id: 'big', label: 'Bigger task', color: 'sky' }], ['small', { id: 'small', label: 'Smaller task', color: 'plum' }]]);

  assert.equal(render(EventSentence, { event, nodesById }), '<b>Big laptop</b> · <span class="st-event-obj st-event-obj--dead">Old task</span> removed'
    + ' · 3 descriptions changed'
    + ' · New link <span class="st-event-obj"><i style="background:var(--kind-plum)"></i>Smaller task</span> → <span class="st-event-obj"><i style="background:var(--kind-sky)"></i>Bigger task</span>');
  assert.match(render(ActorAvatar, { event }), /title="Big laptop".*lucide-minus/);
});

test('a row of a service a version away still reads: a verb this page does not know names its step, and a row with no changes shows its English summary', () => {
  const unknown = new ActivityEvent({ actor: '', changes: [{ verb: 'folded', count: 1, named: [{ nodeId: 'big', label: 'Big task', kind: 'sky' }] }] });
  const linked = new ActivityEvent({ actor: 'Big laptop', verb: 'linked', nodeId: 'big', label: 'Big task', kind: 'sky', summary: 'linked Small task → Big task' });

  assert.equal(render(EventSentence, { event: unknown }), '<span class="st-event-obj st-event-obj--dead">Big task</span>');
  assert.equal(render(EventSentence, { event: linked }), '<b>Big laptop</b> linked Small task → Big task');
  assert.equal(render(EventSentence, { event: linked.aboutStep('big') }), '<b>Big laptop</b> linked Small task → Big task');
});

test('touch Activity renders the exact shipped empty state outside the Tab order', () => {
  assert.equal(render(ActivityRows, { groups: [], nodesById: new Map(), onOpenStep() {} }),
    `<div class="st-roadmap-activity-rows" tabindex="-1"><p class="st-activity-empty">${ACTIVITY.empty}</p></div>`);
});

test('touch Activity keeps grouped live and removed rows, full sentences, avatars and relative times', (t) => {
  const now = Date.parse('2026-11-03T12:00:00Z');
  t.mock.timers.enable({ apis: ['Date'], now });
  const node = { id: 'wind', label: 'Read the wind', color: 'sky' };
  const nodesById = new Map([[node.id, node]]);
  const live = new ActivityEvent({ id: 'e1', actor: 'Maya', at: now - 7200000, changes: [
    { verb: 'removed', count: 1, named: [{ nodeId: 'old', label: 'an old step', kind: 'plum' }] },
    { verb: 'renamed', count: 1, named: [{ nodeId: node.id, label: 'Read the wind', kind: 'sky' }] },
  ] });
  const removed = new ActivityEvent({ id: 'e2', nodeId: 'old', actor: 'You', verb: 'removed', label: 'an old step', at: now - 86400000 });
  const groups = [{ label: 'Today', events: [live] }, { label: 'Yesterday', events: [removed] }];
  const expected = '<div class="st-roadmap-activity-rows" tabindex="-1">'
    + '<div class="st-daysep"><span>Today</span></div><button class="st-event" type="button">'
    + render(ActorAvatar, { event: live })
    + '<span class="st-event-text">' + render(EventSentence, { event: live, nodesById })
    + '</span><span class="st-event-time">2h</span></button>'
    + '<div class="st-daysep"><span>Yesterday</span></div><div class="st-event st-event--static">'
    + render(ActorAvatar, { event: removed })
    + '<span class="st-event-text">' + render(EventSentence, { event: removed })
    + '</span><span class="st-event-time">1d</span></div></div>';
  assert.equal(render(ActivityRows, { groups, nodesById, onOpenStep() {} }), expected);
});
