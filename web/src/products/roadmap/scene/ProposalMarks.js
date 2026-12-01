// The marks Roadmap Coach's Preview draws over a roadmap's picture (board 07.2, the 🧩 Graph diff component): a dashed
// link and a dashed disc with a plus for what a proposal adds, a dotted link with a minus at its middle for a link it
// removes, and a pencil badge on a step it changes. `markShapes` is the drawing, as plain SVG shapes in world units, so the
// marks scale with the discs they stand on; the diff drawing of a card and of the review sheet (`DiffDrawing.jsx`) draws
// the same shapes over links of the same bow. `ProposalMarks` is the scene's overlay of them, moved by the live camera.

import { bendOf, controlPoint, pointOnCurve } from './edgeCurve.js';
import { BODY_WU, ROOT_BODY_SCALE } from '../theme.js';

const SVGNS = 'http://www.w3.org/2000/svg';
// The component draws a 34 px disc: one of its px in world units.
export const DIFF_PX = BODY_WU / 34;
const BADGE = { radius: 8 * DIFF_PX, dx: 16 * DIFF_PX, dy: -14 * DIFF_PX };
// Lucide's pencil on its 24 grid.
const PENCIL = 'M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497zM15 5l4 4';

const ADDED_LINK = { fill: 'none', stroke: 'var(--color-brand)', strokeWidth: 2.5 * DIFF_PX, strokeDasharray: `${6 * DIFF_PX} ${4 * DIFF_PX}` };
const REMOVED_LINK = { fill: 'none', stroke: 'var(--text-tertiary)', strokeWidth: 1.5 * DIFF_PX, strokeDasharray: `${2 * DIFF_PX} ${5 * DIFF_PX}`, strokeLinecap: 'round' };

// A step's disc as the scene draws it: a starting step wears the crown's wider body.
export function discRadius(root) {
  return (BODY_WU / 2) * (root ? ROOT_BODY_SCALE : 1);
}

// A link from rim to rim along the bow the scene gives it, as an SVG path with its middle: `seatOf(id)` answers a step's
// `{ x, y, radius }`, or nothing for a step the picture does not hold. Null where an end is missing or the discs touch.
export function linkBow(link, seatOf) {
  const from = seatOf(link.from);
  const to = seatOf(link.to);
  if (!from || !to) return null;
  const length = Math.hypot(to.x - from.x, to.y - from.y);
  if (length <= from.radius + to.radius) return null;
  const { cx, cy } = controlPoint(from.x, from.y, to.x, to.y, bendOf(link.from, link.to));
  const leaves = from.radius / length;
  const lands = 1 - to.radius / length;
  const start = pointOnCurve(from.x, from.y, cx, cy, to.x, to.y, leaves);
  const end = pointOnCurve(from.x, from.y, cx, cy, to.x, to.y, lands);
  // The bow between the rims is the same curve cut at both ends (de Casteljau).
  const along = (ax, ay, bx, by, t) => ({ x: ax + (bx - ax) * t, y: ay + (by - ay) * t });
  const near = along(from.x, from.y, cx, cy, leaves);
  const far = along(cx, cy, to.x, to.y, leaves);
  const bow = along(near.x, near.y, far.x, far.y, lands);
  return { d: `M${start.x} ${start.y}Q${bow.x} ${bow.y} ${end.x} ${end.y}`, middle: pointOnCurve(start.x, start.y, bow.x, bow.y, end.x, end.y, 0.5) };
}

