// The list of a proposal's changes (§7): one section for each row of its review, in the words of `changeLine.js`. On a card
// (`brief`) a section is the row's line with the facts under it; in the review it is the step or kind with what happens to
// it, and a rewritten description shows its old words struck over the new. Each wears its change symbol (🧩 Roadmap Coach /
// Change symbol): the accent for what a change adds, quiet for what it takes away.

import React from 'react';
import { Check, Link2, Merge, Minus, Palette, Pencil, Plus, Split } from 'lucide-react';
import { changeWords } from '../changeLine.js';

// A row's symbol, by the first of its facts its line says.
export function ChangeSymbol({ row }) {
  const linked = row.requires.length > 0 || row.drops.length > 0;
  const [Glyph, tone] = row.subject === 'kind' ? [Palette, 'plain']
    : row.added ? [Plus, 'accent']
      : row.parts.length ? [Split, 'plain']
        : row.removed ? [Minus, 'quiet']
          : row.merged.length ? [Merge, 'plain']
            : linked ? [Link2, row.requires.length ? 'accent' : 'quiet']
              : row.renamed !== null || row.described !== null || row.linksChanged ? [Pencil, 'accent']
                : row.kind !== null ? [Palette, 'plain']
                  : [Check, 'accent'];
  return <span className={`st-coach-change-symbol st-coach-change-symbol--${tone}`} aria-hidden><Glyph size={11} strokeWidth={1.75} absoluteStrokeWidth /></span>;
}

// `after` is the review's count of the roadmap once applied, null where the changes no longer fold.
export function ChangeList({ rows, after = null, brief = false, listRef = undefined }) {
  return (
    <ul className={`st-coach-changes${brief ? ' st-coach-changes--brief' : ''}`} ref={listRef} tabIndex={listRef ? -1 : undefined}>
      {rows.map((row) => {
        const words = changeWords(row, after ?? { done: 0, total: 0 });
        return (
          <li key={`${row.subject}:${row.id}`} className="st-coach-change">
            <div className="st-coach-change-head">
              <ChangeSymbol row={row} />
              <span className="st-coach-change-title">{brief ? words.line : row.label}</span>
              {!brief && <span className="st-coach-change-subtitle">{words.subtitle}</span>}
            </div>
            {words.details.length > 0 && (
              <dl className="st-coach-change-facts">
                {words.details.map((fact) => (
                  <div key={`${fact.label}:${fact.value}`} className="st-coach-change-fact">
                    <dt>{fact.label}</dt>
                    {fact.value && <dd>{fact.value}</dd>}
                  </div>
                ))}
              </dl>
            )}
            {!brief && row.described !== null && (
              <p className="st-coach-change-described">
                {row.described.from && <del>{row.described.from}</del>}
                <ins>{row.described.to}</ins>
              </p>
            )}
            {words.footer && <p className="st-coach-change-footer">{words.footer}</p>}
          </li>
        );
      })}
    </ul>
  );
}
