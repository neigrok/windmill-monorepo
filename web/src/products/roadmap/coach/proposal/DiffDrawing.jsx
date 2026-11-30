// The diff drawing (🧩 Roadmap Coach / Graph diff): a proposal's picture as plain SVG, small as a card's thumbnail and at
// sheet size in the review. The discs, their seats and the marks are the Graph's own (`ProposalMarks.js`), in world units,
// and the colours are the room's tokens, so it follows the theme with the page. Small, it frames the steps the proposal
// touches, or the whole roadmap where it marks none. `named`, at sheet size, it is the whole roadmap with each step's name
// at a size a person reads, scrolled to the steps the proposal touches, and it scrolls from there.

import React, { useLayoutEffect, useRef } from 'react';
import { DIFF_PX, discRadius, linkBow, markShapes } from '../../scene/ProposalMarks.js';
import { wrapCaption } from '../../scene/captionLayout.js';
import { CAPTION, NODE_SIZE, WORKING_ZOOM, hueOf } from '../../theme.js';

// The room a small drawing leaves around the touched steps, and the least it spans, so one badge is never all of it.
const AROUND = NODE_SIZE * 2.5;
const LEAST = NODE_SIZE * 7;
// A caption as the Graph writes one at its working view, in world units, and the px a world unit takes at sheet size.
const TEXT = { size: CAPTION.fontPx / WORKING_ZOOM, line: CAPTION.linePx / WORKING_ZOOM, gap: CAPTION.gapPx / WORKING_ZOOM, width: CAPTION.maxWidthPx / WORKING_ZOOM };
const SHEET_PX = 0.85;

export function DiffDrawing({ picture, named = false, label = undefined }) {
  const scroller = useRef(null);
  const seats = new Map(picture.steps.map((step) => [step.id, { ...step, radius: discRadius(false) }]));
  const seatOf = (id) => seats.get(id);
  const marks = new Map(picture.steps.filter((step) => step.mark !== 'kept').map((step) => [step.id, step.mark]));
  const touched = new Set([...marks.keys(), ...picture.links.filter((link) => link.mark !== 'kept').flatMap((link) => [link.from, link.to])]);
  const framed = picture.steps.filter((step) => touched.size === 0 || touched.has(step.id));
  const across = [Math.min(...framed.map((step) => step.x)), Math.max(...framed.map((step) => step.x))];
  const down = [Math.min(...framed.map((step) => step.y)), Math.max(...framed.map((step) => step.y))];
  // Named, the box holds every step with the names under the lowest; small, the touched steps and what stands around them.
  const box = named
    ? { x: picture.bounds.minX - TEXT.width / 2, y: picture.bounds.minY, width: picture.bounds.maxX - picture.bounds.minX + TEXT.width, height: picture.bounds.maxY - picture.bounds.minY + TEXT.line * 3 }
    : { x: (across[0] + across[1]) / 2 - Math.max(LEAST, across[1] - across[0] + AROUND * 2) / 2, y: (down[0] + down[1]) / 2 - Math.max(LEAST, down[1] - down[0] + AROUND * 2) / 2,
      width: Math.max(LEAST, across[1] - across[0] + AROUND * 2), height: Math.max(LEAST, down[1] - down[0] + AROUND * 2) };

  // The sheet opens on the steps the proposal touches.
  useLayoutEffect(() => {
    if (!named) return;
    scroller.current.scrollLeft = ((across[0] + across[1]) / 2 - box.x) * SHEET_PX - scroller.current.clientWidth / 2;
    scroller.current.scrollTop = ((down[0] + down[1]) / 2 - box.y) * SHEET_PX - scroller.current.clientHeight / 2;
  }, [named, picture]);

  const drawing = (
    <svg className="st-coach-diff" viewBox={`${box.x} ${box.y} ${box.width} ${box.height}`} preserveAspectRatio="xMidYMid meet"
      width={named ? box.width * SHEET_PX : undefined} height={named ? box.height * SHEET_PX : undefined}
      role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : true}>
      {picture.links.filter((link) => link.mark === 'kept').map((link) => {
        const bow = linkBow(link, seatOf);
        return bow && <path key={`${link.from}:${link.to}`} d={bow.d} fill="none" strokeWidth={1.5 * DIFF_PX}
          stroke={link.lit ? 'var(--connector-active)' : 'var(--connector-inactive)'} />;
      })}
      {picture.steps.filter((step) => step.mark !== 'added').map((step) => (
        <g key={step.id} opacity={step.mark === 'removed' ? 0.3 : undefined}>
          {step.state === 'available' && <circle cx={step.x} cy={step.y} r={discRadius(false) + 3 * DIFF_PX} fill="none" stroke="var(--color-brand-soft)" strokeWidth={6 * DIFF_PX} />}
          <circle cx={step.x} cy={step.y} r={discRadius(false)} fill={hueOf(step.color).base} opacity={step.state === 'locked' ? 0.4 : undefined} />
          <circle cx={step.x} cy={step.y} r={5 * DIFF_PX} fill="var(--surface-canvas)" />
        </g>
      ))}
      {markShapes(seatOf, { marks, links: picture.links }).map(({ tag: Shape, key, ...shape }) => <Shape key={key} {...shape} />)}
      {named && picture.steps.map((step) => {
        const lines = wrapCaption(step.label, (text) => [...text].length * CAPTION.charPx)?.lines ?? [];
        return (
          <text key={step.id} className={`st-coach-diff-name st-coach-diff-name--${step.mark === 'added' || step.mark === 'removed' ? step.mark : step.state}`}
            x={step.x} y={step.y + discRadius(false) + TEXT.gap + TEXT.size} fontSize={TEXT.size} textAnchor="middle">
            {lines.map((line, at) => <tspan key={line} x={step.x} dy={at === 0 ? 0 : TEXT.line}>{line}</tspan>)}
          </text>
        );
      })}
    </svg>
  );
  return named ? <div className="st-coach-diff-scroll" ref={scroller} tabIndex={0}>{drawing}</div> : drawing;
}
