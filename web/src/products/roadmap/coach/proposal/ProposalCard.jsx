// A proposal in a conversation (boards 07.1, 08.1, 10.2 and 10.3; §7): the diff thumbnail, the roadmap's title, how many
// changes Coach suggests and the first three of them, with the rest behind their count. A card never applies: while it is
// pending it offers Reject and Review, Review trailing, and reads Reviewing while its review is open. Once decided it
// keeps its changes as the record, says its outcome once under them and offers nothing. `docked` is the panel beside the
// room, where Review turns Preview on and pressing it again ends it; elsewhere the card's head opens the review too.

import React, { useRef, useState } from 'react';
import { CheckCircle2, ChevronRight, Undo2 } from 'lucide-react';
import { changesCount, moreChanges, outcomeLine } from '../changeLine.js';
import { t } from '../../i18n/index.js';
import { ChangeList } from './Changes.jsx';
import { DiffDrawing } from './DiffDrawing.jsx';
import './proposal.css';

const SHOWN = 3;

// `rows` and `after` are the review's, or the record's own rows with no `after` where its changes no longer fold;
// `preview` is the proposal's `ProposalPreview`, null while the roadmap is not at hand; `outcome` is null while pending,
// else what `outcomeLine` words. `offered` is false where the person may not decide it here, a roadmap they only read:
// the card then stands pending with no button.
export function ProposalCard({ title, rows, after = null, preview = null, outcome = null, offered = true, reviewing = false, docked = false, onReject, onReview, onExit }) {
  const [unfolded, setUnfolded] = useState(false);
  const list = useRef(null);
  const more = unfolded ? 0 : Math.max(0, rows.length - SHOWN);
  const pending = outcome === null && offered;
  const names = (
    <>
      <span className="st-coach-proposal-thumb" aria-hidden>{preview && <DiffDrawing picture={preview.picture} />}</span>
      <span className="st-coach-proposal-names">
        <span className="st-coach-proposal-title">{title}</span>
        <span className="st-coach-proposal-count">{changesCount(rows.length)}</span>
      </span>
    </>
  );
  return (
    <article className={`st-coach-proposal${docked ? ' st-coach-proposal--docked' : ''}${reviewing ? ' is-reviewing' : ''}`}>
      {pending && !docked
        ? <button type="button" className="st-coach-proposal-head" onClick={onReview}>{names}<ChevronRight size={14} strokeWidth={2} absoluteStrokeWidth aria-hidden /></button>
        : <div className="st-coach-proposal-head">{names}</div>}
      <ChangeList rows={unfolded ? rows : rows.slice(0, SHOWN)} after={after} brief listRef={list} />
      {(more > 0 || pending) && (
        <div className="st-coach-proposal-foot">
          {more > 0 && (
            <button type="button" className="st-coach-proposal-more" aria-expanded="false" onClick={() => {
              setUnfolded(true);
              list.current.focus();
            }}>{moreChanges(more)}</button>
          )}
          {pending && (
            <div className="st-coach-proposal-decide">
              <button type="button" className="st-coach-button" onClick={onReject}>{t('roadmap.coach.proposal.reject')}</button>
              <button type="button" className={`st-coach-button ${reviewing ? 'st-coach-button--soft' : 'st-coach-button--fill'}`}
                aria-pressed={reviewing} onClick={reviewing ? onExit : onReview}>
                {reviewing ? t('roadmap.coach.proposal.reviewing') : t('roadmap.coach.proposal.review')}
              </button>
            </div>
          )}
        </div>
      )}
      {outcome !== null && (
        <p className="st-coach-proposal-outcome">
          {outcome === 'applied' && <CheckCircle2 size={14} strokeWidth={2} absoluteStrokeWidth aria-hidden />}
          {outcome === 'undone' && <Undo2 size={14} strokeWidth={2} absoluteStrokeWidth aria-hidden />}
          {outcomeLine(outcome)}
        </p>
      )}
    </article>
  );
}