// The shapes of a preview's marks, back to front, over the same seats.
export function markShapes(seatOf, { marks, links }) {
  const drawn = links.flatMap((link) => {
    const bow = link.mark === 'kept' ? null : linkBow(link, seatOf);
    if (!bow) return [];
    const path = { tag: 'path', key: `${link.mark}:${link.from}:${link.to}`, d: bow.d };
    if (link.mark === 'added') return [{ ...path, ...ADDED_LINK }];
    const { middle } = bow;
    return [
      { ...path, ...REMOVED_LINK },
      { tag: 'circle', key: `${path.key}:mark`, cx: middle.x, cy: middle.y, r: BADGE.radius, fill: 'var(--text-tertiary)' },
      { tag: 'path', key: `${path.key}:minus`, d: `M${middle.x - 3.5 * DIFF_PX} ${middle.y}h${7 * DIFF_PX}`, fill: 'none', stroke: 'var(--surface-canvas)', strokeWidth: 2 * DIFF_PX, strokeLinecap: 'round' },
    ];
  });
  const stepped = [...marks].flatMap(([id, mark]) => {
    const seat = seatOf(id);
    if (!seat) return [];
    if (mark === 'added') return [
      // The canvas under the disc, so the picture's own body for the step does not show through the soft fill.
      { tag: 'circle', key: `added:${id}:ground`, cx: seat.x, cy: seat.y, r: seat.radius * 1.3, fill: 'var(--surface-canvas)' },
      { tag: 'circle', key: `added:${id}`, cx: seat.x, cy: seat.y, r: seat.radius, fill: 'var(--color-brand-soft)', stroke: 'var(--color-brand)', strokeWidth: 2 * DIFF_PX, strokeDasharray: `${4 * DIFF_PX} ${3 * DIFF_PX}` },
      { tag: 'path', key: `added:${id}:plus`, d: `M${seat.x - 4.65 * DIFF_PX} ${seat.y}h${9.3 * DIFF_PX}M${seat.x} ${seat.y - 4.65 * DIFF_PX}v${9.3 * DIFF_PX}`, fill: 'none', stroke: 'var(--color-brand)', strokeWidth: 1.8 * DIFF_PX, strokeLinecap: 'round' },
    ];
    if (mark !== 'changed') return [];
    const scale = seat.radius / (17 * DIFF_PX);
    const x = seat.x + BADGE.dx * scale;
    const y = seat.y + BADGE.dy * scale;
    return [
      { tag: 'circle', key: `changed:${id}`, cx: x, cy: y, r: BADGE.radius, fill: 'var(--color-brand)' },
      { tag: 'path', key: `changed:${id}:pencil`, d: PENCIL, transform: `translate(${x - 4.5 * DIFF_PX} ${y - 4.5 * DIFF_PX}) scale(${(9 * DIFF_PX) / 24})`, fill: 'none', stroke: 'var(--text-on-accent)', strokeWidth: 2.4, strokeLinecap: 'round', strokeLinejoin: 'round' },
    ];
  });
  return [...drawn, ...stepped];
}

export class ProposalMarks {
  constructor(canvas) {
    this.svg = document.createElementNS(SVGNS, 'svg');
    this.svg.setAttribute('class', 'st-proposal-marks');
    this.svg.setAttribute('aria-hidden', 'true');
    this.svg.style.cssText = 'position:absolute;inset:0;width:100%;height:100%;overflow:hidden;pointer-events:none;z-index:8;';
    this.world = document.createElementNS(SVGNS, 'g');
    this.svg.appendChild(this.world);
    canvas.parentElement.appendChild(this.svg);
    this.preview = { marks: new Map(), links: [] };
    this.nodesById = new Map();
    this.seated = '';
  }

  // `nodesById` is the scene's own, whose seats move as a settle glides them.
  setModel(preview, nodesById) {
    this.preview = preview;
    this.nodesById = nodesById;
    this.seated = '';
  }

  // The camera moves the whole layer in one transform; the shapes are redrawn only when a seat under them moved.
  update(camera) {
    this.world.setAttribute('transform', `translate(${camera.viewportWidth / 2} ${camera.viewportHeight / 2}) scale(${camera.zoom}) translate(${-camera.x} ${-camera.y})`);
    const ids = new Set([...this.preview.marks.keys(), ...this.preview.links.flatMap((link) => [link.from, link.to])]);
    const seated = [...ids].map((id) => { const node = this.nodesById.get(id); return node ? `${id}:${node.x}:${node.y}` : id; }).join('|');
    if (seated === this.seated) return;
    this.seated = seated;
    const seatOf = (id) => {
      const node = this.nodesById.get(id);
      return node && { x: node.x, y: node.y, radius: discRadius(node.emphasis === 1) };
    };
    this.world.replaceChildren(...markShapes(seatOf, this.preview).map(({ tag, key, ...attributes }) => {
      const element = document.createElementNS(SVGNS, tag);
      for (const [name, value] of Object.entries(attributes)) element.setAttribute(name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`), value);
      return element;
    }));
  }

  dispose() {
    this.svg.remove();
  }
}
