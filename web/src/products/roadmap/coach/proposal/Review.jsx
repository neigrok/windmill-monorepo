// A proposal's review, the only place it is applied (§7). Beside the room it is Preview's bar under the drawn diff (board
// 07.2): how many changes are previewed, Reject and Apply, and the way out. Below that width it is a bottom sheet (board
// 08.2): the roadmap's name over the count, the diff drawing and the list of changes a tab apart, Reject and Apply at its
// foot. Both say the same thing where there is nothing to apply: a proposal out of date, decided meanwhile, or one its last
// Apply could not write, in the words of `changeLine.js`.

import React, { useEffect, useId, useRef, useState } from 'react';
import { X } from 'lucide-react';
import { Sheet } from '../../../../design-system/feedback/Sheet.jsx';
import { changesCount, deletedLine, outcomeLine, refusedLine } from '../changeLine.js';
import { t } from '../../i18n/index.js';
import { ChangeList } from './Changes.jsx';
import { DiffDrawing } from './DiffDrawing.jsx';
import './proposal.css';

// How far down a drag carries the sheet before letting go closes it.
const SWIPE_CLOSES = 96;

// What a review says in place of its count and whether it still offers its decision. `after` is null where the changes
// no longer fold, `outcome` the proposal's decided state, `refused` the code of an Apply that wrote nothing and `deleted`
// the steps deleted since, which is why nothing folds. Apply stays on after a refusal a moment may lift, and off where
// the roadmap is gone.
function footOf({ after, outcome, refused, deleted }) {
  const changed = deleted.length ? deletedLine(deleted) : outcomeLine('stale');
  const reason = outcome === 'stale' ? changed
    : outcome !== null ? outcomeLine(outcome)
      : refused !== null ? refusedLine(refused)
        : after === null ? changed : null;
  return { reason, decides: outcome === null && (after !== null || refused !== null), applies: refused !== 'gone' };
}

function Decision({ applies, onReject, onApply }) {
  return (
    <>
      <button type="button" className="st-coach-button" onClick={onReject}>{t('roadmap.coach.proposal.reject')}</button>
      <button type="button" className="st-coach-button st-coach-button--fill" disabled={!applies} onClick={onApply}>{t('roadmap.common.apply')}</button>
    </>
  );
}

// Escape ends the preview from anywhere but inside a layer of its own, as the bar's exit does.
export function ReviewBar({ rows, after = null, outcome = null, refused = null, deleted = [], onReject, onApply, onExit }) {
  const foot = footOf({ after, outcome, refused, deleted });
  const exit = useRef(onExit);
  exit.current = onExit;
  useEffect(() => {
    const onKeyDown = (event) => {
      if (event.key !== 'Escape' || event.defaultPrevented || event.target.closest?.('dialog, [aria-modal="true"]')) return;
      event.preventDefault();
      event.stopPropagation();
      exit.current();
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, []);
  return (
    <div className="st-coach-review-bar" role="group" aria-label={t('roadmap.coach.proposal.review')}>
      <button type="button" className="st-coach-review-exit" aria-label={t('roadmap.coach.proposal.exitPreview')} onClick={onExit}>
        <X size={16} strokeWidth={2} absoluteStrokeWidth aria-hidden />
      </button>
      <p className="st-coach-review-line" role="status">{foot.reason ?? t('roadmap.coach.proposal.previewing', { count: rows.length })}</p>
      {foot.decides && <Decision applies={foot.applies} onReject={onReject} onApply={onApply} />}
    </div>
  );
}

// `preview` is the proposal's `ProposalPreview`, which with no review draws the roadmap as it stands, unmarked.
export function ReviewSheet({ title, rows, after = null, preview = null, outcome = null, refused = null, deleted = [], onReject, onApply, onClose }) {
  const [tab, setTab] = useState('graph');
  const drag = useRef(null);
  const panels = useId();
  const foot = footOf({ after, outcome, refused, deleted });
  const tabs = [['graph', t('roadmap.coach.proposal.graph')], ['changes', t('roadmap.coach.proposal.changes')]];
  // A drag down from the sheet's head, its handle included, carries the sheet along; let go past the threshold and it
  // closes, short of it and it returns.
  const settle = (closes) => {
    if (drag.current === null) return;
    const { sheet, by } = drag.current;
    drag.current = null;
    sheet.style.transform = '';
    if (closes && by > SWIPE_CLOSES) onClose();
  };
  const head = {
    onPointerDown: (event) => {
      if (event.target.closest('button')) return;
      drag.current = { from: event.clientY, by: 0, sheet: event.currentTarget.closest('dialog') };
      event.currentTarget.setPointerCapture?.(event.pointerId);
    },
    onPointerMove: (event) => {
      if (drag.current === null) return;
      drag.current.by = Math.max(0, event.clientY - drag.current.from);
      drag.current.sheet.style.transform = `translateY(${drag.current.by}px)`;
    },
    onPointerUp: () => settle(true),
    onPointerCancel: () => settle(false),
  };
  return (
    <Sheet label={title} detent="large" onClose={onClose} className="st-coach-review-sheet">
      <div className="st-coach-review">
        <header className="st-coach-review-head" {...head}>
          <div className="st-coach-review-names">
            <h2 className="st-coach-review-title">{title}</h2>
            <p className="st-coach-review-count">{changesCount(rows.length)}</p>
          </div>
          <button type="button" className="st-coach-review-close" aria-label={t('roadmap.common.close')} onClick={onClose}>
            <X size={18} strokeWidth={2} absoluteStrokeWidth aria-hidden />
          </button>
        </header>
        <div className="st-coach-review-tabs" role="tablist" aria-label={t('roadmap.coach.proposal.tabs')}
          onKeyDown={(event) => {
            if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
            event.preventDefault();
            const next = tab === 'graph' ? 'changes' : 'graph';
            setTab(next);
            event.currentTarget.querySelector(`[id="${panels}-${next}"]`).focus();
          }}>
          {tabs.map(([name, label]) => (
            <button key={name} type="button" role="tab" id={`${panels}-${name}`} aria-controls={`${panels}-${name}-panel`}
              aria-selected={tab === name} tabIndex={tab === name ? 0 : -1} onClick={() => setTab(name)}>{label}</button>
          ))}
        </div>
        <div className={`st-coach-review-panel st-coach-review-panel--${tab}`} role="tabpanel" id={`${panels}-${tab}-panel`} aria-labelledby={`${panels}-${tab}`}>
          {tab === 'graph' && preview && <DiffDrawing picture={preview.picture} named label={changesCount(rows.length)} />}
          {tab === 'changes' && <ChangeList rows={rows} after={after} />}
        </div>
        <footer className="st-coach-review-foot">
          {foot.reason && <p className="st-coach-review-line" role="status">{foot.reason}</p>}
          {foot.decides && <div className="st-coach-review-decide"><Decision applies={foot.applies} onReject={onReject} onApply={onApply} /></div>}
        </footer>
      </div>
    </Sheet>
  );
}
