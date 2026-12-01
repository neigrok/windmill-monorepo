import test from 'node:test';
import assert from 'node:assert/strict';
import { discRadius, markShapes } from '../../../../src/products/roadmap/scene/ProposalMarks.js';
import { BODY_WU, ROOT_BODY_SCALE } from '../../../../src/products/roadmap/theme.js';

const PX = BODY_WU / 34;
const RIM = BODY_WU / 2;
// Two steps side by side and one below the first, far enough apart for a link to show between their rims.
const SEATS = { a: { x: 0, y: 0, radius: RIM }, b: { x: 200, y: 0, radius: RIM }, c: { x: 0, y: 200, radius: RIM } };
const seatOf = (id) => SEATS[id];
const numbers = (text) => text.match(/-?\d+(\.\d+)?(e-?\d+)?/g).map(Number);

test('markShapes — a new link is a dashed accent bow from rim to rim, a removed one dotted and quiet with a minus at its middle', () => {
  const shapes = markShapes(seatOf, { marks: new Map(), links: [
    { from: 'a', to: 'b', mark: 'added' }, { from: 'a', to: 'c', mark: 'removed' }, { from: 'b', to: 'c', mark: 'kept' },
  ] });
  assert.deepEqual(shapes.map(({ d, cx, cy, ...shape }) => shape), [
    { tag: 'path', key: 'added:a:b', fill: 'none', stroke: 'var(--color-brand)', strokeWidth: 2.5 * PX, strokeDasharray: `${6 * PX} ${4 * PX}` },
    { tag: 'path', key: 'removed:a:c', fill: 'none', stroke: 'var(--text-tertiary)', strokeWidth: 1.5 * PX, strokeDasharray: `${2 * PX} ${5 * PX}`, strokeLinecap: 'round' },
    { tag: 'circle', key: 'removed:a:c:mark', r: 8 * PX, fill: 'var(--text-tertiary)' },
    { tag: 'path', key: 'removed:a:c:minus', fill: 'none', stroke: 'var(--surface-canvas)', strokeWidth: 2 * PX, strokeLinecap: 'round' },
  ]);

  const [startX, startY, , , endX, endY] = numbers(shapes[0].d);
  const fromRim = Math.hypot(startX - SEATS.a.x, startY - SEATS.a.y);
  const toRim = Math.hypot(endX - SEATS.b.x, endY - SEATS.b.y);
  assert.ok(fromRim >= RIM && fromRim < RIM * 1.1, `the link leaves the first disc at its rim, not ${fromRim}`);
  assert.ok(toRim >= RIM && toRim < RIM * 1.1, `the link lands at the second disc's rim, not ${toRim}`);

  const [fromX, fromY, , , toX, toY] = numbers(shapes[1].d);
  const { cx, cy } = shapes[2];
  assert.ok(Math.hypot(cx - (fromX + toX) / 2, cy - (fromY + toY) / 2) < 200 * 0.1, 'the minus stands at the middle of the dotted link');
  assert.deepEqual(numbers(shapes[3].d), [cx - 3.5 * PX, cy, 7 * PX]);
});

test('markShapes — a step a proposal adds is a soft dashed disc with a plus over the canvas; one it changes wears a pencil badge at its shoulder', () => {
  const shapes = markShapes(seatOf, { links: [], marks: new Map([['b', 'added'], ['c', 'changed'], ['a', 'removed'], ['nowhere', 'added']]) });
  assert.deepEqual(shapes.map(({ d, transform, ...shape }) => shape), [
    { tag: 'circle', key: 'added:b:ground', cx: 200, cy: 0, r: RIM * 1.3, fill: 'var(--surface-canvas)' },
    { tag: 'circle', key: 'added:b', cx: 200, cy: 0, r: RIM, fill: 'var(--color-brand-soft)', stroke: 'var(--color-brand)', strokeWidth: 2 * PX, strokeDasharray: `${4 * PX} ${3 * PX}` },
    { tag: 'path', key: 'added:b:plus', fill: 'none', stroke: 'var(--color-brand)', strokeWidth: 1.8 * PX, strokeLinecap: 'round' },
    { tag: 'circle', key: 'changed:c', cx: 16 * PX, cy: 200 - 14 * PX, r: 8 * PX, fill: 'var(--color-brand)' },
    { tag: 'path', key: 'changed:c:pencil', fill: 'none', stroke: 'var(--text-on-accent)', strokeWidth: 2.4, strokeLinecap: 'round', strokeLinejoin: 'round' },
  ]);
});

test('markShapes — a link between discs that touch, or to a step the picture does not hold, draws nothing; a starting step is wider', () => {
  const near = { a: SEATS.a, b: { x: RIM * 2, y: 0, radius: RIM } };
  assert.deepEqual(markShapes((id) => near[id], { marks: new Map(), links: [{ from: 'a', to: 'b', mark: 'added' }, { from: 'a', to: 'gone', mark: 'removed' }] }), []);
  assert.deepEqual([discRadius(false), discRadius(true)], [RIM, RIM * ROOT_BODY_SCALE]);
});
